//! tg-basics' saturation: one control, `saturation` (0 … 1), from subtle warmth through grit to
//! heavy, thick distortion, its loudness kept.
//!
//! - **Curve**: an asymmetric soft clipper, `tanh(x + b) − tanh(b)` (the bias `b` grows with the
//!   control: a little even harmonic content beside tanh's odd), on the signal driven by `drive`
//!   (exponential in the control: [`DRIVE_DB`] over its travel from [`HEADROOM`]); divided by the
//!   drive again after, so a small signal comes out as it went in.
//! - **Emphasis**: before the curve, the lows and highs are shelved down ([`LOW_CUT_DB`] under
//!   [`LOW_HZ`], [`HIGH_CUT_DB`] over [`HIGH_HZ`]) and after it shelved up again by exactly as
//!   much: the mids drive the curve hardest (mid-forward, the bass stays tight), and the highs
//!   make fewer harmonics of their own (smooth rather than fizzy).
//! - **Oversampled** 4× around the curve with tg-sunnnnnnn's IIR oversampler (12th-order
//!   Chebyshev on both sides): no latency.
//! - **Level**: the output's loudness follows the input's: their energies over [`LEVEL_MS`]
//!   (both channels together), the wet signal scaled by their ratio (within ±[`MAX_COMP_DB`]).
//! - **DC**: a one-pole high-pass at [`DC_HZ`] on the wet signal (the bias' offset).
//! - **Moving it**: the control is smoothed ([`SMOOTH_MS`]); its first [`FADE_IN`] of travel
//!   crossfades the wet signal in, so it starts from nothing. At 0 (settled) the section is
//!   skipped: the output is the input bit for bit.
//! - Stereo: each channel through its own curve and filters, the drive and the level linked.

use crate::biquad::{Biquad, FilterType};
use crate::plugins::sunnnnnnn::os::{FACTOR, Oversampler};
use crate::util::{Smoother, flush, time_coef};

/// The drive over the control's travel (dB), from this much of the input.
pub const DRIVE_DB: f32 = 36.0;
pub const HEADROOM: f32 = 0.5;
/// The bias at full travel.
const BIAS: f32 = 0.2;
/// The emphasis' shelves.
const LOW_HZ: f32 = 150.0;
const LOW_CUT_DB: f32 = 5.0;
const HIGH_HZ: f32 = 4_000.0;
const HIGH_CUT_DB: f32 = 4.0;
/// The loudness' window (ms) and the most it makes good (dB either way).
pub const LEVEL_MS: f32 = 300.0;
pub const MAX_COMP_DB: f32 = 24.0;
const DC_HZ: f32 = 8.0;
const SMOOTH_MS: f32 = 20.0;
/// The control's first stretch crossfades the wet signal in.
const FADE_IN: f32 = 0.05;

/// The drive at travel `s`.
pub fn drive(s: f32) -> f32 {
    HEADROOM * 10f32.powf(DRIVE_DB * s.clamp(0.0, 1.0) / 20.0)
}

#[derive(Debug, Clone, Default)]
struct Channel {
    os: Oversampler,
    pre: [Biquad; 2],
    post: [Biquad; 2],
    dc_x: f32,
    dc_y: f32,
}

impl Channel {
    fn clear(&mut self) {
        self.os.reset();
        self.pre.iter_mut().chain(self.post.iter_mut()).for_each(Biquad::reset);
        self.dc_x = 0.0;
        self.dc_y = 0.0;
    }

    /// One sample through the emphasis, the curve and back, at drive `g` and bias `b` (its
    /// small-signal gain one).
    #[inline]
    fn wet(&mut self, x: f32, g: f32, b: f32, dc: f32) -> f32 {
        let mut v = x;
        for f in &mut self.pre {
            v = f.process_sample(v);
        }
        let mut up = [0.0; FACTOR];
        self.os.up(v * g, &mut up);
        let tb = b.tanh();
        let slope = 1.0 - tb * tb;
        for u in &mut up {
            *u = ((*u + b).tanh() - tb) / slope;
        }
        let mut w = self.os.down(&up) / g;
        for f in &mut self.post {
            w = f.process_sample(w);
        }
        // The bias' offset away.
        let y = w - self.dc_x + dc * self.dc_y;
        self.dc_x = w;
        self.dc_y = flush(y);
        self.dc_y
    }
}

#[derive(Debug, Clone)]
pub struct Saturation {
    amount: Smoother,
    ch: [Channel; 2],
    dc: f32,
    level: f32,
    e_in: f32,
    e_out: f32,
}

impl Default for Saturation {
    fn default() -> Self {
        Saturation { amount: Smoother::new(0.0), ch: Default::default(), dc: 0.999, level: 0.0, e_in: 0.0, e_out: 0.0 }
    }
}

impl Saturation {
    pub fn prepare(&mut self, sr: f32) {
        self.amount.set_time(SMOOTH_MS, sr);
        self.dc = (-std::f32::consts::TAU * DC_HZ / sr).exp();
        self.level = time_coef(LEVEL_MS, sr);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        for c in &mut self.ch {
            c.os.prepare(sr);
            c.pre = [
                Biquad::design(FilterType::LowShelf, LOW_HZ, q, -LOW_CUT_DB, sr),
                Biquad::design(FilterType::HighShelf, HIGH_HZ, q, -HIGH_CUT_DB, sr),
            ];
            c.post =
                [Biquad::design(FilterType::LowShelf, LOW_HZ, q, LOW_CUT_DB, sr), Biquad::design(FilterType::HighShelf, HIGH_HZ, q, HIGH_CUT_DB, sr)];
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        self.ch.iter_mut().for_each(Channel::clear);
        self.e_in = 0.0;
        self.e_out = 0.0;
        self.amount.snap();
    }

    pub fn set(&mut self, s: f32) {
        self.amount.set(s.clamp(0.0, 1.0));
    }

    /// Off: at 0 and settled (the section is skipped).
    pub fn off(&self) -> bool {
        self.amount.value() <= 0.0 && !self.amount.settling()
    }

    /// `frames` of the first `ch` (1 or 2) channels of `io` through it.
    pub fn process(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        if self.off() {
            return;
        }
        let ch = ch.min(2);
        let max = 10f32.powf(MAX_COMP_DB / 20.0);
        let k = 1.0 - self.level;
        for n in 0..frames {
            let s = self.amount.next();
            let g = drive(s);
            let b = BIAS * s;
            let mix = (s / FADE_IN).min(1.0);
            let mut wet = [0.0f32; 2];
            let (mut ein, mut eout) = (0.0, 0.0);
            for (c, buf) in io.iter().take(ch).enumerate() {
                let x = buf[n];
                let w = self.ch[c].wet(x, g, b, self.dc);
                wet[c] = w;
                ein += x * x;
                eout += w * w;
            }
            self.e_in = flush(self.e_in + (ein - self.e_in) * k);
            self.e_out = flush(self.e_out + (eout - self.e_out) * k);
            let comp = ((self.e_in + 1e-12) / (self.e_out + 1e-12)).sqrt().clamp(1.0 / max, max);
            for (c, buf) in io.iter_mut().take(ch).enumerate() {
                let x = buf[n];
                let y = x + (wet[c] * comp - x) * mix;
                buf[n] = flush(y);
            }
        }
        // Settled at 0: nothing left ringing next time it comes in.
        if self.off() {
            self.ch.iter_mut().for_each(Channel::clear);
            self.e_in = 0.0;
            self.e_out = 0.0;
        }
    }
}

#[cfg(test)]
mod tests;
