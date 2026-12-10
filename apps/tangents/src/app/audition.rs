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
use std::sync::Arc;
use std::time::{Duration, Instant};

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
        Audition { inputs, scanned: Some(Instant::now()), feed, port, offs: Vec::new() }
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
            self.feed.receive(self.port, &[status(0x80, channel), pitch & 0x7f, 0]);
        }
        self.feed.receive(self.port, &[status(0x90, channel), pitch & 0x7f, velocity.clamp(1, 127)]);
        self.offs.push((Instant::now() + length, channel, pitch));
    }

    /// Sends control change `cc` (value `value`) on `channel`: what the next note plays (the
    /// drum sampler's variation controller).
    pub fn control(&mut self, channel: u8, cc: u8, value: u8) {
        self.feed.receive(self.port, &[status(0xB0, channel), cc & 0x7f, value & 0x7f]);
    }

    /// A key of the computer keyboard goes down: the note sounds until [`Audition::key_up`].
    pub fn key_down(&mut self, channel: u8, pitch: u8, velocity: u8) {
        self.feed.receive(self.port, &[status(0x90, channel), pitch & 0x7f, velocity.clamp(1, 127)]);
    }

    pub fn key_up(&mut self, channel: u8, pitch: u8) {
        self.feed.receive(self.port, &[status(0x80, channel), pitch & 0x7f, 0]);
    }

    /// Plays a note until [`Audition::release`] (keys held on the gutter).
    pub fn hold(&mut self, channel: u8, pitch: u8, velocity: u8) {
        self.play(channel, pitch, velocity, Duration::from_secs(8));
    }

    pub fn release(&mut self, channel: u8, pitch: u8) {
        if let Some(i) = self.offs.iter().position(|o| o.1 == channel && o.2 == pitch) {
            self.offs.swap_remove(i);
            self.feed.receive(self.port, &[status(0x80, channel), pitch & 0x7f, 0]);
        }
    }

    /// Ends the notes whose time is up; true while some are still sounding.
    pub fn tick(&mut self, now: Instant) -> bool {
        let (feed, port) = (&self.feed, self.port);
        self.offs.retain(|&(at, ch, p)| {
            if at <= now {
                feed.receive(port, &[status(0x80, ch), p & 0x7f, 0]);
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
