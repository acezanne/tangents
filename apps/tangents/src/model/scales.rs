//! Roots, modes and scales. The mode list is the scale dictionary of the web prototype (the
//! scale types of tonal.js, MIT): a name and its pitch-class set, written as twelve bits where
//! bit `i` is the note `i` semitones above the root. Common modes come first, the rest follow
//! alphabetically.

use soundcraft_dsp::scales::{COMMON, SCALES};
pub use soundcraft_dsp::scales::{COMMON_COUNT, NOTE_NAMES};

/// Every mode name, common modes first, then the rest alphabetically.
pub fn mode_names() -> Vec<&'static str> {
    let mut rest: Vec<&'static str> = SCALES.iter().map(|s| s.0).filter(|n| !COMMON.contains(n)).collect();
    rest.sort_unstable();
    COMMON.iter().copied().filter(|c| SCALES.iter().any(|s| s.0 == *c)).chain(rest).collect()
}

/// Whether `mode` is a known mode.
pub fn is_mode(mode: &str) -> bool {
    SCALES.iter().any(|s| s.0 == mode)
}

/// Which of the twelve pitch classes (C = 0) belong to `mode` on `root`. An unknown mode counts
/// every pitch class in.
pub fn pitch_classes(root: u8, mode: &str) -> [bool; 12] {
    let Some(&(_, bits)) = SCALES.iter().find(|s| s.0 == mode) else { return [true; 12] };
    let mut out = [false; 12];
    for (i, slot) in out.iter_mut().enumerate() {
        let interval = (i + 12 - usize::from(root % 12)) % 12;
        *slot = bits & (1 << interval) != 0;
    }
    out
}

/// The notes of `mode` as semitones above its root, ascending from 0 (none for an unknown mode).
pub fn steps(mode: &str) -> Option<Vec<u8>> {
    let &(_, bits) = SCALES.iter().find(|s| s.0 == mode)?;
    Some((0..12u8).filter(|i| bits & (1 << i) != 0).collect())
}

/// The mode whose pitch classes are `mask` (bit `i`: `i` semitones above the root), if any.
pub fn mode_of(mask: u16) -> Option<&'static str> {
    mode_names().into_iter().find(|m| soundcraft_dsp::scales::mask_of(m) == Some(mask & 0xfff))
}

/// Lowercase note name with octave, MIDI 60 = "c4".
pub fn pitch_name(pitch: u8) -> String {
    format!("{}{}", NOTE_NAMES[usize::from(pitch % 12)].to_lowercase(), i32::from(pitch / 12) - 1)
}

/// The key as the engine's key signature stores it: "C minor", "F# lydian dominant".
pub fn key_text(root: u8, mode: &str) -> String {
    format!("{} {mode}", NOTE_NAMES[usize::from(root % 12)])
}

/// Reads a key signature written by [`key_text`]; `None` for anything else.
pub fn parse_key(text: &str) -> Option<(u8, String)> {
    let (root, mode) = text.trim().split_once(' ')?;
    let root = NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(root))?;
    let mode = mode.trim().to_lowercase();
    is_mode(&mode).then(|| (u8::try_from(root).unwrap_or(0), mode))
}

#[cfg(test)]
mod tests {
    use super::{COMMON_COUNT, key_text, mode_names, parse_key, pitch_classes, pitch_name};

    #[test]
    fn common_modes_lead_and_every_mode_is_listed_once() {
        let names = mode_names();
        assert_eq!(&names[..3], &["major", "minor", "dorian"]);
        assert!(names.len() > 100);
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
        let rest = &names[COMMON_COUNT..];
        assert!(rest.windows(2).all(|w| w[0] < w[1]), "the rest is alphabetical");
    }

    #[test]
    fn scales_follow_the_root() {
        let c_major = pitch_classes(0, "major");
        assert_eq!(c_major.iter().filter(|b| **b).count(), 7);
        assert!(c_major[0] && c_major[4] && !c_major[1]);
        // A minor has the same notes as C major.
        assert_eq!(pitch_classes(9, "minor"), c_major);
        // D dorian too, but not D major (F# instead of F).
        assert_eq!(pitch_classes(2, "dorian"), c_major);
        assert_ne!(pitch_classes(2, "major"), c_major);
        assert_eq!(pitch_classes(5, "no such mode"), [true; 12]);
    }

    #[test]
    fn keys_round_trip_through_their_text() {
        for (root, mode) in [(0, "minor"), (6, "lydian #5p pentatonic"), (11, "messiaen's mode #3")] {
            assert_eq!(parse_key(&key_text(root, mode)), Some((root, mode.to_string())));
        }
        assert_eq!(parse_key("H minor"), None);
        assert_eq!(parse_key("C nonsense"), None);
        assert_eq!(pitch_name(60), "c4");
        assert_eq!(pitch_name(61), "c#4");
    }
}
