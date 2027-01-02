//! A sung bass line from audio ("extract bass to canvas"): every syllable a note, its pitch
//! second.
//!
//! A voice singing a bass line into a laptop's microphone is hard on [`super::melody`]: plosives
//! thump far louder than the singing (and set a gate on the loudest frame), mains hum fills the
//! rests, and the fundamental is weak. Here the timing comes from the level, the pitch only after:
//!
//! - the level is read in the voice's own band ([`LEVEL_BAND`]: thumps and hum under it, hiss
//!   over it), every 5 ms over 20 ms, smoothed over 35 ms;
//! - a frame sounds when it is no more than [`RANGE_DB`] under the loud frames (the 95th
//!   percentile, not the loudest) and well over the noise floor (the 10th percentile);
//! - a run of sounding frames is one or more syllables: it is cut at each dip of at least
//!   [`DIP_DB`] under the level on both sides (within 120 ms), so "da-da-dum" is three notes,
//!   though the voice never stops; no piece shorter than [`MIN_NOTE`];
//! - each note's pitch is the consensus (see [`super::melody::consensus`]) of the pitch track's
//!   frames ([`super::pitch::VOICE`], on [`PITCH_BAND`]) in its steady middle (past the first
//!   fifth and 30 ms, before the last 15 %), a slide into it left out; with none pitched there,
//!   any of its frames; a piece with none at all is no syllable (a thump, a breath) and goes. (A
//!   thump that clipped can ring pitched; on its own, away from any syllable, it is placed as a
//!   note, easily deleted: a syllable is never dropped for looking like one.)
//!
//! The pitch stays as sung; the octave and the tuning are the caller's (see `super::retune`).

use super::melody::{Note, consensus, percentile, velocity_of};
use super::pitch::{self, Frame};
use soundcraft_dsp::biquad::{Biquad, FilterType};

/// The band the level is read in (Hz).
pub const LEVEL_BAND: (f32, f32) = (60.0, 600.0);
/// The band the pitch is read in (Hz): over the hum, with the harmonics that carry a weak
/// fundamental.
pub const PITCH_BAND: (f32, f32) = (80.0, 1000.0);
/// How far under the loud frames a frame still sounds (dB).
pub const RANGE_DB: f32 = 24.0;
/// How far over the noise floor a frame must be to sound (dB).
const OVER_NOISE_DB: f32 = 8.0;
/// A dip this deep under both sides cuts a note (dB).
pub const DIP_DB: f32 = 5.0;
/// How far each side of a dip is looked at (seconds).
const DIP_REACH: f64 = 0.12;
/// Shortest note (seconds).
pub const MIN_NOTE: f64 = 0.06;
/// A gap shorter than this inside a run is bridged (seconds).
const BRIDGE: f64 = 0.025;
/// Frames every 5 ms; levels over 20 ms; smoothed over seven frames.
const HOP: f64 = 0.005;
const LEVEL_SPAN: f64 = 0.02;
const SMOOTH: usize = 3;
/// Quieter than this everywhere: nothing to find (dBFS).
const SILENT_DB: f32 = -90.0;

/// 4th-order Butterworth high- and low-passes, kept from one block to the next.
pub struct Band([Biquad; 4]);

impl Band {
    /// From `lo` to `hi` Hz.
    pub fn new(rate: u32, (lo, hi): (f32, f32)) -> Band {
        let f = |kind, hz, q| Biquad::design(kind, hz, q, 0.0, rate as f32);
        let (q1, q2) = (0.541_196_1, 1.306_563);
        Band([f(FilterType::HighPass, lo, q1), f(FilterType::HighPass, lo, q2), f(FilterType::LowPass, hi, q1), f(FilterType::LowPass, hi, q2)])
    }

    pub fn process(&mut self, block: &mut [f32]) {
        self.0.iter_mut().for_each(|b| b.process_block(block));
    }
}

/// `x` through a [`Band`] from `lo` to `hi` Hz.
pub fn band(x: &[f32], rate: u32, lo: f32, hi: f32) -> Vec<f32> {
    let mut out = x.to_vec();
    Band::new(rate, (lo, hi)).process(&mut out);
    out
}

/// Levels in dB of `x`, every `hop` frames, each over `span` frames around.
fn levels(x: &[f32], hop: usize, span: usize) -> Vec<f32> {
    let half = span / 2;
    (0..x.len() / hop.max(1))
        .map(|k| {
            let c = k * hop;
            let w = &x[c.saturating_sub(half)..(c + half).min(x.len())];
            let ms = w.iter().map(|v| v * v).sum::<f32>() / w.len().max(1) as f32;
            10.0 * (ms + 1e-20).log10()
        })
        .collect()
}

/// `v` averaged over `k` either side.
fn smooth(v: &[f32], k: usize) -> Vec<f32> {
    (0..v.len())
        .map(|i| {
            let w = &v[i.saturating_sub(k)..(i + k + 1).min(v.len())];
            w.iter().sum::<f32>() / w.len() as f32
        })
        .collect()
}

/// Runs `a..b` of frames over `gate`, gaps of under `bridge` frames bridged.
fn runs_over(level: &[f32], gate: f32, bridge: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut k = 0;
    while k < level.len() {
        if level[k] <= gate {
            k += 1;
            continue;
        }
        let a = k;
        while k < level.len() && level[k] > gate {
            k += 1;
        }
        match out.last_mut() {
            Some(last) if a - last.1 < bridge => last.1 = k,
            _ => out.push((a, k)),
        }
    }
    out
}

/// Run `a..b` cut at its dips: the pieces' bounds.
fn cut_at_dips(level: &[f32], a: usize, b: usize, reach: usize, shortest: usize) -> Vec<(usize, usize)> {
    let mut cuts = vec![a];
    for i in a + 2..b.saturating_sub(2) {
        if !(level[i] <= level[i - 1] && level[i] < level[i + 1]) {
            continue;
        }
        let left = level[i.saturating_sub(reach).max(a)..i].iter().copied().fold(f32::MIN, f32::max);
        let right = level[i + 1..(i + reach).min(b)].iter().copied().fold(f32::MIN, f32::max);
        if left.min(right) - level[i] >= DIP_DB && cuts.last().is_some_and(|c| i - c >= shortest) {
            cuts.push(i);
        }
    }
    // The last piece too short: its cut goes.
    if cuts.len() > 1 && cuts.last().is_some_and(|c| b - c < shortest) {
        cuts.pop();
    }
    cuts.push(b);
    cuts.windows(2).map(|w| (w[0], w[1])).filter(|(s, e)| e - s >= shortest).collect()
}

/// The pitch of frames `from..to` (input frames): the consensus of the pitched track frames in
/// the steady middle, else of any in it.
fn pitch_in(track: &[Frame], from: f64, to: f64, rate: f64) -> Option<f64> {
    let len = to - from;
    let (m0, m1) = (from + (0.2 * len).max(0.03 * rate), to - 0.15 * len);
    let pick = |lo: f64, hi: f64| -> Vec<(f64, f64)> {
        track.iter().filter(|f| f.at >= lo && f.at < hi).filter_map(|f| f.f0.map(|hz| (pitch::midi_of(hz), f.clarity.max(0.05)))).collect()
    };
    let any = pick(from, to);
    let steady = if m1 > m0 { pick(m0, m1) } else { Vec::new() };
    consensus(&steady).or_else(|| consensus(&any))
}

/// The notes of `x` (mono, `rate` Hz), sung: see the module's notes.
pub fn bass(x: &[f32], rate: u32) -> Vec<Note> {
    if rate == 0 {
        return Vec::new();
    }
    let (track, _) = pitch::track_with(&band(x, rate, PITCH_BAND.0, PITCH_BAND.1), rate, &pitch::VOICE);
    notes_of(&band(x, rate, LEVEL_BAND.0, LEVEL_BAND.1), &track, rate)
}

/// [`bass`] from the audio in the level's band ([`LEVEL_BAND`]) and the pitch track of it in the
/// pitch's ([`PITCH_BAND`]).
pub fn notes_of(voice: &[f32], track: &[Frame], rate: u32) -> Vec<Note> {
    let r = f64::from(rate);
    let hop = (HOP * r).round() as usize;
    if rate == 0 || hop == 0 || voice.len() < 4 * hop {
        return Vec::new();
    }
    let raw = levels(voice, hop, (LEVEL_SPAN * r) as usize);
    let loud = percentile(&raw, 0.95);
    if loud < SILENT_DB {
        return Vec::new();
    }
    let gate = (loud - RANGE_DB).max(percentile(&raw, 0.10) + OVER_NOISE_DB);
    let level = smooth(&raw, SMOOTH);
    let frames = |s: f64| (s / HOP).round() as usize;

    let mut found: Vec<(f64, f64, Option<f64>, f32)> = Vec::new();
    for (a, b) in runs_over(&level, gate, frames(BRIDGE)) {
        for (s, e) in cut_at_dips(&level, a, b, frames(DIP_REACH), frames(MIN_NOTE)) {
            let (from, to) = ((s * hop) as f64, ((e * hop) as f64).min(voice.len() as f64));
            let peak = level[s..e].iter().copied().fold(f32::MIN, f32::max);
            found.push((from, to, pitch_in(track, from, to, r), peak));
        }
    }
    // A piece with no pitched frame at all is a thump, a breath or a click, not a syllable.
    let top = found.iter().filter(|n| n.2.is_some()).map(|n| n.3).fold(f32::MIN, f32::max);
    found.iter().filter_map(|n| Some(Note { start: n.0, end: n.1, pitch: n.2?, velocity: velocity_of(n.3 - top) })).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::extract::drums::tests::Noise;
    use crate::extract::melody::tests::hz;

    /// A sung line: (start s, length s, midi, amp) as a voice into a laptop: harmonics 1-10 with
    /// the fundamental 20 dB down and the 2nd and 3rd strongest, vibrato (`cents` at 5.5 Hz), an
    /// 80 ms slide up into each note from a semitone and a half under, a consonant's noise burst
    /// before each, a noise floor 30 dB down, mains hum in the rests, a plosive's thump far louder
    /// than the singing on the first note's onset, the whole line `flat` cents flat, clipped.
    pub fn sung(notes: &[(f64, f64, f64, f32)], secs: f64, rate: u32, cents: f64, flat: f64) -> Vec<f32> {
        let r = f64::from(rate);
        let n = (secs * r) as usize;
        let mut out = vec![0.0f32; n];
        let mut nz = Noise(7);
        let gains = [0.1, 1.0, 0.9, 0.5, 0.4, 0.25, 0.2, 0.12, 0.08, 0.05];
        let mut phase = 0.0f64;
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f64 / r;
            let mut v = 0.03 * nz.next() as f64 + 0.02 * (std::f64::consts::TAU * 50.0 * t).sin();
            if let Some(&(s, l, m, amp)) = notes.iter().find(|x| t >= x.0 && t < x.0 + x.1) {
                let into = t - s;
                let slide = if into < 0.08 { -1.5 * (1.0 - into / 0.08) } else { 0.0 };
                let vib = cents / 100.0 * (std::f64::consts::TAU * 5.5 * t).sin();
                let f = hz(m + slide + vib - flat / 100.0);
                phase += f / r;
                let fade = (into / 0.015).min((s + l - t) / 0.03).clamp(0.0, 1.0);
                let voice: f64 = gains.iter().enumerate().map(|(h, g)| g * (std::f64::consts::TAU * phase * (h + 1) as f64).sin()).sum();
                v += f64::from(amp) * fade * voice * 0.3;
                // The consonant: 15 ms of noise at the start.
                if into < 0.015 {
                    v += f64::from(amp) * 0.3 * nz.next() as f64;
                }
            }
            *o = v as f32;
        }
        // The thump: 40 ms at 25 Hz, ten times the singing, as the first note begins.
        let at = (notes.first().map_or(0.0, |n| n.0) * r) as usize;
        for j in 0..(0.04 * r) as usize {
            if let Some(o) = out.get_mut(at + j) {
                *o += 2.0 * (std::f64::consts::TAU * 25.0 * j as f64 / r).sin() as f32;
            }
        }
        // Clipped, as the recorder would.
        out.iter().map(|v| v.clamp(-1.0, 1.0)).collect()
    }

    /// A bass line of eighths and quarters with legato, repeated and stepwise notes.
    pub const LINE: [(f64, f64, f64, f32); 8] = [
        (0.20, 0.30, 40.0, 0.6),
        (0.55, 0.15, 40.0, 0.6),
        (0.75, 0.35, 43.0, 0.5),
        (1.15, 0.20, 45.0, 0.7),
        (1.40, 0.45, 38.0, 0.5),
        (1.90, 0.18, 36.0, 0.6),
        (2.12, 0.18, 38.0, 0.4),
        (2.35, 0.50, 40.0, 0.6),
    ];

    fn check(found: &[Note], want: &[(f64, f64, f64, f32)], rate: u32, flat: f64) {
        let r = f64::from(rate);
        assert_eq!(found.len(), want.len(), "every note: {found:?}");
        for (f, w) in found.iter().zip(want) {
            assert!((f.start / r - w.0).abs() < 0.04, "start {} for {w:?}", f.start / r);
            assert!((f.end / r - (w.0 + w.1)).abs() < 0.06, "end {} for {w:?}", f.end / r);
            assert!((f.pitch - (w.2 - flat / 100.0)).abs() < 0.75, "pitch {} for {w:?} (no octave errors)", f.pitch);
        }
    }

    #[test]
    fn a_sung_line_is_placed_note_for_note() {
        let rate = 48_000;
        let x = sung(&LINE, 3.0, rate, 30.0, 40.0);
        check(&bass(&x, rate), &LINE, rate, 40.0);
        // Wide vibrato too.
        let x = sung(&LINE, 3.0, rate, 80.0, 0.0);
        check(&bass(&x, rate), &LINE, rate, 0.0);
    }

    #[test]
    fn legato_syllables_are_cut_at_their_dips() {
        let rate = 48_000;
        let r = f64::from(rate);
        // "da-da-da" on one pitch without a rest: the level dips 12 dB between them.
        let x: Vec<f32> = (0..(1.2 * r) as usize)
            .map(|i| {
                let t = i as f64 / r;
                let within = (t - 0.1).rem_euclid(0.3);
                let env = if t < 0.1 || t > 1.0 {
                    0.0
                } else if within < 0.04 {
                    0.25
                } else {
                    1.0
                };
                (env * 0.3 * ((std::f64::consts::TAU * 110.0 * t).sin() + 0.5 * (std::f64::consts::TAU * 220.0 * t).sin())) as f32
            })
            .collect();
        let found = bass(&x, rate);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found.iter().all(|n| (n.pitch - 45.0).abs() < 0.3), "{found:?}");
    }

    #[test]
    fn silence_noise_and_a_short_clip_give_nothing() {
        assert!(bass(&vec![0.0; 48_000], 48_000).is_empty());
        assert!(bass(&[0.1; 100], 48_000).is_empty());
        let mut nz = Noise(3);
        let hiss: Vec<f32> = (0..48_000).map(|_| 0.01 * nz.next()).collect();
        assert!(bass(&hiss, 48_000).len() <= 1, "steady noise is not a line");
    }
}
