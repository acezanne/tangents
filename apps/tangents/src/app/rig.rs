//! "connected devices": the top of the mixer's panel, one quiet line per thing the app talks to,
//! each a click away from its settings.
//!
//! - audio: the output device, its rate, buffer and latency (and the input's, when open); the
//!   line turns the error tint for a few seconds after a dropout, and while there is no output.
//! - midi: a line per port (outputs, inputs, and the interfaces with devices of the user's that
//!   are not there: "not connected"), an in and an out light blinking on traffic. Under a port
//!   its devices (see `model::rig`): name (click to rename), channel, ×; "+ device" adds one
//!   from the device chooser (MIDI Guide, the user's, generic). A device is offered as a "midi
//!   out" destination ("minilogue xd on usb midi · ch 3": port, channel and parameters at once)
//!   and names its port in the MIDI input chooser.
//! - gamepads: each by name, a light on its inputs.
//! - browser (the phone link): off, or on with how many devices; a click turns it on or off.
//!
//! Folded, the section is one row of its lights. The lights are counters the senders, the input
//! connections and the controls thread bump (atomics, nothing allocated there), read each tick.

use crate::ui::theme::Typeset as _;
use super::device::generic_ref;
use super::{Message, Tangents};
use crate::device_data::DeviceRef;
use crate::model::rig::{Blink, PortDevice, Rig};
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, CAPTION};
use iced::widget::{Column, button, container, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_engine::model::TrackId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long the audio line keeps its error tint after a dropout.
const WARN: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub enum RigMsg {
    Fold,
    /// "+ device" on the port at this place of [`Tangents::rig_ports`]: its chooser.
    OpenAdd(usize),
    Add(usize, Option<DeviceRef>),
    Remove(String, String),
    /// A device's name: being edited (port, name), typed, done.
    Edit(String, String),
    Typed(String),
    Renamed,
    Channel(String, String, bool),
    /// Track `t` sends to device `name` on `port`.
    Use(u64, String, String),
    Settings,
    Browser,
}

/// A port as the section lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub name: String,
    pub input: bool,
    pub output: bool,
}

#[derive(Default)]
pub struct RigState {
    /// The devices on the interfaces (the prefs').
    pub rig: Rig,
    /// Folded to one row of lights (the default, see [`folded_by_default`]).
    pub folded: bool,
    /// Each port's in and out lights.
    lights: HashMap<String, (Blink, Blink)>,
    pads: Blink,
    /// Lit now (worked out in the tick).
    pub lit: HashMap<String, (bool, bool)>,
    pub pad_lit: bool,
    /// Dropouts seen, and until when the audio line is tinted.
    xruns: Option<u64>,
    warn_until: Option<Instant>,
    pub warn: bool,
    /// A device's name being edited: port, its name, the text.
    pub editing: Option<(String, String, String)>,
}

/// The audio line: device, rate, buffer and latency ("macbook speakers · 48 khz · 256 · 5.3 ms").
pub fn audio_text(name: &str, rate: u32, session_rate: u32, buffer: Option<u32>) -> [String; 3] {
    let head = format!("{} · {}", name.to_lowercase(), super::devices::khz(rate));
    // What `devices::rate_text` adds after the rate when the mix converts.
    let rated = super::devices::rate_text(rate, session_rate);
    let converting = rated.strip_prefix(super::devices::khz(rate).as_str()).unwrap_or_default().to_string();
    let tail = buffer.map_or(String::new(), |b| format!(" · {b} · {:.1} ms", super::devices::latency_ms(b, rate)));
    [head, converting, tail]
}

/// "connected" starts folded (the mixer is what the panel is for); a problem still shows in the
/// folded head (see [`Tangents::rig_alert`]).
pub fn folded_by_default() -> RigState {
    RigState { folded: true, ..RigState::default() }
}

impl Tangents {
    /// A problem the folded head still says, short: no output, or dropouts just now.
    pub(super) fn rig_alert(&self) -> Option<&'static str> {
        if self.player.silent {
            Some("no output")
        } else if self.rig.warn {
            Some("dropouts")
        } else {
            None
        }
    }

    /// Loads the devices on the interfaces and the fold from the prefs (at start).
    pub(super) fn load_rig_prefs(&mut self) {
        if let Some(s) = &self.projects.store {
            let p = s.prefs();
            self.rig.rig = p.rig;
            self.rig.folded = p.connected_folded.unwrap_or(true);
        }
    }

    fn save_rig(&mut self) {
        let Some(store) = &self.projects.store else { return };
        let mut prefs = store.prefs();
        prefs.rig = self.rig.rig.clone();
        // The default (folded) is not written: only an unfold by hand is kept as such.
        prefs.connected_folded = (!self.rig.folded || prefs.connected_folded.is_some()).then_some(self.rig.folded);
        let r = store.write_prefs(&prefs);
        self.report(r);
    }

    /// Every port: the outputs and inputs there are, and those with devices that are not there.
    pub(super) fn rig_ports(&self) -> Vec<Port> {
        let outs: Vec<String> = match &self.midi.ports {
            Some(Ok(l)) => l.clone(),
            _ => Vec::new(),
        };
        let ins = self.audition.devices();
        let mut names: Vec<String> = outs.iter().chain(ins.iter()).cloned().collect();
        names.extend(self.rig.rig.0.keys().cloned());
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names.into_iter().map(|n| Port { input: ins.contains(&n), output: outs.contains(&n), name: n }).collect()
    }

    /// Every tick: the lights follow their counters; the audio line its dropouts.
    pub(super) fn rig_tick(&mut self) {
        let now = Instant::now();
        let ports = self.rig_ports();
        let mut lit = HashMap::new();
        for p in &ports {
            let input = self.audition.activity(&p.name);
            let output = self.midi.sender.as_ref().map_or(0, |s| s.activity(&p.name));
            let l = self.rig.lights.entry(p.name.clone()).or_default();
            lit.insert(p.name.clone(), (l.0.feed(input, now), l.1.feed(output, now)));
        }
        self.rig.lit = lit;
        self.rig.pad_lit = self.rig.pads.feed(self.ctl.controls.pad_activity(), now);
        let xruns = self.player.health().xruns;
        if self.rig.xruns.is_some_and(|x| xruns > x) {
            self.rig.warn_until = Some(now + WARN);
        }
        self.rig.xruns = Some(xruns);
        self.rig.warn = self.player.silent || self.rig.warn_until.is_some_and(|u| now < u);
    }

    pub(super) fn rig_msg(&mut self, m: RigMsg) {
        match m {
            RigMsg::Fold => {
                self.rig.folded = !self.rig.folded;
                self.save_rig();
            }
            RigMsg::OpenAdd(i) => {
                self.scan_gear();
                self.gear.filter.clear();
                self.view.popup = if self.view.popup == Some(Popup::RigPort(i)) { None } else { Some(Popup::RigPort(i)) };
            }
            RigMsg::Add(i, device) => {
                self.view.popup = None;
                let Some(p) = self.rig_ports().into_iter().nth(i) else { return };
                let device = device.filter(|d| *d != generic_ref());
                self.rig.rig.add(&p.name, device);
                self.save_rig();
            }
            RigMsg::Remove(port, name) => {
                self.rig.rig.remove(&port, &name);
                self.save_rig();
            }
            RigMsg::Edit(port, name) => self.rig.editing = Some((port, name.clone(), name)),
            RigMsg::Typed(s) => {
                if let Some(e) = &mut self.rig.editing {
                    e.2 = s;
                }
            }
            RigMsg::Renamed => {
                let Some((port, from, to)) = self.rig.editing.take() else { return };
                if self.rig.rig.rename(&port, &from, &to) {
                    // The tracks that send to it follow the new name.
                    let to = to.trim().to_string();
                    for t in self.midi_tracks_all() {
                        let m = self.midi_of(t);
                        if m.port.as_deref() == Some(port.as_str()) && m.rig.as_deref() == Some(from.as_str()) {
                            self.midi_step(t, "device name", |m| m.rig = Some(to.clone()));
                        }
                    }
                    self.save_rig();
                }
            }
            RigMsg::Channel(port, name, up) => {
                self.rig.rig.step_channel(&port, &name, up);
                self.save_rig();
            }
            RigMsg::Use(t, port, name) => {
                self.view.popup = None;
                self.use_rig(TrackId(t), &port, &name);
            }
            RigMsg::Settings => self.view.popup = Some(Popup::Settings),
            RigMsg::Browser => {
                let _ = self.update(Message::Phone(super::phone::PhoneMsg::Toggle));
            }
        }
    }

    /// Track `t` sends to device `name` on `port`: the port, the device's channel and its
    /// parameters at once (one undo step).
    pub(super) fn use_rig(&mut self, t: TrackId, port: &str, name: &str) {
        let Some(d) = self.rig.rig.find(port, name).cloned() else { return };
        let device = d.device.clone().or_else(|| Some(generic_ref()));
        if let Some(id) = &device {
            self.want_device(id);
        }
        self.midi_step(t, "midi device", |m| {
            m.out = true;
            m.port = Some(port.to_string());
            if let Some(c) = d.channel {
                m.channel = c;
            }
            if m.device != device {
                m.values.clear();
                m.pinned.clear();
                m.via.clear();
            }
            m.device = device;
            m.rig = Some(d.name.clone());
        });
        self.refresh_lane();
    }

    /// What track `t`'s "midi out" says it sends to: its device on its port, or the port.
    pub(super) fn rig_destination(&self, t: TrackId) -> Option<(String, bool)> {
        let m = self.midi_of(t);
        let port = m.port.as_ref()?;
        let name = m.rig.as_ref()?;
        let there = self.port_available(port);
        Some(match self.rig.rig.find(port, name) {
            Some(d) if there => (format!("{} · {}", d.name, port.to_lowercase()), true),
            Some(d) => (format!("{} · not connected", d.name), false),
            None => (format!("{name} · not connected"), false),
        })
    }

    /// The named devices a "midi out" track can send to: (label, port, name), on the ports
    /// enabled for sending.
    pub(super) fn rig_destinations(&self) -> Vec<(String, String, String)> {
        let enabled = self.midi.enabled();
        let mut out = Vec::new();
        for (port, list) in &self.rig.rig.0 {
            for d in list {
                let there = enabled.contains(port);
                let label = if there {
                    format!("{} on {} · {}", d.name, port.to_lowercase(), d.channel_text())
                } else {
                    format!("{} · not connected", d.name)
                };
                out.push((label, port.clone(), d.name.clone()));
            }
        }
        out
    }

    // ---- view -----------------------------------------------------------------------------

    /// What the head's count says: the connected things the section lists, each once: the
    /// audio output while it plays (not the silent clock), each midi port with an input or an
    /// output there (a port kept but gone is not), each gamepad, each device on the browser link.
    pub(super) fn rig_count(&self, ports: &[Port]) -> usize {
        let audio = usize::from(!self.player.silent);
        let midi = ports.iter().filter(|p| p.input || p.output).count();
        let browser = self.phone.server.as_ref().map_or(0, |s| s.devices());
        audio + midi + self.ctl.status.pads.len() + browser
    }

    /// The section at the top of the mixer's panel.
    pub(super) fn connected_section(&self) -> Element<'_, Message> {
        let rig = |m: RigMsg| Message::Rig(m);
        let ports = self.rig_ports();
        let pads = &self.ctl.status.pads;
        let browser_on = self.phone.server.is_some();
        let chevron = if self.rig.folded { crate::ui::icons::Icon::ChevronRight } else { crate::ui::icons::Icon::ChevronDown };
        // Folded, a problem still shows beside the caption: a dot and a word in the error tint
        // (always there, empty when all is well, so the head keeps its shape).
        let alert = if self.rig.folded { self.rig_alert() } else { None };
        let dot = container(space()).width(controls::LED).height(controls::LED).style(move |_| iced::widget::container::Style {
            background: alert.map(|_| iced::Background::Color(theme::error())),
            border: iced::Border { radius: (controls::LED / 2.0).into(), ..Default::default() },
            ..Default::default()
        });
        let caption_row = row![
            crate::ui::icons::icon(chevron, 10.0, theme::text_faint()),
            caption("connected gear"),
            text(format!("({})", self.rig_count(&ports))).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None),
            row![dot, container(text(alert.unwrap_or("")).type_size(CAPTION).color(theme::error()).wrapping(text::Wrapping::None)).clip(true)]
                .spacing(4)
                .align_y(Alignment::Center)
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let mut head = row![button(caption_row).padding(0).style(theme::icon_button(false)).on_press(rig(RigMsg::Fold))]
        .spacing(8)
        .align_y(Alignment::Center);
        let audio_color = if self.rig.warn { theme::error() } else { theme::accent() };
        if self.rig.folded {
            // One row of lights: audio, each port's in and out, the gamepads, the browser.
            let mut lights = row![controls::led(!self.player.silent, audio_color, true)].spacing(5).align_y(Alignment::Center);
            for p in &ports {
                let (i, o) = self.rig.lit.get(&p.name).copied().unwrap_or_default();
                lights = lights.push(controls::led(i || o, theme::accent(), p.input || p.output));
            }
            lights = lights.push(controls::led(self.rig.pad_lit, theme::accent(), !pads.is_empty()));
            lights = lights.push(controls::led(browser_on, theme::accent(), true));
            head = head.push(space().width(Length::Fill)).push(lights);
            return head.into();
        }
        let mut col = Column::new().spacing(3).push(head);
        // Audio.
        let p = &self.player;
        // The device, its rate (and, faint, "converting from …" when the mix converts), buffer.
        let ([head, converting, tail], color) = if p.silent {
            (["no output: silent clock".to_string(), String::new(), String::new()], theme::error())
        } else {
            let [head, converting, tail] = audio_text(&p.device_name, p.device_rate, self.studio.engine.session().sample_rate.hz(), p.device_buffer_running.or(p.device_buffer));
            let tail = if self.rig.warn { format!("{tail} · dropouts") } else { tail };
            ([head, converting, tail], if self.rig.warn { theme::error() } else { theme::text_dim() })
        };
        let words = row![
            text(head).type_size(CAPTION).color(color).wrapping(text::Wrapping::None),
            text(converting).type_size(CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None),
            text(tail).type_size(CAPTION).color(color).wrapping(text::Wrapping::None)
        ];
        col = col.push(line("audio", quiet_button(words.into(), rig(RigMsg::Settings))));
        // MIDI: each port, its lights and its devices.
        if ports.is_empty() {
            col = col.push(line("midi", text("no midi devices").type_size(CAPTION).color(theme::text_faint()).into()));
        }
        for (i, port) in ports.iter().enumerate() {
            let (lit_in, lit_out) = self.rig.lit.get(&port.name).copied().unwrap_or_default();
            let there = port.input || port.output;
            let name = if there { port.name.to_lowercase() } else { format!("{} · not connected", port.name.to_lowercase()) };
            let lights = row![
                text("in").type_size(CAPTION - 1.5).color(theme::text_faint()),
                controls::led(lit_in, theme::accent(), port.input),
                text("out").type_size(CAPTION - 1.5).color(theme::text_faint()),
                controls::led(lit_out, theme::accent(), port.output)
            ]
            .spacing(3)
            .align_y(Alignment::Center);
            let open = self.view.popup == Some(Popup::RigPort(i));
            let add = button(text("+ device").type_size(CAPTION).color(theme::text_dim()))
                .padding([0, 4])
                .style(theme::icon_button(open))
                .on_press(rig(RigMsg::OpenAdd(i)));
            let chooser = open.then(|| self.device_list(None, false, move |to| Message::Rig(RigMsg::Add(i, to))));
            let add = anchored(add, chooser, Align::End, Message::Dismiss);
            let body = row![
                lights,
                container(quiet_button(
                    text(name).type_size(CAPTION).color(if there { theme::text_dim() } else { theme::text_faint() }).wrapping(text::Wrapping::None).into(),
                    rig(RigMsg::Settings)
                ))
                .width(Length::Fill)
                .clip(true),
                add
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            col = col.push(line(if i == 0 { "midi" } else { "" }, body.into()));
            for d in self.rig.rig.on(&port.name) {
                col = col.push(self.rig_device_line(&port.name, d));
            }
        }
        // Gamepads.
        if pads.is_empty() {
            col = col.push(line("gamepad", text("no gamepads").type_size(CAPTION).color(theme::text_faint()).into()));
        }
        for (i, pad) in pads.iter().enumerate() {
            let body = row![
                controls::led(self.rig.pad_lit, theme::accent(), true),
                quiet_button(text(pad.name.to_lowercase()).type_size(CAPTION).color(theme::text_dim()).into(), rig(RigMsg::Settings))
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            col = col.push(line(if i == 0 { "gamepad" } else { "" }, body.into()));
        }
        // The browser link.
        let n = self.phone.server.as_ref().map_or(0, |s| s.devices());
        let words = match (browser_on, n) {
            (false, _) => "off".to_string(),
            (true, 0) => "on · no devices yet".to_string(),
            (true, 1) => "on · 1 device".to_string(),
            (true, n) => format!("on · {n} devices"),
        };
        let body = row![
            controls::led(browser_on, theme::accent(), true),
            quiet_button(text(words).type_size(CAPTION).color(theme::text_dim()).into(), rig(RigMsg::Browser))
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        col = col.push(line("browser", body.into()));
        col.into()
    }

    /// A device under its port: its name (click to rename), its channel, ×.
    fn rig_device_line(&self, port: &str, d: &PortDevice) -> Element<'_, Message> {
        let rig = |m: RigMsg| Message::Rig(m);
        let (p, n) = (port.to_string(), d.name.clone());
        let editing = self.rig.editing.as_ref().filter(|e| e.0 == port && e.1 == d.name);
        let name: Element<'_, Message> = match editing {
            Some(e) => text_input("name", &e.2)
                .on_input(|s| Message::Rig(RigMsg::Typed(s)))
                .on_submit(rig(RigMsg::Renamed))
                .type_size(CAPTION)
                .padding([1, 4])
                .style(theme::field)
                .width(Length::Fill)
                .into(),
            None => container(quiet_button(
                text(d.name.clone()).type_size(CAPTION).color(theme::text()).wrapping(text::Wrapping::None).into(),
                rig(RigMsg::Edit(p.clone(), n.clone())),
            ))
            .width(Length::Fill)
            .clip(true)
            .into(),
        };
        let kind = d.device.as_ref().map_or_else(|| "generic".to_string(), |r| r.manufacturer.to_lowercase());
        let channel = controls::stepper(
            d.channel_text(),
            36.0,
            Some(rig(RigMsg::Channel(p.clone(), n.clone(), false))),
            Some(rig(RigMsg::Channel(p.clone(), n.clone(), true))),
        );
        let remove = button(text("×").type_size(CAPTION).color(theme::text_faint()))
            .padding([0, 4])
            .style(theme::icon_button(false))
            .on_press(rig(RigMsg::Remove(p, n)));
        row![space().width(LABEL_W + 12.0), name, text(kind).type_size(CAPTION - 1.0).color(theme::text_faint()), channel, remove]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
    }
}

/// A class's line: its label (or none, under the first), then what it says.
fn line<'a>(label: &'static str, body: Element<'a, Message>) -> Element<'a, Message> {
    row![container(text(label).type_size(CAPTION).color(theme::text_faint())).width(LABEL_W), body].spacing(4).align_y(Alignment::Center).into()
}

/// The class labels' column.
const LABEL_W: f32 = 50.0;

/// A line's words as a quiet button (no ground until hovered).
fn quiet_button(e: Element<'static, Message>, press: Message) -> Element<'static, Message> {
    button(e).padding(Padding { top: 0.0, right: 2.0, bottom: 0.0, left: 2.0 }).style(theme::icon_button(false)).on_press(press).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::midi::MidiMsg;

    #[test]
    fn connected_starts_folded_keeps_a_fold_by_hand_and_old_prefs_load() {
        use crate::model::project::{Prefs, Store};
        let root = crate::tempdir::TempDir::new("rig-fold");
        let store = || Store::new(root.to_path_buf());
        let boot = || Tangents::boot(Some(store()));
        assert!(Tangents::boot(None).rig.folded, "folded with no store");
        let mut a = boot();
        assert!(a.rig.folded, "folded when the prefs say nothing");
        a.rig_msg(RigMsg::Fold);
        assert!(!a.rig.folded);
        assert_eq!(store().prefs().connected_folded, Some(false), "an unfold by hand is kept");
        drop(a);
        let mut b = boot();
        assert!(!b.rig.folded, "and the next start has it open");
        b.rig_msg(RigMsg::Fold);
        assert_eq!(store().prefs().connected_folded, Some(true));
        // Old prefs: `true` (folded by hand) stays folded; nothing (never touched, or opened) folds.
        for (json, folded) in [("{\"connected_folded\": true}", true), ("{}", true), ("{\"connected_folded\": false}", false)] {
            let p: Prefs = serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"));
            assert_eq!(p.connected_folded.unwrap_or(true), folded, "{json}");
        }
        let text = serde_json::to_string(&Prefs::default()).unwrap_or_default();
        assert!(!text.contains("connected_folded"), "the default is not written: {text}");
    }

    #[test]
    fn folded_the_head_still_says_a_silent_output_or_dropouts() {
        let mut a = Tangents::boot(None);
        assert!(a.rig.folded);
        a.player.silent = true;
        assert_eq!(a.rig_alert(), Some("no output"));
        a.player.silent = false;
        a.rig.warn = false;
        assert_eq!(a.rig_alert(), None, "all well: nothing");
        a.rig.warn = true;
        assert_eq!(a.rig_alert(), Some("dropouts"));
        let _ = a.connected_section();
        a.rig.folded = false;
        let _ = a.connected_section();
    }

    #[test]
    fn the_heads_count_is_what_is_connected() {
        let mut a = Tangents::boot(None);
        a.player.silent = true;
        let ports = a.rig_ports();
        let midi = ports.iter().filter(|p| p.input || p.output).count();
        let base = midi + a.ctl.status.pads.len();
        assert_eq!(a.rig_count(&ports), base, "no output: the silent clock is not counted");
        a.player.silent = false;
        assert_eq!(a.rig_count(&ports), base + 1, "the audio output playing counts");
        // A port kept but gone counts nothing.
        let gone = vec![Port { name: "gone".into(), input: false, output: false }];
        assert_eq!(a.rig_count(&gone), 1 + a.ctl.status.pads.len());
    }

    #[test]
    fn the_audio_line_says_the_latency_from_the_rate_and_the_buffer() {
        let said = |t: [String; 3]| t.concat();
        assert_eq!(said(audio_text("MacBook Speakers", 48_000, 48_000, Some(256))), "macbook speakers · 48 khz · 256 · 5.3 ms");
        assert_eq!(said(audio_text("Interface", 44_100, 44_100, Some(64))), "interface · 44.1 khz · 64 · 1.5 ms");
        assert_eq!(said(audio_text("Interface", 96_000, 96_000, None)), "interface · 96 khz");
        // The mix converts: said after the rate, in its own (faint) words.
        let t = audio_text("MacBook Speakers", 44_100, 48_000, Some(256));
        assert_eq!(t[1], " · converting from 48");
        assert_eq!(said(t), "macbook speakers · 44.1 khz · converting from 48 · 256 · 5.8 ms");
    }

    #[test]
    fn a_track_sends_to_a_named_device_port_channel_and_parameters_at_once_and_says_when_it_is_gone() {
        let mut a = crate::app::roll::tests_support::app();
        a.midi.test_sink = Some(Box::new(|| Box::new(Nothing)));
        a.midi_msg(MidiMsg::Enable("usb midi".into()));
        let kit = DeviceRef { manufacturer: "Roland".into(), device: "TR-8S".into(), user: false };
        a.rig.rig.add("usb midi", Some(kit.clone()));
        for _ in 0..9 {
            a.rig.rig.step_channel("usb midi", "tr-8s", true);
        }
        let t = a.studio.drums;
        assert!(a.rig_destinations().iter().any(|d| d.0 == "tr-8s on usb midi · ch 10"));
        a.rig_msg(RigMsg::Use(t.0, "usb midi".into(), "tr-8s".into()));
        let m = a.midi_of(t);
        assert!(m.out && m.port.as_deref() == Some("usb midi") && m.channel == 10 && m.device == Some(kit) && m.rig.as_deref() == Some("tr-8s"));
        assert_eq!(a.rig_destination(t), Some(("tr-8s · usb midi".to_string(), true)));
        // One undo step.
        let _ = a.update(Message::Undo);
        assert!(!a.midi_of(t).out && a.midi_of(t).rig.is_none());
        let _ = a.update(Message::Redo);
        // Renamed: the track follows.
        a.rig_msg(RigMsg::Edit("usb midi".into(), "tr-8s".into()));
        a.rig_msg(RigMsg::Typed("drums".into()));
        a.rig_msg(RigMsg::Renamed);
        assert_eq!(a.midi_of(t).rig.as_deref(), Some("drums"));
        // The interface gone (disabled here): kept, and said so.
        a.midi_msg(MidiMsg::Enable("usb midi".into()));
        assert_eq!(a.rig_destination(t), Some(("drums · not connected".to_string(), false)));
        assert_eq!(a.midi_of(t).port.as_deref(), Some("usb midi"));
        // The device removed from the interface: still named, not connected.
        a.rig_msg(RigMsg::Remove("usb midi".into(), "drums".into()));
        assert_eq!(a.rig_destination(t), Some(("drums · not connected".to_string(), false)));
    }

    #[test]
    fn a_port_with_devices_is_listed_while_it_is_not_there() {
        let mut a = crate::app::roll::tests_support::app();
        a.rig.rig.add("gone box", None);
        let ports = a.rig_ports();
        let p = ports.iter().find(|p| p.name == "gone box").unwrap();
        assert!(!p.input && !p.output);
        // Added through its "+ device": on that port.
        let i = ports.iter().position(|p| p.name == "gone box").unwrap();
        a.rig_msg(RigMsg::Add(i, Some(generic_ref())));
        assert_eq!(a.rig.rig.on("gone box").iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["midi device", "midi device 2"]);
    }

    struct Nothing;
    impl soundcraft_playback::midi_out::Sink for Nothing {
        fn send(&mut self, _: &str, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
    }
}
