//! tg-match's filter: a linear-phase FIR made from a [`Plan`], and the convolution it runs as.
//!
//! **The kernel** has [`Sizes::taps`] taps (8192 up to 50 kHz, twice that for each doubling of
//! the rate, so it always spans about a sixth of a second: the correction keeps its shape down
//! to the lowest bands). It is designed by frequency sampling: the plan's gain is read at each
//! of the transform's frequencies, the inverse transform of those (real, so of zero phase) is the
//! impulse response around time 0, which is turned to the middle of the kernel and tapered by a
//! Hann window. The window costs a little smoothing (each frequency's gain becomes a quarter of
//! each neighbour's and half its own), nothing else: the gains stay inside the plan's limit, and
//! the delay is exactly half the taps at every frequency.
//!
//! **The convolution** is partitioned in the frequency domain (uniform partitions, overlap and
//! save): the sound is taken in blocks of [`Sizes::block`] samples, each block with the one
//! before it is transformed once, the last [`Sizes::parts`] such spectra are kept, and a block of
//! output is the inverse transform of their products with the kernel's partitions' spectra. A
//! block of output is ready when its block of input is complete, so the convolution adds one
//! block of delay to the kernel's half: [`Sizes::latency`].
//!
//! Everything here is sized when it is made; designing and convolving allocate nothing. A design
//! is three steps ([`Designer::spectrum`], [`Designer::impulse`], [`Designer::partitions`]) so
//! the device can spread it over three blocks.

use super::curve::Plan;
use super::profile::band_pos;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

/// The kernel's and the convolution's sizes at a sample rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    /// The kernel's length (a power of two; its middle tap is at half of it).
    pub taps: usize,
    /// Samples in a block.
    pub block: usize,
    /// Partitions of the kernel (`taps / block`).
    pub parts: usize,
}

/// Partitions of a kernel.
const PARTS: usize = 32;

impl Sizes {
    pub fn at(sample_rate: f32) -> Sizes {
        let doublings = (sample_rate / 50_000.0).max(1.0).log2().ceil().clamp(0.0, 4.0) as u32;
        let taps = 8192usize << doublings;
        Sizes { taps, block: taps / PARTS, parts: PARTS }
    }

    /// The delay of the kernel and the convolution together, samples.
    pub fn latency(&self) -> usize {
        self.taps / 2 + self.block
    }

    /// Complex numbers kept of a block's spectrum (the half up to the top frequency).
    pub fn bins(&self) -> usize {
        self.block + 1
    }

    /// Complex numbers in a kernel's spectra.
    pub fn kernel_len(&self) -> usize {
        self.parts * self.bins()
    }
}

/// Makes kernels (see the module notes).
pub struct Designer {
    sizes: Sizes,
    /// Each design frequency's place among the bands (0 Hz … the top frequency).
    places: Vec<f32>,
    window: Vec<f32>,
    inverse: Arc<dyn Fft<f32>>,
    forward: Arc<dyn Fft<f32>>,
    /// The design's spectrum, then its impulse response (in the real parts).
    work: Vec<Complex<f32>>,
    part: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl Designer {
    pub fn new(sample_rate: f32) -> Designer {
        let sizes = Sizes::at(sample_rate);
        let mut planner = FftPlanner::<f32>::new();
        let inverse = planner.plan_fft_inverse(sizes.taps);
        let forward = planner.plan_fft_forward(2 * sizes.block);
        let scratch = vec![Complex::default(); inverse.get_inplace_scratch_len().max(forward.get_inplace_scratch_len())];
        let step = std::f64::consts::TAU / sizes.taps as f64;
        Designer {
            sizes,
            places: (0..=sizes.taps / 2).map(|k| band_pos(k as f32 * sample_rate / sizes.taps as f32)).collect(),
            window: (0..sizes.taps).map(|n| (0.5 - 0.5 * (step * n as f64).cos()) as f32).collect(),
            inverse,
            forward,
            work: vec![Complex::default(); sizes.taps],
            part: vec![Complex::default(); 2 * sizes.block],
            scratch,
        }
    }

    pub fn sizes(&self) -> Sizes {
        self.sizes
    }

    /// Step one: `plan`'s gains at the design's frequencies, as the spectrum of a response
    /// centred on the kernel's middle (each frequency's sign alternates: half the taps of delay).
    pub fn spectrum(&mut self, plan: &Plan) {
        let taps = self.sizes.taps;
        for (k, place) in self.places.iter().enumerate() {
            let gain = (plan.full_db(*place) * (std::f32::consts::LN_10 / 20.0)).exp();
            let v = Complex::new(if k % 2 == 0 { gain } else { -gain }, 0.0);
            if let Some(w) = self.work.get_mut(k) {
                *w = v;
            }
            // The other half of the spectrum mirrors it.
            if k > 0
                && let Some(w) = self.work.get_mut(taps - k)
            {
                *w = v;
            }
        }
    }

    /// Step two: the spectrum's impulse response, windowed.
    pub fn impulse(&mut self) {
        self.inverse.process_with_scratch(&mut self.work, &mut self.scratch);
        let scale = 1.0 / self.sizes.taps as f32;
        for (w, win) in self.work.iter_mut().zip(&self.window) {
            *w = Complex::new(w.re * scale * win, 0.0);
        }
    }

    /// Step three: the impulse response's partitions' spectra into `kernel`
    /// ([`Sizes::kernel_len`] long).
    pub fn partitions(&mut self, kernel: &mut [Complex<f32>]) {
        let (block, bins) = (self.sizes.block, self.sizes.bins());
        for (taps, spectrum) in self.work.chunks_exact(block).zip(kernel.chunks_exact_mut(bins)) {
            self.part.fill(Complex::default());
            self.part.iter_mut().zip(taps).for_each(|(p, t)| *p = *t);
            self.forward.process_with_scratch(&mut self.part, &mut self.scratch);
            spectrum.iter_mut().zip(&self.part).for_each(|(s, p)| *s = *p);
        }
    }

    /// All three steps at once (not in realtime: when the device starts).
    pub fn design(&mut self, plan: &Plan, kernel: &mut [Complex<f32>]) {
        self.spectrum(plan);
        self.impulse();
        self.partitions(kernel);
    }

    /// The impulse response of the last design, after step two (for tests and curious eyes).
    pub fn taps(&self) -> impl Iterator<Item = f32> + '_ {
        self.work.iter().map(|c| c.re)
    }
}

/// The convolution's transforms and what they work in, shared by the channels.
pub struct Convolver {
    sizes: Sizes,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    work: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl Convolver {
    pub fn new(sizes: Sizes) -> Convolver {
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(2 * sizes.block);
        let inverse = planner.plan_fft_inverse(2 * sizes.block);
        let scratch = vec![Complex::default(); inverse.get_inplace_scratch_len().max(forward.get_inplace_scratch_len())];
        Convolver { sizes, forward, inverse, work: vec![Complex::default(); 2 * sizes.block], scratch }
    }

    /// The spectrum of `input` (two blocks: the one before and the one just completed) into
    /// `spectrum` ([`Sizes::bins`] long).
    pub fn analyse(&mut self, input: &[f32], spectrum: &mut [Complex<f32>]) {
        self.work.iter_mut().zip(input).for_each(|(w, x)| *w = Complex::new(*x, 0.0));
        self.forward.process_with_scratch(&mut self.work, &mut self.scratch);
        spectrum.iter_mut().zip(&self.work).for_each(|(s, w)| *s = *w);
    }

    /// A block of output into `out`: the spectra in `history` (the last [`Sizes::parts`]
    /// blocks', the newest at `newest`, each [`Sizes::bins`] long) through `kernel`.
    pub fn render(&mut self, history: &[Complex<f32>], newest: usize, kernel: &[Complex<f32>], out: &mut [f32]) {
        let (block, bins, parts) = (self.sizes.block, self.sizes.bins(), self.sizes.parts);
        self.work.fill(Complex::default());
        for (age, k) in kernel.chunks_exact(bins).enumerate() {
            let at = ((newest + parts - age % parts) % parts) * bins;
            let Some(x) = history.get(at..at + bins) else { continue };
            for (sum, (x, k)) in self.work.iter_mut().zip(x.iter().zip(k)) {
                *sum += x * k;
            }
        }
        // The upper half of a real signal's spectrum mirrors the lower.
        for k in 1..block {
            let v = self.work.get(k).copied().unwrap_or_default().conj();
            if let Some(w) = self.work.get_mut(2 * block - k) {
                *w = v;
            }
        }
        self.inverse.process_with_scratch(&mut self.work, &mut self.scratch);
        let scale = 0.5 / block as f32;
        out.iter_mut().zip(self.work.iter().skip(block)).for_each(|(o, w)| *o = w.re * scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::matching::profile::BANDS;

    fn plan(db: impl Fn(usize) -> f32) -> Plan {
        Plan { shape: std::array::from_fn(db), from: 0.0, to: (BANDS - 1) as f32, level_db: 0.0, side_db: 0.0 }
    }

    /// The kernel's gain at `hz`, dB, by its taps' transform there.
    fn gain_db(d: &Designer, hz: f32, rate: f32) -> f32 {
        let w = std::f64::consts::TAU * f64::from(hz) / f64::from(rate);
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (n, t) in d.taps().enumerate() {
            re += f64::from(t) * (w * n as f64).cos();
            im -= f64::from(t) * (w * n as f64).sin();
        }
        (10.0 * (re * re + im * im).log10()) as f32
    }

    #[test]
    fn the_sizes_follow_the_rate() {
        assert_eq!(Sizes::at(44_100.0).taps, 8192);
        assert_eq!(Sizes::at(48_000.0), Sizes { taps: 8192, block: 256, parts: 32 });
        assert_eq!(Sizes::at(96_000.0).taps, 16_384);
        assert_eq!(Sizes::at(192_000.0).taps, 32_768);
        assert_eq!(Sizes::at(48_000.0).latency(), 4096 + 256);
    }

    #[test]
    fn the_kernel_is_symmetric_and_has_the_plans_gains() {
        let rate = 48_000.0;
        let mut d = Designer::new(rate);
        // Two decibels up under 200 Hz, three down over 2 kHz, a ramp between (bands 22 to 42).
        let p = plan(|i| 2.0 - 5.0 * ((i as f32 - 22.0) / 20.0).clamp(0.0, 1.0));
        d.spectrum(&p);
        d.impulse();
        let taps: Vec<f32> = d.taps().collect();
        let n = taps.len();
        assert_eq!(taps[0], 0.0);
        assert!((1..n / 2).all(|k| (taps[n / 2 - k] - taps[n / 2 + k]).abs() < 1e-6), "symmetric about its middle: linear phase");
        for hz in [40.0, 100.0, 320.0, 700.0, 1500.0, 5000.0, 15_000.0] {
            let want = p.full_db(band_pos(hz));
            assert!((gain_db(&d, hz, rate) - want).abs() < 0.05, "{hz}: {} for {want}", gain_db(&d, hz, rate));
        }
    }

    #[test]
    fn the_convolution_is_the_kernel_applied_a_block_late() {
        let rate = 48_000.0;
        let mut d = Designer::new(rate);
        let sizes = d.sizes();
        let p = plan(|i| if i > 40 { -6.0 } else { 3.0 });
        let mut kernel = vec![Complex::default(); sizes.kernel_len()];
        d.design(&p, &mut kernel);
        let taps: Vec<f32> = d.taps().collect();
        // A click through the convolution, block by block.
        let mut conv = Convolver::new(sizes);
        let mut history = vec![Complex::default(); sizes.kernel_len()];
        let mut input = vec![0.0f32; 2 * sizes.block];
        let mut out = vec![0.0f32; sizes.block];
        let mut heard = Vec::new();
        for b in 0..sizes.parts + 2 {
            input.copy_within(sizes.block.., 0);
            input[sizes.block..].fill(0.0);
            if b == 0 {
                input[sizes.block + 5] = 1.0;
            }
            let newest = b % sizes.parts;
            conv.analyse(&input, &mut history[newest * sizes.bins()..(newest + 1) * sizes.bins()]);
            conv.render(&history, newest, &kernel, &mut out);
            heard.extend_from_slice(&out);
        }
        // The block of output is the block of input's: the click's response starts at its place.
        let off = heard.iter().skip(5).zip(&taps).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-5, "{off}");
        assert!(heard.iter().take(5).all(|v| v.abs() < 1e-5));
    }
}
