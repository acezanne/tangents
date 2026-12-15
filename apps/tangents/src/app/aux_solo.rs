//! Main's aux solo: the aux returns alone in main, the tracks' dry signal taken out after their
//! sends (so the returns keep being fed). A sound parameter of main's (see
//! `soundcraft_mix::aux_solo` for how the mixer plays it): saved in the tangents file (main's
//! track settings; absent, as in an older project: off), each switch an undo step, a target of
//! the matrix (rows, a drawn shape, a recorded take, controllers, a gamepad or the phone through
//! the matrix) and of a lane on main's track. A bounce plays it as playback does.
//!
//! **The switch** sits by the "aux sends" heading in main's inspector. It shows it as it sounds
//! (driven by the matrix or a lane, or held by the key), its press switches the setting, its
//! right click is its automation menu, as any control's.
//!
//! **The hold key** is the key left of 1 (by its place: ` on a US keyboard, ^ on a German one),
//! and the key left of Z on an ISO keyboard (< on a German one): on while held, as it was when
//! let go. Not with a modifier (shift ` is the chord field's "off"), not while a text field
//! types, not again from the key's repeat; the window losing focus lets it go. Held, it is the
//! hand on the control: it wins over rows on it until let go (the app's rule for any control),
//! and a take recording the switch records it on at the press and off at the release.

use crate::ui::theme::Typeset as _;
use super::mixer::MixMsg;
use super::{Message, Tangents};
use crate::model::matrix::{Target, What};
use crate::model::settings;
use crate::ui::switch::{Switch, SwitchInput};
use crate::ui::theme::{self, TEXT_SM};
use iced::keyboard::{self, key::Code, key::Physical};
use iced::widget::{container, row, text, tooltip};
use iced::{Alignment, Element};

/// The hold keys, by their place on the keyboard.
pub const HOLD_KEYS: [Code; 2] = [Code::Backquote, Code::IntlBackslash];
/// The hold key as the help and the tooltip name it, the same on every layout.
pub const HOLD_KEY: &str = "key left of 1";

/// The hold key: whether it holds the aux solo on, and by which key.
#[derive(Default)]
pub struct AuxHold {
    pub on: bool,
    key: Option<Code>,
}

impl Tangents {
    /// Main's aux solo as set (off without a main track).
    pub(super) fn aux_solo_set(&self) -> bool {
        self.studio.main_track().is_some_and(|t| settings::of(&self.projects.meta.tracks, t.0).aux_solo)
    }

    /// Where nothing else decides it: as set, or on while the key holds it.
    pub(super) fn aux_solo_rest(&self) -> bool {
        self.aux_solo_set() || self.aux_hold.on
    }

    /// The matrix's target (none until main has a track).
    pub(super) fn aux_solo_target(&self) -> Option<Target> {
        self.studio.main_track().map(|t| Target { track: t.0, what: What::AuxSolo })
    }

    /// Main's aux solo lane, if it plays.
    fn aux_solo_lane(&self) -> Option<&soundcraft_engine::model::AutomationLane> {
        let t = self.studio.main_track()?;
        soundcraft_mix::aux_solo_lane(self.studio.engine.session().track(t)?)
    }

    /// Whether the matrix (an enabled row) or a lane decides it.
    pub(super) fn aux_solo_driven(&self) -> bool {
        let rows = self
            .aux_solo_target()
            .is_some_and(|t| self.projects.meta.matrix.rows.iter().any(|r| r.enabled && r.targets.iter().any(|l| l.target == t)));
        rows || self.aux_solo_lane().is_some()
    }

    /// As it sounds now: the hand's, the rows' at the playhead, the lane's, else as it rests.
    pub(super) fn aux_solo_sounds(&self) -> bool {
        let Some(t) = self.aux_solo_target() else { return self.aux_solo_rest() };
        if self.matrix.hand.iter().any(|(h, _)| *h == t) {
            return self.aux_solo_rest();
        }
        if let Some(v) = self.moved_target(&t) {
            return v >= 0.5;
        }
        match self.aux_solo_lane() {
            Some(l) => l.value_at(self.player.position(), 0.0) >= 0.5,
            None => self.aux_solo_rest(),
        }
    }

    pub(super) fn aux_solo_msg(&mut self, input: SwitchInput) {
        match input {
            SwitchInput::Press => self.set_aux_solo(!self.aux_solo_set()),
            SwitchInput::Hold(on) => {
                self.aux_hold.on = on;
                if !on {
                    self.aux_hold.key = None;
                }
                self.apply_matrix();
            }
            SwitchInput::Release | SwitchInput::Context(_) => {}
        }
    }

    /// Sets it (main's track made first if need be), one undo step.
    fn set_aux_solo(&mut self, on: bool) {
        let key = self.studio.gesture("aux solo");
        let r = self.studio.track_for_edit(&key, crate::model::mix::Channel::Main);
        let r = r.and_then(|t| {
            let mut all = self.projects.meta.tracks.clone();
            let mut s = settings::of(&all, t.0);
            s.aux_solo = on;
            settings::put(&mut all, t.0, s);
            self.projects.set_tracks(all);
            let mark = self.new_mark();
            self.mark_settings(&key, mark)
        });
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    /// The hold key's press or release as the switch's message (None: not the hold key, or its
    /// repeat, or with a modifier). Its repeats are taken (`Some(None)`) and do nothing.
    pub(super) fn aux_hold_key(&mut self, event: &keyboard::Event) -> Option<Option<Message>> {
        let axes: Vec<Vec<Target>> = self.aux_solo_target().map(|t| vec![vec![t]]).unwrap_or_default();
        let hold = |on| Some(Some(super::bind::switch_msg(axes.clone(), None, SwitchInput::Hold(on), Message::Mix(MixMsg::AuxSolo(SwitchInput::Hold(on))))));
        match event {
            keyboard::Event::KeyPressed { physical_key: Physical::Code(code), modifiers, repeat, .. } if HOLD_KEYS.contains(code) => {
                if !modifiers.is_empty() {
                    return None;
                }
                if *repeat || self.aux_hold.on {
                    return Some(None);
                }
                self.aux_hold.key = Some(*code);
                hold(true)
            }
            keyboard::Event::KeyReleased { physical_key: Physical::Code(code), .. } if self.aux_hold.key == Some(*code) => hold(false),
            _ => None,
        }
    }

    /// The window lost focus: the key lets go.
    pub(super) fn aux_hold_lost(&self) -> Option<Message> {
        self.aux_hold.on.then(|| super::bind::aux_switch(self, SwitchInput::Hold(false), None))
    }

    /// The switch as a host (its auto-automate lane opens under the "aux sends" heading).
    pub(super) fn aux_solo_host(&self) -> super::autoauto::HostAt {
        super::autoauto::RowAt::place("aux solo", crate::model::mix::Channel::Main)
    }

    /// The switch and its words, for the "aux sends" heading.
    pub(super) fn aux_solo_switch(&self) -> Element<'_, Message> {
        let on = self.aux_solo_sounds();
        let axes = self.aux_solo_target().map(|t| vec![vec![t]]).unwrap_or_default();
        let sw = self.bound_switch(axes, Some(self.aux_solo_host()), Switch { on, driven: self.aux_solo_driven() }, |i| Message::Mix(MixMsg::AuxSolo(i)));
        let words = text("returns only").type_size(TEXT_SM).color(if on { theme::text() } else { theme::text_dim() });
        let says = format!("hear the aux returns alone (the dry signal leaves main) · hold the {HOLD_KEY} · right click: automate");
        tooltip(
            row![sw, words].spacing(6).align_y(Alignment::Center),
            container(text(says).type_size(theme::CAPTION)).padding([4, 8]).max_width(300).style(theme::popover),
            tooltip::Position::Bottom,
        )
        .gap(4)
        .into()
    }
}

#[cfg(test)]
mod tests;
