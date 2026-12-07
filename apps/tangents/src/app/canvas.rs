//! The canvas: what pointer input and keys do there, and how shapes stay in step with the notes
//! they render.
//!
//! Tools: *brush* (freehand; the stroke is simplified with Ramer–Douglas–Peucker and smoothed
//! into bezier anchors), *line* (press, drag, release), *curve* (click to place anchors, drag to
//! pull smooth handles, enter or double-click to finish, escape to cancel) and *select* (click a
//! shape to select it, drag to move it; delete removes it; arrows move it by a degree, an octave
//! with shift, a grid step left and right). With snap on, anchors (a brush stroke's ends) land on
//! grid and pitch lines, and moves keep the shape's start on the grid and its first anchor on a
//! line; with snap off shapes are free, and only their notes are quantised.
//!
//! # Shapes, notes and undo
//!
//! The shapes are app state (saved in the tangents file); the notes they render are in the
//! engine's session, in each instrument's clip, on the rendered layer (see `studio`). Every shape
//! edit is one engine gesture that (1) replaces the rendered layer with the new rendering and
//! (2) writes a fresh *canvas mark* into the session, after keeping a snapshot of the shapes
//! (and the grid they were rendered on) under that mark. The mark makes the gesture a real undo
//! step even when the notes come out the same, and after any undo or redo the mark in the session
//! names the snapshot to show: shapes and rendered notes always travel together. A drag is one
//! gesture (one mark, one undo step). Changes that re-render without touching the shapes (key,
//! mode, metre, bars) join their own undo step; a grid change re-renders under a fresh mark, so
//! its undo brings the old grid back with the old notes.

use super::Tangents;
use crate::model::canvas::{self, snapped};
use crate::model::grid::Grid;
use crate::model::notes::{DRAG_THRESHOLD, RULER_H};
use crate::model::render::{self, Rendered, ScaleMap, line_of};
use crate::model::shapes::{self, Anchor, Pt, Shape};
use crate::model::viewport::GUTTER;
use crate::state::{CanvasTool, Editor, Focus};
use crate::studio::{Res, VELOCITY, channel_for};
use crate::ui::canvas::{CanvasInput, Caches, Sounding};
use iced::Point;
use soundcraft_time::TICKS_PER_QUARTER;
use std::collections::HashMap;

/// How far (points) a simplified brush stroke may stray from the pointer's path.
const BRUSH_TOLERANCE: f32 = 2.5;

/// Shapes as they were at one canvas mark, and the grid they were rendered on.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub shapes: Vec<Shape>,
    pub grid: Grid,
}

#[derive(Clone, Debug)]
pub enum CanvasDrag {
    /// Brush: the pointer's path so far (screen points).
    Brush { pts: Vec<Point> },
    Line { from: Pt, to: Pt },
    /// Curve tool: pulling the handles of the anchor just placed.
    Handle { at: Point },
    Move { index: usize, orig: Shape, from: Point, key: String, mark: u64, started: bool },
    Ruler,
}

/// The canvas' state in the app.
#[derive(Default)]
pub struct CanvasState {
    pub shapes: Vec<Shape>,
    pub drag: Option<CanvasDrag>,
    /// The curve being placed.
    pub curve: Option<Vec<Anchor>>,
    history: HashMap<u64, Snapshot>,
    /// The mark the shown shapes belong to, and the last one handed out.
    mark: u64,
    next_mark: u64,
    /// Every instrument's rendered notes (read at every revision).
    pub rendered: Vec<Rendered>,
    pub caches: Caches,
}

impl CanvasState {
    /// The canvas of a project just opened: its shapes, under the session's mark.
    pub fn new(shapes: Vec<Shape>, mark: u64, grid: Grid) -> CanvasState {
        let mut history = HashMap::new();
        history.insert(mark, Snapshot { shapes: shapes.clone(), grid });
        CanvasState { shapes, history, mark, next_mark: mark, ..CanvasState::default() }
    }
}

/// Grid step in beats.
pub fn step_beats(g: Grid) -> f64 {
    g.ticks() as f64 / TICKS_PER_QUARTER as f64
}

/// The notes `shapes` render to in `studio`'s key and length on grid `g`.
pub fn render_for(studio: &crate::studio::Studio, shapes: &[Shape], g: Grid) -> Vec<Rendered> {
    let (root, mode) = studio.key();
    let count = studio.instruments().len();
    let shapes: Vec<Shape> = shapes.iter().filter(|s| s.inst < count).cloned().collect();
    render::render(&shapes, &ScaleMap::new(root, &mode), g.ticks(), studio.total_ticks())
}

impl Tangents {
    pub(super) fn scale_map(&self) -> ScaleMap {
        let (root, mode) = self.studio.key();
        ScaleMap::new(root, &mode)
    }

    pub(super) fn canvas_view(&self) -> canvas::CanvasView {
        self.view.canvas(self.scale_map().len())
    }

    fn snap(&self, p: Pt) -> Pt {
        if self.view.snap { snapped(p, step_beats(self.view.grid)) } else { p }
    }

    pub(super) fn canvas_input(&mut self, input: CanvasInput) {
        match input {
            CanvasInput::Press { at, shift: _, double } => self.canvas_press(at, double),
            CanvasInput::Drag { at } => self.canvas_drag(at),
            CanvasInput::Release { at } => self.canvas_release(at),
            CanvasInput::Wheel { at, dx, dy, zoom } => {
                if zoom || dx.abs() > dy.abs() {
                    let keep = self.view.scroll_y;
                    self.wheel(at, dx, if zoom { dy } else { 0.0 }, zoom);
                    self.view.scroll_y = keep;
                } else {
                    let max = self.canvas_view().max_scroll_y(self.view.roll_size.height);
                    self.view.canvas_scroll_y = (self.view.canvas_scroll_y + dy).clamp(0.0, max);
                }
            }
            CanvasInput::AddBar => self.add_bars(1),
            CanvasInput::RemoveBar => self.add_bars(-1),
            CanvasInput::Resized(size) => {
                self.view.roll_size = size;
                self.fit_if_needed();
                let n = self.scale_map().len();
                self.view.canvas_row_h = canvas::row_h_for(size.height, n);
                if self.view.canvas_centre && size.height > RULER_H {
                    self.centre_canvas();
                }
                self.clamp_view();
            }
        }
    }

    /// Centres the canvas on the shapes (or the root octave).
    pub(super) fn centre_canvas(&mut self) {
        let h = self.view.roll_size.height;
        if h <= RULER_H {
            return;
        }
        let n = self.scale_map().len() as f64;
        let (lo, hi) = self
            .canvas
            .shapes
            .iter()
            .filter_map(Shape::bounds)
            .fold(None, |acc: Option<(f64, f64)>, (_, _, lo, hi)| Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi)))))
            .unwrap_or((-0.25 * n, 1.25 * n));
        self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        self.view.canvas_centre = false;
    }

    fn canvas_press(&mut self, at: Point, double: bool) {
        self.view.popup = None;
        self.view.focus = Focus::Notes;
        if at.y < RULER_H {
            if at.x >= GUTTER {
                self.canvas.drag = Some(CanvasDrag::Ruler);
                self.seek(at.x);
            }
            return;
        }
        if at.x < GUTTER {
            return;
        }
        let v = self.canvas_view();
        let pt = v.to_pt(at.x, at.y);
        match self.view.canvas_tool {
            CanvasTool::Select => {
                let hit = shapes::hit_test(&self.canvas.shapes, (at.x, at.y), canvas::HIT_TOL, move |q| v.to_screen(q));
                self.view.shape_sel = hit;
                if let Some(index) = hit {
                    let orig = self.canvas.shapes[index].clone();
                    let key = self.studio.gesture("move-shape");
                    let mark = self.new_mark();
                    self.canvas.drag = Some(CanvasDrag::Move { index, orig, from: at, key, mark, started: false });
                }
            }
            CanvasTool::Brush => self.canvas.drag = Some(CanvasDrag::Brush { pts: vec![at] }),
            CanvasTool::Line => {
                let p = self.snap(pt);
                self.canvas.drag = Some(CanvasDrag::Line { from: p, to: p });
            }
            CanvasTool::Curve => {
                if double && self.canvas.curve.is_some() {
                    self.finish_curve();
                    return;
                }
                let a = Anchor::corner(self.snap(pt));
                self.canvas.curve.get_or_insert_with(Vec::new).push(a);
                self.canvas.drag = Some(CanvasDrag::Handle { at });
            }
        }
    }

    fn canvas_drag(&mut self, at: Point) {
        let v = self.canvas_view();
        let pt = v.to_pt(at.x, at.y);
        match self.canvas.drag.take() {
            Some(CanvasDrag::Ruler) => {
                self.seek(at.x);
                self.canvas.drag = Some(CanvasDrag::Ruler);
            }
            Some(CanvasDrag::Brush { mut pts }) => {
                if pts.last().is_none_or(|l| l.distance(at) >= 1.0) {
                    pts.push(at);
                }
                self.canvas.drag = Some(CanvasDrag::Brush { pts });
            }
            Some(CanvasDrag::Line { from, .. }) => self.canvas.drag = Some(CanvasDrag::Line { from, to: self.snap(pt) }),
            Some(CanvasDrag::Handle { at: from }) => {
                if from.distance(at) >= DRAG_THRESHOLD
                    && let Some(last) = self.canvas.curve.as_mut().and_then(|c| c.last_mut())
                {
                    let h = Pt::new(pt.t - last.at.t, pt.d - last.at.d);
                    last.h_out = Some(h);
                    last.h_in = Some(Pt::new(-h.t, -h.d));
                }
                self.canvas.drag = Some(CanvasDrag::Handle { at: from });
            }
            Some(CanvasDrag::Move { index, orig, from, key, mark, started }) => {
                let started = started || from.distance(at) >= DRAG_THRESHOLD;
                if started {
                    self.move_shape(index, &orig, from, at, &key, mark);
                }
                self.canvas.drag = Some(CanvasDrag::Move { index, orig, from, key, mark, started });
            }
            None => {}
        }
    }

    /// One step of a move drag: the shape where the pointer has taken it (snapped), re-rendered.
    fn move_shape(&mut self, index: usize, orig: &Shape, from: Point, at: Point, key: &str, mark: u64) {
        let v = self.canvas_view();
        let (a, b) = (v.to_pt(from.x, from.y), v.to_pt(at.x, at.y));
        let (mut dt, mut dd) = (b.t - a.t, b.d - a.d);
        if self.view.snap
            && let (Some((t0, ..)), Some(first)) = (orig.bounds(), orig.anchors.first())
        {
            let step = step_beats(self.view.grid);
            dt = ((t0 + dt) / step).round() * step - t0;
            dd = (first.at.d + dd).round() - first.at.d;
        }
        let moved = orig.shifted(dt, dd);
        if self.canvas.shapes.get(index) == Some(&moved) {
            return;
        }
        let before = self.canvas.shapes.get(index).and_then(|s| s.anchors.first()).map(|a| line_of(a.at.d));
        let mut all = self.canvas.shapes.clone();
        if let Some(s) = all.get_mut(index) {
            *s = moved.clone();
        }
        let r = self.commit(key, mark, all);
        self.report(r);
        if moved.anchors.first().map(|a| line_of(a.at.d)) != before {
            self.audition_shape(&moved);
        }
    }

    fn canvas_release(&mut self, _at: Point) {
        match self.canvas.drag.take() {
            Some(CanvasDrag::Brush { pts }) => self.finish_brush(&pts),
            Some(CanvasDrag::Line { from, to }) => {
                let v = self.canvas_view();
                let (a, b) = (v.to_screen(from), v.to_screen(to));
                if (a.0 - b.0).hypot(a.1 - b.1) >= DRAG_THRESHOLD {
                    self.add_shape(vec![Anchor::corner(from), Anchor::corner(to)]);
                }
            }
            Some(CanvasDrag::Move { .. }) => self.studio.end_gesture(),
            _ => {}
        }
    }

    fn finish_brush(&mut self, pts: &[Point]) {
        let v = self.canvas_view();
        let travel: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        let anchors = if travel < DRAG_THRESHOLD {
            let Some(p) = pts.first() else { return };
            vec![Anchor::corner(self.snap(v.to_pt(p.x, p.y)))]
        } else {
            let raw: Vec<(f32, f32)> = pts.iter().map(|p| (p.x, p.y)).collect();
            let mut kept: Vec<Pt> = shapes::simplify(&raw, BRUSH_TOLERANCE).into_iter().map(|(x, y)| v.to_pt(x, y)).collect();
            let last = kept.len().saturating_sub(1);
            for i in [0, last] {
                if let Some(p) = kept.get_mut(i) {
                    *p = self.snap(*p);
                }
            }
            shapes::smooth(&kept)
        };
        self.add_shape(anchors);
    }

    /// Ends the curve being placed: a shape if it has two anchors or more.
    pub(super) fn finish_curve(&mut self) {
        if matches!(self.canvas.drag, Some(CanvasDrag::Handle { .. })) {
            self.canvas.drag = None;
        }
        if let Some(anchors) = self.canvas.curve.take()
            && anchors.len() >= 2
        {
            self.add_shape(anchors);
        }
    }

    /// Escape on the canvas: drops the curve being placed, else the selection.
    pub(super) fn canvas_escape(&mut self) {
        if self.canvas.curve.take().is_none() {
            self.view.shape_sel = None;
        }
    }

    fn add_shape(&mut self, anchors: Vec<Anchor>) {
        let shape = Shape { inst: self.studio.active, anchors };
        let mut all = self.canvas.shapes.clone();
        all.push(shape.clone());
        self.edit_shapes("draw-shape", all);
        self.view.shape_sel = Some(self.canvas.shapes.len() - 1);
        self.audition_shape(&shape);
    }

    pub(super) fn delete_shape(&mut self) {
        let Some(i) = self.view.shape_sel.filter(|i| *i < self.canvas.shapes.len()) else { return };
        let mut all = self.canvas.shapes.clone();
        all.remove(i);
        self.edit_shapes("delete-shape", all);
        self.view.shape_sel = None;
    }

    /// Arrows: a scale degree (shift: an octave) up or down, a grid step (shift: a beat) along.
    pub(super) fn nudge_shape(&mut self, n: super::keys::Nudge) {
        let Some(i) = self.view.shape_sel.filter(|i| *i < self.canvas.shapes.len()) else { return };
        let dt = n.steps as f64 * step_beats(self.view.grid) + n.beats as f64 * self.studio.ticks_per_beat() as f64 / TICKS_PER_QUARTER as f64;
        let dd = if n.semitones.abs() == 12 { n.semitones.signum() as f64 * self.scale_map().len() as f64 } else { f64::from(n.semitones) };
        let moved = self.canvas.shapes[i].shifted(dt, dd);
        let mut all = self.canvas.shapes.clone();
        all[i] = moved.clone();
        self.edit_shapes("nudge-shape", all);
        if dd != 0.0 {
            self.audition_shape(&moved);
        }
    }

    /// The canvas' shapes become `shapes`: one undo step.
    pub(super) fn edit_shapes(&mut self, what: &str, shapes: Vec<Shape>) {
        let key = self.studio.gesture(what);
        let mark = self.new_mark();
        let r = self.commit(&key, mark, shapes);
        self.studio.end_gesture();
        self.report(r);
    }

    fn new_mark(&mut self) -> u64 {
        self.canvas.next_mark += 1;
        self.canvas.next_mark
    }

    /// Within gesture `key`: shows `shapes`, keeps them under `mark`, renders them into the
    /// engine and writes the mark (see the module notes).
    fn commit(&mut self, key: &str, mark: u64, shapes: Vec<Shape>) -> Res<()> {
        self.canvas.history.insert(mark, Snapshot { shapes: shapes.clone(), grid: self.view.grid });
        self.canvas.shapes = shapes;
        self.canvas.mark = mark;
        self.projects.set_shapes(&self.canvas.shapes);
        self.rerender(key)?;
        self.studio.set_canvas_mark(key, mark)
    }

    /// Within gesture `key`: renders the shapes into the engine again (after a change of key,
    /// metre, bars or grid).
    pub(super) fn rerender(&mut self, key: &str) -> Res<()> {
        let notes = render_for(&self.studio, &self.canvas.shapes, self.view.grid);
        self.studio.replace_rendered(key, &notes)
    }

    /// Runs `f` and a re-render as one undo step.
    pub(super) fn rendered_action(&mut self, what: &str, f: impl FnOnce(&mut crate::studio::Studio, &str) -> Res<()>) {
        let key = self.studio.gesture(what);
        let r = f(&mut self.studio, &key).and_then(|()| self.rerender(&key));
        self.studio.end_gesture();
        self.report(r);
    }

    /// A new grid. With shapes on the canvas their notes change, so it is an undo step under a
    /// fresh mark (its undo brings the old grid back too).
    pub(super) fn set_grid(&mut self, g: Grid) {
        self.view.grid = g;
        self.projects.set_grid(g);
        if !self.canvas.shapes.is_empty() {
            let shapes = self.canvas.shapes.clone();
            self.edit_shapes("grid", shapes);
        }
    }

    /// After any change of the document: when the session's canvas mark is not the one shown (an
    /// undo or redo), show the shapes (and grid) kept under it.
    pub(super) fn adopt_canvas_mark(&mut self) {
        let mark = self.studio.canvas_mark();
        if mark == self.canvas.mark {
            return;
        }
        self.canvas.mark = mark;
        if let Some(snap) = self.canvas.history.get(&mark).cloned() {
            self.canvas.shapes = snap.shapes;
            if snap.grid != self.view.grid {
                self.view.grid = snap.grid;
                self.projects.set_grid(snap.grid);
            }
            self.projects.set_shapes(&self.canvas.shapes);
        }
        self.canvas.curve = None;
        if self.view.shape_sel.is_some_and(|i| i >= self.canvas.shapes.len()) {
            self.view.shape_sel = None;
        }
    }

    /// The shape being drawn, for the canvas to show.
    pub(super) fn draft(&self) -> Option<Shape> {
        let inst = self.studio.active;
        let anchors = match (&self.canvas.drag, &self.canvas.curve) {
            (Some(CanvasDrag::Brush { pts }), _) => {
                let v = self.canvas_view();
                pts.iter().map(|p| Anchor::corner(v.to_pt(p.x, p.y))).collect()
            }
            (Some(CanvasDrag::Line { from, to }), _) => vec![Anchor::corner(*from), Anchor::corner(*to)],
            (_, Some(c)) => c.clone(),
            _ => return None,
        };
        Some(Shape { inst, anchors })
    }

    /// The rendered notes sounding at the playhead, while playing.
    pub(super) fn sounding(&self) -> Vec<Sounding> {
        if !self.playing() {
            return Vec::new();
        }
        let head = self.head_ticks();
        let scale = self.scale_map();
        let q = TICKS_PER_QUARTER as f64;
        self.canvas
            .rendered
            .iter()
            .filter(|n| n.key.start <= head && head < n.key.end())
            .filter_map(|n| {
                let degree = scale.degree_of(n.key.pitch)?;
                Some(Sounding { inst: n.inst, from: n.key.start as f64 / q, to: n.key.end() as f64 / q, degree })
            })
            .collect()
    }

    /// Briefly plays the first note a shape renders to.
    fn audition_shape(&mut self, shape: &Shape) {
        let notes = render_for(&self.studio, std::slice::from_ref(shape), self.view.grid);
        if let Some(n) = notes.first() {
            self.audition.play(channel_for(shape.inst), n.key.pitch, VELOCITY, super::audition::LENGTH);
        }
    }

    /// Switches the editor between the piano roll and the canvas (a curve being placed ends).
    pub(super) fn set_editor(&mut self, e: Editor) {
        self.finish_curve();
        self.canvas.drag = None;
        self.drag = None;
        self.view.editor = e;
        self.projects.set_editor(e);
        if e == Editor::Canvas {
            self.view.canvas_centre = true;
            self.centre_canvas();
        }
    }

    pub(super) fn set_canvas_tool(&mut self, t: CanvasTool) {
        if t != CanvasTool::Curve {
            self.finish_curve();
        }
        self.view.canvas_tool = t;
        if self.view.editor != Editor::Canvas {
            self.set_editor(Editor::Canvas);
        }
    }

    /// Makes instrument `i` the active one: new shapes get it; the piano roll, synth pane and
    /// lane show it.
    pub(super) fn set_active(&mut self, i: usize) {
        self.studio.set_active(i);
        self.projects.set_active(self.studio.active);
        self.view.selection.clear();
        self.view.lane_selection.clear();
        self.notes = self.studio.notes();
        self.ghosts = self.studio.ghosts();
        self.refresh_lane();
    }

    /// Adds an instrument (the built-in synth) and makes it active. One undo step.
    pub(super) fn add_instrument(&mut self) {
        let r = self.studio.action("instrument-add", |s, k| s.add_instrument(k));
        match r {
            Ok(i) => {
                self.studio.monitor_all();
                self.player.update_session(self.studio.engine.session_arc());
                self.set_active(i);
            }
            Err(e) => self.report(Err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::roll::tests_support::app;
    use crate::app::{Message, Tangents};
    use crate::model::grid::Grid;
    use crate::model::notes::NoteKey;
    use crate::model::shapes::Pt;
    use crate::state::{CanvasTool, Editor};
    use crate::ui::canvas::CanvasInput;
    use iced::Point;

    const S: i64 = 240;

    fn canvas_app() -> Tangents {
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
        a
    }

    fn at(a: &Tangents, t: f64, d: f64) -> Point {
        let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
        Point::new(x, y)
    }

    fn stroke(a: &mut Tangents, pts: &[Point]) {
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], shift: false, double: false }));
        for p in &pts[1..] {
            let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p }));
        }
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: pts[pts.len() - 1] }));
    }

    fn rendered(a: &Tangents) -> Vec<NoteKey> {
        a.studio.rendered().into_iter().map(|r| r.key).collect()
    }

    #[test]
    fn a_line_renders_notes_and_undo_takes_shape_and_notes_together() {
        let mut a = canvas_app();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        // Slightly off the lines: snap puts it on degree 0 (c3 in c minor), beat 0 to 1.
        let (p0, p1) = (at(&a, 0.02, 0.2), at(&a, 0.98, -0.1));
        stroke(&mut a, &[p0, Point::new((p0.x + p1.x) / 2.0, p0.y), p1]);
        assert_eq!(a.canvas.shapes.len(), 1);
        assert_eq!(rendered(&a), vec![NoteKey { pitch: 48, start: 0, length: 4 * S }]);
        assert!(a.studio.notes().is_empty(), "the hand-drawn layer stays empty");
        assert_eq!(a.studio.ghosts().len(), 1);
        // A hand-drawn note on the same spot is a separate layer.
        a.studio.action("hand", |s, k| s.add_note(k, &NoteKey { pitch: 48, start: 0, length: 4 * S })).unwrap();
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes.len(), 1);
        let _ = a.update(Message::Undo);
        assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty(), "shape and notes go in one step");
        let _ = a.update(Message::Redo);
        assert_eq!(a.canvas.shapes.len(), 1);
        assert_eq!(rendered(&a).len(), 1);
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn moving_is_one_step_and_arrows_move_by_degrees_octaves_and_steps() {
        let mut a = canvas_app();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 0.0), at(&a, 1.0, 0.0));
        stroke(&mut a, &[p0, p1]);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        // Drag it up two degrees and right a beat, through several steps.
        let grab = at(&a, 0.5, 0.0);
        let path = [grab, at(&a, 0.8, 1.0), at(&a, 1.5, 2.1)];
        stroke(&mut a, &path);
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(1.0, 2.0));
        assert_eq!(rendered(&a), vec![NoteKey { pitch: 51, start: 4 * S, length: 4 * S }], "e flat: the third of c minor");
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 0.0), "the whole drag is one undo step");
        let nudge = |steps, semitones| Message::Nudge(crate::app::keys::Nudge { steps, beats: 0, semitones });
        let _ = a.update(nudge(0, 1));
        let _ = a.update(nudge(0, 12));
        let _ = a.update(nudge(1, 0));
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.25, 8.0));
        assert_eq!(rendered(&a)[0].pitch, 62, "an octave and a degree up: d4");
        let _ = a.update(Message::DeleteSelection);
        assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty());
    }

    #[test]
    fn brush_curve_and_select() {
        let mut a = canvas_app();
        // Brush: a wobbly stroke becomes a few smooth anchors.
        let pts: Vec<Point> = (0..=40).map(|i| at(&a, f64::from(i) * 0.05, (f64::from(i) * 0.3).sin() * 2.0)).collect();
        stroke(&mut a, &pts);
        assert_eq!(a.canvas.shapes.len(), 1);
        let n = a.canvas.shapes[0].anchors.len();
        assert!((3..24).contains(&n), "{n} anchors");
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 0.0), "the ends snap");
        // Curve: two clicks and a drag, finished by a double click.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Curve));
        let c0 = at(&a, 0.0, 5.0);
        stroke(&mut a, &[c0]);
        let c1 = at(&a, 1.0, 7.0);
        stroke(&mut a, &[c1, Point::new(c1.x + 30.0, c1.y)]);
        let c2 = at(&a, 2.0, 5.0);
        stroke(&mut a, &[c2]);
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: c2, shift: false, double: true }));
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: c2 }));
        assert_eq!(a.canvas.shapes.len(), 2);
        assert_eq!(a.canvas.shapes[1].anchors.len(), 3);
        assert!(a.canvas.shapes[1].anchors[1].h_out.is_some(), "the drag pulled handles");
        // Escape drops a curve in progress; enter finishes one.
        stroke(&mut a, &[c0]);
        let _ = a.update(Message::Escape);
        assert!(a.canvas.curve.is_none() && a.canvas.shapes.len() == 2);
        stroke(&mut a, &[c0]);
        stroke(&mut a, &[c2]);
        let _ = a.update(Message::Enter);
        assert_eq!(a.canvas.shapes.len(), 3);
        // Select picks the shape under the pointer, or none.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        let off = at(&a, 3.5, -10.0);
        stroke(&mut a, &[off]);
        assert_eq!(a.view.shape_sel, None);
        stroke(&mut a, &[c1]);
        assert_eq!(a.view.shape_sel, Some(1));
    }

    #[test]
    fn key_bars_and_grid_re_render_and_undo_restores_the_grid() {
        let mut a = canvas_app();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 0.0), at(&a, 1.0, 4.0));
        stroke(&mut a, &[p0, p1]);
        assert_eq!(rendered(&a).len(), 4, "a run of sixteenths");
        let _ = a.update(Message::SetGrid(Grid { den: 8, triplet: false }));
        assert_eq!(rendered(&a).len(), 2);
        let _ = a.update(Message::Undo);
        assert_eq!(a.view.grid, Grid::default(), "the grid comes back with its notes");
        assert_eq!(rendered(&a).len(), 4);
        let _ = a.update(Message::SetRoot(2));
        assert_eq!(rendered(&a)[0].pitch, 50, "d minor");
        let _ = a.update(Message::Undo);
        assert_eq!(rendered(&a)[0].pitch, 48);
        // A long line, then the arrangement grows and shrinks.
        let (p0, p1) = (at(&a, 0.0, 2.0), at(&a, 8.0, 2.0));
        stroke(&mut a, &[p0, p1]);
        assert_eq!(rendered(&a).iter().find(|n| n.pitch == 51).map(|n| n.length), Some(16 * S), "cut at the one bar");
        let _ = a.update(Message::Canvas(CanvasInput::AddBar));
        assert_eq!(rendered(&a).iter().find(|n| n.pitch == 51).map(|n| n.length), Some(32 * S), "grows with the bars");
    }

    #[test]
    fn instruments_get_their_own_shapes_notes_and_colour() {
        let mut a = canvas_app();
        let _ = a.update(Message::AddInstrument);
        assert_eq!((a.studio.instruments().len(), a.studio.active), (2, 1));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 0.0), at(&a, 1.0, 0.0));
        stroke(&mut a, &[p0, p1]);
        assert_eq!(a.canvas.shapes[0].inst, 1);
        assert_eq!(a.studio.rendered()[0].inst, 1);
        assert_eq!(a.studio.ghosts().len(), 1);
        let _ = a.update(Message::SetActive(0));
        assert!(a.studio.ghosts().is_empty(), "the first instrument has none");
        // Undo the line and the instrument.
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.instruments().len(), 1);
        assert_eq!(a.studio.active, 0);
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn shapes_and_the_editor_survive_save_and_reopen() {
        use crate::app::Projects;
        use crate::model::project::Store;
        let root = std::env::temp_dir().join(format!("tangents-canvas-{}", crate::model::project::new_id()));
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.clone())));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 1.0), at(&a, 2.0, 3.0));
        stroke(&mut a, &[p0, p1]);
        let notes = a.studio.rendered();
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, note) = Projects::boot(Some(Store::new(root.clone())));
        assert!(note.is_none());
        let b = Tangents::with(again, p2);
        assert_eq!(b.view.editor, Editor::Canvas);
        assert_eq!(b.canvas.shapes, a.canvas.shapes);
        assert_eq!(b.studio.rendered(), notes);
        assert_eq!((b.studio.instruments().len(), b.studio.active), (2, 1));
        assert!(!b.studio.engine.can_undo());
        let _ = std::fs::remove_dir_all(root);
    }
}
