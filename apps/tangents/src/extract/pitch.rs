//! Monophonic pitch tracking: YIN (de Cheveigné and Kawahara, 2002) on a copy of the signal
//! decimated to about 11 kHz, which is plenty for fundamentals from a low bass (30 Hz) to a high
//! voice (1.6 kHz) and keeps the difference function cheap.
//!
//! Each frame gives the window's centre, its fundamental when the window is periodic enough, how
//! periodic it is, and its level. Pure; the caller runs it off the UI thread.

/// Lowest and highest fundamentals looked for.
pub const MIN_HZ: f64 = 30.0;
pub const MAX_HZ: f64 = 1600.0;
/// The decimated rate aimed at (at least this, so 44.1 and 48 kHz go down by 4).
const TARGET_RATE: u32 = 11_025;
/// YIN's absolute threshold on the cumulative mean normalised difference.
const THRESHOLD: f64 = 0.15;
/// Above this the window is called unpitched (noise, a chord, silence).
const UNVOICED: f64 = 0.35;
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

/// The track of `x` (mono, `rate` Hz), and the window length in input frames.
pub fn track(x: &[f32], rate: u32) -> (Vec<Frame>, f64) {
    if rate == 0 || x.is_empty() {
        return (Vec::new(), 0.0);
    }
    let factor = (rate / TARGET_RATE).max(1) as usize;
    let y = decimate(x, factor);
    let out_rate = f64::from(rate) / factor as f64;
    let max_lag = (out_rate / MIN_HZ).ceil() as usize;
    let min_lag = ((out_rate / MAX_HZ).floor() as usize).max(2);
    // The integration window: one longest period.
    let w = max_lag;
    let len = w + max_lag + 1;
    let hop = ((out_rate * HOP_SECONDS).round() as usize).max(1);
    let mut frames = Vec::new();
    if y.len() < len {
        return (frames, (len * factor) as f64);
    }
    let mut d = vec![0.0f64; max_lag + 2];
    let mut p = 0;
    while p + len <= y.len() {
        let win = &y[p..p + len];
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
        let mut cmnd = vec![1.0f64; max_lag + 2];
        let mut run = 0.0;
        for tau in 1..max_lag + 2 {
            run += d[tau];
            cmnd[tau] = if run > 0.0 && d[tau].is_finite() { d[tau] * tau as f64 / run } else { 1.0 };
        }
        let mut pick = None;
        let mut tau = min_lag;
        while tau <= max_lag {
            if cmnd[tau] < THRESHOLD {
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
        let f0 = (value < UNVOICED && refined > 0.0).then(|| out_rate / refined);
        frames.push(Frame { at: (p as f64 + len as f64 / 2.0) * factor as f64, f0, clarity: 1.0 - value.min(1.0), rms });
        p += hop;
    }
    (frames, (len * factor) as f64)
}

/// `x` low-passed below the new Nyquist (a Hann-windowed sinc) and kept every `factor`th sample.
fn decimate(x: &[f32], factor: usize) -> Vec<f32> {
    if factor <= 1 {
        return x.to_vec();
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
    let taps: Vec<f64> = taps.iter().map(|t| t / gain).collect();
    let n = x.len() / factor;
    (0..n)
        .map(|m| {
            let c = m * factor;
            let mut s = 0.0f64;
            for (i, t) in taps.iter().enumerate() {
                let k = (c + i).checked_sub(half);
                if let Some(v) = k.and_then(|k| x.get(k)) {
                    s += f64::from(*v) * t;
                }
            }
            s as f32
        })
        .collect()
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
