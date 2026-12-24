//! Premium's three band compressor.
//!
//! **The split.** Two crossovers (`split_lo`, `split_hi`, as travel over tg-basics' 20 Hz … 20
//! kHz) cut the mix into low, mid and high: fourth-order Linkwitz-Riley (two Butterworth sections
//! each way), the low band passed through the upper crossover's allpass so the three sum to the
//! mix again (flat, its phase turned as one allpass would). The lower crossover stays within
//! [`SPLIT_LO`], the upper within [`SPLIT_HI`] and at least [`MIN_OCTAVES`] above the lower one
//! ([`splits`]).
//!
//! **A band's compressor** (linked, feed-forward, peak) is tg-basics' on its band: `character`
//! (0 gentle … 1 hard: ratio, attack, release and knee as [`character`] gives them, the low
//! band's times twice as long and the high band's half as long as the mid's, see [`TIME_SCALE`])
//! and `amount` (0 off … 1: the threshold from 0 down to -[`MAX_THRESHOLD`] dBFS). The gain is
//! read [`LOOKAHEAD_MS`] ahead of the audio it is applied to. **Its level is kept**: the band's
//! energy before and after the compressor is followed over [`LEVEL_MS`] and the difference
//! given back (never more than the compressor could take from a full-scale signal), so a band
//! pushed harder gets denser, not quieter, and the balance between the bands stays the
//! equalizer's.
//!
//! With every band off the split is skipped: the mix passes bit for bit, delayed by the
//! lookahead (the latency is the same either way). Coming in, the split is crossfaded with the
//! delayed mix.

use crate::biquad::{Biquad, Coeffs, FilterType};
use crate::plugins::basics::{self, FADE_MS, Fade, band_hz, band_travel, reduction};
use crate::util::{DelayLine, Smoother, flush, ms_to_samples, time_coef};
use crate::{MIN_DB, gain_to_db};

/// The bands: low, mid, high.
pub const BANDS: usize = 3;
/// How far ahead of the audio a band's gain is read, ms.
pub const LOOKAHEAD_MS: f32 = 2.0;
/// Where the lower and the upper crossover may be, Hz.
pub const SPLIT_LO: (f32, f32) = (60.0, 2_000.0);
pub const SPLIT_HI: (f32, f32) = (400.0, 12_000.0);
/// The least room between the two, octaves.
pub const MIN_OCTAVES: f32 = 1.5;
/// The deepest threshold, dBFS.
pub const MAX_THRESHOLD: f32 = 48.0;
/// Each band's attack and release against tg-basics' (the lows move slower, the highs faster).
pub const TIME_SCALE: [f32; BANDS] = [2.0, 1.0, 0.5];
/// The window a band's level is kept over, ms.
pub const LEVEL_MS: f32 = 1_000.0;

/// The crossovers (Hz) for their travels, kept in their ranges and apart.
pub fn splits(lo: f32, hi: f32) -> (f32, f32) {
    let lo = band_hz(lo).clamp(SPLIT_LO.0, SPLIT_LO.1);
    let hi = band_hz(hi).clamp(SPLIT_HI.0, SPLIT_HI.1).max(lo * 2f32.powf(MIN_OCTAVES));
    (lo, hi)
}

/// The travel crossover `k` (0 lower, 1 upper) may have while the other one is at travel
/// `other`: its own range, less the room the other one keeps.
pub fn split_range(k: usize, other: f32) -> (f32, f32) {
    let room = 2f32.powf(MIN_OCTAVES);
    if k == 0 {
        let hi = band_hz(other).clamp(SPLIT_HI.0, SPLIT_HI.1);
        (band_travel(SPLIT_LO.0), band_travel(SPLIT_LO.1.min(hi / room)))
    } else {
        let lo = band_hz(other).clamp(SPLIT_LO.0, SPLIT_LO.1);
        (band_travel(SPLIT_HI.0.max(lo * room)), band_travel(SPLIT_HI.1))
    }
}

/// Band `band`'s compressor for character `x`: ratio, attack (ms), release (ms), knee (dB).
pub fn character(x: f32, band: usize) -> (f32, f32, f32, f32) {
    let (ratio, att, rel, knee) = basics::character(x);
    let k = TIME_SCALE.get(band).copied().unwrap_or(1.0);
    (ratio, att * k, rel * k, knee)
}

/// The threshold (dBFS) for amount `y`.
pub fn threshold(y: f32) -> f32 {
    -MAX_THRESHOLD * y.clamp(0.0, 1.0)
}

/// What the bands show: each one's reduction now (dB, positive), its level going in (dBFS, its
/// compressor's envelope; [`MIN_DB`] while it is off) and the level given back (dB).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandsReading {
    pub gr_db: [f32; BANDS],
    pub level_db: [f32; BANDS],
    pub makeup_db: [f32; BANDS],
}

impl Default for BandsReading {
    fn default() -> Self {
        BandsReading { gr_db: [0.0; BANDS], level_db: [MIN_DB; BANDS], makeup_db: [0.0; BANDS] }
    }
}

/// One channel's crossover filters.
#[derive(Clone, Copy, Default)]
struct Split {
    lp1: [Biquad; 2],
    hp1: [Biquad; 2],
    lp2: [Biquad; 2],
    hp2: [Biquad; 2],
    ap: Biquad,
}

impl Split {
    fn set(&mut self, c: &Designed) {
        for f in &mut self.lp1 {
            f.coeffs = c.lp1;
        }
        for f in &mut self.hp1 {
            f.coeffs = c.hp1;
        }
        for f in &mut self.lp2 {
            f.coeffs = c.lp2;
        }
        for f in &mut self.hp2 {
            f.coeffs = c.hp2;
        }
        self.ap.coeffs = c.ap;
    }

    fn reset(&mut self) {
        self.lp1.iter_mut().chain(&mut self.hp1).chain(&mut self.lp2).chain(&mut self.hp2).for_each(Biquad::reset);
        self.ap.reset();
    }

    /// One sample into its three bands.
    #[inline]
    fn run(&mut self, x: f32) -> [f32; BANDS] {
        let [a, b] = &mut self.lp1;
        let low = b.process_sample(a.process_sample(x));
        let [a, b] = &mut self.hp1;
        let rest = b.process_sample(a.process_sample(x));
        let [a, b] = &mut self.lp2;
        let mid = b.process_sample(a.process_sample(rest));
        let [a, b] = &mut self.hp2;
        let high = b.process_sample(a.process_sample(rest));
        [self.ap.process_sample(low), mid, high]
    }
}

/// The crossovers' coefficients (every channel's).
#[derive(Clone, Copy, Default)]
struct Designed {
    lp1: Coeffs,
    hp1: Coeffs,
    lp2: Coeffs,
    hp2: Coeffs,
    ap: Coeffs,
}

impl Designed {
    fn of(lo: f32, hi: f32, sr: f32) -> Designed {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let (lo, hi) = (lo.min(0.45 * sr), hi.min(0.45 * sr));
        Designed {
            lp1: Coeffs::design(FilterType::LowPass, lo, q, 0.0, sr),
            hp1: Coeffs::design(FilterType::HighPass, lo, q, 0.0, sr),
            lp2: Coeffs::design(FilterType::LowPass, hi, q, 0.0, sr),
            hp2: Coeffs::design(FilterType::HighPass, hi, q, 0.0, sr),
            ap: Coeffs::design(FilterType::AllPass, hi, q, 0.0, sr),
        }
    }
}

/// One band's compressor and its level keeper.
#[derive(Clone, Copy)]
struct Comp {
    on: bool,
    ratio: f32,
    knee: f32,
    thresh: f32,
    att: f32,
    rel: f32,
    /// The most the level keeper gives back (linear).
    cap: f32,
    env: f32,
    gr: f32,
    e_in: f32,
    e_out: f32,
    made: f32,
}

impl Default for Comp {
    fn default() -> Self {
        Comp { on: false, ratio: 2.0, knee: 6.0, thresh: 0.0, att: 0.0, rel: 0.0, cap: 1.0, env: 0.0, gr: 0.0, e_in: 0.0, e_out: 0.0, made: 1.0 }
    }
}

impl Comp {
    fn rest(&mut self) {
        self.env = 0.0;
        self.gr = 0.0;
        self.e_in = 0.0;
        self.e_out = 0.0;
        self.made = 1.0;
    }

    /// The gain for a sample of linked peak `peak`.
    #[inline]
    fn gain(&mut self, peak: f32) -> f32 {
        if !self.on {
            return 1.0;
        }
        let k = if peak > self.env { self.att } else { self.rel };
        self.env = flush(peak + (self.env - peak) * k);
        let e = if self.env > 1e-9 { 20.0 * self.env.log10() } else { -180.0 };
        self.gr = reduction(e, self.thresh, self.ratio, self.knee);
        10f32.powf(-self.gr / 20.0)
    }

    /// What is given back for a sample's energies before and after the gain (`k`: the window's
    /// step).
    #[inline]
    fn makeup(&mut self, e_in: f32, e_out: f32, k: f32) -> f32 {
        if !self.on {
            return 1.0;
        }
        self.e_in = flush(self.e_in + (e_in - self.e_in) * k);
        self.e_out = flush(self.e_out + (e_out - self.e_out) * k);
        self.made = ((self.e_in + 1e-12) / (self.e_out + 1e-12)).sqrt().clamp(1.0, self.cap);
        self.made
    }
}

pub(super) struct Bands {
    sr: f32,
    /// The lookahead, samples.
    la: usize,
    split: [Split; 2],
    /// The mix delayed (what passes while every band is off, and the crossfade's other side).
    dry: [DelayLine; 2],
    /// Each channel's bands delayed.
    lines: [[DelayLine; BANDS]; 2],
    comps: [Comp; BANDS],
    fade: Fade,
    /// Samples until the split, just woken, has filled its lookahead (it fades in after).
    warm: usize,
    step: f32,
    level_k: f32,
    /// The crossovers' travels, and the ones the filters were last designed for (Hz).
    lo: Smoother,
    hi: Smoother,
    designed: (f32, f32),
    reading: BandsReading,
}

impl Default for Bands {
    fn default() -> Self {
        Bands {
            sr: 48_000.0,
            la: 1,
            split: [Split::default(); 2],
            dry: Default::default(),
            lines: Default::default(),
            comps: [Comp::default(); BANDS],
            fade: Fade::default(),
            warm: 0,
            step: 1.0,
            level_k: 1.0,
            lo: Smoother::new(0.301),
            hi: Smoother::new(0.699),
            designed: (0.0, 0.0),
            reading: BandsReading::default(),
        }
    }
}

impl Bands {
    pub(super) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.la = (ms_to_samples(LOOKAHEAD_MS, sr).round() as usize).max(1);
        for d in self.dry.iter_mut().chain(self.lines.iter_mut().flatten()) {
            d.allocate(self.la + 2);
        }
        self.step = 1.0 / ms_to_samples(FADE_MS, sr).max(1.0);
        self.level_k = 1.0 - time_coef(LEVEL_MS, sr);
        self.lo.set_time(30.0, sr);
        self.hi.set_time(30.0, sr);
    }

    /// The lookahead: its latency, samples.
    pub(super) fn latency(&self) -> usize {
        self.la
    }

    /// The crossovers' travels and each band's (character, amount).
    pub(super) fn set(&mut self, lo: f32, hi: f32, bands: [(f32, f32); BANDS]) {
        self.lo.set(lo);
        self.hi.set(hi);
        let sr = self.sr;
        for (b, (c, (x, y))) in self.comps.iter_mut().zip(bands).enumerate() {
            let (ratio, att, rel, knee) = character(x, b);
            let on = y > 0.0;
            if !on || !c.on {
                c.rest();
            }
            c.on = on;
            c.ratio = ratio;
            c.knee = knee;
            c.thresh = threshold(y);
            c.att = time_coef(att, sr);
            c.rel = time_coef(rel, sr);
            c.cap = 10f32.powf(reduction(0.0, c.thresh, ratio, knee) / 20.0);
        }
        let on = self.comps.iter().any(|c| c.on);
        if on && !self.fade.running() {
            self.wake();
        }
        self.fade.on = on;
    }

    /// The split from rest: its filters and lines empty, at the crossovers as they are now.
    fn wake(&mut self) {
        self.split.iter_mut().for_each(Split::reset);
        self.lines.iter_mut().flatten().for_each(DelayLine::clear);
        self.warm = self.la;
        self.designed = (0.0, 0.0);
    }

    pub(super) fn reset(&mut self) {
        self.lo.snap();
        self.hi.snap();
        self.wake();
        self.warm = 0;
        self.dry.iter_mut().for_each(DelayLine::clear);
        self.comps.iter_mut().for_each(Comp::rest);
        self.fade.mix = if self.fade.on { 1.0 } else { 0.0 };
        self.reading = BandsReading::default();
    }

    pub(super) fn reading(&self) -> BandsReading {
        self.reading
    }

    /// `frames` of the first `ch` (1 or 2) channels of `io`, delayed by the lookahead: through
    /// the bands, or (every band off) as they are.
    pub(super) fn process(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        let tap = self.la + 1;
        let (lo, hi) = (self.lo.advance(frames), self.hi.advance(frames));
        if !self.fade.running() {
            for (buf, d) in io.iter_mut().zip(self.dry.iter_mut()).take(ch) {
                for x in buf.iter_mut().take(frames) {
                    d.push(*x);
                    *x = d.tap(tap);
                }
            }
            self.reading = BandsReading::default();
            return;
        }
        let at = splits(lo, hi);
        if at != self.designed {
            self.designed = at;
            let c = Designed::of(at.0, at.1, self.sr);
            self.split.iter_mut().for_each(|s| s.set(&c));
        }
        let mut deepest = [0.0f32; BANDS];
        for n in 0..frames {
            let mut split = [[0.0f32; BANDS]; 2];
            for (((buf, d), s), out) in io.iter().zip(self.dry.iter_mut()).zip(self.split.iter_mut()).zip(split.iter_mut()).take(ch) {
                let x = buf.get(n).copied().unwrap_or(0.0);
                d.push(x);
                *out = s.run(x);
            }
            let mut sum = [0.0f32; 2];
            for (b, (comp, deep)) in self.comps.iter_mut().zip(deepest.iter_mut()).enumerate() {
                let peak = split.iter().take(ch).map(|c| c.get(b).copied().unwrap_or(0.0).abs()).fold(0.0f32, f32::max);
                let g = comp.gain(peak);
                *deep = deep.max(comp.gr);
                // The band as it was the lookahead ago, at the gain read now.
                let mut late = [0.0f32; 2];
                let (mut e_in, mut e_out) = (0.0f32, 0.0f32);
                for ((lines, now), l) in self.lines.iter_mut().zip(split.iter()).zip(late.iter_mut()).take(ch) {
                    let Some(line) = lines.get_mut(b) else { continue };
                    line.push(now.get(b).copied().unwrap_or(0.0));
                    let d = line.tap(tap);
                    *l = d * g;
                    e_in += d * d;
                    e_out += *l * *l;
                }
                let made = comp.makeup(e_in, e_out, self.level_k);
                for (s, l) in sum.iter_mut().zip(late) {
                    *s += l * made;
                }
            }
            let m = if self.warm > 0 {
                self.warm -= 1;
                0.0
            } else {
                self.fade.next(self.step)
            };
            for ((buf, d), s) in io.iter_mut().zip(self.dry.iter()).zip(sum).take(ch) {
                let dry = d.tap(tap);
                if let Some(v) = buf.get_mut(n) {
                    *v = if m >= 1.0 { s } else { dry + (s - dry) * m };
                }
            }
        }
        for (b, c) in self.comps.iter().enumerate() {
            let (gr, level, made) =
                if c.on { (deepest.get(b).copied().unwrap_or(0.0), gain_to_db(c.env), gain_to_db(c.made)) } else { (0.0, MIN_DB, 0.0) };
            if let (Some(g), Some(l), Some(m)) = (self.reading.gr_db.get_mut(b), self.reading.level_db.get_mut(b), self.reading.makeup_db.get_mut(b))
            {
                *g = gr;
                *l = level;
                *m = made;
            }
        }
    }
}
