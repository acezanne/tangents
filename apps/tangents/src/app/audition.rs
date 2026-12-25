//! Auditioning: a note drawn, moved or clicked on the keys sounds briefly. The notes go to the
//! player as live MIDI (its `MidiFeed`), on the channel that reaches the track
//! (`Studio::audition_channel`); each one's note-off
//! is sent by the upkeep tick once its time is up. Both tracks monitor their input (see
//! `Studio::new`), so this works stopped or playing.
//!
//! The same feed carries the machine's MIDI devices: [`Audition`] owns the engine's
//! `MidiInputs`, which open every input port the settings leave on (`midi_inputs_off`) and
//! follow devices being plugged in and removed ([`Audition::rescan`]). Auditions come in on a
//! port of the app's own, which counts as open with or without a device, so the player plays
//! live MIDI either way. Which track a device plays on is the app's choice too
//! (`LiveTargets::set_devices`, see `roll_tracks`), not the tracks' input routes. The
//! controllers read the same connections through a tap (`controls::midi_in::tap`). Tests and
//! the modes without a store open no device: their inputs list only the app's port, and a test
//! plugs stand-in devices in ([`Audition::stand_in_devices`]).

use soundcraft_playback::Player;
use soundcraft_playback::midi::{MidiFeed, MidiInputs};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The keys held down on every input right now, for the piano roll's live note display: the
/// devices' (heard through the feed's tap, on their threads) and the app's own (the computer
/// keyboard, auditions). `(port, channel 0..16, pitch)`.
#[derive(Default)]
pub struct Held {
    keys: Mutex<Vec<(u8, u8, u8)>>,
    /// The latest notes struck on every input, newest last: (port, channel, pitch, velocity,
    /// when), for the drum pads' hit marks (see `pad_glow`).
    strikes: Mutex<Vec<Strike>>,
}

/// A note struck: (port, channel 0..16, pitch, velocity, when).
pub type Strike = (u8, u8, u8, u8, Instant);

/// Most keys kept; past that a new one is not shown.
const MAX_HELD: usize = 128;
/// Most strikes kept (the oldest go first).
const MAX_STRIKES: usize = 64;

impl Held {
    /// A message from `port`.
    pub fn hear(&self, port: u8, bytes: &[u8]) {
        let (Some(&status), Some(&d1)) = (bytes.first(), bytes.get(1)) else { return };
        let d2 = bytes.get(2).copied().unwrap_or(0);
        let (kind, ch, key) = (status & 0xF0, status & 0x0F, d1 & 0x7F);
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        match kind {
            0x90 if d2 > 0 => {
                if !keys.contains(&(port, ch, key)) && keys.len() < MAX_HELD {
                    keys.push((port, ch, key));
                }
                let mut strikes = self.strikes.lock().unwrap_or_else(PoisonError::into_inner);
                if strikes.len() >= MAX_STRIKES {
                    strikes.remove(0);
                }
                strikes.push((port, ch, key, d2 & 0x7f, Instant::now()));
            }
            0x80 | 0x90 => keys.retain(|k| *k != (port, ch, key)),
            // All Sound Off, All Notes Off.
            0xB0 if d1 == 120 || d1 == 123 => keys.retain(|k| (k.0, k.1) != (port, ch)),
            _ => {}
        }
    }

    /// The pitches held where `from(port, channel)` says yes, low to high, each once.
    pub fn pitches(&self, from: impl Fn(u8, u8) -> bool) -> Vec<u8> {
        let keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        let mut p: Vec<u8> = keys.iter().filter(|k| from(k.0, k.1)).map(|k| k.2).collect();
        p.sort_unstable();
        p.dedup();
        p
    }

    /// The notes struck within `within` of `now` where `from(port, channel)` says yes: (pitch,
    /// velocity, how long ago).
    pub fn struck(&self, now: Instant, within: Duration, from: impl Fn(u8, u8) -> bool) -> Vec<(u8, u8, Duration)> {
        let strikes = self.strikes.lock().unwrap_or_else(PoisonError::into_inner);
        strikes
            .iter()
            .filter(|s| from(s.0, s.1))
            .filter_map(|s| {
                let age = now.saturating_duration_since(s.4);
                (age < within).then_some((s.2, s.3, age))
            })
            .collect()
    }

    /// When the newest note was struck, on any input.
    pub fn last_strike(&self) -> Option<Instant> {
        self.strikes.lock().unwrap_or_else(PoisonError::into_inner).last().map(|s| s.4)
    }

    /// The newest note struck where `from(port, channel)` says yes: when, and its velocity.
    pub fn last_strike_on(&self, from: impl Fn(u8, u8) -> bool) -> Option<(Instant, u8)> {
        self.last_note_on(from).map(|(when, _, velocity)| (when, velocity))
    }

    /// The same, with which note it was: when, the note, its velocity.
    pub fn last_note_on(&self, from: impl Fn(u8, u8) -> bool) -> Option<(Instant, u8, u8)> {
        self.strikes.lock().unwrap_or_else(PoisonError::into_inner).iter().rev().find(|s| from(s.0, s.1)).map(|s| (s.4, s.2, s.3))
    }

    /// A port went away: what it held is let go.
    pub fn forget(&self, keep: impl Fn(u8) -> bool) {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner).retain(|k| keep(k.0));
    }
}

/// How long an audition sounds.
pub const LENGTH: Duration = Duration::from_millis(220);
/// The stand-in input port auditions come from.
pub const PORT_NAME: &str = crate::studio::AUDITION_PORT;

pub struct Audition {
    /// The engine's inputs: the devices and the app's port.
    inputs: MidiInputs,
    /// When the devices were last looked at.
    scanned: Option<Instant>,
    feed: Arc<MidiFeed>,
    port: u8,
    /// (when, channel 1-based, pitch) of notes still to end.
    offs: Vec<(Instant, u8, u8)>,
    /// The keys held on every input (see [`Held`]).
    held: Arc<Held>,
}

fn status(kind: u8, channel: u8) -> u8 {
    kind | (channel.clamp(1, 16) - 1)
}

impl Audition {
    /// `devices`: open the machine's MIDI inputs but the ones named (None: no device).
    pub fn new(player: &Player, devices: Option<Vec<String>>) -> Audition {
        let mut inputs = match devices {
            Some(off) => MidiInputs::open(off),
            None => MidiInputs::with_port_names(Vec::new(), Vec::new()),
        };
        inputs.add_app_port(PORT_NAME);
        let feed = Arc::clone(inputs.feed());
        let port = feed.ports().assign(PORT_NAME);
        player.set_midi(Arc::clone(&feed));
        Audition { inputs, scanned: Some(Instant::now()), feed, port, offs: Vec::new(), held: Arc::new(Held::default()) }
    }

    /// The keys held on every input. The devices' come in through the feed's tap (see
    /// `Tangents::new`); the app's own port's through [`Self::send`].
    pub fn held(&self) -> &Arc<Held> {
        &self.held
    }

    /// A message on the app's own port.
    fn send(&self, bytes: &[u8]) {
        self.feed.receive(self.port, bytes);
        self.held.hear(self.port, bytes);
    }

    /// Sends on the app's own port from any thread (the phone's notes, see `remote::jam`).
    pub fn sender(&self) -> impl Fn(&[u8]) + Send + Sync + 'static {
        let (feed, port, held) = (Arc::clone(&self.feed), self.port, Arc::clone(&self.held));
        move |bytes| {
            feed.receive(port, bytes);
            held.hear(port, bytes);
        }
    }

    /// The app's own port (auditions, the computer keyboard) on the feed.
    pub fn port(&self) -> u8 {
        self.port
    }

    /// The feed the devices and the auditions come in on.
    pub fn feed(&self) -> &Arc<MidiFeed> {
        &self.feed
    }

    /// The devices connected now (enabled and open), by name.
    pub fn devices(&self) -> Vec<String> {
        self.inputs.ports().iter().filter(|p| p.open && p.name != PORT_NAME).map(|p| p.name.clone()).collect()
    }

    /// Messages input device `name` sent so far (an activity light; 0 when it is not open).
    pub fn activity(&self, name: &str) -> u32 {
        let feed = self.inputs.feed();
        (0..u8::MAX).find(|i| feed.ports().name(*i) == Some(name)).map_or(0, |i| feed.port_seen(i))
    }

    /// Every device there is, on or off, by name.
    pub fn all_devices(&self) -> Vec<String> {
        self.inputs.ports().iter().filter(|p| p.name != PORT_NAME).map(|p| p.name.clone()).collect()
    }

    /// Why there is no MIDI input, when the system's could not be opened.
    pub fn error(&self) -> Option<String> {
        self.inputs.error().map(str::to_string)
    }

    /// Switches a device on or off (the settings' list).
    pub fn set_enabled(&mut self, name: &str, on: bool) {
        self.inputs.set_enabled(name, on);
    }

    /// Looks at the devices again once `every` has gone by; true when the list changed. A
    /// device that went lets go of the notes it held (the engine does).
    pub fn rescan(&mut self, now: Instant, every: Duration) -> bool {
        if self.scanned.is_some_and(|t| now.duration_since(t) < every) {
            return false;
        }
        self.scanned = Some(now);
        self.inputs.rescan()
    }

    /// Tests: stand-in devices named `names` are plugged in (those before, not named, go).
    #[cfg(test)]
    pub fn stand_in_devices(&mut self, names: &[&str]) {
        self.inputs.set_port_names(names.iter().map(|n| (*n).to_string()).collect());
        self.inputs.rescan();
    }

    /// Plays `pitch` on `channel` for `length` (a note already sounding is restarted).
    pub fn play(&mut self, channel: u8, pitch: u8, velocity: u8, length: Duration) {
        if let Some(i) = self.offs.iter().position(|o| o.1 == channel && o.2 == pitch) {
            self.offs.swap_remove(i);
            self.send(&[status(0x80, channel), pitch & 0x7f, 0]);
        }
        self.send(&[status(0x90, channel), pitch & 0x7f, velocity.clamp(1, 127)]);
        self.offs.push((Instant::now() + length, channel, pitch));
    }

    /// Sends control change `cc` (value `value`) on `channel`: what the next note plays (the
    /// drum sampler's variation controller).
    pub fn control(&mut self, channel: u8, cc: u8, value: u8) {
        self.send(&[status(0xB0, channel), cc & 0x7f, value & 0x7f]);
    }

    /// A key of the computer keyboard goes down: the note sounds until [`Audition::key_up`].
    pub fn key_down(&mut self, channel: u8, pitch: u8, velocity: u8) {
        self.send(&[status(0x90, channel), pitch & 0x7f, velocity.clamp(1, 127)]);
    }

    /// The keys held to repeat, as the audio thread strikes them.
    pub fn repeat(&self) -> &soundcraft_playback::repeat::RepeatKeys {
        self.feed.repeat()
    }

    /// A key of the computer keyboard is held to repeat (see `note_repeat`); `sounds`: its note
    /// was struck already ([`Audition::key_down`]).
    pub fn key_repeat(&mut self, channel: u8, pitch: u8, velocity: u8, sounds: bool) {
        self.repeat().hold(self.port, channel.clamp(1, 16) - 1, pitch, velocity, sounds);
        self.held.hear(self.port, &[status(0x90, channel), pitch & 0x7f, velocity.clamp(1, 127)]);
    }

    /// A key let go, repeating or not. (The repeat first: its last strike is then before the
    /// note-off.)
    pub fn key_up(&mut self, channel: u8, pitch: u8) {
        self.repeat().let_go(channel.clamp(1, 16) - 1, pitch);
        self.send(&[status(0x80, channel), pitch & 0x7f, 0]);
    }

    /// Plays a note until [`Audition::release`] (keys held on the gutter).
    pub fn hold(&mut self, channel: u8, pitch: u8, velocity: u8) {
        self.play(channel, pitch, velocity, Duration::from_secs(8));
    }

    pub fn release(&mut self, channel: u8, pitch: u8) {
        if let Some(i) = self.offs.iter().position(|o| o.1 == channel && o.2 == pitch) {
            self.offs.swap_remove(i);
            self.send(&[status(0x80, channel), pitch & 0x7f, 0]);
        }
    }

    /// Ends the notes whose time is up; true while some are still sounding.
    pub fn tick(&mut self, now: Instant) -> bool {
        let (feed, port, held) = (&self.feed, self.port, &self.held);
        self.offs.retain(|&(at, ch, p)| {
            if at <= now {
                feed.receive(port, &[status(0x80, ch), p & 0x7f, 0]);
                held.hear(port, &[status(0x80, ch), p & 0x7f, 0]);
                false
            } else {
                true
            }
        });
        !self.offs.is_empty()
    }

    pub fn busy(&self) -> bool {
        !self.offs.is_empty()
    }
}
