//! The arrangement's drag and zoom handles: small pairs of thin lines in its margins (see
//! `ui::edge_handle`), view settings like the zoom corner's sliders (kept with the zoom in the
//! tangents file, never undo steps; look controls, not bound ones).
//!
//! - **‖ left and right of the grid** (level with each other, low on the canvas; the right one
//!   again lower, beside the lanes under the canvas, for reach): dragging one moves that edge of the arrangement
//!   across the screen while the other edge stays where it is: a zoom in time, one to one with
//!   the pointer, anchored at the far edge (see `model::edge_zoom`; every lane follows, they share
//!   the zoom). While held, an arrangement that fits keeps its left edge where the drag put it
//!   instead of centring; let go, it glides back to its place ([`SETTLE`]). Double-click: fit
//!   across (as "fit" does, the heights left alone).
//!   The left one, like the = below, sits on the track headers' fold chevrons' axis
//!   (`theme::CHEVRON_X` from the canvas' left), as the roll's buttons and the canvas list's
//!   mute do.
//! - **= left of the canvas**, over the ‖, both a little above the instruments' list with its
//!   rec button (see `canvas_list`; where a short canvas has no room over it for both the ‖ gives way,
//!   the right one doing the same; then the =): dragging it up zooms the canvas in (taller line
//!   spacing), down out, as the vertical slider in the corner does, but for the canvas alone: its
//!   own factor on top of the slider's (`View::canvas_v`), the drums' and piano roll lanes' rows
//!   untouched. The degree at the canvas' vertical middle stays there. Double-click: back to 1.
//!
//! Resting the pointer on a handle asks nothing of the app (its brightness is the widget's own).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::edge_zoom::{self, Grab, Side};
use crate::model::notes::RULER_H;
use crate::model::viewport::{Block, TAIL, Viewport};
use crate::ui::edge_handle::{self, HandleInput, Lie};
use crate::ui::piano_roll::folding_buttons;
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
/// The left handles (the ‖ and the =): centred, lines and hit areas, on the chevrons' axis.
const LEFT_X: f32 = theme::CHEVRON_X;
/// Between the left handles, and between them and the list (its rec button) under them.
const LEFT_GAP: f32 = 4.0;
pub const LIST_GAP: f32 = 8.0;
/// The room the bar buttons keep over their label's middle, and under their toggle's (its half
/// and a little).
const LABEL_CLEAR: f32 = 9.0;
const TOGGLE_CLEAR: f32 = 17.0;
/// How far round an edge handle's hit area a selected shape's box handle sends it aside.
const BOX_CLEAR: f32 = 10.0;

/// The id of a handle's box (what the window's geometry test measures).
pub fn handle_id(w: Which) -> &'static str {
    match w {
        Which::Left => "edge.left",
        Which::Right => "edge.right",
        Which::RightLow => "edge.right-low",
        Which::Canvas => "edge.canvas",
    }
}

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
/// none for a handle with no place (the low one with no lanes under the canvas, a left one with no
/// room over the list).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    pub left: Option<(f32, f32)>,
    pub right: (f32, f32),
    pub right_low: Option<(f32, f32)>,
    pub canvas: Option<(f32, f32)>,
}

/// The handles' centres for a canvas from `top` `h` tall in a block `block`, the lanes under it
/// `lanes_h` tall, the instruments' list reaching `list_h` up from its lower edge: on the left the
/// ‖ just over the list and the = over it; the right ‖ level with the left one (the bar buttons
/// step aside for it, see [`bars_shift`]; where they cannot, it does), the low one beside the
/// middle of the lanes.
pub fn spots(block: Block, top: f32, h: f32, lanes_h: f32, list_h: f32) -> Spots {
    let half = edge_handle::HIT_H / 2.0;
    let right_x = block.unit() + TAIL / 2.0;
    // The left ones, from the list up.
    let lying = edge_handle::HIT_W / 2.0;
    let foot = top + h - list_h - LIST_GAP;
    let upright = top + upright_y(h, list_h);
    let over = upright - half - LEFT_GAP - lying;
    let both = over - lying >= top;
    let left = both.then_some((LEFT_X, upright));
    // (Alone, the = is in the ‖'s place.)
    let low = if both { over } else { foot - lying };
    let canvas = (low - lying >= top).then_some((LEFT_X, low));
    let size = Size::new(block.width(), h);
    let (label, toggle, _) = folding_buttons(size, bars_shift(size, list_h));
    // (In a short canvas the toggle is over its label.)
    let (over, under) = clear_of(label.y, toggle.y);
    let (over, under) = (top + over, top + under);
    let right_y = beside(upright.max(top + half), (over, under), (top + half, top + h - half));
    let right_low = (lanes_h >= edge_handle::HIT_H + 12.0).then(|| (right_x, top + h + lanes_h / 2.0));
    Spots { left, right: (right_x, right_y), right_low, canvas }
}

/// The left ‖'s middle from the canvas' top: just over the list.
fn upright_y(h: f32, list_h: f32) -> f32 {
    h - list_h - LIST_GAP - edge_handle::HIT_H / 2.0
}

/// A ‖'s middle at the lowest over the bar buttons' label and toggle, and at the highest under them.
fn clear_of(label: f32, toggle: f32) -> (f32, f32) {
    let half = edge_handle::HIT_H / 2.0;
    ((label - LABEL_CLEAR).min(toggle - TOGGLE_CLEAR) - half, (label + LABEL_CLEAR).max(toggle + TOGGLE_CLEAR) + half)
}

/// How far down (up: less than 0) the bar buttons of a canvas `size` large move from the middle of
/// its tail, so that the right ‖ can be level with the left one over a list `list_h` high: as
/// little as clears it, none where all of them would not stay on the canvas.
pub fn bars_shift(size: Size, list_h: f32) -> f32 {
    let (label, toggle, six) = folding_buttons(size, 0.0);
    let y = upright_y(size.height, list_h);
    let (over, under) = clear_of(label.y, toggle.y);
    if y <= over || y >= under || y < edge_handle::HIT_H / 2.0 {
        return 0.0;
    }
    let ys = || six.iter().map(|b| b.1.y).chain([toggle.y]);
    let first = ys().fold(label.y - LABEL_CLEAR, |m, y| m.min(y - TOGGLE_CLEAR));
    let last = ys().fold(0.0, |m, y| f32::max(m, y + TOGGLE_CLEAR));
    let fits = |by: &f32| first + by >= RULER_H && last + by <= size.height;
    [y - under, y - over].into_iter().filter(fits).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0)
}

/// `y`, or where that is between `over` and `under` the nearer of the two that is within `room`
/// (neither: `under`, kept in it).
fn beside(y: f32, (over, under): (f32, f32), room: (f32, f32)) -> f32 {
    if y <= over || y >= under {
        return y;
    }
    match (over >= room.0, under <= room.1) {
        (true, false) => over,
        (true, true) if y - over < under - y => over,
        _ => under.min(room.1),
    }
}

impl Tangents {
    /// How far the canvas' bar buttons step aside now (see [`bars_shift`]).
    pub(super) fn bars_shift(&self) -> f32 {
        bars_shift(self.view.roll_size, self.canvas_list_h())
    }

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
        let room = crate::model::viewport::grid_room(self.view.avail()) - crate::model::viewport::AIR;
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
        let mut s = spots(block, top, h, lanes_h, self.canvas_list_h());
        // (The canvas' automation lane is between it and the tracks.)
        s.right_low = s.right_low.map(|p| (p.0, p.1 + self.canvas_lane_h()));
        // A selected shape's box handles drawn where an edge handle is (over the gutter or the
        // tail): theirs, the edge handle steps aside while they are there.
        let boxes = self.box_handle_spots(top);
        let clear = |at: (f32, f32), lie: Lie| {
            let (hw, hh) = lie.size();
            boxes.iter().all(|p| (p.0 - at.0).abs() > hw / 2.0 + BOX_CLEAR || (p.1 - at.1).abs() > hh / 2.0 + BOX_CLEAR)
        };
        let left = s.left.filter(|at| clear(*at, Lie::Upright));
        let canvas = s.canvas.filter(|at| clear(*at, Lie::Lying));
        // (The bar buttons, shown over it, too.)
        let size = Size::new(block.width(), h);
        let six = folding_buttons(size, bars_shift(size, self.canvas_list_h())).2;
        let reach = edge_handle::HIT_H / 2.0 + TOGGLE_CLEAR;
        let covered = self.view.bars_open && six.iter().any(|(_, c)| (top + c.y - s.right.1).abs() < reach);
        let right = (clear(s.right, Lie::Upright) && !covered).then_some(s.right);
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
            let handle = edge_handle::view(lie, at.is_some(), held(w)).map(move |i| Message::Edge(EdgeMsg(w, i)));
            let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            let e = container(tooltip(handle, tip, place).gap(4)).id(iced::advanced::widget::Id::new(handle_id(w)));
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
