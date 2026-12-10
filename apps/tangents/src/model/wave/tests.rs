use super::*;
use crate::model::matrix::{Strokes, value_at as stroke_value};
use crate::model::shapes::Shape;

fn wave(kind: WaveKind, cycles: f64) -> Wave {
    // Four beats from beat 2, centre degree 5, two degrees up and down.
    Wave::in_box(kind, Pt::new(2.0, 3.0), Pt::new(6.0, 7.0), cycles, 7)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn each_kind_starts_where_it_naturally_does_and_keeps_to_its_box() {
    let start = |k| wave(k, 1.0).value_at(2.0);
    assert!(near(start(WaveKind::Sine), 5.0), "sine: the centre");
    assert!(wave(WaveKind::Sine, 1.0).value_at(3.0) > 6.99, "rising to the top a quarter in");
    assert!(near(start(WaveKind::Cosine), 7.0), "cosine: the top");
    assert!(near(start(WaveKind::Triangle), 3.0) && near(wave(WaveKind::Triangle, 1.0).value_at(4.0), 7.0), "triangle: bottom, top half way");
    assert!(near(start(WaveKind::InvTriangle), 7.0));
    assert!(near(start(WaveKind::Saw), 3.0) && near(wave(WaveKind::Saw, 1.0).value_at(5.0), 6.0), "saw: from the bottom, rising");
    assert!(near(start(WaveKind::InvSaw), 7.0));
    assert!(near(start(WaveKind::Pulse), 7.0) && near(wave(WaveKind::Pulse, 1.0).value_at(4.5), 3.0), "pulse: high, then low half way");
    for k in WaveKind::ALL {
        let w = wave(k, 3.0);
        for a in w.anchors() {
            assert!(a.at.d >= 3.0 - 1e-9 && a.at.d <= 7.0 + 1e-9 && a.at.t >= 2.0 - 1e-9 && a.at.t <= 6.0 + 1e-9, "{k:?} out of its box: {:?}", a.at);
        }
        let s = Shape::of_wave(0, w);
        assert_eq!(s.bounds().map(|b| (b.0, b.1)), Some((2.0, 6.0)), "{k:?} spans its box");
    }
}

#[test]
fn the_points_trace_the_generator_and_jumps_are_vertical() {
    for k in WaveKind::ALL {
        let w = wave(k, 2.0);
        let s = Strokes::new(&[Shape::of_wave(0, w)]);
        for i in 1..200 {
            let t = 2.0 + 4.0 * f64::from(i) / 200.0 + 1e-4;
            let want = w.value_at(t);
            let got = stroke_value(&s, t).unwrap();
            let tol = if matches!(k, WaveKind::Sine | WaveKind::Cosine | WaveKind::Perlin) { 0.02 } else { 1e-3 };
            assert!((got - want).abs() < tol, "{k:?} at {t}: {got} vs {want}");
        }
    }
    // A saw's jump: two anchors at the same time, top then bottom.
    let a = wave(WaveKind::Saw, 2.0).anchors();
    let jump = a.windows(2).find(|w| near(w[0].at.t, w[1].at.t)).expect("a jump");
    assert!(near(jump[0].at.t, 4.0) && near(jump[0].at.d, 7.0) && near(jump[1].at.d, 3.0), "{jump:?}");
    let pulse = wave(WaveKind::Pulse, 1.0).anchors();
    assert_eq!(pulse.len(), 4, "high, its fall (two points), low to the end: {pulse:?}");
}

#[test]
fn random_and_perlin_are_the_same_for_a_seed_and_differ_for_another() {
    for k in [WaveKind::Random, WaveKind::Perlin] {
        let w = wave(k, 8.0);
        assert_eq!(w.anchors(), wave(k, 8.0).anchors());
        let other = Wave { seed: 8, ..w };
        assert_ne!(w.anchors(), other.anchors(), "{k:?}");
    }
    // Random holds each step: as many levels as steps.
    let r = wave(WaveKind::Random, 4.0);
    let levels: Vec<f64> = (0..4).map(|i| r.value_at(2.0 + f64::from(i) + 0.5)).collect();
    assert!(levels.iter().all(|v| (3.0..=7.0).contains(v)));
    assert!(near(r.value_at(2.1), r.value_at(2.9)), "held through a step");
}

#[test]
fn the_frequency_steps_by_the_bar() {
    let bar = 4.0;
    assert_eq!(stepped_period(4.0, bar, 1), 2.0, "faster: two a bar");
    assert_eq!(stepped_period(4.0, bar, -1), 8.0, "slower: one in two bars");
    assert_eq!(stepped_period(3.0, bar, 1), 4.0, "off the ladder: to the nearest step first");
    assert_eq!(stepped_period(bar / 32.0, bar, 1), bar / 32.0, "32 a bar at most");
    assert_eq!(stepped_period(32.0, bar, -1), 32.0, "one in eight bars at least");
    let w = wave(WaveKind::Sine, 1.0).with_period(1.0);
    assert!(near(w.cycles, 4.0));
    assert_eq!(freq_label(&w, bar), "4 per bar · 4 cycles");
    assert_eq!(freq_label(&wave(WaveKind::Saw, 1.0).with_period(8.0), bar), "1 per 2 bars · ½ cycles");
    assert_eq!(freq_label(&wave(WaveKind::Random, 1.0).with_period(0.5), bar), "8 per bar · 8 steps");
}

#[test]
fn stretching_makes_the_wave_again_and_turning_makes_it_plain() {
    use crate::model::transform::{Affine, mirror_pitch, mirror_time, transformed};
    let s = Shape::of_wave(1, wave(WaveKind::Triangle, 2.0));
    let wide = transformed(&s, &Affine::scale_about(2.0, 1.0, 2.0, 0.0));
    let w = wide.wave.expect("still a wave");
    assert!(near(w.t0, 2.0) && near(w.t1, 10.0) && near(w.cycles, 2.0), "{w:?}");
    assert_eq!(wide.anchors, w.anchors(), "its points made again");
    assert_eq!(s.shifted(1.0, 2.0).wave.map(|w| (w.t0, w.mid)), Some((3.0, 7.0)));
    let flipped = &mirror_pitch(std::slice::from_ref(&s))[0];
    assert!(flipped.wave.is_some_and(|w| w.amp < 0.0), "upside down: still a wave");
    assert!(near(flipped.anchors[0].at.d, 7.0), "the triangle now starts at the top");
    assert!(mirror_time(std::slice::from_ref(&s))[0].wave.is_none(), "reversed in time: plain");
    let turned = transformed(&s, &Affine::rotate_about(0.3, 2.0, 5.0));
    assert!(turned.wave.is_some() && turned.env.is_some(), "turned a little: a wave in an envelope");
    assert_eq!(transformed(&s, &Affine::rotate_about(1.56, 2.0, 5.0)), s, "turned so far time would fold back: held");
    assert!(s.toggled_smooth(1).wave.is_none() && s.split(0, 0.5).wave.is_none(), "points edited by hand: plain");
}

#[test]
fn a_wave_shape_round_trips_and_old_shapes_still_read() {
    let s = Shape::of_wave(0, wave(WaveKind::Pulse, 3.0));
    let text = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Shape>(&text).unwrap(), s);
    let old = r#"{"inst":1,"anchors":[{"at":{"t":0.0,"d":0.0}},{"at":{"t":1.0,"d":2.0}}]}"#;
    let plain: Shape = serde_json::from_str(old).unwrap();
    assert!(plain.wave.is_none() && plain.anchors.len() == 2);
    assert!(!serde_json::to_string(&plain).unwrap().contains("wave"), "plain shapes stay as they were");
}

#[test]
fn kinds_cycle_round() {
    let mut k = WaveKind::Sine;
    for _ in 0..WaveKind::ALL.len() {
        k = k.cycled(false);
    }
    assert_eq!(k, WaveKind::Sine);
    assert_eq!(WaveKind::Sine.cycled(true), WaveKind::Perlin);
}
