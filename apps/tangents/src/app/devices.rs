//! The audio devices: which audio system (driver), output and input device, sample rate and
//! buffer size the app opens, chosen in the settings popup and kept per machine in the prefs.
//!
//! Every choice is optional (`None`: the system default), and anything that cannot be honoured
//! falls back to the default: an unplugged device is used again once it is back. Changing the
//! output side (system, output, rate, buffer) opens a new player in place of the old one and
//! hands it every shared table the old one had (see `Player::hand_over`); changing the input
//! reopens the take recorder only. A running take is cancelled and a session record ended first.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::state::Popup;
use crate::studio::Studio;
use crate::ui::{menu, theme};
use iced::widget::{Column, space, text};
use iced::{Element, Task};
use soundcraft_playback::devices::{AudioSystem, DeviceInfo};
use soundcraft_playback::record::Recorder;
use soundcraft_playback::{AudioConfig, Player};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the devices are listed again while the settings popup is open.
const RESCAN: Duration = Duration::from_secs(2);

/// One chooser of the audio section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    System,
    Output,
    Input,
    Rate,
    Buffer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioMsg {
    /// Opens (or closes) a chooser's list.
    Open(Field),
    System(Option<String>),
    Output(Option<String>),
    Input(Option<String>),
    Rate(Option<u32>),
    Buffer(Option<u32>),
    /// Back to the system defaults everywhere.
    Defaults,
}

/// A device listing running on its own thread (some systems probe every device).
type Scan = Arc<Mutex<Option<Vec<AudioSystem>>>>;

pub struct DeviceState {
    /// The choice (stored in the prefs).
    pub cfg: AudioConfig,
    /// The systems and devices last listed (`None` until a listing is in).
    pub systems: Option<Vec<AudioSystem>>,
    /// The chooser whose list is open.
    pub open: Option<Field>,
    scan: Option<Scan>,
    scanned: Option<Instant>,
}

impl DeviceState {
    pub fn new(cfg: AudioConfig) -> DeviceState {
        DeviceState { cfg, systems: None, open: None, scan: None, scanned: None }
    }

    /// A listing is on its way.
    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }
}

/// Opens the player on `cfg` (never a device in tests: the silent clock).
pub(super) fn open_player(studio: &Studio, cfg: &AudioConfig) -> Player {
    let session = studio.engine.session_arc();
    #[cfg(test)]
    if DRIVE_NEXT.with(|d| d.borrow().is_some()) {
        let (player, driver) = Player::driven(session);
        DRIVE_NEXT.with(|d| *d.borrow_mut() = Some(Some(driver)));
        return player;
    }
    if crate::isolation::offline() { Player::detached(session) } else { Player::with_config(session, cfg) }
}

#[cfg(test)]
thread_local! {
    /// Tests: the next app made on this thread plays through a driven player (the test renders
    /// its device buffers); its driver waits here. `Some(None)`: asked for, not made yet.
    static DRIVE_NEXT: std::cell::RefCell<Option<Option<soundcraft_playback::Driver>>> = const { std::cell::RefCell::new(None) };
}

/// Tests: runs `make` (which makes an app) with a driven player, and hands back its driver.
#[cfg(test)]
pub(crate) fn driven<T>(make: impl FnOnce() -> T) -> (T, soundcraft_playback::Driver) {
    DRIVE_NEXT.with(|d| *d.borrow_mut() = Some(None));
    let made = make();
    let driver = DRIVE_NEXT.with(|d| d.borrow_mut().take()).flatten().expect("the app opened its player");
    (made, driver)
}

/// Opens the take recorder on `cfg`'s system and input device (never a device in tests: a
/// detached recorder named after the chosen input).
fn open_recorder(cfg: &AudioConfig, rate: u32) -> Result<Recorder, String> {
    if crate::isolation::offline() {
        let mut r = Recorder::detached(rate, 2);
        if let Some(name) = &cfg.input {
            r.device_name.clone_from(name);
        }
        return Ok(r);
    }
    Recorder::open_with(cfg)
}

/// Whether `cfg`'s audio system holds one driver per process (ASIO in cpal 0.18), so the open
/// device must close before another (or the same one again) can be found.
fn one_driver_per_process(cfg: &AudioConfig) -> bool {
    cfg.system.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("ASIO"))
}

/// The system `cfg` chooses among `systems`, else the default one.
pub fn system_of<'a>(cfg: &AudioConfig, systems: &'a [AudioSystem]) -> Option<&'a AudioSystem> {
    cfg.system
        .as_deref()
        .and_then(|want| systems.iter().find(|s| s.name.eq_ignore_ascii_case(want)))
        .or_else(|| systems.iter().find(|s| s.is_default))
        .or_else(|| systems.first())
}

/// The output (or input) device `cfg` chooses, else the system's default one.
pub fn device_of<'a>(cfg: &AudioConfig, systems: &'a [AudioSystem], output: bool) -> Option<&'a DeviceInfo> {
    let sys = system_of(cfg, systems)?;
    let (list, want) = if output { (&sys.outputs, cfg.output.as_deref()) } else { (&sys.inputs, cfg.input.as_deref()) };
    want.and_then(|w| list.iter().find(|d| d.name == w)).or_else(|| list.iter().find(|d| d.is_default))
}

/// The rates to offer: those the chosen output device reports (none when it is unknown).
pub fn rates(cfg: &AudioConfig, systems: &[AudioSystem]) -> Vec<u32> {
    device_of(cfg, systems, true).map(|d| d.sample_rates.clone()).unwrap_or_default()
}

/// The buffer sizes to offer: those inside the chosen output device's range.
pub fn buffers(cfg: &AudioConfig, systems: &[AudioSystem]) -> Vec<u32> {
    device_of(cfg, systems, true).map(DeviceInfo::buffer_sizes).unwrap_or_default()
}

/// The choice after `msg`: another system starts from its default devices; a rate or buffer
/// size the newly chosen output device does not offer goes back to its default.
pub fn choose(cfg: &AudioConfig, msg: &AudioMsg, systems: &[AudioSystem]) -> AudioConfig {
    let mut c = cfg.clone();
    match msg {
        AudioMsg::Open(_) => return c,
        AudioMsg::Defaults => return AudioConfig::default(),
        AudioMsg::System(s) => {
            if c.system != *s {
                c = AudioConfig { system: s.clone(), sample_rate: c.sample_rate, buffer_size: c.buffer_size, ..AudioConfig::default() };
            }
        }
        AudioMsg::Output(o) => c.output.clone_from(o),
        AudioMsg::Input(i) => c.input.clone_from(i),
        AudioMsg::Rate(r) => c.sample_rate = *r,
        AudioMsg::Buffer(b) => c.buffer_size = *b,
    }
    if matches!(msg, AudioMsg::System(_) | AudioMsg::Output(_))
        && let Some(d) = device_of(&c, systems, true)
    {
        c.sample_rate = c.sample_rate.filter(|r| d.sample_rates.contains(r));
        c.buffer_size = c.buffer_size.filter(|b| d.buffer_sizes().contains(b));
    }
    c
}

/// Quiet notes on choices that are not in use now: a system or device that is not there (the
/// default is used meanwhile). Without a listing yet, the open output tells.
pub fn fallback_notes(cfg: &AudioConfig, systems: Option<&[AudioSystem]>, opened_output: Option<&str>) -> Vec<String> {
    let mut notes = Vec::new();
    let Some(systems) = systems else {
        if let Some(want) = &cfg.output
            && opened_output != Some(want.as_str())
        {
            notes.push(format!("{} not connected: using default", want.to_lowercase()));
        }
        return notes;
    };
    if let Some(want) = &cfg.system
        && !systems.iter().any(|s| s.name.eq_ignore_ascii_case(want))
    {
        notes.push(format!("{} not available: using default", want.to_lowercase()));
        return notes;
    }
    let Some(sys) = system_of(cfg, systems) else { return notes };
    for (want, list) in [(&cfg.output, &sys.outputs), (&cfg.input, &sys.inputs)] {
        if let Some(want) = want
            && !list.iter().any(|d| &d.name == want)
        {
            notes.push(format!("{} not connected: using default", want.to_lowercase()));
        }
    }
    notes
}

/// Milliseconds `frames` last at `rate`.
pub fn latency_ms(frames: u32, rate: u32) -> f64 {
    f64::from(frames) * 1000.0 / f64::from(rate.max(1))
}

/// "48 khz", "44.1 khz".
pub fn khz(rate: u32) -> String {
    let k = f64::from(rate) / 1000.0;
    if (k - k.round()).abs() < 0.05 { format!("{k:.0} khz") } else { format!("{k:.1} khz") }
}

impl Tangents {
    pub(super) fn devices_msg(&mut self, m: AudioMsg) -> Task<Message> {
        if let AudioMsg::Open(f) = m {
            self.devices.open = if self.devices.open == Some(f) { None } else { Some(f) };
            return Task::none();
        }
        self.devices.open = None;
        let cfg = choose(&self.devices.cfg, &m, self.devices.systems.as_deref().unwrap_or(&[]));
        self.apply_audio(cfg)
    }

    /// Uses `cfg` from now on and keeps it in the prefs: reopens the output (and the input, if
    /// it is open) when the output side changed, the input alone when only it changed.
    pub(super) fn apply_audio(&mut self, cfg: AudioConfig) -> Task<Message> {
        let old = std::mem::replace(&mut self.devices.cfg, cfg);
        if old == self.devices.cfg {
            return Task::none();
        }
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.audio = self.devices.cfg.clone();
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
        let c = &self.devices.cfg;
        let output = (&old.system, &old.output, old.sample_rate, old.buffer_size) != (&c.system, &c.output, c.sample_rate, c.buffer_size);
        let input = old.system != c.system || old.input != c.input || old.sample_rate != c.sample_rate || old.buffer_size != c.buffer_size;
        self.reopen_audio(output, input)
    }

    /// Opens the output and/or input on the current choice. A take is cancelled and a session
    /// record ended first; the transport goes on from where it was.
    pub(super) fn reopen_audio(&mut self, output: bool, input: bool) -> Task<Message> {
        if self.rec.take.is_some() {
            // Thrown away; the helper stays open on the new input.
            let open = self.rec.open;
            self.rec_lane_fail("the audio device changed: take cancelled");
            self.rec.open = open;
        }
        if output {
            self.end_session(Some("the audio device changed"), false);
        }
        if output {
            self.reopen_output();
        }
        if (output || input) && self.rec.recorder.is_some() {
            self.rec.recorder = None;
            if self.rec.open.is_some() {
                self.open_input();
            }
        }
        Task::none()
    }

    /// A new player on the current choice in place of the old one, with every table, feed and
    /// the click the old one had, and its plugins' latest states.
    fn reopen_output(&mut self) {
        let (at, playing) = (self.player.position(), self.player.is_playing());
        if playing {
            self.player.stop();
        }
        // Its plugin editors go with it; closed here, on the main thread, and their states kept.
        self.player.close_editors();
        self.poll_editor();
        let handed = self.player.handed_over();
        if one_driver_per_process(&self.devices.cfg) {
            let stand_in = Player::detached(self.studio.engine.session_arc());
            drop(std::mem::replace(&mut self.player, stand_in));
        }
        let player = open_player(&self.studio, &self.devices.cfg);
        player.hand_over(&handed);
        self.player = player;
        self.spectrum.set_scope(self.player.scope());
        self.player.locate(at);
        if playing {
            self.toggle_play();
        }
    }

    /// Opens the take recorder on the chosen input (once; it stays open until the choice
    /// changes).
    pub(super) fn open_recorder(&mut self) -> Result<Recorder, String> {
        open_recorder(&self.devices.cfg, self.studio.engine.session().sample_rate.hz())
    }

    /// Upkeep: list the devices while the settings popup is open, and go back to a chosen
    /// device that was missing once it is there again (while nothing would be cut short).
    pub(super) fn devices_tick(&mut self) {
        if let Some(scan) = &self.devices.scan {
            let done = scan.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(list) = done {
                self.devices.scan = None;
                let before = self.devices.systems.replace(list);
                self.use_returned_devices(before.as_deref());
            }
        }
        if self.view.popup != Some(Popup::Settings) {
            // The next opening lists the devices afresh.
            self.devices.open = None;
            self.devices.scanned = None;
            return;
        }
        // ASIO loads each driver to list it: once per opening of the popup, not every few seconds.
        let due = self.devices.scanned.is_none_or(|s| s.elapsed() >= RESCAN && !one_driver_per_process(&self.devices.cfg));
        if due && self.devices.scan.is_none() {
            self.scan_devices();
        }
    }

    /// Lists the systems and devices on a thread of its own (never in tests).
    pub(super) fn scan_devices(&mut self) {
        self.devices.scanned = Some(Instant::now());
        if crate::isolation::offline() {
            return;
        }
        let slot: Scan = Arc::default();
        let out = Arc::clone(&slot);
        let spawned = std::thread::Builder::new().name("tangents-devices".into()).spawn(move || {
            let list = soundcraft_playback::devices::audio_systems();
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(list);
        });
        if spawned.is_ok() {
            self.devices.scan = Some(slot);
        }
    }

    /// A chosen output or input that was missing is listed again (it was not in the `before`
    /// listing): use it, once, unless playing, taking or recording the session, which a reopen
    /// would cut short. A device listed but refusing to open is not tried again every scan.
    pub(super) fn use_returned_devices(&mut self, before: Option<&[AudioSystem]>) {
        let Some(systems) = &self.devices.systems else { return };
        if self.player.is_playing() || self.rec.take.is_some() || self.sess.live.is_some() {
            return;
        }
        let cfg = &self.devices.cfg;
        let has = |list: &[AudioSystem], want: &Option<String>, output: bool| {
            want.as_ref()
                .is_some_and(|w| system_of(cfg, list).is_some_and(|s| if output { &s.outputs } else { &s.inputs }.iter().any(|d| &d.name == w)))
        };
        let listed = |want: &Option<String>, output: bool| has(systems, want, output) && !before.is_some_and(|b| has(b, want, output));
        let output = listed(&cfg.output, true) && cfg.output.as_deref() != Some(self.player.device_name.as_str());
        let input = listed(&cfg.input, false) && self.rec.recorder.as_ref().is_some_and(|r| cfg.input.as_deref() != Some(r.device_name.as_str()));
        if output || input {
            let _ = self.reopen_audio(output, input);
        }
    }

    /// The lines saying what runs now: device, rate, buffer and latency, out and in.
    pub(super) fn audio_state_lines(&self) -> Vec<String> {
        let p = &self.player;
        let mut lines = Vec::new();
        if p.silent {
            lines.push("out  none (silent clock)".to_string());
        } else {
            lines.push(format!("out  {}", p.device_name.to_lowercase()));
            let mut d = vec![khz(p.device_rate)];
            match p.device_buffer_running.or(p.device_buffer) {
                Some(b) => d.push(format!("{b} frames · {:.1} ms", latency_ms(b, p.device_rate))),
                None => d.push("default buffer".into()),
            }
            if let Some(l) = p.reported_latency() {
                d.push(format!("reported {:.1} ms", l.as_secs_f64() * 1000.0));
            }
            lines.push(format!("      {}", d.join(" · ")));
        }
        match &self.rec.recorder {
            Some(r) => {
                lines.push(format!("in  {}", r.device_name.to_lowercase()));
                let mut d = vec![format!("{} ch", r.channels), khz(r.sample_rate)];
                if let Some(b) = r.device_buffer {
                    d.push(format!("{b} frames · {:.1} ms", latency_ms(b, r.sample_rate)));
                }
                if let Some(l) = r.reported_latency() {
                    d.push(format!("reported {:.1} ms", l.as_secs_f64() * 1000.0));
                }
                lines.push(format!("      {}", d.join(" · ")));
            }
            None => lines.push("in  opens when you first record".into()),
        }
        lines
    }
}

/// `s` lowercased, cut to `n` characters.
fn short(s: &str, n: usize) -> String {
    let s = s.to_lowercase();
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

const DEFAULT: &str = "system default";

use super::settings_panel as sp;

impl Tangents {
    /// The settings popup's audio section: a chooser each for the system (when there is more
    /// than one), output, input, rate and buffer; then what runs now, and quiet notes.
    pub(super) fn audio_section(&self) -> Element<'_, Message> {
        let d = &self.devices;
        let c = &d.cfg;
        let systems = d.systems.as_deref().unwrap_or(&[]);
        let sys = system_of(c, systems);
        let pick = |m: AudioMsg| Message::Devices(m);
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        let mut chooser = |field: Field, cap: &'static str, value: String, items: Vec<menu::Item>| {
            let open = d.open == Some(field);
            rows.push(sp::chooser(cap, value, open, pick(AudioMsg::Open(field))));
            if open {
                rows.push(sp::under_control(menu::list(items, Some(1), 240.0, 200.0)));
            }
        };
        let named = |want: &Option<String>, list: &[DeviceInfo], m: fn(Option<String>) -> AudioMsg| {
            let mut items = vec![menu::item(DEFAULT, pick(m(None)), want.is_none())];
            for dev in list {
                items.push(menu::item(short(&dev.name, 34), pick(m(Some(dev.name.clone()))), want.as_deref() == Some(dev.name.as_str())));
            }
            if let Some(w) = want
                && !list.iter().any(|dev| &dev.name == w)
            {
                items.push(menu::item(format!("{} · not connected", short(w, 24)), pick(m(Some(w.clone()))), true));
            }
            items
        };
        if systems.len() > 1 {
            let mut items = vec![menu::item(DEFAULT, pick(AudioMsg::System(None)), c.system.is_none())];
            for s in systems {
                let on = c.system.as_deref().is_some_and(|w| w.eq_ignore_ascii_case(&s.name));
                items.push(menu::item(s.name.to_lowercase(), pick(AudioMsg::System(Some(s.name.clone()))), on));
            }
            chooser(Field::System, "system", c.system.as_deref().map_or(DEFAULT.into(), str::to_lowercase), items);
        }
        let (outs, ins) = sys.map_or((&[][..], &[][..]), |s| (s.outputs.as_slice(), s.inputs.as_slice()));
        chooser(Field::Output, "output", c.output.as_deref().map_or(DEFAULT.into(), |n| short(n, 24)), named(&c.output, outs, AudioMsg::Output));
        chooser(Field::Input, "input", c.input.as_deref().map_or(DEFAULT.into(), |n| short(n, 24)), named(&c.input, ins, AudioMsg::Input));
        let mut items = vec![menu::item(DEFAULT, pick(AudioMsg::Rate(None)), c.sample_rate.is_none())];
        for r in rates(c, systems) {
            items.push(menu::item(khz(r), pick(AudioMsg::Rate(Some(r))), c.sample_rate == Some(r)));
        }
        chooser(Field::Rate, "rate", c.sample_rate.map_or(DEFAULT.into(), khz), items);
        let rate = c.sample_rate.unwrap_or(self.player.device_rate);
        let mut items = vec![menu::item(DEFAULT, pick(AudioMsg::Buffer(None)), c.buffer_size.is_none())];
        for b in buffers(c, systems) {
            items.push(menu::item(format!("{b} frames · {:.1} ms", latency_ms(b, rate)), pick(AudioMsg::Buffer(Some(b))), c.buffer_size == Some(b)));
        }
        chooser(Field::Buffer, "buffer", c.buffer_size.map_or(DEFAULT.into(), |b| format!("{b} frames")), items);
        let mut col = Column::with_children(rows).spacing(sp::ROW_GAP);
        if d.systems.is_none() {
            col = col.push(sp::note("looking for audio devices…"));
        }
        // What runs now, on the grid: "out" and "in" in the label column, their details under.
        let mut lines = Column::new().spacing(2);
        for s in self.audio_state_lines() {
            let (cap, rest) = match s.split_once("  ") {
                Some((cap, rest)) if !cap.trim().is_empty() => (cap.trim().to_string(), rest.trim().to_string()),
                _ => (String::new(), s.trim().to_string()),
            };
            lines = lines.push(sp::readout(cap, text(rest).type_size(sp::SMALL).color(theme::text_dim())));
        }
        col = col.push(space().height(2)).push(lines);
        let opened = (!self.player.silent).then_some(self.player.device_name.as_str());
        for n in fallback_notes(c, d.systems.as_deref(), opened) {
            col = col.push(sp::note(n));
        }
        if *c != AudioConfig::default() {
            col = col.push(sp::inset(crate::ui::controls::action_sm("use system defaults", Some(pick(AudioMsg::Defaults)), sp::SMALL)));
        }
        col.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;

    fn dev(name: &str, default: bool, rates: &[u32], buf: Option<(u32, u32)>) -> DeviceInfo {
        DeviceInfo {
            name: name.into(),
            is_default: default,
            max_channels: 2,
            sample_rates: rates.to_vec(),
            buffer_min: buf.map(|b| b.0),
            buffer_max: buf.map(|b| b.1),
        }
    }

    fn systems() -> Vec<AudioSystem> {
        vec![
            AudioSystem {
                name: "CoreAudio".into(),
                is_default: true,
                outputs: vec![
                    dev("Speakers", true, &[44_100, 48_000], Some((32, 1024))),
                    dev("Interface", false, &[48_000, 96_000], Some((64, 4096))),
                ],
                inputs: vec![dev("Mic", true, &[48_000], None), dev("Interface", false, &[48_000, 96_000], None)],
            },
            AudioSystem { name: "JACK".into(), is_default: false, outputs: vec![dev("system", true, &[48_000], None)], inputs: vec![] },
        ]
    }

    #[test]
    fn each_choice_makes_its_audio_config() {
        let s = systems();
        let base = AudioConfig::default();
        let out = choose(&base, &AudioMsg::Output(Some("Interface".into())), &s);
        assert_eq!(out, AudioConfig { output: Some("Interface".into()), ..AudioConfig::default() });
        let inp = choose(&out, &AudioMsg::Input(Some("Mic".into())), &s);
        assert_eq!(inp.input.as_deref(), Some("Mic"));
        let rate = choose(&inp, &AudioMsg::Rate(Some(96_000)), &s);
        assert_eq!(rate.sample_rate, Some(96_000));
        let buf = choose(&rate, &AudioMsg::Buffer(Some(2048)), &s);
        assert_eq!(buf.buffer_size, Some(2048));
        // Back to the speakers: 96 kHz and 2048 frames are not theirs, so both go to default.
        let back = choose(&buf, &AudioMsg::Output(None), &s);
        assert_eq!(back, AudioConfig { input: Some("Mic".into()), ..AudioConfig::default() });
        // Another system starts from its default devices, keeping a rate its default offers.
        let jack = choose(&AudioConfig { sample_rate: Some(48_000), ..inp.clone() }, &AudioMsg::System(Some("JACK".into())), &s);
        assert_eq!(jack, AudioConfig { system: Some("JACK".into()), sample_rate: Some(48_000), ..AudioConfig::default() });
        assert_eq!(choose(&buf, &AudioMsg::Defaults, &s), AudioConfig::default());
        assert_eq!(choose(&buf, &AudioMsg::Open(Field::Rate), &s), buf);
        // Only what the chosen output reports is offered.
        assert_eq!(rates(&out, &s), vec![48_000, 96_000]);
        assert_eq!(buffers(&base, &s), vec![32, 64, 128, 256, 512, 1024]);
        assert_eq!(buffers(&out, &s), vec![64, 128, 256, 512, 1024, 2048, 4096]);
    }

    #[test]
    fn a_missing_device_falls_back_quietly() {
        let s = systems();
        let cfg = AudioConfig { output: Some("USB Box".into()), input: Some("Mic".into()), ..AudioConfig::default() };
        assert_eq!(fallback_notes(&cfg, Some(&s), None), vec!["usb box not connected: using default".to_string()]);
        assert!(fallback_notes(&AudioConfig { output: Some("Interface".into()), ..cfg.clone() }, Some(&s), None).is_empty());
        let gone = AudioConfig { system: Some("ASIO".into()), ..AudioConfig::default() };
        assert_eq!(fallback_notes(&gone, Some(&s), None), vec!["asio not available: using default".to_string()]);
        // Before any listing, the open output tells.
        assert_eq!(fallback_notes(&cfg, None, Some("Speakers")).len(), 1);
        assert!(fallback_notes(&cfg, None, Some("USB Box")).is_empty());
    }

    #[test]
    fn the_choice_round_trips_through_the_prefs() {
        let p = crate::model::project::Prefs {
            audio: AudioConfig {
                system: Some("WASAPI".into()),
                output: Some("Out".into()),
                input: None,
                sample_rate: Some(48_000),
                buffer_size: Some(256),
            },
            ..crate::model::project::Prefs::default()
        };
        let text = serde_json::to_string(&p).unwrap();
        let back: crate::model::project::Prefs = serde_json::from_str(&text).unwrap();
        assert_eq!(back.audio, p.audio);
        // Defaults are left out of the file, and an older file without them reads as defaults.
        assert!(!serde_json::to_string(&crate::model::project::Prefs::default()).unwrap().contains("audio"));
        let old: crate::model::project::Prefs = serde_json::from_str(r#"{"spectrum": true}"#).unwrap();
        assert_eq!(old.audio, AudioConfig::default());
    }

    fn same<T>(x: &Option<Arc<T>>, y: &Option<Arc<T>>) -> bool {
        matches!((x, y), (Some(x), Some(y)) if Arc::ptr_eq(x, y))
    }

    /// A new output keeps every shared table, feed and the click, the transport position, and
    /// the spectrum reads the new output.
    #[test]
    fn tables_survive_a_reopen() {
        let mut a = app();
        a.player.set_click(Some(true));
        let before = a.player.handed_over();
        assert!(before.swing.is_some() && before.session_tap.is_some() && before.pitch_maps.is_some() && before.midi.is_some());
        a.player.locate(1234);
        a.devices.systems = Some(systems());
        let _ = a.update(Message::Devices(AudioMsg::Output(Some("Interface".into()))));
        assert_eq!(a.devices.cfg.output.as_deref(), Some("Interface"));
        let after = a.player.handed_over();
        assert!(same(&before.note_mutes, &after.note_mutes));
        assert!(same(&before.swing, &after.swing));
        assert!(same(&before.live_targets, &after.live_targets));
        assert!(same(&before.midi_out, &after.midi_out));
        assert!(same(&before.free_run, &after.free_run));
        assert!(same(&before.grains, &after.grains));
        assert!(same(&before.pitch_maps, &after.pitch_maps));
        assert!(same(&before.session_tap, &after.session_tap));
        assert!(same(&before.midi, &after.midi));
        assert_eq!(after.click, Some(Some(true)));
        assert_eq!(a.player.position(), 1234);
        assert!(Arc::ptr_eq(&a.spectrum.scope(), &a.player.scope()));
        // The same choice again changes nothing.
        let _ = a.update(Message::Devices(AudioMsg::Output(Some("Interface".into()))));
        assert!(same(&after.swing, &a.player.handed_over().swing));
    }

    /// The take recorder opens on the chosen input, and a new choice reopens it.
    #[test]
    fn the_recorder_gets_the_input_choice() {
        let mut a = app();
        a.devices.systems = Some(systems());
        let _ = a.update(Message::Devices(AudioMsg::Input(Some("Interface".into()))));
        let t = a.studio.synth;
        let _ = a.update(crate::app::record::toggle(t.0));
        assert_eq!(a.rec.recorder.as_ref().map(|r| r.device_name.as_str()), Some("Interface"));
        let monitor = a.rec.recorder.as_ref().map(|r| Arc::clone(&r.monitor));
        let _ = a.update(Message::Devices(AudioMsg::Input(Some("Mic".into()))));
        assert_eq!(a.rec.recorder.as_ref().map(|r| r.device_name.as_str()), Some("Mic"));
        // The player hears the new input.
        let heard = a.player.handed_over().input;
        assert!(heard.is_some_and(|h| monitor.is_none_or(|m| !Arc::ptr_eq(&h, &m))));
    }

    /// A session being recorded ends and is kept, with the quiet message, when the output changes.
    #[test]
    fn a_session_ends_on_a_new_output() {
        let (mut a, _dir) = crate::app::sessions::tests::stored_app();
        let _ = a.update(Message::Sess(crate::app::sessions::SessMsg::Toggle));
        let _ = a.update(Message::TogglePlay);
        assert!(a.sess.live.as_ref().is_some_and(crate::app::sessions::Live::recording));
        a.devices.systems = Some(systems());
        let _ = a.update(Message::Devices(AudioMsg::Rate(Some(48_000))));
        assert!(a.sess.live.is_none());
        assert!(a.status.as_ref().is_some_and(|s| s.0.contains("the audio device changed")));
        assert_eq!(a.sess.listed.len(), 1, "kept");
    }

    /// A chosen output that is not there keeps its choice; when a listing shows it again it is
    /// opened, once.
    #[test]
    fn a_returning_device_is_used_again() {
        let mut a = app();
        let mut without = systems();
        if let Some(s) = without.first_mut() {
            s.outputs.retain(|d| d.name != "Interface");
        }
        a.devices.systems = Some(without.clone());
        let _ = a.update(Message::Devices(AudioMsg::Output(Some("Interface".into()))));
        assert_eq!(a.devices.cfg.output.as_deref(), Some("Interface"), "the choice is kept");
        let opened = Arc::clone(&a.player.scope());
        // Still missing: nothing happens.
        let before = a.devices.systems.replace(without);
        a.use_returned_devices(before.as_deref());
        assert!(Arc::ptr_eq(&opened, &a.player.scope()));
        // Back: a new player opens on it.
        let before = a.devices.systems.replace(systems());
        a.use_returned_devices(before.as_deref());
        assert!(!Arc::ptr_eq(&opened, &a.player.scope()));
        // Listed in both listings (it refused to open, say): not tried again.
        let now = Arc::clone(&a.player.scope());
        let before = a.devices.systems.replace(systems());
        a.use_returned_devices(before.as_deref());
        assert!(Arc::ptr_eq(&now, &a.player.scope()));
    }

    #[test]
    fn latency_and_rates_read_plainly() {
        assert!((latency_ms(256, 48_000) - 5.333).abs() < 0.01);
        assert_eq!(khz(44_100), "44.1 khz");
        assert_eq!(khz(48_000), "48 khz");
    }
}
