//! The canvas selection's panel (see `tips`), pinned in the room the layout keeps left of the
//! canvas (see `tool_row`): narrow, one column.
//!
//! - **The header**, on the darkest ground: what is selected and its duplicate and delete, the
//!   shapes drawn small in their colours, whose they are and where.
//! - **pulse**: where the notes begin again (see `model::pulse`); it opens downward ([`pulse`]).
//! - **velocity** (and a block chord's rows).
//! - **The mirrors**, in time and in pitch, and **transform**, which opens downward (`xf_panel`,
//!   and the shape as steps, see `stairs`).
//! - **A brush stroke's** expression and tip, then **smooth** and **simplify**.
//! - **notes →** the instrument that plays them: a toggle (`Shape::silent`, a bound control) and
//!   the target, pick mode (see `context`), for a control the shape moves or a track that plays
//!   its notes too (see `sends`).
//! - **derivatives** (a lone shape's, see `physics`): a line each, one open below its line
//!   ([`derivatives`]).
//!
//! **Kept low.** One part is open at a time: the pulse, the transform or a derivative; in a
//! derivative, one target's sliders. Where the panel would not fit the room down to the zoom
//! corner (`panel_room`) with a part open, that part stands alone under the header, the other rows
//! away until it folds; still too tall, the header is its first line alone, and past that the
//! panel scrolls (see `tips`).
//!
//! **Grounds.** The panel is on the secondary ground as every popover; a part that opened is on
//! the panels' own, edge to edge, a target's sliders in it lifted off that again.
//!
//! **Widths.** The panel ends on its line by the canvas (`panel_line`) and is [`PANEL_W`] wide
//! whatever is selected; a slider's row is two lines, its name (a double-click resets) with its
//! readout, the slider under them. Every sound parameter in it is the shared bound control
//! (`bind`): the same right-click menu, pick mode, auto-automate (its lane opens at the panel's
//! foot) and readout as anywhere else. The pulse is a drawing aid kept with the shape, never
//! automated (see `draw_aids`).

mod derivatives;
pub(super) mod pulse;

use super::tips::{Item, ROW_GAP, TipMsg};
use super::{Message, Tangents};
use crate::model::matrix::{Source, What};
use crate::model::shape_xf::Field;
use crate::model::shapes::Shape;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Column, Space, button, column, container, row, text};
use iced::{Alignment, Background, Color, Element, Length};

/// A slider's least width: the panel's inner width beside the history's timeline.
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
/// The panel's edge.
const EDGE: f32 = 1.0;
/// A line of words, a line with a button on it.
const TITLE_H: f32 = 15.0;
const LINE_H: f32 = 22.0;
/// A round icon button's side.
const ROUND: f32 = 22.0;
/// Between two groups of rows (besides [`ROW_GAP`]); above and below an opened part's rows.
const GROUP_GAP: f32 = 6.0;
const BAND_PAD: f32 = 6.0;
/// The header's picture of the shapes.
const PICTURE_H: f32 = 32.0;

/// How a bound slider sits in the panel (see `bind::SliderLook::stacked`).
pub(super) fn stacked() -> super::bind::SliderLook {
    super::bind::SliderLook { label_w: 0.0, lead: 0.0, value_w: 0.0, height: STACK_H, gap: 0.0, cut: false, stacked: true }
}

/// A caption in the panel.
fn words<'a>(s: impl Into<String>, ink: Color) -> Element<'a, Message> {
    text(s.into()).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None).into()
}

/// A row of the panel's own: `name` above (its `value` right-aligned on the name's line),
/// `control` under them, `h` tall in all.
pub(super) fn stack_row<'a>(name: &'static str, control: Element<'a, Message>, value: Option<String>, h: f32) -> Element<'a, Message> {
    let mut top = row![container(words(name, theme::text_dim())).width(Length::Fill).clip(true)].spacing(6).align_y(Alignment::Center).height(HEAD_H);
    if let Some(v) = value {
        top = top.push(words(v, theme::text()));
    }
    column![top, container(control).width(Length::Fill).height(h - HEAD_H).align_y(Alignment::Center)].height(h).into()
}

/// A row with its label and a small control on one line (`control` at the right).
pub(super) fn line_row<'a>(name: &'static str, control: Element<'a, Message>, h: f32) -> Element<'a, Message> {
    row![container(words(name, theme::text_dim())).width(Length::Fill), control].spacing(6).align_y(Alignment::Center).height(h).into()
}

/// A round button with `glyph`, lit while `on`, its tip beside it.
fn round<'a>(glyph: Icon, on: bool, msg: Message, tip: &str) -> Element<'a, Message> {
    let b = button(container(icon(glyph, 14.0, if on { theme::accent() } else { theme::text_dim() })).center(Length::Fill))
        .width(ROUND)
        .height(ROUND)
        .padding(0)
        .style(theme::icon_button(on))
        .on_press(msg);
    super::tools::tipped(b, tip.to_string())
}

/// An opened part's ground: the panels' own, between hairlines.
fn well() -> Color {
    theme::panel_ground()
}

/// The panel's rows as they are stacked: each with its height, and (for the tests that drag
/// its sliders through the window) its name and where it begins. A row is padded at its sides; a
/// band of rows goes from edge to edge.
#[derive(Default)]
pub(super) struct Rows<'a> {
    items: Vec<Element<'a, Message>>,
    /// The rows' height with the gaps between them.
    pub h: f32,
    pub marks: Vec<(String, f32)>,
}

impl<'a> Rows<'a> {
    fn space(&mut self, h: f32) {
        self.items.push(Space::new().height(h).into());
        self.h += h;
    }

    pub fn push(&mut self, name: &str, e: Element<'a, Message>, h: f32) {
        if !self.items.is_empty() {
            self.space(ROW_GAP);
        }
        self.marks.push((name.to_string(), self.h));
        self.items.push(container(e).padding([0.0, PANEL_PAD - EDGE]).width(Length::Fill).height(h).into());
        self.h += h;
    }

    pub fn extend(&mut self, rows: Vec<(&'static str, Element<'a, Message>, f32)>) {
        for (name, e, h) in rows {
            self.push(name, e, h);
        }
    }

    /// The next row begins another group.
    fn group(&mut self) {
        if !self.items.is_empty() {
            self.space(GROUP_GAP);
        }
    }

    /// `rows` as an opened part, on `ground` from edge to edge.
    fn band(&mut self, rows: Rows<'a>, ground: Color) {
        self.space(ROW_GAP);
        self.marks.extend(rows.marks.into_iter().map(|(n, y)| (n, y + self.h + BAND_PAD)));
        let body = Column::with_children(rows.items);
        self.items.push(container(body).padding([BAND_PAD, 0.0]).width(Length::Fill).style(theme::hairline(ground)).into());
        self.h += rows.h + 2.0 * BAND_PAD;
    }
}

/// The header's words from a shape's tooltip (`kind · instrument · place · length · vel n`): what
/// it is, whose, where and how long.
fn head_words(words: &str) -> (String, String, String) {
    let words = words.rsplit_once(" · vel ").map_or(words, |(w, _)| w);
    let parts: Vec<&str> = words.split(" · ").collect();
    let cut = parts.len().saturating_sub(2).max(1);
    (parts[0].to_string(), parts.get(1..cut).unwrap_or(&[]).join(" · "), parts.get(cut..).unwrap_or(&[]).join(" · "))
}

/// Which rows the panel has: all of them, or an opened part alone (see the module notes).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
    All,
    OpenAlone,
}

impl Tangents {
    /// The selected shapes (in range).
    fn panel_shapes(&self) -> Vec<&Shape> {
        self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).collect()
    }

    /// The instruments that play `shapes`, by name; "" when they are modulation curves.
    fn panel_players(&self, shapes: &[&Shape]) -> String {
        let mut insts: Vec<usize> = shapes.iter().filter(|s| !s.mod_curve).map(|s| s.inst).collect();
        insts.sort_unstable();
        insts.dedup();
        match insts.as_slice() {
            [] => String::new(),
            [i] => {
                let track = self.studio.instruments().get(*i).map(|i| i.track);
                track.and_then(|t| self.studio.engine.session().track(t).map(|t| t.name.to_lowercase())).unwrap_or_default()
            }
            more => format!("{} instruments", more.len()),
        }
    }

    /// The header, from edge to edge under the panel's round corners, and its height; `low`: its
    /// first line alone (see the module notes).
    fn panel_header(&self, shapes: &[&Shape], low: bool) -> (Element<'_, Message>, f32) {
        let color = |s: &Shape| if s.mod_curve { theme::curve_ink(self.look.prefs.curve_colour) } else { theme::track_ink(self.inst_color(s.inst)) };
        let (what, whose, place) = match self.view.shape_sel.as_slice() {
            [i] => head_words(&self.tip_words(super::margin::Owner::Canvas, Item::Shape(*i)).unwrap_or_default()),
            many => (format!("{} shapes", many.len()), self.panel_players(shapes), String::new()),
        };
        let name = text(what).type_size(theme::TEXT_MD).color(theme::text()).wrapping(text::Wrapping::None);
        let mut top = row![].align_y(Alignment::Center).height(ROUND);
        if let Some(s) = shapes.first().filter(|_| low) {
            top = top.push(container(theme::dot(color(s), 5.0)).width(11));
        }
        let top = top.extend([
            container(name).width(Length::Fill).clip(true).into(),
            round(Icon::Duplicate, false, Message::Tip(TipMsg::Duplicate), "duplicate  ⌘d"),
            round(Icon::Trash, false, Message::Tip(TipMsg::Delete), "delete  ⌫"),
        ]);
        let picture = crate::ui::shape_glyph::Glyph { lines: shapes.iter().map(|s| (s.flatten(), color(s))).collect() }.view(PICTURE_H);
        let mut foot = row![].spacing(5).align_y(Alignment::Center).height(TITLE_H);
        if let Some(s) = shapes.first() {
            foot = foot.push(theme::dot(color(s), 5.0));
        }
        let foot = foot.push(container(words(whose.to_lowercase(), theme::text_dim())).width(Length::Fill).clip(true)).push(words(place, theme::text_faint()));
        let pad = iced::Padding { top: 5.0, right: PANEL_PAD - EDGE, bottom: 6.0, left: PANEL_PAD - EDGE };
        let (body, h) = if low {
            (column![top], ROUND)
        } else {
            (column![top, picture, foot].spacing(3), ROUND + PICTURE_H + TITLE_H + 2.0 * 3.0)
        };
        let h = h + pad.top + pad.bottom;
        let r = theme::RADIUS - EDGE;
        let ground = container(body).padding(pad).width(Length::Fill).height(h).style(move |_| container::Style {
            background: Some(Background::Color(theme::background())),
            border: iced::Border { radius: iced::border::Radius { top_left: r, top_right: r, bottom_right: 0.0, bottom_left: 0.0 }, ..Default::default() },
            ..Default::default()
        });
        (ground.into(), h)
    }

    /// Mirror in time and in pitch (invert), the same messages, keys and tips as they had in the
    /// tool switcher; the transform's button at the line's end.
    fn mirror_row(&self) -> Element<'_, Message> {
        use crate::state::Axis;
        row![
            round(Icon::MirrorTime, false, Message::Mirror(Axis::Time), "mirror in time  ⇧h"),
            round(Icon::MirrorPitch, false, Message::Mirror(Axis::Pitch), "mirror in pitch  ⇧v"),
            Space::new().width(Length::Fill),
            self.xf_button()
        ]
        .align_y(Alignment::Center)
        .height(ROUND)
        .into()
    }

    /// "notes → instrument": the notes on or off there (a bound control), and for a lone shape
    /// the target. A modulation curve has no notes: what it moves is its target.
    fn notes_row(&self, shapes: &[&Shape]) -> Element<'_, Message> {
        let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        let lone = if let [i] = self.view.shape_sel.as_slice() { Some(*i) } else { None };
        // Where else they go (see `sends`).
        let also: Vec<String> = lone.map_or_else(Vec::new, |index| {
            let rows = self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && r.source == Source::Shape { index });
            let to = rows.flat_map(|r| &r.targets).filter(|l| l.target.what == What::Notes);
            to.filter_map(|l| self.studio.engine.session().track(soundcraft_engine::model::TrackId(l.target.track))).map(|t| t.name.to_lowercase()).collect()
        });
        let mut line = row![].spacing(2).align_y(Alignment::Center).height(ROUND);
        match self.shape_binding(&ids, Field::Notes) {
            Some(b) => {
                let own = b.axes.first().is_some_and(|a| a.base.iter().all(|v| *v >= 0.5));
                let toggle = self.bound_toggle(
                    b.targets(),
                    Some(self.shape_panel_host()),
                    own,
                    |on, mark, press| controls::toggle_marked("notes", on, Some(press), mark),
                    |k| Message::Tip(TipMsg::Notes(k == 1)),
                );
                line = line.push(crate::ui::audio_header::tip(toggle, "its notes on its own instrument, on or off.\nwhere else they are sent they play on"));
                let to = if also.is_empty() { self.panel_players(shapes) } else { format!("{} +{}", self.panel_players(shapes), also.len()) };
                let to = container(words(format!("→ {to}"), theme::text())).width(Length::Fill).clip(true);
                line = line.push(if also.is_empty() { to.into() } else { super::tools::tipped(to, format!("sent to {} too", also.join(", "))) });
            }
            None => line = line.push(container(words("moves →", theme::text_dim())).width(Length::Fill)),
        }
        if let Some(i) = lone {
            use super::context::CtxMsg;
            let on = self.ctx.picking == Some(i) && self.phys.picking.is_none();
            let msg = if on { CtxMsg::PickEnd } else { CtxMsg::AddTarget(i) };
            line = line.push(round(Icon::Target, on, Message::Ctx(msg), "target: click this, then a control to move,\nor a track or layer to send the notes to"));
        }
        line.into()
    }

    /// The selected shapes' notes on or off on their own instrument: one undo step.
    pub(super) fn set_shape_notes(&mut self, on: bool) {
        let mut all = self.canvas.shapes.clone();
        for i in &self.view.shape_sel {
            if let Some(s) = all.get_mut(*i).filter(|s| Field::Notes.of_shape(s)) {
                s.silent = !on;
            }
        }
        if all != self.canvas.shapes {
            self.edit_shapes("shape-notes", all);
        }
    }

    /// The transform opened: the shape as steps, then its offsets and scales.
    fn transform_band(&self) -> Rows<'_> {
        let mut rows = Rows::default();
        if let Some(steps) = self.steps_toggle() {
            rows.push("as steps", line_row("as steps", steps, LINE_H), LINE_H);
        }
        rows.extend(self.xf_rows());
        rows
    }

    /// The panel's rows under its header.
    fn panel_rows(&self, shapes: &[&Shape], fit: Fit) -> Rows<'_> {
        let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        let (pulse, xf) = (self.pulse_open(), self.xf_shown());
        let apart = !pulse && !xf && self.open_derivative().is_some();
        let all = fit == Fit::All;
        let mut rows = Rows::default();
        if all || pulse {
            rows.push("pulse", self.pulse_row(), LINE_H);
            if pulse {
                rows.band(self.pulse_band(), well());
            }
        }
        if all {
            rows.extend(self.shape_row(&ids, Field::Velocity).map(|r| (Field::Velocity.label(), r, STACK_H)).into_iter().collect());
            rows.extend(self.block_rows(shapes));
            rows.group();
        }
        if all || xf {
            rows.push("mirror", self.mirror_row(), ROUND);
            if xf {
                rows.band(self.transform_band(), well());
            }
        }
        if all {
            rows.group();
            let ink = self.ink_rows(shapes);
            if !ink.is_empty() {
                rows.extend(ink);
                rows.group();
            }
            for f in [Field::Smooth, Field::Simplify] {
                if let Some(r) = self.shape_row(&ids, f) {
                    rows.push(f.label(), r, STACK_H);
                }
            }
            rows.group();
            rows.push("notes", self.notes_row(shapes), ROUND);
        }
        if (all || apart)
            && let [i] = self.view.shape_sel.as_slice()
        {
            rows.group();
            self.derivative_rows(*i, !all, &mut rows);
        }
        rows
    }

    /// The canvas selection's panel: its size, the panel, and its rows' places (see [`Rows`]).
    pub(super) fn shape_panel(&self) -> Option<((f32, f32), Element<'_, Message>, Vec<(String, f32)>)> {
        let shapes = self.panel_shapes();
        if shapes.is_empty() {
            return None;
        }
        // Auto-automate's lane for the panel's sliders opens at its foot (see `bind`): always
        // there, no height while closed.
        let host = self.shape_panel_host();
        let slot_h = self.auto_slot_h(&host);
        let (mut header, mut header_h) = self.panel_header(&shapes, false);
        let tall = |rows: &Rows<'_>, header_h: f32| 2.0 * EDGE + header_h + PANEL_PAD - ROW_GAP + rows.h + ROW_GAP + slot_h + PANEL_PAD;
        let mut rows = self.panel_rows(&shapes, Fit::All);
        let open = self.pulse_open() || self.xf_shown() || self.open_derivative().is_some();
        let apart = !self.pulse_open() && !self.xf_shown();
        let reserve = if apart { self.derivative_reserve() } else { 0.0 };
        let short = |rows: &Rows<'_>, header_h: f32| self.view.window_h > 0.0 && tall(rows, header_h) + reserve > self.panel_room();
        if open && short(&rows, header_h) {
            rows = self.panel_rows(&shapes, Fit::OpenAlone);
        }
        if short(&rows, header_h) {
            (header, header_h) = self.panel_header(&shapes, true);
        }
        let (w, h) = (self.shape_panel_w(), tall(&rows, header_h));
        let top = EDGE + header_h + PANEL_PAD - ROW_GAP;
        let marks = std::iter::once(("header".to_string(), EDGE)).chain(rows.marks.into_iter().map(|(n, y)| (n, y + top))).collect();
        let slot = container(self.auto_slot(&host)).padding([0.0, PANEL_PAD - EDGE]);
        let body = column![header, Space::new().height(PANEL_PAD - ROW_GAP), Column::with_children(rows.items), Space::new().height(ROW_GAP), slot, Space::new().height(PANEL_PAD)];
        Some(((w, h), container(body).id(PANEL_ID).padding(EDGE).width(w).style(theme::popover).into(), marks))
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
