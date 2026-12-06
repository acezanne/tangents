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

/// Rows, bottom to top as displayed.
pub const ROWS: [&str; 14] = ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd", "cr", "tb", "sh", "cb"];
/// Row height and the header above the rows.
pub const ROW_H: f32 = 16.0;
pub const HEADER_H: f32 = 30.0;
/// Height of the collapsed overview strip.
pub const OVERVIEW_H: f32 = 10.0;

/// The rows' total height.
pub fn body_h() -> f32 {
    ROWS.len() as f32 * ROW_H
}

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

/// For a switch from map `from` to map `to`: each pitch that changes, old to new.
pub fn remap(from: &DrumMap, to: &DrumMap) -> Vec<(u8, u8)> {
    from.notes.iter().zip(to.notes.iter()).filter(|(a, b)| a != b).map(|(a, b)| (*a, *b)).collect()
}

/// Top of a row's band (row 0, the kick, is at the bottom).
pub fn row_top(row: usize) -> f32 {
    (ROWS.len().saturating_sub(1 + row)) as f32 * ROW_H
}

/// The row under `y` (grid coordinates), if any.
pub fn row_at(y: f32) -> Option<usize> {
    let k = (y / ROW_H).floor();
    (k >= 0.0 && (k as usize) < ROWS.len()).then(|| ROWS.len() - 1 - k as usize)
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
    fn rows_stack_bottom_up() {
        assert!(row_top(0) > row_top(1), "the kick is at the bottom");
        for r in 0..ROWS.len() {
            assert_eq!(row_at(row_top(r) + ROW_H / 2.0), Some(r));
        }
        assert_eq!(row_at(-1.0), None);
    }
}
