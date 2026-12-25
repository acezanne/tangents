//! The knife (`k`) on the canvas.
//!
//! **A stroke.** A press and a drag draw a thin dashed line from where the knife was put down
//! to the pointer. Let go, every shape the line crossed loses, at each crossing, the stretch
//! between the two landmarks either side of it (see `model::knife`), and what is left either
//! side stays as shapes of their own, with their notes and their notes' marks. The landmarks
//! are the shapes' **note handles** (`model::note_grips`), which show on every shape that can
//! be cut while the knife is the tool (as marks only: the knife does not drag them): a crossing
//! takes out one note, from where it begins to where the next one does. With **ctrl** held
//! (when the knife is let go) the landmarks are the finer **curve points** (the anchors),
//! which then show instead: a crossing takes out one segment between two of them. A shape
//! whose notes are not its own path's (a wave, a distorted shape, a modulation curve, one a
//! physics ball or a code pattern plays) has no note handles: it shows its curve points and is
//! cut at them either way. Steps are cut like any shape (a level's handle to the next one's);
//! what is left of them stays as drawn, no longer "steps" to be turned back into the curve
//! they were. A shape that goes round the arrangement's end is crossed where it shows (at the
//! end and at the start); its pieces go round only where they still cross the end. A block
//! chord is not cut.
//!
//! **A click** (no drag) cuts the shape under it in two there and takes nothing away, as the
//! knife always did; with snap on the cut lands on the grid line nearest in time.
//!
//! Each cut gesture is one undo step. Locked and hidden instruments' shapes are not cut. On a
//! drum grid a click halves a hit (it stays, half as long, and a second one follows half its
//! length later, down to a 64th); in a piano roll lane it halves a note at its middle.

use super::Tangents;
use crate::model::cut;
use crate::model::knife;
use crate::model::note_grips;
use crate::model::notes::{DRAG_THRESHOLD, NoteKey};
use crate::model::shapes::{self, Pt, Shape};
use crate::state::{CanvasTool, Editor};
use iced::Point;
use soundcraft_engine::model::TrackId;
use std::time::Instant;

/// The shortest half a hit or a note is cut into: a 64th note.
pub(super) const SHORTEST: i64 = soundcraft_time::TICKS_PER_QUARTER / 16;

/// `n` cut in two at its middle (none when the halves would be shorter than [`SHORTEST`]).
pub(super) fn halves(n: NoteKey) -> Option<(NoteKey, NoteKey)> {
    let half = n.length / 2;
    (half >= SHORTEST).then(|| (NoteKey { length: half, ..n }, NoteKey { start: n.start + half, length: n.length - half, ..n }))
}

impl Tangents {
    /// Whether the knife is the tool (on the canvas, so also over the drums and lanes).
    pub(super) fn knife_on(&self) -> bool {
        self.view.editor == Editor::Canvas && self.view.canvas_tool == CanvasTool::Knife
    }

    /// The knife let go: a click at `from` (it barely moved) or a stroke from `from` to `to`
    /// (`fine`: ctrl held, the curve points are the landmarks). See the module notes.
    pub(super) fn knife_cut(&mut self, from: Point, to: Point, fine: bool) {
        let all = if from.distance(to) < DRAG_THRESHOLD { self.knife_click(from) } else { self.knife_stroke(from, to, fine) };
        let Some(all) = all else { return };
        self.view.shape_sel.clear();
        self.view.point_sel.clear();
        self.view.anchor_sel = None;
        self.edit_shapes("cut", all);
    }

    /// The shapes after a click of the knife at `at`: the topmost shape under it cut in two
    /// there. None: nothing under it to cut.
    fn knife_click(&self, at: Point) -> Option<Vec<Shape>> {
        let v = self.canvas_view();
        let screen = move |q: Pt| v.to_screen(q);
        let n = self.canvas.shapes.len();
        // Cut where they show (see `model::shape_xf`); the pieces carried back.
        let shown = self.shown_shapes().into_owned();
        let tol = crate::model::canvas::HIT_TOL;
        let i = (0..n).rev().filter(|i| self.cuttable(*i)).find(|i| shapes::hits(&shown[*i], (at.x, at.y), tol, screen))?;
        let o = shapes::nearest(&shown[i], (at.x, at.y), screen)?;
        let pieces = cut::cut(&shown[i], &[self.snapped_cut(&shown[i], (o.seg, o.u), at)]);
        if pieces.len() < 2 {
            return None;
        }
        let k = self.per_semitone();
        let mut all = self.canvas.shapes.clone();
        let s = all[i].clone();
        all.splice(i..=i, pieces.iter().map(|p| crate::model::shape_xf::back(p, &s, k)));
        Some(all)
    }

    /// The shapes after a stroke of the knife from `from` to `to`: every shape it crosses
    /// without the stretches crossed (see the module notes). None: it crossed nothing.
    fn knife_stroke(&self, from: Point, to: Point, fine: bool) -> Option<Vec<Shape>> {
        let v = self.canvas_view();
        let shown = self.shown_shapes().into_owned();
        let k = self.per_semitone();
        let len = self.studio.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        // A shape that goes round shows again an arrangement earlier: crossed there too.
        let echo = (len * f64::from(v.vp.px_per_beat)) as f32;
        let mut all: Vec<Shape> = Vec::with_capacity(self.canvas.shapes.len() + 2);
        let mut changed = false;
        for (i, (s, sh)) in self.canvas.shapes.iter().zip(&shown).enumerate() {
            let mut at = Vec::new();
            if self.cuttable(i) {
                at = cut::crossings(sh, (from.x, from.y), (to.x, to.y), move |q: Pt| v.to_screen(q));
                if sh.wrap && echo > 0.0 {
                    at.extend(cut::crossings(sh, (from.x + echo, from.y), (to.x + echo, to.y), move |q: Pt| v.to_screen(q)));
                }
            }
            let marks = if at.is_empty() { Vec::new() } else { self.knife_marks_of(i, sh, fine) };
            let gone: Vec<(f64, f64)> = at.iter().filter_map(|c| knife::stretch(&marks, c.0 as f64 + c.1)).collect();
            match knife::without(sh, &gone) {
                Some(pieces) => {
                    changed = true;
                    all.extend(pieces.iter().map(|p| {
                        // What is left of steps stays as drawn (see the module notes).
                        let p = Shape { stairs: None, ..crate::model::shape_xf::back(p, s, k) };
                        match p.bounds() {
                            Some((t0, t1, ..)) if s.wrap => crate::model::wrap::round(&Shape { wrap: false, ..p }, (t0, t1), len),
                            _ => p,
                        }
                    }));
                }
                None => all.push(s.clone()),
            }
        }
        changed.then_some(all)
    }

    /// Shape `i`'s landmarks for the knife (global places on `shown`, the shape as it shows):
    /// its note handles, or (`fine`, or a shape without note handles) its curve points.
    fn knife_marks_of(&self, i: usize, shown: &Shape, fine: bool) -> Vec<knife::Mark> {
        let n = if shown.is_made() { shown.plain().anchors.len() } else { shown.anchors.len() };
        match self.note_grips_of(i).filter(|_| !fine) {
            Some((s, notes)) => {
                let starts: Vec<knife::Mark> = notes.iter().filter_map(|x| knife::place_at(&s, note_grips::spot(&s, x))).map(|g| (knife::lead_in(&s, g), g)).collect();
                knife::note_marks(&starts, n)
            }
            None => knife::point_marks(n),
        }
    }

    /// The knife's landmarks as the canvas shows them (none: the knife is not the tool): the
    /// note handles' places of every shape that can be cut and has them, and the shapes that
    /// are cut at their curve points whatever ctrl says (they have no note handles).
    pub(super) fn knife_view(&self) -> Option<crate::ui::canvas::KnifeMarks> {
        if !self.knife_on() {
            return None;
        }
        use std::hash::{Hash as _, Hasher as _};
        let key = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            crate::ui::canvas::hash_shapes(&self.canvas.shapes, &mut h);
            (self.studio.total_ticks(), self.head_ticks() * i64::from(!self.shown_auto().is_empty()), self.inst_flags(), self.curve_flags(), self.group_view_flags()).hash(&mut h);
            for s in &self.canvas.shapes {
                (s.id, s.wrap, s.is_made(), s.mod_curve, s.block.is_some(), s.tangents.len(), &s.group).hash(&mut h);
                format!("{:?}", self.xf_now(s)).hash(&mut h);
            }
            for (i, x) in self.studio.instruments().iter().enumerate() {
                (self.inst_scale(i), self.inst_steps(i).beats().to_bits(), super::pattern::follows_shapes(&self.projects.meta.tracks, x.track)).hash(&mut h);
            }
            h.finish()
        };
        if let Some((k, marks)) = &*self.canvas.knife_marks.borrow()
            && *k == key
        {
            return Some(marks.clone());
        }
        let mut marks = crate::ui::canvas::KnifeMarks::default();
        for i in (0..self.canvas.shapes.len()).filter(|i| self.cuttable(*i)) {
            marks.shapes.push(i);
            match self.note_grips_of(i) {
                Some((s, notes)) => marks.notes.extend(notes.iter().map(|n| note_grips::handle(&s, n).at)),
                None => marks.points.push(i),
            }
        }
        *self.canvas.knife_marks.borrow_mut() = Some((key, marks.clone()));
        Some(marks)
    }

    /// Whether shape `i` may be cut (its layer neither locked nor hidden; not a block chord).
    fn cuttable(&self, i: usize) -> bool {
        // A block chord is not cut (it is a box of notes; stretch it instead).
        self.canvas.shapes.get(i).is_some_and(|s| self.shape_editable(s) && s.block.is_none())
    }

    /// The cut `c` (segment, parameter) of `s`, near the screen point `near`: with snap on, where
    /// the path crosses the grid line nearest in time (the crossing nearest `near`; as it is
    /// when the path does not reach that line).
    fn snapped_cut(&self, s: &Shape, c: (usize, f64), near: Point) -> (usize, f64) {
        if !self.view.snap {
            return c;
        }
        let Some(p) = cut::point_on(s, c) else { return c };
        let step = self.steps().beats();
        if step <= 0.0 {
            return c;
        }
        let v = self.canvas_view();
        let x = v.x_of((p.t / step).round() * step);
        let screen = move |q: Pt| v.to_screen(q);
        let on_line = cut::crossings(s, (x, -1.0e6), (x, 1.0e6), screen);
        on_line
            .into_iter()
            .min_by(|a, b| {
                let d = |c: &(usize, f64)| cut::point_on(s, *c).map_or(f32::MAX, |q| v.to_screen(q).1 - near.y).abs();
                d(a).total_cmp(&d(b))
            })
            .unwrap_or(c)
    }

    /// The knife on drum track `t`'s grid at tick `tick` on `row`: the hit there halved (one
    /// undo step). True: a hit was there (cut, or as short as it goes).
    pub(super) fn knife_hit(&mut self, t: TrackId, row: usize, tick: f64) -> bool {
        let hits = self.studio.drum_hits_full(t);
        let found = hits.iter().filter(|h| h.0 == row && (h.1 as f64) <= tick && tick < (h.1 + h.2.max(1)) as f64).max_by_key(|h| h.1).copied();
        let Some((row, start, length, velocity, var)) = found else { return false };
        let Some((a, b)) = halves(NoteKey { pitch: 0, start, length }) else {
            self.status = Some(("as short as the knife cuts".into(), Instant::now()));
            return true;
        };
        let r = self.studio.action("halve", |s, k| {
            s.delete_drum_hits(k, t, &[(row, start)])?;
            s.add_drum_hits(k, t, &[(row, a.start, a.length, velocity, var), (row, b.start, b.length, velocity, var)])
        });
        self.report(r);
        true
    }

    /// The knife on note `n` of the edited piano roll: halved at its middle, same pitch and
    /// velocity (one undo step).
    pub(super) fn knife_note(&mut self, n: NoteKey) {
        let Some((a, b)) = halves(n) else {
            self.status = Some(("as short as the knife cuts".into(), Instant::now()));
            return;
        };
        let clip = self.studio.synth_clip;
        let velocity = self.studio.hand_notes_of(clip).into_iter().find(|(k, _)| *k == n).map_or(crate::studio::VELOCITY, |(_, v)| v);
        let r = self.studio.action("halve", |s, k| {
            // (The halves first: they take after the note, see `add_notes_with`.)
            s.add_notes_with(k, &[(a, velocity), (b, velocity)])?;
            s.delete_notes(k, &[n])
        });
        self.report(r);
        self.view.selection.clear();
    }
}

#[cfg(test)]
mod tests;
