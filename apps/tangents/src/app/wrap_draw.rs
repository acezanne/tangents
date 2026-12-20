//! Wrap-around drawing on the canvas: a stroke drawn on past the arrangement's end goes on, and
//! on release what lies past the end wraps round to the start, as if the arrangement looped
//! under the pointer.
//!
//! While any drawing tool draws (brush, line, curve, wave, block chord) and the pointer comes
//! near the arrangement's end (or the visible grid's right edge), a **temporary grid
//! extension** opens to the right: the editor block grows as far as the room goes (it keeps its
//! place), a fainter field with fainter bar and beat lines, its bars numbered faintly with the
//! bars they wrap to (1, 2 …), and the part of the stroke past the end shows as a dashed ghost
//! where it will play, at the start. Where the end is at or past the right edge, holding the
//! pointer near the edge scrolls the view on (the faster the nearer), so the stroke goes on in
//! one motion. The extension is one arrangement long: a stroke ends there (the pointer is held
//! at it). Drawing leftwards past the start does not wrap (the pointer stays on the grid, as
//! before).
//!
//! On release the shape is wrapped in the form "make this the 1" keeps a shape across the
//! loop's cut (see `model::wrap`): a shape drawn by hand stays one shape that goes round the
//! end (what lies past it plays and shows from the start on; its note handles are on both
//! parts); a wave or a block chord becomes the shape as drawn and a copy one arrangement
//! earlier, each playing its own side, in a group of their own. One undo step. A shape drawn
//! wholly past the end just moves to the start.
//!
//! The extension is drawing time only: never saved, not part of the arrangement's length, not
//! hit, gone on release (the view scrolls back inside the arrangement). Off in the settings
//! ("wrap drawing round"; kept in the prefs), drawing is as it was: held on the grid.

use super::Tangents;
use super::canvas::CanvasDrag;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::Mods;
use crate::model::viewport::GUTTER;
use iced::Point;
use std::time::Instant;

/// How near the arrangement's end, or the visible grid's right edge, the pointer comes before
/// the extension opens, and the width of the edge where it scrolls (points).
pub const EDGE: f32 = 24.0;
/// The scroll with the pointer at the very edge (points a second).
const SPEED: f32 = 700.0;
const Q_TICKS: i64 = soundcraft_time::TICKS_PER_QUARTER;

/// The pointer drawing (canvas-local, with its modifiers) and the last frame of an edge scroll.
#[derive(Clone, Copy, Debug, Default)]
pub struct WrapDraw {
    pub at: Option<(Point, Mods)>,
    last: Option<Instant>,
}

impl Tangents {
    /// Whether strokes wrap round (the setting).
    pub(super) fn wraps(&self) -> bool {
        !self.view.wrap_off
    }

    fn len_beats(&self) -> f64 {
        self.studio.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// Whether a drawing tool is drawing: a stroke held, or a curve being placed.
    pub(super) fn drawing_stroke(&self) -> bool {
        matches!(
            self.canvas.drag,
            Some(CanvasDrag::Brush { .. } | CanvasDrag::Line { .. } | CanvasDrag::Wave { .. } | CanvasDrag::Block { .. } | CanvasDrag::Pull { .. })
        ) || self.canvas.curve.is_some()
    }

    /// `p` held inside the extension's end (wrapping on), else as it is.
    pub(super) fn wrap_clamp(&self, p: Pt) -> Pt {
        if self.wraps() { Pt::new(p.t.min(crate::model::wrap::limit(self.len_beats())), p.d) } else { p }
    }

    /// The pointer `at` (canvas-local) held inside the extension's end (wrapping on).
    pub(super) fn wrap_clamp_at(&self, at: Point) -> Point {
        if !self.wraps() {
            return at;
        }
        let end = self.view.vp.x_of(2 * self.studio.total_ticks());
        Point::new(at.x.min(end), at.y)
    }

    /// The visible grid's right edge (canvas-local).
    fn grid_right(&self) -> f32 {
        GUTTER + self.view.block(self.studio.total_ticks()).grid_w
    }

    /// The pointer drawing is at `at`: near the end (or the edge), the extension opens.
    pub(super) fn wrap_follow(&mut self, at: Point, mods: Mods) {
        if !self.wraps() || !self.drawing_stroke() {
            return;
        }
        self.canvas.wrap.at = Some((at, mods));
        let total = self.studio.total_ticks();
        let near = at.x >= self.view.vp.x_of(total) - EDGE || at.x >= self.grid_right() - EDGE;
        if self.view.wrap_ext.is_none() && near && total > 0 {
            self.view.wrap_ext = Some(2 * total);
        }
    }

    /// The stroke ended (or was dropped): the extension closes, the view back inside.
    pub(super) fn wrap_end(&mut self) {
        self.canvas.wrap = WrapDraw::default();
        if self.view.wrap_ext.take().is_some() {
            self.clamp_view();
        }
    }

    /// How far the view may scroll while the extension is open.
    pub(super) fn wrap_max_scroll(&self) -> Option<f32> {
        let ext = self.view.wrap_ext?;
        Some((self.view.vp.width_of(ext) - self.view.block(self.studio.total_ticks()).grid_w).max(0.0))
    }

    /// How fast the view scrolls with the pointer at `x`: none outside the edge.
    fn edge_speed(&self, x: f32) -> f32 {
        let right = self.grid_right();
        SPEED * ((x - (right - EDGE)) / EDGE).clamp(0.0, 1.0)
    }

    /// Whether the view is scrolling on under the pointer held near the edge (frames tick).
    pub(super) fn wrap_scrolling(&self) -> bool {
        let (Some(max), Some((at, _))) = (self.wrap_max_scroll(), self.canvas.wrap.at) else { return false };
        self.drawing_stroke() && self.edge_speed(at.x) > 0.0 && self.view.vp.scroll_x < max - 0.5
    }

    /// A frame: the pointer held near the edge scrolls the view on; the stroke follows it.
    pub(super) fn wrap_tick(&mut self) {
        if !self.wrap_scrolling() {
            self.canvas.wrap.last = None;
            return;
        }
        let now = Instant::now();
        let dt = self.canvas.wrap.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.1));
        let (Some(max), Some((at, mods))) = (self.wrap_max_scroll(), self.canvas.wrap.at) else { return };
        self.wrap_scroll_by((self.edge_speed(at.x) * dt).min(max - self.view.vp.scroll_x), at, mods);
    }

    /// The view scrolled on by `d` points under the pointer at `at`: the brush's path (screen
    /// points) moves with the grid, and the stroke reaches to the pointer's new place in it.
    pub(super) fn wrap_scroll_by(&mut self, d: f32, at: Point, mods: Mods) {
        if d <= 0.0 {
            return;
        }
        self.view.vp.scroll_x += d;
        if let Some(CanvasDrag::Brush { pts, .. }) = &mut self.canvas.drag {
            for p in pts.iter_mut() {
                p.x -= d;
            }
        }
        self.canvas_drag(at, mods);
    }

    /// `shape` just drawn, wrapped round (wrapping on): the one shape going round; a made
    /// shape itself, or itself and its copy at the start in a group of their own, or only the
    /// copy (see `model::wrap`).
    pub(super) fn wrap_drawn(&self, shape: Shape, all: &[Shape]) -> Vec<Shape> {
        if !self.wraps() {
            return vec![shape];
        }
        let Some((t0, t1, ..)) = shape.bounds() else { return vec![shape] };
        // Drawn by hand: the one shape, going round.
        if crate::model::wrap::goes_round(&shape) {
            return vec![crate::model::wrap::round(&shape, (t0, t1), self.len_beats())];
        }
        let mut made = crate::model::wrap::wrapped(&shape, (t0, t1), self.len_beats());
        if made.len() == 2 {
            let id = crate::model::group::next_id(all);
            for s in &mut made {
                s.group.push(id);
            }
        }
        made
    }

    /// The canvas' extension while it is open: the wrapped part of the stroke as its ghost.
    pub(super) fn wrap_view(&self) -> Option<crate::ui::canvas::Wrap> {
        self.view.wrap_ext?;
        let len = self.len_beats();
        let ghost = self.draft().filter(|d| d.bounds().is_some_and(|b| b.1 > len + 1e-9)).map(|d| d.shifted(-len, 0.0));
        Some(crate::ui::canvas::Wrap { ghost })
    }

    /// Screenshots (see `look_step`): `draw` (one bar on the canvas, zoomed out, a line held
    /// from its first beat on past the end, the view scrolled into the extension where it must be: the
    /// extension and the wrapped ghost), `done` (let go: the pair).
    pub(super) fn look_wrap(&mut self, what: &str) -> bool {
        use crate::ui::canvas::CanvasInput;
        let mods = Mods::default();
        match what {
            "draw" => {
                self.set_editor(crate::state::Editor::Canvas);
                if self.studio.bars() != 1 && self.studio.action("bars", |s, k| s.set_bars(k, 1)).is_err() {
                    return false;
                }
                self.sync();
                // Zoomed out, so the extension shows beside the arrangement.
                self.view.vp.px_per_beat = crate::model::viewport::MIN_PX_PER_BEAT;
                self.view.vp.scroll_x = 0.0;
                self.clamp_view();
                self.set_canvas_tool(crate::state::CanvasTool::Line);
                let len = self.len_beats();
                let v = self.canvas_view();
                let (x, y) = v.to_screen(Pt::new(0.5, 1.0));
                self.canvas_input(CanvasInput::Press { at: Point::new(x, y), mods, double: false });
                // Near the end (or the edge): the extension opens.
                let end = self.view.vp.x_of(self.studio.total_ticks());
                let at = Point::new((self.grid_right() - EDGE / 2.0).min(end - 4.0), y);
                self.canvas_drag(at, mods);
                // A beat and a half into it, the view scrolled on as far as needed, the pointer
                // then off the edge (so it rests).
                let inside = self.grid_right() - 30.0;
                let past = self.view.vp.x_of(self.studio.total_ticks() + Q_TICKS * 3 / 2);
                if let Some(max) = self.wrap_max_scroll() {
                    let d = (past - inside).clamp(0.0, (max - self.view.vp.scroll_x).max(0.0));
                    self.wrap_scroll_by(d, at, mods);
                }
                let (tx, ty) = self.canvas_view().to_screen(Pt::new(len + 1.5, 5.0));
                self.canvas_drag(Point::new(tx.min(inside), ty), mods);
            }
            "done" => {
                let at = self.canvas.wrap.at.map_or(Point::ORIGIN, |a| a.0);
                self.canvas_input(CanvasInput::Release { at });
            }
            _ => return false,
        }
        true
    }

    /// The setting: strokes wrap round, or not (kept in the prefs).
    pub(super) fn toggle_wrap_draw(&mut self) {
        self.view.wrap_off = !self.view.wrap_off;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.wrap_draw_off = self.view.wrap_off;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }
}

#[cfg(test)]
mod tests;
