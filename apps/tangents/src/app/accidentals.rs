//! Accidentals on the canvas' note handles (see `model::note_grips::accidental`): a note of a
//! shape moved off the scale without bending its curve.
//!
//! - **Shift + scroll** over a note handle's ring steps its note to the next pitch that is not
//!   in the scale, up or down (wheel up, or a swipe right: up); back at its own line the
//!   accidental is gone. A burst of scrolling is one undo step.
//! - **Shift + drag** of the ring, up or down, does the same by the pointer: the note lands on
//!   the off-scale pitch nearest it (or back on its line). The curve stays; the drag's sideways
//!   part does nothing. One undo step, as every handle's drag.
//!
//! The note sounds as it lands; the toast says its pitch and how far it is off its line. In a
//! scale with all twelve pitches there is nothing off the scale: the toast says so.
//!
//! Shift is free on a handle's ring (it only frees the end grip's length off the grid, and adds
//! to the selection on a shape's body), and shift + scroll scrolls the canvas along only while
//! the pointer is not on a ring.

use super::Tangents;
use super::canvas_edit::EditDrag;
use crate::model::note_grips::accidental::{self, accidental_at, with_accidental};
use crate::model::render::{ScaleMap, ShapeNote};
use crate::model::shapes::Shape;
use crate::model::timing::{self as tm, BURST_S, Wheel};
use iced::Point;
use std::time::Instant;

/// How much coarser than a timing nudge a trackpad's swipe steps (a swipe is many pixels, an
/// octave has few stops).
const PAD_SLOW: f32 = 0.3;

/// A burst of shift + scroll over one note handle: its undo step, when it last moved, its
/// shape (and the shape as it was) and the time its note is read at.
#[derive(Clone, Debug)]
struct Burst {
    key: String,
    mark: u64,
    at: Instant,
    shape: usize,
    from: f64,
    orig: Shape,
}

/// The burst under way and its wheel's rest.
#[derive(Debug, Default)]
pub struct AccidentalState {
    burst: Option<Burst>,
    wheel: Wheel,
}

impl AccidentalState {
    /// Tests: the burst under way ends, as if the wheel had rested.
    #[cfg(test)]
    pub fn rest(&mut self) {
        if let Some(b) = &mut self.burst {
            b.at = Instant::now() - std::time::Duration::from_secs(5);
        }
    }
}

/// What the toast says where the scale has every pitch.
pub const NONE_OFF: &str = "no off-scale notes: this scale has every pitch";

/// What the toast says of a note now sounding `pitch` with accidental `acc`.
pub fn readout(pitch: u8, acc: i8) -> String {
    format!("{} · {}", crate::model::scales::pitch_name(pitch), accidental::words(acc))
}

impl Tangents {
    /// Shape `s`'s (as it shows) note read at `from`, the pitch its line plays and its scale.
    fn accidental_note(&self, s: &Shape, from: f64) -> Option<(ShapeNote, u8, ScaleMap)> {
        let n = self.notes_of(s).into_iter().find(|n| (n.from - from).abs() < 1e-6)?;
        let scale = self.inst_scale(s.inst);
        let base = scale.pitch(n.line)?;
        Some((n, base, scale))
    }

    /// Shift + scroll over shape `shape`'s note handle read at `from` (`dx`, `dy` as the views
    /// scroll; `pixels`: a trackpad's).
    pub(super) fn accidental_wheel(&mut self, shape: usize, from: f64, dx: f32, dy: f32, pixels: bool) {
        let now = Instant::now();
        let going = self
            .accidental
            .burst
            .as_ref()
            .is_some_and(|b| now.duration_since(b.at).as_secs_f64() < BURST_S && b.shape == shape && (b.from - from).abs() < 1e-6);
        if !going {
            let Some(orig) = self.canvas.shapes.get(shape).cloned() else { return };
            self.accidental.wheel.reset();
            let (key, mark) = (self.studio.gesture("accidental"), self.new_mark());
            self.accidental.burst = Some(Burst { key, mark, at: now, shape, from, orig });
        }
        let amount = tm::later_by(dx, dy, false) * if pixels { PAD_SLOW } else { 1.0 };
        let notches = self.accidental.wheel.add(amount, pixels);
        let Some(mut b) = self.accidental.burst.take() else { return };
        b.at = now;
        if notches != 0 {
            self.accidental_step(&b, notches);
        }
        self.accidental.burst = Some(b);
    }

    /// Burst `b`'s note `notches` off-scale pitches on (up: positive), within its undo step.
    fn accidental_step(&mut self, b: &Burst, notches: i64) {
        let shown = crate::model::shape_xf::applied(&b.orig, self.per_semitone()).into_owned();
        let Some((_, base, scale)) = self.accidental_note(&shown, b.from) else { return };
        let now = self.shown_shape(b.shape).map_or(0, |s| accidental_at(&s, b.from));
        let Some(acc) = accidental::stepped(&scale, base, now, notches) else {
            self.status = Some((NONE_OFF.into(), Instant::now()));
            return;
        };
        // (Back where the burst began: the shape as it was, no anchor put under the note.)
        let out = if acc == accidental_at(&shown, b.from) { shown.clone() } else { with_accidental(&shown, b.from, acc) };
        let changed = self.backed(&[(b.shape, b.orig.clone())], vec![(b.shape, out)]);
        self.replace(&b.key, b.mark, &changed);
        if acc != now {
            let pitch = sounding(base, acc);
            self.hear_note(shown.inst, pitch);
            self.status = Some((readout(pitch, acc), Instant::now()));
        }
    }

    /// Where a shift + drag of note handle `index` has its note (on `d.orig`, the shape as it
    /// shows): the time it is read at, its accidental as the drag began and now, and the pitch
    /// its line plays. None: no such note; an accidental of none: the scale has every pitch.
    pub(super) fn accidental_target(&self, d: &EditDrag, index: usize, at: Point) -> Option<(f64, i8, Option<i8>, u8)> {
        let (_, s) = d.orig.first()?;
        let g = *self.notes_of(s).get(index)?;
        let scale = self.inst_scale(s.inst);
        let base = scale.pitch(g.line)?;
        let v = self.canvas_view();
        let up = v.to_pt(at.x, at.y).d - v.to_pt(d.from.x, d.from.y).d;
        // The canvas' lines are the scale's: so many of them a semitone.
        let k = self.per_semitone();
        let want = f64::from(g.acc) + if k > 0.0 { up / k } else { 0.0 };
        Some((g.from, g.acc, accidental::nearest(&scale, base, want), base))
    }

    /// One step of a shift + drag of a note handle: its note's accidental as the pointer has
    /// it, the curve as it was.
    pub(super) fn accidental_dragged(&self, d: &EditDrag, index: usize, at: Point) -> Vec<(usize, Shape)> {
        let Some((i, s)) = d.orig.first() else { return Vec::new() };
        match self.accidental_target(d, index, at) {
            // (Back where the drag began: the shape as it was, no anchor put under the note.)
            Some((from, was, Some(acc), _)) if acc != was => vec![(*i, with_accidental(s, from, acc))],
            _ => d.orig.clone(),
        }
    }

    /// What a shift + drag of a note handle is heard and read by: how far the accidental has
    /// moved since it began, and the pitch it sounds; the toast says it (or that the scale has
    /// nothing off it).
    pub(super) fn accidental_heard(&mut self, d: &EditDrag, index: usize, at: Point) -> Option<(i64, i64, u8)> {
        let (_, was, acc, base) = self.accidental_target(d, index, at)?;
        let Some(acc) = acc else {
            self.status = Some((NONE_OFF.into(), Instant::now()));
            return None;
        };
        let pitch = sounding(base, acc);
        if d.heard.is_some_and(|h| h.2 != pitch) || (d.heard.is_none() && acc != was) {
            self.status = Some((readout(pitch, acc), Instant::now()));
        }
        Some((i64::from(acc) - i64::from(was), 0, pitch))
    }
}

/// The pitch a note whose line plays `base` sounds with accidental `acc`.
fn sounding(base: u8, acc: i8) -> u8 {
    u8::try_from(i16::from(base) + i16::from(acc)).ok().filter(|p| *p <= 127).unwrap_or(base)
}

#[cfg(test)]
mod tests;
