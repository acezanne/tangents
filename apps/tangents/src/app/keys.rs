//! Keyboard shortcuts. Only key presses no widget took reach here (a focused text field keeps its
//! typing). Letters are matched by their Latin key, so cmd z works on other layouts too.
//!
//! space play/pause · cmd z undo · shift cmd z / ctrl y redo · d draw · v select · cmd a select
//! all · delete/backspace delete · escape close/clear · ←/→ move by a grid step (shift: a beat) ·
//! ↑/↓ a semitone (shift: an octave) · cmd +/− zoom.

use super::Message;
use crate::state::TOOLS;
use iced::keyboard::{self, Key, key::Named};

/// A nudge of the selected notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nudge {
    /// Grid steps and beats to move by (one of them is used).
    pub steps: i64,
    pub beats: i64,
    pub semitones: i32,
}

pub fn shortcut(event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, physical_key, modifiers, repeat, .. } = event else { return None };
    let (cmd, shift) = (modifiers.command(), modifiers.shift());
    let latin = key.to_latin(*physical_key).map(|c| c.to_ascii_lowercase());
    let nudge = |steps: i64, semitones: i32| {
        let (steps, beats, semitones) = if shift { (0, steps, semitones * 12) } else { (steps, 0, semitones) };
        Some(Message::Nudge(Nudge { steps, beats, semitones }))
    };
    match key.as_ref() {
        Key::Named(Named::Space) if !cmd && !*repeat => Some(Message::TogglePlay),
        Key::Named(Named::Escape) => Some(Message::Escape),
        Key::Named(Named::Delete | Named::Backspace) => Some(Message::DeleteSelection),
        Key::Named(Named::ArrowLeft) if !cmd => nudge(-1, 0),
        Key::Named(Named::ArrowRight) if !cmd => nudge(1, 0),
        Key::Named(Named::ArrowUp) if !cmd => nudge(0, 1),
        Key::Named(Named::ArrowDown) if !cmd => nudge(0, -1),
        _ if *repeat && cmd && latin == Some('z') => Some(if shift { Message::Redo } else { Message::Undo }),
        _ if *repeat => None,
        _ if cmd && latin == Some('z') => Some(if shift { Message::Redo } else { Message::Undo }),
        _ if modifiers.control() && latin == Some('y') => Some(Message::Redo),
        _ if cmd && latin == Some('a') => Some(Message::SelectAll),
        _ if cmd && matches!(key.as_ref(), Key::Character("=" | "+")) => Some(Message::Zoom(1.25)),
        _ if cmd && matches!(key.as_ref(), Key::Character("-")) => Some(Message::Zoom(0.8)),
        _ if !cmd && !modifiers.control() && !modifiers.alt() => {
            let c = latin?;
            TOOLS.iter().find(|t| t.2 == c).map(|t| Message::SetTool(t.0))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Nudge, shortcut};
    use crate::app::Message;
    use crate::state::Tool;
    use iced::keyboard::{self, Key, Location, Modifiers, key};

    pub fn press(key: Key, code: key::Code, modifiers: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    fn ch(c: &str, code: key::Code, m: Modifiers) -> Option<Message> {
        shortcut(&press(Key::Character(c.into()), code, m))
    }

    fn named(n: key::Named, code: key::Code, m: Modifiers) -> Option<Message> {
        shortcut(&press(Key::Named(n), code, m))
    }

    #[test]
    fn keys_map_to_actions() {
        use key::Code;
        assert!(matches!(ch("z", Code::KeyZ, Modifiers::COMMAND), Some(Message::Undo)));
        assert!(matches!(ch("z", Code::KeyZ, Modifiers::COMMAND | Modifiers::SHIFT), Some(Message::Redo)));
        assert!(matches!(ch("y", Code::KeyY, Modifiers::CTRL), Some(Message::Redo)));
        assert!(matches!(ch("я", Code::KeyZ, Modifiers::COMMAND), Some(Message::Undo)), "Cyrillic layout, physical Z");
        assert!(ch("z", Code::KeyZ, Modifiers::empty()).is_none());
        assert!(matches!(ch("d", Code::KeyD, Modifiers::empty()), Some(Message::SetTool(Tool::Draw))));
        assert!(matches!(ch("v", Code::KeyV, Modifiers::empty()), Some(Message::SetTool(Tool::Select))));
        assert!(matches!(ch("a", Code::KeyA, Modifiers::COMMAND), Some(Message::SelectAll)));
        assert!(matches!(named(key::Named::Space, Code::Space, Modifiers::empty()), Some(Message::TogglePlay)));
        assert!(matches!(named(key::Named::Backspace, Code::Backspace, Modifiers::empty()), Some(Message::DeleteSelection)));
        let n = |m| match named(key::Named::ArrowUp, Code::ArrowUp, m) {
            Some(Message::Nudge(n)) => n,
            _ => Nudge { steps: 9, beats: 9, semitones: 9 },
        };
        assert_eq!(n(Modifiers::empty()), Nudge { steps: 0, beats: 0, semitones: 1 });
        assert_eq!(n(Modifiers::SHIFT), Nudge { steps: 0, beats: 0, semitones: 12 });
        let left = named(key::Named::ArrowLeft, Code::ArrowLeft, Modifiers::SHIFT);
        assert!(matches!(left, Some(Message::Nudge(Nudge { steps: 0, beats: -1, semitones: 0 }))));
    }
}
