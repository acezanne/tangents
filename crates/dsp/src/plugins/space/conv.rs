//! tg-space's convolution: zero latency, the work spread evenly across blocks.
//!
//! An impulse response `h` of length `L` is cut three ways (after the two-stage scheme of
//! HiFi-LoFi's FFTConvolver, MIT; this is our own code, not a port):
//!
//! - **direct**: taps `[0, H)` as a plain FIR on the input history, sample by sample: the first
//!   output sample already carries the response's first tap (no latency), and the result does
//!   not depend on how the host cuts its blocks;
//! - **head**: taps `[H, 2T)` in partitions of `H` (FFT size `2H`), uniformly partitioned
//!   overlap-add: when a block of `H` inputs completes, its spectrum enters the head's delay
//!   line and the next block's output is computed at once from the blocks before it (partition
//!   `k` meets the block `k` back: the newest block is handled by the direct part);
//! - **tail**: taps `[2T, L)` in partitions of `T` (FFT size `2T`). Input block `j` (samples
//!   `jT .. jT+T`) first sounds at `jT + 2T`, so its work can wait until the block is complete
//!   and still have `T` samples of time: it is cut into `T/H` steps, one per head block (the
//!   forward FFT, slices of the partitions' multiply-adds, the inverse FFT), so no block pays
//!   for a whole tail at once.
//!
//! Stereo is computed two at a time: the left and right inputs go through one complex FFT as
//! `l + i·r` (split by symmetry), and both outputs come back through one inverse FFT. A path
//! goes from an input to an output: one per side for a mono or stereo response, four for a
//! true-stereo one (left to left, left to right, right to left, right to right).
//!
//! A [`Kernel`] (the response's spectra) is built off the audio thread and shared; a [`Conv`]
//! (its running state) too, so processing never allocates.

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

type C = Complex<f32>;

/// The direct part's length and the head's partition (samples).
pub const H: usize = 64;
/// The tail's partition (samples).
pub const T: usize = 1024;
/// Tail steps per tail block.
const STEPS: usize = T / H;

/// One path of a response: from input `input` to output `output`.
pub struct Path {
    pub input: usize,
    pub output: usize,
    /// Taps `[0, H)`, reversed (for a dot product with the history in time order).
    direct_rev: Vec<f32>,
    /// Head partitions 1.. (each `H + 1` bins), one after another.
    head: Vec<C>,
    /// Tail partitions (each `T + 1` bins), one after another.
    tail: Vec<C>,
}

/// An impulse response's spectra, ready to run (immutable; shared).
pub struct Kernel {
    pub paths: Vec<Path>,
    head_parts: usize,
    tail_parts: usize,
    /// The response's length (samples).
    pub len: usize,
    fft_h: Arc<dyn Fft<f32>>,
    ifft_h: Arc<dyn Fft<f32>>,
    fft_t: Arc<dyn Fft<f32>>,
    ifft_t: Arc<dyn Fft<f32>>,
    scratch_len: usize,
}

/// The spectrum (bins `0..=size/2`) of real `x` zero-padded to `size`.
fn spectrum(fft: &dyn Fft<f32>, x: &[f32], size: usize, scratch: &mut Vec<C>) -> Vec<C> {
    let mut buf: Vec<C> = (0..size).map(|i| C::new(x.get(i).copied().unwrap_or(0.0), 0.0)).collect();
    scratch.resize(fft.get_inplace_scratch_len(), C::default());
    fft.process_with_scratch(&mut buf, scratch);
    buf.truncate(size / 2 + 1);
    buf
}

impl Kernel {
    /// The kernel of `paths`: `(input, output, taps)` each.
    pub fn new(paths: &[(usize, usize, &[f32])]) -> Kernel {
        let mut planner = FftPlanner::<f32>::new();
        let (fft_h, ifft_h) = (planner.plan_fft_forward(2 * H), planner.plan_fft_inverse(2 * H));
        let (fft_t, ifft_t) = (planner.plan_fft_forward(2 * T), planner.plan_fft_inverse(2 * T));
        let len = paths.iter().map(|p| p.2.len()).max().unwrap_or(0);
        let head_parts = (len.min(2 * T).saturating_sub(H)).div_ceil(H);
        let tail_parts = len.saturating_sub(2 * T).div_ceil(T);
        let mut scratch = Vec::new();
        let out = paths
            .iter()
            .map(|&(input, output, h)| {
                let tap = |i: usize| h.get(i).copied().unwrap_or(0.0);
                let direct_rev = (0..H).map(|j| tap(H - 1 - j)).collect();
                let mut head = Vec::with_capacity(head_parts * (H + 1));
                for k in 1..=head_parts {
                    let part: Vec<f32> = (0..H).map(|i| tap(k * H + i)).collect();
                    head.extend(spectrum(fft_h.as_ref(), &part, 2 * H, &mut scratch));
                }
                let mut tail = Vec::with_capacity(tail_parts * (T + 1));
                for k in 0..tail_parts {
                    let part: Vec<f32> = (0..T).map(|i| tap(2 * T + k * T + i)).collect();
                    tail.extend(spectrum(fft_t.as_ref(), &part, 2 * T, &mut scratch));
                }
                Path { input: input.min(1), output: output.min(1), direct_rev, head, tail }
            })
            .collect();
        let scratch_len = [&fft_h, &ifft_h, &fft_t, &ifft_t].iter().map(|f| f.get_inplace_scratch_len()).max().unwrap_or(0);
        Kernel { paths: out, head_parts, tail_parts, len, fft_h, ifft_h, fft_t, ifft_t, scratch_len }
    }

    /// Bytes its spectra and taps take.
    pub fn bytes(&self) -> usize {
        self.paths.iter().map(|p| p.direct_rev.len() * 4 + (p.head.len() + p.tail.len()) * 8).sum()
    }
}

/// A kernel's running state (allocated with it, off the audio thread).
pub struct Conv {
    pub kernel: Arc<Kernel>,
    /// Samples since the start (or the last reset).
    pos: u64,
    /// Each input's last `H` samples, twice over (a contiguous window at any position).
    hist: [Vec<f32>; 2],
    w: usize,
    /// The head: this block's inputs, the delay line of block spectra (newest at `head_new`),
    /// the FFT stage's output for this block and the overlap into the next.
    head_in: [Vec<f32>; 2],
    head_fdl: [Vec<C>; 2],
    head_new: usize,
    head_out: [Vec<f32>; 2],
    head_ovl: [Vec<f32>; 2],
    /// The tail: inputs gathering, the block being worked on, its delay line, the sums, the
    /// result, and the output being played with the overlap into the next.
    tail_in: [Vec<f32>; 2],
    work_in: [Vec<f32>; 2],
    tail_fdl: [Vec<C>; 2],
    tail_new: usize,
    acc: [Vec<C>; 2],
    result: [Vec<f32>; 2],
    tail_out: [Vec<f32>; 2],
    tail_ovl: [Vec<f32>; 2],
    buf: Vec<C>,
    scratch: Vec<C>,
    hacc: [Vec<C>; 2],
    /// Complex multiply-adds done in the last head block (for the evenness test).
    pub work: u64,
}

fn zeros<T: Clone + Default>(n: usize) -> [Vec<T>; 2] {
    [vec![T::default(); n], vec![T::default(); n]]
}

impl Conv {
    pub fn new(kernel: Arc<Kernel>) -> Conv {
        let (hp, tp) = (kernel.head_parts.max(1), kernel.tail_parts.max(1));
        let scratch = vec![C::default(); kernel.scratch_len];
        Conv {
            pos: 0,
            hist: zeros(2 * H),
            w: 0,
            head_in: zeros(H),
            head_fdl: zeros(hp * (H + 1)),
            head_new: 0,
            head_out: zeros(H),
            head_ovl: zeros(H),
            tail_in: zeros(T),
            work_in: zeros(T),
            tail_fdl: zeros(tp * (T + 1)),
            tail_new: 0,
            acc: zeros(T + 1),
            result: zeros(2 * T),
            tail_out: zeros(T),
            tail_ovl: zeros(T),
            buf: vec![C::default(); 2 * T],
            scratch,
            hacc: zeros(H + 1),
            work: 0,
            kernel,
        }
    }

    /// Bytes its state takes.
    pub fn bytes(&self) -> usize {
        let f = |v: &[Vec<f32>; 2]| (v[0].len() + v[1].len()) * 4;
        let c = |v: &[Vec<C>; 2]| (v[0].len() + v[1].len()) * 8;
        f(&self.hist)
            + f(&self.head_in)
            + c(&self.head_fdl)
            + f(&self.head_out)
            + f(&self.head_ovl)
            + f(&self.tail_in)
            + f(&self.work_in)
            + c(&self.tail_fdl)
            + c(&self.acc)
            + f(&self.result)
            + f(&self.tail_out)
            + f(&self.tail_ovl)
            + (self.buf.len() + self.scratch.len()) * 8
            + c(&self.hacc)
    }

    /// Silence: every buffer zeroed, time back to the start.
    pub fn reset(&mut self) {
        for set in [&mut self.hist, &mut self.head_in, &mut self.head_out, &mut self.head_ovl, &mut self.tail_in, &mut self.work_in] {
            set.iter_mut().for_each(|v| v.fill(0.0));
        }
        for set in [&mut self.result, &mut self.tail_out, &mut self.tail_ovl] {
            set.iter_mut().for_each(|v| v.fill(0.0));
        }
        for set in [&mut self.head_fdl, &mut self.tail_fdl, &mut self.acc, &mut self.hacc] {
            set.iter_mut().for_each(|v| v.fill(C::default()));
        }
        (self.pos, self.w, self.head_new, self.tail_new, self.work) = (0, 0, 0, 0, 0);
    }

    /// Convolves `input` (left, right) into `out` (left, right), `n` samples, adding nothing:
    /// `out` is overwritten.
    pub fn process(&mut self, input: [&[f32]; 2], out: [&mut [f32]; 2], n: usize) {
        let [ol, or] = out;
        let n = n.min(input[0].len()).min(input[1].len()).min(ol.len()).min(or.len());
        for i in 0..n {
            if self.pos.is_multiple_of(H as u64) {
                self.block_start();
            }
            let (l, r) = (input[0][i], input[1][i]);
            let b = (self.pos % H as u64) as usize;
            let t = (self.pos % T as u64) as usize;
            // Inputs into the history, the head block and the tail block.
            self.w = (self.w + 1) % H;
            for (c, x) in [l, r].into_iter().enumerate() {
                self.hist[c][self.w] = x;
                self.hist[c][self.w + H] = x;
                self.head_in[c][b] = x;
                self.tail_in[c][t] = x;
            }
            let mut y = [self.head_out[0][b] + self.tail_out[0][t], self.head_out[1][b] + self.tail_out[1][t]];
            for p in &self.kernel.paths {
                let win = &self.hist[p.input][self.w + 1..self.w + 1 + H];
                y[p.output] += win.iter().zip(&p.direct_rev).map(|(a, b)| a * b).sum::<f32>();
            }
            ol[i] = y[0];
            or[i] = y[1];
            self.pos += 1;
        }
    }

    /// At a head block's start: the block before into the head's delay line, this block's FFT
    /// output, and one step of the tail.
    fn block_start(&mut self) {
        self.work = 0;
        if self.pos > 0 {
            self.head_block();
        }
        if self.kernel.tail_parts > 0 {
            self.tail_step();
        }
    }

    fn head_block(&mut self) {
        let k = Arc::clone(&self.kernel);
        let hp = k.head_parts;
        if hp == 0 {
            return;
        }
        // The completed block's spectra, both inputs in one FFT.
        let n = 2 * H;
        let buf = &mut self.buf[..n];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = if i < H { C::new(self.head_in[0][i], self.head_in[1][i]) } else { C::default() };
        }
        k.fft_h.process_with_scratch(buf, &mut self.scratch);
        self.head_new = (self.head_new + 1) % hp;
        let at = self.head_new * (H + 1);
        let [a, b] = &mut self.head_fdl;
        split(buf, [&mut a[at..at + H + 1], &mut b[at..at + H + 1]]);
        // This block's output from the blocks before it: partition `p` (1..) meets the block
        // `p` back, the newest being 1 back.
        self.hacc.iter_mut().for_each(|a| a.fill(C::default()));
        for path in &k.paths {
            for p in 1..=hp {
                let age = p - 1;
                let slot = (self.head_new + hp - age % hp) % hp;
                let x = &self.head_fdl[path.input][slot * (H + 1)..(slot + 1) * (H + 1)];
                let h = &path.head[(p - 1) * (H + 1)..p * (H + 1)];
                mac(&mut self.hacc[path.output], x, h);
            }
            self.work += (hp * (H + 1)) as u64;
        }
        let buf = &mut self.buf[..n];
        join(buf, [&self.hacc[0], &self.hacc[1]]);
        k.ifft_h.process_with_scratch(buf, &mut self.scratch);
        let scale = 1.0 / n as f32;
        for i in 0..H {
            self.head_out[0][i] = buf[i].re * scale + self.head_ovl[0][i];
            self.head_out[1][i] = buf[i].im * scale + self.head_ovl[1][i];
            self.head_ovl[0][i] = buf[i + H].re * scale;
            self.head_ovl[1][i] = buf[i + H].im * scale;
        }
    }

    /// One of the tail's `T/H` steps (see the module notes).
    fn tail_step(&mut self) {
        let k = Arc::clone(&self.kernel);
        let tp = k.tail_parts;
        let s = ((self.pos / H as u64) % STEPS as u64) as usize;
        if s == 0 && self.pos >= T as u64 {
            // The result of the block before is due now.
            if self.pos >= 2 * T as u64 {
                for c in 0..2 {
                    for i in 0..T {
                        self.tail_out[c][i] = self.result[c][i] + self.tail_ovl[c][i];
                        self.tail_ovl[c][i] = self.result[c][i + T];
                    }
                }
            }
            std::mem::swap(&mut self.tail_in, &mut self.work_in);
            let n = 2 * T;
            for (i, b) in self.buf[..n].iter_mut().enumerate() {
                *b = if i < T { C::new(self.work_in[0][i], self.work_in[1][i]) } else { C::default() };
            }
            k.fft_t.process_with_scratch(&mut self.buf[..n], &mut self.scratch);
            self.tail_new = (self.tail_new + 1) % tp;
            let at = self.tail_new * (T + 1);
            let [a, b] = &mut self.tail_fdl;
            split(&self.buf[..n], [&mut a[at..at + T + 1], &mut b[at..at + T + 1]]);
            self.acc.iter_mut().for_each(|a| a.fill(C::default()));
        }
        if self.pos < T as u64 {
            return;
        }
        // This step's slice of the partitions.
        let (from, to) = (s * tp / STEPS, (s + 1) * tp / STEPS);
        for path in &k.paths {
            for p in from..to {
                let slot = (self.tail_new + tp - p % tp) % tp;
                let x = &self.tail_fdl[path.input][slot * (T + 1)..(slot + 1) * (T + 1)];
                let h = &path.tail[p * (T + 1)..(p + 1) * (T + 1)];
                mac(&mut self.acc[path.output], x, h);
            }
            self.work += ((to - from) * (T + 1)) as u64;
        }
        if s == STEPS - 1 {
            let n = 2 * T;
            join(&mut self.buf[..n], [&self.acc[0], &self.acc[1]]);
            k.ifft_t.process_with_scratch(&mut self.buf[..n], &mut self.scratch);
            let scale = 1.0 / n as f32;
            for i in 0..n {
                self.result[0][i] = self.buf[i].re * scale;
                self.result[1][i] = self.buf[i].im * scale;
            }
        }
    }
}

/// `acc += x · h`, bin by bin.
fn mac(acc: &mut [C], x: &[C], h: &[C]) {
    for ((a, x), h) in acc.iter_mut().zip(x).zip(h) {
        *a += x * h;
    }
}

/// The spectra of two real signals from the FFT `z` of `left + i·right` (bins `0..=n/2`).
fn split(z: &[C], [l, r]: [&mut [C]; 2]) {
    let n = z.len();
    for k in 0..=n / 2 {
        let a = z[k];
        let b = z[(n - k) % n].conj();
        l[k] = (a + b) * 0.5;
        r[k] = (a - b) * C::new(0.0, -0.5);
    }
}

/// The full spectrum of `left + i·right` from the two real signals' half spectra.
fn join(z: &mut [C], [l, r]: [&[C]; 2]) {
    let n = z.len();
    let i = C::new(0.0, 1.0);
    for k in 0..=n / 2 {
        z[k] = l[k] + i * r[k];
    }
    for k in n / 2 + 1..n {
        z[k] = l[n - k].conj() + i * r[n - k].conj();
    }
}

#[cfg(test)]
mod tests;
