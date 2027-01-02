//! The panel on the right: a compact mixer on top, the inspector of one channel under it.
//!
//! The mixer: a strip per instrument (arrangement order), then the audio tracks (top to bottom as
//! in the editor), then the drums, then the main output.
//! Three hairline wires run across the strips, the mute, the solo and the pan line, each ending
//! in its word above the main output. On them each strip's controls sit like beads: mute and solo
//! as LED circles (hollow off, lit on), the pan as a short tick crossing its wire where it pans
//! (drag it; a click opens it full size). Under them a thin fader whose track carries the
//! channel's meter, and the track's play/stop as a bare glyph (it stops at once and starts on the
//! next bar, see `track_stops`). The main output's fader is a stereo meter-fader over the word
//! "main". Over the strips, "connected devices" (see `rig`), a hairline between.
//!
//! One panel. Its upper part (devices, strips, the tabs: a dot per channel in its colour) has a
//! lighter wash; the inspected channel's dot drops a short line onto a line across the panel in
//! the same colour, which closes the upper part, and the inspector hangs from it.
//!
//! The inspector, on the dark ground, its sections parted by hairlines (no cards), every row on
//! one left and one right edge (buttons' grounds hang into the margin, see `hang`): an
//! instrument's sound (its chooser; the built-in synth's filter pads, oscillators, envelopes and
//! output in dense rows; or a hosted plugin's window), the drum pads (a level fader per pad with
//! its mute; the chosen pad's tune, decay and pan), an audio track's playback (loop or one-shot,
//! its loop length or its pitch), or the main output; and under each, its effects.

use crate::ui::section_tabs;
use crate::ui::theme::Typeset as _;
use super::Tangents;
use super::bind::pad_press;
use super::hotspots::{HotMsg, RowKind};
use super::mixer::{MixMsg, Target, TuneKey};
use crate::app::{Message, Part};
use crate::model::mix::{Channel, SoftMeter, db_text, db_to_pos, pan_text, send_db, send_text};
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::fader::{self, Fader};
use crate::ui::flame::{Flame, flame};
use crate::ui::chevron;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption, item};
use crate::ui::pads;
use crate::ui::pan::{self, Pan};
use crate::ui::popover::{Align, anchored};
use crate::ui::synth_pane::readout;
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::xy::{self, Xy};
use iced::widget::{Column, Row, button, column, container, row, space, stack, text};
use iced::{Alignment, Color, Element, Length, Padding};
use soundcraft_dsp::plugins::basics::BASICS_INFO;
use soundcraft_dsp::plugins::chop::CHOP_INFO;
use soundcraft_dsp::plugins::dub::{DUB_INFO, MODES};
use soundcraft_dsp::plugins::duck::DUCK_INFO;
use soundcraft_dsp::plugins::space::SPACE_INFO;
use soundcraft_dsp::plugins::stack::STACK_INFO;
use soundcraft_dsp::{ParamInfo, PluginInfo};

/// A mixer strip's width, and the least it narrows to when the window leaves the panel no more
/// room; its fader's height; a wire row's height (mute, solo), the play/stop row's and the tab
/// pill's.
const STRIP_W: f32 = 34.0;
const STRIP_MIN_W: f32 = 16.0;
const STRIP_FADER_H: f32 = 120.0;
const WIRE_ROW_H: f32 = 13.0;
const PLAY_ROW_H: f32 = 22.0;
/// The play/stop glyph's size (no circle round it): the triangle this tall, the square
/// `icons::STOP_SIDE` of it.
const PLAY_GLYPH: f32 = 15.0;
/// The pan wire's distance under the solo wire: the pan sits midway between solo and the
/// fader's top, the rows' rhythm even.
const PAN_GAP: f32 = 11.0;
/// The tabs under the mixer: a dot per channel; the inspected one's line drops from it.
const TAB_DOT: f32 = 9.0;
const TAB_ROW_H: f32 = 16.0;
const TAB_DROP: f32 = 11.0;
/// The mixer's tabs sit this much lower than a tab row would (clear of the strips' play/stop
/// buttons above); each dot's target runs the whole of that and as far again under the dot (a
/// tab row tall and twice this: the dot at its middle), its strip's width, and the drop's room
/// under it is that much shorter (from the dot down to the line across, as long as ever).
const MIX_TAB_LOWER: f32 = 7.0;
pub(super) const MIX_TAB_H: f32 = TAB_ROW_H + 2.0 * MIX_TAB_LOWER;
const MIX_TAB_FOOT: f32 = TAB_DROP - MIX_TAB_LOWER;
/// The id of a mixer tab's target (what the window's geometry tests measure).
pub(super) const MIX_TAB_ID: &str = "mixer.tab";
/// The inspected channel's lines (its dot's drop, the line across): its colour this strong.
const TAB_LINE: f32 = 0.85;
/// How far an option row's words sit inside its button (its horizontal padding).
pub(super) const ROW_INSET: f32 = 6.0;
/// The room a chevron glyph leaves on its right inside its icon box.
pub(super) const CHEVRON_MARGIN: f32 = 2.5;
/// The inspector's right margin inside its scrollable: the room its scrollbar floats in, out at
/// the panel's edge, clear of the controls (the content's right edge is the panel's padding,
/// [`INSPECTOR_EDGE`] + this, as the mixer's above).
pub(super) const INSPECTOR_RIGHT: f32 = 22.0;
/// The panel's own margin right of the inspector's scrollable: next to none, so the scrollbar's
/// thumb runs `RAIL_INSET` inside the panel's rounded edge (its ends inside the corners: the
/// scrollable stops a panel padding above the foot, where the corner's curve begins).
pub(super) const INSPECTOR_EDGE: f32 = 1.0;
/// A wave row's label (1, 2) and the gap after it.
const WAVE_LABEL: f32 = 10.0;
const WAVE_GAP: f32 = 6.0;
/// The inspector's left margin.
const INSPECTOR_LEFT: f32 = theme::PANEL_PAD - 1.0;
/// How far the scrollbar's (thick) thumb's right edge sits inside the panel's 1-point border.
#[cfg(test)]
pub(super) const RAIL_INSET: f32 = INSPECTOR_EDGE + (theme::SCROLL_RAIL + 2.0 * theme::SCROLL_MARGIN - theme::SCROLL_THUMB) / 2.0;
/// How much wider the main output's strip is than a track's (its stereo meter), and the most.
const MAIN_EXTRA_W: f32 = 10.0;
const MAIN_MAX_W: f32 = 44.0;
/// The hairline between the instruments' strips and the others, with its margins.
const SEPARATOR_W: f32 = 9.0;
/// The hotspots' tab: its flame's cell at the left of the channels' dots, and the flame's size.
const FLAME_W: f32 = 16.0;
const FLAME: f32 = 14.0;
/// The panel's own margins, left and right (see `panel`).
const PANE_CHROME: f32 = theme::PANEL_PAD + (theme::PANEL_PAD - 6.0);
/// The least the editors keep when the panel widens: the panel gives way below that (it never
/// gets narrower than `theme::PANE_W`, the window not narrower than its minimum).
pub const MIN_CENTRAL_W: f32 = 480.0;

/// The panel's width for `strips` mixer strips when it and the editors share `room`: wide
/// enough for every strip at its full width, never narrower than `theme::PANE_W`, and never
/// taking the editors below [`MIN_CENTRAL_W`] (then the strips narrow instead). Nothing in it
/// scrolls sideways.
pub fn pane_width(strips: usize, room: f32) -> f32 {
    let want = (strips as f32 * STRIP_W + MAIN_EXTRA_W + SEPARATOR_W + PANE_CHROME).ceil().max(theme::PANE_W);
    want.min((room - MIN_CENTRAL_W).max(theme::PANE_W))
}

/// A track strip's width when `strips` (the main output's with them) share a panel `pane_w` wide.
pub fn strip_width(strips: usize, pane_w: f32) -> f32 {
    ((pane_w - PANE_CHROME - SEPARATOR_W - MAIN_EXTRA_W) / strips.max(1) as f32).floor().clamp(STRIP_MIN_W, STRIP_W)
}

/// The main output's strip width beside track strips `w` wide.
pub fn main_width(w: f32) -> f32 {
    (w + MAIN_EXTRA_W).min(MAIN_MAX_W)
}

/// A strip's height, top to bottom: the three wires, the fader, play/stop (the tab's dot sits
/// under the mixer's panel, see `tabs`).
#[cfg(test)]
pub fn strip_height() -> f32 {
    2.0 * WIRE_ROW_H + PAN_GAP + pan::HEIGHT + STRIP_FADER_H + 4.0 + PLAY_ROW_H
}

/// A hairline wire across a cell (the mute, solo or pan line).
fn wire<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(pan::wire())).into()
}

/// A cell `h` tall with the wire through its middle and `mark` on it.
fn on_wire<'a>(h: f32, mark: Element<'a, Message>) -> Element<'a, Message> {
    iced::widget::stack![container(wire()).height(h).center_y(h), container(mark).width(Length::Fill).height(h).center(Length::Fill)].into()
}

/// A parameter fader in the inspector.
pub(super) const PARAM_W: f32 = 52.0;
pub(super) const PARAM_H: f32 = 90.0;
/// The built-in synth's faders' height (their travel at least 56).
const SYNTH_FADER_H: f32 = 88.0;

fn mix(m: MixMsg) -> Message {
    Message::Mix(m)
}

fn fx_filter(s: String) -> Message {
    Message::Mix(MixMsg::FxFilter(s))
}

/// A parameter's fader: its travel, zero, label and readout.
fn param_fader(p: &ParamInfo, v: f32, label: &str) -> Fader {
    let mut f = Fader::new(p.to_normalized(v), readout(p, v));
    f.origin = if p.min < 0.0 && p.max > 0.0 { p.to_normalized(0.0) } else { 0.0 };
    f.label = Some(label.to_string());
    f.width = PARAM_W;
    f.height = PARAM_H;
    f
}

/// tg-chop's filter faders' width.
pub(in crate::app) const CHOP_FADER_W: f32 = 26.0;

/// A filter's corner: "150 hz", "1.2 khz".
fn chop_hz(hz: f32) -> String {
    if hz >= 1000.0 { format!("{:.1} khz", hz / 1000.0) } else { format!("{hz:.0} hz") }
}

/// The inspector's option rows are buttons whose words sit `ROW_INSET` inside their ground:
/// pulled out by as much, the words share the inspector's left edge and the chevrons its right
/// one (the ground on hover hangs into the margin); `top` lifts it (the first rows under the
/// head).
fn row_edge(e: Element<'_, Message>, top: f32) -> Element<'_, Message> {
    container(e).padding(Padding { left: -ROW_INSET, right: INSPECTOR_RIGHT - ROW_INSET - CHEVRON_MARGIN, top, bottom: 0.0 }).into()
}

/// The inspector's content's padding: its right margin for the scrollbar, a little under it.
const INSPECTOR_PAD: Padding = Padding { bottom: 4.0, right: INSPECTOR_RIGHT, top: 0.0, left: 0.0 };

/// A hairline between the inspector's sections.
fn rule<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())).into()
}

/// `e` pulled out by `left` and `right`: a row of buttons whose glyphs sit that far inside
/// their grounds, so the glyphs meet the inspector's edges (the grounds hang into the margin).
pub(in crate::app) fn hang<'a>(e: impl Into<Element<'a, Message>>, left: f32, right: f32) -> Element<'a, Message> {
    container(e).padding(Padding { left: -left, right: -right, ..Padding::ZERO }).into()
}

/// The room over the "add fx" row, on top of the column's own gap.
const ADD_FX_GAP: f32 = 10.0;

/// The "add fx" row's look: a chord block's (its edge, its ink, lit while its list is open) on
/// the secondary background.
fn add_fx_style(open: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let block = theme::chord_block(open, 0.6, None);
    move |t, status| {
        let mut s = block(t, status);
        if !open {
            s.background = Some(iced::Background::Color(theme::secondary_bg()));
        }
        s
    }
}

/// A pad's footer of toggles (see `pads::footed`): `items` in a row wrapped onto more lines
/// where the pad is narrow, the toggles' LEDs on the pad's edges (their grounds hang out by
/// their inset).
fn pad_foot<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    hang(Row::with_children(items).spacing(2).align_y(Alignment::Center).wrap().vertical_spacing(2), TOGGLE_INSET, TOGGLE_INSET)
}

/// The inspector's head (see `inspector_head`): its name's line, its action strip (an icon
/// button's height) and the room between them; as tall as the sends' pad.
const HEAD_NAME_H: f32 = 20.0;
const HEAD_STRIP_H: f32 = 27.0;
const HEAD_LINE_GAP: f32 = 4.0;
/// The matrix' mark beside the colour (its ring about two thirds of it), and its id for the tests.
const MATRIX_MARK: f32 = 24.0;
pub(super) const MATRIX_MARK_ID: &str = "head.matrix";
const HEAD_ACTION_GAP: f32 = 2.0;
pub(super) const HEAD_H: f32 = xy::HEIGHT;
/// The room under the "midi out" row (channel, port) while it shows.
const MIDI_DETAIL_GAP: f32 = 8.0;
/// The "midi out" toggle's words sit this far inside its ground (its padding): pulled out by as
/// much, they end on the words' column's right edge, beside the sends pad.
pub(super) const TOGGLE_INSET: f32 = 6.0;
/// Mute and solo on the name's line, about as wide as they show (see `Tangents::mute_solo`): a
/// long name is cut short to them.
const MUTE_SOLO_W: f32 = 96.0;

/// The inspector's tabs with their room above ([`section_tabs::ABOVE`], the column's own gap a part
/// of it), out over its left margin.
fn over_tabs(tabs: Element<'_, Message>) -> Element<'_, Message> {
    container(tabs).padding(Padding { top: section_tabs::ABOVE - theme::CARD_GAP, left: -INSPECTOR_LEFT, ..Padding::ZERO }).into()
}

/// What a source chooser ([`Tangents::source_menu`]) offers before the other tracks.
struct First {
    /// The words for none of them.
    none: &'static str,
    /// A contraption's "manually": its message.
    manually: Option<Message>,
    /// Whether the other tracks follow.
    tracks: bool,
}

impl From<&'static str> for First {
    fn from(none: &'static str) -> First {
        First { none, manually: None, tracks: true }
    }
}

/// A panel's folding section named `key`, scrolled into view as it opens (see `ui::unfold`).
pub(super) fn unfolding<'a>(key: impl Into<String>, open: bool, e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let key = key.into();
    crate::ui::unfold::unfold(key.clone(), open, Message::Unfolded(key), e)
}

impl Tangents {
    pub(super) fn panel(&self) -> Element<'_, Message> {
        if !self.view.synth_open {
            // Folded: its ground's edge, which (with the margin beside it) shows it again.
            return container(space()).width(theme::PANE_HANDLE_W).height(Length::Fill).style(theme::panel).into();
        }
        self.panel_open()
    }

    /// The panel as it shows open (in its place, or peeking over the editors: see
    /// `inspector_tabs`).
    pub(super) fn panel_open(&self) -> Element<'_, Message> {
        // One panel. Its upper part, a lighter wash: the connected devices, a hairline, the
        // strips and their tabs (the hotspots' flame at the left), down to the inspected
        // channel's line, which closes it.
        // A strip's auto-automate lane opens under the strips, over their tabs (no height at rest).
        let strip_lane = self.auto_slot_for(|r| r.key.starts_with(super::autoauto::MIXER));
        let top = container(column![self.connected_section(), rule(), column![self.mixer(), column![strip_lane, self.tabs()]].spacing(4)].spacing(theme::CARD_GAP))
            .padding(Padding { top: theme::PANEL_PAD - 7.0, right: theme::PANEL_PAD - 7.0, bottom: 0.0, left: theme::PANEL_PAD - 1.0 })
            .width(Length::Fill)
            .style(theme::mixer_lift);
        let body: Element<'_, Message> = if self.hot_in_place() {
            // The hotspots (see `hotspots`) where the inspector was, scrolling as it does.
            self.hot_list(super::autoauto::INSPECTOR_SCROLL)
        } else if self.hot_column() {
            // Two columns: the hotspots for good on the left, the inspector (tabs) on the right.
            row![container(self.hot_list(super::inspector_tabs::HOT_SCROLL)).width(self.col_inner_w()), self.tabbed_inspector()]
                .spacing(theme::PANEL_PAD - 1.0)
                .into()
        } else if self.two_cols() {
            self.two_column_inspector()
        } else {
            self.tabbed_inspector()
        };
        let bottom = container(body)
            .padding(Padding {
                right: INSPECTOR_EDGE,
                top: theme::PANEL_PAD - 5.0,
                bottom: theme::PANEL_PAD - 1.0,
                left: INSPECTOR_LEFT,
            })
            .width(Length::Fill)
            .height(Length::Fill);
        let panel = container(column![top, self.tab_line(), bottom]).padding(1).width(self.view.pane_w).height(Length::Fill).style(theme::panel);
        // Its left edge, dragged: one column or two.
        let edge = crate::ui::pane_snap::view(self.two_cols(), self.two_fits(), |two| Message::Insp(super::inspector_tabs::InspMsg::Columns(two)));
        stack![panel, edge].into()
    }

    /// A column's width inside the panel's margins (the left one in two columns; the one).
    fn col_inner_w(&self) -> f32 {
        self.col_w() - 2.0 - (theme::PANEL_PAD - 1.0) - INSPECTOR_EDGE
    }

    /// The inspector's whole width inside the panel's margins (both columns and their gutter).
    fn insp_inner_w(&self) -> f32 {
        self.view.pane_w - 2.0 - (theme::PANEL_PAD - 1.0) - INSPECTOR_EDGE
    }

    /// The hotspots' head over their list, the list scrolling (its scrollable `id`).
    fn hot_list(&self, id: &'static str) -> Element<'_, Message> {
        let head = container(self.hotspots_head()).padding(Padding { right: INSPECTOR_RIGHT, ..Padding::ZERO });
        let list = container(self.hotspots_panel()).padding(INSPECTOR_PAD).width(Length::Fill);
        column![head, theme::scroll(list).style(theme::inspector_scroller).id(id).height(Length::Fill)].spacing(theme::CARD_GAP).into()
    }

    /// The inspector's head, fixed over its list: its name, actions and sends pad, and the sends
    /// pad's auto-automate lane under it (no height at rest). `split`: its toggles in the head's
    /// right column instead (two columns: see [`Self::head_right`]).
    fn head_block(&self, split: bool) -> Element<'_, Message> {
        column![
            container(self.inspector_head(split)).padding(Padding { right: INSPECTOR_RIGHT, ..Padding::ZERO }),
            container(self.auto_slot(&self.sends_host(self.tab()))).padding(Padding { right: INSPECTOR_RIGHT, ..Padding::ZERO })
        ]
        .into()
    }

    /// The rows under the head, over the tabs: an audio track's line, the three-way switch (its
    /// slot empty where it is in the head: `switch` false) and its open panel.
    fn head_rows(&self, switch: bool) -> Column<'_, Message> {
        let mut list = Column::new().spacing(theme::CARD_GAP);
        // An audio track's line is words, not a button: on the inspector's own edge.
        if let Some(r) = self.audio_row() {
            list = list.push(container(r).padding(Padding { top: -4.0, right: INSPECTOR_RIGHT, ..Padding::ZERO }));
        }
        if let Some(r) = self.track_head(switch) {
            list = list.push(row_edge(r, -4.0));
        }
        list
    }

    /// The sound tab's content: the chooser, a "midi out" track's device, the instrument's (or
    /// the drum sampler's, the playback's, main's aux returns') rows, the 3D object experiment.
    fn sound_content(&self) -> Element<'_, Message> {
        let mut inspector = Column::new().spacing(theme::CARD_GAP).padding(INSPECTOR_PAD);
        if let Some(d) = self.inspected_track().and_then(|t| self.device_section(t)) {
            inspector = inspector.push(d);
        }
        inspector = inspector.push(self.inspector());
        if let Some(o) = self.object_section() {
            inspector = inspector.push(rule()).push(o);
        }
        let mut col = Column::new().spacing(theme::CARD_GAP);
        if let Some(c) = self.sound_chooser() {
            col = col.push(row_edge(c, 0.0));
        }
        col.push(inspector).into()
    }

    /// The fx tab's content: the channel's effects.
    fn fx_content(&self) -> Element<'_, Message> {
        container(self.effects()).padding(INSPECTOR_PAD).width(Length::Fill).into()
    }

    /// One column: the head, then (scrolling together, so a short window leaves a control's
    /// auto-automate lane room: see `autoauto::reveal_offset`) its rows, the tabs and the shown
    /// tab's content; the other tab's slot is empty (the tree keeps its shape). Main has no
    /// switch: its inserts, then its aux sends (its sound side) under them.
    fn tabbed_inspector(&self) -> Element<'_, Message> {
        use super::inspector_tabs::InspTab;
        let empty = || -> Element<'_, Message> { container(space()).height(0).width(Length::Fill).into() };
        let main = self.tab() == Channel::Main;
        let (sound, fx) = match self.view.insp_tab {
            _ if main => (self.fx_content(), column![rule(), self.sound_content()].spacing(theme::CARD_GAP).into()),
            InspTab::Sound => (self.sound_content(), empty()),
            InspTab::Fx => (empty(), self.fx_content()),
        };
        let switch: Element<'_, Message> = if main { empty() } else { over_tabs(self.insp_switch_row((INSPECTOR_LEFT, INSPECTOR_RIGHT))) };
        // The list reaches over the panel's left margin (its rows inside it as before), so that
        // the tabs' lines run from edge to edge.
        // The tabs stay at the list's top once it is scrolled past them (see `ui::sticky`).
        let under = column![sound, fx].spacing(theme::CARD_GAP).into();
        let list = crate::ui::sticky::sticky(self.head_rows(true).into(), switch, under, theme::CARD_GAP, section_tabs::ABOVE - theme::CARD_GAP);
        let list = container(list).padding(Padding { left: INSPECTOR_LEFT, ..Padding::ZERO });
        let list = theme::scroll(list).style(theme::inspector_scroller).id(super::autoauto::INSPECTOR_SCROLL).height(Length::Fill);
        column![self.head_block(false), hang(list, INSPECTOR_LEFT, 0.0)].spacing(theme::CARD_GAP).into()
    }

    /// Two columns: the head across both (its name, actions and sends pad over the left column,
    /// its toggles and three-way switch over the right: see [`Self::head_right`]), the switch
    /// across both under it (each word over its column), then the sound on the left and the fx
    /// on the right, each scrolling on its own. Main has no switch: its inserts on the left, its
    /// aux sends (its sound side) on the right.
    fn two_column_inspector(&self) -> Element<'_, Message> {
        use super::inspector_tabs::FX_SCROLL;
        let main = self.tab() == Channel::Main;
        let gutter = theme::PANEL_PAD - 1.0;
        let (lw, rw) = (self.col_inner_w(), self.insp_inner_w() - self.col_inner_w() - gutter);
        let right_pad = Padding { right: INSPECTOR_RIGHT, ..Padding::ZERO };
        let head = row![container(self.head_block(true)).width(lw), container(self.head_right()).padding(right_pad).width(Length::Fill)].spacing(gutter);
        let switch: Element<'_, Message> = if main {
            container(space()).height(0).width(Length::Fill).into()
        } else {
            over_tabs(self.insp_switch_wide(lw - INSPECTOR_RIGHT, rw - INSPECTOR_RIGHT, (INSPECTOR_LEFT, INSPECTOR_RIGHT)))
        };
        let (sound, fx) = if main { (self.fx_content(), self.sound_content()) } else { (self.sound_content(), self.fx_content()) };
        let left = theme::scroll(self.head_rows(false).push(sound)).style(theme::inspector_scroller).id(super::autoauto::INSPECTOR_SCROLL).width(lw).height(Length::Fill);
        let right = theme::scroll(fx).style(theme::inspector_scroller).id(FX_SCROLL).width(Length::Fill).height(Length::Fill);
        column![head, switch, row![left, right].spacing(gutter).height(Length::Fill)].spacing(theme::CARD_GAP).into()
    }

    /// Two columns: the head's right column, as tall as the head: on the name's line the track's
    /// mute and solo, its "midi out" and the hotspots' column's flame, at the right; on the icon
    /// strip's line the three-way switch (overrides, variance, code pattern), the column's width.
    /// Each where the channel has none: an empty slot (the tree keeps its shape).
    fn head_right(&self) -> Element<'_, Message> {
        let ch = self.tab();
        let none = || -> Element<'_, Message> { space().width(0).into() };
        let midi = self.inspected_track().map_or_else(none, |t| hang(self.midi_out_toggle(t), 0.0, TOGGLE_INSET));
        let flame = if ch == Channel::Main { none() } else { self.hot_toggle() };
        let line = row![space().width(Length::Fill), self.mute_solo(ch).unwrap_or_else(none), midi, flame].spacing(8).align_y(Alignment::Center);
        let switch = self.head_switch_alone().unwrap_or_else(none);
        column![
            container(line).height(HEAD_NAME_H).align_y(Alignment::Center),
            container(switch).width(Length::Fill).height(HEAD_STRIP_H).align_y(Alignment::Center)
        ]
        .spacing(HEAD_LINE_GAP)
        .height(HEAD_H)
        .into()
    }

    /// The panel and the window's margin right of it: the margin (and, folded, the panel's
    /// ground left of it) is the panel's fold, its chevron in the margin's middle (see
    /// `ui::pane_edge`).
    pub(super) fn pane_with_edge(&self) -> Element<'_, Message> {
        let folded = !self.view.synth_open;
        let lead = if folded { theme::PANE_HANDLE_W } else { 0.0 };
        let wheel = (!folded).then_some(Message::MarginWheel as fn(iced::mouse::ScrollDelta) -> Message);
        let edge = crate::ui::pane_edge::view(folded, lead, theme::OUTER, Message::ToggleSynthPane, wheel);
        let says = if folded { "show the panel" } else { "fold the panel" };
        let edge = iced::widget::tooltip(edge, container(text(says).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), iced::widget::tooltip::Position::Left).gap(4);
        if folded {
            return stack![row![self.panel(), space().width(theme::OUTER)], edge].into();
        }
        row![self.panel(), edge].height(Length::Fill).into()
    }

    /// A pad's side in the inspector: a pair's, or (`flanked`) a slider · pad · pad · slider
    /// row's (see `pads`).
    pub(in crate::app) fn pad_side(&self, flanked: bool) -> f32 {
        pads::side(pads::inner(self.pane_w()), flanked)
    }

    // ---- mixer ----------------------------------------------------------------------------

    /// The mixer's strips: the instruments', the audio and drum tracks', the main output.
    pub(super) fn strip_count(&self) -> usize {
        self.studio.instruments().len()
            + self.studio.audio_channels().len()
            + self.studio.roll_channels().len()
            + self.studio.drum_channels().len()
            + 1
    }

    /// Widens or narrows the panel to its strips and the window (see [`pane_width`]). The room
    /// it shares with the editors is known once they were laid out.
    pub(super) fn fit_pane(&mut self) {
        if self.view.room <= 0.0 {
            return;
        }
        // One column as before; two where wanted and the editors keep their least beside them.
        let col = pane_width(self.strip_count(), self.view.room);
        self.view.col_w = col;
        let two = self.view.two_col && super::inspector_tabs::two_fit(col, self.view.room);
        let w = if two { super::inspector_tabs::two_width(col) } else { col };
        if (w - self.view.pane_w).abs() >= 1.0 {
            // The editors get what the panel gives up (or give what it takes) at once, so the
            // block is laid out for the room it will have.
            if self.view.synth_open {
                self.view.avail_w -= w - self.view.pane_w;
            }
            self.view.pane_w = w;
        }
    }

    pub(in crate::app) fn channel_color(&self, ch: Channel) -> Color {
        crate::ui::theme::track_ink(match ch {
            Channel::Inst(i) => self.inst_color(i),
            Channel::Drums | Channel::DrumTrack(_) => self.studio.channel_track(ch).map_or(theme::DRUM, |t| self.drum_color(t)),
            Channel::Audio(t) => self.audio_color(soundcraft_engine::model::TrackId(t)),
            Channel::Roll(t) => self.roll_color(soundcraft_engine::model::TrackId(t)),
            Channel::Main => self.main_color(),
            Channel::Aux(_) => theme::main_channel(),
        })
    }

    pub(super) fn channel_name(&self, ch: Channel) -> String {
        match ch {
            Channel::Inst(i) => self
                .studio
                .channel_track(ch)
                .and_then(|t| self.studio.engine.session().track(t))
                .map_or_else(|| format!("synth {}", i + 1), |t| t.name.clone()),
            Channel::Drums => {
                self.studio.engine.session().track(self.studio.base_drums).map_or_else(|| "drums".into(), |t| t.name.clone())
            }
            Channel::DrumTrack(t) => {
                self.studio.engine.session().track(soundcraft_engine::model::TrackId(t)).map_or_else(|| "drums".into(), |t| t.name.clone())
            }
            Channel::Audio(t) => {
                self.studio.engine.session().track(soundcraft_engine::model::TrackId(t)).map_or_else(|| "audio".into(), |t| t.name.to_lowercase())
            }
            Channel::Roll(t) => {
                self.studio.engine.session().track(soundcraft_engine::model::TrackId(t)).map_or_else(|| "keys".into(), |t| t.name.clone())
            }
            Channel::Main => "main".into(),
            Channel::Aux(n) => crate::mixer::AUX.get(n).copied().unwrap_or("aux").into(),
        }
    }

    fn mixer(&self) -> Element<'_, Message> {
        let n = self.studio.instruments().len();
        let quiet = self.quiet();
        let mut drums = self.studio.audio_channels();
        drums.extend(self.studio.roll_channels());
        drums.extend(self.studio.drum_channels());
        // The panel widens with the strips; they narrow only when the window leaves it no room.
        let w = strip_width(n + drums.len() + 1, self.view.pane_w);
        let mut strips = Row::new().spacing(0).align_y(Alignment::Start);
        for i in 0..n {
            strips = strips.push(self.strip(Channel::Inst(i), quiet.get(i).copied().unwrap_or(false), w));
        }
        // Between the instruments and the rest: the wires run on through, a hairline stands by
        // the faders.
        let rule = container(container(space()).width(1).height(STRIP_FADER_H - 16.0).style(theme::hairline(theme::line())))
            .width(Length::Fill)
            .height(STRIP_FADER_H)
            .center_x(Length::Fill)
            .align_bottom(STRIP_FADER_H);
        let separator = column![
            on_wire(WIRE_ROW_H, space().into()),
            on_wire(WIRE_ROW_H, space().into()),
            space().height(PAN_GAP),
            on_wire(pan::HEIGHT, space().into()),
            rule
        ]
        .width(SEPARATOR_W);
        strips = strips.push(separator);
        for ch in drums {
            let t = self.studio.channel_track(ch);
            let quiet = t.is_some_and(|t| self.studio.muted(t) || (self.any_solo() && !self.studio.soloed(t)));
            strips = strips.push(self.strip(ch, quiet, w));
        }
        strips = strips.push(self.main_strip(main_width(w)));
        container(strips).width(Length::Fill).center_x(Length::Fill).into()
    }

    /// The tabs under the mixer's panel: a dot per strip, under its strip; from the inspected
    /// one a short line drops to a line across, both in its colour, and the inspector hangs from
    /// that. A dot is the tab's button; the tooltip names the channel.
    /// The channels in the tabs' order, left to right: the instruments, the audio tracks, the
    /// piano roll tracks, the drums, main (ctrl tab steps through them).
    pub(super) fn tab_order(&self) -> Vec<Channel> {
        let mut order: Vec<Channel> = (0..self.studio.instruments().len()).map(Channel::Inst).collect();
        order.extend(self.tab_others());
        order.push(Channel::Main);
        order
    }

    /// The tracks after the instruments' strips (and the separator).
    fn tab_others(&self) -> Vec<Channel> {
        let mut others = self.studio.audio_channels();
        others.extend(self.studio.roll_channels());
        others.extend(self.studio.drum_channels());
        others
    }

    fn tabs(&self) -> Element<'_, Message> {
        let n = self.studio.instruments().len();
        let quiet = self.quiet();
        let others = self.tab_others();
        let n_others = others.len();
        let w = strip_width(n + n_others + 1, self.view.pane_w);
        let sel = self.tab();
        let hot = self.hot_in_place();
        let cell = |ch: Channel, quiet: bool, width: f32| -> Element<'_, Message> {
            let color = self.channel_color(ch);
            let on = sel == ch && !hot;
            let dot = tab_button(tab_dot(color, on, quiet), Length::Fixed(width), MIX_TAB_H, mix(MixMsg::Tab(ch)), self.channel_name(ch));
            tab_cell(container(dot).id(iced::advanced::widget::Id::new(MIX_TAB_ID)).into(), Length::Fixed(width), (MIX_TAB_H, MIX_TAB_FOOT), on, color)
        };
        let mut r = Row::new().spacing(0);
        for i in 0..n {
            r = r.push(cell(Channel::Inst(i), quiet.get(i).copied().unwrap_or(false), w));
        }
        r = r.push(space().width(SEPARATOR_W));
        for ch in others {
            let q = self.studio.channel_track(ch).is_some_and(|t| self.studio.muted(t) || (self.any_solo() && !self.studio.soloed(t)));
            r = r.push(cell(ch, q, w));
        }
        let mw = main_width(w);
        r = r.push(cell(Channel::Main, false, mw));
        // The flame at the panel's left edge, over the dots' row; where the strips crowd it,
        // it hangs into the margin, clear of the first dot.
        let strips = (n + n_others) as f32 * w + SEPARATOR_W + mw;
        let gap = (self.view.pane_w - PANE_CHROME - strips) / 2.0;
        let out = (FLAME_W + 2.0 - gap).clamp(0.0, theme::PANEL_PAD - 3.0);
        let flame = container(self.flame_tab()).padding(Padding { left: -out, ..Padding::ZERO }).width(Length::Fill);
        stack![container(r).width(Length::Fill).center_x(Length::Fill), flame].into()
    }

    /// The hotspots' tab: a flame at the panel's left, on the dots' middle; lit (its line
    /// dropping as a dot's does) while the hotspots show.
    fn flame_tab(&self) -> Element<'_, Message> {
        let on = self.hot_in_place() || self.hot_column();
        let kind = if on { Flame::Fire } else { Flame::Off(theme::text_dim()) };
        let b = button(container(flame(kind, FLAME)).center(Length::Fill))
            .width(FLAME_W)
            .height(MIX_TAB_H)
            .padding(0)
            .style(theme::icon_button(false))
            .on_press(Message::Hot(HotMsg::Toggle));
        let tip = container(text(if on { "hotspots · h: back" } else { "hotspots · h" }).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let b = iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Bottom).gap(4);
        // The drop runs from under the flame's foot on to the line across (unlit: drawn clear).
        let color = theme::fade(crate::ui::flame::outer(), if on { 1.0 } else { 0.0 });
        tab_cell(b.into(), Length::Fixed(FLAME_W), (MIX_TAB_H, MIX_TAB_FOOT), true, color)
    }

    /// The inspected channel's line across the panel, edge to edge: where the light upper part
    /// ends and the inspector hangs from (main and the auxes: white).
    fn tab_line(&self) -> Element<'_, Message> {
        let sel = self.tab();
        let color = match sel {
            _ if self.hot_in_place() => crate::ui::flame::outer(),
            Channel::Aux(_) => theme::main_channel(),
            _ => self.channel_color(sel),
        };
        tab_rule(color)
    }

    fn any_solo(&self) -> bool {
        self.studio.solo_outside_instruments() || self.studio.instruments().iter().any(|i| self.studio.soloed(i.track))
    }

    /// One track's strip: its beads on the mute, solo and pan wires, its fader with the meter,
    /// its play/stop, its tab pill.
    fn strip(&self, ch: Channel, quiet: bool, w: f32) -> Element<'_, Message> {
        let color = self.channel_color(ch);
        let Some(t) = self.studio.channel_track(ch) else { return space().width(w).into() };
        let stopped = self.studio.stopped(t);
        let armed = self.studio.armed(t);
        let dim = quiet || stopped || armed;
        // Mute and solo: an LED bead on its wire, the whole cell its button (a comfortable hit).
        let bead = |on: bool, c: Color, m: MixMsg, tip: &str| -> Element<'_, Message> {
            let b = button(on_wire(WIRE_ROW_H, controls::bead(on, c, false)))
                .width(w)
                .height(WIRE_ROW_H)
                .padding(0)
                .style(controls::toggle_style(on))
                .on_press(mix(m));
            let tip = container(text(format!("{} · {tip}", self.channel_name(ch))).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Left).gap(4).into()
        };
        let mute = bead(self.studio.muted(t), theme::mute(), MixMsg::Mute(ch), "mute");
        let solo = bead(self.studio.soloed(t), theme::solo(), MixMsg::Solo(ch), "solo");
        // Each control follows its rows while playing (see `moved_or`).
        // Its volume, its pan and the pan's popover are bound controls hosted by the strip (their
        // auto-automate lane opens under the strips, see `mixer`).
        let host = self.strip_host(ch);
        let pan = self.strip_pan(ch, self.channel_name(ch), dim, w, Some(host.clone()));
        let vol_axes = self.volume_axes(ch);
        let db = self.moved_or(&super::bind::knob_press(vol_axes.clone()), 0, self.studio.volume(ch));
        let mut f = Fader::new(db_to_pos(db), db_text(db));
        f.color = color;
        f.meter = Some(self.meters.of(Some(t)));
        f.marks = vec![db_to_pos(0.0)];
        f.dim = dim;
        f.top_readout = true;
        f.width = w;
        f.height = STRIP_FADER_H;
        f.sturdy = true;
        let fader = self.bound_fader(vol_axes, Some(host), f, move |i| mix(MixMsg::Volume(ch, i)));
        // Play/stop shows what a press does, as the transport's play does: a square while it
        // plays, a triangle while stopped; armed, the triangle pulses until the bar.
        let glow = if armed { self.pending_pulse() } else { 1.0 };
        let (which, ink) =
            if stopped || armed { (Icon::Play, if armed { theme::accent() } else { theme::text() }) } else { (Icon::Stop, theme::text_dim()) };
        // The glyph alone, about as big as the old round button; the whole cell is its target.
        let ink = if armed { theme::fade(ink, 0.45 + 0.55 * glow) } else { ink };
        let play = button(container(crate::ui::icons::play_stop(matches!(which, Icon::Stop), PLAY_GLYPH, ink)).center(Length::Fill))
            .width(w)
            .height(PLAY_ROW_H)
            .padding(0)
            .style(play_stop_style(armed))
            .on_press(mix(MixMsg::PlayStop(ch)));
        let words = if armed {
            "comes in on the next bar"
        } else if stopped {
            "stopped · play: on the next bar"
        } else {
            "playing · stop"
        };
        let tip = container(text(format!("{} · {words}", self.channel_name(ch))).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let play = container(iced::widget::tooltip(play, tip, iced::widget::tooltip::Position::Bottom).gap(4)).width(w).center_x(w);
        column![mute, solo, space().height(PAN_GAP), pan, fader, space().height(4), play].width(w).align_x(Alignment::Center).into()
    }

    /// A strip's pan (a bound control, hosted by `host`): the small bead on the pan wire, `w`
    /// wide; a click opens the full-size pan in a popover under it, named after `name`. Drag
    /// sideways, double-click to centre. The mixer's strips and a group's submixer share it.
    pub(super) fn strip_pan(&self, ch: Channel, name: String, dim: bool, w: f32, host: Option<super::autoauto::HostAt>) -> Element<'_, Message> {
        let pan_axes = self.pan_axes(ch);
        let v = self.moved_or(&super::bind::knob_press(pan_axes.clone()), 0, self.studio.pan(ch));
        let small = self.bound_knob(pan_axes.clone(), host.clone(), |on| pan::view(Pan { value: v, dim, width: w }, on), move |i| mix(MixMsg::Pan(ch, i)));
        let open = self.view.popup == Some(Popup::Pan(ch));
        let big = open.then(|| {
            let mut f = Fader::new((v + 1.0) / 2.0, pan_text(v));
            (f.horizontal, f.width, f.height, f.origin) = (true, 150.0, 16.0, 0.5);
            let s = self.bound_fader(pan_axes, host, f, move |i| mix(MixMsg::PanBig(ch, i)));
            menu::panel(column![row![caption(format!("{name} · pan")), space().width(Length::Fill), caption(pan_text(v))], s].spacing(8).width(150))
        });
        anchored(small, big, Align::Start, Message::Dismiss).into()
    }

    /// The main output's strip: the wires end in their words above it, a stereo meter-fader,
    /// and its tab, the word "main".
    fn main_strip(&self, w: f32) -> Element<'_, Message> {
        let ch = Channel::Main;
        // Each word is centred on the fader's axis, the wire running up to it; in a strip too
        // narrow for that the word starts at the strip's left.
        let axis = fader::stereo_axis(w);
        let word = move |h: f32, label: &'static str| -> Element<'_, Message> {
            let wire = |width: Length| container(container(space()).width(width).height(1).style(theme::hairline(pan::wire()))).height(h).center_y(h);
            let name = text(label).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
            let fits = 2.0 * axis >= label.len() as f32 * 6.0 + 4.0;
            if fits {
                row![wire(Length::Fill), space().width(2), name, space().width(2), space().width(Length::Fill)]
                    .width(2.0 * axis)
                    .height(h)
                    .align_y(Alignment::Center)
                    .into()
            } else {
                row![wire(Length::Fixed(3.0)), space().width(2), name].height(h).align_y(Alignment::Center).into()
            }
        };
        let vol_axes = self.volume_axes(ch);
        let db = self.moved_or(&super::bind::knob_press(vol_axes.clone()), 0, self.studio.volume(ch));
        let mut f = Fader::new(db_to_pos(db), db_text(db));
        f.color = self.channel_color(ch);
        f.stereo = Some(self.meters.main_lr);
        f.marks = vec![db_to_pos(0.0)];
        f.top_readout = true;
        f.width = w;
        f.height = STRIP_FADER_H;
        f.sturdy = true;
        let fader = self.bound_fader(vol_axes, Some(self.strip_host(ch)), f, move |i| mix(MixMsg::Volume(ch, i)));
        // Its name where the tracks have their play/stop.
        let name =
            container(text("main").type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)).center_x(w).center_y(PLAY_ROW_H);
        column![word(WIRE_ROW_H, "mute"), word(WIRE_ROW_H, "solo"), space().height(PAN_GAP), word(pan::HEIGHT, "pan"), fader, space().height(4), name]
            .width(w)
            .clip(true)
            .into()
    }

    // ---- inspector ------------------------------------------------------------------------

    /// The inspected channel's track when it is an instrument or drum track.
    fn inspected_track(&self) -> Option<soundcraft_engine::model::TrackId> {
        let ch = self.tab();
        matches!(ch, Channel::Inst(_) | Channel::Roll(_) | Channel::Drums | Channel::DrumTrack(_)).then(|| self.studio.channel_track(ch)).flatten()
    }

    /// A track's "midi out" toggle (on the head's icon strip, at its right: see
    /// [`Self::action_strip`]).
    pub(super) fn midi_out_toggle(&self, t: soundcraft_engine::model::TrackId) -> Element<'_, Message> {
        use super::midi::MidiMsg as M;
        // (An arrangement sends no midi out: see `unroll`.)
        if self.arr_scoped() {
            return space().width(0).into();
        }
        let on = self.midi_of(t).out;
        crate::ui::audio_header::tip(
            controls::toggle("midi out", on, Some(Message::Midi(M::Out(t.0)))),
            "midi out: this track's notes also go to a midi port and channel",
        )
    }

    /// Track `t`'s "midi out" channel and port, in a row under the head while midi out is on;
    /// while off the row is there, empty and of no height (the tree keeps its shape).
    pub(super) fn midi_out_detail(&self, t: soundcraft_engine::model::TrackId) -> Element<'_, Message> {
        use super::midi::MidiMsg as M;
        let id = t.0;
        let m = self.midi_of(t);
        let msg = |x: M| Message::Midi(x);
        let mut r = Row::new().spacing(2).align_y(Alignment::Center);
        if m.out {
        let (port, ok) = match (&m.port, self.rig_destination(t)) {
            (_, Some(d)) => d,
            (Some(p), None) if self.port_available(p) => (p.to_lowercase(), true),
            (Some(p), None) => (format!("{} · unavailable", p.to_lowercase()), false),
            (None, None) => ("no port: enable one in settings".into(), false),
        };
        // The port chooser: the ports enabled in the settings.
        let open = self.view.popup == Some(crate::state::Popup::MidiOutPort(id));
        let trigger = button(controls::with_caret(
            text(port).type_size(theme::CAPTION).color(if ok { theme::text_dim() } else { theme::text_faint() }).wrapping(text::Wrapping::None),
            open,
        ))
        .padding([3, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(crate::state::Popup::MidiOutPort(id)));
        let list = open.then(|| {
            let mut col = iced::widget::Column::new().spacing(1).width(Length::Fixed(260.0));
            let enabled = self.midi.enabled();
            if enabled.is_empty() {
                col = col.push(menu::caption("no port: enable one in settings"));
            }
            // The devices on the interfaces first: port, channel and parameters at once.
            let named = self.rig_destinations();
            if !named.is_empty() {
                for (label, port, name) in named {
                    let on = m.port.as_ref() == Some(&port) && m.rig.as_ref() == Some(&name);
                    col = col.push(
                        button(text(label).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None))
                            .padding([5, 10])
                            .width(Length::Fill)
                            .style(theme::menu_item(on))
                            .on_press(Message::Rig(super::rig::RigMsg::Use(id, port, name))),
                    );
                }
                col = col.push(menu::caption("ports"));
            }
            for p in enabled {
                let on = m.port.as_ref() == Some(&p) && m.rig.is_none();
                col = col.push(
                    button(text(p.to_lowercase()).type_size(theme::TEXT_SM))
                        .padding([5, 10])
                        .width(Length::Fill)
                        .style(theme::menu_item(on))
                        .on_press(msg(M::Port(id, p))),
                );
            }
            menu::panel(container(col))
        });
        let port = crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::Start, Message::Dismiss);
        let channel = controls::stepper(format!("ch {}", m.channel), 34.0, Some(msg(M::Channel(id, false))), Some(msg(M::Channel(id, true))));
            r = r.push(crate::ui::audio_header::tip(channel, "the midi channel its notes go out on")).push(port);
        }
        let shown = m.out;
        container(r)
            .padding(iced::Padding { left: 6.0, bottom: if shown { MIDI_DETAIL_GAP } else { 0.0 }, ..iced::Padding::ZERO })
            .height(if shown { Length::Shrink } else { Length::Fixed(0.0) })
            .clip(!shown)
            .into()
    }

    /// The inspected channel's head, one layout for every kind of channel (so switching tabs
    /// moves nothing): its name on the first line, its action strip under it (see
    /// [`Self::action_strip`]), and at the right a track's xy pad of aux sends (its colour dot the
    /// puck; main and the auxes: its room kept empty). Always [`HEAD_H`] tall.
    pub(super) fn inspector_head(&self, split: bool) -> Element<'_, Message> {
        let ch = self.tab();
        let color = self.channel_color(ch);
        // A track's mute and solo at the name line's right end, over "midi out" (see
        // [`Self::mute_solo`]); a long name gives way to them, cut short with "…". Split (two
        // columns): they are in the head's right column (see [`Self::head_right`]).
        let toggles = if split { None } else { self.mute_solo(ch) };
        let words_w = pads::inner(self.pane_w()) - xy::WIDTH - 12.0;
        let room = words_w - if toggles.is_some() { MUTE_SOLO_W + 8.0 } else { 0.0 };
        // (A click on it edits it, see `head_name`.)
        let name = container(self.head_name(ch, room)).width(Length::Fill).height(HEAD_NAME_H).align_y(Alignment::Center).clip(true);
        let name: Element<'_, Message> = match toggles {
            Some(t) => row![name, t].spacing(8).height(HEAD_NAME_H).align_y(Alignment::Center).into(),
            None => name.into(),
        };
        let strip = container(self.action_strip(ch, color, !split)).height(HEAD_STRIP_H).align_y(Alignment::Center);
        let words = column![name, strip].spacing(HEAD_LINE_GAP).width(Length::Fill);
        let pad: Element<'_, Message> = if matches!(ch, Channel::Main | Channel::Aux(_)) {
            space().width(xy::WIDTH).height(xy::HEIGHT).into()
        } else {
            self.sends_pad(ch, color)
        };
        row![words, pad].spacing(12).align_y(Alignment::Start).height(HEAD_H).into()
    }

    /// Channel `ch`'s mute and solo as toggles (an LED in the mixer's mute and solo colours and
    /// a word, as "midi out" under them, their words ending on its right edge): the mixer strip's
    /// own (the same messages: the same state, undo and solo logic). None where the mixer has no
    /// mute or solo for the channel (main, the auxes): the name line has its whole width.
    fn mute_solo(&self, ch: Channel) -> Option<Element<'_, Message>> {
        if matches!(ch, Channel::Main | Channel::Aux(_)) {
            return None;
        }
        let t = self.studio.channel_track(ch)?;
        let mute = crate::ui::audio_header::tip(
            controls::toggle_in("mute", self.studio.muted(t), theme::mute(), Some(mix(MixMsg::Mute(ch)))),
            "mute: this track silent (as its mute in the mixer)",
        );
        let solo = crate::ui::audio_header::tip(
            controls::toggle_in("solo", self.studio.soloed(t), theme::solo(), Some(mix(MixMsg::Solo(ch)))),
            "solo: only the soloed tracks heard (as its solo in the mixer)",
        );
        Some(hang(row![mute, solo].spacing(HEAD_ACTION_GAP).align_y(Alignment::Center), 0.0, TOGGLE_INSET))
    }

    /// The inspected track's actions, in a row of small icons under its name: its colour (the
    /// picker), duplicate, delete (one undo step each). Main has its colour only; the auxes
    /// none; the default drums and the last instrument cannot go. The first glyph's edge on the
    /// name's (the buttons' grounds hang into the margin).
    fn action_strip(&self, ch: Channel, color: Color, midi: bool) -> Element<'_, Message> {
        let tip = |e: Element<'static, Message>, s: &'static str| -> Element<'static, Message> {
            iced::widget::tooltip(
                e,
                container(text(s).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Bottom,
            )
            .gap(4)
            .into()
        };
        let mut r = row![].spacing(HEAD_ACTION_GAP).align_y(Alignment::Center);
        if let Some(t) = self.studio.channel_track(ch).filter(|_| !matches!(ch, Channel::Aux(_))) {
            // Its own tip ("colour"), in a cell as wide as an icon button's; the matrix' mark beside it.
            let swatch = container(self.colour_trigger(t, color)).width(HEAD_STRIP_H).height(HEAD_STRIP_H).center(HEAD_STRIP_H);
            r = r.push(row![swatch, self.matrix_mark(t)].align_y(Alignment::Center));
        } else if let Some(t) = self.studio.channel_track(ch) {
            r = r.push(self.matrix_mark(t));
        }
        if !matches!(ch, Channel::Main | Channel::Aux(_)) {
            r = r.push(tip(menu::icon_button(Icon::Duplicate, 13.0, Some(mix(MixMsg::DuplicateTrack(ch))), false), "duplicate track"));
        }
        if self.removable(ch) {
            r = r.push(tip(
                menu::icon_button(Icon::Trash, 13.0, Some(mix(MixMsg::RemoveTrack(ch))), false),
                "delete this track (undo brings it back)",
            ));
        }
        if let Channel::Audio(t) = ch {
            r = r.push(self.gain_line(t, ch, color)).width(Length::Fill);
        }
        // A track's "midi out" toggle at the strip's right end, beside the sends pad; its
        // channel and port show under the head while it is on (see `head_switch`).
        let Some(t) = self.inspected_track().filter(|_| midi) else { return hang(r, (HEAD_STRIP_H - 13.0) / 2.0, 0.0) };
        let r = r.push(space().width(Length::Fill)).push(self.midi_out_toggle(t)).width(Length::Fill);
        hang(r, (HEAD_STRIP_H - 13.0) / 2.0, TOGGLE_INSET)
    }

    /// What the matrix does to track `t` (its parameters driven, notes sent to it): the matrix
    /// window's own button small, a cord for each row that reaches the track, what they do under
    /// it; a press opens the window. An empty slot while nothing does.
    fn matrix_mark(&self, t: soundcraft_engine::model::TrackId) -> Element<'_, Message> {
        let mut driven = self.matrix_driven(t.0);
        if driven.is_empty() {
            return container(space()).width(0).into();
        }
        let all = driven.len();
        driven.retain(|d| d != "notes");
        let sent = driven.len() < all;
        let mut says = Vec::new();
        if !driven.is_empty() {
            says.push(format!("the matrix drives {}: they follow it, not their own setting or lane", driven.join(", ")));
        }
        if sent {
            says.push("the matrix sends a shape's notes here".to_string());
        }
        let open = Message::Matrix(super::matrix_window::MatrixMsg::Open);
        let mark = crate::ui::hero_buttons::matrix(false, self.matrix_cables(t.0), MATRIX_MARK, open);
        let tip = container(text(says.join("\n")).type_size(theme::CAPTION)).padding([4, 8]).max_width(320).style(theme::popover);
        let mark = iced::widget::tooltip(mark, tip, iced::widget::tooltip::Position::Bottom).gap(4);
        container(mark).id(iced::advanced::widget::Id::new(MATRIX_MARK_ID)).into()
    }

    /// Audio track `t`'s gain, from beside its icons to the sends pad: silence at the left, as it
    /// is in the middle, twice as loud at the right (see `soundcraft_mix::gain_set`).
    fn gain_line(&self, t: u64, ch: Channel, color: Color) -> Element<'_, Message> {
        use crate::model::matrix::{Target, What};
        use crate::ui::fader::Fader;
        let Some(b) = self.binding(vec![vec![Target { track: t, what: What::Gain }]], "gain", None) else { return space().into() };
        let Some(a) = b.axes.first() else { return space().into() };
        let says = format!("gain {}: before the effects and the fader · double click: as it is", a.readout());
        let f = Fader {
            origin: a.spec.norm(a.spec.default),
            color,
            height: HEAD_STRIP_H - 4.0,
            ..Fader::new(a.travel(), a.readout())
        };
        let slider = container(self.bound_lying(&b, Some(self.sends_host(ch)), f)).padding(Padding { left: 6.0, ..Padding::ZERO }).width(Length::Fill);
        iced::widget::tooltip(slider, container(text(says).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), iced::widget::tooltip::Position::Bottom)
            .gap(4)
            .into()
    }

    /// An audio track's line at the top of its inspector: what it is (a loop, a one-shot).
    fn audio_row(&self) -> Option<Element<'_, Message>> {
        match self.tab() {
            Channel::Audio(t) => Some(self.audio_summary(soundcraft_engine::model::TrackId(t))),
            _ => None,
        }
    }

    /// A track's xy pad of aux sends, its colour dot the puck.
    fn sends_pad(&self, ch: Channel, color: Color) -> Element<'_, Message> {
        let (x, y) = self.sends_at(ch);
        let axes = self.sends_axes(ch);
        let follow = |axis: usize, at: f32| self.moved_by(&pad_press(axes.clone()), axis).map_or(at, crate::model::mix::send_pos);
        let (x, y) = if self.xy.is_some() { (x, y) } else { (follow(0, x), follow(1, y)) };
        let quiet = match ch {
            Channel::Inst(i) => self.quiet().get(i).copied().unwrap_or(false),
            Channel::Audio(t) => self.studio.muted(soundcraft_engine::model::TrackId(t)),
            _ => self.studio.muted(self.studio.drums),
        };
        let xy = Xy {
            x,
            y,
            color,
            readout: (format!("1 {}", send_text(send_db(x))), format!("2 {}", send_text(send_db(y)))),
            dim: quiet,
            lift: true,
            route: self.pad_glide(&pad_press(axes.clone()), (x, y)),
            watermark: Some("aux"),
        };
        // A bound pad; its auto-automate lane opens under the inspector's head.
        let pad = self.bound_pad(axes, Some(self.sends_host(ch)), |on| xy::view(xy, on), move |i| mix(MixMsg::Sends(ch, i)));
        iced::widget::tooltip(
            pad,
            container(text("sends: across aux 1, up aux 2").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(4)
        .into()
    }

    fn inspector(&self) -> Element<'_, Message> {
        let ch = self.tab();
        if matches!(ch, Channel::Main | Channel::Aux(_)) {
            return self.auxes();
        }
        // Its sound's rows (see `rows`): the instrument's, the drum sampler's, the playback.
        let s = self.scope(ch, false);
        // An instrument switched off shows none of its instrument's (kept as they are).
        let off = matches!(ch, Channel::Inst(_) | Channel::Roll(_))
            && self.studio.channel_track(ch).is_some_and(|t| self.inst_pos(t) == super::inst_switch::Pos::Off);
        let rows = self.inspector_rows(&s, &if off { Vec::new() } else { self.sound_rows(ch) });
        // What it puts out, closing its panel: what goes into its effects.
        let rows: Element<'_, Message> = column![rows, self.level_line(self.meters.sound(s.track), ch, "output")].spacing(8).into();
        if !matches!(ch, Channel::Inst(_) | Channel::Roll(_)) {
            return rows;
        }
        let body = match self.hand_notes_line() {
            Some(line) => column![line, rows].spacing(8).into(),
            None => rows,
        };
        // A piano roll instrument's part (see `parts`), or a take kept the old way (see
        // `roll_take`).
        match self.part_section(self.studio.synth).or_else(|| self.take_card(self.studio.synth)) {
            Some(card) => column![card, rule(), body].spacing(theme::CARD_GAP).into(),
            None => body,
        }
    }

    fn waves(&self, p: &'static ParamInfo, label: &'static str, track: soundcraft_engine::model::TrackId) -> Element<'_, Message> {
        let current = self.studio.param_of(track, p.id).unwrap_or(p.default).round() as usize;
        // A bound choice (see `bind`): its row is its host (`Message::InRow`).
        let axes = vec![vec![super::bind::param_target(track.0, p.id)]];
        let seg = self.bound_segments(
            axes,
            None,
            move |driven, pick| {
                let mut seg = Row::new().align_y(Alignment::Center);
                for (i, name) in p.choices.iter().enumerate() {
                    if i > 0 {
                        seg = seg.push(container(space()).width(1).height(10).style(theme::hairline(theme::line_strong())));
                    }
                    let shape = match name.to_lowercase().as_str() {
                        "square" => Icon::Square,
                        "sine" => Icon::Sine,
                        "triangle" => Icon::Triangle,
                        _ => Icon::Saw,
                    };
                    let on = i == driven.unwrap_or(current);
                    let mark = match driven {
                        Some(_) if on => controls::Mark::Driven,
                        Some(_) if i == current => controls::Mark::Own,
                        _ => controls::Mark::None,
                    };
                    let ink = match mark {
                        controls::Mark::Driven => theme::accent(),
                        _ if on => theme::text(),
                        _ => theme::text_dim(),
                    };
                    seg = seg.push(
                        button(container(icon(shape, 13.0, ink)).center(Length::Fill))
                            .width(26)
                            .height(20)
                            .padding(0)
                            .style(controls::option_style_mark(on, true, mark))
                            .on_press(pick(i)),
                    );
                }
                container(seg).padding(1).style(controls::capsule).into()
            },
            move |i| Message::Choice(p.id, i as f32),
        );
        let short = label.trim_start_matches("osc ");
        row![container(text(short).type_size(theme::CAPTION).color(theme::text_dim())).width(WAVE_LABEL), seg]
            .spacing(WAVE_GAP)
            .align_y(Alignment::Center)
            .into()
    }

    fn hosted_note_of(&self, t: soundcraft_engine::model::TrackId, part: Part) -> Element<'_, Message> {
        let has_editor = self.player.has_editor(t, soundcraft_mix::INSTRUMENT_SLOT);
        let mut col = Column::new().spacing(12);
        if has_editor {
            col = col.push(
                button(row![icon(Icon::Window, 14.0, theme::text_dim()), text("open editor").type_size(TEXT_SM)].spacing(8).align_y(Alignment::Center))
                    .padding([3, 12])
                    .style(theme::pill)
                    .on_press(Message::OpenEditor(part)),
            );
        }
        let note = if has_editor {
            "this plugin is shaped in its own window. what you change there is kept with the project."
        } else {
            "this plugin has no window here, so it plays with its own sound."
        };
        let seat = crate::model::control_panel::Seat { track: t.0, at: crate::model::control_panel::At::Instrument };
        column![self.panel_section(seat, Padding::ZERO), col.push(text(note).type_size(TEXT_SM).color(theme::text_dim()))].spacing(8).into()
    }

    /// The chosen drum sound's variations, one of a few: none with fewer than two. One row high
    /// (see [`variation_fold`]): the ones that fit, the chosen one always among them, and a
    /// chevron at the row's end that unfolds the whole list in place (wrapping) and folds it.
    pub(super) fn variation_switch_of(&self, t: soundcraft_engine::model::TrackId, row: usize) -> Option<Element<'_, Message>> {
        let labels = self.variation_labels(t, row);
        if labels.len() < 2 {
            return None;
        }
        let active = usize::from(self.active_variation(t, row));
        let key = format!("{}.variations", self.chan_key(self.tab()));
        let open = self.view.lists_open.contains(&key);
        let fold_name = key.clone();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let fold = variation_fold(&refs, active, self.pane_w() - INSPECTOR_CHROME - PAD_WELL_CHROME - LIST_CHEVRON_W, open);
        // A right click on one: into a kit (see `kit_add`).
        let around = |v: usize, b| super::kit_add::sound_area(super::kit_add::SoundAt { track: t, row, var: v }, b);
        let option = |v: usize| (labels[v].clone(), v == active, Some(super::drum_variations::choose(row, u8::try_from(v).unwrap_or(0))));
        let list: Element<'_, Message> = match &fold {
            Fold::All(rows) | Fold::Open(rows) => {
                let mut col = Column::new().spacing(6);
                let mut at = 0;
                for &n in rows {
                    col = col.push(controls::group_around((at..at + n).map(option).collect(), move |i, b| around(at + i, b)));
                    at += n;
                }
                col.into()
            }
            Fold::Shut(shown) => controls::group_around(shown.iter().map(|&v| option(v)).collect(), |i, b| around(shown[i], b)),
        };
        let mut r = row![container(list).width(Length::Fill)].align_y(Alignment::Start);
        if !matches!(fold, Fold::All(_)) {
            r = r.push(list_chevron(key, open));
        }
        Some(unfolding(fold_name, open, r.width(Length::Fill)))
    }

    /// Parameter `id` of `target` (an effect's; the drum sampler's: channel `ch`'s drum track's)
    /// as a bound control's axes.
    pub(super) fn mix_axes(&self, target: Target, id: &str, ch: Channel) -> Vec<Vec<crate::model::matrix::Target>> {
        match target {
            Target::Drums => self.inst_axes(ch, &[id]),
            Target::Fx(fx_ch, slot) => self.fx_axes(fx_ch, slot, &[id]),
        }
    }

    /// The press of parameter `id`'s fader of `target` (see [`Self::mix_axes`]): what its
    /// driven value is read by.
    pub(super) fn param_press(&self, target: Target, id: &str, ch: Channel) -> Message {
        crate::app::bind::knob_press(self.mix_axes(target, id, ch))
    }

    /// Fader `f` on parameter `id` of `target` (see [`Self::mix_axes`]) as a bound control.
    pub(super) fn param_bound(&self, target: Target, id: &'static str, ch: Channel, f: Fader) -> Element<'_, Message> {
        self.bound_fader(self.mix_axes(target, id, ch), None, f, move |i| mix(MixMsg::Param(target, id, i)))
    }

    /// Every number parameter of a built-in plugin as faders, wrapping.
    fn generic(&self, info: &'static PluginInfo, value: impl Fn(&ParamInfo) -> Option<f32>, target: Target, ch: Channel) -> Element<'_, Message> {
        self.faders(info, &[], value, target, ch)
    }

    /// [`Self::generic`] without the parameters `skip` (shown otherwise).
    fn faders(&self, info: &'static PluginInfo, skip: &[&str], value: impl Fn(&ParamInfo) -> Option<f32>, target: Target, ch: Channel) -> Element<'_, Message> {
        let mut r = Row::new().spacing(4);
        for p in info.params.iter().filter(|p| p.choices.is_empty() && !skip.contains(&p.id)) {
            let v = self.moved_or(&self.param_press(target, p.id, ch), 0, value(p).unwrap_or(p.default));
            let short: String = p.name.to_lowercase().chars().take(9).collect();
            let id = p.id;
            r = r.push(self.param_bound(target, id, ch, param_fader(p, v, &short)));
        }
        r.wrap().vertical_spacing(8).into()
    }

    // ---- effects --------------------------------------------------------------------------

    pub(in crate::app) fn effects(&self) -> Element<'_, Message> {
        let ch = self.tab();
        // Each effect a row (see `rows`): its header (its switch, gamepad, bin, flame and
        // chevron) over its controls while open.
        let s = self.scope(ch, false);
        let chain = self.chain_shown(ch);
        let slots: Vec<usize> = chain.iter().map(|fx| fx.slot).collect();
        let kinds: Vec<RowKind> = chain.into_iter().map(|fx| RowKind::Fx(fx.slot, fx.plugin)).collect();
        let on_menu = move |k: usize, at| Message::Ctx(super::context::CtxMsg::FxMenu(ch, slots.get(k).copied().unwrap_or(usize::MAX), at));
        let space = Padding { top: 4.0, ..Padding::ZERO };
        // Their headers drag them into another order (see `fx_order`).
        if ch != Channel::Main {
            let rows = crate::ui::fx_chain::chain(self.inspector_rows(&s, &kinds), None, move |from, to, _| mix(MixMsg::MoveFx(ch, from, to)), on_menu);
            // A drum track has two chains, one shown (see `drum_fx`): its head says which. The
            // tab names the others' one.
            let head = matches!(ch, Channel::Drums | Channel::DrumTrack(_)).then(|| self.chain_head(ch));
            return column![].push(head).extend([self.fx_input(ch), container(rows).padding(space).into(), self.add_fx_row(false)]).spacing(6).into();
        }
        let place = |from, to, mastering| mix(MixMsg::PlaceFx(from, to, mastering));
        // A mixdown's own chain is mastering only (see `mastering_panel`).
        if self.page_scoped() {
            let rows = crate::ui::fx_chain::chain(self.inspector_rows(&s, &kinds), None, move |from, to, _| place(from, to, true), on_menu);
            return column![self.fx_input(ch), container(rows).padding(space), self.add_fx_row(true)].spacing(6).into();
        }
        // Main's: its inserts, a thin line, its mastering preview (see `soundcraft_mix::mastering`).
        let (inserts, mastering) = kinds.split_at(self.studio.main_inserts().min(kinds.len()));
        let line = container(space_line()).padding(Padding { top: 4.0, bottom: 2.0, ..Padding::ZERO });
        let between = column![self.add_fx_row(false), line, caption("mastering preview")].spacing(6).width(Length::Fill);
        let rows = self.rows_after(self.rows_after(Column::new(), &s, inserts).push(between), &s, mastering);
        let rows = crate::ui::fx_chain::chain(rows, Some(inserts.len()), place, on_menu);
        column![caption("inserts"), self.fx_input(ch), container(rows).padding(space), self.add_fx_row(true)].spacing(6).into()
    }

    /// What goes into `ch`'s effects (on a drum track the chain shown's), over them.
    fn fx_input(&self, ch: Channel) -> Element<'_, Message> {
        let level = self.studio.channel_track(ch).map(|t| self.meters.fx_in(t, self.shows_chain_b(ch))).unwrap_or_default();
        self.level_line(level, ch, "fx input")
    }

    /// A level across the panel in `ch`'s colour (see `ui::level_line`); `says`: its tip.
    fn level_line(&self, level: SoftMeter, ch: Channel, says: &'static str) -> Element<'_, Message> {
        crate::ui::audio_header::tip(crate::ui::level_line::view(level, self.channel_color(ch)), says)
    }

    /// The chain's last row, also when it is empty: a whole row as tall as the chord lane's
    /// blocks, in their style (a plus and a puzzle piece, "add fx"); it opens the list of effects
    /// to add (`mastering`: to main's mastering preview).
    fn add_fx_row(&self, mastering: bool) -> Element<'_, Message> {
        let popup = if mastering { Popup::MasteringFx } else { Popup::Fx };
        let open = self.view.popup == Some(popup);
        let ink = if open { theme::text() } else { theme::text_dim() };
        let words = row![icon(Icon::Plus, 12.0, ink), icon(Icon::Puzzle, 15.0, ink), text("add fx").type_size(TEXT_SM).color(ink).wrapping(text::Wrapping::None)]
            .spacing(6)
            .align_y(Alignment::Center);
        let add = button(container(words).center(Length::Fill))
            .width(Length::Fill)
            .height(super::sections::BLOCK_H)
            .padding(0)
            .style(add_fx_style(open))
            .on_press(Message::Toggle(popup));
        let add = anchored(add, open.then(|| self.fx_list(move |id| mix(if mastering { MixMsg::AddMastering(id) } else { MixMsg::AddFx(id) }))), Align::End, Message::Dismiss);
        // Clear of the last effect's level line.
        container(add).padding(Padding { top: ADD_FX_GAP, ..Padding::ZERO }).into()
    }

    /// An effect's controls: a tg- effect's own panel, a built-in's faders, or a scanned
    /// plugin's "open editor".
    fn fx_body(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let info = self.studio.insert(ch, slot).and_then(|i| soundcraft_dsp::plugin_info(&i.plugin));
        match info {
            Some(info) if info.id == soundcraft_dsp::plugins::brick::BRICK_INFO.id => self.brick(ch, slot),
            Some(info) if info.id == soundcraft_dsp::plugins::matching::MATCH_INFO.id => self.tg_match(ch, slot),
            Some(info) if info.id == soundcraft_dsp::plugins::tune::TUNE_INFO.id => self.tune(ch, slot),
            Some(info) if info.id == SPACE_INFO.id => self.space(ch, slot),
            Some(info) if info.id == DUB_INFO.id => self.dub(ch, slot),
            Some(info) if info.id == DUCK_INFO.id => self.duck(ch, slot),
            Some(info) if info.id == CHOP_INFO.id => self.chop(ch, slot),
            Some(info) if info.id == BASICS_INFO.id => self.basics(ch, slot),
            Some(info) if info.id == STACK_INFO.id => self.stack(ch, slot),
            Some(info) if crate::mixer::BOTH.contains(&info.id) => self.contraption(crate::app::contraption::Seat { ch, slot: Some(slot) }),
            Some(info) => self.generic(info, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot), ch),
            // (On a mixdown's page it is said: the export goes through the chain, too.)
            None if self.page_scoped() && self.fx_absent(ch, slot) => {
                text("not available here: played and exported without it").type_size(theme::CAPTION).color(theme::error()).into()
            }
            None => {
                use crate::model::control_panel::{At, Seat};
                let editor = button(row![icon(Icon::Window, 14.0, theme::text_dim()), text("open editor").type_size(TEXT_SM)].spacing(8).align_y(Alignment::Center))
                    .padding([3, 12])
                    .style(theme::pill)
                    .on_press(mix(MixMsg::FxEditor(slot)));
                let seat = self.studio.channel_track(ch).zip(u8::try_from(slot).ok()).map(|(t, n)| Seat { track: t.0, at: At::Insert(n) });
                column![].spacing(8).push(seat.map(|s| self.panel_section(s, Padding::ZERO))).push(editor).into()
            }
        }
    }

    /// tg-brick: its pad over the brick display, and the loudness switch and readout.
    fn brick(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let (character, amount) = self.brick_at(ch, slot);
        let shown = self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).bricks.get(&t)).filter(|d| d.slot == slot).copied();
        let d = shown.unwrap_or_default();
        let automated = ["amount", "character"].iter().any(|id| self.studio.fx_automated(ch, slot, id));
        let route = self.pad_glide(&pad_press(self.fx_axes(ch, slot, &["character", "amount"])), (character, amount));
        let pad = crate::ui::brick::Pad { character, amount, ink: self.channel_color(ch), input: d.input, output: d.output, automated, route };
        let values = pad.values();
        let pad = pads::alone(None, self.bound_pad(self.fx_axes(ch, slot, &["character", "amount"]), None, |on| crate::ui::brick::view(pad, on), move |i| mix(MixMsg::Brick(slot, i))), values, self.pad_side(false));
        let on = self.brick_lufs;
        let toggle = button(row![controls::led(on, theme::accent(), true), text("lufs").type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
            .padding([2, 4])
            .style(controls::toggle_style(on))
            .on_press(mix(MixMsg::BrickLufs));
        let mut foot = row![toggle].spacing(10).align_y(Alignment::Center);
        if on {
            let r = d.reading;
            let lufs = crate::ui::brick::lufs_text;
            let figure = |name: &'static str, v: String| {
                row![text(name).type_size(theme::CAPTION).color(theme::text_faint()), text(v).type_size(TEXT_SM).color(theme::text())]
                    .spacing(4)
                    .align_y(Alignment::Center)
            };
            foot = foot
                .push(figure("short", lufs(r.short_term_lufs)))
                .push(figure("mom", lufs(r.momentary_lufs)))
                .push(figure("int", lufs(r.integrated_lufs)))
                .push(space().width(Length::Fill))
                .push(figure("gr", format!("{:.1} db", r.gain_reduction_db)));
        } else {
            foot = foot.push(space().width(Length::Fill)).push(
                text(format!("ceiling {:.1} dbtp", soundcraft_dsp::plugins::brick::CEILING_DB)).type_size(theme::CAPTION).color(theme::text_faint()),
            );
        }
        // Premium: its switch (a row of its own), and its chain's controls while it is on.
        let premium = self.studio.fx_param(ch, slot, "premium").unwrap_or(0.0) >= 0.5;
        let switch = self.bound_toggle(
            self.mix_axes(Target::Fx(ch, slot), "premium", ch),
            None,
            premium,
            move |on, mark, press| {
                button(row![controls::led(on, theme::accent(), true), text("premium").type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                    .padding([2, 4])
                    .style(controls::toggle_style_mark(on, mark))
                    .on_press(press)
                    .into()
            },
            move |i| mix(MixMsg::BrickSet(ch, slot, "premium", i as f32)),
        );
        let says = if premium { "eq › bands › tape › width" } else { "a mastering chain" };
        let says = text(says).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let head = row![switch, space().width(Length::Fill), says].spacing(10).align_y(Alignment::Center);
        let mut col = column![pad, foot, head].spacing(6);
        if premium {
            col = col.push(self.brick_premium(ch, slot, d.reading.premium.unwrap_or_default()));
        }
        col.into()
    }

    /// tg-brick's premium chain, in the order it sounds: tg-basics' equalizer between its
    /// filters' sliders, the band pad (three compressors between two crossovers), then tape,
    /// width and "mono below" beside what the chain reads now.
    fn brick_premium(&self, ch: Channel, slot: usize, reading: soundcraft_dsp::plugins::brick::PremiumReading) -> Element<'_, Message> {
        use super::basics::Path;
        use super::brick::BAND_RESET;
        use crate::app::bind::{BoundEvent, BoundInput};
        use crate::ui::basics::{self as basics_ui};
        use crate::ui::brick_bands::{self, BandsInput};
        use soundcraft_dsp::plugins::basics::{BAND_IDS, BANDS, band_travel, highpass_hz, lowpass_hz};
        use soundcraft_dsp::plugins::brick::BRICK_INFO;
        use soundcraft_dsp::plugins::brick::premium::{BAND_NAMES, BAND_PADS, bands, width};
        let target = Target::Fx(ch, slot);
        let ink = self.channel_color(ch);
        let side = self.pad_side(true);
        let inner = pads::inner(self.pane_w());
        let head = self.player.position();
        let default = |id: &str| BRICK_INFO.param(id).map_or(0.0, |p| p.default);
        let sounding = |id: &'static str| self.studio.fx_sounding(ch, slot, id, head).unwrap_or_else(|| default(id));
        let stored = |id: &'static str| self.studio.fx_param(ch, slot, id).unwrap_or_else(|| default(id));
        let shown = |id: &'static str| self.moved_or(&self.param_press(target, id, ch), 0, stored(id));
        // The equalizer: tg-basics' graph and input, on tg-brick's parameters of the same ids.
        let filter = |id: &'static str, short: &str| {
            let v = shown(id);
            let hz = if id == "lowpass" { lowpass_hz(v) } else { highpass_hz(v) };
            let mut f = Fader::new(v, if v <= 0.0 { "open".to_string() } else { chop_hz(hz) });
            f.label = Some(short.to_string());
            f.width = CHOP_FADER_W;
            pads::fit_beside(&mut f, side);
            f.automated = self.studio.fx_automated(ch, slot, id);
            f.color = ink;
            self.param_bound(target, id, ch, f)
        };
        let mut handles = [(0.0, 0.5); BANDS];
        let mut automated = [false; BANDS];
        let mut values = vec![("highpass", sounding("highpass")), ("lowpass", sounding("lowpass"))];
        for (n, ids) in BAND_IDS.iter().enumerate() {
            handles[n] = self.pad_at(ch, slot, [ids[2], ids[3]], (default(ids[2]), 0.5));
            automated[n] = ids.iter().any(|id| self.studio.fx_automated(ch, slot, id));
            values.extend(ids.iter().map(|id| (*id, sounding(id))));
        }
        let graph = basics_ui::Eq { values, handles, ink, sample_rate: self.studio.engine.session().sample_rate.as_f64() as f32, automated };
        let eq_axes: Vec<Vec<Vec<crate::model::matrix::Target>>> = BAND_IDS.iter().map(|ids| self.fx_axes(ch, slot, &[ids[2], ids[3]])).collect();
        let bound = |axes: Vec<Vec<crate::model::matrix::Target>>, input, apply: Message| {
            Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Xy(input), host: None, apply: Some(Box::new(apply)) }))
        };
        let graph = self.pickable(basics_ui::eq(graph, move |i| {
            let apply = mix(MixMsg::BasicsEq(ch, slot, Path::Channel, i));
            match i {
                basics_ui::EqInput::Band(n, input) => bound(eq_axes.get(n).cloned().unwrap_or_default(), input, apply),
                _ => apply,
            }
        }));
        let graph = pads::wide(Some("eq"), graph, (String::new(), String::new()), side);
        let eq = pads::flanked_one(inner, side, filter("lowpass", "lp"), graph, filter("highpass", "hp"));
        // The bands: the crossovers as they sound, each band's puck a bound pad.
        let (lo, hi) = bands::splits(sounding("split_lo"), sounding("split_hi"));
        let pad = brick_bands::Bands {
            splits: [band_travel(lo), band_travel(hi)],
            pucks: std::array::from_fn(|n| self.pad_at(ch, slot, BAND_PADS[n], BAND_RESET)),
            ink,
            reading: reading.bands,
            automated: std::array::from_fn(|n| BAND_PADS[n].iter().any(|id| self.studio.fx_automated(ch, slot, id))),
        };
        let split_text = pad.splits_text();
        let band_axes: Vec<Vec<Vec<crate::model::matrix::Target>>> = BAND_PADS.iter().map(|ids| self.fx_axes(ch, slot, ids)).collect();
        let pad = self.pickable(brick_bands::view(pad, move |i| {
            let apply = mix(MixMsg::BrickBands(ch, slot, i));
            match i {
                BandsInput::Band(n, input) => bound(band_axes.get(n).cloned().unwrap_or_default(), input, apply),
                BandsInput::Split(..) => apply,
            }
        }));
        let bands_row = pads::alone(Some("bands"), pad, (split_text, "levels kept".to_string()), self.pad_side(false));
        // Tape, width and the bass's width; beside them what the chain reads.
        let upright = |id: &'static str, label: &str, origin: f32, says: &dyn Fn(f32) -> String| {
            let v = shown(id);
            let mut f = Fader::new(v, says(v));
            f.origin = origin;
            f.label = Some(label.to_string());
            f.width = PARAM_W;
            f.height = PARAM_H;
            f.automated = self.studio.fx_automated(ch, slot, id);
            f.color = ink;
            self.param_bound(target, id, ch, f)
        };
        let percent = |v: f32| if v <= 0.0 { "off".to_string() } else { format!("{:.0}%", v * 100.0) };
        let wide = |v: f32| {
            if v <= 0.005 {
                "mono".to_string()
            } else if (v - 0.5).abs() <= 0.005 {
                "as it is".to_string()
            } else {
                format!("{:.0}%", width::side_gain(v) * 100.0)
            }
        };
        let below = |v: f32| if v <= 0.0 { "off".to_string() } else { format!("{:.0} hz", width::mono_hz(v)) };
        let figure = |name: &'static str, v: String| {
            let name = text(name).type_size(theme::CAPTION).color(theme::text_faint());
            row![name, space().width(Length::Fill), text(v).type_size(TEXT_SM).color(theme::text())].spacing(8).align_y(Alignment::Center)
        };
        let mut reads = Column::new().spacing(3).width(108);
        for (n, name) in BAND_NAMES.iter().enumerate() {
            reads = reads.push(figure(name, format!("-{:.1} db", reading.bands.gr_db[n])));
        }
        // How alike left and right are: +1 mono, 0 wide, below 0 parts go missing in mono.
        reads = reads.push(figure("corr", reading.correlation.map_or_else(|| "–".to_string(), |c| format!("{c:+.2}"))));
        let tape = upright("tape", "tape", 0.0, &percent);
        let stage = upright("width", "width", 0.5, &wide);
        let mono = upright("mono_below", "mono <", 0.0, &below);
        let last = row![tape, stage, mono, space().width(Length::Fill), reads].spacing(4).align_y(Alignment::Center);
        column![eq, bands_row, last].spacing(8).into()
    }

    /// tg-space: the space chooser and its credits, the pad (size across, decay up) over the
    /// space's shape, and the other parameters' faders.
    fn space(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use super::space::SpaceMsg;
        use crate::spaces::Group;
        let number = self.space_number(ch, slot);
        let (name, missing) = self.space_label(number);
        let entry = self.space_entry(number);
        let loaded = self.spaces.loaded.get(&number).and_then(|r| r.as_ref().ok());
        let failed = self.spaces.loaded.get(&number).and_then(|r| r.as_ref().err());
        // The chooser: generated, the app's, the user's; then "custom…" (a drop works too
        // while it is open).
        let open = self.view.popup == Some(Popup::Space(ch, slot));
        let shown = if missing { format!("{name} (missing)") } else { name };
        let pick = button(controls::with_caret(text(shown).type_size(TEXT_SM).color(if missing { theme::text_faint() } else { theme::text() }), open))
            .padding([3, 6])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(Popup::Space(ch, slot)));
        let menu = open.then(|| {
            let lib = &self.spaces.library;
            let mut items: Vec<_> = lib
                .entries
                .iter()
                .map(|e| item(e.name.clone(), Message::Space(SpaceMsg::Choose(ch, slot, e.id.clone())), e.number() == number))
                .collect();
            let count = |g: Group| lib.entries.iter().filter(|e| e.group <= g).count();
            let mut groups = vec![count(Group::Generated)];
            if count(Group::App) > groups[0] {
                groups.push(count(Group::App));
            }
            groups.push(lib.entries.len());
            groups.dedup();
            items.push(item("custom… (or drop a file)", Message::Space(SpaceMsg::Custom(ch, slot)), false));
            menu::panel(menu::grouped(items, &groups, 240.0, 320.0))
        });
        let pick = anchored(pick, menu, Align::Start, Message::Dismiss);
        let credits_on = self.spaces.credits;
        let credits = button(text("credits").type_size(theme::CAPTION).color(if credits_on { theme::text() } else { theme::text_dim() }))
            .padding([2, 4])
            .style(controls::toggle_style(credits_on))
            .on_press(Message::Space(SpaceMsg::Credits));
        let head = row![pick, space().width(Length::Fill), credits].spacing(6).align_y(Alignment::Center);
        let mut col = Column::new().spacing(6).push(head);
        if credits_on {
            let lines = entry
                .map(|e| crate::spaces::credits(e, loaded))
                .unwrap_or_else(|| vec!["this space is not here: put its file in the spaces folder".into()]);
            let mut c = Column::new().spacing(2);
            for (i, l) in lines.into_iter().enumerate() {
                c = c.push(text(l).type_size(theme::CAPTION).color(if i == 0 { theme::text_dim() } else { theme::text_faint() }));
            }
            col = col.push(c);
        }
        if let Some(e) = failed {
            col = col.push(text(e.clone()).type_size(theme::CAPTION).color(theme::text_faint()));
        }
        let (size, decay) = self.pad_at(ch, slot, super::mixer::SPACE_PAD, (0.5, 0.5));
        let automated = super::mixer::SPACE_PAD.iter().any(|id| self.studio.fx_automated(ch, slot, id));
        let pad = crate::ui::space::Pad {
            size,
            decay,
            length: self.studio.fx_param(ch, slot, "length").unwrap_or(soundcraft_dsp::plugins::space::ir::MAX_SECONDS),
            envelope: loaded.map(|l| (l.envelope.clone(), l.seconds)),
            ink: self.channel_color(ch),
            automated,
            route: self.pad_glide(&pad_press(self.fx_axes(ch, slot, &["size", "decay"])), (size, decay)),
        };
        let values = pad.values();
        col = col.push(pads::alone(None, self.bound_pad(self.fx_axes(ch, slot, &["size", "decay"]), None, |on| crate::ui::space::view(pad, on), move |i| mix(MixMsg::Space(ch, slot, i))), values, self.pad_side(false)));
        // The others in one row, each an equal share of it.
        let shown: Vec<&'static ParamInfo> = SPACE_INFO.params.iter().filter(|p| !["space", "size", "decay"].contains(&p.id)).collect();
        let w = (pads::inner(self.pane_w()) / shown.len().max(1) as f32).floor();
        let target = Target::Fx(ch, slot);
        let mut faders = Row::new();
        for p in shown {
            let v = self.moved_or(&self.param_press(target, p.id, ch), 0, self.studio.fx_param(ch, slot, p.id).unwrap_or(p.default));
            // (Its whole name is wider than its share.)
            let label = if p.id == "pre_delay" { "pre".into() } else { p.name.to_lowercase() };
            let mut f = param_fader(p, v, &label);
            f.width = w;
            faders = faders.push(self.param_bound(target, p.id, ch, f));
        }
        col.push(faders).into()
    }

    /// tg-dub: the mode chooser, sync and hold; the pad (rate across, intensity up) over the
    /// moving tape; the other parameters' faders.
    fn dub(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use super::mixer::{DUB_PAD, DUB_RESET};
        let v = |id: &str| self.studio.fx_param(ch, slot, id).unwrap_or(0.0);
        let mode = (v("mode").round().max(0.0) as usize).min(MODES.len() - 1);
        let (sync, hold) = (v("sync") >= 0.5, v("hold") >= 0.5);
        let open = self.view.popup == Some(Popup::DubMode(ch, slot));
        // The mode: a bound choice (see `bind`), its menu's items its options.
        let pick = self.bound_segments(
            self.mix_axes(Target::Fx(ch, slot), "mode", ch),
            None,
            move |driven, on| {
                let shown = driven.unwrap_or(mode);
                let words = text(format!("heads {}", MODES[shown.min(MODES.len() - 1)])).type_size(TEXT_SM);
                let words = if driven.is_some() { words.color(theme::accent()) } else { words };
                let pick = button(controls::with_caret(words, open)).padding([3, 6]).style(theme::trigger(open)).on_press(Message::Toggle(Popup::DubMode(ch, slot)));
                let menu = open.then(|| {
                    let items = MODES.iter().enumerate().map(|(i, m)| item(*m, on(i), i == mode)).collect();
                    menu::panel(menu::grouped(items, &[7], 160.0, 320.0))
                });
                anchored(pick, menu, Align::Start, Message::Dismiss).into()
            },
            move |i| mix(MixMsg::DubSet(ch, slot, "mode", i as f32)),
        );
        let switch = |name: &'static str, id: &'static str, own: bool| {
            self.bound_toggle(
                self.mix_axes(Target::Fx(ch, slot), id, ch),
                None,
                own,
                move |on, mark, press| {
                    button(row![controls::led(on, theme::accent(), true), text(name).type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                        .padding([2, 4])
                        .style(controls::toggle_style_mark(on, mark))
                        .on_press(press)
                        .into()
                },
                move |i| mix(MixMsg::DubSet(ch, slot, id, i as f32)),
            )
        };
        let head =
            row![pick, space().width(Length::Fill), switch("sync", "sync", sync), switch("hold", "hold", hold)].spacing(6).align_y(Alignment::Center);
        let (rate, intensity) = self.pad_at(ch, slot, DUB_PAD, DUB_RESET);
        let display = self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).dubs.get(&t)).filter(|d| d.slot == slot).copied();
        let pad = crate::ui::dub::Pad {
            rate,
            intensity,
            sync,
            heads: soundcraft_dsp::plugins::dub::heads_of(mode),
            spring: soundcraft_dsp::plugins::dub::has_spring(mode),
            display,
            ink: self.channel_color(ch),
            automated: DUB_PAD.iter().any(|id| self.studio.fx_automated(ch, slot, id)),
            route: self.pad_glide(&pad_press(self.fx_axes(ch, slot, &["rate", "intensity"])), (rate, intensity)),
        };
        let values = pad.values();
        let pad = pads::alone(None, self.bound_pad(self.fx_axes(ch, slot, &["rate", "intensity"]), None, |on| crate::ui::dub::view(pad, on), move |i| mix(MixMsg::Dub(ch, slot, i))), values, self.pad_side(false));
        let skip = ["rate", "intensity", "sync", "hold"];
        let faders = self.faders(&DUB_INFO, &skip, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot), ch);
        column![head, pad, faders].spacing(6).into()
    }

    /// tg-duck: "ducked by" (its source chooser) and sync; the "duck" pad (release across, depth
    /// up) over the gain reduction trace and the "shape" pad (onset across, curve up) over the
    /// envelope; the other parameters' faders.
    fn duck(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use crate::ui::duck::{self as duck_ui, Which};
        let v = |id: &str| self.studio.fx_param(ch, slot, id).unwrap_or(0.0);
        let sync = v("sync") >= 0.5;
        let open = self.view.popup == Some(Popup::DuckSource(ch, slot));
        let said = self.studio.duck_source_text(v("source"), v("note"));
        let quiet = said == "none" || said == "source gone";
        let pick = button(controls::with_caret(text(said).type_size(TEXT_SM).color(if quiet { theme::text_dim() } else { theme::text() }), open))
            .padding([3, 6])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(Popup::DuckSource(ch, slot)));
        let tip =
            container(text("a muted source still ducks: its hits drive the pump unheard").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let pick = iced::widget::tooltip(pick, tip, iced::widget::tooltip::Position::Bottom).gap(4);
        let menu = open.then(|| self.duck_sources(ch, slot));
        let pick = anchored(pick, menu, Align::Start, Message::Dismiss);
        let switch = self.bound_toggle(
            self.mix_axes(Target::Fx(ch, slot), "sync", ch),
            None,
            sync,
            |on, mark, press| {
                button(row![controls::led(on, theme::accent(), true), text("sync").type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                    .padding([2, 4])
                    .style(controls::toggle_style_mark(on, mark))
                    .on_press(press)
                    .into()
            },
            move |i| mix(MixMsg::DuckSet(ch, slot, "sync", i as f32)),
        );
        let head = row![caption("ducked by"), pick, space().width(Length::Fill), switch].spacing(6).align_y(Alignment::Center);
        let trace = self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).ducks.get(&t)).filter(|d| d.slot == slot).copied();
        let pad = |which: Which| {
            let (x, y) = self.pad_at(ch, slot, which.ids(), which.reset());
            let p = duck_ui::Pad {
                which,
                x,
                y,
                sync,
                ink: self.channel_color(ch),
                trace: (which == Which::Duck).then(|| trace.unwrap_or_default()),
                automated: which.ids().iter().any(|id| self.studio.fx_automated(ch, slot, id)),
                route: self.pad_glide(&pad_press(self.fx_axes(ch, slot, &which.ids())), (x, y)),
            };
            let name = match which {
                Which::Duck => "duck",
                Which::Shape => "shape",
            };
            let values = p.values();
            pads::cell(Some(name), self.bound_pad(self.fx_axes(ch, slot, &which.ids()), None, |on| duck_ui::view(p, on), move |i| mix(MixMsg::Duck(ch, slot, which, i))), values, self.pad_side(false))
        };
        let pads = pads::pair(pad(Which::Duck), pad(Which::Shape));
        let skip = ["source", "note", "release", "depth", "sync", "onset", "curve"];
        let faders = self.faders(&DUCK_INFO, &skip, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot), ch);
        let mut col = column![head].spacing(6);
        // Why it may not move: a third tg-duck on the channel; a muted source (it still ducks).
        let note = |s: String| text(s).type_size(theme::CAPTION).color(theme::text_dim());
        if !self.studio.duck_fed(ch, slot) {
            let n = soundcraft_dsp::plugins::duck::FED_PER_CHANNEL;
            let n = ["no", "one", "two", "three", "four"].get(n).copied().unwrap_or("few");
            col = col.push(note(format!("not ducking: only the first {n} tg-ducks on a channel duck")));
        } else if self.studio.duck_source_muted(ch, slot) {
            col = col.push(note("muted, still ducking: a ghost trigger".into()));
        }
        col = col.push(pads).push(faders);
        if v("low") >= 30.0 {
            col = col.push(text(format!("only below {:.0} hz ducks", v("low"))).type_size(theme::CAPTION).color(theme::text_faint()));
        }
        col.into()
    }

    /// tg-chop: the lowpass fader, the two pads ("pitch · move" for the left stick, "repeat ·
    /// shape" for the right), the highpass fader; under them the two sample slots, the gyro and
    /// spring switches.
    fn chop(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let side = self.pad_side(true);
        use crate::ui::chop::{self as chop_ui, Which};
        let target = Target::Fx(ch, slot);
        let reading = self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).chops.get(&t)).filter(|(s, _)| *s == slot).map(|(_, r)| *r);
        // The filters as the triggers play them: up closes (at rest open).
        let filter = |id: &'static str, short: &str| {
            let stored = self.studio.fx_param(ch, slot, id).unwrap_or(0.0);
            let v = self.device_travel(ch, slot, id).unwrap_or_else(|| self.moved_or(&self.param_press(target, id, ch), 0, stored));
            let hz = if id == "lowpass" { soundcraft_dsp::plugins::chop::lowpass_hz(v) } else { soundcraft_dsp::plugins::chop::highpass_hz(v) };
            let words = if v <= 0.0 { "open".to_string() } else { chop_hz(hz) };
            let mut f = Fader::new(v, words);
            f.label = Some(short.to_string());
            f.width = CHOP_FADER_W;
            pads::fit_beside(&mut f, side);
            f.automated = self.studio.fx_automated(ch, slot, id);
            f.color = self.channel_color(ch);
            self.param_bound(target, id, ch, f)
        };
        let pad = |which: Which| {
            let (x, y) = self.pad_at(ch, slot, which.ids(), which.reset());
            let p = chop_ui::Pad {
                which,
                x,
                y,
                ink: self.channel_color(ch),
                reading,
                automated: which.ids().iter().any(|id| self.studio.fx_automated(ch, slot, id)),
                // Its pads spring back and the matrix does not reach them: no route.
                route: crate::ui::xy_path::Glide::default(),
            };
            let values = p.values();
            pads::cell(Some(which.name()), self.bound_pad(self.fx_axes(ch, slot, &which.ids()), None, |on| chop_ui::view(p, on), move |i| mix(MixMsg::Chop(ch, slot, which, i))), values, side)
        };
        let top = pads::flanked(pads::inner(self.pane_w()), side, filter("lowpass", "lp"), pad(Which::Pitch), pad(Which::Repeat), filter("highpass", "hp"));
        let sounding = reading.map_or([false; 2], |r| r.sounding);
        let slots = column![self.chop_slot(ch, slot, 0, sounding[0]), self.chop_slot(ch, slot, 1, sounding[1])].spacing(4);
        column![top, slots, self.gyro_switch(ch, slot)].spacing(8).into()
    }

    /// tg-basics: the lowpass fader, the equalizer's graph, the highpass fader; under them the
    /// compressor's and the modulation's pads; under those the makeup and the modulation's type.
    /// The side its header shows (see `basics::Path`): the same controls on the channel's own
    /// instance or on the send path's, which adds a row for its tap and level, and is drawn in
    /// the auxes' colour.
    fn basics(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use super::basics::Path;
        use crate::ui::basics::{self as basics_ui, Which};
        use soundcraft_dsp::plugins::basics::{BAND_IDS, BANDS, MODS, highpass_hz, lowpass_hz};
        let path = self.basics_path(ch, slot);
        let id = move |x: &'static str| path.id(x);
        let target = Target::Fx(ch, slot);
        let ink = if path == Path::Send { self.channel_color(Channel::Aux(0)) } else { self.channel_color(ch) };
        let side = self.pad_side(true);
        let inner = pads::inner(self.pane_w());
        let filter = |own: &'static str, short: &str| {
            let pid = id(own);
            let stored = self.studio.fx_param(ch, slot, pid).unwrap_or(0.0);
            let v = self.moved_or(&self.param_press(target, pid, ch), 0, stored);
            let hz = if own == "lowpass" { lowpass_hz(v) } else { highpass_hz(v) };
            let words = if v <= 0.0 { "open".to_string() } else { chop_hz(hz) };
            let mut f = Fader::new(v, words);
            f.label = Some(short.to_string());
            f.width = CHOP_FADER_W;
            pads::fit_beside(&mut f, side);
            f.automated = self.studio.fx_automated(ch, slot, pid);
            f.color = ink;
            self.param_bound(target, pid, ch, f)
        };
        let mut handles = [(0.0, 0.5); BANDS];
        let mut automated = [false; BANDS];
        for (n, ids) in BAND_IDS.iter().enumerate() {
            let reset = (BASICS_INFO.param(ids[2]).map_or(0.5, |p| p.default), 0.5);
            handles[n] = self.pad_at(ch, slot, [id(ids[2]), id(ids[3])], reset);
            automated[n] = ids.iter().any(|own| self.studio.fx_automated(ch, slot, id(own)));
        }
        let graph = basics_ui::Eq {
            values: self.basics_values(ch, slot, path),
            handles,
            ink,
            sample_rate: self.studio.engine.session().sample_rate.as_f64() as f32,
            automated,
        };
        // Each band's handle a bound pad (frequency across, gain up); the rest the graph's own.
        let bands: Vec<Vec<Vec<crate::model::matrix::Target>>> = BAND_IDS.iter().map(|ids| self.fx_axes(ch, slot, &[id(ids[2]), id(ids[3])])).collect();
        let graph = self.pickable(basics_ui::eq(graph, move |i| {
            let apply = mix(MixMsg::BasicsEq(ch, slot, path, i));
            match i {
                basics_ui::EqInput::Band(n, input) => Message::Bound(Box::new(crate::app::bind::BoundEvent {
                    axes: bands.get(n).cloned().unwrap_or_default(),
                    input: crate::app::bind::BoundInput::Xy(input),
                    host: None,
                    apply: Some(Box::new(apply)),
                })),
                _ => apply,
            }
        }));
        // The graph as tall as a pad and as wide as two, the filters' sliders beside it.
        let top = pads::flanked_one(inner, side, filter("lowpass", "lp"), pads::wide(Some("eq"), graph, (String::new(), String::new()), side), filter("highpass", "hp"));
        let reading = match path {
            Path::Channel => self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).basics.get(&t)).filter(|(s, _)| *s == slot).map(|(_, r)| *r),
            Path::Send => self.studio.channel_track(ch).and_then(|t| self.meters.basics_send.get(&t)).copied(),
        };
        let v = |own: &'static str| self.studio.fx_param(ch, slot, id(own)).unwrap_or_else(|| BASICS_INFO.param(own).map_or(0.0, |p| p.default));
        let kind = (v("mod_type").round().max(0.0) as usize).min(MODS.len() - 1);
        let pad = |which: Which| {
            let ids = path.ids(which.ids());
            let (x, y) = self.pad_at(ch, slot, ids, which.reset());
            let p = basics_ui::Pad {
                which,
                x,
                y,
                ink,
                gr_db: reading.map_or(0.0, |r| r.gr_db),
                kind,
                automated: ids.iter().any(|pid| self.studio.fx_automated(ch, slot, pid)),
                route: self.pad_glide(&pad_press(self.fx_axes(ch, slot, &ids)), (x, y)),
            };
            let values = p.values();
            pads::cell(Some(which.name()), self.bound_pad(self.fx_axes(ch, slot, &ids), None, |on| basics_ui::pad(p, on), move |i| mix(MixMsg::Basics(ch, slot, path, which, i))), values, side)
        };
        // The makeup: auto (its value shown, dimmed), or set by its fader.
        let auto = v("auto_makeup") >= 0.5;
        let (cx, cy) = self.pad_at(ch, slot, path.ids(Which::Comp.ids()), Which::Comp.reset());
        // Auto: what it gives now (playing), else the most it would.
        let most = soundcraft_dsp::plugins::basics::auto_makeup(cx, cy);
        let makeup = if auto { reading.map_or(most, |r| r.makeup_db).min(24.0) } else { v("makeup") };
        let info = BASICS_INFO.param("makeup");
        let mut f = Fader::new(info.map_or(0.0, |p| p.to_normalized(makeup)), format!("{makeup:+.1} db"));
        f.label = Some("mkup".into());
        f.width = CHOP_FADER_W;
        pads::fit_beside(&mut f, side);
        f.color = ink;
        f.dim = auto;
        f.automated = self.studio.fx_automated(ch, slot, id("makeup"));
        // Pressed while auto: it takes over from the auto value (no jump); not a control of the
        // parameter then (nothing to automate: the auto value is shown).
        let fader: Element<'_, Message> =
            if auto { fader::view(f, move |_| mix(MixMsg::BasicsOverride(ch, slot, path, makeup))) } else { self.param_bound(target, id("makeup"), ch, f) };
        let switch = self.bound_toggle(
            self.mix_axes(target, id("auto_makeup"), ch),
            None,
            auto,
            |on, mark, press| controls::toggle_marked("auto makeup", on, Some(press), mark),
            move |i| super::basics::set(ch, slot, path.id("auto_makeup"), i as f32),
        );
        let amount = text(format!("{makeup:+.1} db")).type_size(theme::CAPTION).color(if auto { theme::text_faint() } else { theme::text_dim() });
        let types = self.bound_segments(
            self.mix_axes(target, id("mod_type"), ch),
            None,
            move |driven, pick| {
                // (Wrapped onto more lines where the modulate pad is narrow.)
                let mut types = row![].spacing(2).align_y(Alignment::Center);
                for (k, name) in MODS.iter().enumerate() {
                    let on = k == driven.unwrap_or(kind);
                    let mark = if driven.is_some() && on { controls::Mark::Driven } else { controls::Mark::None };
                    types = types.push(controls::toggle_marked(*name, on, Some(pick(k)), mark));
                }
                types.wrap().vertical_spacing(2).into()
            },
            move |k| super::basics::set(ch, slot, path.id("mod_type"), k as f32),
        );
        // Saturation: warmth to grit to heavy, its loudness kept (off at 0).
        let sat = self.moved_or(&self.param_press(target, id("saturation"), ch), 0, v("saturation"));
        let mut s = Fader::new(sat, if sat <= 0.0 { "off".to_string() } else { format!("{:.0}%", sat * 100.0) });
        s.label = Some("sat".into());
        s.width = CHOP_FADER_W;
        pads::fit_beside(&mut s, side);
        s.automated = self.studio.fx_automated(ch, slot, id("saturation"));
        s.color = ink;
        let saturation = self.param_bound(target, id("saturation"), ch, s);
        // Under each pad its own options, in its column (wrapped onto more lines where the pad is
        // narrow): the compressor's makeup switch and amount; the modulation's kind. The toggles'
        // LEDs on the pad's left edge (their grounds hang out by their inset).
        let comp = pads::footed(pad(Which::Comp), pad_foot(vec![switch, container(amount).padding([0.0, TOGGLE_INSET]).into()]), side);
        let modulate = pads::footed(pad(Which::Mod), pad_foot(vec![types]), side);
        let middle = pads::flanked(inner, side, fader, comp, modulate, saturation);
        // On the send side, under them: its tap and level.
        let mut col = column![top, middle].spacing(8);
        if path == Path::Send {
            col = col.push(self.basics_tap(ch, slot));
        }
        col.into()
    }

    /// tg-basics' send side's tap (`pre · post`, a bound choice) and, before the fader, its
    /// level (a bound slider): one quiet row's left part.
    fn basics_tap(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let target = Target::Fx(ch, slot);
        let pre = self.studio.fx_param(ch, slot, "send.pre").unwrap_or(0.0) >= 0.5;
        let tap = self.bound_segments(
            self.mix_axes(target, "send.pre", ch),
            None,
            move |driven, pick| {
                let shown = driven.map_or(pre, |k| k >= 1);
                let marks = [driven.is_some() && !shown, driven.is_some() && shown].map(|d| if d { controls::Mark::Driven } else { controls::Mark::None });
                let tap = controls::group_marked(vec![("pre".into(), shown, Some(pick(1))), ("post".into(), !shown, Some(pick(0)))], [2.0, 7.0], &marks);
                crate::ui::audio_header::tip(tap, "where the sends are fed from: before the channel fader (at the level beside), or after it")
            },
            move |k| super::basics::set(ch, slot, "send.pre", k as f32),
        );
        // The level: shown before the fader only; its room kept (the row keeps its shape).
        let level: Element<'_, Message> = match self.binding(self.mix_axes(target, "send.level", ch), "level", Some("the sends' feed before the fader: it scales both sends")) {
            Some(b) if pre => {
                let look = crate::app::bind::SliderLook { label_w: 30.0, lead: 0.0, value_w: 52.0, height: 22.0, gap: 6.0, cut: false, stacked: false };
                self.bound_hslider(&b, None, look)
            }
            _ => space().into(),
        };
        row![tap, container(level).width(Length::Fill)].spacing(8).align_y(Alignment::Center).into()
    }

    /// tg-stack: its warning; the floor (the gain dial, the pedals' switches and order, and each
    /// pedal's pads and switches while it is on); then the amp:
    /// the gamepad's row as the pad has it (the master fader, the "volume" pad,
    /// the "tone" pad, the presence fader), the input gain under the volume pad and mid under the
    /// tone pad (both outside the gamepad's row); the speaker's switch; and set
    /// apart under them, the condition from mint to trash.
    fn stack(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use crate::ui::stack::{self as amp_ui, Which};
        use soundcraft_dsp::plugins::stack::CABS;
        use soundcraft_dsp::plugins::stack::pedals::{ORDERS, WAH_MODES, WAH_RANGES, WAH_SWEEPS};
        let target = Target::Fx(ch, slot);
        let ink = self.channel_color(ch);
        let default = |id: &str| STACK_INFO.param(id).map_or(0.0, |p| p.default);
        // A control's travel as it sounds: the gamepad's (held), the rows', the stored value.
        let travel = |id: &'static str| {
            let stored = self.studio.fx_param(ch, slot, id).unwrap_or_else(|| default(id));
            self.device_travel(ch, slot, id).unwrap_or_else(|| self.moved_or(&self.param_press(target, id, ch), 0, stored))
        };
        let stored = |id: &str| self.studio.fx_param(ch, slot, id).unwrap_or_else(|| default(id));
        let floor = amp_ui::Floor {
            mode: stored("wah_mode").round().max(0.0) as usize,
            range: stored("wah_range").round().max(0.0) as usize,
            down: stored("wah_sweep") >= 0.5,
            start: travel("wah_start"),
            peak: travel("wah_peak"),
            decay: travel("wah_decay"),
            drive: travel("fuzz_drive"),
        };
        let side = self.pad_side(true);
        let lever = |id: &'static str, short: &str, words: String| {
            let mut f = Fader::new(travel(id), words);
            f.label = Some(short.to_string());
            f.width = CHOP_FADER_W;
            pads::fit_beside(&mut f, side);
            f.automated = self.studio.fx_automated(ch, slot, id);
            f.color = ink;
            self.param_bound(target, id, ch, f)
        };
        let pad = |which: Which| {
            let (x, y) = self.pad_at(ch, slot, which.ids(), which.reset());
            let p = amp_ui::Pad {
                which,
                x,
                y,
                mid: travel("mid"),
                floor,
                ink,
                automated: which.ids().iter().any(|id| self.studio.fx_automated(ch, slot, id)),
                route: self.pad_glide(&pad_press(self.fx_axes(ch, slot, &which.ids())), (x, y)),
            };
            let values = p.values();
            let side = if matches!(which, Which::Volume | Which::Tone) { side } else { self.pad_side(false) };
            pads::cell(Some(which.name()), self.bound_pad(self.fx_axes(ch, slot, &which.ids()), None, |on| amp_ui::view(p, on), move |i| mix(MixMsg::Stack(ch, slot, which, i))), values, side)
        };
        let master = travel("master");
        let presence = travel("presence");
        let top = pads::flanked(
            pads::inner(self.pane_w()),
            side,
            lever("master", "mstr", amp_ui::master_text(master)),
            pad(Which::Volume),
            pad(Which::Tone),
            lever("presence", "pres", amp_ui::dial(presence)),
        );
        // A small lying fader: its name, the fader, its value.
        let small = |id: &'static str, name: &'static str, w: f32, value: String| {
            let mut f = Fader::new(travel(id), String::new());
            f.horizontal = true;
            f.width = w;
            f.height = 18.0;
            f.color = ink;
            f.automated = self.studio.fx_automated(ch, slot, id);
            let fader = self.param_bound(target, id, ch, f);
            (caption(name), fader, text(value).type_size(theme::CAPTION).color(theme::text_dim()))
        };
        // The floor's switches: a choice as segments, an on/off as a toggle.
        let choose = |id: &'static str, names: &'static [&'static str]| {
            let own = (stored(id).round().max(0.0) as usize).min(names.len() - 1);
            self.bound_segments(
                self.mix_axes(target, id, ch),
                None,
                move |driven, pick| {
                    let shown = driven.unwrap_or(own);
                    let marks: Vec<controls::Mark> = (0..names.len()).map(|k| seg_mark(driven, own, k)).collect();
                    let items = names.iter().enumerate().map(|(k, name)| ((*name).to_string(), k == shown, Some(pick(k)))).collect();
                    controls::group_marked(items, [2.0, 7.0], &marks)
                },
                move |k| mix(MixMsg::StackSet(ch, slot, id, k as f32)),
            )
        };
        let step_on = |id: &'static str, name: &'static str| {
            self.bound_toggle(
                self.mix_axes(target, id, ch),
                None,
                stored(id) >= 0.5,
                move |on, mark, press| controls::toggle_marked(name, on, Some(press), mark),
                move |i| mix(MixMsg::StackSet(ch, slot, id, i as f32)),
            )
        };
        fn tip<'a>(e: Element<'a, Message>, s: &'static str) -> Element<'a, Message> {
            let t = container(text(s).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(e, t, iced::widget::tooltip::Position::Top).gap(4).into()
        }
        // The gain dial: -11 to 11, 0 in its middle, its right quarter a danger zone.
        let gain = {
            let d = self.moved_or(&self.param_press(target, "gain", ch), 0, stored("gain"));
            let mut f = Fader::new(STACK_INFO.param("gain").map_or(0.5, |p| p.to_normalized(d)), String::new());
            f.horizontal = true;
            f.origin = 0.5;
            f.width = 150.0;
            f.height = 18.0;
            f.color = ink;
            f.danger = Some(amp_ui::GAIN_DANGER);
            f.automated = self.studio.fx_automated(ch, slot, "gain");
            let fader = self.param_bound(target, "gain", ch, f);
            let name = tip(
                caption("gain"),
                "a gain stage before the pedals, -11 to 11:\nfour db a step, into its own rails. turned\nright up it is a square wave. 0: not there.",
            );
            let value = container(text(amp_ui::gain_text(d)).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None))
                .width(30)
                .align_x(iced::alignment::Horizontal::Right);
            row![name, space().width(Length::Fill), fader, value].spacing(6).align_y(Alignment::Center)
        };
        let pedals = row![step_on("wah", "auto-wah"), step_on("fuzz", "fuzz"), space().width(Length::Fill), choose("order", &ORDERS)].spacing(10).align_y(Alignment::Center);
        let mut floor_rows = column![gain, pedals].spacing(8);
        let wah_body = || -> Element<'_, Message> {
            let switches = row![choose("wah_range", &WAH_RANGES), choose("wah_sweep", &WAH_SWEEPS), space().width(Length::Fill), step_on("wah_boost", "boost")]
                .spacing(8)
                .align_y(Alignment::Center);
            let mode = row![caption("mode"), space().width(Length::Fill), choose("wah_mode", &WAH_MODES)].spacing(6).align_y(Alignment::Center);
            column![pads::pair(pad(Which::Sweep), pad(Which::Motion)), mode, switches].spacing(8).into()
        };
        let fuzz_body = || -> Element<'_, Message> {
            let level = travel("fuzz_level");
            let (name, fader, value) = small("fuzz_level", "level", 96.0, amp_ui::dial(level));
            let level = row![name, space().width(Length::Fill), fader, value].spacing(6).align_y(Alignment::Center);
            column![pads::pair(pad(Which::Bite), pad(Which::Nerve)), level].spacing(8).into()
        };
        let (wah_on, fuzz_on) = (stored("wah") >= 0.5, stored("fuzz") >= 0.5);
        let fuzz_first = stored("order") >= 0.5;
        for wah in if fuzz_first { [false, true] } else { [true, false] } {
            if wah && wah_on {
                floor_rows = floor_rows.push(wah_body());
            } else if !wah && fuzz_on {
                floor_rows = floor_rows.push(fuzz_body());
            }
        }
        let warning = crate::ui::danger::banner("IT MIGHT GET LOUD. BEWARE OF THE DANGER ZONES.");
        // Input, under the volume pad: its value in db, its travel the parameter's own.
        let input_db = {
            let stored = self.studio.fx_param(ch, slot, "input").unwrap_or_else(|| default("input"));
            self.moved_or(&self.param_press(target, "input", ch), 0, stored)
        };
        let input = {
            let travel = STACK_INFO.param("input").map_or(0.0, |p| p.to_normalized(input_db));
            let mut f = Fader::new(travel, String::new());
            f.horizontal = true;
            // Narrower than mid's: its readout is longer and the pad's half is all it has.
            f.width = 32.0;
            f.height = 18.0;
            f.color = ink;
            f.automated = self.studio.fx_automated(ch, slot, "input");
            let fader = self.param_bound(target, "input", ch, f);
            let tip = container(text("gain before the first tube: push a quiet\nsource into the amp without touching\nmaster. 0 db as the amp always was.").type_size(theme::CAPTION))
                .padding([4, 8])
                .style(theme::popover);
            let name = iced::widget::tooltip(caption("input"), tip, iced::widget::tooltip::Position::Top).gap(4);
            let value = text(amp_ui::input_text(input_db)).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
            row![name, space().width(Length::Fill), fader, value].spacing(4).align_y(Alignment::Center)
        };
        // Mid, under the tone pad.
        let mid = travel("mid");
        let (name, fader, value) = small("mid", "mid", 56.0, amp_ui::dial(mid));
        let mid = row![name, space().width(Length::Fill), fader, value].spacing(6).align_y(Alignment::Center);
        let under = row![
            space().width(CHOP_FADER_W),
            Row::new().push(container(input).width(Length::FillPortion(1))).push(container(mid).width(Length::FillPortion(1))).spacing(pads::PAD_GAP),
            space().width(CHOP_FADER_W),
        ]
        .spacing(4);
        // The speaker and mic.
        let cab = (self.studio.fx_param(ch, slot, "cab").unwrap_or(0.0).round().max(0.0) as usize).min(CABS.len() - 1);
        let cabs = self.bound_segments(
            self.mix_axes(Target::Fx(ch, slot), "cab", ch),
            None,
            move |driven, pick| {
                let shown = driven.unwrap_or(cab);
                let marks: Vec<controls::Mark> = (0..CABS.len()).map(|k| seg_mark(driven, cab, k)).collect();
                let cabs = CABS.iter().enumerate().map(|(k, name)| ((*name).to_string(), k == shown, Some(pick(k)))).collect();
                controls::group_marked(cabs, [2.0, 7.0], &marks)
            },
            move |k| mix(MixMsg::StackSet(ch, slot, "cab", k as f32)),
        );
        let speaker = row![caption("speaker"), space().width(Length::Fill), cabs].spacing(6).align_y(Alignment::Center);
        let feedback = self.stack_feedback(ch, slot);
        let tuner = self.stack_tuner(ch, slot);
        // The condition, its own: mint … trash.
        let c = travel("condition");
        let (_, fader, _) = small("condition", "condition", 132.0, String::new());
        let faint = |s: &'static str| text(s).type_size(theme::CAPTION).color(theme::text_faint());
        let tip = container(
            text("the amp's age: sag, drifting tubes and tone,\nhum and hiss; past six, dirty pots and\nringing tubes. the same amp every time.")
                .type_size(theme::CAPTION),
        )
        .padding([4, 8])
        .style(theme::popover);
        let name = iced::widget::tooltip(caption("condition"), tip, iced::widget::tooltip::Position::Top).gap(4);
        let word = text(amp_ui::condition_word(c)).type_size(theme::CAPTION).color(theme::text_dim());
        let condition =
            row![name, container(word).width(40), space().width(Length::Fill), faint("mint"), fader, faint("trash")].spacing(6).align_y(Alignment::Center);
        let body = column![warning, floor_rows, top, under, speaker, feedback, container(condition).padding(Padding { top: 6.0, ..Padding::ZERO })].spacing(8);
        column![tuner, body].into()
    }

    /// tg-stack's tuner row, under its header: the note in its colour, the cents meter, the
    /// cents. Closed, the same row with no height (the tree keeps its shape).
    fn stack_tuner(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use crate::ui::stack::{self as amp_ui, IN_TUNE};
        let open = self.view.tuners.contains(&(ch, slot));
        let shown = self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).amps.get(&t)).filter(|t| t.slot == slot).and_then(|t| t.shown);
        let (note, cents) = amp_ui::tuner_words(shown);
        let colour = match shown {
            Some((n, _)) => crate::ui::note_colour::of(n),
            None => theme::text_faint(),
        };
        let in_tune = shown.is_some_and(|(_, c)| c.abs() <= IN_TUNE);
        let cents = text(cents).type_size(theme::CAPTION).color(if in_tune { theme::accent() } else { theme::text_dim() });
        let line = row![
            container(text(note).type_size(TEXT_SM).color(colour)).width(34),
            amp_ui::meter(shown.map(|(_, c)| c)),
            container(cents).width(26).align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let pad = if open { Padding { bottom: 10.0, ..Padding::ZERO } } else { Padding::ZERO };
        container(line).height(if open { Length::Shrink } else { Length::Fixed(0.0) }).padding(pad).clip(true).into()
    }

    /// tg-stack's room feedback: its switch, and the intensity (1 … 11, dimmed while off).
    fn stack_feedback(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use crate::ui::stack as amp_ui;
        let target = Target::Fx(ch, slot);
        let on = self.studio.fx_param(ch, slot, "feedback").unwrap_or(0.0) >= 0.5;
        let info = STACK_INFO.param("feedback_amount");
        let stored = self.studio.fx_param(ch, slot, "feedback_amount").or(info.map(|p| p.default)).unwrap_or(5.0);
        let v = self.moved_or(&self.param_press(target, "feedback_amount", ch), 0, stored);
        let mut f = Fader::new(info.map_or(0.4, |p| p.to_normalized(v)), String::new());
        f.horizontal = true;
        f.width = 72.0;
        f.height = 18.0;
        f.color = if on { self.channel_color(ch) } else { theme::fade(self.channel_color(ch), 0.35) };
        f.danger = Some(crate::ui::stack::FEEDBACK_DANGER);
        f.automated = self.studio.fx_automated(ch, slot, "feedback_amount");
        let fader = self.param_bound(target, "feedback_amount", ch, f);
        let words = |s: &'static str| text(s).type_size(theme::CAPTION);
        fn tip<'a>(e: Element<'a, Message>, s: &'static str) -> Element<'a, Message> {
            let t = container(text(s).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(e, t, iced::widget::tooltip::Position::Top).gap(4).into()
        }
        let switch = self.bound_toggle(
            self.mix_axes(target, "feedback", ch),
            None,
            on,
            |on, mark, press| controls::toggle_marked("room feedback", on, Some(press), mark),
            move |i| mix(MixMsg::StackSet(ch, slot, "feedback", i as f32)),
        );
        let switch = tip(switch, "the speaker's sound coming back through the\nstrings: a held note blooms into feedback.\nthe speaker setting shapes the room.");
        let dim = if on { theme::text_dim() } else { theme::text_faint() };
        let name = tip(words("intensity").color(dim).into(), "how strongly the room couples back:\n1 a little sustain, 11 takes off readily.");
        let value = container(text(amp_ui::intensity_text(v)).type_size(theme::CAPTION).color(dim)).width(16).align_x(iced::alignment::Horizontal::Right);
        row![switch, space().width(Length::Fill), name, fader, value].spacing(6).align_y(Alignment::Center).into()
    }

    /// A device's "gyro → sends" switch (see `pad_map`): available with a pad whose motion is
    /// read; on, its sends follow the pad's tilt while the pad is held.
    fn gyro_switch(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use super::pad_map::PadMapMsg;
        let on = self.pad_device(ch, slot).is_some_and(|d| d.gyro);
        let available = self.gyro_available();
        let press = available.is_ok().then_some(Message::PadMap(PadMapMsg::Gyro(ch, slot)));
        // Switched on earlier, it can always be switched off.
        let press = if on { Some(Message::PadMap(PadMapMsg::Gyro(ch, slot))) } else { press };
        let spring = self.springs(ch, slot);
        let spring = controls::toggle("spring", spring, Some(Message::PadMap(PadMapMsg::Spring(ch, slot))));
        let mut line = row![spring, controls::toggle("gyro → sends", on, press)].spacing(8).align_y(Alignment::Center);
        let note = match available {
            Err(why) => why.to_string(),
            Ok(()) if on && !self.holds_pad(ch, slot) => "while the gamepad icon is on".into(),
            Ok(()) => "roll: send 1 · pitch: send 2".into(),
        };
        line = line.push(text(note).type_size(theme::CAPTION).color(theme::text_faint()));
        line.into()
    }

    /// One of tg-chop's sample slots: its button (held: it plays), its sample's name (a file
    /// dropped while it was last pointed at replaces it), the trim, and the file button.
    fn chop_slot(&self, ch: Channel, slot: usize, side: usize, sounding: bool) -> Element<'_, Message> {
        use super::chop::{ChopMsg, SLOT_IDS, SLOT_KEYS};
        let held = self.chop_held(ch, slot, side);
        let lit = held || sounding;
        let key = container(
            row![
                controls::led(lit, self.channel_color(ch), true),
                text(SLOT_KEYS[side]).type_size(TEXT_SM).color(if lit { theme::text() } else { theme::text_dim() })
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([2, 6])
        .style(move |_: &iced::Theme| iced::widget::container::Style {
            background: Some(iced::Background::Color(theme::ink(if held { 22 } else { 8 }))),
            border: iced::Border { color: theme::ink(if held { 90 } else { 40 }), width: 1.0, radius: 999.0.into() },
            ..iced::widget::container::Style::default()
        });
        let key = iced::widget::mouse_area(key)
            .on_press(Message::Chop(ChopMsg::Hold(ch, slot, side, true)))
            .on_release(Message::Chop(ChopMsg::Hold(ch, slot, side, false)))
            .on_exit(Message::Chop(ChopMsg::Hold(ch, slot, side, false)))
            .interaction(iced::mouse::Interaction::Pointer);
        let name = self.chop_name(ch, slot, side);
        let bundled = self.chop_number(ch, slot, side) == crate::chop_samples::BUNDLED[side].number;
        let mut line = row![key, text(name).type_size(TEXT_SM).color(theme::text()).wrapping(iced::widget::text::Wrapping::None)]
            .spacing(8)
            .align_y(Alignment::Center);
        if !bundled {
            line = line.push(
                button(text("default").type_size(theme::CAPTION).color(theme::text_faint()))
                    .padding([1, 4])
                    .style(theme::icon_button(false))
                    .on_press(Message::Chop(ChopMsg::Default(ch, slot, side))),
            );
        }
        let trim_id = SLOT_IDS[side][1];
        let target = Target::Fx(ch, slot);
        let info = CHOP_INFO.param(trim_id);
        let stored = self.studio.fx_param(ch, slot, trim_id).unwrap_or(0.0);
        let v = self.moved_or(&self.param_press(target, trim_id, ch), 0, stored);
        let mut f = Fader::new(info.map_or(0.5, |p| p.to_normalized(v)), String::new());
        f.horizontal = true;
        f.origin = info.map_or(0.0, |p| p.to_normalized(0.0));
        f.width = 72.0;
        f.height = 18.0;
        f.automated = self.studio.fx_automated(ch, slot, trim_id);
        let trim = self.param_bound(target, trim_id, ch, f);
        let file = button(icon(Icon::Folder, 12.0, theme::text_dim()))
            .padding(4)
            .style(theme::icon_button(false))
            .on_press(Message::Chop(ChopMsg::File(ch, slot, side)));
        let line = line
            .push(space().width(Length::Fill))
            .push(trim)
            .push(text(format!("{v:+.1} db")).type_size(theme::CAPTION).color(theme::text_dim()).width(46))
            .push(file);
        iced::widget::mouse_area(line).on_enter(Message::Chop(ChopMsg::Point(Some((ch, slot, side))))).into()
    }

    /// tg-duck's "ducked by" chooser: none, then each track's rows or notes, grouped; audio
    /// tracks listed, not offered.
    fn duck_sources(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let v = |id: &str| self.studio.fx_param(ch, slot, id).unwrap_or(0.0);
        self.source_menu(ch, v("source"), v("note"), "none".into(), move |to| mix(MixMsg::DuckSource(ch, slot, to)))
    }

    /// The chooser of a note-triggered duck's source (tg-duck's, tg-noise's pump): `source` and
    /// `note` as set, `first` what comes before the tracks, each pick's message from `msg`.
    fn source_menu(
        &self,
        ch: Channel,
        source: f32,
        note: f32,
        first: First,
        msg: impl Fn(Option<(soundcraft_engine::model::TrackId, Option<u8>)>) -> Message + 'static,
    ) -> Element<'_, Message> {
        let (now, note) = (source.round().max(0.0) as u64, crate::ducking::note_of(note));
        let pick = |label: String, to: Option<(soundcraft_engine::model::TrackId, Option<u8>)>, on: bool| {
            button(text(label).type_size(TEXT_SM).wrapping(iced::widget::text::Wrapping::None))
                .padding([3, 10])
                .width(Length::Fill)
                .style(theme::menu_item(on))
                .on_press(msg(to))
        };
        let mut col = Column::new().spacing(1).width(Length::Fill);
        col = col.push(pick(first.none.into(), None, now == 0));
        if let Some(by_hand) = first.manually {
            let on = source == soundcraft_dsp::plugins::contraption::MANUALLY;
            let entry = button(text("manually").type_size(TEXT_SM).wrapping(iced::widget::text::Wrapping::None))
                .padding([3, 10])
                .width(Length::Fill)
                .style(theme::menu_item(on))
                .on_press(by_hand);
            col = col.push(crate::ui::audio_header::tip(entry.into(), "only clicks on the model strike it,\nand the knocks kept in the events lane"));
        }
        if !first.tracks {
            return menu::panel(container(col).width(200));
        }
        let groups = self.studio.duck_sources(ch);
        if groups.is_empty() {
            col = col.push(container(text("no track plays notes yet").type_size(theme::CAPTION).color(theme::text_faint())).padding([4, 10]));
        }
        for g in groups {
            col = col.push(container(caption(g.name.clone())).padding(Padding { top: 6.0, right: 10.0, bottom: 1.0, left: 10.0 }));
            if g.audio {
                col = col.push(container(text("extract to notes first").type_size(theme::CAPTION).color(theme::text_faint())).padding([2, 10]));
                continue;
            }
            let here = now == g.track.0;
            let every = if g.rows.is_empty() { "every note" } else { "every hit" };
            col = col.push(pick(every.into(), Some((g.track, None)), here && note.is_none()));
            for (name, n) in &g.rows {
                col = col.push(pick((*name).to_string(), Some((g.track, Some(*n))), here && note == Some(*n)));
            }
        }
        let list = theme::scroll(col).height(Length::Shrink);
        menu::panel(container(list).width(200).max_height(340.0))
    }

    /// tg-tune: its "pitch" pad over the pitch trace and its quiet "voice" pad, the note heard,
    /// and the key it tunes to (the project's, or its own with the override on).
    fn tune(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use crate::ui::tune::{self as tune_ui, Which};
        let trace = self.studio.channel_track(ch).and_then(|t| self.displays(ch, slot).tunes.get(&t)).filter(|d| d.slot == slot).copied();
        let own = self.studio.fx_param(ch, slot, "override").unwrap_or(0.0) >= 0.5;
        let (p_root, p_mode) = self.studio.key();
        let (root, mode) = if own {
            let root = self.studio.fx_param(ch, slot, "key").unwrap_or(0.0).round().clamp(0.0, 11.0) as u8;
            let mask = self.studio.fx_param(ch, slot, "scale").unwrap_or(0.0).round().clamp(0.0, 4095.0) as u16;
            (root, crate::model::scales::mode_of(mask).map_or_else(|| "custom".to_string(), str::to_string))
        } else {
            (p_root, p_mode)
        };
        let mask = soundcraft_dsp::scales::mask_of(&mode).unwrap_or(0xfff);
        let pad = |which: Which| {
            let (x, y) = self.tune_at(ch, slot, which);
            let automated = which.ids().iter().any(|id| self.studio.fx_automated(ch, slot, id));
            let p = tune_ui::Pad {
                which,
                x,
                y,
                ink: self.channel_color(ch),
                trace: (which == Which::Pitch).then(|| trace.unwrap_or_default()),
                key: (root, mask),
                automated,
                route: self.pad_glide(&pad_press(self.fx_axes(ch, slot, &which.ids())), (x, y)),
            };
            let name = match which {
                Which::Pitch => "pitch",
                Which::Voice => "voice",
            };
            let values = p.values();
            pads::cell(Some(name), self.bound_pad(self.fx_axes(ch, slot, &which.ids()), None, |on| tune_ui::view(p, on), move |i| mix(MixMsg::Tune(slot, which, i))), values, self.pad_side(false))
        };
        let pads = pads::pair(pad(Which::Pitch), pad(Which::Voice));
        // The note heard, and where it goes.
        let r = trace.map(|t| t.reading).unwrap_or_default();
        let mut heard = row![text(tune_ui::note_text(&r)).type_size(TEXT_SM).color(if r.input.is_some() { theme::text() } else { theme::text_faint() })]
            .spacing(6)
            .align_y(Alignment::Center);
        if r.input.is_some()
            && let Some(t) = tune_ui::target_text(&r)
        {
            heard = heard.push(text(format!("→ {t}")).type_size(TEXT_SM).color(theme::text_dim()));
        }
        // The key: the project's (faint, "· project"), or its own choosers.
        let toggle = button(row![controls::led(own, theme::accent(), true), text("override").type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
            .padding([2, 4])
            .style(controls::toggle_style(own))
            .on_press(mix(MixMsg::TuneKey(slot, TuneKey::Override)));
        let note = crate::model::scales::NOTE_NAMES[usize::from(root % 12)].to_lowercase();
        let mut key = row![hang(toggle, 4.0, 0.0)].spacing(8).align_y(Alignment::Center);
        if own {
            let pop = |p: Popup| self.view.popup == Some(p);
            let root_menu = anchored(
                button(controls::with_caret(text(note).type_size(TEXT_SM).color(theme::text()), pop(Popup::TuneRoot)))
                    .padding([3, 6])
                    .style(theme::trigger(pop(Popup::TuneRoot)))
                    .on_press(Message::Toggle(Popup::TuneRoot)),
                pop(Popup::TuneRoot).then(|| menu::roots_menu(root, move |r| mix(MixMsg::TuneKey(slot, TuneKey::Root(r))))),
                Align::Start,
                Message::Dismiss,
            );
            let mode_menu = anchored(
                button(controls::with_caret(text(mode.clone()).type_size(TEXT_SM).color(theme::text()), pop(Popup::TuneMode)))
                    .padding([3, 6])
                    .style(theme::trigger(pop(Popup::TuneMode)))
                    .on_press(Message::Toggle(Popup::TuneMode)),
                pop(Popup::TuneMode).then(|| menu::modes_menu(&mode, &self.view.mode_filter, move |m| mix(MixMsg::TuneKey(slot, TuneKey::Mode(m))))),
                Align::Start,
                Message::Dismiss,
            );
            key = key.push(root_menu).push(mode_menu);
        } else {
            key = key
                .push(text(format!("{note} {mode}")).type_size(TEXT_SM).color(theme::text_faint()))
                .push(text("· project").type_size(theme::CAPTION).color(theme::text_faint()));
        }
        column![pads, heard, key].spacing(6).into()
    }

    /// The main tab's aux returns: a slot each for one send effect (chosen like an insert),
    /// fed by the tracks' sends (their xy pads) and returned into main. One with an effect is a
    /// row (see `rows`); an empty one its chooser alone.
    fn auxes(&self) -> Element<'_, Message> {
        let mut col = Column::new().spacing(10);
        // The aux solo's switch by the heading (see `aux_solo`).
        // Its auto-automate lane under the heading (no height at rest).
        let heading = row![caption("aux sends"), self.aux_solo_switch(), space().width(Length::Fill), caption("fed by each track's xy pad")]
            .spacing(10)
            .align_y(Alignment::Center);
        col = col.push(column![heading, self.auto_slot(&self.aux_solo_host())]);
        let s = self.scope(Channel::Main, false);
        for n in 0..crate::mixer::AUX.len() {
            col = col.push(match self.studio.aux_effect(n) {
                Some(_) => self.row(&s, &RowKind::Aux(n)),
                None => self.aux_lead(n),
            });
        }
        col.into()
    }

    /// An aux return's words and its effect's chooser.
    fn aux_lead(&self, n: usize) -> Element<'_, Message> {
        let label = text(format!("aux {}", n + 1)).type_size(TEXT_SM).color(theme::text_dim());
        let open = self.view.popup == Some(Popup::AuxFx(n));
        let name = self.studio.aux_effect(n).map(|id| self.fx_name(&id));
        let quiet = name.is_none();
        let pick = button(controls::with_caret(
            text(name.unwrap_or_else(|| "choose effect".into())).type_size(TEXT_SM).color(if quiet { theme::text_dim() } else { theme::text() }),
            open,
        ))
        .padding([1, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::AuxFx(n)));
        let pick = anchored(pick, open.then(|| self.fx_list(move |id| mix(MixMsg::SetAux(n, id)))), Align::Start, Message::Dismiss);
        row![container(label).width(44), pick].spacing(4).align_y(Alignment::Center).into()
    }

    /// An aux return's effect's controls.
    fn aux_body(&self, n: usize) -> Element<'_, Message> {
        let ch = Channel::Aux(n);
        let Some(id) = self.studio.aux_effect(n) else { return space().into() };
        match soundcraft_dsp::plugin_info(&id) {
            Some(info) if info.id == SPACE_INFO.id => self.space(ch, 0),
            Some(info) if info.id == DUB_INFO.id => self.dub(ch, 0),
            Some(info) if info.id == DUCK_INFO.id => self.duck(ch, 0),
            Some(info) if info.id == CHOP_INFO.id => self.chop(ch, 0),
            Some(info) if info.id == BASICS_INFO.id => self.basics(ch, 0),
            Some(info) if info.id == STACK_INFO.id => self.stack(ch, 0),
            Some(info) if crate::mixer::BOTH.contains(&info.id) => self.contraption(crate::app::contraption::Seat { ch, slot: Some(0) }),
            Some(info) => self.generic(info, |p| self.studio.fx_param(ch, 0, p.id), Target::Fx(ch, 0), ch),
            None => {
                text("this plugin is shaped in its own window (open it from a track's chain).").type_size(theme::CAPTION).color(theme::text_faint()).into()
            }
        }
    }

    /// The effect chooser: the built-in effects, then the scanned plugins; a pick sends `on`.
    fn fx_list(&self, on: impl Fn(String) -> Message) -> Element<'_, Message> {
        let builtin = crate::mixer::builtin_effects();
        let labels: Vec<String> = builtin.iter().map(|p| p.name.clone()).chain(self.hosted_fx.iter().map(|p| p.name.clone())).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let shown = menu::filter_labels(&refs, &self.view.fx_filter);
        let filtering = !self.view.fx_filter.trim().is_empty();
        let ids: Vec<(&str, &str)> =
            builtin.iter().map(|p| (p.name.as_str(), p.id.as_str())).chain(self.hosted_fx.iter().map(|p| (p.name.as_str(), p.id.as_str()))).collect();
        let items =
            shown.iter().filter_map(|label| ids.iter().find(|(n, _)| n == label).map(|(n, id)| item(*n, on((*id).to_string()), false))).collect();
        // Groups (unfiltered): the tg- family, the other built-ins, the scanned plugins.
        let mut groups = Vec::new();
        if !filtering {
            groups.push(builtin.iter().filter(|p| crate::mixer::is_tg(&p.name)).count());
            if !self.hosted_fx.is_empty() {
                groups.push(builtin.len());
            }
        }
        let list = menu::grouped(items, &groups, 240.0, 320.0);
        menu::panel(menu::filtered(&self.view.fx_filter, fx_filter, list))
    }
}

/// The thin line between main's two sections.
fn space_line<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())).into()
}

/// A strip's play/stop: the glyph alone; a faint ground under the pointer; armed, a soft glow in
/// the accent (the glyph itself pulses).
fn play_stop_style(armed: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: hot.then_some(iced::Background::Color(theme::ink(12))),
            text_color: theme::text(),
            border: iced::Border { color: Color::TRANSPARENT, width: 0.0, radius: 4.0.into() },
            shadow: if armed {
                iced::Shadow { color: theme::fade(theme::accent(), 0.25), offset: iced::Vector::ZERO, blur_radius: 6.0 }
            } else {
                iced::Shadow::default()
            },
            snap: true,
        }
    }
}

/// A channel's tab: a dot in its colour (a ring while not inspected and quiet), glowing when
/// inspected.
/// A tab's dot as its button (its target), `width` wide and `height` tall (the dot at its
/// middle), its tooltip `name`.
pub(super) fn tab_button<'a>(dot: Element<'a, Message>, width: Length, height: f32, on_press: Message, name: String) -> Element<'a, Message> {
    let b = button(container(dot).center(Length::Fill)).width(width).height(height).padding(0).style(theme::icon_button(false)).on_press(on_press);
    let tip = container(text(name).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Bottom).gap(4).into()
}

/// A tab's cell, `width` wide: its `dot` (`rows.0` tall, see [`tab_button`]) over the drop's
/// room (`rows.1`). The chosen one (`on`): a line in `color` drops from under the dot's centre
/// (the dot drawn over it) to the cell's foot, where the line across ([`tab_rule`]) runs, with
/// no gap at either end. The mixer's tabs and the drum pads' share it.
pub(super) fn tab_cell<'a>(dot: Element<'a, Message>, width: Length, rows: (f32, f32), on: bool, color: Color) -> Element<'a, Message> {
    let (row_h, foot) = rows;
    let cell = column![dot, space().height(foot)].width(width);
    if !on {
        return cell.into();
    }
    let drop = container(space()).width(1).height(row_h / 2.0 + foot).style(theme::hairline(theme::fade(color, TAB_LINE)));
    let under = column![space().height(row_h / 2.0), container(drop).width(Length::Fill).center_x(Length::Fill)];
    stack![under, cell].width(width).into()
}

/// The chosen tab's line across, under the tabs' cells (see [`tab_cell`]).
pub(super) fn tab_rule<'a>(color: Color) -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::fade(color, TAB_LINE))).into()
}

pub(super) fn tab_dot<'a>(color: Color, on: bool, quiet: bool) -> Element<'a, Message> {
    let c = if quiet && !on { theme::fade(color, 0.45) } else { color };
    container(space())
        .width(TAB_DOT)
        .height(TAB_DOT)
        .style(move |_| iced::widget::container::Style {
            background: Some(iced::Background::Color(if on { c } else { theme::fade(c, 0.8) })),
            border: iced::Border { color: Color::TRANSPARENT, width: 0.0, radius: 999.0.into() },
            shadow: if on {
                iced::Shadow { color: theme::fade(c, 0.7), offset: iced::Vector::ZERO, blur_radius: 7.0 }
            } else {
                iced::Shadow::default()
            },
            ..Default::default()
        })
        .into()
}

pub(in crate::app) mod contraption;
pub(in crate::app) mod mid;
pub(in crate::app) mod noise;
pub(in crate::app) mod piano;
pub(in crate::app) mod pop;
mod rows;
mod summary;

/// The inspector's row width less its content's: the panel's margins, the scroll room.
const INSPECTOR_CHROME: f32 = 40.0;
/// The chosen drum pad's panel's own margins, inside those (see `rows::drum_pad_well`).
const PAD_WELL_CHROME: f32 = 2.0 * theme::WELL_PAD;
/// A one-row list's chevron (see `variation_switch_of`).
pub(super) const LIST_CHEVRON_W: f32 = 20.0;
/// A [`controls::group`]'s height, about: one capsule row.
const LIST_ROW_H: f32 = 20.0;
/// The padding of a [`controls::group`]'s option (its words' inset).
const GROUP_PAD_X: f32 = 9.0;

/// The chevron at the end of one-row list `key`.
pub(super) fn list_chevron<'a>(key: String, open: bool) -> Element<'a, Message> {
    let chevron = chevron::fold(&key, open, 11.0, theme::text_dim());
    let b = button(container(chevron).center(Length::Fill))
        .width(LIST_CHEVRON_W)
        .height(LIST_ROW_H)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press(mix(MixMsg::ToggleList(key)));
    crate::ui::audio_header::tip(b.into(), if open { "fewer" } else { "all of them" })
}

/// How a one-row list shows: all of it fits one row (no chevron); folded, the options shown
/// (the chosen one always among them); unfolded, its rows (options per capsule).
#[derive(Debug, PartialEq)]
pub(super) enum Fold {
    All(Vec<usize>),
    Shut(Vec<usize>),
    Open(Vec<usize>),
}

/// `labels` in `room` points, option `active` chosen, unfolded or not (`open`). Folded: the
/// first ones that fit; when the chosen one is past them, it takes the last place (so it is
/// always shown, in its own order after the others).
pub(super) fn variation_fold(labels: &[&str], active: usize, room: f32, open: bool) -> Fold {
    one_row_fold(labels, GROUP_PAD_X, active, room, open)
}

/// [`variation_fold`] of options padded by `pad_x`.
pub(super) fn one_row_fold(labels: &[&str], pad_x: f32, active: usize, room: f32, open: bool) -> Fold {
    let n = labels.len();
    if controls::group_width(labels, pad_x) <= room {
        return Fold::All(vec![n]);
    }
    if open {
        return Fold::Open(controls::group_rows(labels, pad_x, room));
    }
    let fits = |shown: &[usize]| controls::group_width(&shown.iter().map(|&v| labels[v]).collect::<Vec<_>>(), pad_x) <= room;
    let mut k = (1..=n).take_while(|&k| fits(&(0..k).collect::<Vec<_>>())).last().unwrap_or(1);
    loop {
        let shown: Vec<usize> = if active < k { (0..k).collect() } else { (0..k - 1).chain([active]).collect() };
        if k == 1 || fits(&shown) {
            return Fold::Shut(shown);
        }
        k -= 1;
    }
}

/// Option `k` of a bound choice's [`controls::Mark`]: lit as it sounds while driven, its own
/// setting `own` marked quietly under that.
pub(super) fn seg_mark(driven: Option<usize>, own: usize, k: usize) -> controls::Mark {
    match driven {
        Some(d) if d == k => controls::Mark::Driven,
        Some(_) if k == own => controls::Mark::Own,
        _ => controls::Mark::None,
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_CENTRAL_W, PANE_CHROME, SEPARATOR_W, STRIP_MIN_W, STRIP_W, main_width, pane_width, strip_height, strip_width};
    use crate::ui::theme;

    /// Every strip side by side: the tracks', the separator, the main output's.
    fn row_width(strips: usize, w: f32) -> f32 {
        (strips - 1) as f32 * w + SEPARATOR_W + main_width(w)
    }

    #[test]
    fn the_strips_fit_the_panel_at_one_eight_and_sixteen_tracks_wide_or_narrow() {
        for tracks in [1usize, 8, 16] {
            let strips = tracks + 1;
            // A wide window: full-width strips, the panel as wide as they need (never under its own).
            let pane = pane_width(strips, 3000.0);
            let w = strip_width(strips, pane);
            assert_eq!(w, STRIP_W, "{tracks} tracks");
            assert!(row_width(strips, w) <= pane - PANE_CHROME + 0.5, "{tracks}: {} in {pane}", row_width(strips, w));
            // The narrowest window: the panel at its least, the strips narrow, nothing overflows.
            for room in [theme::PANE_W + MIN_CENTRAL_W, 700.0] {
                let pane = pane_width(strips, room);
                let w = strip_width(strips, pane);
                assert!(w >= STRIP_MIN_W);
                assert!(row_width(strips, w) <= pane - PANE_CHROME + 0.5, "{tracks} tracks in {room}: {} in {pane}", row_width(strips, w));
            }
        }
        assert_eq!((main_width(STRIP_W), main_width(STRIP_MIN_W)), (44.0, 26.0));
    }

    #[test]
    fn the_mixer_is_no_taller_than_before_the_play_stop_row() {
        // Mute and solo (2 × 13), the pan under its gap (11 + 12), the fader (120), 4, the
        // play/stop glyph (22): 195, about as before. The tab's dot is under the strips now.
        assert!(strip_height() <= 200.0, "{}", strip_height());
    }
}

