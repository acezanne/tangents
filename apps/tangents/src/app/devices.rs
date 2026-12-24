//! The audio devices: which audio system (driver), output and input device, sample rate and
//! buffer size the app opens, chosen in the settings popup and kept per machine in the prefs.
//!
//! Every choice is optional (`None`: the system default), and anything that cannot be honoured
//! falls back to the default: an unplugged device is used again once it is back. Changing the
//! output side (system, output, rate, buffer) opens a new player in place of the old one and
//! hands it every shared table the old one had (see `Player::hand_over`); changing the input
//! reopens the take recorder only. A running take is cancelled and a session record ended first.
//!
//! **The device's rate** follows the open project by default ("device rate: follow project"):
//! each time the output opens (start, another device, a project at another rate, a settings
//! change) the device is asked for the project's rate where the audio system can set its clock
//! and the device offers the rate; else it runs at its current rate and the mix converts (see
//! `soundcraft_playback::devices::choose_rate`). The input asks for the output's rate when it is
//! the same device, else follows the rule by itself; the piano room's player asks for the rate
//! the main output runs at. One request per opening: a project's rate is asked for once (see
//! [`rate_due`]); a rate changed under the running output (another app) reopens it once
//! following the rule, and a second change soon after is left as it is (see
//! [`Tangents::rate_tick`]). Nothing is reopened while a take or a session record runs: it waits
//! for it to end. "leave as is" never asks for the project's rate (the "rate" chooser works as
//! before: a rate chosen there is asked for, else the device's current rate).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::state::Popup;
use crate::studio::Studio;
use crate::ui::{menu, theme};
use iced::widget::{Column, space, text};
use iced::{Element, Task};
use soundcraft_playback::devices::{AudioSystem, DeviceInfo, RateRule};
use soundcraft_playback::record::Recorder;
use soundcraft_playback::{AudioConfig, Player};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the devices are listed again while the settings popup is open.
const RESCAN: Duration = Duration::from_secs(2);

/// How often they are listed while a chosen output is missing or there is no output: it is
/// used again once it is back (see `Tangents::use_returned_devices`).
const MISSING_RESCAN: Duration = Duration::from_secs(5);

/// An output that stops again this soon after it was opened again is left alone: opening it
/// over and over would not help, and the user is told to choose a device.
pub const TROUBLE_CALM: Duration = Duration::from_secs(30);

/// What is done about an output that stopped (see [`recovery`]), and the words for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// The output is opened again (the default device where the chosen one is gone).
    Reopen(&'static str),
    Leave(&'static str),
}

/// What to do when the output stopped with `trouble`, the last time having been at `last`.
pub fn recovery(trouble: soundcraft_playback::OutputTrouble, last: Option<Instant>, now: Instant) -> Recovery {
    use soundcraft_playback::OutputTrouble as T;
    if last.is_some_and(|l| now.duration_since(l) < TROUBLE_CALM) {
        return Recovery::Leave("the audio output stopped again: choose a device in settings › audio");
    }
    match trouble {
        T::Bug => Recovery::Reopen("the audio engine stopped after an error and was started again"),
        T::Gone | T::Stalled => Recovery::Reopen("the audio device went away: the output was opened again"),
    }
}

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
    /// The device's rate follows the project (true) or is left as it is.
    FollowRate(bool),
    /// Back to the system defaults everywhere.
    Defaults,
}

/// A device listing running on its own thread (some systems probe every device).
type Scan = Arc<Mutex<Option<Vec<AudioSystem>>>>;

pub struct DeviceState {
    /// The choice (stored in the prefs).
    pub cfg: AudioConfig,
    /// "device rate: leave as is" (stored in the prefs; off: follow the project).
    pub rate_as_is: bool,
    /// The project rate the output was last opened for while following the project.
    pub asked: Option<u32>,
    /// The output's rate was changed under it while a take or session record ran: reopened
    /// when it ends.
    pub external: bool,
    /// When the output was last reopened after its rate was changed under it.
    pub external_at: Option<Instant>,
    /// When the output last stopped by itself (see [`recovery`]), and whether it was left
    /// stopped (nothing plays until a device is chosen or one comes back).
    pub lost_at: Option<Instant>,
    pub lost: bool,
    /// A chosen output or input came back while playing or recording: used once that ends.
    returned: (bool, bool),
    /// The systems and devices last listed (`None` until a listing is in).
    pub systems: Option<Vec<AudioSystem>>,
    /// The chooser whose list is open.
    pub open: Option<Field>,
    scan: Option<Scan>,
    scanned: Option<Instant>,
}

impl DeviceState {
    pub fn new(cfg: AudioConfig, rate_as_is: bool, asked: Option<u32>) -> DeviceState {
        DeviceState {
            cfg,
            rate_as_is,
            asked,
            external: false,
            external_at: None,
            lost_at: None,
            lost: false,
            returned: (false, false),
            systems: None,
            open: None,
            scan: None,
            scanned: None,
        }
    }

    /// A listing is on its way.
    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }
}

/// The rule the output opens by: the project's rate, or the device left as it is.
pub fn rate_rule(rate_as_is: bool, session_rate: u32) -> RateRule {
    if rate_as_is { RateRule::AsIs } else { RateRule::Follow(session_rate) }
}

/// Whether the output should open again for the project's rate: following the project, a device
/// open, running at another rate than the project's, and not opened for this project rate yet
/// (one request each: a device that would not take it is not asked again and again).
pub fn rate_due(rate_as_is: bool, silent: bool, device_rate: u32, session_rate: u32, asked: Option<u32>) -> bool {
    !rate_as_is && !silent && device_rate != session_rate && asked != Some(session_rate)
}

/// A rate changed under the running output this soon after the last such reopen is left as it
/// is: another app wants the device at its rate, and the two would take turns.
pub const EXTERNAL_CALM: Duration = Duration::from_secs(30);

/// The rule for a reopen after the output's rate was changed under it: as chosen, unless that
/// happened within [`EXTERNAL_CALM`] of the last such reopen (then the device is left as it is).
pub fn external_rule(rule: RateRule, last: Option<Instant>, now: Instant) -> RateRule {
    if last.is_some_and(|t| now.duration_since(t) < EXTERNAL_CALM) { RateRule::AsIs } else { rule }
}

/// "48 khz" when the device runs at the project's rate, "44.1 khz · converting from 48" when
/// the mix converts.
pub fn rate_text(running: u32, session_rate: u32) -> String {
    if running == session_rate || session_rate == 0 {
        khz(running)
    } else {
        format!("{} · converting from {}", khz(running), khz(session_rate).trim_end_matches(" khz"))
    }
}

/// Opens the player on `cfg` (never a device in tests: the silent clock).
pub(super) fn open_player(studio: &Studio, cfg: &AudioConfig, rate_as_is: bool) -> Player {
    let rule = rate_rule(rate_as_is, studio.engine.session().sample_rate.hz());
    open_player_by(studio, cfg, rule)
}

/// Opens the player on `cfg` by `rule` (never a device in tests: the silent clock).
fn open_player_by(studio: &Studio, cfg: &AudioConfig, rule: RateRule) -> Player {
    let session = studio.engine.session_arc();
    #[cfg(test)]
    if DRIVE_NEXT.with(|d| d.borrow().is_some()) {
        let (player, driver) = Player::driven(session);
        DRIVE_NEXT.with(|d| *d.borrow_mut() = Some(Some(driver)));
        return player;
    }
    if crate::isolation::offline() { Player::detached(session) } else { Player::with_rule(session, cfg, rule) }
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

/// Opens the take recorder on `cfg`'s system and input device by `rule`, at the rate `output`
/// runs at when it is the same device (never a device in tests: a detached recorder named after
/// the chosen input).
fn open_recorder(cfg: &AudioConfig, rate: u32, rule: RateRule, output: Option<(&str, u32)>) -> Result<Recorder, String> {
    if crate::isolation::offline() {
        let mut r = Recorder::detached(rate, 2);
        if let Some(name) = &cfg.input {
            r.device_name.clone_from(name);
        }
        return Ok(r);
    }
    Recorder::open_ruled(cfg, rule, output)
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
        // Not part of the device choice (see `Tangents::devices_msg`).
        AudioMsg::FollowRate(_) => return c,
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
        if let AudioMsg::FollowRate(follow) = m {
            return self.set_rate_as_is(!follow);
        }
        let cfg = choose(&self.devices.cfg, &m, self.devices.systems.as_deref().unwrap_or(&[]));
        self.apply_audio(cfg)
    }

    /// "device rate": leave the device's rate as it is, or follow the project; kept in the
    /// prefs, and the output (and input, if open) opens again by it.
    fn set_rate_as_is(&mut self, as_is: bool) -> Task<Message> {
        if self.devices.rate_as_is == as_is {
            return Task::none();
        }
        self.devices.rate_as_is = as_is;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.device_rate_as_is = as_is;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
        self.reopen_audio(true, true)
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
            self.reopen_output(None);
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
    fn reopen_output(&mut self, rule: Option<RateRule>) {
        let (at, playing) = (self.player.position(), self.player.is_playing());
        if playing {
            self.player.stop();
        }
        // Its plugin editors go with it; closed here, on the main thread, and their states kept.
        self.player.close_editors();
        self.poll_editor();
        let handed = self.player.handed_over();
        // The piano room's player is on the app's output too: it follows (closed first, so a
        // system with one driver a process has it free).
        let room = self.room_output_close();
        if one_driver_per_process(&self.devices.cfg) {
            let stand_in = Player::detached(self.studio.engine.session_arc());
            drop(super::scoped::Scoped::set_main(&mut self.player, stand_in));
        }
        let session_rate = self.studio.engine.session().sample_rate.hz();
        let rule = rule.unwrap_or_else(|| rate_rule(self.devices.rate_as_is, session_rate));
        if matches!(rule, RateRule::Follow(_)) {
            self.devices.asked = Some(session_rate);
        }
        let player = open_player_by(&self.studio, &self.devices.cfg, rule);
        player.hand_over(&handed);
        super::scoped::Scoped::set_main(&mut self.player, player);
        self.spectrum.set_scope(self.player.scope());
        self.player.locate(at);
        if playing {
            self.toggle_play();
        }
        self.room_output_open(room);
        self.devices.lost = false;
    }

    /// Opens the take recorder on the chosen input (once; it stays open until the choice
    /// changes).
    pub(super) fn open_recorder(&mut self) -> Result<Recorder, String> {
        let rate = self.studio.engine.session().sample_rate.hz();
        let output = (!self.player.silent).then_some((self.player.device_name.as_str(), self.player.device_rate));
        open_recorder(&self.devices.cfg, rate, rate_rule(self.devices.rate_as_is, rate), output)
    }

    /// Upkeep: list the devices while the settings popup is open or an output is missing, go
    /// back to a chosen device that was missing once it is there again (while nothing would be
    /// cut short), and open the output again when it stopped by itself.
    pub(super) fn devices_tick(&mut self) {
        let now = Instant::now();
        self.rate_tick(now);
        self.trouble_tick(now);
        self.returned_tick();
        if let Some(scan) = &self.devices.scan {
            let done = scan.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(list) = done {
                self.devices.scan = None;
                let before = self.devices.systems.replace(list);
                self.use_returned_devices(before.as_deref());
            }
        }
        if self.view.popup != Some(Popup::Settings) {
            self.devices.open = None;
            if !self.output_missing() {
                // The next opening lists the devices afresh.
                self.devices.scanned = None;
            } else if self.devices.scan.is_none()
                && self.devices.scanned.is_none_or(|s| s.elapsed() >= MISSING_RESCAN)
                && !one_driver_per_process(&self.devices.cfg)
            {
                self.scan_devices();
            }
            return;
        }
        // ASIO loads each driver to list it: once per opening of the popup, not every few seconds.
        let due = self.devices.scanned.is_none_or(|s| s.elapsed() >= RESCAN && !one_driver_per_process(&self.devices.cfg));
        if due && self.devices.scan.is_none() {
            self.scan_devices();
        }
    }

    /// Whether the output is not the one wanted: none at all, stopped and left, or the default
    /// standing in for a chosen device.
    fn output_missing(&self) -> bool {
        let stand_in = self.devices.cfg.output.as_deref().is_some_and(|want| want != self.player.device_name);
        self.player.silent || self.devices.lost || stand_in
    }

    /// Upkeep: an output that stopped by itself (its device unplugged or switched off, a stream
    /// that no longer asks for audio, a bug in a block) is opened again, once; the default
    /// device stands in for a chosen one that is gone.
    fn trouble_tick(&mut self, now: Instant) {
        // A rate changed under the output is `rate_tick`'s, which waits for a take to end.
        if self.devices.external {
            return;
        }
        if let Some(trouble) = self.player.trouble() {
            self.output_stopped(trouble, now);
        }
    }

    /// The output stopped with `trouble`: see [`recovery`]. Said in the status line and the log.
    pub(super) fn output_stopped(&mut self, trouble: soundcraft_playback::OutputTrouble, now: Instant) {
        let action = recovery(trouble, self.devices.lost_at, now);
        self.devices.lost_at = Some(now);
        let words = match action {
            Recovery::Reopen(words) => {
                let _ = self.reopen_audio(true, true);
                words
            }
            Recovery::Leave(words) => {
                self.devices.lost = true;
                words
            }
        };
        log::warn!("audio output: {trouble:?}: {words}");
        self.status = Some((words.to_string(), now));
    }

    /// Whether a reopen would cut something short now.
    fn reopen_would_cut(&self) -> bool {
        self.player.is_playing() || self.rec.take.is_some() || self.sess.live.is_some()
    }

    /// Upkeep: a device that came back while playing or recording is used once that ends.
    fn returned_tick(&mut self) {
        let (output, input) = self.devices.returned;
        if (output || input) && !self.reopen_would_cut() {
            self.devices.returned = (false, false);
            let _ = self.reopen_audio(output, input);
        }
    }

    /// Upkeep: the device's rate. A rate changed under the running output reopens it once by
    /// the rule (a second change within [`EXTERNAL_CALM`] leaves the device as it is); a project
    /// at another rate reopens it by the rule once (see [`rate_due`]). Never while a take or a
    /// session record runs: the reopen waits for it to end.
    pub(super) fn rate_tick(&mut self, now: Instant) {
        if self.player.take_invalidated() {
            self.devices.external = true;
        }
        if self.rec.take.is_some() || self.sess.live.as_ref().is_some_and(super::sessions::Live::recording) {
            return;
        }
        let session_rate = self.studio.engine.session().sample_rate.hz();
        if std::mem::take(&mut self.devices.external) {
            let rule = external_rule(rate_rule(self.devices.rate_as_is, session_rate), self.devices.external_at, now);
            self.devices.external_at = Some(now);
            log::info!("the audio device's rate changed under the output: reopening ({rule:?})");
            self.reopen_audio_by(rule);
        } else if rate_due(self.devices.rate_as_is, self.player.silent, self.player.device_rate, session_rate, self.devices.asked) {
            let _ = self.reopen_audio(true, true);
        }
    }

    /// [`Tangents::reopen_audio`] of the output and input, the output by `rule`.
    fn reopen_audio_by(&mut self, rule: RateRule) {
        self.end_session(Some("the audio device changed"), false);
        self.reopen_output(Some(rule));
        if self.rec.recorder.is_some() {
            self.rec.recorder = None;
            if self.rec.open.is_some() {
                self.open_input();
            }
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
        let cfg = &self.devices.cfg;
        let has = |list: &[AudioSystem], want: &Option<String>, output: bool| {
            want.as_ref()
                .is_some_and(|w| system_of(cfg, list).is_some_and(|s| if output { &s.outputs } else { &s.inputs }.iter().any(|d| &d.name == w)))
        };
        let listed = |want: &Option<String>, output: bool| has(systems, want, output) && !before.is_some_and(|b| has(b, want, output));
        let output = listed(&cfg.output, true) && cfg.output.as_deref() != Some(self.player.device_name.as_str());
        let input = listed(&cfg.input, false) && self.rec.recorder.as_ref().is_some_and(|r| cfg.input.as_deref() != Some(r.device_name.as_str()));
        // With no output at all (or one that stopped and was left): any output that appears.
        let any = |list: &[AudioSystem]| system_of(cfg, list).is_some_and(|s| !s.outputs.is_empty());
        let appeared = (self.player.silent || self.devices.lost) && any(systems) && !before.is_some_and(any);
        let output = output || appeared;
        if self.reopen_would_cut() {
            // Not now (see `returned_tick`).
            self.devices.returned = (self.devices.returned.0 || output, self.devices.returned.1 || input);
        } else if output || input {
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
            let session_rate = self.studio.engine.session().sample_rate.hz();
            let mut d = vec![rate_text(p.device_rate, session_rate)];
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
                let mut d = vec![format!("{} ch", r.channels), rate_text(r.sample_rate, self.studio.engine.session().sample_rate.hz())];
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

/// The note under "device rate".
pub const RATE_NOTE: &str = "follow project sets the device to the project's rate where it can:\nthat changes the device's rate for every app using it.";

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
        let chooser = |rows: &mut Vec<Element<'_, Message>>, field: Field, cap: &'static str, value: String, items: Vec<menu::Item>| {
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
            chooser(&mut rows, Field::System, "system", c.system.as_deref().map_or(DEFAULT.into(), str::to_lowercase), items);
        }
        let (outs, ins) = sys.map_or((&[][..], &[][..]), |s| (s.outputs.as_slice(), s.inputs.as_slice()));
        chooser(&mut rows, Field::Output, "output", c.output.as_deref().map_or(DEFAULT.into(), |n| short(n, 24)), named(&c.output, outs, AudioMsg::Output));
        chooser(&mut rows, Field::Input, "input", c.input.as_deref().map_or(DEFAULT.into(), |n| short(n, 24)), named(&c.input, ins, AudioMsg::Input));
        // The device's rate: follow the project, or leave it as it is (then the rate chooser
        // works: a rate chosen there, else the device's current one).
        let follow = !d.rate_as_is;
        let switch = crate::ui::controls::group_sm(
            [(true, "follow project"), (false, "leave as is")]
                .into_iter()
                .map(|(v, w)| (w.to_string(), follow == v, (follow != v).then_some(pick(AudioMsg::FollowRate(v)))))
                .collect(),
            sp::SMALL,
        );
        rows.push(sp::setting("device rate", switch));
        rows.push(sp::note(RATE_NOTE));
        let session_rate = self.studio.engine.session().sample_rate.hz();
        if follow {
            // The project's rate, dim: set by the project, not here.
            rows.push(sp::chooser_maybe("rate", khz(session_rate), false, None));
        } else {
            let mut items = vec![menu::item(DEFAULT, pick(AudioMsg::Rate(None)), c.sample_rate.is_none())];
            for r in rates(c, systems) {
                items.push(menu::item(khz(r), pick(AudioMsg::Rate(Some(r))), c.sample_rate == Some(r)));
            }
            chooser(&mut rows, Field::Rate, "rate", c.sample_rate.map_or(DEFAULT.into(), khz), items);
        }
        let rate = if follow { self.player.device_rate } else { c.sample_rate.unwrap_or(self.player.device_rate) };
        let mut items = vec![menu::item(DEFAULT, pick(AudioMsg::Buffer(None)), c.buffer_size.is_none())];
        for b in buffers(c, systems) {
            items.push(menu::item(format!("{b} frames · {:.1} ms", latency_ms(b, rate)), pick(AudioMsg::Buffer(Some(b))), c.buffer_size == Some(b)));
        }
        chooser(&mut rows, Field::Buffer, "buffer", c.buffer_size.map_or(DEFAULT.into(), |b| format!("{b} frames")), items);
        // The performance monitor: what the audio costs, track by track (see `watchdog`).
        let monitor = iced::widget::button(text("performance monitor").type_size(crate::ui::theme::TEXT_SM))
            .padding([4, 10])
            .style(crate::ui::theme::pill)
            .on_press(Message::Toggle(crate::state::Popup::Watchdog));
        rows.push(sp::setting("load", monitor));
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

    /// An output that stops by itself is opened again and the beat goes on; when it stops again
    /// right away it is left, said, and looked for.
    #[test]
    fn a_lost_output_is_opened_again_once_and_then_said() {
        use soundcraft_playback::OutputTrouble;
        let mut a = app();
        a.devices.systems = Some(systems());
        a.toggle_play();
        assert!(a.player.is_playing());
        let opened = Arc::clone(&a.player.scope());
        let start = Instant::now();
        a.output_stopped(OutputTrouble::Gone, start);
        assert!(!Arc::ptr_eq(&opened, &a.player.scope()), "a new player");
        assert!(a.player.is_playing(), "the transport goes on");
        assert!(!a.devices.lost);
        assert!(a.status.as_ref().is_some_and(|s| s.0.contains("went away")));
        // Again within the calm: left alone, and the gear's head says there is no output.
        let again = Arc::clone(&a.player.scope());
        a.output_stopped(OutputTrouble::Gone, start + TROUBLE_CALM / 2);
        assert!(Arc::ptr_eq(&again, &a.player.scope()));
        assert!(a.devices.lost && a.output_missing());
        assert_eq!(a.rig_alert(), Some("no output"));
        // Later the same trouble is worth another try.
        assert!(matches!(recovery(OutputTrouble::Stalled, Some(start), start + TROUBLE_CALM * 2), Recovery::Reopen(_)));
    }

    /// A device that comes back while playing is not switched to under the music, but is once
    /// the transport stops.
    #[test]
    fn a_device_that_returns_while_playing_is_used_after_the_stop() {
        let mut a = app();
        let mut without = systems();
        if let Some(s) = without.first_mut() {
            s.outputs.retain(|d| d.name != "Interface");
        }
        a.devices.systems = Some(without);
        let _ = a.update(Message::Devices(AudioMsg::Output(Some("Interface".into()))));
        a.toggle_play();
        let opened = Arc::clone(&a.player.scope());
        let before = a.devices.systems.replace(systems());
        a.use_returned_devices(before.as_deref());
        a.returned_tick();
        assert!(Arc::ptr_eq(&opened, &a.player.scope()), "not while playing");
        a.toggle_play();
        assert!(!a.player.is_playing());
        a.returned_tick();
        assert!(!Arc::ptr_eq(&opened, &a.player.scope()), "used once stopped");
        let now = Arc::clone(&a.player.scope());
        a.returned_tick();
        assert!(Arc::ptr_eq(&now, &a.player.scope()), "once");
    }

    /// The running rate as the settings and the connected gear say it.
    #[test]
    fn the_running_rate_says_when_the_mix_converts() {
        assert_eq!(rate_text(48_000, 48_000), "48 khz");
        assert_eq!(rate_text(44_100, 48_000), "44.1 khz · converting from 48");
        assert_eq!(rate_text(96_000, 44_100), "96 khz · converting from 44.1");
    }

    /// The output opens again for a project's rate once per project rate, only while following
    /// it, a device is open and the device runs at another rate.
    #[test]
    fn a_project_at_another_rate_is_asked_for_once() {
        assert!(rate_due(false, false, 44_100, 48_000, None));
        assert!(rate_due(false, false, 44_100, 48_000, Some(44_100)), "a project at another rate than the one asked for");
        assert!(!rate_due(false, false, 44_100, 48_000, Some(48_000)), "asked once: the device would not take it");
        assert!(!rate_due(false, false, 48_000, 48_000, None), "already there");
        assert!(!rate_due(true, false, 44_100, 48_000, None), "left as is");
        assert!(!rate_due(false, true, 44_100, 48_000, None), "no device: the silent clock");
        assert_eq!(rate_rule(false, 48_000), RateRule::Follow(48_000));
        assert_eq!(rate_rule(true, 48_000), RateRule::AsIs);
    }

    /// A rate changed under the output reopens it by the rule; again soon after, the device is
    /// left as it is (another app wants it at its rate: no taking turns).
    #[test]
    fn a_rate_changed_under_the_output_is_followed_once_not_fought() {
        let now = Instant::now();
        let follow = RateRule::Follow(48_000);
        assert_eq!(external_rule(follow, None, now), follow);
        assert_eq!(external_rule(follow, Some(now), now + Duration::from_secs(5)), RateRule::AsIs);
        assert_eq!(external_rule(follow, Some(now), now + EXTERNAL_CALM + Duration::from_secs(1)), follow);
    }

    /// "device rate" defaults to following the project, round-trips through the prefs, and an
    /// older file without it follows the project.
    #[test]
    fn the_device_rate_switch_round_trips_through_the_prefs() {
        assert!(!crate::model::project::Prefs::default().device_rate_as_is);
        let p = crate::model::project::Prefs { device_rate_as_is: true, ..crate::model::project::Prefs::default() };
        let text = serde_json::to_string(&p).unwrap();
        assert!(text.contains("device_rate_as_is"));
        let back: crate::model::project::Prefs = serde_json::from_str(&text).unwrap();
        assert!(back.device_rate_as_is);
        assert!(!serde_json::to_string(&crate::model::project::Prefs::default()).unwrap().contains("device_rate"), "the default is left out");
        let old: crate::model::project::Prefs = serde_json::from_str(r#"{"spectrum": true}"#).unwrap();
        assert!(!old.device_rate_as_is);
    }

    /// The switch in the settings: kept in the prefs, the output opened again, the device
    /// choice untouched; the same choice again changes nothing.
    #[test]
    fn the_switch_reopens_the_output_and_is_kept() {
        let (mut a, _dir) = crate::app::sessions::tests::stored_app();
        assert!(!a.devices.rate_as_is);
        let opened = Arc::clone(&a.player.scope());
        let _ = a.update(Message::Devices(AudioMsg::FollowRate(false)));
        assert!(a.devices.rate_as_is);
        assert!(a.projects.store.as_ref().is_some_and(|s| s.prefs().device_rate_as_is));
        assert!(!Arc::ptr_eq(&opened, &a.player.scope()), "reopened");
        assert_eq!(a.devices.cfg, AudioConfig::default());
        let now = Arc::clone(&a.player.scope());
        let _ = a.update(Message::Devices(AudioMsg::FollowRate(false)));
        assert!(Arc::ptr_eq(&now, &a.player.scope()));
        let _ = a.update(Message::Devices(AudioMsg::FollowRate(true)));
        assert!(!a.devices.rate_as_is);
        assert!(a.projects.store.as_ref().is_some_and(|s| !s.prefs().device_rate_as_is));
    }

    /// A silent clock (no device: tests, `--smoke`) is never reopened for the project's rate.
    #[test]
    fn a_silent_output_is_never_reopened_for_the_rate() {
        let mut a = app();
        let opened = Arc::clone(&a.player.scope());
        a.rate_tick(Instant::now());
        assert!(Arc::ptr_eq(&opened, &a.player.scope()));
    }

    #[test]
    fn latency_and_rates_read_plainly() {
        assert!((latency_ms(256, 48_000) - 5.333).abs() < 0.01);
        assert_eq!(khz(44_100), "44.1 khz");
        assert_eq!(khz(48_000), "48 khz");
    }
}
