//! The note values a note handle's length menu offers (see `app::note_len`): a whole note down
//! to a thirty-second, with the dotted and the triplet ones between, longest first.

/// How a note value is written: its head open or filled, with a stem, its flags, a dot after
/// it, a small 3 over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Value {
    pub name: &'static str,
    /// Its length, beats (quarter notes).
    pub beats: f64,
    pub open: bool,
    pub stem: bool,
    pub flags: u8,
    pub dotted: bool,
    pub triplet: bool,
}

const fn value(name: &'static str, beats: f64, open: bool, stem: bool, flags: u8, dotted: bool, triplet: bool) -> Value {
    Value { name, beats, open, stem, flags, dotted, triplet }
}

/// The values, longest first.
pub const VALUES: [Value; 14] = [
    value("whole", 4.0, true, false, 0, false, false),
    value("dotted half", 3.0, true, true, 0, true, false),
    value("half", 2.0, true, true, 0, false, false),
    value("dotted quarter", 1.5, false, true, 0, true, false),
    value("triplet half", 4.0 / 3.0, true, true, 0, false, true),
    value("quarter", 1.0, false, true, 0, false, false),
    value("dotted eighth", 0.75, false, true, 1, true, false),
    value("triplet quarter", 2.0 / 3.0, false, true, 0, false, true),
    value("eighth", 0.5, false, true, 1, false, false),
    value("dotted 16th", 0.375, false, true, 2, true, false),
    value("triplet eighth", 1.0 / 3.0, false, true, 1, false, true),
    value("16th", 0.25, false, true, 2, false, false),
    value("triplet 16th", 1.0 / 6.0, false, true, 2, false, true),
    value("32nd", 0.125, false, true, 3, false, false),
];

/// What the menu's first stop is called: no length of the note's own (the path gives it).
pub const AUTO: &str = "from the curve";

/// The value `beats` long, if it is one of them.
pub fn index_of(beats: f64) -> Option<usize> {
    VALUES.iter().position(|v| (v.beats - beats).abs() < 1e-3)
}

/// What a note's own length (`None`: the path's) is called.
pub fn name_of(len: Option<f64>) -> String {
    match len {
        None => AUTO.to_string(),
        Some(b) => index_of(b).map_or_else(|| format!("{b:.2} beats"), |i| VALUES[i].name.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_run_from_a_whole_note_to_a_thirty_second_longest_first() {
        assert!(VALUES.windows(2).all(|w| w[0].beats > w[1].beats));
        assert_eq!((VALUES[0].name, VALUES[0].beats), ("whole", 4.0));
        assert_eq!((VALUES[13].name, VALUES[13].beats, VALUES[13].flags), ("32nd", 0.125, 3));
        // A dotted one is half as long again, a triplet two thirds, as the plain one written alike.
        for v in VALUES.iter().filter(|v| v.dotted || v.triplet) {
            let plain = VALUES.iter().find(|p| !p.dotted && !p.triplet && (p.open, p.stem, p.flags) == (v.open, v.stem, v.flags)).unwrap();
            let k = if v.dotted { 1.5 } else { 2.0 / 3.0 };
            assert!((v.beats - plain.beats * k).abs() < 1e-9, "{}", v.name);
        }
        assert_eq!(name_of(Some(1.5)), "dotted quarter");
        assert_eq!(name_of(Some(1.3)), "1.30 beats");
        assert_eq!(name_of(None), AUTO);
    }
}
