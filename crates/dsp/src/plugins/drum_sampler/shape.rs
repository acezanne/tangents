//! A pad's own shaping: its attack (a fade-in at the start of each hit) and tg-basics' highpass
//! and lowpass (the same 12 dB/oct Butterworth sections, ranges and "open" at 0; see
//! [`crate::plugins::basics`]).
//!
//! Each a travel 0 … 1, 0 off. The attack's time is [`attack_ms`] (cubic: the short end
//! fine-grained); its curve a smoothstep, flat at both ends. The filters run on the pad's sum of
//! hits (one mono pair per pad, before its level and pan); while both are off and faded out the
//! pad skips them altogether, its output bit for bit as without them. Turned on, a filter fades
//! in over tg-basics' section fade; moved, its corner glides (one-pole, [`GLIDE_MS`]), its
//! coefficients designed again every [`DESIGN_EVERY`] frames while it glides.

use crate::biquad::{Biquad, FilterType};
use crate::plugins::basics::{FADE_MS, Fade, highpass_hz, lowpass_hz};
use crate::util::{Smoother, ms_to_samples};

/// The longest attack, ms.
pub const ATTACK_MAX_MS: f32 = 200.0;
/// A filter's corner glide when moved, ms.
const GLIDE_MS: f32 = 20.0;
/// While a corner glides, its coefficients are designed again this often (frames).
const DESIGN_EVERY: u32 = 16;
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The attack's time for its travel (0: none).
pub fn attack_ms(t: f32) -> f32 {
    ATTACK_MAX_MS * t.clamp(0.0, 1.0).powi(3)
}

/// The attack's gain at `pos` (0 … 1 through it): a smoothstep, no corner at either end.
#[inline]
pub(super) fn attack_gain(pos: f32) -> f32 {
    let p = pos.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// The per-frame step through an attack of travel `t` at `sr` (0: no attack).
pub(super) fn attack_step(t: f32, sr: f32) -> f32 {
    let ms = attack_ms(t);
    if ms <= 0.0 { 0.0 } else { 1.0 / ms_to_samples(ms, sr).max(1.0) }
}

/// One pad's highpass and lowpass.
#[derive(Debug, Clone, Copy)]
pub(super) struct PadFilter {
    hp: Biquad,
    lp: Biquad,
    hp_fade: Fade,
    lp_fade: Fade,
    /// The corners' travels, gliding.
    hp_t: Smoother,
    lp_t: Smoother,
    count: u32,
    sr: f32,
    fade_step: f32,
}

impl Default for PadFilter {
    fn default() -> Self {
        PadFilter {
            hp: Biquad::default(),
            lp: Biquad::default(),
            hp_fade: Fade::default(),
            lp_fade: Fade::default(),
            hp_t: Smoother::new(0.0),
            lp_t: Smoother::new(0.0),
            count: 0,
            sr: 48_000.0,
            fade_step: 1.0,
        }
    }
}

impl PadFilter {
    pub(super) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.fade_step = 1.0 / ms_to_samples(FADE_MS, sr).max(1.0);
        self.hp_t.set_time(GLIDE_MS, sr);
        self.lp_t.set_time(GLIDE_MS, sr);
        self.design();
    }

    /// Either filter sounds (on, or fading out): the pad's hits go through [`Self::process`].
    #[inline]
    pub(super) fn running(&self) -> bool {
        self.hp_fade.running() || self.lp_fade.running()
    }

    /// The pad's travels now: a filter turned on starts from silence in its state, at its
    /// corner; one already sounding glides there.
    pub(super) fn set(&mut self, hp: f32, lp: f32) {
        let mut fresh = false;
        for (t, fade, f, glide) in [(hp, &mut self.hp_fade, &mut self.hp, &mut self.hp_t), (lp, &mut self.lp_fade, &mut self.lp, &mut self.lp_t)] {
            let on = t > 0.0;
            if on {
                glide.set(t);
                if !fade.running() {
                    f.reset();
                    glide.snap();
                    fresh = true;
                }
            }
            fade.on = on;
        }
        if fresh {
            self.design();
        }
    }

    fn design(&mut self) {
        self.hp.set(FilterType::HighPass, highpass_hz(self.hp_t.value()), Q, 0.0, self.sr);
        self.lp.set(FilterType::LowPass, lowpass_hz(self.lp_t.value()).min(0.45 * self.sr), Q, 0.0, self.sr);
    }

    /// Silence in its state, its fades where they are going, its corners there.
    pub(super) fn reset(&mut self) {
        self.hp.reset();
        self.lp.reset();
        self.hp_fade.mix = if self.hp_fade.on { 1.0 } else { 0.0 };
        self.lp_fade.mix = if self.lp_fade.on { 1.0 } else { 0.0 };
        self.hp_t.snap();
        self.lp_t.snap();
        self.design();
    }

    /// One frame of the pad's sum through the highpass, then the lowpass.
    #[inline]
    pub(super) fn process(&mut self, x: f32) -> f32 {
        let mut y = x;
        if self.hp_fade.running() {
            let m = self.hp_fade.next(self.fade_step);
            let f = self.hp.process_sample(y);
            y = if m >= 1.0 { f } else { y + (f - y) * m };
        }
        if self.lp_fade.running() {
            let m = self.lp_fade.next(self.fade_step);
            let f = self.lp.process_sample(y);
            y = if m >= 1.0 { f } else { y + (f - y) * m };
        }
        if self.hp_t.settling() || self.lp_t.settling() {
            self.hp_t.next();
            self.lp_t.next();
            self.count += 1;
            // Every few frames, and once more where the glide ends.
            if self.count >= DESIGN_EVERY || !(self.hp_t.settling() || self.lp_t.settling()) {
                self.count = 0;
                self.design();
            }
        }
        y
    }
}
