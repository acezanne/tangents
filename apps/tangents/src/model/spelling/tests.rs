use super::*;

fn names(root: u8, mode: &str) -> Vec<String> {
    spell(root, mode).unwrap_or_default().iter().map(Spelled::name).collect()
}

#[test]
fn seven_note_scales_take_one_letter_per_degree_in_the_simpler_key() {
    assert_eq!(names(0, "major"), ["c", "d", "e", "f", "g", "a", "b", "c"]);
    // A black key: the flat key when it is simpler (d♭ major's five flats over c♯'s seven).
    assert_eq!(names(1, "major"), ["d♭", "e♭", "f", "g♭", "a♭", "b♭", "c", "d♭"]);
    assert_eq!(names(10, "minor"), ["b♭", "c", "d♭", "e♭", "f", "g♭", "a♭", "b♭"]);
    // Sharps where they are simpler, and the tie (six each) to the app's own name.
    assert_eq!(names(8, "minor")[0], "g♯");
    assert_eq!(names(6, "major"), ["f♯", "g♯", "a♯", "b", "c♯", "d♯", "e♯", "f♯"]);
    // Mixed sharps and flats where the mode has them.
    assert_eq!(names(2, "harmonic minor"), ["d", "e", "f", "g", "a", "b♭", "c♯", "d"]);
    assert_eq!(names(4, "phrygian dominant"), ["e", "f", "g♯", "a", "b", "c", "d", "e"]);
    for root in 0..12 {
        for mode in ["major", "minor", "dorian", "lydian", "locrian", "harmonic minor", "melodic minor", "altered"] {
            let s = spell(root, mode).unwrap_or_default();
            let letters: std::collections::BTreeSet<u8> = s[..7].iter().map(|n| n.letter).collect();
            assert_eq!(letters.len(), 7, "{root} {mode}: a letter each");
            assert!(s.iter().all(|n| n.acc.abs() <= 2), "{root} {mode}");
        }
    }
}

#[test]
fn every_written_note_sounds_its_pitch_and_climbs_the_staff() {
    for root in 0..12 {
        for mode in scales::mode_names() {
            let s = spell(root, mode).unwrap_or_default();
            assert_eq!(s.len(), scales::steps(mode).unwrap_or_default().len() + 1, "{mode}: up to the octave");
            assert_eq!(s.last().map(|n| n.midi), s.first().map(|n| n.midi + 12));
            for n in &s {
                // The letter's natural, moved by its accidental, is the pitch.
                let nat = i32::from(NAT[usize::from(n.letter)]) + (n.step.div_euclid(7) + 1) * 12;
                assert_eq!(nat + i32::from(n.acc), i32::from(n.midi), "{root} {mode} {}", n.name());
            }
            assert!(s.windows(2).all(|w| w[0].step <= w[1].step && w[0].midi < w[1].midi), "{root} {mode}");
        }
    }
}

#[test]
fn other_scales_follow_the_sensible_rules() {
    // Pentatonic scales skip letters rather than repeat one.
    assert_eq!(names(9, "minor pentatonic"), ["a", "c", "d", "e", "g", "a"]);
    assert_eq!(names(6, "major pentatonic"), ["f♯", "g♯", "a♯", "c♯", "d♯", "f♯"]);
    assert_eq!(names(5, "minor pentatonic"), ["f", "a♭", "b♭", "c", "e♭", "f"], "the minor third stays a third");
    assert_eq!(names(3, "minor pentatonic"), ["d♯", "f♯", "g♯", "a♯", "c♯", "d♯"], "a tie: the app's own name");
    // The blues' extra note shares a letter (ties: the sharp), never doubles an accidental.
    assert_eq!(names(9, "minor blues"), ["a", "c", "d", "d♯", "e", "g", "a"]);
    // Whole tone: sharps from a natural tonic; from a black key the two writings tie and the
    // app's own name (the sharp) wins. Chromatic: sharps, or flats from a flat tonic.
    assert_eq!(names(0, "whole tone"), ["c", "d", "e", "f♯", "g♯", "a♯", "c"]);
    assert_eq!(names(10, "whole tone"), ["a♯", "c", "d", "e", "f♯", "g♯", "a♯"]);
    let c = names(0, "chromatic");
    assert!(c.iter().all(|n| !n.contains('♭')) && c.len() == 13, "{c:?}");
    let bb = names(10, "chromatic");
    assert!(bb.iter().all(|n| !n.contains('♯')), "{bb:?}");
}

#[test]
fn frets_play_the_notes_low_on_the_neck_on_every_instrument() {
    for inst in TabInstrument::ALL {
        let strings = inst.strings();
        for root in 0..12 {
            for mode in ["major", "minor", "minor pentatonic", "chromatic", "whole tone"] {
                let notes = spell(root, mode).unwrap_or_default();
                let tab = tab(inst, &notes);
                assert_eq!(tab.len(), notes.len());
                let shift = shift_for(strings, notes[0].midi);
                // Each fret plays its note (moved by whole octaves).
                for (n, (i, f)) in notes.iter().zip(&tab) {
                    assert_eq!(i16::from(pitch_at(strings[*i], *f)), i16::from(n.midi) + shift, "{inst:?} {root} {mode}");
                    assert_eq!(shift % 12, 0);
                }
                // One hand position: the fretted notes within five frets, low on the neck.
                let fretted: Vec<u8> = tab.iter().map(|x| x.1).filter(|f| *f > 0).collect();
                let (lo, hi) = (fretted.iter().min().copied().unwrap_or(0), fretted.iter().max().copied().unwrap_or(0));
                assert!(hi - lo <= 4, "{inst:?} {root} {mode}: {tab:?}");
                // The ukulele's octave from its c string leaves some keys only up the neck.
                let most = if inst == TabInstrument::Ukulele { 12 } else { 9 };
                assert!(lo <= most, "{inst:?} {root} {mode}: low on the neck ({tab:?})");
            }
        }
    }
}

#[test]
fn the_usual_shapes_come_out() {
    let c = spell(0, "major").unwrap_or_default();
    // Guitar: c on the a string's third fret, then up across.
    assert_eq!(tab(TabInstrument::Guitar, &c), [(1, 3), (2, 0), (2, 2), (2, 3), (3, 0), (3, 2), (3, 4), (4, 1)]);
    // Bass: the same shape an octave down.
    assert_eq!(tab(TabInstrument::Bass, &c)[0], (1, 3));
    // Ukulele: c open on the c string, the high g string taking the a and b.
    let uke = tab(TabInstrument::Ukulele, &c);
    assert_eq!(uke[0], (1, 0));
    assert!(uke.iter().any(|x| x.0 == 0), "the re-entrant g string is used: {uke:?}");
    // Banjo in g: g major ends on the open drone.
    let g = spell(7, "major").unwrap_or_default();
    let banjo = tab(TabInstrument::Banjo, &g);
    assert_eq!(banjo[0], (2, 0), "g on the open g string");
    assert_eq!(*banjo.last().unwrap_or(&(9, 9)), (0, 0), "the top g on the open fifth string");
    // The fifth string is only fretted past its own start.
    for root in 0..12 {
        for x in tab(TabInstrument::Banjo, &spell(root, "chromatic").unwrap_or_default()) {
            assert!(x.0 != 0 || x.1 == 0 || x.1 > 5, "{root}: {x:?}");
        }
    }
}

/// A chord of the key's matrix, written out in that key.
fn chord_names(root: u8, mode: &str, degree: usize, kind: crate::model::chords::Kind) -> Vec<String> {
    use crate::model::chords::{Abs, Scale, Voicing};
    let s = Scale::of(root, mode).unwrap();
    let a = Abs::of(&s.chord(degree, kind, Voicing::Full).unwrap());
    spell_chord(root, mode, &a, Voicing::Full).iter().map(Spelled::name).collect()
}

#[test]
fn chords_are_spelled_in_thirds_in_their_key() {
    use crate::model::chords::{Abs, Kind, Voicing};
    assert_eq!(chord_names(0, "major", 4, Kind::Seventh), ["g", "b", "d", "f"]);
    // E major's iii is g♯ minor (not a♭ c♭ e♭); a♭ major's IV is d♭ (not c♯).
    assert_eq!(chord_names(4, "major", 2, Kind::Triad), ["g♯", "b", "d♯"]);
    assert_eq!(chord_names(8, "major", 3, Kind::Triad), ["d♭", "f", "a♭"]);
    // D harmonic minor's V7: a c♯ e g.
    assert_eq!(chord_names(2, "harmonic minor", 4, Kind::Seventh), ["a", "c♯", "e", "g"]);
    // B♭ minor's i9 runs up past the octave: b♭ d♭ f a♭ c, on rising steps.
    let n = chord_names(10, "minor", 0, Kind::Ninth);
    assert_eq!(n, ["b♭", "d♭", "f", "a♭", "c"]);
    // Sus4 on its fourth's letter: c f g.
    assert_eq!(chord_names(0, "major", 0, Kind::Sus4), ["c", "f", "g"]);
    // A chord outside the key keeps its own simpler spelling: e♭ major in c major.
    let eb = Abs { root: 3, kind: Kind::Triad, stack: vec![0, 4, 7], implied: None };
    let n: Vec<String> = spell_chord(0, "major", &eb, Voicing::Full).iter().map(Spelled::name).collect();
    assert_eq!(n, ["e♭", "g", "b♭"]);
    // The staff's steps rise and the pitches sound the chord.
    let s = spell_chord(0, "major", &eb, Voicing::Full);
    assert!(s.windows(2).all(|w| w[0].step < w[1].step && w[0].midi < w[1].midi));
    assert_eq!(s.iter().map(|n| n.midi % 12).collect::<Vec<_>>(), [3, 7, 10]);
    // A shell 13th writes only its voiced tones (g b f e), still on their stack's letters.
    let g13 = Abs { root: 7, kind: Kind::Thirteenth, stack: vec![0, 4, 7, 10, 2, 5, 9], implied: None };
    let n: Vec<String> = spell_chord(0, "major", &g13, Voicing::Shell).iter().map(Spelled::name).collect();
    assert_eq!(n, ["g", "b", "f", "e"]);
}
