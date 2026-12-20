//! The arrangement's drag and zoom handles: small pairs of thin lines in its margins (see
//! `ui::edge_handle`), view settings like the zoom corner's sliders (kept with the zoom in the
//! tangents file, never undo steps; look controls, not bound ones).
//!
//! - **‖ left and right of the grid** (near the canvas' top; the right one again lower, beside
//!   the lanes under the canvas, for reach): dragging one moves that edge of the arrangement
//!   across the screen while the other edge stays where it is: a zoom in time, one to one with
//!   the pointer, anchored at the far edge (see `model::edge_zoom`; every lane follows, they share
//!   the zoom). While held, an arrangement that fits keeps its left edge where the drag put it
//!   instead of centring; let go, it glides back to its place ([`SETTLE`]). Double-click: fit
//!   across (as "fit" does, the heights left alone).
//! - **= left of the canvas, half way down**: dragging it up zooms the canvas in (taller line
//!   spacing), down out, as the vertical slider in the corner does, but for the canvas alone: its
//!   own factor on top of the slider's (`View::canvas_v`), the drums' and piano roll lanes' rows
//!   untouched. The degree at the canvas' vertical middle stays there. Double-click: back to 1.
//!
//! Resting the pointer on a handle asks nothing of the app (its brightness is the widget's own).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::edge_zoom::{self, Grab, Side};
use crate::model::notes::RULER_H;
use crate::model::viewport::{Block, GUTTER, TAIL, Viewport};
use crate::ui::edge_handle::{self, HandleInput, Lie};
use crate::ui::theme;
use iced::widget::{container, pin, stack, text, tooltip};
use iced::{Element, Length, Size};
use soundcraft_time::TICKS_PER_QUARTER;
use std::time::{Duration, Instant};

/// The glide back to its place once a time handle is let go.
pub const SETTLE: Duration = Duration::from_millis(220);
/// The canvas' own factor's range, and how far (points) a drag goes for a factor of e.
pub const CANVAS_V_MIN: f32 = 0.35;
pub const CANVAS_V_MAX: f32 = 4.0;
const CANVAS_V_PX: f32 = 160.0;
/// The left handles: their hit areas end at the grid (the gutter's right edge), their lines
/// `LEFT_LEAN` right of the hit area's centre: between the pitch labels (right-aligned 10 points
/// short of the grid) and the grid. The gutter's left is the rail's submenu's (it lies over it).
/// How far down the canvas the upper ones sit.
pub const LEFT_LEAN: f32 = 5.0;
/// The = likewise: its lines' right end 2 points short of the grid.
pub const CANVAS_LEAN: f32 = edge_handle::HIT_H / 2.0 - 2.0 - 8.0;
const LEFT_X: f32 = GUTTER - edge_handle::HIT_W / 2.0;
const HIGH: f32 = 0.24;
/// How far round an edge handle's hit area a selected shape's box handle sends it aside.
const BOX_CLEAR: f32 = 10.0;

/// Which handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Left,
    Right,
    /// The right one beside the lanes under the canvas.
    RightLow,
    /// The canvas' =.
    Canvas,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeMsg(pub Which, pub HandleInput);

/// What a held handle took at its press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeDrag {
    Time(Grab),
    Canvas { v0: f32 },
}

/// The canvas' own factor within its range (1 when it is not a number).
pub fn clamp_canvas_v(v: f32) -> f32 {
    if v.is_finite() { v.clamp(CANVAS_V_MIN, CANVAS_V_MAX) } else { 1.0 }
}

/// 0 … 1: how far the block has glided back `since` the handle was let go (eased out).
pub fn settled(since: Duration) -> f32 {
    let f = (since.as_secs_f32() / SETTLE.as_secs_f32()).clamp(0.0, 1.0);
    1.0 - (1.0 - f) * (1.0 - f)
}

/// Where the handles go in the editors' column (its own coordinates, `w` wide): their centres;
/// none for a handle with no place (the low one with no lanes under the canvas).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    pub left: (f32, f32),
    pub right: (f32, f32),
    pub right_low: Option<(f32, f32)>,
    pub canvas: (f32, f32),
}

/// The handles' centres for a canvas from `top` `h` tall in a block `block`, the lanes under it
/// `lanes_h` tall: the ‖s a quarter down the canvas in the margins either side of the grid (the
/// right one above the bar buttons where there is room, else as high as it goes), the = half way
/// down on the left, the low ‖ beside the middle of the lanes.
pub fn spots(block: Block, top: f32, h: f32, lanes_h: f32) -> Spots {
    let half = edge_handle::HIT_H / 2.0;
    let right_x = block.unit() + TAIL / 2.0;
    let mid = top + (h / 2.0).max(RULER_H + edge_handle::HIT_W / 2.0);
    let high = (top + (h * HIGH).max(RULER_H + half)).min(mid - half - edge_handle::HIT_W / 2.0 - 4.0).max(top + half);
    // Above the bar buttons' label.
    let (label, _) = crate::ui::piano_roll::tail_buttons(Size::new(block.width(), h));
    let room = top + label.y - 7.0 - half;
    let right_y = high.min(room).max(top + half);
    let right_low = (lanes_h >= edge_handle::HIT_H + 12.0).then(|| (right_x, top + h + lanes_h / 2.0));
    let canvas_x = GUTTER - edge_handle::HIT_H / 2.0;
    Spots { left: (LEFT_X, high), right: (right_x, right_y), right_low, canvas: (canvas_x, mid) }
}

impl Tangents {
    fn total_beats(&self) -> f64 {
        self.studio.total_ticks() as f64 / TICKS_PER_QUARTER as f64
    }

    pub(super) fn edge_msg(&mut self, EdgeMsg(which, input): EdgeMsg) {
        match (which, input) {
            (Which::Canvas, HandleInput::Press) => self.view.edge_drag = Some(EdgeDrag::Canvas { v0: self.view.canvas_v }),
            (Which::Canvas, HandleInput::Drag(d)) => {
                if let Some(EdgeDrag::Canvas { v0 }) = self.view.edge_drag {
                    self.set_canvas_v(v0 * (-d.y / CANVAS_V_PX).exp());
                }
            }
            (Which::Canvas, HandleInput::Release) => {
                self.view.edge_drag = None;
                self.save_zoom();
            }
            (Which::Canvas, HandleInput::Reset) => {
                self.view.edge_drag = None;
                self.set_canvas_v(1.0);
                self.save_zoom();
            }
            (_, HandleInput::Press) => {
                self.end_glide();
                self.view.edge_settle = None;
                let total = self.studio.total_ticks();
                let block = self.view.block(total);
                let side = if which == Which::Left { Side::Left } else { Side::Right };
                // In the room right of what is kept for the canvas' panel (see `View::reserve`).
                let block = crate::model::viewport::Block { left: block.left - self.view.reserve(), ..block };
                self.view.edge_drag = Some(EdgeDrag::Time(edge_zoom::grab(side, self.view.vp, block, self.total_beats(), self.view.avail())));
                self.view.edge_pin = Some(block.left);
            }
            (_, HandleInput::Drag(d)) => {
                if let Some(EdgeDrag::Time(g)) = self.view.edge_drag {
                    let p = edge_zoom::drag(&g, d.x, self.total_beats(), self.view.avail());
                    self.view.vp = p.vp;
                    self.view.edge_pin = Some(p.left);
                }
            }
            (_, HandleInput::Release) => self.edge_let_go(),
            (_, HandleInput::Reset) => {
                self.edge_let_go();
                self.fit_across();
            }
        }
    }

    /// Whichever handle is held let go as its release would (see `quick_tool`).
    pub(super) fn edge_end(&mut self) {
        match self.view.edge_drag {
            Some(EdgeDrag::Canvas { .. }) => {
                self.view.edge_drag = None;
                self.save_zoom();
            }
            Some(EdgeDrag::Time(_)) => self.edge_let_go(),
            None => {}
        }
    }

    /// A time handle let go: the block glides back to its place, the zoom is kept.
    fn edge_let_go(&mut self) {
        self.view.edge_drag = None;
        let Some(_) = self.view.edge_pin else { return };
        let from = self.view.block(self.studio.total_ticks()).left;
        self.view.edge_pin = None;
        let to = self.view.block(self.studio.total_ticks()).left;
        self.view.edge_settle = ((to - from).abs() >= 0.5).then(|| (from, Instant::now()));
        self.save_zoom();
    }

    /// The glide back ends (from the app's tick).
    pub(super) fn edge_tick(&mut self) {
        if self.view.edge_settle.is_some_and(|(_, since)| settled(since.elapsed()) >= 1.0) {
            self.view.edge_settle = None;
        }
    }

    /// The whole arrangement across, as "fit" does (the heights left alone).
    fn fit_across(&mut self) {
        let total = self.studio.total_ticks();
        let beats = total as f32 / self.studio.ticks_per_beat().max(1) as f32;
        let room = crate::model::viewport::grid_room(self.view.avail()) - 8.0;
        if beats > 0.0 && room > 0.0 {
            let (ppb, _) = super::zoom::clamp(room / beats, 1.0);
            self.end_glide();
            self.glide_to(Viewport { px_per_beat: ppb, scroll_x: 0.0 });
        }
    }

    /// The canvas' own factor `v`, keeping the degree at the canvas' vertical middle there.
    pub(super) fn set_canvas_v(&mut self, v: f32) {
        let h = self.view.roll_size.height;
        let mid = RULER_H + (h - RULER_H).max(0.0) / 2.0;
        let d = self.canvas_view().d_at(mid);
        self.view.canvas_v = clamp_canvas_v(v);
        if h > RULER_H {
            self.view.canvas_row_h = self.canvas_row_h_now();
            let cv = self.canvas_view();
            self.view.canvas_scroll_y = (self.view.canvas_scroll_y + cv.y_of(d) - mid).clamp(0.0, cv.max_scroll_y(h));
        }
    }

    /// The handles over the editors' column (`block` wide, the canvas from `top`, `h` tall, the
    /// lanes `lanes_h` under it). Always the four of them, the low one hidden where it has no
    /// place, so the column keeps its shape.
    /// The selected shapes' box handles (see `model::transform::box_handles`) in the editors'
    /// stack's points, the canvas `top` down it; none without a selection.
    fn box_handle_spots(&self, top: f32) -> Vec<(f32, f32)> {
        let v = self.canvas_view();
        let Some(r) = v.sel_rect(&self.canvas.shapes, &self.view.shape_sel) else { return Vec::new() };
        crate::model::transform::box_handles(&r, f64::from(crate::model::canvas::KNOB_TOP))
            .into_iter()
            .map(|(_, (x, y))| (x as f32, y as f32 + top))
            .collect()
    }

    pub(super) fn edge_layer(&self, block: Block, top: f32, h: f32, lanes_h: f32) -> Element<'_, Message> {
        let mut s = spots(block, top, h, lanes_h);
        // A selected shape's box handles drawn where an edge handle is (over the gutter or the
        // tail): theirs, the edge handle steps aside while they are there.
        let boxes = self.box_handle_spots(top);
        let clear = |at: (f32, f32), lie: Lie| {
            let (hw, hh) = lie.size();
            boxes.iter().all(|p| (p.0 - at.0).abs() > hw / 2.0 + BOX_CLEAR || (p.1 - at.1).abs() > hh / 2.0 + BOX_CLEAR)
        };
        let left = clear(s.left, Lie::Upright).then_some(s.left);
        let canvas = clear(s.canvas, Lie::Lying).then_some(s.canvas);
        let right = clear(s.right, Lie::Upright).then_some(s.right);
        s.right_low = s.right_low.filter(|at| clear(*at, Lie::Upright));
        let held = |w: Which| match (self.view.edge_drag, w) {
            (Some(EdgeDrag::Canvas { .. }), Which::Canvas) => true,
            (Some(EdgeDrag::Time(g)), Which::Left) => g.side == Side::Left,
            (Some(EdgeDrag::Time(g)), Which::Right | Which::RightLow) => g.side == Side::Right,
            _ => false,
        };
        let one = |w: Which, at: Option<(f32, f32)>, lie: Lie, tip: &'static str, place: tooltip::Position| -> Element<'_, Message> {
            let (cx, cy) = at.unwrap_or((0.0, 0.0));
            let (hw, hh) = lie.size();
            let lean = match w {
                Which::Left => LEFT_LEAN,
                Which::Canvas => CANVAS_LEAN,
                _ => 0.0,
            };
            let handle = edge_handle::view(lie, at.is_some(), held(w), lean).map(move |i| Message::Edge(EdgeMsg(w, i)));
            let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            let e = tooltip(handle, tip, place).gap(4);
            pin(e).x(cx - hw / 2.0).y(cy - hh / 2.0).into()
        };
        use tooltip::Position::{Left, Right};
        stack![
            one(Which::Left, left, Lie::Upright, "drag: zoom time · double-click: fit", Right),
            one(Which::Canvas, canvas, Lie::Lying, "drag: zoom the canvas up and down · double-click: reset", Right),
            one(Which::Right, right, Lie::Upright, "drag: zoom time · double-click: fit", Left),
            one(Which::RightLow, s.right_low, Lie::Upright, "drag: zoom time · double-click: fit", Left),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

#[cfg(test)]
mod tests;
