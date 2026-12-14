//! tg-sunnnnnnn's 4× oversampler: zero-stuffing up, a steep low-pass on both sides, every
//! fourth sample kept on the way down.
//!
//! The low-pass is a 12th-order Chebyshev type I (0.1 dB ripple), designed here from its
//! analog poles (six conjugate pairs) and taken to the oversampled rate by the bilinear
//! transform with the corner prewarped. Its corner is 18 kHz (lower at low sample rates:
//! 40 % of the host rate), so the images and the harmonics the amp makes above the host's
//! Nyquist are some 70 dB down by the time they could fold back into the audible band. IIR, so no
//! latency is added (the filter's group delay, a few samples near the corner, is part of the
//! sound, as a real amp's own bandwidth would be).

use crate::biquad::{Biquad, Coeffs};

/// The oversampling factor.
pub const FACTOR: usize = 4;
/// The anti-alias filter's order (even) and pass-band ripple (dB).
const ORDER: usize = 12;
const RIPPLE_DB: f64 = 0.1;
/// Its corner (Hz), and the most of the host rate it may take.
const CORNER_HZ: f64 = 18_000.0;
const CORNER_OF_SR: f64 = 0.4;

/// The six sections of the low-pass at oversampled rate `fs_os` with its corner at `fc`.
pub fn chebyshev(fc: f64, fs_os: f64) -> [Coeffs; ORDER / 2] {
    let n = ORDER as f64;
    let eps = (10f64.powf(RIPPLE_DB / 10.0) - 1.0).sqrt();
    let v0 = (1.0 / eps).asinh() / n;
    let k = 2.0 * fs_os;
    let wc = k * (std::f64::consts::PI * fc / fs_os).tan();
    let mut out = [Coeffs::IDENTITY; ORDER / 2];
    for (i, c) in out.iter_mut().enumerate() {
        let theta = std::f64::consts::PI * (2.0 * i as f64 + 1.0) / (2.0 * n);
        let (re, im) = (-v0.sinh() * theta.sin(), v0.cosh() * theta.cos());
        // The pair's natural frequency and damping: s² + 2ζω0 s + ω0².
        let w0 = wc * (re * re + im * im).sqrt();
        let two_zeta_w0 = -2.0 * re * wc;
        let a0 = k * k + two_zeta_w0 * k + w0 * w0;
        let g = w0 * w0 / a0;
        *c = Coeffs {
            b0: g as f32,
            b1: (2.0 * g) as f32,
            b2: g as f32,
            a1: ((2.0 * w0 * w0 - 2.0 * k * k) / a0) as f32,
            a2: ((k * k - two_zeta_w0 * k + w0 * w0) / a0) as f32,
        };
    }
    out
}

/// The corner for a host rate.
pub fn corner(sr: f32) -> f64 {
    CORNER_HZ.min(CORNER_OF_SR * f64::from(sr))
}

/// One channel's up and down filters.
#[derive(Debug, Clone, Default)]
pub struct Oversampler {
    up: [Biquad; ORDER / 2],
    down: [Biquad; ORDER / 2],
}

impl Oversampler {
    pub fn prepare(&mut self, sr: f32) {
        let c = chebyshev(corner(sr), f64::from(sr) * FACTOR as f64);
        for (f, k) in self.up.iter_mut().zip(c) {
            *f = Biquad::new(k);
        }
        for (f, k) in self.down.iter_mut().zip(c) {
            *f = Biquad::new(k);
        }
    }

    pub fn reset(&mut self) {
        self.up.iter_mut().chain(self.down.iter_mut()).for_each(Biquad::reset);
    }

    /// One host sample up to `FACTOR` samples (the zeros' lost energy made good).
    #[inline]
    pub fn up(&mut self, x: f32, out: &mut [f32; FACTOR]) {
        for (k, o) in out.iter_mut().enumerate() {
            let mut v = if k == 0 { x * FACTOR as f32 } else { 0.0 };
            for f in &mut self.up {
                v = f.process_sample(v);
            }
            *o = v;
        }
    }

    /// `FACTOR` samples down to one host sample.
    #[inline]
    pub fn down(&mut self, x: &[f32; FACTOR]) -> f32 {
        let mut last = 0.0;
        for &s in x {
            let mut v = s;
            for f in &mut self.down {
                v = f.process_sample(v);
            }
            last = v;
        }
        last
    }
}
