//! Premium's stereo stage, on the mix as middle (`(l + r) / 2`) and side (`(l − r) / 2`). The
//! middle is never touched, so the mix summed to mono is what it was.
//!
//! - `width` (travel 0 … 1, 0.5 as it is): below the middle the side is turned down, to mono at
//!   0; above it the side is turned up (to twice as much at 1) over [`WIDEN_HZ`] only, so the
//!   lows do not spread.
//! - `mono_below` (travel 0 off … 1): the side is cut under a corner from [`MONO_LO`] to
//!   [`MONO_HI`] Hz (12 dB/oct), which puts the bass in the middle.
//!
//! Zero latency. With both at rest, and for a mono signal, the stage is skipped (bit for bit).

use crate::biquad::{Biquad, FilterType};
use crate::plugins::basics::{FADE_MS, Fade};
use crate::util::{Smoother, ms_to_samples};

/// Widening leaves the side alone under this corner (6 dB/oct), Hz.
pub const WIDEN_HZ: f32 = 250.0;
/// The mono corner's span, Hz.
pub const MONO_LO: f32 = 40.0;
pub const MONO_HI: f32 = 400.0;

/// The side's gain for travel `t`: 0 mono, 1 as it is, 2 widest.
pub fn side_gain(t: f32) -> f32 {
    2.0 * t.clamp(0.0, 1.0)
}

/// The corner (Hz) under which the side is cut, for travel `t` (0: none).
pub fn mono_hz(t: f32) -> f32 {
    MONO_LO * (MONO_HI / MONO_LO).powf(t.clamp(0.0, 1.0))
}

pub(super) struct Width {
    sr: f32,
    gain: Smoother,
    /// The side's highs (what widening adds to).
    highs: Biquad,
    /// The mono corner, and its way in and out.
    cut: Biquad,
    cut_fade: Fade,
    step: f32,
}

impl Default for Width {
    fn default() -> Self {
        Width { sr: 48_000.0, gain: Smoother::new(1.0), highs: Biquad::default(), cut: Biquad::default(), cut_fade: Fade::default(), step: 1.0 }
    }
}

impl Width {
    pub(super) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.gain.set_time(20.0, sr);
        self.step = 1.0 / ms_to_samples(FADE_MS, sr).max(1.0);
        self.highs = Biquad::design(FilterType::HighPass1, WIDEN_HZ, 0.0, 0.0, sr);
    }

    pub(super) fn set(&mut self, width: f32, mono_below: f32) {
        self.gain.set(side_gain(width));
        let on = mono_below > 0.0;
        if on && !self.cut_fade.running() {
            self.cut.reset();
        }
        self.cut_fade.on = on;
        if on {
            self.cut.set(FilterType::HighPass, mono_hz(mono_below), std::f32::consts::FRAC_1_SQRT_2, 0.0, self.sr);
        }
    }

    pub(super) fn reset(&mut self) {
        self.gain.snap();
        self.highs.reset();
        self.cut.reset();
        self.cut_fade.mix = if self.cut_fade.on { 1.0 } else { 0.0 };
    }

    /// At rest: the width as it is and settled, no mono corner.
    fn idle(&self) -> bool {
        self.gain.value() == 1.0 && !self.gain.settling() && !self.cut_fade.running()
    }

    /// `frames` of a stereo `io` (its first two channels); anything else is left alone.
    pub(super) fn process(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        if ch < 2 || self.idle() {
            return;
        }
        let [left, right, ..] = io else { return };
        for (l, r) in left.iter_mut().zip(right.iter_mut()).take(frames) {
            let mid = 0.5 * (*l + *r);
            let mut side = 0.5 * (*l - *r);
            let g = self.gain.next();
            let highs = self.highs.process_sample(side);
            side = if g <= 1.0 { side * g } else { side + (g - 1.0) * highs };
            if self.cut_fade.running() {
                let m = self.cut_fade.next(self.step);
                let cut = self.cut.process_sample(side);
                side += (cut - side) * m;
            }
            *l = mid + side;
            *r = mid - side;
        }
        // Back at rest: nothing left ringing for the next time it comes in.
        if self.idle() {
            self.highs.reset();
        }
    }
}
