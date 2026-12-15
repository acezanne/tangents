//! The colour of the noise: white through a ladder of one-pole sections, each a pole with a zero
//! a fixed ratio above it (below it, for a rising spectrum), the poles half an octave apart from
//! 8 Hz up. Every pair bends the spectrum by `ratio` dB-wise, so a ladder of them slopes evenly:
//! `slope` dB per octave anywhere from -12 (a dark rumble) through -6 (brown), -3 (pink), 0
//! (white), +3 (blue) to +6 (violet), by moving the zeros alone. Poles are fixed, so a sweep is
//! smooth. A table of gains, built when the sample rate is known, keeps the loudness (as the
//! K-weighted level) the same at every slope.

use std::f64::consts::PI;

/// Most sections (poles up to 0.45 of the sample rate, 192 kHz at most).
pub(crate) const MAX_SECTIONS: usize = 32;
/// The poles' spacing, in octaves, and the lowest.
const SPACING: f64 = 0.5;
const LOWEST_HZ: f64 = 8.0;
/// The slopes the gain table covers (dB per octave), and its step.
pub(crate) const SLOPE_MIN: f32 = -12.0;
pub(crate) const SLOPE_MAX: f32 = 6.0;
const STEP: f32 = 0.25;
const TABLE: usize = ((SLOPE_MAX - SLOPE_MIN) / STEP) as usize + 1;
/// The K-weighted RMS the output has at every slope (before the level), and the raw RMS it never
/// exceeds (a deep rumble would otherwise be pushed up by the weighting forgetting it).
pub(crate) const TARGET_RMS: f32 = 0.14;
const RAW_RMS_MAX: f32 = 0.30;

pub(crate) struct Colour {
    sr: f64,
    n: usize,
    /// The poles' denominators (`a1`) and cotangents (`1/tan(pi p / sr)`).
    a1: [f64; MAX_SECTIONS],
    cp: [f64; MAX_SECTIONS],
    pole_hz: [f64; MAX_SECTIONS],
    b0: [f64; MAX_SECTIONS],
    b1: [f64; MAX_SECTIONS],
    z: [[f64; MAX_SECTIONS]; 2],
    gains: [f32; TABLE],
    /// The slope set now.
    slope: f32,
    /// The top sections' correction (see `zero`): strength and where it starts (of the rate).
    ba: f64,
    bb: f64,
}

/// The pairs' zero/pole ratio for `slope` dB per octave.
fn ratio(slope: f64) -> f64 {
    10f64.powf(-slope * SPACING / 20.0)
}

impl Colour {
    pub(crate) fn new() -> Colour {
        let mut c = Colour {
            sr: 48_000.0,
            n: 0,
            a1: [0.0; MAX_SECTIONS],
            cp: [1.0; MAX_SECTIONS],
            pole_hz: [0.0; MAX_SECTIONS],
            b0: [1.0; MAX_SECTIONS],
            b1: [0.0; MAX_SECTIONS],
            z: [[0.0; MAX_SECTIONS]; 2],
            gains: [1.0; TABLE],
            slope: -3.0,
            ba: 1.0,
            bb: 0.03,
        };
        c.prepare(48_000.0);
        c
    }

    pub(crate) fn prepare(&mut self, sr: f32) {
        self.sr = f64::from(sr);
        self.n = 0;
        for k in 0..MAX_SECTIONS {
            let hz = LOWEST_HZ * 2f64.powf(k as f64 * SPACING);
            if hz > 0.45 * self.sr {
                break;
            }
            let cp = 1.0 / (PI * hz / self.sr).tan();
            self.pole_hz[k] = hz;
            self.cp[k] = cp;
            self.a1[k] = (1.0 - cp) / (1.0 + cp);
            self.n = k + 1;
        }
        self.z = [[0.0; MAX_SECTIONS]; 2];
        self.build_table();
        let s = self.slope;
        self.set_slope(s);
    }

    pub(crate) fn reset(&mut self) {
        self.z = [[0.0; MAX_SECTIONS]; 2];
    }

    /// The zeros' coefficients for ratio `r` of section `k`: `(b0, b1)`. The sections near the
    /// sample rate's top bend less than the rest (their exponent falls with the square of how far
    /// up they are), which cancels the droop the bilinear map and the missing poles above would
    /// otherwise leave (fitted: within 0.85 dB of a straight line from 40 Hz to 16 kHz at
    /// 44.1, 48 and 96 kHz, at any slope).
    fn zero(&self, k: usize, r: f64) -> (f64, f64) {
        let x = ((self.pole_hz[k] / self.sr - self.bb) / (0.45 - self.bb)).max(0.0);
        let r = r.powf(1.0 - self.ba * x * x);
        let hz = (self.pole_hz[k] * r).min(0.49 * self.sr);
        let cz = 1.0 / (PI * hz / self.sr).tan();
        let d = 1.0 + self.cp[k];
        ((1.0 + cz) / d, (1.0 - cz) / d)
    }

    /// Bends the spectrum to `slope` dB per octave (-12 … +6).
    pub(crate) fn set_slope(&mut self, slope: f32) {
        let slope = slope.clamp(SLOPE_MIN, SLOPE_MAX);
        self.slope = slope;
        let r = ratio(f64::from(slope));
        for k in 0..self.n {
            let (b0, b1) = self.zero(k, r);
            self.b0[k] = b0;
            self.b1[k] = b1;
        }
    }

    /// The gain that holds the loudness at `slope`.
    pub(crate) fn gain(&self, slope: f32) -> f32 {
        let x = ((slope.clamp(SLOPE_MIN, SLOPE_MAX) - SLOPE_MIN) / STEP).clamp(0.0, (TABLE - 1) as f32);
        let i = (x as usize).min(TABLE - 2);
        let f = x - i as f32;
        self.gains[i] * (1.0 - f) + self.gains[i + 1] * f
    }

    /// One sample of white `x` on channel `ch` (0 or 1), coloured (unit gain at DC).
    #[inline]
    pub(crate) fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch & 1];
        let mut v = f64::from(x);
        for k in 0..self.n {
            let y = self.b0[k] * v + z[k];
            z[k] = self.b1[k] * v - self.a1[k] * y;
            v = y;
        }
        v as f32
    }

    /// Power of the ladder at digital frequency `w` for ratio `r`, and the weights' power gains.
    fn power(&self, w: f64, r: f64) -> f64 {
        let (c, s) = (w.cos(), w.sin());
        let mut p = 1.0;
        for k in 0..self.n {
            let (b0, b1) = self.zero(k, r);
            let num = (b0 + b1 * c).powi(2) + (b1 * s).powi(2);
            let den = (1.0 + self.a1[k] * c).powi(2) + (self.a1[k] * s).powi(2);
            p *= num / den;
        }
        p
    }

    fn build_table(&mut self) {
        const POINTS: usize = 200;
        let top = 24_000f64.min(0.49 * self.sr);
        let lo = 10f64;
        let dl = (top / lo).ln() / POINTS as f64;
        for i in 0..TABLE {
            let r = ratio(f64::from(SLOPE_MIN + STEP * i as f32));
            let (mut kw, mut raw) = (0.0, 0.0);
            for j in 0..POINTS {
                let f = lo * (dl * (j as f64 + 0.5)).exp();
                let hp = {
                    let a = (f / 20.0).powi(4);
                    a / (1.0 + a)
                };
                let p = self.power(2.0 * PI * f / self.sr, r) * hp;
                let (a, b) = ((f / 38.0).powi(4), (f / 1700.0).powi(2));
                let weight = a / (1.0 + a) * (1.0 + 2.51 * b) / (1.0 + b);
                // Power per Hz of a unit-variance white is 2 / sr.
                raw += p * f * dl * 2.0 / self.sr;
                kw += p * weight * f * dl * 2.0 / self.sr;
            }
            let g = f64::from(TARGET_RMS) / kw.max(1e-30).sqrt();
            let cap = f64::from(RAW_RMS_MAX) / raw.max(1e-30).sqrt();
            self.gains[i] = g.min(cap) as f32;
        }
    }
}
