//! Note handles on the canvas (see `model::note_grips`): the highlighted shapes (the selected
//! ones) show a ring on the path for each note they render, an inner dot in it, a thin line
//! from it to where the note ends and a small grip there, instead of a lone shape's anchors;
//! ctrl held shows the anchors again (and they are edited as ever).
//!
//! - Dragging a ring moves its note: up and down by pitch lines, along by grid steps, pulling
//!   the curve round it along (alt: only this note), one undo step, the note heard as it moves.
//! - Dragging the grip at the end of its line sets its length, on the grid (shift: off it, as
//!   shift frees the canvas' other handles): the notes after it are squeezed or pulled along,
//!   the shape's ends staying (alt: this note alone, in place). One undo step.
//! - While the arrangement plays, the dot of the note sounding grows and lights up.
//! - A double-click on the path between two rings begins a note there (see
//!   `note_grips::insert_time`), one undo step.
//! - A double-click on a ring removes its note (see `note_grips::with_removed`), one undo step:
//!   its first click acts as ever (a drag that has not moved changes nothing), the second
//!   removes. A faint hollow ring stays where it was; a double-click there brings it back, with
//!   all it had (one undo step); a single click there does nothing.
//! - Shift + scroll over a ring, or shift + a drag of it up or down, gives its note an
//!   accidental: a pitch off the scale, the curve as it was (see `accidentals`). The ring gets a
//!   second ring in colour, its dot becomes a small triangle pointing the way it was moved.
//! - A note's own timing offset shows as its dot (or triangle) off the ring's centre, early
//!   left, late right (see `ui::note_mark`).
//! - Alt + scroll over a ring gives its note a manual timing offset of its own (alt + shift +
//!   scroll moves it by grid steps, alt + double-click clears it), as alt + scroll gives a whole
//!   shape one (see `timing`).
//!
//! # A shape whose pulse is unlocked
//!
//! (See `model::pulse`; the lock is in the shape's panel.) Its notes are on no grid: a ring's
//! note goes where it is dragged, on the pitch line nearest the pointer and anywhere in time
//! between the notes either side of it. Along the path it slides, the curve as it is; off it the
//! curve is pulled along (alt: no other note's pitch changes; see `note_grips::dragged_free`).
//! Dragged up or down it keeps its time ([`HOLD`]). A double-click on a ring deletes
//! its note for good (no hollow ring; a rest where it was), one on the path begins a note right
//! there. The end grip gives the note a length of its own, off the grid.
//!
//! # Which shapes show them
//!
//! Every selected shape whose own path plays its notes and is edited by hand: curves, brush
//! strokes, lines, dots, steps. Not waves, distorted shapes and block chords (their points are
//! made: a lone one shows its own handles), modulation curves and shapes that only feed a code
//! pattern (they play no notes: a lone one shows its anchors), shapes a physics ball plays, and
//! shapes that render no note at all (off the arrangement or off the range: a lone one shows
//! its anchors). A lone shape with only some of its points picked by a marquee shows its
//! anchors (the points are what is selected). They show with every tool but the knife, so a
//! shape just drawn can be put right without leaving the drawing tool; over [`MOST`] shapes
//! selected, none (the box is for those).

use super::Tangents;
use super::canvas_edit::{EditDrag, Grip};
use crate::model::canvas::Pick;
use crate::model::grid::Steps;
use crate::model::note_grips::{self, Handle, Sizing, grips, pulled, spot};
use crate::model::render::{ShapeNote, line_of};
use crate::model::shapes::Shape;
use crate::model::transform::Mods;
use crate::state::CanvasTool;
use iced::Point;
use std::hash::{Hash, Hasher};

/// The most selected shapes that show their note handles.
pub const MOST: usize = 16;

/// An unlocked shape's note dragged up or down keeps its time while the pointer is this near
/// (points) to where it was taken, across.
const HOLD: f32 = 8.0;

/// The handles shown: each one's shape, its note's place among that shape's notes, and how it
/// shows.
pub type Shown = Vec<(usize, usize, Handle)>;

/// The notes removed by hand of the shapes showing note handles: each one's shape, the time
/// it is read at (on the shape as it shows) and where its hollow ring is.
pub type Removed = Vec<(usize, f64, crate::model::shapes::Pt)>;

impl Tangents {
    /// The grid instrument `inst`'s shapes render on.
    pub(super) fn inst_steps(&self, inst: usize) -> Steps {
        match self.studio.instruments().get(inst) {
            Some(x) => self.steps_of(self.grid_of(x.track)),
            None => self.steps(),
        }
    }

    /// The notes shape `s` (as it shows) renders, as its instrument has them.
    pub(super) fn notes_of(&self, s: &Shape) -> Vec<ShapeNote> {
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

    /// Whether shape `i` has only some of its points picked (see `points`).
    fn partly_picked(&self, i: usize) -> bool {
        let n = self.points().iter().filter(|p| p.0 == i).count();
        n > 0 && self.canvas.shapes.get(i).is_some_and(|s| n < s.anchors.len())
    }

    /// The highlighted shapes' note handles, while they show (see the module notes): none with
    /// ctrl held, the knife, a shape with only some of its points picked, or no note to show.
    pub(super) fn note_handles(&self, ctrl: bool) -> Option<Shown> {
        let sel = &self.view.shape_sel;
        if ctrl || self.view.canvas_tool == CanvasTool::Knife || sel.is_empty() || sel.len() > MOST || sel.iter().any(|i| self.partly_picked(*i)) {
            return None;
        }
        // Worked out once for the shapes as they show (the view asks at every frame).
        let key = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (sel, self.studio.total_ticks(), self.head_ticks() * i64::from(!self.shown_auto().is_empty())).hash(&mut h);
            for s in sel.iter().filter_map(|i| self.canvas.shapes.get(*i)) {
                crate::ui::canvas::hash_shapes(std::slice::from_ref(s), &mut h);
                (s.id, s.wrap, s.stairs.is_some(), s.is_made(), s.tangents.len(), self.inst_scale(s.inst), self.shape_steps(s).beats().to_bits()).hash(&mut h);
                let x = self.xf_now(s);
                format!("{x:?}").hash(&mut h);
                self.studio.instruments().get(s.inst).map(|x| super::pattern::follows_shapes(&self.projects.meta.tracks, x.track)).hash(&mut h);
            }
            h.finish()
        };
        if let Some((k, shown, _)) = &*self.canvas.grips.borrow()
            && *k == key
        {
            return shown.clone();
        }
        let (mut out, mut gone, mut free) = (Shown::new(), Removed::new(), false);
        for &i in sel {
            if let Some((s, notes)) = self.note_grips_of(i) {
                free |= s.free;
                out.extend(notes.iter().enumerate().map(|(k, n)| (i, k, note_grips::handle(&s, n))));
                let off = note_grips::removed(&s, &self.inst_scale(s.inst), self.shape_steps(&s), self.studio.total_ticks());
                gone.extend(off.iter().map(|n| (i, n.from, note_grips::handle(&s, n).at)));
            }
        }
        // (A shape whose notes are all removed still shows its hollow rings; one whose pulse is
        // unlocked takes a note begun on it though all of its notes were deleted.)
        let shown = (!out.is_empty() || !gone.is_empty() || free).then_some(out);
        *self.canvas.grips.borrow_mut() = Some((key, shown.clone(), gone));
        shown
    }

    /// The hollow rings of the notes removed by hand, while the note handles show.
    pub(super) fn removed_marks(&self, ctrl: bool) -> Removed {
        if self.note_handles(ctrl).is_none() {
            return Removed::new();
        }
        self.canvas.grips.borrow().as_ref().map(|g| g.2.clone()).unwrap_or_default()
    }

    /// The hollow ring of a removed note under `at`: its shape and the time it is read at.
    pub(super) fn removed_under(&self, at: Point, ctrl: bool) -> Option<(usize, f64)> {
        let v = self.canvas_view();
        self.removed_marks(ctrl)
            .into_iter()
            .map(|(i, t, p)| {
                let (x, y) = v.to_screen(p);
                (i, t, (x - at.x).hypot(y - at.y))
            })
            .filter(|x| x.2 <= crate::model::canvas::NOTE_TOL)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(i, t, _)| (i, t))
    }

    /// A double-click on note handle `index` of shape `i`: its note removed (one undo step).
    pub(super) fn remove_note(&mut self, i: usize, index: usize) -> bool {
        let Some((shown, notes)) = self.note_grips_of(i) else { return false };
        let Some(n) = notes.get(index) else { return false };
        if shown.free {
            let mut all = self.canvas.shapes.clone();
            all[i] = crate::model::shape_xf::back(&note_grips::deleted_free(&shown, &notes, index), &all[i], self.per_semitone());
            self.canvas.drag = None;
            self.view.anchor_sel = None;
            self.view.point_sel.clear();
            self.edit_shapes("delete-note", all);
            return true;
        }
        self.set_removed(i, &shown, n.from, true, "remove-note")
    }

    /// A double-click on the hollow ring of shape `i`'s note read at `t`: it comes back as it
    /// was (one undo step).
    pub(super) fn restore_note(&mut self, i: usize, t: f64) -> bool {
        let Some(shown) = self.shown_shape(i) else { return false };
        self.set_removed(i, &shown, t, false, "restore-note")
    }

    fn set_removed(&mut self, i: usize, shown: &Shape, t: f64, on: bool, name: &str) -> bool {
        if note_grips::removed_at(shown, t) == on {
            return false;
        }
        let mut all = self.canvas.shapes.clone();
        all[i] = crate::model::shape_xf::back(&note_grips::with_removed(shown, t, on), &all[i], self.per_semitone());
        self.canvas.drag = None;
        self.view.anchor_sel = None;
        self.view.point_sel.clear();
        self.edit_shapes(name, all);
        true
    }

    /// [`Tangents::note_handles`] as the canvas draws and picks them.
    pub(super) fn shown_note_grips(&self, ctrl: bool) -> Option<Vec<Handle>> {
        self.note_handles(ctrl).map(|v| v.into_iter().map(|x| x.2).collect())
    }

    /// What of the note handles is under `at` (ctrl not held): a ring or an end grip, as the
    /// drag that takes it.
    pub(super) fn note_pick(&self, at: Point, ctrl: bool) -> Option<Grip> {
        let shown = self.note_handles(ctrl)?;
        let handles: Vec<Handle> = shown.iter().map(|x| x.2).collect();
        self.note_grip_of(crate::model::canvas::note_under(self.canvas_view(), &handles, (at.x, at.y))?, ctrl)
    }

    /// The drag that takes pick `p` of the note handles.
    pub(super) fn note_grip_of(&self, p: Pick, ctrl: bool) -> Option<Grip> {
        let shown = self.note_handles(ctrl)?;
        match p {
            Pick::Note(k) => shown.get(k).map(|x| Grip::Note { shape: x.0, index: x.1 }),
            Pick::NoteEnd(k) => shown.get(k).map(|x| Grip::NoteEnd { shape: x.0, index: x.1 }),
            Pick::Slide(k, side) => shown.get(k).map(|x| Grip::Slide { shape: x.0, index: x.1, side }),
            _ => None,
        }
    }

    /// The note handle (its ring) under `at` (ctrl not held): its shape and its note's reading
    /// time.
    pub(super) fn note_grip_under(&self, at: Point, ctrl: bool) -> Option<(usize, f64)> {
        let Some(Grip::Note { shape, index }) = self.note_pick(at, ctrl) else { return None };
        let (_, notes) = self.note_grips_of(shape)?;
        notes.get(index).map(|n| (shape, n.from))
    }

    /// Where the drag of note handle `index` has its note (on `d.orig`, the shape as it shows):
    /// pitch lines and grid steps moved, and the pitch it sounds.
    pub(super) fn note_target(&self, d: &EditDrag, index: usize, at: Point) -> Option<(i64, i64, u8)> {
        let (_, s) = d.orig.first()?;
        let notes = self.notes_of(s);
        let g = notes.get(index)?;
        let v = self.canvas_view();
        let (a, b) = (v.to_pt(d.from.x, d.from.y), v.to_pt(at.x, at.y));
        if s.free {
            let moved = self.free_dragged(s, g.from, d.from, at, false);
            let n = *self.notes_of(&moved).get(index)?;
            return Some((n.line - g.line, 0, n.key.pitch));
        }
        let line = line_of(spot(s, g).d + b.d - a.d);
        let step = self.shape_steps(s).beats();
        let moves = if step > 0.0 { ((b.t - a.t) / step).round() as i64 } else { 0 };
        // (With its accidental, as it sounds.)
        let pitch = self.inst_scale(s.inst).pitch(line)?;
        let pitch = u8::try_from(i16::from(pitch) + i16::from(g.acc)).ok().filter(|p| *p <= 127).unwrap_or(pitch);
        Some((line - g.line, moves, pitch))
    }

    /// Unlocked shape `s` with its note begun at `t` dragged from `from` to `at` (`alone`: no
    /// other note's pitch changes).
    fn free_dragged(&self, s: &Shape, t: f64, from: Point, at: Point, alone: bool) -> Shape {
        let v = self.canvas_view();
        let (a, b) = (v.to_pt(from.x, from.y), v.to_pt(at.x, at.y));
        let (dx, dy) = ((at.x - from.x).abs(), (at.y - from.y).abs());
        let dt = if dx < HOLD && dx < dy { 0.0 } else { b.t - a.t };
        note_grips::dragged_free(s, t, dt, b.d - a.d, alone)
    }

    /// One step of a note handle's drag: the curve pulled so its note lands under the pointer
    /// (`alone`: only this note moves).
    pub(super) fn note_dragged(&self, d: &EditDrag, index: usize, at: Point, alone: bool) -> Vec<(usize, Shape)> {
        let Some((i, s)) = d.orig.first() else { return Vec::new() };
        let notes = self.notes_of(s);
        if s.free {
            let Some(g) = notes.get(index) else { return d.orig.clone() };
            let moved = self.free_dragged(s, g.from, d.from, at, alone);
            // (Off the notes there are: it stays.)
            return if self.notes_of(&moved).len() == notes.len() { vec![(*i, moved)] } else { d.orig.clone() };
        }
        let Some((lines, moves, _)) = self.note_target(d, index, at) else { return d.orig.clone() };
        vec![(*i, pulled(s, &notes, index, lines, moves, alone, self.shape_steps(s).beats()))]
    }

    /// Shape `s` (as it shows) with its note `index` ending at `end` (beats, where it shows).
    pub(super) fn note_sized(&self, s: &Shape, index: usize, end: f64, how: Sizing) -> Shape {
        let notes = self.notes_of(s);
        note_grips::resized(s, &notes, index, end, how, self.shape_steps(s).beats(), &|x| self.notes_of(x))
    }

    /// One step of the drag of a note handle's end grip: its note as long as the pointer has
    /// it (alt: this note alone; shift: off the grid), and what to hear of it (its length in
    /// ticks, its pitch).
    pub(super) fn note_end_dragged(&self, d: &EditDrag, index: usize, at: Point, mods: Mods) -> (Vec<(usize, Shape)>, Option<(i64, i64, u8)>) {
        let Some((i, s)) = d.orig.first() else { return (Vec::new(), None) };
        let notes = self.notes_of(s);
        let Some(g) = notes.get(index) else { return (d.orig.clone(), None) };
        let v = self.canvas_view();
        let end = note_grips::handle(s, g).end + v.to_pt(at.x, at.y).t - v.to_pt(d.from.x, d.from.y).t;
        // (Unlocked: its own length, off the grid.)
        let out = self.note_sized(s, index, end, Sizing { alone: mods.alt || s.free, free: mods.shift || s.free });
        let now = self.notes_of(&out).iter().find(|n| (n.from - g.from).abs() < 1e-6).map(|n| (n.key.length, 0, n.key.pitch));
        (vec![(*i, out)], now)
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
        let begun = if shown.free {
            note_grips::begun_free(&shown, t)
        } else {
            note_grips::insert_time(&notes, t, self.shape_steps(&shown).beats()).map(|at| note_grips::with_note_start(&shown, at))
        };
        let Some(begun) = begun else { return false };
        let mut all = self.canvas.shapes.clone();
        all[i] = crate::model::shape_xf::back(&begun, &all[i], self.per_semitone());
        self.view.anchor_sel = None;
        self.view.point_sel.clear();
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
        let step = self.shape_steps(&shown).beats();
        let to = t + notches as f64 * step;
        let moved = if shown.free { note_grips::moved_free(&shown, t, to) } else { pulled(&shown, &notes, k, 0, notches, false, step) };
        let mut all = self.canvas.shapes.clone();
        all[i] = crate::model::shape_xf::back(&moved, &all[i], self.per_semitone());
        self.edit_shapes("move-note", all);
        let now = self.notes_of(&moved);
        now.iter().map(|n| n.from).min_by(|a, b| (a - (t + notches as f64 * step)).abs().total_cmp(&(b - (t + notches as f64 * step)).abs())).unwrap_or(t)
    }
}

/// Screenshots (see `look_step`): `handles:curve` (a curve on the canvas, selected: its note
/// handles), `handles:steps` (steps), `handles:alt` (the curve after an alt-drag of one note),
/// `handles:wrap` (a shape that goes round the arrangement's end), `handles:acc` (the curve with
/// accidentals and its notes' own timing), `handles:removed` (the curve with a note removed by
/// a double-click: its hollow ring), `handles:tool:<n>` (canvas
/// tool `n` of the rail), `handles:play:<ticks>` (the playhead there, playing),
/// `handles:menu:<k>` (note `k`'s length menu, a dotted quarter chosen).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use crate::model::shapes::{Anchor, Pt, smooth};
    let what = name.strip_prefix("handles:")?;
    let curve = || Shape::new(0, smooth(&[Pt::new(0.25, 1.0), Pt::new(1.5, 6.0), Pt::new(3.0, 2.0), Pt::new(4.75, 8.0), Pt::new(6.5, 3.0), Pt::new(7.75, 5.0)]));
    let put = |app: &mut Tangents, shapes: Vec<Shape>| {
        app.set_editor(crate::state::Editor::Canvas);
        app.set_canvas_tool(CanvasTool::Select);
        if app.studio.bars() != 2 {
            let r = app.studio.action("bars", |s, k| s.set_bars(k, 2));
            app.report(r);
            app.sync();
        }
        app.edit_shapes("look", shapes);
        app.view.shape_sel = vec![0];
        app.view.point_sel.clear();
    };
    match what {
        "curve" => put(app, vec![curve()]),
        "steps" => {
            let runs = [(0.0, 1.0, 2.0), (1.0, 1.5, 4.0), (1.5, 3.0, 5.0), (3.0, 4.0, 1.0), (4.0, 5.5, 6.0), (5.5, 6.0, 4.0), (6.0, 8.0, 3.0)];
            let anchors = runs.iter().flat_map(|&(a, b, d)| [Anchor::corner(Pt::new(a, d)), Anchor::corner(Pt::new(b, d))]).collect();
            put(app, vec![Shape { stairs: Some(Box::default()), ..Shape::new(0, anchors) }]);
        }
        "alt" => {
            put(app, vec![curve()]);
            let Some((s, notes)) = app.note_grips_of(0) else { return Some(false) };
            let i = notes.len() / 2;
            let out = pulled(&s, &notes, i, 4, 0, true, app.shape_steps(&s).beats());
            app.edit_shapes("look", vec![out]);
            app.view.shape_sel = vec![0];
        }
        "acc" => {
            // Accidentals and the notes' own timing: raised and lowered, early and late, the
            // mark inside its ring, on it, on both rings and clear of them.
            put(app, vec![curve()]);
            let Some((mut s, notes)) = app.note_grips_of(0) else { return Some(false) };
            let scale = app.inst_scale(s.inst);
            // (note, stops up or down, its own timing in ms)
            let marks: [(usize, i64, Option<f32>); 8] =
                [(1, 1, None), (2, -1, None), (3, 0, Some(-6.0)), (4, 0, Some(13.0)), (5, 2, Some(16.0)), (6, -1, Some(-24.0)), (8, 1, Some(-45.0)), (9, 0, Some(40.0))];
            for (k, stops, ms) in marks {
                let Some(n) = notes.get(k * notes.len() / 12) else { continue };
                let acc = scale.pitch(n.line).and_then(|base| note_grips::accidental::stepped(&scale, base, 0, stops)).unwrap_or(0);
                s = note_grips::with_nudge(&note_grips::accidental::with_accidental(&s, n.from, acc), n.from, ms);
            }
            app.edit_shapes("look", vec![s]);
            app.view.shape_sel = vec![0];
        }
        "removed" => {
            put(app, vec![curve()]);
            let k = app.note_grips_of(0).map_or(0, |n| n.1.len() / 2);
            if !app.remove_note(0, k) {
                return Some(false);
            }
            app.view.shape_sel = vec![0];
        }
        "wrap" => {
            put(app, Vec::new());
            let len = app.studio.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
            let s = Shape::new(0, smooth(&[Pt::new(len - 3.0, 2.0), Pt::new(len - 1.5, 7.0), Pt::new(len + 0.5, 3.0), Pt::new(len + 2.5, 6.0)]));
            put(app, vec![Shape { wrap: true, ..s }]);
            let _ = app.update(super::Message::ZoomFit);
            app.finish_glide();
        }
        _ => {
            if let Some(t) = what.strip_prefix("play:").and_then(|t| t.parse::<i64>().ok()) {
                app.shot_play = Some(t);
            } else if let Some(k) = what.strip_prefix("menu:").and_then(|k| k.parse::<usize>().ok()) {
                let Some(h) = app.shown_note_grips(false).and_then(|g| g.get(k).copied()) else { return Some(false) };
                let (x, y) = app.canvas_view().to_screen(h.at);
                let (ox, oy) = app.canvas_origin();
                if !app.open_note_len(Point::new(x, y), Point::new(ox + x + 14.0, oy + y + 22.0)) {
                    return Some(false);
                }
                app.note_len_set(4);
                app.note_len_end();
            } else if let Some(n) = what.strip_prefix("tool:").and_then(|n| n.parse::<usize>().ok()) {
                let Some(t) = crate::state::CANVAS_TOOLS.get(n) else { return Some(false) };
                let sel = app.view.shape_sel.clone();
                app.set_canvas_tool(t.0);
                app.view.shape_sel = sel;
            } else {
                return Some(false);
            }
        }
    }
    Some(true)
}

#[cfg(test)]
mod tests;
