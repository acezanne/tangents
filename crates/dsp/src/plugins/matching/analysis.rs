//! tg-match's analysis: a sound's long-term average spectrum, loudness and side balance.
//!
//! Not for the audio thread: it allocates when made and runs transforms of more than a second of
//! sound. Fed in pieces ([`Analyser::feed`]), so whoever runs it can show how far it is and stop.
//!
//! **The spectrum** is Welch's average: frames of a little over a second (a power of two), half
//! overlapping, each under a Hann window; the squared magnitudes of the two channels' transforms
//! are added up over all frames and divided by the windows' energy, which gives every transform
//! bin its share of the sound's mean square. A bin stands for the stretch of frequencies half
//! its width either side, and gives each band ([`super::profile`]) the part of its power that
//! lies inside the band, so the bands add up to the sound's power whatever the frame's size. The
//! frame the sound ends in is taken too, under a window of its own length; a sound shorter than
//! one frame is that frame alone.
//!
//! **Loudness** is BS.1770's gated integrated loudness of the two channels
//! ([`crate::meter::LoudnessMeter`]); a sound too short for its gate gets the same weighting
//! over its bands, ungated. **The side balance** is the power of half the channels' difference
//! over that of half their sum.
//!
//! A mono sound is taken as the same on both channels, as it is heard on two speakers.

use super::profile::{BANDS, FIRST_HZ, LOUD_DB, NO_DATA, PER_OCTAVE, Profile, QUIET_DB, UNKNOWN, band_hz, band_pos, k_weight};
use crate::MIN_DB;
use crate::meter::LoudnessMeter;
use crate::util::sane_sr;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

/// The shortest sound that is analysed, seconds.
pub const SHORTEST_S: f32 = 0.25;
/// A sound whose mean square is under this (about -120 dBFS) is silence.
const SILENCE: f64 = 1.0e-12;
/// Samples handed on at once.
const CHUNK: usize = 4096;

/// Why a sound gives no profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// Shorter than [`SHORTEST_S`].
    Short,
    /// Nothing but silence.
    Silent,
}

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unfit::Short => "too short to analyse (under a quarter of a second)",
            Unfit::Silent => "silent: nothing to analyse",
        })
    }
}

/// A sound being analysed (see the module notes).
pub struct Analyser {
    rate: f32,
    size: usize,
    fft: Arc<dyn Fft<f32>>,
    /// The frame being filled, per channel, and how much of it is filled; how much of that no
    /// frame has taken yet.
    pend: [Vec<f32>; 2],
    fill: usize,
    untaken: usize,
    /// The window of the frame last taken (a whole frame's, or the last one's shorter one).
    window: Vec<f32>,
    window_energy: f64,
    work: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// Per bin (0 … half the frame): the squared magnitudes so far, both channels; and the
    /// windows' energy they are divided by.
    power: Vec<f64>,
    norm: f64,
    total: u64,
    meter: LoudnessMeter,
    planar: Vec<Vec<f32>>,
    mid: f64,
    side: f64,
}

/// The frame for a sound at `rate`: the power of two over 1.2 seconds, within reason.
fn frame_size(rate: f32) -> usize {
    ((rate * 1.2) as usize).clamp(1 << 12, 1 << 18).next_power_of_two()
}

impl Analyser {
    /// For a sound at `rate` Hz.
    pub fn new(rate: f32) -> Analyser {
        let rate = sane_sr(rate);
        let size = frame_size(rate);
        let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
        let scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        Analyser {
            rate,
            size,
            fft,
            pend: [vec![0.0; size], vec![0.0; size]],
            fill: 0,
            untaken: 0,
            window: Vec::with_capacity(size),
            window_energy: 0.0,
            work: vec![Complex::default(); size],
            scratch,
            power: vec![0.0; size / 2 + 1],
            norm: 0.0,
            total: 0,
            meter: LoudnessMeter::new(rate, 2),
            planar: vec![Vec::with_capacity(CHUNK), Vec::with_capacity(CHUNK)],
            mid: 0.0,
            side: 0.0,
        }
    }

    /// Frames fed so far.
    pub fn frames(&self) -> u64 {
        self.total
    }

    /// More of the sound: its two channels (as many frames as the shorter has). What is not
    /// finite counts as silence.
    pub fn feed(&mut self, left: &[f32], right: &[f32]) {
        for (l, r) in left.chunks(CHUNK).zip(right.chunks(CHUNK)) {
            let n = l.len().min(r.len());
            let clean = |x: &f32| if x.is_finite() { *x } else { 0.0 };
            for (to, from) in self.planar.iter_mut().zip([l, r]) {
                to.clear();
                to.extend(from.iter().take(n).map(clean));
            }
            self.take(n);
        }
    }

    /// More of the sound, its channels interleaved (`channels` of them: one is heard on both
    /// sides, of more than two the first two are taken).
    pub fn feed_interleaved(&mut self, io: &[f32], channels: usize) {
        let channels = channels.max(1);
        for part in io.chunks(CHUNK * channels) {
            let clean = |x: f32| if x.is_finite() { x } else { 0.0 };
            for (c, to) in self.planar.iter_mut().enumerate() {
                to.clear();
                to.extend(part.chunks_exact(channels).map(|f| clean(f.get(c.min(channels - 1)).copied().unwrap_or(0.0))));
            }
            self.take(part.len() / channels);
        }
    }

    /// The `n` frames in `planar`: into the meters, and into the frame being filled.
    fn take(&mut self, n: usize) {
        self.meter.process(&self.planar, n);
        let [left, right] = self.planar.as_slice() else { return };
        for (l, r) in left.iter().zip(right).take(n) {
            let (m, s) = (f64::from(l + r) * 0.5, f64::from(l - r) * 0.5);
            self.mid += m * m;
            self.side += s * s;
        }
        self.total += n as u64;
        let mut at = 0;
        while at < n {
            let room = (self.size - self.fill).min(n - at);
            for (pend, from) in self.pend.iter_mut().zip(&self.planar) {
                if let (Some(to), Some(from)) = (pend.get_mut(self.fill..self.fill + room), from.get(at..at + room)) {
                    to.copy_from_slice(from);
                }
            }
            self.fill += room;
            self.untaken += room;
            at += room;
            if self.fill == self.size {
                self.frame(self.size);
                // The next frame starts half a frame on.
                let hop = self.size / 2;
                for pend in &mut self.pend {
                    pend.copy_within(hop.., 0);
                }
                self.fill = self.size - hop;
                self.untaken = 0;
            }
        }
    }

    /// The first `len` samples of the frame being filled, under a Hann window of that length,
    /// into the sums.
    fn frame(&mut self, len: usize) {
        let len = len.min(self.size);
        if len < 2 {
            return;
        }
        if self.window.len() != len {
            let step = std::f64::consts::TAU / len as f64;
            self.window.clear();
            self.window.extend((0..len).map(|i| (0.5 - 0.5 * (step * i as f64).cos()) as f32));
            self.window_energy = self.window.iter().map(|w| f64::from(*w) * f64::from(*w)).sum();
        }
        for pend in &self.pend {
            self.work.fill(Complex::default());
            for (w, (x, win)) in self.work.iter_mut().zip(pend.iter().zip(&self.window)) {
                w.re = x * win;
            }
            self.fft.process_with_scratch(&mut self.work, &mut self.scratch);
            for (sum, x) in self.power.iter_mut().zip(&self.work) {
                *sum += f64::from(x.re) * f64::from(x.re) + f64::from(x.im) * f64::from(x.im);
            }
        }
        self.norm += self.window_energy * self.size as f64;
    }

    /// Each band's power: every bin's share of the mean square (see the module notes), dealt to
    /// the bands its stretch of frequencies lies in.
    fn band_powers(&self) -> [f64; BANDS] {
        let mut bands = [0.0f64; BANDS];
        if self.norm <= 0.0 {
            return bands;
        }
        let half = self.size / 2;
        let width = f64::from(self.rate) / self.size as f64;
        let edge = |i: usize| f64::from(FIRST_HZ) * 2f64.powf((i as f64 - 0.5) / f64::from(PER_OCTAVE));
        for (k, sum) in self.power.iter().enumerate() {
            // One side of the spectrum stands for both, but for 0 Hz and the top bin.
            let sides = if k == 0 || k == half { 1.0 } else { 2.0 };
            let power = sides * sum / self.norm;
            let (lo, hi) = ((k as f64 - 0.5).max(0.0) * width, (k as f64 + 0.5).min(half as f64) * width);
            if hi <= lo || power <= 0.0 {
                continue;
            }
            let first = (band_pos(lo as f32) + 0.5).floor().max(0.0) as usize;
            let last = ((band_pos(hi as f32) + 0.5).floor().max(0.0) as usize).min(BANDS - 1);
            for (i, band) in bands.iter_mut().enumerate().take(last + 1).skip(first) {
                let inside = (hi.min(edge(i + 1)) - lo.max(edge(i))).max(0.0);
                *band += power * inside / (hi - lo);
            }
        }
        bands
    }

    /// The sound is all here: its profile, or why it has none.
    pub fn finish(mut self) -> Result<Profile, Unfit> {
        let secs = self.total as f32 / self.rate;
        if secs < SHORTEST_S {
            return Err(Unfit::Short);
        }
        // The frame the sound ends in.
        if self.untaken > 0 {
            self.frame(self.fill);
        }
        let powers = self.band_powers();
        let frames = self.total.max(1) as f64;
        if (self.mid + self.side) / frames < SILENCE {
            return Err(Unfit::Silent);
        }
        let nyquist = f64::from(self.rate) * 0.5;
        let top = |i: usize| f64::from(band_hz(i)) * 2f64.powf(0.5 / f64::from(PER_OCTAVE));
        let mut bands = [NO_DATA; BANDS];
        for (i, (band, power)) in bands.iter_mut().zip(powers).enumerate() {
            if top(i) <= nyquist * 1.0001 {
                *band = if power > 0.0 { (10.0 * power.log10()) as f32 } else { QUIET_DB }.clamp(QUIET_DB, LOUD_DB);
            }
        }
        let gated = self.meter.integrated_lufs();
        let lufs = if gated > MIN_DB + 1.0 {
            gated
        } else {
            let weighted: f64 = powers.iter().enumerate().map(|(i, p)| p * f64::from(k_weight(band_hz(i)))).sum();
            if weighted > 0.0 { (-0.691 + 10.0 * weighted.log10()) as f32 } else { UNKNOWN }
        };
        let side_db = if self.side > self.mid * 1.0e-9 && self.side / frames > SILENCE * 1.0e-3 {
            ((10.0 * (self.side / self.mid.max(1.0e-30)).log10()) as f32).clamp(UNKNOWN + 1.0, 20.0)
        } else {
            UNKNOWN
        };
        Ok(Profile { bands, lufs: lufs.clamp(UNKNOWN, 20.0), side_db, secs })
    }
}
