//! Note handles on the canvas (see `model::note_grips`): a highlighted curve (the one selected
//! shape, with the select tool) shows a ring on the curve for each note it renders instead of
//! its anchors; ctrl held shows the anchors again (and they are edited as ever).
//!
//! - Dragging a ring moves its note: up and down by pitch lines, along by grid steps, pulling
//!   the curve round it along (alt: only this note), one undo step, the note heard as it moves.
//! - A double-click on the curve between two rings begins a note there (see
//!   `note_grips::insert_time`), one undo step.
//! - Alt + scroll over a ring gives its note a manual timing offset of its own (alt + shift +
//!   scroll moves it by grid steps, alt + double-click clears it), as alt + scroll gives a whole
//!   shape one (see `timing`).

use super::Tangents;
use super::canvas_edit::EditDrag;
use crate::model::grid::Steps;
use crate::model::note_grips::{self, grips, pulled, spot};
use crate::model::render::{ShapeNote, line_of};
use crate::model::shapes::{Pt, Shape};
use crate::state::CanvasTool;
use iced::Point;

impl Tangents {
    /// The grid instrument `inst`'s shapes render on.
    fn inst_steps(&self, inst: usize) -> Steps {
        match self.studio.instruments().get(inst) {
            Some(x) => self.steps_of(self.grid_of(x.track)),
            None => self.steps(),
        }
    }

    /// The notes shape `s` (as it shows) renders, as its instrument has them.
    fn notes_of(&self, s: &Shape) -> Vec<ShapeNote> {
        grips(s, &self.inst_scale(s.inst), self.inst_steps(s.inst), self.studio.total_ticks())
    }

    /// Shape `i` as it shows and its notes, if it takes note handles (its instrument plays its
    /// shapes' notes).
    pub(super) fn note_grips_of(&self, i: usize) -> Option<(Shape, Vec<ShapeNote>)> {
        let s = self.canvas.shapes.get(i).filter(|s| note_grips::takes(s))?;
        let track = self.studio.instruments().get(s.inst).map(|x| x.track)?;
        if super::pattern::follows_shapes(&self.projects.meta.tracks, track) {
            return None;
        }
        let shown = self.shown_shape(i)?;
        let notes = self.notes_of(&shown);
        Some((shown, notes))
    }

    /// The highlighted curve's note handles (canvas space), while they show: the select tool,
    /// one shape selected (none of its points subselected), ctrl not held.
    pub(super) fn shown_note_grips(&self, ctrl: bool) -> Option<Vec<Pt>> {
        if ctrl || self.view.canvas_tool != CanvasTool::Select {
            return None;
        }
        let [i] = self.view.shape_sel.as_slice() else { return None };
        if self.points().iter().any(|p| p.0 == *i) {
            return None;
        }
        let (s, notes) = self.note_grips_of(*i)?;
        Some(notes.iter().map(|n| spot(&s, n)).collect())
    }

    /// The note handle under `at` (ctrl not held): its shape and its note's reading time.
    pub(super) fn note_grip_under(&self, at: Point, ctrl: bool) -> Option<(usize, f64)> {
        let pts = self.shown_note_grips(ctrl)?;
        let k = crate::model::canvas::note_under(self.canvas_view(), &pts, (at.x, at.y))?;
        let i = *self.view.shape_sel.first()?;
        let (_, notes) = self.note_grips_of(i)?;
        notes.get(k).map(|n| (i, n.from))
    }

    /// Where the drag of note handle `index` has its note (on `d.orig`, the shape as it shows):
    /// pitch lines and grid steps moved, and the pitch it sounds.
    pub(super) fn note_target(&self, d: &EditDrag, index: usize, at: Point) -> Option<(i64, i64, u8)> {
        let (_, s) = d.orig.first()?;
        let notes = self.notes_of(s);
        let g = notes.get(index)?;
        let v = self.canvas_view();
        let (a, b) = (v.to_pt(d.from.x, d.from.y), v.to_pt(at.x, at.y));
        let line = line_of(spot(s, g).d + b.d - a.d);
        let step = self.inst_steps(s.inst).beats();
        let moves = if step > 0.0 { ((b.t - a.t) / step).round() as i64 } else { 0 };
        let pitch = self.inst_scale(s.inst).pitch(line)?;
        Some((line - g.line, moves, pitch))
    }

    /// One step of a note handle's drag: the curve pulled so its note lands under the pointer
    /// (`alone`: only this note moves).
    pub(super) fn note_dragged(&self, d: &EditDrag, index: usize, at: Point, alone: bool) -> Vec<(usize, Shape)> {
        let Some((i, s)) = d.orig.first() else { return Vec::new() };
        let Some((lines, moves, _)) = self.note_target(d, index, at) else { return d.orig.clone() };
        let notes = self.notes_of(s);
        vec![(*i, pulled(s, &notes, index, lines, moves, alone, self.inst_steps(s.inst).beats()))]
    }

    /// The note a drag holds sounds when it lands somewhere new.
    pub(super) fn hear_note(&mut self, inst: usize, pitch: u8) {
        if let Some(x) = self.studio.instruments().get(inst) {
            let ch = self.studio.audition_channel(x.track);
            self.audition.play(ch, pitch, crate::studio::VELOCITY, super::audition::LENGTH);
        }
    }

    /// A double-click on curve `i` at screen point `p`, between two of its note handles: a note
    /// begins there (see `note_grips::insert_time`). False: nowhere to begin one.
    pub(super) fn insert_note(&mut self, i: usize, p: (f32, f32)) -> bool {
        let v = self.canvas_view();
        let Some((shown, notes)) = self.note_grips_of(i) else { return false };
        let Some(on) = crate::model::shapes::nearest(&shown, p, move |q| v.to_screen(q)) else { return false };
        let Some(t) = shown.point_at(on.seg, on.u).map(|q| q.t) else { return false };
        let Some(at) = note_grips::insert_time(&notes, t, self.inst_steps(shown.inst).beats()) else { return false };
        let mut all = self.canvas.shapes.clone();
        all[i] = crate::model::shape_xf::back(&note_grips::with_note_start(&shown, at), &all[i], self.per_semitone());
        self.view.anchor_sel = None;
        self.edit_shapes("add-note", all);
        true
    }

    /// Curve `i`'s note read at `t` (as it shows): its own manual offset (ms), if any.
    pub(super) fn curve_note_nudge(&self, i: usize, t: f64) -> Option<f32> {
        self.shown_shape(i).and_then(|s| note_grips::nudge_at(&s, t))
    }

    /// The shapes with curve `i`'s note read at `t` given offset `ms` (none: the shape's).
    pub(super) fn with_curve_note_nudge(&self, all: &[Shape], i: usize, t: f64, ms: Option<f32>) -> Option<Shape> {
        let shown = self.shown_shape(i)?;
        Some(crate::model::shape_xf::back(&note_grips::with_nudge(&shown, t, ms), all.get(i)?, self.per_semitone()))
    }

    /// Alt + shift + scroll over a note handle: its note moved `notches` grid steps (the curve
    /// pulled along); where it is read now.
    pub(super) fn move_curve_note(&mut self, i: usize, t: f64, notches: i64) -> f64 {
        let Some((shown, notes)) = self.note_grips_of(i) else { return t };
        let Some(k) = notes.iter().position(|n| (n.from - t).abs() < 1e-6) else { return t };
        let step = self.inst_steps(shown.inst).beats();
        let moved = pulled(&shown, &notes, k, 0, notches, false, step);
        let mut all = self.canvas.shapes.clone();
        all[i] = crate::model::shape_xf::back(&moved, &all[i], self.per_semitone());
        self.edit_shapes("move-note", all);
        let now = self.notes_of(&moved);
        now.iter().map(|n| n.from).min_by(|a, b| (a - (t + notches as f64 * step)).abs().total_cmp(&(b - (t + notches as f64 * step)).abs())).unwrap_or(t)
    }
}

#[cfg(test)]
mod tests;
