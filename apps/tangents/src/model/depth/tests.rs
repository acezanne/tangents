use super::*;
use soundcraft_mix::{DIM_FLOOR, dimming};
use crate::model::chords::{self, Kind, Role, Rule, Scale, Voicing};

const BEAT: i64 = 960;
const BAR: i64 = 4 * BEAT;

fn note(pitch: u8, at: i64, length: i64) -> ClipNote {
    ClipNote { start: at, pitch, length, at, shown: vec![at] }
}

/// C major, the chord on `degree`, snapping.
fn track(notes: Vec<ClipNote>, degree: usize, kind: Kind) -> Track {
    let scale = Scale::of(0, "major").unwrap();
    let c = scale.chord(degree, kind, Voicing::Shell).unwrap();
    let full = chords::maps(&scale, &c, 0, Rule::Snap, Role::Follow);
    Track { notes, base: Maps::identity(), full, chord: c.full }
}

fn at(tracks: &[Track], depth: f32, dim: bool) -> Vec<Voiced> {
    voiced(tracks, &Depth { amount: Some(depth), dim }, false, BEAT, BAR)
}

/// A bar of every pitch from C3 up, on many places and lengths, over a bass.
fn phrase() -> Vec<Track> {
    let notes = (0..40).map(|i| note(48 + (i * 7 % 24) as u8, i * 240, 120 + 120 * (i % 5))).collect();
    let bass = (0..8).map(|i| note(33 + i as u8, i * BEAT, BEAT)).collect();
    vec![track(notes, 4, Kind::Seventh), track(bass, 4, Kind::Seventh)]
}

/// The notes sounding elsewhere than written, by (track, start, pitch).
fn gone(tracks: &[Track], v: &[Voiced]) -> Vec<(usize, i64, u8)> {
    let mut out = Vec::new();
    for (i, (t, v)) in tracks.iter().zip(v).enumerate() {
        out.extend(t.notes.iter().filter(|n| v.heard(n.pitch, n.start, n.length) != n.pitch).map(|n| (i, n.start, n.pitch)));
    }
    out
}

#[test]
fn the_ends_are_the_maps_themselves() {
    let t = phrase();
    for dim in [false, true] {
        let full = voiced(&t, &Depth { amount: None, dim }, false, BEAT, BAR);
        assert_eq!(full, t.iter().map(|t| Voiced::from(t.full)).collect::<Vec<_>>());
        assert_eq!(at(&t, 100.0, dim), full);
        assert!(at(&t, 0.0, dim).iter().all(Voiced::is_identity));
    }
}

#[test]
fn more_notes_move_the_deeper_evenly_and_always_the_same() {
    let t = phrase();
    let all = gone(&t, &at(&t, 100.0, false));
    assert!(all.len() > 20);
    let mut before: Vec<(usize, i64, u8)> = Vec::new();
    for d in 0..=100 {
        let v = at(&t, d as f32, false);
        assert_eq!(v, at(&t, d as f32, false), "the same depth, the same notes");
        let now = gone(&t, &v);
        assert!(before.iter().all(|n| now.contains(n)), "{d}: none goes back");
        let even = all.len() * d / 100;
        assert!(now.len().abs_diff(even) <= 1, "{d}: {} of {}", now.len(), all.len());
        // A moved note is where the full chord puts it.
        for (i, start, pitch) in &now {
            let n = t[*i].notes.iter().find(|n| (n.start, n.pitch) == (*start, *pitch)).unwrap();
            assert_eq!(v[*i].heard(n.pitch, n.start, n.length), t[*i].full.heard(n.pitch, n.start, n.length));
        }
        before = now;
    }
    assert_eq!(before, all);
}

#[test]
fn what_a_note_lands_on() {
    let l = |p: u8, full: &[u8]| Landing::of(p, full);
    // G7: G B D F.
    let g7 = [7, 11, 2, 5];
    assert_eq!([67, 62, 71, 65, 69].map(|p| l(p, &g7)), [Landing::Root, Landing::Fifth, Landing::Third, Landing::Other, Landing::Other]);
    assert_eq!((l(63, &[0, 3, 7]), l(66, &[0, 3, 6]), l(68, &[0, 4, 8])), (Landing::Third, Landing::Fifth, Landing::Fifth));
    assert_eq!(l(63, &[0, 4, 7, 3]), Landing::Other, "a sharp ninth");
    assert_eq!(l(65, &[0, 5, 7]), Landing::Other, "a fourth");
}

/// The voices' order, first to move first.
fn order(v: &[Voice]) -> Vec<usize> {
    let t = thresholds(v, BEAT, BAR);
    let mut o: Vec<usize> = (0..v.len()).filter(|i| t[*i].is_some()).collect();
    o.sort_by(|a, b| t[*a].partial_cmp(&t[*b]).unwrap());
    o
}

#[test]
fn the_order_is_landing_then_bass_then_place_then_length() {
    let v = |at: i64, length: i64, pitch: u8, lands: Landing| Voice { at, length, pitch, lands: Some(lands) };
    // The landing comes before everything else.
    let mixed = [
        v(0, BAR, 40, Landing::Other),
        v(BAR, BAR, 40, Landing::Third),
        v(2 * BAR, BAR, 40, Landing::Fifth),
        v(3 * BAR + 100, 60, 80, Landing::Root),
    ];
    assert_eq!(order(&mixed), [3, 2, 1, 0]);
    // Within one: the bass (even off the beat), then the bar's start, a beat, half a beat, a
    // sixteenth; of equals the longer.
    let r = Landing::Root;
    let same = [v(720, 60, 72, r), v(480, 240, 72, r), v(BEAT, 240, 72, r), v(BEAT, 480, 74, r), v(BAR, 240, 72, r), v(240, 2 * BAR, 36, r)];
    assert_eq!(order(&same), [5, 4, 3, 2, 1, 0]);
    // Ranks spread evenly; a note the chord leaves alone has none and takes no room.
    let mut with = same.to_vec();
    with.push(Voice { at: 0, length: 60, pitch: 90, lands: None });
    let t = thresholds(&with, BEAT, BAR);
    assert_eq!((t[6], t[0], t[4]), (None, Some(100.0), Some(100.0 * 2.0 / 6.0)));
    // The lowest voice counts though the chord leaves it: then no other is the bass.
    let over = [Voice { at: 0, length: BAR, pitch: 36, lands: None }, v(480, 60, 60, r), v(BEAT, 60, 72, r)];
    assert_eq!(order(&over), [2, 1]);
    // A bass that has ended is not under what follows.
    assert_eq!(lowest(&[v(0, 100, 36, r), v(100, 100, 60, r), v(150, 10, 64, r)]), [true, true, false]);
}

#[test]
fn dimming_falls_to_the_floor_at_the_threshold_and_comes_back() {
    for t in [1.0, 10.0, 50.0, 90.0, 99.0, 100.0] {
        assert_eq!((dimming(0.0, t), dimming(100.0, t)), (1.0, 1.0));
        for d in 1..100 {
            let f = dimming(d as f32, t);
            assert!((DIM_FLOOR..=1.0).contains(&f));
        }
    }
    let f = |d: f32| dimming(d, 50.0);
    assert_eq!((f(20.0), f(30.0), f(50.0), f(70.0), f(90.0)), (1.0, 1.0, DIM_FLOOR, 1.0, 1.0));
    assert!(f(35.0) > f(40.0) && f(40.0) > f(49.9) && f(49.9) < DIM_FLOOR + 0.01);
    assert!(f(55.0) < f(60.0) && f(60.0) < f(65.0));
    // Off, no gain; on, only the notes the chord moves.
    let t = phrase();
    let gains = |dim| {
        let v = at(&t, 50.0, dim);
        v.iter().flat_map(|v| v.notes.as_ref().unwrap().notes().iter().map(|n| v.played(n.pitch, n.start, true, v.depth).1)).collect::<Vec<_>>()
    };
    assert!(gains(false).iter().all(|g| *g == FULL_GAIN));
    assert!(gains(true).iter().any(|g| *g < 500) && gains(true).contains(&FULL_GAIN));
    assert_eq!(gains(true).len(), gone(&t, &at(&t, 100.0, false)).len());
}

#[test]
fn a_part_shown_elsewhere_follows_its_written_notes() {
    let mut n = note(61, BAR, BEAT);
    n.shown = vec![0, 2 * BAR];
    let t = [track(vec![n], 0, Kind::Triad)];
    // One note: it moves at 100, so at 99 it is as written though its pitch alone would... not.
    let v = &at(&t, 99.0, true)[0];
    assert_eq!((v.played(61, BAR, true, v.depth).0, v.heard(61, 0, BEAT), v.heard(61, 2 * BAR, BEAT)), (61, 61, 61));
    assert!(v.played(61, BAR, true, v.depth).1 < 400, "about to move");
}

#[test]
fn stored_only_when_set() {
    assert_eq!(serde_json::to_string(&Depth::default()).unwrap(), "{}");
    let d = Depth { dim: true, ..Depth::default() }.at(42.4);
    assert_eq!(d.percent(), 42.0);
    assert_eq!(serde_json::from_str::<Depth>(&serde_json::to_string(&d).unwrap()).unwrap(), d);
    assert_eq!(d.at(99.9).amount, None);
}
