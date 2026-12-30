//! Notes played live: what hears them, and the short way from a computer key to its sound.
//!
//! **What hears them.** [`Ear::hear`] is the one place a note played by hand is told to, from a
//! MIDI device (the feed's tap, on the device's thread) and from the computer keyboard alike:
//! the live display ([`Held`]), the events lane and the canvas' rounds (see `margin_play`). It
//! stamps each with the moment it came.
//!
//! **The short way.** A key press reaches the app as a message, which waits until the window has
//! drawn the frame it is at and until the messages before it are done with; a MIDI device's note
//! goes straight to the audio thread. So the window's events pass through [`LiveKeys::event`]
//! first, on the subscription's own thread: a plain press of a note key strikes its note there
//! and then, a release ends it, and only then does the message go on. `computer_keys` finds the
//! note struck already ([`Done`]) and only writes down that it is held.
//!
//! What a key plays is the app's to say: it leaves the table of it after every update
//! ([`LiveKeys::publish`]; none while a dialog or another screen has the keys, or a modifier
//! repeats notes). A key event that is not taken here (an arrow changing the octave, a
//! modifier) holds the short way shut until the app is through with it, so the keys after it
//! play by what it changed. While it is shut the app strikes the note itself.
//!
//! What the window's thread does before it hands an event out (a frame being drawn) is before
//! all this, and stays.

use super::{Message, Tangents};
use super::audition::Held;
use super::events::tap::InLog;
use super::wake::Waker;
use iced::advanced::subscription::{self, EventStream, Hasher, Recipe};
use iced::event::Status;
use iced::futures::stream::{BoxStream, StreamExt};
use iced::keyboard::{self, key::Code, key::Physical};
use iced::window;
use soundcraft_playback::midi::MidiFeed;
use soundcraft_playback::repeat::Strike;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// All that hears a note played live (see the module notes).
pub struct Ear {
    held: Arc<Held>,
    lane: Arc<InLog>,
    canvas: InLog,
    /// What a key struck now sounds at, for the events lane.
    sounds: Sounds,
    /// The keys down that sound at another pitch: (port, channel, key, pitch).
    moved: Mutex<Vec<(u8, u8, u8, u8)>>,
}

/// The pitch a key (port, channel 0..16, key) comes out at, by the track's snap.
pub type Sounds = Box<dyn Fn(u8, u8, u8) -> u8 + Send + Sync>;

impl Ear {
    pub fn new(held: Arc<Held>, lane: Arc<InLog>, sounds: Sounds) -> Ear {
        let canvas = InLog::default();
        canvas.set_kept(true, false);
        Ear { held, lane, canvas, sounds, moved: Mutex::default() }
    }

    /// A message played on `port`, now.
    pub fn hear(&self, port: u8, bytes: &[u8]) {
        self.held.hear(port, bytes);
        self.lane_hears(port, bytes);
        self.canvas.hear(port, bytes);
    }

    /// The events lane keeps notes at the pitches heard, as a take does: a key snapped to the
    /// scale or the chord by the pitch it came out at, its release by the same.
    fn lane_hears(&self, port: u8, bytes: &[u8]) {
        let &[status, key, velocity, ..] = bytes else { return self.lane.hear(port, bytes) };
        let (kind, channel, key) = (status & 0xF0, status & 0x0F, key & 0x7F);
        if kind != 0x80 && kind != 0x90 {
            return self.lane.hear(port, bytes);
        }
        let mut moved = self.moved.lock().unwrap_or_else(PoisonError::into_inner);
        let was = moved.iter().position(|m| (m.0, m.1, m.2) == (port, channel, key)).map(|i| moved.swap_remove(i).3);
        let pitch = if kind == 0x90 && velocity > 0 { (self.sounds)(port, channel, key) } else { was.unwrap_or(key) };
        if kind == 0x90 && velocity > 0 && pitch != key && moved.len() < 128 {
            moved.push((port, channel, key, pitch));
        }
        drop(moved);
        self.lane.hear(port, &[status, pitch, velocity]);
    }

    /// The notes waiting for the canvas' round.
    pub fn canvas(&self) -> &InLog {
        &self.canvas
    }
}

/// The strikes of the keys held to repeat, as the audio thread played them, on their way to the
/// events lane and to the canvas' round.
#[derive(Default)]
pub struct Struck {
    pub lane: Vec<Strike>,
    pub canvas: Vec<Strike>,
}

impl Tangents {
    /// What the audio thread struck since the last call.
    pub(super) fn strikes_come(&mut self) {
        let s = &mut self.rolls_ui.keys.struck;
        let from = s.canvas.len();
        self.audition.feed().take_strikes(&mut s.canvas);
        s.lane.extend_from_slice(&s.canvas[from..]);
    }

    /// A note key is down and repeats.
    pub(super) fn keys_repeating(&self) -> bool {
        !self.rolls_ui.keys.held.is_empty() && self.audition.repeat().grid().is_some()
    }
}

/// What the note keys play now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// The main window: keys pressed in another are not notes.
    pub window: window::Id,
    /// 1-based.
    pub channel: u8,
    pub velocity: u8,
    pub notes: Vec<(Code, u8)>,
}

/// What was done with a key event before the app had it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Done {
    /// Nothing: it is all the app's.
    #[default]
    Passed,
    /// Its note was struck (channel 1-based, pitch).
    Struck(u8, u8),
    /// Its note was ended.
    Lifted,
}

#[derive(Default)]
struct Inner {
    table: Option<Table>,
    /// The keys down: (key, channel 1-based, pitch).
    down: Vec<(Code, u8, u8)>,
    /// Key events passed on that the app is not through with.
    waiting: u32,
}

pub struct LiveKeys {
    feed: Arc<MidiFeed>,
    /// The app's own port on it.
    port: u8,
    ear: Arc<Ear>,
    waker: Waker,
    inner: Mutex<Inner>,
}

fn status(kind: u8, channel: u8) -> u8 {
    kind | (channel.clamp(1, 16) - 1)
}

impl LiveKeys {
    pub fn new(feed: Arc<MidiFeed>, port: u8, ear: Arc<Ear>, waker: Waker) -> LiveKeys {
        LiveKeys { feed, port, ear, waker, inner: Mutex::default() }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ear(&self) -> &Ear {
        &self.ear
    }

    pub fn port(&self) -> u8 {
        self.port
    }

    fn send(&self, bytes: &[u8]) {
        self.feed.receive(self.port, bytes);
        self.ear.hear(self.port, bytes);
        self.waker.ping();
    }

    fn off(&self, channel: u8, pitch: u8) {
        self.send(&[status(0x80, channel), pitch & 0x7f, 0]);
    }

    fn lift_in(&self, q: &mut Inner, code: Code) {
        let Some(i) = q.down.iter().position(|d| d.0 == code) else { return };
        let (_, channel, pitch) = q.down.swap_remove(i);
        if !q.down.iter().any(|d| (d.1, d.2) == (channel, pitch)) {
            self.off(channel, pitch);
        }
    }

    fn strike_in(&self, q: &mut Inner, code: Code, channel: u8, pitch: u8, velocity: u8) {
        // The same key again (its release lost): the first ends.
        self.lift_in(q, code);
        q.down.push((code, channel, pitch));
        self.send(&[status(0x90, channel), pitch & 0x7f, velocity.clamp(1, 127)]);
    }

    /// Key `code` strikes `pitch` on `channel` (1-based), until [`Self::lift`].
    pub fn strike(&self, code: Code, channel: u8, pitch: u8, velocity: u8) {
        self.strike_in(&mut self.inner(), code, channel, pitch, velocity);
    }

    /// Key `code` is held and the audio thread strikes its note (see `note_repeat`), which tells
    /// of each strike itself (see [`Struck`]).
    pub fn hold(&self, code: Code, channel: u8, pitch: u8) {
        self.inner().down.push((code, channel, pitch));
    }

    /// Key `code` is let go: its note ends (not while another key holds the same one).
    pub fn lift(&self, code: Code) {
        self.lift_in(&mut self.inner(), code);
    }

    /// The note ends, its keys still down.
    pub fn quiet(&self, channel: u8, pitch: u8) {
        self.off(channel, pitch);
    }

    /// The app: what the keys play from now on.
    pub fn publish(&self, table: Option<Table>) {
        let mut q = self.inner();
        if q.table != table {
            q.table = table;
        }
    }

    /// The app is through with a key event it was passed.
    pub fn handled(&self) {
        let mut q = self.inner();
        q.waiting = q.waiting.saturating_sub(1);
    }

    /// A window's event as it comes in: a note key's note struck or ended at once, and the
    /// message for the app.
    pub fn event(&self, e: iced::Event, status: Status, window: window::Id) -> Option<Message> {
        if let iced::Event::Keyboard(k) = &e
            && self.idle_repeat(k)
        {
            return None;
        }
        match super::window_event(e, status, window)? {
            Message::In(id, m) => Some(match *m {
                Message::Key(k) => {
                    let done = self.key(&k, status, window);
                    Message::LiveKey(id, k, done)
                }
                m => Message::In(id, Box::new(m)),
            }),
            m => Some(m),
        }
    }

    /// The system repeating a note key held down: it does nothing, and each would have the
    /// window lay itself out again while notes are played.
    fn idle_repeat(&self, k: &keyboard::Event) -> bool {
        matches!(k, keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat: true, .. }
            if modifiers.is_empty() && self.inner().down.iter().any(|d| d.0 == *code))
    }

    fn key(&self, k: &keyboard::Event, status: Status, window: window::Id) -> Done {
        let mut q = self.inner();
        let done = self.taken(&mut q, k, status, window).unwrap_or_default();
        if done == Done::Passed {
            q.waiting += 1;
        }
        done
    }

    fn taken(&self, q: &mut Inner, k: &keyboard::Event, status: Status, window: window::Id) -> Option<Done> {
        if q.waiting > 0 {
            return None;
        }
        let table = q.table.as_ref().filter(|t| t.window == window)?;
        match k {
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat: false, .. }
                if status == Status::Ignored && modifiers.is_empty() =>
            {
                let pitch = table.notes.iter().find(|n| n.0 == *code)?.1;
                let (channel, velocity) = (table.channel, table.velocity);
                self.strike_in(q, *code, channel, pitch, velocity);
                Some(Done::Struck(channel, pitch))
            }
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } if q.down.iter().any(|d| d.0 == *code) => {
                self.lift_in(q, *code);
                Some(Done::Lifted)
            }
            _ => None,
        }
    }
}

/// The windows' events, the note keys' notes played on the way (one stream for the app's life).
pub fn events(keys: &Arc<LiveKeys>) -> iced::Subscription<Message> {
    subscription::from_recipe(Events(Arc::clone(keys)))
}

struct Events(Arc<LiveKeys>);

impl Recipe for Events {
    type Output = Message;

    fn hash(&self, state: &mut Hasher) {
        std::any::TypeId::of::<Self>().hash(state);
        (Arc::as_ptr(&self.0) as usize).hash(state);
    }

    fn stream(self: Box<Self>, input: EventStream) -> BoxStream<'static, Message> {
        let keys = self.0;
        input
            .filter_map(move |e| {
                std::future::ready(match e {
                    subscription::Event::Interaction { event: iced::Event::Window(window::Event::RedrawRequested(_)), .. } => None,
                    subscription::Event::Interaction { window, event, status } => keys.event(event, status, window),
                    _ => None,
                })
            })
            .boxed()
    }
}

#[cfg(test)]
mod tests;
