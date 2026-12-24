//! Notes to rows, the home row, quantise (straight, shuffled, triplets), what a take keeps.

use super::*;
use crate::model::drums::{DRUM_SYNTH_MAP, GM_MAP, ROWS};

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

fn row(name: &str) -> usize {
    ROWS.iter().position(|r| *r == name).unwrap()
}

#[test]
fn general_midi_notes_find_their_rows_on_every_kit() {
    let want = [
        (35, "bd"),
        (36, "bd"),
        (38, "sd"),
        (40, "sd"),
        (37, "rim"),
        (39, "cp"),
        (42, "hh"),
        (44, "hh"),
        (46, "oh"),
        (41, "lt"),
        (43, "lt"),
        (45, "lt"),
        (47, "mt"),
        (48, "mt"),
        (50, "ht"),
        (49, "cr"),
        (57, "cr"),
        (51, "rd"),
        (59, "rd"),
        (54, "tb"),
        (56, "cb"),
        (70, "sh"),
        (82, "sh"),
    ];
    for map in [&GM_MAP, &DRUM_SYNTH_MAP] {
        for (note, name) in want {
            assert_eq!(row_for_note(map, note), Some(row(name)), "{} {note}", map.name);
        }
        // The kit's own notes too (the drum synth's rim is 31).
        for r in 0..ROWS.len() {
            assert_eq!(row_for_note(map, map.note(r)), Some(r));
        }
        assert_eq!(row_for_note(map, 60), None, "a note with no row");
        assert_eq!(row_for_note(map, 0), None);
    }
}

#[test]
fn the_home_row_plays_by_place_the_strong_fingers_on_kick_snare_and_hats() {
    assert_eq!(key_row(Code::KeyF), Some(row("bd")));
    assert_eq!(key_row(Code::KeyD), Some(row("sd")));
    assert_eq!(key_row(Code::KeyJ), Some(row("hh")));
    assert_eq!(key_row(Code::KeyK), Some(row("oh")));
    assert_eq!(key_row(Code::Quote), Some(row("rd")));
    assert_eq!(key_row(Code::KeyQ), None);
    assert_eq!(key_row(Code::KeyZ), None);
    // Each key its own row; the letters by the rows.
    let mut rows: Vec<usize> = KEYS.iter().map(|k| k.2).collect();
    rows.sort_unstable();
    rows.dedup();
    assert_eq!(rows.len(), KEYS.len());
    assert_eq!((row_key(row("bd")), row_key(row("cb"))), (Some('f'), None));
}

fn grid(swing: f64, triplet: bool, hard: bool) -> Grid<'static> {
    let g = crate::model::grid::Grid { den: 16, triplet };
    // 120 bpm: a quarter is 500 ms.
    Grid { steps: g.steps_in(4 * Q), groove: soundcraft_mix::Groove { swing, warp: None }, map: crate::model::drums::map_for("tg-808"), lap: (0, 8 * Q), ms_per_tick: 500.0 / Q as f64, hard }
}

fn struck(at: f64) -> Struck {
    Struck { row: 0, at, velocity: 90 }
}

#[test]
fn a_hit_snaps_to_the_nearest_step_its_offset_kept() {
    let g = grid(0.0, false, false);
    let s16 = Q as f64 / 4.0;
    // 10 ms late on the second sixteenth.
    let h = quantise(&struck(s16 + 10.0 / g.ms_per_tick), &g);
    assert_eq!((h.start, h.len, h.velocity), (Q / 4, Q / 4, 90));
    assert!((h.ms.unwrap() - 10.0).abs() < 0.01, "{:?}", h.ms);
    // Early, just before the bar: the next bar's first step, a negative offset.
    let h = quantise(&struck(4.0 * Q as f64 - 20.0 / g.ms_per_tick), &g);
    assert_eq!(h.start, 4 * Q);
    assert!((h.ms.unwrap() + 20.0).abs() < 0.01);
    // On the step: no offset.
    assert_eq!(quantise(&struck(2.0 * s16), &g).ms, None);
    // Grid timing: no offset ever.
    let hard = grid(0.0, false, true);
    assert_eq!(quantise(&struck(s16 + 10.0 / g.ms_per_tick), &hard), Hit { row: 0, start: Q / 4, len: Q / 4, velocity: 90, ms: None });
}

#[test]
fn shuffle_and_triplet_grids() {
    // Full shuffle: the second sixteenth sounds a sixteenth's quarter late.
    let g = grid(1.0, false, false);
    let late = soundcraft_mix::swung_tick(Q as f64 / 4.0, 1.0);
    assert!(late > Q as f64 / 4.0 + 1.0);
    let h = quantise(&struck(late), &g);
    assert_eq!((h.start, h.ms), (Q / 4, None), "played on the shuffle: it follows it");
    // Played straight where the shuffle would be late: that step, its offset the difference
    // from where it is written.
    let h = quantise(&struck(Q as f64 / 4.0 + 2.0), &g);
    assert_eq!(h.start, Q / 4);
    assert!((h.ms.unwrap() - 2.0 * g.ms_per_tick).abs() < 0.01);
    // Triplet sixteenths: six to the beat.
    let t = grid(0.0, true, false);
    let h = quantise(&struck(Q as f64 / 6.0 * 2.0 + 3.0), &t);
    assert_eq!((h.start, h.len), (Q / 3, Q / 6));
    assert!(h.ms.unwrap() > 0.0);
}

fn hit(row: usize, start: i64, v: u8) -> (Hit, f64) {
    (Hit { row, start, len: Q / 4, velocity: v, ms: None }, start as f64)
}

#[test]
fn a_take_over_several_passes_folds_onto_the_arrangement() {
    let bar = 4 * Q;
    // Two bars; three passes: kick, then snare, then hats.
    let take = [hit(0, 0, 100), hit(1, 2 * bar + Q, 100), hit(7, 4 * bar + Q / 2, 80), hit(7, 5 * bar + Q / 2, 70)];
    let k = kept(&take, (0, 6 * bar), 2 * bar, 0.0, true);
    let got: Vec<(usize, i64)> = k.iter().map(|h| (h.row, h.start)).collect();
    assert_eq!(got, vec![(0, 0), (7, Q / 2), (1, Q), (7, bar + Q / 2)]);
    // A one-bar piece repeats across the two (and once, without repeat).
    let k = kept(&[hit(3, bar + Q, 90)], (bar, bar), 2 * bar, 0.0, true);
    assert_eq!(k.iter().map(|h| h.start).collect::<Vec<_>>(), vec![Q, bar + Q]);
    let k = kept(&[hit(3, bar + Q, 90)], (bar, bar), 2 * bar, 0.0, false);
    assert_eq!(k.iter().map(|h| h.start).collect::<Vec<_>>(), vec![bar + Q]);
    // Outside the piece: not kept; a hair early: kept.
    assert!(kept(&[hit(3, 3 * Q, 90)], (bar, bar), 2 * bar, 10.0, true).is_empty());
    let early = (Hit { row: 3, start: bar, len: Q / 4, velocity: 90, ms: Some(-5.0) }, bar as f64 - 5.0);
    assert_eq!(kept(&[early], (bar, bar), 2 * bar, 10.0, false).len(), 1);
}

#[test]
fn two_hits_on_a_step_keep_the_louder_and_a_new_hit_takes_an_old_ones_place() {
    let bar = 4 * Q;
    let k = kept(&[hit(0, 0, 60), hit(0, bar, 110), hit(0, 2 * bar, 90)], (0, 3 * bar), bar, 0.0, true);
    assert_eq!(k.len(), 1);
    assert_eq!(k[0].velocity, 110, "the louder");
    let k = one_per_step(&[hit(0, 0, 90).0, Hit { ms: Some(3.0), ..hit(0, 0, 90).0 }]);
    assert_eq!(k[0].ms, Some(3.0), "equal: the later");
    assert_eq!(displaced(&[(0, 0), (1, 0), (0, Q)], &k), vec![(0, 0)]);
}
