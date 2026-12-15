//! A block's voices: its bottom note (voice 0), its inner notes, its top note (the last). An
//! inner voice is evenly spaced between the bottom and the top (a held chord's: the chord's
//! tone) until it is dragged; then it keeps its own place ([`Voice`]): how far up the box it is,
//! so moved or stretched with the box it keeps its place in it, on the nearest line again (or,
//! `free`, the nearest semitone).
//!
//! Another number of steps keeps the moved voices where they are, each as the step nearest it
//! ([`regrouped`]); the new steps are evenly spaced.

use super::{Block, Row, STEPS_MAX, Voice, degree_at};
use crate::model::render::{ScaleMap, line_of};

/// The pitch at degree `d` of `scale`: the nearest line's, or (`free`) the nearest semitone
/// (between two lines, as far between their pitches as `d` is between them).
pub fn pitch_at(scale: &ScaleMap, d: f64, free: bool) -> Option<u8> {
    if !free {
        return scale.pitch(line_of(d));
    }
    let lo = d.floor();
    let a = f64::from(scale.pitch(lo as i64)?);
    let b = scale.pitch(lo as i64 + 1).map_or(a + 1.0, f64::from);
    let p = (a + (b - a) * (d - lo)).round();
    (0.0..=127.0).contains(&p).then_some(p as u8)
}

/// Moved voices `voices` (the inner ones, lowest first) of a block given `n` inner voices: each
/// to the one whose even place is nearest it (two that want one: the nearer keeps it, the other
/// is evenly spaced again); none left over.
pub fn regrouped(voices: &[Option<Voice>], n: usize) -> Vec<Option<Voice>> {
    let mut out: Vec<Option<Voice>> = vec![None; n];
    if n == 0 {
        return Vec::new();
    }
    let slots = (n + 1) as f64;
    for v in voices.iter().flatten() {
        let j = ((v.at * slots).round() as i64).clamp(1, n as i64) as usize;
        let dist = |x: &Voice| (x.at - j as f64 / slots).abs();
        if out[j - 1].is_none_or(|w| dist(v) < dist(&w)) {
            out[j - 1] = Some(*v);
        }
    }
    trimmed(out)
}

/// Without the unmoved voices at the end (none moved: empty, as a block never touched).
fn trimmed(mut v: Vec<Option<Voice>>) -> Vec<Option<Voice>> {
    while v.last().is_some_and(Option::is_none) {
        v.pop();
    }
    v
}

impl Block {
    /// How many inner voices it has: its steps, or its held chord's inner tones.
    pub fn inner(&self) -> usize {
        match &self.chord {
            Some(h) => h.pitches.len().saturating_sub(2),
            None => usize::from(self.steps.min(STEPS_MAX)),
        }
    }

    /// Inner voice `k`'s own place (1 the lowest inner voice), if it was moved.
    pub fn voice(&self, k: usize) -> Option<Voice> {
        k.checked_sub(1).and_then(|i| self.voices.get(i).copied().flatten())
    }

    /// Whether any inner voice was moved.
    pub fn voices_moved(&self) -> bool {
        self.voices.iter().any(Option::is_some)
    }

    /// Each voice's pitch in `scale`, the bottom first, the top last (none: out of MIDI's range).
    /// Two may be the same (they play once).
    pub fn voice_pitches(&self, scale: &ScaleMap) -> Vec<Option<u8>> {
        let mut out: Vec<Option<u8>> = match &self.chord {
            Some(h) => {
                let at = |d: f64| scale.pitch(line_of(d)).map(i32::from);
                let shift = match (at(self.d0), at(h.at)) {
                    (Some(a), Some(b)) => a - b,
                    _ => 0,
                };
                let mut p = h.pitches.clone();
                p.sort_unstable();
                p.into_iter().map(|p| u8::try_from(i32::from(p) + shift).ok().filter(|p| *p <= 127)).collect()
            }
            None => {
                let n = u32::from(self.steps.min(STEPS_MAX)) + 1;
                (0..=n).map(|k| scale.pitch(line_of(self.d0 + (self.d1 - self.d0) * f64::from(k) / f64::from(n)))).collect()
            }
        };
        let n = out.len();
        for (k, p) in out.iter_mut().enumerate().take(n.saturating_sub(1)).skip(1) {
            if let Some(v) = self.voice(k) {
                *p = pitch_at(scale, self.d0 + (self.d1 - self.d0) * v.at, v.free);
            }
        }
        out
    }

    /// With inner voice `k`'s own place `v` (none: evenly spaced again).
    pub fn with_voice(&self, k: usize, v: Option<Voice>) -> Block {
        let n = self.inner();
        if k == 0 || k > n {
            return self.clone();
        }
        let mut voices = self.voices.clone();
        voices.resize(n.max(voices.len()), None);
        voices.truncate(n);
        voices[k - 1] = v;
        Block { voices: trimmed(voices), ..self.clone() }
    }

    /// Every inner voice evenly spaced again (or the held chord's tone).
    pub fn voices_reset(&self) -> Block {
        Block { voices: Vec::new(), ..self.clone() }
    }

    /// The voices as the box mirrored in pitch has them: the order turned over, each as far
    /// from the other end.
    pub(super) fn voices_mirrored(&self) -> Vec<Option<Voice>> {
        let n = self.inner();
        let mut v: Vec<Option<Voice>> = (1..=n).map(|k| self.voice(k).map(|v| Voice { at: 1.0 - v.at, ..v })).collect();
        v.reverse();
        trimmed(v)
    }

    /// Inner voice `k` dragged to degree `d` in `scale`: on the nearest line (`free`: the
    /// nearest semitone), held between its neighbours (a line or a semitone from each). None
    /// when there is no room or no such voice.
    pub fn voice_dragged(&self, scale: &ScaleMap, k: usize, d: f64, free: bool) -> Option<Block> {
        let all = self.voice_pitches(scale);
        if k == 0 || k + 1 >= all.len() {
            return None;
        }
        let span = self.d1 - self.d0;
        if span.abs() < 1e-9 {
            return None;
        }
        // The nearest neighbours' pitches below and above.
        let lo = all[..k].iter().flatten().max().copied()?;
        let hi = all[k + 1..].iter().flatten().min().copied()?;
        let deg = if free {
            let p = i32::from(pitch_at(scale, d, true)?);
            let (a, b) = (i32::from(lo) + 1, i32::from(hi) - 1);
            if a > b {
                return None;
            }
            degree_at(scale, p.clamp(a, b) as u8)
        } else {
            let (a, b) = (degree_at(scale, lo).floor() as i64 + 1, degree_at(scale, hi).ceil() as i64 - 1);
            if a > b {
                return None;
            }
            let line = line_of(d).clamp(a, b);
            scale.pitch(line)?;
            line as f64
        };
        Some(self.with_voice(k, Some(Voice { at: (deg - self.d0) / span, free })))
    }

    /// The rows the inner voices play on (see [`Block::rows`]), with their voice: those not on
    /// the bottom's or the top's pitch (those rows are the box's edges).
    pub fn voice_rows(&self, scale: &ScaleMap, step: f64) -> Vec<(usize, Row)> {
        let all = self.voice_pitches(scale);
        let (Some(bottom), Some(top)) = (all.first().copied().flatten(), all.last().copied().flatten()) else { return Vec::new() };
        let rows = self.rows(scale, step);
        let n = all.len();
        (1..n.saturating_sub(1))
            .filter_map(|k| {
                let p = all[k].filter(|p| *p != bottom && *p != top)?;
                rows.iter().find(|r| r.pitch == p).map(|r| (k, *r))
            })
            .collect()
    }
}
