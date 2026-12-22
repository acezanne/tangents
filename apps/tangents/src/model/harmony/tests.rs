use super::*;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;
const BAR: i64 = 4 * Q;

fn n(start: i64, length: i64, pitch: u8) -> NoteKey {
    NoteKey { pitch, start, length }
}

fn set(pcs: &[u8]) -> u16 {
    mask(pcs.iter().copied())
}

#[test]
fn chords_are_named_from_their_classes_and_bass() {
    let table: [(&[u8], u8, &str); 22] = [
        (&[0, 4, 7], 0, "c"),
        (&[9, 0, 4], 9, "am"),
        (&[0, 4, 7], 4, "c/e"),
        (&[2, 7, 9], 2, "dsus4"),
        (&[2, 4, 9], 2, "dsus2"),
        (&[7, 2], 7, "g5"),
        (&[0, 7], 7, "c5/g"),
        (&[11, 2, 5], 11, "bdim"),
        (&[0, 4, 8], 0, "caug"),
        (&[7, 11, 2, 5], 7, "g7"),
        (&[0, 4, 7, 11], 0, "cmaj7"),
        (&[9, 0, 4, 7], 9, "am7"),
        (&[9, 0, 4, 7], 0, "c6"),
        (&[11, 2, 5, 9], 11, "bm7b5"),
        (&[11, 2, 5, 8], 11, "bdim7"),
        (&[7, 0, 2, 5], 7, "g7sus4"),
        (&[0, 2, 4, 7], 0, "cadd9"),
        (&[7, 11, 5], 7, "g7"),
        (&[0, 2, 4, 7, 10], 0, "c9"),
        (&[2, 5, 9, 0, 4], 2, "dm9"),
        (&[9, 0, 4, 6], 9, "am6"),
        (&[0, 3, 7, 11], 0, "cmmaj7"),
    ];
    for (pcs, bass, want) in table {
        assert_eq!(name(set(pcs), bass, false).as_deref(), Some(want), "{pcs:?} over {bass}");
    }
    assert_eq!(name(set(&[0, 1, 2]), 0, false), None, "a cluster is no chord");
    assert_eq!(name(set(&[0, 4]), 0, false), None, "a third alone is not named");
    // Spelled in the key.
    assert_eq!(name(set(&[10, 2, 5]), 10, true).as_deref(), Some("bb"));
    assert_eq!(name(set(&[10, 2, 5]), 10, false).as_deref(), Some("a#"));
    assert!(flat_key(5, "major") && flat_key(2, "minor") && !flat_key(7, "major") && !flat_key(9, "minor"));
}

#[test]
fn the_live_words_are_a_note_a_chord_or_the_names() {
    assert_eq!(held_words(&[40], false).as_deref(), Some("e2"));
    assert_eq!(held_words(&[57, 60, 64], false).as_deref(), Some("am"));
    assert_eq!(held_words(&[60, 61, 66], false).as_deref(), Some("c c# f#"));
    assert_eq!(held_words(&[], false), None);
}

#[test]
fn block_chords_are_labelled_once_while_they_last() {
    // Am stabs off the beat for a bar (a skank), then a held F chord.
    let mut notes = Vec::new();
    for k in 0..4 {
        for p in [57, 60, 64] {
            notes.push(n(k * Q + Q / 2, 240, p));
        }
    }
    for p in [53, 57, 60] {
        notes.push(n(BAR, BAR, p));
    }
    let got: Vec<(i64, String)> = labels(&notes, BAR, false).into_iter().map(|l| (l.start, l.text)).collect();
    assert_eq!(got, [(Q / 2, "am".to_string()), (BAR, "f".to_string())]);
}

#[test]
fn arpeggios_are_named_runs_and_bass_lines_are_not() {
    // C major broken over a beat.
    let arp = [n(0, 240, 48), n(240, 240, 52), n(480, 240, 55), n(720, 240, 60)];
    assert_eq!(labels(&arp, BAR, false).iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["c"]);
    // A fast scale: a run, no label.
    let run: Vec<NoteKey> = [60u8, 62, 64, 65, 67, 69, 71, 72].iter().enumerate().map(|(i, &p)| n(i as i64 * 120, 100, p)).collect();
    assert!(is_run(&run[..4]));
    assert!(labels(&run, BAR, false).is_empty());
    // A bass line: one note at a time, many to the bar.
    let bass: Vec<NoteKey> = [36u8, 36, 43, 41, 36, 39, 41, 43].iter().enumerate().map(|(i, &p)| n(i as i64 * 480, 400, p)).collect();
    assert!(labels(&bass, BAR, false).is_empty());
    // A long note alone in its bar is named.
    assert_eq!(labels(&[n(0, 2 * Q, 40)], BAR, false)[0].text, "e2");
}

#[test]
fn a_dense_bar_says_nothing() {
    // Two hands changing chord every 8th: more labels than a bar takes.
    let chords: [[u8; 3]; 8] = [[60, 64, 67], [62, 65, 69], [64, 67, 71], [65, 69, 72], [67, 71, 74], [69, 72, 76], [71, 74, 77], [72, 76, 79]];
    let notes: Vec<NoteKey> = chords.iter().enumerate().flat_map(|(i, c)| c.iter().map(move |&p| n(i as i64 * 480, 480, p))).collect();
    assert!(labels(&notes, BAR, false).is_empty());
}

#[test]
fn labels_never_touch_and_longer_ones_win() {
    let l = |start, length, text: &str| Label { start, length, text: text.into() };
    let all = [l(0, 3840, "am"), l(100, 240, "g"), l(2000, 960, "f")];
    let w = |t: &str| 7.0 * t.len() as f32;
    // Wide: all fit.
    assert_eq!(lay_out(&all, |t| t as f32 / 4.0, w, 4.0), [0, 1, 2]);
    // Narrow: the short one next to the long one goes.
    assert_eq!(lay_out(&all, |t| t as f32 / 64.0, w, 4.0), [0, 2]);
    // Very narrow: only the longest.
    assert_eq!(lay_out(&all, |t| t as f32 / 1000.0, w, 4.0), [0]);
}

#[test]
fn snapping_goes_to_the_nearest_scale_pitch_ties_down() {
    let m = snap_map(0, "major");
    assert_eq!((m[60], m[61], m[63], m[66], m[71]), (60, 60, 62, 65, 71));
    let m = snap_map(9, "minor pentatonic");
    // a c d e g: b is nearer c; g# is between g and a, a tie: down.
    assert_eq!((m[71], m[68], m[66]), (72, 67, 67));
}

/// The labels of real MIDI files, channel by channel: the paths in `TANGENTS_MIDI_FILES`
/// (separated by `:`), read where they are. Prints what each channel would show.
#[test]
#[ignore = "reads the MIDI files named in TANGENTS_MIDI_FILES"]
fn real_files_say_what_their_channels_spell() {
    let paths = std::env::var("TANGENTS_MIDI_FILES").unwrap_or_default();
    for path in paths.split(':').filter(|p| !p.is_empty()) {
        let bytes = std::fs::read(path).expect("readable");
        let file = crate::midi_file::read(&bytes).expect("a MIDI file");
        let bar = file.own_tpb();
        println!("{path}: {} bars", file.bars(bar));
        for ch in file.channels.iter().filter(|c| !c.is_drums()) {
            let notes: Vec<NoteKey> = ch.notes.iter().map(crate::midi_file::FileNote::key).collect();
            let l = labels(&notes, bar, false);
            let bars = file.bars(bar).max(1);
            let first: Vec<String> = l.iter().take(8).map(|l| format!("{}@{}", l.text, l.start / bar + 1)).collect();
            println!("  ch {} {:?}: {} notes, {} labels over {bars} bars: {}", ch.channel + 1, ch.name, notes.len(), l.len(), first.join(" "));
            if std::env::var("TANGENTS_MIDI_NOTES").is_ok() {
                let mut ns = notes.clone();
                ns.sort_by_key(|n| (n.start, n.pitch));
                for n in ns.iter().take(40) {
                    println!("    {} {} {}", n.start, n.length, n.pitch);
                }
            }
        }
    }
}

#[test]
fn a_labels_root_is_read_from_its_words() {
    for (words, pc) in [("am7", 9), ("c/e", 0), ("bb", 10), ("b3", 11), ("f#3", 6), ("dbmaj7", 1), ("e5", 4), ("gsus4", 7), ("c-1", 0)] {
        assert_eq!(root_of(words), Some(pc), "{words}");
    }
    assert_eq!(root_of(""), None);
    assert_eq!(root_of("x"), None);
    // Every name the labels make reads back as its root.
    for pc in 0..12u8 {
        for flats in [false, true] {
            assert_eq!(root_of(&pc_name(pc, flats)), Some(pc));
            assert_eq!(root_of(&format!("{}m7b5", pc_name(pc, flats))), Some(pc));
        }
    }
}

#[test]
fn a_labels_words_name_the_chord_fields_chords() {
    use crate::model::chords::{Abs, Kind, Voicing};
    let abs = |r: u8, k: Kind, st: &[u8]| Some(Abs { root: r, kind: k, stack: st.to_vec(), implied: None });
    assert_eq!(abs_of("c"), abs(0, Kind::Triad, &[0, 4, 7]));
    assert_eq!(abs_of("am7"), abs(9, Kind::Seventh, &[0, 3, 7, 10]));
    assert_eq!(abs_of("c/e"), abs(0, Kind::Triad, &[0, 4, 7]), "the bass left out");
    assert_eq!(abs_of("f#m7b5"), abs(6, Kind::Seventh, &[0, 3, 6, 10]));
    assert_eq!(abs_of("bbmaj7"), abs(10, Kind::Seventh, &[0, 4, 7, 11]));
    assert_eq!(abs_of("d5"), abs(2, Kind::Fifth, &[0, 7]));
    assert_eq!(abs_of("esus4"), abs(4, Kind::Sus4, &[0, 5, 7]));
    for none in ["e2", "c6", "cadd9", "", "x"] {
        assert_eq!(abs_of(none), None, "{none}");
    }
    assert!(is_note("e2") && is_note("f#3") && !is_note("d5") && !is_note("am7"));
    // The same chord as the matrix's: V7 of c major is g7.
    let scale = crate::model::chords::Scale::of(0, "major").unwrap();
    let v7 = scale.chord(4, Kind::Seventh, Voicing::default()).map(|c| Abs::of(&c));
    assert_eq!(abs_of("g7"), v7);
}
