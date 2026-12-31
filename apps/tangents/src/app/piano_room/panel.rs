//! The room's control panel: a card that shows what plays and how, and is its controls; opened,
//! the sound and the look & feel under it (see `place` for where it stands and how big it is).
//!
//! - **The card** (the condensed form, and the header when expanded): the instrument's name
//!   (a click opens the panel on sound; the chevron expands or condenses it) with its voices
//!   sounding; the level (the room's channel's fader); the key drawn as an octave (scale notes
//!   lit, the root ringed; a click on a key makes it the root) with the root and scale choosers
//!   and the magnet (snap played notes); the tempo, the signature, the bar's beats (the sounding
//!   one lit) and the pendulum (the metronome); the four sources, midi in · file · code ·
//!   captures, each a cell saying what it does now, a click opening its drawer under the card
//!   (one at a time): the device chooser; the file's choosing, transport, speed, tempo, scrub
//!   velocity and snap; the code's editor; the captures.
//! - **The section switch** (expanded): the inspector's tabs (`ui::section_tabs`), `sound` and
//!   `look & feel`; a click between them: both side by side, where two columns fit.
//! - **sound**: the instrument switch (tg-piano · tg-synth · tg-mid · tg-noise · plug-in), the
//!   instrument's rows, `fx`, `time` (the click's level, the bars found).
//! - **look & feel**: `floor & light` (two pads), `background` (three painted tiles, its
//!   colours), `piano`, `roll` (three drawn tiles; the pane's and the notes' rows only while
//!   they do something: the pane while it is the roll mod, the notes' colours while the pane or
//!   the bottom roll shows them).
//!
//! Short groups, always open, no sentences: the words are in the tips. It stands on its own
//! opaque ground (the theme's panel over the theme's background), so it reads whatever the
//! room's colours are.
//!
//! The sound's controls are the inspector's own, not copies: the instrument switch
//! (`inst_switch`), the instrument's rows and the effects' (`panel::rows`, `panel::effects`), the
//! channel's fader as a bound control; built with the room's document in place of the project's
//! and their messages handled so (see `doc`), wrapped as [`RoomMsg::Inner`]. Laid out for an
//! inspector as wide as a column (see `doc::PANE_W`).

use super::card::{self, Beats, GripKind, Octave, Pendulum, Tile};
use super::place::{self, Edge, PanelMsg, Source, Win};
use super::{RoomColour, RoomMsg, Tangents};
use crate::app::Message;
use crate::app::inst_switch::Pos;
use crate::app::look_feel::swatch_row;
use crate::ui::color_picker;
use crate::app::panel::hang;
use crate::ui::section_tabs::{self, Rest, Tabs};
use crate::ui::range::{Range, RangeInput};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Ruled as _, Typeset as _};
use crate::ui::xy;
use crate::ui::{icons::Icon, menu, switch};
use iced::widget::{Column, Row, button, column, container, row, scrollable, space, text, tooltip};
use iced::{Alignment, Element, Length};

/// The instrument's name.
const TITLE: f32 = 15.0;
/// The instrument switch's positions in the room (no "off": the room is to be heard).
const POSITIONS: [Pos; 5] = [Pos::Piano, Pos::Synth, Pos::Mid, Pos::Noise, Pos::Plugin];
const LABEL_W: f32 = 74.0;
const VALUE_W: f32 = 46.0;
/// The grips' strips: the top bar, the left edge, the bottom edge.
const BAR_H: f32 = 12.0;
const LEFT_W: f32 = 8.0;
/// The corner's grip, as wide as the left strip is with it.
const CORNER_W: f32 = LEFT_W + 6.0;
/// The content's sides beside the left strip and the panel's right edge.
const PAD_LEFT: f32 = 6.0;
const PAD_RIGHT: f32 = 14.0;
const FOOT_H: f32 = 8.0;
/// Between a section's groups.
const GROUPS: f32 = 14.0;

impl Tangents {
    /// The window as the panel sees it.
    pub(super) fn room_win(&self) -> Win {
        Win { w: self.view.window_w.max(1.0), h: self.view.window_h.max(1.0) }
    }

    /// Where the panel stands now.
    pub(super) fn room_panel_rect(&self) -> iced::Rectangle {
        self.room.panel.rect(self.room_win(), self.room.find.panel_h)
    }

    /// A column's width now.
    pub(super) fn room_col(&self) -> f32 {
        self.room.panel.col(self.room_win())
    }

    /// The panel: its top bar, the card, the drawer open, the switch and the sections (expanded),
    /// its left and bottom edges (resizing it while expanded). Its tree keeps its shape in every
    /// form (a grip held is not lost when the panel changes under it).
    pub(super) fn room_panel(&self) -> Element<'_, Message> {
        let p = &self.room.panel;
        let win = self.room_win();
        let open = p.expanded;
        let col = self.room_col();
        let rect = self.room_panel_rect();
        let msg = |m: PanelMsg| Message::Room(RoomMsg::Card(m));
        let bar = card::grip(GripKind::Bar, true, Length::Fill, Length::Fixed(BAR_H)).map(move |i| msg(PanelMsg::Move(i)));
        let bar = tip(bar, "drag to move the panel (double-click: back to its place and size)");
        let drawer: Element<'_, Message> = match p.drawer {
            Some(s) => container(container(self.room_drawer(s)).padding([8, 10]).width(Length::Fill).style(well)).padding(iced::Padding { top: 10.0, ..iced::Padding::ZERO }).into(),
            None => space().into(),
        };
        let switch: Element<'_, Message> = if open { container(self.room_tabs()).padding(iced::Padding { top: section_tabs::ABOVE, bottom: 4.0, ..iced::Padding::ZERO }).into() } else { space().into() };
        let content: Element<'_, Message> = if !open {
            space().into()
        } else {
            match p.rest_shown(win) {
                Rest::Left => self.room_sound(),
                Rest::Right => self.room_look(),
                Rest::Middle => row![container(self.room_sound()).width(col), container(self.room_look()).width(col)].spacing(place::GAP).into(),
            }
        };
        // Taller than the room leaves it: the sections scroll under the card and the switch.
        let bar_style = scrollable::Scrollbar::new().width(3).scroller_width(3).spacing(4);
        let body = scrollable(container(content).padding(if open { iced::Padding { right: 4.0, bottom: 6.0, ..iced::Padding::ZERO } } else { iced::Padding::ZERO }))
            .direction(scrollable::Direction::Vertical(bar_style))
            .height(if open { Length::Fill } else { Length::Shrink });
        let inner = column![self.room_card(), drawer, switch, body].width(Length::Fill).height(if open { Length::Fill } else { Length::Shrink });
        let inner = container(inner).padding(iced::Padding { left: PAD_LEFT, right: PAD_RIGHT, top: 0.0, bottom: 0.0 }).width(Length::Fill).height(if open {
            Length::Fill
        } else {
            Length::Shrink
        });
        let resize = |e: Edge| move |i| msg(PanelMsg::Resize(e, i));
        let left = column![
            card::grip(GripKind::Left, open, Length::Fixed(LEFT_W), Length::Fill).map(resize(Edge::Left)),
            card::grip(GripKind::Corner, open, Length::Fixed(CORNER_W), Length::Fixed(FOOT_H + 6.0)).map(resize(Edge::Corner)),
        ]
        .height(Length::Fill);
        let foot = card::grip(GripKind::Bottom, open, Length::Fill, Length::Fixed(FOOT_H)).map(resize(Edge::Bottom));
        let main = column![bar, inner, foot].width(Length::Fill).height(if open { Length::Fill } else { Length::Shrink });
        let ground = theme::over(theme::panel_fill(), theme::background());
        let height = if open { Length::Fixed(rect.height) } else { Length::Shrink };
        container(row![left, main].height(height))
            .width(Length::Fixed(rect.width))
            .height(height)
            .style(move |t: &iced::Theme| container::Style { background: Some(iced::Background::Color(ground)), ..theme::panel(t) })
            .into()
    }

    /// The card: name, level, key, time, sources (over two columns: the level and the key
    /// left, the time and the sources right), the presets' choosers at its foot (see
    /// `presets_view`).
    fn room_card(&self) -> Element<'_, Message> {
        let gap = theme::ITEM_GAP;
        if self.room.panel.two(self.room_win()) {
            let col = self.room_col();
            let left = column![self.room_level(), self.room_key_row()].spacing(gap).width(col);
            let right = column![self.room_time_row(), self.room_sources()].spacing(gap).width(col);
            return column![self.room_name_row(), row![left, right].spacing(place::GAP), self.room_presets_row()].spacing(gap).into();
        }
        column![self.room_name_row(), self.room_level(), self.room_key_row(), self.room_time_row(), self.room_sources(), self.room_presets_row()].spacing(gap).into()
    }

    /// The instrument's name (a click: the panel open on sound), its voices, the chevron.
    fn room_name_row(&self) -> Element<'_, Message> {
        let msg = |m: PanelMsg| Message::Room(RoomMsg::Card(m));
        let name = self.room_track().map_or("tg-piano", |t| {
            let _scope = self.room_scope();
            let pos = self.inst_pos(t);
            crate::app::inst_switch::POSITIONS.iter().find(|p| p.0 == pos).map_or("tg-piano", |p| p.1)
        });
        let name = button(text(name).type_size(TITLE).font(theme::heading()).color(theme::text()).wrapping(text::Wrapping::None))
            .padding(0)
            .style(theme::icon_button(false))
            .on_press(msg(PanelMsg::Name));
        let name = tip(name, "the room's instrument: click for its sound");
        let n = self.room.sounding.len();
        let voices = if n == 0 {
            String::new()
        } else if n == 1 {
            "1 voice".to_string()
        } else {
            format!("{n} voices")
        };
        let voices = text(voices).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let open = self.room.panel.expanded;
        let chevron = menu::round_button(crate::ui::chevron::fold("room.panel", open, 16.0, theme::text_dim()), 16.0, Some(msg(PanelMsg::Expand)), false);
        let chevron = tip(chevron, if open { "condense to the card" } else { "expand: sound, look & feel" });
        row![name, voices, space().width(Length::Fill), chevron].spacing(10).align_y(Alignment::Center).into()
    }

    /// The key: the octave drawn, the root and scale choosers, the magnet (snap played notes).
    fn room_key_row(&self) -> Element<'_, Message> {
        use crate::model::scales::{NOTE_NAMES, mode_names, pitch_classes};
        use crate::state::Popup;
        let r = &self.room;
        let (at, scale) = r.key_now();
        let lit = pitch_classes(at, &scale);
        let octave: Element<'_, u8> = iced::widget::canvas(Octave { root: at, lit }).width(card::OCTAVE_W).height(card::OCTAVE_H).into();
        let octave = tip(octave.map(|pc| Message::Room(RoomMsg::Root(pc))), "the room's key: its scale's notes lit, its root ringed (click a key: the root)");
        let root = NOTE_NAMES[usize::from(at % 12)].to_lowercase();
        let roots = (0..12u8).map(|i| (NOTE_NAMES[usize::from(i)].to_lowercase(), RoomMsg::Root(i), i == at)).collect();
        let scales = mode_names().into_iter().map(|m| (m.to_string(), RoomMsg::Scale(m.to_string()), m == scale)).collect();
        let root = tip(self.room_chooser_bare(root, Popup::RoomRoot, roots, 90.0), "the key's root");
        let scale = tip(self.room_chooser_bare(scale, Popup::RoomScale, scales, 200.0), "the key's scale");
        let magnet = icon_toggle(Icon::Magnet, r.snap_live, Message::Room(RoomMsg::SnapLive(true)));
        let magnet = tip(magnet, "snap played notes: clicked, typed and midi notes go to the nearest note of the key");
        let follow = switch_row("follow chord sheet", r.moves.follow, RoomMsg::FollowSheet, "the key is the one the chord sheet has sounding, and the snap with it (a change made there switches this on, a key chosen here off)");
        let key = row![octave, root, scale, space().width(Length::Fill), crate::ui::toolbar::sheet_button(self.super_window().is_some(), crate::ui::toolbar::CENTRE_COMPACT.round), magnet].spacing(8).align_y(Alignment::Center);
        column![key, follow].spacing(6).into()
    }

    /// The time: the tempo, the signature, the bar's beats, the pendulum (the metronome).
    fn room_time_row(&self) -> Element<'_, Message> {
        use crate::state::Popup;
        let r = &self.room;
        let field = iced::widget::text_input("120", &r.code.bpm_text).on_input(|t| Message::Room(RoomMsg::Bpm(t))).ruled(TEXT_SM, [2.0, 6.0]).width(52.0);
        let tempo = tip(
            row![field, text("bpm").type_size(CAPTION).color(theme::text_faint())].spacing(4).align_y(Alignment::Center),
            "the room's tempo: the metronome's, the code's (a cycle is a 4/4 bar) and a midi file's when its tempo is fixed (20 … 300 bpm)",
        );
        let nums = (1..=12u8).map(|n| (n.to_string(), RoomMsg::Meter(Some(n), None), n == r.meter.0)).collect();
        let dens = super::metronome::DENOMINATORS.iter().map(|&d| (d.to_string(), RoomMsg::Meter(None, Some(d)), d == r.meter.1)).collect();
        let num = self.room_chooser_bare(r.meter.0.to_string(), Popup::RoomMeterNum, nums, 60.0);
        let den = self.room_chooser_bare(r.meter.1.to_string(), Popup::RoomMeterDen, dens, 60.0);
        let meter = tip(
            row![num, text("/").type_size(TEXT_SM).color(theme::text_faint()), den].spacing(4).align_y(Alignment::Center),
            "the time signature: beats to a bar, and the note each beat is",
        );
        let now = if r.metronome { r.click_clock().unwrap_or_else(|| r.music()).position(r.beat_head()).1 } else { 0 };
        let beats: Element<'_, ()> = iced::widget::canvas(Beats { num: r.meter.0, now }).width(Beats::width(r.meter.0)).height(14.0).into();
        let beats = tip(beats.map(|()| Message::Room(RoomMsg::Metronome(false))), "the bar's beats, the one sounding lit");
        let pendulum: Element<'_, ()> = iced::widget::canvas(Pendulum { on: r.metronome, swing: self.room_swing() }).width(card::PENDULUM_W).height(card::PENDULUM_H).into();
        let pendulum = button(pendulum.map(|()| Message::Room(RoomMsg::Metronome(false))))
            .padding(2)
            .style(theme::icon_button(false))
            .on_press(Message::Room(RoomMsg::Metronome(true)));
        let pendulum = tip(
            pendulum,
            "the metronome: a click on every beat, the bar's first accented. what you play while it is on is on its grid; what you played with it off stays free and never clicks (or click the metronome on the floor)",
        );
        row![tempo, meter, space().width(Length::Fill), beats, pendulum].spacing(8).align_y(Alignment::Center).into()
    }

    /// The four sources' cells: what each does now; a click opens its drawer.
    fn room_sources(&self) -> Element<'_, Message> {
        let r = &self.room;
        let mut cells = Row::new().spacing(0).width(Length::Fill);
        for (k, s) in Source::ALL.into_iter().enumerate() {
            let (value, share, dot, words): (String, Option<f32>, Option<iced::Color>, &'static str) = match s {
                Source::MidiIn => (
                    match r.input.as_deref() {
                        None => "all inputs".to_string(),
                        Some("") => "none".to_string(),
                        Some(p) => p.to_lowercase(),
                    },
                    None,
                    None,
                    "the midi devices that play the piano",
                ),
                Source::File => {
                    let at = r.file.as_ref().map_or(0.0, |f| f.position());
                    let len = r.timed.as_ref().map_or(0.0, |s| s.length());
                    let share = (r.file.is_some() && len > 0.0).then(|| (at / len).clamp(0.0, 1.0) as f32);
                    (r.file_name.clone().unwrap_or_else(|| "no file".into()), share, None, "a midi file played on the piano (or drop one on the room)")
                }
                Source::Code => {
                    let words = if r.code.play.is_some() {
                        "playing"
                    } else if r.code.text.trim().is_empty() {
                        "empty"
                    } else {
                        "paused"
                    };
                    (words.to_string(), None, None, "a pattern playing the piano, cycle by cycle")
                }
                Source::Captures => {
                    let on = !r.capture.off && self.room_captures_dir().is_some();
                    let words = if !on {
                        "off".to_string()
                    } else if r.capture.notes == 1 {
                        "1 note".to_string()
                    } else {
                        format!("{} notes", r.capture.notes)
                    };
                    (words, None, Some(if on { theme::rec() } else { theme::text_faint() }), "everything played here, kept (this visit's notes so far)")
                }
            };
            let open = r.panel.drawer == Some(s);
            let mut head = Row::new().spacing(4).align_y(Alignment::Center).push(text(s.label()).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None));
            if let Some(c) = dot {
                head = head.push(container(space()).width(5.0).height(5.0).style(move |_: &iced::Theme| container::Style {
                    background: Some(iced::Background::Color(c)),
                    border: iced::Border { radius: 2.5.into(), ..Default::default() },
                    ..Default::default()
                }));
            }
            let value = container(text(value).type_size(TEXT_SM).color(if open { theme::text() } else { theme::text_dim() }).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill);
            let line = progress(share);
            let cell = button(column![head, value, line].spacing(3).width(Length::Fill))
                .padding([5, 7])
                .width(Length::FillPortion(1))
                .style(theme::menu_item(open))
                .on_press(Message::Room(RoomMsg::Card(PanelMsg::Drawer(s))));
            if k > 0 {
                cells = cells.push(container(space()).width(1.0).height(30.0).style(theme::hairline(theme::line())));
            }
            cells = cells.push(tip(cell, words));
        }
        container(cells.align_y(Alignment::Center)).padding(2).width(Length::Fill).style(well).into()
    }

    /// A source's drawer.
    fn room_drawer(&self, s: Source) -> Element<'_, Message> {
        match s {
            Source::MidiIn => self.room_input_row(),
            Source::File => self.room_file(),
            Source::Code => self.room_code(),
            Source::Captures => self.room_captures(),
        }
    }

    /// The section switch: sound · (both) · look & feel, its lines from edge to edge of the panel.
    fn room_tabs(&self) -> Element<'_, Message> {
        let p = &self.room.panel;
        let win = self.room_win();
        let rest = p.rest_shown(win);
        let tabs = section_tabs::thirds(Tabs { left: "sound", right: "look & feel", rest, both: place::two_fit(win.w), mark: None }, (0.0, 0.0), |r| Message::Room(RoomMsg::Card(PanelMsg::Section(r))));
        // (Inside the panel's own hairline.)
        let (left, right) = (CORNER_W + PAD_LEFT - 1.0, PAD_RIGHT - 1.0);
        let row = container(tabs).padding(iced::Padding { left, right, ..iced::Padding::ZERO }).width(Length::Fill);
        hang(section_tabs::lined(row.into(), rest, (left, right)), left, right)
    }

    /// The sound: the instrument switch, its rows, the effects, the time's.
    fn room_sound(&self) -> Element<'_, Message> {
        let click = {
            let v = self.room.click_level;
            let s = crate::ui::range::view(Range { heads: vec![v], ink: theme::accent(), automated: false }, |i| Message::Room(RoomMsg::ClickLevel(i)));
            tip(labelled("click", s, format!("{:.0}%", v * 100.0)), "the metronome's level (double-click: 70 %)")
        };
        column![
            self.room_instrument(),
            self.room_tone(),
            self.room_effects(),
            column![group_head("time", "the click's level, and the bars found in free playing"), click, self.room_found_rows()].spacing(theme::ITEM_GAP),
        ]
        .spacing(GROUPS)
        .width(Length::Fill)
        .into()
    }

    /// The look & feel: floor & light, background, piano, roll.
    fn room_look(&self) -> Element<'_, Message> {
        let r = &self.room;
        let gap = theme::ITEM_GAP;
        let floor = column![
            group_head("floor & light", "how far the planks reach and how long they fade; the candles: shown or not, warm, bright"),
            row![self.room_floor_pad(), self.room_candles_pad()].spacing(12),
            switch_row("hatch floor", r.hatch_floor, RoomMsg::HatchFloor, "the piano's shadows on the floor drawn as pen hatching"),
        ]
        .spacing(gap);
        let background = column![group_head("background", "the room's colour, its gradient, the lines' colour"), self.room_gradient(), self.room_colours()].spacing(gap);
        let piano = column![
            group_head("piano", "its lines, textures, wood, gloss and hatching"),
            self.room_model(),
            switch_row("hatch piano", r.hatch_piano, RoomMsg::HatchPiano, "the piano's shading drawn as pen hatching, in the lines' colour"),
        ]
        .spacing(gap);
        let roll = column![
            group_head("roll", "what shows the notes: a paper roll or a holographic pane"),
            self.room_roll_mod(),
            switch_row(
                "note colours in roll",
                r.roll_colours,
                RoomMsg::RollColours,
                "the bottom roll's notes in the note colours (fixed, or by scale), as the holographic pane's"
            ),
            self.room_holo(),
        ]
        .spacing(gap);
        column![floor, background, piano, roll].spacing(GROUPS).width(Length::Fill).into()
    }
}

/// A group's head: its word, faint, and a hairline; its tip says what it holds.
fn group_head<'a>(words: &'static str, holds: &'static str) -> Element<'a, Message> {
    let rule = container(space()).width(Length::Fill).height(1.0).style(theme::hairline(theme::line()));
    tip(row![text(words).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None), rule].spacing(8).align_y(Alignment::Center), holds)
}

/// An icon that switches something (true: pressed), lit while on.
fn icon_toggle<'a>(which: Icon, on: bool, press: Message) -> Element<'a, Message> {
    let ink = if on { theme::accent() } else { theme::text_faint() };
    button(crate::ui::icons::icon(which, 16.0, ink)).padding(3).style(theme::icon_button(on)).on_press(press).into()
}

/// A thin line under a source's words: lit as far as it has gone (`None`: unlit).
fn progress<'a>(share: Option<f32>) -> Element<'a, Message> {
    let bar = |w: Length, c: iced::Color| container(space()).width(w).height(1.5).style(theme::hairline(c));
    match share {
        Some(s) => {
            let lit = (s * 1000.0).round().clamp(1.0, 999.0) as u16;
            row![bar(Length::FillPortion(lit), theme::accent()), bar(Length::FillPortion(1000 - lit), theme::line())].width(Length::Fill).into()
        }
        None => bar(Length::Fill, theme::line()).into(),
    }
}

/// The source cells' and the drawer's ground: a faint well.
fn well(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(iced::Background::Color(theme::fade(theme::text(), 0.025))),
        border: iced::Border { color: theme::line(), width: 1.0, radius: 6.0.into() },
        ..container::Style::default()
    }
}

impl Tangents {
    /// Input › file: choose one (or drop it), its name, play/pause and stop with where it is,
    /// its speed and tempo, the files' (and the code's) snap.
    fn room_file(&self) -> Element<'_, Message> {
        use crate::ui::controls::action_sm;
        let r = &self.room;
        let choose = tip(action_sm("choose file…", Some(Message::Room(RoomMsg::FileChoose)), CAPTION), "a midi file to play on the piano (or drop one on the room)");
        // The library's search (see `library_view`); inert without a library.
        let has = self.library().is_some();
        let library = action_sm("library", has.then_some(Message::Room(RoomMsg::Find(super::library_view::FindMsg::Open))), CAPTION);
        let library = tip(
            library,
            if has {
                "search the library of classical pieces by words or by notes played (⌘u, ctrl+u)"
            } else {
                "no library comes with this build (its folder, assets/library, is not there)"
            },
        );
        let top = row![choose, library, text("or drop one").type_size(CAPTION).color(theme::text_faint())].spacing(8).align_y(Alignment::Center);
        let name = r.file_name.clone().unwrap_or_else(|| "no file".to_string());
        let name = text(name).type_size(TEXT_SM).color(if r.file_name.is_some() { theme::text_dim() } else { theme::text_faint() }).wrapping(text::Wrapping::None);
        let playing = r.file.as_ref().is_some_and(|f| !f.paused());
        let loaded = r.schedule.is_some();
        let play = tip(
            action_sm(if playing { "pause" } else { "play" }, loaded.then_some(Message::Room(RoomMsg::FilePlay)), CAPTION),
            "play or pause the file (space); played to its end, it plays again from the start",
        );
        let stop = tip(action_sm("stop", r.file.is_some().then_some(Message::Room(RoomMsg::FileStop)), CAPTION), "stop the file, every note let go (escape)");
        let at = r.file.as_ref().map_or(0.0, |f| f.position());
        let len = r.timed.as_ref().map_or(0.0, |s| s.length());
        let readout = text(format!("{} / {}", clock(at.min(len)), clock(len))).type_size(CAPTION).color(theme::text_faint());
        let transport = row![play, stop, space().width(Length::Fill), tip(readout, "where the file is, and how long it plays (as timed, before the speed)")]
            .spacing(6)
            .align_y(Alignment::Center);
        column![
            top,
            container(name).clip(true).width(Length::Fill),
            transport,
            self.room_midi_rows(),
            switch_row("snap files & code", r.snap_file, RoomMsg::SnapFile, "a midi file's and the code's notes go to the nearest note of the room's key"),
        ]
        .spacing(theme::ITEM_GAP)
        .into()
    }

    /// Input › code: the instrument tracks' pattern editor, play/pause and the tempo, the
    /// error (or a hint) under it.
    pub(super) fn room_code(&self) -> Element<'_, Message> {
        use crate::app::pattern::{code_editor, error_at, error_line};
        use crate::ui::controls::action_sm;
        let c = &self.room.code;
        let error = c.error.as_ref().map(|e| error_at(&c.text, e));
        let editor = code_editor(&c.content, error.as_ref(), "c4 e4 g4   or   n(\"0 2 <4 5>\").fast(2)", |a| Message::Room(RoomMsg::CodeEdit(a)), None);
        let playing = c.play.is_some();
        let play = tip(
            action_sm(if playing { "pause" } else { "play" }, Some(Message::Room(RoomMsg::CodePlay)), CAPTION),
            "play or pause the pattern (beside the devices, the keys and a file); edits are heard from the next cycle; paused, its notes let go",
        );
        let field = iced::widget::text_input("120", &c.bpm_text)
            .on_input(|t| Message::Room(RoomMsg::CodeBpm(t)))
            .ruled(TEXT_SM, [2.0, 6.0])
            .width(48.0);
        let bpm = tip(row![field, text("bpm").type_size(CAPTION).color(theme::text_faint())].spacing(4).align_y(Alignment::Center), "the pattern's tempo: a cycle is a 4/4 bar (20 … 400 bpm; heard from the next cycle)");
        let state = if playing { "playing" } else { "paused" };
        let foot = row![play, bpm, space().width(Length::Fill), text(state).type_size(CAPTION).color(theme::text_faint())].spacing(8).align_y(Alignment::Center);
        let note = match &c.error {
            Some(e) => error_line(&c.text, e),
            None => text("numbers: degrees of the room's key · c3: a note as written").type_size(CAPTION).color(theme::text_faint()).into(),
        };
        column![editor, note, foot].spacing(6).into()
    }

    /// The instrument: the inspector's instrument switch on the room's track (without
    /// "off"), the plug-in's line under it.
    fn room_instrument(&self) -> Element<'_, Message> {
        let Some(t) = self.room_track() else { return space().into() };
        let _scope = self.room_scope();
        inner(self.inst_switch_of(t, &POSITIONS, None, self.room_col()))
    }

    /// Sound › tone: the chosen instrument's rows, as its track's inspector has them.
    fn room_tone(&self) -> Element<'_, Message> {
        if self.room_track().is_none() {
            return space().into();
        }
        let ch = self.room_channel();
        let _scope = self.room_scope();
        let s = self.scope(ch, false);
        inner(self.inspector_rows(&s, &self.sound_rows(ch)))
    }

    /// Sound › effects: the channel's effects, as its track's inspector has them (its chooser,
    /// each effect's row, plug-in inserts with their window).
    fn room_effects(&self) -> Element<'_, Message> {
        if self.room_track().is_none() {
            return space().into();
        }
        let _scope = self.room_scope();
        inner(self.effects())
    }

    /// The sound's level: the room's channel's fader (a bound control: its double-click resets,
    /// the wheel steps; its readout in db).
    fn room_level(&self) -> Element<'_, Message> {
        use crate::model::mix::{db_text, db_to_pos};
        let ch = self.room_channel();
        let _scope = self.room_scope();
        let db = if self.room_track().is_some() { self.studio.volume(ch) } else { 0.0 };
        let r = Range { heads: vec![db_to_pos(db)], ink: theme::accent(), automated: false };
        let s = self.bound_range(vec![self.volume_axes(ch)], None, r, move |_, i| Message::Mix(crate::app::mixer::MixMsg::Volume(ch, i)));
        tip(labelled("level", inner(s), db_text(db)), "the room's level: its channel's fader (double-click: 0 db)")
    }

    /// The MIDI input: every device, one, or none (as a piano roll instrument's chooser).
    fn room_input_row(&self) -> Element<'_, Message> {
        let popup = crate::state::Popup::RoomInput;
        let chosen = self.room.input.clone();
        let words = match chosen.as_deref() {
            None => "all inputs".to_string(),
            Some("") => "no input".to_string(),
            Some(p) => p.to_lowercase(),
        };
        let open = self.view.popup == Some(popup);
        let trigger = button(crate::ui::controls::with_caret(text(words).type_size(CAPTION).wrapping(text::Wrapping::None), open))
            .padding([2, 8])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(popup));
        let list = open.then(|| {
            let mut col = Column::new().spacing(1).width(Length::Fixed(220.0));
            let devices = self.audition.devices();
            let mut entries: Vec<(String, Option<String>)> = vec![("all inputs".into(), None)];
            for p in &devices {
                entries.push((self.rig.rig.label(p), Some(p.clone())));
            }
            if let Some(c) = chosen.as_ref().filter(|c| !c.is_empty() && !devices.contains(c)) {
                entries.push((format!("{} · not connected", c.to_lowercase()), Some(c.clone())));
            }
            entries.push(("none".into(), Some(String::new())));
            for (label, v) in entries {
                let on = v == chosen;
                col = col.push(
                    button(text(label).type_size(TEXT_SM))
                        .padding([5, 10])
                        .width(Length::Fill)
                        .style(theme::menu_item(on))
                        .on_press(Message::Room(RoomMsg::Input(v))),
                );
            }
            menu::panel(container(col))
        });
        let chooser = crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss);
        let label = container(text("midi in").type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
        row![label, space().width(Length::Fill), chooser].align_y(Alignment::Center).into()
    }

    /// The candles: their switch, their pad (across: how warm and still, up: how bright; the
    /// low corner dim).
    fn room_candles_pad(&self) -> Element<'_, Message> {
        let (x, y) = self.room.candles;
        let pad = xy::Xy {
            x,
            y,
            color: theme::accent(),
            readout: (format!("{:.0}%", x * 100.0), format!("{:.0}%", y * 100.0)),
            dim: false,
            lift: false,
            route: Default::default(),
            watermark: None,
        };
        let pad = tip(xy::view(pad, |i| Message::Room(RoomMsg::Candles(i))), "the candles' light: across warmer and stiller, up brighter");
        let on = self.room.candles_shown;
        let sw: Element<'_, switch::SwitchInput> =
            iced::widget::canvas(switch::Switch { on, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
        let sw = tip(sw.map(|i| Message::Room(RoomMsg::CandlesShown(i == switch::SwitchInput::Press))), "show the candles; hidden, their light stays on the keys");
        let head = row![text("candles").type_size(TEXT_SM).color(theme::text_dim()), sw].spacing(8).align_y(Alignment::Center);
        column![head, row![pad, axes("brighter", "warmer, stiller")].spacing(8).align_y(Alignment::Center)].spacing(4).width(Length::Fill).into()
    }

    /// A label and a plain chooser (as the MIDI input's): `entries` are (words, message, chosen).
    fn room_chooser(&self, label: &'static str, words: String, popup: crate::state::Popup, entries: Vec<(String, RoomMsg, bool)>, w: f32) -> Element<'_, Message> {
        let chooser = self.room_chooser_bare(words, popup, entries, w);
        let label = container(text(label).type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
        row![label, space().width(Length::Fill), chooser].align_y(Alignment::Center).into()
    }

    /// A plain chooser alone: its trigger, its list under it while open.
    pub(super) fn room_chooser_bare(&self, words: String, popup: crate::state::Popup, entries: Vec<(String, RoomMsg, bool)>, w: f32) -> Element<'_, Message> {
        let open = self.view.popup == Some(popup);
        let trigger = button(crate::ui::controls::with_caret(text(words).type_size(CAPTION).wrapping(text::Wrapping::None), open))
            .padding([2, 8])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(popup));
        let list = open.then(|| {
            let mut col = Column::new().spacing(1).width(Length::Fixed(w));
            for (words, msg, on) in entries {
                col = col.push(button(text(words).type_size(TEXT_SM)).padding([5, 10]).width(Length::Fill).style(theme::menu_item(on)).on_press(Message::Room(msg)));
            }
            menu::panel(container(scrollable(col)).max_height(260.0))
        });
        crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss).into()
    }

    /// Time & key › found bars: the switch and what was found ("≈ 92 bpm · 4/4"), then the
    /// corrections (÷2, ×2, shift, 3 ↔ 4), there while bars are found.
    fn room_found_rows(&self) -> Element<'_, Message> {
        use super::found::FoundMsg;
        let r = &self.room;
        let sw: Element<'_, switch::SwitchInput> = iced::widget::canvas(switch::Switch { on: !r.found.off, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
        let sw = sw.map(|i| Message::Room(RoomMsg::Found(FoundMsg::Switch(i == switch::SwitchInput::Press))));
        let l = container(text("found bars").type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(LABEL_W);
        let words = text(self.room_found_words()).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let head = tip(
            row![l, sw, space().width(Length::Fill), words].spacing(6).align_y(Alignment::Center),
            "bars and beats found in what you played with the metronome off: drawn in the roll where you put them (drag a bar line in the strip to where it belongs)",
        );
        let can = r.found_map().is_some();
        let fix = |label: &'static str, m: FoundMsg, words: &'static str| {
            tip(button(text(label).type_size(CAPTION)).padding([2, 8]).style(theme::pill).on_press_maybe(can.then_some(Message::Room(RoomMsg::Found(m)))), words)
        };
        let fixes = row![
            space().width(LABEL_W),
            fix("÷2", FoundMsg::Half, "half as many beats: the beat twice as long"),
            fix("×2", FoundMsg::Double, "twice as many beats: the beat half as long"),
            fix("shift", FoundMsg::Shift, "the bar begins one beat later (lets dragged lines go)"),
            fix("3 ↔ 4", FoundMsg::Metre, "three beats to a bar or four"),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        column![head, fixes].spacing(theme::ITEM_GAP).into()
    }

    /// Input › captures: the switch, those kept (a click loads one), the folder.
    pub(super) fn room_captures(&self) -> iced::Element<'_, Message> {
        let c = &self.room.capture;
        let switch = switch_row("capture", !c.off, RoomMsg::Capture, "keep everything played here (by hand, devices, the pedal, the code; files as what was played of them)");
        let mut col = Column::new().spacing(1);
        if self.room_captures_dir().is_none() {
            col = col.push(text("no data folder: nothing is kept").type_size(CAPTION).color(theme::text_faint()));
        } else if c.list.is_empty() {
            col = col.push(text("none yet").type_size(CAPTION).color(theme::text_faint()));
        }
        for e in &c.list {
            let on = self.room.loaded.as_deref() == Some(&*e.path.to_string_lossy());
            col = col.push(
                button(text(e.name.clone()).type_size(TEXT_SM).wrapping(text::Wrapping::None))
                    .padding([3, 8])
                    .width(iced::Length::Fill)
                    .style(theme::menu_item(on))
                    .on_press(Message::Room(RoomMsg::CaptureLoad(e.path.clone()))),
            );
        }
        let list = tip(col, "a capture: date and time, how long, how many notes; click to show it in the roll (again: back to now)");
        let reveal = tip(
            crate::ui::controls::action_sm("reveal in finder", self.room_captures_dir().map(|_| Message::Room(RoomMsg::CaptureReveal)), CAPTION),
            "the captures' folder (they are never deleted)",
        );
        column![switch, list, row![reveal, space().width(iced::Length::Fill)]].spacing(theme::ITEM_GAP).into()
    }

    /// The floor: its pad (across: how far the planks reach before they fade, up: how long the
    /// fade is).
    fn room_floor_pad(&self) -> Element<'_, Message> {
        let (x, y) = self.room.floor;
        let f = self.room.floor_shape();
        let pad = xy::Xy {
            x,
            y,
            color: theme::accent(),
            readout: (format!("{:.0}%", f.extent * 100.0), format!("{:.0}%", f.fade * 100.0)),
            dim: false,
            lift: false,
            route: Default::default(),
            watermark: None,
        };
        let pad = tip(xy::view(pad, |i| Message::Room(RoomMsg::Floor(i))), "the floor: across the planks reach farther, up they fade out longer");
        let head = container(text("floor").type_size(TEXT_SM).color(theme::text_dim())).height(switch::HEIGHT).align_y(Alignment::Center);
        column![head, row![pad, axes("fades longer", "farther")].spacing(8).align_y(Alignment::Center)].spacing(4).width(Length::Fill).into()
    }

    /// The piano's lines and textures sliders, then its wood and gloss (dimmed, inert, while
    /// no texture shows).
    fn room_model(&self) -> Element<'_, Message> {
        use super::Slider;
        let r = &self.room;
        let room_range = |which: Slider, v: f32, msg: fn(RangeInput) -> RoomMsg, label: &str, words: &'static str| {
            let ink = if which.enabled(r) { theme::accent() } else { theme::fade(theme::accent(), crate::ui::controls::DISABLED) };
            let s = crate::ui::range::view(Range { heads: vec![v], ink, automated: false }, move |i| Message::Room(msg(i)));
            tip(labelled(label, s, format!("{:.0}%", v * 100.0)), words)
        };
        let mut col = Column::new()
            .spacing(theme::ITEM_GAP)
            .push(room_range(Slider::Lines, r.lines, RoomMsg::Lines, "lines", "the piano's glowing outlines: 0 none … 100 full"))
            .push(room_range(Slider::Textures, r.textures, RoomMsg::Textures, "textures", "the piano's lit wood and brass: 0 the room's colour … 100 full"));
        let real = r.textures > 0.0;
        let mode = self.look.prefs.mode;
        let (c, own) = r.colour(RoomColour::Wood, mode);
        let open = real && r.colour_open == Some(RoomColour::Wood);
        let shown = if real { c } else { theme::fade(c, crate::ui::controls::DISABLED) };
        let msgs = (Message::Room(RoomMsg::ColourOpen(RoomColour::Wood)), Message::Room(RoomMsg::ColourReset(RoomColour::Wood)));
        col = col.push(tip(swatch_row(shown, RoomColour::Wood.label(), own, open, msgs, Some(TEXT_SM)), "the piano's wood, where its textures show (reset: the mahogany)"));
        if open {
            let picker = color_picker::view_free(self.palette, c, r.hue, |i| Message::Room(RoomMsg::ColourPick(RoomColour::Wood, i)));
            col = col.push(container(picker).padding([6, 0]));
        }
        col.push(room_range(Slider::Gloss, r.gloss, RoomMsg::Gloss, "gloss", "the piano's polish: 0 satin, open pored … 100 a mirror")).into()
    }

    /// A midi file's playback: its speed (10 … 800 %, logarithmic, as written in the middle)
    /// and its tempo (as written, or one fixed tempo).
    fn room_midi_rows(&self) -> Element<'_, Message> {
        let r = &self.room;
        let v = r.midi_speed;
        let s = crate::ui::range::view(Range { heads: vec![v], ink: theme::accent(), automated: false }, |i| Message::Room(RoomMsg::MidiSpeed(i)));
        let speed = tip(
            labelled("midi speed", s, format!("{:.0}%", r.speed() * 100.0)),
            "how fast a dropped midi file plays: 10 % … 800 %, 100 % in the middle (double-click: back to 100 %)",
        );
        let options = [("as written", false), ("fixed", true)]
            .into_iter()
            .map(|(l, f)| (l.to_string(), r.midi_fixed == f, Some(Message::Room(RoomMsg::MidiFixed(f)))))
            .collect();
        let label = container(text("tempo").type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
        let tempo = row![
            label,
            space().width(Length::Fill),
            tip(crate::ui::controls::group(options), "as written: the file's tempo changes kept, all scaled by the speed; fixed: the whole file at its first tempo (120 bpm without one), scaled by the speed")
        ]
        .align_y(Alignment::Center);
        let d = crate::ui::range::view(Range { heads: vec![r.scrub_vel], ink: theme::accent(), automated: false }, |i| Message::Room(RoomMsg::ScrubVel(i)));
        let damper = tip(
            labelled("scrub velocity", d, format!("{:.0}%", r.scrub_vel * 100.0)),
            "how hard the notes sound that the roll's playhead crosses while it is dragged or glides: a share of each note's velocity (double-click: 50 %)",
        );
        Column::new().spacing(theme::ITEM_GAP).push(speed).push(tempo).push(damper).into()
    }

    /// The roll mod as three drawn tiles: off, the mechanism in the upper panel, the
    /// holographic pane.
    fn room_roll_mod(&self) -> Element<'_, Message> {
        use crate::ui::room3d::RollMod;
        let r = &self.room;
        let tiles = RollMod::ALL.into_iter().map(|m| tile_button(Tile::Roll(m), m.label(), m == r.roll_mod, Message::Room(RoomMsg::RollMod(m)))).collect::<Vec<_>>();
        tip(Row::from_vec(tiles).spacing(6).width(Length::Fill), "what shows the notes on the piano: a player piano's paper roll in its upper panel, or a glowing pane over the keys")
    }

    /// The holographic pane's rows (`pane`), there while it is the roll mod; the notes' rows
    /// (`notes`), their colouring there while the pane or the bottom roll shows it, the rest
    /// while the pane shows.
    fn room_holo(&self) -> Element<'_, Message> {
        use super::{HOLO, Slider};
        use crate::model::note_colour::System;
        let r = &self.room;
        let on = r.roll_mod == crate::ui::room3d::RollMod::Holographic;
        let slide = |i: usize| {
            let (label, _, words) = HOLO[i];
            let v = r.holo[i];
            let s = crate::ui::range::view(Range { heads: vec![v], ink: theme::accent(), automated: false }, move |m| Message::Room(RoomMsg::Holo(Slider::Holo(i), m)));
            tip(labelled(label, s, format!("{:.0}%", v * 100.0)), words)
        };
        let mode = self.look.prefs.mode;
        let colour = |w: RoomColour, words: &'static str| {
            let live = r.colour_enabled(w, mode);
            let (c, own) = r.colour(w, mode);
            let open = live && r.colour_open == Some(w);
            let shown = if live { c } else { theme::fade(c, crate::ui::controls::DISABLED) };
            let msgs = (Message::Room(RoomMsg::ColourOpen(w)), Message::Room(RoomMsg::ColourReset(w)));
            let mut col = Column::new().push(tip(swatch_row(shown, w.label(), own, open, msgs, Some(TEXT_SM)), words));
            if open {
                let picker = color_picker::view_free(self.palette, c, r.hue, move |i| Message::Room(RoomMsg::ColourPick(w, i)));
                col = col.push(container(picker).padding([6, 0]));
            }
            col
        };
        let mut col = Column::new().spacing(theme::ITEM_GAP);
        if on {
            col = col.push(group_head("pane", "the holographic pane: its lines, glow, alpha, how the piano hides it, its colour"));
            for i in [0, 1, 2, 6] {
                col = col.push(slide(i));
            }
            col = col.push(colour(RoomColour::Pane, "the pane's colour (reset: the room's lines' colour)"));
        }
        // The notes' colours serve the bottom roll too (its switch above).
        if on || r.roll_colours {
            let scale = r.note_scale;
            col = col.push(group_head("notes", "the notes' colours (the pane's and the bottom roll's); on the pane, their glow, depth, gloss, tail and travel"));
            let options = vec![
                ("fixed".to_string(), scale.is_none(), Some(Message::Room(RoomMsg::NoteScale(None)))),
                ("scale".to_string(), scale.is_some(), Some(Message::Room(RoomMsg::NoteScale(Some(scale.unwrap_or_default()))))),
            ];
            let label = container(text("notes").type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
            let switch = tip(crate::ui::controls::group(options), "the notes in one colour, or each in its pitch's colour (the room's root as the tonic)");
            col = col.push(row![label, space().width(Length::Fill), switch].align_y(Alignment::Center));
            col = col.push(colour(RoomColour::Note, "the notes' colour, when fixed (reset: the accent)"));
            let systems = System::ALL.into_iter().map(|s| (s.label().to_string(), RoomMsg::NoteScale(Some(s)), Some(s) == scale)).collect();
            let words = scale.unwrap_or_default().label().to_string();
            col = col.push(tip(
                self.room_chooser("colours", words, crate::state::Popup::RoomNoteColours, systems, 120.0),
                "the colour system for the notes' pitches, when coloured by scale",
            ));
        }
        if on {
            for i in [3, 4, 5, 7] {
                col = col.push(slide(i));
            }
            let switch = |name: &'static str, labels: [&'static str; 2], value: bool, msg: fn(bool) -> RoomMsg, words: &'static str| {
                let options = labels.iter().enumerate().map(|(k, l)| (l.to_string(), value == (k == 1), Some(Message::Room(msg(k == 1))))).collect();
                let label = container(text(name).type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
                row![label, space().width(Length::Fill), tip(crate::ui::controls::group(options), words)].align_y(Alignment::Center)
            };
            col = col.push(switch(
                "notes move",
                ["away", "toward"],
                r.holo_toward,
                RoomMsg::HoloToward,
                "away: notes are born at the red felt behind the keys and run back through the piano; toward: born at the keys' front edge, they run out to you",
            ));
            col = col.push(switch(
                "extension",
                ["off", "on"],
                r.holo_extension,
                RoomMsg::HoloExtension,
                "the pane's other half too (toward you, or back through the piano): while a midi file plays, its notes come along it and reach the keys as they sound",
            ));
        }
        col.into()
    }

    /// The room's colours: the background, the gradient's second colour (dimmed and inert
    /// while plain), the lines; each a colour row (as the settings' theme colours), the open
    /// one's picker under it.
    fn room_colours(&self) -> Element<'_, Message> {
        let mode = self.look.prefs.mode;
        let r = &self.room;
        let mut col = Column::new().spacing(2);
        for w in [RoomColour::Background, RoomColour::Background2, RoomColour::Lines] {
            let live = r.colour_enabled(w, mode);
            let (c, own) = r.colour(w, mode);
            let open = live && r.colour_open == Some(w);
            let shown = if live { c } else { theme::fade(c, crate::ui::controls::DISABLED) };
            let msgs = (Message::Room(RoomMsg::ColourOpen(w)), Message::Room(RoomMsg::ColourReset(w)));
            let words = match w {
                RoomColour::Background => "the room's background: any colour (reset: the theme's)",
                RoomColour::Background2 => "the gradient's second colour (reset: a shade of the background)",
                RoomColour::Lines => "the piano's and the floor's lines, and their glow (reset: the theme's ink)",
                RoomColour::Wood | RoomColour::Pane | RoomColour::Note => "",
            };
            col = col.push(tip(swatch_row(shown, w.label(), own, open, msgs, Some(TEXT_SM)), words));
            if open {
                let picker = color_picker::view_free(self.palette, c, r.hue, move |i| Message::Room(RoomMsg::ColourPick(w, i)));
                col = col.push(container(picker).padding([6, 0]));
            }
        }
        col.into()
    }

    /// The background's gradient as three tiles painted with the room's colours: plain, top to
    /// bottom, round from the middle.
    fn room_gradient(&self) -> Element<'_, Message> {
        use crate::ui::room3d::Gradient;
        let mode = self.look.prefs.mode;
        let r = &self.room;
        let g = r.gradient(mode);
        let (bg, bg2, lines) = (r.colour(RoomColour::Background, mode).0, r.colour(RoomColour::Background2, mode).0, r.colour(RoomColour::Lines, mode).0);
        let tiles = Gradient::ALL.into_iter().map(|x| tile_button(Tile::Ground { g: x, bg, bg2, lines }, x.label(), x == g, Message::Room(RoomMsg::Gradient(x)))).collect::<Vec<_>>();
        tip(Row::from_vec(tiles).spacing(6).width(Length::Fill), "the background: one colour, or a gradient to background 2 (top to bottom, or from the middle out)")
    }
}

/// A tile: its picture and its word under it, lit while chosen.
fn tile_button<'a>(t: Tile, words: &'a str, on: bool, press: Message) -> Element<'a, Message> {
    let pic = card::tile(t).map(move |()| Message::Room(RoomMsg::Metronome(false)));
    let word = text(words).type_size(CAPTION).color(if on { theme::text() } else { theme::text_faint() }).wrapping(text::Wrapping::None);
    button(column![pic, word].spacing(3).align_x(Alignment::Center).width(Length::Fill))
        .padding([5, 5])
        .width(Length::FillPortion(1))
        .style(move |t: &iced::Theme, st: button::Status| {
            let base = theme::menu_item(on)(t, st);
            button::Style { border: iced::Border { color: if on { theme::text_dim() } else { theme::line() }, width: 1.0, radius: 6.0.into() }, ..base }
        })
        .on_press(press)
        .into()
}

/// A pad's axis words beside it: up, across.
fn axes<'a>(up: &'a str, across: &'a str) -> Element<'a, Message> {
    let w = |arrow: &'a str, s: &'a str| row![text(arrow).type_size(CAPTION).color(theme::text_faint()), text(s).type_size(CAPTION).color(theme::text_faint())].spacing(4);
    column![w("↑", up), w("→", across)].spacing(4).into()
}

/// Seconds as m:ss.
pub(super) fn clock(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A label and a switch (true: pressed), with a tip.
pub(super) fn switch_row<'a>(label: &'static str, on: bool, msg: fn(bool) -> RoomMsg, words: &'static str) -> Element<'a, Message> {
    let sw: Element<'_, switch::SwitchInput> = iced::widget::canvas(switch::Switch { on, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
    let sw = sw.map(move |i| Message::Room(msg(i == switch::SwitchInput::Press)));
    let l = container(text(label).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(LABEL_W + 50.0);
    tip(row![l, sw].spacing(6).align_y(Alignment::Center), words)
}

/// `e` with a small tip above it.
pub(super) fn tip<'a>(e: impl Into<Element<'a, Message>>, words: &'a str) -> Element<'a, Message> {
    tooltip(e, container(text(words).type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
}

/// The inspector's controls' messages, to be handled on the room's document (see `doc`).
fn inner<'a>(e: Element<'a, Message>) -> Element<'a, Message> {
    e.map(|m| Message::Room(RoomMsg::Inner(Box::new(m))))
}

/// A slider with its label at the left and its value at the right (as the inspector's).
pub(super) fn labelled<'a>(label: &str, slider: Element<'a, Message>, value: String) -> Element<'a, Message> {
    let words = |s: String, w: f32| container(text(s).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w);
    row![words(label.to_string(), LABEL_W), slider, container(words(value, VALUE_W)).align_right(VALUE_W)]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}
