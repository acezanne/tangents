//! tg-synth's ladder filter (tangents fork): four one-pole low-passes in a row, the last one's
//! output fed back and taken from the input. The input stage saturates, so a hot signal thickens
//! instead of clipping, and at full resonance the filter sings on its own at a level that stays
//! put. Solved without a delay in the loop (trapezoidal one-poles, the stage at the input found
//! by Newton's method), so it stays in tune up to the top. Run at twice the sample rate
//! ([`OVER`]); the voices' sum comes down through one low-pass ([`Down`]).

use crate::biquad::Biquad;
use crate::plugins::stack::os::{chebyshev, corner};
use crate::util::flush;

/// How many times the host's rate the ladder runs at.
pub(super) const OVER: usize = 2;
/// The feedback at full resonance. The loop sings by itself from 4.
const FEEDBACK: f32 = 4.25;
/// How much of the low end that resonance takes away is given back (0 none, 1 all of it).
const BODY: f32 = 0.6;
/// The level into the saturation without drive (nearly clean), and what full drive adds (dB).
const REST: f32 = 0.35;
const DRIVE_DB: f32 = 26.0;

/// A soft limiter close to `tanh`, exactly ±1 from ±3 on.
#[inline]
fn sat(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let q = x * x;
    x * (27.0 + q) / (27.0 + 9.0 * q)
}

/// What the resonance and drive controls (0..1) make of the ladder, for all voices.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Setting {
    k: f32,
    pre: f32,
    post: f32,
}

impl Setting {
    pub(super) fn new(resonance: f32, drive: f32) -> Self {
        let k = FEEDBACK * resonance.clamp(0.0, 1.0);
        let pre = REST * crate::db_to_gain(DRIVE_DB * drive.clamp(0.0, 1.0));
        // A full-scale wave comes out as loud as it went in, whatever the drive.
        Self { k, pre: pre * (1.0 + BODY * k), post: 1.0 / sat(pre) }
    }
}

/// The ladder's level (dB) at `f` over its cutoff, resonance 0..1, without drive: after four
/// poles (`steep`) or two. What the panel draws.
pub(super) fn response_db(f: f32, resonance: f32, steep: bool) -> f32 {
    let k = FEEDBACK * resonance.clamp(0.0, 1.0);
    // (1 + if)², and its square: the poles in pairs.
    let (re, im) = (1.0 - f * f, 2.0 * f);
    let below = (re * re - im * im + k).hypot(2.0 * re * im);
    let above = if steep { 1.0 } else { re.hypot(im) };
    20.0 * ((1.0 + BODY * k) * above / below.max(1e-6)).max(1e-6).log10()
}

/// One voice's ladder.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Ladder {
    s: [f32; 4],
}

impl Ladder {
    /// One sample (at the raised rate): the outputs after two poles and after four. `g` is
    /// `tan(π·cutoff / rate)`.
    #[inline]
    pub(super) fn next(&mut self, x: f32, g: f32, set: &Setting) -> [f32; 2] {
        let a = g / (1.0 + g);
        let [s1, s2, s3, s4] = self.s;
        // The last stage's output is `a⁴·u + rest`, u what the input stage gives.
        let rest = (1.0 - a) * (a * (a * (a * s1 + s2) + s3) + s4);
        let (into, loop_gain) = (x * set.pre - set.k * rest, set.k * a * a * a * a);
        // v = into − loop_gain·sat(v): from the unsaturated answer, two steps are enough.
        let mut v = into / (1.0 + loop_gain);
        for _ in 0..2 {
            let t = sat(v);
            v -= (v + loop_gain * t - into) / (1.0 + loop_gain * (1.0 - t * t));
        }
        let mut y = sat(v);
        let mut two = 0.0;
        for (i, s) in self.s.iter_mut().enumerate() {
            let d = (y - *s) * a;
            y = d + *s;
            *s = flush(y + d);
            if i == 1 {
                two = y;
            }
        }
        if y.is_finite() {
            [two * set.post, y * set.post]
        } else {
            *self = Self::default();
            [0.0; 2]
        }
    }
}

/// The voices' sum from the raised rate down to the host's.
#[derive(Debug, Clone, Default)]
pub(super) struct Down {
    lp: [Biquad; 6],
}

impl Down {
    pub(super) fn prepare(&mut self, sr: f32) {
        self.lp = chebyshev(corner(sr), f64::from(sr) * OVER as f64).map(Biquad::new);
    }

    pub(super) fn reset(&mut self) {
        self.lp.iter_mut().for_each(Biquad::reset);
    }

    #[inline]
    pub(super) fn next(&mut self, x: [f32; OVER]) -> f32 {
        let mut out = 0.0;
        for s in x {
            out = self.lp.iter_mut().fold(s, |v, f| f.process_sample(v));
        }
        out
    }
}
