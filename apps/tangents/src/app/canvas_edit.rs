//! Editing shapes with the select tool, like vector graphics.
//!
//! - **Selecting:** click a shape to select it (shift-click adds or removes it), drag on empty
//!   canvas for a marquee (shift adds to the selection), cmd a selects every shape, escape drops
//!   the selected anchor, then the selection.
//! - **Moving:** drag a selected shape to move the whole selection; arrows move it by a scale
//!   degree (shift: an octave) or a grid step (shift: a beat); cmd d duplicates it a bar later
//!   (a grid step when a bar does not fit); delete removes it.
//! - **Anchors and handles** (one shape selected): its anchors show; click one to select it and
//!   show its handles. Drag an anchor to move it (snapped with snap on), drag a handle to bend
//!   the curve; the opposite handle turns with it (smooth) unless alt is held (a corner).
//!   Double-click a path to add an anchor there (the curve does not change), double-click an
//!   anchor to switch it between smooth and corner, delete removes the selected anchor (a shape
//!   left with one anchor goes), arrows move it.
//! - **The box** around the selection: corners scale, edges stretch time or pitch, the knob
//!   above (or below, near the top) rotates; shift keeps proportions (or turns in 15° steps), alt works about the centre,
//!   cmd on an edge skews. Cmd on a corner distorts (one shape): that corner of its envelope
//!   moves alone; cmd alt tapers: the other corner on its side mirrors it about the side's
//!   middle (a fading sine: cmd alt drag the top right corner down); shift keeps the move to
//!   one axis; time never folds back (see `model::envelope`). Mirror in time or in pitch with the rail's buttons, shift h, shift v.
//!   The geometry is in `model::transform`; rotate and skew happen on the screen, so they look
//!   like the drag (see there).
//!
//! Every drag is one undo step (one engine gesture under one canvas mark, see `app::canvas`), and
//! the notes re-render as it goes; a click that does not move changes nothing.

use super::Tangents;
use super::canvas::CanvasDrag;
use super::keys::Nudge;
use crate::model::canvas::{CanvasView, Pick, pick, pick_notes};
use crate::model::notes::DRAG_THRESHOLD;
use crate::model::shapes::{self, Pt, Shape, Side};
use crate::model::transform::{self, BoxHandle, Mods, Rect};
use crate::state::Axis;
use iced::Point;
use soundcraft_time::TICKS_PER_QUARTER;

/// Shape `s` with the corner of its envelope at box corner `(x, y)` (-1 left / top, 1 right /
/// bottom on the screen; `to_pt` takes the screen to the shape's space) moved by the drag from `from` to `at`: alone (cmd), or with the other
/// corner on its side mirrored (cmd alt: a taper); shift keeps the move to its larger axis.
/// Held where time would fold back (see `model::envelope`).
pub(super) fn distort(to_pt: impl Fn(f32, f32) -> Pt, s: &Shape, (x, y): (i8, i8), from: Point, at: Point, mods: Mods) -> Shape {
    use crate::model::envelope::{Distort, clamped};
    let Some(e) = s.envelope() else { return s.clone() };
    let corner = match (x > 0, y > 0) {
        (false, true) => 0,
        (true, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    };
    let (mut dx, mut dy) = (at.x - from.x, at.y - from.y);
    if mods.shift {
        if dx.abs() >= dy.abs() {
            dy = 0.0;
        } else {
            dx = 0.0;
        }
    }
    let (a, b) = (to_pt(from.x, from.y), to_pt(from.x + dx, from.y + dy));
    let how = if mods.alt { Distort::Taper } else { Distort::Free };
    let q = clamped(&e.quad, e.src[1] - e.src[0], corner, b.sub(a), how);
    s.distorted(q).unwrap_or_else(|| s.clone())
}

/// A drag that edits shapes: what it holds, the shapes as they were when it began, and, once
/// the pointer has really moved, the engine gesture and canvas mark it commits under.
#[derive(Clone, Debug)]
pub struct EditDrag {
    pub what: Grip,
    pub orig: Vec<(usize, Shape)>,
    pub from: Point,
    pub name: &'static str,
    pub gesture: Option<(String, u64)>,
    /// A note handle's drag: where its note was last heard (lines, steps, pitch).
    pub heard: Option<(i64, i64, u8)>,
}

/// What an edit drag holds.
#[derive(Clone, Copy, Debug)]
pub enum Grip {
    /// The selection, by shape `grab` (whose first anchor snaps to a line).
    Move {
        grab: usize,
    },
    Anchor {
        anchor: usize,
    },
    /// The point subselection, by one of its points (shape, anchor; see `points`).
    Points {
        grab: (usize, usize),
    },
    Handle {
        anchor: usize,
        side: Side,
    },
    Box {
        handle: BoxHandle,
        rect: Rect,
    },
    /// A note handle of a highlighted shape: the shape, and its note's place among its notes
    /// (see `note_handles`); and the grip at the end of its length line.
    Note {
        shape: usize,
        index: usize,
    },
    NoteEnd {
        shape: usize,
        index: usize,
    },
    /// A note handle's slide handle on `side` (see `slides`).
    Slide {
        shape: usize,
        index: usize,
        side: crate::model::note_grips::slide::SlideSide,
    },
}

impl Tangents {
    /// A press with the select tool.
    pub(super) fn select_press(&mut self, at: Point, mods: Mods, double: bool) {
        let v = self.canvas_view();
        let p = (at.x, at.y);
        let sel = self.view.shape_sel.clone();
        // The open physics tangent's anchors and handles first (see `bend`).
        if self.bend_press(at, double) {
            return;
        }
        // A highlighted curve's note handles instead of its anchors, but with ctrl.
        let notes = self.shown_note_grips(mods.ctrl);
        // A subselected point: the whole subselection moves with it (not under note handles:
        // the points are not drawn then).
        if !double && notes.is_none() && let Some(grab) = self.point_under(at) {
            let mut idx: Vec<usize> = self.points().iter().map(|p| p.0).collect();
            idx.sort_unstable();
            idx.dedup();
            self.begin_edit(Grip::Points { grab }, &idx, at, "move-points");
            return;
        }
        let usable = self.editable_mask();
        // Picked as they show (their offsets and scales applied, see `model::shape_xf`).
        let shown = self.shown_shapes().into_owned();
        let picked = pick_notes(v, &shown, &sel, self.view.anchor_sel, p, |s| usable(s), notes.as_deref());
        // A block chord's inner note (the selection's handles first): its voice (see
        // `block_voices`). Not inside a group being edited from outside it.
        if !picked.is_grip()
            && let Some((i, k)) = self.voice_under(at)
            && (self.view.group_iso.is_empty() || self.canvas.shapes[i].group.starts_with(&self.view.group_iso))
        {
            self.voice_press(i, k, at, double);
            return;
        }
        match picked {
            // A double-click on a ring: its note removed (its first click began a drag that
            // changed nothing; see `note_handles`).
            Pick::Note(_) if double => {
                if let Some(Grip::Note { shape, index }) = self.note_grip_of(picked, mods.ctrl) {
                    self.remove_note(shape, index);
                }
            }
            Pick::Note(_) | Pick::NoteEnd(_) | Pick::Slide(..) => {
                if let Some(g) = self.note_grip_of(picked, mods.ctrl) {
                    self.note_press(g, at);
                }
            }
            Pick::Handle(anchor, side) => {
                let shape = sel[0];
                self.begin_edit(Grip::Handle { anchor, side }, &[shape], at, "bend");
            }
            Pick::Freq(i) | Pick::Width(i) => {
                let Some(orig) = self.canvas.shapes.get(i).cloned().map(Box::new) else { return };
                let width = matches!(pick(v, &shown, &sel, self.view.anchor_sel, p), Pick::Width(_));
                self.canvas.drag = Some(CanvasDrag::WaveGrip { i, width, orig, from: at, at, gesture: None });
            }
            Pick::Anchor(anchor) if double => self.toggle_anchor(sel[0], anchor),
            Pick::Anchor(anchor) => {
                self.view.point_sel.clear();
                self.view.anchor_sel = Some(anchor);
                let shape = sel[0];
                self.begin_edit(Grip::Anchor { anchor }, &[shape], at, "move-anchor");
            }
            Pick::Box(handle) => {
                let Some(rect) = v.sel_rect(&shown, &sel) else { return };
                self.begin_edit(Grip::Box { handle, rect }, &sel, at, "transform");
            }
            // Groups (see `groups`): a double-click enters one, cmd-click picks a member alone,
            // a click outside the group being edited leaves it.
            Pick::Shape(i) if !self.view.group_iso.is_empty() && !self.canvas.shapes[i].group.starts_with(&self.view.group_iso) => {
                self.view.group_iso.clear();
                self.select_press(at, mods, false);
            }
            Pick::Shape(i) if double && crate::model::group::unit(&self.canvas.shapes[i], &self.view.group_iso).is_some_and(|u| !u.is_empty()) => {
                self.enter_group(i);
            }
            Pick::Shape(i) if double && notes.is_some() && sel.contains(&i) && self.insert_note(i, p) => {}
            Pick::Shape(i) if double => self.insert_anchor(i, p),
            Pick::Shape(i) if mods.cmd => {
                self.view.shape_sel = vec![i];
                self.view.point_sel.clear();
                self.view.anchor_sel = None;
                self.follow_shapes(&[i]);
                self.begin_edit(Grip::Move { grab: i }, &[i], at, "move-shape");
            }
            Pick::Shape(i) if mods.shift => {
                let unit = self.with_groups(&[i]);
                if sel.contains(&i) {
                    self.view.shape_sel.retain(|k| !unit.contains(k));
                } else {
                    self.view.shape_sel.extend(unit);
                    self.view.shape_sel.sort_unstable();
                    self.view.shape_sel.dedup();
                    self.follow_shapes(&[i]);
                }
                self.view.anchor_sel = None;
            }
            Pick::Shape(i) => {
                if !sel.contains(&i) {
                    self.view.shape_sel = self.with_groups(&[i]);
                    self.view.point_sel.clear();
                }
                // The shape clicked last decides the active instrument.
                self.follow_shapes(&[i]);
                self.view.anchor_sel = None;
                let all = self.view.shape_sel.clone();
                self.begin_edit(Grip::Move { grab: i }, &all, at, "move-shape");
            }
            Pick::Empty | Pick::Voice(..) | Pick::Bend(..) => {
                self.view.group_iso.clear();
                self.begin_marquee(at, mods.shift);
            }
        }
    }

    /// A marquee from `at` (shift: adding to the shapes and points selected).
    pub(super) fn begin_marquee(&mut self, at: Point, shift: bool) {
        let base = if shift { self.view.shape_sel.clone() } else { Vec::new() };
        self.view.point_base = if shift { self.points() } else { Vec::new() };
        self.view.point_sel = self.view.point_base.clone();
        if !shift {
            self.view.shape_sel.clear();
        }
        self.view.anchor_sel = None;
        self.canvas.drag = Some(CanvasDrag::Marquee { from: at, to: at, base });
    }

    /// A press on a note handle (its ring or its end grip): the drag that moves its note or
    /// sets its length.
    pub(super) fn note_press(&mut self, g: Grip, at: Point) {
        let (shape, name) = match g {
            Grip::Note { shape, .. } => (shape, "move-note"),
            Grip::NoteEnd { shape, .. } => (shape, "note-length"),
            Grip::Slide { shape, .. } => (shape, "slide"),
            _ => return,
        };
        // Its anchors are made anew: the anchor and point picks go.
        self.view.anchor_sel = None;
        self.view.point_sel.clear();
        self.begin_edit(g, &[shape], at, name);
    }

    fn begin_edit(&mut self, what: Grip, indices: &[usize], from: Point, name: &'static str) {
        let orig = indices.iter().filter_map(|i| self.canvas.shapes.get(*i).map(|s| (*i, s.clone()))).collect();
        self.canvas.drag = Some(CanvasDrag::Edit(EditDrag { what, orig, from, name, gesture: None, heard: None }));
    }

    /// One step of an edit drag: the shapes as the pointer has them now, rendered.
    pub(super) fn edit_drag(&mut self, mut d: EditDrag, at: Point, mods: Mods) -> EditDrag {
        if d.gesture.is_none() {
            if d.from.distance(at) < DRAG_THRESHOLD {
                return d;
            }
            d.gesture = Some((self.studio.gesture(d.name), self.new_mark()));
        }
        let Some((key, mark)) = d.gesture.clone() else { return d };
        let v = self.canvas_view();
        // The edit is made on the shapes as they show and carried back onto their drawing (see
        // `model::shape_xf`): the pointer tracks.
        let k = self.per_semitone();
        let base = std::mem::take(&mut d.orig);
        d.orig = base.iter().map(|(i, s)| (*i, crate::model::shape_xf::applied(s, k).into_owned())).collect();
        let (changed, heard) = match d.what {
            // (Shift: its accidental, the curve as it was; see `accidentals`.)
            Grip::Note { index, .. } if mods.shift => (self.accidental_dragged(&d, index, at), self.accidental_heard(&d, index, at)),
            Grip::Note { index, .. } => (self.edit_changed(&d, v, at, mods), self.note_target(&d, index, at)),
            Grip::NoteEnd { index, .. } => self.note_end_dragged(&d, index, at, mods),
            Grip::Slide { index, side, .. } => (self.slide_dragged(&d, index, side, at, mods), None),
            _ => (self.edit_changed(&d, v, at, mods), None),
        };
        d.orig = base;
        let changed = self.backed(&d.orig, changed);
        let before: Vec<Option<i64>> = changed.iter().map(|(i, _)| self.first_line(*i)).collect();
        if self.replace(&key, mark, &changed) {
            // A note sounds when a shape's first note changes line.
            let moved = changed.iter().zip(before).find(|((i, _), b)| self.first_line(*i) != *b).map(|((_, s), _)| s.clone());
            if let Some(s) = moved {
                self.audition_shape(&s);
            }
        }
        // A note handle's note sounds where it lands anew.
        if let Some((_, _, pitch)) = heard
            && heard != d.heard
        {
            // (A length's drag begins silent: it sounds once the length changes.)
            if d.heard.is_some() || (matches!(d.what, Grip::Note { .. }) && heard.is_some_and(|h| (h.0, h.1) != (0, 0))) {
                let inst = d.orig.first().map_or(0, |o| o.1.inst);
                self.hear_note(inst, pitch);
            }
            d.heard = heard;
        }
        d
    }

    /// The shapes an edit drag makes of `d.orig` with the pointer at `at`.
    fn edit_changed(&self, d: &EditDrag, v: CanvasView, at: Point, mods: Mods) -> Vec<(usize, Shape)> {
        match d.what {
            Grip::Move { grab } => self.moved(d, grab, at),
            Grip::Anchor { anchor } => self.anchor_moved(d, anchor, at),
            Grip::Points { grab } => self.points_dragged(d, grab, at),
            Grip::Note { index, .. } if mods.shift => self.accidental_dragged(d, index, at),
            Grip::Note { index, .. } => self.note_dragged(d, index, at, mods.alt),
            Grip::NoteEnd { index, .. } => self.note_end_dragged(d, index, at, mods).0,
            Grip::Slide { index, side, .. } => self.slide_dragged(d, index, side, at, mods),
            Grip::Handle { anchor, side } => d.orig.iter().map(|(i, s)| (*i, bend(v, s, anchor, side, v.to_pt(at.x, at.y), mods.alt))).collect(),
            Grip::Box { handle: BoxHandle::Scale { x, y }, .. }
                if mods.cmd && x != 0 && y != 0 && d.orig.len() == 1 && d.orig.iter().all(|(_, s)| s.block.is_none()) =>
            {
                d.orig.iter().map(|(i, s)| (*i, distort(|x, y| v.to_pt(x, y), s, (x, y), d.from, at, mods))).collect()
            }
            Grip::Box { handle, rect } => {
                let snap = |p: (f64, f64)| self.snap_screen(v, p);
                let screen =
                    transform::drag_map(handle, &rect, (f64::from(d.from.x), f64::from(d.from.y)), (f64::from(at.x), f64::from(at.y)), mods, snap);
                let m = screen.conjugate(&v.affine());
                // A block chord turned leans instead (an arpeggio; see `model::block`).
                let turn = (handle == BoxHandle::Rotate).then(|| screen.b.atan2(screen.a).to_degrees());
                let aspect = f64::from(v.row_h) / f64::from(v.vp.px_per_beat).max(1e-6);
                d.orig
                    .iter()
                    .map(|(i, s)| match (&s.block, turn) {
                        (Some(b), Some(deg)) => (*i, s.with_block(b.turned(b.angle(aspect) + deg, aspect))),
                        _ => (*i, transform::transformed(s, &m)),
                    })
                    .collect()
            }
        }
    }

    fn first_line(&self, i: usize) -> Option<i64> {
        self.canvas.shapes.get(i).and_then(|s| s.anchors.first()).map(|a| crate::model::render::line_of(a.at.d))
    }

    /// Where snapping puts a screen point (on a grid line and a pitch line), or the point.
    fn snap_screen(&self, v: CanvasView, p: (f64, f64)) -> (f64, f64) {
        if !self.view.snap {
            return p;
        }
        let q = self.snap(v.to_pt(p.0 as f32, p.1 as f32));
        let (x, y) = v.to_screen(q);
        (f64::from(x), f64::from(y))
    }

    /// The selection moved by the drag; with snap on, its start lands on the grid and the
    /// grabbed shape's first anchor on a line.
    fn moved(&self, d: &EditDrag, grab: usize, at: Point) -> Vec<(usize, Shape)> {
        let v = self.canvas_view();
        let (a, b) = (v.to_pt(d.from.x, d.from.y), v.to_pt(at.x, at.y));
        let (mut dt, mut dd) = (b.t - a.t, b.d - a.d);
        if self.view.snap {
            let step = self.steps().beats();
            if let Some((t0, ..)) = transform::bounds(d.orig.iter().map(|(_, s)| s)) {
                dt = ((t0 + dt) / step).round() * step - t0;
            }
            if let Some(first) = d.orig.iter().find(|(i, _)| *i == grab).and_then(|(_, s)| s.anchors.first()) {
                dd = (first.at.d + dd).round() - first.at.d;
            }
        }
        d.orig.iter().map(|(i, s)| (*i, s.shifted(dt, dd))).collect()
    }

    fn anchor_moved(&self, d: &EditDrag, anchor: usize, at: Point) -> Vec<(usize, Shape)> {
        let v = self.canvas_view();
        let (a, b) = (v.to_pt(d.from.x, d.from.y), v.to_pt(at.x, at.y));
        d.orig
            .iter()
            .map(|(i, s)| {
                let mut s = s.clone();
                if let Some(an) = s.anchors.get_mut(anchor) {
                    an.at = self.snap(an.at.add(b.sub(a)));
                }
                (*i, s)
            })
            .collect()
    }

    /// Within gesture `key`: shapes `changed` (by index) replace theirs. False if nothing
    /// changed.
    pub(super) fn replace(&mut self, key: &str, mark: u64, changed: &[(usize, Shape)]) -> bool {
        let mut all = self.canvas.shapes.clone();
        for (i, s) in changed {
            if let Some(t) = all.get_mut(*i) {
                *t = s.clone();
            }
        }
        if all == self.canvas.shapes {
            return false;
        }
        let r = self.commit(key, mark, all);
        self.report(r);
        true
    }

    /// The marquee's selection: the base and the shapes it touches.
    pub(super) fn marquee_to(&mut self, from: Point, to: Point, base: &[usize]) {
        let v = self.canvas_view();
        let mut sel = base.to_vec();
        if from.distance(to) >= DRAG_THRESHOLD {
            let shown = self.shown_shapes();
            for (i, s) in shown.iter().enumerate().filter(|(_, s)| self.shape_editable(s)) {
                if !sel.contains(&i) && shapes::meets_rect(s, (from.x, from.y), (to.x, to.y), move |q| v.to_screen(q)) {
                    sel.push(i);
                }
            }
        }
        // Whole groups (inside one: only its members).
        let iso = self.view.group_iso.clone();
        sel = self.with_groups(&sel);
        sel.retain(|i| self.canvas.shapes.get(*i).is_some_and(|s| s.group.starts_with(&iso)) || base.contains(i));
        sel.sort_unstable();
        // The marquee changes the active instrument only when everything in it shares one.
        if sel != self.view.shape_sel {
            self.follow_shapes(&sel);
        }
        self.view.shape_sel = sel;
        // And the points inside it, of every shape it selects.
        let mut points = self.view.point_base.clone();
        if from.distance(to) >= DRAG_THRESHOLD {
            points.extend(self.points_in(from, to).into_iter().filter(|p| !self.view.point_base.contains(p)));
        }
        self.view.point_sel = points;
    }

    /// Makes the instrument of `shapes` the active one (swatch, synth pane), when they all have
    /// the same one.
    fn follow_shapes(&mut self, shapes: &[usize]) {
        let mut insts = shapes.iter().filter_map(|i| self.canvas.shapes.get(*i)).map(|s| s.inst);
        let Some(first) = insts.next() else { return };
        if insts.all(|i| i == first) && first != self.studio.active && first < self.studio.instruments().len() {
            self.set_active(first);
        }
    }

    /// Selected shapes, in range.
    fn selected(&self) -> Vec<usize> {
        self.view.shape_sel.iter().copied().filter(|i| *i < self.canvas.shapes.len()).collect()
    }

    /// The one selected shape and its selected anchor.
    fn sel_anchor(&self) -> Option<(usize, usize)> {
        match (self.selected().as_slice(), self.view.anchor_sel) {
            ([s], Some(a)) if self.canvas.shapes[*s].anchors.len() > a => Some((*s, a)),
            _ => None,
        }
    }

    pub(super) fn select_all_shapes(&mut self) {
        self.view.shape_sel = (0..self.canvas.shapes.len()).filter(|i| self.shape_editable(&self.canvas.shapes[*i])).collect();
        self.view.anchor_sel = None;
    }

    /// Delete: the selected anchor if there is one (its shape too if one anchor would be left),
    /// else the selected shapes.
    pub(super) fn delete_selection(&mut self) {
        if self.bend_delete() {
            return;
        }
        let mut all = self.canvas.shapes.clone();
        if let Some((s, a)) = self.sel_anchor() {
            match all[s].without_anchor(a) {
                Some(t) => all[s] = t,
                None => {
                    all.remove(s);
                    self.view.shape_sel.clear();
                }
            }
            self.view.anchor_sel = None;
            self.edit_shapes("delete-anchor", all);
            return;
        }
        self.delete_shapes();
    }

    /// The selected shapes deleted, whatever of them is picked: one undo step.
    pub(super) fn delete_shapes(&mut self) {
        let mut all = self.canvas.shapes.clone();
        let sel = self.selected();
        if sel.is_empty() {
            return;
        }
        for i in sel.iter().rev() {
            all.remove(*i);
        }
        self.view.shape_sel.clear();
        self.view.anchor_sel = None;
        self.edit_shapes("delete-shape", all);
    }

    /// Arrows: a scale degree (shift: an octave) up or down, a grid step (shift: a beat) along;
    /// the selected anchor, else the selected shapes.
    pub(super) fn nudge_selection(&mut self, n: Nudge) {
        let dt = n.steps as f64 * self.steps().beats() + n.beats as f64 * self.studio.ticks_per_beat() as f64 / TICKS_PER_QUARTER as f64;
        let dd = if n.semitones.abs() == 12 { n.semitones.signum() as f64 * self.scale_map().len() as f64 } else { f64::from(n.semitones) };
        if self.nudge_points(dt, dd) {
            return;
        }
        let mut all = self.canvas.shapes.clone();
        if let Some((s, a)) = self.sel_anchor() {
            // On the shape as it shows (see `model::shape_xf`).
            let Some(mut shown) = self.shown_shape(s) else { return };
            shown.anchors[a].at = shown.anchors[a].at.add(Pt::new(dt, dd));
            all[s] = crate::model::shape_xf::back(&shown, &all[s], self.per_semitone());
            self.edit_shapes("nudge-anchor", all);
            return;
        }
        let sel = self.selected();
        if sel.is_empty() {
            return;
        }
        for i in &sel {
            all[*i] = all[*i].shifted(dt, dd);
        }
        self.edit_shapes("nudge-shape", all);
        if dd != 0.0
            && let Some(s) = sel.first().map(|i| self.canvas.shapes[*i].clone())
        {
            self.audition_shape(&s);
        }
    }

    /// Cmd d: copies of the selected shapes a bar later, or a grid step when that would run past
    /// the end; the copies become the selection.
    pub(super) fn duplicate(&mut self) {
        let sel = self.selected();
        let Some((_, t1, ..)) = transform::bounds(sel.iter().map(|i| &self.canvas.shapes[*i])) else { return };
        let q = TICKS_PER_QUARTER as f64;
        let bar = self.studio.ticks_per_bar() as f64 / q;
        let end = self.studio.total_ticks() as f64 / q;
        let dt = if t1 + bar <= end + 1e-9 { bar } else { self.steps().beats() };
        let mut all = self.canvas.shapes.clone();
        let first = all.len();
        // Copies of a group are a group of their own (see `model::group`).
        let copies: Vec<Shape> = sel.iter().map(|i| self.canvas.shapes[*i].shifted(dt, 0.0)).collect();
        let copies = crate::model::group::renumbered(copies, &all);
        all.extend(copies);
        // And linked to what they copy, but within its bar (see `model::link`).
        for (k, i) in sel.iter().enumerate() {
            if crate::model::link::same_bar(&all[*i], &all[first + k], bar) {
                all[first + k].link = 0;
            } else {
                crate::model::link::join(&mut all, *i, first + k);
            }
        }
        self.view.shape_sel = (first..all.len()).collect();
        self.view.anchor_sel = None;
        let spans = self.shape_spans(&sel);
        self.edit_shapes("duplicate", all);
        for (t, a, b) in spans {
            self.autos_carry(t, a, b, (dt * q).round() as i64);
        }
    }

    /// Mirrors the selected shapes together: in time (reversed, last note first) or in pitch
    /// (upside down), in place.
    pub(super) fn mirror(&mut self, axis: Axis) {
        let sel = self.selected();
        if sel.is_empty() {
            return;
        }
        // As they show (see `model::shape_xf`), carried back onto their drawing.
        let picked: Vec<Shape> = sel.iter().filter_map(|i| self.shown_shape(*i)).collect();
        let flipped = match axis {
            Axis::Time => transform::mirror_time(&picked),
            Axis::Pitch => transform::mirror_pitch(&picked),
        };
        let mut all = self.canvas.shapes.clone();
        let k = self.per_semitone();
        for (i, s) in sel.iter().zip(flipped) {
            all[*i] = crate::model::shape_xf::back(&s, &all[*i], k);
        }
        // A mirrored path runs the other way: its anchors are counted from the other end.
        self.view.anchor_sel = None;
        self.edit_shapes(if axis == Axis::Time { "mirror-time" } else { "mirror-pitch" }, all);
    }

    /// Double-click on an anchor: smooth ↔ corner.
    fn toggle_anchor(&mut self, shape: usize, anchor: usize) {
        let mut all = self.canvas.shapes.clone();
        all[shape] = all[shape].toggled_smooth(anchor);
        self.view.anchor_sel = Some(anchor);
        self.edit_shapes("anchor-smooth", all);
    }

    /// Double-click on a path: an anchor there, the curve unchanged; it becomes the selection.
    fn insert_anchor(&mut self, shape: usize, p: (f32, f32)) {
        let v = self.canvas_view();
        // Found on the shape as it shows: a curve's parameter is the same on its drawing.
        let Some(shown) = self.shown_shape(shape) else { return };
        let Some(on) = shapes::nearest(&shown, p, move |q| v.to_screen(q)) else { return };
        let mut all = self.canvas.shapes.clone();
        all[shape] = all[shape].split(on.seg, on.u);
        self.view.shape_sel = vec![shape];
        self.view.anchor_sel = Some(on.seg + 1);
        self.edit_shapes("add-anchor", all);
    }
}

/// Handle `side` of anchor `anchor` pulled to `to` (canvas space). The opposite handle turns to
/// stay in line (keeping its length on the screen) unless `corner`; an inner anchor without one
/// gets a mirror image.
fn bend(v: CanvasView, s: &Shape, anchor: usize, side: Side, to: Pt, corner: bool) -> Shape {
    let mut s = s.clone();
    let inner = anchor > 0 && anchor + 1 < s.anchors.len();
    let Some(a) = s.anchors.get_mut(anchor) else { return s };
    let h = to.sub(a.at);
    let (this, other) = match side {
        Side::In => (&mut a.h_in, &mut a.h_out),
        Side::Out => (&mut a.h_out, &mut a.h_in),
    };
    *this = Some(h);
    if corner {
        return s;
    }
    // Screen lengths: beats and degrees are scaled differently.
    let sx = f64::from(v.vp.px_per_beat);
    let sy = f64::from(v.row_h);
    let on_screen = |p: Pt| (p.t * sx).hypot(p.d * sy);
    let len_h = on_screen(h);
    if len_h < 1e-9 {
        return s;
    }
    match *other {
        Some(o) => *other = Some(h.scale(-on_screen(o) / len_h)),
        None if inner => *other = Some(h.neg()),
        None => {}
    }
    s
}

#[cfg(test)]
mod window_tests;

#[cfg(test)]
mod tests {
    use super::super::roll::tests_support::app;
    use crate::app::{Message, Tangents};
    use crate::model::shapes::{Anchor, Pt, Shape, smooth};
    use crate::model::transform::{BoxHandle, Mods};
    use crate::state::{Axis, CanvasTool, Editor};
    use crate::ui::canvas::CanvasInput;
    use iced::Point;

    fn canvas_app(shapes: Vec<Shape>) -> Tangents {
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        a.edit_shapes("setup", shapes);
        a.studio.reset_history();
        a
    }

    fn at(a: &Tangents, t: f64, d: f64) -> Point {
        let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
        Point::new(x, y)
    }

    fn drag(a: &mut Tangents, pts: &[Point], mods: Mods) {
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], mods, double: false }));
        for p in &pts[1..] {
            let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p, mods }));
        }
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: pts[pts.len() - 1] }));
    }

    fn click(a: &mut Tangents, p: Point, mods: Mods) {
        drag(a, &[p], mods);
    }

    fn double_with(a: &mut Tangents, p: Point, mods: Mods) {
        click(a, p, mods);
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: p, mods, double: true }));
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: p }));
    }

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
            ..Default::default()
        }
    }

    fn shift() -> Mods {
        Mods { shift: true, ..Mods::default() }
    }

    #[test]
    fn clicks_shift_clicks_marquees_and_select_all() {
        let mut a = canvas_app(vec![line((0.0, 0.0), (1.0, 0.0)), line((0.0, 4.0), (1.0, 4.0)), line((2.0, 8.0), (3.0, 8.0))]);
        let p0 = at(&a, 0.5, 0.0);
        click(&mut a, p0, Mods::default());
        assert_eq!(a.view.shape_sel, vec![0]);
        let p2 = at(&a, 2.5, 8.0);
        click(&mut a, p2, shift());
        assert_eq!(a.view.shape_sel, vec![0, 2]);
        click(&mut a, p0, shift());
        assert_eq!(a.view.shape_sel, vec![2], "shift-click takes it out again");
        // A marquee over the first two lines' left halves.
        let (m0, m1) = (at(&a, 0.3, 5.0), at(&a, 0.6, -1.0));
        drag(&mut a, &[m0, Point::new(m0.x + 10.0, m0.y + 10.0), m1], Mods::default());
        assert_eq!(a.view.shape_sel, vec![0, 1]);
        let empty = at(&a, 3.5, -3.0);
        click(&mut a, empty, Mods::default());
        assert!(a.view.shape_sel.is_empty(), "a click on nothing deselects");
        let _ = a.update(Message::SelectAll);
        assert_eq!(a.view.shape_sel, vec![0, 1, 2]);
        let _ = a.update(Message::Escape);
        assert!(a.view.shape_sel.is_empty());
        assert!(!a.studio.engine.can_undo(), "selecting is not an edit");
    }

    #[test]
    fn selecting_shapes_makes_their_instrument_the_active_one() {
        let mut a = canvas_app(vec![]);
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::AddInstrument);
        let on = |inst, a0: (f64, f64), b0: (f64, f64)| Shape { inst, ..line(a0, b0) };
        a.edit_shapes("setup", vec![on(1, (0.0, 0.0), (1.0, 0.0)), on(2, (0.0, 4.0), (1.0, 4.0)), on(2, (2.0, 8.0), (3.0, 8.0))]);
        let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
        let p0 = at(&a, 0.5, 0.0);
        click(&mut a, p0, Mods::default());
        assert_eq!(a.studio.active, 1, "a click: the shape's instrument");
        let p1 = at(&a, 0.5, 4.0);
        click(&mut a, p1, shift());
        assert_eq!((a.view.shape_sel.clone(), a.studio.active), (vec![0, 1], 2), "the shape clicked last decides");
        // A marquee over shapes of two instruments leaves the active one alone; over one, takes it.
        let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
        let (m0, m1) = (at(&a, 0.3, 5.0), at(&a, 0.6, -1.0));
        drag(&mut a, &[m0, Point::new(m0.x + 10.0, m0.y + 10.0), m1], Mods::default());
        assert_eq!((a.view.shape_sel.clone(), a.studio.active), (vec![0, 1], 0));
        let (m0, m1) = (at(&a, 0.3, 9.0), at(&a, 2.6, 3.0));
        drag(&mut a, &[m0, Point::new(m0.x + 10.0, m0.y + 10.0), m1], Mods::default());
        assert_eq!((a.view.shape_sel.clone(), a.studio.active), (vec![1, 2], 2));
    }

    #[test]
    fn the_selection_moves_nudges_duplicates_and_goes_together() {
        let mut a = canvas_app(vec![line((0.0, 0.0), (1.0, 0.0)), line((0.0, 4.0), (1.0, 4.0))]);
        let _ = a.update(Message::SelectAll);
        // Drag one: both move, two degrees up and a beat on, in one undo step.
        let grab = at(&a, 0.5, 0.0);
        let path = [grab, at(&a, 1.0, 1.0), at(&a, 1.5, 2.1)];
        drag(&mut a, &path, Mods::default());
        assert_eq!((a.canvas.shapes[0].anchors[0].at, a.canvas.shapes[1].anchors[0].at), (Pt::new(1.0, 2.0), Pt::new(1.0, 6.0)));
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes[1].anchors[0].at, Pt::new(0.0, 4.0));
        assert!(!a.studio.engine.can_undo(), "one step");
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 0, semitones: 12 }));
        assert_eq!(a.canvas.shapes[1].anchors[0].at, Pt::new(0.0, 11.0), "shift up: an octave of c minor");
        // "+" copies the last bar, its shapes with it.
        let _ = a.update(Message::Canvas(CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        assert_eq!(a.canvas.shapes.len(), 4);
        assert_eq!(a.canvas.shapes[3].anchors[0].at, Pt::new(4.0, 11.0), "the bar's copy");
        let _ = a.update(Message::Duplicate);
        assert_eq!(a.canvas.shapes.len(), 6);
        assert_eq!(a.view.shape_sel, vec![4, 5]);
        assert_eq!(a.canvas.shapes[5].anchors[0].at, Pt::new(4.0, 11.0), "a bar later");
        let _ = a.update(Message::DeleteSelection);
        assert_eq!(a.canvas.shapes.len(), 4);
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes.len(), 6);
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn anchors_move_bend_split_toggle_and_go() {
        let curve = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 0.0)]),
            ..Default::default()
        };
        let mut a = canvas_app(vec![curve.clone()]);
        // A highlighted curve shows its note handles: ctrl shows (and takes) its anchors.
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        let p = at(&a, 0.0, 0.0);
        click(&mut a, p, Mods::default());
        assert_eq!(a.view.shape_sel, vec![0], "a click on the path's end selects the shape");
        // Its middle anchor: drag it a degree up (snapped to the line).
        let mid = at(&a, 1.0, 3.0);
        let path = [mid, at(&a, 1.02, 3.6), at(&a, 1.01, 3.9)];
        drag(&mut a, &path, ctrl);
        assert_eq!(a.view.anchor_sel, Some(1));
        assert_eq!(a.canvas.shapes[0].anchors[1].at, Pt::new(1.0, 4.0));
        assert_eq!(a.canvas.shapes[0].anchors[1].h_out, curve.anchors[1].h_out, "handles move with it");
        // Bend the out handle; the in handle turns with it, unless alt.
        let anchor = a.canvas.shapes[0].anchors[1];
        let h = at(&a, anchor.at.t + anchor.h_out.unwrap().t, anchor.at.d + anchor.h_out.unwrap().d);
        let to = at(&a, 1.3, 5.0);
        drag(&mut a, &[h, to], ctrl);
        let b = a.canvas.shapes[0].anchors[1];
        let (hi, ho) = (b.h_in.unwrap(), b.h_out.unwrap());
        assert!((ho.t - 0.3).abs() < 0.02 && (ho.d - 1.0).abs() < 0.05, "{ho:?}");
        assert!((hi.t * ho.d - hi.d * ho.t).abs() < 1e-6 && hi.t < 0.0, "smooth: still in line");
        let h2 = at(&a, b.at.t + ho.t, b.at.d + ho.d);
        let to2 = at(&a, 1.5, 4.0);
        drag(&mut a, &[h2, to2], Mods { alt: true, ..ctrl });
        assert_eq!(a.canvas.shapes[0].anchors[1].h_in, Some(hi), "alt: a corner, the other handle stays");
        // Double-click the path between anchors 1 and 2: a new anchor, same curve.
        let before = a.canvas.shapes[0].clone();
        let q = before.point_at(1, 0.5).unwrap();
        let qs = at(&a, q.t, q.d);
        double_with(&mut a, qs, ctrl);
        assert_eq!(a.canvas.shapes[0].anchors.len(), 4);
        assert_eq!(a.view.anchor_sel, Some(2));
        // Double-click an anchor: corner and back; delete it.
        let c = a.canvas.shapes[0].anchors[2].at;
        let cs = at(&a, c.t, c.d);
        double_with(&mut a, cs, ctrl);
        assert!(!a.canvas.shapes[0].anchors[2].has_handles());
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 1, beats: 0, semitones: 0 }));
        assert_eq!(a.canvas.shapes[0].anchors[2].at, c.add(Pt::new(0.25, 0.0)), "arrows move the anchor");
        let _ = a.update(Message::DeleteSelection);
        assert_eq!(a.canvas.shapes[0].anchors.len(), 3);
        assert_eq!(a.canvas.shapes.len(), 1, "the shape stays");
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn the_box_scales_rotates_skews_and_mirrors_in_one_step_each() {
        let mut a = canvas_app(vec![line((0.0, 0.0), (1.0, 2.0))]);
        let _ = a.update(Message::SelectAll);
        let v = a.canvas_view();
        let r = v.sel_rect(&a.canvas.shapes, &[0]).unwrap();
        // The right edge's handle, dragged a beat right: twice as long in time (snapped).
        let e = Point::new((r.x1 + 8.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
        let w = v.vp.px_per_beat;
        drag(&mut a, &[e, Point::new(e.x + w * 0.6, e.y), Point::new(e.x + w * 1.02, e.y)], Mods::default());
        assert_eq!(a.canvas.shapes[0].anchors[1].at, Pt::new(2.0, 2.0));
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 0.0), "the left edge stays");
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes[0].anchors[1].at, Pt::new(1.0, 2.0), "one undo step");
        // Rotate by the knob, half a turn with 15° steps: the line ends swap places.
        let (cx, cy) = r.centre();
        let knob = Point::new(cx as f32, crate::model::transform::knob_y(&r, f64::from(crate::model::canvas::KNOB_TOP)) as f32);
        let below = Point::new(cx as f32, (2.0 * cy) as f32 - knob.y);
        let side = Point::new((cx + 60.0) as f32, cy as f32);
        drag(&mut a, &[knob, side, below], shift());
        let s = &a.canvas.shapes[0];
        assert!((s.anchors[0].at.t - 1.0).abs() < 1e-6 && (s.anchors[0].at.d - 2.0).abs() < 1e-6, "{s:?}");
        let _ = a.update(Message::Undo);
        // Cmd on the top edge skews: the top slides right, the bottom stays.
        let top = Point::new(cx as f32, (r.y0 - 8.0) as f32);
        drag(&mut a, &[top, Point::new(top.x + w, top.y)], Mods { cmd: true, ..Mods::default() });
        let s = &a.canvas.shapes[0];
        assert!((s.anchors[1].at.t - 2.0).abs() < 1e-4 && (s.anchors[1].at.d - 2.0).abs() < 1e-4 && s.anchors[0].at == Pt::new(0.0, 0.0), "{s:?}");
        let _ = a.update(Message::Undo);
        // Mirror in time: the line falls instead; twice: as it was.
        let _ = a.update(Message::Mirror(Axis::Time));
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 2.0));
        assert_eq!(a.studio.rendered().iter().find(|n| n.key.start == 0).map(|n| n.key.pitch), Some(51), "the top note first");
        let _ = a.update(Message::Mirror(Axis::Time));
        assert_eq!(a.canvas.shapes[0], line((0.0, 0.0), (1.0, 2.0)));
        let _ = a.update(Message::Mirror(Axis::Pitch));
        assert_eq!(a.canvas.shapes[0], line((0.0, 2.0), (1.0, 0.0)));
        assert!(a.status.is_none(), "{:?}", a.status);
        let _ = BoxHandle::Rotate;
    }

    #[test]
    fn shapes_keep_their_ids_through_edits_and_undo_and_copies_get_their_own() {
        let mut a = canvas_app(vec![line((0.0, 0.0), (1.0, 0.0)), line((0.0, 4.0), (1.0, 4.0))]);
        let ids = |a: &Tangents| a.canvas.shapes.iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(&a), vec![1, 2], "new shapes get fresh ids");
        // An edit keeps them.
        let _ = a.update(Message::SelectAll);
        let _ = a.update(Message::Nudge(crate::app::keys::Nudge { steps: 0, beats: 1, semitones: 0 }));
        assert_eq!(ids(&a), vec![1, 2]);
        // Duplicate and the bars' "+" (copies of the last bar's shapes): the copies get their own.
        let _ = a.update(Message::Duplicate);
        assert_eq!(ids(&a), vec![1, 2, 3, 4]);
        let _ = a.update(Message::Canvas(CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        let got = ids(&a);
        assert!(got.len() > 4 && got[..4] == [1, 2, 3, 4], "{got:?}");
        let mut unique = got.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), got.len(), "every id once: {got:?}");
        // Undo and redo bring the ids back as they were; a shape made again equal to one there
        // (not cloned) is that shape.
        let _ = a.update(Message::Undo);
        assert_eq!(ids(&a), vec![1, 2, 3, 4]);
        let mut remade = a.canvas.shapes.clone();
        remade[1] = line((1.0, 4.0), (2.0, 4.0));
        let mut fresh = remade.clone();
        crate::model::shapes::adopt_ids(&a.canvas.shapes, &mut fresh);
        assert_eq!(fresh.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        let _ = a.update(Message::Undo);
        assert_eq!(ids(&a), vec![1, 2]);
        let _ = a.update(Message::Redo);
        assert_eq!(ids(&a), vec![1, 2, 3, 4]);
        // Moved to another layer (a modulation curve): the same id.
        let moved: Vec<Shape> = a.canvas.shapes.iter().enumerate().map(|(i, s)| if i == 0 { s.on_layer(s.inst, true) } else { s.clone() }).collect();
        a.edit_shapes("make curve", moved);
        assert_eq!(ids(&a), vec![1, 2, 3, 4]);
        assert!(a.canvas.shapes[0].mod_curve);
    }

    #[test]
    fn old_shapes_get_ids_in_order_and_ids_follow_a_reorder() {
        // A file from before ids: none in it.
        let json = r#"[{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}}]},{"inst":1,"anchors":[{"at":{"t":1.0,"d":2.0}}]}]"#;
        let mut shapes: Vec<Shape> = serde_json::from_str(json).unwrap();
        assert!(shapes.iter().all(|s| s.id == 0));
        crate::model::shapes::assign_ids(&mut shapes);
        assert_eq!(shapes.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2]);
        // Saved with them, read back the same; a second assignment changes nothing.
        let again: Vec<Shape> = serde_json::from_str(&serde_json::to_string(&shapes).unwrap()).unwrap();
        assert_eq!(again, shapes);
        // A row on shape 2 follows it to the front when the shapes are reordered.
        let reordered = vec![shapes[1].clone(), shapes[0].clone()];
        assert_eq!(crate::model::matrix::shape_moves(&shapes, &reordered), vec![Some(1), Some(0)]);
        let mut m = crate::model::matrix::Matrix::default();
        m.rows.push(crate::model::matrix::Row::new(1, crate::model::matrix::Source::Shape { index: 1 }, Vec::new()));
        m.follow_shapes(&shapes, &reordered);
        assert_eq!(m.rows[0].source, crate::model::matrix::Source::Shape { index: 0 });
    }
}
