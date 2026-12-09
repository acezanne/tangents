//! MIDI files are written here, byte by byte, so every test says exactly what the file holds.

use super::*;

/// A variable-length quantity.
pub(crate) fn vlq(mut n: u32) -> Vec<u8> {
    let mut out = vec![(n & 0x7f) as u8];
    n >>= 7;
    while n > 0 {
        out.insert(0, (n & 0x7f) as u8 | 0x80);
        n >>= 7;
    }
    out
}

/// A whole file: header and tracks (each a track's event bytes, End of Track not included).
pub(crate) fn file(format: u16, division: u16, tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut b = b"MThd".to_vec();
    b.extend(6u32.to_be_bytes());
    b.extend(format.to_be_bytes());
    b.extend(u16::try_from(tracks.len()).unwrap().to_be_bytes());
    b.extend(division.to_be_bytes());
    for t in tracks {
        let mut t = t.clone();
        t.extend([0x00, 0xff, 0x2f, 0x00]);
        b.extend(b"MTrk");
        b.extend(u32::try_from(t.len()).unwrap().to_be_bytes());
        b.extend(t);
    }
    b
}

/// A note for [`track`]: channel (0-based), start, length (ticks of the file), pitch, velocity.
pub(crate) type N = (u8, u32, u32, u8, u8);

/// A track's events: an optional name, a program change per channel, the notes, and an End of
/// Track `eot` ticks in when given (else after the last event).
pub(crate) fn track(name: Option<&str>, programs: &[(u8, u8)], notes: &[N], eot: Option<u32>) -> Vec<u8> {
    let mut b = Vec::new();
    if let Some(n) = name {
        b.extend([0x00, 0xff, 0x03]);
        b.extend(vlq(u32::try_from(n.len()).unwrap()));
        b.extend(n.as_bytes());
    }
    for &(ch, p) in programs {
        b.extend([0x00, 0xc0 | ch, p]);
    }
    // (tick, off first, bytes)
    let mut ev: Vec<(u32, u8, [u8; 3])> = Vec::new();
    for &(ch, start, len, pitch, vel) in notes {
        ev.push((start, 1, [0x90 | ch, pitch, vel]));
        ev.push((start + len, 0, [0x80 | ch, pitch, 0]));
    }
    ev.sort_by_key(|e| (e.0, e.1));
    let mut at = 0;
    for (t, _, bytes) in ev {
        b.extend(vlq(t - at));
        b.extend(bytes);
        at = t;
    }
    if let Some(e) = eot {
        // A text event at the end tick, so the End of Track (added by `file`) lands there.
        b.extend(vlq(e.saturating_sub(at)));
        b.extend([0xff, 0x01, 0x00]);
    }
    b
}

/// A conductor track: tempo (bpm) changes and a meter at the start.
pub(crate) fn conductor(tempos: &[(u32, f64)], meter: (u8, u8)) -> Vec<u8> {
    let mut b = vec![0x00, 0xff, 0x58, 0x04, meter.0, meter.1.trailing_zeros() as u8, 24, 8];
    let mut at = 0;
    for &(t, bpm) in tempos {
        let us = (60_000_000.0 / bpm).round() as u32;
        b.extend(vlq(t - at));
        b.extend([0xff, 0x51, 0x03]);
        b.extend(&us.to_be_bytes()[1..]);
        at = t;
    }
    b
}

const Q: u32 = 960;
const BAR: i64 = 4 * 960;

/// A two-bar riddim: bass on channel 1, a skank (chords) on channel 2, drums on channel 10.
pub(crate) fn riddim() -> Vec<u8> {
    let bass: Vec<N> = vec![(0, 0, Q, 36, 100), (0, Q, Q / 2, 39, 90), (0, 2 * Q, 2 * Q, 43, 80), (0, 4 * Q, 4 * Q, 41, 110)];
    let mut skank = Vec::new();
    for beat in [1, 3, 5, 7] {
        for p in [60, 63, 67] {
            skank.push((1, beat * Q, Q / 4, p, 70 + p - 60));
        }
    }
    let drums: Vec<N> =
        vec![(9, 0, Q / 4, 36, 120), (9, 2 * Q, Q / 4, 38, 100), (9, 4 * Q, Q / 4, 36, 120), (9, 6 * Q, Q / 4, 38, 100), (9, Q, 60, 42, 60)];
    file(
        1,
        960,
        &[
            conductor(&[(0, 90.0)], (4, 4)),
            track(Some("Bass"), &[(0, 33)], &bass, Some(8 * Q)),
            track(Some("  Skank  Organ "), &[(1, 17)], &skank, None),
            track(Some("drums kit"), &[], &drums, None),
        ],
    )
}

#[test]
fn a_format_1_file_reads_per_channel_with_names_tempo_and_meter() {
    let f = read(&riddim()).unwrap();
    assert_eq!(f.channels.iter().map(|c| (c.channel, c.name.as_str())).collect::<Vec<_>>(), [(0, "bass"), (1, "skank organ"), (9, "drums kit")]);
    assert_eq!(f.bpm, Some(90.0));
    assert_eq!(f.meter, Some((4, 4)));
    assert_eq!(f.later_tempos, 0);
    assert_eq!(f.bars(BAR), 2, "to the End of Track at bar 3");
    let bass = &f.channels[0];
    assert_eq!(bass.notes[1], FileNote { start: 960, pitch: 39, length: 480, velocity: 90 });
    assert_eq!(bass.range(), Some((36, 43)));
    let skank = &f.channels[1];
    assert_eq!(skank.notes.len(), 12, "chords keep every note");
    assert!(f.channel(9).unwrap().is_drums());
    assert!(f.reasonable(BAR));
}

#[test]
fn running_status_and_note_on_zero_read_in_a_format_0_file() {
    // Format 0, division 96: program 33 on channel 1, then c3 and e3 with running status, each
    // ended by a note-on of velocity 0 (running status again).
    let t = vec![
        0x00, 0xff, 0x03, 0x04, b's', b'o', b'n', b'g', // the song's name: not a track name
        0x00, 0xc0, 33, //
        0x00, 0x90, 48, 100, //
        0x00, 52, 90, // running status
        0x60, 48, 0, // a quarter later: note-on 0 ends c3
        0x30, 52, 0, // an eighth later e3
    ];
    let f = read(&file(0, 96, &[t])).unwrap();
    let c = &f.channels[0];
    assert_eq!(c.name, "electric bass (finger)", "the GM program names it");
    assert_eq!(
        c.notes,
        vec![FileNote { start: 0, pitch: 48, length: 960, velocity: 100 }, FileNote { start: 0, pitch: 52, length: 1440, velocity: 90 }]
    );
    assert_eq!(f.bpm, None);
    assert_eq!(f.bars(BAR), 1);
}

#[test]
fn later_tempo_changes_are_counted_and_the_first_is_taken() {
    let f =
        read(&file(1, 960, &[conductor(&[(0, 100.0), (3840, 110.0), (7680, 110.0)], (3, 4)), track(None, &[], &[(2, 0, Q, 60, 64)], None)])).unwrap();
    assert_eq!(f.bpm, Some(100.0));
    assert_eq!(f.later_tempos, 1, "a repeat of the same tempo is no change");
    assert_eq!(f.meter, Some((3, 4)));
    assert_eq!(f.own_tpb(), 3 * 960);
    assert_eq!(f.channels[0].name, "channel 3");
}

#[test]
fn format_2_and_other_files_are_refused_politely() {
    let two = file(2, 960, &[track(None, &[], &[(0, 0, Q, 60, 64)], None)]);
    assert!(read(&two).unwrap_err().contains("format 2"));
    assert_eq!(read(b"RIFF....WAVE").unwrap_err(), "not a midi file");
    assert!(read(b"").is_err() && read(b"MThd").is_err());
    assert!(is_smf(&two) && !is_smf(b"PK\x03\x04"));
    for (p, yes) in [("a.mid", true), ("b.MIDI", true), ("c.Smf", true), ("d.zip", false), ("e", false), ("f.mid.wav", false)] {
        assert_eq!(has_midi_extension(std::path::Path::new(p)), yes, "{p}");
    }
}

#[test]
fn damaged_files_never_panic() {
    let good = riddim();
    // Every cut.
    for n in 0..good.len() {
        let _ = read(&good[..n]);
    }
    // Bytes changed at random, many times over.
    let mut rng = soundcraft_midi::XorShift::new(7);
    for _ in 0..3000 {
        let mut b = good.clone();
        for _ in 0..1 + rng.next_u64() % 6 {
            let i = (rng.next_u64() as usize) % b.len();
            b[i] = rng.next_u64() as u8;
        }
        if let Ok(f) = read(&b) {
            // Whatever is read is usable.
            let _ = (f.bars(BAR), f.reasonable(BAR), f.note_end());
            for c in &f.channels {
                let _ = place(&c.notes, f.bars(BAR) * BAR, 3 * BAR, Fit::Fill, BAR);
                let _ = drum_hits(&c.notes);
            }
        }
    }
    // A cut track keeps the notes before the cut, and says so.
    let f = read(&good[..good.len() - 30]).unwrap();
    assert!(!f.channels.is_empty() && !f.warnings.is_empty());
}

#[test]
fn length_is_whole_bars_to_the_end_of_track_unless_it_is_far_out() {
    let one = |eot: Option<u32>, len: u32| read(&file(1, 960, &[track(None, &[], &[(0, 0, len, 60, 64)], eot)])).unwrap().bars(BAR);
    assert_eq!(one(None, 3 * Q), 1);
    assert_eq!(one(Some(8 * Q), 3 * Q), 2, "an empty last bar counts");
    assert_eq!(one(Some(40 * Q), 3 * Q), 1, "a far-out End of Track does not");
    assert_eq!(one(None, 4 * Q + 100), 1, "a note hanging a little past the bar line adds no bar");
    assert_eq!(one(None, 5 * Q), 2);
}

fn n(start: i64, length: i64) -> FileNote {
    FileNote { start, pitch: 60, length, velocity: 100 }
}

#[test]
fn a_short_file_repeats_to_fill_the_arrangement() {
    // A two-bar file whose last note hangs on to the end, into a five-bar arrangement.
    let notes = [n(0, BAR), n(BAR, BAR)];
    let got = place(&notes, 2 * BAR, 5 * BAR, Fit::Fill, BAR);
    let starts: Vec<i64> = got.iter().map(|x| x.start / BAR).collect();
    assert_eq!(starts, [0, 1, 2, 3, 4], "two whole repeats and the first bar of a third");
    assert!(got.iter().all(|x| x.length == BAR));
    // A note longer than the file is cut at each repeat's end.
    let got = place(&[n(BAR, 3 * BAR)], 2 * BAR, 4 * BAR, Fit::Fill, BAR);
    assert_eq!(got, [n(BAR, BAR), n(3 * BAR, BAR)]);
    // As long or longer: once, cut at the end.
    assert_eq!(place(&[n(0, 9 * BAR)], 9 * BAR, 4 * BAR, Fit::Fill, BAR), [n(0, 4 * BAR)]);
}

#[test]
fn a_long_file_expands_the_arrangement_or_gives_a_section() {
    let notes: Vec<FileNote> = (0..8).map(|b| n(b * BAR + 10, BAR)).collect();
    assert_eq!(place(&notes, 8 * BAR, 8 * BAR, Fit::Expand, BAR).len(), 8);
    let got = place(&notes, 8 * BAR, 2 * BAR, Fit::Section(3), BAR);
    assert_eq!(got, [n(10, BAR), n(BAR + 10, BAR - 10)], "bars 4 and 5, the last cut at the end");
    assert!(place(&notes, 8 * BAR, 2 * BAR, Fit::Section(99), BAR).is_empty());
}

#[test]
fn gm_drums_land_on_the_nearest_row_and_say_what_was_folded() {
    let row = |name: &str| ROWS.iter().position(|r| *r == name).unwrap();
    for (pitch, name) in [
        (36, "bd"),
        (35, "bd"),
        (38, "sd"),
        (40, "sd"),
        (37, "rim"),
        (39, "cp"),
        (42, "hh"),
        (44, "hh"),
        (46, "oh"),
        (49, "cr"),
        (57, "cr"),
        (51, "rd"),
        (54, "tb"),
        (56, "cb"),
        (70, "sh"),
        (41, "lt"),
        (43, "lt"),
        (47, "mt"),
        (50, "ht"),
        (63, "mt"),
        (0, "rim"),
        (127, "rim"),
    ] {
        assert_eq!(drum_row(pitch), row(name), "note {pitch}");
    }
    let notes = [
        FileNote { start: 0, pitch: 36, length: 240, velocity: 90 },
        FileNote { start: 0, pitch: 35, length: 240, velocity: 120 },
        FileNote { start: 480, pitch: 44, length: 60, velocity: 50 },
        FileNote { start: 960, pitch: 44, length: 60, velocity: 55 },
        FileNote { start: 960, pitch: 42, length: 60, velocity: 70 },
    ];
    let (hits, folded) = drum_hits(&notes);
    assert_eq!(hits, [(row("bd"), 0, 240, 120), (row("hh"), 480, 60, 50), (row("hh"), 960, 60, 70)], "one hit per row and moment, the louder");
    assert_eq!(folded, [("pedal hi-hat".to_string(), "hh", 2)]);
}

#[test]
fn many_channels_or_bars_are_not_reasonable() {
    let notes: Vec<N> = (0..14u8).filter(|c| *c != 9).map(|c| (c, 0, Q, 60, 64)).collect();
    assert!(!read(&file(1, 960, &[track(None, &[], &notes, None)])).unwrap().reasonable(BAR), "13 channels");
    let notes: Vec<N> = (0..12u8).map(|c| (c, 0, Q, 60, 64)).collect();
    assert!(read(&file(1, 960, &[track(None, &[], &notes, None)])).unwrap().reasonable(BAR));
    let long = read(&file(1, 960, &[track(None, &[], &[(0, 64 * 4 * Q - Q, Q, 60, 64)], None)])).unwrap();
    assert!(long.reasonable(BAR));
    let longer = read(&file(1, 960, &[track(None, &[], &[(0, 64 * 4 * Q, Q, 60, 64)], None)])).unwrap();
    assert!(!longer.reasonable(BAR), "{} bars", longer.bars(BAR));
}

#[test]
fn names_that_name_nothing_give_way_to_the_program_or_the_channel() {
    let f = read(&file(
        1,
        960,
        &[
            track(Some("No Name"), &[(0, 0)], &[(0, 0, Q, 60, 64)], None),
            track(Some("Track 2"), &[], &[(1, 0, Q, 60, 64)], None),
            track(Some("Bass 2"), &[], &[(2, 0, Q, 40, 64)], None),
        ],
    ))
    .unwrap();
    let names: Vec<&str> = f.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["acoustic grand piano", "channel 2", "bass 2"]);
}
