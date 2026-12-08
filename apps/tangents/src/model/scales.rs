//! Roots, modes and scales. The mode list is the scale dictionary of the web prototype (the
//! scale types of tonal.js, MIT): a name and its pitch-class set, written as twelve bits where
//! bit `i` is the note `i` semitones above the root. Common modes come first, the rest follow
//! alphabetically.

/// Pitch-class names, C = 0.
pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The modes listed first, in this order; the mode list draws a divider after them.
const COMMON: [&str; 15] = [
    "major",
    "minor",
    "dorian",
    "phrygian",
    "lydian",
    "mixolydian",
    "locrian",
    "harmonic minor",
    "melodic minor",
    "major pentatonic",
    "minor pentatonic",
    "major blues",
    "minor blues",
    "whole tone",
    "chromatic",
];

/// Number of common modes at the head of [`mode_names`].
pub const COMMON_COUNT: usize = COMMON.len();

/// Every scale: name and pitch-class bits.
static SCALES: [(&str, u16); 110] = [
    ("major pentatonic", 0b001010010101),
    ("major", 0b101010110101),
    ("minor", 0b010110101101),
    ("major blues", 0b001010011101),
    ("minor blues", 0b010011101001),
    ("melodic minor", 0b101010101101),
    ("harmonic minor", 0b100110101101),
    ("bebop", 0b111010110101),
    ("diminished", 0b101101101101),
    ("dorian", 0b011010101101),
    ("lydian", 0b101011010101),
    ("mixolydian", 0b011010110101),
    ("phrygian", 0b010110101011),
    ("locrian", 0b010101101011),
    ("ionian pentatonic", 0b100010110001),
    ("mixolydian pentatonic", 0b010010110001),
    ("ritusen", 0b001010100101),
    ("egyptian", 0b010010100101),
    ("neapolitan major pentatonic", 0b010001110001),
    ("vietnamese 1", 0b000110101001),
    ("pelog", 0b000110001011),
    ("kumoijoshi", 0b000110100011),
    ("hirajoshi", 0b000110001101),
    ("iwato", 0b010001100011),
    ("in-sen", 0b010010100011),
    ("lydian pentatonic", 0b100011010001),
    ("malkos raga", 0b010100101001),
    ("locrian pentatonic", 0b010001101001),
    ("minor pentatonic", 0b010010101001),
    ("minor six pentatonic", 0b001010101001),
    ("flat three pentatonic", 0b001010001101),
    ("flat six pentatonic", 0b000110010101),
    ("scriabin", 0b001010010011),
    ("whole tone pentatonic", 0b010101010001),
    ("lydian #5p pentatonic", 0b100101010001),
    ("lydian dominant pentatonic", 0b010011010001),
    ("minor #7m pentatonic", 0b100010101001),
    ("super locrian pentatonic", 0b010001011001),
    ("minor hexatonic", 0b100010101101),
    ("augmented", 0b100110011001),
    ("piongio", 0b011010100101),
    ("prometheus neapolitan", 0b011001010011),
    ("prometheus", 0b011001010101),
    ("mystery #1", 0b010101010011),
    ("six tone symmetric", 0b001100110011),
    ("whole tone", 0b010101010101),
    ("messiaen's mode #5", 0b100011100011),
    ("locrian major", 0b010101110101),
    ("double harmonic lydian", 0b100111010011),
    ("altered", 0b010101011011),
    ("locrian #2", 0b010101101101),
    ("mixolydian b6", 0b010110110101),
    ("lydian dominant", 0b011011010101),
    ("lydian augmented", 0b101101010101),
    ("dorian b2", 0b011010101011),
    ("ultralocrian", 0b001101011011),
    ("locrian 6", 0b011001101011),
    ("augmented heptatonic", 0b100110111001),
    ("dorian #4", 0b011011001101),
    ("lydian diminished", 0b101011001101),
    ("leading whole tone", 0b110101010101),
    ("lydian minor", 0b010111010101),
    ("phrygian dominant", 0b010110110011),
    ("neapolitan minor", 0b100110101011),
    ("neapolitan major", 0b101010101011),
    ("harmonic major", 0b100110110101),
    ("double harmonic major", 0b100110110011),
    ("hungarian minor", 0b100111001101),
    ("hungarian major", 0b011011011001),
    ("oriental", 0b011001110011),
    ("flamenco", 0b010011011011),
    ("todi raga", 0b100111001011),
    ("persian", 0b100101110011),
    ("enigmatic", 0b110101010011),
    ("major augmented", 0b101100110101),
    ("lydian #9", 0b101011011001),
    ("dorian b5", 0b011001101101),
    ("phrygian b4", 0b010110011011),
    ("mixolydian b2", 0b011010110011),
    ("lydian augmented #2", 0b101101011001),
    ("locrian bb7", 0b001101101011),
    ("lydian augmented dominant", 0b011101010101),
    ("locrian #2 b4", 0b010101011101),
    ("altered bb3", 0b010101010111),
    ("lydian #6", 0b110011010101),
    ("mixolydian augmented", 0b011100110101),
    ("aeolian #4", 0b010111001101),
    ("locrian dominant", 0b010101110011),
    ("ionian #2", 0b101010111001),
    ("ultralocrian bb3", 0b001101010111),
    ("lydian #2 #6", 0b110011011001),
    ("ultraphrygian", 0b001110011011),
    ("ionian augmented #2", 0b101100111001),
    ("locrian bb3 bb7", 0b001101100111),
    ("messiaen's mode #4", 0b100111100111),
    ("purvi raga", 0b100111110011),
    ("spanish heptatonic", 0b010110111011),
    ("bebop minor", 0b011010111101),
    ("bebop major", 0b101110110101),
    ("bebop locrian", 0b010111101011),
    ("minor bebop", 0b110110101101),
    ("ichikosucho", 0b101011110101),
    ("minor six diminished", 0b101110101101),
    ("half-whole diminished", 0b011011011011),
    ("kafi raga", 0b111010111001),
    ("messiaen's mode #6", 0b110101110101),
    ("composite blues", 0b011011111101),
    ("messiaen's mode #3", 0b110111011101),
    ("messiaen's mode #7", 0b101111101111),
    ("chromatic", 0b111111111111),
];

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
