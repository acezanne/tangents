use super::*;
use crate::model::matrix::{Strokes, value_at};
use crate::model::shapes::Shape;
use crate::model::transform::{Affine, mirror_time, transformed};
use crate::model::wave::{Wave, WaveKind};

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() < tol
}

/// A sine over beats 0 … 8, centre 0, two up and down, four cycles.
fn sine() -> Shape {
    Shape::of_wave(0, Wave::in_box(WaveKind::Sine, Pt::new(0.0, -2.0), Pt::new(8.0, 2.0), 4.0, 1))
}

fn read(s: &Shape, t: f64) -> f64 {
    value_at(&Strokes::new(std::slice::from_ref(s)), t).unwrap()
}

#[test]
fn the_bilinear_map_takes_the_box_to_the_quad() {
    let q = [Pt::new(0.0, 0.0), Pt::new(4.0, 1.0), Pt::new(5.0, 3.0), Pt::new(-1.0, 2.0)];
    let e = Envelope { quad: q, ..Envelope::new([0.0, 2.0, 0.0, 1.0], Vec::new()) };
    for (p, want) in [(Pt::new(0.0, 0.0), q[0]), (Pt::new(2.0, 0.0), q[1]), (Pt::new(2.0, 1.0), q[2]), (Pt::new(0.0, 1.0), q[3])] {
        assert_eq!(e.map(p), want);
    }
    let mid = e.map(Pt::new(1.0, 0.5));
    assert!(near(mid.t, 2.0, 1e-12) && near(mid.d, 1.5, 1e-12), "the middle to the corners' mean: {mid:?}");
    assert!(Envelope::new([0.0, 2.0, 0.0, 1.0], Vec::new()).is_identity());
}

#[test]
fn a_taper_fades_a_sine_linearly() {
    let s = sine();
    let e = s.envelope().unwrap();
    // cmd alt on the top right corner, dragged down to the centre line: the bottom right comes
    // up to meet it.
    let q = clamped(&e.quad, 8.0, 2, Pt::new(0.0, -2.0), Distort::Taper);
    assert_eq!(q[1], Pt::new(8.0, 0.0));
    assert_eq!(q[2], Pt::new(8.0, 0.0));
    let faded = s.distorted(q).unwrap();
    assert!(faded.wave.is_some() && faded.env.is_some(), "still a wave, now in an envelope");
    // Peaks at 0.5, 2.5, 4.5, 6.5: the amplitude falls as 1 - t/8.
    for t in [0.5, 2.5, 4.5, 6.5] {
        let want = 2.0 * (1.0 - t / 8.0);
        assert!(near(read(&faded, t), want, 0.03), "at {t}: {} vs {want}", read(&faded, t));
    }
    assert!(near(read(&faded, 7.99), 0.0, 0.03));
    // Its frequency changes inside the envelope; the fade stays.
    let w = faded.wave.unwrap();
    let faster = faded.with_wave(w.with_period(1.0));
    assert_eq!(faster.env, faded.env);
    assert!(near(read(&faster, 0.25), 2.0 * (1.0 - 0.25 / 8.0), 0.03), "a peak a quarter beat in");
    // Reset: the plain sine again.
    let back = faded.reset();
    assert!(back.env.is_none() && back.anchors == s.anchors);
}

#[test]
fn a_skew_and_a_free_corner_move_a_hand_drawn_shape() {
    let line = Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(4.0, 4.0))]);
    let e = line.envelope().unwrap();
    // The top right corner up two: the end of the line goes with it.
    let up = line.distorted(clamped(&e.quad, 4.0, 2, Pt::new(0.0, 2.0), Distort::Free)).unwrap();
    assert_eq!(up.anchors.last().unwrap().at, Pt::new(4.0, 6.0));
    assert_eq!(up.env.as_ref().unwrap().base, line.anchors, "the drawing kept");
    assert!(up.anchors.len() > 2, "cut finer so it bends with the quad");
    // A skew (an affine map) of a distorted shape moves its corners.
    let skewed = transformed(&up, &Affine::skew_y(0.5, 0.0));
    let q = skewed.quad().unwrap();
    assert!(near(q[1].d, 2.0, 1e-9) && near(q[2].d, 8.0, 1e-9), "{q:?}");
    assert_eq!(skewed.env.as_ref().unwrap().base, line.anchors);
    // Undistorted again: the line as drawn.
    assert_eq!(up.reset().anchors, line.anchors);
}

#[test]
fn time_never_folds_back() {
    let s = sine();
    let e = s.envelope().unwrap();
    // The bottom right corner dragged far left, past the left side: held where the bottom edge
    // is at its narrowest.
    let q = clamped(&e.quad, 8.0, 1, Pt::new(-20.0, 1.0), Distort::Free);
    assert!(near(q[1].t - q[0].t, 8.0 * MIN_WIDTH, 1e-6) && near(q[1].d, -1.0, 1e-12), "{q:?}");
    assert!(distorted(&e.quad, 8.0, 1, Pt::new(-20.0, 0.0), Distort::Free).is_none());
    let bent = s.distorted(q).unwrap();
    let pts = bent.flatten();
    // Along each level of the drawing, time runs forward: check the mapped bottom and top edges.
    let env = bent.env.unwrap();
    for v in [0.0, 0.5, 1.0] {
        let row: Vec<f64> = (0..=20).map(|i| bilinear(&env.quad, f64::from(i) / 20.0, v).t).collect();
        assert!(row.windows(2).all(|w| w[1] > w[0]));
    }
    assert!(!pts.is_empty());
    // Turned round in time: a plain shape.
    assert!(mirror_time(std::slice::from_ref(&s.distorted(clamped(&e.quad, 8.0, 2, Pt::new(0.0, -2.0), Distort::Taper)).unwrap()))[0].env.is_none());
}

#[test]
fn a_distorted_shape_moves_round_trips_and_reads_as_drawn() {
    let s = sine();
    let e = s.envelope().unwrap();
    let faded = s.distorted(clamped(&e.quad, 8.0, 2, Pt::new(0.0, -2.0), Distort::Taper)).unwrap();
    let moved = faded.shifted(4.0, 1.0);
    assert!(near(read(&moved, 4.5), 1.0 + 2.0 * (1.0 - 0.5 / 8.0), 0.03), "moved with its fade");
    assert_eq!(moved.quad().unwrap()[0], Pt::new(4.0, -1.0));
    let text = serde_json::to_string(&faded).unwrap();
    assert_eq!(serde_json::from_str::<Shape>(&text).unwrap(), faded);
    let hand = Shape::new(1, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(2.0, 2.0))]);
    let he = hand.envelope().unwrap();
    let bent = hand.distorted(clamped(&he.quad, 2.0, 3, Pt::new(0.0, 1.0), Distort::Free)).unwrap();
    assert_eq!(serde_json::from_str::<Shape>(&serde_json::to_string(&bent).unwrap()).unwrap(), bent);
    // The notes render from the distorted points.
    use crate::model::render::{ScaleMap, render};
    let notes = |s: &Shape| render(std::slice::from_ref(s), &ScaleMap::new(0, "major"), crate::model::grid::Grid::default().steps_in(3840), 64 * 960);
    assert_ne!(notes(&faded), notes(&s), "a faded sine renders other notes");
}
