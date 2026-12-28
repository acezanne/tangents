use super::*;
use crate::model::physics::{self as phys, Settings};

fn poly(pts: &[(f64, f64)]) -> Shape {
    Shape::new(0, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
}

/// A zig-zag over eight beats, as `physics-shape` draws.
fn zigzag() -> Shape {
    poly(&[(0.0, 0.0), (1.0, 7.0), (1.5, 2.0), (2.5, 6.0), (3.0, 0.0), (5.0, 0.0), (5.5, 7.0), (7.0, 3.5)])
}

/// The solved path of `s` under `set`: its times (beats from the start) and values.
fn solved(s: &Shape, set: Settings) -> (Vec<f64>, Vec<f64>) {
    let p = set.physics();
    let (f, ys) = phys::ball_with(s, 0, |_| p).unwrap();
    let ts = (0..ys.len()).map(|k| f.time(k).min(f.t1) - f.t0).collect();
    (ts, ys.iter().map(|y| f64::from(*y)).collect())
}

/// The fit's largest distance from the path, as a share of the path's range; and its anchors.
fn fitted(ts: &[f64], ys: &[f64]) -> (f64, usize) {
    let c = fit(ts, ys);
    assert_eq!(c.first().unwrap().at.t, ts[0]);
    assert_eq!(c.last().unwrap().at.t, *ts.last().unwrap());
    let err = ts.iter().zip(ys).map(|(t, y)| (value_at(&c, *t) - y).abs()).fold(0.0, f64::max);
    let (lo, hi) = ys.iter().fold((f64::MAX, f64::MIN), |(lo, hi), y| (lo.min(*y), hi.max(*y)));
    (err / (hi - lo).max(FIT_FLOOR), c.len())
}

fn set(g: f32, i: f32, f: f32, a: f32) -> Settings {
    Settings { gravity: g, inertia: i, friction: f, attraction: a }
}

#[test]
fn the_fit_stays_within_a_hundredth_of_the_range_for_any_settings() {
    let cases = [
        ("swing", set(0.0, 0.5, 0.15, 1.0)),
        ("ringing", set(0.0, 0.35, 0.0, 1.0)),
        ("glide", set(0.0, 0.6, 1.0, 1.0)),
        ("sag", set(-0.5, 0.0, 0.5, 0.5)),
        ("heavy fall, many bounces", set(-1.0, 0.8, 0.0, 0.05)),
        ("extreme gravity up", set(1.0, 1.0, 0.2, 0.0)),
        ("free ball", set(0.0, 0.7, 0.3, 0.0)),
        ("defaults (no bounce)", Settings::default()),
    ];
    for (name, s) in cases {
        let (ts, ys) = solved(&zigzag(), s);
        let (err, n) = fitted(&ts, &ys);
        assert!(err <= 0.01, "{name}: strays {err}");
        assert!(n >= 2 && n < ys.len() / 4, "{name}: {n} anchors for {} samples", ys.len());
    }
}

#[test]
fn a_bounce_path_takes_about_one_anchor_an_arc() {
    // A ball dropped (no curve pulling it) bounces off the bottom edge, each arc lower.
    let ts: Vec<f64> = (0..=48 * 8).map(|k| k as f64 / 48.0).collect();
    let (mut y, mut v) = (1.0_f64, 0.0_f64);
    let mut ys = Vec::new();
    let mut bounces = 0;
    for _ in &ts {
        ys.push(y);
        v -= 9.0 / 48.0;
        y += v / 48.0;
        if y < 0.0 {
            y = -y;
            v = -v * 0.7;
            bounces += 1;
        }
    }
    let c = fit(&ts, &ys);
    let (err, n) = fitted(&ts, &ys);
    assert!(err <= 0.01, "strays {err}");
    // Each arc: a bounce and a top; a few more where an arc is long.
    assert!(n <= 2 * bounces + 6, "{n} anchors for {bounces} bounces");
    // The bounces are corners: their handles are not in line.
    let corners = c.iter().filter(|a| a.h_in.is_some() && a.h_out.is_some() && !is_smooth(a, 1.0, 1.0)).count();
    assert!(corners >= bounces.min(5), "{corners} corners for {bounces} bounces");
}

#[test]
fn a_smooth_swing_has_smooth_joints_and_few_anchors() {
    let ts: Vec<f64> = (0..=48 * 4).map(|k| k as f64 / 48.0).collect();
    let ys: Vec<f64> = ts.iter().map(|t| 0.5 + 0.4 * (std::f64::consts::TAU * t).cos() * (-0.3 * t).exp()).collect();
    let c = fit(&ts, &ys);
    let (err, n) = fitted(&ts, &ys);
    assert!(err <= 0.01, "strays {err}");
    // Eight half swings: nine turning points and the end.
    assert!(n <= 2 * 10, "{n} anchors");
    assert!(c[1..c.len() - 1].iter().all(|a| is_smooth(a, 1.0, 1.0)), "every inner joint smooth");
}

#[test]
fn a_flat_or_tiny_path_is_two_anchors_and_one_sample_one() {
    let ts: Vec<f64> = (0..20).map(|k| k as f64 / 48.0).collect();
    assert_eq!(fit(&ts, &[0.3; 20]).len(), 2);
    assert_eq!(fit(&ts[..1], &[0.3]).len(), 1);
    assert!(fit(&[], &[]).is_empty());
    let two = fit(&ts[..2], &[0.1, 0.2]);
    assert_eq!(two.len(), 2);
    assert!((value_at(&two, ts[1] / 2.0) - 0.15).abs() < 1e-6);
}

#[test]
fn the_frame_maps_both_ways_and_value_holds_its_ends() {
    let sp = Space { t0: 4.0, span: 2.0, lo: -2.0, extent: 8.0 };
    let c = vec![
        Anchor { at: Pt::new(0.0, 0.25), h_in: None, h_out: Some(Pt::new(0.2, 0.1)), note: None },
        Anchor { at: Pt::new(1.0, 0.75), h_in: Some(Pt::new(-0.3, 0.0)), h_out: None, note: None },
    ];
    let on = sp.on_canvas(&c);
    assert_eq!(on[0].at, Pt::new(4.0, 0.0));
    assert_eq!(on[1].at, Pt::new(6.0, 4.0));
    assert_eq!(on[0].h_out, Some(Pt::new(0.4, 0.8)));
    let back = sp.in_frame(&on);
    for (a, b) in back.iter().zip(&c) {
        assert!(a.at.sub(b.at).len() < 1e-12);
    }
    assert_eq!(value_at(&c, -1.0), 0.25);
    assert_eq!(value_at(&c, 2.0), 0.75);
}

fn three() -> Curve {
    vec![
        Anchor { at: Pt::new(0.0, 0.0), h_in: None, h_out: Some(Pt::new(0.1, 0.2)), note: None },
        Anchor { at: Pt::new(0.5, 1.0), h_in: Some(Pt::new(-0.1, 0.0)), h_out: Some(Pt::new(0.1, 0.0)), note: None },
        Anchor { at: Pt::new(1.0, 0.0), h_in: Some(Pt::new(-0.1, 0.2)), h_out: None, note: None },
    ]
}

#[test]
fn anchors_keep_their_order_and_ends_their_time() {
    let c = three();
    // Past its right neighbour: held short of it.
    let m = moved_anchor(&c, 1, Pt::new(1.4, 0.3));
    assert!(m[1].at.t < 1.0 && m[1].at.t >= 1.0 - MIN_GAP - 1e-12);
    assert_eq!(m[1].at.d, 0.3);
    // Its handles came along and are kept within its (now short) segments in time.
    assert!(m[1].h_out.unwrap().t <= m[2].at.t - m[1].at.t + 1e-12);
    assert!(m[2].h_in.unwrap().t >= -(m[2].at.t - m[1].at.t) - 1e-12);
    // An end moves in value only.
    let e = moved_anchor(&c, 0, Pt::new(0.3, 0.6));
    assert_eq!(e[0].at, Pt::new(0.0, 0.6));
    let e = moved_anchor(&c, 2, Pt::new(0.2, -0.4));
    assert_eq!(e[2].at, Pt::new(1.0, -0.4));
    // The curve is still a function of time everywhere.
    let pts = flatten(&m);
    assert!(pts.windows(2).all(|w| w[1].t >= w[0].t - 1e-9));
}

#[test]
fn a_smooth_joint_stays_smooth_alt_breaks_it_and_a_corner_stays_a_corner() {
    let c = three();
    assert!(is_smooth(&c[1], 1.0, 1.0));
    let b = bent(&c, 1, Side::Out, Pt::new(0.6, 1.1), false, 1.0, 1.0);
    assert!(is_smooth(&b[1], 1.0, 1.0), "mirrored");
    // Its other handle kept its own length.
    assert!((b[1].h_in.unwrap().len() - 0.1).abs() < 1e-9);
    assert!(b[1].h_out.unwrap().sub(Pt::new(0.1, 0.1)).len() < 1e-12);
    let alt = bent(&c, 1, Side::Out, Pt::new(0.6, 1.1), true, 1.0, 1.0);
    assert!(!is_smooth(&alt[1], 1.0, 1.0));
    assert_eq!(alt[1].h_in, c[1].h_in, "alt: the other handle stays");
    // A corner stays one under a plain drag.
    let again = bent(&alt, 1, Side::In, Pt::new(0.45, 0.9), false, 1.0, 1.0);
    assert_eq!(again[1].h_out, alt[1].h_out);
    // A handle pulled past its segment in time is shortened along itself.
    let far = bent(&c, 0, Side::Out, Pt::new(2.0, 1.0), false, 1.0, 1.0);
    let h = far[0].h_out.unwrap();
    assert!((h.t - 0.5).abs() < 1e-9 && (h.d - 0.25).abs() < 1e-9, "{h:?}");
    // An end has no outer handle to pull.
    assert_eq!(bent(&c, 0, Side::In, Pt::new(-0.2, 0.0), false, 1.0, 1.0), c);
}

#[test]
fn anchors_are_added_without_changing_the_curve_and_removed_but_not_the_ends() {
    let c = three();
    let more = inserted(&c, 0, 0.5);
    assert_eq!(more.len(), 4);
    for k in 0..=40 {
        let t = k as f64 / 40.0;
        assert!((value_at(&more, t) - value_at(&c, t)).abs() < 1e-6, "at {t}");
    }
    assert!(is_smooth(&more[1], 1.0, 1.0));
    assert_eq!(removed(&more, 1).map(|r| r.len()), Some(3));
    assert!(removed(&more, 0).is_none() && removed(&more, 3).is_none());
    assert!(removed(&c[..2], 1).is_none());
    // A straight segment split gets handles along it.
    let line = vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(1.0, 1.0))];
    let s = inserted(&line, 0, 0.5);
    assert!(s[1].has_handles() && (value_at(&s, 0.25) - 0.25).abs() < 1e-6);
}
