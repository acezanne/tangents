//! The super matrix window's view (its state and messages: `super_matrix`): the title strip with
//! the chord options, what the grid shows (bright, dim off-scale, its columns' order) and the key, the grid (a row a chord quality, a column a root, by fifths or
//! semitones from the tonic), under it the chords played (see
//! `super_played`), the scratchpad, the progression rows and the structures (see
//! `super_structures`), and right of
//! them the side panel while it is open (see `super_panel`).
//!
//! The cells are the chord panel's (see `Tangents::matrix_block`), as high as fills the window
//! down to the scratchpad, on the panel's ground, their gaps and row labels the panel's too; those
//! outside the scale are its off-scale ones, their colours fainter still the fewer of their notes
//! are in it (unless switched off). The scratchpad and the rows are on the secondary ground, as
//! the panel's right side is. A chord sounding is lit wherever it is.

use super::bright_block::{BrightLook, Ink};
use super::chord_panel::{CellLook, OFF_NEAR, PAD_SLOT, PAD_W, PanelMsg, abs_label, abs_least, insertion, pad_rows};
use super::chords::{BLOCK_FOOT, ChordMsg, plain_block, root_ink};
use super::key_panel::KeyMsg;
use super::super_matrix::{Cell, Edge, From, Over, SuperMsg};
use super::super_panel::PANEL_W;
use super::{Message, Tangents};
use crate::model::chords::{Abs, Scale};
use crate::model::progressions::Progression;
use crate::model::scales::NOTE_NAMES;
use crate::model::structures::{Line, PartRef};
use crate::model::super_chords::{self, InkMode, NameWeight, QUALITIES, SheetLook};
use crate::ui::backdrop::Backdrop;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::theme::{self, Ruled as _, Typeset as _};
use iced::mouse::Interaction;
use iced::widget::tooltip::Position;
use iced::widget::{Column, Row, button, column, container, mouse_area, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding};

const TITLE_H: f32 = 44.0;
const LIGHTS_W: f32 = if cfg!(target_os = "macos") { 78.0 } else { 18.0 };
/// The title's options' padding, and the gap between their groups.
const OPTION_PAD: [f32; 2] = [2.0, 7.0];
const OPTION_GAP: f32 = 14.0;
/// In a window narrower than this the title gives way to its options: the first two groups go
/// without their names, and in the piano room "piano room" stands for "chord sheet".
const TITLE_WIDE: f32 = 1300.0;
/// The window's sides, the row labels' column, a cell's least height (the gaps between the cells
/// are a display option: `SheetLook::line_h`, `line_v`).
const SIDE: f32 = 16.0;
const LABEL_W: f32 = 58.0;
const CELL_MIN_H: f32 = 20.0;
const HEAD_H: f32 = 18.0;
/// The scratchpad's blocks, a progression row's height, its name's and its buttons' room.
pub(super) const PAD_H: f32 = 32.0;
pub(super) const ROW_H: f32 = 34.0;
pub(super) const NAME_W: f32 = 86.0;
pub(super) const TOOLS_W: f32 = 84.0;
/// The same in the chord panel; where its side is narrower than [`STACK_UNDER`], a row's name and
/// buttons are on a line [`STACK_H`] high over its lane.
const PANEL_NAME_W: f32 = 64.0;
const PANEL_TOOLS_W: f32 = 82.0;
const PLAY_W: f32 = 26.0;
const STACK_UNDER: f32 = 280.0;
const STACK_H: f32 = 26.0;
/// A block's edge to drag.
const EDGE_W: f32 = 7.0;
/// The most of the window's height the scratchpad and the rows take (they scroll past it).
const LOWER_SHARE: f32 = 0.5;
/// The least bars a row shows room for.
const LEAST_BARS: f64 = 4.0;

/// How a row (or a structure) is laid out in the room it has: its name's, its buttons' and its
/// lane's width.
#[derive(Clone, Copy)]
pub(super) struct RowRoom {
    pub name: f32,
    pub tools: f32,
    pub lane: f32,
    /// In the chord panel, where the buttons have less to say.
    pub panel: bool,
    stacked: bool,
}

impl RowRoom {
    /// In the chord sheet, `w` wide.
    pub fn sheet(w: f32) -> RowRoom {
        RowRoom { name: NAME_W, tools: TOOLS_W, lane: (w - NAME_W - TOOLS_W - 30.0 - 24.0).max(80.0), panel: false, stacked: false }
    }

    /// In the chord panel's side, `w` wide.
    pub fn panel(w: f32) -> RowRoom {
        if w < STACK_UNDER {
            let name = (w - PLAY_W - PANEL_TOOLS_W - 8.0).max(20.0);
            return RowRoom { name, tools: PANEL_TOOLS_W, lane: w, panel: true, stacked: true };
        }
        RowRoom { name: PANEL_NAME_W, tools: PANEL_TOOLS_W, lane: w - PLAY_W - PANEL_NAME_W - PANEL_TOOLS_W - 12.0, panel: true, stacked: false }
    }

    /// How high a row is.
    pub fn h(&self) -> f32 {
        if self.stacked { STACK_H + ROW_H } else { ROW_H }
    }

    /// A row's things in their places.
    pub fn line<'a>(&self, play: Element<'a, Message>, name: Element<'a, Message>, lane: Element<'a, Message>, tools: Element<'a, Message>) -> Element<'a, Message> {
        let gap = if self.panel { 4.0 } else { 8.0 };
        if self.stacked {
            return column![row![play, name, tools].spacing(gap).align_y(Alignment::Center).height(STACK_H), container(lane).center_y(ROW_H)].into();
        }
        row![play, name, lane, tools].spacing(gap).align_y(Alignment::Center).height(ROW_H).into()
    }
}

/// Block `i` of a row or a song part, as what is pressed; a place in one; its edge pressed.
fn block_of(part: PartRef, i: usize) -> From {
    match part {
        PartRef::Row(id) => From::Block(id, i),
        PartRef::Part(id) => From::Step(id, i),
    }
}

fn place_in(part: PartRef, i: usize) -> Over {
    match part {
        PartRef::Row(id) => Over::Row(id, i),
        PartRef::Part(id) => Over::Part(id, i),
    }
}

fn edge_of(part: PartRef, i: usize, scale: f32) -> SuperMsg {
    match part {
        PartRef::Row(id) => SuperMsg::Edge(id, i, scale),
        PartRef::Part(id) => SuperMsg::StepEdge(id, i, scale),
    }
}

pub(super) fn msg(m: SuperMsg) -> Message {
    Message::Super(m)
}

pub(super) fn tip<'a>(e: impl Into<Element<'a, Message>>, s: impl text::IntoFragment<'a>, at: Position) -> Element<'a, Message> {
    iced::widget::tooltip(e, container(text(s).type_size(theme::CAPTION)).padding([4, 8]).max_width(360).style(theme::popover), at).gap(4).into()
}

/// A block's small button (none: it does nothing now).
pub(super) fn small_button<'a>(face: impl Into<Element<'a, Message>>, on: Option<SuperMsg>) -> Element<'a, Message> {
    button(container(face).center(Length::Fill)).width(13).height(13).padding(0).style(theme::icon_button(true)).on_press_maybe(on.map(msg)).into()
}

/// A small button over a block's corner, there while the pointer is on the block (else an empty
/// place of the same shape).
fn corner<'a>(which: Icon, on: Option<SuperMsg>, h: f32, solid: bool) -> Element<'a, Message> {
    let Some(m) = on else { return space().into() };
    let b = container(small_button(icon(which, 8.0, theme::text()), Some(m))).style(move |_| container::Style {
        background: solid.then(|| theme::panel_ground().into()),
        border: iced::Border { radius: 999.0.into(), ..iced::Border::default() },
        ..container::Style::default()
    });
    container(b).width(Length::Fill).height(h).align_right(Length::Fill).padding(1).into()
}

/// Points a beat takes in a row's lane `w` wide: the longest row fits, with room for a bar more,
/// and [`LEAST_BARS`] at the least.
pub fn per_beat(rows: &[Progression], w: f32, bar: f64) -> f32 {
    let longest = rows.iter().map(Progression::beats).fold(0.0, f64::max);
    w / (longest + bar).max(LEAST_BARS * bar).max(1.0) as f32
}

/// Where a chord dropped at `x` in a row's lane lands: before the block whose first half it is
/// over.
pub fn row_insertion(r: &Progression, x: f32, per_beat: f32) -> usize {
    let beat = f64::from(x / per_beat.max(0.01));
    (0..r.blocks.len()).find(|i| beat < r.start(*i) + r.blocks[*i].beats / 2.0).unwrap_or(r.blocks.len())
}

/// Where one dropped at (`x`, `y`) in the scratchpad's tray lands: `per` blocks `bw` wide a line.
pub fn pad_insertion(n: usize, x: f32, y: f32, (per, bw): (usize, f32), h: f32) -> usize {
    let pitch = bw + PAD_SLOT + 2.0;
    let line = (y / h).max(0.0) as usize;
    let i = ((x / pitch).max(0.0) as usize).min(per.saturating_sub(1));
    (line * per + insertion(i, x - i as f32 * pitch, pitch)).min(n)
}

impl Tangents {
    /// The width of the grid and of what is under it, beside the side panel, in the window as
    /// last heard of (what a press is read against; the view lays out by [`Self::super_inner_in`]).
    pub(super) fn super_inner(&self) -> f32 {
        self.super_inner_in(self.super_ui.size().width)
    }

    /// The same in a window `width` wide.
    pub(super) fn super_inner_in(&self, width: f32) -> f32 {
        let side = if self.super_ui.look.panel { PANEL_W } else { 0.0 };
        width - side - 2.0 * SIDE - theme::SCROLL_GUTTER
    }

    /// The least width of a block for `a` (see [`Tangents::super_block`]).
    pub(super) fn super_least(&self, a: &Abs) -> f32 {
        let (root, mode) = self.super_key();
        Scale::of(root, &mode).map_or(PAD_W, |s| abs_least(a, &a.name_in(root, &mode), &s))
    }

    /// The window's content laid out in `room`, the room the layout gives it now. Its widths come
    /// from there and not from the window's size as last heard of, which is one event behind
    /// while the window's edge is dragged: each step of a resize is drawn right the first time,
    /// not once with the old widths and then again.
    fn super_body(&self, room: iced::Size) -> Element<'_, Message> {
        let inner = self.super_inner_in(room.width);
        let lower = column![self.super_played_row(inner), self.super_pad(inner)]
            .push(self.super_parts(inner))
            .push(self.super_progressions(inner))
            .push(self.super_structures(inner))
            .spacing(10);
        let lower = container(theme::scroll(container(lower).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })))
            .padding(Padding { top: 10.0, right: SIDE, bottom: SIDE, left: SIDE })
            .max_height((room.height - TITLE_H) * LOWER_SHARE)
            .width(Length::Fill)
            .style(|_| container::Style { background: Some(theme::secondary_bg().into()), ..container::Style::default() });
        let grid = iced::widget::responsive(move |room| {
            theme::scroll(container(self.super_cells(inner, room.height)).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO }))
                .height(Length::Fill)
                .into()
        });
        let upper = column![self.super_head(inner), grid]
            .spacing(8)
            .padding(Padding { top: 0.0, right: SIDE, bottom: 10.0, left: SIDE })
            .height(Length::Fill);
        column![self.super_title(), row![column![upper, lower].width(Length::Fill), self.super_side()].height(Length::Fill)].into()
    }

    pub(super) fn super_view(&self) -> Element<'_, Message> {
        let u = &self.super_ui;
        let strip = mouse_area(space().width(Length::Fill).height(TITLE_H)).on_press(msg(SuperMsg::Drag));
        let ground = container(space())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(theme::panel_fill().into()), ..container::Style::default() });
        let content = mouse_area(iced::widget::responsive(move |room| self.super_body(room)));
        // The pointer is followed only while something is held (a chord or an item dragged, a
        // block's edge): a move over the resting window is no update and no new view of every
        // window.
        let held = !u.in_panel && (u.press.is_some() || u.dragging || u.edge.is_some());
        let content = if held { content.on_move(|p| msg(SuperMsg::Move(p))) } else { content };
        // The chord dragged, under the pointer.
        let ghost: Element<'_, Message> = match (u.press.as_ref().filter(|_| u.dragging && held).and_then(|s| self.super_chord(s)), u.at) {
            (Some(a), Some(at)) => iced::widget::pin(self.super_block(&a, (62.0, 26.0), true, true)).x(at.x - 31.0).y(at.y - 13.0).into(),
            (None, Some(at)) if u.dragging && held => self.item_ghost(at),
            _ => iced::widget::pin(space()).into(),
        };
        let mut layers = stack![Backdrop, ground, strip, content, ghost];
        // An automatable control's move menu, asked for here.
        if let Some(m) = self.movement_layer().filter(|_| self.movement.sheet) {
            layers = layers.push(m);
        }
        if let Some((s, _)) = &self.status {
            let toast = container(text(s.clone()).type_size(theme::TEXT_SM)).padding([8, 16]).style(theme::toast);
            layers = layers.push(container(toast).center_x(Length::Fill).align_bottom(Length::Fill).padding(22));
        }
        container(layers).id(super::keys::SUPER_ROOT).width(Length::Fill).height(Length::Fill).into()
    }

    /// The title, the chord panel's own options, and the key: a press on it opens and closes the
    /// side panel.
    fn super_title(&self) -> Element<'_, Message> {
        let open = self.super_ui.look.panel;
        let (root, mode) = self.super_key();
        let name = |s: String| text(s).type_size(theme::TEXT_MD).font(theme::light()).wrapping(text::Wrapping::None);
        let chevron = icon(if open { Icon::ChevronRight } else { Icon::ChevronLeft }, 12.0, theme::text_dim());
        let words = row![caption("key"), name(NOTE_NAMES[usize::from(root % 12)].to_lowercase()), name(mode), chevron].spacing(6).align_y(Alignment::Center);
        let key = button(words).padding([6, 8]).height(30).style(theme::trigger(open)).on_press(msg(SuperMsg::Key(KeyMsg::Toggle)));
        let key = tip(key, if open { "close the side panel" } else { "the key, the chord, the transition and the display options" }, Position::Bottom);
        let wide = self.super_ui.size().width >= TITLE_WIDE;
        let (title, what) = match (self.super_in_room(), wide) {
            (true, true) => ("chord sheet", "piano room"),
            (true, false) => ("piano room", ""),
            (false, _) => ("chord sheet", ""),
        };
        let title = row![
            space().width(LIGHTS_W),
            text(title).type_size(theme::TEXT_MD).color(theme::text_dim()),
            text(what).type_size(theme::CAPTION).color(theme::text_faint()),
            space().width(if wide { OPTION_GAP } else { 0.0 }),
            self.super_options(wide),
            tip(controls::toggle("midi in", self.super_ui.look.midi_in, Some(msg(SuperMsg::MidiIn))), "midi in: the notes you hold light the chords that have them", Position::Bottom),
            self.super_shows(),
            space().width(Length::Fill),
            key
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        container(title.padding(Padding { right: SIDE, ..Padding::ZERO })).height(TITLE_H).center_y(TITLE_H).into()
    }

    /// Inversion, voicing, held notes and play on hover: the chord panel's controls (see
    /// `Tangents::option_groups`), in the piano room on its document's.
    fn super_options(&self, named: bool) -> Element<'_, Message> {
        let row = |groups| Row::with_children(groups).spacing(OPTION_GAP).align_y(Alignment::Center);
        if !self.super_in_room() {
            return Element::from(row(self.option_groups(OPTION_PAD, self.chosen_tones(), named))).map(here);
        }
        let tones = self.super_ui.last.as_ref().map_or(3, |a| a.tones(self.super_meta().chords.voicing).len());
        let _room = self.room_scope();
        Element::from(row(self.option_groups(OPTION_PAD, tones, named))).map(in_room)
    }

    /// What the grid shows: its chords bright, those from outside the scale dimmed, its columns'
    /// order (the display options in the side panel are the rest: see `super_panel`).
    fn super_shows(&self) -> Element<'_, Message> {
        let u = &self.super_ui;
        let bright = tip(controls::toggle("bright", u.bright, Some(msg(SuperMsg::Bright))), "chords filled with their notes' colours", Position::Bottom);
        let dim = tip(
            controls::toggle("dim off-scale", !u.dim_off, Some(msg(SuperMsg::Dim))),
            "chords from outside the scale fainter, the fewer of their notes are in it",
            Position::Bottom,
        );
        let order = |chromatic: bool, words: &str| (words.to_string(), u.look.chromatic == chromatic, Some(msg(SuperMsg::Chromatic(chromatic))));
        let order = controls::group_padded(vec![order(false, "fifths"), order(true, "chromatic")], OPTION_PAD);
        let order = tip(order, "the columns' order: by fifths, or up by semitones", Position::Bottom);
        row![bright, dim, order].spacing(10).align_y(Alignment::Center).into()
    }

    // ---- the grid --------------------------------------------------------------------------

    /// The roots over their columns, each with its degree in the key (one from outside it fainter).
    /// Where they begin at c, the key's own is on a chip of its colour.
    fn super_head(&self, w: f32) -> Element<'_, Message> {
        let gap = self.super_ui.look.line_v;
        let cw = cell_w(w, gap);
        let (root, mode) = self.super_key();
        let scale = Scale::of(root, &mode);
        let held = self.midi_held();
        let mut head = Row::new().spacing(gap).push(self.super_off_button());
        // (The plain major chord's name is its root's, written as the key writes it.)
        for c in self.super_ui.cells.first().into_iter().flatten() {
            let name = c.name.clone().unwrap_or_default().to_lowercase();
            let words = |s: String, ink| text(s).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
            let degree = scale.as_ref().and_then(|s| super_chords::degree(s, c.chord.root));
            let chip = (self.super_ui.look.absolute && c.chord.root == root % 12).then(|| self.chord_tint(root).unwrap_or_else(theme::accent));
            let on = chip.map(theme::ink_on);
            let degree = degree.map(|(s, own)| words(s, on.unwrap_or_else(|| if own { theme::text_dim() } else { theme::text_faint() })));
            // (Its note held: on a faint chip, the key root's outlined.)
            let down = held.iter().any(|p| p % 12 == c.chord.root);
            let ink = on.unwrap_or_else(|| if down { theme::text() } else { theme::text_faint() });
            let both = Row::new().spacing(5).push(words(name, ink)).push(degree);
            let ground = chip.or_else(|| down.then(theme::surface_3));
            let outline = if down && chip.is_some() { 1.0 } else { 0.0 };
            let both = container(both).padding([1.0, if ground.is_some() { 6.0 } else { 0.0 }]).style(move |_| container::Style {
                background: ground.map(Into::into),
                border: iced::Border { radius: 4.0.into(), width: outline, color: theme::text() },
                ..container::Style::default()
            });
            head = head.push(container(both).center_x(cw));
        }
        container(head).height(HEAD_H).center_y(HEAD_H).into()
    }

    /// "off", over the row labels.
    fn super_off_button(&self) -> Element<'_, Message> {
        let (on, can) = self.super_is_off();
        let ink = if !can { theme::text_faint() } else if on { theme::text() } else { theme::text_dim() };
        let words = container(text("off").type_size(theme::CAPTION).color(ink)).center(Length::Fill);
        let b = button(words).width(LABEL_W - 10.0).height(HEAD_H).padding(0).style(theme::trigger(on && can)).on_press_maybe(can.then_some(msg(SuperMsg::Off)));
        let words = match (self.super_in_room(), can) {
            (true, true) => "the loop as it was played: no chord, its own key",
            (true, false) => "choose bars to loop in the room's roll: the chords and keys chosen here then transpose them",
            (false, _) => "no chord: every note as written",
        };
        container(tip(b, words, Position::Bottom)).width(LABEL_W).into()
    }

    /// The grid in a room `w` wide and `h` high: its rows fill it.
    fn super_cells(&self, w: f32, h: f32) -> Element<'_, Message> {
        let lit = self.super_lit();
        let held = self.midi_held();
        let (across, down) = (self.super_ui.look.line_v, self.super_ui.look.line_h);
        let cw = cell_w(w, across);
        let look = self.super_ui.bright.then(|| bright_look(&self.super_ui.look, self.super_ink()));
        let mut grid = Column::new().spacing(down);
        for ((k, cells), ch) in QUALITIES.iter().zip(&self.super_ui.cells).zip(row_heights(h, QUALITIES.len(), down)) {
            let label = text(k.label).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
            // Centred, on the line of the cells' words, as the panel's (a bright cell's are in
            // its middle).
            let foot = if self.super_ui.bright { 0.0 } else { BLOCK_FOOT };
            let label = container(label).center_x(LABEL_W).center_y(ch).padding(Padding { bottom: foot, ..Padding::ZERO });
            let mut line = Row::new().spacing(across).push(label);
            for c in cells {
                line = line.push(self.super_cell(c, look, &held, (cw, ch), lit.as_ref().is_some_and(|a| a.same(&c.chord))));
            }
            grid = grid.push(line);
        }
        grid.into()
    }

    /// A cell; `look`: bright, and how (none: the panel's dark one, which no display option but
    /// the dimming's switch touches); `held`: the notes that light it (see `midi_strength`).
    fn super_cell(&self, c: &Cell, look: Option<BrightLook>, held: &[u8], (w, h): (f32, f32), on: bool) -> Element<'_, Message> {
        let src = From::Cell(c.chord.clone());
        let hot = self.super_ui.hover.as_ref() == Some(&src);
        let bright = look.is_some();
        let near = match look {
            _ if self.super_ui.dim_off => 1.0,
            Some(_) => nearness_by(c.share, self.super_ui.look.dim_by),
            None => nearness(c.share),
        };
        let near = if held.is_empty() { near } else { near * super_chords::midi_strength(held, &c.chord.full(), c.chord.root) };
        let tones = c.chord.tones(self.super_meta().chords.voicing);
        // (An off-scale chord's bar shows all its notes, as in the panel; a bright cell too.)
        let inks = if c.share >= 1.0 && !bright { tones } else { c.chord.full() };
        let block = self.matrix_block(c.name.as_deref(), c.chord.root, &inks, CellLook { near, bright: look, round: self.super_ui.look.round() }, (on, 1.0, hot), (w, h));
        let plus = corner(Icon::Plus, hot.then(|| SuperMsg::Add(c.chord.clone())), h, bright);
        pressed(stack![block, plus].width(w).height(h).into(), src)
    }

    /// A scratchpad chord's or a row's block: its numeral and name in the key.
    pub(super) fn super_block(&self, a: &Abs, size: (f32, f32), on: bool, hot: bool) -> Element<'_, Message> {
        let (root, mode) = self.super_key();
        let tint = self.chord_tint(a.root);
        let inks = if self.look.prefs.note_colours.by_note() {
            a.tones(self.super_meta().chords.voicing).iter().map(|pc| root_ink(*pc)).collect()
        } else {
            Vec::new()
        };
        let label = match Scale::of(root, &mode) {
            Some(s) => abs_label(a, a.name_in(root, &mode), &s, size.0, tint),
            None => space().into(),
        };
        plain_block(label, on, 1.0, tint, inks, size, hot)
    }

    // ---- the scratchpad --------------------------------------------------------------------

    fn super_pad(&self, w: f32) -> Element<'_, Message> {
        let u = &self.super_ui;
        let pad = &self.super_meta().scratchpad;
        let n = pad.len();
        let fit = pad_rows(w, n);
        let (per, bw) = fit;
        let lit = self.super_lit();
        let at = match self.super_landing() {
            Some(Over::Pad(i)) => Some(i),
            _ => None,
        };
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        let line = || Row::new().spacing(1).align_y(Alignment::Center).height(PAD_H);
        let mut blocks = line();
        for (i, a) in pad.iter().enumerate() {
            if i > 0 && i % per == 0 {
                rows.push(std::mem::replace(&mut blocks, line()).into());
            }
            blocks = blocks.push(super::chord_panel::drop_line(at == Some(i), PAD_SLOT));
            let src = From::Pad(i);
            let hot = u.hover.as_ref() == Some(&src);
            let b = self.super_block(a, (bw, PAD_H), lit.as_ref().is_some_and(|l| l.same(a)), hot);
            let off = corner(Icon::Reset, hot.then(|| SuperMsg::Remove(src.clone())), PAD_H, false);
            blocks = blocks.push(pressed(stack![b, off].width(bw).height(PAD_H).into(), src));
        }
        blocks = blocks.push(super::chord_panel::drop_line(at == Some(n), PAD_SLOT));
        let hint = if n > 0 {
            ""
        } else if u.dragging {
            "drop it here"
        } else {
            "drag chords here from the grid, or press the + on one"
        };
        blocks = blocks.push(text(hint).type_size(theme::CAPTION).color(theme::text_faint()));
        rows.push(blocks.into());
        let h = rows.len() as f32 * (PAD_H + 2.0) + 6.0;
        let tray = container(Column::with_children(rows).spacing(2)).padding([4, 2]).width(Length::Fill).height(h).style(tray_style(at.is_some()));
        let tray = mouse_area(tray)
            .on_move(move |p| msg(SuperMsg::Over(Some(Over::Pad(pad_insertion(n, p.x - 2.0, p.y - 4.0, fit, PAD_H + 2.0))))))
            .on_exit(msg(SuperMsg::Over(None)));
        column![caption("scratchpad"), tray].spacing(4).into()
    }

    // ---- the progression rows --------------------------------------------------------------

    fn super_progressions(&self, w: f32) -> Element<'_, Message> {
        let rows = self.super_rows();
        let (_, _, bar) = self.super_time();
        let room = RowRoom::sheet(w);
        // (An edge held keeps the scale it was pressed at.)
        let scale = self.super_ui.edge.as_ref().map_or_else(|| per_beat(&rows, room.lane, bar), |e| e.per_beat);
        let add = tip(
            controls::action("+ row", Some(msg(SuperMsg::AddRow))),
            "another progression row: rows are alternatives, one plays at a time",
            Position::Top,
        );
        let head = row![caption("progressions"), space().width(Length::Fill), add].align_y(Alignment::Center);
        let mut col = column![head].spacing(4);
        for r in rows {
            col = col.push(self.super_progression(r, room, scale));
        }
        col.into()
    }

    /// A progression row, here and in the chord panel, at `scale` points a beat.
    pub(super) fn super_progression(&self, r: Progression, room: RowRoom, scale: f32) -> Element<'_, Message> {
        let at = self.super_playing().filter(|p| p.0 == Line::Row(r.id)).map(|p| p.1);
        let id = r.id;
        let some = !r.blocks.is_empty();
        let on = self.super_line_on(Line::Row(id));
        let play = play_button(on, some.then_some(SuperMsg::Play(id)));
        let name = self.super_name(Line::Row(id), &r.name, on, SuperMsg::Rename(id), room.name);
        let kept = !self.super_meta().progressions.is_empty();
        let part = tip(controls::action(if room.panel { "→" } else { "→ part" }, some.then_some(msg(SuperMsg::ToPart(id)))), "a new song part with this progression", Position::Top);
        let trash = tip(menu::icon_button(Icon::Trash, 12.0, kept.then_some(msg(SuperMsg::DeleteRow(id))), false), "delete the row", Position::Top);
        let tools = row![space().width(Length::Fill), part, trash].spacing(4).align_y(Alignment::Center).width(room.tools);
        room.line(play, name, self.super_lane(PartRef::Row(id), r, room.lane, scale, at), tools.into())
    }

    /// The name of a row or a structure, `w` wide: a press on it renames it (`rename`).
    pub(super) fn super_name(&self, line: Line, name: &str, on: bool, rename: SuperMsg, w: f32) -> Element<'_, Message> {
        let name: Element<'_, Message> = match self.super_ui.renaming.as_ref().filter(|n| n.0 == line) {
            Some((_, typed)) => text_input("name", typed)
                .id(super::super_matrix::NAME_ID)
                .on_input(|t| msg(SuperMsg::Name(t)))
                .on_submit(msg(SuperMsg::NameDone))
                .ruled(theme::TEXT_SM, [2.0, 4.0])
                .into(),
            None => {
                let words = text(name.to_string())
                    .type_size(theme::TEXT_SM)
                    .color(if on { theme::text() } else { theme::text_dim() })
                    .wrapping(text::Wrapping::None);
                tip(
                    mouse_area(container(words).width(w).clip(true)).on_press(msg(rename)).interaction(Interaction::Text),
                    "rename",
                    Position::Top,
                )
            }
        };
        container(name).width(w).into()
    }

    /// A row's lane: its bar lines, its blocks as long as they last, where a chord dropped
    /// lands, where it plays.
    /// (`part`: what it is the lane of; a song part is drawn as a row, see `panel_parts`.)
    pub(super) fn super_lane(&self, part: PartRef, r: Progression, w: f32, scale: f32, at: Option<f64>) -> Element<'_, Message> {
        let (_, _, bar) = self.super_time();
        let u = &self.super_ui;
        let h = ROW_H - 4.0;
        let bar_w = bar as f32 * scale;
        let bars = ((w / bar_w.max(1.0)) as usize).min(128);
        let mut lines = Row::new();
        for _ in 0..bars {
            lines = lines
                .push(space().width((bar_w - 1.0).max(0.0)))
                .push(container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line())));
        }
        let edge = u.edge.as_ref().filter(|e| e.part == part);
        let playing = at.and_then(|b| r.block_at(b));
        let drop_at = match self.super_landing() {
            Some(Over::Row(id, i)) if PartRef::Row(id) == part => Some(i),
            Some(Over::Part(id, i)) if PartRef::Part(id) == part => Some(i),
            _ => None,
        };
        let keys = self.part_keys(part);
        let mut blocks = Row::new().height(h);
        for (i, b) in r.blocks.iter().enumerate() {
            blocks = blocks.push(self.super_held(part, i, (&b.chord, keys.get(i).cloned().flatten()), held(edge, i, b.beats), scale, playing == Some(i), drop_at == Some(i)));
        }
        blocks = blocks.push(super::chord_panel::drop_line(drop_at == Some(r.blocks.len()), PAD_SLOT));
        let hint = if r.blocks.is_empty() { "drag chords here" } else { "" };
        blocks = blocks.push(container(text(hint).type_size(theme::CAPTION).color(theme::text_faint())).center_y(h));
        let x = at.map(|b| b as f32 * scale);
        let head: Element<'_, Message> = match x {
            Some(x) => row![space().width(x), container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::text()))].into(),
            None => space().into(),
        };
        let lane = container(stack![container(lines).clip(true).width(w), blocks, head].width(w).height(h))
            .width(w)
            .height(h)
            .clip(true)
            .style(tray_style(drop_at.is_some()));
        mouse_area(lane)
            .on_move(move |p| msg(SuperMsg::Over(Some(place_in(part, row_insertion(&r, p.x, scale))))))
            .on_exit(msg(SuperMsg::Over(None)))
            .into()
    }

    /// Block `i` of `part`, `beats` long, its right edge to drag; edged while its transition is
    /// shown (see `panel_parts`).
    #[allow(clippy::too_many_arguments)]
    fn super_held(&self, part: PartRef, i: usize, (a, key): (&Abs, Option<(String, iced::Color)>), beats: f64, scale: f32, on: bool, drop: bool) -> Element<'_, Message> {
        let w = (beats as f32 * scale).max(4.0);
        let h = ROW_H - 4.0;
        let src = block_of(part, i);
        let hot = self.super_ui.hover.as_ref() == Some(&src);
        let size = ((w - 1.0).max(3.0), h);
        let body = if a.is_rest() { rest_block(size, on, hot, key) } else { self.super_block(a, size, on, hot) };
        let picked = self.is_picked(part, i);
        let body = stack![
            body,
            container(space()).width(size.0).height(size.1).style(move |_| container::Style {
                border: iced::Border {
                    color: if picked { theme::text() } else { iced::Color::TRANSPARENT },
                    width: 1.0,
                    radius: theme::BLOCK_RADIUS.into(),
                },
                ..container::Style::default()
            })
        ];
        let off = corner(Icon::Reset, (hot && w > 30.0).then(|| SuperMsg::Remove(src.clone())), h, false);
        // The edge under the pointer takes a press before the block does.
        let grip = mouse_area(space().width(EDGE_W.min(w / 2.0)).height(h))
            .on_press(msg(edge_of(part, i, scale)))
            .interaction(Interaction::ResizingHorizontally);
        let mark = super::chord_panel::drop_line(drop, PAD_SLOT);
        let over = row![mark, container(off).width(Length::Fill), grip].height(h);
        let b = stack![container(body).width(w), over].width(w).height(h);
        mouse_area(b)
            .on_press(msg(SuperMsg::Press(src.clone())))
            .on_release(msg(SuperMsg::Click(src.clone())))
            .on_right_press(msg(SuperMsg::Remove(src.clone())))
            .on_enter(msg(SuperMsg::Hover(src.clone())))
            .on_exit(msg(SuperMsg::HoverOut(src)))
            .into()
    }
}

/// A stretch of a song part with the chords off: a gap, or the `key` it is in (its words, its
/// root's colour).
fn rest_block<'a>((w, h): (f32, f32), on: bool, hot: bool, key: Option<(String, iced::Color)>) -> Element<'a, Message> {
    if let Some((words, tint)) = key {
        let words = crate::ui::toolbar::cut_in(&words, (w - 8.0).max(0.0), |s| theme::text_w(s, theme::CAPTION));
        let ink = if on { theme::text() } else { theme::text_dim() };
        let word = text(if w >= 24.0 { words } else { String::new() }).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
        return super::chords::plain_block(word.into(), on, 1.0, Some(tint), Vec::new(), (w, h), hot);
    }
    let ink = if on || hot { theme::text_dim() } else { theme::text_faint() };
    let word = text(if w >= 24.0 { "off" } else { "" }).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
    container(word)
        .center_x(w)
        .center_y(h)
        .clip(true)
        .style(|_| container::Style {
            border: iced::Border { color: theme::line_strong(), width: 1.0, radius: theme::BLOCK_RADIUS.into() },
            ..container::Style::default()
        })
        .into()
}

/// A row's or a structure's play button (none: it has nothing to play).
pub(super) fn play_button<'a>(on: bool, play: Option<SuperMsg>) -> Element<'a, Message> {
    let play = menu::icon_button(if on { Icon::Pause } else { Icon::Play }, 12.0, play.map(msg), on);
    tip(play, "play this round and round: with the song running the tracks follow it", Position::Top)
}

/// A block's length as shown: the one held at its edge as dragged.
fn held(edge: Option<&Edge>, i: usize, beats: f64) -> f64 {
    edge.filter(|e| e.i == i).map_or(beats, |e| e.beats)
}

/// How much of its colours a chord with `share` of its notes in the scale keeps: all in it; out of
/// it the panel's off-scale rows' ([`OFF_NEAR`]) with one note out, down to three fifths of that.
pub fn nearness(share: f32) -> f32 {
    if share >= 1.0 { 1.0 } else { OFF_NEAR * (0.6 + 0.6 * share).min(1.0) }
}

/// [`nearness`] with the dimming's strength `by`: 0 none, one half as it is, 1 nearly all gone.
pub fn nearness_by(share: f32, by: f32) -> f32 {
    nearness(share).powf(2.0 * by)
}

pub fn font_weight(w: NameWeight) -> iced::font::Weight {
    use iced::font::Weight;
    match w {
        NameWeight::Light => Weight::Light,
        NameWeight::Regular => Weight::Normal,
        NameWeight::Medium => Weight::Medium,
        NameWeight::Semibold => Weight::Semibold,
        NameWeight::Bold => Weight::Bold,
    }
}

/// The display options as the bright cells take them. The shades' factors: a fifth of the
/// slider is the plain bright look's.
pub fn bright_look(l: &SheetLook, ink: iced::Color) -> BrightLook {
    let weight = |w: Option<NameWeight>| w.map(font_weight);
    let ink = match l.ink_mode {
        InkMode::Auto => Ink::Tinted { tint: l.dark_tint, flip: l.flip },
        InkMode::HighContrast => Ink::Contrast,
        InkMode::Fixed => Ink::Fixed(ink),
    };
    BrightLook { font: l.font, root_weight: weight(l.root_weight), name_weight: weight(l.name_weight), ink, root_shade: 5.0 * l.root_shade, mix_shade: 5.0 * l.mix_shade, dim: l.global_dim, round: l.round() }
}

/// A chord panel control's message from this window: a right click's move menu opens here.
pub(super) fn here(m: Message) -> Message {
    match m {
        Message::Bound(e) if e.spot().is_some() => msg(SuperMsg::Context(e)),
        m => m,
    }
}

/// So, in the piano room: the edits are its document's; nothing there can be automated.
pub(super) fn in_room(m: Message) -> Message {
    match m {
        Message::Chords(ChordMsg::Panel(PanelMsg::HoverPlay)) => m,
        Message::Bound(e) if e.spot().is_none() => e.apply.map_or_else(|| msg(SuperMsg::Nothing), |a| in_room(*a)),
        Message::Chords(c) => msg(SuperMsg::RoomChords(c)),
        _ => msg(SuperMsg::Nothing),
    }
}

/// A column's width in a room `w` wide, the columns `gap` apart.
pub fn cell_w(w: f32, gap: f32) -> f32 {
    ((w - LABEL_W - 12.0 * gap) / 12.0).floor().max(20.0)
}

/// The heights of `n` rows, `gap` apart, filling a room `h` high, in whole points (what is left over goes to
/// the first ones, a point each); below the least they keep it, and the grid scrolls.
pub fn row_heights(h: f32, n: usize, gap: f32) -> impl Iterator<Item = f32> {
    let room = (h - gap * n.saturating_sub(1) as f32).max(0.0).floor() as usize;
    let (each, over) = (room / n.max(1), room % n.max(1));
    let fits = each as f32 >= CELL_MIN_H;
    (0..n).map(move |i| if fits { (each + usize::from(i < over)) as f32 } else { CELL_MIN_H })
}

/// A chord to click, drag and rest on; a right-click puts it in the scratchpad (from the grid)
/// or takes it away (in the scratchpad).
pub(super) fn pressed(e: Element<'_, Message>, src: From) -> Element<'_, Message> {
    let right = match &src {
        From::Cell(a) => SuperMsg::Add(a.clone()),
        _ => SuperMsg::Remove(src.clone()),
    };
    mouse_area(e)
        .on_press(msg(SuperMsg::Press(src.clone())))
        .on_release(msg(SuperMsg::Click(src.clone())))
        .on_right_press(msg(right))
        .on_enter(msg(SuperMsg::Hover(src.clone())))
        .on_exit(msg(SuperMsg::HoverOut(src)))
        .interaction(Interaction::Pointer)
        .into()
}

/// The scratchpad's and a row's tray; `over`: a chord would drop in it.
pub(super) fn tray_style(over: bool) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        border: iced::Border {
            color: if over { theme::fade(theme::accent(), 0.7) } else { theme::line() },
            width: 1.0,
            radius: theme::RADIUS_SM.into(),
        },
        ..container::Style::default()
    }
}
