//! The canvas selection's panel (see `tips`), pinned in the room the layout keeps left of the
//! canvas (see `tool_row`): narrow, one column, every row a label above its control.
//!
//! - **The toggles set the width.** The head's line of steps and transform is the widest thing
//!   of fixed width in it; the inner width ([`SLIDER_W`]) is just that. A row is two lines: its
//!   name (a double-click resets) with its readout right-aligned on the same line, and under
//!   them the slider across the inner width. The panel is that and its padding wide
//!   ([`PANEL_W`]), whatever is selected, so the room kept for it (`state::PANEL_ROOM`) is
//!   always enough.
//! - **The head** stacks to fit: what the shape is and whose (`curve · synth 1`), where and how
//!   long (`2.1 · 3.75 beats`), then the quiet toggles (steps, transform, physics) on a line or
//!   two.
//! - **Under the head**, the shapes' note per grid step and their own grid (see `draw_aids`):
//!   drawing aids kept with the shape, not sound parameters (not bound, never automated).
//! - **Then** mirror in time and in pitch (invert) and duplicate, acting on what is
//!   selected, and for a lone shape the target: pick mode (see `context`), for a control it
//!   moves or a track that plays its notes too (see `sends`).
//! - Every sound parameter in it is the shared bound control (`bind`): the same right-click
//!   menu, pick mode, auto-automate (its lane opens at the panel's foot) and readout as
//!   anywhere else.

use super::tips::ROW_GAP;
use super::{Message, Tangents};
use crate::model::shape_xf::Field;
use crate::model::shapes::Shape;
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Length};

/// The panel's inner width (a slider's): the head's steps and transform line, just (it measures
/// about 101 points; a test holds it to that).
pub const SLIDER_W: f32 = 102.0;
/// The panel's inner padding (every side).
pub const PANEL_PAD: f32 = 10.0;
/// The width the layout keeps room for left of the canvas (see `state::PANEL_ROOM`): the inner
/// width and its padding. (The panel's width beside the history's timeline.)
pub const NARROW_W: f32 = SLIDER_W + 2.0 * PANEL_PAD;
/// How far the panel and the compact tool row reach left past that: to the line the owner
/// marked (21 Dec 2026), measured 43 points left of their old left edge. (It does not fall on
/// the window's margin, `theme::OUTER`, nor the rail's left edge: about 7 points left of them.)
/// It takes no room from the canvas: the panel lies over the rail's column.
pub const REACH: f32 = 43.0;
/// The panel's width: its right edge where it was, its left edge on the owner's line.
pub const PANEL_W: f32 = NARROW_W + REACH;
/// A stacked row's lines: its name and readout, its slider.
pub const HEAD_H: f32 = 14.0;
pub const TRACK_H: f32 = 18.0;
pub const STACK_H: f32 = HEAD_H + TRACK_H;
/// The panel's container, for the tests that measure it in the window.
pub const PANEL_ID: &str = "shape.panel";
/// The head's line of steps and transform (what sets the width), for the tests that measure it.
pub const TOGGLES_ID: &str = "shape.toggles";
/// A line of the panel's head.
const TITLE_H: f32 = 15.0;
/// The row of note per grid step and the shape's own grid (see `draw_aids`): its name's line
/// and the controls' (a tool strip's toggle is 22 points).
pub(super) const AIDS_H: f32 = HEAD_H + 22.0;
/// The mirror buttons' row (and each button's side).
const MIRROR_H: f32 = 24.0;

/// How a bound slider sits in the panel (see `bind::SliderLook::stacked`).
pub(super) fn stacked() -> super::bind::SliderLook {
    super::bind::SliderLook { label_w: 0.0, lead: 0.0, value_w: 0.0, height: STACK_H, gap: 0.0, cut: false, stacked: true }
}

/// A row of the panel's own: `name` above (its `value` right-aligned on the name's line),
/// `control` under them, `h` tall in all.
pub(super) fn stack_row<'a>(name: &'static str, control: Element<'a, Message>, value: Option<String>, h: f32) -> Element<'a, Message> {
    let label = text(name).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
    let mut top = row![container(label).width(Length::Fill).clip(true)].spacing(6).align_y(Alignment::Center).height(HEAD_H);
    if let Some(v) = value {
        top = top.push(text(v).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None));
    }
    column![top, container(control).width(Length::Fill).height(h - HEAD_H).align_y(Alignment::Center)].height(h).into()
}

/// A row with its label and a small control on one line (`control` at the right).
pub(super) fn line_row<'a>(name: &'static str, control: Element<'a, Message>, h: f32) -> Element<'a, Message> {
    let label = text(name).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
    row![container(label).width(Length::Fill), control].spacing(6).align_y(Alignment::Center).height(h).into()
}

/// The panel's rows as they are stacked: each with its height, and (for the tests that drag
/// its sliders through the window) its name and where it begins.
#[derive(Default)]
pub(super) struct Rows<'a> {
    items: Vec<Element<'a, Message>>,
    /// The rows' height with the gaps between them.
    pub h: f32,
    pub marks: Vec<(String, f32)>,
}

impl<'a> Rows<'a> {
    pub fn push(&mut self, name: &str, e: Element<'a, Message>, h: f32) {
        if !self.items.is_empty() {
            self.h += ROW_GAP;
        }
        self.marks.push((name.to_string(), self.h));
        self.items.push(e);
        self.h += h;
    }

    pub fn extend(&mut self, rows: Vec<(&'static str, Element<'a, Message>, f32)>) {
        for (name, e, h) in rows {
            self.push(name, e, h);
        }
    }
}

/// Mirror in time and in pitch (invert), then duplicate, on the selected shapes: the same
/// messages, keys and tips as they had in the tool switcher. `target`: a lone shape's index and
/// whether pick mode is on for it (a press again ends it).
fn mirror_row<'a>(target: Option<(usize, bool)>) -> Element<'a, Message> {
    use super::context::CtxMsg;
    use crate::state::Axis;
    use crate::ui::icons::{Icon, icon};
    let b = |glyph: Icon, on: bool, msg: Message, tip: &str| {
        let b = iced::widget::button(container(icon(glyph, 15.0, if on { theme::accent() } else { theme::text_dim() })).center(Length::Fill))
            .width(MIRROR_H)
            .height(MIRROR_H)
            .padding(0)
            .style(theme::icon_button(on))
            .on_press(msg);
        super::tools::tipped(b, tip.to_string())
    };
    row![
        b(Icon::MirrorTime, false, Message::Mirror(Axis::Time), "mirror in time  ⇧h"),
        b(Icon::MirrorPitch, false, Message::Mirror(Axis::Pitch), "mirror in pitch  ⇧v"),
        b(Icon::Duplicate, false, Message::Duplicate, "duplicate  ⌘d")
    ]
    .push(target.map(|(i, on)| {
        let msg = if on { CtxMsg::PickEnd } else { CtxMsg::AddTarget(i) };
        b(Icon::Target, on, Message::Ctx(msg), "target: click this, then a control to move,\nor a track or layer to send the notes to")
    }))
    // (Four fit the inner width, `SLIDER_W`, just.)
    .spacing(2)
    .align_y(Alignment::Center)
    .height(MIRROR_H)
    .into()
}

/// The head's two lines of words from a shape's tooltip (`kind · instrument · place · length ·
/// vel n`): what and whose, where and how long. Other words (several shapes): one line.
fn head_lines(words: &str) -> (String, Option<String>) {
    let words = words.rsplit_once(" · vel ").map_or(words, |(w, _)| w);
    let parts: Vec<&str> = words.split(" · ").collect();
    if parts.len() < 4 {
        return (words.to_string(), None);
    }
    let cut = parts.len() - 2;
    (parts[..cut].join(" · "), Some(parts[cut..].join(" · ")))
}

impl Tangents {
    /// The panel's head: the words' lines, then the quiet toggles (steps, transform while
    /// folded, physics while there is none) on a line, a second where three do not fit.
    fn shape_head<'a>(&'a self, rows: &mut Rows<'a>) {
        let sel = &self.view.shape_sel;
        let words = match sel.as_slice() {
            [i] => self.tip_words(super::margin::Owner::Canvas, super::tips::Item::Shape(*i)).unwrap_or_default(),
            _ => format!("{} shapes", sel.len()),
        };
        let (what, place) = head_lines(&words);
        let line = |s: String, ink: iced::Color| -> Element<'a, Message> {
            let t = text(s).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
            container(t).width(Length::Fill).height(TITLE_H).align_y(Alignment::Center).clip(true).into()
        };
        rows.push("title", line(what, theme::text_dim()), TITLE_H);
        if let Some(p) = place {
            rows.push("place", line(p, theme::text_faint()), TITLE_H);
        }
        let plus = match sel.as_slice() {
            [i] => self.physics_title_plus(*i),
            _ => None,
        };
        let (steps, xf) = (self.steps_chip(), self.xf_title_chip());
        // Steps and transform fit a line together; physics joins a line with one of them at most.
        let (first, second): (Vec<_>, Vec<_>) = match (steps, xf, plus) {
            (Some(s), Some(x), plus) => (vec![s, x], plus.into_iter().collect()),
            (s, x, plus) => (s.into_iter().chain(x).chain(plus).collect(), Vec::new()),
        };
        for (name, chips) in [("toggles", first), ("more toggles", second)] {
            if !chips.is_empty() {
                let r = iced::widget::Row::with_children(chips).spacing(8).align_y(Alignment::Center).height(TITLE_H);
                let r = if name == "toggles" { container(r).id(TOGGLES_ID) } else { container(r) };
                rows.push(name, r.into(), TITLE_H);
            }
        }
    }

    /// The canvas selection's panel: its size, the panel, and its rows' places (see [`Rows`]).
    pub(super) fn shape_panel(&self) -> Option<((f32, f32), Element<'_, Message>, Vec<(String, f32)>)> {
        let shapes: Vec<&Shape> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).collect();
        if shapes.is_empty() {
            return None;
        }
        let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        let mut rows = Rows::default();
        self.shape_head(&mut rows);
        rows.push("aids", self.shape_aids_row(), AIDS_H);
        let target = match self.view.shape_sel.as_slice() {
            [i] => Some((*i, self.ctx.picking == Some(*i) && self.phys.picking.is_none())),
            _ => None,
        };
        rows.push("mirror", mirror_row(target), MIRROR_H);
        for f in [Field::Velocity, Field::Smooth, Field::Simplify] {
            if let Some(r) = self.shape_row(&ids, f) {
                rows.push(f.label(), r, STACK_H);
            }
        }
        let blocks = self.block_rows(&shapes);
        if !blocks.is_empty() {
            rows.extend(blocks);
        } else if shapes.iter().all(|s| s.is_made()) {
            // (A wave's or a distorted shape's points.)
            let note = text("points are made:\nnothing to smooth").type_size(theme::CAPTION).color(theme::text_faint());
            rows.push("made", container(note).height(2.0 * TITLE_H).align_y(Alignment::Center).into(), 2.0 * TITLE_H);
        }
        rows.extend(self.ink_rows(&shapes));
        // A lone shape's physics tangents (see `physics`), then offset and scale (`xf_panel`).
        if let [i] = self.view.shape_sel.as_slice() {
            rows.extend(self.physics_rows(*i));
        }
        rows.extend(self.xf_rows());
        // Auto-automate's lane for the panel's sliders opens at its foot (see `bind`): always
        // there, no height while closed.
        let host = self.shape_panel_host();
        let slot_h = self.auto_slot_h(&host);
        let Rows { items, h, marks } = rows;
        let body = iced::widget::Column::with_children(items).spacing(ROW_GAP).push(self.auto_slot(&host));
        let w = self.shape_panel_w();
        let size = (w, 2.0 * PANEL_PAD + h + ROW_GAP + slot_h);
        let marks = marks.into_iter().map(|(n, y)| (n, y + PANEL_PAD)).collect();
        Some((size, container(body).id(PANEL_ID).padding(PANEL_PAD).width(w).style(theme::popover).into(), marks))
    }

    /// The panel's width: [`PANEL_W`]; beside the history's timeline (left of the canvas, where
    /// there is only the room kept), [`NARROW_W`].
    pub(super) fn shape_panel_w(&self) -> f32 {
        if self.hist.rewind.is_some() { NARROW_W } else { PANEL_W }
    }

    /// The panel's slider named `name`, the panel's top left at `p`: its left and right ends
    /// and its middle's height (for tests that drag it through the window).
    #[cfg(test)]
    pub(super) fn panel_slider_in(&self, p: iced::Point, name: &str) -> (f32, f32, f32) {
        let (_, _, marks) = self.shape_panel().expect("the panel");
        let y = marks.iter().find(|m| m.0 == name).unwrap_or_else(|| panic!("no row `{name}` in {marks:?}")).1;
        (p.x + PANEL_PAD, p.x + self.shape_panel_w() - PANEL_PAD, p.y + y + HEAD_H + TRACK_H / 2.0)
    }
}

#[cfg(test)]
mod tests;
