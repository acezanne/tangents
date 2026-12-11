//! A monophonic melody from audio: the pitch track (see [`super::pitch`]) cut into notes.
//!
//! A frame is *sounding* when it is pitched and no more than 24 dB under the loudest frame. A
//! note runs over consecutive sounding frames and ends at silence, at a pitch that moves more than
//! 0.6 semitone off the note's own (and stays off for two frames: one stray frame does not cut a
//! note), or at a fresh attack (the level jumping up), so a repeated note is two notes. Its pitch
//! is the median of its frames where most of them agree, an octave up winning where nearly as
//! many say so (see [`consensus`]; fractional: rounding to a semitone or the scale is the caller's);
//! its velocity follows its loudest frame, relative to the loudest note. Notes shorter than 40 ms
//! are dropped.

use super::pitch::{self, Frame};
use std::collections::HashMap;

/// A note found, in frames of the analysed audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    /// MIDI pitch, fractional.
    pub pitch: f64,
    pub velocity: u8,
}

/// Quietest sounding frame under the loudest, in dB. (Against the 95th percentile instead, a
/// take with thumps louder than its singing kept more of the singing but gained more junk from the
/// thumps' rumble: "extract bass to canvas" reads such a take in the voice's own band instead.)
const GATE_DB: f32 = -24.0;
/// How far the pitch may move before a new note begins (semitones).
const SPLIT: f64 = 0.6;
/// Shortest note kept (seconds).
const MIN_NOTE: f64 = 0.04;

/// The notes of `x` (mono, `rate` Hz).
pub fn melody(x: &[f32], rate: u32) -> Vec<Note> {
    let (frames, window) = pitch::track(x, rate);
    notes_of(x, &frames, window, rate)
}

/// The velocity of a level `db` under the loudest (0 dB: 127, -36 dB and under: 30).
pub fn velocity_of(db: f32) -> u8 {
    (127.0 + db.clamp(-36.0, 0.0) * 97.0 / 36.0).round().clamp(1.0, 127.0) as u8
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// The value at fraction `q` (0..=1) of `v` sorted.
pub fn percentile(v: &[f32], q: f64) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let i = ((s.len().saturating_sub(1)) as f64 * q.clamp(0.0, 1.0)).round() as usize;
    s.get(i).copied().unwrap_or(0.0)
}

/// The pitch most of `weighted` (MIDI pitch, weight) agree on: the one with the most weight
/// within 3/4 semitone of it; then, of the pitches an octave or two above it with at least 60 %
/// of that support, the highest (a weak fundamental reads as a multiple of its period, so an
/// octave low, far more often than the other way); then the median of those within a semitone.
pub fn consensus(weighted: &[(f64, f64)]) -> Option<f64> {
    let support = |m: f64| weighted.iter().filter(|w| (w.0 - m).abs() <= 0.75).map(|w| w.1).sum::<f64>();
    let scored: Vec<(f64, f64)> = weighted.iter().map(|w| (w.0, support(w.0))).collect();
    let best = scored.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let up = |m: f64| [12.0, 24.0].iter().any(|o| (m - best.0 - o).abs() <= 1.0);
    let top = scored.iter().filter(|s| s.1 >= 0.6 * best.1 && up(s.0)).map(|s| s.0).fold(best.0, f64::max);
    let mut near: Vec<f64> = weighted.iter().map(|w| w.0).filter(|m| (m - top).abs() <= 1.0).collect();
    Some(median(&mut near))
}

/// A run of pitched frames `a..=b`: begun by an attack, and where it begins and ends when a dip
/// in the waveform says so.
#[derive(Clone, Copy, Debug)]
struct Run {
    a: usize,
    b: usize,
    fresh: bool,
    start: Option<f64>,
    end: Option<f64>,
}

/// Block RMS levels of `x`, `block` frames each.
fn envelope(x: &[f32], block: usize) -> Vec<f32> {
    x.chunks(block.max(1)).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect()
}

/// [`melody`] of `x` from its pitch track, whose windows are `window` frames long.
pub fn notes_of(x: &[f32], frames: &[Frame], window: f64, rate: u32) -> Vec<Note> {
    let loudest = frames.iter().map(|f| f.rms).fold(0.0f32, f32::max);
    if loudest < 1e-4 || frames.is_empty() {
        return Vec::new();
    }
    let gate = loudest * 10f32.powf(GATE_DB / 20.0);
    // Pitches of the sounding frames, smoothed by a median of five sounding neighbours.
    let raw: Vec<Option<f64>> = frames.iter().map(|f| f.f0.filter(|_| f.rms >= gate).map(pitch::midi_of)).collect();
    let pitches: Vec<Option<f64>> = (0..raw.len())
        .map(|k| {
            raw[k]?;
            let mut near: Vec<f64> = (k.saturating_sub(2)..(k + 3).min(raw.len())).filter_map(|j| raw[j]).collect();
            Some(median(&mut near))
        })
        .collect();
    // Attacks: the level well above its least over the last 30 ms.
    let attack: Vec<bool> = (0..frames.len())
        .map(|k| {
            let from = k.saturating_sub(6);
            let least = frames[from..k].iter().map(|f| f.rms).fold(f32::INFINITY, f32::min);
            k > 0 && frames[k].rms > gate * 1.5 && frames[k].rms > least * 2.0
        })
        .collect();
    let hop = frames.get(1).map_or(window / 4.0, |f| f.at - frames[0].at);
    // Runs of frames: (first, last, begun by an attack).
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut cur: Option<(usize, f64, bool)> = None;
    for k in 0..frames.len() {
        let Some(m) = pitches[k] else {
            if let Some((a, _, fresh)) = cur.take() {
                runs.push((a, k - 1, fresh));
            }
            continue;
        };
        match cur {
            None => cur = Some((k, m, false)),
            Some((a, reference, began)) => {
                // The note's own pitch: the median of its first frames (up to five).
                let reference = if k - a <= 5 {
                    let mut first: Vec<f64> = (a..k).filter_map(|j| pitches[j]).collect();
                    median(&mut first)
                } else {
                    reference
                };
                let off = |j: usize| pitches.get(j).copied().flatten().is_none_or(|p| (p - reference).abs() > SPLIT);
                let moved = (m - reference).abs() > SPLIT && off(k + 1);
                let fresh = attack[k] && !attack[k - 1] && k - a > 4;
                if moved || fresh {
                    runs.push((a, k - 1, began));
                    cur = Some((k, m, fresh));
                } else {
                    cur = Some((a, reference, began));
                }
            }
        }
    }
    if let Some((a, _, fresh)) = cur {
        runs.push((a, frames.len() - 1, fresh));
    }
    let pitch_of = |a: usize, b: usize| {
        let ps: Vec<(f64, f64)> = (a..=b).filter_map(|j| pitches[j].map(|p| (p, frames[j].clarity.max(0.05)))).collect();
        consensus(&ps).unwrap_or(0.0)
    };
    // The waveform's level in blocks of at least 2 ms and a period and a bit of the note (so a
    // low note's own cycles do not read as dips): where notes really begin and end (the pitch
    // track's long windows only say roughly), and the dips that strike a note anew.
    let mut envs: HashMap<usize, Vec<f32>> = HashMap::new();
    let block_for = |p: f64| {
        let ms = (1.25 * 1000.0 / pitch::hz_of(p)).max(2.0).ceil();
        ((ms / 1000.0 * f64::from(rate)) as usize).max(1)
    };
    let level_in = |env: &[f32], block: usize, from: f64, to: f64| {
        let at = |t: f64| ((t.max(0.0) / block as f64) as usize).min(env.len());
        let mut v: Vec<f64> = env[at(from)..at(to).max(at(from))].iter().map(|v| f64::from(*v)).collect();
        if v.is_empty() { None } else { Some(median(&mut v)) }
    };
    // A dip (under a fifth of the note's level, back over half within 30 ms) inside a run cuts it:
    // a note sung or played again on the same pitch, or a pitch change with a break.
    let min_frames = (MIN_NOTE * f64::from(rate) / hop).ceil() as usize;
    let mut cut: Vec<Run> = Vec::new();
    for (a, b, fresh) in runs {
        let mut run = Run { a, b, fresh, start: None, end: None };
        let block = block_for(pitch_of(a, b));
        let env = envs.entry(block).or_insert_with(|| envelope(x, block));
        let at = |t: f64| ((t.max(0.0) / block as f64) as usize).min(env.len());
        let level = level_in(env, block, frames[a].at, frames[b].at).unwrap_or(f64::from(frames[a].rms));
        let back_within = ((0.03 * f64::from(rate)) as usize / block).max(2);
        let mut j = at(frames[a].at + window / 4.0);
        let stop = at(frames[b].at - window / 4.0);
        while j < stop {
            if f64::from(env[j]) < level * 0.2
                && let Some(up) = (j..(j + back_within).min(env.len())).find(|&i| f64::from(env[i]) >= level * 0.5)
            {
                let (dip_start, dip_end) = ((j * block) as f64, (up * block) as f64);
                // The first frame whose centre is past the dip.
                let k = (run.a..=run.b).find(|&k| frames[k].at >= dip_end).unwrap_or(run.b);
                if k > run.a + min_frames && k + min_frames <= run.b {
                    cut.push(Run { b: k - 1, end: Some(dip_start), ..run });
                    run = Run { a: k, b: run.b, fresh: true, start: Some(dip_end), end: None };
                }
                j = up;
            }
            j += 1;
        }
        cut.push(run);
    }
    // A glide cut a note in two on the same semitone: one note again (unless the second was
    // struck anew).
    let mut runs: Vec<Run> = Vec::new();
    for r in cut {
        match runs.last_mut() {
            Some(last) if last.b + 1 == r.a && !r.fresh && pitch_of(last.a, last.b).round() == pitch_of(r.a, r.b).round() => {
                last.b = r.b;
                last.end = r.end;
            }
            _ => runs.push(r),
        }
    }
    let min = MIN_NOTE * f64::from(rate);
    let mut out: Vec<(f64, f64, f64, f32)> = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        let (a, b) = (r.a, r.b);
        let p = pitch_of(a, b);
        let (fa, fb) = (frames[a].at, frames[b].at);
        let block = block_for(p);
        let env = envs.entry(block).or_insert_with(|| envelope(x, block));
        let at = |t: f64| ((t.max(0.0) / block as f64) as usize).min(env.len());
        let level = level_in(env, block, fa, fb).unwrap_or(f64::from(frames[a].rms));
        // After a rest: from the last quiet block before the note (not before the one ahead).
        let after_rest = i == 0 || runs[i - 1].b + 1 < a;
        let start = match r.start {
            Some(t) => t,
            None if after_rest => {
                let lo = if i == 0 { 0 } else { at(frames[runs[i - 1].b].at) };
                let hi = at(fa + window / 2.0);
                (lo..hi).rev().find(|&j| f64::from(env[j]) < level / 3.0).map_or((lo * block) as f64, |j| ((j + 1) * block) as f64)
            }
            None => fa - hop / 2.0,
        };
        let before_rest = runs.get(i + 1).is_none_or(|n| b + 1 < n.a);
        let end = match r.end {
            Some(t) => t,
            None if before_rest => {
                let lo = at(fb - window / 2.0);
                let hi = runs.get(i + 1).map_or(env.len(), |n| at(frames[n.a].at));
                (lo..hi).find(|&j| f64::from(env[j]) < level / 3.0).map_or((hi * block) as f64, |j| (j * block) as f64)
            }
            None => fb + hop / 2.0,
        };
        // Notes one at a time: the one before ends where this one begins (it keeps the shortest
        // note's length).
        let start = match out.last_mut() {
            Some(p) if start < p.1 => {
                p.1 = start.max(p.0 + min);
                start.max(p.1)
            }
            _ => start,
        };
        let peak = (a..=b).map(|j| frames[j].rms).fold(0.0f32, f32::max);
        if end - start >= min {
            out.push((start.max(0.0), end, p, peak));
        }
    }
    let top = out.iter().map(|n| n.3).fold(0.0f32, f32::max).max(1e-9);
    out.into_iter()
        .map(|(start, end, pitch, peak)| Note { start, end, pitch, velocity: velocity_of(20.0 * (peak / top).log10()) })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// MIDI pitch to Hz.
    pub fn hz(m: f64) -> f64 {
        440.0 * 2f64.powf((m - 69.0) / 12.0)
    }

    /// Notes (start s, length s, midi, amp) as a band-limited saw or a sine, phase-continuous
    /// across a change of pitch, with 5 ms fades at rests.
    pub fn synth(notes: &[(f64, f64, f64, f32)], secs: f64, rate: u32, saw: bool) -> Vec<f32> {
        let n = (secs * f64::from(rate)) as usize;
        let mut out = vec![0.0f32; n];
        let r = f64::from(rate);
        let mut phase = 0.0f64;
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f64 / r;
            let Some(&(s, l, m, amp)) = notes.iter().find(|x| t >= x.0 && t < x.0 + x.1) else {
                continue;
            };
            let f = hz(m);
            phase += f / r;
            let fade = ((t - s) / 0.005).min((s + l - t) / 0.005).clamp(0.0, 1.0) as f32;
            let v = if saw {
                let harmonics = ((r / 2.0 / f) as usize).clamp(1, 30);
                (1..=harmonics).map(|h| (std::f64::consts::TAU * phase * h as f64).sin() / h as f64).sum::<f64>() * 0.6
            } else {
                (std::f64::consts::TAU * phase).sin()
            };
            *o = amp * fade * v as f32;
        }
        out
    }

    fn check(found: &[Note], want: &[(f64, f64, f64, f32)], rate: u32, tol: f64) {
        assert_eq!(found.len(), want.len(), "{found:?}");
        for (f, w) in found.iter().zip(want) {
            let (s, e) = (f.start / f64::from(rate), f.end / f64::from(rate));
            assert!((s - w.0).abs() < tol, "start {s} for {w:?} ({found:?})");
            assert!((e - (w.0 + w.1)).abs() < tol * 1.5, "end {e} for {w:?}");
            assert_eq!(f.pitch.round(), w.2, "pitch {} for {w:?}", f.pitch);
        }
    }

    #[test]
    fn a_sine_melody_comes_back_note_for_note() {
        let rate = 48_000;
        let want = [(0.1, 0.4, 60.0, 0.5), (0.6, 0.2, 64.0, 0.5), (0.8, 0.3, 67.0, 0.25), (1.3, 0.5, 72.0, 0.5)];
        let found = melody(&synth(&want, 2.0, rate, false), rate);
        check(&found, &want, rate, 0.03);
        assert!(found[2].velocity < found[0].velocity, "the quieter note is softer");
    }

    #[test]
    fn a_saw_bass_line_down_to_41_hz() {
        let rate = 44_100;
        // E1 (41.2 Hz), A1, B0-ish range is below the tracker's reach: E1 is the lowest asked for.
        let want = [(0.0, 0.4, 28.0, 0.6), (0.5, 0.4, 33.0, 0.6), (1.0, 0.25, 35.0, 0.6), (1.25, 0.25, 31.0, 0.6)];
        let found = melody(&synth(&want, 1.8, rate, true), rate);
        check(&found, &want, rate, 0.04);
    }

    #[test]
    fn repeated_notes_are_kept_apart_by_their_attacks() {
        let rate = 48_000;
        // Two notes on the same pitch with only a short dip between: the attack splits them.
        let x = synth(&[(0.1, 0.3, 62.0, 0.2), (0.4, 0.3, 62.0, 0.6)], 1.0, rate, false);
        let found = melody(&x, rate);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!((found[1].start / f64::from(rate) - 0.4).abs() < 0.04, "{found:?}");
    }

    #[test]
    fn a_vocal_glide_rises_semitone_by_semitone() {
        let rate = 48_000;
        let r = f64::from(rate);
        // A sine gliding from A3 (57) to E4 (64) over a second, then holding.
        let mut phase = 0.0f64;
        let x: Vec<f32> = (0..(1.6 * r) as usize)
            .map(|i| {
                let t = i as f64 / r;
                let m = 57.0 + 7.0 * (t / 1.0).min(1.0);
                phase += hz(m) / r;
                0.5 * (std::f64::consts::TAU * phase).sin() as f32
            })
            .collect();
        let found = melody(&x, rate);
        let pitches: Vec<f64> = found.iter().map(|n| n.pitch.round()).collect();
        assert!(pitches.windows(2).all(|w| w[1] > w[0]), "rises: {pitches:?}");
        assert!(pitches.first().is_some_and(|p| (*p - 57.0).abs() <= 1.0) && pitches.last() == Some(&64.0), "{pitches:?}");
        assert!(found.len() >= 5, "a run of semitones: {pitches:?}");
    }

    #[test]
    fn silence_and_a_very_short_clip_give_nothing() {
        assert!(melody(&vec![0.0; 96_000], 48_000).is_empty());
        assert!(melody(&[0.3; 100], 48_000).is_empty());
        assert!(melody(&synth(&[(0.0, 0.02, 60.0, 0.5)], 0.03, 48_000, false), 48_000).is_empty(), "shorter than a note");
    }
}
