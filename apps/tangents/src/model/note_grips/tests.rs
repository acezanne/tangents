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
    // A straight two-point line and a dot take them too; a modulation curve has no notes, a
    // wave's points are made.
    assert!(takes(&Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(2.0, 2.0))])));
    assert!(takes(&Shape::new(0, vec![Anchor::corner(Pt::new(1.0, 0.0))])));
    assert!(!takes(&Shape { mod_curve: true, ..rise() }));
    let wave = crate::model::wave::Wave::in_box(crate::model::wave::WaveKind::Sine, Pt::new(0.0, 0.0), Pt::new(4.0, 4.0), 1.0, 0);
    assert!(!takes(&Shape::of_wave(0, wave)));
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

/// The sharpest turn along the path as the renderer reads it: the least cosine between one
/// stretch of it and the next (1: straight on).
fn sharpest(s: &Shape) -> f64 {
    let pts: Vec<Pt> = s.flatten().into_iter().map(|p| Pt::new(p.t, p.d / crate::model::refit::ASPECT)).collect();
    let dirs: Vec<Pt> = pts.windows(2).map(|w| w[1].sub(w[0])).filter(|d| d.len() > 1e-6).map(|d| d.scale(1.0 / d.len())).collect();
    dirs.windows(2).map(|w| w[0].t * w[1].t + w[0].d * w[1].d).fold(1.0, f64::min)
}

fn notes_of(s: &Shape) -> Vec<crate::model::render::ShapeNote> {
    grips(s, &scale(), beats(), TOTAL)
}

#[test]
fn a_pulled_curve_stays_smooth_with_alt_too() {
    // Sixteenths, as on the canvas: alt keeps the pull between the two grid lines either side.
    let steps = Steps::per_cycle(CYCLE / (Q / 4));
    let s = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(2.0, 2.0), Pt::new(4.0, 0.5), Pt::new(6.0, 3.0), Pt::new(8.0, 1.0)]));
    let before = sharpest(&s);
    let g = grips(&s, &scale(), steps, TOTAL);
    for (alone, lines) in [(true, 5), (true, -4), (false, 5), (false, -3)] {
        for i in [g.len() / 3, g.len() / 2, 2 * g.len() / 3] {
            let out = pulled(&s, &g, i, lines, 0, alone, 0.25);
            // No kink: nowhere a turn sharper than 25 degrees between two stretches of the path
            // (the curve as drawn has none either).
            assert!(sharpest(&out) > 0.9 && before > 0.9, "alone {alone}, {lines} lines, note {i}: {} ({before} before)", sharpest(&out));
            let after = grips(&out, &scale(), steps, TOTAL);
            let near: Vec<_> = after.iter().filter(|n| (n.from - g[i].from).abs() < 0.6).map(|n| (n.from, n.line)).collect();
            assert!(after.iter().any(|n| n.from <= g[i].from && n.last >= g[i].from - 1e-9 && n.line == g[i].line + lines), "alone {alone}, {lines} lines, note {i} at {} on {}: {near:?}", g[i].from, g[i].line);
            if alone {
                let others = |v: &[crate::model::render::ShapeNote]| v.iter().filter(|n| n.from != g[i].from).map(|n| (n.key.start, n.key.pitch)).collect::<Vec<_>>();
                assert_eq!(others(&after), others(&g), "alt: the others stay");
            }
        }
    }
}

#[test]
fn pulling_again_and_again_does_not_pile_up_anchors() {
    let mut s = rise();
    let mut most = 0;
    for k in 0..40 {
        let g = notes_of(&s);
        // (Whichever note holds that beat: neighbours on one line are one held note.)
        let at = 4.0 + f64::from(k % 2);
        let i = g.iter().rposition(|n| n.from <= at).unwrap();
        s = pulled(&s, &g, i, if k % 4 < 2 { 2 } else { -2 }, 0, k % 3 == 0, 1.0);
        most = most.max(s.anchors.len());
    }
    assert!(most <= 24, "{most} anchors");
    assert!(sharpest(&s) > 0.85, "{}", sharpest(&s));
    // Outside what a pull reaches the anchors are not touched at all.
    let g = notes_of(&rise());
    let far = pulled(&rise(), &g, 6, 2, 0, true, 1.0);
    assert_eq!(far.anchors[0], rise().anchors[0]);
    assert_eq!((far.anchors[1].at, far.anchors[1].h_in), (rise().anchors[1].at, rise().anchors[1].h_in), "before the middle anchor at beat 4 nothing of an alt pull at beat 6");
}

#[test]
fn a_notes_marks_go_with_it_through_pulls_and_smoothing() {
    let s = with_len(&with_nudge(&with_note_start(&rise(), 6.5), 2.0, Some(7.0)), 5.0, Some(0.5));
    let g = notes_of(&s);
    // A pull right through the marked notes (not alone: its bell reaches them).
    let i = g.iter().position(|n| n.from == 4.0).unwrap();
    let out = pulled(&s, &g, i, 1, 0, false, 1.0);
    assert_eq!((nudge_at(&out, 2.0), len_at(&out, 5.0)), (Some(7.0), Some(0.5)), "{:?}", out.anchors);
    assert!(out.anchors.iter().any(|a| (a.at.t - 6.5).abs() < 1e-9 && a.note.is_some_and(|m| m.start)), "the note begun by hand");
    // Moved along, the note's own go with it.
    let i = g.iter().position(|n| n.from == 2.0).unwrap();
    let on = pulled(&s, &g, i, 0, 1, false, 1.0);
    assert_eq!((nudge_at(&on, 3.0), nudge_at(&on, 2.0)), (Some(7.0), None));
    // Smoothed and simplified, they stay at their times.
    for (smooth, simplify) in [(Some(0.5), None), (Some(1.0), None), (None, Some(0.6)), (Some(0.3), Some(0.3))] {
        let t = crate::model::tidy::tidy(&s, smooth, simplify);
        assert_eq!((nudge_at(&t, 2.0), len_at(&t, 5.0)), (Some(7.0), Some(0.5)), "{smooth:?} {simplify:?}");
        assert!(t.anchors.iter().any(|a| (a.at.t - 6.5).abs() < 1e-9 && a.note.is_some_and(|m| m.start)));
        assert_eq!(crate::model::tidy::tidy(&t, Some(0.0), Some(0.0)).anchors, s.anchors, "and back at 0: the drawing, marks and all");
    }
}

/// Steps of sixteenth-free whole beats: c for two beats, e for one, g for three, d for two.
fn stairs() -> Shape {
    let runs = [(0.0, 2.0, 0.0), (2.0, 3.0, 2.0), (3.0, 6.0, 4.0), (6.0, 8.0, 1.0)];
    let anchors = runs.iter().flat_map(|&(a, b, d)| [Anchor::corner(Pt::new(a, d)), Anchor::corner(Pt::new(b, d))]).collect();
    Shape { stairs: Some(Box::default()), ..Shape::new(0, anchors) }
}

fn spans(s: &Shape) -> Vec<(f64, f64, f64)> {
    steps::runs(s).unwrap().iter().map(|r| (r.from, r.to, r.d)).collect()
}

#[test]
fn steps_take_handles_a_handle_moves_its_step_and_time_squeezes_the_others() {
    let s = stairs();
    assert!(takes(&s));
    let g = notes_of(&s);
    assert_eq!(g.iter().map(|n| (n.from, n.line)).collect::<Vec<_>>(), vec![(0.0, 0), (2.0, 2), (3.0, 4), (6.0, 1)]);
    // Pitch: the step itself, nothing else (alt or not).
    for alone in [false, true] {
        let up = pulled(&s, &g, 2, 3, 0, alone, 1.0);
        assert_eq!(spans(&up), vec![(0.0, 2.0, 0.0), (2.0, 3.0, 2.0), (3.0, 6.0, 7.0), (6.0, 8.0, 1.0)]);
        assert!(up.stairs.is_some() && up.anchors.iter().all(|a| !a.has_handles()), "still steps");
    }
    // Time: the step moves as long as it is; the others are squeezed and pulled, the ends stay.
    let on = pulled(&s, &g, 2, 0, 1, false, 1.0);
    assert_eq!(spans(&on), vec![(0.0, 3.0, 0.0), (3.0, 4.0, 2.0), (4.0, 7.0, 4.0), (7.0, 8.0, 1.0)]);
    // As far as every other step keeps a grid step.
    let far = pulled(&s, &g, 2, 0, 5, false, 1.0);
    assert_eq!(spans(&far)[2..], [(4.0, 7.0, 4.0), (7.0, 8.0, 1.0)]);
    let back = pulled(&s, &g, 2, 0, -5, false, 1.0);
    assert_eq!(spans(&back), vec![(0.0, 1.0, 0.0), (1.0, 2.0, 2.0), (2.0, 5.0, 4.0), (5.0, 8.0, 1.0)]);
    // Alt: only the steps beside it give and take.
    let alone = pulled(&s, &g, 2, 0, -1, true, 1.0);
    assert_eq!(spans(&alone), spans(&s), "no room: the step before it is a single grid step");
    assert_eq!(spans(&pulled(&s, &g, 2, 0, 1, true, 1.0)), vec![(0.0, 2.0, 0.0), (2.0, 4.0, 2.0), (4.0, 7.0, 4.0), (7.0, 8.0, 1.0)]);
    // The first step moved takes the shape's start with it.
    assert_eq!(spans(&pulled(&s, &g, 0, 0, -1, false, 1.0))[0], (-1.0, 1.0, 0.0));
    // A flat line is one step: its handle moves the line.
    let flat = Shape::new(0, vec![Anchor::corner(Pt::new(1.0, 2.0)), Anchor::corner(Pt::new(3.0, 2.0))]);
    let g = notes_of(&flat);
    assert_eq!(g.len(), 1);
    assert_eq!(spans(&pulled(&flat, &g, 0, -2, 1, false, 1.0)), vec![(2.0, 4.0, 0.0)]);
}

#[test]
fn a_steps_length_squeezes_what_follows_alt_and_shift_keep_it_on_the_note() {
    let s = stairs();
    let g = notes_of(&s);
    let size = |i: usize, end: f64, alone: bool, free: bool| resized(&s, &g, i, end, Sizing { alone, free }, 1.0, &notes_of);
    // The second step a beat longer: the third and fourth squeezed up to the end, which stays.
    let longer = size(1, 4.2, false, false);
    assert_eq!(spans(&longer), vec![(0.0, 2.0, 0.0), (2.0, 4.0, 2.0), (4.0, 6.0, 4.0), (6.0, 8.0, 1.0)], "in proportion, on the grid");
    assert!(longer.anchors.iter().all(|a| a.note.is_none()), "the path holds it: nothing kept on the note");
    // The third a beat shorter: the fourth pulled along.
    assert_eq!(spans(&size(2, 5.0, false, false)), vec![(0.0, 2.0, 0.0), (2.0, 3.0, 2.0), (3.0, 5.0, 4.0), (5.0, 8.0, 1.0)]);
    // The last step's end is the shape's.
    assert_eq!(spans(&size(3, 7.0, false, false))[3], (6.0, 7.0, 1.0));
    // Alt: the path as it is, the length on the note; it plays that long.
    let alone = size(2, 4.0, true, false);
    assert_eq!(spans(&alone), spans(&s));
    assert_eq!(len_at(&alone, 3.0), Some(1.0));
    let notes: Vec<(i64, i64)> = notes_of(&alone).iter().map(|n| (n.key.start, n.key.length)).collect();
    assert_eq!(notes, vec![(0, 2 * Q), (2 * Q, Q), (3 * Q, Q), (6 * Q, 2 * Q)], "a rest after it; the others as they were");
    // Back at the length the path gives it: nothing kept.
    assert!(resized(&alone, &notes_of(&alone), 2, 6.0, Sizing { alone: true, free: false }, 1.0, &notes_of).anchors.iter().all(|a| a.note.is_none()));
    // Shift: off the grid. With alt in place; without, the next step begins on the nearest
    // grid line and the note keeps the exact length.
    let free = size(2, 4.3, true, true);
    assert!((len_at(&free, 3.0).unwrap() - 1.3).abs() < 1e-9);
    assert_eq!(notes_of(&free)[2].key.length, (1.3 * Q as f64).round() as i64);
    let both = size(1, 3.7, false, true);
    assert_eq!(spans(&both)[1], (2.0, 4.0, 2.0));
    assert!((len_at(&both, 2.0).unwrap() - 1.7).abs() < 1e-9);
    // Kept in the file.
    let back: Shape = serde_json::from_str(&serde_json::to_string(&free).unwrap()).unwrap();
    assert_eq!(back, free);
    assert!((len_at(&back, 3.0).unwrap() - 1.3).abs() < 1e-9);
}

#[test]
fn a_curves_note_length_moves_where_the_next_begins_the_ends_staying() {
    // A note on line 0 for two beats, line 2 for two, line 4 for two, line 6 for two.
    let s = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(1.6, 0.0), Pt::new(2.0, 2.0), Pt::new(3.6, 2.0), Pt::new(4.0, 4.0), Pt::new(5.6, 4.0), Pt::new(6.0, 6.0), Pt::new(8.0, 6.0)]));
    let g = notes_of(&s);
    let lens = |s: &Shape| notes_of(s).iter().map(|n| (n.line, n.key.start / Q, n.key.length / Q)).collect::<Vec<_>>();
    assert_eq!(lens(&s), vec![(0, 0, 2), (2, 2, 2), (4, 4, 2), (6, 6, 2)]);
    let size = |i: usize, end: f64, alone: bool, free: bool| resized(&s, &g, i, end, Sizing { alone, free }, 1.0, &notes_of);
    // The second note a beat longer: the third begins a beat later, the rest squeezed; the
    // first and the curve's ends as they were.
    let longer = size(1, 5.0, false, false);
    let now = lens(&longer);
    assert_eq!(now[..3], [(0, 0, 2), (2, 2, 3), (4, 5, now[2].2)], "{now:?}");
    assert_eq!(now.last().map(|n| n.0), Some(6));
    assert_eq!((longer.anchors.first().unwrap().at, longer.anchors.last().unwrap().at), (s.anchors[0].at, s.anchors[7].at));
    assert_eq!(longer.anchors[..2], s.anchors[..2], "before the note: untouched");
    assert!(sharpest(&longer) > 0.5 && longer.anchors.iter().all(|a| a.note.is_none()));
    // Shorter: the next begins earlier.
    assert_eq!(lens(&size(1, 3.0, false, false))[..3], [(0, 0, 2), (2, 2, 1), (4, 3, lens(&size(1, 3.0, false, false))[2].2)]);
    // Alt: the curve as it is, the note alone longer (over the next) or shorter (a rest).
    let alone = size(1, 3.0, true, false);
    assert_eq!(alone.flatten(), s.flatten(), "the curve as it is");
    assert_eq!(lens(&alone), vec![(0, 0, 2), (2, 2, 1), (4, 4, 2), (6, 6, 2)]);
    assert_eq!(lens(&size(1, 5.0, true, false)), vec![(0, 0, 2), (2, 2, 3), (4, 4, 2), (6, 6, 2)]);
    // The last note has nothing after it to squeeze: the length is its own.
    let last = size(3, 7.0, false, false);
    assert_eq!(lens(&last)[3], (6, 6, 1));
    assert_eq!(len_at(&last, 6.0), Some(1.0));
    // Off the grid with shift.
    let free = size(1, 3.4, true, true);
    assert_eq!(notes_of(&free)[1].key.length, (1.4 * Q as f64).round() as i64);
}

#[test]
fn a_shape_that_goes_round_the_end_plays_as_a_pair_did_with_handles_where_it_plays() {
    let s = Shape::new(0, smooth(&[Pt::new(5.0, 0.2), Pt::new(8.0, 3.2), Pt::new(11.0, 6.2)]));
    let round = Shape { wrap: true, ..s.clone() };
    let keys = |v: &[crate::model::render::ShapeNote]| {
        let mut k: Vec<_> = v.iter().map(|n| (n.key.start, n.key.length, n.key.pitch)).collect();
        k.sort_unstable();
        k
    };
    // The older form: the shape and a copy one arrangement earlier, each playing its side.
    let pair = [notes_of(&s), notes_of(&s.shifted(-8.0, 0.0))].concat();
    let g = notes_of(&round);
    assert_eq!(keys(&g), keys(&pair));
    assert!(g.iter().any(|n| n.turn == 0.0) && g.iter().any(|n| n.turn == 8.0));
    assert!(g.iter().all(|n| (0.0..8.0).contains(&handle(&round, n).at.t)), "every handle inside the arrangement");
    assert_eq!(notes_of(&s).len() + 3, g.len(), "three more notes: those past the end, from the start on");
    // A note of the part at the start pulled: it lands, the shape still one going round.
    let i = g.iter().position(|n| n.turn > 0.0 && n.key.start == Q).unwrap();
    for alone in [false, true] {
        let out = pulled(&round, &g, i, 2, 0, alone, 1.0);
        assert!(out.wrap);
        assert!(notes_of(&out).iter().any(|n| n.key.start == Q && n.line == g[i].line + 2), "alone {alone}");
    }
    // Its length in place.
    let out = resized(&round, &g, i, 1.5, Sizing { alone: true, free: true }, 1.0, &notes_of);
    assert_eq!(notes_of(&out).iter().find(|n| n.key.start == Q).map(|n| n.key.length), Some(Q / 2));
}

#[test]
fn a_straight_lines_note_pulled_lands_too() {
    for wrap in [false, true] {
        let s = Shape { wrap, ..Shape::new(0, vec![Anchor::corner(Pt::new(5.5, 0.2)), Anchor::corner(Pt::new(10.5, 5.2))]) };
        let g = notes_of(&s);
        for (i, n) in g.iter().enumerate() {
            for alone in [false, true] {
                let out = pulled(&s, &g, i, 3, 0, alone, 1.0);
                let after = notes_of(&out);
                assert!(
                    after.iter().any(|m| m.key.start == n.key.start && m.line == n.line + 3),
                    "wrap {wrap}, alone {alone}, note {i} ({n:?}): {:?} of {:?}",
                    after.iter().map(|m| (m.key.start, m.line)).collect::<Vec<_>>(),
                    out.anchors
                );
            }
        }
    }
}

// ---- a shape whose pulse is unlocked (see `model::pulse`) ----

use crate::model::pulse::{Euclid, Pulse, locked, unlocked};

/// (start, length, pitch) of the notes `s` plays.
fn played(s: &Shape) -> Vec<(i64, i64, u8)> {
    grips(s, &scale(), beats(), TOTAL).iter().map(|n| (n.key.start, n.key.length, n.key.pitch)).collect()
}

fn free(s: &Shape) -> Shape {
    unlocked(s, &scale(), beats(), TOTAL)
}

#[test]
fn unlocking_a_pulse_keeps_every_note_and_locking_it_again_is_the_pulse() {
    let eighth = crate::model::grid::Grid { den: 8, triplet: false };
    for p in [Pulse::Change, Pulse::Fixed(None), Pulse::Fixed(Some(eighth)), Pulse::Euclid(Euclid { k: 3, n: 8 })] {
        // A rise that is then held level for a while (a held note under "on note change"), with
        // a note removed by hand.
        let mut s = Shape::new(0, smooth(&[Pt::new(0.0, 0.0), Pt::new(2.0, 2.0)]));
        s.anchors.extend([Anchor::corner(Pt::new(5.0, 2.0)), Anchor::corner(Pt::new(8.0, 5.0))]);
        p.put(&mut s);
        let s = with_removed(&s, 1.0, true);
        let was = played(&s);
        assert!(was.len() > 2, "{p:?}");
        let f = free(&s);
        assert!(f.free && takes(&f));
        assert_eq!(played(&f), was, "{p:?}: nothing heard to change");
        assert_eq!(Pulse::of(&f), p, "the pulse stays on it");
        let back = locked(&f);
        assert_eq!(played(&back), was, "{p:?}: locked again");
        assert!(!back.free && back.anchors.iter().all(|a| a.note.is_none_or(|m| !m.start && m.len.is_none())));
    }
}

#[test]
fn an_unlocked_note_moves_freely_in_time_goes_and_begins_anywhere() {
    let s = free(&rise());
    let was = played(&s);
    assert_eq!(was.len(), 8);
    let g = grips(&s, &scale(), beats(), TOTAL);
    // Along the path by a third of a beat: off every grid, the others where they were.
    let moved = moved_free(&s, g[3].from, g[3].from + 1.0 / 3.0);
    let now = played(&moved);
    assert_eq!(now[3].0, was[3].0 + Q / 3);
    assert_eq!(now.len(), was.len());
    assert!(now.iter().zip(&was).enumerate().all(|(i, (n, w))| i == 3 || n.0 == w.0), "{now:?}");
    assert_eq!(now[2].0 + now[2].1, now[3].0, "the note before is held up to it");
    // The curve as it was.
    for k in 0..=80 {
        let t = k as f64 / 10.0;
        assert!((degree_on(&moved, t).unwrap() - degree_on(&s, t).unwrap()).abs() < 0.02, "at {t}");
    }
    // Never past the notes either side of it, nor off the path.
    let far = played(&moved_free(&s, g[3].from, 100.0));
    assert!(far[3].0 > was[3].0 && far[3].0 < was[4].0, "{far:?}");
    assert!(played(&moved_free(&s, g[0].from, -5.0)) == was, "the first is at the path's start already");
    // Locked again: on the pulse, as drawn.
    assert_eq!(played(&locked(&moved)), played(&rise()));
    // Deleted for good: a rest where it was, the one before as long as it was; no hollow ring.
    let fewer = deleted_free(&s, &g, 3);
    let now = played(&fewer);
    assert_eq!(now, [&was[..3], &was[4..]].concat(), "{now:?}");
    assert!(removed(&fewer, &scale(), beats(), TOTAL).is_empty());
    // Begun anywhere on the path: one more, right there; not on top of another.
    let more = begun_free(&s, 2.4).expect("on the path");
    let now = played(&more);
    assert_eq!(now.len(), was.len() + 1);
    assert!(now.iter().any(|n| n.0 == (2.4 * Q as f64).round() as i64), "{now:?}");
    assert!(begun_free(&s, 2.0 + FREE_GAP / 2.0).is_none() && begun_free(&s, 9.5).is_none());
    // A length of its own (the end grip's, see `resized`) is the note's.
    let longer = with_len(&s, g[7].from, Some(0.3));
    assert_eq!(played(&longer)[7].1, (0.3 * Q as f64).round() as i64);
}

#[test]
fn a_wave_has_a_pulse_and_unlocked_its_notes_stay_when_it_is_made_again() {
    use crate::model::wave::{Wave, WaveKind};
    let w = Wave::in_box(WaveKind::Sine, Pt::new(0.0, 0.0), Pt::new(8.0, 6.0), 2.0, 0);
    let mut s = Shape::of_wave(0, w);
    assert!(takes_pulse(&s) && !takes(&s), "a pulse; its own handles alone while it is locked");
    Pulse::Fixed(None).put(&mut s);
    assert_eq!(played(&s).len(), 8, "a note a step");
    let f = free(&s);
    assert!(takes(&f) && f.wave.is_some());
    assert_eq!(played(&f), played(&s));
    let g = grips(&f, &scale(), beats(), TOTAL);
    let moved = moved_free(&f, g[2].from, g[2].from + 0.25);
    let starts = |s: &Shape| played(s).iter().map(|n| n.0).collect::<Vec<_>>();
    assert_eq!(starts(&moved)[2], 2 * Q + Q / 4);
    // Its generator changed (twice as fast): the notes where they were put, on the new wave.
    let again = moved.with_wave(w.with_period(w.period() / 2.0));
    assert_eq!(starts(&again), starts(&moved));
    assert_ne!(again.flatten(), moved.flatten());
    // Moved a beat on as a whole: its notes with it.
    let on = crate::model::transform::Affine { e: 1.0, ..crate::model::transform::Affine::IDENTITY };
    let later = crate::model::transform::transformed(&moved, &on);
    assert_eq!(starts(&later)[..7], starts(&moved)[..7].iter().map(|t| t + Q).collect::<Vec<_>>()[..]);
}

/// The line each note of `s` is on, and when it begins.
fn on_lines(s: &Shape) -> Vec<(i64, i64)> {
    grips(s, &scale(), beats(), TOTAL).iter().map(|n| (n.key.start, n.line)).collect()
}

#[test]
fn an_unlocked_note_on_a_curve_is_dragged_in_time_and_pitch_at_once() {
    let s = free(&rise());
    let (was, g) = (on_lines(&s), grips(&s, &scale(), beats(), TOTAL));
    for (dt, dd, lines) in [(0.0, 3.0, 3), (0.4, 4.0, 4), (-0.6, -5.0, -5), (0.7, -2.0, -2)] {
        for alone in [false, true] {
            let out = dragged_free(&s, g[4].from, dt, dd, alone);
            let now = on_lines(&out);
            assert_eq!(now.len(), was.len());
            assert_eq!(now[4], (was[4].0 + (dt * Q as f64).round() as i64, was[4].1 + lines), "{dt} {dd}: {now:?}");
            assert!(now.iter().zip(&was).enumerate().all(|(i, (n, w))| i == 4 || n.0 == w.0), "the others keep their times: {now:?}");
            // Alone, their pitches too; else those out of the pull's reach.
            assert!(now.iter().zip(&was).enumerate().all(|(i, (n, w))| i == 4 || (!alone && i.abs_diff(4) < 2) || n == w), "{alone}: {now:?}");
            assert_eq!((out.anchors[0].at, out.anchors.last().unwrap().at), (s.anchors[0].at, s.anchors.last().unwrap().at), "the ends stay");
            // Taken back again: it can be moved from there as from anywhere.
            let from = grips(&out, &scale(), beats(), TOTAL)[4].from;
            assert_eq!(on_lines(&dragged_free(&out, from, -dt, -dd, alone))[4], was[4]);
        }
    }
    // Along the path: it slides, the curve as it was.
    let slid = dragged_free(&s, g[4].from, 0.8, 0.8, false);
    assert_eq!(slid, moved_free(&s, g[4].from, g[4].from + 0.8));
    // The first note, at the curve's end.
    assert_eq!(on_lines(&dragged_free(&s, g[0].from, 0.0, 2.0, false))[0], (0, 2));
}

#[test]
fn an_unlocked_note_on_steps_takes_its_own_level_along() {
    // A level line with a note a beat: one level, each note free to leave it.
    let mut s = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 2.0)), Anchor::corner(Pt::new(8.0, 2.0))]);
    Pulse::Fixed(None).put(&mut s);
    let s = free(&s);
    let was = on_lines(&s);
    assert_eq!(was.len(), 8);
    let up = dragged_free(&s, 3.0, 0.0, 4.0, false);
    let only = |now: &[(i64, i64)], at: (i64, i64)| now.iter().zip(&was).enumerate().all(|(i, (n, w))| *n == if i == 3 { at } else { *w });
    assert!(only(&on_lines(&up), (3 * Q, 6)), "{:?}", on_lines(&up));
    // Raised, then along: its pitch goes with it either way, nothing is left where it was.
    for by in [-0.5, 0.5] {
        let on = dragged_free(&up, 3.0, by, 0.0, false);
        assert!(only(&on_lines(&on), (3 * Q + (by * Q as f64) as i64, 6)), "{by}: {:?}", on_lines(&on));
    }
    let both = dragged_free(&up, 3.0, 0.5, -5.0, false);
    assert!(only(&on_lines(&both), (3 * Q + Q / 2, 1)), "{:?}", on_lines(&both));
    assert_eq!(degree_on(&both, 3.2), Some(2.0), "the level it left is the one before it");
    assert!(steps::runs(&both).is_some(), "steps still");
    assert!(only(&on_lines(&dragged_free(&both, 3.5, -0.5, 1.0, false)), was[3]));
}

#[test]
fn a_note_slid_along_an_unlocked_wave_leaves_it_a_wave_and_one_pulled_off_it_a_curve() {
    use crate::model::wave::{Wave, WaveKind};
    let mut s = Shape::of_wave(0, Wave::in_box(WaveKind::Sine, Pt::new(0.0, 0.1), Pt::new(8.0, 6.3), 2.0, 0));
    Pulse::Fixed(None).put(&mut s);
    let s = free(&s);
    let was = on_lines(&s);
    let slid = dragged_free(&s, 3.0, 0.5, 0.2, false);
    assert!(slid.wave.is_some() && on_lines(&slid)[3].0 == 3 * Q + Q / 2);
    let off = dragged_free(&s, 3.0, 0.5, 4.0, true);
    let now = on_lines(&off);
    assert!(off.wave.is_none() && off.free);
    assert_eq!(now[3], (3 * Q + Q / 2, was[3].1 + 4));
    assert!(now.iter().zip(&was).enumerate().all(|(i, (n, w))| i == 3 || n == w), "{now:?} from {was:?}");
}
