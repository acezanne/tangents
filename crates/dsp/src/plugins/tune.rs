//! tg-tune: a pitch corrector for vocals, the second of the "tg-" family.
//!
//! Four controls on two pads. Pad "pitch": `speed` (across: retune time from 400 ms to
//! instant, 30 ms in the middle) and `strength` (up: how much of the note centre is corrected,
//! how much vibrato survives, how far a note may be from a scale tone and still be pulled). Pad
//! "voice": `throat` (across: formants kept, a slight sheen in the middle, then coupled to the
//! shift and raised: synthetic) and `glitch` (up: clean to the middle, then held steps at a
//! musical rate, octave jumps, short repeated grains, no glide). Both pucks in the middle: a
//! modern pop vocal; both bottom-left: a gentle nudge of sustained notes.
//!
//! The target notes are the project's key (the session's key signature, through
//! [`Transport::key`]), or the effect's own key and scale when `override` is on.
//!
//! How it works:
//!
//! - detection: YIN on the mono sum low-passed and decimated to about 12 kHz, every 5 ms, 70 to
//!   1000 Hz, refined at the full rate; voiced when the normalised difference is low and the
//!   level is above a floor; a dropout holds the last estimate for 15 ms (three analyses),
//!   then fades to dry;
//! - shifting: pitch-synchronous overlap-add (TD-PSOLA). Analysis marks a period apart on the
//!   waveform's peaks; synthesis marks a corrected period apart; each takes the nearest
//!   analysis mark's grain (Hann, two periods, at most 16 ms long), which keeps the formants. The
//!   throat reads the grain faster or slower (formant shift). Overlap is normalised; where it
//!   thins below half, the dry signal fills in;
//! - the dry signal (delayed by the same latency) replaces the corrected one, with a 10 ms
//!   crossfade, wherever the input is not voiced: consonants, breaths and silence pass
//!   untouched.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, param_plumbing, toggle};
use crate::util::{Rng, Smoother, frames_in, sane_channels, sane_sr, time_coef};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Transport, Unit};

pub const MIN_HZ: f32 = 70.0;
pub const MAX_HZ: f32 = 1000.0;
/// The longest analysis grain half, ms (grains of lower voices are shorter than two periods).
const GRAIN_HALF_MS: f32 = 8.0;
/// The lowest formant factor (a grain read at most this much slower).
const PHI_MIN: f32 = 0.85;
const PHI_MAX: f32 = 1.8;
/// The decimated rate detection runs at (at least).
const DETECT_RATE: f32 = 12_000.0;
/// YIN: the cumulative mean normalised difference under which a window is voiced.
const VOICED: f32 = 0.2;
/// Windows quieter than this (RMS) are unvoiced.
const FLOOR: f32 = 0.002;
/// Analyses a dropout may last before the voice counts as gone.
const HOLD_HOPS: u32 = 3;
/// The dry/corrected crossfade, ms.
const FADE_MS: f32 = 10.0;
/// C minor: the key when neither the project nor the effect gives one (as tangents shows it).
const DEFAULT_KEY: (u8, u16) = (0, 0b010110101101);
const MARKS: usize = 64;

static NOTES: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];

static TUNE_PARAMS: [ParamInfo; 7] = [
    lin("speed", "Speed", 0.0, 1.0, 0.5, Unit::None),
    lin("strength", "Strength", 0.0, 1.0, 0.5, Unit::None),
    lin("throat", "Throat", 0.0, 1.0, 0.5, Unit::None),
    lin("glitch", "Glitch", 0.0, 1.0, 0.5, Unit::None),
    toggle("override", "Override", false),
    choice("key", "Key", &NOTES, 0),
    // The scale's pitch-class bits (bit i: i semitones above the key), as in `scales`.
    lin("scale", "Scale", 0.0, 4095.0, 1453.0, Unit::None),
];

pub static TUNE_INFO: PluginInfo = PluginInfo {
    id: "tg-tune",
    name: "tg-tune",
    short_name: "tg-tune",
    category: Category::PitchShift,
    params: &TUNE_PARAMS,
    is_instrument: false,
    audiosuite: true,
};

/// A snapshot of what tg-tune hears and sings, for the host's pitch trace.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TuneReading {
    /// The detected pitch (MIDI, fractional), when voiced.
    pub input: Option<f32>,
    /// The pitch sung (input plus the correction), when voiced.
    pub output: Option<f32>,
    /// The scale tone aimed at.
    pub target: Option<f32>,
    /// The key in use: root pitch class and scale bits.
    pub root: u8,
    pub mask: u16,
}

/// Retune time for `speed`, ms: 400 at 0, 30 at 0.5, 0 at 1.
pub fn retune_ms(speed: f32) -> f32 {
    let x = speed.clamp(0.0, 1.0);
    if x <= 0.5 { 400.0 * (30.0f32 / 400.0).powf(2.0 * x) } else { 30.0 * (1.0 - (x - 0.5) / 0.5).powi(2) }
}

/// What `strength` sets: (share of the note centre's error corrected, share of the vibrato
/// flattened, the farthest a note may be from its scale tone and be pulled (semitones), how
/// long a note must be held before it is touched (s)).
pub fn strength_curve(strength: f32) -> (f32, f32, f32, f32) {
    let y = strength.clamp(0.0, 1.0);
    let lo = (y / 0.5).min(1.0);
    let hi = ((y - 0.5) / 0.5).max(0.0);
    let centre = 0.25 + 0.75 * lo * lo * (3.0 - 2.0 * lo);
    let vibrato = if y <= 0.1 {
        0.0
    } else if y <= 0.5 {
        0.4 * (y - 0.1) / 0.4
    } else {
        0.4 + 0.6 * hi
    };
    let window = 0.6 + 0.45 * lo + 10.0 * hi;
    let sustain = 0.25 * (1.0 - lo).powi(2);
    (centre, vibrato, window, sustain)
}

/// The glitch past the middle, 0..1.
fn glitch_amount(glitch: f32) -> f32 {
    ((glitch.clamp(0.0, 1.0) - 0.5) / 0.5).max(0.0)
}

/// The formant factor (how much faster a grain is read) for `throat` and a shift of
/// `semitones`: 1 at the left, a 3% lift to the middle, then coupled to the shift and raised by up
/// to 0.4 octave.
pub fn formant_factor(throat: f32, semitones: f32) -> f32 {
    let x = throat.clamp(0.0, 1.0);
    let lift = 1.0 + 0.03 * (x / 0.5).min(1.0).powi(2);
    let k = ((x - 0.5) / 0.5).max(0.0);
    (lift * 2f32.powf(k * semitones / 12.0 + 0.4 * k)).clamp(PHI_MIN, PHI_MAX)
}

/// The scale tone nearest `m` (MIDI) in `root`/`mask` (no bits: every semitone).
pub fn nearest_tone(m: f32, root: u8, mask: u16) -> f32 {
    let mask = if mask & 0xfff == 0 { 0xfff } else { mask & 0xfff };
    let c = m.round() as i32;
    let mut best = c as f32;
    let mut dist = f32::INFINITY;
    for k in c - 7..=c + 7 {
        let pc = (k - i32::from(root % 12)).rem_euclid(12);
        if mask & (1 << pc) != 0 {
            let d = (m - k as f32).abs();
            if d < dist {
                dist = d;
                best = k as f32;
            }
        }
    }
    best
}

#[derive(Clone, Copy, Default)]
struct Mark {
    pos: i64,
    /// Period there, samples.
    t0: f32,
    /// Grain half-length, samples.
    ha: f32,
}

pub struct Tune {
    p: Params,
    sr: f32,
    ch: usize,
    /// Latency, samples.
    latency: usize,
    ha_max: usize,
    mask: usize,
    n: i64,
    inp: Vec<Vec<f32>>,
    mono: Vec<f32>,
    out: Vec<Vec<f32>>,
    wsum: Vec<f32>,
    // Detection.
    factor: usize,
    dec_lp: [Biquad; 2],
    dec: Vec<f32>,
    dec_pos: usize,
    dec_count: usize,
    hop: usize,
    w: usize,
    min_lag: usize,
    max_lag: usize,
    scratch: Vec<f32>,
    diff: Vec<f32>,
    // Pitch state.
    voiced: bool,
    misses: u32,
    period: f32,
    m_in: f32,
    m_slow: f32,
    target: Option<f32>,
    age: f32,
    corr: f32,
    /// The note centre's part of the correction (it glides at the retune speed).
    note_corr: f32,
    shift: f32,
    held: Option<f32>,
    step_end: f64,
    octave: f32,
    // Marks.
    marks: [Mark; MARKS],
    mark_head: usize,
    mark_count: usize,
    next_mark: i64,
    next_synth: f64,
    last_mark: Option<Mark>,
    repeats: u32,
    // Mixing.
    wet: f32,
    fade: f32,
    // Controls.
    speed: Smoother,
    strength: Smoother,
    throat: Smoother,
    glitch: Smoother,
    transport_key: Option<(u8, u16)>,
    quarters: f64,
    tempo: f64,
    rng: Rng,
}

impl Default for Tune {
    fn default() -> Self {
        Self::new()
    }
}

impl Tune {
    pub fn new() -> Self {
        let mut t = Tune {
            p: Params::new(&TUNE_PARAMS),
            sr: 48_000.0,
            ch: 0,
            latency: 0,
            ha_max: 1,
            mask: 0,
            n: 0,
            inp: Vec::new(),
            mono: Vec::new(),
            out: Vec::new(),
            wsum: Vec::new(),
            factor: 4,
            dec_lp: [Biquad::default(), Biquad::default()],
            dec: Vec::new(),
            dec_pos: 0,
            dec_count: 0,
            hop: 1,
            w: 1,
            min_lag: 2,
            max_lag: 2,
            scratch: Vec::new(),
            diff: Vec::new(),
            voiced: false,
            misses: 0,
            period: 0.0,
            m_in: 0.0,
            m_slow: 0.0,
            target: None,
            age: 0.0,
            corr: 0.0,
            note_corr: 0.0,
            shift: 0.0,
            held: None,
            step_end: 0.0,
            octave: 0.0,
            marks: [Mark::default(); MARKS],
            mark_head: 0,
            mark_count: 0,
            next_mark: 0,
            next_synth: 0.0,
            last_mark: None,
            repeats: 0,
            wet: 0.0,
            fade: 0.0,
            speed: Smoother::new(0.5),
            strength: Smoother::new(0.5),
            throat: Smoother::new(0.5),
            glitch: Smoother::new(0.5),
            transport_key: None,
            quarters: 0.0,
            tempo: 120.0,
            rng: Rng::new(0x7175_6e65),
        };
        t.update();
        t.speed.snap();
        t.strength.snap();
        t.throat.snap();
        t.glitch.snap();
        t
    }

    fn update(&mut self) {
        self.speed.set(self.p.v(0));
        self.strength.set(self.p.v(1));
        self.throat.set(self.p.v(2));
        self.glitch.set(self.p.v(3));
    }

    /// The key in use: the effect's own when `override` is on, else the project's.
    pub fn key(&self) -> (u8, u16) {
        if self.p.on(4) {
            let mask = self.p.v(6).round().clamp(0.0, 4095.0) as u16;
            (self.p.choice(5).min(11) as u8, mask)
        } else {
            self.transport_key.unwrap_or(DEFAULT_KEY)
        }
    }

    /// The latest pitches, for the host's trace.
    pub fn reading(&self) -> TuneReading {
        let (root, mask) = self.key();
        let on = self.voiced;
        TuneReading {
            input: on.then_some(self.m_in),
            output: on.then_some(self.m_in + self.shift),
            target: if on { self.target } else { None },
            root,
            mask,
        }
    }

    #[inline]
    fn at(&self, buf: &[f32], i: i64) -> f32 {
        buf.get((i as usize) & self.mask).copied().unwrap_or(0.0)
    }

    /// One YIN analysis of the newest decimated window; then the corrections move on.
    fn analyze(&mut self) {
        let len = self.w + self.max_lag + 1;
        let cap = self.dec.len();
        if cap == 0 {
            return;
        }
        for (k, s) in self.scratch.iter_mut().enumerate().take(len) {
            *s = self.dec.get((self.dec_pos + cap - len + k) % cap).copied().unwrap_or(0.0);
        }
        let win = self.scratch.get(..len).unwrap_or(&[]);
        let rms = (win.iter().map(|v| v * v).sum::<f32>() / len as f32).sqrt();
        let mut found = None;
        if rms > FLOOR {
            // Difference function and its cumulative mean normalisation.
            let mut run = 0.0f32;
            for tau in 1..=self.max_lag {
                let mut s = 0.0f32;
                for j in 0..self.w {
                    let e = win.get(j).copied().unwrap_or(0.0) - win.get(j + tau).copied().unwrap_or(0.0);
                    s += e * e;
                }
                run += s;
                if let Some(d) = self.diff.get_mut(tau) {
                    *d = if run > 0.0 { s * tau as f32 / run } else { 1.0 };
                }
            }
            let d = |t: usize| self.diff.get(t).copied().unwrap_or(1.0);
            let mut tau = self.min_lag;
            while tau < self.max_lag {
                if d(tau) < VOICED {
                    while tau < self.max_lag && d(tau + 1) < d(tau) {
                        tau += 1;
                    }
                    found = Some(tau);
                    break;
                }
                tau += 1;
            }
            if let Some(t) = found
                && self.refine(t).is_none()
            {
                found = None;
            }
        }
        let hop_s = (self.hop * self.factor) as f32 / self.sr;
        if found.is_some() {
            self.misses = 0;
            self.voiced = true;
        } else {
            self.misses += 1;
            if self.misses > HOLD_HOPS {
                self.voiced = false;
                self.target = None;
                self.held = None;
                self.corr = 0.0;
                self.note_corr = 0.0;
                self.shift = 0.0;
            }
        }
        if self.voiced && found.is_some() {
            self.steer(hop_s);
        } else if self.voiced {
            self.age += hop_s;
        }
        self.quarters += f64::from(hop_s) * self.tempo / 60.0;
    }

    /// The period at full rate near `tau` decimated samples: the difference function's minimum
    /// over the lags around it, interpolated. Sets `period` and `m_in`.
    fn refine(&mut self, tau: usize) -> Option<f32> {
        let f = self.factor as i64;
        let centre = (tau * self.factor) as i64;
        let wf = (self.w * self.factor).min(512) as i64;
        let end = self.n;
        let d = |lag: i64| -> f32 {
            let mut s = 0.0f32;
            for j in 0..wf {
                let i = end - wf + j;
                let e = self.at(&self.mono, i) - self.at(&self.mono, i - lag);
                s += e * e;
            }
            s
        };
        let lo = (centre - f).max(2);
        let hi = centre + f;
        let mut best = (lo, f32::INFINITY);
        for lag in lo..=hi {
            let v = d(lag);
            if v < best.1 {
                best = (lag, v);
            }
        }
        let (l, b) = best;
        let (a, c) = (d(l - 1), d(l + 1));
        let den = a - 2.0 * b + c;
        let off = if den.abs() > 1e-12 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let period = l as f32 + off;
        if period.is_nan() || period <= 1.0 {
            return None;
        }
        let hz = self.sr / period;
        if !(MIN_HZ * 0.9..=MAX_HZ * 1.1).contains(&hz) {
            return None;
        }
        self.period = period;
        self.m_in = 69.0 + 12.0 * (hz / 440.0).log2();
        Some(period)
    }

    /// Moves the correction on by `dt` seconds from the newest detected pitch.
    fn steer(&mut self, dt: f32) {
        let (root, mask) = self.key();
        let g = glitch_amount(self.glitch.value());
        let (centre, vibrato, window, sustain) = strength_curve(self.strength.value());
        let m = self.m_in;
        // The note's centre: a 150 ms average of the pitch (vibrato and scoops ride on it), which
        // a jump of more than a semitone (a new note) resets. Targets are chosen on it.
        if self.target.is_none() || (m - self.m_slow).abs() > 1.0 {
            self.m_slow = m;
        } else {
            self.m_slow += (m - self.m_slow) * (1.0 - (-dt / 0.15).exp());
        }
        let centre_m = self.m_slow;
        let best = nearest_tone(centre_m, root, mask);
        let hyst = 0.2 * (1.0 - g);
        // A note's first 150 ms may still change its mind freely (its centre is still forming).
        let hyst = if self.age < 0.15 { 0.0 } else { hyst };
        let change = match self.target {
            None => true,
            Some(t) => t != best && (centre_m - t).abs() > (centre_m - best).abs() + hyst,
        };
        if change {
            // A new note restarts its clock; a first-moment change of mind does not.
            if self.age >= 0.15 || self.target.is_none() {
                self.age = 0.0;
            }
            self.target = Some(best);
        }
        let t = self.target.unwrap_or(best);
        let fast = m - centre_m;
        let err = centre_m - t;
        let gate = ((window - err.abs()) / 0.15).clamp(0.0, 1.0);
        let held = if sustain <= 0.0 { 1.0 } else { (self.age / sustain).min(1.0) };
        // The note's correction glides at the retune speed; the vibrato's is applied as it comes
        // (smoothing it would lag the vibrato and deepen it).
        let aim = held * gate * centre * err;
        let tau = retune_ms(self.speed.value()) * (1.0 - g) * 0.001;
        let k = if tau <= 1e-4 { 1.0 } else { 1.0 - (-dt / tau).exp() };
        self.note_corr += (aim - self.note_corr) * k;
        self.corr = self.note_corr + held * gate * vibrato * fast;
        let mut out = m - self.corr;
        // Glitch: the sung pitch held in steps of a sixteenth (a thirty-second at the top),
        // jumping octaves now and then.
        if g > 0.15 {
            let step = if g < 0.7 { 0.25 } else { 0.125 };
            if self.held.is_none() || self.quarters >= self.step_end {
                let p_oct = ((g - 0.5) * 1.2).clamp(0.0, 0.6);
                let r = self.rng.bipolar();
                self.octave = if r.abs() < p_oct { 12f32.copysign(r) } else { 0.0 };
                // Held steps land on scale tones.
                self.held = Some(nearest_tone(out, root, mask) + self.octave);
                self.step_end = ((self.quarters / step).floor() + 1.0) * step;
            }
            out = self.held.unwrap_or(out);
        } else {
            self.held = None;
        }
        self.shift = (out - m).clamp(-24.0, 24.0);
        self.age += dt;
    }

    fn place_mark(&mut self, n: i64) {
        let t0 = if self.voiced && self.period > 1.0 { self.period } else { self.sr * 0.005 };
        let ha = t0.min(self.ha_max as f32);
        let pred = self.next_mark;
        let mut c = pred;
        if self.voiced {
            let r = ((t0 * 0.3) as i64).min(n - pred).max(0);
            let mut best = f32::NEG_INFINITY;
            for i in pred - r..=pred + r {
                let v = self.at(&self.mono, i);
                if v > best {
                    best = v;
                    c = i;
                }
            }
        }
        let slot = (self.mark_head + self.mark_count) % MARKS;
        if let Some(m) = self.marks.get_mut(slot) {
            *m = Mark { pos: c, t0, ha };
        }
        if self.mark_count == MARKS {
            self.mark_head = (self.mark_head + 1) % MARKS;
        } else {
            self.mark_count += 1;
        }
        self.next_mark = c + (t0.round() as i64).max(1);
    }

    fn nearest_mark(&self, s: i64) -> Option<Mark> {
        (0..self.mark_count).filter_map(|k| self.marks.get((self.mark_head + k) % MARKS)).min_by_key(|m| (m.pos - s).abs()).copied()
    }

    /// Adds the grain for the synthesis mark at `next_synth` and moves on a corrected period.
    fn place_grain(&mut self) {
        let s = self.next_synth.round() as i64;
        let g = glitch_amount(self.glitch.value());
        let mark = match (self.last_mark, self.repeats) {
            (Some(m), r) if r > 0 => {
                self.repeats -= 1;
                Some(m)
            }
            _ => {
                let m = self.nearest_mark(s);
                self.last_mark = m;
                self.repeats = (3.0 * g * g * g) as u32;
                m
            }
        };
        let Some(mark) = mark else {
            self.next_synth += f64::from(self.sr * 0.005);
            return;
        };
        let ratio = 2f32.powf(self.shift / 12.0);
        let phi = formant_factor(self.throat.value(), self.shift);
        let ha = mark.ha * (1.0 - 0.6 * g * g);
        let hs = ((ha / phi).round() as i64).clamp(2, (self.ha_max as f32 / PHI_MIN).ceil() as i64);
        let norm = std::f32::consts::PI / (hs + 1) as f32;
        let mask = self.mask;
        for j in -hs..=hs {
            let w = 0.5 + 0.5 * (j as f32 * norm).cos();
            let src = mark.pos as f32 + j as f32 * phi;
            let i0 = src.floor();
            let fr = src - i0;
            let i0 = i0 as i64;
            let at = ((s + j) as usize) & mask;
            for (inp, out) in self.inp.iter().zip(self.out.iter_mut()) {
                let a = inp.get((i0 as usize) & mask).copied().unwrap_or(0.0);
                let b = inp.get(((i0 + 1) as usize) & mask).copied().unwrap_or(0.0);
                if let Some(o) = out.get_mut(at) {
                    *o += w * (a + (b - a) * fr);
                }
            }
            if let Some(v) = self.wsum.get_mut(at) {
                *v += w;
            }
        }
        self.next_synth += f64::from((mark.t0 / ratio).max(2.0));
    }
}

impl Plugin for Tune {
    param_plumbing!(TUNE_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.ha_max = ((GRAIN_HALF_MS * 0.001 * self.sr).round() as usize).max(2);
        let hs_max = (self.ha_max as f32 / PHI_MIN).ceil() as usize;
        self.latency = self.ha_max + hs_max + 2;
        let t0_max = (self.sr / MIN_HZ).ceil() as usize;
        let ring = (self.latency + 2 * t0_max + 2 * self.ha_max + 4096).next_power_of_two();
        self.mask = ring - 1;
        self.inp = vec![vec![0.0; ring]; self.ch];
        self.out = vec![vec![0.0; ring]; self.ch];
        self.mono = vec![0.0; ring];
        self.wsum = vec![0.0; ring];
        self.factor = ((self.sr / DETECT_RATE).floor() as usize).max(1);
        let dec_rate = self.sr / self.factor as f32;
        let lp = Biquad::design(FilterType::LowPass, dec_rate * 0.4, std::f32::consts::FRAC_1_SQRT_2, 0.0, self.sr);
        self.dec_lp = [lp, lp];
        self.max_lag = (dec_rate / MIN_HZ).ceil() as usize;
        self.min_lag = ((dec_rate / MAX_HZ).floor() as usize).max(2);
        self.w = self.max_lag;
        self.hop = ((dec_rate * 0.005).round() as usize).max(1);
        let len = self.w + self.max_lag + 1;
        self.dec = vec![0.0; len + self.hop + 1];
        self.scratch = vec![0.0; len];
        self.diff = vec![1.0; self.max_lag + 2];
        let k = FADE_MS;
        self.fade = 1.0 - time_coef(k, self.sr);
        for s in [&mut self.speed, &mut self.strength, &mut self.throat, &mut self.glitch] {
            s.set_time(30.0, self.sr);
        }
        self.reset();
    }

    fn reset(&mut self) {
        for b in self.inp.iter_mut().chain(self.out.iter_mut()) {
            b.iter_mut().for_each(|v| *v = 0.0);
        }
        self.mono.iter_mut().for_each(|v| *v = 0.0);
        self.wsum.iter_mut().for_each(|v| *v = 0.0);
        self.dec.iter_mut().for_each(|v| *v = 0.0);
        self.dec_lp.iter_mut().for_each(Biquad::reset);
        self.dec_pos = 0;
        self.dec_count = 0;
        self.n = 0;
        self.voiced = false;
        self.misses = HOLD_HOPS + 1;
        self.period = 0.0;
        self.target = None;
        self.age = 0.0;
        self.corr = 0.0;
        self.note_corr = 0.0;
        self.shift = 0.0;
        self.held = None;
        self.octave = 0.0;
        self.mark_head = 0;
        self.mark_count = 0;
        self.next_mark = 0;
        self.next_synth = 0.0;
        self.last_mark = None;
        self.repeats = 0;
        self.wet = 0.0;
        self.rng = Rng::new(0x7175_6e65);
        for s in [&mut self.speed, &mut self.strength, &mut self.throat, &mut self.glitch] {
            s.snap();
        }
    }

    fn set_transport(&mut self, t: &Transport) {
        self.transport_key = t.key;
        if t.tempo.is_finite() && t.tempo > 1.0 {
            self.tempo = t.tempo;
        }
        if t.playing && t.quarters.is_finite() {
            self.quarters = t.quarters;
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.inp.len().min(io.len());
        let frames = frames_in(io, frames, ch);
        if ch == 0 {
            return;
        }
        for s in [&mut self.speed, &mut self.strength, &mut self.throat, &mut self.glitch] {
            s.advance(frames);
        }
        let inv = 1.0 / ch as f32;
        let mask = self.mask;
        let ha_max = self.ha_max as i64;
        for k in 0..frames {
            let n = self.n;
            let at = (n as usize) & mask;
            let mut mono = 0.0f32;
            for (c, inp) in self.inp.iter_mut().enumerate().take(ch) {
                let x = io.get(c).and_then(|b| b.get(k)).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
                if let Some(v) = inp.get_mut(at) {
                    *v = x;
                }
                mono += x;
            }
            mono *= inv;
            if let Some(v) = self.mono.get_mut(at) {
                *v = mono;
            }
            // Detection.
            let [a, b] = &mut self.dec_lp;
            let y = b.process_sample(a.process_sample(mono));
            if (n as usize).is_multiple_of(self.factor) {
                let cap = self.dec.len().max(1);
                if let Some(v) = self.dec.get_mut(self.dec_pos) {
                    *v = y;
                }
                self.dec_pos = (self.dec_pos + 1) % cap;
                self.dec_count += 1;
                if self.dec_count.is_multiple_of(self.hop) {
                    self.analyze();
                }
            }
            // Marks and grains, while the voice (or its fade) is heard.
            let active = self.voiced || self.wet > 0.0;
            if active {
                // A mark is placed once its grain's input has arrived.
                while self.next_mark + ha_max.min(self.next_period()) <= n {
                    self.place_mark(n);
                }
                // Fell behind (the voice just came): start where a grain still lands ahead of
                // the output.
                if self.next_synth < (n - ha_max - 1) as f64 {
                    self.next_synth = (n - ha_max) as f64;
                }
                while self.next_synth <= (n - ha_max) as f64 {
                    self.place_grain();
                }
            } else {
                self.next_mark = n - ha_max;
                self.mark_count = 0;
                self.last_mark = None;
            }
            // Output.
            let target = if self.voiced { 1.0 } else { 0.0 };
            self.wet += (target - self.wet) * self.fade;
            if self.wet < 1e-4 && target == 0.0 {
                self.wet = 0.0;
            }
            let m = n - self.latency as i64;
            let o = (m as usize) & mask;
            let ws = self.wsum.get(o).copied().unwrap_or(0.0);
            for (c, (inp, out)) in self.inp.iter().zip(self.out.iter_mut()).enumerate().take(ch) {
                let dry = if m >= 0 { inp.get(o).copied().unwrap_or(0.0) } else { 0.0 };
                let acc = out.get(o).copied().unwrap_or(0.0);
                let y = if self.wet > 0.0 {
                    // Overlap normalised; where the grains thin out (short grains, low voices)
                    // the dry signal fills in, all of it where none reach.
                    let wet = if ws >= 0.5 { acc / ws } else { acc / 0.5 + (1.0 - ws / 0.5) * dry };
                    dry + self.wet * (wet - dry)
                } else {
                    dry
                };
                if let Some(v) = out.get_mut(o) {
                    *v = 0.0;
                }
                if let Some(v) = io.get_mut(c).and_then(|b| b.get_mut(k)) {
                    *v = y;
                }
            }
            if let Some(v) = self.wsum.get_mut(o) {
                *v = 0.0;
            }
            self.n += 1;
        }
    }

    fn latency(&self) -> usize {
        self.latency
    }

    fn tune_reading(&self) -> Option<TuneReading> {
        Some(self.reading())
    }
}

impl Tune {
    /// The period of the next mark, samples (5 ms while unvoiced).
    fn next_period(&self) -> i64 {
        let t0 = if self.voiced && self.period > 1.0 { self.period } else { self.sr * 0.005 };
        t0.ceil() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch_detect::yin;
    use crate::util::Rng;

    const SR: f32 = 48_000.0;
    const MAJOR: u16 = 0b101010110101;

    fn tune(speed: f32, strength: f32, throat: f32, glitch: f32, ch: usize) -> Tune {
        let mut t = Tune::new();
        for (id, v) in [("speed", speed), ("strength", strength), ("throat", throat), ("glitch", glitch)] {
            t.set_param(id, v);
        }
        t.prepare(SR, 512, ch);
        t.set_transport(&Transport { tempo: 120.0, key: Some((0, MAJOR)), ..Transport::default() });
        t
    }

    fn run(t: &mut Tune, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let len = input.first().map_or(0, Vec::len);
        let mut out = input.to_vec();
        let mut at = 0;
        while at < len {
            let n = (len - at).min(512);
            let mut io: Vec<Vec<f32>> = out.iter().map(|c| c[at..at + n].to_vec()).collect();
            t.process(&mut io, n);
            for (o, c) in out.iter_mut().zip(&io) {
                o[at..at + n].copy_from_slice(c);
            }
            at += n;
        }
        out
    }

    /// A sung vowel ("ah": formants at 700, 1220 and 2600 Hz) on the pitch curve `midi(t)`:
    /// harmonics up to 6 kHz falling 6 dB an octave, weighted by the formant envelope.
    fn sung(secs: f32, midi: impl Fn(f32) -> f32) -> Vec<f32> {
        let n = (SR * secs) as usize;
        let env = |f: f32| {
            [(700.0f32, 110.0f32, 1.0f32), (1220.0, 120.0, 0.6), (2600.0, 160.0, 0.25)]
                .iter()
                .map(|(c, b, a)| a / (1.0 + ((f - c) / b).powi(2)))
                .sum::<f32>()
                + 0.03
        };
        let mut phase = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let f0 = 440.0 * 2f32.powf((midi(t) - 69.0) / 12.0);
                phase += f64::from(f0 / SR);
                let mut s = 0.0f32;
                let mut k = 1;
                while k as f32 * f0 < 6_000.0 {
                    s += env(k as f32 * f0) / k as f32 * (std::f64::consts::TAU * phase * k as f64).sin() as f32;
                    k += 1;
                }
                0.3 * s
            })
            .collect()
    }

    /// Pitch (MIDI) every 5 ms of `x`, from a 40 ms window starting there.
    fn track(x: &[f32]) -> Vec<Option<f32>> {
        let win = (SR * 0.04) as usize;
        let hop = (SR * 0.005) as usize;
        (0..x.len().saturating_sub(win) / hop)
            .map(|k| {
                let f = &x[k * hop..k * hop + win];
                let rms = (f.iter().map(|v| v * v).sum::<f32>() / win as f32).sqrt();
                (rms > 0.01).then(|| yin(f, SR, 60.0, 1200.0, 0.15)).flatten().map(|hz| 69.0 + 12.0 * (hz / 440.0).log2())
            })
            .collect()
    }

    /// The output's pitch track aligned with the input's (the latency taken off).
    fn tracks(t: &Tune, input: &[f32], output: &[f32]) -> (Vec<Option<f32>>, Vec<Option<f32>>) {
        let lat = t.latency();
        (track(&input[..input.len() - lat]), track(&output[lat..]))
    }

    fn cents(v: f32) -> f32 {
        v * 100.0
    }

    /// Mean and standard deviation of the frames from `from` on (5 ms each) that both tracks have.
    fn pairs(a: &[Option<f32>], b: &[Option<f32>], from: usize) -> Vec<(f32, f32)> {
        a.iter().zip(b).skip(from).filter_map(|(x, y)| Some(((*x)?, (*y)?))).collect()
    }

    fn std(v: &[f32]) -> f32 {
        let m = v.iter().sum::<f32>() / v.len().max(1) as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    fn median(mut v: Vec<f32>) -> f32 {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f32::NAN)
    }

    /// E3 40 cents sharp with a 5.5 Hz vibrato of ±40 cents.
    fn off_note(t: f32) -> f32 {
        52.4 + 0.4 * (std::f32::consts::TAU * 5.5 * t).sin()
    }

    #[test]
    fn the_curves_hold_their_anchors() {
        assert!((retune_ms(0.0) - 400.0).abs() < 1e-3 && (retune_ms(0.5) - 30.0).abs() < 1e-3 && retune_ms(1.0) == 0.0);
        let (c, v, _, s) = strength_curve(0.0);
        assert!(c > 0.0 && v == 0.0 && s > 0.0, "subtle, never off");
        let (c, v, w, s) = strength_curve(0.5);
        assert!((c - 1.0).abs() < 1e-6 && (v - 0.4).abs() < 1e-6 && w > 1.0 && s == 0.0);
        assert_eq!(strength_curve(1.0).1, 1.0);
        assert_eq!(formant_factor(0.0, 3.0), 1.0);
        assert!((formant_factor(0.5, 3.0) - 1.03).abs() < 1e-6);
        assert!(formant_factor(1.0, 1.0) > 1.25);
        assert_eq!(nearest_tone(52.4, 0, MAJOR), 52.0);
        assert_eq!(nearest_tone(61.4, 0, MAJOR), 62.0);
        assert_eq!(nearest_tone(61.4, 1, MAJOR), 61.0);
    }

    #[test]
    fn bottom_left_nudges_gently_and_keeps_the_vibrato() {
        let x = sung(2.0, off_note);
        let mut t = tune(0.0, 0.0, 0.0, 0.0, 1);
        let y = run(&mut t, std::slice::from_ref(&x));
        let (a, b) = tracks(&t, &x, &y[0]);
        let p = pairs(&a, &b, 20);
        assert!(p.len() > 250, "voiced frames: {}", p.len());
        let dev = p.iter().map(|(i, o)| cents((o - i).abs())).sum::<f32>() / p.len() as f32;
        let vin = std(&p.iter().map(|q| q.0).collect::<Vec<_>>());
        let vout = std(&p.iter().map(|q| q.1).collect::<Vec<_>>());
        let late = median(pairs(&a, &b, 300).iter().map(|(i, o)| cents(o - i)).collect());
        eprintln!("bottom-left: mean deviation {dev:.1} cents, vibrato kept {:.0}%, pull after 1.5 s {late:.1} cents", vout / vin * 100.0);
        assert!(dev < 15.0, "{dev}");
        assert!(vout / vin > 0.85, "{vin} {vout}");
        assert!(late < -2.0, "a nudge towards e3 ({late})");
    }

    #[test]
    fn the_centre_tunes_the_note_and_softens_the_vibrato() {
        let x = sung(2.0, off_note);
        let mut t = tune(0.5, 0.5, 0.5, 0.5, 1);
        let y = run(&mut t, std::slice::from_ref(&x));
        let (a, b) = tracks(&t, &x, &y[0]);
        let p = pairs(&a, &b, 60);
        let centre = b.iter().skip(60).flatten().sum::<f32>() / b.iter().skip(60).flatten().count() as f32;
        let vin = std(&p.iter().map(|q| q.0).collect::<Vec<_>>());
        let vout = std(&p.iter().map(|q| q.1).collect::<Vec<_>>());
        // When the note's centre is within 5 cents of e3.
        let settle = b.iter().position(|v| v.is_some_and(|v| (v - 52.0).abs() < 0.3)).map(|k| k as f32 * 5.0);
        eprintln!(
            "centre: note centre {:+.1} cents off e3 (input +40), vibrato {:.0}% of the input's, near e3 after {settle:?} ms",
            cents(centre - 52.0),
            vout / vin * 100.0
        );
        assert!(cents(centre - 52.0).abs() < 5.0, "{centre}");
        assert!((0.4..0.8).contains(&(vout / vin)), "{vin} {vout}");
    }

    #[test]
    fn top_right_snaps_hard_onto_scale_tones() {
        // E3 +40 cents with vibrato, then a scoop up to G3 -35 cents.
        let x = sung(2.0, |t| {
            if t < 1.0 { off_note(t) } else { 54.0 + 0.65 * (1.0 - (-(t - 1.0) * 12.0).exp()) + 0.3 * (std::f32::consts::TAU * 5.5 * t).sin() }
        });
        let mut t = tune(1.0, 1.0, 0.5, 0.5, 1);
        let y = run(&mut t, std::slice::from_ref(&x));
        let (_, b) = tracks(&t, &x, &y[0]);
        for (from, to, tone) in [(40usize, 190usize, 52.0f32), (250, 380, 55.0)] {
            let v: Vec<f32> = b[from..to].iter().flatten().copied().collect();
            let dev = std(&v);
            let m = median(v.clone());
            eprintln!("top-right: {tone} held at {:+.1} cents, wobble {:.1} cents", cents(m - tone), cents(dev));
            assert!(v.len() > (to - from) * 8 / 10);
            assert!(cents(m - tone).abs() < 5.0 && cents(dev) < 4.0, "{m} {dev}");
        }
    }

    #[test]
    fn glitch_at_the_top_steps_and_jumps_octaves() {
        // A slow glide over an octave: clean tracking follows it, the glitch holds scale tones.
        let x = sung(3.0, |t| 48.0 + 4.0 * t);
        let mut t = tune(1.0, 1.0, 1.0, 1.0, 1);
        let y = run(&mut t, std::slice::from_ref(&x));
        assert!(y[0].iter().all(|v| v.is_finite()));
        let (_, b) = tracks(&t, &x, &y[0]);
        let v: Vec<f32> = b.iter().flatten().copied().collect();
        let on_tones = v.iter().filter(|p| (*p - nearest_tone(**p, 0, MAJOR)).abs() < 0.15).count();
        let jumps = v.windows(2).filter(|w| (w[1] - w[0]).abs() > 9.0).count();
        eprintln!("glitch: {} of {} frames on scale tones, {jumps} octave-size jumps", on_tones, v.len());
        assert!(on_tones * 10 > v.len() * 6, "{on_tones} of {}", v.len());
        assert!(jumps >= 2);
    }

    /// Where the formants sit, as one number: the level (dB) through a band-pass around
    /// 1.7 kHz over the level through one around 650 Hz. Pitch hardly moves it; formants
    /// moving up raise it.
    fn formant_tilt(x: &[f32]) -> f32 {
        let level = |hz: f32| {
            let mut f = crate::biquad::Biquad::design(crate::biquad::FilterType::BandPass, hz, 1.0, 0.0, SR);
            (x.iter().map(|v| f.process_sample(*v).powi(2)).sum::<f32>() / x.len() as f32).sqrt()
        };
        crate::gain_to_db(level(1_700.0) / level(650.0))
    }

    #[test]
    fn the_throat_keeps_then_moves_the_formants() {
        // F#3 (not in C major) goes a semitone, to F3 or G3.
        let x = sung(1.5, |_| 54.0);
        let before = formant_tilt(&x[36_000..72_000]);
        let mut after = Vec::new();
        for throat in [0.0, 0.5, 1.0] {
            let mut t = tune(1.0, 1.0, throat, 0.0, 1);
            let y = run(&mut t, std::slice::from_ref(&x));
            let tilt = formant_tilt(&y[0][36_000..72_000]);
            eprintln!("throat {throat}: formant tilt {tilt:+.1} db (input {before:+.1}), sung {:?}", t.reading().output);
            after.push(tilt);
        }
        assert!((after[0] - before).abs() < 1.5, "kept: {after:?} of {before}");
        assert!((after[1] - before).abs() < 2.5, "a slight sheen at most: {after:?} of {before}");
        // The vowel's envelope a third and more higher reads about 4 db brighter (worked out
        // from the test vowel: 1.3 times up gives +3 db, 1.45 times +5).
        assert!(after[2] - after[0] > 4.0, "moved: {after:?} of {before}");
    }

    #[test]
    fn noise_and_silence_pass_unchanged() {
        let mut r = Rng::new(9);
        let noise: Vec<f32> = (0..48_000).map(|_| r.bipolar() * 0.1).collect();
        for x in [noise, vec![0.0; 48_000]] {
            let mut t = tune(0.5, 0.5, 0.5, 0.5, 1);
            let lat = t.latency();
            let y = run(&mut t, std::slice::from_ref(&x));
            let err = (lat..x.len()).map(|i| (y[0][i] - x[i - lat]).abs()).fold(0.0f32, f32::max);
            assert_eq!(err, 0.0, "the dry signal, delayed");
        }
    }

    #[test]
    fn the_reported_latency_is_the_measured_one() {
        for sr in [44_100.0, 48_000.0, 96_000.0] {
            let mut t = Tune::new();
            t.prepare(sr, 512, 2);
            let mut x = vec![0.0f32; 8_192];
            x[100] = 0.5;
            let y = run(&mut t, &[x.clone(), x]);
            let at = y[0].iter().position(|v| *v != 0.0).unwrap_or(0);
            assert_eq!(at - 100, t.latency(), "{sr}");
            eprintln!("latency at {sr}: {} samples, {:.1} ms", t.latency(), t.latency() as f32 / sr * 1000.0);
        }
    }

    /// The largest jump of the output's slope (second difference) in `range`.
    fn roughness(x: &[f32], range: std::ops::Range<usize>) -> f32 {
        range.filter(|i| *i >= 2 && *i < x.len()).map(|i| (x[i] - 2.0 * x[i - 1] + x[i - 2]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn no_clicks_where_the_voice_starts_stops_or_the_controls_jump() {
        // Vowel, a breath of noise, vowel again.
        let v = sung(0.6, off_note);
        let mut r = Rng::new(4);
        let mut x = v.clone();
        x.extend((0..14_400).map(|_| r.bipolar() * 0.05));
        x.extend(v.iter());
        let mut t = tune(1.0, 1.0, 0.5, 0.5, 1);
        let lat = t.latency();
        let y = run(&mut t, std::slice::from_ref(&x));
        let base = roughness(&x, 0..x.len());
        for edge in [28_800usize, 43_200] {
            let rough = roughness(&y[0], edge + lat - 2_400..edge + lat + 2_400);
            assert!(rough < base * 1.5, "at {edge}: {rough} vs {base}");
        }
        // The controls thrown from one corner to the other mid-note.
        let x = sung(1.0, off_note);
        let mut t = tune(0.0, 0.0, 0.0, 0.0, 1);
        let mut out = Vec::new();
        for (k, blk) in x.chunks(512).enumerate() {
            if k == 40 {
                for id in ["speed", "strength", "throat"] {
                    t.set_param(id, 1.0);
                }
            }
            let mut io = vec![blk.to_vec()];
            t.process(&mut io, blk.len());
            out.extend_from_slice(&io[0]);
        }
        // The jump against the output's own steady states either side (a brighter voice has
        // steeper slopes anyway).
        let rough = roughness(&out, 40 * 512..60 * 512);
        let steady = roughness(&out, 10 * 512..38 * 512).max(roughness(&out, 64 * 512..90 * 512));
        assert!(rough < steady * 1.5, "{rough} against {steady}");
    }

    #[test]
    fn the_key_follows_the_project_and_the_override_wins() {
        let x = sung(1.2, |_| 61.4);
        let sing = |key: Option<(u8, u16)>, own: Option<(usize, u16)>| {
            let mut t = tune(1.0, 1.0, 0.5, 0.0, 1);
            if let Some((root, mask)) = own {
                t.set_param("override", 1.0);
                t.set_param("key", root as f32);
                t.set_param("scale", f32::from(mask));
            }
            t.set_transport(&Transport { tempo: 120.0, key, ..Transport::default() });
            let y = run(&mut t, std::slice::from_ref(&x));
            let (_, b) = tracks(&t, &x, &y[0]);
            median(b.iter().skip(80).flatten().copied().collect())
        };
        let c_major = sing(Some((0, MAJOR)), None);
        let cs_major = sing(Some((1, MAJOR)), None);
        // Whole tone on D flat: C# D# F G A B.
        let own = sing(Some((0, MAJOR)), Some((1, 0b010101010101)));
        // Pelog on C (C C# D# G G#): an odd five-note scale.
        let pelog = sing(Some((0, MAJOR)), Some((0, 0b000110001011)));
        let none = sing(None, None);
        eprintln!(
            "61.4 sings {c_major:.2} in c major, {cs_major:.2} in c# major, {own:.2} on its own whole tone, {pelog:.2} in pelog, {none:.2} with no key"
        );
        assert!((c_major - 62.0).abs() < 0.05);
        assert!((cs_major - 61.0).abs() < 0.05);
        assert!((own - 61.0).abs() < 0.05);
        assert!((pelog - 61.0).abs() < 0.05);
        assert!((none - 62.0).abs() < 0.05, "c minor has d");
    }

    #[test]
    fn stereo_gets_the_same_shift_on_both_sides() {
        let l = sung(1.0, off_note);
        let r: Vec<f32> = l.iter().map(|v| v * 0.5).collect();
        let mut t = tune(0.5, 0.5, 0.5, 0.5, 2);
        let y = run(&mut t, &[l, r]);
        let err = y[0].iter().zip(&y[1]).map(|(a, b)| (a * 0.5 - b).abs()).fold(0.0f32, f32::max);
        assert!(err < 1e-6, "{err}");
    }

    /// CPU per instance, stereo at 48 kHz (run with --release --ignored --nocapture).
    #[test]
    #[ignore]
    fn cost() {
        let x = sung(10.0, off_note);
        let mut t = tune(0.5, 0.5, 0.5, 0.5, 2);
        let start = std::time::Instant::now();
        let _ = run(&mut t, &[x.clone(), x]);
        let secs = start.elapsed().as_secs_f64();
        eprintln!("10 s of stereo singing in {:.1} ms: {:.2}% of one core", secs * 1000.0, secs / 10.0 * 100.0);
    }
}
