//! Accidentals: a note of a shape off the scale.
//!
//! A shape's notes follow the key: each is read on a pitch line and plays that line's pitch.
//! An accidental moves one note off its line by a few semitones without bending the curve: it
//! is kept on the anchor where the note starts (`shapes::NoteMark::accidental`), as a signed
//! number of semitones from the pitch its line gives it, and the renderer adds it (see
//! `render::shape_notes`). So it goes with the note wherever the curve takes it.
//!
//! Setting one by hand only ever lands on pitches that are **not in the scale** (the scale's
//! own pitches are what the curve is for), or back on the note's own line, which takes the
//! accidental away again: the [`stops`]. A scale with all twelve pitches has no such stops.
//!
//! What an edit does to it:
//!
//! - *The curve moved or reshaped* (a handle's drag, a transpose, a move on the canvas): the
//!   accidental stays that many semitones off whatever line the note is read on now. Where the
//!   new line's pitch plus the offset is a pitch of the scale, the note plays it all the same
//!   (it is still marked raised or lowered, but no longer as off the scale).
//! - *The key or scale changed*: the same, from the new scale's pitch for its line.
//! - *Copied, pasted, duplicated, cut by the knife*: it is on the anchor, and goes with it.

use super::{mark_at, marked};
use crate::model::render::ScaleMap;
use crate::model::shapes::Shape;

/// The furthest (semitones) an accidental set by hand goes from its line: within the octave.
pub const REACH: i8 = 11;

/// Whether `scale` leaves pitches out: only then is there an accidental to set.
pub fn has_off_scale(scale: &ScaleMap) -> bool {
    scale.len() < 12
}

/// Whether `pitch` is not one of `scale`'s.
pub fn is_off(scale: &ScaleMap, pitch: u8) -> bool {
    scale.degree_of(pitch).is_none()
}

/// Where an accidental on a note whose line plays `base` may be set (semitones from `base`,
/// ascending): 0 (none) and every pitch within [`REACH`] that is not in `scale`.
pub fn stops(scale: &ScaleMap, base: u8) -> Vec<i8> {
    (-REACH..=REACH).filter(|a| *a == 0 || u8::try_from(i16::from(base) + i16::from(*a)).is_ok_and(|p| p <= 127 && is_off(scale, p))).collect()
}

/// The accidental `notches` stops on from `acc` (up: positive), for a note whose line plays
/// `base`: it stays at the last stop that way. None: the scale has every pitch.
pub fn stepped(scale: &ScaleMap, base: u8, acc: i8, notches: i64) -> Option<i8> {
    if !has_off_scale(scale) {
        return None;
    }
    let stops = stops(scale, base);
    let mut now = acc;
    for _ in 0..notches.unsigned_abs().min(64) {
        let next = if notches > 0 { stops.iter().copied().find(|s| *s > now) } else { stops.iter().rev().copied().find(|s| *s < now) };
        match next {
            Some(s) => now = s,
            None => break,
        }
    }
    Some(now)
}

/// The stop nearest `want` semitones from `base` (a tie: the one nearer the line). None: the
/// scale has every pitch.
pub fn nearest(scale: &ScaleMap, base: u8, want: f64) -> Option<i8> {
    if !has_off_scale(scale) {
        return None;
    }
    stops(scale, base).into_iter().min_by(|a, b| (f64::from(*a) - want).abs().total_cmp(&(f64::from(*b) - want).abs()).then(a.abs().cmp(&b.abs())))
}

/// The same shape with the note read at time `t` given accidental `acc` (0: none).
pub fn with_accidental(s: &Shape, t: f64, acc: i8) -> Shape {
    marked(s, t, |m| m.accidental = (acc != 0).then_some(acc))
}

/// The accidental of the note read at time `t` (0: none).
pub fn accidental_at(s: &Shape, t: f64) -> i8 {
    mark_at(s, t).and_then(|m| m.accidental).unwrap_or(0)
}

/// An accidental as a person reads it: "raised 1", "lowered 3", "on its line".
pub fn words(acc: i8) -> String {
    match acc {
        0 => "on its line".into(),
        a if a > 0 => format!("raised {a}"),
        a => format!("lowered {}", -i16::from(a)),
    }
}

#[cfg(test)]
mod tests;
