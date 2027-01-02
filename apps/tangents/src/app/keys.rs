//! Keyboard shortcuts. Only key presses no widget took reach here (a focused text field keeps its
//! typing). Letters are matched by their Latin key, so cmd z works on other layouts too.
//!
//! space play/pause · home or cmd ← the playhead to the start · a the add menu (instrument, drums, audio) · cmd z undo · shift cmd z / ctrl y redo · d draw · v select · cmd a select
//! all · delete/backspace delete · escape close/clear · ←/→ move by a grid step (shift: a beat) ·
//! ↑/↓ a semitone (shift: an octave) · alt +/− zoom, shift alt +/− up
//! and down · cmd +/− the text size, a step of the typography settings' (on every screen) · 1…9, 0 mute or unmute drum rows 1…10
//! from the kick up unless the project gives them others, with the letters no shortcut has and the
//! f-keys the mute hotkeys (see `mute_keys`; digits by the key's place, so any layout; never with cmd, ctrl or alt) · shift
//! 1…9 the chord field's basic chord of degree 1…9 (the scratchpad's chord in that place while
//! the chord lane shows the scratchpad), shift ` the field off · alt 1…9 the song part in that
//! place (as a click on it), alt ` no part; not while typing in a field.
//!
//! n track or note colours (canvas and arrangement).
//!
//! q held over the editors: the quick tool switch (a tap toggles select and the last tool; see
//! `quick_tool`, which takes it before these shortcuts; plain q is none of theirs).
//!
//! h the hotspots (the panel's flame tab), again: back to the channel inspected before.
//!
//! p the plugin wall (every third-party plugin's editor side by side; builds with the
//! `workshop` feature only, see `wall`), again or escape: closed.
//!
//! shift cmd t creates a to-do: pick what it is about, then name it (see `todo_pick`).
//!
//! cmd , (ctrl , off macOS: `command()` is ctrl there) opens the settings, again closes them.
//!
//! cmd ⌫ back toward the welcome screen, shift cmd ⌫ forward to the screen just left, cmd 1 / 2
//! / 3 the welcome screen, the piano room, the main screen (on every screen, taken before the
//! rest: see `nav`; plain ⌫ deletes as before).
//!
//! The key left of 1 (and the key left of Z on ISO keyboards), held: main's aux returns alone
//! while held (see `aux_solo`; it takes its press and release before these shortcuts).
//!
//! ctrl tab the next channel's inspector, shift ctrl tab the one before (round, in the mixer's
//! order, the hotspots first).
//!
//! Tab: autorepeat's ghosts filled in (see `autorepeat`), else piano roll / canvas.
//!
//! The canvas: tab piano roll / canvas · b brush · l line · c curve · w wave (again: its next
//! kind, shift w the one before) · k knife (b, l, c, w, k open the canvas;
//! d and v pick brush and select there) · s snap on/off · return finish a curve · escape cancel
//! it, else drop the selected anchor, else the selection · ←/→ a grid step (shift: a beat) ·
//! ↑/↓ a scale degree (shift: an octave) for the selected shapes, or the selected anchor ·
//! cmd a select all shapes · cmd d duplicate · shift h mirror in time · shift v mirror in pitch.
//!
//! Text fields: a focused field takes the keys it types or edits with (letters, digits, space,
//! arrows, delete, escape, cmd a/c/x/v), so those never reach here while typing. Tab and cmd d it
//! lets through; those wait for a check that no field has focus ([`unless_typing`]).

use super::Message;
use crate::model::mute_keys::{Hotkey, digit, reserved};
use crate::state::{Axis, CANVAS_TOOLS, CanvasTool, TOOLS};
use iced::Task;
use iced::advanced::widget::operation::focusable;
use iced::keyboard::{self, Key, key::Code, key::Named, key::Physical};

/// The mute hotkey pressed: a number, a letter that is no shortcut, an f-key.
fn mute_key(key: &Key, physical: &Physical, shift: bool) -> Option<Message> {
    let k = Hotkey::of(key, physical).filter(|k| match k {
        Hotkey::Digit(_) => true,
        Hotkey::Letter(c) => !shift && reserved(*c).is_none(),
        Hotkey::F(_) => !shift,
    })?;
    Some(Message::MuteKey(super::mute_keys::MuteKeyMsg::Press(k)))
}

/// A nudge of the selected notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nudge {
    /// Grid steps and beats to move by (one of them is used).
    pub steps: i64,
    pub beats: i64,
    pub semitones: i32,
}

/// Tab: autorepeat's ghosts filled in (see `autorepeat`), else piano roll / canvas. Ctrl tab (never cmd tab: the system's): the next channel's
/// inspector, shift the one before; text fields let it through and it acts there too.
fn tab_key(m: keyboard::Modifiers, repeat: bool) -> Option<Message> {
    if m.alt() {
        None
    } else if m.control() && !m.logo() {
        Some(Message::Mix(super::mixer::MixMsg::CycleTab(!m.shift())))
    } else if !m.command() && !m.control() && !repeat {
        Some(Message::AutoTab)
    } else {
        None
    }
}

pub fn shortcut(event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, physical_key, modifiers, repeat, .. } = event else { return None };
    let (cmd, shift) = (modifiers.command(), modifiers.shift());
    let latin = key.to_latin(*physical_key).map(|c| c.to_ascii_lowercase());
    let nudge = |steps: i64, semitones: i32| {
        let (steps, beats, semitones) = if shift { (0, steps, semitones * 12) } else { (steps, 0, semitones) };
        Some(Message::Nudge(Nudge { steps, beats, semitones }))
    };
    if let Some(m) = transport(key, cmd, shift, *repeat).or_else(|| settings_key(key, physical_key, cmd && !shift && !*repeat)) {
        return Some(m);
    }
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::Escape),
        Key::Named(Named::Tab) => tab_key(*modifiers, *repeat),
        Key::Named(Named::Enter) if !*repeat && cmd && !shift && !modifiers.alt() => Some(Message::Events(super::events::EventsMsg::PartKey)),
        Key::Named(Named::Enter) if !*repeat => Some(Message::Enter),
        Key::Named(Named::Delete | Named::Backspace) => Some(Message::DeleteSelection),
        Key::Named(Named::ArrowLeft) if !cmd => nudge(-1, 0),
        Key::Named(Named::ArrowRight) if !cmd => nudge(1, 0),
        Key::Named(Named::ArrowUp) if !cmd => nudge(0, 1),
        Key::Named(Named::ArrowDown) if !cmd => nudge(0, -1),
        _ if *repeat && cmd && latin == Some('z') => Some(if shift { Message::Redo } else { Message::Undo }),
        _ if *repeat => None,
        _ if cmd && latin == Some('z') => Some(if shift { Message::Redo } else { Message::Undo }),
        _ if modifiers.control() && latin == Some('y') => Some(Message::Redo),
        _ if cmd && latin.and_then(|c| cmd_letter(c, shift)).is_some() => latin.and_then(|c| cmd_letter(c, shift)),
        _ if !cmd && !modifiers.control() && modifiers.alt() && plus_minus(key).is_some() => plus_minus(key).map(|up| {
            let by = if up { 1.25 } else { 0.8 };
            if shift { Message::ZoomVBy(by) } else { Message::Zoom(by) }
        }),
        _ if !cmd && !modifiers.control() && modifiers.alt() && !shift => part_key(physical_key),
        _ if !cmd && !modifiers.control() && !modifiers.alt() => {
            // Shift and 1…9: the chord field's basic chords; shift and `: off.
            if shift {
                if let Some(d) = digit(physical_key).filter(|d| *d > 0) {
                    return Some(Message::Chords(super::chords::ChordMsg::Key(Some(usize::from(d - 1)))));
                }
                if matches!(physical_key, Physical::Code(Code::Backquote)) {
                    return Some(Message::Chords(super::chords::ChordMsg::Key(None)));
                }
            }
            if let Some(m) = mute_key(key, physical_key, shift) {
                return Some(m);
            }
            let c = latin?;
            if shift && matches!(c, 'h' | 'v') {
                return Some(Message::Mirror(if c == 'h' { Axis::Time } else { Axis::Pitch }));
            }
            if c == 's' {
                return Some(Message::ToggleSnap);
            }
            if c == 'h' && !shift {
                return Some(Message::Hot(super::hotspots::HotMsg::Toggle));
            }
            if c == 'n' && !shift {
                return Some(Message::ToggleNoteColours);
            }
            if c == 'w' {
                return Some(Message::WaveKey(shift));
            }
            if c == 'a' && !shift {
                return Some(Message::Toggle(crate::state::Popup::Add));
            }
            // The plugin wall, where the build offers it (see `wall`).
            if c == 'p' && !shift && crate::unfinished::WALL {
                return Some(Message::Wall(super::wall::WallMsg::Toggle));
            }
            if let Some(t) = TOOLS.iter().find(|t| t.2 == c) {
                return Some(Message::SetTool(t.0));
            }
            CANVAS_TOOLS.iter().find(|t| t.2 == c && t.0 != CanvasTool::Select).map(|t| Message::SetCanvasTool(t.0))
        }
        _ => None,
    }
}

/// The + key (true) or the − key, whatever alt and shift turn it into (macOS types ≠ ± – — then).
fn plus_minus(key: &Key) -> Option<bool> {
    match key.as_ref() {
        Key::Character("=" | "+" | "≠" | "±") => Some(true),
        Key::Character("-" | "_" | "−" | "–" | "—") => Some(false),
        _ => None,
    }
}

/// Cmd (ctrl off macOS) and + or −: the text size a step up (true) or down, held keys too.
pub fn type_size_key(e: &keyboard::Event) -> Option<bool> {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = e else { return None };
    (modifiers.command() && !modifiers.alt()).then(|| plus_minus(key)).flatten()
}

/// Alt and 1…9 (by the key's place): that song part; alt and `: none.
fn part_key(physical: &Physical) -> Option<Message> {
    let part = |i| Some(Message::Section(super::sections::SectionMsg::Key(i)));
    if matches!(physical, Physical::Code(Code::Backquote)) {
        return part(None);
    }
    part(Some(usize::from(digit(physical).filter(|d| *d > 0)? - 1)))
}

/// Cmd (and shift) and a letter: select all, group and ungroup (shift), the loop switch, and the edit letters.
fn cmd_letter(c: char, shift: bool) -> Option<Message> {
    match c {
        'a' => Some(Message::SelectAll),
        'g' => Some(Message::Group(!shift)),
        'l' if !shift => Some(Message::ToggleLoop),
        // Shift cmd t: create a to-do (see `todo_pick`).
        't' if shift => Some(Message::Todo(super::todo_pick::TodoMsg::Start)),
        _ if shift => None,
        _ => edit_letter(c),
    }
}

/// Cmd and a letter: duplicate, copy, cut, paste.
fn edit_letter(c: char) -> Option<Message> {
    match c {
        'd' => Some(Message::Duplicate),
        'c' => Some(Message::Copy),
        'x' => Some(Message::Cut),
        'v' => Some(Message::Paste),
        _ => None,
    }
}

/// Cmd , (ctrl , off macOS; `cmd`: with it, no shift, not a repeat): the settings, opened or
/// closed again.
fn settings_key(key: &Key, physical: &Physical, cmd: bool) -> Option<Message> {
    let comma = matches!(key.as_ref(), Key::Character(",")) || matches!(physical, Physical::Code(Code::Comma));
    (cmd && comma).then_some(Message::Toggle(crate::state::Popup::Settings))
}

/// Play and pause (space), and the playhead to the start (home, or cmd ←).
fn transport(key: &Key, cmd: bool, shift: bool, repeat: bool) -> Option<Message> {
    match key.as_ref() {
        _ if repeat => None,
        Key::Named(Named::Space) if !cmd => Some(Message::TogglePlay),
        Key::Named(Named::Home) => Some(Message::ToStart),
        Key::Named(Named::ArrowLeft) if cmd && !shift => Some(Message::ToStart),
        _ => None,
    }
}

/// Whether a focused text field lets the key for `m` through (it does not type or edit with it).
pub fn passes_text_fields(m: &Message) -> bool {
    matches!(m, Message::AutoTab | Message::Duplicate)
}

/// `m`, once it is clear that no text field has focus (a widget query, answered at once).
///
/// Only the main window's fields count (its root is [`MAIN_ROOT`]): a field focused in the
/// matrix window does not hold the main window's keys back.
pub fn unless_typing(m: Message) -> Task<Message> {
    let count = iced::advanced::widget::operation::scope(MAIN_ROOT.into(), focusable::count());
    iced::advanced::widget::operate(count).then(move |c| if c.focused.is_none() { Task::done(m.clone()) } else { Task::none() })
}

/// `m`, once it is clear that no text field has focus within the container `root` (see
/// [`unless_typing`]).
pub fn unless_typing_in(root: &'static str, m: Message) -> Task<Message> {
    let count = iced::advanced::widget::operation::scope(root.into(), focusable::count());
    iced::advanced::widget::operate(count).then(move |c| if c.focused.is_none() { Task::done(m.clone()) } else { Task::none() })
}

/// The main window's root container, and the matrix window's: operations on focus are scoped
/// to one window by them. Around every screen of the main window (the welcome screen's, the
/// piano room's, the main one's): [`SCREENS_ROOT`].
pub const MAIN_ROOT: &str = "tangents-main-root";
pub const SCREENS_ROOT: &str = "tangents-screens-root";
pub const MATRIX_ROOT: &str = "tangents-matrix-root";
/// The super matrix window's root container.
pub const SUPER_ROOT: &str = "tangents-super-root";

/// Focuses field `id` within the window whose root is `root`, leaving the other window's focus
/// alone (iced's own focus operation goes through every window).
pub fn focus_in(root: &'static str, id: &'static str) -> Task<Message> {
    iced::advanced::widget::operate(iced::advanced::widget::operation::scope(root.into(), focusable::focus(id.into())))
}

/// Focuses text field `id` in `root` with all its text selected (to type over).
pub fn select_all_in(root: &'static str, id: &'static str) -> Task<Message> {
    use iced::advanced::widget::operation::{scope, text_input};
    focus_in(root, id).chain(iced::advanced::widget::operate(scope(root.into(), text_input::select_all(id.into()))))
}

#[cfg(test)]
mod tests {
    use super::{Nudge, shortcut};
    use crate::app::Message;
    use crate::app::mute_keys::MuteKeyMsg;
    use crate::model::mute_keys::Hotkey;
    use crate::state::{CanvasTool, Tool};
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
        assert!(mutes(ch("z", Code::KeyZ, Modifiers::empty()), Hotkey::Letter('z')), "alone: a mute's, if the project gives it one");
        assert!(matches!(ch("a", Code::KeyA, Modifiers::empty()), Some(Message::Toggle(crate::state::Popup::Add))), "a: the add menu");
        assert!(matches!(ch("l", Code::KeyL, Modifiers::COMMAND), Some(Message::ToggleLoop)));
        assert!(matches!(ch("a", Code::KeyA, Modifiers::COMMAND), Some(Message::SelectAll)));
        assert!(matches!(ch("d", Code::KeyD, Modifiers::empty()), Some(Message::SetTool(Tool::Draw))));
        assert!(matches!(ch("v", key::Code::KeyV, Modifiers::empty()), Some(Message::SetTool(Tool::Select))));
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

    #[test]
    fn plus_and_minus_size_the_text_with_cmd_and_zoom_with_alt() {
        use super::type_size_key;
        use key::Code;
        let (alt, up_down) = (Modifiers::ALT, Modifiers::ALT | Modifiers::SHIFT);
        // As macOS types them with alt (and shift) too; "+" and "-" are the number pad's.
        for (keys, code, up) in [(["=", "+", "≠", "±"], Code::Equal, true), (["-", "_", "–", "—"], Code::Minus, false)] {
            for k in keys {
                assert!(matches!(ch(k, code, alt), Some(Message::Zoom(f)) if (f > 1.0) == up), "alt {k}");
                assert!(matches!(ch(k, code, up_down), Some(Message::ZoomVBy(f)) if (f > 1.0) == up), "shift alt {k}");
                let cmd = press(Key::Character(k.into()), code, Modifiers::COMMAND);
                assert!(type_size_key(&cmd) == Some(up) && shortcut(&cmd).is_none(), "cmd {k}");
                assert!(type_size_key(&press(Key::Character(k.into()), code, alt)).is_none());
                assert!(ch(k, code, Modifiers::empty()).is_none());
            }
        }
    }

    #[test]
    fn cmd_plus_and_minus_step_the_text_size_on_every_screen_and_keep_it() {
        let root = crate::tempdir::TempDir::new("tangents-type-keys");
        let store = || crate::model::project::Store::new(root.to_path_buf());
        let mut a = crate::app::Tangents::boot(Some(store()));
        let size = |a: &crate::app::Tangents| a.look.prefs.typography.size;
        let was = (size(&a), a.view.vp);
        let key = |a: &mut crate::app::Tangents, k: &str, code| {
            let _ = a.update(Message::Key(press(Key::Character(k.into()), code, Modifiers::COMMAND)));
        };
        key(&mut a, "=", key::Code::Equal);
        assert_eq!((size(&a), a.view.vp), (was.0 + 5, was.1), "a step, and no zoom");
        assert_eq!(store().prefs().theme.typography.size, was.0 + 5);
        a.room.open = true;
        key(&mut a, "-", key::Code::Minus);
        key(&mut a, "-", key::Code::Minus);
        assert_eq!(size(&a), was.0 - 5, "in the piano room too");
    }

    #[test]
    fn ctrl_tab_steps_through_the_inspectors() {
        use crate::app::mixer::MixMsg;
        use key::Code;
        assert!(matches!(named(key::Named::Tab, Code::Tab, Modifiers::CTRL), Some(Message::Mix(MixMsg::CycleTab(true)))));
        assert!(matches!(named(key::Named::Tab, Code::Tab, Modifiers::CTRL | Modifiers::SHIFT), Some(Message::Mix(MixMsg::CycleTab(false)))));
        // Cmd tab is the system's (on macOS cmd is the logo key).
        if cfg!(target_os = "macos") {
            assert!(named(key::Named::Tab, Code::Tab, Modifiers::LOGO).is_none());
        }
        assert!(!super::passes_text_fields(&Message::Mix(MixMsg::CycleTab(true))), "it acts in a text field too");
    }

    #[test]
    fn n_switches_track_and_note_colours() {
        use key::Code;
        assert!(matches!(ch("n", Code::KeyN, Modifiers::empty()), Some(Message::ToggleNoteColours)));
        assert!(!matches!(ch("n", Code::KeyN, Modifiers::COMMAND), Some(Message::ToggleNoteColours)), "not with cmd");
        assert!(!matches!(ch("n", Code::KeyN, Modifiers::SHIFT), Some(Message::ToggleNoteColours)), "nor with shift");
    }

    #[test]
    fn enter_with_the_command_key_applies_the_events_lanes_loop_to_the_part() {
        use key::Code;
        let enter = |m| shortcut(&press(Key::Named(key::Named::Enter), Code::Enter, m));
        assert!(matches!(enter(Modifiers::COMMAND), Some(Message::Events(crate::app::events::EventsMsg::PartKey))));
        assert!(matches!(enter(Modifiers::SHIFT), Some(Message::Enter)));
    }

    #[test]
    fn canvas_keys_pick_tools_snap_and_the_editor() {
        use key::Code;
        assert!(matches!(ch("b", Code::KeyB, Modifiers::empty()), Some(Message::SetCanvasTool(crate::state::CanvasTool::Brush))));
        assert!(matches!(ch("l", Code::KeyL, Modifiers::empty()), Some(Message::SetCanvasTool(crate::state::CanvasTool::Line))));
        assert!(matches!(ch("c", key::Code::KeyC, Modifiers::empty()), Some(Message::SetCanvasTool(crate::state::CanvasTool::Curve))));
        assert!(!matches!(ch("c", key::Code::KeyC, Modifiers::COMMAND), Some(Message::SetCanvasTool(_))), "cmd c is not the curve");
        assert!(matches!(ch("s", Code::KeyS, Modifiers::empty()), Some(Message::ToggleSnap)));
        assert!(matches!(named(key::Named::Tab, Code::Tab, Modifiers::empty()), Some(Message::AutoTab)));
        assert!(matches!(named(key::Named::Enter, Code::Enter, Modifiers::empty()), Some(Message::Enter)));
        assert!(matches!(ch("d", Code::KeyD, Modifiers::COMMAND), Some(Message::Duplicate)));
        assert!(matches!(shortcut(&press(Key::Named(key::Named::Home), Code::Home, Modifiers::empty())), Some(Message::ToStart)));
        assert!(matches!(shortcut(&press(Key::Named(key::Named::ArrowLeft), Code::ArrowLeft, Modifiers::COMMAND)), Some(Message::ToStart)));
        assert!(matches!(shortcut(&press(Key::Named(key::Named::ArrowLeft), Code::ArrowLeft, Modifiers::empty())), Some(Message::Nudge(_))));
        assert!(matches!(ch("h", Code::KeyH, Modifiers::SHIFT), Some(Message::Mirror(crate::state::Axis::Time))));
        assert!(matches!(ch("v", key::Code::KeyV, Modifiers::SHIFT), Some(Message::Mirror(crate::state::Axis::Pitch))));
        assert!(matches!(ch("v", key::Code::KeyV, Modifiers::empty()), Some(Message::SetTool(Tool::Select))));
        assert!(super::passes_text_fields(&Message::AutoTab) && !super::passes_text_fields(&Message::ToggleSnap));
    }

    fn mutes(m: Option<Message>, key: Hotkey) -> bool {
        matches!(m, Some(Message::MuteKey(MuteKeyMsg::Press(k))) if k == key)
    }

    /// The letters a mute may have are those no shortcut has.
    #[test]
    fn every_letter_is_a_shortcut_or_free_for_a_mute_never_both() {
        for c in 'a'..='z' {
            // (Of no place on the keyboard: the letter itself counts.)
            let m = ch(&c.to_string(), key::Code::Lang1, Modifiers::empty());
            match crate::model::mute_keys::reserved(c) {
                Some(whose) => assert!(!matches!(m, Some(Message::MuteKey(_))), "{c}: {whose}"),
                None => assert!(mutes(m, Hotkey::Letter(c)), "{c}"),
            }
            assert!(!matches!(ch(&c.to_string(), key::Code::Lang1, Modifiers::SHIFT), Some(Message::MuteKey(_))), "shift {c}");
        }
        assert!(mutes(named(key::Named::F5, key::Code::F5, Modifiers::empty()), Hotkey::F(5)));
    }

    #[test]
    fn number_keys_mute_drum_rows_but_not_with_cmd() {
        use key::Code;
        assert!(mutes(ch("1", Code::Digit1, Modifiers::empty()), Hotkey::Digit(1)), "1: the kick");
        assert!(mutes(ch("2", Code::Digit2, Modifiers::empty()), Hotkey::Digit(2)));
        assert!(mutes(ch("0", Code::Digit0, Modifiers::empty()), Hotkey::Digit(0)), "0: the tenth row");
        assert!(mutes(ch("&", Code::Digit1, Modifiers::empty()), Hotkey::Digit(1)), "AZERTY: the key's place counts");
        // Shift and a digit: the chord field's basic chords; shift and `: off; shift 0 nothing.
        use crate::app::chords::ChordMsg;
        assert!(matches!(ch("!", Code::Digit1, Modifiers::SHIFT), Some(Message::Chords(ChordMsg::Key(Some(0))))));
        assert!(matches!(ch("(", Code::Digit9, Modifiers::SHIFT), Some(Message::Chords(ChordMsg::Key(Some(8))))));
        assert!(matches!(ch("~", Code::Backquote, Modifiers::SHIFT), Some(Message::Chords(ChordMsg::Key(None)))));
        assert!(!matches!(ch(")", Code::Digit0, Modifiers::SHIFT), Some(Message::Chords(_))));
        // Alt and a digit: a song part; alt and `: none; alt 0 and alt shift 1 nothing.
        use crate::app::sections::SectionMsg;
        assert!(matches!(ch("¡", Code::Digit1, Modifiers::ALT), Some(Message::Section(SectionMsg::Key(Some(0))))));
        assert!(matches!(ch("ª", Code::Digit9, Modifiers::ALT), Some(Message::Section(SectionMsg::Key(Some(8))))));
        assert!(matches!(ch("`", Code::Backquote, Modifiers::ALT), Some(Message::Section(SectionMsg::Key(None)))));
        assert!(ch("º", Code::Digit0, Modifiers::ALT).is_none() && ch("⁄", Code::Digit1, Modifiers::ALT | Modifiers::SHIFT).is_none());
        for m in [Modifiers::COMMAND, Modifiers::CTRL, Modifiers::ALT] {
            assert!(!matches!(ch("0", Code::Digit0, m), Some(Message::MuteKey(_))));
        }
        let mut held = press(Key::Character("1".into()), Code::Digit1, Modifiers::empty());
        if let keyboard::Event::KeyPressed { repeat, .. } = &mut held {
            *repeat = true;
        }
        assert!(shortcut(&held).is_none(), "a held key toggles once");
    }

    #[test]
    fn cmd_c_x_and_v_copy_cut_and_paste() {
        assert!(matches!(ch("c", key::Code::KeyC, Modifiers::COMMAND), Some(Message::Copy)));
        assert!(matches!(ch("x", key::Code::KeyX, Modifiers::COMMAND), Some(Message::Cut)));
        assert!(matches!(ch("v", key::Code::KeyV, Modifiers::COMMAND), Some(Message::Paste)));
        assert!(matches!(ch("k", key::Code::KeyK, Modifiers::empty()), Some(Message::SetCanvasTool(CanvasTool::Knife))));
        assert!(!matches!(ch("v", key::Code::KeyV, Modifiers::empty()), Some(Message::Paste)));
    }
}
