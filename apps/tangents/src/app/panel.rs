//! The panel on the right: a compact mixer on top, the inspector of one channel under it.
//!
//! The mixer: a strip per instrument (arrangement order), then the audio tracks (top to bottom as
//! in the editor), then the drums, then the main output.
//! Three hairline wires run across the strips, the mute, the solo and the pan line, each ending
//! in its word above the main output. On them each strip's controls sit like beads: mute and solo
//! as LED circles (hollow off, lit on), the pan as a short tick crossing its wire where it pans
//! (drag it; a click opens it full size). Under them a thin fader whose track carries the
//! channel's meter, the track's play/stop (it stops at once and starts on the next bar, see
//! `track_stops`), and a pill in the track's colour with its kind's icon: the inspector's tab,
//! filled when inspected. The main output's fader is a stereo meter-fader, its tab the word
//! "main". The mixer stays put; the inspector scrolls under it.
//!
//! The inspector: an instrument's sound (its chooser, the built-in synth's parameters as faders in
//! its sections, or a hosted plugin's window), the drum pads (a level fader per pad with its mute;
//! the chosen pad's tune, decay and pan), an audio track's playback (loop or one-shot, its loop
//! length or its pitch), or the main output; and under each, its effects.

use super::Tangents;
use super::mixer::{MixMsg, Target, TuneKey};
use crate::app::{Message, Part};
use crate::model::drums::{DRUM_SAMPLER, ROWS};
use crate::model::mix::{Channel, db_text, db_to_pos, pan_text, send_db, send_text};
use crate::state::Popup;
use crate::studio::SYNTH;
use crate::ui::controls;
use crate::ui::fader::{self, Fader};
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::menu::{self, caption, item};
use crate::ui::pan::{self, Pan};
use crate::ui::popover::{Align, anchored};
use crate::ui::synth_pane::{GROUPS, WAVES, readout};
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::xy::{self, Xy};
use iced::widget::{Column, Row, button, column, container, row, scrollable, slider, space, text};
use iced::{Alignment, Color, Element, Length, Padding};
use soundcraft_dsp::plugins::dub::{DUB_INFO, MODES};
use soundcraft_dsp::plugins::duck::DUCK_INFO;
use soundcraft_dsp::plugins::space::SPACE_INFO;
use soundcraft_dsp::{ParamInfo, PluginInfo};

/// A mixer strip's width, and the least it narrows to when the window leaves the panel no more
/// room; its fader's height; a wire row's height (mute, solo), the play/stop row's and the tab
/// pill's.
const STRIP_W: f32 = 34.0;
const STRIP_MIN_W: f32 = 16.0;
const STRIP_FADER_H: f32 = 120.0;
const WIRE_ROW_H: f32 = 13.0;
const PLAY_ROW_H: f32 = 16.0;
const PILL_H: f32 = 14.0;
/// How much wider the main output's strip is than a track's (its stereo meter), and the most.
const MAIN_EXTRA_W: f32 = 10.0;
const MAIN_MAX_W: f32 = 44.0;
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

/// A strip's height, top to bottom: the three wires, the fader, play/stop, the tab.
#[cfg(test)]
pub fn strip_height() -> f32 {
    2.0 * WIRE_ROW_H + pan::HEIGHT + 4.0 + STRIP_FADER_H + 4.0 + PLAY_ROW_H + 2.0 + PILL_H
}

/// A hairline wire across a cell (the mute, solo or pan line).
fn wire<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(pan::WIRE)).into()
}

/// A cell `h` tall with the wire through its middle and `mark` on it.
fn on_wire<'a>(h: f32, mark: Element<'a, Message>) -> Element<'a, Message> {
    iced::widget::stack![container(wire()).height(h).center_y(h), container(mark).width(Length::Fill).height(h).center(Length::Fill)].into()
}

/// The icon of a channel's kind, in its tab pill.
fn kind_icon(ch: Channel) -> Icon {
    match ch {
        Channel::Inst(_) => Icon::Canvas,
        Channel::Roll(_) => Icon::Keys,
        Channel::Drums | Channel::DrumTrack(_) => Icon::Pads,
        Channel::Audio(_) => Icon::Wave,
        Channel::Main | Channel::Aux(_) => Icon::Speaker,
    }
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
        let mut inspector = Column::new().spacing(theme::CARD_GAP).padding(Padding { bottom: 4.0, right: 10.0, ..Padding::ZERO });
        // A "midi out" track's device and its parameters, first (see `device`).
        if let Some(d) = self.inspected_track().and_then(|t| self.device_section(t)) {
            inspector = inspector.push(d);
        }
        let inspector = inspector.push(self.inspector()).push(self.effects());
        let mut body =
            column![self.mixer(), container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::LINE)), self.inspector_head(),]
                .spacing(theme::CARD_GAP);
        if let Some(m) = self.midi_row() {
            body = body.push(container(m).padding(Padding { right: 10.0, top: -4.0, ..Padding::ZERO }));
        }
        if let Some(o) = self.overrides() {
            body = body.push(container(o).padding(Padding { right: 10.0, top: -4.0, ..Padding::ZERO }));
        }
        if let Some(v) = self.variance_section() {
            body = body.push(container(v).padding(Padding { right: 10.0, top: -4.0, ..Padding::ZERO }));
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
            Channel::Roll(t) => self.roll_color(soundcraft_engine::model::TrackId(t)),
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
        let rule = container(container(space()).width(1).height(STRIP_FADER_H - 16.0).style(theme::hairline(theme::LINE)))
            .width(Length::Fill)
            .height(STRIP_FADER_H)
            .center_x(Length::Fill)
            .align_bottom(STRIP_FADER_H);
        let separator = column![
            on_wire(WIRE_ROW_H, space().into()),
            on_wire(WIRE_ROW_H, space().into()),
            on_wire(pan::HEIGHT, space().into()),
            space().height(4),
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
            let tip = container(text(format!("{} · {tip}", self.channel_name(ch))).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Left).gap(4).into()
        };
        let mute = bead(self.studio.muted(t), theme::MUTE, MixMsg::Mute(ch), "mute");
        let solo = bead(self.studio.soloed(t), theme::SOLO, MixMsg::Solo(ch), "solo");
        // Each control follows its rows while playing (see `moved_or`).
        let v = self.moved_or(&mix(MixMsg::Pan(ch, KnobInput::Begin)), 0, self.studio.pan(ch));
        let small = self.pickable(pan::view(Pan { value: v, dim, width: w }, move |i| mix(MixMsg::Pan(ch, i))));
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
        let pan: Element<'_, Message> = anchored(small, big, Align::Start, Message::Dismiss).into();
        let db = self.moved_or(&mix(MixMsg::Volume(ch, KnobInput::Begin)), 0, self.studio.volume(ch));
        let mut f = Fader::new(db_to_pos(db), db_text(db));
        f.color = color;
        f.meter = Some(self.meters.of(Some(t)));
        f.marks = vec![db_to_pos(0.0)];
        f.dim = dim;
        f.top_readout = true;
        f.width = w;
        f.height = STRIP_FADER_H;
        f.sturdy = true;
        let fader = self.pickable(fader::view(f, move |i| mix(MixMsg::Volume(ch, i))));
        // Play/stop shows what a press does, as the transport's play does: a square while it
        // plays, a triangle while stopped; armed, the triangle pulses until the bar.
        let glow = if armed { self.pending_pulse() } else { 1.0 };
        let (which, ink) =
            if stopped || armed { (Icon::Play, if armed { theme::ACCENT } else { theme::TEXT }) } else { (Icon::Stop, theme::TEXT_DIM) };
        let play = button(container(icon(which, 10.0, ink)).center(Length::Fill))
            .width(PLAY_ROW_H)
            .height(PLAY_ROW_H)
            .padding(0)
            .style(play_stop_style(armed, glow))
            .on_press(mix(MixMsg::PlayStop(ch)));
        let words = if armed {
            "comes in on the next bar"
        } else if stopped {
            "stopped · play: on the next bar"
        } else {
            "playing · stop"
        };
        let tip = container(text(format!("{} · {words}", self.channel_name(ch))).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let play = container(iced::widget::tooltip(play, tip, iced::widget::tooltip::Position::Bottom).gap(4)).width(w).center_x(w);
        // The strip's tab: a pill in its colour with its kind's icon, filled when inspected.
        let on = self.tab() == ch;
        let shade = if quiet { theme::fade(color, 0.45) } else { color };
        let pill = button(container(icon(kind_icon(ch), 10.0, if on { theme::BG_TOP } else { shade })).center(Length::Fill))
            .width((w - 4.0).min(26.0))
            .height(PILL_H)
            .padding(0)
            .style(pill_style(on, shade))
            .on_press(mix(MixMsg::Tab(ch)));
        let tip = container(text(self.channel_name(ch)).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let pill = container(iced::widget::tooltip(pill, tip, iced::widget::tooltip::Position::Bottom).gap(4)).width(w).center_x(w);
        column![mute, solo, pan, space().height(4), fader, space().height(4), play, space().height(2), pill]
            .width(w)
            .align_x(Alignment::Center)
            .into()
    }

    /// The main output's strip: the wires end in their words above it, a stereo meter-fader,
    /// and its tab, the word "main".
    fn main_strip(&self, w: f32) -> Element<'_, Message> {
        let ch = Channel::Main;
        // Each word is centred on the fader's axis, the wire running up to it; in a strip too
        // narrow for that the word starts at the strip's left.
        let axis = fader::stereo_axis(w);
        let word = move |h: f32, label: &'static str| -> Element<'_, Message> {
            let wire = |width: Length| container(container(space()).width(width).height(1).style(theme::hairline(pan::WIRE))).height(h).center_y(h);
            let name = text(label).size(theme::CAPTION).color(theme::TEXT_FAINT).wrapping(text::Wrapping::None);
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
        let db = self.moved_or(&mix(MixMsg::Volume(ch, KnobInput::Begin)), 0, self.studio.volume(ch));
        let mut f = Fader::new(db_to_pos(db), db_text(db));
        f.color = self.channel_color(ch);
        f.stereo = Some(self.meters.main_lr);
        f.marks = vec![db_to_pos(0.0)];
        f.top_readout = true;
        f.width = w;
        f.height = STRIP_FADER_H;
        f.sturdy = true;
        let fader = self.pickable(fader::view(f, move |i| mix(MixMsg::Volume(ch, i))));
        let on = self.tab() == ch;
        let tab = button(container(text("main").size(theme::CAPTION).wrapping(text::Wrapping::None)).center(Length::Fill))
            .width(w)
            .height(PILL_H)
            .padding(0)
            .style(main_tab_style(on))
            .on_press(mix(MixMsg::Tab(ch)));
        column![
            word(WIRE_ROW_H, "mute"),
            word(WIRE_ROW_H, "solo"),
            word(pan::HEIGHT, "pan"),
            space().height(4),
            fader,
            space().height(4),
            space().height(PLAY_ROW_H),
            space().height(2),
            tab
        ]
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

    /// An instrument or drum track's sound: its own instrument ("internal") and a MIDI device
    /// ("midi out": its port and channel), each on or off.
    fn midi_row(&self) -> Option<Element<'_, Message>> {
        use super::midi::MidiMsg as M;
        let ch = self.tab();
        if !matches!(ch, Channel::Inst(_) | Channel::Roll(_) | Channel::Drums | Channel::DrumTrack(_)) {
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
            // The port chooser: the ports enabled in the settings.
            let open = self.view.popup == Some(crate::state::Popup::MidiOutPort(id));
            let trigger = button(controls::with_caret(
                text(port).size(theme::CAPTION).color(if ok { theme::TEXT_DIM } else { theme::TEXT_FAINT }).wrapping(text::Wrapping::None),
                open,
            ))
            .padding([3, 6])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(crate::state::Popup::MidiOutPort(id)));
            let list = open.then(|| {
                let mut col = iced::widget::Column::new().spacing(1).width(Length::Fixed(220.0));
                let enabled = self.midi.enabled();
                if enabled.is_empty() {
                    col = col.push(menu::caption("no port: enable one in settings"));
                }
                for p in enabled {
                    let on = m.port.as_ref() == Some(&p);
                    col = col.push(
                        button(text(p.to_lowercase()).size(theme::TEXT_SM))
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
        // The track's duplicate and delete, as its own header has them (one undo step each);
        // main and the auxes are neither, the default drums and the last instrument stay.
        let tip = |e: Element<'static, Message>, s: &'static str| -> Element<'static, Message> {
            iced::widget::tooltip(
                e,
                container(text(s).size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Bottom,
            )
            .gap(4)
            .into()
        };
        let mut head = row![].spacing(2).align_y(Alignment::Center);
        if !matches!(ch, Channel::Main | Channel::Aux(_)) {
            head = head.push(tip(menu::icon_button(Icon::Duplicate, 13.0, Some(mix(MixMsg::DuplicateTrack(ch))), false), "duplicate track"));
        }
        if self.removable(ch) {
            head = head.push(tip(
                menu::icon_button(Icon::Trash, 13.0, Some(mix(MixMsg::RemoveTrack(ch))), false),
                "delete this track (undo brings it back)",
            ));
        }
        let fold: Element<'_, Message> = head.push(fold).into();
        let readouts = match ch {
            Channel::Main | Channel::Aux(_) => db_text(self.studio.volume(ch)),
            _ => format!("{}  ·  pan {}", db_text(self.studio.volume(ch)), pan_text(self.studio.pan(ch))),
        };
        let mut name = row![text(self.channel_name(ch)).size(15).font(theme::WORDMARK)].spacing(8).align_y(Alignment::Center);
        if let Some(t) = self.studio.channel_track(ch).filter(|_| !matches!(ch, Channel::Aux(_))) {
            name = name.push(self.colour_trigger(t, color));
        }
        let mut name = name.push(text(readouts).size(theme::CAPTION).color(theme::TEXT_FAINT));
        // Parameters of this track the matrix drives: a small mark, what they are under it.
        let driven = self.studio.channel_track(ch).map(|t| self.matrix_driven(t.0)).unwrap_or_default();
        if !driven.is_empty() {
            let says = format!("the matrix drives {}: they follow it, not their own setting or lane", driven.join(", "));
            name = name.push(iced::widget::tooltip(
                text("matrix").size(theme::CAPTION).color(theme::ACCENT),
                container(text(says).size(theme::CAPTION)).padding([4, 8]).max_width(320).style(theme::popover),
                iced::widget::tooltip::Position::Bottom,
            ));
        }
        let (popup, part) = match ch {
            Channel::Inst(_) | Channel::Roll(_) => (Popup::SynthInstrument, Part::Synth),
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
        let follow =
            |axis: usize, at: f32| self.moved_by(&mix(MixMsg::Sends(ch, xy::XyInput::Begin(None))), axis).map_or(at, crate::model::mix::send_pos);
        let (x, y) = if self.xy.is_some() { (x, y) } else { (follow(0, x), follow(1, y)) };
        let quiet = match ch {
            Channel::Inst(i) => self.quiet().get(i).copied().unwrap_or(false),
            Channel::Audio(t) => self.studio.muted(soundcraft_engine::model::TrackId(t)),
            _ => self.studio.muted(self.studio.drums),
        };
        let pad = self.pickable(xy::view(
            Xy { x, y, color, readout: (format!("1 {}", send_text(send_db(x))), format!("2 {}", send_text(send_db(y)))), dim: quiet },
            move |i| mix(MixMsg::Sends(ch, i)),
        ));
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
            Channel::Inst(_) | Channel::Roll(_) => {
                let id = self.studio.instrument(self.studio.synth);
                let body = match id.as_deref().filter(|id| *id == SYNTH).and_then(soundcraft_dsp::plugin_info) {
                    Some(info) => self.synth_faders(info),
                    None => self.hosted_note(Part::Synth),
                };
                let body = match self.hand_notes_line() {
                    Some(line) => column![line, body].spacing(8).into(),
                    None => body,
                };
                // A piano roll instrument's kept take (see `roll_take`).
                match self.take_card(self.studio.synth) {
                    Some(card) => column![card, body].spacing(theme::CARD_GAP).into(),
                    None => body,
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
                let v = self.moved_or(&Message::Knob(KnobEvent { id: p.id, input: KnobInput::Begin }), 0, v);
                let mut f = param_fader(p, v, label);
                f.automated = automated;
                f.in_lane = self.view.lane_param == *id;
                let pid = p.id;
                r = r.push(
                    container(self.pickable(fader::view(f, move |input| Message::Knob(KnobEvent { id: pid, input }))))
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
            let v = self.moved_or(&mix(MixMsg::Param(Target::Drums, p.id, KnobInput::Begin)), 0, v);
            let mut f = param_fader(p, v, name);
            f.color = pink;
            f.width = PAD_W;
            f.height = 92.0;
            f.dim = muted;
            f.chosen = self.view.pad == row_i;
            f.readout = format!("{v:+.0}");
            let id = p.id;
            let fader = self.pickable(fader::view(f, move |i| mix(MixMsg::Param(Target::Drums, id, i))));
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
            let v = self.moved_or(&mix(MixMsg::Param(Target::Drums, p.id, KnobInput::Begin)), 0, v);
            let mut f = param_fader(p, v, label);
            f.color = pink;
            let id = p.id;
            sel = sel.push(
                container(self.pickable(fader::view(f, move |i| mix(MixMsg::Param(Target::Drums, id, i)))))
                    .width(Length::FillPortion(1))
                    .center_x(Length::FillPortion(1)),
            );
        }
        let chosen = card(format!("{pad} · {}", full.to_lowercase()), sel);
        column![pads, chosen].spacing(theme::CARD_GAP).into()
    }

    /// Every number parameter of a built-in plugin as faders, wrapping.
    fn generic(&self, info: &'static PluginInfo, value: impl Fn(&ParamInfo) -> Option<f32>, target: Target) -> Element<'_, Message> {
        self.faders(info, &[], value, target)
    }

    /// [`Self::generic`] without the parameters `skip` (shown otherwise).
    fn faders(&self, info: &'static PluginInfo, skip: &[&str], value: impl Fn(&ParamInfo) -> Option<f32>, target: Target) -> Element<'_, Message> {
        let mut r = Row::new().spacing(4);
        for p in info.params.iter().filter(|p| p.choices.is_empty() && !skip.contains(&p.id)) {
            let v = self.moved_or(&mix(MixMsg::Param(target, p.id, KnobInput::Begin)), 0, value(p).unwrap_or(p.default));
            let short: String = p.name.to_lowercase().chars().take(9).collect();
            let id = p.id;
            r = r.push(self.pickable(fader::view(param_fader(p, v, &short), move |i| mix(MixMsg::Param(target, id, i)))));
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
                    Some(info) if info.id == soundcraft_dsp::plugins::brick::BRICK_INFO.id => self.brick(ch, slot),
                    Some(info) if info.id == soundcraft_dsp::plugins::tune::TUNE_INFO.id => self.tune(ch, slot),
                    Some(info) if info.id == SPACE_INFO.id => self.space(ch, slot),
                    Some(info) if info.id == DUB_INFO.id => self.dub(ch, slot),
                    Some(info) if info.id == DUCK_INFO.id => self.duck(ch, slot),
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

    /// tg-brick: its pad over the brick display, and the loudness switch and readout.
    fn brick(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let (character, amount) = self.brick_at(ch, slot);
        let shown = self.studio.channel_track(ch).and_then(|t| self.meters.bricks.get(&t)).filter(|d| d.slot == slot).copied();
        let d = shown.unwrap_or_default();
        let automated = ["amount", "character"].iter().any(|id| self.studio.fx_automated(ch, slot, id));
        let pad = crate::ui::brick::Pad { character, amount, ink: self.channel_color(ch), input: d.input, output: d.output, automated };
        let pad = self.pickable(crate::ui::brick::view(pad, move |i| mix(MixMsg::Brick(slot, i))));
        let on = self.brick_lufs;
        let toggle = button(row![controls::led(on, theme::ACCENT, true), text("lufs").size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
            .padding([2, 4])
            .style(controls::toggle_style(on))
            .on_press(mix(MixMsg::BrickLufs));
        let mut foot = row![toggle].spacing(10).align_y(Alignment::Center);
        if on {
            let r = d.reading;
            let lufs = crate::ui::brick::lufs_text;
            let figure = |name: &'static str, v: String| {
                row![text(name).size(theme::CAPTION).color(theme::TEXT_FAINT), text(v).size(TEXT_SM).color(theme::TEXT)]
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
            foot = foot
                .push(space().width(Length::Fill))
                .push(text(format!("ceiling {:.1} dbtp", soundcraft_dsp::plugins::brick::CEILING_DB)).size(theme::CAPTION).color(theme::TEXT_FAINT));
        }
        column![pad, foot].spacing(6).into()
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
        let pick = button(controls::with_caret(text(shown).size(TEXT_SM).color(if missing { theme::TEXT_FAINT } else { theme::TEXT }), open))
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
        let credits = button(text("credits").size(theme::CAPTION).color(if credits_on { theme::TEXT } else { theme::TEXT_DIM }))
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
                c = c.push(text(l).size(theme::CAPTION).color(if i == 0 { theme::TEXT_DIM } else { theme::TEXT_FAINT }));
            }
            col = col.push(c);
        }
        if let Some(e) = failed {
            col = col.push(text(e.clone()).size(theme::CAPTION).color(theme::TEXT_FAINT));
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
        };
        col = col.push(self.pickable(crate::ui::space::view(pad, move |i| mix(MixMsg::Space(ch, slot, i)))));
        let skip = ["space", "size", "decay"];
        col = col.push(self.faders(&SPACE_INFO, &skip, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot)));
        col.into()
    }

    /// tg-dub: the mode chooser, sync and hold; the pad (rate across, intensity up) over the
    /// moving tape; the other parameters' faders.
    fn dub(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use super::mixer::{DUB_PAD, DUB_RESET};
        let v = |id: &str| self.studio.fx_param(ch, slot, id).unwrap_or(0.0);
        let mode = (v("mode").round().max(0.0) as usize).min(MODES.len() - 1);
        let (sync, hold) = (v("sync") >= 0.5, v("hold") >= 0.5);
        let open = self.view.popup == Some(Popup::DubMode(ch, slot));
        let pick = button(controls::with_caret(text(format!("heads {}", MODES[mode])).size(TEXT_SM), open))
            .padding([3, 6])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(Popup::DubMode(ch, slot)));
        let menu = open.then(|| {
            let items = MODES.iter().enumerate().map(|(i, m)| item(*m, mix(MixMsg::DubSet(ch, slot, "mode", i as f32)), i == mode)).collect();
            menu::panel(menu::grouped(items, &[7], 160.0, 320.0))
        });
        let pick = anchored(pick, menu, Align::Start, Message::Dismiss);
        let switch = |name: &'static str, id: &'static str, on: bool| {
            button(row![controls::led(on, theme::ACCENT, true), text(name).size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                .padding([2, 4])
                .style(controls::toggle_style(on))
                .on_press(mix(MixMsg::DubSet(ch, slot, id, if on { 0.0 } else { 1.0 })))
        };
        let head =
            row![pick, space().width(Length::Fill), switch("sync", "sync", sync), switch("hold", "hold", hold)].spacing(6).align_y(Alignment::Center);
        let (rate, intensity) = self.pad_at(ch, slot, DUB_PAD, DUB_RESET);
        let display = self.studio.channel_track(ch).and_then(|t| self.meters.dubs.get(&t)).filter(|d| d.slot == slot).copied();
        let pad = crate::ui::dub::Pad {
            rate,
            intensity,
            sync,
            heads: soundcraft_dsp::plugins::dub::heads_of(mode),
            spring: soundcraft_dsp::plugins::dub::has_spring(mode),
            display,
            ink: self.channel_color(ch),
            automated: DUB_PAD.iter().any(|id| self.studio.fx_automated(ch, slot, id)),
        };
        let pad = self.pickable(crate::ui::dub::view(pad, move |i| mix(MixMsg::Dub(ch, slot, i))));
        let skip = ["rate", "intensity", "sync", "hold"];
        let faders = self.faders(&DUB_INFO, &skip, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot));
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
        let pick = button(controls::with_caret(text(said).size(TEXT_SM).color(if quiet { theme::TEXT_DIM } else { theme::TEXT }), open))
            .padding([3, 6])
            .style(theme::trigger(open))
            .on_press(Message::Toggle(Popup::DuckSource(ch, slot)));
        let tip =
            container(text("a muted source still ducks: its hits drive the pump unheard").size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        let pick = iced::widget::tooltip(pick, tip, iced::widget::tooltip::Position::Bottom).gap(4);
        let menu = open.then(|| self.duck_sources(ch, slot));
        let pick = anchored(pick, menu, Align::Start, Message::Dismiss);
        let switch = button(row![controls::led(sync, theme::ACCENT, true), text("sync").size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
            .padding([2, 4])
            .style(controls::toggle_style(sync))
            .on_press(mix(MixMsg::DuckSet(ch, slot, "sync", if sync { 0.0 } else { 1.0 })));
        let head = row![caption("ducked by"), pick, space().width(Length::Fill), switch].spacing(6).align_y(Alignment::Center);
        let trace = self.studio.channel_track(ch).and_then(|t| self.meters.ducks.get(&t)).filter(|d| d.slot == slot).copied();
        let (side, stacked) = duck_ui::layout(self.view.pane_w - 2.0 * theme::PANEL_PAD - 26.0);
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
            };
            let name = match which {
                Which::Duck => "duck",
                Which::Shape => "shape",
            };
            column![caption(name), self.pickable(duck_ui::view(p, side, move |i| mix(MixMsg::Duck(ch, slot, which, i))))].spacing(3)
        };
        let pads: Element<'_, Message> = if stacked {
            column![pad(Which::Duck), pad(Which::Shape)].spacing(6).into()
        } else {
            row![pad(Which::Duck), pad(Which::Shape)].spacing(crate::ui::tune::PAD_GAP).into()
        };
        let skip = ["source", "note", "release", "depth", "sync", "onset", "curve"];
        let faders = self.faders(&DUCK_INFO, &skip, |p| self.studio.fx_param(ch, slot, p.id), Target::Fx(ch, slot));
        let mut col = column![head].spacing(6);
        // Why it may not move: a third tg-duck on the channel; a muted source (it still ducks).
        let note = |s: String| text(s).size(theme::CAPTION).color(theme::TEXT_DIM);
        if !self.studio.duck_fed(ch, slot) {
            let n = soundcraft_dsp::plugins::duck::FED_PER_CHANNEL;
            let n = ["no", "one", "two", "three", "four"].get(n).copied().unwrap_or("few");
            col = col.push(note(format!("not ducking: only the first {n} tg-ducks on a channel duck")));
        } else if self.studio.duck_source_muted(ch, slot) {
            col = col.push(note("muted, still ducking: a ghost trigger".into()));
        }
        col = col.push(pads).push(faders);
        if v("low") >= 30.0 {
            col = col.push(text(format!("only below {:.0} hz ducks", v("low"))).size(theme::CAPTION).color(theme::TEXT_FAINT));
        }
        col.into()
    }

    /// tg-duck's "ducked by" chooser: none, then each track's rows or notes, grouped; audio
    /// tracks listed, not offered.
    fn duck_sources(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        let v = |id: &str| self.studio.fx_param(ch, slot, id).unwrap_or(0.0);
        let (now, note) = (v("source").round().max(0.0) as u64, crate::ducking::note_of(v("note")));
        let pick = |label: String, to: Option<(soundcraft_engine::model::TrackId, Option<u8>)>, on: bool| {
            button(text(label).size(TEXT_SM).wrapping(iced::widget::text::Wrapping::None))
                .padding([3, 10])
                .width(Length::Fill)
                .style(theme::menu_item(on))
                .on_press(mix(MixMsg::DuckSource(ch, slot, to)))
        };
        let mut col = Column::new().spacing(1).width(Length::Fill);
        col = col.push(pick("none".into(), None, now == 0));
        let groups = self.studio.duck_sources(ch);
        if groups.is_empty() {
            col = col.push(container(text("no track plays notes yet").size(theme::CAPTION).color(theme::TEXT_FAINT)).padding([4, 10]));
        }
        for g in groups {
            col = col.push(container(caption(g.name.clone())).padding(Padding { top: 6.0, right: 10.0, bottom: 1.0, left: 10.0 }));
            if g.audio {
                col = col.push(container(text("extract to notes first").size(theme::CAPTION).color(theme::TEXT_FAINT)).padding([2, 10]));
                continue;
            }
            let here = now == g.track.0;
            let every = if g.rows.is_empty() { "every note" } else { "every hit" };
            col = col.push(pick(every.into(), Some((g.track, None)), here && note.is_none()));
            for (name, n) in &g.rows {
                col = col.push(pick((*name).to_string(), Some((g.track, Some(*n))), here && note == Some(*n)));
            }
        }
        let bar = scrollable::Scrollbar::new().width(4).scroller_width(4).margin(2);
        let list = scrollable(col).direction(scrollable::Direction::Vertical(bar)).height(Length::Shrink);
        menu::panel(container(list).width(200).max_height(340.0))
    }

    /// tg-tune: its "pitch" pad over the pitch trace and its quiet "voice" pad, the note heard,
    /// and the key it tunes to (the project's, or its own with the override on).
    fn tune(&self, ch: Channel, slot: usize) -> Element<'_, Message> {
        use crate::ui::tune::{self as tune_ui, Which};
        let trace = self.studio.channel_track(ch).and_then(|t| self.meters.tunes.get(&t)).filter(|d| d.slot == slot).copied();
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
        // The card's inner width: the pane less its paddings and the card's.
        let (side, stacked) = tune_ui::layout(self.view.pane_w - 2.0 * theme::PANEL_PAD - 26.0);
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
            };
            let name = match which {
                Which::Pitch => "pitch",
                Which::Voice => "voice",
            };
            column![caption(name), self.pickable(tune_ui::view(p, side, move |i| mix(MixMsg::Tune(slot, which, i))))].spacing(3)
        };
        let pads: Element<'_, Message> = if stacked {
            column![pad(Which::Pitch), pad(Which::Voice)].spacing(6).into()
        } else {
            row![pad(Which::Pitch), pad(Which::Voice)].spacing(tune_ui::PAD_GAP).into()
        };
        // The note heard, and where it goes.
        let r = trace.map(|t| t.reading).unwrap_or_default();
        let mut heard = row![text(tune_ui::note_text(&r)).size(TEXT_SM).color(if r.input.is_some() { theme::TEXT } else { theme::TEXT_FAINT })]
            .spacing(6)
            .align_y(Alignment::Center);
        if r.input.is_some()
            && let Some(t) = tune_ui::target_text(&r)
        {
            heard = heard.push(text(format!("→ {t}")).size(TEXT_SM).color(theme::TEXT_DIM));
        }
        // The key: the project's (faint, "· project"), or its own choosers.
        let toggle = button(row![controls::led(own, theme::ACCENT, true), text("override").size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
            .padding([2, 4])
            .style(controls::toggle_style(own))
            .on_press(mix(MixMsg::TuneKey(slot, TuneKey::Override)));
        let note = crate::model::scales::NOTE_NAMES[usize::from(root % 12)].to_lowercase();
        let mut key = row![toggle].spacing(8).align_y(Alignment::Center);
        if own {
            let pop = |p: Popup| self.view.popup == Some(p);
            let root_menu = anchored(
                button(controls::with_caret(text(note).size(TEXT_SM).color(theme::TEXT), pop(Popup::TuneRoot)))
                    .padding([3, 6])
                    .style(theme::trigger(pop(Popup::TuneRoot)))
                    .on_press(Message::Toggle(Popup::TuneRoot)),
                pop(Popup::TuneRoot).then(|| menu::roots_menu(root, move |r| mix(MixMsg::TuneKey(slot, TuneKey::Root(r))))),
                Align::Start,
                Message::Dismiss,
            );
            let mode_menu = anchored(
                button(controls::with_caret(text(mode.clone()).size(TEXT_SM).color(theme::TEXT), pop(Popup::TuneMode)))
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
                .push(text(format!("{note} {mode}")).size(TEXT_SM).color(theme::TEXT_FAINT))
                .push(text("· project").size(theme::CAPTION).color(theme::TEXT_FAINT));
        }
        column![pads, heard, key].spacing(6).into()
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
                    Some(info) if info.id == SPACE_INFO.id => self.space(ch, 0),
                    Some(info) if info.id == DUB_INFO.id => self.dub(ch, 0),
                    Some(info) if info.id == DUCK_INFO.id => self.duck(ch, 0),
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

/// A strip's play/stop: an icon button's round shape with a hairline; armed, it glows in the
/// accent with the pending pulse (`glow`).
fn play_stop_style(armed: bool, glow: f32) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let edge = if armed {
            theme::fade(theme::ACCENT, 0.4 + 0.5 * glow)
        } else if hot {
            theme::white(90)
        } else {
            theme::LINE_STRONG
        };
        button::Style {
            background: hot.then_some(iced::Background::Color(theme::white(14))),
            text_color: theme::TEXT,
            border: iced::Border { color: edge, width: 1.0, radius: 999.0.into() },
            shadow: if armed {
                iced::Shadow { color: theme::fade(theme::ACCENT, 0.5 * glow), offset: iced::Vector::ZERO, blur_radius: 6.0 }
            } else {
                iced::Shadow::default()
            },
            snap: true,
        }
    }
}

/// A strip's tab pill: outlined in the track's colour, filled (and glowing) when inspected.
fn pill_style(on: bool, color: Color) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = if on { Some(iced::Background::Color(color)) } else { hot.then_some(iced::Background::Color(theme::fade(color, 0.18))) };
        button::Style {
            background: fill,
            text_color: theme::TEXT,
            border: iced::Border { color: theme::fade(color, if on || hot { 1.0 } else { 0.55 }), width: 1.0, radius: 999.0.into() },
            shadow: if on {
                iced::Shadow { color: theme::fade(color, 0.6), offset: iced::Vector::ZERO, blur_radius: 6.0 }
            } else {
                iced::Shadow::default()
            },
            snap: true,
        }
    }
}

/// The main output's tab, the word "main": bright when inspected, dim when not.
fn main_tab_style(on: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: hot.then_some(iced::Background::Color(theme::white(14))),
            text_color: if on {
                theme::TEXT
            } else if hot {
                theme::TEXT_DIM
            } else {
                theme::TEXT_FAINT
            },
            border: iced::Border { color: if on { theme::fade(theme::MAIN, 0.6) } else { Color::TRANSPARENT }, width: 1.0, radius: 999.0.into() },
            shadow: iced::Shadow::default(),
            snap: true,
        }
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
        // Mute and solo stacked (2 × 15 + 2), the pan (12), the fader (124), the dot with its
        // underline (18), 4 between each: 198.
        assert!(strip_height() <= 198.0, "{}", strip_height());
    }
}
