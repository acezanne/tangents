use super::*;
use crate::model::grid::{CYCLE, Steps};
use crate::model::render::{ScaleMap, cells_of, line_of, render};
use crate::model::shapes::{Anchor, Pt, Shape, smooth};

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;
const TOTAL: i64 = 8 * Q;

/// A grid of a beat a step.
fn beats() -> Steps {
    Steps::per_cycle(CYCLE / Q)
}

fn scale() -> ScaleMap {
    ScaleMap::new(0, "major")
}

/// A smooth rise of a line a beat over eight beats: a note on each beat, each a line higher.
fn rise() -> Shape {
    Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(4.0, 4.0), Pt::new(8.0, 8.0)]))
}

/// The line each played beat is read on.
fn lines(s: &Shape) -> Vec<(i64, i64)> {
    cells_of(s, 1.0, 8).into_iter().map(|(k, d)| (k, line_of(d))).collect()
}

fn line_at(s: &Shape, k: i64) -> i64 {
    lines(s).into_iter().find(|(c, _)| *c == k).map(|(_, l)| l).unwrap()
}

#[test]
fn one_handle_for_each_note_the_curve_renders_each_on_the_curve() {
    let s = rise();
    assert!(takes(&s));
    let g = grips(&s, &scale(), beats(), TOTAL);
    let notes = render(std::slice::from_ref(&s), &scale(), beats(), TOTAL);
    assert_eq!(g.len(), notes.len());
    assert_eq!(g.len(), 8);
    for (n, r) in g.iter().zip(&notes) {
        assert_eq!(n.key, r.key);
        let p = spot(&s, n);
        assert!((p.d - degree_on(&s, n.from).unwrap()).abs() < 1e-12 && (p.t - r.key.start as f64 / Q as f64).abs() < 1e-9, "on the curve at its start");
    }
    // A straight two-point line keeps its two anchors; a modulation curve has no notes.
    assert!(!takes(&Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(2.0, 2.0))])));
    assert!(!takes(&Shape { mod_curve: true, ..rise() }));
}

#[test]
fn a_dragged_note_lands_where_dropped_the_ends_stay_and_the_pull_fades() {
    let s = rise();
    let g = grips(&s, &scale(), beats(), TOTAL);
    let i = g.iter().position(|n| n.from == 4.0).unwrap();
    let out = pulled(&s, &g, i, 3, 0, false, 1.0);
    assert_eq!(line_at(&out, 4), 7, "the note on the line dropped on: {:?} {:?}", lines(&out), out.anchors);
    let after = grips(&out, &scale(), beats(), TOTAL);
    assert!(after.iter().any(|n| n.from == 4.0 && n.line == 7 && n.key.pitch == scale().pitch(7).unwrap()));
    assert_eq!(out.anchors.first().unwrap().at, s.anchors.first().unwrap().at, "the start stays");
    assert_eq!(out.anchors.last().unwrap().at, s.anchors.last().unwrap().at, "the end stays");
    // A neighbour within the pull follows part way; one beyond it not at all.
    let moved = |k| line_at(&out, k) - line_at(&s, k);
    assert!(moved(3) > 0 && moved(3) < 3, "the beat before: {}", moved(3));
    assert!(moved(5) > 0 && moved(5) < 3, "the beat after: {}", moved(5));
    assert_eq!((moved(0), moved(1), moved(7)), (0, 0, 0), "far away: untouched");
}

#[test]
fn alt_moves_only_that_note() {
    let s = rise();
    let g = grips(&s, &scale(), beats(), TOTAL);
    let i = g.iter().position(|n| n.from == 4.0).unwrap();
    let out = pulled(&s, &g, i, -2, 0, true, 1.0);
    for (k, l) in lines(&s) {
        assert_eq!(line_at(&out, k), if k == 4 { l - 2 } else { l }, "beat {k}");
    }
}

#[test]
fn a_note_moves_in_time_by_whole_grid_steps() {
    // Two beats on line 0, a held note from beat 2 to 5 on line 2, then a rise.
    let s = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(1.5, 0.1), Pt::new(1.9, 2.0), Pt::new(3.5, 2.1), Pt::new(5.0, 2.0), Pt::new(8.0, 6.0)]));
    assert_eq!(lines(&s)[..6], [(0, 0), (1, 0), (2, 2), (3, 2), (4, 2), (5, 2)]);
    let g = grips(&s, &scale(), beats(), TOTAL);
    let i = g.iter().position(|n| n.line == 2).unwrap();
    let held = g[i];
    for (alone, moves) in [(false, 1), (true, -1), (false, -1)] {
        let out = pulled(&s, &g, i, 0, moves, alone, 1.0);
        let after = grips(&out, &scale(), beats(), TOTAL);
        let n = after.iter().find(|n| n.line == 2).unwrap();
        assert_eq!(n.from, held.from + moves as f64, "alone {alone}, {moves} steps: starts on the step");
        assert_eq!(n.key.start, held.key.start + moves * Q);
        if alone {
            assert_eq!(after[0].key.start, g[0].key.start, "alt: the note before keeps its start");
            assert_eq!(after[0].key.pitch, g[0].key.pitch);
        }
        assert_eq!(out.anchors.first().unwrap().at, s.anchors.first().unwrap().at);
        assert_eq!(out.anchors.last().unwrap().at, s.anchors.last().unwrap().at);
        // Time never folds back.
        assert!(out.anchors.windows(2).all(|w| w[0].at.t < w[1].at.t), "{:?}", out.anchors);
    }
}

#[test]
fn a_note_begins_on_the_nearest_free_step_or_half_way_between_single_steps() {
    // One held note over four beats: a click near beat 2 begins one there, on the same pitch.
    let flat = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(2.0, 0.1), Pt::new(4.0, 0.0)]));
    let g = grips(&flat, &scale(), beats(), 4 * Q);
    assert_eq!(g.len(), 1);
    let t = insert_time(&g, 2.2, 1.0).unwrap();
    assert_eq!(t, 2.0);
    let two = with_note_start(&flat, t);
    let notes: Vec<_> = grips(&two, &scale(), beats(), 4 * Q).iter().map(|n| (n.key.start, n.key.length, n.key.pitch)).collect();
    assert_eq!(notes, vec![(0, 2 * Q, 48), (2 * Q, 2 * Q, 48)]);
    assert!(degree_on(&two, 3.0).unwrap() - degree_on(&flat, 3.0).unwrap() < 1e-9, "the curve unchanged");
    // Notes a step each: half way between two handles, off the grid.
    let s = rise();
    let g = grips(&s, &scale(), beats(), TOTAL);
    let t = insert_time(&g, 4.3, 1.0).unwrap();
    assert_eq!(t, 4.5);
    let more = grips(&with_note_start(&s, t), &scale(), beats(), TOTAL);
    assert_eq!(more.len(), g.len() + 1);
    let half = more.iter().find(|n| (n.from - 4.5).abs() < 1e-6).unwrap_or_else(|| panic!("{more:?}"));
    assert_eq!((half.key.start, half.key.end()), (4 * Q + Q / 2, 5 * Q));
    assert!(more.iter().any(|n| n.key.start == 4 * Q && n.key.length == Q / 2), "the note before shortened");
}

#[test]
fn a_notes_mark_is_kept_in_the_file_and_an_old_file_has_none() {
    let s = with_nudge(&with_note_start(&rise(), 2.5), 2.5, Some(7.0));
    assert_eq!(nudge_at(&s, 2.5), Some(7.0));
    let json = serde_json::to_string(&s).unwrap();
    let back: Shape = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
    // Cleared: the mark goes when it keeps nothing else.
    let cleared = with_nudge(&with_nudge(&rise(), 4.0, Some(3.0)), 4.0, None);
    assert!(cleared.anchors.iter().all(|a| a.note.is_none()));
    // An anchor from before marks: none.
    let old = r#"{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}},{"at":{"t":1.0,"d":2.0},"h_in":{"t":-0.2,"d":0.0}},{"at":{"t":2.0,"d":0.0}}]}"#;
    let old: Shape = serde_json::from_str(old).unwrap();
    assert!(old.anchors.iter().all(|a| a.note.is_none()));
    assert!(!serde_json::to_string(&rise()).unwrap().contains("note"), "nothing new written without marks");
}
