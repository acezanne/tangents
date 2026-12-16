use super::*;
use crate::model::margin_play::{Placed, shapes_of};
use soundcraft_time::TICKS_PER_QUARTER;

const Q: i64 = TICKS_PER_QUARTER;
const S: i64 = Q / 4;
const TOTAL: i64 = 32 * Q;

fn sixteenths() -> Steps {
    Steps::per_cycle(16)
}
fn minor() -> ScaleMap {
    ScaleMap::new(9, "minor")
}

/// Notes one after another, each `len` ticks (a pitch of 0: a rest).
fn line(pitches: &[u8], len: i64) -> Vec<Placed> {
    pitches.iter().enumerate().filter(|(_, p)| **p > 0).map(|(i, p)| (*p, i as i64 * len, (i as i64 + 1) * len)).collect()
}

fn all_notes(shapes: &[Shape], steps: Steps) -> Vec<NoteKey> {
    render(shapes, &minor(), steps, TOTAL).into_iter().map(|r| r.key).collect()
}

fn anchors(shapes: &[Shape]) -> usize {
    shapes.iter().map(|s| s.anchors.len()).sum()
}

/// Between two anchors the curve stays within their degrees (no overshoot into a band).
fn no_overshoot(s: &Shape) {
    for (seg, w) in s.anchors.windows(2).enumerate() {
        let (lo, hi) = (w[0].at.d.min(w[1].at.d), w[0].at.d.max(w[1].at.d));
        for i in 0..=100 {
            let p = s.point_at(seg, f64::from(i) / 100.0).unwrap();
            assert!(p.d >= lo - 1e-9 && p.d <= hi + 1e-9, "segment {seg} leaves {lo}..{hi}: {p:?}");
        }
    }
}

/// The staircase of `notes`, and as curves: the same notes, fewer anchors (or the same shape
/// where no curve has fewer), no overshoot. Returns the anchor counts.
fn check(name: &str, notes: &[Placed], steps: Steps) -> (usize, usize) {
    let stairs = shapes_of(notes, 0, &minor());
    let curves = from_notes(stairs.clone(), true, &minor(), steps, TOTAL);
    assert_eq!(all_notes(&curves, steps), all_notes(&stairs, steps), "{name}: plays the same");
    assert_eq!(curves.len(), stairs.len(), "{name}");
    for (c, s) in curves.iter().zip(&stairs) {
        assert!(c.anchors.len() <= s.anchors.len(), "{name}");
        no_overshoot(c);
    }
    let (a, b) = (anchors(&stairs), anchors(&curves));
    eprintln!("{name}: {a} → {b} anchors");
    (a, b)
}

#[test]
fn melodies_as_curves_play_exactly_the_staircases_notes_with_fewer_anchors() {
    let st = sixteenths();
    // a minor: 57 a3, 59 b3, 60 c4, 62 d4, 64 e4, 65 f4, 67 g4, 69 a4, 71 b4, 72 c5, 74 d5.
    let cases: Vec<(&str, Vec<Placed>)> = vec![
        ("scale run", line(&[57, 59, 60, 62, 64, 65, 67, 69], S)),
        ("arpeggio up and down", line(&[57, 60, 64, 69, 72, 69, 64, 60, 57], S)),
        ("leaps in 1/16", line(&[57, 69, 60, 74, 55, 67], S)),
        ("fast 1/16 runs", {
            let up = [57u8, 59, 60, 62, 64, 65, 67, 69, 71, 72, 74, 72, 71, 69, 67, 65, 64, 62, 60, 59, 57, 59, 60, 62];
            line(&up, S)
        }),
        ("a riff", line(&[57, 60, 57, 62, 57, 64, 62, 60], S)),
    ];
    for (name, notes) in &cases {
        let (a, b) = check(name, notes, st);
        assert!(b < a, "{name}: {a} → {b}");
    }
    // Notes held over several grid lines: each holds flat from its first line to its last and
    // the curve moves within a step, an anchor where each begins and one where it ends.
    let held = [
        ("arpeggio in eighths", line(&[57, 60, 64, 69, 72, 69, 64, 60, 57], 2 * S)),
        ("leaps in quarters", line(&[57, 69, 60, 74, 55, 67], Q)),
        ("long holds", vec![(57, 0, 2 * Q), (64, 2 * Q, 5 * Q), (60, 5 * Q, 6 * Q), (62, 6 * Q, 8 * Q)]),
    ];
    for (name, notes) in &held {
        let (a, b) = check(name, notes, st);
        assert!(b <= a, "{name}: {a} → {b}");
        let c = from_notes(shapes_of(notes, 0, &minor()), true, &minor(), st, TOTAL);
        assert!(c[0].anchors.iter().any(Anchor::has_handles), "{name}: a curve all the same");
    }
}

#[test]
fn rests_and_repeated_pitches_are_separate_shapes_each_a_curve() {
    let st = sixteenths();
    // A rest after two notes; then the same pitch twice running.
    let rests = line(&[57, 60, 64, 0, 62, 60, 59], 2 * S);
    let (a, b) = check("with rests", &rests, st);
    assert!(b < a);
    assert_eq!(shapes_of(&rests, 0, &minor()).len(), 2, "a shape each side of the rest");
    let repeats = line(&[57, 57, 60, 64, 64, 62], Q);
    let (a, b) = check("repeated notes", &repeats, st);
    assert!(b <= a);
    assert_eq!(shapes_of(&repeats, 0, &minor()).len(), 3, "a repeat starts another shape");
}

#[test]
fn notes_off_the_scale_and_off_the_grid_play_as_the_staircase_does() {
    let st = sixteenths();
    // Played with shift on the strip: between the lines.
    let off = line(&[57, 58, 61, 63, 66, 68, 69], S);
    let (a, b) = check("off the scale", &off, st);
    assert!(b < a);
    // Audio extract unsnapped: starts off the grid, its staircase drawn between the lines.
    let found = [(57u8, 30, 500), (61, 500, 700), (64, 700, 1500), (66, 1500, 1700), (69, 1700, 2900)].map(|(p, s, e)| NoteKey {
        pitch: p,
        start: s,
        length: e - s,
    });
    let stairs = crate::extract::shapes_of(&found, &minor(), S / 2, 0);
    let curves = from_notes(stairs.clone(), true, &minor(), st, TOTAL);
    assert_eq!(all_notes(&curves, st), all_notes(&stairs, st));
    eprintln!("audio extract off the grid: {} → {} anchors", anchors(&stairs), anchors(&curves));
    assert!(anchors(&curves) < anchors(&stairs));
    // A triplet grid.
    let trip = Steps::per_cycle(12);
    let notes = line(&[57, 59, 60, 64, 62, 60, 57, 55, 57], Q / 3);
    let stairs = shapes_of(&notes, 0, &minor());
    let curves = from_notes(stairs.clone(), true, &minor(), trip, TOTAL);
    assert_eq!(all_notes(&curves, trip), all_notes(&stairs, trip));
    eprintln!("triplets: {} → {} anchors", anchors(&stairs), anchors(&curves));
    assert!(anchors(&curves) < anchors(&stairs));
}

#[test]
fn as_steps_staircases_stay_and_are_marked_one_note_is_left_alone() {
    let st = sixteenths();
    let notes = line(&[57, 60, 64], S);
    let stairs = shapes_of(&notes, 0, &minor());
    let kept = from_notes(stairs.clone(), false, &minor(), st, TOTAL);
    assert_eq!(kept[0].anchors, stairs[0].anchors);
    assert_eq!(kept[0].stairs.as_deref(), Some(&Stairs::default()), "made as steps");
    let one = shapes_of(&[(57, 0, Q)], 0, &minor());
    assert!(from_notes(one, true, &minor(), st, TOTAL)[0].stairs.is_none(), "a line is both");
}

#[test]
fn any_shape_goes_to_steps_and_back_exactly() {
    let st = sixteenths();
    let drawn = Shape {
        velocity: Some(90),
        id: 7,
        ..Shape::new(0, crate::model::shapes::smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 4.0), Pt::new(2.5, 1.0), Pt::new(4.0, 6.0)]))
    };
    let on = to_steps(&drawn, &minor(), st, TOTAL).expect("in steps");
    assert_eq!(all_notes(std::slice::from_ref(&on), st), all_notes(std::slice::from_ref(&drawn), st), "the same notes");
    assert!(on.anchors.iter().all(|a| !a.has_handles()));
    assert_eq!((on.velocity, on.id), (Some(90), 7));
    assert!(to_steps(&on, &minor(), st, TOTAL).is_none(), "already in steps");
    // It survives a save and a reopen.
    let back: Shape = serde_json::from_str(&serde_json::to_string(&on).unwrap()).unwrap();
    assert_eq!(back, on);
    let off = from_steps(&back, &minor(), st, TOTAL).unwrap();
    assert_eq!(off.anchors, drawn.anchors, "exactly the curve");
    assert_eq!(off, drawn);
    // Made as steps: off fits a curve, the same notes.
    let made = from_notes(shapes_of(&line(&[57, 60, 64, 62], S), 0, &minor()), false, &minor(), st, TOTAL).remove(0);
    let curve = from_steps(&made, &minor(), st, TOTAL).unwrap();
    assert!(curve.stairs.is_none() && curve.anchors.len() < made.anchors.len());
    assert_eq!(all_notes(std::slice::from_ref(&curve), st), all_notes(std::slice::from_ref(&made), st));
}
