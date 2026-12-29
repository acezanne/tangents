//! The keys between the screens (welcome, piano room, main), through the same ways as their
//! buttons (the way-back dots, the room's tile, the welcome screen's "back") and their slides:
//!
//! - **cmd ⌫** (ctrl ⌫ off macOS): back, one step toward the welcome screen (from the main
//!   screen or the room; on the welcome screen nothing).
//! - **shift cmd ⌫**: forward again, to the screen just left.
//! - **cmd 1 / 2 / 3**: the welcome screen, the piano room, the main screen (the project open
//!   behind the welcome screen: none open, nothing). Between the room and the main screen the
//!   way goes by the welcome screen: one slide, then the next.
//!
//! Never while a text field has focus (cmd ⌫ edits there; see `keys::unless_typing_in`), while
//! a dialog of the main screen takes the keys, during a drag (a gesture, or the left button
//! held) or a slide. Nothing is bypassed: each step is the button's own message.

use super::gallery::GalleryMsg;
use super::piano_room::RoomMsg;
use super::{Message, Tangents};
use iced::Task;
use iced::keyboard::{self, Key, key::Code, key::Named, key::Physical};

/// A screen of the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    Room,
    Main,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavMsg {
    Back,
    Forward,
    To(Screen),
}

/// The keys' memory: the screen left last (forward goes there), the next step of a way that
/// goes by the welcome screen (taken when the slide ends) and where that way began, the left
/// button held (a drag may be under way).
#[derive(Clone, Copy, Debug, Default)]
pub struct Nav {
    pub left: Option<Screen>,
    pub pending: Option<(Screen, Screen)>,
    pub hop_from: Option<Screen>,
    pub held: bool,
}

/// The keys as the help and the tips write them.
pub const BACK_KEY: &str = if cfg!(target_os = "macos") { "⌘⌫" } else { "⌃⌫" };
pub const FORWARD_KEY: &str = if cfg!(target_os = "macos") { "⇧⌘⌫" } else { "⇧⌃⌫" };
pub const SCREEN_KEYS: &str = if cfg!(target_os = "macos") { "⌘1  ⌘2  ⌘3" } else { "⌃1  ⌃2  ⌃3" };
/// The tips of the screens' buttons.
pub const HOME_TIP: &str = if cfg!(target_os = "macos") { "back to welcome  ⌘⌫ · ⌘1" } else { "back to welcome  ⌃⌫ · ⌃1" };
pub const ROOM_TIP: &str = if cfg!(target_os = "macos") { "the piano room  ⌘2" } else { "the piano room  ⌃2" };
pub const MAIN_TIP: &str = if cfg!(target_os = "macos") {
    "back to the project  ⌘3 (⇧⌘⌫: the screen just left)"
} else {
    "back to the project  ⌃3 (⇧⌃⌫: the screen just left)"
};

/// The key's step between the screens, if it is one: cmd (ctrl off macOS) and backspace (with
/// shift: forward), or a digit 1 … 3 of the number row (by its place, any layout); no alt,
/// not a repeat.
pub fn nav_key(e: &keyboard::Event) -> Option<NavMsg> {
    let keyboard::Event::KeyPressed { key, physical_key, modifiers, repeat: false, .. } = e else { return None };
    if !modifiers.command() || modifiers.alt() {
        return None;
    }
    if matches!(key.as_ref(), Key::Named(Named::Backspace)) {
        return Some(if modifiers.shift() { NavMsg::Forward } else { NavMsg::Back });
    }
    match physical_key {
        Physical::Code(Code::Digit1) if !modifiers.shift() => Some(NavMsg::To(Screen::Welcome)),
        Physical::Code(Code::Digit2) if !modifiers.shift() => Some(NavMsg::To(Screen::Room)),
        Physical::Code(Code::Digit3) if !modifiers.shift() => Some(NavMsg::To(Screen::Main)),
        _ => None,
    }
}

impl Tangents {
    /// The screen that shows (the one a slide goes to).
    pub(crate) fn screen(&self) -> Screen {
        if self.room.open {
            Screen::Room
        } else if self.gallery.welcome.is_some() {
            Screen::Welcome
        } else {
            Screen::Main
        }
    }

    /// A project is open behind the welcome screen (its "back" returns to it).
    fn main_behind(&self) -> bool {
        self.gallery.welcome.is_some_and(|w| w.back)
    }

    /// A key between the screens pressed (`Message::Key`): through the check that no text
    /// field has focus, unless something else holds the keys now.
    pub(super) fn nav_pressed(&self, n: NavMsg) -> Task<Message> {
        // The main screen's dialogs and menus take no shortcuts but escape.
        let dialog = self.screen() == Screen::Main
            && (self.midi_drop.dialog.is_some()
                || self.credits.open
                || self.panels.dialog_open()
                || self.bring.dialog.is_some()
                || self.kits.editor.is_some()
                || self.todo.phase.is_some()
                || self.ctx.menu.is_some()
                || self.ctx.picking.is_some());
        if dialog || self.nav_busy() {
            return Task::none();
        }
        super::keys::unless_typing_in(super::keys::SCREENS_ROOT, Message::Nav(n))
    }

    /// A drag or a slide under way: no step now.
    fn nav_busy(&self) -> bool {
        self.sliding() || self.nav.held || self.gesture_in_progress() || self.room.panel.held()
    }

    pub(super) fn nav_msg(&mut self, n: NavMsg) {
        if self.nav_busy() {
            return;
        }
        let here = self.screen();
        let to = match n {
            NavMsg::Back => (here != Screen::Welcome).then_some(Screen::Welcome),
            NavMsg::Forward => self.nav.left,
            NavMsg::To(s) => Some(s),
        };
        self.nav.pending = None;
        if let Some(to) = to {
            self.nav_step(to, here);
        }
    }

    /// One step toward `to` (the way began at `from`): the screen's own button's message; the
    /// room and the main screen go by the welcome screen, the rest after the slide.
    fn nav_step(&mut self, to: Screen, from: Screen) {
        let here = self.screen();
        if here == to || (to == Screen::Main && here != Screen::Main && !self.main_behind()) {
            return;
        }
        let _ = match here {
            Screen::Main => self.gallery_msg(GalleryMsg::Home),
            Screen::Room => self.room_msg(RoomMsg::Leave),
            Screen::Welcome if to == Screen::Room => self.room_msg(RoomMsg::Enter),
            Screen::Welcome => self.gallery_msg(GalleryMsg::Close),
        };
        if here != Screen::Welcome && to != Screen::Welcome {
            self.nav.pending = Some((to, from));
        }
    }

    /// The next step of a way by the welcome screen, once the slide there has ended (a tick).
    pub(super) fn nav_tick(&mut self) {
        if self.sliding() {
            return;
        }
        if let Some((to, from)) = self.nav.pending.take() {
            self.nav.hop_from = Some(from);
            self.nav_step(to, from);
        }
    }

    /// After a message: the screen left, if it changed (a way by the welcome screen counts from
    /// where it began).
    pub(super) fn nav_after(&mut self, before: Screen) {
        let from = self.nav.hop_from.take();
        if self.screen() != before {
            self.nav.left = Some(from.unwrap_or(before));
        }
    }
}

#[cfg(test)]
mod tests;
