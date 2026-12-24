//! Premium's tape: one control, `tape` (0 off … 1), from a little warmth to a machine driven
//! hard. Our own model of what a tape machine does to a mix, in four parts:
//!
//! - **Saturation.** The curve is the Langevin function (the shape of a magnetic material's
//!   magnetisation with no hysteresis), scaled to pass a small signal as it is: odd harmonics
//!   that come in softly and a ceiling that is approached slowly. The signal is driven into it
//!   by [`drive`] (exponential in the control) and brought back by as much.
//! - **Emphasis.** Before the curve the highs are shelved up (by up to [`EMPHASIS_DB`] over
//!   [`EMPHASIS_HZ`]) and after it shelved down by exactly as much, as a recorder's own
//!   equalisation does: the highs saturate first, which rounds a hard top end off.
//! - **The machine's tone.** A bump in the lows (up to [`BUMP_DB`] at [`BUMP_HZ`]) and a soft
//!   roll off at the top (up to [`ROLL_DB`] over [`ROLL_HZ`]), both growing with the control.
//! - **Level.** The output's loudness follows the input's (their energies over [`LEVEL_MS`]),
//!   so the control is heard as tone, not as level.
//!
//! **How it is put on the mix.** Only what the curve *adds* goes through the oversampling: the
//! mix itself passes delayed and otherwise untouched, and the difference between the curve's
//! output and its input, made at [`OS`] times the rate between two linear-phase filters (a
//! Kaiser-windowed sinc, [`DELAY`] samples of latency for the pair), is added to it. So with
//! the control low the mix is not filtered at all, and the harmonics the curve makes above the
//! rate's half are gone before they could fold back. The control's first [`FADE_IN`] of travel
//! fades the difference in. At 0 the section is skipped: the mix bit for bit, [`DELAY`] late.

use crate::biquad::{Biquad, Coeffs, FilterType};
use crate::util::{DelayLine, Smoother, flush, time_coef};

/// The oversampling factor.
pub const OS: usize = 8;
/// The filters' reach either side of a point, in samples at the host's rate.
const HALF: usize = 16;
/// Taps of one phase of the interpolator, and of the decimator.
const UP_TAPS: usize = 2 * HALF + 1;
const DOWN_TAPS: usize = 2 * HALF * OS + 1;
/// The latency of the pair, samples.
pub const DELAY: usize = 2 * HALF;
/// The filters' corner as a share of the host's rate, and their window's shape (about 90 dB).
const CUTOFF: f64 = 0.49;
const KAISER_BETA: f64 = 8.96;

/// The drive at 0 and over the control's travel.
pub const DRIVE_MIN: f32 = 0.5;
pub const DRIVE_SPAN: f32 = 16.0;
pub const EMPHASIS_HZ: f32 = 3_000.0;
pub const EMPHASIS_DB: f32 = 6.0;
pub const BUMP_HZ: f32 = 65.0;
pub const BUMP_DB: f32 = 2.0;
pub const ROLL_HZ: f32 = 9_000.0;
pub const ROLL_DB: f32 = 2.5;
pub const LEVEL_MS: f32 = 400.0;
/// The most the level is made good, either way (linear).
const LEVEL_MAX: f32 = 4.0;
/// The control's first stretch fades the difference in.
pub const FADE_IN: f32 = 0.05;
const SMOOTH_MS: f32 = 30.0;

/// The drive into the curve at travel `s`.
pub fn drive(s: f32) -> f32 {
    DRIVE_MIN * DRIVE_SPAN.powf(s.clamp(0.0, 1.0))
}

/// The curve: three times the Langevin function, `3 (coth v − 1/v)`. Slope 1 at 0, never past
/// ±3.
#[inline]
pub fn curve(v: f32) -> f32 {
    if v.abs() < 0.6 {
        // Its series: the closed form loses its digits where coth v and 1/v nearly cancel.
        let q = v * v;
        v * (1.0 + q * (-1.0 / 15.0 + q * (2.0 / 315.0 + q * (-1.0 / 1575.0 + q * (2.0 / 31_185.0)))))
    } else {
        3.0 * (1.0 / v.tanh() - 1.0 / v)
    }
}

/// The modified Bessel function of the first kind, order 0 (the Kaiser window's).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..40 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

/// The two filters: the interpolator's phases (each oldest tap first, unity gain) and the
/// decimator (symmetric, unity gain).
struct Kernel {
    up: [[f32; UP_TAPS]; OS],
    down: [f32; DOWN_TAPS],
}

impl Kernel {
    fn new() -> Kernel {
        let centre = (HALF * OS) as f64;
        let fc = CUTOFF / OS as f64;
        let i0 = bessel_i0(KAISER_BETA);
        let proto: [f64; DOWN_TAPS] = std::array::from_fn(|j| {
            let d = j as f64 - centre;
            let x = 2.0 * std::f64::consts::PI * fc * d;
            let sinc = if d == 0.0 { 1.0 } else { x.sin() / x };
            let r = d / centre;
            sinc * bessel_i0(KAISER_BETA * (1.0 - r * r).max(0.0).sqrt()) / i0
        });
        let sum: f64 = proto.iter().sum();
        let down = std::array::from_fn(|j| proto.get(j).map_or(0.0, |v| (v / sum) as f32));
        // Phase p of the interpolator: taps p, p + OS, …; laid out oldest first.
        let up = std::array::from_fn(|p| {
            let taps: [f64; UP_TAPS] = std::array::from_fn(|k| proto.get(OS * k + p).copied().unwrap_or(0.0));
            let sum: f64 = taps.iter().sum();
            std::array::from_fn(|i| taps.get(UP_TAPS - 1 - i).map_or(0.0, |v| (v / sum) as f32))
        });
        Kernel { up, down }
    }
}

/// One channel's lines and filters.
#[derive(Clone)]
struct Channel {
    /// The input's last [`UP_TAPS`] samples, mirrored for a contiguous window.
    up: [f32; 2 * UP_TAPS],
    up_at: usize,
    /// What the curve added, at the high rate: the last [`DOWN_TAPS`], mirrored.
    down: [f32; 2 * DOWN_TAPS],
    down_at: usize,
    dry: DelayLine,
    pre: Biquad,
    post: Biquad,
    bump: Biquad,
    roll: Biquad,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            up: [0.0; 2 * UP_TAPS],
            up_at: 0,
            down: [0.0; 2 * DOWN_TAPS],
            down_at: 0,
            dry: DelayLine::default(),
            pre: Biquad::default(),
            post: Biquad::default(),
            bump: Biquad::default(),
            roll: Biquad::default(),
        }
    }
}

impl Channel {
    /// The input's sample `x` taken in (its line and the interpolator's window).
    #[inline]
    fn take(&mut self, x: f32) {
        self.dry.push(x);
        let p = self.up_at;
        self.up_at = (p + 1) % UP_TAPS;
        if let Some(v) = self.up.get_mut(p) {
            *v = x;
        }
        if let Some(v) = self.up.get_mut(p + UP_TAPS) {
            *v = x;
        }
    }

    /// What the curve adds to the sample [`DELAY`] ago, at drive `g`.
    #[inline]
    fn added(&mut self, k: &Kernel, g: f32) -> f32 {
        let start = self.up_at;
        let Some(w) = self.up.get(start..start + UP_TAPS) else { return 0.0 };
        let inv = 1.0 / g;
        for phase in &k.up {
            let u: f32 = phase.iter().zip(w).map(|(c, s)| c * s).sum();
            let y = self.post.process_sample(curve(self.pre.process_sample(u * g))) * inv;
            let p = self.down_at;
            self.down_at = (p + 1) % DOWN_TAPS;
            let d = flush(y - u);
            if let Some(v) = self.down.get_mut(p) {
                *v = d;
            }
            if let Some(v) = self.down.get_mut(p + DOWN_TAPS) {
                *v = d;
            }
        }
        let start = self.down_at;
        let Some(w) = self.down.get(start..start + DOWN_TAPS) else { return 0.0 };
        k.down.iter().zip(w).map(|(c, s)| c * s).sum()
    }

    /// The curve's side from rest (the input's own lines keep running).
    fn rest(&mut self) {
        self.down = [0.0; 2 * DOWN_TAPS];
        self.down_at = 0;
        for f in [&mut self.pre, &mut self.post, &mut self.bump, &mut self.roll] {
            f.reset();
        }
    }
}

pub(super) struct Tape {
    kernel: Box<Kernel>,
    sr: f32,
    amount: Smoother,
    ch: [Channel; 2],
    /// The travel the filters were last designed for.
    designed: f32,
    level: f32,
    e_in: f32,
    e_out: f32,
    /// Running (not skipped) in the last block.
    ran: bool,
}

impl Default for Tape {
    fn default() -> Self {
        Tape {
            kernel: Box::new(Kernel::new()),
            sr: 48_000.0,
            amount: Smoother::new(0.0),
            ch: Default::default(),
            designed: -1.0,
            level: 1.0,
            e_in: 0.0,
            e_out: 0.0,
            ran: false,
        }
    }
}

impl Tape {
    pub(super) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.amount.set_time(SMOOTH_MS, sr);
        self.level = 1.0 - time_coef(LEVEL_MS, sr);
        for c in &mut self.ch {
            c.dry.allocate(DELAY + 2);
        }
    }

    pub(super) fn set(&mut self, s: f32) {
        self.amount.set(s.clamp(0.0, 1.0));
    }

    /// Off: at 0 and settled (the section is skipped).
    fn off(&self) -> bool {
        self.amount.value() <= 0.0 && !self.amount.settling()
    }

    pub(super) fn reset(&mut self) {
        self.amount.snap();
        for c in &mut self.ch {
            c.dry.clear();
            c.up = [0.0; 2 * UP_TAPS];
            c.up_at = 0;
            c.rest();
        }
        self.designed = -1.0;
        self.e_in = 0.0;
        self.e_out = 0.0;
        self.ran = false;
    }

    /// The emphasis' and the tone's filters for travel `s`.
    fn design(&mut self, s: f32) {
        self.designed = s;
        let (sr, q) = (self.sr, std::f32::consts::FRAC_1_SQRT_2);
        let high = sr * OS as f32;
        let pre = Coeffs::design(FilterType::HighShelf, EMPHASIS_HZ, q, EMPHASIS_DB * s, high);
        let post = Coeffs::design(FilterType::HighShelf, EMPHASIS_HZ, q, -EMPHASIS_DB * s, high);
        let bump = Coeffs::design(FilterType::Peak, BUMP_HZ, 1.0, BUMP_DB * s, sr);
        let roll = Coeffs::design(FilterType::HighShelf, ROLL_HZ.min(0.4 * sr), 0.6, -ROLL_DB * s, sr);
        for c in &mut self.ch {
            c.pre.coeffs = pre;
            c.post.coeffs = post;
            c.bump.coeffs = bump;
            c.roll.coeffs = roll;
        }
    }

    /// `frames` of the first `ch` (1 or 2) channels of `io`, [`DELAY`] late.
    pub(super) fn process(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        let tap = DELAY + 1;
        if self.off() {
            for (buf, c) in io.iter_mut().zip(self.ch.iter_mut()).take(ch) {
                for x in buf.iter_mut().take(frames) {
                    c.take(*x);
                    *x = c.dry.tap(tap);
                }
            }
            self.ran = false;
            return;
        }
        if !self.ran {
            self.ch.iter_mut().for_each(Channel::rest);
            self.e_in = 0.0;
            self.e_out = 0.0;
            self.ran = true;
        }
        // The filters follow the control block by block, the drive sample by sample.
        let now = self.amount.value();
        if now != self.designed {
            self.design(now);
        }
        let k = self.level;
        for n in 0..frames {
            let s = self.amount.next();
            let g = drive(s);
            let mix = (s / FADE_IN).min(1.0);
            let mut wet = [0.0f32; 2];
            let mut dry = [0.0f32; 2];
            let (mut e_in, mut e_out) = (0.0f32, 0.0f32);
            for (((buf, c), w), d) in io.iter().zip(self.ch.iter_mut()).zip(wet.iter_mut()).zip(dry.iter_mut()).take(ch) {
                c.take(buf.get(n).copied().unwrap_or(0.0));
                let added = c.added(&self.kernel, g);
                *d = c.dry.tap(tap);
                *w = c.roll.process_sample(c.bump.process_sample(*d + mix * added));
                e_in += *d * *d;
                e_out += *w * *w;
            }
            self.e_in = flush(self.e_in + (e_in - self.e_in) * k);
            self.e_out = flush(self.e_out + (e_out - self.e_out) * k);
            let level = ((self.e_in + 1e-12) / (self.e_out + 1e-12)).sqrt().clamp(1.0 / LEVEL_MAX, LEVEL_MAX);
            for (buf, w) in io.iter_mut().zip(wet).take(ch) {
                if let Some(v) = buf.get_mut(n) {
                    *v = flush(w * level);
                }
            }
        }
    }
}
