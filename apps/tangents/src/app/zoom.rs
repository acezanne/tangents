//! The arrangement's zoom, and its corner controls.
//!
//! Across, one zoom for every lane (the shared `Viewport`: points per beat). Up and down, one
//! factor (`View::v_zoom`) for the canvas' line spacing, the piano roll's rows and the drum
//! rows. Both are view settings: kept in the tangents file, never undo steps.
//!
//! In the bottom-left corner: the bug's button (see `bug`; its slider over it while the bug is
//! out), a vertical slider (vertical zoom) over "fit", and beside "fit" a horizontal slider
//! (horizontal zoom), then the button of the picture behind the window. Where the arrangement's
//! left margin (its tracks' names, their automation's chevrons) would run into that row the corner
//! is compact: the horizontal slider shorter and in the corner itself, "fit" and the picture's
//! button one over the other beside the vertical slider (see [`corner_spots`], [`compact`]). The sliders run on a log
//! scale, so each step looks alike. Horizontal zoom keeps the playhead where it is when it is in
//! view, else the middle of the view; vertical zoom keeps the middle of the canvas or piano roll.
//! The gestures (cmd/ctrl + scroll, alt + / −, shift alt + / − up and down) change the same values, so the sliders follow
//! them. "Fit" shows the whole arrangement across, and up and down the pitches in use on the
//! editor shown; it leaves the drum and audio tracks' heights as they are (the drum rows keep
//! the factor the slider last set, `View::drum_v`).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::canvas::row_h_for;
use crate::model::drums::ROW_H;
use crate::model::notes::{NoteKey, RULER_H, initial_range};
use crate::model::project::Visual;
use crate::model::project::Zoom;
use crate::model::viewport::{AIR, GUTTER, LEAST_PX_PER_BEAT, MAX_PX_PER_BEAT, Viewport, floor_of, grid_room};
use crate::model::zoom_glide::{DIRECT_PX, Glide, TAUS, TAUS_PX, beat_at, limit, wheel_ln};
use crate::state::Editor;
use crate::ui::icons::Icon;
use crate::ui::menu;
use crate::ui::theme;
use iced::widget::{button, column, container, pin, slider, space, stack, text, vertical_slider};
use iced::{Alignment, Element, Length, Rectangle};
use std::time::Instant;

/// The corner's gaps, and the picture's button's from the horizontal slider.
const CORNER_GAP: f32 = 10.0;
const SWITCH_GAP: f32 = 26.0;
/// The corner's left edge in the window (the rail's buttons').
const CORNER_X: f32 = theme::OUTER + 6.0;
/// The upright slider's width, and the flat one's height.
const V_SLIDER_W: f32 = 12.0;
const H_SLIDER_H: f32 = 16.0;
/// The corner's row's width with room for it.
const ROOMY_W: f32 = theme::RAIL_BUTTON + CORNER_GAP + H_SLIDER_W + SWITCH_GAP + theme::ZOOM_ROW_H;
/// Compact: the flat slider's length at the least and at the most, and the middle of the two
/// buttons at the most.
const SHORT_LEAST: f32 = 40.0;
const SHORT_MOST: f32 = 82.0;
const STACK_X: f32 = 61.0;
/// In a window less high than this the strips beside the tools reach down to the buttons (see
/// `tools`; the wave's the furthest): these are side by side then, low over the flat slider.
const SHORT_WINDOW: f32 = 700.0;
/// There "fit"'s width, and its left edge.
const LOW_FIT: (f32, f32) = (26.0, 27.0);
/// Where the margin's first things (a drum row's mute) are, from the editors' left edge; how clear
/// of them the corner stays; and how much more room it takes to spread out again (so it does not
/// flicker where the room is just enough).
const MARGIN_IN: f32 = 5.0;
const CORNER_CLEAR: f32 = 4.0;
const SPREAD: f32 = 12.0;

/// The vertical factor's range.
pub const V_MIN: f32 = 0.5;
pub const V_MAX: f32 = 3.0;
/// The piano roll's row height at factor 1.
pub const ROLL_ROW_H: f32 = 18.0;
/// The sliders' travel.
const H_SLIDER_W: f32 = 88.0;
pub(super) const V_SLIDER_H: f32 = 72.0;
/// The corner's controls' ids (what the window's geometry tests measure).
const UP_ID: &str = "corner.up";
const FIT_ID: &str = "corner.fit";
const ACROSS_ID: &str = "corner.across";
const PICTURE_ID: &str = "corner.picture";

/// The corner's controls' places (from its left edge and the upright slider's top).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerSpots {
    pub up: Rectangle,
    pub fit: Rectangle,
    pub across: Rectangle,
    pub picture: Rectangle,
}

/// Where the corner's controls go: with room, or (`right`: how far right they may reach) compact;
/// `low`: the buttons side by side, if they fit so.
pub fn corner_spots(right: Option<f32>, low: bool) -> CornerSpots {
    let at = |x: f32, y: f32, width: f32, height: f32| Rectangle { x, y, width, height };
    let side = theme::ZOOM_ROW_H;
    let row = V_SLIDER_H + CORNER_GAP;
    let across_y = row + (side - H_SLIDER_H) / 2.0;
    let up = at((theme::RAIL_BUTTON - V_SLIDER_W) / 2.0, 0.0, V_SLIDER_W, V_SLIDER_H);
    let Some(right) = right else {
        let x = theme::RAIL_BUTTON + CORNER_GAP;
        return CornerSpots {
            up,
            fit: at(0.0, row, theme::RAIL_BUTTON, side),
            across: at(x, across_y, H_SLIDER_W, H_SLIDER_H),
            picture: at(x + H_SLIDER_W + SWITCH_GAP, row, side, side),
        };
    };
    let short = at(up.x, across_y, (right - up.x).clamp(SHORT_LEAST, SHORT_MOST), H_SLIDER_H);
    let (w, x) = LOW_FIT;
    if low && x + w + 2.0 + side <= right {
        let y = across_y - side - 2.0;
        return CornerSpots { up, fit: at(x, y, w, side), across: short, picture: at(x + w + 2.0, y, side, side) };
    }
    let x = (right - side / 2.0).min(STACK_X) - side / 2.0;
    CornerSpots {
        up,
        fit: at(x + (side - theme::RAIL_BUTTON) / 2.0, 0.0, theme::RAIL_BUTTON, side),
        across: short,
        picture: at(x, V_SLIDER_H - side, side, side),
    }
}

/// Whether the corner is compact, the editors' left edge at `editors` in the window: where the
/// margin's things would run into its row; `was` compact it spreads out with a little more room.
pub fn compact(editors: f32, was: bool) -> bool {
    editors + MARGIN_IN < CORNER_X + ROOMY_W + CORNER_CLEAR + if was { SPREAD } else { 0.0 }
}

/// `h` and `v` within their ranges (how far out `h` goes depends on the arrangement and the room:
/// see [`Tangents::h_floor`]).
pub fn clamp(h: f32, v: f32) -> (f32, f32) {
    let ok = |x: f32, d: f32| if x.is_finite() { x } else { d };
    (ok(h, crate::model::viewport::DEFAULT_PX_PER_BEAT).clamp(LEAST_PX_PER_BEAT, MAX_PX_PER_BEAT), ok(v, 1.0).clamp(V_MIN, V_MAX))
}

pub fn roll_row_h(v: f32) -> f32 {
    (ROLL_ROW_H * v).clamp(8.0, 48.0)
}

pub fn drum_row_h(v: f32) -> f32 {
    (ROW_H * v).clamp(10.0, 40.0)
}

/// The canvas' line spacing in an editor `view_h` tall with `degrees` a scale.
pub fn canvas_row_h(view_h: f32, degrees: i64, v: f32) -> f32 {
    (row_h_for(view_h, degrees) * v).clamp(3.0, 64.0)
}

/// A value on a log scale from `lo` to `hi` as a slider position 0 to 1, and back.
fn pos(x: f32, lo: f32, hi: f32) -> f32 {
    ((x / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

fn at(t: f32, lo: f32, hi: f32) -> f32 {
    lo * (hi / lo).powf(t.clamp(0.0, 1.0))
}

impl Tangents {
    /// The drum rows' height: the vertical factor's as the slider or a gesture last set it
    /// ("fit" leaves the drums as they are).
    pub(super) fn drum_row_h(&self) -> f32 {
        drum_row_h(self.view.drum_v)
    }

    /// The canvas' line spacing at the editor's height now.
    pub(super) fn canvas_row_h_now(&self) -> f32 {
        canvas_row_h(self.view.roll_size.height, self.scale_map().len(), self.view.v_zoom * self.view.canvas_v)
    }

    /// The widest zoom out across: the whole arrangement shows (see `viewport::floor`).
    fn h_floor(&self) -> f32 {
        floor_of(self.studio.total_ticks(), self.view.avail())
    }

    pub(super) fn zoom_msg(&mut self, m: &Message) {
        match m {
            Message::ZoomH(t) => self.set_h_zoom(at(*t, self.h_floor(), MAX_PX_PER_BEAT)),
            Message::ZoomV(t) => self.set_v_zoom(at(*t, V_MIN, V_MAX)),
            Message::ZoomVBy(f) => self.set_v_zoom(self.view.v_zoom * f),
            Message::ZoomFit => self.fit_zoom(),
            _ => {}
        }
    }

    /// The zoom wheel (cmd/ctrl + scroll) at `x` (the editor block's coordinates): `dy` as the
    /// editors give it. A mouse's notches, and precise scrolling in steps of more than
    /// `DIRECT_PX` points (a smooth-scrolling wheel's bursts), move the target and the zoom
    /// glides there (see `model::zoom_glide`); a trackpad's small steps zoom at once, one to one
    /// (a glide under way keeps what it had left). The time under the pointer stays there either way; the anchor
    /// is taken again when the pointer has moved since the last notch.
    pub(super) fn zoom_wheel(&mut self, x: f32, dy: f32, lines: bool) {
        let (total, avail) = (self.studio.total_ticks(), self.view.avail());
        let vp = self.view.vp;
        let floor = floor_of(total, avail);
        let x = x.max(GUTTER);
        let ln = wheel_ln(dy, lines);
        let mut g = match self.view.glide {
            Some(g) if (g.x - x).abs() < 0.5 => g,
            Some(g) => Glide { x, beat: beat_at(vp, x), ..g },
            None => Glide::new(vp, vp.px_per_beat, x, Instant::now()),
        };
        g.target = limit(f64::from(g.target) * ln.exp(), floor);
        // A notch, or precise scrolling in a step big enough to show (a smooth-scrolling
        // wheel's bursts): the zoom glides to the target.
        if lines || dy.abs() > DIRECT_PX {
            g.taus = if lines { TAUS } else { TAUS_PX };
            self.view.glide = Some(g);
            return;
        }
        // A trackpad's small steps: at once (a glide under way keeps what it had left, its
        // aim moved alike).
        let shown = limit(f64::from(vp.px_per_beat) * ln.exp(), floor);
        g.aim = limit(f64::from(g.aim) * ln.exp(), floor);
        self.view.vp = g.at(shown, total, avail);
        if self.view.glide.is_some() && shown != g.target {
            self.view.glide = Some(g);
        } else {
            self.view.glide = None;
            self.save_zoom();
        }
    }

    /// A frame of the glide (from the app's tick): the zoom shown eases on; once there, the
    /// glide ends (and with it the frame ticks) and the zoom is kept.
    pub(super) fn zoom_tick(&mut self, now: Instant) {
        self.edge_tick();
        let Some(g) = self.view.glide else { return };
        let dt = now.saturating_duration_since(g.last).as_secs_f64();
        let (vp, aim, done) = g.advance(self.view.vp, dt, self.studio.total_ticks(), self.view.avail());
        self.view.vp = vp;
        if done {
            self.view.glide = None;
            self.save_zoom();
        } else {
            self.view.glide = Some(Glide { last: now, aim, ..g });
        }
    }

    /// Whether a zoom glide is under way (the app ticks every frame while it is).
    pub(super) fn zoom_gliding(&self) -> bool {
        self.view.glide.is_some() || self.view.edge_settle.is_some()
    }

    /// The view was scrolled during a glide: the anchor keeps the beat now under it.
    pub(super) fn scroll_glide(&mut self) {
        if let Some(g) = &mut self.view.glide {
            g.beat = beat_at(self.view.vp, g.x);
        }
    }

    /// Stops a glide where it is (something set the view outright).
    pub(super) fn end_glide(&mut self) {
        if self.view.glide.take().is_some() {
            self.save_zoom();
        }
    }

    /// Glides to the view `to` (zoom and scroll together), or sets it at once when the zoom
    /// hardly changes.
    pub(super) fn glide_to(&mut self, to: Viewport) {
        let (total, avail) = (self.studio.total_ticks(), self.view.avail());
        let to = to.clamped(total, avail);
        match Glide::towards(self.view.vp, to, Instant::now()) {
            Some(g) => self.view.glide = Some(g),
            None => {
                self.view.glide = None;
                self.view.vp = to;
                self.save_zoom();
            }
        }
    }

    /// Lands a glide on its target at once (the offscreen look, tests).
    pub fn finish_glide(&mut self) {
        if let Some(g) = self.view.glide.take() {
            self.view.vp = g.at(g.target, self.studio.total_ticks(), self.view.avail());
            self.save_zoom();
        }
    }

    /// Points per beat `ppb`, about the playhead when it is in view, else the view's middle.
    pub(super) fn set_h_zoom(&mut self, ppb: f32) {
        self.end_glide();
        let total = self.studio.total_ticks();
        let grid_w = self.view.block(total).grid_w;
        let head = self.view.vp.x_of(self.head_ticks());
        let anchor = if (GUTTER..=GUTTER + grid_w).contains(&head) { head } else { GUTTER + grid_w / 2.0 };
        let (ppb, _) = clamp(ppb, 1.0);
        self.view.vp = self.view.vp.zoomed_at(anchor, ppb / self.view.vp.px_per_beat, total, self.view.avail());
        self.save_zoom();
    }

    /// The vertical factor `v`, keeping the middle of the canvas and of the piano roll where it is.
    pub(super) fn set_v_zoom(&mut self, v: f32) {
        let (_, v) = clamp(1.0, v);
        let h = self.view.roll_size.height;
        let mid = RULER_H + (h - RULER_H).max(0.0) / 2.0;
        // The canvas: the degree under the middle stays there.
        let d = self.canvas_view().d_at(mid);
        // The piano roll: the row under the middle stays there.
        let rows = (mid - RULER_H + self.view.scroll_y) / self.view.row_h;
        self.view.v_zoom = v;
        self.view.drum_v = v;
        self.view.row_h = roll_row_h(v);
        if h > RULER_H {
            self.view.canvas_row_h = self.canvas_row_h_now();
            let cv = self.canvas_view();
            self.view.canvas_scroll_y = (self.view.canvas_scroll_y + cv.y_of(d) - mid).clamp(0.0, cv.max_scroll_y(h));
            self.view.scroll_y = (rows * self.view.row_h - (mid - RULER_H)).clamp(0.0, self.view.roll().max_scroll_y(h));
        }
        self.save_zoom();
    }

    pub(super) fn save_zoom(&mut self) {
        let canvas = (self.view.canvas_v != 1.0).then_some(self.view.canvas_v);
        self.projects.set_zoom(Zoom { h: self.view.vp.px_per_beat, v: self.view.v_zoom, drums: Some(self.view.drum_v), canvas });
    }

    /// The whole arrangement across; up and down the largest factor that shows the pitches in
    /// use on the editor shown with the drum and audio tracks under it as they are (their
    /// heights are left alone).
    pub(super) fn fit_zoom(&mut self) {
        let total = self.studio.total_ticks();
        let beats = total as f32 / self.studio.ticks_per_beat().max(1) as f32;
        let room = grid_room(self.view.avail()) - AIR;
        if beats > 0.0 && room > 0.0 {
            let (ppb, _) = clamp(room / beats, 1.0);
            self.end_glide();
            self.glide_to(Viewport { px_per_beat: ppb, scroll_x: 0.0 });
        }
        let v = self.fitting_v();
        self.view.v_zoom = v;
        // "Fit" shows it all: the canvas' own factor (its = handle) back to none.
        self.view.canvas_v = 1.0;
        self.view.row_h = roll_row_h(v);
        // Centred on what is in use once the editor has its new height (see the resize).
        self.view.canvas_centre = true;
        self.view.needs_centre = true;
        let h = self.fitted_editor_h(v);
        if h > RULER_H {
            self.view.canvas_row_h = canvas_row_h(h, self.scale_map().len(), v);
            self.centre_on_use(h);
        }
        self.save_zoom();
    }

    /// The vertical factor "fit" picks (see [`Tangents::fit_zoom`]).
    pub(super) fn fitting_v(&self) -> f32 {
        let editors = self.editors_h.get();
        if editors <= 0.0 {
            return self.view.v_zoom;
        }
        let canvas = self.view.editor == Editor::Canvas;
        let n = self.scale_map().len();
        let span = if canvas {
            let (lo, hi) = self.degrees_in_use();
            (hi - lo).max(1.0) as f32
        } else {
            let (lo, hi) = self.pitches_in_use();
            f32::from(hi.saturating_sub(lo)) + 1.0
        };
        let mut v = V_MAX;
        while v > V_MIN {
            let h = self.fitted_editor_h(v);
            let drums_fit = h >= super::view::MIN_EDITOR_H;
            let editor_fits = if canvas {
                span * canvas_row_h(h, n, v) + 2.0 * crate::model::canvas::PAD + RULER_H <= h
            } else {
                span * roll_row_h(v) + RULER_H <= h
            };
            if drums_fit && editor_fits {
                return v;
            }
            v *= 0.97;
        }
        V_MIN
    }

    /// The canvas or piano roll's height at factor `v` with the drums as they are and all
    /// showing (the editors' column less the chord field, the lane, and the drums).
    fn fitted_editor_h(&self, v: f32) -> f32 {
        let mut fixed = self.chords_h() + self.canvas_lane_h();
        if self.view.editor != Editor::Canvas {
            fixed += crate::model::automation::HEADER_H + if self.view.lane_open { crate::model::automation::LANE_H } else { 0.0 };
        }
        let _ = v;
        self.editors_h.get() - fixed - self.lanes_h()
    }

    /// The canvas degrees the shapes and generated notes span (the root octave if none).
    fn degrees_in_use(&self) -> (f64, f64) {
        let n = self.scale_map().len() as f64;
        let marks = self.generated_marks();
        self.canvas
            .shapes
            .iter()
            .filter_map(crate::model::shapes::Shape::bounds)
            .map(|(_, _, lo, hi)| (lo, hi))
            .chain(marks.iter().map(|m| (m.degree, m.degree)))
            .fold(None, |acc: Option<(f64, f64)>, (lo, hi)| Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi)))))
            .unwrap_or((-0.25 * n, 1.25 * n))
    }

    /// The piano roll's pitches in use (drawn, rendered and generated notes).
    fn pitches_in_use(&self) -> (u8, u8) {
        let generated = self.shown_generated(self.studio.synth);
        let all: Vec<NoteKey> = self
            .notes
            .iter()
            .chain(&self.ghosts)
            .copied()
            .chain(generated.iter().map(|g| NoteKey { pitch: g.pitch, start: g.start, length: g.length }))
            .collect();
        initial_range(&all)
    }

    /// Centres the canvas and the piano roll, `h` tall, on what is in use.
    fn centre_on_use(&mut self, h: f32) {
        let (lo, hi) = self.degrees_in_use();
        self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        let (lo, hi) = self.pitches_in_use();
        self.view.scroll_y = self.view.roll().centred_on(lo, hi, h);
    }

    /// After a message (`zoomed`: the horizontal slider's): the corner's layout for where the
    /// editors are now. Not while that slider is held: it would go from under the pointer.
    pub(super) fn corner_follow(&mut self, zoomed: bool) {
        self.view.corner_held = zoomed || (self.view.corner_held && self.nav.held);
        if !self.view.corner_held && self.view.avail_w > 0.0 {
            self.view.corner_compact = compact(self.canvas_origin().0, self.view.corner_compact);
        }
    }

    /// The corner's controls' places now. Compact they are laid out for the furthest left the
    /// editors go in this window, so they stay put while the arrangement is zoomed.
    pub(super) fn corner_now(&self) -> CornerSpots {
        let editors = theme::OUTER + theme::RAIL_W + theme::GAP + self.view.reserve();
        corner_spots(self.view.corner_compact.then_some(editors + MARGIN_IN - CORNER_CLEAR - CORNER_X), self.view.window_h < SHORT_WINDOW)
    }

    /// The bottom-left corner: the zooms, "fit" and the picture's button (see the module notes).
    pub(super) fn zoom_corner(&self) -> Element<'_, Message> {
        let tip = |e: Element<'static, Message>, t: &'static str| -> Element<'static, Message> {
            iced::widget::tooltip(
                e,
                container(text(t).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Top,
            )
            .gap(4)
            .into()
        };
        let v = vertical_slider(0.0..=1.0, pos(self.view.v_zoom, V_MIN, V_MAX), Message::ZoomV)
            .step(0.001_f32)
            .height(V_SLIDER_H)
            .width(V_SLIDER_W)
            .style(theme::zoom_slider);
        let at = self.corner_now();
        let h = slider(0.0..=1.0, pos(self.view.vp.px_per_beat, self.h_floor(), MAX_PX_PER_BEAT), Message::ZoomH)
            .step(0.001_f32)
            .width(at.across.width)
            .height(H_SLIDER_H)
            .style(theme::zoom_slider);
        let fit = button(text("fit").type_size(theme::CAPTION)).padding([2, 8]).style(theme::pill).on_press(Message::ZoomFit);
        let style = self.spectrum.style;
        let glyph = match style {
            Visual::Spectrum | Visual::Off => Icon::Spectrum,
            Visual::Scope => Icon::Scope,
            Visual::Drift => Icon::Drift,
        };
        let switch = menu::icon_button(glyph, theme::ZOOM_ROW_H - 14.0, Some(Message::NextVisual), style != Visual::Off);
        let switch_tip = match style {
            Visual::Off => format!("background off · click: {}", style.next().name()),
            _ => format!("background: {} · click: {}", style.name(), style.next().name()),
        };
        let switch = iced::widget::tooltip(
            switch,
            container(text(switch_tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Top,
        )
        .gap(4);
        // The same layers in both layouts (the tree keeps its shape).
        let put = |e: Element<'static, Message>, r: Rectangle, id: &'static str| pin(container(e).center_x(r.width).center_y(r.height).id(id)).x(r.x).y(r.y);
        let zooms = stack![
            put(tip(v.into(), "zoom up and down"), at.up, UP_ID),
            put(tip(fit.into(), "fit the arrangement"), at.fit, FIT_ID),
            put(tip(h.into(), "zoom across  ⌘ + / −"), at.across, ACROSS_ID),
            put(switch.into(), at.picture, PICTURE_ID),
        ]
        .width(ROOMY_W)
        .height(V_SLIDER_H + CORNER_GAP + theme::ZOOM_ROW_H);
        let bug = container(tip(self.bug_button(), if self.bug.out { "put the bug away" } else { "the bug" })).center_x(theme::RAIL_BUTTON);
        // The slot is always there (the tree keeps its shape), empty while the bug is away.
        let dance: Element<'_, Message> = match self.bug_slider() {
            Some(s) => container(tip(s, "how much it dances")).center_x(theme::RAIL_BUTTON).padding(iced::Padding::ZERO.bottom(super::bug::SLIDER_GAP)).into(),
            None => space().width(0).height(0).into(),
        };
        let bug = column![dance, bug];
        column![bug, zooms].spacing(CORNER_GAP).align_x(Alignment::Start).width(Length::Shrink).into()
    }
}

#[cfg(test)]
mod tests {
    use super::{V_MAX, V_MIN, at, canvas_row_h, drum_row_h, pos, roll_row_h};
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::viewport::{MAX_PX_PER_BEAT, MIN_PX_PER_BEAT};

    #[test]
    fn slider_positions_run_on_a_log_scale_and_back() {
        for x in [MIN_PX_PER_BEAT, 128.0, MAX_PX_PER_BEAT] {
            assert!((at(pos(x, MIN_PX_PER_BEAT, MAX_PX_PER_BEAT), MIN_PX_PER_BEAT, MAX_PX_PER_BEAT) - x).abs() < 0.01);
        }
        assert!((pos(1.0, V_MIN, V_MAX) - (2.0f32.ln() / 6.0f32.ln())).abs() < 1e-5);
        assert_eq!(at(-1.0, V_MIN, V_MAX), V_MIN);
        assert_eq!(at(2.0, V_MIN, V_MAX), V_MAX);
        assert_eq!(drum_row_h(1.0), crate::model::drums::ROW_H);
        assert_eq!(roll_row_h(1.0), 18.0);
        assert_eq!((drum_row_h(0.1), drum_row_h(9.0)), (10.0, 40.0), "clamped");
        assert!(canvas_row_h(400.0, 7, 2.0) > canvas_row_h(400.0, 7, 1.0));
    }

    #[test]
    fn the_sliders_zoom_within_limits_and_are_kept_but_not_undone() {
        let mut a = app();
        let _ = a.update(Message::ZoomH(1.0));
        assert_eq!(a.view.vp.px_per_beat, MAX_PX_PER_BEAT);
        let _ = a.update(Message::ZoomH(0.0));
        assert_eq!(a.view.vp.px_per_beat, MIN_PX_PER_BEAT);
        let _ = a.update(Message::ZoomV(1.0));
        assert_eq!(a.view.v_zoom, V_MAX);
        assert_eq!(a.view.row_h, roll_row_h(V_MAX));
        assert_eq!(a.drum_row_h(), drum_row_h(V_MAX));
        let _ = a.update(Message::ZoomV(0.0));
        assert_eq!(a.view.v_zoom, V_MIN);
        assert_eq!(a.projects.meta.zoom, Some(crate::model::project::Zoom { h: MIN_PX_PER_BEAT, v: V_MIN, drums: Some(V_MIN), canvas: None }), "kept in the tangents file");
        assert!(!a.studio.engine.can_undo(), "not an undo step");
        // The gesture moves the same zoom the slider shows.
        let _ = a.update(Message::Zoom(1.25));
        assert!((a.view.vp.px_per_beat - MIN_PX_PER_BEAT * 1.25).abs() < 0.01);
        let _ = a.update(Message::ZoomVBy(1.25));
        assert!((a.view.v_zoom - V_MIN * 1.25).abs() < 1e-4 && a.view.drum_v == a.view.v_zoom, "up and down: the roll, the canvas and the drums");
        let _ = a.update(Message::ZoomVBy(0.1));
        assert_eq!(a.view.v_zoom, V_MIN, "not past its limit");
        // Reopened at that zoom, not fitted.
        let v = crate::state::View::default().with_zoom(a.projects.meta.zoom);
        assert_eq!((v.vp.px_per_beat, v.v_zoom, v.needs_fit), (MIN_PX_PER_BEAT * 1.25, V_MIN, false), "the gesture's zoom is kept too");
        let wild = crate::state::View::default().with_zoom(Some(crate::model::project::Zoom { h: f32::NAN, v: 99.0, drums: None, canvas: None }));
        assert_eq!((wild.vp.px_per_beat, wild.v_zoom), (crate::model::viewport::DEFAULT_PX_PER_BEAT, V_MAX));
    }

    #[test]
    fn fit_and_the_sliders_end_show_the_whole_of_any_arrangement() {
        for width in [960.0, 1440.0] {
            for bars in [1, 16, 64, 999] {
                let mut a = app();
                a.view.avail_w = width;
                a.studio.action("bars", |s, k| s.set_bars(k, bars)).unwrap();
                let _ = a.update(Message::Tick(std::time::Instant::now()));
                for m in [Message::ZoomFit, Message::ZoomH(0.0)] {
                    let _ = a.update(Message::ZoomH(0.6));
                    let _ = a.update(m);
                    a.finish_glide();
                    let (total, avail, vp) = (a.studio.total_ticks(), a.view.avail(), a.view.vp);
                    let grid = a.view.block(total).grid_w;
                    assert!(!vp.scrolls(total, avail) && vp.x_of(total) <= crate::model::viewport::GUTTER + grid + 0.5, "{bars} bars in {width}: {vp:?}");
                }
                // The wheel gets there too.
                let _ = a.update(Message::ZoomH(0.5));
                notch(&mut a, 400.0, -400.0, true);
                a.finish_glide();
                assert!(!a.view.vp.scrolls(a.studio.total_ticks(), a.view.avail()));
            }
        }
    }

    #[test]
    fn vertical_zoom_keeps_the_middle_of_the_piano_roll() {
        let mut a = app();
        let h = a.view.roll_size.height;
        let mid = crate::model::notes::RULER_H + (h - crate::model::notes::RULER_H) / 2.0;
        let before = a.view.roll().pitch_at(mid);
        let _ = a.update(Message::ZoomV(0.8));
        assert_eq!(a.view.roll().pitch_at(mid), before);
    }

    #[test]
    fn fit_leaves_the_drum_rows_as_they_are() {
        let mut a = app();
        a.editors_h.set(900.0);
        for z in [0.1, 0.9] {
            let _ = a.update(Message::ZoomV(z));
            let rows = a.drum_row_h();
            let _ = a.update(Message::ZoomFit);
            assert_eq!(a.drum_row_h(), rows, "fit changes the editor above, not the drums");
            assert_eq!(a.projects.meta.zoom.and_then(|z| z.drums), Some(at(z, V_MIN, V_MAX)), "kept");
            // Reopened: the same.
            let v = crate::state::View::default().with_zoom(a.projects.meta.zoom);
            assert_eq!(v.drum_v, at(z, V_MIN, V_MAX));
        }
        // An older file (one factor): the drums follow it.
        let old = crate::state::View::default().with_zoom(Some(crate::model::project::Zoom { h: 100.0, v: 2.0, drums: None, canvas: None }));
        assert_eq!(old.drum_v, 2.0);
    }

    #[test]
    fn fit_shows_the_whole_arrangement_and_every_drum_row() {
        let mut a = app();
        // (620: the chord row is ten points taller since its blocks; 676: the events lane over
        // it, see `events`.)
        // (And the drums' automation strip, folded.)
        let h = 620.0 + a.events_h() + crate::app::auto_strip::FOLD_H;
        a.editors_h.set(h);
        let _ = a.update(Message::ZoomH(1.0));
        let _ = a.update(Message::ZoomV(0.3));
        let _ = a.update(Message::ZoomFit);
        a.finish_glide();
        let total = a.studio.total_ticks();
        assert!(!a.view.vp.scrolls(total, a.view.avail()), "the whole length in view");
        assert_eq!(a.view.vp.scroll_x, 0.0);
        let v = a.view.v_zoom;
        assert!((V_MIN..V_MAX).contains(&v));
        // Every drum row shows under an editor of at least its least height.
        let fixed = a.chords_h() + crate::model::automation::HEADER_H + crate::model::automation::LANE_H;
        assert!(h - fixed - a.lanes_h() >= crate::app::view::MIN_EDITOR_H - 0.01);
        // A taller window fits taller.
        a.editors_h.set(1400.0);
        assert!(a.fitting_v() > v);
    }

    fn notch(a: &mut crate::app::Tangents, x: f32, notches: f32, lines: bool) {
        let at = iced::Point::new(x, 20.0);
        let dy = -notches * crate::model::zoom_glide::LINE_PX;
        let _ = a.update(Message::Drums(crate::ui::drums::DrumInput::Wheel { at, dx: 0.0, dy, zoom: true, lines }));
    }

    #[test]
    fn a_notch_glides_there_and_the_frames_stop_once_it_has() {
        let mut a = app();
        let _ = a.update(Message::ZoomH(0.3));
        let before = a.view.vp.px_per_beat;
        notch(&mut a, 400.0, 1.0, true);
        assert_eq!(a.view.vp.px_per_beat, before, "nothing jumps: it glides from here");
        assert!(a.zoom_gliding(), "the app ticks every frame while it glides");
        let g = a.view.glide.unwrap();
        assert!((g.target / before - crate::model::zoom_glide::NOTCH as f32).abs() < 1e-4);
        // Another notch mid-way: the target moves on, the zoom shown carries on.
        let _ = a.update(Message::Tick(g.last + std::time::Duration::from_millis(16)));
        notch(&mut a, 400.0, 1.0, true);
        let target = a.view.glide.unwrap().target;
        assert!((target / before - (crate::model::zoom_glide::NOTCH as f32).powi(2)).abs() < 1e-4);
        let mut last = a.view.vp.px_per_beat;
        let mut at = a.view.glide.unwrap().last;
        let mut n = 0;
        while a.zoom_gliding() {
            n += 1;
            assert!(n < 60, "it arrives");
            at += std::time::Duration::from_millis(16);
            let _ = a.update(Message::Tick(at));
            assert!(a.view.vp.px_per_beat >= last && a.view.vp.px_per_beat <= target, "towards the target, never past it");
            last = a.view.vp.px_per_beat;
        }
        assert_eq!(a.view.vp.px_per_beat, target, "exactly there");
        assert_eq!(a.projects.meta.zoom.map(|z| z.h), Some(target), "kept once there");
        assert!(!a.studio.engine.can_undo(), "not an undo step");
    }

    #[test]
    fn a_trackpad_zooms_at_once_one_to_one() {
        let mut a = app();
        let before = a.view.vp.px_per_beat;
        // Twenty small pixel deltas make the zoom one big one would.
        for _ in 0..20 {
            notch(&mut a, 500.0, 0.25, false);
            assert!(!a.zoom_gliding(), "no glide behind a trackpad");
        }
        let one = crate::model::zoom_glide::wheel_ln(-5.0 * crate::model::zoom_glide::LINE_PX, false);
        assert!((a.view.vp.px_per_beat / before - one.exp() as f32).abs() < 1e-3);
    }

    /// A smooth-scrolling wheel (a Logitech MX's): pixel bursts of 40 points every 50 ms glide,
    /// the time under the pointer stays there, and the glide ends (the frames stop) on the zoom
    /// the bursts at once would make.
    #[test]
    fn a_smooth_wheels_bursts_glide_keep_the_pointers_time_and_end() {
        let mut a = app();
        a.view.avail_w = 1200.0;
        a.studio.action("bars", |s, k| s.set_bars(k, 64)).unwrap();
        let _ = a.update(Message::ZoomH(0.3));
        // The pointer a little way in (the scroll room is there: at the arrangement's end the
        // beat slides, as any zoom's does).
        let before = a.view.vp.px_per_beat;
        let x = crate::model::viewport::GUTTER + 40.0;
        let (mut at, mut anchor) = (std::time::Instant::now(), (0.0, 0.0));
        let mut n = 0;
        for burst in 0..6 {
            notch(&mut a, x, 40.0 / crate::model::zoom_glide::LINE_PX, false);
            if burst == 0 {
                assert_eq!(a.view.vp.px_per_beat, before, "a burst does not jump: it glides");
                let g = a.view.glide.unwrap();
                (at, anchor) = (g.last, (g.x, g.beat));
            }
            for _ in 0..3 {
                at += std::time::Duration::from_micros(16_667);
                let _ = a.update(Message::Tick(at));
            }
        }
        while a.zoom_gliding() {
            n += 1;
            assert!(n < 40, "it arrives");
            at += std::time::Duration::from_micros(16_667);
            let _ = a.update(Message::Tick(at));
            let px = (anchor.1 * f64::from(a.view.vp.px_per_beat) - f64::from(a.view.vp.scroll_x)) as f32 + crate::model::viewport::GUTTER;
            assert!((px - anchor.0).abs() < 0.1, "the beat stays under the pointer: {px} vs {}", anchor.0);
        }
        let once = crate::model::zoom_glide::wheel_ln(-240.0, false).exp() as f32;
        assert!((a.view.vp.px_per_beat / before - once).abs() < 1e-3, "where the bursts at once would be");
    }

    #[test]
    fn every_lane_shows_the_one_zoom_on_every_frame() {
        let mut a = app();
        let _ = a.update(Message::AddRollTrack);
        notch(&mut a, 600.0, 4.0, true);
        let start = a.view.glide.unwrap().last;
        for k in 1..4 {
            let _ = a.update(Message::Tick(start + std::time::Duration::from_millis(16 * k)));
            let rolls: Vec<_> = a.studio.roll_tracks().iter().map(|r| r.track).collect();
            for t in [a.studio.synth, a.studio.drums].into_iter().chain(rolls) {
                assert_eq!(a.time_of(t).vp, a.view.vp, "one value for every lane and the ruler");
            }
        }
    }

    #[test]
    fn fit_glides_to_the_whole_arrangement() {
        let mut a = app();
        a.view.avail_w = 1200.0;
        let _ = a.update(Message::ZoomH(1.0));
        let _ = a.update(Message::ZoomFit);
        assert!(a.zoom_gliding());
        a.finish_glide();
        assert!(!a.view.vp.scrolls(a.studio.total_ticks(), a.view.avail()));
        // The slider sets the zoom outright, stopping a glide.
        notch(&mut a, 600.0, 3.0, true);
        let _ = a.update(Message::ZoomH(0.5));
        assert!(!a.zoom_gliding());
    }

    #[test]
    fn the_corner_makes_way_where_the_margin_would_run_into_it_and_does_not_flicker() {
        use super::{CORNER_X, MARGIN_IN, ROOMY_W, compact, corner_spots};
        // Swept in and out: one change each way, apart.
        let turn = |xs: Vec<f32>, mut was: bool| {
            let mut at = Vec::new();
            for x in xs {
                let now = compact(x, was);
                if now != was {
                    at.push(x);
                }
                was = now;
            }
            at
        };
        let xs: Vec<f32> = (76..400).map(|x| x as f32).collect();
        let (out, back) = (turn(xs.clone(), true), turn(xs.into_iter().rev().collect(), false));
        assert!(out.len() == 1 && back.len() == 1 && out[0] - back[0] > 8.0, "{out:?}, {back:?}");
        assert!(out[0] + MARGIN_IN > CORNER_X + ROOMY_W && back[0] + 1.0 + MARGIN_IN > CORNER_X + ROOMY_W, "roomy only clear of the margin");
        // No control on another, none past where it may reach.
        for (right, low) in [(None, false), (Some(93.0), false), (Some(93.0), true), (Some(53.0), false), (Some(53.0), true)] {
            let s = corner_spots(right, low);
            let all = [s.up, s.fit, s.across, s.picture];
            for (i, a) in all.iter().enumerate() {
                // ("fit" is a pill narrower than its box.)
                assert!(a.x + a.width <= right.unwrap_or(ROOMY_W) + 3.0, "{right:?}: {a:?}");
                for b in &all[i + 1..] {
                    assert!(a.intersection(b).is_none_or(|r| r.width < 6.0), "{right:?}, {low}: {a:?} on {b:?}");
                }
            }
            assert_eq!(s.across.width < corner_spots(None, false).across.width, right.is_some(), "shorter when compact");
        }
    }

    /// The boxes of what has these ids.
    fn boxes(look: &mut crate::look::Look, ids: &[&'static str]) -> Vec<Option<iced::Rectangle>> {
        use iced::advanced::widget::{Id, Operation};
        struct Seen(Vec<(Id, Option<iced::Rectangle>)>);
        impl Operation for Seen {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                for (i, r) in &mut self.0 {
                    if id == Some(i) {
                        // (The lowest: the last lane's.)
                        *r = Some(r.filter(|r: &iced::Rectangle| r.y > bounds.y).unwrap_or(bounds));
                    }
                }
            }
        }
        let mut s = Seen(ids.iter().map(|i| (Id::new(i), None)).collect());
        look.operate(&mut s);
        s.0.into_iter().map(|x| x.1).collect()
    }

    const CORNER: [&str; 4] = [super::UP_ID, super::FIT_ID, super::ACROSS_ID, super::PICTURE_ID];

    #[test]
    fn in_the_window_the_drums_chevron_is_level_with_the_slider_and_every_control_works() {
        use crate::app::auto_strip::GRIP_ID;
        use crate::state::CanvasTool;
        for (size, bars) in [("1440x900", 1), ("1440x900", 8), ("960x640", 1), ("960x640", 8)] {
            let Ok(mut look) = crate::look::Look::new(crate::app::Tangents::boot(None)) else { return };
            look.step(&format!("size={size}")).unwrap();
            look.step(&format!("msg=bars={bars}")).unwrap();
            let b = boxes(&mut look, &[GRIP_ID, super::ACROSS_ID]);
            let (grip, across) = (b[0].unwrap(), b[1].unwrap());
            assert!((grip.center_y() - across.center_y()).abs() <= 0.5, "{size}, {bars}: {grip:?}, {across:?}");
            assert!(across.x + across.width < grip.x, "{size}, {bars}: apart");
            assert_eq!(look.app.view.corner_compact, size == "960x640" || bars == 8, "{size}, {bars}");
            // Clear of every tool's strip and of the drums' names.
            for t in [CanvasTool::Brush, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Wave] {
                let _ = look.app.update(Message::SetCanvasTool(t));
                look.settle(&[]);
                let strip = boxes(&mut look, &[crate::app::tools::STRIP_ID])[0];
                for c in boxes(&mut look, &CORNER).into_iter().flatten() {
                    assert!(strip.is_none_or(|s| s.intersection(&c).is_none()), "{size}, {t:?}: {c:?} under {strip:?}");
                    assert!(c.x + c.width <= look.app.canvas_origin().0 + super::MARGIN_IN, "{size}: {c:?}");
                }
            }
            let at = boxes(&mut look, &CORNER);
            let (fit, picture) = (at[1], at[3]);
            let press = |look: &mut crate::look::Look, r: iced::Rectangle| look.step(&format!("click={},{}", r.center_x(), r.center_y())).unwrap();
            let style = look.app.spectrum.style;
            press(&mut look, picture.unwrap());
            assert_ne!(look.app.spectrum.style, style, "{size}, {bars}: the picture");
            let _ = look.app.update(Message::ZoomV(0.9));
            let v = look.app.view.v_zoom;
            press(&mut look, fit.unwrap());
            assert_ne!(look.app.view.v_zoom, v, "{size}, {bars}: fit");
        }
    }

    #[test]
    fn held_the_flat_slider_stays_where_it_is_and_the_corner_follows_once_let_go() {
        let Ok(mut look) = crate::look::Look::new(crate::app::Tangents::boot(None)) else { return };
        look.step("size=1440x900").unwrap();
        assert!(!look.app.view.corner_compact);
        let at = boxes(&mut look, &[super::ACROSS_ID])[0].unwrap();
        // Zoomed in across: the arrangement fills the room, and would run into the corner.
        look.step(&format!("hold={},{y},{},{y}", at.center_x(), at.x + at.width - 2.0, y = at.center_y())).unwrap();
        assert!(super::compact(look.app.canvas_origin().0, false), "the editors reach the corner");
        assert_eq!(boxes(&mut look, &[super::ACROSS_ID])[0], Some(at), "held: where it was");
        look.step("release").unwrap();
        assert!(look.app.view.corner_compact);
        let short = boxes(&mut look, &[super::ACROSS_ID])[0].unwrap();
        assert!(short.width < at.width && short.x < at.x);
        // Dragged back there: out again.
        look.step(&format!("drag={},{y},{},{y}", short.x + short.width - 4.0, short.x + 1.0, y = short.center_y())).unwrap();
        assert!(!look.app.view.corner_compact);
    }
}
