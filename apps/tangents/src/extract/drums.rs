//! Drum hits from audio: onsets by spectral flux, each hit then told apart by where its energy is.
//!
//! *Onsets.* A short-time spectrum every quarter window (about 23 ms windows); the flux is the sum
//! of the rises of the log magnitudes from one to the next. A peak of the flux over its
//! neighbourhood's mean (and over a floor from the loudest) is an onset, 40 ms apart at least, its
//! time refined on the waveform's envelope (the first 1.3 ms block reaching half the hit's peak).
//!
//! *Classes.* The first 85 ms of a hit (or up to the next) as a spectrum: the share of its
//! energy under 150 Hz, over 6 kHz, and its centroid. Mostly low is a kick; mostly high a hi-hat
//! (open when its high end rings on past 120 ms, else closed); a kick with a strong top is a kick
//! and a hat together; anything else in between is a snare (or a kick, when its centroid is very
//! low). Toms, claps, rims, cymbals and percussion all fall into those four.

use crate::ui::spectrum::fft;

/// What a hit is (the drum rows it goes to: see [`Class::row`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Kick,
    Snare,
    ClosedHat,
    OpenHat,
}

impl Class {
    /// The drum grid row (see `model::drums::ROWS`): bd, sd, hh, oh.
    pub fn row(self) -> usize {
        match self {
            Class::Kick => 0,
            Class::Snare => 1,
            Class::ClosedHat => 7,
            Class::OpenHat => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::Kick => "kick",
            Class::Snare => "snare",
            Class::ClosedHat => "closed hat",
            Class::OpenHat => "open hat",
        }
    }
}

/// A hit found, in frames of the analysed audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub at: f64,
    pub class: Class,
    pub velocity: u8,
}

/// Onsets closer than this are one (seconds).
const MIN_GAP: f64 = 0.04;
/// The part of a hit looked at to classify it (seconds).
const LOOK: f64 = 0.085;
/// A hat whose top rings on this long is open (seconds).
const OPEN_DECAY: f64 = 0.12;

fn pow2_at_least(n: usize) -> usize {
    n.max(2).next_power_of_two()
}

/// The onsets of `x` (frames), and the hits there.
pub fn hits(x: &[f32], rate: u32) -> Vec<Hit> {
    let r = f64::from(rate);
    let onsets: Vec<usize> = onsets(x, rate).into_iter().filter(|o| *o < x.len()).collect();
    let peaks: Vec<f32> = onsets
        .iter()
        .map(|&o| {
            let to = (o + (0.02 * r) as usize).min(x.len());
            x.get(o..to).map_or(0.0, |s| s.iter().fold(0.0f32, |a, v| a.max(v.abs())))
        })
        .collect();
    let top = peaks.iter().copied().fold(0.0f32, f32::max).max(1e-9);
    let mut out = Vec::new();
    for (i, &o) in onsets.iter().enumerate() {
        let next = onsets.get(i + 1).copied().unwrap_or(x.len());
        let velocity = super::melody::velocity_of(20.0 * (peaks[i] / top).log10());
        for class in classify(&x[o..next.min(x.len())], rate) {
            out.push(Hit { at: o as f64, class, velocity });
        }
    }
    out
}

/// Onsets of `x` (frames from its start).
pub fn onsets(x: &[f32], rate: u32) -> Vec<usize> {
    let r = f64::from(rate);
    let n = pow2_at_least((0.023 * r) as usize);
    let hop = n / 4;
    if x.len() < n || rate == 0 {
        return Vec::new();
    }
    // Silence on both sides, so a hit right at the start has a window before it.
    let pad = n;
    let x: Vec<f32> = std::iter::repeat_n(0.0, pad).chain(x.iter().copied()).chain(std::iter::repeat_n(0.0, pad)).collect();
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let frames = (x.len() - n) / hop + 1;
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut last = vec![0.0f32; n / 2];
    // The flux in three bands (under 200 Hz, to 2 kHz, over), each counted on its own: a kick's
    // few low bins would drown in a hat's hundreds otherwise.
    let bin_hz = r / n as f64;
    let band_of = |b: usize| {
        let f = b as f64 * bin_hz;
        if f < 200.0 {
            0
        } else if f < 2000.0 {
            1
        } else {
            2
        }
    };
    let mut bands = vec![[0.0f32; 3]; frames];
    let mut power = vec![[0.0f32; 3]; frames];
    let mut level = vec![0.0f32; frames];
    for k in 0..frames {
        let s = &x[k * hop..k * hop + n];
        for i in 0..n {
            re[i] = s[i] * window[i];
            im[i] = 0.0;
        }
        level[k] = s.iter().map(|v| v * v).sum::<f32>() / n as f32;
        fft(&mut re, &mut im);
        for b in 1..n / 2 {
            let mag = (re[b] * re[b] + im[b] * im[b]).sqrt();
            let l = (1.0 + 100.0 * mag).ln();
            power[k][band_of(b)] += mag * mag;
            if k > 0 {
                bands[k][band_of(b)] += (l - last[b]).max(0.0);
            }
            last[b] = l;
        }
    }
    let tops: Vec<f32> = (0..3).map(|i| bands.iter().map(|f| f[i]).fold(0.0f32, f32::max).max(1e-9)).collect();
    // The strongest band's share of its own loudest rise, and which band it is.
    let flux: Vec<(f32, usize)> =
        bands.iter().map(|f| (0..3).map(|i| (f[i] / tops[i], i)).fold((0.0f32, 0), |a, b| if b.0 > a.0 { b } else { a })).collect();
    let flux_of = |k: usize| flux[k].0;
    let loud = level.iter().copied().fold(0.0f32, f32::max);
    let top = flux.iter().map(|f| f.0).fold(0.0f32, f32::max);
    if top <= 1e-6 || loud <= 1e-9 {
        return Vec::new();
    }
    let gap = ((MIN_GAP * r) as usize / hop).max(1);
    let mut picked: Vec<usize> = Vec::new();
    for k in 1..frames {
        let from = k.saturating_sub(8);
        let to = (k + 9).min(frames);
        let mean = (from..to).map(flux_of).sum::<f32>() / (to - from) as f32;
        let local_max = (k.saturating_sub(2)..(k + 3).min(frames)).all(|j| flux_of(j) <= flux_of(k));
        // Loud enough somewhere near (an onset's window may still be mostly before the hit).
        let near = level[k..(k + 4).min(frames)].iter().copied().fold(0.0f32, f32::max);
        // And the band that rose really grew louder: a decaying noise flickers, it does not grow.
        let band = flux[k].1;
        let before = power[k.saturating_sub(3)][band];
        let after = power[k..(k + 3).min(frames)].iter().map(|p| p[band]).fold(0.0f32, f32::max);
        let grew = after > before * 2.0;
        if local_max && grew && flux_of(k) > mean * 1.4 + top * 0.1 && near > loud * 1e-3 && picked.last().is_none_or(|l| k - l >= gap) {
            picked.push(k);
        }
    }
    let block = ((0.0013 * r) as usize).max(8);
    picked
        .into_iter()
        .map(|k| {
            // The hit is somewhere in this frame's window (it raised the flux): the first block
            // that reaches half the peak there, from a little before.
            let from = (k * hop).saturating_sub(hop);
            let to = (k * hop + n + hop).min(x.len());
            let env: Vec<f32> = (from..to).step_by(block).map(|b| x[b..(b + block).min(to)].iter().fold(0.0f32, |a, v| a.max(v.abs()))).collect();
            let peak = env.iter().copied().fold(0.0f32, f32::max);
            let j = env.iter().position(|e| *e >= peak * 0.5).unwrap_or(0);
            (from + j.saturating_sub(1) * block + block / 2).saturating_sub(pad)
        })
        .fold(Vec::new(), |mut acc: Vec<usize>, o| {
            if acc.last().is_none_or(|l| o > *l + (MIN_GAP * r * 0.5) as usize) {
                acc.push(o);
            }
            acc
        })
}

/// What the hit `x` (from its onset to the next) is: one class, or a kick and a hat together.
pub fn classify(x: &[f32], rate: u32) -> Vec<Class> {
    let r = f64::from(rate);
    let look = ((LOOK * r) as usize).min(x.len());
    if look < 32 {
        return Vec::new();
    }
    let n = pow2_at_least((LOOK * r) as usize);
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    // Full weight from the attack on, a Hann taper over the last quarter.
    let taper = look / 4;
    for i in 0..look {
        let w = if i + taper < look { 1.0 } else { 0.5 + 0.5 * (std::f32::consts::PI * (i + taper - look) as f32 / taper.max(1) as f32).cos() };
        re[i] = x[i] * w;
    }
    fft(&mut re, &mut im);
    let bin_hz = r / n as f64;
    let (mut total, mut low, mut high, mut moment) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for b in 1..n / 2 {
        let f = b as f64 * bin_hz;
        let e = f64::from(re[b] * re[b] + im[b] * im[b]);
        total += e;
        moment += e * f;
        if f < 150.0 {
            low += e;
        } else if f > 6000.0 {
            high += e;
        }
    }
    if total <= 1e-12 {
        return Vec::new();
    }
    let (low, high, centroid) = (low / total, high / total, moment / total);
    // The top's share over the first 25 ms only: a hat struck with a kick is short and the kick
    // goes on, so over the whole look it would hardly count.
    let short = ((0.025 * r) as usize).min(look);
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    re[..short].copy_from_slice(&x[..short]);
    fft(&mut re, &mut im);
    let (mut all, mut top) = (0.0f64, 0.0f64);
    for b in 1..n / 2 {
        let e = f64::from(re[b] * re[b] + im[b] * im[b]);
        all += e;
        if b as f64 * bin_hz > 6000.0 {
            top += e;
        }
    }
    let top_early = if all > 0.0 { top / all } else { 0.0 };
    let hat = || if rings(x, rate) { Class::OpenHat } else { Class::ClosedHat };
    let kick = low >= 0.4;
    if kick {
        return if top_early >= 0.15 { vec![Class::Kick, hat()] } else { vec![Class::Kick] };
    }
    if high >= 0.5 {
        return vec![hat()];
    }
    if centroid < 120.0 { vec![Class::Kick] } else { vec![Class::Snare] }
}

/// Whether the top of `x` rings on past [`OPEN_DECAY`] (within 20 dB of its peak).
fn rings(x: &[f32], rate: u32) -> bool {
    let r = f64::from(rate);
    let block = ((0.005 * r) as usize).max(8);
    // The top end: a second difference.
    let hp: Vec<f32> = x.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).collect();
    let env: Vec<f32> = hp.chunks(block).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let Some((at, peak)) = env.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)) else { return false };
    let last = env.iter().rposition(|e| *e >= peak * 0.1).unwrap_or(at);
    (last - at) as f64 * block as f64 / r >= OPEN_DECAY
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Noise(pub u32);

    impl Noise {
        pub fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        }
    }

    /// A kick: a sine falling from 120 to 50 Hz, decaying in about 200 ms.
    pub fn kick(rate: u32, amp: f32) -> Vec<f32> {
        let r = f64::from(rate);
        let mut phase = 0.0f64;
        (0..(0.3 * r) as usize)
            .map(|i| {
                let t = i as f64 / r;
                phase += (50.0 + 70.0 * (-t / 0.03).exp()) / r;
                amp * ((std::f64::consts::TAU * phase).sin() * (-t / 0.07).exp()) as f32
            })
            .collect()
    }

    /// A snare: a 190 Hz body and noise darkened by a one-pole low-pass (about 3 kHz).
    pub fn snare(rate: u32, amp: f32, noise: &mut Noise) -> Vec<f32> {
        let r = f64::from(rate);
        let a = (-std::f64::consts::TAU * 3000.0 / r).exp() as f32;
        let mut lp = 0.0f32;
        (0..(0.2 * r) as usize)
            .map(|i| {
                let t = i as f64 / r;
                lp = lp * a + noise.next() * (1.0 - a);
                let body = (std::f64::consts::TAU * 190.0 * t).sin() * (-t / 0.04).exp();
                amp * (0.5 * body as f32 + 2.5 * lp * (-t / 0.05).exp() as f32)
            })
            .collect()
    }

    /// A hat: noise through a high-pass (first difference twice), `decay` seconds.
    pub fn hat(rate: u32, amp: f32, decay: f64, noise: &mut Noise) -> Vec<f32> {
        let r = f64::from(rate);
        let (mut p1, mut p2) = (0.0f32, 0.0f32);
        (0..((decay * 6.0).max(0.05) * r) as usize)
            .map(|i| {
                let t = i as f64 / r;
                let v = noise.next();
                let d1 = v - p1;
                p1 = v;
                let d2 = d1 - p2;
                p2 = d1;
                amp * 0.4 * d2 * (-t / decay).exp() as f32
            })
            .collect()
    }

    /// `hits` (second, sound) mixed into `secs` of silence.
    pub fn mix(hits: &[(f64, Vec<f32>)], secs: f64, rate: u32) -> Vec<f32> {
        let mut out = vec![0.0f32; (secs * f64::from(rate)) as usize];
        for (at, s) in hits {
            let o = (at * f64::from(rate)) as usize;
            for (i, v) in s.iter().enumerate() {
                if let Some(x) = out.get_mut(o + i) {
                    *x += v;
                }
            }
        }
        out
    }

    #[test]
    fn a_kick_snare_hat_pattern_comes_back_classified() {
        let rate = 48_000;
        let mut nz = Noise(7);
        let step = 0.125;
        let mut pattern = Vec::new();
        let mut want = Vec::new();
        for i in 0..16 {
            let at = 0.05 + i as f64 * step;
            let class = match i % 4 {
                0 => Class::Kick,
                2 => Class::Snare,
                _ => Class::ClosedHat,
            };
            let sound = match class {
                Class::Kick => kick(rate, 0.8),
                Class::Snare => snare(rate, 0.6, &mut nz),
                _ => hat(rate, 0.5, 0.02, &mut nz),
            };
            pattern.push((at, sound));
            want.push((at, class));
        }
        let found = hits(&mix(&pattern, 2.3, rate), rate);
        assert_eq!(found.len(), want.len(), "{found:?}");
        for (f, (at, class)) in found.iter().zip(&want) {
            assert!((f.at / f64::from(rate) - at).abs() < 0.01, "{f:?} for {at}");
            assert_eq!(f.class, *class, "at {at}");
        }
    }

    #[test]
    fn an_open_hat_rings_and_a_kick_with_a_hat_is_both() {
        let rate = 44_100;
        let mut nz = Noise(3);
        let open = hat(rate, 0.5, 0.15, &mut nz);
        let closed = hat(rate, 0.5, 0.015, &mut nz);
        let both: Vec<f32> = kick(rate, 0.8).iter().zip(hat(rate, 0.9, 0.02, &mut nz).into_iter().chain(std::iter::repeat(0.0))).map(|(a, b)| a + b).collect();
        let found = hits(&mix(&[(0.1, open), (0.6, closed), (0.9, both)], 1.4, rate), rate);
        let classes: Vec<Class> = found.iter().map(|h| h.class).collect();
        assert_eq!(classes, vec![Class::OpenHat, Class::ClosedHat, Class::Kick, Class::ClosedHat], "{found:?}");
        assert!(found[2].at == found[3].at);
    }

    #[test]
    fn louder_hits_get_higher_velocities() {
        let rate = 48_000;
        let found = hits(&mix(&[(0.1, kick(rate, 0.9)), (0.5, kick(rate, 0.2))], 1.0, rate), rate);
        assert_eq!(found.len(), 2);
        assert!(found[0].velocity == 127 && (40..110).contains(&found[1].velocity), "13 dB softer: {found:?}");
    }

    #[test]
    fn silence_and_a_very_short_clip_give_nothing() {
        assert!(hits(&vec![0.0; 48_000], 48_000).is_empty());
        assert!(hits(&[0.5; 200], 48_000).is_empty());
    }
}
