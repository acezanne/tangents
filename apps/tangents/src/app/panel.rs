//! The panel on the right: a compact mixer on top, the inspector of one channel under it.
//!
//! The mixer: a strip per instrument (arrangement order), then the audio tracks (top to bottom as
//! in the editor), then the drums, then the main output.
//! Each strip is, top to bottom: mute and solo (tiny letters; the main output has neither), a
//! tiny pan (a click opens it full size), a thin fader whose track carries the channel's meter,
//! and the channel's colour dot. The dots are the inspector's tabs; "+" after the instruments'
//! adds one. The mixer stays put; the inspector scrolls under it.
//!
//! The inspector: an instrument's sound (its chooser, the built-in synth's parameters as faders in
//! its sections, or a hosted plugin's window), the drum pads (a level fader per pad with its mute;
//! the chosen pad's tune, decay and pan), an audio track's playback (loop or one-shot, its loop
//! length or its pitch), or the main output; and under each, its effects.

use super::Tangents;
use super::mixer::{MixMsg, Target};
use crate::app::{Message, Part};
use crate::model::drums::{DRUM_SAMPLER, ROWS};
use crate::model::mix::{Channel, db_text, db_to_pos, pan_text, send_db, send_text};
use crate::state::Popup;
use crate::studio::SYNTH;
use crate::ui::controls;
use crate::ui::fader::{self, Fader};
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::KnobEvent;
use crate::ui::menu::{self, caption, item};
use crate::ui::pan::{self, Pan};
use crate::ui::popover::{Align, anchored};
use crate::ui::synth_pane::{GROUPS, WAVES, readout};
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::xy::{self, Xy};
use iced::widget::{Column, Row, button, column, container, row, scrollable, slider, space, text};
use iced::{Alignment, Color, Element, Length, Padding};
use soundcraft_dsp::{ParamInfo, PluginInfo};

/// A mixer strip's width, and the least it narrows to when the window leaves the panel no more
/// room; its fader's height, a mute or solo button's height.
const STRIP_W: f32 = 34.0;
const STRIP_MIN_W: f32 = 16.0;
const STRIP_FADER_H: f32 = 124.0;
const TOGGLE_H: f32 = 15.0;
/// The hairline between the instruments' strips and the others, with its margins.
const SEPARATOR_W: f32 = 9.0;
/// The panel's own margins, left and right (see `panel`).
const PANE_CHROME: f32 = theme::PANEL_PAD + (theme::PANEL_PAD - 6.0);
/// The least the editors keep when the panel widens: the panel gives way below that (it never
/// gets narrower than `theme::PANE_W`, the window not narrower than its minimum).
pub const MIN_CENTRAL_W: f32 = 480.0;
/// From this panel width the inspector lays its cards out two abreast.
const WIDE_PANE_W: f32 = 600.0;

/// The panel's width for `strips` mixer strips when it and the editors share `room`: wide
/// enough for every strip at its full width, never narrower than `theme::PANE_W`, and never
/// taking the editors below [`MIN_CENTRAL_W`] (then the strips narrow instead). Nothing in it
/// scrolls sideways.
pub fn pane_width(strips: usize, room: f32) -> f32 {
    let want = (strips as f32 * STRIP_W + SEPARATOR_W + PANE_CHROME).ceil().max(theme::PANE_W);
    want.min((room - MIN_CENTRAL_W).max(theme::PANE_W))
}

/// A strip's width when `strips` share a panel `pane_w` wide.
pub fn strip_width(strips: usize, pane_w: f32) -> f32 {
    ((pane_w - PANE_CHROME - SEPARATOR_W) / strips.max(1) as f32).floor().clamp(STRIP_MIN_W, STRIP_W)
}
/// A parameter fader in the inspector.
const PARAM_W: f32 = 52.0;
const PARAM_H: f32 = 90.0;
/// Columns of the inspector's fader grid (so faders line up from card to card).
const COLUMNS: usize = 4;
/// A drum pad's level fader.
const PAD_W: f32 = 18.0;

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

/// A card: a caption and what is under it.
fn card<'a>(title: String, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(column![caption(title), body.into()].spacing(theme::ITEM_GAP)).padding(theme::CARD_PAD).width(Length::Fill).style(theme::card).into()
}

impl Tangents {
    pub(super) fn panel(&self) -> Element<'_, Message> {
        if !self.view.synth_open {
            let handle = button(container(icon(Icon::ChevronLeft, 14.0, theme::TEXT_DIM)).center(Length::Fill))
                .width(theme::PANE_HANDLE_W)
                .height(Length::Fill)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press(Message::ToggleSynthPane);
            return container(handle).width(theme::PANE_HANDLE_W).height(Length::Fill).style(theme::panel).into();
        }
        let inspector =
            column![self.inspector(), self.effects()].spacing(theme::CARD_GAP).padding(Padding { bottom: 4.0, right: 10.0, ..Padding::ZERO });
        let mut body =
            column![self.mixer(), container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::LINE)), self.inspector_head(),]
                .spacing(theme::CARD_GAP);
        if let Some(m) = self.midi_row() {
            body = body.push(container(m).padding(Padding { right: 10.0, top: -4.0, ..Padding::ZERO }));
        }
        if let Some(o) = self.overrides() {
            body = body.push(container(o).padding(Padding { right: 10.0, top: -4.0, ..Padding::ZERO }));
        }
        if let Some(p) = self.pattern_section() {
            body = body.push(container(p).padding(Padding { right: 10.0, top: -4.0, ..Padding::ZERO }));
        }
        let body = body.push(scrollable(inspector).style(theme::scroller).height(Length::Fill));
        container(body)
            .padding(Padding { right: theme::PANEL_PAD - 6.0, top: theme::PANEL_PAD - 4.0, ..Padding::new(theme::PANEL_PAD) })
            .width(self.view.pane_w)
            .height(Length::Fill)
            .style(theme::panel)
            .into()
    }

    // ---- mixer ----------------------------------------------------------------------------

    /// The mixer's strips: the instruments', the audio and drum tracks', the main output.
    pub(super) fn strip_count(&self) -> usize {
        self.studio.instruments().len() + self.studio.audio_channels().len() + self.studio.drum_channels().len() + 1
    }

    /// Widens or narrows the panel to its strips and the window (see [`pane_width`]). The room
    /// it shares with the editors is known once they were laid out.
    pub(super) fn fit_pane(&mut self) {
        if self.view.room <= 0.0 {
            return;
        }
        let w = pane_width(self.strip_count(), self.view.room);
        if (w - self.view.pane_w).abs() >= 1.0 {
            // The editors get what the panel gives up (or give what it takes) at once, so the
            // block is laid out for the room it will have.
            if self.view.synth_open {
                self.view.avail_w -= w - self.view.pane_w;
            }
            self.view.pane_w = w;
        }
    }

    fn channel_color(&self, ch: Channel) -> Color {
        match ch {
            Channel::Inst(i) => self.inst_color(i),
            Channel::Drums | Channel::DrumTrack(_) => self.studio.channel_track(ch).map_or(theme::DRUM, |t| self.drum_color(t)),
            Channel::Audio(t) => self.audio_color(soundcraft_engine::model::TrackId(t)),
            Channel::Main => self.main_color(),
            Channel::Aux(_) => theme::MAIN,
        }
    }

    fn channel_name(&self, ch: Channel) -> String {
        match ch {
            Channel::Inst(i) => self
                .studio
                .channel_track(ch)
                .and_then(|t| self.studio.engine.session().track(t))
                .map_or_else(|| format!("synth {}", i + 1), |t| t.name.clone()),
            Channel::Drums => "drums".into(),
            Channel::DrumTrack(t) => {
                self.studio.engine.session().track(soundcraft_engine::model::TrackId(t)).map_or_else(|| "drums".into(), |t| t.name.clone())
            }
            Channel::Audio(t) => {
                self.studio.engine.session().track(soundcraft_engine::model::TrackId(t)).map_or_else(|| "audio".into(), |t| t.name.to_lowercase())
            }
            Channel::Main => "main".into(),
            Channel::Aux(n) => crate::mixer::AUX.get(n).copied().unwrap_or("aux").into(),
        }
    }

    fn mixer(&self) -> Element<'_, Message> {
        let n = self.studio.instruments().len();
        let quiet = self.quiet();
        let mut drums = self.studio.audio_channels();
        drums.extend(self.studio.drum_channels());
        // The panel widens with the strips; they narrow only when the window leaves it no room.
        let w = strip_width(n + drums.len() + 1, self.view.pane_w);
        let mut strips = Row::new().spacing(0).align_y(Alignment::End);
        for i in 0..n {
            strips = strips.push(self.strip(Channel::Inst(i), quiet.get(i).copied().unwrap_or(false), w));
        }
        strips = strips.push(
            container(container(space()).width(1).height(STRIP_FADER_H - 16.0).style(theme::hairline(theme::LINE)))
                .padding([0.0, (SEPARATOR_W - 1.0) / 2.0])
                .align_bottom(STRIP_FADER_H + 24.0),
        );
        for ch in drums {
            let t = self.studio.channel_track(ch);
            let quiet = t.is_some_and(|t| self.studio.muted(t) || (self.any_solo() && !self.studio.soloed(t)));
            strips = strips.push(self.strip(ch, quiet, w));
        }
        strips = strips.push(self.strip(Channel::Main, false, w));
        container(strips).width(Length::Fill).center_x(Length::Fill).into()
    }

    fn any_solo(&self) -> bool {
        self.studio.solo_outside_instruments() || self.studio.instruments().iter().any(|i| self.studio.soloed(i.track))
    }

    /// One strip: mute and solo, pan, fader with meter, the tab's dot.
    fn strip(&self, ch: Channel, quiet: bool, w: f32) -> Element<'_, Message> {
        let color = self.channel_color(ch);
        let track = self.studio.channel_track(ch);
        let toggles: Element<'_, Message> = match (ch, track) {
            (Channel::Main, _) | (_, None) => space().height(TOGGLE_H * 2.0 + 2.0).into(),
            (_, Some(t)) => {
                // Stacked, mute over solo: toggles, an LED and the letter, each the strip's
                // width (a comfortable hit).
                let tiny = |letter: &'static str, on: bool, c: Color, m: MixMsg| {
                    let content = row![controls::led(on, c, true), text(letter).size(10).line_height(1.0)].spacing(3).align_y(Alignment::Center);
                    button(container(content).center(Length::Fill))
                        .width((w - 2.0).min(26.0))
                        .height(TOGGLE_H)
                        .padding(0)
                        .style(controls::toggle_style(on))
                        .on_press(mix(m))
                };
                column![
                    tiny("m", self.studio.muted(t), theme::MUTE, MixMsg::Mute(ch)),
                    tiny("s", self.studio.soloed(t), theme::SOLO, MixMsg::Solo(ch))
                ]
                .spacing(2)
                .align_x(Alignment::Center)
                .into()
            }
        };
        let pan: Element<'_, Message> = if ch == Channel::Main {
            space().height(pan::HEIGHT).into()
        } else {
            let v = self.studio.pan(ch);
            let small = pan::view(Pan { value: v, dim: quiet }, move |i| mix(MixMsg::Pan(ch, i)));
            let open = self.view.popup == Some(Popup::Pan(ch));
            let big = open.then(|| {
                let s = slider(-1.0..=1.0, v, move |x| mix(MixMsg::PanSet(ch, x)))
                    .step(0.01_f32)
                    .width(150)
                    .on_release(mix(MixMsg::PanRelease))
                    .style(theme::thin_slider);
                menu::panel(
                    column![row![caption(format!("{} · pan", self.channel_name(ch))), space().width(Length::Fill), caption(pan_text(v))], s]
                        .spacing(8)
                        .width(150),
                )
            });
            anchored(small, big, Align::Start, Message::Dismiss).into()
        };
        let db = self.studio.volume(ch);
        let mut f = Fader::new(db_to_pos(db), db_text(db));
        f.color = color;
        f.meter = Some(if ch == Channel::Main { self.meters.main } else { self.meters.of(track) });
        f.marks = vec![db_to_pos(0.0)];
        f.dim = quiet;
        f.top_readout = true;
        f.width = w;
        f.height = STRIP_FADER_H;
        f.sturdy = true;
        let fader = fader::view(f, move |i| mix(MixMsg::Volume(ch, i)));
        let on = self.tab() == ch;
        // The strip's tab: its dot, and under it the tabs' baseline, glowing under the current.
        let dot = button(container(theme::dot(if quiet { theme::fade(color, 0.45) } else { color }, 7.0)).center(Length::Fill))
            .width(Length::Fill)
            .height(16)
            .padding(0)
            .style(controls::tab_style(on))
            .on_press(mix(MixMsg::Tab(ch)));
        let dot = column![dot, controls::underline(on, color)].width(w);
        let tip = container(text(self.channel_name(ch)).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let dot = iced::widget::tooltip(dot, tip, iced::widget::tooltip::Position::Bottom).gap(4);
        column![toggles, pan, fader, dot].spacing(4).width(w).align_x(Alignment::Center).into()
    }

    // ---- inspector ------------------------------------------------------------------------

    /// An instrument or drum track's sound: its own instrument ("internal") and a MIDI device
    /// ("midi out": its port and channel), each on or off.
    fn midi_row(&self) -> Option<Element<'_, Message>> {
        use super::midi::MidiMsg as M;
        let ch = self.tab();
        if !matches!(ch, Channel::Inst(_) | Channel::Drums | Channel::DrumTrack(_)) {
            return None;
        }
        let t = self.studio.channel_track(ch)?;
        let id = t.0;
        let m = self.midi_of(t);
        let msg = |x: M| Message::Midi(x);
        let toggle = |label: &'static str, on: bool, x: M| controls::toggle(label, on, Some(msg(x)));
        let mut r =
            row![toggle("internal", m.internal, M::Internal(id)), toggle("midi out", m.out, M::Out(id))].spacing(2).align_y(Alignment::Center);
        if m.out {
            let (port, ok) = match &m.port {
                Some(p) if self.port_available(p) => (p.to_lowercase(), true),
                Some(p) => (format!("{} · unavailable", p.to_lowercase()), false),
                None => ("no port: enable one in settings".into(), false),
            };
            // The port steps to the next enabled one on each click (a chooser's caret all the
            // same: it picks the port).
            let port = button(controls::with_caret(
                text(port).size(theme::CAPTION).color(if ok { theme::TEXT_DIM } else { theme::TEXT_FAINT }).wrapping(text::Wrapping::None),
                false,
            ))
            .padding([3, 6])
            .style(theme::trigger(false))
            .on_press(msg(M::Port(id)));
            let channel = controls::stepper(format!("ch {}", m.channel), 34.0, Some(msg(M::Channel(id, false))), Some(msg(M::Channel(id, true))));
            r = r.push(space().width(6)).push(channel).push(port);
        }
        if !m.internal {
            r = r.push(space().width(Length::Fill)).push(text("silent in a bounce").size(theme::CAPTION).color(theme::TEXT_FAINT));
        }
        Some(r.into())
    }

    /// The inspected channel's head. A track's: its xy pad of aux sends (its colour dot is the
    /// puck), then its name over its instrument chooser. The main output's: its name. And the
    /// fold arrow.
    fn inspector_head(&self) -> Element<'_, Message> {
        let ch = self.tab();
        let color = self.channel_color(ch);
        let fold = menu::icon_button(Icon::ChevronRight, 14.0, Some(Message::ToggleSynthPane), false);
        let readouts = match ch {
            Channel::Main | Channel::Aux(_) => db_text(self.studio.volume(ch)),
            _ => format!("{}  ·  pan {}", db_text(self.studio.volume(ch)), pan_text(self.studio.pan(ch))),
        };
        let mut name = row![text(self.channel_name(ch)).size(15).font(theme::WORDMARK)].spacing(8).align_y(Alignment::Center);
        if let Some(t) = self.studio.channel_track(ch).filter(|_| !matches!(ch, Channel::Aux(_))) {
            name = name.push(self.colour_trigger(t, color));
        }
        let name = name.push(text(readouts).size(theme::CAPTION).color(theme::TEXT_FAINT));
        let (popup, part) = match ch {
            Channel::Inst(_) => (Popup::SynthInstrument, Part::Synth),
            Channel::Drums | Channel::DrumTrack(_) => (Popup::PanelDrumInstrument, Part::Drums),
            // An audio track: no instrument; what it is (loop or one-shot) under its name.
            Channel::Audio(t) => {
                let pad = self.sends_pad(ch, color);
                let words = column![
                    container(name).padding(Padding { left: 6.0, ..Padding::ZERO }),
                    container(self.audio_summary(soundcraft_engine::model::TrackId(t))).padding(Padding { left: 6.0, ..Padding::ZERO })
                ]
                .spacing(4);
                return row![pad, words, space().width(Length::Fill), fold].spacing(10).align_y(Alignment::Center).into();
            }
            Channel::Main | Channel::Aux(_) => {
                let head = row![theme::dot(color, 7.0), name, space().width(Length::Fill), fold].spacing(8).align_y(Alignment::Center);
                return head.into();
            }
        };
        let pad = self.sends_pad(ch, color);
        let id = self.studio.instrument(self.track(part));
        let open = self.view.popup == Some(popup);
        let trigger = button(controls::with_caret(
            text(self.instrument_name(id.as_deref())).size(TEXT_SM).color(theme::TEXT_DIM).wrapping(text::Wrapping::None),
            open,
        ))
        .padding([3, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(popup));
        let pick = anchored(trigger, open.then(|| self.instrument_list(part)), Align::Start, Message::Dismiss);
        let words = column![container(name).padding(Padding { left: 6.0, ..Padding::ZERO }), pick].spacing(2);
        row![pad, words, space().width(Length::Fill), fold].spacing(10).align_y(Alignment::Center).into()
    }

    /// A track's xy pad of aux sends, its colour dot the puck.
    fn sends_pad(&self, ch: Channel, color: Color) -> Element<'_, Message> {
        let (x, y) = self.sends_at(ch);
        let quiet = match ch {
            Channel::Inst(i) => self.quiet().get(i).copied().unwrap_or(false),
            Channel::Audio(t) => self.studio.muted(soundcraft_engine::model::TrackId(t)),
            _ => self.studio.muted(self.studio.drums),
        };
        let pad =
            xy::view(Xy { x, y, color, readout: (send_text(send_db(x)), send_text(send_db(y))), dim: quiet }, move |i| mix(MixMsg::Sends(ch, i)));
        iced::widget::tooltip(
            pad,
            container(text("sends: across aux 1, up aux 2").size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(4)
        .into()
    }

    fn inspector(&self) -> Element<'_, Message> {
        match self.tab() {
            Channel::Inst(_) => {
                let id = self.studio.instrument(self.studio.synth);
                match id.as_deref().filter(|id| *id == SYNTH).and_then(soundcraft_dsp::plugin_info) {
                    Some(info) => self.synth_faders(info),
                    None => self.hosted_note(Part::Synth),
                }
            }
            Channel::Drums | Channel::DrumTrack(_) => match self.studio.instrument(self.studio.drums).as_deref() {
                Some(DRUM_SAMPLER) => self.pads(),
                Some(id) => match soundcraft_dsp::plugin_info(id) {
                    Some(info) => self.generic(info, |p| self.studio.drum_param(p.id), Target::Drums),
                    None => self.hosted_note(Part::Drums),
                },
                None => space().into(),
            },
            Channel::Audio(t) => self.playback(soundcraft_engine::model::TrackId(t)),
            Channel::Main | Channel::Aux(_) => self.auxes(),
        }
    }

    /// The built-in synth: its sections, a fader per parameter, the waves as segmented choices.
    fn synth_faders(&self, info: &'static PluginInfo) -> Element<'_, Message> {
        let head = self.player.position();
        let mut cards: Vec<Element<'_, Message>> = Vec::new();
        for (title, params) in GROUPS {
            let mut body = Column::new().spacing(theme::ITEM_GAP + 2.0);
            if title == "oscillators" {
                for (id, label) in WAVES {
                    if let Some(p) = info.param(id) {
                        body = body.push(self.waves(p, label));
                    }
                }
            }
            let mut r = Row::new();
            for (id, label) in params {
                let Some(p) = info.param(id) else { continue };
                let automated = self.automated.iter().any(|a| a == id);
                // An automated fader shows what sounds at the playhead (it follows playback).
                let v = if automated { self.studio.sounding(self.studio.synth, id, head) } else { self.studio.param(id) }.unwrap_or(p.default);
                let mut f = param_fader(p, v, label);
                f.automated = automated;
                f.in_lane = self.view.lane_param == *id;
                let pid = p.id;
                r = r.push(
                    container(fader::view(f, move |input| Message::Knob(KnobEvent { id: pid, input })))
                        .width(Length::FillPortion(1))
                        .center_x(Length::FillPortion(1)),
                );
            }
            for _ in params.len()..COLUMNS {
                r = r.push(space().width(Length::FillPortion(1)));
            }
            body = body.push(r);
            cards.push(
                container(column![caption(title), body].spacing(theme::ITEM_GAP))
                    .padding(theme::CARD_PAD)
                    .width(Length::Fill)
                    .style(theme::card)
                    .into(),
            );
        }
        // A wide panel (many tracks) lays the cards out two abreast.
        let abreast = if self.view.pane_w >= WIDE_PANE_W { 2 } else { 1 };
        let mut col = Column::new().spacing(theme::CARD_GAP);
        let mut cards = cards.into_iter().peekable();
        while cards.peek().is_some() {
            let mut r = Row::new().spacing(theme::CARD_GAP);
            for _ in 0..abreast {
                r = r.push(match cards.next() {
                    Some(c) => container(c).width(Length::FillPortion(1)),
                    None => container(space()).width(Length::FillPortion(1)),
                });
            }
            col = col.push(r);
        }
        col.into()
    }

    fn waves(&self, p: &'static ParamInfo, label: &'static str) -> Element<'_, Message> {
        let current = self.studio.param(p.id).unwrap_or(p.default).round() as usize;
        let mut seg = Row::new().align_y(Alignment::Center);
        for (i, name) in p.choices.iter().enumerate() {
            if i > 0 {
                seg = seg.push(container(space()).width(1).height(12).style(theme::hairline(theme::LINE_STRONG)));
            }
            let shape = match name.to_lowercase().as_str() {
                "square" => Icon::Square,
                "sine" => Icon::Sine,
                "triangle" => Icon::Triangle,
                _ => Icon::Saw,
            };
            let on = i == current;
            seg = seg.push(
                button(container(icon(shape, 16.0, if on { theme::TEXT } else { theme::TEXT_DIM })).center(Length::Fill))
                    .width(36)
                    .height(22)
                    .padding(0)
                    .style(controls::option_style(on))
                    .on_press(Message::Choice(p.id, i as f32)),
            );
        }
        row![container(text(label).size(TEXT_SM).color(theme::TEXT_DIM)).width(48), container(seg).padding(1).style(controls::capsule)]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }

    fn hosted_note(&self, part: Part) -> Element<'_, Message> {
        let t = self.track(part);
        let has_editor = self.player.has_editor(t, soundcraft_mix::INSTRUMENT_SLOT);
        let mut col = Column::new().spacing(12);
        if has_editor {
            col = col.push(
                button(row![icon(Icon::Window, 14.0, theme::TEXT_DIM), text("open editor").size(TEXT_SM)].spacing(8).align_y(Alignment::Center))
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
        col.push(text(note).size(TEXT_SM).color(theme::TEXT_DIM)).into()
    }

    /// The drum sampler's pads: a level fader per pad under its mute, then the chosen pad's
    /// tune, decay and pan.
    fn pads(&self) -> Element<'_, Message> {
        let Some(info) = soundcraft_dsp::plugin_info(DRUM_SAMPLER) else { return space().into() };
        let mutes = self.studio.row_mutes();
        let pink = self.drum_color(self.studio.drums);
        let mut r = Row::new().spacing(0);
        for (row_i, name) in ROWS.iter().enumerate() {
            let Some(p) = info.param(&format!("{name}_level")) else { continue };
            let muted = mutes.get(row_i).copied().unwrap_or(false);
            let v = self.studio.drum_param(p.id).unwrap_or(p.default);
            let mut f = param_fader(p, v, name);
            f.color = pink;
            f.width = PAD_W;
            f.height = 92.0;
            f.dim = muted;
            f.chosen = self.view.pad == row_i;
            f.readout = format!("{v:+.0}");
            let id = p.id;
            let fader = fader::view(f, move |i| mix(MixMsg::Param(Target::Drums, id, i)));
            // The pad's toggle: lit while it plays, hollow when muted.
            let dot = button(container(controls::led(!muted, pink, true)).center(Length::Fill))
                .width(PAD_W)
                .height(14)
                .padding(0)
                .style(controls::toggle_style(!muted))
                .on_press(mix(MixMsg::PadMute(row_i)));
            r = r.push(column![dot, fader].align_x(Alignment::Center));
        }
        let pads = card("pads · level, on above".into(), r);
        let pad = ROWS.get(self.view.pad).copied().unwrap_or("bd");
        let full = info.param(&format!("{pad}_level")).map_or(pad, |p| p.name.trim_end_matches(" Level"));
        let mut sel = Row::new();
        for (suffix, label) in [("tune", "tune"), ("decay", "decay"), ("pan", "pan"), ("level", "level")] {
            let Some(p) = info.param(&format!("{pad}_{suffix}")) else { continue };
            let v = self.studio.drum_param(p.id).unwrap_or(p.default);
            let mut f = param_fader(p, v, label);
            f.color = pink;
            let id = p.id;
            sel = sel.push(
                container(fader::view(f, move |i| mix(MixMsg::Param(Target::Drums, id, i))))
                    .width(Length::FillPortion(1))
                    .center_x(Length::FillPortion(1)),
            );
        }
        let chosen = card(format!("{pad} · {}", full.to_lowercase()), sel);
        column![pads, chosen].spacing(theme::CARD_GAP).into()
    }

    /// Every number parameter of a built-in plugin as faders, wrapping.
    fn generic(&self, info: &'static PluginInfo, value: impl Fn(&ParamInfo) -> Option<f32>, target: Target) -> Element<'_, Message> {
        let mut r = Row::new().spacing(4);
        for p in info.params.iter().filter(|p| p.choices.is_empty()) {
            let v = value(p).unwrap_or(p.default);
            let short: String = p.name.to_lowercase().chars().take(9).collect();
            let id = p.id;
            r = r.push(fader::view(param_fader(p, v, &short), move |i| mix(MixMsg::Param(target, id, i))));
        }
        r.wrap().vertical_spacing(8).into()
    }

    // ---- effects --------------------------------------------------------------------------

    fn effects(&self) -> Element<'_, Message> {
        let ch = self.tab();
        let open = self.view.popup == Some(Popup::Fx);
        // A chooser: it opens the list of effects to add.
        let add = button(controls::with_caret(
            row![icon(Icon::Plus, 11.0, theme::TEXT_DIM), text("fx").size(TEXT_SM)].spacing(4).align_y(Alignment::Center),
            open,
        ))
        .padding([3, 8])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::Fx));
        let add = anchored(add, open.then(|| self.fx_list(|id| mix(MixMsg::AddFx(id)))), Align::End, Message::Dismiss);
        let mut col = Column::new().spacing(6);
        let title = if ch == Channel::Main { "main inserts" } else { "fx" };
        col = col.push(row![caption(title), space().width(Length::Fill), add].align_y(Alignment::Center));
        let chain = self.studio.effects(ch);
        if chain.is_empty() {
            col = col.push(text("no effects. add one to shape this channel's sound.").size(theme::CAPTION).color(theme::TEXT_FAINT));
        }
        for fx in chain {
            let info = soundcraft_dsp::plugin_info(&fx.plugin);
            let name = info.map_or_else(
                || self.hosted_fx.iter().find(|p| p.id == fx.plugin).map_or_else(|| "plugin".into(), |p| p.name.to_lowercase()),
                |i| i.name.to_lowercase(),
            );
            let expanded = self.view.fx_open == Some(fx.slot);
            let chevron = button(icon(if expanded { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::TEXT_DIM))
                .padding(4)
                .style(theme::icon_button(false))
                .on_press(mix(MixMsg::Expand(fx.slot)));
            // The effect's name is its on/off toggle (lit: it plays; hollow: bypassed); the
            // chevron opens it.
            let title = button(row![controls::led(!fx.bypass, theme::ACCENT, true), text(name).size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                .padding([2, 4])
                .style(controls::toggle_style(!fx.bypass))
                .on_press(mix(MixMsg::Bypass(fx.slot)));
            let remove = button(icon(Icon::Trash, 12.0, theme::TEXT_FAINT))
                .padding(4)
                .style(theme::icon_button(false))
                .on_press(mix(MixMsg::RemoveFx(fx.slot)));
            let head = row![chevron, title, space().width(Length::Fill), remove].spacing(4).align_y(Alignment::Center);
            let mut entry = Column::new().push(head).spacing(6);
            if expanded {
                let slot = fx.slot;
                entry = entry.push(match info {
                    Some(info) => self.generic(info, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot)),
                    None => button(
                        row![icon(Icon::Window, 14.0, theme::TEXT_DIM), text("open editor").size(TEXT_SM)].spacing(8).align_y(Alignment::Center),
                    )
                    .padding([3, 12])
                    .style(theme::pill)
                    .on_press(mix(MixMsg::FxEditor(slot)))
                    .into(),
                });
            }
            col = col.push(container(entry).padding([6, 8]).width(Length::Fill).style(theme::card));
        }
        col.into()
    }

    /// The main tab's aux returns: a slot each for one send effect (chosen like an insert),
    /// fed by the tracks' sends (their xy pads) and returned into main.
    fn auxes(&self) -> Element<'_, Message> {
        let mut col = Column::new().spacing(6);
        col = col.push(row![caption("aux sends"), space().width(Length::Fill), caption("fed by each track's xy pad")].align_y(Alignment::Center));
        for n in 0..crate::mixer::AUX.len() {
            let label = text(format!("aux {}", n + 1)).size(TEXT_SM).color(theme::TEXT_DIM);
            let open = self.view.popup == Some(Popup::AuxFx(n));
            let effect = self.studio.aux_effect(n);
            let mut head = row![container(label).width(44)].spacing(4).align_y(Alignment::Center);
            let expanded = effect.is_some() && self.view.aux_open == Some(n);
            match &effect {
                Some(id) => {
                    let name = soundcraft_dsp::plugin_info(id).map_or_else(
                        || self.hosted_fx.iter().find(|p| p.id == *id).map_or_else(|| "plugin".into(), |p| p.name.to_lowercase()),
                        |i| i.name.to_lowercase(),
                    );
                    let pick = button(controls::with_caret(text(name).size(TEXT_SM), open))
                        .padding([3, 6])
                        .style(theme::trigger(open))
                        .on_press(Message::Toggle(Popup::AuxFx(n)));
                    head =
                        head.push(anchored(pick, open.then(|| self.fx_list(move |id| mix(MixMsg::SetAux(n, id)))), Align::Start, Message::Dismiss));
                    head = head.push(space().width(Length::Fill));
                    let chevron = icon(if expanded { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::TEXT_DIM);
                    head = head.push(button(chevron).padding(4).style(theme::icon_button(false)).on_press(mix(MixMsg::ExpandAux(n))));
                    head = head.push(
                        button(icon(Icon::Trash, 12.0, theme::TEXT_FAINT))
                            .padding(4)
                            .style(theme::icon_button(false))
                            .on_press(mix(MixMsg::ClearAux(n))),
                    );
                }
                None => {
                    let pick = button(controls::with_caret(text("choose effect").size(TEXT_SM).color(theme::TEXT_DIM), open))
                        .padding([3, 6])
                        .style(theme::trigger(open))
                        .on_press(Message::Toggle(Popup::AuxFx(n)));
                    head =
                        head.push(anchored(pick, open.then(|| self.fx_list(move |id| mix(MixMsg::SetAux(n, id)))), Align::Start, Message::Dismiss));
                }
            }
            let mut entry = Column::new().push(head).spacing(6);
            if expanded && let Some(id) = &effect {
                let ch = Channel::Aux(n);
                entry = entry.push(match soundcraft_dsp::plugin_info(id) {
                    Some(info) => self.generic(info, |p| self.studio.fx_param(ch, 0, p.id), Target::Fx(ch, 0)),
                    None => text("this plugin is shaped in its own window (open it from a track's chain).")
                        .size(theme::CAPTION)
                        .color(theme::TEXT_FAINT)
                        .into(),
                });
            }
            col = col.push(container(entry).padding([6, 8]).width(Length::Fill).style(theme::card));
        }
        col.into()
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
        let list = menu::list(items, (!filtering && !self.hosted_fx.is_empty()).then_some(builtin.len()), 240.0, 320.0);
        menu::panel(menu::filtered(&self.view.fx_filter, fx_filter, list))
    }
}
