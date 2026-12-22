//! Chords from outside the scale: the chord panel's three off-scale rows, one chord a scale
//! degree each, all absolute chords ([`Abs`]) that bring a scale with them ([`Implied`]) for the
//! "shift" rule.
//!
//! - **borrowed**: the basic chord on the same degree of the parallel scale ([`parallel`], on the
//!   same tonic), which is the scale it brings.
//! - **leading**: the dominant 7th a fifth above the degree's root, the chord that resolves to
//!   the one above it in the column; it brings mixolydian on its root, or phrygian dominant (the
//!   fifth mode of the harmonic minor) when it resolves to a minor (or diminished) chord.
//! - **opposite**: the triad a tritone away of the other quality (major to minor; minor and
//!   diminished to major); it brings lydian on its root when major, dorian when minor.
//!
//! **Shifting** ([`shift_into`]) moves a note of the track's scale to the same place in the
//! scale brought, counted from the chord's root; a scale of another size takes the nearest note.

use super::{Abs, Implied, Kind, Scale, Voicing, intervals, snap};

/// The off-scale rows, in the order the grid shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Off {
    Borrowed,
    Leading,
    Opposite,
}

impl Off {
    pub const ALL: [Off; 3] = [Off::Borrowed, Off::Leading, Off::Opposite];

    pub fn label(self) -> &'static str {
        match self {
            Off::Borrowed => "borrowed",
            Off::Leading => "leading",
            Off::Opposite => "opposite",
        }
    }
}

/// The parallel scale of `mode`, always of its size (none: no sensible one).
pub fn parallel(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "major" => "minor",
        "minor" => "major",
        "dorian" => "mixolydian",
        "mixolydian" => "dorian",
        "lydian" => "phrygian",
        "phrygian" | "locrian" => "lydian",
        "major pentatonic" => "minor pentatonic",
        "minor pentatonic" => "major pentatonic",
        "major blues" => "minor blues",
        "minor blues" => "major blues",
        "bebop" => "minor bebop",
        "minor bebop" => "bebop",
        "bebop major" => "bebop minor",
        "bebop minor" => "bebop major",
        // The others by size and third: the plain scale of the other third. (Of six or eight
        // notes and more there is none.)
        _ => {
            let steps = crate::model::scales::steps(mode)?;
            let (minor, major) = (steps.contains(&3), steps.contains(&4));
            match steps.len() {
                7 if major => "minor",
                7 => "major",
                5 if major => "minor pentatonic",
                5 if minor => "major pentatonic",
                _ => return None,
            }
        }
    })
}

/// Written pitch `p` of `from` moved to the chord on `root` (pitch class) that brings scale `to`:
/// the tonic goes up to the root (as [`super::shift`] goes up), the notes above it to those above
/// the root in `to`. A note outside `from` keeps its distance above the scale note under it.
pub fn shift_into(p: u8, from: &Scale, to: &Scale, root: u8) -> u8 {
    if from.is_empty() || to.is_empty() {
        return p;
    }
    let up = (i64::from(root) - i64::from(from.root)).rem_euclid(12);
    let rel = i64::from(p) - i64::from(from.root);
    let (oct, r) = (rel.div_euclid(12), rel.rem_euclid(12));
    let k = from.steps.iter().rposition(|s| i64::from(*s) <= r).unwrap_or(0);
    let step = i64::from(from.steps.get(k).copied().unwrap_or(0));
    let base = i64::from(from.root) + 12 * oct + up;
    let at = (0..to.len() as i64).find(|d| to.pc(*d) == root % 12);
    match at.filter(|_| from.len() == to.len()) {
        Some(d) => super::into_range(base + to.at(d + k as i64) - to.at(d) + r - step),
        None => {
            let tones: Vec<u8> = (0..to.len() as i64).map(|i| to.pc(i)).collect();
            super::into_range(i64::from(snap(super::into_range(base + step), &tones)) + r - step)
        }
    }
}

impl Scale {
    /// Whether the basic chord on `degree` is minor (or diminished): by its own third, else by
    /// the scale's third above it.
    fn minorish(&self, degree: usize) -> bool {
        let root = self.pc(degree as i64);
        let own = self.chord(degree, Kind::Triad, Voicing::Full).map(|c| intervals(&c.full)).unwrap_or_default();
        let has = |iv: u8| (0..self.len() as i64).any(|i| (12 + self.pc(i) - root) % 12 == iv);
        match (own.contains(&3), own.contains(&4)) {
            (true, _) => true,
            (_, true) => false,
            _ => has(3) && !has(4),
        }
    }

    /// Off-scale row `row` for this scale, `mode` its name: a chord a degree (none: no such row).
    pub fn off_row(&self, mode: &str, row: Off) -> Option<Vec<Abs>> {
        let n = self.len();
        match row {
            Off::Borrowed => {
                let name = parallel(mode)?;
                let to = Scale::of(self.root, name).filter(|t| t.len() == n)?;
                let chord = |d| to.chord(d, Kind::Triad, Voicing::Full).map(|c| Abs { implied: Some(Implied::of(self.root, name)), ..Abs::of(&c) });
                (0..n).map(chord).collect()
            }
            Off::Leading => Some(
                (0..n)
                    .map(|d| {
                        let root = (self.pc(d as i64) + 7) % 12;
                        let mode = if self.minorish(d) { "phrygian dominant" } else { "mixolydian" };
                        Abs { root, kind: Kind::Seventh, stack: vec![0, 4, 7, 10], implied: Some(Implied::of(root, mode)) }
                    })
                    .collect(),
            ),
            Off::Opposite => Some(
                (0..n)
                    .map(|d| {
                        let root = (self.pc(d as i64) + 6) % 12;
                        let (third, mode) = if self.minorish(d) { (4, "lydian") } else { (3, "dorian") };
                        Abs { root, kind: Kind::Triad, stack: vec![0, third, 7], implied: Some(Implied::of(root, mode)) }
                    })
                    .collect(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Pick, Role, Rule, maps, realise};
    use super::*;

    fn names(root: u8, mode: &str, row: Off) -> Vec<String> {
        let s = Scale::of(root, mode).unwrap();
        s.off_row(mode, row).unwrap().iter().map(|a| a.name_in(root, mode)).collect()
    }

    /// The maps of the chord in column `d` of `row` on a track in the key.
    fn mapped(root: u8, mode: &str, row: Off, d: usize, rule: Rule) -> [u8; 128] {
        let a = Scale::of(root, mode).unwrap().off_row(mode, row).unwrap()[d].clone();
        let (s, c) = realise(&Pick::of_abs(a), root, mode, Voicing::Shell).unwrap();
        maps(&s, &c, 0, rule, Role::Follow).weak
    }

    #[test]
    fn the_rows_of_c_major_a_minor_and_dorian() {
        assert_eq!(names(0, "major", Off::Borrowed), ["Cm", "Ddim", "Eb", "Fm", "Gm", "Ab", "Bb"]);
        assert_eq!(names(0, "major", Off::Leading), ["G7", "A7", "B7", "C7", "D7", "E7", "F#7"]);
        assert_eq!(names(0, "major", Off::Opposite), ["F#m", "Ab", "Bb", "Bm", "C#m", "Eb", "F"]);
        assert_eq!(names(9, "minor", Off::Borrowed), ["A", "Bm", "C#m", "D", "E", "F#m", "G#dim"]);
        assert_eq!(names(9, "minor", Off::Leading), ["E7", "F#7", "G7", "A7", "B7", "C7", "D7"]);
        assert_eq!(names(9, "minor", Off::Opposite), ["Eb", "F", "F#m", "Ab", "Bb", "Bm", "C#m"]);
        // D dorian: borrowed from D mixolydian.
        assert_eq!(names(2, "dorian", Off::Borrowed), ["D", "Em", "F#dim", "G", "Am", "Bm", "C"]);
        assert_eq!(names(2, "dorian", Off::Leading), ["A7", "B7", "C7", "D7", "E7", "F#7", "G7"]);
        assert_eq!(names(2, "dorian", Off::Opposite), ["Ab", "Bb", "Bm", "C#m", "Eb", "F", "F#m"]);
    }

    #[test]
    fn other_scale_sizes_have_the_rows_that_make_sense() {
        // C major pentatonic (C D E G A) borrows from the minor pentatonic (C Eb F G Bb): its
        // stacks, as its own basic row's.
        let s = Scale::of(0, "major pentatonic").unwrap();
        let b = s.off_row("major pentatonic", Off::Borrowed).unwrap();
        assert_eq!(b.iter().map(|a| a.full()).collect::<Vec<_>>()[0], vec![0, 5, 10]);
        assert_eq!(b.len(), 5);
        assert_eq!(names(0, "major pentatonic", Off::Leading), ["G7", "A7", "B7", "D7", "E7"]);
        assert_eq!(names(0, "major pentatonic", Off::Opposite), ["F#m", "G#m", "Bb", "C#m", "Eb"]);
        // Whole tone: no parallel, the other two rows stand.
        let w = Scale::of(0, "whole tone").unwrap();
        assert!(w.off_row("whole tone", Off::Borrowed).is_none());
        assert_eq!(w.off_row("whole tone", Off::Leading).unwrap().len(), 6);
        // Every scale's parallel is of its size and another scale.
        for m in crate::model::scales::mode_names() {
            if let Some(p) = parallel(m) {
                assert_ne!(p, m);
                assert_eq!(Scale::of(0, p).unwrap().len(), Scale::of(0, m).unwrap().len(), "{m}");
            }
        }
    }

    #[test]
    fn an_off_scale_chord_snaps_to_its_tones_and_shifts_into_the_scale_it_brings() {
        let of = |row, d, rule, ps: &[u8]| ps.iter().map(|p| mapped(0, "major", row, d, rule)[usize::from(*p)]).collect::<Vec<_>>();
        // Borrowed Ab (Ab C Eb), from c minor: the tonic's triad becomes it, the scale c minor's.
        assert_eq!(of(Off::Borrowed, 5, Rule::Snap, &[60, 64, 67, 69]), [60, 63, 68, 68]);
        assert_eq!(of(Off::Borrowed, 5, Rule::Shift, &[60, 62, 64, 65, 67, 69, 71, 72]), [68, 70, 72, 74, 75, 77, 79, 80]);
        // Leading E7 (to a minor): phrygian dominant on e: e f g# a b c d.
        assert_eq!(of(Off::Leading, 5, Rule::Snap, &[60, 64, 67, 69]), [59, 64, 68, 68]);
        assert_eq!(of(Off::Leading, 5, Rule::Shift, &[60, 62, 64, 65, 67, 69, 71]), [64, 65, 68, 69, 71, 72, 74]);
        // Leading C7 (to F, major): mixolydian on c.
        assert_eq!(of(Off::Leading, 3, Rule::Shift, &[60, 64, 67, 71]), [60, 64, 67, 70]);
        // Opposite F#m: dorian on f#; opposite Eb (of a minor): lydian on eb.
        assert_eq!(of(Off::Opposite, 0, Rule::Snap, &[60, 64, 67]), [61, 66, 66]);
        assert_eq!(of(Off::Opposite, 0, Rule::Shift, &[60, 64, 67, 69]), [66, 69, 73, 75]);
        assert_eq!(of(Off::Opposite, 5, Rule::Shift, &[60, 64, 65, 67]), [63, 67, 69, 70]);
        // Shift + snap strong: the strong notes land on the chord's tones.
        let a = Scale::of(0, "major").unwrap().off_row("major", Off::Leading).unwrap()[5].clone();
        let (s, c) = realise(&Pick::of_abs(a), 0, "major", Voicing::Shell).unwrap();
        let m = maps(&s, &c, 0, Rule::ShiftSnap, Role::Follow);
        assert_eq!((m.weak[62], m.strong[62]), (65, 64), "D: f weak, e strong");
        // A five-note track under a seven-note scale brought: up to the root, then the nearest
        // note of it.
        let p = mapped(0, "major pentatonic", Off::Leading, 4, Rule::Shift);
        assert_eq!([60, 62, 64, 67, 69].map(|n: usize| p[n]), [64, 65, 68, 71, 72]);
    }

    #[test]
    fn an_implied_scale_equal_to_the_tracks_own_shifts_as_the_degree_does() {
        for mode in ["major", "minor", "dorian", "major pentatonic"] {
            let s = Scale::of(4, mode).unwrap();
            for d in 0..s.len() {
                for p in 12..110 {
                    assert_eq!(shift_into(p, &s, &s, s.pc(d as i64)), super::super::shift(p, &s, d));
                }
            }
        }
    }

    #[test]
    fn stored_picks_of_every_kind_and_older_absolute_chords_load_as_they_were() {
        for (kind, text) in [(Kind::Fifth, "fifth"), (Kind::Quartal, "quartal"), (Kind::Cluster, "cluster")] {
            let json = format!(r#"{{"degree":4,"kind":"{text}"}}"#);
            let p: Pick = serde_json::from_str(&json).unwrap();
            assert_eq!(p, Pick { degree: 4, kind, mode: None, abs: None });
            assert_eq!(serde_json::to_string(&p).unwrap(), json, "written as it was");
            let (s, c) = realise(&p, 0, "major", Voicing::Shell).unwrap();
            assert_eq!(c, s.chord(4, kind, Voicing::Shell).unwrap());
            assert_eq!(maps(&s, &c, 0, Rule::Shift, Role::Follow).weak[60], 67);
            let json = format!(r#"{{"root":7,"kind":"{text}","stack":[0,7]}}"#);
            let a: Abs = serde_json::from_str(&json).unwrap();
            assert_eq!((a.implied.clone(), serde_json::to_string(&a).unwrap()), (None, json));
        }
    }
}
