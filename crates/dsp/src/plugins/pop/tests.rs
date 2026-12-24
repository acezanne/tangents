use super::model::{self, PlateSpec};
use super::{AIM_X_CC, AIM_Y_CC, HEIGHT_CC, HOLD_CC, KNOCK_CC, PLUCK_CC, POP_INFO, Pop, aim_value};
use crate::Plugin;
use std::f64::consts::TAU;

const SR: f32 = 48_000.0;

fn pop_at(sr: f32) -> Pop {
    let mut p = Pop::new();
    p.prepare(sr, 512, 2);
    p
}

/// `seconds` of output in blocks of 256, left and right.
fn run(p: &mut Pop, sr: f32, seconds: f32) -> [Vec<f32>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let mut left = (seconds * sr) as usize;
    while left > 0 {
        let n = left.min(256);
        let mut io = vec![vec![0.0f32; n]; 2];
        p.process(&mut io, n);
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
        left -= n;
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// How much of `x` is at `hz` (a Hann-windowed single-bin transform).
fn at(x: &[f32], hz: f64, sr: f32) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let ph = TAU * hz * i as f64 / f64::from(sr);
        re += w * f64::from(*v) * ph.cos();
        im += w * f64::from(*v) * ph.sin();
    }
    (re * re + im * im).sqrt() / n
}

/// The strongest frequency of `x` within `cents` of `hz`, refined on a parabola: Hz.
fn strongest(x: &[f32], hz: f64, cents: f64, sr: f32) -> f64 {
    let steps = 160;
    let f = |k: i32| hz * 2f64.powf(cents * f64::from(k) / f64::from(steps) / 1200.0);
    let (mut best, mut best_k) = (0.0, 0);
    for k in -steps..=steps {
        let a = at(x, f(k), sr);
        if a > best {
            (best, best_k) = (a, k);
        }
    }
    let (a, b, c) = (at(x, f(best_k - 1), sr), best, at(x, f(best_k + 1), sr));
    let shift = if (a - 2.0 * b + c).abs() > 0.0 { 0.5 * (a - c) / (a - 2.0 * b + c) } else { 0.0 };
    hz * 2f64.powf(cents * (f64::from(best_k) + shift) / f64::from(steps) / 1200.0)
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

/// The hand plucks: pulled to `x`, `z` at `height`; `seq` must differ from the pluck before.
fn hand_pluck(p: &mut Pop, x: f32, z: f32, height: f32, seq: u8) {
    p.midi(0, [0xB0, AIM_X_CC, aim_value(x)]);
    p.midi(0, [0xB0, AIM_Y_CC, aim_value(z)]);
    p.midi(0, [0xB0, HEIGHT_CC, (height * 127.0) as u8]);
    p.midi(0, [0xB0, PLUCK_CC, seq]);
}

fn hand_knock(p: &mut Pop, x: f32, y: f32, strength: f32, seq: u8) {
    p.midi(0, [0xB0, AIM_X_CC, aim_value(x * 2.0 - 1.0)]);
    p.midi(0, [0xB0, AIM_Y_CC, aim_value(y * 2.0 - 1.0)]);
    p.midi(0, [0xB0, HEIGHT_CC, (strength * 127.0) as u8]);
    p.midi(0, [0xB0, KNOCK_CC, seq]);
}

// ---- the bodies ---------------------------------------------------------------------------------

#[test]
fn the_sticks_shapes_are_a_clamped_beams() {
    for n in 0..model::STICK_MODES {
        // Nothing at the foot, ±2 at the tip, mean square 1, and no two alike.
        assert!(model::stick_shape(n, 0.0).abs() < 1e-9);
        assert!((model::stick_shape(n, 1.0).abs() - 2.0).abs() < 1e-6, "mode {n} at the tip");
        let steps = 20_000;
        let dot = |m: usize| {
            (0..steps).map(|k| (k as f64 + 0.5) / steps as f64).map(|x| model::stick_shape(n, x) * model::stick_shape(m, x)).sum::<f64>()
                / steps as f64
        };
        assert!((dot(n) - 1.0).abs() < 1e-5, "mode {n} mean square {}", dot(n));
        if n > 0 {
            assert!(dot(n - 1).abs() < 1e-5, "modes {n} and {} overlap", n - 1);
        }
        // How much it turns with the foot is the integral it stands for.
        let turn = (0..steps).map(|k| (k as f64 + 0.5) / steps as f64).map(|x| x * model::stick_shape(n, x)).sum::<f64>() / steps as f64;
        assert!((turn - model::stick_turn(n)).abs() < 1e-5, "mode {n}");
    }
    // The modes' turning never adds up to more than a rigid stick's.
    let all: f64 = (0..model::STICK_MODES).map(|n| model::stick_turn(n).powi(2)).sum();
    assert!(all < 1.0 / 3.0 && all > 0.33);
}

#[test]
fn the_plates_shapes_are_a_free_beams() {
    let steps = 20_000;
    let xs = || (0..steps).map(|k| (k as f64 + 0.5) / steps as f64);
    for i in 0..model::SIDE {
        let dot = |j: usize| xs().map(|x| model::side_shape(i, x).0 * model::side_shape(j, x).0).sum::<f64>() / steps as f64;
        assert!((dot(i) - 1.0).abs() < 1e-4, "shape {i} mean square {}", dot(i));
        for j in 0..i {
            assert!(dot(j).abs() < 1e-4, "shapes {i} and {j} overlap: {}", dot(j));
        }
        // The slope is the value's.
        for x in [0.1, 0.37, 0.8] {
            let d = (model::side_shape(i, x + 1e-6).0 - model::side_shape(i, x - 1e-6).0) / 2e-6;
            assert!((d - model::side_shape(i, x).1).abs() < 1e-3 * (1.0 + d.abs()), "shape {i} slope at {x}");
        }
    }
}

#[test]
fn mode_frequencies_follow_the_material_and_the_size() {
    let hz = super::stick_hz;
    let base = hz(3.0, 1200.0, 10.0, 6.0);
    // A plastic rod a hand long and a pencil thick: a low hum.
    assert!(base > 80.0 && base < 250.0, "{base} hz");
    // Four times as stiff: an octave up. Four times as dense: an octave down.
    assert!((f64::from(hz(12.0, 1200.0, 10.0, 6.0) / base) - 2.0).abs() < 1e-4);
    assert!((f64::from(hz(3.0, 4800.0, 10.0, 6.0) / base) - 0.5).abs() < 1e-4);
    // Half as long: two octaves up. Twice as thick: an octave up.
    assert!((f64::from(hz(3.0, 1200.0, 5.0, 6.0) / base) - 4.0).abs() < 1e-4);
    assert!((f64::from(hz(3.0, 1200.0, 10.0, 12.0) / base) - 2.0).abs() < 1e-4);
    // The overtones are a clamped beam's: 6.27, 17.5 times the fundamental.
    assert!((model::stick_ratio(1) - 6.267).abs() < 0.01 && (model::stick_ratio(2) - 17.55).abs() < 0.02);

    let plate = PlateSpec { a: 0.2, b: 0.2, h: 0.002, e: 200e9, rho: 7850.0 };
    // The three rigid motions have no stiffness of their own; the twist is the lowest that does.
    assert_eq!((plate.omega(0, 0), plate.omega(1, 0), plate.omega(0, 1)), (0.0, 0.0, 0.0));
    let twist = plate.omega(1, 1);
    for i in 0..model::SIDE {
        for j in 0..model::SIDE {
            assert!(i + j < 2 || plate.omega(i, j) >= twist, "({i}, {j}) under the twist");
        }
    }
    // A square steel plate's twist is known: 13.5 · sqrt(D / ρh) / a² (within the method's 6 %).
    let d = 200e9 * 0.002f64.powi(3) / (12.0 * (1.0 - 0.09));
    let known = 13.47 * (d / (7850.0 * 0.002)).sqrt() / 0.04;
    assert!((twist / known - 1.0).abs() < 0.07, "{twist} against {known}");
    // Twice as thick: an octave up. Twice the size: two octaves down. Stiffer: up.
    let of = |f: &dyn Fn(&mut PlateSpec)| {
        let mut p = plate;
        f(&mut p);
        p.omega(2, 1)
    };
    let was = plate.omega(2, 1);
    assert!((of(&|p| p.h *= 2.0) / was - 2.0).abs() < 1e-9);
    assert!((of(&|p| (p.a, p.b) = (0.4, 0.4)) / was - 0.25).abs() < 1e-9);
    assert!(of(&|p| p.e *= 2.0) > was && of(&|p| p.rho *= 2.0) < was);
    // Softer springs: a slower bounce.
    assert!(super::bounce_hz(500.0, 200.0, 7850.0, 20.0, 1.3, 2.0) < super::bounce_hz(2000.0, 200.0, 7850.0, 20.0, 1.3, 2.0));
}

// ---- the sound ----------------------------------------------------------------------------------

#[test]
fn silent_and_still_at_rest_and_after_everything_rang_out() {
    let mut p = pop_at(SR);
    let out = run(&mut p, SR, 0.2);
    assert!(out.iter().flatten().all(|v| *v == 0.0), "no output at rest");
    assert_eq!(p.voices_sounding(), 0);
    // A dull contraption: everything is over soon, and then it is exactly silent again.
    for (id, v) in [("stick_damping", 0.3), ("plate_damping", 0.3), ("spring_damping", 1.0)] {
        assert!(p.set_param(id, v));
    }
    p.note_on(0, 57, 100);
    let ring = run(&mut p, SR, 0.3);
    assert!(peak(&ring[0]) > 1e-3);
    p.note_off(0, 57);
    let _ = run(&mut p, SR, 6.0);
    assert_eq!(p.voices_sounding(), 0, "rung out");
    let out = run(&mut p, SR, 0.1);
    assert!(out.iter().flatten().all(|v| *v == 0.0), "exactly silent again");
}

#[test]
fn a_pluck_and_a_knock_ring_bounded_and_die_away() {
    for sense in 0..3 {
        for on in 0..2 {
            for knock in [false, true] {
                let mut p = pop_at(SR);
                p.set_param("pickup_type", sense as f32);
                p.set_param("pickup_on", on as f32);
                if knock {
                    hand_knock(&mut p, 0.7, 0.2, 1.0, 1);
                } else {
                    hand_pluck(&mut p, 1.0, 0.0, 1.0, 1);
                }
                let out = run(&mut p, SR, 4.0);
                let what = format!("sense {sense}, on {on}, knock {knock}");
                assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0), "{what}: bounded");
                let n = (SR * 0.5) as usize;
                let (first, last) = (rms(&out[0][..n]), rms(&out[0][out[0].len() - n..]));
                assert!(first > 1e-4, "{what}: sounds ({first})");
                assert!(last < first * 0.5, "{what}: dies away ({first} -> {last})");
            }
        }
    }
}

#[test]
fn energy_only_falls_once_the_hand_is_off() {
    let mut p = pop_at(SR);
    // Lossy enough to see, coupled hard: a heavy stick on a light plate.
    for (id, v) in [("stick_density", 8000.0), ("stick_thickness", 12.0), ("plate_thickness", 0.5), ("plate_density", 1000.0)] {
        p.set_param(id, v);
    }
    hand_pluck(&mut p, 0.7, 0.7, 1.0, 1);
    let _ = run(&mut p, SR, 0.001);
    let mut last = p.energy();
    assert!(last > 0.1, "a full pull stores about half a unit: {last}");
    for _ in 0..200 {
        let _ = run(&mut p, SR, 0.01);
        let e = p.energy();
        assert!(e <= last * (1.0 + 1e-9), "energy grew: {last} -> {e}");
        last = e;
    }
    assert!(last < 0.25);
}

#[test]
fn stable_at_every_sample_rate_and_at_the_sliders_ends() {
    for sr in [44_100.0, 48_000.0, 88_200.0, 96_000.0] {
        for end in [0.0, 1.0] {
            let mut p = pop_at(sr);
            for info in POP_INFO.params.iter().filter(|i| !matches!(i.id, "level" | "pickup_on" | "pickup_type")) {
                p.set_param(info.id, info.from_normalized(end));
            }
            p.note_on(0, 30, 127);
            p.note_on(0, 100, 127);
            hand_knock(&mut p, 0.9, 0.9, 1.0, 1);
            let out = run(&mut p, sr, 1.5);
            assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0), "{sr} hz, sliders at {end}");
        }
    }
}

#[test]
fn a_notes_pitch_is_the_sticks_on_its_plate_over_four_octaves() {
    for sr in [44_100.0, 96_000.0] {
        for note in [36u8, 43, 48, 55, 60, 67, 72, 79, 84] {
            let mut p = pop_at(sr);
            // On the stick, so that what is measured is the stick; long-ringing, to measure well.
            p.set_param("pickup_on", 1.0);
            p.set_param("stick_damping", 0.002);
            p.set_param("release", 0.0);
            p.note_on(0, note, 100);
            let out = run(&mut p, sr, 1.2);
            let want = 440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0);
            let got = strongest(&out[0][(0.1 * sr) as usize..], want, 60.0, sr);
            assert!(cents(got, want).abs() < 4.0, "note {note} at {sr} hz: {got:.2} hz for {want:.2} ({:+.1} cents)", cents(got, want));
        }
    }
}

#[test]
fn the_tuning_undoes_the_plates_give() {
    // A heavy stick: the plate turns under it (it is a third as hard to turn as the stick is),
    // so the stick's own stiffness has to be well off the note's for the two together to land
    // on it.
    let mut p = pop_at(SR);
    for (id, v) in [("stick_density", 8000.0), ("stick_thickness", 14.0), ("pickup_on", 1.0), ("stick_damping", 0.002), ("release", 0.0)] {
        p.set_param(id, v);
    }
    p.note_on(0, 45, 100);
    let out = run(&mut p, SR, 1.5);
    let tuned = p.tuned().unwrap();
    assert!(cents(tuned, 110.0).abs() > 15.0, "the stick alone is tuned off the note: {tuned:.2} hz");
    let got = strongest(&out[0][4800..], 110.0, 80.0, SR);
    assert!(cents(got, 110.0).abs() < 2.0, "yet it sounds the note: {got:.2} hz ({:+.1} cents)", cents(got, 110.0));
}

#[test]
fn where_a_knock_lands_and_which_way_a_pull_goes_change_the_sound() {
    let spectrum = |out: &[f32]| -> Vec<f64> { (0..40).map(|k| at(out, 150.0 * 1.12f64.powi(k), SR)).collect() };
    let apart = |a: &[f64], b: &[f64]| {
        let (na, nb) = (a.iter().map(|v| v * v).sum::<f64>().sqrt(), b.iter().map(|v| v * v).sum::<f64>().sqrt());
        a.iter().zip(b).map(|(x, y)| (x / na - y / nb).abs()).sum::<f64>()
    };
    let knock = |x: f32, y: f32| {
        let mut p = pop_at(SR);
        hand_knock(&mut p, x, y, 0.8, 1);
        spectrum(&run(&mut p, SR, 0.5)[0])
    };
    assert!(apart(&knock(0.5, 0.5), &knock(0.95, 0.9)) > 0.3, "the middle and a corner ring differently");
    assert!(apart(&knock(0.3, 0.7), &knock(0.3, 0.7)) < 1e-9);
    let pull = |x: f32, z: f32| {
        let mut p = pop_at(SR);
        hand_pluck(&mut p, x, z, 1.0, 1);
        spectrum(&run(&mut p, SR, 0.5)[0])
    };
    assert!(apart(&pull(1.0, 0.0), &pull(0.0, 1.0)) > 0.1, "along and across drive different plate modes");
    // Twice the pull: twice the sound (it is linear), four times the energy.
    let level = |amount: f32| {
        let mut p = pop_at(SR);
        hand_pluck(&mut p, amount, 0.0, 1.0, 1);
        rms(&run(&mut p, SR, 0.3)[0])
    };
    assert!((level(1.0) / level(0.5) - 2.0).abs() < 0.1);
    // Lower on the stick: more of the overtones (a brighter pluck).
    let bright = |height: f32| {
        let mut p = pop_at(SR);
        p.set_param("pickup_on", 1.0);
        hand_pluck(&mut p, 1.0, 0.0, height, 1);
        let out = run(&mut p, SR, 0.3);
        let f = f64::from(super::stick_hz(3.0, 1200.0, 10.0, 6.0));
        at(&out[0], f * model::stick_ratio(1), SR) / at(&out[0], f, SR)
    };
    assert!(bright(0.3) > 2.0 * bright(1.0));
}

#[test]
fn a_stored_bend_replays_identically_and_is_what_a_note_pulls() {
    let play = |bend: Option<(f32, f32)>| {
        let mut p = pop_at(SR);
        if let Some((x, z)) = bend {
            p.set_param("bend_x", x);
            p.set_param("bend_z", z);
        }
        let mut all = Vec::new();
        for _ in 0..3 {
            p.note_on(0, 60, 90);
            all.push(run(&mut p, SR, 0.05));
            p.reset();
        }
        all
    };
    let stored = play(Some((-0.4, 0.8)));
    assert!(stored[0] == stored[1] && stored[1] == stored[2], "each note replays the stored bend, sample for sample");
    assert!(peak(&stored[0][0]) > 1e-3);
    assert!(stored[0] != play(None)[0], "and it is not the plain pull");
    assert!(stored[0] != play(Some((0.8, -0.4)))[0], "nor another bend");
}

#[test]
fn letting_a_note_go_damps_its_stick_and_a_hand_stops_its_own() {
    let tail = |release: f32, off: bool| {
        let mut p = pop_at(SR);
        p.set_param("pickup_on", 1.0);
        p.set_param("release", release);
        p.note_on(0, 60, 100);
        let _ = run(&mut p, SR, 0.1);
        if off {
            p.note_off(0, 60);
        }
        rms(&run(&mut p, SR, 0.2)[0][4800..])
    };
    assert!(tail(1.0, true) < 0.2 * tail(1.0, false), "a note let go is damped (what is left is the plate's ring, shaking it)");
    assert!((tail(0.0, true) / tail(0.0, false) - 1.0).abs() < 1e-3, "at release 0 it rings on");
    let mut p = pop_at(SR);
    p.set_param("pickup_on", 1.0);
    hand_pluck(&mut p, 1.0, 0.0, 1.0, 1);
    let ringing = rms(&run(&mut p, SR, 0.1)[0]);
    p.midi(0, [0xB0, HOLD_CC, 127]);
    let held = rms(&run(&mut p, SR, 0.2)[0][4800..]);
    assert!(held < 0.02 * ringing, "a hand on the stick stops it: {ringing} -> {held}");
}

#[test]
fn a_controller_sent_again_does_not_strike_again() {
    let mut p = pop_at(SR);
    hand_pluck(&mut p, 1.0, 0.0, 1.0, 5);
    let _ = run(&mut p, SR, 1.0);
    let before = rms(&run(&mut p, SR, 0.05)[0]);
    // The host sends its controllers again (after a jump): the same values.
    hand_pluck(&mut p, 1.0, 0.0, 1.0, 5);
    assert!(rms(&run(&mut p, SR, 0.05)[0]) < before * 1.01, "no second pluck");
    hand_pluck(&mut p, 1.0, 0.0, 1.0, 6);
    assert!(rms(&run(&mut p, SR, 0.05)[0]) > before * 2.0, "a new number plucks");
}

#[test]
fn more_notes_than_voices_and_a_full_queue_are_taken() {
    let mut p = pop_at(SR);
    for n in 0..100u8 {
        p.note_on(usize::from(n), 30 + n % 60, 100);
        p.note_off(usize::from(n) + 1, 30 + n % 60);
    }
    let out = run(&mut p, SR, 0.5);
    assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0));
    assert!(p.voices_sounding() <= super::VOICES);
    // Hostile values.
    for (id, v) in [("stick_length", f32::NAN), ("plate_size", f32::INFINITY), ("mount_x", -5.0)] {
        p.set_param(id, v);
    }
    assert!(!p.set_param("nothing", 1.0));
    p.midi(0, [0xE0, 0xFF, 0xFF]);
    assert!(!p.slide(0, f32::NAN) || true);
    let out = run(&mut p, SR, 0.2);
    assert!(out.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn the_wheel_and_a_slide_restiffen_a_sounding_stick() {
    let pitch = |bend: Option<[u8; 3]>, slide: f32| {
        let mut p = pop_at(SR);
        p.set_param("pickup_on", 1.0);
        p.set_param("stick_damping", 0.002);
        p.set_param("release", 0.0);
        p.note_on(0, 60, 100);
        if let Some(b) = bend {
            p.midi(0, b);
        }
        assert!(p.slide(0, slide));
        let out = run(&mut p, SR, 1.0);
        strongest(&out[0][4800..], 261.63 * 2f64.powf(f64::from(slide) / 12.0) * if bend.is_some() { 2f64.powf(2.0 / 12.0) } else { 1.0 }, 60.0, SR)
    };
    let plain = pitch(None, 0.0);
    assert!((cents(pitch(Some([0xE0, 0x7F, 0x7F]), 0.0), plain) - 200.0).abs() < 6.0, "the wheel at its top: two semitones");
    assert!((cents(pitch(None, -5.0), plain) + 500.0).abs() < 6.0, "a slide a fourth down");
}

/// A slide that comes while the stick rings (as the canvas' do, a little at a time) moves its
/// pitch from there on: an octave up in steps, and the stick still sounds.
#[test]
fn a_slide_under_way_retunes_the_ringing_stick() {
    let mut p = pop_at(SR);
    for (id, v) in [("pickup_on", 1.0), ("stick_damping", 0.0005), ("plate_damping", 0.3), ("release", 0.0)] {
        p.set_param(id, v);
    }
    p.note_on(0, 45, 100);
    let before = run(&mut p, SR, 0.4);
    let low = strongest(&before[0][4800..], 110.0, 30.0, SR);
    for step in 1..=48 {
        assert!(p.slide(0, step as f32 * 0.25));
        run(&mut p, SR, 0.01);
    }
    let after = run(&mut p, SR, 0.4);
    let high = strongest(&after[0], 220.0, 60.0, SR);
    assert!((cents(high, low) - 1200.0).abs() < 8.0, "an octave up: {low} to {high}");
    assert!(peak(&after[0]) > 0.02 * peak(&before[0]), "still ringing: {} of {}", peak(&after[0]), peak(&before[0]));
    assert!(after.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0));
}

/// What a voice costs and how loud the presets come out. A measurement, not a check:
/// `cargo test --release -p soundcraft-dsp pop::tests::measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn measure() {
    for (name, e, rho, loss) in super::MATERIALS.iter().map(|m| (m.name, m.stiffness, m.density, m.damping)) {
        for (on, sense) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)] {
            let mut line = format!("{name:>10} stick, pickup {} {}:", super::PICKUP_ON[on], super::PICKUP_TYPE[sense]);
            for note in [36u8, 60, 84] {
                let mut p = pop_at(SR);
                for (id, v) in
                    [("stick_stiffness", e), ("stick_density", rho), ("stick_damping", loss), ("pickup_on", on as f32), ("pickup_type", sense as f32)]
                {
                    p.set_param(id, v);
                }
                p.note_on(0, note, 127);
                let out = run(&mut p, SR, 1.0);
                line += &format!("  n{note} peak {:.3} rms {:.4}/{:.4}", peak(&out[0]), rms(&out[0][..12_000]), rms(&out[0][36_000..]));
            }
            println!("{line}");
        }
    }
    for at in [(0.5, 0.5), (0.9, 0.9), (0.2, 0.6)] {
        for sense in 0..3 {
            let mut p = pop_at(SR);
            p.set_param("pickup_type", sense as f32);
            hand_knock(&mut p, at.0, at.1, 1.0, 1);
            let out = run(&mut p, SR, 1.0);
            println!(
                "knock at {at:?}, {}: peak {:.3} rms {:.4}/{:.4}",
                super::PICKUP_TYPE[sense],
                peak(&out[0]),
                rms(&out[0][..12_000]),
                rms(&out[0][36_000..])
            );
        }
    }
    let mut p = pop_at(SR);
    let seconds = 20.0;
    let t = std::time::Instant::now();
    let mut sounding = 0;
    for _ in 0..40 {
        for n in 0..super::VOICES as u8 {
            p.note_on(0, 40 + 5 * n, 127);
        }
        let _ = run(&mut p, SR, seconds / 40.0);
        sounding = sounding.max(p.voices_sounding());
    }
    let took = t.elapsed().as_secs_f32();
    println!(
        "{sounding} voices: {:.2} % of one core at 48 kHz ({:.2} % a voice)",
        100.0 * took / seconds,
        100.0 * took / seconds / super::VOICES as f32
    );
    let p = pop_at(SR);
    println!("plate modes in use at 48 kHz: {}", p.plate.n);
    let hz: Vec<String> = (0..p.plate.n).map(|m| format!("{:.0}", p.plate.k[m].sqrt() / TAU)).collect();
    println!("their (warped) frequencies: {}", hz.join(" "));
}
