//! Autorepeat's rules (see `autorepeat`).

use super::*;

const Q: i64 = 480;

/// 4/4, a sixteenth's tolerance less one, `bars` bars.
fn ctx(bars: i64) -> Ctx {
    Ctx { beat: Q, bar: 4 * Q, end: bars * 4 * Q, tol: Q / 8 }
}

fn n(lane: i64, beats: f64) -> Note {
    Note { lane, start: (beats * Q as f64).round() as i64, len: Q / 4 }
}

fn starts(v: &[Note]) -> Vec<f64> {
    v.iter().map(|n| n.start as f64 / Q as f64).collect()
}

#[test]
fn a_hihat_on_the_first_off_beat_suggests_the_other_three_then_every_bar() {
    let c = ctx(4);
    let hat = n(2, 0.5);
    let s = series(&[hat], &[], None, &c).expect("a stage 1");
    assert_eq!(s.every, Q);
    let one = stage1(&s, &[hat], &c);
    assert_eq!(starts(&one), [1.5, 2.5, 3.5]);
    let mut pattern = vec![hat];
    pattern.extend(&one);
    let two = stage2(&pattern, c.bar, &pattern, &c);
    assert_eq!(two.len(), 12, "three more bars of four");
    assert_eq!(starts(&two)[..4], [4.5, 5.5, 6.5, 7.5]);
}

#[test]
fn a_kick_on_beat_one_suggests_beats_two_three_and_four() {
    let c = ctx(2);
    let s = series(&[n(0, 0.0)], &[], None, &c).unwrap();
    assert_eq!(starts(&stage1(&s, &[], &c)), [1.0, 2.0, 3.0]);
    // In the second bar: to its own end.
    let s = series(&[n(0, 5.0)], &[], None, &c).unwrap();
    assert_eq!(starts(&stage1(&s, &[], &c)), [6.0, 7.0]);
}

#[test]
fn notes_already_in_the_lane_evenly_spaced_give_the_interval() {
    let c = ctx(1);
    // Hats on 0 and 0.5, a third on 1: eighths, on from 1.
    let s = series(&[n(2, 1.0)], &[n(2, 0.0), n(2, 0.5), n(5, 0.25)], None, &c).unwrap();
    assert_eq!(s.every, Q / 2);
    assert_eq!(starts(&stage1(&s, &[n(2, 0.0), n(2, 0.5), n(2, 1.0)], &c)), [1.5, 2.0, 2.5, 3.0, 3.5]);
    // Not evenly spaced: a beat.
    let s = series(&[n(2, 1.0)], &[n(2, 0.0), n(2, 0.75)], None, &c).unwrap();
    assert_eq!(s.every, Q);
}

#[test]
fn a_second_note_in_the_lane_sets_the_interval_and_the_pair_goes_on() {
    let c = ctx(1);
    let first = n(1, 0.0);
    let s = series(&[n(1, 0.75)], &[first], Some(&first), &c).unwrap();
    assert_eq!((s.every, s.from.start), (3 * Q / 4, 3 * Q / 4));
    assert_eq!(starts(&stage1(&s, &[first, n(1, 0.75)], &c)), [1.5, 2.25, 3.0, 3.75]);
    // Another lane: its own default.
    let s = series(&[n(3, 0.75)], &[first], Some(&first), &c).unwrap();
    assert_eq!(s.every, Q);
}

#[test]
fn long_notes_repeat_by_powers_of_two_and_a_bar_long_one_by_bars() {
    let c = ctx(4);
    let long = Note { lane: 60, start: 0, len: 3 * Q / 2 };
    assert_eq!(series(&[long], &[], None, &c).unwrap().every, 2 * Q);
    let longer = Note { lane: 60, start: 0, len: 3 * Q };
    assert_eq!(series(&[longer], &[], None, &c), None, "four beats: a bar, stage 2 at once");
    assert_eq!(starts(&stage2(&[longer], c.bar, &[longer], &c)), [4.0, 8.0, 12.0]);
}

#[test]
fn occupied_places_get_no_ghost_and_a_fill_never_doubles() {
    let c = ctx(2);
    let there = [n(2, 0.5), n(2, 2.5), Note { start: n(2, 5.5).start + 10, ..n(2, 5.5) }];
    let s = series(&[n(2, 0.5)], &[], None, &c).unwrap();
    let one = stage1(&s, &there, &c);
    assert_eq!(starts(&one), [1.5, 3.5]);
    let mut pattern = vec![n(2, 0.5)];
    pattern.extend(&one);
    let mut all = there.to_vec();
    all.extend(&one);
    let two = stage2(&pattern, c.bar, &all, &c);
    assert_eq!(starts(&two), [4.5, 7.5], "5.5 is there (a few ticks off) and 6.5 was never in the pattern");
}

#[test]
fn a_triplet_grid_keeps_the_offset_and_the_beat() {
    let c = ctx(1);
    let t = Note { lane: 2, start: Q / 3, len: Q / 3 };
    let s = series(&[t], &[], None, &c).unwrap();
    assert_eq!(s.every, Q);
    let one = stage1(&s, &[], &c);
    assert_eq!(one.iter().map(|n| n.start).collect::<Vec<_>>(), [Q + Q / 3, 2 * Q + Q / 3, 3 * Q + Q / 3]);
}

#[test]
fn a_painted_run_is_a_pattern_stage_2_at_once() {
    let c = ctx(2);
    let run = [n(2, 0.0), n(2, 0.25), n(2, 0.5)];
    assert_eq!(series(&run, &[], None, &c), None);
    assert_eq!(starts(&stage2(&run, c.bar, &run, &c)), [4.0, 4.25, 4.5]);
}

#[test]
fn other_bars_and_metres() {
    // 3/4: a bar of three beats.
    let c = Ctx { beat: Q, bar: 3 * Q, end: 6 * Q, tol: 10 };
    let s = series(&[n(0, 0.0)], &[], None, &c).unwrap();
    assert_eq!(starts(&stage1(&s, &[], &c)), [1.0, 2.0]);
    let mut p = vec![n(0, 0.0)];
    p.extend(stage1(&s, &[], &c));
    assert_eq!(starts(&stage2(&p, c.bar, &p, &c)), [3.0, 4.0, 5.0]);
}

#[test]
fn shapes_repeat_by_whole_bars_and_short_ones_as_notes() {
    // A shape within one bar: the next bar, on to the end; no stage 1.
    let p = shape_plan(0.5, 3.5, 4.0, 16.0);
    assert!(p.stage1.is_empty());
    assert_eq!(p.period, 4.0);
    assert_eq!(stage2_shifts(0.5, p.period, 16.0), [4.0, 8.0, 12.0]);
    // Six beats long: every two bars.
    let p = shape_plan(0.0, 6.0, 4.0, 16.0);
    assert_eq!((p.stage1.len(), p.period), (0, 8.0));
    assert_eq!(stage2_shifts(0.0, p.period, 16.0), [8.0]);
    // A chord stab a beat long: by beats in its bar, then by bars.
    let p = shape_plan(1.0, 2.0, 4.0, 8.0);
    assert_eq!(p.stage1, [1.0, 2.0]);
    assert_eq!(p.period, 4.0);
    // Two beats: by two beats.
    assert_eq!(shape_plan(0.0, 2.0, 4.0, 8.0).stage1, [2.0]);
    // Exactly a bar long.
    assert_eq!(shape_plan(0.0, 4.0, 4.0, 16.0).period, 4.0);
}

#[test]
fn a_note_in_the_second_half_of_its_bar_is_suggested_in_every_other_bar() {
    let c = ctx(4);
    // A clap on beat 4 of bar 2: beat 4 of bars 1, 3 and 4, before and after it.
    let clap = n(3, 7.0);
    assert!(second_half(clap.start, &c) && takes_every_bar(&clap, None, &c));
    assert_eq!(starts(&every_bar(&clap, &[clap], &c)), [3.0, 11.0, 15.0]);
    // Exactly half way counts as the second half; a hair before does not.
    assert!(second_half(n(0, 2.0).start, &c) && second_half(n(0, 6.0).start, &c));
    assert!(!second_half(n(0, 2.0).start - 1, &c));
    assert_eq!(starts(&every_bar(&n(0, 6.0), &[], &c)), [2.0, 10.0, 14.0]);
    // A hi-hat on the first off-beat is in the first half: the other three off-beats, as before.
    let hat = n(2, 0.5);
    assert!(!takes_every_bar(&hat, None, &c));
    assert_eq!(starts(&stage1(&series(&[hat], &[], None, &c).unwrap(), &[hat], &c)), [1.5, 2.5, 3.5]);
    // Occupied places get no ghost; a one-bar arrangement has nothing to suggest.
    assert_eq!(starts(&every_bar(&clap, &[clap, n(3, 11.0)], &c)), [3.0, 15.0]);
    assert!(every_bar(&n(3, 3.0), &[], &ctx(1)).is_empty());
    // A second new note in the lane before tab: the pair's interval wins, whichever half.
    let first = n(3, 2.5);
    let second = n(3, 3.0);
    assert!(!takes_every_bar(&second, Some(&first), &c));
    assert_eq!(series(&[second], &[first], Some(&first), &c).unwrap().every, Q / 2);
    // Another lane's earlier note sets nothing.
    assert!(takes_every_bar(&second, Some(&n(1, 2.5)), &c));
}

#[test]
fn the_second_half_rule_on_triplet_grids_and_odd_metres() {
    // A triplet in the second half (beat 3 and a third): the same triplet in every other bar.
    let c = ctx(3);
    let t = Note { lane: 2, start: 2 * Q + Q / 3, len: Q / 3 };
    assert!(takes_every_bar(&t, None, &c));
    assert_eq!(every_bar(&t, &[], &c).iter().map(|n| n.start).collect::<Vec<_>>(), [6 * Q + Q / 3, 10 * Q + Q / 3]);
    // 7/8 (a bar of 3.5 quarters): half the bar is 1.75 quarters.
    let c = Ctx { beat: Q, bar: 7 * Q / 2, end: 7 * Q, tol: 10 };
    assert!(!second_half(3 * Q / 2, &c), "1.5 quarters in: the first half");
    assert!(second_half(7 * Q / 4, &c) && second_half(2 * Q, &c));
    assert_eq!(every_bar(&Note { lane: 0, start: 7 * Q / 2 + 2 * Q, len: 10 }, &[], &c).iter().map(|n| n.start).collect::<Vec<_>>(), [2 * Q]);
    // 3/4: half is a beat and a half.
    let c = Ctx { beat: Q, bar: 3 * Q, end: 9 * Q, tol: 10 };
    assert!(!second_half(Q, &c) && second_half(3 * Q / 2, &c));
}

#[test]
fn a_short_shape_in_the_second_half_goes_to_every_other_bar() {
    // A beat-long stab on beat 3 of bar 2 in four bars: bars 1, 3, 4.
    let p = shape_plan(6.0, 7.0, 4.0, 16.0);
    assert!(p.every_bar);
    assert_eq!(p.stage1, [-4.0, 4.0, 8.0]);
    // On beat 2: as a note, by beats in its bar.
    let p = shape_plan(5.0, 6.0, 4.0, 16.0);
    assert!(!p.every_bar);
    assert_eq!(p.stage1, [1.0, 2.0]);
    // A long shape keeps its whole-bar rule.
    assert!(!shape_plan(2.0, 5.0, 4.0, 16.0).every_bar);
}
