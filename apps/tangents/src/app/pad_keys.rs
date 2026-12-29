//! A gamepad's general controls: its d-pad and its four face buttons, on every connected pad
//! (each can be switched off in the settings, by its name, kept in the prefs). Named as on a
//! PlayStation pad and read by position on any other (cross the bottom one, triangle the top,
//! square the left, circle the right: an Xbox pad's A, Y, X, B).
//!
//! - **d-pad left / right**: the previous / next mixer channel, the inspector following: the
//!   order and wrap of ctrl+tab (the instruments, the audio, piano roll and drum tracks, main;
//!   an aux, reached from main's inspector, steps as main does), the hotspots (see `hotspots`)
//!   the leftmost stop.
//! - **d-pad up / down**: the active track through the order on the screen: the canvas's
//!   instruments, then the lanes under it (audio, piano roll and drum tracks, top to bottom); it
//!   stops at the ends (from main or an aux, down is the first, up the last). The canvas shows
//!   the instrument (its shapes scrolled into view); the lanes' area scrolls to the lane.
//!   Neither direction is an edit (no undo step). Each step names the channel in a toast.
//! - **cross**: the active channel's mute; **triangle**: its solo (each an undo step, as with
//!   the mouse; main has neither).
//! - **square**: play / pause; while a recording runs (an automation take, or a session), it
//!   stops it.
//! - **circle**: record. With the pad held by a device panel (its gamepad icon lit): the first
//!   press opens the automation recording helper (see `movement`) on every parameter the
//!   panel's layout drives (with gyro → sends on, the two sends too); the second starts it with
//!   the helper's settings; square or circle stops it (armed and not yet moving: calls it off),
//!   and the helper shows the take, one curve per parameter that moved. Circle on a shown take
//!   closes the helper (keeping it); the next opens a new one. With the pad held by no panel:
//!   the first press arms the toolbar's session recording (its readout shows), the second starts
//!   it by starting playback when stopped (playing, it begins at the loop's next start anyway),
//!   square or circle ends it.
//!
//! **Not taken from the matrix.** A button an enabled matrix row reads (and that no panel
//! suspends) is the matrix's: its general control does nothing. While a panel holds the pad,
//! its rows wait (see `pad_map`), and these controls work; no panel's layout uses the face buttons,
//! and only tg-plate's the d-pad (its thickness and material: see `plate_pad`). Presses are queued by the hub (`controls::Hub::take_presses`),
//! so a quick tap between two ticks is not lost; the window ticks quickly while a pad with
//! these controls on is connected.

use super::movement::PadRec;
use super::{Message, Tangents};
use crate::controls::pads::canonical;
use crate::controls::{Control, PadButton, PadInput};
use crate::model::matrix::{Target, What};
use crate::model::mix::Channel;
use iced::Task;
use std::time::Instant;

/// The lanes' scrolling area (under the canvas or piano roll).
pub const LANES: &str = "tangents-lanes";

/// The buttons the general controls use.
pub const KEYS: [PadButton; 8] = [
    PadButton::DPadLeft,
    PadButton::DPadRight,
    PadButton::DPadUp,
    PadButton::DPadDown,
    PadButton::South,
    PadButton::North,
    PadButton::West,
    PadButton::East,
];

impl Tangents {
    /// Whether pad `name`'s general controls are on.
    pub(super) fn pad_keys_on(&self, name: &str) -> bool {
        !self.ctl.controls.settings().pad_keys_off.contains(&canonical(name))
    }

    /// Whether a connected pad listens (its presses wake the app: see `wake`).
    #[cfg(test)]
    pub(super) fn pads_listen(&self) -> bool {
        self.ctl.status.pads.iter().any(|p| self.pad_keys_on(&p.name))
    }

    /// Whether an enabled matrix row reads `button` of pad `pad` (and no panel suspends it).
    fn pad_key_claimed(&self, pad: &str, button: PadButton) -> bool {
        self.projects.meta.matrix.rows.iter().filter(|r| r.enabled).filter_map(|r| r.source.control()).any(|c| match c {
            Control::Pad { pad: p, input: PadInput::Button { button: b } } => {
                *b == button && p.as_deref().is_none_or(|p| canonical(p) == canonical(pad)) && self.held_by(c).is_none()
            }
            _ => false,
        })
    }

    /// At each tick: the pads as they are, and the presses since the last one, as messages.
    pub(super) fn pad_keys_tick(&mut self) -> Vec<Message> {
        if self.pad_map.shown.is_none() {
            self.ctl.status.pads = self.ctl.controls.status().pads;
        }
        let mut out = Vec::new();
        for c in self.ctl.controls.hub.take_presses() {
            let Control::Pad { pad: Some(pad), input: PadInput::Button { button } } = c else { continue };
            // A tg-plate's own buttons (the d-pad among them), while it holds the pad.
            if let Some(struck) = self.plate_pad_press(&pad, button) {
                out.extend(struck);
                continue;
            }
            if KEYS.contains(&button) && self.pad_keys_on(&pad) && !self.pad_key_claimed(&pad, button) {
                out.push(Message::PadKey(pad, button));
            }
        }
        out
    }

    /// A general control pressed on pad `pad`.
    pub(super) fn pad_key(&mut self, pad: &str, button: PadButton) -> Task<Message> {
        match button {
            PadButton::DPadLeft | PadButton::DPadRight => {
                self.mix(super::mixer::MixMsg::CycleTab(button == PadButton::DPadRight));
                if self.view.hotspots {
                    self.toast("hotspots".into());
                } else {
                    self.name_channel();
                }
            }
            PadButton::DPadUp | PadButton::DPadDown => return self.step_lane(button == PadButton::DPadDown),
            PadButton::South | PadButton::North => self.pad_mute_solo(button == PadButton::North),
            PadButton::West => return self.pad_square(),
            PadButton::East => return self.pad_circle(pad),
            _ => {}
        }
        Task::none()
    }

    fn toast(&mut self, words: String) {
        self.status = Some((words, Instant::now()));
    }

    /// The active channel named in a toast.
    fn name_channel(&mut self) {
        let ch = self.tab();
        let words = self.channel_name(ch);
        self.toast(words);
    }

    /// The order up and down: the canvas's instruments, then the lanes under it.
    pub(super) fn lane_order(&self) -> Vec<Channel> {
        self.tab_order().into_iter().filter(|c| !matches!(c, Channel::Main | Channel::Aux(_))).collect()
    }

    /// One step up or down the lanes; the canvas or the lanes' area shows it.
    fn step_lane(&mut self, down: bool) -> Task<Message> {
        let order = self.lane_order();
        let Some(last) = order.len().checked_sub(1) else { return Task::none() };
        let next = match order.iter().position(|c| *c == self.tab()) {
            Some(i) if down => (i + 1).min(last),
            Some(i) => i.saturating_sub(1),
            None if down => 0,
            None => last,
        };
        let ch = order[next];
        self.set_tab(ch);
        self.name_channel();
        if let Channel::Inst(i) = ch {
            self.show_instrument(i);
            return Task::none();
        }
        // The lanes' area scrolled in proportion to the lane's place among them.
        let lanes: Vec<Channel> = order.iter().filter(|c| !matches!(c, Channel::Inst(_))).copied().collect();
        let Some(k) = lanes.iter().position(|c| *c == ch) else { return Task::none() };
        let y = if lanes.len() > 1 { k as f32 / (lanes.len() - 1) as f32 } else { 0.0 };
        iced::widget::operation::snap_to(LANES, iced::widget::operation::RelativeOffset { x: 0.0, y })
    }

    fn pad_mute_solo(&mut self, solo: bool) {
        let ch = self.tab();
        let name = self.channel_name(ch);
        let Some(t) = self.studio.channel_track(ch) else {
            self.toast(format!("{name} has no {}", if solo { "solo" } else { "mute" }));
            return;
        };
        if solo {
            self.mix(super::mixer::MixMsg::Solo(ch));
            let on = self.studio.soloed(t);
            self.toast(format!("{name} {}", if on { "soloed" } else { "solo off" }));
        } else {
            self.mix(super::mixer::MixMsg::Mute(ch));
            let on = self.studio.muted(t);
            self.toast(format!("{name} {}", if on { "muted" } else { "unmuted" }));
        }
    }

    /// Square: a running recording stopped, else play / pause.
    fn pad_square(&mut self) -> Task<Message> {
        if self.pad_rec() == PadRec::Taking {
            self.move_space();
            return Task::none();
        }
        if self.sess.live.as_ref().is_some_and(super::sessions::Live::recording) {
            return self.sess_msg(super::sessions::SessMsg::Toggle);
        }
        self.toggle_play();
        Task::none()
    }

    /// The parameters the panel holding pad `pad` drives (its layout's, and its gyro's sends).
    pub(super) fn pad_targets(&self, pad: &str) -> Option<Vec<Target>> {
        let h = self.pad_holder().filter(|h| canonical(&h.pad) == canonical(pad))?;
        let Some(l) = super::pad_map::layout(&h.layout) else { return Some(self.panel_targets(&h.layout, super::pad_map::seat_of(&h))) };
        let slot = super::pad_map::slot_of(h.slot, &h.layout);
        let params = l.bindings.iter().map(|b| b.param).chain(l.by_hand.iter().flat_map(|b| b.params).copied());
        let mut out: Vec<Target> =
            params.map(|p| Target { track: h.track, what: What::Param { slot: slot.clone(), param: p.to_string() } }).collect();
        if h.gyro {
            out.extend(super::pad_map::GYRO.iter().map(|(_, n)| Target { track: h.track, what: What::Send { n: *n } }));
        }
        Some(out)
    }

    /// Circle: record (see the module notes).
    fn pad_circle(&mut self, pad: &str) -> Task<Message> {
        let rec = self.pad_rec();
        if rec == PadRec::Taking {
            self.move_space();
            return Task::none();
        }
        if let Some(targets) = self.pad_targets(pad) {
            match rec {
                PadRec::Setup => self.start_pad_take(),
                PadRec::Shown => self.close_move_panel(),
                _ => {
                    self.open_rec_helper(targets);
                    self.toast("record the pad: ○ starts · □ or ○ stops".into());
                }
            }
            return Task::none();
        }
        match &self.sess.live {
            None => {
                let task = self.sess_msg(super::sessions::SessMsg::Toggle);
                if self.sess.live.is_some() {
                    self.toast("session armed: ○ starts · □ or ○ ends".into());
                }
                task
            }
            Some(l) if l.recording() => self.sess_msg(super::sessions::SessMsg::Toggle),
            Some(_) if self.player.is_playing() => {
                self.toast("the session begins at the loop's next start".into());
                Task::none()
            }
            Some(_) => {
                // Play is a first move: the session begins with playback.
                self.toggle_play();
                Task::none()
            }
        }
    }
}

#[cfg(test)]
mod tests;
