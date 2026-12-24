//! tg-brick: a loudness maximizer for the main channel, the first of the "tg-" family.
//!
//! Two controls. `amount` (0..1) drives the input from 0 dB to +24 dB into a fixed true-peak
//! ceiling ([`CEILING_DB`]); the lower two thirds of its travel cover the useful 0..+9 dB, the top
//! third is the abuse zone. At 0 the effect is exactly transparent (the input, delayed by the
//! lookahead). `character` (0..1) goes from clean (a 5 ms smoothed attack, a slow,
//! program-dependent release, no saturation) to hard (a 1 ms attack, an 8 ms release that pumps,
//! and a soft clipper ahead of the limiter that takes a growing share of the gain reduction).
//!
//! Signal path, per sample and stereo-linked:
//!
//! 1. drive: `x · g(amount)`;
//! 2. soft clip (character's share): identity below half the clip level, a tanh knee above; what
//!    the clipper adds goes through a low-pass (two biquads at about 0.42 of the rate, at most
//!    20 kHz), which keeps its aliases off the band edge where no detector reads true peaks;
//! 3. lookahead delay of [`LOOKAHEAD_MS`] plus the detector's own delay;
//! 4. gain: 8× oversampled true-peak detection of the clipped signal (a 32-tap interpolator),
//!    a minimum hold over the lookahead window, an instant-attack/`release` envelope, for the
//!    clean side a second slow envelope (program dependence), then a moving average over the
//!    attack window, which ramps the gain down before each peak arrives;
//! 5. a sample-peak safety clamp at the ceiling.
//!
//! Metering (read by the host through [`Plugin::brick_reading`]): per band input (the driven
//! signal before clipping and limiting) and output levels of the mid signal through
//! [`BANDS`] log-spaced band-passes, the overall gain reduction (wideband input envelope over
//! output envelope, so the clipper's share counts), and BS.1770 momentary, short-term and gated
//! integrated loudness of the output.
//!
//! **Premium** (`premium`, off by default; see [`premium`]): a mastering chain ahead of all of
//! the above, for a finished mix: an equalizer, a three band compressor, tape and a stereo
//! stage. It has latency of its own ([`Plugin::latency`] says what the mode in use adds up to),
//! so switching it lets the output go silent for a moment ([`SWITCH_MS`] out, the lines emptied,
//! [`SWITCH_MS`] in) instead of jumping in time. Off, nothing of it runs.

pub mod premium;

use crate::biquad::{Biquad, FilterType};
use crate::meter::LoudnessMeter;
use crate::params::{Params, choice, lin, log, toggle};
use crate::plugins::basics::{BELL, HIGH_SHELF, LOW_SHELF, MAX_GAIN, TYPES};
use premium::{AMOUNT, CHARACTER, PREMIUM, Premium};
use crate::util::{DelayLine, Smoother, flush, frames_in, ms_to_samples, sane_channels, sane_sr, time_coef};
use crate::{Category, MIN_DB, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain, gain_to_db};

/// The fixed output ceiling, dBTP.
pub const CEILING_DB: f32 = -1.0;
/// Bands of the meter.
pub const BANDS: usize = 20;
/// The lookahead (and the longest attack), ms.
pub const LOOKAHEAD_MS: f32 = 5.0;
/// Drive at full amount, dB.
pub const MAX_DRIVE_DB: f32 = 24.0;
/// Drive where the abuse zone (the top third of the travel) starts, dB.
pub const USEFUL_DRIVE_DB: f32 = 9.0;

/// What the detector aims for: a little under the ceiling, for the gain's own movement between
/// samples and the interpolator's error.
const TARGET_MARGIN_DB: f32 = 0.2;
/// Below this amount the limiter and clipper fade in (from exactly nothing at 0).
const ENGAGE: f32 = 0.02;
/// The detector's interpolator: taps either side of the point, and points per sample (8×; a
/// much longer filter than BS.1770's 4× meter, which under-reads the ringing of hard edges and
/// content near Nyquist).
const DETECT_HALF: usize = 48;
const DETECT_TAPS: usize = 2 * DETECT_HALF;
const DETECT_PHASES: usize = 8;
/// The detector's delay (input samples) behind the newest sample: the interpolator's centre.
const DETECT_DELAY: usize = DETECT_HALF;
/// Requirements are held this many samples either side of where the detector puts them.
const SPREAD: usize = 2;
const BAND_LO_HZ: f32 = 40.0;
const BAND_HI_HZ: f32 = 16_000.0;
const BAND_Q: f32 = 3.0;
/// Meter envelopes: instant attack, this release (ms).
const METER_RELEASE_MS: f32 = 120.0;
/// Switching premium: the input's fade out and in, ms.
pub const SWITCH_MS: f32 = 5.0;
/// The window of premium's correlation reading, ms.
pub const CORRELATION_MS: f32 = 300.0;

/// The limiter's two, premium's switch, then premium's chain in its order (see [`premium`]; the
/// equalizer's are tg-basics', id for id). Appended: a project from before premium keeps its two.
static BRICK_PARAMS: [ParamInfo; premium::COUNT] = [
    lin("amount", "Amount", 0.0, 1.0, 0.0, Unit::None),
    lin("character", "Character", 0.0, 1.0, 0.5, Unit::None),
    toggle("premium", "Premium", false),
    lin("highpass", "Highpass", 0.0, 1.0, 0.0, Unit::None),
    lin("lowpass", "Lowpass", 0.0, 1.0, 0.0, Unit::None),
    toggle("b1_on", "Band 1", true),
    choice("b1_type", "Band 1 type", TYPES, LOW_SHELF),
    lin("b1_freq", "Band 1 freq", 0.0, 1.0, 0.233, Unit::None),
    lin("b1_gain", "Band 1 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b1_q", "Band 1 q", 0.3, 8.0, 0.71, Unit::None),
    toggle("b2_on", "Band 2", true),
    choice("b2_type", "Band 2 type", TYPES, BELL),
    lin("b2_freq", "Band 2 freq", 0.0, 1.0, 0.434, Unit::None),
    lin("b2_gain", "Band 2 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b2_q", "Band 2 q", 0.3, 8.0, 1.0, Unit::None),
    toggle("b3_on", "Band 3", true),
    choice("b3_type", "Band 3 type", TYPES, BELL),
    lin("b3_freq", "Band 3 freq", 0.0, 1.0, 0.699, Unit::None),
    lin("b3_gain", "Band 3 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b3_q", "Band 3 q", 0.3, 8.0, 1.0, Unit::None),
    toggle("b4_on", "Band 4", true),
    choice("b4_type", "Band 4 type", TYPES, HIGH_SHELF),
    lin("b4_freq", "Band 4 freq", 0.0, 1.0, 0.867, Unit::None),
    lin("b4_gain", "Band 4 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b4_q", "Band 4 q", 0.3, 8.0, 0.71, Unit::None),
    toggle("b5_on", "Band 5", false),
    choice("b5_type", "Band 5 type", TYPES, BELL),
    lin("b5_freq", "Band 5 freq", 0.0, 1.0, 0.566, Unit::None),
    lin("b5_gain", "Band 5 gain", -MAX_GAIN, MAX_GAIN, 0.0, Unit::Db),
    log("b5_q", "Band 5 q", 0.3, 8.0, 1.0, Unit::None),
    lin("split_lo", "Low split", 0.0, 1.0, 0.301, Unit::None),
    lin("split_hi", "High split", 0.0, 1.0, 0.699, Unit::None),
    lin("low_character", "Low character", 0.0, 1.0, 0.5, Unit::None),
    lin("low_amount", "Low amount", 0.0, 1.0, 0.0, Unit::None),
    lin("mid_character", "Mid character", 0.0, 1.0, 0.5, Unit::None),
    lin("mid_amount", "Mid amount", 0.0, 1.0, 0.0, Unit::None),
    lin("high_character", "High character", 0.0, 1.0, 0.5, Unit::None),
    lin("high_amount", "High amount", 0.0, 1.0, 0.0, Unit::None),
    lin("tape", "Tape", 0.0, 1.0, 0.0, Unit::None),
    lin("width", "Width", 0.0, 1.0, 0.5, Unit::None),
    lin("mono_below", "Mono below", 0.0, 1.0, 0.0, Unit::None),
];

pub static BRICK_INFO: PluginInfo = PluginInfo {
    id: "tg-brick",
    name: "tg-brick",
    short_name: "tg-brick",
    category: Category::Dynamics,
    params: &BRICK_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// The meter's band centres, Hz (log-spaced).
pub fn band_hz(i: usize) -> f32 {
    let t = i.min(BANDS - 1) as f32 / (BANDS - 1) as f32;
    BAND_LO_HZ * (BAND_HI_HZ / BAND_LO_HZ).powf(t)
}

/// The drive for `amount` (0..1), dB: `USEFUL_DRIVE_DB · t^1.5` over the lower two thirds, then a
/// quadratic to [`MAX_DRIVE_DB`] that continues its slope (monotonic, no kink).
pub fn drive_db(amount: f32) -> f32 {
    let a = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 };
    let knee = 2.0 / 3.0;
    if a <= knee {
        USEFUL_DRIVE_DB * (a / knee).powf(1.5)
    } else {
        let slope = USEFUL_DRIVE_DB * 1.5 / knee;
        let v = a - knee;
        let top = 1.0 - knee;
        let k = (MAX_DRIVE_DB - USEFUL_DRIVE_DB - slope * top) / (top * top);
        USEFUL_DRIVE_DB + slope * v + k * v * v
    }
}

/// A snapshot of tg-brick's meters, for the host's display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrickReading {
    /// Per band level of the driven input (before clipping and limiting), dBFS.
    pub input_db: [f32; BANDS],
    /// Per band level of the output, dBFS.
    pub output_db: [f32; BANDS],
    /// Overall gain reduction (clipper and limiter), dB, positive.
    pub gain_reduction_db: f32,
    pub momentary_lufs: f32,
    pub short_term_lufs: f32,
    pub integrated_lufs: f32,
    pub ceiling_db: f32,
    /// Premium's own meters (none while it is off).
    pub premium: Option<PremiumReading>,
}

/// What premium shows beside the limiter's meters.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PremiumReading {
    /// The three band compressor's.
    pub bands: premium::BandsReading,
    /// How alike the output's left and right are over [`CORRELATION_MS`]: 1 the same (mono), 0
    /// unrelated, -1 opposite (gone in mono). None for a mono or a silent output.
    pub correlation: Option<f32>,
}

impl Default for BrickReading {
    fn default() -> Self {
        BrickReading {
            input_db: [MIN_DB; BANDS],
            output_db: [MIN_DB; BANDS],
            gain_reduction_db: 0.0,
            momentary_lufs: MIN_DB,
            short_term_lufs: MIN_DB,
            integrated_lufs: MIN_DB,
            ceiling_db: CEILING_DB,
            premium: None,
        }
    }
}

/// The detector's interpolation filters, tap-major: for each tap (oldest first), its weight for
/// each point between two samples (1/8 .. 7/8; the eighth lane is unused). A Blackman-windowed
/// sinc, each point normalised to unity gain. Tap-major so the eight points of a tap are one
/// vector operation.
fn detector_coefs() -> [[f32; DETECT_PHASES]; DETECT_TAPS] {
    let mut out = [[0.0f32; DETECT_PHASES]; DETECT_TAPS];
    let half = DETECT_HALF as f64;
    let pi = std::f64::consts::PI;
    for p in 0..DETECT_PHASES - 1 {
        let frac = (p + 1) as f64 / DETECT_PHASES as f64;
        let taps: [f64; DETECT_TAPS] = std::array::from_fn(|j| {
            // Tap j is the sample at offset j + 1 - half from the point's left sample.
            let d = frac - (j as f64 + 1.0 - half);
            let sinc = if d.abs() < 1e-12 { 1.0 } else { (pi * d).sin() / (pi * d) };
            let x = (d / (half + 1.0)).clamp(-1.0, 1.0);
            sinc * (0.42 + 0.5 * (pi * x).cos() + 0.08 * (2.0 * pi * x).cos())
        });
        let sum: f64 = taps.iter().sum();
        let norm = if sum.abs() > 1e-9 { sum } else { 1.0 };
        for (row, t) in out.iter_mut().zip(taps) {
            if let Some(v) = row.get_mut(p) {
                *v = (t / norm) as f32;
            }
        }
    }
    out
}

/// The soft clipper: identity up to half of `t`, then a tanh knee that never passes `t`.
#[inline]
fn soft_clip(u: f32, t: f32) -> f32 {
    let a = 0.5 * t;
    let m = u.abs();
    if m <= a {
        return u;
    }
    let y = a + (t - a) * ((m - a) / (t - a)).tanh();
    y.copysign(u)
}

/// Minimum of the last `len` values pushed (a monotonic deque in a fixed ring).
struct MinWindow {
    ring: Vec<(u64, f32)>,
    head: usize,
    count: usize,
    clock: u64,
}

impl MinWindow {
    fn new(cap: usize) -> Self {
        MinWindow { ring: vec![(0, 1.0); cap.max(1)], head: 0, count: 0, clock: 0 }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.count = 0;
        self.clock = 0;
    }

    #[inline]
    fn push(&mut self, v: f32, len: usize) -> f32 {
        let cap = self.ring.len();
        let t = self.clock;
        self.clock = t.wrapping_add(1);
        while self.count > 0 && self.ring.get(self.head).is_some_and(|&(at, _)| at.wrapping_add(len as u64) <= t) {
            self.head = (self.head + 1) % cap;
            self.count -= 1;
        }
        while self.count > 0 && self.ring.get((self.head + self.count - 1) % cap).is_some_and(|&(_, x)| x >= v) {
            self.count -= 1;
        }
        if self.count == cap {
            self.head = (self.head + 1) % cap;
            self.count -= 1;
        }
        if let Some(slot) = self.ring.get_mut((self.head + self.count) % cap) {
            *slot = (t, v);
            self.count += 1;
        }
        self.ring.get(self.head).map_or(v, |&(_, x)| x)
    }
}

/// Band-passes of the mid signal with peak envelopes (instant attack).
#[derive(Clone)]
struct BandMeter {
    filters: [Biquad; BANDS],
    env: [f32; BANDS],
    wide: f32,
}

impl BandMeter {
    fn new(sr: f32) -> Self {
        let filters = std::array::from_fn(|i| Biquad::design(FilterType::BandPass, band_hz(i).min(sr * 0.45), BAND_Q, 0.0, sr));
        BandMeter { filters, env: [0.0; BANDS], wide: 0.0 }
    }

    fn reset(&mut self) {
        self.filters.iter_mut().for_each(Biquad::reset);
        self.env = [0.0; BANDS];
        self.wide = 0.0;
    }

    #[inline]
    fn feed(&mut self, x: f32, rel: f32) {
        for (f, e) in self.filters.iter_mut().zip(self.env.iter_mut()) {
            let y = f.process_sample(x).abs();
            *e = if y > *e { y } else { flush(*e * rel) };
        }
        let a = x.abs();
        self.wide = if a > self.wide { a } else { flush(self.wide * rel) };
    }

    fn db(&self) -> [f32; BANDS] {
        // A band-pass of a full-scale signal peaks near its own share; Q 3 bands read about
        // 0 dB for a full-scale sine at their centre.
        std::array::from_fn(|i| self.env.get(i).copied().map_or(MIN_DB, gain_to_db))
    }
}

pub struct Brick {
    p: Params,
    sr: f32,
    ch: usize,
    /// Lookahead in samples (the longest attack window).
    la: usize,
    /// Total latency, samples.
    latency: usize,
    /// Hold window length, samples.
    hold_len: usize,
    delay: Vec<DelayLine>,
    /// Per channel: the clipper's added distortion low-passed (two stages).
    sat_lp: Vec<[Biquad; 2]>,
    /// The mid of the driven input, delayed like the audio (the meter's input).
    dry_mid: DelayLine,
    tp_coefs: [[f32; DETECT_PHASES]; DETECT_TAPS],
    /// Interpolator history per channel, oldest first from `tp_pos`, mirrored for a contiguous
    /// window.
    tp_hist: Vec<[f32; 2 * DETECT_TAPS]>,
    tp_pos: usize,
    hold: MinWindow,
    fast: f32,
    slow: f32,
    /// Smoothed gains of the last `la + 1` samples, and the sum of the last `attack`.
    avg_ring: Vec<f32>,
    avg_idx: usize,
    avg_sum: f64,
    attack: usize,
    amount: Smoother,
    character: Smoother,
    /// Per-block values derived from character.
    rel_fast: f32,
    slow_att: f32,
    slow_rel: f32,
    slow_weight: f32,
    sat_mix: f32,
    clip_level: f32,
    /// Drive for the current amount (recomputed only while it moves).
    drive: f32,
    drive_for: f32,
    target: f32,
    ceiling: f32,
    meter_in: BandMeter,
    meter_out: BandMeter,
    meter_rel: f32,
    loudness: Option<LoudnessMeter>,
    gr: f32,
    /// Premium's chain, whether it runs, and the switch between the two modes.
    premium: Premium,
    premium_on: bool,
    /// Nothing has played since it was prepared or reset: the mode changes at once (nothing
    /// is in the lines to fade), so a session that has premium on starts with it, and with its
    /// latency, from the first block.
    fresh: bool,
    switch: Switch,
    switch_step: f32,
    /// The output's left and right over [`CORRELATION_MS`] (premium's reading): their energies
    /// and their product.
    corr: [f32; 3],
    corr_k: f32,
}

/// Where a change of mode stands. The input is faded out, the lines run empty, the mode
/// changes between two blocks, the input is faded in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Switch {
    /// Not switching: the input as it is.
    Open,
    /// Fading out, at this gain.
    Closing(f32),
    /// Silent for this many more samples (at 0: until the next block starts).
    Shut(usize),
    /// Fading in, at this gain.
    Opening(f32),
}

impl Default for Brick {
    fn default() -> Self {
        Self::new()
    }
}

impl Brick {
    pub fn new() -> Self {
        let mut b = Brick {
            p: Params::new(&BRICK_PARAMS),
            sr: 48_000.0,
            ch: 0,
            la: 1,
            latency: 0,
            hold_len: 1,
            delay: Vec::new(),
            sat_lp: Vec::new(),
            dry_mid: DelayLine::default(),
            tp_coefs: detector_coefs(),
            tp_hist: Vec::new(),
            tp_pos: 0,
            hold: MinWindow::new(1),
            fast: 1.0,
            slow: 1.0,
            avg_ring: vec![1.0],
            avg_idx: 0,
            avg_sum: 1.0,
            attack: 1,
            amount: Smoother::new(0.0),
            character: Smoother::new(0.5),
            rel_fast: 0.0,
            slow_att: 0.0,
            slow_rel: 0.0,
            slow_weight: 0.0,
            sat_mix: 0.0,
            clip_level: 1.0,
            drive: 1.0,
            drive_for: 0.0,
            target: db_to_gain(CEILING_DB - TARGET_MARGIN_DB),
            ceiling: db_to_gain(CEILING_DB),
            meter_in: BandMeter::new(48_000.0),
            meter_out: BandMeter::new(48_000.0),
            meter_rel: 0.0,
            loudness: None,
            gr: 0.0,
            premium: Premium::new(),
            premium_on: false,
            fresh: true,
            switch: Switch::Open,
            switch_step: 1.0,
            corr: [0.0; 3],
            corr_k: 1.0,
        };
        b.update();
        b.amount.snap();
        b.character.snap();
        b
    }

    fn update(&mut self) {
        self.amount.set(self.p.v(AMOUNT));
        self.character.set(self.p.v(CHARACTER));
    }

    /// The input's gate while the mode changes (see [`Switch`]): `frames` of `io`'s first `ch`
    /// channels faded, silenced or faded in. Nothing while it is open.
    fn gate(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        // Between two blocks: the lines are empty, the mode changes.
        if self.switch == Switch::Shut(0) {
            let want = self.p.on(PREMIUM);
            if want != self.premium_on {
                self.premium_on = want;
                self.premium.reset();
                self.corr = [0.0; 3];
            }
            self.switch = Switch::Opening(0.0);
        }
        if self.switch == Switch::Open {
            if self.p.on(PREMIUM) == self.premium_on {
                return;
            }
            self.switch = Switch::Closing(1.0);
        }
        let step = self.switch_step;
        let empty = self.latency + self.premium.latency() + 2;
        for n in 0..frames {
            let g = match self.switch {
                Switch::Open => break,
                Switch::Closing(g) => {
                    let g = g - step;
                    self.switch = if g > 0.0 { Switch::Closing(g) } else { Switch::Shut(empty) };
                    g.max(0.0)
                }
                Switch::Shut(left) => {
                    self.switch = Switch::Shut(left.saturating_sub(1));
                    0.0
                }
                Switch::Opening(g) => {
                    let g = g + step;
                    self.switch = if g < 1.0 { Switch::Opening(g) } else { Switch::Open };
                    g.min(1.0)
                }
            };
            for buf in io.iter_mut().take(ch) {
                if let Some(v) = buf.get_mut(n) {
                    *v *= g;
                }
            }
        }
    }

    /// Recomputes what character sets, from its smoothed value (once a block).
    fn derive(&mut self, c: f32) {
        let c = c.clamp(0.0, 1.0);
        let sr = self.sr;
        // Attack: 5 ms clean, 1 ms hard.
        let attack_ms = LOOKAHEAD_MS * (0.2f32).powf(c);
        let attack = (ms_to_samples(attack_ms, sr).round() as usize).clamp(1, self.la);
        if attack != self.attack {
            self.attack = attack;
            self.resum();
        }
        // Release: 500 ms clean, about 63 ms in the middle, 8 ms hard.
        self.rel_fast = time_coef(500.0 * (8.0f32 / 500.0).powf(c), sr);
        // Program dependence (clean side): a slow envelope that sustained limiting pulls down,
        // so a dense passage recovers slowly while a lone transient recovers fast.
        self.slow_att = time_coef(80.0, sr);
        self.slow_rel = time_coef(900.0, sr);
        self.slow_weight = (1.0 - 2.0 * c).max(0.0);
        // Saturation: none up to 0.2, then a growing share; the clip level comes down to the
        // target as character rises.
        let t = ((c - 0.2) / 0.8).clamp(0.0, 1.0);
        self.sat_mix = t * t * (3.0 - 2.0 * t);
        self.clip_level = self.target * db_to_gain(3.0 * (1.0 - c));
    }

    fn resum(&mut self) {
        let cap = self.avg_ring.len().max(1);
        let mut s = 0.0f64;
        for k in 0..self.attack {
            let i = (self.avg_idx + cap - 1 - k % cap) % cap;
            s += f64::from(self.avg_ring.get(i).copied().unwrap_or(1.0));
        }
        self.avg_sum = s;
    }

    /// The interpolated (8×) peak across channels around `DETECT_DELAY` samples back, with the
    /// two samples either side, after pushing one sample per channel.
    #[inline]
    fn detect(&mut self, samples: &[f32; 8], ch: usize) -> f32 {
        let p = self.tp_pos;
        self.tp_pos = (p + 1) % DETECT_TAPS;
        let mut peak = 0.0f32;
        for (c, h) in self.tp_hist.iter_mut().enumerate().take(ch) {
            let x = samples.get(c).copied().unwrap_or(0.0);
            if let Some(v) = h.get_mut(p) {
                *v = x;
            }
            if let Some(v) = h.get_mut(p + DETECT_TAPS) {
                *v = x;
            }
            // Oldest first: the window starts just after the newest sample.
            let start = (p + 1) % DETECT_TAPS;
            let Some(w) = h.get(start..start + DETECT_TAPS) else { continue };
            let mut y = [0.0f32; DETECT_PHASES];
            for (cs, s) in self.tp_coefs.iter().zip(w) {
                for (acc, k) in y.iter_mut().zip(cs) {
                    *acc += k * s;
                }
            }
            for v in y {
                peak = peak.max(v.abs());
            }
            for d in [DETECT_HALF - 1, DETECT_HALF] {
                peak = peak.max(w.get(d).copied().unwrap_or(0.0).abs());
            }
        }
        peak
    }

    /// Follows the output's left and right for premium's correlation reading.
    fn correlate(&mut self, io: &[Vec<f32>], frames: usize) {
        let [left, right, ..] = io else { return };
        let k = self.corr_k;
        let [mut ll, mut rr, mut lr] = self.corr;
        for (l, r) in left.iter().zip(right).take(frames) {
            ll += (l * l - ll) * k;
            rr += (r * r - rr) * k;
            lr += (l * r - lr) * k;
        }
        self.corr = [flush(ll), flush(rr), flush(lr)];
    }

    /// The meters' snapshot.
    pub fn reading(&self) -> BrickReading {
        let (m, s, i) = self.loudness.as_ref().map_or((MIN_DB, MIN_DB, MIN_DB), |l| (l.momentary_lufs(), l.short_term_lufs(), l.integrated_lufs()));
        BrickReading {
            input_db: self.meter_in.db(),
            output_db: self.meter_out.db(),
            gain_reduction_db: self.gr,
            momentary_lufs: m,
            short_term_lufs: s,
            integrated_lufs: i,
            ceiling_db: CEILING_DB,
            premium: self.premium_on.then(|| {
                let [l, r, lr] = self.corr;
                PremiumReading { bands: self.premium.reading(), correlation: (self.ch >= 2 && l * r > 1.0e-14).then(|| (lr / (l * r).sqrt()).clamp(-1.0, 1.0)) }
            }),
        }
    }
}

impl Plugin for Brick {
    fn info(&self) -> &'static PluginInfo {
        &BRICK_INFO
    }

    /// The limiter's two go to the limiter, the rest to premium's chain (kept up to date while
    /// it is off, so it starts as set).
    fn set_param(&mut self, id: &str, value: f32) -> bool {
        match self.p.set(id, value) {
            Some(i) if i < PREMIUM => self.update(),
            Some(PREMIUM) => {
                if self.fresh {
                    self.premium_on = self.p.on(PREMIUM);
                }
            }
            Some(_) => self.premium.update(&self.p),
            None => return false,
        }
        true
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.p.get(id)
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels).min(8);
        self.la = (ms_to_samples(LOOKAHEAD_MS, self.sr).round() as usize).max(1);
        // Output sample m needs every requirement the detector reports for it (at steps
        // m + DETECT_DELAY ± SPREAD) inside every hold window the attack average spans.
        self.latency = self.la + DETECT_DELAY + SPREAD + 1;
        self.hold_len = self.latency - DETECT_DELAY + SPREAD + 1;
        self.delay = (0..self.ch)
            .map(|_| {
                let mut d = DelayLine::default();
                d.allocate(self.latency + 2);
                d
            })
            .collect();
        self.dry_mid.allocate(self.latency + 2);
        let lp = Biquad::design(FilterType::LowPass, (self.sr * 0.42).min(20_000.0), std::f32::consts::FRAC_1_SQRT_2, 0.0, self.sr);
        self.sat_lp = vec![[lp, lp]; self.ch];
        self.tp_hist = vec![[0.0; 2 * DETECT_TAPS]; self.ch];
        self.hold = MinWindow::new(self.hold_len + 1);
        self.avg_ring = vec![1.0; self.la + 1];
        self.attack = 1;
        self.amount.set_time(20.0, self.sr);
        self.character.set_time(50.0, self.sr);
        self.meter_in = BandMeter::new(self.sr);
        self.meter_out = BandMeter::new(self.sr);
        self.meter_rel = time_coef(METER_RELEASE_MS, self.sr);
        self.loudness = Some(LoudnessMeter::new(self.sr, self.ch));
        self.premium.prepare(self.sr, self.ch);
        self.premium.update(&self.p);
        self.switch_step = 1.0 / ms_to_samples(SWITCH_MS, self.sr).max(1.0);
        self.corr_k = 1.0 - time_coef(CORRELATION_MS, self.sr);
        self.reset();
    }

    fn reset(&mut self) {
        self.delay.iter_mut().for_each(DelayLine::clear);
        self.dry_mid.clear();
        self.sat_lp.iter_mut().flatten().for_each(Biquad::reset);
        self.tp_hist.iter_mut().for_each(|h| *h = [0.0; 2 * DETECT_TAPS]);
        self.tp_pos = 0;
        self.hold.clear();
        self.fast = 1.0;
        self.slow = 1.0;
        self.avg_ring.iter_mut().for_each(|v| *v = 1.0);
        self.avg_idx = 0;
        self.amount.snap();
        self.character.snap();
        let c = self.character.value();
        self.attack = 0;
        self.derive(c);
        self.resum();
        self.drive_for = f32::NAN;
        self.meter_in.reset();
        self.meter_out.reset();
        if let Some(l) = &mut self.loudness {
            l.reset();
        }
        self.gr = 0.0;
        self.premium.reset();
        self.premium_on = self.p.on(PREMIUM);
        self.fresh = true;
        self.switch = Switch::Open;
        self.corr = [0.0; 3];
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.delay.len().min(io.len()).min(8);
        let frames = frames_in(io, frames, ch);
        if ch == 0 {
            return;
        }
        self.fresh &= frames == 0;
        self.gate(io, frames, ch);
        if self.premium_on {
            self.premium.process(io, frames, ch);
        }
        let c = self.character.advance(frames);
        self.derive(c);
        let latency = self.latency;
        let cap = self.avg_ring.len().max(1);
        let inv_ch = 1.0 / ch as f32;
        for n in 0..frames {
            let a = self.amount.next();
            if a.to_bits() != self.drive_for.to_bits() {
                self.drive = db_to_gain(drive_db(a));
                self.drive_for = a;
            }
            let engage = (a / ENGAGE).min(1.0);
            let sat = self.sat_mix * engage;
            let mut clipped = [0.0f32; 8];
            let mut mid = 0.0f32;
            for (k, ((buf, d), lp)) in io.iter().zip(self.delay.iter_mut()).zip(self.sat_lp.iter_mut()).take(ch).enumerate() {
                let x = buf.get(n).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
                let u = x * self.drive;
                mid += u;
                let s = if sat > 0.0 {
                    let [a, b] = lp;
                    u + b.process_sample(a.process_sample(sat * (soft_clip(u, self.clip_level) - u)))
                } else {
                    u
                };
                d.push(s);
                if let Some(v) = clipped.get_mut(k) {
                    *v = s;
                }
            }
            self.dry_mid.push(mid * inv_ch);
            // Gain computer.
            let peak = self.detect(&clipped, ch);
            let req = if peak > self.target { self.target / peak } else { 1.0 };
            let held = self.hold.push(req, self.hold_len);
            self.fast = if held < self.fast { held } else { held + (self.fast - held) * self.rel_fast };
            self.slow = if held < self.slow { held + (self.slow - held) * self.slow_att } else { held + (self.slow - held) * self.slow_rel };
            let g = self.fast.min(1.0 - self.slow_weight * (1.0 - self.slow));
            // Moving average over the attack window.
            let old = self.avg_ring.get((self.avg_idx + cap - self.attack % cap) % cap).copied().unwrap_or(1.0);
            if let Some(slot) = self.avg_ring.get_mut(self.avg_idx) {
                *slot = g;
            }
            self.avg_idx = (self.avg_idx + 1) % cap;
            self.avg_sum += f64::from(g) - f64::from(old);
            let avg = ((self.avg_sum / self.attack.max(1) as f64) as f32).clamp(0.0, 1.0);
            let gain = if engage >= 1.0 { avg } else { 1.0 - engage * (1.0 - avg) };
            // Output.
            let mut out_mid = 0.0f32;
            for (buf, d) in io.iter_mut().zip(self.delay.iter()).take(ch) {
                let s = d.tap(latency + 1);
                let mut y = s * gain;
                if engage >= 1.0 {
                    y = y.clamp(-self.ceiling, self.ceiling);
                }
                out_mid += y;
                if let Some(v) = buf.get_mut(n) {
                    *v = y;
                }
            }
            let rel = self.meter_rel;
            self.meter_in.feed(self.dry_mid.tap(latency + 1), rel);
            self.meter_out.feed(out_mid * inv_ch, rel);
        }
        if self.premium_on && ch >= 2 {
            self.correlate(io, frames);
        }
        if let Some(l) = &mut self.loudness {
            l.process(io, frames);
        }
        // Clipper and limiter together: the wideband input envelope over the output's.
        let (i, o) = (self.meter_in.wide, self.meter_out.wide);
        self.gr = if i > 1.0e-6 && o > 0.0 { gain_to_db(i / o).max(0.0) } else { 0.0 };
        // Re-sum once a block, against drift.
        self.resum();
    }

    fn latency(&self) -> usize {
        self.latency + if self.premium_on { self.premium.latency() } else { 0 }
    }

    fn gain_reduction_db(&self) -> f32 {
        self.gr
    }

    fn brick_reading(&self) -> Option<BrickReading> {
        Some(self.reading())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::{PinkNoise, Rng};
    use std::f64::consts::PI;

    pub(super) fn brick(sr: f32, ch: usize, amount: f32, character: f32) -> Brick {
        let mut b = Brick::new();
        b.set_param("amount", amount);
        b.set_param("character", character);
        b.prepare(sr, 512, ch);
        b
    }

    /// Runs `input` (planar) through `b` in blocks of 512.
    pub(super) fn run(b: &mut Brick, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let len = input.first().map_or(0, Vec::len);
        let mut out = input.to_vec();
        let mut at = 0;
        while at < len {
            let n = (len - at).min(512);
            let mut io: Vec<Vec<f32>> = out.iter().map(|c| c[at..at + n].to_vec()).collect();
            b.process(&mut io, n);
            for (o, c) in out.iter_mut().zip(&io) {
                o[at..at + n].copy_from_slice(c);
            }
            at += n;
        }
        out
    }

    /// True peak, dBTP, measured independently of the plugin's detector: 16× windowed-sinc
    /// interpolation, 128 taps a side (Hann), at every sample over -6 dB of the ceiling.
    pub(super) fn true_peak_db(x: &[f32]) -> f32 {
        const OS: usize = 16;
        const HALF: usize = 128;
        let table: Vec<[f64; 2 * HALF]> = (1..OS)
            .map(|ph| {
                let frac = ph as f64 / OS as f64;
                std::array::from_fn(|j| {
                    // Tap j is sample n + 1 - HALF + j; the point is n + frac.
                    let d = frac - (j as f64 + 1.0 - HALF as f64);
                    let sinc = (PI * d).sin() / (PI * d);
                    sinc * (0.5 + 0.5 * (PI * d / (HALF as f64 + 1.0)).cos())
                })
            })
            .collect();
        let gate = f64::from(db_to_gain(CEILING_DB - 6.0));
        let mut peak = 0.0f64;
        for n in 0..x.len() {
            let v = f64::from(x[n].abs());
            peak = peak.max(v);
            let near = x.get(n + 1).map_or(0.0, |w| f64::from(w.abs()));
            if v.max(near) < gate {
                continue;
            }
            for taps in &table {
                let mut acc = 0.0f64;
                for (j, c) in taps.iter().enumerate() {
                    let k = n as i64 + 1 - HALF as i64 + j as i64;
                    if let Some(s) = usize::try_from(k).ok().and_then(|k| x.get(k)) {
                        acc += f64::from(*s) * c;
                    }
                }
                peak = peak.max(acc.abs());
            }
        }
        (20.0 * peak.log10()) as f32
    }

    pub(super) fn integrated(x: &[Vec<f32>], sr: f32) -> f32 {
        let mut m = LoudnessMeter::new(sr, x.len());
        m.process(x, x.first().map_or(0, Vec::len));
        m.integrated_lufs()
    }

    pub(super) fn pink(sr: f32, secs: f32, db: f32, seed: u32) -> Vec<Vec<f32>> {
        let n = (sr * secs) as usize;
        let g = db_to_gain(db);
        (0..2)
            .map(|c| {
                let mut r = Rng::new(seed + c);
                let mut p = PinkNoise::new();
                (0..n).map(|_| p.next(r.bipolar()) * g).collect()
            })
            .collect()
    }

    /// A four-on-the-floor loop at 128 bpm: kick, clap on 2 and 4, closed hats on the eighths.
    pub(super) fn drum_loop(sr: f32, secs: f32, db: f32) -> Vec<Vec<f32>> {
        let n = (sr * secs) as usize;
        let beat = (60.0 / 128.0 * sr) as usize;
        let mut r = Rng::new(7);
        let mut x = vec![0.0f32; n];
        for (i, v) in x.iter_mut().enumerate() {
            let b = i % beat;
            let t = b as f32 / sr;
            let kick = (std::f32::consts::TAU * (50.0 * t + 120.0 * (1.0 - (-t * 30.0).exp()) / 30.0)).sin() * (-t * 9.0).exp();
            let bar_beat = (i / beat) % 4;
            let clap = if bar_beat % 2 == 1 { r.bipolar() * (-t * 25.0).exp() * 0.6 } else { 0.0 };
            let h = i % (beat / 2);
            let hat = r.bipolar() * (-(h as f32 / sr) * 120.0).exp() * 0.25;
            *v = (kick + clap + hat) * db_to_gain(db);
        }
        vec![x.clone(), x]
    }

    #[test]
    fn the_drive_curve_is_monotonic_with_the_useful_range_in_the_lower_two_thirds() {
        assert_eq!(drive_db(0.0), 0.0);
        assert!((drive_db(2.0 / 3.0) - USEFUL_DRIVE_DB).abs() < 1e-4);
        assert!((drive_db(1.0) - MAX_DRIVE_DB).abs() < 1e-3);
        let mut last = -1.0;
        for i in 0..=1000 {
            let d = drive_db(i as f32 / 1000.0);
            assert!(d > last, "{i}");
            last = d;
        }
    }

    #[test]
    fn amount_zero_is_the_input_delayed_bit_for_bit() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for character in [0.0, 0.5, 1.0] {
                for ch in [1usize, 2] {
                    let mut r = Rng::new(3);
                    // Hot: peaks well past the ceiling and full scale, which must pass untouched.
                    let input: Vec<Vec<f32>> = (0..ch).map(|_| (0..20_000).map(|_| r.bipolar() * 1.6).collect()).collect();
                    let mut b = brick(sr, ch, 0.0, character);
                    let lat = b.latency();
                    let out = run(&mut b, &input);
                    for (o, i) in out.iter().zip(&input) {
                        assert!(o[..lat].iter().all(|v| *v == 0.0));
                        for n in lat..o.len() {
                            assert_eq!(o[n].to_bits(), i[n - lat].to_bits(), "sr {sr} character {character} ch {ch} at {n}");
                        }
                    }
                    let reading = b.reading();
                    assert_eq!(reading.input_db, reading.output_db, "no red at amount 0");
                    assert_eq!(reading.gain_reduction_db, 0.0);
                }
            }
        }
    }

    #[test]
    fn the_reported_latency_is_the_measured_one() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            for (amount, level) in [(0.0, 1.0), (0.5, 0.05), (1.0, 0.002)] {
                let mut b = brick(sr, 2, amount, 0.5);
                let mut x = vec![0.0f32; 4096];
                x[100] = level;
                let out = run(&mut b, &[x.clone(), x]);
                let at = out[0].iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m }).0;
                assert_eq!(at - 100, b.latency(), "sr {sr} amount {amount}");
            }
        }
    }

    #[test]
    fn the_output_never_passes_the_ceiling_including_between_samples() {
        let mut worst = f32::MIN;
        for sr in [44_100.0f32, 48_000.0, 96_000.0] {
            let n = (sr * 0.6) as usize;
            let mut signals: Vec<(&str, Vec<f32>)> = Vec::new();
            // Full-scale squares, one at a quarter of the rate (the worst inter-sample overs).
            for f in [100.0f32, 997.0, sr / 4.0 - 7.0] {
                let period = sr / f;
                signals.push(("square", (0..n).map(|i| if (i as f32 / period).fract() < 0.5 { 1.0 } else { -1.0 }).collect()));
            }
            // A +24 dB sine sweep, 20 Hz to 20 kHz.
            let amp = db_to_gain(24.0);
            let (f0, f1, len) = (20.0f64, 20_000.0f64.min(f64::from(sr) * 0.45), n as f64 / f64::from(sr));
            let k = (f1 / f0).ln();
            signals.push((
                "sweep",
                (0..n)
                    .map(|i| {
                        let t = i as f64 / f64::from(sr);
                        (amp as f64 * (2.0 * PI * f0 * len / k * ((t / len * k).exp() - 1.0)).sin()) as f32
                    })
                    .collect(),
            ));
            // Impulses of both signs, full scale and hotter, with silence between.
            signals.push(("impulses", (0..n).map(|i| if i % 4000 == 2000 { if (i / 4000) % 2 == 0 { 1.0 } else { -4.0 } } else { 0.0 }).collect()));
            // Silence after each signal: the output ends at rest, not cut while loud (a cut is a
            // step to nothing, which rings between samples like any other edge).
            for (_, x) in &mut signals {
                x.extend(std::iter::repeat_n(0.0, (sr * 0.05) as usize));
            }
            for (name, x) in &signals {
                for amount in [0.1, 0.6, 1.0] {
                    for character in [0.0, 0.5, 1.0] {
                        let mut b = brick(sr, 2, amount, character);
                        let out = run(&mut b, &[x.clone(), x.iter().map(|v| -v * 0.5).collect()]);
                        for o in &out {
                            let tp = true_peak_db(o);
                            worst = worst.max(tp);
                            assert!(tp <= CEILING_DB, "{name} sr {sr} amount {amount} character {character}: {tp} dBTP");
                        }
                    }
                }
            }
        }
        eprintln!("worst true peak: {worst:.3} dBTP");
    }

    #[test]
    fn loudness_rises_with_amount_on_pink_noise_and_a_drum_loop() {
        let sr = 48_000.0;
        for (name, x) in [("pink", pink(sr, 6.0, -12.0, 11)), ("drums", drum_loop(sr, 6.0, -10.0))] {
            let mut last = f32::MIN;
            let mut line = String::new();
            for i in 0..=10 {
                let amount = i as f32 / 10.0;
                let mut b = brick(sr, 2, amount, 0.5);
                let out = run(&mut b, &x);
                let l = integrated(&out, sr);
                line += &format!(" {amount:.1}:{l:.2}");
                assert!(l > last, "{name}: amount {amount} reads {l} LUFS after {last}");
                last = l;
            }
            eprintln!("{name}:{line}");
        }
    }

    /// Samples from the end of a loud burst until the gain is back within 1 dB.
    fn recovery_ms(character: f32) -> f32 {
        let sr = 48_000.0;
        let n = (sr * 5.0) as usize;
        let burst = (sr * 1.0) as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let a = if i < burst { 0.9 } else { 0.02 };
                a * (std::f32::consts::TAU * 200.0 * i as f32 / sr).sin()
            })
            .collect();
        let mut b = brick(sr, 1, 0.8, character);
        let out = run(&mut b, std::slice::from_ref(&x));
        let lat = b.latency();
        let drive = db_to_gain(drive_db(0.8));
        // Gain from the envelope of each 200 Hz cycle (240 samples).
        let cycle = 240;
        let mut k = burst + lat;
        while k + cycle < n {
            let o = out[0][k..k + cycle].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let i = x[k - lat..k - lat + cycle].iter().fold(0.0f32, |m, v| m.max(v.abs())) * drive;
            if gain_to_db(o / i) > -1.0 {
                return (k - burst - lat) as f32 / sr * 1000.0;
            }
            k += cycle / 8;
        }
        f32::INFINITY
    }

    /// Harmonics over the fundamental, dB, of a 1 kHz sine pushed hard.
    fn thd_db(character: f32) -> f32 {
        let sr = 48_000.0;
        let n = 48_000;
        let x: Vec<f32> = (0..n).map(|i| 0.5 * (std::f32::consts::TAU * 1_000.0 * i as f32 / sr).sin()).collect();
        let mut b = brick(sr, 1, 0.7, character);
        let out = run(&mut b, &[x]);
        let tail = &out[0][24_000..];
        let power = |f: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in tail.iter().enumerate() {
                let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / tail.len() as f64).cos();
                let ph = 2.0 * PI * f * i as f64 / f64::from(sr);
                re += f64::from(*v) * w * ph.cos();
                im += f64::from(*v) * w * ph.sin();
            }
            re * re + im * im
        };
        let fund = power(1_000.0);
        let harm: f64 = (2..=9).map(|h| power(1_000.0 * h as f64)).sum();
        (10.0 * (harm / fund).log10()) as f32
    }

    #[test]
    fn character_shortens_the_release_and_adds_harmonics() {
        let (clean, mid, hard) = (recovery_ms(0.0), recovery_ms(0.5), recovery_ms(1.0));
        let (thd_clean, thd_mid, thd_hard) = (thd_db(0.0), thd_db(0.5), thd_db(1.0));
        eprintln!("recovery: clean {clean:.0} ms, middle {mid:.0} ms, hard {hard:.0} ms");
        eprintln!("harmonics: clean {thd_clean:.1} dB, middle {thd_mid:.1} dB, hard {thd_hard:.1} dB");
        assert!(clean > 4.0 * mid && mid > 2.0 * hard, "{clean} {mid} {hard}");
        assert!(thd_hard > thd_clean + 10.0, "{thd_clean} {thd_hard}");
        assert!(thd_mid > thd_clean && thd_hard > thd_mid);
    }

    #[test]
    fn loudness_reads_the_bs1770_references() {
        // 997 Hz at -23 dBFS on both channels: -23.0 LUFS; on one (mono): -26.0 (channel sum).
        for (ch, want) in [(2usize, -23.0f32), (1, -26.01)] {
            for sr in [44_100.0f32, 48_000.0, 96_000.0] {
                let g = db_to_gain(-23.0);
                let n = (sr * 4.0) as usize;
                let x: Vec<f32> = (0..n).map(|i| g * (std::f64::consts::TAU * 997.0 * i as f64 / f64::from(sr)).sin() as f32).collect();
                let mut b = brick(sr, ch, 0.0, 0.5);
                let _ = run(&mut b, &vec![x; ch]);
                let r = b.reading();
                for (what, v) in [("momentary", r.momentary_lufs), ("short-term", r.short_term_lufs), ("integrated", r.integrated_lufs)] {
                    assert!((v - want).abs() < 0.1, "{ch} ch at {sr}: {what} {v}");
                }
            }
        }
    }

    #[test]
    fn stereo_is_linked() {
        let sr = 48_000.0;
        let n = 24_000;
        let l: Vec<f32> = (0..n).map(|i| 0.9 * (std::f32::consts::TAU * 300.0 * i as f32 / sr).sin()).collect();
        let r: Vec<f32> = l.iter().map(|v| v * 0.1).collect();
        let mut b = brick(sr, 2, 0.6, 0.0);
        let out = run(&mut b, &[l, r]);
        for i in 12_000..n {
            assert!((out[1][i] - out[0][i] * 0.1).abs() < 1e-6, "{i}");
        }
        assert!(b.reading().gain_reduction_db > 1.0);
    }

    #[test]
    fn amount_and_character_glide_without_steps() {
        // A quiet DC level (no limiting even at full drive): the output follows the drive smoothly.
        let sr = 48_000.0;
        let mut b = brick(sr, 1, 0.0, 0.5);
        let mut out = Vec::new();
        for blk in 0..60 {
            if blk == 10 {
                b.set_param("amount", 1.0);
            }
            if blk == 30 {
                b.set_param("character", 1.0);
            }
            if blk == 40 {
                b.set_param("amount", 0.3);
            }
            let mut io = vec![vec![0.001f32; 256]];
            b.process(&mut io, 256);
            out.extend_from_slice(&io[0]);
        }
        let range = out.iter().fold(0.0f32, |m, v| m.max(*v)) - 0.001;
        let lat = b.latency();
        let step = out[lat + 1..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(range > 0.01, "the drive moved the level ({range})");
        assert!(step < range / 100.0, "largest step {step} of {range}");
    }

    #[test]
    fn the_band_meter_shows_reduction_only_where_it_happens() {
        let sr = 48_000.0;
        let n = 48_000;
        // A loud 60 Hz tone and a quiet 5 kHz one, pushed: the bass bands lose more.
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                0.7 * (std::f32::consts::TAU * 60.0 * t).sin() + 0.05 * (std::f32::consts::TAU * 5_000.0 * t).sin()
            })
            .collect();
        let mut b = brick(sr, 2, 0.8, 0.5);
        let _ = run(&mut b, &[x.clone(), x]);
        let r = b.reading();
        let band = |f: f32| (0..BANDS).min_by(|a, b| (band_hz(*a) / f).ln().abs().total_cmp(&(band_hz(*b) / f).ln().abs())).unwrap_or(0);
        let (lo, hi) = (band(60.0), band(5_000.0));
        assert!(r.input_db[lo] > r.output_db[lo] + 3.0, "{:?}", r);
        assert!(r.input_db[hi] > r.output_db[hi], "a wideband limiter takes the treble down with the bass");
        assert!(r.gain_reduction_db > 3.0);
    }

    /// CPU per instance, stereo at 48 kHz (run with --release --ignored --nocapture).
    #[test]
    #[ignore]
    fn cost() {
        let sr = 48_000.0;
        let x = pink(sr, 10.0, -10.0, 5);
        let mut b = brick(sr, 2, 0.7, 0.5);
        let t = std::time::Instant::now();
        let _ = run(&mut b, &x);
        let secs = t.elapsed().as_secs_f64();
        eprintln!("10 s of stereo audio in {:.1} ms: {:.2}% of one core", secs * 1000.0, secs / 10.0 * 100.0);
    }
}
