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
//! are a group of their own; a physics tangent's copy gets its own id and rows, but on a linked copy (one tangent, see `model::physics`). They are
//! linked copies of what was copied (see `model::link`), but plain ones in the bar that is in; a shape cut and pasted has moved: it
//! keeps the linked copies it had. A shape that is already there exactly (the same instrument,
//! the same place) is not pasted again.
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
    /// The project they are from, and per shape the ids of its linked copies there (see
    /// `model::link`).
    pub project: String,
    pub mates: Vec<Vec<u64>>,
}

/// The bar line (beats) at or before the earliest of `shapes` (bars `bar` beats long).
fn first_bar(shapes: &[Shape], bar: f64) -> f64 {
    let t0 = shapes.iter().filter_map(Shape::bounds).map(|b| b.0).fold(f64::INFINITY, f64::min);
    if t0.is_finite() && bar > 0.0 { ((t0 + 1e-9) / bar).floor() * bar } else { 0.0 }
}

/// `shapes` moved by `dt` beats onto instrument `inst` (curves stay curves), in an arrangement
/// `len` beats long: those starting past its end left out, those drawn by hand that cross it
/// going round. Without ids or links: each is a new shape (and its place in `shapes`).
pub fn placed(shapes: &[Shape], dt: f64, inst: usize, len: f64) -> Vec<(usize, Shape)> {
    shapes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let mut s = s.shifted(dt, 0.0).on_layer(inst, s.mod_curve);
            (s.id, s.link) = (0, 0);
            let (t0, t1, ..) = s.bounds()?;
            if crate::model::wrap::goes_round(&s) {
                // (A shape that went round where it was copied may lie inside here, and back.)
                s.wrap = false;
                return Some((i, crate::model::wrap::round(&s, (t0, t1), len)));
            }
            (t0 < len - 1e-9).then_some((i, s))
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
        let mates = shapes.iter().map(|s| self.canvas.shapes.iter().filter(|x| s.link != 0 && x.link == s.link && x.id != s.id).map(|x| x.id).collect()).collect();
        self.shape_clip = Some(ShapeClip { bar0: first_bar(&shapes, bar), shapes, notes: notes.clone(), project: self.projects.meta.id.clone(), mates });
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
        let (of, fresh): (Vec<usize>, Vec<Shape>) = made.into_iter().filter(|(_, s)| !all.contains(s)).unzip();
        let (n, skipped) = (fresh.len(), clip.shapes.len() - fresh.len());
        if n > 0 {
            let first = all.len();
            all.extend(crate::model::group::renumbered(fresh, &self.canvas.shapes));
            self.link_pasted(&clip, &of, first, &mut all);
            self.view.shape_sel = (first..all.len()).collect();
            self.view.anchor_sel = None;
            self.edit_shapes("paste", all);
            self.clip_pasted(&of, first);
            self.autos_pasted(track, base);
        }
        let mut words = format!("pasted {n} shape{} at bar {} on {name}", if n == 1 { "" } else { "s" }, base / bar_ticks + 1);
        if skipped > 0 {
            words.push_str(&format!(" ({skipped} already there or past the end)"));
        }
        say(self, words);
        true
    }

    /// The shapes pasted (`all` from `first` on; `of`: their places in the clipboard) linked
    /// (see `model::link`): to the shape each copies while it is there, else (it was cut) to the
    /// copies it was linked to, else to those pasted beside it that it was linked to. Pasted into
    /// the bar what it copies is in, it is linked to nothing.
    fn link_pasted(&self, clip: &ShapeClip, of: &[usize], first: usize, all: &mut [Shape]) {
        let here = clip.project == self.projects.meta.id;
        let bar = self.studio.ticks_per_bar() as f64 / Q;
        for (k, &c) in of.iter().enumerate() {
            let was = &clip.shapes[c];
            let there = |id: u64| all[..first].iter().position(|s| here && s.id == id);
            if there(was.id).is_some_and(|i| crate::model::link::same_bar(&all[i], &all[first + k], bar)) {
                continue;
            }
            let beside = || of[..k].iter().position(|j| was.link != 0 && clip.shapes[*j].link == was.link).map(|j| first + j);
            let Some(to) = there(was.id).or_else(|| clip.mates[c].iter().find_map(|m| there(*m))).or_else(beside) else { continue };
            crate::model::link::join(all, to, first + k);
            // Edited since it was copied: linked copies are the same, so as it is now.
            all[first + k] = crate::model::link::refreshed(&all[to], all[first + k].clone());
        }
    }

    /// After a paste (as [`Tangents::link_pasted`]): what was cut, or is another project's, is
    /// the pasted shape from now on: pasted again, it is linked to that.
    fn clip_pasted(&mut self, of: &[usize], first: usize) {
        let project = self.projects.meta.id.clone();
        let Some(clip) = self.shape_clip.as_mut() else { return };
        if clip.project != project {
            clip.project = project;
            clip.mates.iter_mut().for_each(Vec::clear);
            clip.shapes.iter_mut().for_each(|s| s.id = 0);
        }
        for (k, &c) in of.iter().enumerate() {
            let was = clip.shapes[c].id;
            if !self.canvas.shapes.iter().any(|s| s.id == was) {
                clip.shapes[c].id = self.canvas.shapes.get(first + k).map_or(0, |s| s.id);
            }
        }
    }

    /// The highest shape id the clipboard still means in this project: no new shape gets it, or
    /// a paste would take that for what was copied.
    pub(super) fn clip_ids(&self) -> u64 {
        let Some(clip) = self.shape_clip.as_ref().filter(|c| c.project == self.projects.meta.id) else { return 0 };
        clip.shapes.iter().map(|s| s.id).chain(clip.mates.iter().flatten().copied()).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
