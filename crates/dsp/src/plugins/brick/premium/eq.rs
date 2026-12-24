//! Premium's equalizer: tg-basics' filters and bands (the same parameters under the same ids, the
//! same shapes: see `plugins::basics`), on the mix ahead of the compressors. Zero latency; a
//! filter left open and a band at 0 dB are skipped, so at its defaults it passes the signal bit
//! for bit. A section coming in or going is crossfaded ([`FADE_MS`]).

use crate::biquad::{Biquad, FilterType};
use crate::plugins::basics::{BANDS, Band, FADE_MS, Fade, highpass_hz, lowpass_hz};
use crate::util::ms_to_samples;

#[derive(Clone, Default)]
pub(super) struct Eq {
    sr: f32,
    step: f32,
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    bands: [[Biquad; 2]; BANDS],
    hp_fade: Fade,
    lp_fade: Fade,
    fades: [Fade; BANDS],
}

impl Eq {
    pub(super) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.step = 1.0 / ms_to_samples(FADE_MS, sr).max(1.0);
    }

    /// The filters' travels (0 open) and the bands as their parameters set them.
    pub(super) fn set(&mut self, highpass: f32, lowpass: f32, bands: &[Band; BANDS]) {
        let sr = self.sr;
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let on = highpass > 0.0;
        if on && !self.hp_fade.running() {
            self.hp.iter_mut().for_each(Biquad::reset);
        }
        self.hp_fade.on = on;
        if on {
            self.hp.iter_mut().for_each(|f| f.set(FilterType::HighPass, highpass_hz(highpass), q, 0.0, sr));
        }
        let on = lowpass > 0.0;
        if on && !self.lp_fade.running() {
            self.lp.iter_mut().for_each(Biquad::reset);
        }
        self.lp_fade.on = on;
        if on {
            self.lp.iter_mut().for_each(|f| f.set(FilterType::LowPass, lowpass_hz(lowpass).min(0.45 * sr), q, 0.0, sr));
        }
        for ((b, filters), fade) in bands.iter().zip(self.bands.iter_mut()).zip(self.fades.iter_mut()) {
            if b.sounds() {
                if !fade.running() {
                    filters.iter_mut().for_each(Biquad::reset);
                }
                let c = b.coeffs(sr);
                filters.iter_mut().for_each(|f| f.coeffs = c);
            }
            fade.on = b.sounds();
        }
    }

    pub(super) fn reset(&mut self) {
        self.hp.iter_mut().chain(self.lp.iter_mut()).for_each(Biquad::reset);
        self.bands.iter_mut().flatten().for_each(Biquad::reset);
        for f in [&mut self.hp_fade, &mut self.lp_fade].into_iter().chain(self.fades.iter_mut()) {
            f.mix = if f.on { 1.0 } else { 0.0 };
        }
    }

    /// `frames` of the first `ch` (1 or 2) channels of `io` through every section that runs.
    pub(super) fn process(&mut self, io: &mut [Vec<f32>], frames: usize, ch: usize) {
        let step = self.step;
        section(&mut self.hp, &mut self.hp_fade, step, io, frames, ch);
        for (filters, fade) in self.bands.iter_mut().zip(self.fades.iter_mut()) {
            section(filters, fade, step, io, frames, ch);
        }
        section(&mut self.lp, &mut self.lp_fade, step, io, frames, ch);
    }
}

/// One section over the block: each channel through its filter, crossfaded while `fade` moves.
fn section(filters: &mut [Biquad; 2], fade: &mut Fade, step: f32, io: &mut [Vec<f32>], frames: usize, ch: usize) {
    if !fade.running() {
        return;
    }
    let from = *fade;
    for (buf, f) in io.iter_mut().zip(filters.iter_mut()).take(ch) {
        // Every channel takes the same ramp.
        let mut ramp = from;
        for x in buf.iter_mut().take(frames) {
            let m = ramp.next(step);
            let y = f.process_sample(*x);
            *x = if m >= 1.0 { y } else { *x + (y - *x) * m };
        }
        *fade = ramp;
    }
}
