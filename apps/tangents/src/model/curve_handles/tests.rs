use super::*;
use crate::model::shapes::smooth;

/// How far `p` is from the curve through `a`.
fn off(a: &[Anchor], p: (f32, f32)) -> f64 {
    let s = Shape::new(0, a.to_vec());
    let pts = s.flatten();
    pts.windows(2)
        .map(|w| f64::from(crate::model::shapes::dist_to_segment(p, (w[0].t as f32, w[0].d as f32), (w[1].t as f32, w[1].d as f32))))
        .fold(f64::INFINITY, f64::min)
}

fn near_all(a: &[Anchor], raw: &[(f32, f32)], tol: f64) {
    for p in raw {
        assert!(off(a, *p) <= tol, "{p:?} is {} off", off(a, *p));
    }
}

fn shape(pts: &[(f64, f64)]) -> Shape {
    let pts: Vec<Pt> = pts.iter().map(|p| Pt::new(p.0, p.1)).collect();
    Shape::new(0, through(&pts, &vec![false; pts.len()]))
}

fn value(s: &Shape, t: f64) -> f64 {
    crate::model::matrix::value_at(&crate::model::matrix::Strokes::new(std::slice::from_ref(s)), t).unwrap()
}

#[test]
fn a_wavy_stroke_gets_a_few_handles_at_its_ends_peaks_and_dips_and_stays_close() {
    // Two waves over 600 pixels, a hand's tremble on them.
    let raw: Vec<(f32, f32)> = (0..=300)
        .map(|k| (k as f32 * 2.0, 40.0 + 30.0 * (k as f32 / 300.0 * 4.0 * std::f32::consts::PI).sin() + 0.6 * (k as f32 * 1.7).sin()))
        .collect();
    let a = fit(&raw, 3.5);
    assert!((6..=12).contains(&a.len()), "{} handles", a.len());
    near_all(&a, &raw, 4.0);
    for x in [0.0, 75.0, 225.0, 375.0, 525.0, 600.0] {
        assert!(a.iter().any(|a| (a.at.t - x).abs() < 14.0), "one at {x}");
    }
    assert!(a.iter().any(is_smooth));
}

#[test]
fn a_straight_stroke_has_two_and_a_sharp_corner_one_of_its_own() {
    let line: Vec<(f32, f32)> = (0..100).map(|k| (k as f32 * 3.0, 10.0 + k as f32 * 0.5)).collect();
    assert_eq!(fit(&line, 3.5).len(), 2);
    // Up, then sharply down.
    let tent: Vec<(f32, f32)> = (0..=100).map(|k| (k as f32 * 2.0, if k <= 50 { k as f32 * 1.4 } else { 140.0 - k as f32 * 1.4 })).collect();
    let a = fit(&tent, 3.5);
    assert_eq!(a.len(), 3, "{a:?}");
    assert!((a[1].at.t - 100.0).abs() < 2.1 && !a[1].has_handles(), "sharp: {:?}", a[1]);
    near_all(&a, &tent, 1.0);
}

#[test]
fn drawn_back_over_itself_or_leftwards_it_is_a_function_of_time() {
    let left: Vec<(f32, f32)> = (0..=50).map(|k| (100.0 - k as f32 * 2.0, k as f32)).collect();
    let a = fit(&left, 3.5);
    assert_eq!((a[0].at, a.last().unwrap().at), (Pt::new(0.0, 50.0), Pt::new(100.0, 0.0)));
    // There at 10, back at 50: the way back is what stays.
    let mut both: Vec<(f32, f32)> = (0..=50).map(|k| (k as f32 * 2.0, 10.0)).collect();
    both.extend((0..=40).map(|k| (100.0 - k as f32 * 2.0, 50.0)));
    let a = fit(&both, 3.5);
    assert!(a.windows(2).all(|w| w[0].at.t <= w[1].at.t));
    assert!(off(&a, (60.0, 50.0)) < 3.6 && off(&a, (8.0, 10.0)) < 3.6);
    assert_eq!(fit(&[(3.0, 4.0)], 3.5).len(), 1);
}

#[test]
fn a_dragged_handle_pulls_its_neighbours_less_the_farther_they_are() {
    let s = shape(&[(0.0, 0.2), (0.2, 0.3), (0.3, 0.4), (0.4, 0.5), (0.9, 0.3), (1.0, 0.3)]);
    let out = dragged(&s, 2, Pt::new(0.02, 0.3), false, 0.25);
    let by: Vec<f64> = out.anchors.iter().zip(&s.anchors).map(|(a, b)| a.at.d - b.at.d).collect();
    assert!((by[2] - 0.3).abs() < 1e-9);
    assert!(by[1] > 0.05 && by[1] < 0.3 && by[3] > 0.05 && by[3] < 0.3, "{by:?}");
    assert!(by[0] == 0.0 && by[4] == 0.0 && out.anchors[5] == s.anchors[5], "past its reach nothing: {by:?}");
    assert!(out.anchors.windows(2).all(|w| w[0].at.t < w[1].at.t));
    // The one next to it comes along however far off it is.
    let two = Shape::new(0, vec![Anchor::corner(Pt::new(0.1, 0.5)), Anchor::corner(Pt::new(0.9, 0.5))]);
    let out = dragged(&two, 0, Pt::new(0.0, 0.4), false, 0.01);
    assert!(out.anchors[1].at.d > 0.55 && out.anchors[1].at.d < 0.9);
    // Dragged back to where it was: the stroke as it was.
    assert_eq!(dragged(&s, 2, Pt::new(0.0, 0.0), false, 0.25), s);
}

#[test]
fn alone_only_the_one_moves_and_never_past_another() {
    let s = shape(&[(0.0, 0.2), (0.2, 0.3), (0.3, 0.4), (0.4, 0.5), (0.9, 0.3), (1.0, 0.3)]);
    let out = dragged(&s, 2, Pt::new(0.02, 0.3), true, 0.25);
    for k in [0, 1, 3, 4, 5] {
        assert_eq!(out.anchors[k].at, s.anchors[k].at);
    }
    assert_eq!(out.anchors[5], s.anchors[5]);
    // The curve goes through it, and it is the peak.
    assert!((value(&out, 0.32) - 0.7).abs() < 1e-3);
    assert!((0..=100).all(|k| value(&out, f64::from(k) / 100.0) <= 0.7 + 1e-9));
    for alone in [true, false] {
        for by in [Pt::new(0.9, 0.0), Pt::new(-0.9, 2.0)] {
            let out = dragged(&s, 2, by, alone, 0.25);
            assert!(out.anchors.windows(2).all(|w| w[0].at.t <= w[1].at.t), "{by:?}: {:?}", out.anchors);
            assert!(out.anchors.iter().all(|a| (0.0..=1.0).contains(&a.at.t) && (0.0..=1.0).contains(&a.at.d)));
        }
    }
}

#[test]
fn an_old_strokes_far_handles_stay_to_the_bit_and_one_drawn_leftwards_drags_too() {
    let pts: Vec<Pt> = (0..=10).map(|k| Pt::new(f64::from(k) / 10.0, 0.5 + 0.2 * f64::from(k).sin())).collect();
    let s = Shape::new(0, smooth(&pts));
    let out = dragged(&s, 2, Pt::new(0.0, 0.1), false, 0.12);
    assert_eq!(out.anchors[6..], s.anchors[6..]);
    let back = s.reversed();
    let there = dragged(&back, 8, Pt::new(0.0, 0.1), false, 0.12);
    assert!((there.anchors[8].at.d - out.anchors[2].at.d).abs() < 1e-12 && there.anchors[0] == back.anchors[0]);
}

#[test]
fn a_handle_put_in_changes_nothing_and_taken_out_its_neighbours_meet() {
    let s = shape(&[(0.0, 0.2), (0.3, 0.8), (0.6, 0.1), (1.0, 0.5)]);
    let line = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.5)), Anchor::corner(Pt::new(1.0, 0.7))]);
    for (s, seg) in [(&s, 1), (&line, 0)] {
        let (more, k) = inserted(s, seg, 0.4);
        assert_eq!((more.anchors.len(), k), (s.anchors.len() + 1, seg + 1));
        for t in 0..=50 {
            let t = f64::from(t) / 50.0;
            assert!((value(&more, t) - value(s, t)).abs() < 2e-3, "at {t}");
        }
        assert!(is_smooth(&more.anchors[k]));
        let less = removed(&more, k).unwrap();
        assert_eq!(less.anchors.iter().map(|a| a.at).collect::<Vec<_>>(), s.anchors.iter().map(|a| a.at).collect::<Vec<_>>());
    }
    let less = removed(&s, 1).unwrap();
    assert!((0..=50).all(|k| value(&less, f64::from(k) / 50.0) < 0.6), "the peak is gone");
    assert!(removed(&line, 0).is_none(), "two stay");
}
