//! The drum grid: its fourteen rows, the MIDI note each row sends, and the grid geometry.
//!
//! Hits are MIDI notes in the drum track's clip. Which note a row sends depends on the drum
//! track's instrument, so the row → note maps live here, as data, in one place:
//!
//! - [`GM_MAP`], the General MIDI drum map, for hosted drum plugins and every other built-in
//!   drum instrument (such as the engine's `drum_sampler`, when it has one): every row sounds.
//! - [`DRUM_SYNTH_MAP`] for the built-in `drum_synth`. It plays kick, snare, clap, toms, hats,
//!   crash and ride on the GM notes, but treats 37 (GM side stick) as a second clap and has no
//!   tambourine, shaker or cowbell. So its rim row uses a note it ignores (31), and those four
//!   rows are marked as having no sound yet. Hits on them are kept and saved all the same.
//!
//! Switching the drum instrument moves every hit from one map's note to the other's
//! ([`remap`]), so a pattern keeps its rows.
//!
//! Rows can be muted (a performance toggle, saved in the tangents file, not in the session or
//! its undo history): a muted row's notes are not struck, whatever the instrument
//! ([`muted_pitches`], handed to the engine's per-track pitch filter). Keys 1…9 and 0 toggle
//! the first ten rows ([`row_for_digit`]) unless they have others (see `model::mute_keys`). The
//! row's name in the gutter toggles it too (alt: it moves the row to the other effect chain); the
//! speaker at the gutter's right edge plays the row, its mute hotkey stands at its left edge
//! ([`gutter_zone`]).

/// Whether each row is muted, bottom to top.
pub type RowMutes = [bool; ROWS.len()];

/// Rows, bottom to top as displayed.
pub const ROWS: [&str; 14] = ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd", "cr", "tb", "sh", "cb"];
/// Row height and the header above the rows.
pub const ROW_H: f32 = 16.0;
pub const HEADER_H: f32 = 30.0;
/// Height of the collapsed overview strip.
pub const OVERVIEW_H: f32 = 10.0;

/// The notes a drum instrument plays per row, and whether each row sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrumMap {
    pub name: &'static str,
    pub notes: [u8; 14],
    pub sounds: [bool; 14],
}

/// General MIDI percussion: kick 36, snare 38, side stick 37, clap 39, toms 41/47/50, closed hat
/// 42, open hat 46, ride 51, crash 49, tambourine 54, maracas 70 (the shaker), cowbell 56.
pub const GM_MAP: DrumMap = DrumMap { name: "general midi", notes: [36, 38, 37, 39, 41, 47, 50, 42, 46, 51, 49, 54, 70, 56], sounds: [true; 14] };

/// The built-in `drum_synth` (see the module text).
pub const DRUM_SYNTH_MAP: DrumMap = DrumMap {
    name: "drum synth",
    notes: [36, 38, 31, 39, 45, 47, 50, 42, 46, 51, 49, 54, 82, 56],
    sounds: [true, true, false, true, true, true, true, true, true, true, true, false, false, false],
};

/// The engine's synthesised drum kit (the fallback default).
pub const DRUM_SYNTH: &str = "drum_synth";
/// The engine's sampled drum kit: the default drum instrument when the engine has it.
pub const DRUM_SAMPLER: &str = "drum_sampler";

/// The drum instrument a new project starts with, from the built-in instrument ids the engine
/// lists: the sampler when it is there, else the synth.
pub fn default_instrument<'a>(builtin: impl IntoIterator<Item = &'a str>) -> &'static str {
    if builtin.into_iter().any(|id| id == DRUM_SAMPLER) { DRUM_SAMPLER } else { DRUM_SYNTH }
}

/// Whether a built-in instrument is a drum kit (listed for the drum track, not the synth).
pub fn is_drum_kit(id: &str) -> bool {
    id.starts_with("drum")
}

/// The map for a drum instrument (plugin id).
pub fn map_for(plugin: &str) -> &'static DrumMap {
    if plugin == DRUM_SYNTH { &DRUM_SYNTH_MAP } else { &GM_MAP }
}

impl DrumMap {
    /// The row a note belongs to, if any.
    pub fn row_of(&self, pitch: u8) -> Option<usize> {
        self.notes.iter().position(|&n| n == pitch)
    }

    /// The note a row sends.
    pub fn note(&self, row: usize) -> u8 {
        self.notes.get(row).copied().unwrap_or(36)
    }

    pub fn sounds(&self, row: usize) -> bool {
        self.sounds.get(row).copied().unwrap_or(false)
    }
}

/// The row a digit key toggles: 1 the kick (row 0) … 9 the open hat, 0 the ride (row 9).
pub fn row_for_digit(digit: u8) -> Option<usize> {
    match digit {
        1..=9 => Some(usize::from(digit) - 1),
        0 => Some(9),
        _ => None,
    }
}

/// The pitches a drum instrument with `map` must not strike for `mutes` (bit `n`: pitch `n`).
pub fn muted_pitches(map: &DrumMap, mutes: &RowMutes) -> u128 {
    mutes.iter().zip(map.notes.iter()).filter(|(m, _)| **m).fold(0u128, |acc, (_, &n)| acc | (1u128 << (n & 0x7f)))
}

/// Row mutes from the names saved in the tangents file (unknown names are ignored).
pub fn mutes_from_names(names: &[String]) -> RowMutes {
    let mut out = [false; ROWS.len()];
    for (m, row) in out.iter_mut().zip(ROWS) {
        *m = names.iter().any(|n| n == row);
    }
    out
}

/// The names of the muted rows, bottom to top.
pub fn names_of(mutes: &RowMutes) -> Vec<String> {
    ROWS.iter().zip(mutes).filter(|(_, m)| **m).map(|(r, _)| (*r).to_string()).collect()
}

/// The parts of a row's gutter cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GutterZone {
    /// The name: toggles the row's mute.
    Name,
    /// The speaker at the right edge: plays the row.
    Audition,
    /// The mute hotkey at the left edge (see `app::mute_keys`).
    Key,
}

/// Width of the speaker's part of the gutter, at its right edge.
pub const AUDITION_W: f32 = 20.0;

/// Width of the mute hotkeys' column at the margin's left edge (the track headers' and the canvas
/// layers' too): clear of the lights under the fold chevrons. What it says ends before its end:
/// see `app::mute_keys::MARK_END`.
pub const KEY_W: f32 = 17.0;

/// Which part of the gutter `x` (grid coordinates) is in; none right of the gutter. `key`: the
/// row shows its mute hotkey (else its place is the name's).
pub fn gutter_zone(x: f32, key: bool) -> Option<GutterZone> {
    use crate::model::viewport::GUTTER;
    if !(0.0..GUTTER).contains(&x) {
        None
    } else if x >= GUTTER - AUDITION_W {
        Some(GutterZone::Audition)
    } else if key && x < KEY_W {
        Some(GutterZone::Key)
    } else {
        Some(GutterZone::Name)
    }
}

/// For a switch from map `from` to map `to`: each pitch that changes, old to new.
pub fn remap(from: &DrumMap, to: &DrumMap) -> Vec<(u8, u8)> {
    from.notes.iter().zip(to.notes.iter()).filter(|(a, b)| a != b).map(|(a, b)| (*a, *b)).collect()
}

/// Top of a row's band (row 0, the kick, is at the bottom), every row shown.
#[cfg(test)]
pub fn row_top(row: usize) -> f32 {
    (ROWS.len().saturating_sub(1 + row)) as f32 * ROW_H
}

/// The row under `y` (grid coordinates), if any, every row shown.
#[cfg(test)]
pub fn row_at(y: f32) -> Option<usize> {
    let k = (y / ROW_H).floor();
    (k >= 0.0 && (k as usize) < ROWS.len()).then(|| ROWS.len() - 1 - k as usize)
}

/// Top of a row's band when only `rows` show (bottom to top), rows `row_h` high; none if it is
/// hidden.
pub fn row_top_in(rows: &[usize], row: usize, row_h: f32) -> Option<f32> {
    let i = rows.iter().position(|r| *r == row)?;
    Some((rows.len() - 1 - i) as f32 * row_h)
}

/// The row under `y` when only `rows` show (bottom to top), rows `row_h` high.
pub fn row_at_in(rows: &[usize], y: f32, row_h: f32) -> Option<usize> {
    let k = (y / row_h.max(1.0)).floor();
    if k < 0.0 || k as usize >= rows.len() {
        return None;
    }
    rows.get(rows.len() - 1 - k as usize).copied()
}

#[cfg(test)]
mod tests {
    use super::{DRUM_SYNTH_MAP, GM_MAP, ROW_H, ROWS, map_for, remap, row_at, row_top};

    #[test]
    fn every_map_gives_each_row_its_own_note() {
        for map in [&GM_MAP, &DRUM_SYNTH_MAP] {
            for (row, &note) in map.notes.iter().enumerate() {
                assert_eq!(map.row_of(note), Some(row), "{} {}", map.name, ROWS[row]);
            }
        }
        assert_eq!(GM_MAP.note(0), 36, "the kick is GM 36");
    }

    #[test]
    fn the_builtin_kit_marks_what_it_cannot_play() {
        let silent: Vec<&str> = (0..ROWS.len()).filter(|&r| !DRUM_SYNTH_MAP.sounds(r)).map(|r| ROWS[r]).collect();
        assert_eq!(silent, ["rim", "tb", "sh", "cb"]);
        // Its rim must not be 37 or 39, which drum_synth plays as a clap.
        assert!(![37, 39].contains(&DRUM_SYNTH_MAP.note(2)));
        assert!((0..ROWS.len()).all(|r| GM_MAP.sounds(r)), "a hosted kit plays every row");
        assert_eq!(map_for("drum_synth"), &DRUM_SYNTH_MAP);
        assert_eq!(map_for("vst3:ABC"), &GM_MAP);
        assert_eq!(map_for("drum_sampler"), &GM_MAP, "the sampler plays General MIDI");
    }

    #[test]
    fn the_sampler_is_the_default_when_the_engine_has_it() {
        use super::{default_instrument, is_drum_kit};
        assert_eq!(default_instrument(["subtractive_synth", "drum_synth"]), "drum_synth");
        assert_eq!(default_instrument(["subtractive_synth", "drum_synth", "drum_sampler"]), "drum_sampler");
        assert!(is_drum_kit("drum_sampler") && is_drum_kit("drum_synth") && !is_drum_kit("subtractive_synth"));
    }

    #[test]
    fn switching_maps_moves_only_what_differs_and_comes_back() {
        let there = remap(&DRUM_SYNTH_MAP, &GM_MAP);
        assert_eq!(there, vec![(31, 37), (45, 41), (82, 70)]);
        let back = remap(&GM_MAP, &DRUM_SYNTH_MAP);
        assert_eq!(back, vec![(37, 31), (41, 45), (70, 82)]);
        // No moved note lands on a note the other map keeps: a switch never merges two rows.
        for (_, to) in &there {
            assert!(!DRUM_SYNTH_MAP.notes.contains(to) || remap(&DRUM_SYNTH_MAP, &GM_MAP).iter().any(|(a, _)| a == to));
        }
        assert!(remap(&GM_MAP, &GM_MAP).is_empty());
    }

    #[test]
    fn digit_keys_count_rows_up_from_the_kick() {
        use super::row_for_digit;
        let named: Vec<&str> = [1, 2, 3, 4, 5, 6, 7, 8, 9, 0].iter().map(|&d| ROWS[row_for_digit(d).unwrap()]).collect();
        assert_eq!(named, ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd"]);
        assert_eq!(row_for_digit(10), None);
    }

    #[test]
    fn muted_rows_become_the_current_maps_pitches() {
        use super::{muted_pitches, mutes_from_names, names_of};
        let mut m = [false; 14];
        m[0] = true;
        m[2] = true;
        // The rim moves with the instrument: 37 on General MIDI, 31 on the drum synth.
        for map in [&GM_MAP, &DRUM_SYNTH_MAP] {
            let bits = muted_pitches(map, &m);
            let pitches: Vec<u8> = (0..128u8).filter(|p| bits & (1u128 << p) != 0).collect();
            let mut want = vec![map.note(0), map.note(2)];
            want.sort_unstable();
            assert_eq!(pitches, want, "{}", map.name);
        }
        assert_ne!(muted_pitches(&GM_MAP, &m), muted_pitches(&DRUM_SYNTH_MAP, &m));
        assert_eq!(muted_pitches(&GM_MAP, &[false; 14]), 0);
        assert_eq!(mutes_from_names(&names_of(&m)), m);
        assert_eq!(mutes_from_names(&["bd".into(), "nope".into()])[..1], [true]);
    }

    #[test]
    fn the_speaker_sits_at_the_gutters_right_edge() {
        use super::{GutterZone, KEY_W, gutter_zone};
        use crate::model::viewport::GUTTER;
        assert_eq!(gutter_zone(KEY_W + 1.0, true), Some(GutterZone::Name), "on the name");
        assert_eq!(gutter_zone(6.0, true), Some(GutterZone::Key));
        assert_eq!(gutter_zone(6.0, false), Some(GutterZone::Name), "no mark there: the name's");
        assert_eq!(gutter_zone(GUTTER - 4.0, true), Some(GutterZone::Audition));
        assert_eq!(gutter_zone(GUTTER + 1.0, true), None, "the grid");
        // The name (drawn from x 12, three letters at most) stays clear of the speaker.
        assert_eq!(gutter_zone(36.0, true), Some(GutterZone::Name));
    }

    #[test]
    fn hidden_rows_close_up() {
        use super::{row_at_in, row_top_in};
        let rows = [0, 7, 9];
        assert_eq!((row_top_in(&rows, 9, ROW_H), row_top_in(&rows, 7, ROW_H), row_top_in(&rows, 0, ROW_H)), (Some(0.0), Some(ROW_H), Some(2.0 * ROW_H)));
        assert_eq!(row_top_in(&rows, 1, ROW_H), None, "hidden");
        assert_eq!(row_at_in(&rows, ROW_H * 1.5, ROW_H), Some(7));
        assert_eq!(row_at_in(&rows, 30.0 * 1.5, 30.0), Some(7), "taller rows");
        assert_eq!(row_at_in(&rows, ROW_H * 3.5, ROW_H), None);
        let all: Vec<usize> = (0..ROWS.len()).collect();
        assert_eq!(row_at_in(&all, 4.0, ROW_H), row_at(4.0), "every row: as before");
    }

    #[test]
    fn rows_stack_bottom_up() {
        assert!(row_top(0) > row_top(1), "the kick is at the bottom");
        for r in 0..ROWS.len() {
            assert_eq!(row_at(row_top(r) + ROW_H / 2.0), Some(r));
        }
        assert_eq!(row_at(-1.0), None);
    }
}
