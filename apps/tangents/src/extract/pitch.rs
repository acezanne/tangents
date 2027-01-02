//! Monophonic pitch tracking: YIN (de Cheveigné and Kawahara, 2002) on a copy of the signal
//! decimated to about 11 kHz, which is plenty for fundamentals from a low bass (30 Hz) to a high
//! voice (1.6 kHz) and keeps the difference function cheap.
//!
//! Each frame gives the window's centre, its fundamental when the window is periodic enough, how
//! periodic it is, and its level. Pure; the caller runs it off the UI thread.
//!
//! The lag taken is the first dip under the threshold or, in a noisy window where nothing dips
//! that far, the first dip within [`Search::relative`] of the deepest: a window whose fundamental
//! is weak against its noise (a laptop microphone, a voice) would otherwise read an octave or
//! more low, at a multiple of its period.

/// What a track looks for (see [`MELODY`] and [`VOICE`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Search {
    /// Lowest and highest fundamentals looked for.
    pub min_hz: f64,
    pub max_hz: f64,
    /// YIN's absolute threshold on the cumulative mean normalised difference.
    pub threshold: f64,
    /// Above this the window is called unpitched (noise, a chord, silence).
    pub unvoiced: f64,
    /// A dip this close to the deepest one counts as under the threshold (0: off).
    pub relative: f64,
    /// The integration window, at least (seconds; else one longest period).
    pub min_window: f64,
}

/// Any melody: a low bass (30 Hz) to a high voice (1.6 kHz).
pub const MELODY: Search = Search { min_hz: 30.0, max_hz: 1600.0, threshold: 0.15, unvoiced: 0.35, relative: 0.1, min_window: 0.0 };

/// A voice singing a bass line (or a line meant for one): 50 to 500 Hz, noisier windows taken.
pub const VOICE: Search = Search { min_hz: 50.0, max_hz: 500.0, threshold: 0.2, unvoiced: 0.4, relative: 0.1, min_window: 0.04 };

/// The decimated rate aimed at (at least this, so 44.1 and 48 kHz go down by 4).
const TARGET_RATE: u32 = 11_025;
/// Frames every 5 ms.
const HOP_SECONDS: f64 = 0.005;

/// One analysis frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The window's centre, in frames of the input.
    pub at: f64,
    /// The fundamental in Hz, if the window is periodic.
    pub f0: Option<f64>,
    /// 1 minus YIN's normalised difference at the chosen lag: 1 is perfectly periodic.
    pub clarity: f64,
    /// The window's RMS level.
    pub rms: f32,
}

/// The track of `x` (mono, `rate` Hz) for any melody ([`MELODY`]), and the window length in
/// input frames.
pub fn track(x: &[f32], rate: u32) -> (Vec<Frame>, f64) {
    track_with(x, rate, &MELODY)
}

/// [`track`] looking for what `s` says.
pub fn track_with(x: &[f32], rate: u32, s: &Search) -> (Vec<Frame>, f64) {
    if rate == 0 || x.is_empty() {
        return (Vec::new(), 0.0);
    }
    let factor = factor_of(rate);
    let y = decimate(x, factor);
    let mut r = Reader::new(rate, s, HOP_SECONDS);
    let mut frames = Vec::new();
    let mut p = 0;
    while let Some(win) = y.get(p..p + r.len) {
        frames.push(r.frame(win, p));
        p += r.hop;
    }
    (frames, r.window())
}

/// How many input samples make one of the decimated.
fn factor_of(rate: u32) -> usize {
    (rate / TARGET_RATE).max(1) as usize
}

/// Reads the pitch of one window of the decimated signal (the scratch it needs kept).
struct Reader {
    s: Search,
    factor: usize,
    /// The decimated rate.
    rate: f64,
    min_lag: usize,
    max_lag: usize,
    /// The integration window, the whole window, and the step from one to the next.
    w: usize,
    len: usize,
    hop: usize,
    d: Vec<f64>,
    cmnd: Vec<f64>,
}

impl Reader {
    fn new(rate: u32, s: &Search, hop_seconds: f64) -> Reader {
        let factor = factor_of(rate);
        let out_rate = f64::from(rate) / factor as f64;
        let max_lag = (out_rate / s.min_hz).ceil() as usize;
        let min_lag = ((out_rate / s.max_hz).floor() as usize).max(2);
        // The integration window: one longest period (or the least asked for).
        let w = max_lag.max((s.min_window * out_rate).round() as usize);
        let hop = ((out_rate * hop_seconds).round() as usize).max(1);
        Reader {
            s: *s,
            factor,
            rate: out_rate,
            min_lag,
            max_lag,
            w,
            len: w + max_lag + 1,
            hop,
            d: vec![0.0; max_lag + 2],
            cmnd: vec![1.0; max_lag + 2],
        }
    }

    /// The window's length in input frames.
    fn window(&self) -> f64 {
        (self.len * self.factor) as f64
    }

    /// The frame of `win` ([`Self::len`] long), which starts at decimated sample `p`.
    fn frame(&mut self, win: &[f32], p: usize) -> Frame {
        let (s, w, min_lag, max_lag, len) = (self.s, self.w, self.min_lag, self.max_lag, self.len);
        let (d, cmnd) = (&mut self.d, &mut self.cmnd);
        let rms = (win.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / len as f64).sqrt() as f32;
        // The difference function.
        for (tau, dv) in d.iter_mut().enumerate().take(max_lag + 2).skip(1) {
            if tau + w > win.len() {
                *dv = f64::INFINITY;
                continue;
            }
            let mut s = 0.0f64;
            for j in 0..w {
                let e = f64::from(win[j]) - f64::from(win[j + tau]);
                s += e * e;
            }
            *dv = s;
        }
        // Cumulative mean normalised.
        let mut run = 0.0;
        for tau in 1..max_lag + 2 {
            run += d[tau];
            cmnd[tau] = if run > 0.0 && d[tau].is_finite() { d[tau] * tau as f64 / run } else { 1.0 };
        }
        let deepest = cmnd[min_lag..=max_lag].iter().copied().fold(f64::INFINITY, f64::min);
        let under = if s.relative > 0.0 { s.threshold.max(deepest + s.relative) } else { s.threshold };
        let mut pick = None;
        let mut tau = min_lag;
        while tau <= max_lag {
            if cmnd[tau] < under {
                while tau < max_lag && cmnd[tau + 1] < cmnd[tau] {
                    tau += 1;
                }
                pick = Some(tau);
                break;
            }
            tau += 1;
        }
        let tau = pick.unwrap_or_else(|| (min_lag..=max_lag).min_by(|a, b| cmnd[*a].total_cmp(&cmnd[*b])).unwrap_or(min_lag));
        let value = cmnd[tau];
        // Parabolic interpolation around the minimum.
        let refined = if tau > 1 && tau < max_lag + 1 {
            let (a, b, c) = (cmnd[tau - 1], cmnd[tau], cmnd[tau + 1]);
            let den = a - 2.0 * b + c;
            if den.abs() > 1e-12 { tau as f64 + (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { tau as f64 }
        } else {
            tau as f64
        };
        let f0 = (value < s.unvoiced && refined > 0.0).then(|| self.rate / refined);
        Frame { at: (p as f64 + len as f64 / 2.0) * self.factor as f64, f0, clarity: 1.0 - value.min(1.0), rms }
    }
}

/// [`track_with`] on a signal that is still coming in (see `super::live`): the same frames, each
/// as soon as its window is full.
pub struct Stream {
    reader: Reader,
    taps: Vec<f64>,
    /// The last of the input the next decimated sample needs, its first at input frame `x_from`.
    x: Vec<f32>,
    x_from: usize,
    /// The last of the decimated the next window needs, its first the `y_from`th.
    y: Vec<f32>,
    y_from: usize,
    /// The next window's first decimated sample.
    p: usize,
}

impl Stream {
    /// Looking for what `s` says, a frame every `hop` seconds (none: as [`track_with`]).
    pub fn new(rate: u32, s: &Search, hop: Option<f64>) -> Stream {
        let reader = Reader::new(rate.max(1), s, hop.unwrap_or(HOP_SECONDS));
        let taps = taps(reader.factor);
        Stream { reader, taps, x: Vec::new(), x_from: 0, y: Vec::new(), y_from: 0, p: 0 }
    }

    /// The window's length in input frames.
    pub fn window(&self) -> f64 {
        self.reader.window()
    }

    /// More of the input; the frames it completes go to `out`.
    pub fn push(&mut self, more: &[f32], out: &mut Vec<Frame>) {
        self.x.extend_from_slice(more);
        let (factor, half) = (self.reader.factor, self.taps.len() / 2);
        loop {
            let c = (self.y_from + self.y.len()) * factor;
            if c + half >= self.x_from + self.x.len() {
                break;
            }
            self.y.push(filtered(&self.x, self.x_from, c, &self.taps));
        }
        while let Some(win) = self.p.checked_sub(self.y_from).and_then(|a| self.y.get(a..a + self.reader.len)) {
            out.push(self.reader.frame(win, self.p));
            self.p += self.reader.hop;
        }
        // What neither needs again goes.
        let drop = self.p.saturating_sub(self.y_from).min(self.y.len());
        self.y.drain(..drop);
        self.y_from += drop;
        let need = ((self.y_from + self.y.len()) * factor).saturating_sub(half);
        let drop = need.saturating_sub(self.x_from).min(self.x.len());
        self.x.drain(..drop);
        self.x_from += drop;
    }
}

/// The low-pass under the new Nyquist for keeping every `factor`th sample: a Hann-windowed sinc
/// (a single 1 when every sample is kept).
fn taps(factor: usize) -> Vec<f64> {
    if factor <= 1 {
        return vec![1.0];
    }
    let half = 8 * factor;
    let cutoff = 0.4 / factor as f64; // of the input rate
    let taps: Vec<f64> = (0..=2 * half)
        .map(|i| {
            let n = i as f64 - half as f64;
            let sinc = if n == 0.0 { 2.0 * cutoff } else { (std::f64::consts::TAU * cutoff * n).sin() / (std::f64::consts::PI * n) };
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (2 * half) as f64).cos();
            sinc * hann
        })
        .collect();
    let gain: f64 = taps.iter().sum();
    taps.iter().map(|t| t / gain).collect()
}

/// `x` (its first sample at frame `from`) through `taps` around frame `c`, silence beyond it.
fn filtered(x: &[f32], from: usize, c: usize, taps: &[f64]) -> f32 {
    let half = taps.len() / 2;
    let mut s = 0.0f64;
    for (i, t) in taps.iter().enumerate() {
        let k = (c + i).checked_sub(half + from);
        if let Some(v) = k.and_then(|k| x.get(k)) {
            s += f64::from(*v) * t;
        }
    }
    s as f32
}

/// `x` low-passed below the new Nyquist and kept every `factor`th sample.
fn decimate(x: &[f32], factor: usize) -> Vec<f32> {
    if factor <= 1 {
        return x.to_vec();
    }
    let taps = taps(factor);
    (0..x.len() / factor).map(|m| filtered(x, 0, m * factor, &taps)).collect()
}

/// The frequency of MIDI pitch `m`.
pub fn hz_of(m: f64) -> f64 {
    440.0 * 2f64.powf((m - 69.0) / 12.0)
}

/// The MIDI pitch (fractional) of `hz`.
pub fn midi_of(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A sine at `hz`, `secs` long, at `rate`.
    pub fn sine(hz: f64, secs: f64, rate: u32, amp: f32) -> Vec<f32> {
        let n = (secs * f64::from(rate)) as usize;
        (0..n).map(|i| amp * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() as f32).collect()
    }

    #[test]
    fn finds_sines_from_a_low_bass_to_a_high_voice() {
        for &(hz, rate) in &[(41.2, 48_000), (55.0, 44_100), (110.0, 48_000), (261.63, 48_000), (440.0, 44_100), (987.77, 48_000)] {
            let (frames, _) = track(&sine(hz, 0.5, rate, 0.5), rate);
            let voiced: Vec<f64> = frames.iter().filter_map(|f| f.f0).collect();
            assert!(voiced.len() * 10 >= frames.len() * 9, "{hz} Hz: mostly voiced");
            let mid = voiced[voiced.len() / 2];
            assert!((midi_of(mid) - midi_of(hz)).abs() < 0.1, "{hz} Hz read as {mid}");
        }
    }

    #[test]
    fn a_signal_coming_in_bit_by_bit_gives_the_same_frames() {
        for rate in [48_000, 44_100, 22_050] {
            let mut x = sine(110.0, 0.3, rate, 0.5);
            x.extend(sine(220.0, 0.3, rate, 0.3));
            let (whole, window) = track_with(&x, rate, &VOICE);
            let mut stream = Stream::new(rate, &VOICE, None);
            let mut got = Vec::new();
            for part in x.chunks(317) {
                stream.push(part, &mut got);
            }
            assert_eq!(stream.window(), window);
            // (The last may still wait for what the low-pass looks ahead at.)
            assert!(got.len() + 1 >= whole.len() && !got.is_empty(), "{} of {}", got.len(), whole.len());
            assert_eq!(got[..], whole[..got.len()], "{rate}");
        }
    }

    #[test]
    fn silence_and_noise_are_unpitched() {
        let (frames, _) = track(&vec![0.0; 48_000], 48_000);
        assert!(frames.iter().all(|f| f.f0.is_none() && f.rms == 0.0));
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..48_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        let (frames, _) = track(&noise, 48_000);
        let voiced = frames.iter().filter(|f| f.f0.is_some()).count();
        assert!(voiced * 5 < frames.len(), "noise is mostly unpitched: {voiced} of {}", frames.len());
        assert!(track(&[0.1; 10], 48_000).0.is_empty(), "too short for one window");
    }
}
