//! The toolbar's add menu opens on hover.
//!
//! The pointer resting on the add "+" for [`OPEN_AFTER`] opens its menu (passing over it on the
//! way elsewhere does not). The menu stays while the pointer is on the button or the menu;
//! leaving both, it closes [`CLOSE_AFTER`] later, unless the pointer comes back first (the gap
//! between button and menu is crossed in that time). Escape and choosing an option close it as
//! before. A click still opens it (and on a menu hover opened, keeps it rather than closing
//! it); the `a` key and the context menu's paths are unchanged.
//!
//! Hover never opens it while something else holds the pointer or the screen: a drag or other
//! gesture, another popup, a context or automation menu, pick mode, a dialog, or a take, an
//! automation take or a session being recorded.

use super::{Message, Tangents};
use crate::state::Popup;
use iced::Task;
use std::time::{Duration, Instant};

/// How long the pointer rests on the button before the menu opens.
pub const OPEN_AFTER: Duration = Duration::from_millis(140);
/// How long after the pointer left both button and menu the menu closes.
pub const CLOSE_AFTER: Duration = Duration::from_millis(320);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddHoverMsg {
    /// The pointer onto (true) or off the button, or the menu.
    Button(bool),
    Panel(bool),
    /// The button pressed.
    Press,
}

/// What the pointer has been doing round the add button.
#[derive(Debug, Default)]
pub struct AddHover {
    over_button: bool,
    over_panel: bool,
    /// The pointer came onto the button then (the menu closed): it opens [`OPEN_AFTER`] later.
    open_at: Option<Instant>,
    /// The pointer left both then (the menu open): it closes [`CLOSE_AFTER`] later.
    close_at: Option<Instant>,
    /// The open menu was opened by hover (a press keeps it then).
    by_hover: bool,
}

/// What [`AddHover::due`] says is to happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Nothing,
    Open,
    Close,
}

impl AddHover {
    /// The pointer onto or off the button or the menu at `now`; `open`: the menu is.
    pub fn moved(&mut self, m: AddHoverMsg, now: Instant, open: bool) {
        match m {
            AddHoverMsg::Button(on) => self.over_button = on,
            AddHoverMsg::Panel(on) => self.over_panel = on,
            AddHoverMsg::Press => return,
        }
        if self.over_button || self.over_panel {
            self.close_at = None;
            if !open && self.over_button && self.open_at.is_none() {
                self.open_at = Some(now);
            }
        } else {
            self.open_at = None;
            if open {
                self.close_at = Some(now);
            }
        }
    }

    /// The button pressed (the menu `open` or not): whether the press should go on to toggle
    /// the menu. On a menu hover opened it does not: the menu stays, as if pinned (a second
    /// press closes it).
    pub fn press(&mut self, open: bool) -> bool {
        self.open_at = None;
        if open && self.by_hover {
            self.by_hover = false;
            return false;
        }
        true
    }

    /// What is due at `now`: `open`, the menu is; `allowed`, hover may open it now.
    pub fn due(&mut self, now: Instant, open: bool, allowed: bool) -> Due {
        if open {
            self.open_at = None;
            if self.close_at.is_some_and(|t| now.duration_since(t) >= CLOSE_AFTER) {
                self.close_at = None;
                self.by_hover = false;
                return Due::Close;
            }
            return Due::Nothing;
        }
        // Closed (by any way): the menu is gone from under the pointer, nothing to close.
        self.close_at = None;
        self.by_hover = false;
        self.over_panel = false;
        let Some(t) = self.open_at else { return Due::Nothing };
        if now.duration_since(t) < OPEN_AFTER {
            return Due::Nothing;
        }
        self.open_at = None;
        if allowed && self.over_button {
            self.by_hover = true;
            return Due::Open;
        }
        Due::Nothing
    }

    /// A timer is running (the app ticks often enough to keep it).
    pub fn busy(&self) -> bool {
        self.open_at.is_some() || self.close_at.is_some()
    }
}

impl Tangents {
    /// Whether hover may open the add menu now (see the module's notes).
    pub(super) fn add_hover_allowed(&self) -> bool {
        self.view.popup.is_none()
            && self.ctx.menu.is_none()
            && self.ctx.picking.is_none()
            && self.movement.menu.is_none()
            && self.movement.panel.is_none()
            && self.kits.editor.is_none()
            && self.midi_drop.dialog.is_none()
            && self.bring.dialog.is_none()
            && !self.gesture_in_progress()
            && self.can_jump()
            && !self.sess.live.as_ref().is_some_and(|l| l.recording())
    }

    pub(super) fn add_hover_msg(&mut self, m: AddHoverMsg) -> Task<Message> {
        let open = self.view.popup == Some(Popup::Add);
        if m == AddHoverMsg::Press {
            if self.add_hover.press(open) {
                return self.update(Message::Toggle(Popup::Add));
            }
            return Task::none();
        }
        self.add_hover.moved(m, std::time::Instant::now(), open);
        self.add_hover_tick(std::time::Instant::now())
    }

    /// Opens or closes the menu when its time comes.
    pub(super) fn add_hover_tick(&mut self, now: Instant) -> Task<Message> {
        let open = self.view.popup == Some(Popup::Add);
        let allowed = self.add_hover_allowed();
        match self.add_hover.due(now, open, allowed) {
            Due::Open | Due::Close => self.update(Message::Toggle(Popup::Add)),
            Due::Nothing => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests;
