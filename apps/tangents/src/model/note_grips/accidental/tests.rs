use super::*;
use crate::model::grid::{CYCLE, Steps};
use crate::model::note_grips::{grips, handle, pulled, with_len, with_nudge};
use crate::model::render::{ShapeNote, render};
use crate::model::shapes::{Anchor, NoteMark, Pt, Shape, smooth};

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;
const TOTAL: i64 = 8 * Q;

fn beats() -> Steps {
    Steps::per_cycle(CYCLE / Q)
}

fn major() -> ScaleMap {
    ScaleMap::new(0, "major")
}

/// A rise of a line a beat over eight beats (a tenth over the lines): a note on each beat.
fn rise() -> Shape {
    Shape::new(0, smooth(&[Pt::new(0.0, 0.1), Pt::new(4.0, 4.1), Pt::new(8.0, 8.1)]))
}

fn notes(s: &Shape, scale: &ScaleMap) -> Vec<ShapeNote> {
    grips(s, scale, beats(), TOTAL)
}

fn pitches(s: &Shape, scale: &ScaleMap) -> Vec<u8> {
    notes(s, scale).iter().map(|n| n.key.pitch).collect()
}

#[test]
fn stepping_lands_on_the_off_scale_pitches_only_both_ways_and_clears_on_the_line() {
    let m = major();
    // From c4 in c major: the black keys above it, never past the octave.
    let up: Vec<i8> = (1..=7).map(|k| stepped(&m, 60, 0, k).unwrap()).collect();
    assert_eq!(up, [1, 3, 6, 8, 10, 10, 10]);
    let down: Vec<i8> = (1..=7).map(|k| stepped(&m, 60, 0, -k).unwrap()).collect();
    assert_eq!(down, [-2, -4, -6, -9, -11, -11, -11]);
    // Back through its own line: no accidental; and on past it the other way.
    assert_eq!(stepped(&m, 60, 3, -1), Some(1));
    assert_eq!(stepped(&m, 60, 1, -1), Some(0));
    assert_eq!(stepped(&m, 60, 1, -2), Some(-2));
    assert_eq!(stepped(&m, 60, -2, 1), Some(0));
    assert_eq!(stepped(&m, 60, 0, 0), Some(0));
    // From an offset that is no stop (a pitch of the scale, after a key change): the next one.
    assert_eq!(stepped(&m, 60, 2, 1), Some(3));
    assert_eq!(stepped(&m, 60, 2, -1), Some(1));
    // Never off the MIDI range.
    assert_eq!(stops(&m, 127).last(), Some(&0));
    assert_eq!(stops(&m, 0).first(), Some(&0));
    assert_eq!(stepped(&m, 127, 0, 3), Some(0));
    // By the pointer: the stop nearest; half way between two, the one nearer the line.
    assert_eq!(nearest(&m, 60, 1.7), Some(1));
    assert_eq!(nearest(&m, 60, 2.0), Some(1));
    assert_eq!(nearest(&m, 60, 2.2), Some(3));
    assert_eq!(nearest(&m, 60, 0.4), Some(0));
    assert_eq!(nearest(&m, 60, -1.2), Some(-2));
    assert_eq!(nearest(&m, 60, 40.0), Some(10));
    assert_eq!((words(0), words(2), words(-3)), ("on its line".to_string(), "raised 2".to_string(), "lowered 3".to_string()));
}

#[test]
fn every_scale_steps_to_its_own_off_scale_pitches_and_a_chromatic_one_has_none() {
    let mut seen = 0;
    for mode in crate::model::scales::mode_names() {
        for root in [0u8, 5, 11] {
            let m = ScaleMap::new(root, mode);
            let base = m.pitch(3).unwrap();
            if m.len() == 12 {
                assert!(!has_off_scale(&m));
                assert_eq!((stepped(&m, base, 0, 1), stepped(&m, base, 0, -1), nearest(&m, base, 1.0)), (None, None, None), "{mode}");
                continue;
            }
            seen += 1;
            let s = stops(&m, base);
            assert!(s.contains(&0) && s.len() > 1 && s.windows(2).all(|w| w[0] < w[1]), "{mode}: {s:?}");
            assert!(s.iter().filter(|a| **a != 0).all(|a| is_off(&m, (i16::from(base) + i16::from(*a)) as u8)), "{mode}: only off the scale");
            // Every off-scale pitch within reach is a stop.
            let off = (-REACH..=REACH).filter(|a| is_off(&m, (i16::from(base) + i16::from(*a)) as u8)).count();
            assert_eq!(s.len(), off + 1, "{mode}");
            // Up and down again the same number of stops: back on the line.
            for k in 1..=3 {
                let a = stepped(&m, base, 0, k).unwrap();
                assert!(a > 0 && is_off(&m, (i16::from(base) + i16::from(a)) as u8), "{mode}");
                let reached = s.iter().filter(|x| **x > 0).count().min(k as usize) as i64;
                assert_eq!(stepped(&m, base, a, -reached), Some(0), "{mode}");
                let b = stepped(&m, base, 0, -k).unwrap();
                assert!(b < 0 && is_off(&m, (i16::from(base) + i16::from(b)) as u8), "{mode}");
            }
        }
    }
    assert!(seen > 100);
    let c = ScaleMap::new(0, "chromatic");
    assert_eq!(c.len(), 12);
    assert_eq!(stepped(&c, 60, 0, 1), None);
}

#[test]
fn the_note_sounds_its_accidental_and_the_curve_is_not_bent() {
    let (s, m) = (rise(), major());
    let before = notes(&s, &m);
    // (The fourth line of c major is f: a semitone up, f sharp.)
    let k = 3;
    let out = with_accidental(&s, before[k].from, 1);
    assert_eq!(accidental_at(&out, before[k].from), 1);
    let after = notes(&out, &m);
    assert_eq!(after.len(), before.len());
    for (i, (a, b)) in after.iter().zip(&before).enumerate() {
        assert_eq!((a.key.start, a.key.length, a.line, a.from), (b.key.start, b.key.length, b.line, b.from));
        assert_eq!(i64::from(a.key.pitch) - i64::from(b.key.pitch), i64::from(i == k));
        assert_eq!((a.acc, a.off), if i == k { (1, true) } else { (0, false) });
    }
    // The path is the same (an anchor was put on it where the note starts).
    for t in 0..=80 {
        let t = f64::from(t) * 0.1;
        let (a, b) = (crate::model::render::degree_on(&s, t).unwrap(), crate::model::render::degree_on(&out, t).unwrap());
        assert!((a - b).abs() < 0.02, "at {t}: {a} {b}");
    }
    // What plays (the rendered notes) carries it; the handle says raised and off the scale.
    let played = render(std::slice::from_ref(&out), &m, beats(), TOTAL);
    assert!(played.iter().any(|r| r.key == after[k].key) && !played.iter().any(|r| r.key == before[k].key));
    let h = handle(&out, &after[k]);
    assert_eq!((h.acc, h.off, h.nudge), (1, true, None));
    assert_eq!(handle(&with_nudge(&out, after[k].from, Some(-7.0)), &after[k]).nudge, Some(-7.0));
    // Taken away again: the shape plays as before, and no mark is left.
    let back = with_accidental(&out, before[k].from, 0);
    assert_eq!(notes(&back, &m), before);
    assert!(back.anchors.iter().all(|a| a.note.is_none()));
    // Beside a length of its own, both hold.
    let both = with_len(&out, before[k].from, Some(0.5));
    let n = notes(&both, &m)[k];
    assert_eq!((n.acc, n.key.length), (1, Q / 2));
    // In a chromatic scale the offset still sounds, but nothing is off the scale.
    let c = ScaleMap::new(0, "chromatic");
    let n = notes(&out, &c)[k];
    assert_eq!((n.acc, n.off), (1, false));
}

#[test]
fn it_is_kept_with_the_project_and_older_projects_load_unchanged() {
    let s = rise();
    let from = notes(&s, &major())[3].from;
    let plain = serde_json::to_string(&with_nudge(&s, from, Some(4.0))).unwrap();
    assert!(!plain.contains("accidental"), "nothing written where there is none: {plain}");
    let old: Shape = serde_json::from_str(&plain).unwrap();
    assert_eq!(old.anchors.iter().find_map(|a| a.note), Some(NoteMark { nudge_ms: Some(4.0), ..Default::default() }));
    let out = with_accidental(&old, from, -2);
    let json = serde_json::to_string(&out).unwrap();
    assert!(json.contains("\"accidental\":-2"), "{json}");
    let again: Shape = serde_json::from_str(&json).unwrap();
    assert_eq!(again, out);
    assert_eq!(again.anchors.iter().find_map(|a| a.note), Some(NoteMark { nudge_ms: Some(4.0), accidental: Some(-2), ..Default::default() }));
    assert_eq!(pitches(&again, &major()), pitches(&out, &major()));
}

#[test]
fn it_goes_with_its_note_when_the_curve_is_pulled_moved_or_transposed() {
    let (s, m) = (rise(), major());
    let g = notes(&s, &m);
    let k = 4;
    let marked = with_accidental(&s, g[k].from, 1);
    let g = notes(&marked, &m);
    // Its handle dragged two lines up: the note is two lines up, still a semitone over its line.
    let up = pulled(&marked, &g, k, 2, 0, false, 1.0);
    let n = notes(&up, &m).into_iter().find(|n| (n.from - g[k].from).abs() < 1e-6).unwrap();
    assert_eq!((n.line, n.acc), (g[k].line + 2, 1));
    assert_eq!(n.key.pitch, m.pitch(g[k].line + 2).unwrap() + 1);
    // Dragged a grid step along: it is read there now, with its accidental.
    let along = pulled(&marked, &g, k, 0, 1, false, 1.0);
    let n = notes(&along, &m).into_iter().find(|n| (n.from - g[k].from - 1.0).abs() < 1e-6).unwrap();
    assert_eq!((n.line, n.acc), (g[k].line, 1));
    assert_eq!(notes(&along, &m).iter().filter(|n| n.acc != 0).count(), 1);
    // The whole shape a line up (transposed): the offset over the new line's pitch. g + 1 is
    // off c major; a line up, a + 1 is too; another, b + 1 is c: of the scale (marked raised,
    // not off the scale).
    let moved =
        |by: f64| crate::model::transform::transformed(&marked, &crate::model::transform::Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: by });
    for (by, off) in [(1.0, true), (2.0, false), (-1.0, true)] {
        let n = notes(&moved(by), &m)[k];
        assert_eq!(n.line, g[k].line + by as i64);
        assert_eq!((n.key.pitch, n.acc, n.off), (m.pitch(n.line).unwrap() + 1, 1, off), "moved {by}");
    }
    // Moved along in time: with it.
    let later = Shape { anchors: marked.anchors.iter().map(|a| Anchor { at: Pt::new(a.at.t + 1.0, a.at.d), ..*a }).collect(), ..marked.clone() };
    assert_eq!(notes(&later, &m).iter().map(|n| n.acc).collect::<Vec<_>>()[..5], [0, 0, 0, 0, 1]);
    // A copy is the same shape: the same notes.
    assert_eq!(pitches(&marked.clone(), &m), pitches(&marked, &m));
}

#[test]
fn a_key_or_scale_change_keeps_the_offset_over_the_new_scales_pitch() {
    let (s, m) = (rise(), major());
    let g = notes(&s, &m);
    let marked = with_accidental(&with_accidental(&s, g[1].from, 1), g[5].from, -1);
    for (root, mode) in [(0u8, "minor"), (7, "major"), (2, "minor pentatonic"), (0, "chromatic")] {
        let to = ScaleMap::new(root, mode);
        let (plain, got) = (notes(&s, &to), notes(&marked, &to));
        assert_eq!(got.len(), plain.len(), "{mode}");
        for (i, (a, b)) in got.iter().zip(&plain).enumerate() {
            let acc = [(1, 1), (5, -1)].iter().find(|x| x.0 == i).map_or(0, |x| x.1);
            assert_eq!(i64::from(a.key.pitch), i64::from(b.key.pitch) + acc, "{mode}: note {i}");
            assert_eq!((a.acc, a.off), (acc as i8, acc != 0 && is_off(&to, a.key.pitch)), "{mode}: note {i}");
        }
    }
}

#[test]
fn steps_and_shapes_going_round_take_them_and_a_knife_cut_keeps_them() {
    let m = major();
    // Steps: three runs; the middle one's note raised, then its run moved a line up.
    let runs = [(0.0, 2.0, 1.0), (2.0, 4.0, 3.0), (4.0, 6.0, 2.0)];
    let steps = Shape::new(0, runs.iter().flat_map(|&(a, b, d)| [Anchor::corner(Pt::new(a, d)), Anchor::corner(Pt::new(b, d))]).collect());
    let g = notes(&steps, &m);
    assert_eq!(g.len(), 3);
    let marked = with_accidental(&steps, g[1].from, 1);
    assert_eq!(pitches(&marked, &m), [m.pitch(1).unwrap(), m.pitch(3).unwrap() + 1, m.pitch(2).unwrap()]);
    assert!(crate::model::note_grips::steps::runs(&marked).is_some(), "still steps");
    let g = notes(&marked, &m);
    let up = pulled(&marked, &g, 1, 1, 0, false, 1.0);
    assert_eq!(pitches(&up, &m)[1], m.pitch(4).unwrap() + 1);
    // Going round the end: the note past the end plays from the start on, with its accidental.
    let round = Shape { wrap: true, ..Shape::new(0, vec![Anchor::corner(Pt::new(6.0, 0.1)), Anchor::corner(Pt::new(10.0, 4.1))]) };
    let g = notes(&round, &m);
    let k = g.iter().position(|n| n.turn > 0.0 && n.key.start == Q).unwrap();
    let marked = with_accidental(&round, g[k].from, -1);
    let n = notes(&marked, &m)[k];
    assert_eq!((n.key.start, n.key.pitch, n.acc), (Q, g[k].key.pitch - 1, -1));
    assert_eq!(handle(&marked, &n).acc, -1);
    assert_eq!(notes(&marked, &m).iter().filter(|n| n.acc != 0).count(), 1);
    // The knife: a straight rise with two notes marked, the note between them cut out. Both
    // pieces keep their note's accidental.
    let line = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.1)), Anchor::corner(Pt::new(8.0, 8.1))]);
    let marked = with_accidental(&with_accidental(&line, 2.0, 1), 7.0, -1);
    let before = notes(&marked, &m);
    let place = |t: f64| crate::model::knife::place_at(&marked, Pt::new(t, t + 0.1)).unwrap();
    let pieces = crate::model::knife::without(&marked, &[(place(4.0), place(5.0))]).unwrap();
    assert_eq!(pieces.len(), 2);
    let after: Vec<ShapeNote> = pieces.iter().flat_map(|p| notes(p, &m)).collect();
    assert_eq!(after.len(), before.len() - 1);
    assert_eq!(after.iter().map(|n| (n.key.start, n.acc)).filter(|n| n.1 != 0).collect::<Vec<_>>(), [(2 * Q, 1), (7 * Q, -1)]);
    assert!(after.iter().all(|n| before.iter().any(|b| b.key == n.key)), "the notes left play as they did");
}
