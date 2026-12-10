//! The computer keyboard as a MIDI keyboard (the toggle in a piano roll instrument's header),
//! with Ableton's layout, by the keys' places (so a German or French keyboard plays the same
//! shape): A S D F G H J K L ; ' are the white keys from c, W E T Y U O P the black keys
//! between them; Z and X an octave down and up, C and V the velocity 20 down and up.
//!
//! While it is on those keys play and none of their shortcuts act; with cmd, ctrl or alt they
//! are shortcuts as ever, and the digits (the drum row mutes), space, the arrows, escape and
//! delete keep theirs. A focused text field takes its typing first: nothing plays then.
//!
//! The notes go to the instrument being edited (`Studio::synth`: the piano roll instrument
//! being edited, else the canvas instrument in front), on the app's own MIDI port like the
//! auditions. On a piano roll instrument the octave follows its lane: the lowest c the lane
//! shows, and Z and X move the lane by an octave. A held note ends when its key is let go, and
//! on every way out: the toggle off, another instrument edited, the transport stopping, the
//! window losing focus, another project opening.

use super::Tangents;
use crate::model::notes::{PITCH_MAX, rows};
use iced::keyboard::{self, key::Code, key::Physical};
use soundcraft_engine::model::TrackId;

/// Velocity at first, and the step of C and V.
pub const VELOCITY: u8 = 100;
const VELOCITY_STEP: u8 = 20;
/// The octave of a canvas instrument at first (c3, pitch 48).
const OCTAVE: i8 = 3;

/// The semitone above the base c that a key plays (Ableton's layout, by place).
pub fn semitone(code: Code) -> Option<u8> {
    Some(match code {
        Code::KeyA => 0,
        Code::KeyW => 1,
        Code::KeyS => 2,
        Code::KeyE => 3,
        Code::KeyD => 4,
        Code::KeyF => 5,
        Code::KeyT => 6,
        Code::KeyG => 7,
        Code::KeyY => 8,
        Code::KeyH => 9,
        Code::KeyU => 10,
        Code::KeyJ => 11,
        Code::KeyK => 12,
        Code::KeyO => 13,
        Code::KeyL => 14,
        Code::KeyP => 15,
        Code::Semicolon => 16,
        Code::Quote => 17,
        _ => return None,
    })
}

/// What a key does while the computer keyboard plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAct {
    Note(u8),
    Octave(i8),
    Velocity(bool),
}

pub fn act(code: Code) -> Option<KeyAct> {
    if let Some(s) = semitone(code) {
        return Some(KeyAct::Note(s));
    }
    Some(match code {
        Code::KeyZ => KeyAct::Octave(-1),
        Code::KeyX => KeyAct::Octave(1),
        Code::KeyC => KeyAct::Velocity(false),
        Code::KeyV => KeyAct::Velocity(true),
        _ => return None,
    })
}

/// The octave (c4 is 60, so octave `n` starts at pitch 12(n + 1)) of the lowest c at or above
/// `pitch`.
pub fn octave_above(pitch: i32) -> i8 {
    let c = (pitch + 11).div_euclid(12) * 12;
    i8::try_from(c / 12 - 1).unwrap_or(OCTAVE).clamp(-1, 9)
}

pub struct ComputerKeys {
    pub on: bool,
    /// A canvas instrument's octave (a piano roll instrument's follows its lane).
    pub octave: i8,
    pub velocity: u8,
    /// Keys down: (key, pitch, channel 1-based).
    held: Vec<(Code, u8, u8)>,
    /// The instrument the held notes play on.
    track: Option<TrackId>,
}

impl Default for ComputerKeys {
    fn default() -> Self {
        ComputerKeys { on: false, octave: OCTAVE, velocity: VELOCITY, held: Vec::new(), track: None }
    }
}

impl ComputerKeys {
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.held.len()
    }
}

impl Tangents {
    /// The computer keyboard on or off (off lets go of its notes).
    pub(super) fn toggle_computer_keys(&mut self) {
        let k = &mut self.rolls_ui.keys;
        k.on = !k.on;
        if !k.on {
            self.release_computer_keys();
        }
    }

    /// Ends every note the computer keyboard holds.
    pub(super) fn release_computer_keys(&mut self) {
        for (_, pitch, channel) in std::mem::take(&mut self.rolls_ui.keys.held) {
            self.audition.key_up(channel, pitch);
        }
        self.rolls_ui.keys.track = None;
    }

    /// The octave the keys play now.
    pub(super) fn keys_octave(&self) -> i8 {
        let t = self.studio.synth;
        if !self.studio.is_roll_track(t) {
            return self.rolls_ui.keys.octave;
        }
        let (scroll, row_h) = self.roll_view_of(t);
        let h = self.lane_height(t);
        let bottom = i32::from(PITCH_MAX) - ((scroll + h - 1.0) / row_h).floor() as i32;
        octave_above(bottom)
    }

    /// The hint under the toggle: "octave 3 · velocity 100".
    pub(super) fn keys_hint(&self) -> String {
        format!("octave {} · velocity {}", self.keys_octave(), self.rolls_ui.keys.velocity)
    }

    /// A key event for the computer keyboard; Some when it took it (no shortcut acts then).
    pub(super) fn computer_key(&mut self, event: &keyboard::Event) -> Option<()> {
        match event {
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } => {
                let i = self.rolls_ui.keys.held.iter().position(|h| h.0 == *code)?;
                let (_, pitch, channel) = self.rolls_ui.keys.held.swap_remove(i);
                self.audition.key_up(channel, pitch);
                Some(())
            }
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat, .. } => {
                if !self.rolls_ui.keys.on || modifiers.command() || modifiers.control() || modifiers.alt() {
                    return None;
                }
                let a = act(*code)?;
                if *repeat {
                    return Some(());
                }
                match a {
                    KeyAct::Note(s) => self.key_note(*code, s),
                    KeyAct::Octave(d) => self.keys_octave_by(d),
                    KeyAct::Velocity(up) => {
                        let v = &mut self.rolls_ui.keys.velocity;
                        *v = if up { v.saturating_add(VELOCITY_STEP).min(127) } else { v.saturating_sub(VELOCITY_STEP).max(1) };
                    }
                }
                Some(())
            }
            _ => None,
        }
    }

    fn key_note(&mut self, code: Code, semitone: u8) {
        let t = self.studio.synth;
        if self.studio.engine.session().track(t).is_none() {
            return;
        }
        // Another instrument than the one the held notes play on: those end first.
        if self.rolls_ui.keys.track.is_some_and(|h| h != t) {
            self.release_computer_keys();
        }
        let pitch = i32::from(self.keys_octave() + 1) * 12 + i32::from(semitone);
        let Ok(pitch) = u8::try_from(pitch) else { return };
        if pitch > 127 {
            return;
        }
        let channel = self.studio.audition_channel(t);
        let velocity = self.rolls_ui.keys.velocity;
        self.audition.key_down(channel, pitch, velocity);
        let k = &mut self.rolls_ui.keys;
        k.held.push((code, pitch, channel));
        k.track = Some(t);
    }

    /// Z and X: an octave down or up (a piano roll instrument's lane moves by one).
    fn keys_octave_by(&mut self, d: i8) {
        let t = self.studio.synth;
        if !self.studio.is_roll_track(t) {
            let k = &mut self.rolls_ui.keys;
            k.octave = (k.octave + d).clamp(-1, 8);
            return;
        }
        let (scroll, row_h) = self.roll_view_of(t);
        let most = (rows() * row_h - self.lane_height(t)).max(0.0);
        let scroll = (scroll - f32::from(d) * 12.0 * row_h).clamp(0.0, most);
        self.set_roll_view(t, (scroll, row_h));
    }

    /// The instrument being edited changed, or the transport stopped: the held notes end.
    pub(super) fn keys_follow(&mut self) {
        if self.rolls_ui.keys.track.is_some_and(|h| h != self.studio.synth) {
            self.release_computer_keys();
        }
    }
}

#[cfg(test)]
mod tests;
