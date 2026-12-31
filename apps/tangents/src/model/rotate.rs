//! "make this the 1": the arrangement turned round so that a place in it becomes its start (see
//! `app::the_one`). The arithmetic, pure: places, notes, canvas shapes, automation lanes and the
//! matrix's curves, each turned within its own loop.
//!
//! Turning by `off` maps a place `t` of a loop `len` long to `(t - off) mod len`: what sounded
//! at `off` sounds at 0, what sounded before it comes at the end.

use crate::model::shapes::{Anchor, Pt, Shape};

/// Place `t` of a loop `len` long, turned by `off`.
pub fn turned(t: i64, off: i64, len: i64) -> i64 {
    (t - off).rem_euclid(len.max(1))
}

/// A note `(start, length)` of a loop `len` long, turned by `off`: one piece, or, where it
/// crossed the cut (it began before `off` and ended after it), two with `split` (the first from
/// its new start to the loop's end, the second from 0 for what is left: struck again there,
/// since nothing reaches past the loop's end) and one cut at the end without (a drum hit).
pub fn turned_note(start: i64, length: i64, off: i64, len: i64, split: bool) -> Vec<(i64, i64)> {
    let len = len.max(1);
    let s = turned(start, off, len);
    let length = length.max(1);
    if s + length <= len {
        return vec![(s, length)];
    }
    let head = (s, len - s);
    let rest = (s + length - len).min(s);
    if split && rest > 0 { vec![head, (0, rest)] } else { vec![head] }
}

/// A note put in by hand or played (`start`, `length`), turned by `off` as [`turned_note`] turns
/// it, but for one struck less than `early` ticks before the new start and held into it: played
/// for the beat, a hair ahead of it. That one starts on it, whole, rather than as a blip at the
/// end and a second strike.
pub fn turned_hand(start: i64, length: i64, off: i64, len: i64, early: i64) -> Vec<(i64, i64)> {
    let ahead = off - start;
    if ahead > 0 && ahead < early && length > ahead { vec![(0, length - ahead)] } else { turned_note(start, length, off, len, true) }
}

/// Canvas shapes (beats; the arrangement `len` beats long) turned by `off` beats. A shape plays
/// only inside the arrangement, so each is moved whole: a shape after the cut by `-off`, one
/// before it by `len - off`. One across it that is drawn by hand and lies inside the
/// arrangement stays one shape that goes round the end (`Shape::wrap`), as does one that goes
/// round already; any other across it is moved both ways (itself, then a copy at the end of
/// the list): each copy plays its own side of the cut, and the part of it standing out past the
/// arrangement's start or end is silent, as it was. `span` is a shape's time span as it plays
/// (its transform applied). The copies keep everything of the shape (the app gives them ids).
pub fn turned_shapes(shapes: &[Shape], off: f64, len: f64, span: impl Fn(&Shape) -> Option<(f64, f64)>) -> Vec<Shape> {
    const EPS: f64 = 1e-9;
    let mut out = Vec::with_capacity(shapes.len());
    let mut copies = Vec::new();
    for s in shapes {
        let Some((t0, t1)) = span(s) else {
            out.push(s.clone());
            continue;
        };
        // A shape that goes round, or one drawn by hand across the cut: the one shape, going
        // round where it then crosses the end (see `model::wrap`).
        if s.wrap || (crate::model::wrap::goes_round(s) && t0 < off - EPS && t1 > off + EPS && t0 >= -EPS && t1 <= len + EPS) {
            out.push(crate::model::wrap::round(&s.shifted(-off, 0.0), (t0 - off, t1 - off), len));
            continue;
        }
        let after = t1 > off + EPS;
        let before = t0 < off - EPS;
        match (before, after) {
            (true, true) => {
                out.push(s.shifted(-off, 0.0));
                // (The other side of the cut, not a copy of it: linked to nothing.)
                copies.push(Shape { link: 0, ..s.shifted(len - off, 0.0) });
            }
            (true, false) => out.push(s.shifted(len - off, 0.0)),
            _ => out.push(s.shifted(-off, 0.0)),
        }
    }
    out.extend(copies);
    out
}

/// A lane's value at `at` from its points (time order): the first value before the first point,
/// the last after the last, a ramp between (a step with `step`, as mute lanes do).
pub fn lane_value(points: &[(i64, f32)], at: i64, step: bool) -> f32 {
    let i = points.partition_point(|p| p.0 <= at);
    match (i.checked_sub(1).and_then(|j| points.get(j)), points.get(i)) {
        (Some(a), Some(b)) if b.0 > a.0 && !step => a.1 + (b.1 - a.1) * ((at - a.0) as f64 / (b.0 - a.0) as f64) as f32,
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => 0.0,
    }
}

/// An automation lane's points (samples, in time order) over a loop `len` long, turned by
/// `off`: the same values at every place of the turned loop (to the sample: a ramp across the
/// cut is held by a point on each side of it, and the loop's own wrap by a point just before
/// the new place of the old start, and one on it).
pub fn turned_lane(points: &[(i64, f32)], off: i64, len: i64, step: bool) -> Vec<(i64, f32)> {
    if points.len() < 2 || off <= 0 || off >= len {
        // One point holds one value everywhere.
        return points.to_vec();
    }
    let v = |at: i64| lane_value(points, at, step);
    let seam = len - off;
    let mut out: std::collections::BTreeMap<i64, f32> = std::collections::BTreeMap::new();
    out.insert(0, v(off));
    for &(at, value) in points.iter().filter(|p| p.0 > off && p.0 < len) {
        out.insert(at - off, value);
    }
    // The end of the old loop, held up to the seam, then the old start.
    if seam >= 2 {
        out.insert(seam - 1, v(len - 1));
    }
    out.insert(seam, v(0));
    for &(at, value) in points.iter().filter(|p| p.0 > 0 && p.0 < off) {
        out.insert(at + seam, value);
    }
    // Up to the loop's end: the value just before the cut (a ramp across it goes on to here).
    if len - 1 > seam {
        out.insert(len - 1, v(off - 1));
    }
    out.into_iter().collect()
}

/// A matrix curve's strokes (`t` 0…1 over one cycle) turned by `phase` of a cycle (0…1): what
/// it sent at `phase` it sends at 0. A curve holds its value where no stroke is (see
/// `matrix::value_at`), and those holds would change with the strokes' order in time; so the
/// gaps are drawn in first as flat strokes at the value they held, then each stroke moved by
/// `-phase` and copied `1 - phase` on (each copy covering its own side of the cut; later strokes
/// win where they overlap, as before).
pub fn turned_curve(strokes: &[Shape], phase: f64) -> Vec<Shape> {
    let phase = phase.rem_euclid(1.0);
    if strokes.is_empty() || phase < 1e-12 || 1.0 - phase < 1e-12 {
        return strokes.to_vec();
    }
    let lines = crate::model::matrix::Strokes::new(strokes);
    let mut spans: Vec<(f64, f64)> = strokes.iter().filter_map(Shape::bounds).map(|b| (b.0, b.1)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut at = 0.0f64;
    for (lo, hi) in spans {
        if lo > at + 1e-12 {
            gaps.push((at, lo.min(1.0)));
        }
        at = at.max(hi);
        if at >= 1.0 {
            break;
        }
    }
    if at < 1.0 - 1e-12 {
        gaps.push((at, 1.0));
    }
    let model = &strokes[0];
    let flat = |a: f64, b: f64, d: f64| Shape {
        anchors: vec![Anchor::corner(Pt::new(a, d)), Anchor::corner(Pt::new(b, d))],
        wave: None,
        env: None,
        tidy: None,
        ink: None,
        block: None,
        tangents: Vec::new(),
        group: Vec::new(),
        id: 0,
        xf: Default::default(),
        ..model.clone()
    };
    let mut all: Vec<Shape> = gaps
        .into_iter()
        .filter(|(a, b)| b > a)
        .filter_map(|(a, b)| crate::model::matrix::value_at(&lines, (a + b) / 2.0).map(|d| flat(a, b, d)))
        .collect();
    all.extend(strokes.iter().cloned());
    let mut out = Vec::with_capacity(all.len() * 2);
    for s in &all {
        out.push(s.shifted(-phase, 0.0));
        out.push(s.shifted(1.0 - phase, 0.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{lane_value, turned, turned_curve, turned_hand, turned_lane, turned_note, turned_shapes};
    use crate::model::matrix::curve_signal;
    use crate::model::shapes::{Anchor, Pt, Shape};

    fn line(pts: &[(f64, f64)]) -> Shape {
        Shape::new(0, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
    }

    #[test]
    fn places_turn_round_the_loop() {
        assert_eq!(turned(5, 5, 16), 0);
        assert_eq!(turned(4, 5, 16), 15);
        assert_eq!(turned(15, 5, 16), 10);
        assert_eq!(turned(0, 5, 16), 11);
    }

    #[test]
    fn a_note_struck_a_hair_before_the_new_start_lands_on_it_whole() {
        assert_eq!(turned_hand(958, 250, 960, 3840, 60), vec![(0, 248)]);
        // Well before it, or let go before it: turned as any note.
        for (start, length) in [(720, 480), (900, 480), (950, 8), (960, 250)] {
            assert_eq!(turned_hand(start, length, 960, 3840, 60), turned_note(start, length, 960, 3840, true));
        }
    }

    #[test]
    fn a_note_across_the_cut_splits_a_hit_is_cut() {
        assert_eq!(turned_note(6, 2, 4, 16, true), vec![(2, 2)]);
        assert_eq!(turned_note(1, 2, 4, 16, true), vec![(13, 2)]);
        assert_eq!(turned_note(3, 3, 4, 16, true), vec![(15, 1), (0, 2)]);
        assert_eq!(turned_note(3, 3, 4, 16, false), vec![(15, 1)]);
        // Ending on the cut: one piece, up to the end.
        assert_eq!(turned_note(2, 2, 4, 16, true), vec![(14, 2)]);
    }

    #[test]
    fn shapes_move_whole_and_one_across_the_cut_is_copied() {
        let span = |s: &Shape| s.bounds().map(|b| (b.0, b.1));
        let a = line(&[(0.0, 0.0), (1.0, 1.0)]);
        let b = line(&[(2.0, 0.0), (3.0, 1.0)]);
        let c = line(&[(0.5, 2.0), (3.5, 2.0)]);
        let got = turned_shapes(&[a.clone(), b.clone(), c.clone()], 2.0, 4.0, span);
        let round = Shape { wrap: true, ..c.shifted(2.0, 0.0) };
        assert_eq!(got, vec![a.shifted(2.0, 0.0), b.shifted(-2.0, 0.0), round.clone()], "the one across the cut goes round");
        // Turned back, it lies inside again; a wave across the cut is kept twice, as before.
        assert_eq!(turned_shapes(&[round], 2.0, 4.0, |s: &Shape| s.bounds().map(|b| (b.0, b.1))), vec![c.clone()]);
        let m = Shape { mod_curve: true, ..c.clone() };
        assert_eq!(turned_shapes(std::slice::from_ref(&m), 2.0, 4.0, span), vec![m.shifted(-2.0, 0.0), m.shifted(2.0, 0.0)]);
    }

    #[test]
    fn a_lane_turned_has_the_same_value_everywhere() {
        let len = 4000;
        let pts = vec![(500, 0.2), (1500, 0.9), (3000, 0.4)];
        for off in [250, 1000, 1500, 3500] {
            for step in [false, true] {
                let got = turned_lane(&pts, off, len, step);
                for t in 0..len {
                    let want = lane_value(&pts, (t + off) % len, step);
                    let have = lane_value(&got, t, step);
                    // The one sample of ramp between the old end and the old start (a jump).
                    if t == len - off - 1 {
                        continue;
                    }
                    assert!((want - have).abs() < 1e-4, "off {off} step {step} at {t}: {want} {have}");
                }
            }
        }
    }

    #[test]
    fn a_curve_turned_sends_the_same_turned() {
        let strokes = vec![line(&[(0.1, 0.2), (0.4, 0.9)]), line(&[(0.6, 0.5), (0.8, 0.1)])];
        let n = 512;
        let one = curve_signal(&strokes, n);
        for k in [64usize, 128, 256, 448] {
            let got = curve_signal(&turned_curve(&strokes, k as f64 / n as f64), n);
            let bad = (0..n).filter(|&i| (got[i] - one[(i + k) % n]).abs() > 1e-3).count();
            assert!(bad <= 2, "phase {k}: {bad} points differ");
        }
    }
}
