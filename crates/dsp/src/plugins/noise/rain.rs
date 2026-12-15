//! Rain: randomly timed drops, each a tiny resonant "plink". Drops arrive as a Poisson process
//! (exponential gaps, kept exact while the rate moves by counting the rate's integral); each is a
//! short burst of noise ringing a two-pole band-pass whose centre glides a little (mostly up, as
//! a bubble's does), with its own pitch, level and place between the speakers. Up to [`VOICES`]
//! ring at once; a drop that finds none free takes the quietest one's place.

use super::rand::Rand;
use std::f32::consts::PI;

pub(crate) const VOICES: usize = 48;
/// Where a drop's ring is let go (its envelope as a fraction of the start): e^-6.
const END: f32 = 0.002_5;
/// The most the rate is held to, drops a second, and where drops stop growing louder as they get
/// rarer (below this rate each is as loud as it would be at this one).
pub(crate) const RATE_MAX: f32 = 6000.0;
pub(crate) const RATE_MIN: f32 = 3.0;
const RATE_LOUD: f32 = 40.0;
/// The power the drops make together at any rate (the bed's, 0.14 RMS, squared).
const POWER: f32 = 0.02;
/// Samples between a drop's frequency updates.
const GLIDE_EVERY: u32 = 8;

/// The shape of drops for a size `size` (-1 small … 1 large): decay time (s) and centre (Hz).
pub(crate) fn drop_shape(size: f32) -> (f32, f32) {
    let t = (size.clamp(-1.0, 1.0) + 1.0) * 0.5;
    (0.0012 * (0.025f32 / 0.0012).powf(t), 5500.0 * (700.0f32 / 5500.0).powf(t))
}

/// The most drops a second that size `size` allows without running out of voices.
pub(crate) fn rate_top(size: f32) -> f32 {
    let (tau, _) = drop_shape(size);
    (8.0 / tau).min(RATE_MAX)
}

/// The drops a second at grain travel `u` (0 … 1) for size `size`: from the most down to the
/// sparsest, geometrically.
pub(crate) fn rate_at(u: f32, size: f32) -> f32 {
    let top = rate_top(size);
    top * (RATE_MIN / top).powf(u.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Default)]
struct Plink {
    on: bool,
    /// The ring's envelope (starts 1, decays by `decay`), and the burst's, with its age.
    env: f32,
    decay: f32,
    burst: f32,
    burst_decay: f32,
    age: u32,
    gain: f32,
    pan: [f32; 2],
    /// The band-pass (TPT state variable): its states, damping and coefficients.
    ic: [f32; 2],
    k: f32,
    g: f32,
    a: [f32; 3],
    /// The centre, the glide's remaining share and its step, and the glide's reach.
    hz: f32,
    glide_left: f32,
    glide_step: f32,
    reach: f32,
}

pub(crate) struct Rain {
    voices: [Plink; VOICES],
    rng: Rand,
    sr: f32,
    /// The rate's integral so far, and the next drop's (exponential) due.
    acc: f64,
    due: f64,
    /// Plinks struck, ever.
    pub(crate) struck: u64,
}

impl Rain {
    pub(crate) fn new(seed: u64) -> Rain {
        let mut rng = Rand::new(seed ^ 0x5241_494E);
        let due = rng.exp1();
        Rain { voices: [Plink::default(); VOICES], rng, sr: 48_000.0, acc: 0.0, due, struck: 0 }
    }

    pub(crate) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.clear();
    }

    pub(crate) fn clear(&mut self) {
        self.voices.iter_mut().for_each(|v| v.on = false);
    }

    pub(crate) fn reseed(&mut self, seed: u64) {
        *self = Rain { sr: self.sr, ..Rain::new(seed) };
    }

    #[cfg(test)]
    pub(crate) fn active(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count()
    }

    fn strike(&mut self, rate: f32, size: f32) {
        let r = &mut self.rng;
        let (tau0, hz0) = drop_shape(size);
        let tau = tau0 * (0.6 + 0.9 * r.unit());
        let hz = (hz0 * 2f32.powf(1.4 * (r.unit() - 0.5))).clamp(250.0, 0.4 * self.sr);
        let q = (PI * hz * tau).clamp(1.5, 60.0);
        let burst_tau = (tau * 0.5).min(0.0006);
        let burst_n = burst_tau * self.sr;
        // The drop's energy (see the module text): its level makes the rate's power constant.
        let energy = (burst_n * 0.5 * PI * hz / (q * self.sr)).max(1e-4);
        let level = 10f32.powf(-0.7 * r.unit());
        let gain = level * (POWER * self.sr / (rate.max(RATE_LOUD) * energy)).sqrt();
        let pan = r.unit();
        let (pl, pr) = ((0.5 * PI * pan).cos(), (0.5 * PI * pan).sin());
        let reach = -0.2 + 0.85 * r.unit();
        let ring = (q / (PI * hz) * self.sr).max(1.0);
        let slot = self
            .voices
            .iter()
            .position(|v| !v.on)
            .or_else(|| self.voices.iter().enumerate().min_by(|a, b| a.1.env.total_cmp(&b.1.env)).map(|(i, _)| i));
        let Some(i) = slot else { return };
        self.voices[i] = Plink {
            on: true,
            env: 1.0,
            decay: (-1.0 / ring).exp(),
            burst: 1.0,
            burst_decay: (-1.0 / burst_n.max(1.0)).exp(),
            age: 0,
            gain,
            pan: [pl, pr],
            ic: [0.0; 2],
            k: 1.0 / q,
            g: 0.0,
            a: [0.0; 3],
            hz,
            glide_left: 1.0,
            glide_step: (-(GLIDE_EVERY as f32) / (0.8 * ring)).exp(),
            reach,
        };
        self.voices[i].retune(self.sr);
        self.struck += 1;
    }

    /// One sample of rain at `rate` drops a second of size `size` (-1 … 1): left and right.
    #[inline]
    pub(crate) fn tick(&mut self, rate: f32, size: f32) -> (f32, f32) {
        self.acc += f64::from(rate) / f64::from(self.sr);
        while self.acc >= self.due {
            self.acc -= self.due;
            self.due = self.rng.exp1();
            self.strike(rate, size);
        }
        let mut out = (0.0, 0.0);
        for v in &mut self.voices {
            if v.on {
                let y = v.tick(&mut self.rng, self.sr);
                out.0 += y * v.pan[0];
                out.1 += y * v.pan[1];
            }
        }
        out
    }
}

impl Plink {
    /// The band-pass for the centre now.
    fn retune(&mut self, sr: f32) {
        let f = (self.hz * (1.0 + self.reach * (1.0 - self.glide_left))).clamp(100.0, 0.45 * sr);
        self.g = (PI * f / sr).tan();
        self.a[0] = 1.0 / (1.0 + self.g * (self.g + self.k));
        self.a[1] = self.g * self.a[0];
        self.a[2] = self.g * self.a[1];
    }

    #[inline]
    fn tick(&mut self, rng: &mut Rand, sr: f32) -> f32 {
        if self.age.is_multiple_of(GLIDE_EVERY) {
            self.glide_left *= self.glide_step;
            self.retune(sr);
        }
        let attack = ((self.age + 1) as f32 * 0.25).min(1.0);
        let x = rng.white() * self.burst * attack;
        self.burst *= self.burst_decay;
        // The band-pass, unit gain at its centre.
        let v3 = x - self.ic[1];
        let v1 = self.a[0] * self.ic[0] + self.a[1] * v3;
        let v2 = self.ic[1] + self.a[1] * self.ic[0] + self.a[2] * v3;
        self.ic[0] = 2.0 * v1 - self.ic[0];
        self.ic[1] = 2.0 * v2 - self.ic[1];
        self.env *= self.decay;
        self.age += 1;
        if self.env < END {
            self.on = false;
        }
        self.k * v1 * self.gain
    }
}
