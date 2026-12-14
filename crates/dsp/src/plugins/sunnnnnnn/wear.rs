//! tg-sunnnnnnn's condition: the analog wear of the amp, from mint (0) to trash (1), every
//! part of it a function of the instance's serial number (its seed) and the timeline position,
//! so a bounce wears exactly as the live transport does.
//!
//! What it scales:
//! - **sag**: how far the supply droops under load, and how slowly it recovers;
//! - **the output tubes**: a mismatch between the push-pull pair (asymmetry: even harmonics)
//!   and a slow wander of their bias and of the point where they break up;
//! - **the tone stack**: its parts drift slowly, by a few per cent;
//! - **hum** (60 Hz mains: the heaters' 60 Hz and the rectified supply's 120 Hz ripple with its
//!   harmonics, the ripple growing with the load) and **hiss** (at the first tube's grid, so the
//!   volumes amplify it);
//! - from 0.6 up only: **dirty pots** (now and then, and often while a knob moves, the signal
//!   drops out for a few milliseconds with a scratch), and **microphonic tubes** (a hard
//!   transient rings the first tube at a couple of kilohertz for a quarter second).
//!
//! At 0 none of this is there: no noise is added at all.

use std::f32::consts::TAU;

/// The hiss at the first grid at full trash (input units, rms-ish).
pub const HISS: f32 = 1e-4;
/// The heaters' hum at the first grid at full trash.
pub const HEATER: f32 = 1.2e-5;
/// The supply's ripple at the output stage at full trash (of full power).
pub const RIPPLE: f32 = 2.5e-3;
/// Where the pots and the microphonics begin.
pub const ROUGH_FROM: f32 = 0.6;

/// A well-mixed 64-bit hash of `n` in stream `salt`.
#[inline]
pub fn hash(n: u64, salt: u64) -> u64 {
    let mut z = n ^ salt.wrapping_mul(0xD6E8_FEB8_6659_FD93).rotate_left(17);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    z = (z ^ (z >> 29)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    z ^ (z >> 31)
}

/// Uniform in 0 … 1 from a hash.
#[inline]
pub fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / 16_777_216.0
}

/// White noise in -1 … 1 at sample `n` of stream `salt`.
#[inline]
pub fn white(n: i64, salt: u64) -> f32 {
    2.0 * unit(hash(n as u64, salt)) - 1.0
}

/// A smooth random wander in -1 … 1 at time `t` (in its own periods): eased value noise.
pub fn wander(t: f64, salt: u64) -> f32 {
    let k = t.floor();
    let f = (t - k) as f32;
    let e = f * f * (3.0 - 2.0 * f);
    let a = 2.0 * unit(hash(k as i64 as u64, salt)) - 1.0;
    let b = 2.0 * unit(hash((k as i64 + 1) as u64, salt)) - 1.0;
    a + (b - a) * e
}

/// The slow state of the wear at one moment (refreshed every few milliseconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slow {
    /// The output tubes' idle point, as a factor (1: as designed).
    pub bias: f32,
    /// Their mismatch (one tube this much stronger, the other weaker).
    pub mismatch: f32,
    /// Where the plates saturate, as a factor.
    pub headroom: f32,
    /// The tone stack's parts, as factors (treble, bass, mid caps; slope resistor).
    pub stack: [f64; 4],
    /// How deep the supply droops under full load, and how fast it recovers (ms).
    pub sag: f32,
    pub recover_ms: f32,
}

/// The wear of an instance: its seed and condition.
#[derive(Debug, Clone, Copy)]
pub struct Wear {
    pub seed: u64,
    /// The microphonic rings' frequencies (Hz), fixed per instance.
    pub ring_hz: [f32; 2],
    /// The mismatch's sign and size, fixed per instance (-1 … 1).
    pub mismatch: f32,
}

impl Wear {
    pub fn new(serial: u32) -> Wear {
        let seed = hash(u64::from(serial), 0x7375_6E6E);
        let r = |k: u64| unit(hash(k, seed));
        let ring = 1900.0 + 1100.0 * r(1);
        let m = 2.0 * r(2) - 1.0;
        Wear { seed, ring_hz: [ring, ring * (1.31 + 0.12 * r(3))], mismatch: if m.abs() < 0.35 { 0.35f32.copysign(m) } else { m } }
    }

    /// The slow state at `seconds` along the timeline, condition `c`.
    pub fn slow(&self, seconds: f64, c: f32) -> Slow {
        let c = c.clamp(0.0, 1.0);
        let w = |period: f64, salt: u64| wander(seconds / period, self.seed ^ salt);
        let mut stack = [1.0; 4];
        for (i, s) in stack.iter_mut().enumerate() {
            *s = 1.0 + f64::from(0.06 * c * w(13.0 + 4.0 * i as f64, 0x100 + i as u64));
        }
        Slow {
            bias: 1.0 + c * (0.12 * self.mismatch.signum() + 0.22 * w(7.0, 0x11)),
            mismatch: c * (0.02 + 0.10 * self.mismatch.abs()) * self.mismatch.signum() + 0.03 * c * w(11.0, 0x12),
            headroom: 1.0 - c * (0.06 + 0.05 * w(5.0, 0x13)),
            stack,
            sag: 0.06 + 0.26 * c,
            recover_ms: 60.0 + 380.0 * c,
        }
    }

    /// The mains hum at timeline sample `n` (`sr`): the heaters' 60 Hz and the ripple's 120 Hz
    /// family, as (at the first grid, at the output stage), each peaking near one.
    pub fn hum(&self, n: i64, sr: f32) -> (f32, f32) {
        let t = n as f64 / f64::from(sr);
        let at = |hz: f64, phase: f32| (TAU * ((t * hz).fract() as f32 + phase)).sin();
        let heater = at(60.0, 0.0);
        // A rectified supply's ripple: a sawtooth-like wave at twice the mains (the filter
        // caps charged at each peak, drained between).
        let ripple = 0.62 * at(120.0, 0.1) + 0.24 * at(240.0, 0.27) + 0.12 * at(360.0, 0.4) + 0.07 * at(480.0, 0.55) + 0.12 * heater;
        (heater, ripple)
    }

    /// How rough the condition is past [`ROUGH_FROM`]: 0 … 1.
    pub fn rough(c: f32) -> f32 {
        ((c - ROUGH_FROM) / (1.0 - ROUGH_FROM)).clamp(0.0, 1.0)
    }

    /// Whether a dirty pot drops out in chunk `chunk` (of `chunk_len` samples at `sr`), given
    /// the roughness and whether a knob is moving: its length (samples) and depth.
    pub fn crackle(&self, chunk: i64, chunk_len: usize, sr: f32, rough: f32, moving: bool) -> Option<(usize, f32)> {
        if rough <= 0.0 {
            return None;
        }
        // Events a second: a few at rest at full trash, many while a knob turns.
        let rate = rough * rough * 1.2 + if moving { 30.0 * rough } else { 0.0 };
        let p = rate * chunk_len as f32 / sr;
        let h = hash(chunk as u64, self.seed ^ 0xC4AC);
        if unit(h) >= p {
            return None;
        }
        let len = (sr * (0.001 + 0.007 * unit(hash(h, 1)))) as usize;
        Some((len.max(1), 0.2 + 0.55 * rough * unit(hash(h, 2))))
    }
}

/// The two-pole ring of a microphonic tube: excited by transients, rings at its own pitch.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ring {
    a1: [f32; 2],
    a2: f32,
    y: [[f32; 2]; 2],
}

impl Ring {
    pub fn prepare(&mut self, hz: [f32; 2], sr: f32) {
        // About a quarter second to die away by 60 dB.
        let r = (-6.9 / (0.25 * sr)).exp();
        for (a, f) in self.a1.iter_mut().zip(hz) {
            *a = 2.0 * r * (TAU * f.min(0.45 * sr) / sr).cos();
        }
        self.a2 = -r * r;
        self.y = [[0.0; 2]; 2];
    }

    pub fn reset(&mut self) {
        self.y = [[0.0; 2]; 2];
    }

    #[inline]
    pub fn run(&mut self, kick: f32) -> f32 {
        let mut out = 0.0;
        for (k, y) in self.y.iter_mut().enumerate() {
            let v = crate::util::flush(self.a1[k] * y[0] + self.a2 * y[1] + kick);
            y[1] = y[0];
            y[0] = v;
            out += v;
        }
        out
    }

    pub fn quiet(&self) -> bool {
        self.y.iter().flatten().all(|v| *v == 0.0)
    }
}
