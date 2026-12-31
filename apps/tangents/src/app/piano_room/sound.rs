//! The room's instrument: a channel of its own, apart from any project.
//!
//! A hidden document of its own (see `doc`: a studio and a project file, never listed among the
//! projects, kept in the app's data folder), whose instrument track plays tg-piano at first
//! and whatever the panel's instrument switch chooses after, with its own effects; a player of
//! its own on the app's output device and an audition of its own. The studio, the player and the
//! file sit beside the project's (see `scoped`); this holds the room's way in: the audition on
//! its player's MIDI feed and the channel that reaches the instrument. The keys clicked and the
//! computer keyboard play on its port; the app's MIDI devices reach it through [`RoomLink`],
//! which the app's feed tap calls on the devices' threads while the room shows (the project's
//! tracks hear no device then, see `roll_tracks::live_track`). An open project is not touched:
//! its studio, player and undo history are not the room's. Leaving lets every note go and drops
//! the lot (the player closes its stream).
//!
//! **Snap to scale** ([`Snap`]): every note on its way to the piano (the keys clicked and
//! typed, the devices', a file's, the code pattern's) passes the one [`Snap`] the link holds, which moves an
//! out-of-scale pitch to the nearest of the room's scale (`harmony::snap_map`, ties down) when
//! that source's switch is on, so the sound, the keys and the roll show the pitch struck. It
//! keeps, per source and pitch played, the pitch struck, so a note-off lets go of what was
//! struck whatever changed meanwhile; and it counts the holders of each struck pitch: a second
//! key landing on a pitch already sounding does not strike it again, and it is let go when the
//! last of them lets go.

use crate::app::audition::{Audition, Held};
use soundcraft_playback::Player;
use soundcraft_playback::midi::MidiFeed;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The sustain pedal's controller.
pub const SUSTAIN: u8 = 64;

pub struct RoomSound {
    pub audition: Audition,
    /// The audition channel (1-based) that reaches the instrument.
    pub channel: u8,
    /// Tests and the smoke check: the player's audio thread, run by hand.
    pub driver: Option<soundcraft_playback::Driver>,
}

impl RoomSound {
    /// The room's way in to `player` (its studio's instrument on audition channel `channel`;
    /// `driver`: its audio thread, when the caller runs it).
    pub fn new(player: &Player, channel: u8, driver: Option<soundcraft_playback::Driver>) -> RoomSound {
        RoomSound { audition: Audition::new(player, None), channel, driver }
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
        super::trace::say(format_args!("every note of the room's piano let go (the pedal up)"));
        self.control(SUSTAIN, 0);
        self.control(123, 0);
        for p in self.audition.held().pitches(|_, _| true) {
            self.up(p);
        }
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

/// Where a note comes from, for [`Snap`]: the pointer and the computer keyboard, a file, the
/// code pattern, or a device (by its port of the app's feed).
pub const FROM_HAND: u8 = 0;
pub const FROM_FILE: u8 = 255;
pub const FROM_CODE: u8 = 254;
/// What the room plays back of itself: notes the roll's scrub strikes, a capture played again
/// (never snapped again, never captured again).
pub const FROM_REPLAY: u8 = 253;

/// The super matrix's chords and progression rows (see `super_matrix`): captured as played
/// notes are, never snapped (a chord is what it says).
pub const FROM_CHORDS: u8 = 252;

pub fn from_device(port: u8) -> u8 {
    port.saturating_add(1).min(251)
}

/// A message that reached the piano, as the capture hears it: when, from where (see
/// [`FROM_HAND`]), its kind (0x90 note on, 0x80 note off, 0xB0 a controller), data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tapped {
    pub at: std::time::Instant,
    pub from: u8,
    pub kind: u8,
    pub d1: u8,
    pub d2: u8,
}

/// The most messages the tap keeps between two of the app's looks (it is drained every frame).
const TAP_MAX: usize = 65_536;

/// Whether notes from `from` follow the files' snap switch (a file's and the code's do).
fn played_back(from: u8) -> bool {
    from == FROM_FILE || from == FROM_CODE
}

/// The room's snap to scale (see the module's words).
#[derive(Default)]
pub struct Snap(Mutex<SnapState>);

struct SnapState {
    /// The maps for notes played live and from a file or the code (None: off).
    live: Option<[u8; 128]>,
    file: Option<[u8; 128]>,
    /// (source, pitch played, pitch struck) for every note held.
    struck: Vec<(u8, u8, u8)>,
    /// How many notes hold each struck pitch.
    holders: [u8; 128],
}

impl Default for SnapState {
    fn default() -> Self {
        SnapState { live: None, file: None, struck: Vec::new(), holders: [0; 128] }
    }
}

/// A note on, through the snap: the pitch it strikes, whether that sounds already for another
/// key, whether it was moved past the snap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Struck {
    pub pitch: u8,
    pub sounds: bool,
    pub moved: bool,
}

impl Struck {
    fn then_strike(self) -> Option<u8> {
        (!self.sounds).then_some(self.pitch)
    }
}

impl Snap {
    fn state(&self) -> std::sync::MutexGuard<'_, SnapState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The maps from now on (notes held keep what they struck).
    pub fn set(&self, live: Option<[u8; 128]>, file: Option<[u8; 128]>) {
        let mut s = self.state();
        s.live = live;
        s.file = file;
    }

    /// A note on from `from`: the pitch to strike, or None (it sounds already for another key).
    pub fn on(&self, from: u8, pitch: u8) -> Option<u8> {
        self.on_through(from, pitch, |p| p).then_strike()
    }

    /// The same, the pitch it would strike moved by `then` (the loop's chords, see `moves`).
    pub fn on_through(&self, from: u8, pitch: u8, then: impl Fn(u8) -> u8) -> Struck {
        let mut s = self.state();
        let p = pitch & 0x7f;
        if let Some(&(_, _, out)) = s.struck.iter().find(|t| t.0 == from && t.1 == p) {
            // The same key again before its release: struck again.
            return Struck { pitch: out, sounds: false, moved: false };
        }
        let map = if from == FROM_REPLAY || from == FROM_CHORDS {
            None
        } else if played_back(from) {
            s.file
        } else {
            s.live
        };
        let plain = map.map_or(p, |m| m[usize::from(p)]);
        let out = then(plain) & 0x7f;
        s.struck.push((from, p, out));
        let h = &mut s.holders[usize::from(out)];
        *h = h.saturating_add(1);
        Struck { pitch: out, sounds: *h > 1, moved: out != plain }
    }

    /// A note off from `from`: the pitch to let go, or None (another key still holds it).
    pub fn off(&self, from: u8, pitch: u8) -> Option<u8> {
        let mut s = self.state();
        let p = pitch & 0x7f;
        let Some(i) = s.struck.iter().position(|t| t.0 == from && t.1 == p) else {
            // Nothing struck from here: let it through when nothing else holds it.
            return (s.holders[usize::from(p)] == 0).then_some(p);
        };
        let (_, _, out) = s.struck.swap_remove(i);
        let h = &mut s.holders[usize::from(out)];
        *h = h.saturating_sub(1);
        (*h == 0).then_some(out)
    }

    /// Every note let go (the piano quietened): nothing is held.
    pub fn clear(&self) {
        let mut s = self.state();
        s.struck.clear();
        s.holders = [0; 128];
    }

    /// The pitch a note from `from` would strike now.
    #[cfg(test)]
    pub fn pitch(&self, from: u8, pitch: u8) -> u8 {
        let s = self.state();
        let map = if played_back(from) { s.file } else { s.live };
        map.map_or(pitch & 0x7f, |m| m[usize::from(pitch & 0x7f)])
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
    /// Snap to scale, for every way in.
    pub snap: Snap,
    /// What reached the piano (but a file's and the room's own playback), while tapping: the
    /// capture's ears.
    tap: Mutex<Vec<Tapped>>,
    /// What moves the notes of the bars looped, played back (see `moves`).
    moves: Mutex<Option<Arc<super::moves::LoopPlan>>>,
    tapping: std::sync::atomic::AtomicBool,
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
        let kind = status & 0xF0;
        if n == 3 && (kind == 0x80 || kind == 0x90) {
            let from = from_device(port);
            let struck = if kind == 0x90 && b[2] > 0 { self.snap.on(from, b[1]) } else { self.snap.off(from, b[1]) };
            let Some(p) = struck else { return };
            b[1] = p;
        }
        if status & 0xF0 == 0xB0 && b[1] == SUSTAIN {
            self.pedal.store(b[2], Ordering::Relaxed);
        }
        if n == 3 {
            self.tap(from_device(port), kind, b[1], b[2]);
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

    /// The tap on (the room shows) or off (emptied).
    pub fn set_tapping(&self, on: bool) {
        self.tapping.store(on, Ordering::Relaxed);
        if !on {
            self.tap.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
    }

    /// A message that reached the piano from `from` (a note on with velocity 0 is a note off);
    /// the room's own playback is not heard.
    pub fn tap(&self, from: u8, kind: u8, d1: u8, d2: u8) {
        if from == FROM_REPLAY || !self.tapping.load(Ordering::Relaxed) {
            return;
        }
        let kind = if kind == 0x90 && d2 == 0 { 0x80 } else { kind };
        if !matches!(kind, 0x80 | 0x90 | 0xB0) {
            return;
        }
        let mut t = self.tap.lock().unwrap_or_else(PoisonError::into_inner);
        if t.len() < TAP_MAX {
            t.push(Tapped { at: std::time::Instant::now(), from, kind, d1: d1 & 0x7f, d2: d2 & 0x7f });
        }
    }

    pub fn set_moves(&self, moves: Option<Arc<super::moves::LoopPlan>>) {
        *self.moves.lock().unwrap_or_else(PoisonError::into_inner) = moves;
    }

    pub fn moves(&self) -> Option<Arc<super::moves::LoopPlan>> {
        self.moves.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What was heard since the last look.
    pub fn drain(&self) -> Vec<Tapped> {
        std::mem::take(&mut *self.tap.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
