//! Note repeat on the computer keyboard (see `computer_keys`): a modifier held with a note key
//! strikes the note again and again on the instrument's grid.
//!
//! | held | on a 1/16 grid |
//! |---|---|
//! | alt | sixteenths: the grid |
//! | ctrl | eighths: half as many (with alt too) |
//! | shift | sixteenth triplets (with alt too) |
//! | ctrl shift | eighth triplets |
//!
//! A triplet grid is triplets already: shift changes nothing there. The strikes are the audio
//! thread's (see `soundcraft_playback::repeat`), on their very samples: with the transport
//! running on the song's lines, from the next one on; stopped, at once and then in the
//! project's tempo. It tells of each strike, for the events lane and the canvas' round (see
//! `live_keys::Struck`). Here only what is held is told, and the shortcuts kept away meanwhile.

use super::Tangents;
use super::computer_keys::{KeyAct, act};
use crate::model::grid::Grid;
use iced::keyboard::{self, Key, Modifiers, key::Named, key::Physical};
use soundcraft_playback::repeat::RepeatGrid;

/// How the held modifiers repeat a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    /// Half as many as the grid's (ctrl).
    pub half: bool,
    /// Triplets of it (shift).
    pub triplet: bool,
}

/// (Cmd's shortcuts are no rate, shift with it or not.)
pub fn rate(m: Modifiers) -> Option<Rate> {
    (!m.logo() && (m.alt() || m.control() || m.shift())).then(|| Rate { half: m.control(), triplet: m.shift() })
}

/// The bars a repeat's lines are counted over.
pub const BARS: u32 = 4;

/// The lines of `grid` at `rate`, in bars of `bar` ticks. Over four bars, so that half of any
/// grid's triplets is a whole number.
pub fn lines(grid: Grid, bar: i64, rate: Rate) -> Option<RepeatGrid> {
    let threes = if grid.triplet || rate.triplet { 3 } else { 2 };
    let n = grid.den.max(1) * threes * if rate.half { 1 } else { 2 };
    Some(RepeatGrid { n, cycle: u32::try_from(bar.max(1) * i64::from(BARS)).ok()? })
}

impl Tangents {
    /// Every key event: the modifiers held now.
    pub(super) fn repeat_mods(&mut self, event: &keyboard::Event) {
        let mods = match event {
            keyboard::Event::ModifiersChanged(m) => *m,
            keyboard::Event::KeyPressed { modifiers, .. } | keyboard::Event::KeyReleased { modifiers, .. } => *modifiers,
        };
        if mods != self.rolls_ui.keys.mods {
            self.rolls_ui.keys.mods = mods;
            self.repeat_follow();
        }
    }

    /// The lines the held notes are to be struck on (None: they are held as played).
    pub(super) fn repeat_lines(&self) -> Option<RepeatGrid> {
        let k = &self.rolls_ui.keys;
        let r = rate(k.mods).filter(|_| k.on)?;
        lines(self.grid_of(k.track.unwrap_or(self.studio.synth)), self.studio.ticks_per_bar(), r)
    }

    /// The audio thread told what the held keys do now: the grid or the modifiers may have
    /// changed.
    pub(super) fn repeat_follow(&mut self) {
        let lines = self.repeat_lines().filter(|_| !self.rolls_ui.keys.held.is_empty());
        let on = self.audition.repeat().grid().is_some();
        match lines {
            Some(g) => {
                self.audition.repeat().set_grid(Some(g));
                if !on {
                    self.repeat_held();
                }
            }
            None if on => {
                // The modifier let go: the keys still down are silent.
                self.audition.repeat().set_grid(None);
                for k in &mut self.rolls_ui.keys.held {
                    k.sounds = false;
                    self.audition.repeat().let_go(k.channel.clamp(1, 16) - 1, k.pitch);
                    self.live.quiet(k.channel, k.pitch);
                }
            }
            None => {}
        }
    }

    /// Every key down repeats (at the velocity set now).
    pub(super) fn repeat_held(&mut self) {
        let velocity = self.rolls_ui.keys.feel.velocity;
        for k in &mut self.rolls_ui.keys.held {
            self.audition.key_repeat(k.channel, k.pitch, velocity, k.sounds);
        }
    }

    /// Whether `event` is a key pressed with alt, ctrl or shift (and not cmd) while a note key is
    /// down.
    pub(super) fn repeat_holds(&self, event: &keyboard::Event) -> bool {
        let keyboard::Event::KeyPressed { modifiers, .. } = event else { return false };
        !self.rolls_ui.keys.held.is_empty() && rate(*modifiers).is_some()
    }

    /// A modifier is held with a note key down: every key press is note input's but space and
    /// escape, cmd's shortcuts, and an armed drum track's pads. Some when it was.
    pub(super) fn repeat_press(&mut self, event: &keyboard::Event) -> Option<()> {
        if !self.repeat_holds(event) {
            return None;
        }
        let keyboard::Event::KeyPressed { key, physical_key: Physical::Code(code), .. } = event else { return None };
        if matches!(key, Key::Named(Named::Space | Named::Escape)) || self.drum_takes(*code) {
            return None;
        }
        if act(*code).is_some() {
            return self.key_act(event);
        }
        Some(())
    }

    /// Whether a key pressed with `m` and nothing held yet begins a repeated note (`a`: what the
    /// key does): cmd (ctrl off macOS) keeps its shortcuts, the arrows with a modifier theirs.
    pub(super) fn repeat_begins(m: Modifiers, a: KeyAct) -> bool {
        !m.command() && matches!(a, KeyAct::Note { .. })
    }
}

#[cfg(test)]
mod tests;
