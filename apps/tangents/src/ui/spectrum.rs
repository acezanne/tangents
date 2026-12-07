//! The spectrum of the main output, drawn behind the whole window: one thin glowing trace, like
//! an oscilloscope's, low on the screen and low in contrast, over the backdrop and under
//! everything else.
//!
//! - `Analyzer` turns the latest samples of the output (the player's scope) into levels at
//!   `POINTS` frequencies, spaced evenly in log frequency from 30 Hz to 18 kHz: a Hann-windowed
//!   FFT (`fft`, radix 2, in this file: no dependency), levels in dB with a gentle tilt (+3 dB per
//!   octave around 1 kHz, so music does not just slope away to the right), smoothed across
//!   neighbouring points, then in time (quick to rise, slow to fall). Silence falls to 0.
//! - `Trace` draws the levels as a polyline the width of the window.

use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Element, Length, Point, Rectangle, Renderer, Theme, mouse};

/// FFT size: 4096 samples, about 12 Hz per bin at 48 kHz (fine enough at 30 Hz).
pub const FFT_N: usize = 4096;
/// Points across the trace.
pub const POINTS: usize = 192;
const F_LO: f32 = 30.0;
const F_HI: f32 = 18_000.0;
/// The dB range shown, bottom to top (after the tilt).
const DB_FLOOR: f32 = -78.0;
const DB_TOP: f32 = -12.0;
/// Rise and fall times of the levels, seconds.
const ATTACK: f32 = 0.012;
const RELEASE: f32 = 0.38;
/// Below this everywhere, the trace is gone (and needs no more frames).
const QUIET: f32 = 0.004;

pub struct Analyzer {
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// The levels shown, 0 to 1.
    levels: Vec<f32>,
    target: Vec<f32>,
}

impl Default for Analyzer {
    fn default() -> Self {
        let window = (0..FFT_N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_N as f32).cos()).collect();
        Analyzer { window, re: vec![0.0; FFT_N], im: vec![0.0; FFT_N], levels: vec![0.0; POINTS], target: vec![0.0; POINTS] }
    }
}

impl Analyzer {
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }

    /// Whether anything shows (so frames are still needed).
    pub fn showing(&self) -> bool {
        self.levels.iter().any(|l| *l > QUIET)
    }

    /// Moves the levels `dt` seconds on: towards the spectrum of `samples` (the latest
    /// [`FFT_N`] at `rate` Hz), or towards nothing when `samples` is `None` (no new sound).
    pub fn step(&mut self, samples: Option<&[f32]>, rate: f32, dt: f32) {
        match samples {
            Some(s) => self.analyse(s, rate),
            None => self.target.iter_mut().for_each(|t| *t = 0.0),
        }
        let up = 1.0 - (-dt / ATTACK).exp();
        let down = 1.0 - (-dt / RELEASE).exp();
        for (l, t) in self.levels.iter_mut().zip(&self.target) {
            *l += (t - *l) * if *t > *l { up } else { down };
            if *l < QUIET * 0.5 {
                *l = 0.0;
            }
        }
    }

    /// The target levels for `samples`.
    fn analyse(&mut self, samples: &[f32], rate: f32) {
        let n = samples.len().min(FFT_N);
        let pad = FFT_N - n;
        for i in 0..FFT_N {
            let x = if i < pad { 0.0 } else { samples.get(i - pad).copied().unwrap_or(0.0) };
            self.re[i] = x * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        // A full-scale sine peaks at FFT_N / 4 in its bin (the Hann window halves it): 0 dB.
        let scale = 4.0 / FFT_N as f32;
        let bin_hz = rate / FFT_N as f32;
        let mag = |k: usize| (self.re[k].hypot(self.im[k])) * scale;
        let mut db = [0.0f32; POINTS];
        for (i, d) in db.iter_mut().enumerate() {
            let (lo, hi) = band(i);
            let (k0, k1) = ((lo / bin_hz).floor() as usize, (hi / bin_hz).ceil() as usize);
            let k1 = k1.clamp(1, FFT_N / 2 - 1);
            // The band's loudest bin; a band narrower than a bin reads the bin under its centre.
            let m = (k0.min(k1)..=k1).map(mag).fold(0.0f32, f32::max);
            let f = (lo * hi).sqrt();
            *d = 20.0 * m.max(1e-9).log10() + 3.0 * (f / 1000.0).log2();
        }
        // Across the points: three times [1 2 1] / 4.
        for _ in 0..3 {
            let prev = db;
            for i in 0..POINTS {
                let a = prev[i.saturating_sub(1)];
                let c = prev[(i + 1).min(POINTS - 1)];
                db[i] = 0.25 * a + 0.5 * prev[i] + 0.25 * c;
            }
        }
        for (t, d) in self.target.iter_mut().zip(db) {
            *t = ((d - DB_FLOOR) / (DB_TOP - DB_FLOOR)).clamp(0.0, 1.0);
        }
    }
}

/// Point `i`'s frequency band (Hz), between its neighbours in log frequency.
fn band(i: usize) -> (f32, f32) {
    let at = |x: f32| F_LO * (F_HI / F_LO).powf(x / (POINTS - 1) as f32);
    (at(i as f32 - 0.5), at(i as f32 + 0.5))
}

/// In-place radix-2 FFT (decimation in time) of `re` + i`im`; the length must be a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len().min(im.len());
    if n < 2 || !n.is_power_of_two() {
        return;
    }
    // Bit-reversed order.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f64::consts::TAU / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f64).sin_cos();
                let (wr, wi) = (c as f32, s as f32);
                let (a, b) = (start + k, start + k + len / 2);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len <<= 1;
    }
}

/// The trace, `HEIGHT` tall at most, its baseline `BASE` above the window's bottom.
pub struct Trace<'a> {
    pub levels: &'a [f32],
}

const HEIGHT: f32 = 80.0;
const BASE: f32 = 10.0;

impl<M> canvas::Program<M> for Trace<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        if !self.levels.iter().any(|l| *l > QUIET) {
            return Vec::new();
        }
        let mut f = Frame::new(renderer, bounds.size());
        let base = bounds.height - BASE;
        let n = self.levels.len().max(2);
        let path = Path::new(|b| {
            for (i, l) in self.levels.iter().enumerate() {
                let p = Point::new(bounds.width * i as f32 / (n - 1) as f32, base - l * HEIGHT);
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
        });
        // A soft halo under a fine core: a vector beam on a dark tube.
        for (width, alpha) in [(6.0, 0.025), (3.0, 0.05), (1.0, 0.22)] {
            let style = Stroke::default().with_width(width).with_color(theme::fade(theme::SPECTRUM, alpha)).with_line_join(LineJoin::Round).with_line_cap(LineCap::Round);
            f.stroke(&path, style);
        }
        vec![f.into_geometry()]
    }
}

/// The trace as a layer the size of the window.
pub fn trace<'a, M: 'a>(levels: &'a [f32]) -> Element<'a, M> {
    canvas::Canvas::new(Trace { levels }).width(Length::Fill).height(Length::Fill).into()
}

/// A test signal for screenshots: a bass note, a chord of saws and a little noise, `n` samples.
pub fn demo_signal(rate: f32, n: usize) -> Vec<f32> {
    let mut noise: u32 = 0x1234_5678;
    (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let mut x = 0.35 * (std::f32::consts::TAU * 55.0 * t).sin();
            for (f, a) in [(220.0, 0.08), (277.2, 0.06), (329.6, 0.06)] {
                for h in 1..40 {
                    let fh = f * h as f32;
                    if fh < rate / 2.0 {
                        x += a / h as f32 * (std::f32::consts::TAU * fh * t).sin();
                    }
                }
            }
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x + 0.01 * ((noise >> 8) as f32 / (1u32 << 24) as f32 - 0.5)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Analyzer, FFT_N, POINTS, band, fft};

    #[test]
    fn the_fft_finds_a_sine_in_its_bin() {
        // Five cycles in 64 samples: bins 5 and 59, each half of 64.
        let mut re: Vec<f32> = (0..64).map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / 64.0).cos()).collect();
        let mut im = vec![0.0; 64];
        fft(&mut re, &mut im);
        let mags: Vec<f32> = re.iter().zip(&im).map(|(r, i)| r.hypot(*i)).collect();
        assert!((mags[5] - 32.0).abs() < 1e-3 && (mags[59] - 32.0).abs() < 1e-3, "{:?}", &mags[..8]);
        assert!(mags.iter().enumerate().all(|(i, m)| i == 5 || i == 59 || *m < 1e-3));
    }

    #[test]
    fn a_tone_lights_its_frequency_and_silence_falls_to_nothing() {
        let rate = 48_000.0;
        let tone: Vec<f32> = (0..FFT_N).map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / rate).sin()).collect();
        let mut a = Analyzer::default();
        a.step(Some(&tone), rate, 0.1);
        let peak = (0..POINTS).max_by(|x, y| a.levels()[*x].total_cmp(&a.levels()[*y])).unwrap_or(0);
        let (lo, hi) = band(peak);
        assert!(lo * 0.9 < 1000.0 && 1000.0 < hi * 1.1, "the peak at {lo}..{hi} Hz");
        assert!(a.levels()[peak] > 0.6 && a.levels()[0] < 0.2, "{} {}", a.levels()[peak], a.levels()[0]);
        // Fast up, slow down: after a tenth of a second of nothing it is still there, after two gone.
        a.step(None, rate, 0.1);
        assert!(a.showing());
        for _ in 0..20 {
            a.step(None, rate, 0.1);
        }
        assert!(!a.showing());
        // Silence shows nothing at all.
        let mut q = Analyzer::default();
        q.step(Some(&vec![0.0; FFT_N]), rate, 0.1);
        assert!(!q.showing());
    }
}
