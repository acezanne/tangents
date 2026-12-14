//! The knife (`k`): on the canvas a click cuts the shape under it there, a stroke cuts every
//! shape it crosses wherever it crosses (see `model::cut`), each cut gesture one undo step; with
//! snap on, each cut lands on the grid line nearest in time. On a drum grid a click halves a hit
//! (it stays, half as long, and a second one follows half its length later, down to a 64th); in
//! a piano roll lane it halves a note at its middle. Locked and hidden instruments' shapes are
//! not cut.

use super::Tangents;
use crate::model::cut;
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

    /// The knife let go: a click at `from` (it barely moved) or a stroke from `from` to `to`.
    pub(super) fn knife_cut(&mut self, from: Point, to: Point) {
        let v = self.canvas_view();
        let screen = move |q: Pt| v.to_screen(q);
        let n = self.canvas.shapes.len();
        // Cut where they show (see `model::shape_xf`); the pieces carried back.
        let shown = self.shown_shapes().into_owned();
        let k = self.per_semitone();
        let mut at: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
        if from.distance(to) < DRAG_THRESHOLD {
            let tol = crate::model::canvas::HIT_TOL;
            let hit = (0..n).rev().filter(|i| self.cuttable(*i)).find(|i| shapes::hits(&shown[*i], (from.x, from.y), tol, screen));
            let Some(i) = hit else { return };
            if let Some(o) = shapes::nearest(&shown[i], (from.x, from.y), screen) {
                at[i].push(self.snapped_cut(&shown[i], (o.seg, o.u), from));
            }
        } else {
            for (i, places) in at.iter_mut().enumerate().filter(|(i, _)| self.cuttable(*i)) {
                let s = &shown[i];
                for c in cut::crossings(s, (from.x, from.y), (to.x, to.y), screen) {
                    let p = cut::point_on(s, c).map_or(from, |p| {
                        let (x, y) = screen(p);
                        Point::new(x, y)
                    });
                    places.push(self.snapped_cut(s, c, p));
                }
            }
        }
        let mut all: Vec<Shape> = Vec::with_capacity(n + 2);
        let mut cuts = 0;
        for ((s, sh), places) in self.canvas.shapes.iter().zip(&shown).zip(&at) {
            let pieces = if places.is_empty() { vec![s.clone()] } else { cut::cut(sh, places).iter().map(|p| crate::model::shape_xf::back(p, s, k)).collect() };
            cuts += pieces.len() - 1;
            all.extend(pieces);
        }
        if cuts == 0 {
            return;
        }
        self.view.shape_sel.clear();
        self.view.point_sel.clear();
        self.view.anchor_sel = None;
        self.edit_shapes("cut", all);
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
            s.delete_notes(k, &[n])?;
            s.add_notes_with(k, &[(a, velocity), (b, velocity)])
        });
        self.report(r);
        self.view.selection.clear();
    }
}

#[cfg(test)]
mod tests;
