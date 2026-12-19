use super::*;

const PPQ: i64 = 480;

fn note(start: i64, len: i64, pitch: u8) -> InNote {
    InNote { start, len, pitch, part: 0 }
}

fn input(notes: Vec<InNote>, key: Option<(i8, bool)>) -> Input {
    Input { notes, ppq: PPQ, meters: vec![(0, 4, 4)], key }
}

fn voice(s: &Score, bar: usize, staff: usize) -> &Voice {
    &s.bars[bar].staves[staff].voices[0]
}

fn durs(v: &Voice) -> Vec<(i64, Value, u8, bool)> {
    v.events.iter().map(|e| (e.at, e.dur.value, e.dur.dots, e.is_rest())).collect()
}

#[test]
fn a_c_major_scale_in_quarters_is_two_bars_of_quarters_without_accidentals() {
    let pitches = [60, 62, 64, 65, 67, 69, 71, 72];
    let notes = pitches.iter().enumerate().map(|(i, &p)| note(i as i64 * PPQ, PPQ, p)).collect();
    let s = transcribe(&input(notes, Some((0, false))));
    assert_eq!(s.bars.len(), 2);
    assert_eq!(s.key, Key { fifths: 0, minor: false, guessed: false });
    let steps: Vec<(Step, i8, i8)> = (0..2)
        .flat_map(|b| voice(&s, b, 0).events.iter().map(|e| (e.notes[0].pitch.step, e.notes[0].pitch.alter, e.notes[0].pitch.octave)))
        .collect();
    use Step::*;
    assert_eq!(steps, vec![(C, 0, 4), (D, 0, 4), (E, 0, 4), (F, 0, 4), (G, 0, 4), (A, 0, 4), (B, 0, 4), (C, 0, 5)]);
    for b in 0..2 {
        let v = voice(&s, b, 0);
        assert_eq!(durs(v), [0, 48, 96, 144].map(|at| (at, Value::Quarter, 0, false)).to_vec());
        assert!(v.events.iter().all(|e| e.notes[0].accidental.is_none() && !e.notes[0].tie));
        assert!(v.beams.is_empty());
        // The bass staff: a bar rest.
        let bass = voice(&s, b, 1);
        assert_eq!(bass.events.len(), 1);
        assert!(bass.events[0].bar_rest);
    }
}

#[test]
fn a_dotted_rhythm_is_a_dotted_quarter_an_eighth_and_a_half() {
    let notes = vec![note(0, 720, 67), note(720, 240, 69), note(960, 960, 71)];
    let s = transcribe(&input(notes, Some((0, false))));
    let v = voice(&s, 0, 0);
    assert_eq!(durs(v), vec![(0, Value::Quarter, 1, false), (72, Value::Eighth, 0, false), (96, Value::Half, 0, false)]);
}

#[test]
fn a_slightly_late_note_snaps_to_the_grid() {
    let notes = vec![note(7, 470, 60), note(483, 470, 62)];
    let s = transcribe(&input(notes, Some((0, false))));
    let v = voice(&s, 0, 0);
    assert_eq!(v.events[0].at, 0);
    assert_eq!(v.events[1].at, 48);
    assert_eq!(v.events[1].dur.value, Value::Quarter);
}

#[test]
fn a_note_across_the_bar_line_is_tied_into_the_next_bar() {
    // Beat four of bar one, two beats long: a quarter tied to a quarter, then rests.
    let notes = vec![note(0, 3 * PPQ, 64), note(3 * PPQ, 2 * PPQ, 65)];
    let s = transcribe(&input(notes, Some((0, false))));
    assert_eq!(s.bars.len(), 2);
    let one = voice(&s, 0, 0);
    assert_eq!(durs(one), vec![(0, Value::Half, 1, false), (144, Value::Quarter, 0, false)]);
    let last = &one.events[1].notes[0];
    assert!(last.tie && !last.continued);
    let two = voice(&s, 1, 0);
    let first = &two.events[0];
    assert_eq!((first.at, first.dur.value), (0, Value::Quarter));
    assert!(first.notes[0].continued && !first.notes[0].tie);
    assert_eq!(first.notes[0].midi, 65);
    // The rest of bar two: rests (a quarter, then a half on beat three).
    assert_eq!(durs(two)[1..], [(48, Value::Quarter, 0, true), (96, Value::Half, 0, true)]);
}

#[test]
fn hands_split_by_parts_when_the_file_has_two_and_by_pitch_when_it_has_one() {
    // One part: c3 and e5 together, then a middle c after a low note stays in the left hand.
    let notes = vec![note(0, PPQ, 48), note(0, PPQ, 76), note(PPQ, PPQ, 55), note(2 * PPQ, PPQ, 59)];
    let s = transcribe(&input(notes, None));
    assert_eq!(s.hands, Hands::Pitch);
    let treble: Vec<u8> = voice(&s, 0, 0).events.iter().flat_map(|e| e.notes.iter().map(|n| n.midi)).collect();
    let bass: Vec<u8> = voice(&s, 0, 1).events.iter().flat_map(|e| e.notes.iter().map(|n| n.midi)).collect();
    assert_eq!(treble, vec![76]);
    assert_eq!(bass, vec![48, 55, 59]);
    // Two parts: by part, whatever the pitch (the higher part's low note stays in the treble).
    let mut two = vec![note(0, PPQ, 72), note(PPQ, PPQ, 55)];
    two.extend([InNote { start: 0, len: 2 * PPQ, pitch: 43, part: 1 }]);
    let s = transcribe(&input(two, None));
    assert_eq!(s.hands, Hands::Parts);
    let treble: Vec<u8> = voice(&s, 0, 0).events.iter().flat_map(|e| e.notes.iter().map(|n| n.midi)).collect();
    assert_eq!(treble, vec![72, 55]);
    assert_eq!(s.bars[0].staves[1].clef, Clef::Bass);
}

#[test]
fn spelling_in_e_flat_major_uses_the_key_and_shows_accidentals_against_it() {
    // E♭ A♭ B♭ (in the key), E natural, G♭ (a flat, nearer the key than F♯), E again (no repeat).
    let pitches = [63, 68, 70, 64, 66, 64];
    let notes = pitches.iter().enumerate().map(|(i, &p)| note(i as i64 * PPQ / 2, PPQ / 2, p)).collect();
    let s = transcribe(&input(notes, Some((-3, false))));
    let got: Vec<(Step, i8, Option<i8>)> = voice(&s, 0, 0)
        .events
        .iter()
        .filter(|e| !e.is_rest())
        .map(|e| (e.notes[0].pitch.step, e.notes[0].pitch.alter, e.notes[0].accidental))
        .collect();
    use Step::*;
    assert_eq!(got, vec![(E, -1, None), (A, -1, None), (B, -1, None), (E, 0, Some(0)), (G, -1, Some(-1)), (E, 0, None)]);
    // Eighths in pairs, beamed by the beat.
    assert_eq!(voice(&s, 0, 0).beams, vec![vec![0, 1], vec![2, 3], vec![4, 5]]);
}

#[test]
fn a_minor_raises_its_seventh_as_a_sharp() {
    let s = transcribe(&input(vec![note(0, PPQ, 68), note(PPQ, PPQ, 69)], Some((0, true))));
    let n = &voice(&s, 0, 0).events[0].notes[0];
    assert_eq!((n.pitch.step, n.pitch.alter, n.accidental), (Step::G, 1, Some(1)));
}

#[test]
fn eighth_triplets_get_the_triplet_grid_and_a_group() {
    let notes = (0..3).map(|i| note(i * PPQ / 3, PPQ / 3, 72 + i as u8)).chain([note(PPQ, PPQ, 76)]).collect();
    let s = transcribe(&input(notes, Some((0, false))));
    let v = voice(&s, 0, 0);
    assert!(v.events[..3].iter().all(|e| e.dur == Dur { value: Value::Eighth, dots: 0, triplet: true }));
    assert_eq!(v.events[3].at, 48);
    assert_eq!(v.triplets, vec![vec![0, 1, 2]]);
    assert_eq!(v.beams, vec![vec![0, 1, 2]]);
}

#[test]
fn a_file_without_a_key_gets_one_estimated() {
    // A D major scale.
    let pitches = [62, 64, 66, 67, 69, 71, 73, 74];
    let notes = pitches.iter().enumerate().map(|(i, &p)| note(i as i64 * PPQ, PPQ, p)).collect();
    let s = transcribe(&input(notes, None));
    assert_eq!((s.key.fifths, s.key.guessed), (2, true));
}

#[test]
fn the_score_goes_to_json_and_back() {
    let s = transcribe(&input(vec![note(0, PPQ, 60), note(PPQ, 3 * PPQ, 64)], Some((1, false))));
    let json = serde_json::to_string(&s).expect("serialises");
    let back: Score = serde_json::from_str(&json).expect("deserialises");
    assert_eq!(back, s);
}
