//! Copy, cut and paste of canvas shapes (cmd c, cmd x, cmd v) as the shapes they are.
//!
//! A copy on the canvas takes the selected shapes themselves, beside the notes they render
//! (see `note_clip`: those are what a paste into a piano roll or a drum track gets). A paste
//! back onto the canvas puts the **shapes** in, never their notes without them: on the
//! instrument the inspector shows if it is a canvas instrument (it becomes the active one),
//! else on the active one, so a shape copied on one canvas track and pasted with another one
//! picked lands on that one, as a shape, playing its notes there. Modulation curves stay
//! curves.
//!
//! Each shape keeps its place in its bar and goes to the bar the playhead is in (as notes
//! do); a shape that then starts past the arrangement's end is dropped, and one drawn by hand
//! that crosses the end goes round it (`model::wrap`). Everything a shape carries comes along:
//! its note marks, smoothing, steps, velocity, transform, its going round; copies of a group
//! are a group of their own; a physics tangent's copy gets its own id and rows. A shape that
//! is already there exactly (the same instrument, the same place) is not pasted again.
//!
//! A hidden or locked instrument takes no paste (it says so): a shape nobody sees, or one that
//! cannot be touched, is not made. The pasted shapes become the selection. One undo step.

use super::Tangents;
use super::note_clip::NoteClip;
use crate::model::mix::Channel;
use crate::model::shapes::Shape;
use crate::state::{Editor, Focus};
use std::time::Instant;

const Q: f64 = soundcraft_time::TICKS_PER_QUARTER as f64;

/// The copied shapes, as they were; the bar line (beats) before the earliest of them; and the
/// note clipboard that went with them (the shapes are pasted only while it is still the one).
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeClip {
    pub shapes: Vec<Shape>,
    pub bar0: f64,
    pub notes: NoteClip,
}

/// The bar line (beats) at or before the earliest of `shapes` (bars `bar` beats long).
fn first_bar(shapes: &[Shape], bar: f64) -> f64 {
    let t0 = shapes.iter().filter_map(Shape::bounds).map(|b| b.0).fold(f64::INFINITY, f64::min);
    if t0.is_finite() && bar > 0.0 { ((t0 + 1e-9) / bar).floor() * bar } else { 0.0 }
}

/// `shapes` moved by `dt` beats onto instrument `inst` (curves stay curves), in an arrangement
/// `len` beats long: those starting past its end left out, those drawn by hand that cross it
/// going round. Without ids: each is a new shape.
pub fn placed(shapes: &[Shape], dt: f64, inst: usize, len: f64) -> Vec<Shape> {
    shapes
        .iter()
        .filter_map(|s| {
            let mut s = s.shifted(dt, 0.0).on_layer(inst, s.mod_curve);
            s.id = 0;
            let (t0, t1, ..) = s.bounds()?;
            if crate::model::wrap::goes_round(&s) {
                // (A shape that went round where it was copied may lie inside here, and back.)
                s.wrap = false;
                return Some(crate::model::wrap::round(&s, (t0, t1), len));
            }
            (t0 < len - 1e-9).then_some(s)
        })
        .collect()
}

impl Tangents {
    /// Whether a copy or a paste is the canvas' (its shapes'): the canvas has the keyboard.
    fn on_canvas(&self) -> bool {
        self.view.editor == Editor::Canvas && self.view.focus == Focus::Notes
    }

    /// Cmd c on the canvas: the selected shapes (and the notes they render) to the clipboard.
    /// False when the canvas has no selection to copy.
    pub(super) fn copy_shapes(&mut self) -> bool {
        if !self.on_canvas() {
            return false;
        }
        let shapes: Vec<Shape> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i).cloned()).collect();
        if shapes.is_empty() {
            return false;
        }
        // (Shapes that render nothing, as curves, copy too: an empty note clipboard.)
        let notes = self.selection_clip().unwrap_or_default();
        let bar = self.studio.ticks_per_bar() as f64 / Q;
        let n = shapes.len();
        self.status = Some((format!("copied {n} shape{}", if n == 1 { "" } else { "s" }), Instant::now()));
        self.shape_clip = Some(ShapeClip { bar0: first_bar(&shapes, bar), shapes, notes: notes.clone() });
        self.note_clip = Some(notes);
        true
    }

    /// Cmd v on the canvas with shapes on the clipboard: they go in as shapes (see the module
    /// notes). False when the clipboard holds no shapes, or the canvas is not where it goes.
    pub(super) fn paste_shapes(&mut self) -> bool {
        if !self.on_canvas() {
            return false;
        }
        let Some(clip) = self.shape_clip.clone().filter(|c| self.note_clip.as_ref() == Some(&c.notes)) else { return false };
        let say = |a: &mut Self, words: String| a.status = Some((words, Instant::now()));
        // The inspected instrument, if it is a canvas instrument.
        let insts = self.studio.instruments();
        let inst = match self.view.tab {
            Channel::Inst(i) if i < insts.len() => i,
            _ => self.studio.active,
        };
        let Some(track) = insts.get(inst).map(|x| x.track) else { return true };
        let name = self.channel_name(Channel::Inst(inst));
        let notes_among = clip.shapes.iter().any(|s| !s.mod_curve);
        if notes_among && (self.projects.is_hidden(track) || self.projects.is_locked(track)) {
            let why = if self.projects.is_hidden(track) { "hidden" } else { "locked" };
            say(self, format!("can't paste: {name} is {why}"));
            return true;
        }
        if inst != self.studio.active {
            self.set_active(inst);
        }
        let bar_ticks = self.studio.ticks_per_bar().max(1);
        let at = self.studio.ticks_at(self.player.position());
        let base = super::note_clip::bar_line(at, bar_ticks);
        let len = self.studio.total_ticks() as f64 / Q;
        let made = placed(&clip.shapes, base as f64 / Q - clip.bar0, inst, len);
        let mut all = self.canvas.shapes.clone();
        let fresh: Vec<Shape> = made.into_iter().filter(|s| !all.contains(s)).collect();
        let (n, skipped) = (fresh.len(), clip.shapes.len() - fresh.len());
        if n > 0 {
            let first = all.len();
            all.extend(crate::model::group::renumbered(fresh, &self.canvas.shapes));
            self.view.shape_sel = (first..all.len()).collect();
            self.view.anchor_sel = None;
            self.edit_shapes("paste", all);
        }
        let mut words = format!("pasted {n} shape{} at bar {} on {name}", if n == 1 { "" } else { "s" }, base / bar_ticks + 1);
        if skipped > 0 {
            words.push_str(&format!(" ({skipped} already there or past the end)"));
        }
        say(self, words);
        true
    }
}

#[cfg(test)]
mod tests;
