use super::*;
use crate::model::render::{ScaleMap, render};
use crate::model::shapes::Anchor;

const Q: i64 = 960;

/// A stroke `n` points along a line from `(x0, y0)` by `(dx, dy)` each, `dt` seconds apart.
fn timed(n: usize, (x0, y0): (f32, f32), (dx, dy): (f32, f32), dt: f32) -> (Vec<(f32, f32)>, Vec<f32>) {
    let pts = (0..n).map(|i| (x0 + dx * i as f32, y0 + dy * i as f32)).collect();
    let times = (0..n).map(|i| dt * i as f32).collect();
    (pts, times)
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len() as f32
}

#[test]
fn quick_is_thin_slow_is_thick_and_a_steady_neutral_pace_is_neutral() {
    // 4 points every 10 ms: 400 points a second, the neutral speed.
    let (p, t) = timed(80, (0.0, 0.0), (4.0, 0.0), 0.01);
    let neutral = speed_profile(&p, &t);
    assert!(neutral.iter().all(|v| v.abs() < 0.02), "{neutral:?}");
    // Four times as quick, a quarter as quick: even, thin; even, thick.
    let (p, t) = timed(80, (0.0, 0.0), (16.0, 0.0), 0.01);
    let quick = speed_profile(&p, &t);
    let (p, t) = timed(80, (0.0, 0.0), (1.0, 0.0), 0.01);
    let slow = speed_profile(&p, &t);
    assert!(quick.iter().all(|v| (*v - quick[0]).abs() < 0.02) && quick[0] < -0.7, "{quick:?}");
    assert!(slow.iter().all(|v| (*v - slow[0]).abs() < 0.02) && slow[0] > 0.7, "{slow:?}");
    assert!((speed_thickness(NEUTRAL_SPEED)).abs() < 1e-6 && speed_thickness(1e6) >= -1.0 && speed_thickness(0.0) <= 1.0);
}

#[test]
fn a_stroke_slowing_down_grows_thicker_along_it_without_jitter_showing() {
    // Quick for the first half, slow for the second; the event times jittered by 3 ms.
    let mut pts = Vec::new();
    let mut times = Vec::new();
    let (mut x, mut t) = (0.0_f32, 0.0_f32);
    for i in 0..120 {
        pts.push((x, 0.0));
        times.push(t + if i % 2 == 0 { 0.003 } else { 0.0 });
        x += if i < 60 { 12.0 } else { 2.0 };
        t += 0.01;
    }
    let prof = speed_profile(&pts, &times);
    // The slow half is a sixth of the length: the profile goes by length.
    let (head, tail) = (&prof[..prof.len() / 2], &prof[prof.len() - 6..]);
    assert!(mean(head) < -0.4 && mean(tail) > 0.2, "{prof:?}");
    // Not ragged: neighbours close in the even stretches.
    assert!(head[2..head.len() - 4].windows(2).all(|w| (w[0] - w[1]).abs() < 0.1), "{head:?}");
    // No times (or all at once): even.
    assert!(speed_profile(&pts, &[]).iter().all(|v| *v == 0.0));
    assert!(prof.len() <= 64 && prof.len() >= 2);
}

/// A straight shape from `a` to `b` (canvas space) with a neutral profile and a nib.
fn nibbed(a: Pt, b: Pt, nib: Option<f32>) -> Shape {
    let ink = Ink { speed: vec![0.0; 8], amount: 1.0, nib, aspect: 1.0, target: Target::Length };
    Shape { ink: Some(Box::new(ink)), ..Shape::new(0, vec![Anchor::corner(a), Anchor::corner(b)]) }
}

#[test]
fn a_flat_nib_draws_thin_along_its_edge_and_thick_across_it() {
    let flat = (Pt::new(0.0, 0.0), Pt::new(4.0, 0.0));
    let up = (Pt::new(0.0, 0.0), Pt::new(0.0, 4.0));
    let m = |s: &Shape| mean(&along(s).expect("shows"));
    assert!(m(&nibbed(flat.0, flat.1, Some(0.0))) < -0.7, "along a level nib: a hairline");
    assert!(m(&nibbed(flat.0, flat.1, Some(90.0))) > 0.7, "across an upright nib: thick");
    assert!(m(&nibbed(up.0, up.1, Some(0.0))) > 0.7);
    assert!(m(&nibbed(up.0, up.1, Some(90.0))) < -0.7);
    // Round: the speed alone (here neutral), whichever way.
    assert!(m(&nibbed(flat.0, flat.1, None)).abs() < 1e-6 && m(&nibbed(up.0, up.1, None)).abs() < 1e-6);
    // The direction is the stroke's own space: a degree `aspect` beats wide.
    let mut s = nibbed(Pt::new(0.0, 0.0), Pt::new(1.0, 10.0), Some(45.0));
    s.ink.as_mut().unwrap().aspect = 0.1;
    assert!(m(&s) < -0.7, "on screen it went at 45°, along the nib");
}

#[test]
fn turning_or_mirroring_a_shape_turns_its_nib_and_reversing_reverses_the_profile() {
    let ink = Ink { speed: vec![-1.0, 0.0, 1.0], amount: 0.5, nib: Some(30.0), aspect: 0.5, target: Target::Length };
    // A quarter turn in the ink's space (time and degrees at `aspect`).
    let turn = Affine { a: 0.0, b: 1.0 / 0.5, c: -0.5, d: 0.0, e: 0.0, f: 0.0 };
    assert_eq!(ink.mapped(&turn).nib, Some(120.0));
    let mirror = Affine { a: -1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    assert_eq!(ink.mapped(&mirror).nib, Some(150.0));
    let stretch = Affine { a: 3.0, b: 0.0, c: 0.0, d: 1.0, e: 2.0, f: 0.0 };
    assert_eq!(ink.mapped(&stretch).speed, ink.speed, "the profile goes by shares of the length");
    assert_eq!(ink.reversed().speed, vec![1.0, 0.0, -1.0]);
    assert_eq!(Ink { nib: None, ..ink.clone() }.mapped(&turn).nib, None, "round stays round");
}

/// A level line across two beats with a step up in the middle: eight sixteenths' worth of cells
/// on a grid of eighths, so four notes of two pitches.
fn steps(speed: f32, amount: f32) -> Shape {
    let pts = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (2.0, 1.0)];
    let anchors = pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect();
    let ink = Ink { speed: vec![speed; 16], amount, nib: None, aspect: 1.0, target: Target::Length };
    Shape { ink: Some(Box::new(ink)), ..Shape::new(0, anchors) }
}

fn notes(s: &Shape) -> Vec<NoteKey> {
    let eighths = crate::model::grid::Steps::per_cycle(8);
    let keys: Vec<NoteKey> = render(std::slice::from_ref(s), &ScaleMap::new(0, "major"), eighths, 16 * Q).into_iter().map(|r| r.key).collect();
    express(s, &keys, 16 * Q)
}

#[test]
fn at_amount_zero_the_notes_are_as_without_ink() {
    let plain = Shape { ink: None, ..steps(1.0, 1.0) };
    let before = notes(&plain);
    assert_eq!(before.len(), 2, "{before:?}");
    for speed in [-1.0, 0.0, 1.0] {
        assert_eq!(notes(&steps(speed, 0.0)), before);
    }
    assert_eq!(notes(&steps(0.0, 1.0)), before, "neutral: as before");
}

#[test]
fn thin_strokes_play_shorter_notes_with_gaps_and_thick_ones_overlap() {
    let plain = notes(&Shape { ink: None, ..steps(0.0, 1.0) });
    let thin = notes(&steps(-1.0, 1.0));
    let thick = notes(&steps(1.0, 1.0));
    for ((p, a), b) in plain.iter().zip(&thin).zip(&thick) {
        assert_eq!((p.start, p.pitch), (a.start, a.pitch));
        assert_eq!(a.length, (p.length as f64 * SHORTEST).round() as i64, "thin: a third or so");
        assert_eq!(b.length, (p.length as f64 * LONGEST).round() as i64, "thick: three quarters more");
    }
    assert!(thin[0].end() < thin[1].start, "a gap: the legato broken");
    assert!(thick[0].end() > thick[1].start, "overlapping the next");
    // Half the amount: half the way.
    let half = notes(&steps(-1.0, 0.5));
    assert!(half[0].length < plain[0].length && half[0].length > thin[0].length);
}

#[test]
fn a_long_note_never_runs_past_the_next_on_its_pitch_or_the_end() {
    let s = steps(1.0, 1.0);
    let same = [NoteKey { pitch: 60, start: 0, length: Q }, NoteKey { pitch: 60, start: 3 * Q / 2, length: Q }];
    let out = express(&s, &same, 16 * Q);
    assert_eq!(out[0].end(), 3 * Q / 2, "up to the next one on its pitch");
    let out = express(&s, &[NoteKey { pitch: 60, start: Q, length: Q }], 3 * Q / 2);
    assert_eq!(out[0].end(), 3 * Q / 2, "up to the end");
}

#[test]
fn shapes_without_ink_keep_their_json_and_ink_round_trips() {
    let old = r#"{"inst":0,"anchors":[{"at":{"t":0.0,"d":0.0}},{"at":{"t":1.0,"d":2.0}}]}"#;
    let s: Shape = serde_json::from_str(old).unwrap();
    assert!(s.ink.is_none());
    assert_eq!(serde_json::to_string(&s).unwrap(), old, "saved as it was");
    let inked = Shape { ink: Some(Box::new(Ink { nib: Some(45.0), ..steps(0.3, 0.8).ink.as_deref().unwrap().clone() })), ..s };
    let text = serde_json::to_string(&inked).unwrap();
    assert!(!text.contains("target"), "the default target is not written");
    assert_eq!(serde_json::from_str::<Shape>(&text).unwrap(), inked);
}

/// A stroke that goes round the arrangement's end has its ink on both sides of it, and a note
/// held across the end is as long, both sides together, as where the stroke lies inside.
#[test]
fn ink_reaches_past_the_end_of_a_stroke_that_goes_round() {
    let total = 4 * Q;
    let grid = crate::model::grid::Steps::per_cycle(crate::model::grid::CYCLE / (Q / 4));
    let ink = Ink { speed: vec![-0.9, -0.6, -0.8, -0.5], amount: 1.0, nib: None, aspect: 1.0, target: Target::Length };
    let at = |t: f64| {
        let pts = [(0.0, 0.0), (1.0, 0.0), (1.0, 2.0), (1.75, 2.0)];
        Shape { ink: Some(Box::new(ink.clone())), ..Shape::new(0, pts.iter().map(|&(x, d)| Anchor::corner(Pt::new(x + t, d))).collect()) }
    };
    let play = |s: &Shape| {
        let keys: Vec<NoteKey> = render(std::slice::from_ref(s), &ScaleMap::new(0, "major"), grid, total).into_iter().map(|r| r.key).collect();
        express(s, &keys, total)
    };
    let inside = play(&at(0.0));
    let round = |t: f64| play(&Shape { wrap: true, ..at(t) });
    let sum = |v: &[NoteKey], pitch: u8| v.iter().filter(|n| n.pitch == pitch).map(|n| n.length).sum::<i64>();
    // The end between the two notes, in the first near its start, and past what the ink leaves.
    for t in [3.0, 3.75, 3.25] {
        let v = round(t);
        assert!(inside.iter().all(|n| sum(&v, n.pitch) == n.length), "{t}: {inside:?} {v:?}");
    }
    assert_eq!(round(3.75).len(), 2 + usize::from(sum(&inside, 48) > Q / 4));
}
