//! The room's piano: a tg-piano of its own, apart from any project.
//!
//! A hidden studio of its own (a new project's, never saved), whose synth track plays tg-piano,
//! with a player of its own on the app's output device and an audition of its own. The keys
//! clicked and the computer keyboard play on its port; the app's MIDI devices reach it through
//! [`RoomLink`], which the app's feed tap calls on the devices' threads while the room shows
//! (the project's tracks hear no device then, see `roll_tracks::live_track`). An open project
//! is not touched: its studio, player and undo history are not the room's. Leaving lets every
//! note go and drops the lot (the player closes its stream).

use crate::app::audition::{Audition, Held};
use crate::studio::Studio;
use soundcraft_dsp::plugins::piano::PIANO_ID;
use soundcraft_engine::model::Session;
use soundcraft_playback::Player;
use soundcraft_playback::midi::MidiFeed;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The sustain pedal's controller.
pub const SUSTAIN: u8 = 64;

pub struct RoomSound {
    pub studio: Studio,
    pub player: Player,
    pub audition: Audition,
    /// The audition channel (1-based) that reaches the piano.
    pub channel: u8,
    /// Tests and the smoke check: the player's audio thread, run by hand.
    pub driver: Option<soundcraft_playback::Driver>,
}

impl RoomSound {
    /// The room's piano, playing through the player `open` makes for its session (and the
    /// driver, when the caller runs its audio thread).
    pub fn new(open: impl FnOnce(Arc<Session>) -> (Player, Option<soundcraft_playback::Driver>)) -> Option<RoomSound> {
        let mut studio = Studio::new().ok()?;
        studio.action("piano", |s, k| s.set_synth_instrument(k, PIANO_ID)).ok()?;
        let (player, driver) = open(studio.engine.session_arc());
        player.set_live_targets(studio.live_targets());
        let audition = Audition::new(&player, None);
        let channel = studio.audition_channel(studio.synth);
        Some(RoomSound { studio, player, audition, channel, driver })
    }

    pub fn down(&mut self, pitch: u8, velocity: u8) {
        self.audition.key_down(self.channel, pitch, velocity);
    }

    pub fn up(&mut self, pitch: u8) {
        self.audition.key_up(self.channel, pitch);
    }

    pub fn control(&mut self, cc: u8, value: u8) {
        self.audition.control(self.channel, cc, value);
    }

    /// Every note let go, the pedal up.
    pub fn quiet(&mut self) {
        self.control(SUSTAIN, 0);
        self.control(123, 0);
        for p in self.audition.held().pitches(|_, _| true) {
            self.up(p);
        }
    }

    /// A parameter of the piano (the panel's controls), heard at once.
    pub fn set_param(&mut self, id: &str, value: f32) {
        if self.studio.param_of(self.studio.synth, id) == Some(value) {
            return;
        }
        if self.studio.action("room piano", |s, k| s.set_param(k, id, value)).is_ok() {
            self.player.update_session(self.studio.engine.session_arc());
        }
    }

    pub fn param(&self, id: &str) -> Option<f32> {
        self.studio.param_of(self.studio.synth, id)
    }

    /// The pitches sounding on the room's port (clicked, typed, the devices').
    pub fn held(&self) -> Vec<u8> {
        self.audition.held().pitches(|_, _| true)
    }

    /// Where the app's devices are to play: the room's feed and port, on its channel.
    fn forward(&self, only: Option<u8>) -> Forward {
        Forward {
            feed: Arc::clone(self.audition.feed()),
            port: self.audition.port(),
            channel: self.channel,
            held: Arc::clone(self.audition.held()),
            only,
        }
    }
}

/// The app's MIDI devices to the room's piano. Made with the app; the app's feed tap calls
/// [`RoomLink::hear`] for every device message (on the device's thread). It forwards only while
/// the room's piano is there ([`RoomLink::connect`]).
#[derive(Default)]
pub struct RoomLink {
    to: Mutex<Option<Forward>>,
    /// The sustain pedal's latest value, for the pedal drawn.
    pedal: AtomicU8,
}

struct Forward {
    feed: Arc<MidiFeed>,
    port: u8,
    channel: u8,
    held: Arc<Held>,
    /// Only this input port of the app's feed (None: every device).
    only: Option<u8>,
}

impl RoomLink {
    /// Devices play `sound` from now on (only port `only` of the app's feed when given); None
    /// lets go.
    pub fn connect(&self, sound: Option<&RoomSound>, only: Option<u8>) {
        *self.to.lock().unwrap_or_else(PoisonError::into_inner) = sound.map(|s| s.forward(only));
        self.pedal.store(0, Ordering::Relaxed);
    }

    /// A device message from port `port` of the app's feed: on to the piano, on its channel.
    pub fn hear(&self, port: u8, bytes: &[u8]) {
        let to = self.to.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(f) = to.as_ref() else { return };
        if f.only.is_some_and(|p| p != port) {
            return;
        }
        let Some(&status) = bytes.first().filter(|s| (0x80..0xF0).contains(*s)) else { return };
        let mut b = [0u8; 3];
        let n = bytes.len().min(3);
        b[..n].copy_from_slice(&bytes[..n]);
        b[0] = (status & 0xF0) | (f.channel.clamp(1, 16) - 1);
        if status & 0xF0 == 0xB0 && b[1] == SUSTAIN {
            self.pedal.store(b[2], Ordering::Relaxed);
        }
        f.feed.receive(f.port, &b[..n]);
        f.held.hear(f.port, &b[..n]);
    }

    pub fn pedal(&self) -> u8 {
        self.pedal.load(Ordering::Relaxed)
    }

    /// The pedal as the room's own player sends it (a file playing, the panel).
    pub fn set_pedal(&self, value: u8) {
        self.pedal.store(value, Ordering::Relaxed);
    }
}
