//! The room's control panel (bottom right, folds away): "piano room controls", then three
//! sections, **input**, **sound** and **look & feel**, each folded to its heading and one line
//! saying what it holds, and inside each its subsections, folded alike (see [`Fold`]; all
//! folded at first, those open kept in the prefs). The headings are the settings' fold rows
//! (`settings_panel::disclosure_hint`); the body scrolls under the header when taller than the
//! room leaves it.
//!
//! - input › midi in (the device chooser), › file (choose or drop one, or open one from the
//!   library (see `library_view`), its name, play/pause and
//!   stop, where it is, its speed and tempo, the files' snap), › code (the instrument tracks'
//!   pattern editor, play/pause, its tempo; see `code_play`);
//! - sound: its level (the room's channel's fader), then › instrument (tg-piano · tg-synth ·
//!   tg-mid · tg-noise · plug-in), › tone (the chosen instrument's rows), › effects (the
//!   channel's effects and plug-in inserts), › scale (root, scale, snap played notes);
//! - look & feel › piano (lines, textures, wood, gloss, hatching), › roll (the roll mod and the
//!   holographic pane's settings, dimmed and inert unless it shows), › floor (its pad, hatching),
//!   › light (the candles), › background (plain or a gradient, its colours, the lines' colour).
//!
//! It stands on its own opaque ground (the theme's panel over the theme's background), so it
//! reads whatever the room's colours are.
//!
//! The sound's controls are the inspector's own, not copies: the instrument switch
//! (`inst_switch`), the instrument's rows and the effects' (`panel::rows`, `panel::effects`), the
//! channel's fader as a bound control; built with the room's document in place of the project's
//! and their messages handled so (see `doc`), wrapped as [`RoomMsg::Inner`]. Laid out for a
//! `doc::PANE_W` inspector: the panel's content is as wide as that one's.

use super::{Fold, RoomColour, RoomMsg, Tangents};
use crate::app::settings_panel::disclosure_hint;
use crate::app::look_feel::swatch_row;
use crate::ui::color_picker;
use crate::app::Message;
use crate::app::inst_switch::Pos;
use crate::ui::range::{Range, RangeInput};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _};
use crate::ui::xy;
use crate::ui::{icons::Icon, menu, switch};
use iced::widget::{Column, button, column, container, row, scrollable, space, text, tooltip};
use iced::{Alignment, Element, Length};

/// The panel's width.
const WIDTH: f32 = 300.0;
/// A subsection's controls' inset (the section's and its own): the inspector's controls are laid
/// out for the width left (see `doc::PANE_W`).
const SECTION_IN: f32 = 8.0;
const SUB_IN: f32 = 12.0;
/// The header's words and a section's heading.
const TITLE: f32 = 15.0;
const SECTION: f32 = theme::TEXT_MD;
/// The instrument switch's positions in the room (no "off": the room is to be heard).
const POSITIONS: [Pos; 5] = [Pos::Piano, Pos::Synth, Pos::Mid, Pos::Noise, Pos::Plugin];
const LABEL_W: f32 = 74.0;
const VALUE_W: f32 = 46.0;

impl Tangents {
    /// The panel, folded (its header only) or not.
    pub(super) fn room_panel(&self) -> Element<'_, Message> {
        let open = self.room.panel_open;
        let chevron = menu::icon_button(if open { Icon::ChevronDown } else { Icon::ChevronLeft }, 16.0, Some(Message::Room(RoomMsg::Panel)), false);
        let title = text("piano room controls").type_size(TITLE).font(theme::heading()).color(theme::text()).wrapping(text::Wrapping::None);
        let head = row![title, space().width(Length::Fill), chevron].align_y(Alignment::Center);
        let mut col = Column::new().spacing(theme::ITEM_GAP).width(WIDTH).push(head);
        if open {
            let mut body = Column::new().spacing(6).width(WIDTH);
            for s in Fold::SECTIONS {
                body = body.push(self.room_fold(s, SECTION));
                if !self.room.folded_open(s) {
                    continue;
                }
                let mut subs = Column::new().spacing(2);
                if s == Fold::Sound {
                    subs = subs.push(container(self.room_level()).padding(iced::Padding { top: 2.0, bottom: 6.0, ..iced::Padding::ZERO }));
                }
                for &f in s.subs() {
                    subs = subs.push(self.room_fold(f, theme::TEXT_SM));
                    if self.room.folded_open(f) {
                        let pad = iced::Padding { left: SUB_IN, right: 0.0, top: 4.0, bottom: 10.0 };
                        subs = subs.push(container(self.room_sub(f)).padding(pad).width(Length::Fill));
                    }
                }
                body = body.push(container(subs).padding(iced::Padding { left: SECTION_IN, bottom: 6.0, ..iced::Padding::ZERO }));
            }
            // Taller than the room leaves it: the body scrolls under the header (the chevron
            // stays in reach).
            // (The bar beside the content, not over its right edge.)
            let bar = scrollable::Scrollbar::new().width(3).scroller_width(3).spacing(4);
            let body = scrollable(body).direction(scrollable::Direction::Vertical(bar));
            col = col.push(container(body).max_height(self.room_panel_body_h()));
        }
        let width = if open { Length::Fixed(WIDTH + 28.0) } else { Length::Shrink };
        // Opaque: the room behind may be any colour.
        let ground = theme::over(theme::panel_fill(), theme::background());
        container(col)
            .padding([10, 14])
            .width(width)
            .style(move |t: &iced::Theme| container::Style { background: Some(iced::Background::Color(ground)), ..theme::panel(t) })
            .into()
    }

    /// A section's or a subsection's heading (the settings' fold row), with its line.
    fn room_fold(&self, f: Fold, size: f32) -> Element<'_, Message> {
        let (words, hint) = f.words();
        disclosure_hint(words, hint, size, self.room.folded_open(f), Message::Room(RoomMsg::Fold(f)))
    }

    /// An open subsection's controls.
    fn room_sub(&self, f: Fold) -> Element<'_, Message> {
        let r = &self.room;
        let gap = theme::ITEM_GAP;
        match f {
            Fold::MidiIn => self.room_input_row(),
            Fold::Captures => self.room_captures(),
            Fold::File => self.room_file(),
            Fold::Code => self.room_code(),
            Fold::Instrument => self.room_instrument(),
            Fold::Tone => self.room_tone(),
            Fold::Effects => self.room_effects(),
            Fold::Scale => {
                let mut col = Column::new().spacing(theme::ITEM_GAP).push(self.room_key_rows());
                for e in self.room_time_rows() {
                    col = col.push(e);
                }
                col.into()
            }
            Fold::Piano => column![
                self.room_model(),
                switch_row("hatch piano", r.hatch_piano, RoomMsg::HatchPiano, "the piano's shading drawn as pen hatching, in the lines' colour")
            ]
            .spacing(gap)
            .into(),
            Fold::Roll => column![
                self.room_roll_mod(),
                switch_row(
                    "note colours in roll",
                    r.roll_colours,
                    RoomMsg::RollColours,
                    "the bottom roll's notes in the note colours below (fixed, or by scale), as the holographic pane's"
                ),
                self.room_holo()
            ]
            .spacing(gap)
            .into(),
            Fold::Floor => column![
                self.room_floor_pad(),
                switch_row("hatch floor", r.hatch_floor, RoomMsg::HatchFloor, "the piano's shadows on the floor drawn as pen hatching")
            ]
            .spacing(gap)
            .into(),
            Fold::Light => self.room_candles_pad(),
            Fold::Background => self.room_colours(),
            Fold::Input | Fold::Sound | Fold::Look => space().into(),
        }
    }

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
            switch_row("snap files & code", r.snap_file, RoomMsg::SnapFile, "a midi file's and the code's notes go to the nearest note of the room's scale (sound › scale)"),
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
            .type_size(TEXT_SM)
            .padding([2, 6])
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

    /// Sound › instrument: the inspector's instrument switch on the room's track (without
    /// "off"), the plug-in's line under it.
    fn room_instrument(&self) -> Element<'_, Message> {
        let Some(t) = self.room_track() else { return space().into() };
        let _scope = self.room_scope();
        let room = WIDTH - SECTION_IN - SUB_IN;
        inner(self.inst_switch_of(t, &POSITIONS, None, room))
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

    /// The candles: across how warm and still, up how bright (the low corner: dim).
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
        let pad = xy::view(pad, |i| Message::Room(RoomMsg::Candles(i)));
        let on = self.room.candles_shown;
        let sw: Element<'_, switch::SwitchInput> =
            iced::widget::canvas(switch::Switch { on, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
        let sw = tip(sw.map(|i| Message::Room(RoomMsg::CandlesShown(i == switch::SwitchInput::Press))), "show the candles; hidden, their light stays on the keys");
        let words = column![
            row![text("candles").type_size(TEXT_SM).color(theme::text_dim()), sw].spacing(8).align_y(Alignment::Center),
            text("across: warmer, stiller").type_size(CAPTION).color(theme::text_faint()),
            text("up: brighter").type_size(CAPTION).color(theme::text_faint()),
        ]
        .spacing(2);
        row![words, space().width(Length::Fill), pad].align_y(Alignment::Center).into()
    }
}

impl Tangents {
    /// The panel's whole width (folded or not, its column keeps its width).
    pub(super) fn room_panel_outer_w(&self) -> f32 {
        WIDTH + 28.0
    }

    /// The most the panel's body may take: the window less the toolbar's room, the roll under
    /// the panel, the header and the panel's padding.
    pub(super) fn room_panel_body_h(&self) -> f32 {
        (self.view.window_h - self.room.roll_h - 12.0 - theme::TOOLBAR_TOP - 56.0 - 20.0 - 24.0 - theme::ITEM_GAP).max(120.0)
    }

    /// The room's key (root and scale choosers) and the snap switches.
    fn room_key_rows(&self) -> Element<'_, Message> {
        use crate::model::scales::{NOTE_NAMES, mode_names};
        use crate::state::Popup;
        let r = &self.room;
        let root = NOTE_NAMES[usize::from(r.root % 12)].to_lowercase();
        let roots = (0..12u8).map(|i| (NOTE_NAMES[usize::from(i)].to_lowercase(), RoomMsg::Root(i), i == r.root)).collect();
        let scales = mode_names().into_iter().map(|m| (m.to_string(), RoomMsg::Scale(m.to_string()), m == r.scale)).collect();
        let root_row = tip(self.room_chooser("root", root, Popup::RoomRoot, roots, 90.0), "the room's key: its root (for snap to scale)");
        let scale_row = tip(self.room_chooser("scale", r.scale.clone(), Popup::RoomScale, scales, 200.0), "the room's key: its scale (for snap to scale)");
        column![
            root_row,
            scale_row,
            switch_row("snap played notes", r.snap_live, RoomMsg::SnapLive, "clicked, typed and midi notes go to the nearest note of the scale"),
        ]
        .spacing(theme::ITEM_GAP)
        .into()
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

    /// The panel's time & key after the key's rows: the tempo, the signature, the metronome and
    /// its level.
    pub(super) fn room_time_rows(&self) -> Vec<iced::Element<'_, Message>> {
        use crate::state::Popup;
        use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _};
        use iced::widget::{row, text};
        let r = &self.room;
        let field = iced::widget::text_input("120", &r.code.bpm_text).on_input(|t| Message::Room(RoomMsg::Bpm(t))).type_size(TEXT_SM).padding([2, 6]).width(56.0);
        let tempo = label_row(
            "tempo",
            row![field, text("bpm").type_size(CAPTION).color(theme::text_faint())].spacing(4).align_y(iced::Alignment::Center).into(),
            "the room's tempo: the metronome's, the code's (a cycle is a 4/4 bar) and a midi file's when its tempo is fixed (20 … 300 bpm)",
        );
        let nums = (1..=12u8).map(|n| (n.to_string(), RoomMsg::Meter(Some(n), None), n == r.meter.0)).collect();
        let dens = super::metronome::DENOMINATORS.iter().map(|&d| (d.to_string(), RoomMsg::Meter(None, Some(d)), d == r.meter.1)).collect();
        let num = self.room_chooser_bare(r.meter.0.to_string(), Popup::RoomMeterNum, nums, 60.0);
        let den = self.room_chooser_bare(r.meter.1.to_string(), Popup::RoomMeterDen, dens, 60.0);
        let meter = label_row(
            "time",
            row![num, text("/").type_size(TEXT_SM).color(theme::text_faint()), den].spacing(4).align_y(iced::Alignment::Center).into(),
            "the time signature: beats to a bar, and the note each beat is",
        );
        let metronome = switch_row(
            "metronome",
            r.metronome,
            RoomMsg::Metronome,
            "a click on every beat, the bar's first accented. what you play while it is on is on its grid: bar and beat lines in the roll from then on, where bars can be chosen to loop; what you played with it off stays free and never clicks (or click the metronome on the floor)",
        );
        let v = r.click_level;
        let s = crate::ui::range::view(crate::ui::range::Range { heads: vec![v], ink: theme::accent(), automated: false }, |i| Message::Room(RoomMsg::ClickLevel(i)));
        let level = tip(labelled("click", s, format!("{:.0}%", v * 100.0)), "the metronome's level (double-click: 70 %)");
        vec![tempo, meter, metronome, level, self.room_found_rows()]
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

    /// The floor: across how far the planks reach before they fade, up how long the fade is.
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
        let pad = xy::view(pad, |i| Message::Room(RoomMsg::Floor(i)));
        let words = column![
            text("floor").type_size(TEXT_SM).color(theme::text_dim()),
            text("across: reaches farther").type_size(CAPTION).color(theme::text_faint()),
            text("up: fades out longer").type_size(CAPTION).color(theme::text_faint()),
        ]
        .spacing(2);
        row![words, space().width(Length::Fill), pad].align_y(Alignment::Center).into()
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

    /// The roll mod: off, the mechanism in the upper panel, the holographic pane.
    fn room_roll_mod(&self) -> Element<'_, Message> {
        use crate::ui::room3d::RollMod;
        let r = &self.room;
        let options = RollMod::ALL.into_iter().map(|m| (m.label().to_string(), m == r.roll_mod, Some(Message::Room(RoomMsg::RollMod(m))))).collect();
        let switch = tip(
            crate::ui::controls::group(options),
            "what shows the notes on the piano: a player piano's paper roll in its upper panel, or a glowing pane over the keys",
        );
        let label = container(text("roll").type_size(TEXT_SM).color(theme::text_dim())).width(40.0);
        row![label, space().width(Length::Fill), switch].align_y(Alignment::Center).into()
    }

    /// The holographic pane's settings: always there, dimmed and inert unless it is the roll mod.
    fn room_holo(&self) -> Element<'_, Message> {
        use super::{HOLO, Slider};
        use crate::model::note_colour::System;
        let r = &self.room;
        let on = r.roll_mod == crate::ui::room3d::RollMod::Holographic;
        let dim = |c: iced::Color, live: bool| if live { c } else { theme::fade(c, crate::ui::controls::DISABLED) };
        let slide = |i: usize| {
            let (label, _, words) = HOLO[i];
            let v = r.holo[i];
            let s = crate::ui::range::view(Range { heads: vec![v], ink: dim(theme::accent(), on), automated: false }, move |m| Message::Room(RoomMsg::Holo(Slider::Holo(i), m)));
            tip(labelled(label, s, format!("{:.0}%", v * 100.0)), words)
        };
        let mode = self.look.prefs.mode;
        let colour = |w: RoomColour, words: &'static str| {
            let live = r.colour_enabled(w, mode);
            let (c, own) = r.colour(w, mode);
            let open = live && r.colour_open == Some(w);
            let msgs = (Message::Room(RoomMsg::ColourOpen(w)), Message::Room(RoomMsg::ColourReset(w)));
            let mut col = Column::new().push(tip(swatch_row(dim(c, live), w.label(), own, open, msgs, Some(TEXT_SM)), words));
            if open {
                let picker = color_picker::view_free(self.palette, c, r.hue, move |i| Message::Room(RoomMsg::ColourPick(w, i)));
                col = col.push(container(picker).padding([6, 0]));
            }
            col
        };
        let mut col = Column::new().spacing(theme::ITEM_GAP);
        for i in 0..3 {
            col = col.push(slide(i));
        }
        col = col.push(colour(RoomColour::Pane, "the pane's colour (reset: the room's lines' colour)"));
        let scale = r.note_scale;
        // The notes' colours serve the bottom roll too (its switch above).
        let notes_on = on || r.roll_colours;
        let options = vec![
            ("fixed".to_string(), scale.is_none(), notes_on.then_some(Message::Room(RoomMsg::NoteScale(None)))),
            ("scale".to_string(), scale.is_some(), notes_on.then_some(Message::Room(RoomMsg::NoteScale(Some(scale.unwrap_or_default()))))),
        ];
        let label = container(text("notes").type_size(TEXT_SM).color(dim(theme::text_dim(), notes_on))).width(LABEL_W);
        let switch = tip(crate::ui::controls::group(options), "the notes in one colour, or each in its pitch's colour (the room's root as the tonic)");
        col = col.push(row![label, space().width(Length::Fill), switch].align_y(Alignment::Center));
        col = col.push(colour(RoomColour::Note, "the notes' colour, when fixed (reset: the accent)"));
        let systems = System::ALL.into_iter().map(|s| (s.label().to_string(), RoomMsg::NoteScale(Some(s)), Some(s) == scale)).collect();
        let words = scale.unwrap_or_default().label().to_string();
        col = col.push(tip(
            self.room_chooser("colours", words, crate::state::Popup::RoomNoteColours, systems, 120.0),
            "the colour system for the notes' pitches, when coloured by scale",
        ));
        for i in 3..8 {
            col = col.push(slide(i));
        }
        let switch = |name: &'static str, labels: [&'static str; 2], value: bool, msg: fn(bool) -> RoomMsg, words: &'static str| {
            let options = labels.iter().enumerate().map(|(k, l)| (l.to_string(), value == (k == 1), on.then_some(Message::Room(msg(k == 1))))).collect();
            let label = container(text(name).type_size(TEXT_SM).color(dim(theme::text_dim(), on))).width(LABEL_W);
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
        col.into()
    }

    /// The room's background and lines: a colour row each (as the settings' theme colours), the
    /// open one's picker under it.
    fn room_colours(&self) -> Element<'_, Message> {
        let mode = self.look.prefs.mode;
        let mut col = Column::new().spacing(2);
        for w in RoomColour::ALL {
            let (c, own) = self.room.colour(w, mode);
            let open = self.room.colour_open == Some(w);
            let msgs = (Message::Room(RoomMsg::ColourOpen(w)), Message::Room(RoomMsg::ColourReset(w)));
            let row = swatch_row(c, w.label(), own, open, msgs, Some(TEXT_SM));
            let words = match w {
                RoomColour::Background => "the room's background: any colour (reset: the theme's)",
                RoomColour::Lines => "the piano's and the floor's lines, and their glow (reset: the theme's ink)",
                RoomColour::Wood | RoomColour::Pane | RoomColour::Note | RoomColour::Background2 => "",
            };
            col = col.push(tip(row, words));
            if open {
                let picker = color_picker::view_free(self.palette, c, self.room.hue, move |i| Message::Room(RoomMsg::ColourPick(w, i)));
                col = col.push(container(picker).padding([6, 0]));
            }
            if w == RoomColour::Background {
                col = col.push(self.room_gradient());
            }
        }
        col.into()
    }

    /// The background's gradient: plain, top to bottom, or round from the middle; its second
    /// colour (dimmed and inert while plain).
    fn room_gradient(&self) -> Element<'_, Message> {
        use crate::ui::room3d::Gradient;
        let mode = self.look.prefs.mode;
        let r = &self.room;
        let g = r.gradient(mode);
        let options = Gradient::ALL.into_iter().map(|x| (x.label().to_string(), x == g, Some(Message::Room(RoomMsg::Gradient(x))))).collect();
        let switch = tip(crate::ui::controls::group(options), "the background: one colour, or a gradient to background 2 (top to bottom, or from the middle out)");
        let label = container(text("background").type_size(TEXT_SM).color(theme::text_dim())).width(70.0);
        let mut col = Column::new().spacing(2).push(row![label, space().width(Length::Fill), switch].align_y(Alignment::Center));
        let w = RoomColour::Background2;
        let live = r.colour_enabled(w, mode);
        let (c, own) = r.colour(w, mode);
        let open = live && r.colour_open == Some(w);
        let shown = if live { c } else { theme::fade(c, crate::ui::controls::DISABLED) };
        let msgs = (Message::Room(RoomMsg::ColourOpen(w)), Message::Room(RoomMsg::ColourReset(w)));
        col = col.push(tip(swatch_row(shown, w.label(), own, open, msgs, Some(TEXT_SM)), "the gradient's second colour (reset: a shade of the background)"));
        if open {
            let picker = color_picker::view_free(self.palette, c, r.hue, move |i| Message::Room(RoomMsg::ColourPick(w, i)));
            col = col.push(container(picker).padding([6, 0]));
        }
        col.into()
    }
}

/// Seconds as m:ss.
pub(super) fn clock(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A label and a control at the right, with a tip.
pub(super) fn label_row<'a>(label: &'static str, control: Element<'a, Message>, words: &'static str) -> Element<'a, Message> {
    let l = container(text(label).type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
    tip(row![l, space().width(Length::Fill), control].align_y(Alignment::Center), words)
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
