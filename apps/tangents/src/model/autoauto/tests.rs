use super::*;

fn pick(c: &Capture, at: f64, unit: f64) -> Region {
    span_pick(c, at, at, unit)
}

/// A capture in 4/4 at song beat `origin`, playing or not, in an 8-bar song.
fn cap(origin: f64, playing: bool) -> Capture {
    Capture::new(1, [0.2, 0.0], origin, playing, 32.0, 4.0, 1.0)
}

#[test]
fn a_capture_keeps_values_against_beats_and_holds_its_ends() {
    let mut c = cap(0.0, false);
    assert!(c.push(0.0, [0.2, 0.0]));
    assert!(c.push(1.0, [0.6, 0.0]));
    assert!(c.push(0.5, [0.9, 0.0]), "earlier: ignored, still capturing");
    assert!(c.push(1.0, [0.8, 0.0]), "the same beat replaces");
    assert!(c.push(3.0, [1.7, 0.0]));
    assert_eq!(c.points, vec![(0.0, [0.2, 0.0]), (1.0, [0.8, 0.0]), (3.0, [1.0, 0.0])]);
    assert!((c.value_at(0, 0.5) - 0.5).abs() < 1e-6, "linear between");
    assert_eq!(c.value_at(0, -2.0), 0.2, "before: where it rested");
    assert_eq!(c.value_at(0, 9.0), 1.0, "after: the last");
    assert_eq!(c.span(), (0.0, 3.0), "stopped: from the bar line of the first movement");
    assert_eq!(c.end(), 3.0);
}

#[test]
fn an_xy_capture_keeps_two_traces() {
    let mut c = Capture::new(2, [0.1, 0.9], 0.0, false, 32.0, 4.0, 1.0);
    c.push(0.0, [0.1, 0.9]);
    c.push(2.0, [0.5, 0.1]);
    assert!((c.value_at(0, 1.0) - 0.3).abs() < 1e-6);
    assert!((c.value_at(1, 1.0) - 0.5).abs() < 1e-6);
    let l = as_loop(&c, Region { from: 0.0, to: 2.0, unit: 1.0 });
    assert_eq!(l.curves.len(), 2);
    assert_eq!(l.curves[1], vec![(0.0, 0.9), (1.0, 0.1)]);
}

#[test]
fn a_capture_stops_at_its_cap() {
    let mut c = cap(0.0, false);
    assert!(c.push(CAP_BARS * 4.0, [0.5, 0.0]));
    assert!(!c.full);
    assert!(!c.push(CAP_BARS * 4.0 + 0.25, [0.6, 0.0]));
    assert!(c.full);
    assert!(!c.push(CAP_BARS * 4.0 + 0.5, [0.7, 0.0]), "full: nothing more");
    assert_eq!(c.end(), CAP_BARS * 4.0);
}

#[test]
fn playing_the_song_counts_straight_through_its_loop() {
    let mut u = Unwrap::new(32.0);
    assert_eq!(u.beats(30.0), 30.0);
    assert_eq!(u.beats(31.5), 31.5);
    assert_eq!(u.beats(0.5), 32.5, "wrapped");
    assert_eq!(u.beats(2.0), 34.0);
    assert_eq!(u.beats(1.9), 33.9, "a small step back is no wrap");
    // Begun at song beat 6.5 (bar 2, beat 3 and a half): the lane starts at bar 2's line.
    let c = cap(6.5, true);
    assert_eq!(c.first_bar(), -2.5);
    assert_eq!(c.bar_number(-2.5), 2);
    assert_eq!(c.bar_number(21.5), 8);
    assert_eq!(c.bar_number(25.5), 1, "bar numbers wrap with the song");
}

#[test]
fn the_lane_rescales_to_its_width_and_thins_its_ticks() {
    assert_eq!(x_of(0.0, (0.0, 8.0), 200.0), 0.0);
    assert_eq!(x_of(4.0, (0.0, 8.0), 200.0), 100.0);
    assert_eq!(x_of(9.0, (0.0, 8.0), 200.0), 200.0, "clamped");
    assert_eq!(at_x(50.0, (0.0, 8.0), 200.0), 2.0);
    // 25 points a beat: every beat; 3 a beat: every 2nd; 0.5 a beat: every 8th.
    assert_eq!(thin_step(1.0, 25.0), 1);
    assert_eq!(thin_step(1.0, 3.0), 2);
    assert_eq!(thin_step(1.0, 0.5), 8);
    assert_eq!(thin_step(4.0, 0.5), 2, "bars thin later than beats");
    // Begun at song beat 2.5: beats where the song has them.
    let mut c = cap(2.5, true);
    c.push(0.0, [0.2, 0.0]);
    c.push(6.0, [0.4, 0.0]);
    let span = c.span();
    assert_eq!(span, (-2.5, 6.0));
    let beats = ticks(&c, 1.0, span, 340.0);
    assert_eq!(beats.first(), Some(&Tick { at: -2.5, n: 0 }));
    assert!(beats.iter().all(|t| ((t.at + 2.5) - (t.at + 2.5).round()).abs() < 1e-9));
    assert_eq!(beats.len(), 9);
    let bars = ticks(&c, 4.0, span, 340.0);
    assert_eq!(bars.iter().map(|t| t.n).collect::<Vec<_>>(), vec![0, 1, 2]);
    // A long capture in a narrow lane: no two ticks closer than the minimum.
    c.push(200.0, [0.4, 0.0]);
    let span = c.span();
    for w in ticks(&c, 1.0, span, 300.0).windows(2) {
        assert!(x_of(w[1].at, span, 300.0) - x_of(w[0].at, span, 300.0) >= MIN_TICK_PX - 1e-3);
    }
}

#[test]
fn picks_snap_to_beats_on_top_and_bars_at_the_bottom() {
    let mut c = cap(1.5, true);
    c.push(0.0, [0.2, 0.0]);
    c.push(10.0, [0.9, 0.0]);
    // A click: the beat it is in, on the song's beats.
    assert_eq!(pick(&c, 2.2, 1.0), Region { from: 1.5, to: 2.5, unit: 1.0 });
    // A drag: every beat it touches, either way round.
    assert_eq!(span_pick(&c, 4.9, 2.2, 1.0), Region { from: 1.5, to: 5.5, unit: 1.0 });
    // Bars: song bar lines are at capture beats -1.5, 2.5, 6.5, 10.5.
    assert_eq!(pick(&c, 3.0, 4.0), Region { from: 2.5, to: 6.5, unit: 4.0 });
    assert_eq!(span_pick(&c, -1.0, 7.0, 4.0), Region { from: -1.5, to: 10.5, unit: 4.0 });
    // Past the end: kept within the end rounded up.
    assert_eq!(pick(&c, 30.0, 4.0), Region { from: 6.5, to: 10.5, unit: 4.0 });
}

#[test]
fn handles_resize_and_the_body_shifts_within_the_capture() {
    let mut c = cap(0.0, false);
    c.push(0.0, [0.2, 0.0]);
    c.push(16.0, [0.9, 0.0]);
    let r = Region { from: 4.0, to: 8.0, unit: 1.0 };
    assert_eq!(moved(&c, r, Grip::Start, 2.3, false), Region { from: 2.0, ..r });
    assert_eq!(moved(&c, r, Grip::Start, 9.0, false), Region { from: 7.0, ..r }, "at least a beat");
    assert_eq!(moved(&c, r, Grip::End, 11.6, false), Region { to: 12.0, ..r });
    assert_eq!(moved(&c, r, Grip::End, 30.0, false), Region { to: 16.0, ..r }, "inside the capture");
    assert_eq!(moved(&c, r, Grip::Body, 2.4, false), Region { from: 6.0, to: 10.0, unit: 1.0 });
    assert_eq!(moved(&c, r, Grip::Body, -20.0, false), Region { from: 0.0, to: 4.0, unit: 1.0 });
    assert_eq!(moved(&c, r, Grip::Body, 20.0, false), Region { from: 12.0, to: 16.0, unit: 1.0 });
    // Free (alt): off the grid.
    let free = moved(&c, r, Grip::End, 6.3, true);
    assert!((free.to - 6.3).abs() < 1e-9);
    assert!((moved(&c, r, Grip::End, 4.0, true).beats() - MIN_FREE).abs() < 1e-9);
}

#[test]
fn a_region_loops_in_phase_with_the_song() {
    // Begun at song beat 5: a ramp over 2 beats from capture beat 1 (song beat 6).
    let mut c = cap(5.0, true);
    c.push(0.0, [0.0, 0.0]);
    c.push(1.0, [0.0, 0.0]);
    c.push(3.0, [1.0, 0.0]);
    let r = Region { from: 1.0, to: 3.0, unit: 1.0 };
    let l = as_loop(&c, r);
    assert_eq!(l.beats, 2.0);
    assert_eq!(l.at, 0.0, "song beat 6: on a cycle line of 2 beats");
    assert_eq!(l.curves[0], vec![(0.0, 0.0), (1.0, 1.0)]);
    assert!((loop_value(&c, r, 0, 0.5) - 0.25).abs() < 1e-6);
    assert!((loop_value(&c, r, 0, 2.5) - 0.25).abs() < 1e-6, "wrapped");
    assert!((loop_phase(&c, r, 9.0) - 1.0).abs() < 1e-9, "song beat 9: half way into a cycle");
    // An odd start: the cycle starts at song beat 7 mod 3 = 1.
    let l = as_loop(&c, Region { from: 2.0, to: 5.0, unit: 1.0 });
    assert_eq!((l.beats, l.at), (3.0, 1.0));
}

#[test]
fn a_stepped_value_snaps_to_whole_steps_with_hysteresis() {
    // Four steps: 0, 0.25, 0.5, 0.75, 1.
    assert_eq!(snap_step(0.3, 4, None), 0.25);
    assert_eq!(snap_step(0.4, 4, None), 0.5);
    assert_eq!(snap_step(0.62, 0, None), 0.62, "continuous: as it is");
    // On 0.25, a value just past the boundary (0.375) stays; well past it moves.
    assert_eq!(snap_step(0.39, 4, Some(0.25)), 0.25, "near the boundary: held");
    assert_eq!(snap_step(0.43, 4, Some(0.25)), 0.5, "past the hysteresis: the next step");
    // A switch (one step): resting near the middle does not flutter.
    assert_eq!(snap_step(0.52, 1, Some(0.0)), 0.0);
    assert_eq!(snap_step(0.48, 1, Some(1.0)), 1.0);
    assert_eq!(snap_step(0.6, 1, Some(0.0)), 1.0);
    assert_eq!(snap_step(f32::NAN, 4, None), 0.0);
}

#[test]
fn a_stepped_capture_keeps_whole_steps_and_holds_between_them() {
    let mut c = Capture::new(1, [0.3, 0.0], 0.0, false, 32.0, 4.0, 1.0).stepped(0, 2);
    assert_eq!(c.rest[0], 0.5, "its rest snapped");
    assert!(c.is_stepped(0) && !c.is_stepped(1));
    c.push(0.0, [0.5, 0.0]);
    c.push(1.0, [0.74, 0.0]);
    c.push(2.0, [1.0, 0.0]);
    c.push(3.0, [0.1, 0.0]);
    let vals: Vec<f32> = c.points.iter().map(|p| p.1[0]).collect();
    assert_eq!(vals, vec![0.5, 0.5, 1.0, 0.0], "whole steps; 0.74 near the boundary held at 0.5");
    assert_eq!(c.value_at(0, 1.9), 0.5, "stairs: no gliding between steps");
    assert_eq!(c.value_at(0, 2.5), 1.0);
    // Its loop: each step held up to the next, the risers upright.
    let l = as_loop(&c, Region { from: 0.0, to: 4.0, unit: 1.0 });
    let pts = &l.curves[0];
    assert_eq!(pts.first(), Some(&(0.0, 0.5)));
    assert_eq!(pts.last(), Some(&(1.0, 0.0)));
    for w in pts.windows(2) {
        assert!(w[1].0 >= w[0].0, "forward");
        assert!(w[0].1 == w[1].1 || w[1].0 - w[0].0 <= STAIR + 1e-12, "flat, or a riser: {w:?}");
    }
    for p in pts {
        assert!([0.0, 0.5, 1.0].contains(&p.1), "whole steps only: {p:?}");
    }
    // Played as a loop: whole steps all the way.
    for i in 0..40 {
        let v = loop_value(&c, Region { from: 0.0, to: 4.0, unit: 1.0 }, 0, f64::from(i) * 0.1);
        assert!([0.0, 0.5, 1.0].contains(&v));
    }
}
