//! Auditioning: a note drawn, moved or clicked on the keys sounds briefly. The notes go to the
//! player as live MIDI (its `MidiFeed`), on the channel that reaches the track
//! (`Studio::audition_channel`); each one's note-off
//! is sent by the upkeep tick once its time is up. Both tracks monitor their input (see
//! `Studio::new`), so this works stopped or playing.
//!
//! The player plays live MIDI only while some input port is connected, and a bare `MidiFeed`
//! counts none (its count is crate-private in playback). So the feed comes from
//! `MidiInputs::with_port_names` with one stand-in port, which counts as open; tangents does
//! not open the machine's MIDI devices.

use soundcraft_playback::Player;
use soundcraft_playback::midi::{MidiFeed, MidiInputs};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long an audition sounds.
pub const LENGTH: Duration = Duration::from_millis(220);
/// The stand-in input port auditions come from.
pub const PORT_NAME: &str = crate::studio::AUDITION_PORT;

pub struct Audition {
    /// Keeps the stand-in port open.
    _inputs: MidiInputs,
    feed: Arc<MidiFeed>,
    port: u8,
    /// (when, channel 1-based, pitch) of notes still to end.
    offs: Vec<(Instant, u8, u8)>,
}

fn status(kind: u8, channel: u8) -> u8 {
    kind | (channel.clamp(1, 16) - 1)
}

impl Audition {
    pub fn new(player: &Player) -> Audition {
        let inputs = MidiInputs::with_port_names(Vec::new(), vec![PORT_NAME.to_string()]);
        let feed = Arc::clone(inputs.feed());
        let port = feed.ports().assign(PORT_NAME);
        player.set_midi(Arc::clone(&feed));
        Audition { _inputs: inputs, feed, port, offs: Vec::new() }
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
