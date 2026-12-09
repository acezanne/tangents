//! Roots and scales (tangents fork): the scale dictionary of the tangents app (the scale types
//! of tonal.js, MIT), a name and its pitch-class set written as twelve bits where bit `i` is the
//! note `i` semitones above the root. It lives here because the mixer reads the session's key
//! signature for plugins that follow the key (see [`crate::Transport::key`]).

/// Pitch-class names, C = 0.
pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The modes listed first, in this order; the mode list draws a divider after them.
pub const COMMON: [&str; 15] = [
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
pub static SCALES: [(&str, u16); 110] = [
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

/// The pitch-class bits of `mode` (bit `i`: `i` semitones above the root).
pub fn mask_of(mode: &str) -> Option<u16> {
    SCALES.iter().find(|s| s.0 == mode).map(|s| s.1)
}

/// Reads a key signature as tangents writes it ("C minor", "F# lydian dominant") into its root
/// pitch class and scale bits, without allocating (the mixer calls it on the audio thread).
pub fn parse_key(text: &str) -> Option<(u8, u16)> {
    let (root, mode) = text.trim().split_once(' ')?;
    let root = NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(root))?;
    let mode = mode.trim();
    let bits = SCALES.iter().find(|s| s.0.eq_ignore_ascii_case(mode))?.1;
    Some((u8::try_from(root).ok()?, bits))
}

#[cfg(test)]
mod tests {
    use super::{mask_of, parse_key};

    #[test]
    fn keys_read_as_root_and_bits() {
        assert_eq!(parse_key("C minor"), Some((0, 0b010110101101)));
        assert_eq!(parse_key("F# Lydian Dominant").map(|k| k.0), Some(6));
        assert_eq!(mask_of("chromatic"), Some(0xfff));
        assert_eq!(parse_key("H major"), None);
        assert_eq!(parse_key("C nothing"), None);
    }
}
