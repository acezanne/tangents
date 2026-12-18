//! The room's control panel (bottom right, folds away): the room's key and its snap to scale
//! switches at the top (plain choosers, as the MIDI input's), then tg-piano's own controls
//! drawn with the inspector's widgets (its two pads, the dynamic range and autotouch, see `panel::piano`), its
//! hd switch, the MIDI input chooser, the candles' pad and switch, the floor's pad, the piano's
//! lines and textures sliders with its wood colour and gloss (always there, dimmed and inert
//! while no texture shows, so the panel keeps its shape), and the room's two colours
//! (the settings' colour rows and picker, free here). It stands on its own opaque ground (the
//! theme's panel over the theme's background), so it reads whatever the room's colours are.
//!
//! A thin adapter, not a second panel: the widgets and the values' wording are the inspector's
//! (`synth_pads`, `pads::cell`/`pair`, `range`, `switch`, `xy`, `panel::piano::pad_values`), but
//! they set the room's own piano, which is no project's track: so they are not bound controls
//! (no lanes, no matrix, no undo in a project), and are listed in the census as such.

use super::{RoomColour, RoomMsg, Tangents};
use crate::app::look_feel::swatch_row;
use crate::ui::color_picker;
use crate::app::Message;
use crate::app::panel::piano::{AUTOTOUCH, RANGE, autotouch_text, pad_values};
use crate::ui::range::{Range, RangeInput};
use crate::ui::synth_pads::{self, Which};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _};
use crate::ui::xy::{self, XyInput};
use crate::ui::{icons::Icon, menu, pads, switch};
use iced::widget::{Column, button, column, container, row, scrollable, space, text, tooltip};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::piano::{HD_PARAM, PIANO_INFO};

/// The panel's width, and its pads' side.
const WIDTH: f32 = 300.0;
const SIDE: f32 = 128.0;
const LABEL_W: f32 = 74.0;
const VALUE_W: f32 = 46.0;

impl Tangents {
    fn room_value(&self, id: &str) -> f32 {
        let d = PIANO_INFO.param(id).map_or(0.0, |p| p.default);
        self.room.sound.as_ref().and_then(|s| s.param(id)).unwrap_or(d)
    }

    fn room_travel(&self, id: &str) -> f32 {
        PIANO_INFO.param(id).map_or(0.0, |p| p.to_normalized(self.room_value(id)))
    }

    fn room_set_travel(&mut self, id: &str, t: f32) {
        let Some(p) = PIANO_INFO.param(id) else { return };
        let v = p.from_normalized(t.clamp(0.0, 1.0));
        if let Some(s) = &mut self.room.sound {
            s.set_param(id, v);
        }
    }

    pub(super) fn room_pad(&mut self, which: Which, i: XyInput) {
        let [a, b] = which.ids();
        let now = (self.room_travel(a), self.room_travel(b));
        let to = match i {
            XyInput::Begin(Some(at)) => at,
            XyInput::Drag { dx, dy, fine } => xy::dragged(now, dx, dy, fine),
            XyInput::Reset => {
                let d = |id: &str| PIANO_INFO.param(id).map_or(0.0, |p| p.to_normalized(p.default));
                (d(a), d(b))
            }
            XyInput::Begin(None) | XyInput::End | XyInput::Context(_) => return,
        };
        self.room_set_travel(a, to.0);
        self.room_set_travel(b, to.1);
    }

    pub(super) fn room_range(&mut self, head: usize, i: RangeInput) {
        let id = match head {
            0 | 1 => RANGE[head],
            _ => AUTOTOUCH,
        };
        match i {
            RangeInput::Drag(_, dn) => {
                let t = self.room_travel(id) + dn;
                self.room_set_travel(id, t);
            }
            RangeInput::Reset(_) => {
                let d = PIANO_INFO.param(id).map_or(0.0, |p| p.to_normalized(p.default));
                self.room_set_travel(id, d);
            }
            RangeInput::Begin(_) | RangeInput::End(_) | RangeInput::Context(..) => {}
        }
    }

    /// The panel, folded (its header only) or not.
    pub(super) fn room_panel(&self) -> Element<'_, Message> {
        let open = self.room.panel_open;
        let chevron = menu::icon_button(if open { Icon::ChevronDown } else { Icon::ChevronLeft }, 16.0, Some(Message::Room(RoomMsg::Panel)), false);
        let head = row![text("piano").type_size(CAPTION).color(theme::text_faint()), space().width(Length::Fill), chevron].align_y(Alignment::Center);
        let mut col = Column::new().spacing(theme::ITEM_GAP).width(WIDTH).push(head);
        if open {
            let r = &self.room;
            // In sections, each under a small heading: the sound, the piano, the room.
            let body = Column::new()
                .spacing(theme::ITEM_GAP)
                .width(WIDTH)
                .push(heading("sound"))
                .push(self.room_key_rows())
                .push(self.room_pads())
                .push(self.room_sliders())
                .push(self.room_hd_row())
                .push(self.room_input_row())
                .push(self.room_midi_rows())
                .push(heading("piano"))
                .push(self.room_model())
                .push(switch_row("hatch piano", r.hatch_piano, RoomMsg::HatchPiano, "the piano's shading drawn as pen hatching, in the lines' colour"))
                .push(heading("roll mod"))
                .push(self.room_roll_mod())
                .push(self.room_holo())
                .push(heading("room"))
                .push(self.room_candles_pad())
                .push(self.room_floor_pad())
                .push(switch_row("hatch floor", r.hatch_floor, RoomMsg::HatchFloor, "the piano's shadows on the floor drawn as pen hatching"))
                .push(self.room_colours());
            // Taller than the room leaves it: the body scrolls under the header (the chevron
            // stays in reach).
            let body = scrollable(body).direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(3).scroller_width(3)));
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

    fn room_pads(&self) -> Element<'_, Message> {
        let ink = theme::accent();
        let pad = |which: Which| {
            let [a, b] = which.ids();
            let (x, y) = (self.room_travel(a), self.room_travel(b));
            let p = synth_pads::Pad { which, x, y, decay: 0.0, sustain: 0.0, ink, automated: false, route: Default::default() };
            let values = pad_values(&PIANO_INFO, which, x, y);
            let e = synth_pads::view(p, move |i| Message::Room(RoomMsg::Pad(which, i)));
            pads::cell(Some(which.name()), e, values, SIDE)
        };
        pads::pair(pad(Which::PianoFilter), pad(Which::PianoDynamics))
    }

    fn room_sliders(&self) -> Element<'_, Message> {
        let ink = theme::accent();
        let (lo, hi, touch) = (self.room_value(RANGE[0]), self.room_value(RANGE[1]), self.room_value(AUTOTOUCH));
        let range = Range { heads: vec![self.room_travel(RANGE[0]), self.room_travel(RANGE[1])], ink, automated: false };
        let auto = Range { heads: vec![self.room_travel(AUTOTOUCH)], ink, automated: false };
        let range = crate::ui::range::view(range, |i| Message::Room(RoomMsg::Range(head_of(&i), i)));
        let auto = crate::ui::range::view(auto, |i| Message::Room(RoomMsg::Range(2, i)));
        column![labelled("dynamic range", range, format!("{:.0}–{:.0}", lo.min(hi), lo.max(hi))), labelled("autotouch", auto, autotouch_text(touch)),]
            .spacing(theme::ITEM_GAP)
            .into()
    }

    fn room_hd_row(&self) -> Element<'_, Message> {
        let on = self.room_value(HD_PARAM) >= 0.5;
        if !crate::piano_hd::available() {
            let words = text("hd").type_size(TEXT_SM).color(theme::fade(theme::text_dim(), crate::ui::controls::DISABLED));
            let off: Element<'_, Message> = row![words].into();
            return tooltip(
                off,
                container(text(crate::piano_hd::MISSING).type_size(CAPTION)).padding([4, 8]).style(theme::popover),
                tooltip::Position::Top,
            )
            .into();
        }
        let state = match crate::piano_hd::status() {
            crate::piano_hd::Status::Loading if on => "loading",
            _ if on => "high resolution",
            _ => "standard",
        };
        let sw: Element<'_, switch::SwitchInput> =
            iced::widget::canvas(switch::Switch { on, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
        let sw = sw.map(|i| Message::Room(RoomMsg::Hd(i == switch::SwitchInput::Press)));
        let words =
            |s: &str, w: f32| container(text(s.to_string()).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w);
        row![words("hd samples", LABEL_W), sw, space().width(Length::Fill), text(state).type_size(CAPTION).color(theme::text_faint())]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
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
            switch_row("snap midi files", r.snap_file, RoomMsg::SnapFile, "a dropped midi file's notes go to the nearest note of the scale"),
        ]
        .spacing(theme::ITEM_GAP)
        .into()
    }

    /// A label and a plain chooser (as the MIDI input's): `entries` are (words, message, chosen).
    fn room_chooser(&self, label: &'static str, words: String, popup: crate::state::Popup, entries: Vec<(String, RoomMsg, bool)>, w: f32) -> Element<'_, Message> {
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
        let chooser = crate::ui::popover::anchored(trigger, list, crate::ui::popover::Align::End, Message::Dismiss);
        let label = container(text(label).type_size(TEXT_SM).color(theme::text_dim())).width(LABEL_W);
        row![label, space().width(Length::Fill), chooser].align_y(Alignment::Center).into()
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
        Column::new().spacing(theme::ITEM_GAP).push(speed).push(tempo).into()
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
        let options = vec![
            ("fixed".to_string(), scale.is_none(), on.then_some(Message::Room(RoomMsg::NoteScale(None)))),
            ("scale".to_string(), scale.is_some(), on.then_some(Message::Room(RoomMsg::NoteScale(Some(scale.unwrap_or_default()))))),
        ];
        let label = container(text("notes").type_size(TEXT_SM).color(dim(theme::text_dim(), on))).width(LABEL_W);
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

/// A section's small heading.
fn heading<'a>(words: &'a str) -> Element<'a, Message> {
    container(text(words).type_size(CAPTION).color(theme::text_faint())).padding(iced::Padding { top: 6.0, ..iced::Padding::ZERO }).into()
}

/// A label and a switch (true: pressed), with a tip.
fn switch_row<'a>(label: &'static str, on: bool, msg: fn(bool) -> RoomMsg, words: &'static str) -> Element<'a, Message> {
    let sw: Element<'_, switch::SwitchInput> = iced::widget::canvas(switch::Switch { on, driven: false }).width(switch::WIDTH).height(switch::HEIGHT).into();
    let sw = sw.map(move |i| Message::Room(msg(i == switch::SwitchInput::Press)));
    let l = container(text(label).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(LABEL_W + 50.0);
    tip(row![l, sw].spacing(6).align_y(Alignment::Center), words)
}

/// `e` with a small tip above it.
fn tip<'a>(e: impl Into<Element<'a, Message>>, words: &'a str) -> Element<'a, Message> {
    tooltip(e, container(text(words).type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
}

fn head_of(i: &RangeInput) -> usize {
    match i {
        RangeInput::Begin(h) | RangeInput::Drag(h, _) | RangeInput::End(h) | RangeInput::Reset(h) | RangeInput::Context(h, _) => *h,
    }
}

/// A slider with its label at the left and its value at the right (as the inspector's).
fn labelled<'a>(label: &str, slider: Element<'a, Message>, value: String) -> Element<'a, Message> {
    let words = |s: String, w: f32| container(text(s).type_size(TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(w);
    row![words(label.to_string(), LABEL_W), slider, container(words(value, VALUE_W)).align_right(VALUE_W)]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}
