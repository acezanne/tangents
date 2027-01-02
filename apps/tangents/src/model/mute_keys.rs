//! The mute hotkeys: a key of the keyboard that mutes a track, a single drum, a canvas layer or a
//! canvas group. Several may share a key: a mute group (see `app::mute_keys`).
//!
//! The default drum track's first ten rows have 1 … 9 and 0 unless the project says otherwise;
//! everything else has none until one is given. Kept in the tangents file (`mute_keys`), by what
//! is muted ("track:12", "row:12:3", "group:2"): the key's label, or nothing for a default taken
//! away. A view setting, as a layer's lock is: no undo step.
//!
//! A key is a number (by its place, so any layout), a letter no shortcut has ([`reserved`]) or an
//! f-key, always without modifiers.

use crate::model::drums::{ROWS, row_for_digit};
use iced::keyboard::{Key, key::Code, key::Named, key::Physical};
use std::collections::BTreeMap;

/// A key that can mute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hotkey {
    Digit(u8),
    Letter(char),
    /// f1 …
    F(u8),
}

const F_KEYS: [Named; 19] = [
    Named::F1,
    Named::F2,
    Named::F3,
    Named::F4,
    Named::F5,
    Named::F6,
    Named::F7,
    Named::F8,
    Named::F9,
    Named::F10,
    Named::F11,
    Named::F12,
    Named::F13,
    Named::F14,
    Named::F15,
    Named::F16,
    Named::F17,
    Named::F18,
    Named::F19,
];

/// The letters that are shortcuts already, and whose they are: no mute takes them.
pub const RESERVED: [(char, &str); 14] = [
    ('a', "the add menu"),
    ('b', "the brush"),
    ('c', "the curve tool"),
    ('d', "drawing"),
    ('h', "the hotspots"),
    ('k', "the knife"),
    ('l', "the line tool"),
    ('n', "the note colours"),
    ('p', "the plugin wall"),
    ('q', "the quick tool switch"),
    ('r', "the block chord tool"),
    ('s', "snap"),
    ('v', "the select tool"),
    ('w', "the wave tool"),
];

/// What letter `c` does already, if it is a shortcut.
pub fn reserved(c: char) -> Option<&'static str> {
    RESERVED.iter().find(|r| r.0 == c).map(|r| r.1)
}

/// The digit on a key of the number row.
pub fn digit(key: &Physical) -> Option<u8> {
    let Physical::Code(code) = key else { return None };
    let codes =
        [Code::Digit0, Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4, Code::Digit5, Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9];
    codes.iter().position(|c| c == code).and_then(|d| u8::try_from(d).ok())
}

impl Hotkey {
    /// The key pressed, if it is a number, a letter (a shortcut's too, see [`reserved`]) or an
    /// f-key.
    pub fn of(key: &Key, physical: &Physical) -> Option<Hotkey> {
        if let Some(d) = digit(physical) {
            return Some(Hotkey::Digit(d));
        }
        if let Key::Named(n) = key {
            return F_KEYS.iter().position(|f| f == n).and_then(|i| u8::try_from(i + 1).ok()).map(Hotkey::F);
        }
        key.to_latin(*physical).map(|c| c.to_ascii_lowercase()).filter(char::is_ascii_lowercase).map(Hotkey::Letter)
    }

    pub fn label(self) -> String {
        match self {
            Hotkey::Digit(d) => d.to_string(),
            Hotkey::Letter(c) => c.to_string(),
            Hotkey::F(n) => format!("f{n}"),
        }
    }

    fn parse(s: &str) -> Option<Hotkey> {
        if let Some(n) = s.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            return (1..=F_KEYS.len()).contains(&usize::from(n)).then_some(Hotkey::F(n));
        }
        let mut chars = s.chars();
        let (c, None) = (chars.next()?, chars.next()) else { return None };
        if let Some(d) = c.to_digit(10) {
            return u8::try_from(d).ok().map(Hotkey::Digit);
        }
        (c.is_ascii_lowercase() && reserved(c).is_none()).then_some(Hotkey::Letter(c))
    }

    /// The keys offered to pick from, in rows: the numbers, the free letters, f1 … f12.
    pub fn offered() -> [Vec<Hotkey>; 3] {
        [
            (1..=9).chain([0]).map(Hotkey::Digit).collect(),
            ('a'..='z').filter(|c| reserved(*c).is_none()).map(Hotkey::Letter).collect(),
            (1..=12).map(Hotkey::F).collect(),
        ]
    }
}

/// What a hotkey mutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MuteAt {
    /// A track, or a canvas layer (its instrument's track), by its id.
    Track(u64),
    /// A drum track's row.
    Row(u64, usize),
    /// A canvas group.
    Group(u64),
}

impl MuteAt {
    fn id(self) -> String {
        match self {
            MuteAt::Track(t) => format!("track:{t}"),
            MuteAt::Row(t, r) => format!("row:{t}:{r}"),
            MuteAt::Group(g) => format!("group:{g}"),
        }
    }
}

/// The project's hotkeys, as its file has them.
pub type MuteKeys = BTreeMap<String, String>;

/// The key `at` has before any is given (`base`: the default drum track).
fn preset(at: MuteAt, base: u64) -> Option<Hotkey> {
    let MuteAt::Row(t, row) = at else { return None };
    (t == base && row < ROWS.len()).then(|| (0..=9).find(|d| row_for_digit(*d) == Some(row))).flatten().map(Hotkey::Digit)
}

/// The key `at` has.
pub fn key_of(keys: &MuteKeys, base: u64, at: MuteAt) -> Option<Hotkey> {
    keys.get(&at.id()).map_or_else(|| preset(at, base), |s| Hotkey::parse(s))
}

/// `at` gets `key` (none: no hotkey).
pub fn give(keys: &mut MuteKeys, base: u64, at: MuteAt, key: Option<Hotkey>) {
    if key == preset(at, base) {
        keys.remove(&at.id());
    } else {
        keys.insert(at.id(), key.map_or_else(String::new, Hotkey::label));
    }
}

/// Only the hotkeys of canvas groups `ids` kept (another group may get a gone one's number).
pub fn keep_groups(keys: &mut MuteKeys, ids: &[u64]) -> bool {
    let was = keys.len();
    keys.retain(|k, _| k.strip_prefix("group:").is_none_or(|g| g.parse().is_ok_and(|g| ids.contains(&g))));
    keys.len() != was
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_can_be_changed_taken_away_and_put_back_and_the_file_keeps_it() {
        let (bd, mut keys) = (MuteAt::Row(7, 0), MuteKeys::new());
        assert_eq!(key_of(&keys, 7, bd), Some(Hotkey::Digit(1)));
        assert_eq!(key_of(&keys, 7, MuteAt::Row(7, 9)), Some(Hotkey::Digit(0)));
        assert_eq!(key_of(&keys, 7, MuteAt::Row(7, 10)), None, "ten presets");
        assert_eq!(key_of(&keys, 7, MuteAt::Row(8, 0)), None, "on the default drum track only");
        for key in Hotkey::offered().into_iter().flatten().map(Some).chain([None]) {
            give(&mut keys, 7, bd, key);
            assert_eq!(key_of(&keys, 7, bd), key);
        }
        give(&mut keys, 7, bd, Some(Hotkey::Digit(1)));
        assert!(keys.is_empty(), "the preset is not written down");
    }

    #[test]
    fn a_file_with_a_shortcuts_letter_or_nonsense_gives_no_hotkey() {
        for s in ["b", "v", "f0", "f99", "ff", "?", "B"] {
            let keys = MuteKeys::from([(MuteAt::Track(3).id(), s.to_string())]);
            assert_eq!(key_of(&keys, 7, MuteAt::Track(3)), None, "{s}");
        }
    }
}
