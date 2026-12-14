//! tg-mid's sounds: the 128 General MIDI programs by their GM names (lowercase), in their 16
//! families of eight, then the drum kits of the bank's percussion bank (128).

/// The melodic programs.
pub const PROGRAMS: usize = 128;
/// The kits after them.
pub const KITS: usize = 12;
/// Every sound: the programs, then the kits.
pub const SOUND_COUNT: usize = PROGRAMS + KITS;

/// The families, eight programs each, then the kits'.
pub const FAMILIES: [&str; 17] = [
    "piano",
    "chromatic percussion",
    "organ",
    "guitar",
    "bass",
    "strings",
    "ensemble",
    "brass",
    "reed",
    "pipe",
    "synth lead",
    "synth pad",
    "synth effects",
    "ethnic",
    "percussive",
    "sound effects",
    "kits",
];

/// The kits' family (the last).
pub const KIT_FAMILY: usize = 16;

/// The kits: their program number in bank 128, as the sound list names them.
pub const KIT_PROGRAMS: [u8; KITS] = [0, 1, 2, 8, 16, 24, 25, 26, 32, 40, 48, 56];

/// Every sound's name, in the parameter's order (its value is the index).
pub static SOUNDS: [&str; SOUND_COUNT] = [
    // piano
    "acoustic grand piano",
    "bright acoustic piano",
    "electric grand piano",
    "honky-tonk piano",
    "electric piano 1",
    "electric piano 2",
    "harpsichord",
    "clavi",
    // chromatic percussion
    "celesta",
    "glockenspiel",
    "music box",
    "vibraphone",
    "marimba",
    "xylophone",
    "tubular bells",
    "dulcimer",
    // organ
    "drawbar organ",
    "percussive organ",
    "rock organ",
    "church organ",
    "reed organ",
    "accordion",
    "harmonica",
    "tango accordion",
    // guitar
    "acoustic guitar (nylon)",
    "acoustic guitar (steel)",
    "electric guitar (jazz)",
    "electric guitar (clean)",
    "electric guitar (muted)",
    "overdriven guitar",
    "distortion guitar",
    "guitar harmonics",
    // bass
    "acoustic bass",
    "electric bass (finger)",
    "electric bass (pick)",
    "fretless bass",
    "slap bass 1",
    "slap bass 2",
    "synth bass 1",
    "synth bass 2",
    // strings
    "violin",
    "viola",
    "cello",
    "contrabass",
    "tremolo strings",
    "pizzicato strings",
    "orchestral harp",
    "timpani",
    // ensemble
    "string ensemble 1",
    "string ensemble 2",
    "synth strings 1",
    "synth strings 2",
    "choir aahs",
    "voice oohs",
    "synth voice",
    "orchestra hit",
    // brass
    "trumpet",
    "trombone",
    "tuba",
    "muted trumpet",
    "french horn",
    "brass section",
    "synth brass 1",
    "synth brass 2",
    // reed
    "soprano sax",
    "alto sax",
    "tenor sax",
    "baritone sax",
    "oboe",
    "english horn",
    "bassoon",
    "clarinet",
    // pipe
    "piccolo",
    "flute",
    "recorder",
    "pan flute",
    "blown bottle",
    "shakuhachi",
    "whistle",
    "ocarina",
    // synth lead
    "lead 1 (square)",
    "lead 2 (sawtooth)",
    "lead 3 (calliope)",
    "lead 4 (chiff)",
    "lead 5 (charang)",
    "lead 6 (voice)",
    "lead 7 (fifths)",
    "lead 8 (bass + lead)",
    // synth pad
    "pad 1 (new age)",
    "pad 2 (warm)",
    "pad 3 (polysynth)",
    "pad 4 (choir)",
    "pad 5 (bowed)",
    "pad 6 (metallic)",
    "pad 7 (halo)",
    "pad 8 (sweep)",
    // synth effects
    "fx 1 (rain)",
    "fx 2 (soundtrack)",
    "fx 3 (crystal)",
    "fx 4 (atmosphere)",
    "fx 5 (brightness)",
    "fx 6 (goblins)",
    "fx 7 (echoes)",
    "fx 8 (sci-fi)",
    // ethnic
    "sitar",
    "banjo",
    "shamisen",
    "koto",
    "kalimba",
    "bag pipe",
    "fiddle",
    "shanai",
    // percussive
    "tinkle bell",
    "agogo",
    "steel drums",
    "woodblock",
    "taiko drum",
    "melodic tom",
    "synth drum",
    "reverse cymbal",
    // sound effects
    "guitar fret noise",
    "breath noise",
    "seashore",
    "bird tweet",
    "telephone ring",
    "helicopter",
    "applause",
    "gunshot",
    // kits
    "standard kit",
    "standard kit 2",
    "standard kit 3",
    "room kit",
    "power kit",
    "electronic kit",
    "drum machine kit",
    "dance kit",
    "jazz kit",
    "brush kit",
    "orchestra kit",
    "effects kit",
];

/// Sound `i`'s family (0 … 16).
pub fn family_of(i: usize) -> usize {
    if i >= PROGRAMS { KIT_FAMILY } else { i / 8 }
}

/// The sounds of family `f`: their indices.
pub fn family_sounds(f: usize) -> std::ops::Range<usize> {
    if f >= KIT_FAMILY { PROGRAMS..SOUND_COUNT } else { f * 8..f * 8 + 8 }
}

/// Whether sound `i` is a kit.
pub fn is_kit(i: usize) -> bool {
    i >= PROGRAMS
}

/// Sound `i`'s name ("" past the list).
pub fn name(i: usize) -> &'static str {
    SOUNDS.get(i).copied().unwrap_or("")
}
