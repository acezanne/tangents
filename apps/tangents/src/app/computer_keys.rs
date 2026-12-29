//! The computer keyboard as a MIDI keyboard: note input, on while caps lock is (its real state,
//! read from the system, see `caps_lock`; the icon in a piano roll instrument's header shows it),
//! by the keys' places (so a German or French keyboard plays the same shape). Only the notes of
//! the project's key and scale: the home row (a … ' on a US keyboard) runs up the scale from the
//! root nearest c3, the row over it (q … ]) the same an octave up, the bottom row (z … /) an
//! octave down. ↑ and ↓ move all three by an octave, ← and → the velocity by 8.
//!
//! While it is on those keys play and none of their shortcuts act; with cmd they are shortcuts
//! as ever, and the digits (the drum row mutes), space, escape and delete keep theirs. Alt, ctrl
//! and shift repeat the note on the grid (see `note_repeat`). A focused text field takes its typing first: nothing plays then.
//!
//! The notes go to the instrument being edited (`Studio::synth`: the piano roll instrument
//! being edited, else the canvas instrument in front), on the app's own MIDI port like the
//! auditions, by the short way of `live_keys`. A held note is the pitch it began as and ends
//! when its key is let go (the key, the scale or the octave changed meanwhile or not), and on
//! every way out: caps lock off, another instrument edited, the transport stopping, the window
//! losing focus, another project opening.

use super::live_keys::{Done, Struck, Table};
use super::{Message, Tangents};
use crate::model::scales;
use iced::keyboard::{self, Key, key::Code, key::Named, key::Physical};
use soundcraft_engine::model::TrackId;

/// Velocity at first, and the step of ← and →.
pub const VELOCITY: u8 = 100;
const VELOCITY_STEP: u8 = 8;
/// How far ↑ and ↓ go (octaves from home).
const OCTAVES: std::ops::RangeInclusive<i8> = -2..=5;
/// c3, which the home row's root is nearest to.
const C3: u8 = 48;

/// The three rows from their left ends: the bottom one, home, the top one.
const ROWS: [&[Code]; 3] = [
    &[
        Code::KeyZ,
        Code::KeyX,
        Code::KeyC,
        Code::KeyV,
        Code::KeyB,
        Code::KeyN,
        Code::KeyM,
        Code::Comma,
        Code::Period,
        Code::Slash,
    ],
    &[
        Code::KeyA,
        Code::KeyS,
        Code::KeyD,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::Semicolon,
        Code::Quote,
    ],
    &[
        Code::KeyQ,
        Code::KeyW,
        Code::KeyE,
        Code::KeyR,
        Code::KeyT,
        Code::KeyY,
        Code::KeyU,
        Code::KeyI,
        Code::KeyO,
        Code::KeyP,
        Code::BracketLeft,
        Code::BracketRight,
    ],
];

/// What a key does while the computer keyboard plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAct {
    /// The scale's note `step` up a row, the row's octave from the home row's.
    Note {
        octave: i8,
        step: u8,
    },
    Octave(i8),
    Velocity(bool),
}

pub fn act(code: Code) -> Option<KeyAct> {
    Some(match code {
        Code::ArrowUp => KeyAct::Octave(1),
        Code::ArrowDown => KeyAct::Octave(-1),
        Code::ArrowRight => KeyAct::Velocity(true),
        Code::ArrowLeft => KeyAct::Velocity(false),
        _ => (-1..).zip(ROWS).find_map(|(octave, row)| {
            let step = row.iter().position(|c| *c == code)?;
            Some(KeyAct::Note { octave, step: u8::try_from(step).ok()? })
        })?,
    })
}

/// The pitch of pitch class `root` nearest c3 (f# lies as near either way: the one above):
/// g2 … f#3.
pub fn home(root: u8) -> u8 {
    let up = root % 12;
    if up <= 6 { C3 + up } else { C3 + up - 12 }
}

/// The scale's note `step` up from the home root and `octaves` on; none past the MIDI notes. An
/// unknown scale has all twelve.
pub fn pitch(root: u8, mode: &str, octaves: i8, step: u8) -> Option<u8> {
    let steps = scales::steps(mode).filter(|s| !s.is_empty()).unwrap_or_else(|| (0..12).collect());
    let n = usize::from(step);
    let p = i32::from(home(root)) + 12 * (i32::from(octaves) + (n / steps.len()) as i32) + i32::from(steps[n % steps.len()]);
    u8::try_from(p).ok().filter(|p| *p <= 127)
}

/// The octave shift and the velocity the keys play with (one for the project's instruments, one
/// for the piano room).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feel {
    pub octave: i8,
    pub velocity: u8,
}

impl Default for Feel {
    fn default() -> Self {
        Feel { octave: 0, velocity: VELOCITY }
    }
}

impl Feel {
    /// ↑ ↓ ← →.
    pub fn step(&mut self, a: KeyAct) {
        match a {
            KeyAct::Octave(d) => self.octave = (self.octave + d).clamp(*OCTAVES.start(), *OCTAVES.end()),
            KeyAct::Velocity(true) => self.velocity = self.velocity.saturating_add(VELOCITY_STEP).min(127),
            KeyAct::Velocity(false) => self.velocity = self.velocity.saturating_sub(VELOCITY_STEP).max(1),
            KeyAct::Note { .. } => {}
        }
    }

    /// "a plays c3 · velocity 100", for a scale on `root`.
    pub fn words(&self, root: u8) -> String {
        let from = i32::from(home(root)) + 12 * i32::from(self.octave);
        let name = u8::try_from(from).map(scales::pitch_name).unwrap_or_default();
        format!("a plays {name} · velocity {}", self.velocity)
    }
}

/// A key down.
#[derive(Clone, Copy, Debug)]
pub struct Down {
    code: Code,
    pub(super) pitch: u8,
    /// 1-based.
    pub(super) channel: u8,
    /// Its note was struck as it was pressed (one that began repeating is struck on the grid).
    pub(super) sounds: bool,
}

/// Reads whether caps lock is on (none where the system cannot say).
pub type LockReader = Box<dyn Fn() -> Option<bool>>;

#[derive(Default)]
pub struct ComputerKeys {
    pub on: bool,
    pub feel: Feel,
    /// The system's caps lock (none in tests and the look-only instance: then the lock's key
    /// presses are followed).
    pub lock: Option<LockReader>,
    pub(super) held: Vec<Down>,
    /// What was done already about the key event being handled (see `live_keys`).
    done: Done,
    /// The repeated keys' strikes, waiting to be kept.
    pub(super) struck: Struck,
    /// The modifiers held (see `note_repeat`).
    pub(super) mods: keyboard::Modifiers,
    /// The instrument the held notes play on.
    pub(super) track: Option<TrackId>,
}

impl ComputerKeys {
    #[cfg(test)]
    pub fn held(&self) -> Vec<u8> {
        self.held.iter().map(|h| h.pitch).collect()
    }
}

impl Tangents {
    /// Note input follows caps lock: as the system reads it, where it can; else each press of the
    /// lock's key turns it over.
    pub(super) fn lock_follow(&mut self, event: Option<&keyboard::Event>) {
        let k = &self.rolls_ui.keys;
        let pressed = matches!(event, Some(keyboard::Event::KeyPressed { key: Key::Named(Named::CapsLock), repeat: false, .. }));
        let on = k.lock.as_ref().and_then(|read| read()).unwrap_or(k.on != pressed);
        if on != k.on {
            self.set_note_input(on);
        }
    }

    fn set_note_input(&mut self, on: bool) {
        self.rolls_ui.keys.on = on;
        if on {
            self.say_keys("note input on · ");
        } else {
            self.release_computer_keys();
            self.say("note input off".into());
        }
    }

    /// The header's icon pressed: the hardware's lock cannot be switched from here, so it says
    /// what does; where the system does not tell the lock's state, it is a switch.
    pub(super) fn press_note_input(&mut self) {
        if self.rolls_ui.keys.lock.as_ref().and_then(|read| read()).is_some() {
            self.say("caps lock turns note input on and off".into());
        } else {
            self.set_note_input(!self.rolls_ui.keys.on);
        }
    }

    fn say(&mut self, words: String) {
        self.status = Some((words, std::time::Instant::now()));
    }

    fn say_keys(&mut self, before: &str) {
        self.say(format!("{before}{}", self.keys_hint()));
    }

    /// Ends every note the computer keyboard holds.
    pub(super) fn release_computer_keys(&mut self) {
        for k in std::mem::take(&mut self.rolls_ui.keys.held) {
            self.audition.repeat().let_go(k.channel.clamp(1, 16) - 1, k.pitch);
            self.live.lift(k.code);
        }
        self.rolls_ui.keys.track = None;
        self.repeat_follow();
    }

    /// The hint by the icon: "a plays c3 · velocity 100".
    pub(super) fn keys_hint(&self) -> String {
        self.rolls_ui.keys.feel.words(self.studio.key().0)
    }

    /// A key event for the computer keyboard; Some when it took it (no shortcut acts then).
    pub(super) fn computer_key(&mut self, event: &keyboard::Event) -> Option<()> {
        match event {
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } => self.key_let_go(*code),
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, .. } => {
                if !self.rolls_ui.keys.on {
                    return None;
                }
                if modifiers.command() || modifiers.control() || modifiers.alt() {
                    // (An armed drum track's pads are not played by the instrument.)
                    let begins = Self::repeat_begins(*modifiers, act(*code)?) && !self.drum_takes(*code);
                    begins.then_some(())?;
                }
                self.key_act(event)
            }
            _ => None,
        }
    }

    /// A pressed key's note, or its step of the octave or the velocity.
    pub(super) fn key_act(&mut self, event: &keyboard::Event) -> Option<()> {
        let keyboard::Event::KeyPressed { physical_key: Physical::Code(code), repeat, .. } = event else { return None };
        match act(*code)? {
            KeyAct::Note { .. } | KeyAct::Octave(_) if *repeat => {}
            KeyAct::Note { octave, step } => self.key_note(*code, octave, step),
            a => {
                self.rolls_ui.keys.feel.step(a);
                if self.audition.repeat().grid().is_some() {
                    self.repeat_held();
                }
                self.say_keys("");
            }
        }
        Some(())
    }

    /// Key `code`'s note ends (not while another key holds the same one).
    fn key_let_go(&mut self, code: Code) -> Option<()> {
        let held = &mut self.rolls_ui.keys.held;
        let i = held.iter().position(|h| h.code == code)?;
        let k = held.swap_remove(i);
        if !held.iter().any(|h| (h.pitch, h.channel) == (k.pitch, k.channel)) {
            // (The repeat first: its last strike is then before the note-off.)
            self.audition.repeat().let_go(k.channel.clamp(1, 16) - 1, k.pitch);
        }
        if self.rolls_ui.keys.done == Done::Passed {
            self.live.lift(code);
        }
        self.repeat_follow();
        Some(())
    }

    fn key_note(&mut self, code: Code, octave: i8, step: u8) {
        let t = self.studio.synth;
        if self.studio.engine.session().track(t).is_none() {
            return;
        }
        // Another instrument than the one the held notes play on: those end first.
        if self.rolls_ui.keys.track.is_some_and(|h| h != t) {
            self.release_computer_keys();
        }
        // The same key again (its release lost): the first ends.
        let _ = self.key_let_go(code);
        let feel = self.rolls_ui.keys.feel;
        let (root, mode) = self.studio.key();
        let Some(pitch) = pitch(root, &mode, feel.octave + octave, step) else { return };
        let channel = self.studio.audition_channel(t);
        self.rolls_ui.keys.track = Some(t);
        // Repeating, its first strike is the grid's too.
        let lines = self.repeat_lines();
        // Struck on the way here, unless that was another note than it is now.
        let struck = std::mem::take(&mut self.rolls_ui.keys.done);
        match lines {
            Some(_) => {
                self.live.lift(code);
                self.audition.key_repeat(channel, pitch, feel.velocity, false);
                self.live.hold(code, channel, pitch);
            }
            None if struck == Done::Struck(channel, pitch) => {}
            None => self.live.strike(code, channel, pitch, feel.velocity),
        }
        self.rolls_ui.keys.held.push(Down { code, pitch, channel, sounds: lines.is_none() });
        self.repeat_follow();
    }

    /// A window's key event, `done` about it already (see `live_keys`): handled as any, and a
    /// note struck that nothing here took ends.
    pub(super) fn live_key(&mut self, id: iced::window::Id, event: keyboard::Event, done: Done) -> iced::Task<Message> {
        self.rolls_ui.keys.done = done;
        let code = match &event {
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), .. } => Some(*code),
            _ => None,
        };
        let task = self.update(Message::In(id, Box::new(Message::Key(event))));
        if let (Done::Struck(..), Some(code)) = (std::mem::take(&mut self.rolls_ui.keys.done), code) {
            self.live.lift(code);
        }
        if done == Done::Passed {
            self.live.handled();
        }
        task
    }

    /// After every update: what the note keys play now, for the short way (see `live_keys`).
    pub(super) fn keys_publish(&self) {
        self.live.publish(self.keys_table());
    }

    /// Whether something else has the keys (the order in which `handle` asks), or they wait.
    fn keys_elsewhere(&self) -> bool {
        self.sliding()
            || self.room.open
            || self.setup.open
            || self.gallery.welcome.is_some()
            || self.midi_drop.dialog.is_some()
            || self.loops.dialog.is_some()
            || self.credits.open
            || self.panels.dialog_open()
            || self.bring.dialog.is_some()
            || self.kits.editor.is_some()
            || self.todo.phase.is_some()
            || self.ctx.menu.is_some()
            || self.ctx.picking.is_some()
    }

    fn keys_table(&self) -> Option<Table> {
        let k = &self.rolls_ui.keys;
        let window = self.mx.main?;
        let t = self.studio.synth;
        // (Repeating, the audio thread strikes them: see `note_repeat`.)
        if !k.on || !k.mods.is_empty() || self.audition.repeat().grid().is_some() || self.keys_elsewhere() || self.studio.engine.session().track(t).is_none() {
            return None;
        }
        let (root, mode) = self.studio.key();
        let notes = ROWS.iter().flat_map(|r| r.iter()).filter(|c| !self.drum_takes(**c)).filter_map(|c| match act(*c)? {
            KeyAct::Note { octave, step } => Some((*c, pitch(root, &mode, k.feel.octave + octave, step)?)),
            _ => None,
        });
        Some(Table { window, channel: self.studio.audition_channel(t), velocity: k.feel.velocity, notes: notes.collect() })
    }

    /// The instrument being edited changed, or the transport stopped: the held notes end.
    pub(super) fn keys_follow(&mut self) {
        if self.rolls_ui.keys.track.is_some_and(|h| h != self.studio.synth) {
            self.release_computer_keys();
        }
        // The grid may be another.
        self.repeat_follow();
    }

    /// A name typed while caps lock plays notes is lowercase, as the app's names are.
    pub(super) fn lock_lower(&self, m: Message) -> Message {
        if !self.rolls_ui.keys.on {
            return m;
        }
        use super::{gallery::GalleryMsg, perf::PerfMsg, piano_room::RoomMsg, piano_room::presets::PresetMsg};
        use super::{project_panel::PanelMsg, sections::SectionMsg, sessions::SessMsg, super_matrix::SuperMsg};
        match m {
            Message::NameInput(s) => Message::NameInput(s.to_lowercase()),
            Message::Section(SectionMsg::Name(s)) => Message::Section(SectionMsg::Name(s.to_lowercase())),
            Message::Perf(PerfMsg::Name(id, s)) => Message::Perf(PerfMsg::Name(id, s.to_lowercase())),
            Message::Sess(SessMsg::NameInput(s)) => Message::Sess(SessMsg::NameInput(s.to_lowercase())),
            Message::Project(PanelMsg::TagInput(s)) => Message::Project(PanelMsg::TagInput(s.to_lowercase())),
            Message::Super(SuperMsg::Name(s)) => Message::Super(SuperMsg::Name(s.to_lowercase())),
            Message::Gallery(GalleryMsg::RenameInput(s)) => Message::Gallery(GalleryMsg::RenameInput(s.to_lowercase())),
            Message::Room(RoomMsg::Preset(PresetMsg::Text(s))) => Message::Room(RoomMsg::Preset(PresetMsg::Text(s.to_lowercase()))),
            m => m,
        }
    }
}

#[cfg(test)]
mod tests;
