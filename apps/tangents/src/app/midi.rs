//! MIDI out per track: an instrument or drum track sounds through its own instrument
//! ("internal", on by default), through a MIDI device ("midi out", off by default: an output port
//! and a channel 1–16), or both. Several tracks may share a port and a channel. A drum track
//! sends its pads' notes as General MIDI (a built-in kit with notes of its own is mapped).
//!
//! The settings are the track's (tangents.json, an undo step each). The output ports a track
//! may use are enabled app-wide in the settings popup (prefs.json); a track keeps a port that is
//! missing or disabled, shows it as unavailable and sends nothing until it is back.
//!
//! The player copies what each sending track's instrument is told into a ring
//! (`soundcraft_mix::MidiOut`); a sender thread (`soundcraft_playback::midi_out`) sends it on
//! time and ends what is sounding when playback stops, a track stops sending, or the app quits.
//! The sender and its ports are only opened once a track sends to an enabled port: tests and
//! `--smoke` never reach the system's MIDI. A track whose internal sound is off is silent in a
//! bounce too (a bounce is the internal sound only).

use super::Tangents;
use crate::model::settings::MidiSetting;
use soundcraft_engine::model::TrackId;
use soundcraft_mix::{MidiOut, OutFlags};
use soundcraft_playback::midi_out::{MidiSender, OutRoute, PortSink, Sink};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the port list is read again while the settings popup is open.
const RESCAN: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub enum MidiMsg {
    /// A track's own sound on or off; its MIDI out on or off.
    Internal(u64),
    Out(u64),
    /// A track's port: one of the enabled ones.
    Port(u64, String),
    /// A track's channel one up or down.
    Channel(u64, bool),
    /// An output port enabled or not (settings).
    Enable(String),
}

#[derive(Default)]
pub struct MidiState {
    /// The table the player shares.
    pub out: Arc<MidiOut>,
    pub sender: Option<MidiSender>,
    /// The enabled ports, shared with the sender's sink.
    enabled: Arc<Mutex<Vec<String>>>,
    /// The system's output ports as last read (None: not read yet), and when.
    pub ports: Option<Result<Vec<String>, String>>,
    scanned: Option<Instant>,
    was_playing: bool,
    /// For tests: a sink of their own instead of the system's ports.
    pub test_sink: Option<Box<dyn Fn() -> Box<dyn Sink>>>,
}

impl MidiState {
    pub fn enabled(&self) -> Vec<String> {
        self.enabled.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// `t`'s route, if it sends to a port that is enabled.
fn route(m: &MidiSetting, enabled: &[String], notes: Vec<(u8, u8)>) -> Option<OutRoute> {
    let port = m.port.as_ref().filter(|p| m.out && enabled.contains(p))?;
    Some(OutRoute { port: port.clone(), channel: m.channel.clamp(1, 16), notes, nrpn_null: m.nrpn_null })
}

impl Tangents {
    /// Track `t`'s MIDI setting.
    pub(super) fn midi_of(&self, t: TrackId) -> MidiSetting {
        self.settings_of(t).midi.unwrap_or_default()
    }

    /// The instrument and drum tracks: those with an instrument to tell.
    fn midi_tracks(&self) -> Vec<TrackId> {
        let mut all: Vec<TrackId> = self.studio.instruments().iter().map(|i| i.track).collect();
        all.extend(self.studio.drum_tracks().iter().map(|d| d.track));
        all
    }

    /// Hands the player, the sender and the bounce what the settings say (after a change, an
    /// undo, an open, a change of the enabled ports).
    pub(super) fn apply_midi(&mut self) {
        let tracks = self.midi_tracks();
        let enabled = self.midi.enabled();
        self.midi.out.retain(|t| tracks.contains(&t));
        let mut routes = HashMap::new();
        let mut silent = Vec::new();
        for t in &tracks {
            let m = self.midi_of(*t);
            // A built-in kit with notes of its own goes out as General MIDI.
            let mut notes = match self.studio.instrument(*t) {
                Some(id) if self.studio.is_drum_track(*t) => {
                    crate::model::drums::remap(crate::model::drums::map_for(&id), &crate::model::drums::GM_MAP)
                }
                _ => Vec::new(),
            };
            // The rows found among the device's own drum sounds go out on its notes (the
            // others as above).
            if let Some(own) = self.device_notes(*t) {
                notes.retain(|n| !own.iter().any(|o| o.0 == n.0));
                notes.extend(own);
            }
            let r = route(&m, &enabled, notes);
            let _ = self.midi.out.set(*t, Some(OutFlags { send: r.is_some(), internal: m.internal }));
            if !m.internal {
                silent.push(*t);
            }
            if let Some(r) = r {
                routes.insert(*t, r);
            }
        }
        self.studio.silent = silent;
        if self.midi.sender.is_none() && !routes.is_empty() {
            let sink: Box<dyn Sink> = match &self.midi.test_sink {
                Some(make) => make(),
                None => {
                    let sink = PortSink::new();
                    self.midi.enabled = sink.enabled();
                    *self.midi.enabled.lock().unwrap_or_else(PoisonError::into_inner) = enabled.clone();
                    Box::new(sink)
                }
            };
            self.midi.sender = Some(MidiSender::start(Arc::clone(&self.midi.out), sink));
        }
        if let Some(s) = &self.midi.sender {
            s.set_routes(routes);
        }
    }

    /// Every tick: notes left sounding end when playback stops; a port that failed says so; the
    /// port list is read again while the settings are open.
    pub(super) fn midi_tick(&mut self) {
        let playing = self.player.is_playing();
        if self.midi.was_playing
            && !playing
            && let Some(s) = &self.midi.sender
        {
            s.release_all();
        }
        if self.midi.was_playing && !playing {
            // The computer keyboard's notes end with the transport.
            self.release_computer_keys();
        }
        self.midi.was_playing = playing;
        // MIDI devices plugged in or removed.
        if self.audition.rescan(Instant::now(), crate::controls::thread::MIDI_SCAN) {
            self.ctl.status.midi_ports = self.audition.all_devices();
            self.ctl.status.midi_connected = self.audition.devices();
        }
        if let Some(e) = self.midi.sender.as_ref().and_then(MidiSender::take_trouble) {
            self.report(Err(format!("midi out: {e}")));
        }
        if self.view.popup == Some(crate::state::Popup::Settings) && self.midi.scanned.is_none_or(|s| s.elapsed() >= RESCAN) {
            self.scan_midi_ports();
        }
    }

    /// Reads the system's output ports (never in tests: they keep to their own sink).
    pub(super) fn scan_midi_ports(&mut self) {
        self.midi.scanned = Some(Instant::now());
        if crate::isolation::offline() || self.midi.test_sink.is_some() {
            return;
        }
        self.midi.ports = Some(soundcraft_playback::midi_out::output_ports());
    }

    /// Loads the enabled ports from the prefs (at start).
    pub(super) fn load_midi_prefs(&mut self) {
        let enabled = self.projects.store.as_ref().map(|s| s.prefs().midi_outputs).unwrap_or_default();
        *self.midi.enabled.lock().unwrap_or_else(PoisonError::into_inner) = enabled;
        self.apply_midi();
    }

    pub(super) fn midi_msg(&mut self, m: MidiMsg) {
        match m {
            MidiMsg::Internal(t) => self.midi_step(TrackId(t), "internal sound", |m| m.internal = !m.internal),
            MidiMsg::Out(t) => {
                let enabled = self.midi.enabled();
                self.midi_step(TrackId(t), "midi out", |m| {
                    m.out = !m.out;
                    // The first time: the first enabled port.
                    if m.out && m.port.is_none() {
                        m.port = enabled.first().cloned();
                    }
                });
            }
            MidiMsg::Port(t, port) => {
                self.view.popup = None;
                self.midi_step(TrackId(t), "midi port", |m| {
                    m.port = Some(port);
                    m.rig = None;
                });
            }
            MidiMsg::Channel(t, up) => self.midi_step(TrackId(t), "midi channel", |m| {
                m.channel = if up { (m.channel + 1).min(16) } else { m.channel.saturating_sub(1).max(1) };
            }),
            MidiMsg::Enable(port) => {
                let mut enabled = self.midi.enabled();
                if let Some(i) = enabled.iter().position(|p| *p == port) {
                    enabled.remove(i);
                } else {
                    enabled.push(port);
                }
                *self.midi.enabled.lock().unwrap_or_else(PoisonError::into_inner) = enabled.clone();
                if let Some(store) = &self.projects.store {
                    let mut prefs = store.prefs();
                    prefs.midi_outputs = enabled;
                    let r = store.write_prefs(&prefs);
                    self.report(r);
                }
                self.apply_midi();
            }
        }
    }

    /// One change of track `t`'s MIDI setting, an undo step of its own.
    pub(super) fn midi_step(&mut self, t: TrackId, what: &str, f: impl FnOnce(&mut MidiSetting)) {
        let mut s = self.settings_of(t);
        let mut m = s.midi.clone().unwrap_or_default();
        f(&mut m);
        s.midi = (m != MidiSetting::default()).then_some(m);
        if s == self.settings_of(t) {
            return;
        }
        let key = self.studio.gesture(what);
        let mark = self.new_mark();
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
        self.apply_midi();
    }

    /// Whether `port` is one a track can send to now: enabled, and there (as last read).
    pub(super) fn port_available(&self, port: &str) -> bool {
        self.midi.enabled().iter().any(|p| p == port)
            && self.midi.ports.as_ref().is_none_or(|r| r.as_ref().map_or(true, |l| l.iter().any(|p| p == port)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<(String, Vec<u8>)>>>);

    impl Sink for Log {
        fn send(&mut self, port: &str, bytes: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().push((port.to_string(), bytes.to_vec()));
            Ok(())
        }
    }

    fn app_with(log: &Log) -> Tangents {
        let mut a = crate::app::roll::tests_support::app();
        let l = log.clone();
        a.midi.test_sink = Some(Box::new(move || Box::new(l.clone())));
        a.midi_msg(MidiMsg::Enable("synth box".into()));
        a
    }

    #[test]
    fn toggles_are_independent_saved_and_undone() {
        let log = Log::default();
        let mut a = app_with(&log);
        let t = a.studio.synth;
        assert_eq!(a.midi_of(t), MidiSetting::default());
        assert!(a.midi.sender.is_none(), "nothing sends: no sender");
        a.midi_msg(MidiMsg::Out(t.0));
        let m = a.midi_of(t);
        assert!(m.out && m.internal && m.port.as_deref() == Some("synth box") && m.channel == 1);
        assert!(a.midi.out.flags(t).send && a.midi.sender.is_some());
        // Internal off: still sends, silent (and in a bounce).
        a.midi_msg(MidiMsg::Internal(t.0));
        assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: false });
        assert!(a.studio.silent.contains(&t));
        // Out off: internal stays off; nothing sent.
        a.midi_msg(MidiMsg::Out(t.0));
        assert_eq!(a.midi.out.flags(t), OutFlags { send: false, internal: false });
        // Each an undo step.
        let _ = a.update(Message::Undo);
        assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: false });
        let _ = a.update(Message::Undo);
        assert_eq!(a.midi.out.flags(t), OutFlags { send: true, internal: true });
        let _ = a.update(Message::Redo);
        assert!(!a.midi_of(t).internal);
        // Saved with the track's settings.
        let saved = serde_json::to_string(&a.projects.meta.tracks).unwrap();
        assert!(saved.contains("\"midi\"") && saved.contains("synth box"), "{saved}");
    }

    #[test]
    fn two_tracks_share_a_port_and_channel_and_a_disabled_port_stays_configured() {
        let log = Log::default();
        let mut a = app_with(&log);
        let (synth, drums) = (a.studio.synth, a.studio.drums);
        a.midi_msg(MidiMsg::Out(synth.0));
        a.midi_msg(MidiMsg::Out(drums.0));
        for _ in 0..9 {
            a.midi_msg(MidiMsg::Channel(drums.0, true));
        }
        assert_eq!(a.midi_of(drums).channel, 10);
        // Both on channel 10 of the same port.
        for _ in 0..9 {
            a.midi_msg(MidiMsg::Channel(synth.0, true));
        }
        assert!(a.midi.out.flags(synth).send && a.midi.out.flags(drums).send);
        // The port disabled: kept, shown as unavailable, nothing sent.
        a.midi_msg(MidiMsg::Enable("synth box".into()));
        assert_eq!(a.midi_of(drums).port.as_deref(), Some("synth box"));
        assert!(!a.port_available("synth box") && !a.midi.out.flags(drums).send);
        a.midi_msg(MidiMsg::Enable("synth box".into()));
        assert!(a.midi.out.flags(drums).send, "back when enabled again");
    }

    #[test]
    fn a_played_note_goes_out_on_the_tracks_channel_and_ends_at_stop() {
        let log = Log::default();
        let mut a = app_with(&log);
        let t = a.studio.synth;
        a.midi_msg(MidiMsg::Out(t.0));
        for _ in 0..3 {
            a.midi_msg(MidiMsg::Channel(t.0, true));
        }
        // What the audio thread would put in: a note heard now.
        let now = soundcraft_playback::clock::now_ns();
        a.midi.out.push(t, now, [0x90, 60, 100]);
        let until = Instant::now() + Duration::from_secs(2);
        while log.0.lock().unwrap().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(log.0.lock().unwrap().first().cloned(), Some(("synth box".to_string(), vec![0x93, 60, 100])));
        // Playback stopped: the note ends.
        a.midi.was_playing = true;
        a.midi_tick();
        let sent = log.0.lock().unwrap().clone();
        assert!(
            sent.contains(&("synth box".to_string(), vec![0x83, 60, 0])) && sent.contains(&("synth box".to_string(), vec![0xB3, 123, 0])),
            "{sent:?}"
        );
    }
}
