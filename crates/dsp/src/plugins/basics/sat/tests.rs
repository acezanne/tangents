//! tg-basics' saturation (see `sat`): transparent at 0, harmonics growing with the control,
//! its loudness kept, no DC, no aliasing to speak of, no steps when moved, stereo, quiet in
//! silence.

use crate::Plugin;
use crate::plugins::basics::{BASICS_INFO, Basics};

const SR: f32 = 48_000.0;

fn made(s: f32) -> Basics {
    let mut b = Basics::new();
    b.prepare(SR, 512, 2);
    b.set_param("saturation", s);
    b.reset();
    b
}

fn run(b: &mut Basics, l: &[f32], r: &[f32]) -> [Vec<f32>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for (a, c) in l.chunks(512).zip(r.chunks(512)) {
        let mut io = vec![a.to_vec(), c.to_vec()];
        b.process(&mut io, a.len());
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
    }
    out
}

fn sine(hz: f32, rms: f32, n: usize) -> Vec<f32> {
    let amp = rms * std::f32::consts::SQRT_2;
    (0..n).map(|i| amp * (std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(SR)).sin() as f32).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn white(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect()
}

/// Pink-ish noise (white through Paul Kellet's economy filter), at `rms`.
fn pink(n: usize, rms_to: f32) -> Vec<f32> {
    let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
    let x: Vec<f32> = white(n, 7)
        .into_iter()
        .map(|w| {
            b0 = 0.99765 * b0 + w * 0.099_046;
            b1 = 0.96300 * b1 + w * 0.296_516_4;
            b2 = 0.57000 * b2 + w * 1.052_691_3;
            b0 + b1 + b2 + w * 0.1848
        })
        .collect();
    let k = rms_to / rms(&x);
    x.into_iter().map(|v| v * k).collect()
}

/// Something like drums at `rms`: a kick (a falling sine) on each beat at 120 bpm, a noise
/// snare on two and four, closed hats on the eighths.
fn drums(n: usize, rms_to: f32) -> Vec<f32> {
    let beat = (SR * 0.5) as usize;
    let noise = white(n, 3);
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let (b, t) = (i / beat, (i % beat) as f32 / SR);
            let kick = (-t * 18.0).exp() * (std::f32::consts::TAU * (50.0 + 80.0 * (-t * 30.0).exp()) * t).sin();
            let snare = if b % 2 == 1 { 0.6 * (-t * 25.0).exp() * noise[i] } else { 0.0 };
            let half = (i % (beat / 2)) as f32 / SR;
            let hat = 0.15 * (-half * 120.0).exp() * noise[(i * 7) % n];
            kick + snare + hat
        })
        .collect();
    let k = rms_to / rms(&x);
    x.into_iter().map(|v| v * k).collect()
}

/// The amplitude at `hz` in `x` (a Hann window; `hz` a whole number of cycles).
fn tone(x: &[f32], hz: f32) -> f32 {
    let n = x.len();
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
        let a = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(SR);
        re += f64::from(*v) * w * a.cos();
        im += f64::from(*v) * w * a.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / (0.5 * n as f64)) as f32
}

/// The total harmonic distortion of a `hz` sine through `x`: harmonics 2 … 9 over the
/// fundamental.
fn thd(x: &[f32], hz: f32) -> f32 {
    let f = tone(x, hz);
    let h: f32 = (2..=9).map(|k| tone(x, hz * k as f32).powi(2)).sum();
    h.sqrt() / f
}

/// A 1 kHz sine at -18 dBFS rms through saturation `s`, its last second (settled).
fn through(s: f32, hz: f32) -> Vec<f32> {
    let mut b = made(s);
    let x = sine(hz, 0.125, 96_000);
    let out = run(&mut b, &x, &x);
    out[0][48_000..].to_vec()
}

#[test]
fn at_zero_it_is_bit_transparent_and_an_old_project_sounds_as_it_did() {
    let (l, r) = (white(48_000, 1), white(48_000, 2));
    let mut b = made(0.0);
    let out = run(&mut b, &l, &r);
    assert!(out[0] == l && out[1] == r, "bit for bit");
    // An old project's settings (no saturation among them): the same as with it at 0.
    let set = |b: &mut Basics| {
        b.set_param("comp_amount", 0.5);
        b.set_param("b2_gain", 6.0);
        b.set_param("mod_depth", 0.3);
    };
    let mut old = Basics::new();
    old.prepare(SR, 512, 2);
    set(&mut old);
    let mut new = made(0.0);
    set(&mut new);
    assert!(run(&mut old, &l, &r) == run(&mut new, &l, &r), "identical");
    // The channel instance's last (the send instance's parameters come after its own).
    assert_eq!(BASICS_INFO.params.get(super::super::CORE - 1).map(|p| p.id), Some("saturation"), "appended last: no index moves");
    assert_eq!(BASICS_INFO.param("saturation").map(|p| p.default), Some(0.0));
    // Moved and back to 0: transparent again once it has glided out.
    let mut b = made(0.7);
    run(&mut b, &l, &r);
    b.set_param("saturation", 0.0);
    // It glides out (20 ms a time constant: about 0.3 s to nothing).
    run(&mut b, &l, &r);
    let out = run(&mut b, &l, &r);
    assert!(out[0] == l && out[1] == r, "transparent again");
}

#[test]
fn its_harmonics_grow_with_the_control_from_warmth_to_heavy() {
    let steps = [0.0, 0.1, 0.25, 0.5, 0.75, 1.0];
    let thds: Vec<f32> = steps.iter().map(|s| thd(&through(*s, 1000.0), 1000.0)).collect();
    eprintln!("thd at {steps:?}: {:?}", thds.iter().map(|t| format!("{:.2}%", t * 100.0)).collect::<Vec<_>>());
    assert!(thds[0] < 1e-5, "none at 0: {}", thds[0]);
    for w in thds.windows(2) {
        assert!(w[1] > w[0], "rising: {thds:?}");
    }
    assert!(thds[2] < 0.02, "a quarter: subtle ({:.3})", thds[2]);
    assert!(thds[5] > 0.15, "full: heavy ({:.3})", thds[5]);
    // Asymmetric: some even harmonics.
    let full = through(1.0, 1000.0);
    assert!(tone(&full, 2000.0) / tone(&full, 1000.0) > 0.003, "a second harmonic");
}

#[test]
fn its_loudness_stays_within_a_db_and_a_half_on_pink_noise_and_drums() {
    for (name, x) in [("pink", pink(4 * 48_000, 0.125)), ("drums", drums(4 * 48_000, 0.125))] {
        let at = rms(&x[2 * 48_000..]);
        for s in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut b = made(s);
            let out = run(&mut b, &x, &x);
            let d = db(rms(&out[0][2 * 48_000..])) - db(at);
            eprintln!("{name} at {s}: {d:+.2} db");
            assert!(d.abs() <= 1.5, "{name} at {s}: {d:+.2} db");
        }
    }
}

#[test]
fn no_dc_comes_out() {
    let out = through(1.0, 100.0);
    let mean = out.iter().map(|v| f64::from(*v)).sum::<f64>() / out.len() as f64;
    assert!(mean.abs() < 1e-4, "{mean}");
}

#[test]
fn a_high_sine_driven_hard_folds_back_little() {
    // 7 kHz at full drive: its harmonics past the host's Nyquist (28, 35, 42, 49, 56, 63 kHz)
    // would fold back to these places (none a harmonic of 7 kHz) without the oversampling.
    let out = through(1.0, 7000.0);
    let f = tone(&out, 7000.0);
    let worst = [20_000.0, 13_000.0, 6000.0, 1000.0, 8000.0, 15_000.0].iter().map(|hz| db(tone(&out, *hz) / f)).fold(f32::MIN, f32::max);
    eprintln!("aliases at most {worst:.1} db under the fundamental");
    assert!(worst < -60.0, "{worst}");
}

#[test]
fn moving_it_makes_no_step() {
    let x = sine(200.0, 0.125, 48_000);
    let steady = |s: f32| {
        let out = through(s, 200.0);
        out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
    };
    let bound = steady(0.0).max(steady(1.0));
    let mut b = made(0.0);
    let mut out = run(&mut b, &x[..24_000], &x[..24_000])[0].clone();
    b.set_param("saturation", 1.0);
    out.extend(run(&mut b, &x[24_000..], &x[24_000..])[0].iter());
    let jump = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(jump <= 1.25 * bound, "{jump} against {bound}");
}

#[test]
fn stereo_is_linked_and_a_silent_side_stays_silent() {
    let x = sine(300.0, 0.125, 48_000);
    let mut b = made(0.8);
    let same = run(&mut b, &x, &x);
    assert!(same[0] == same[1], "the same in, the same out");
    let mut b = made(0.8);
    let zero = vec![0.0; x.len()];
    let one = run(&mut b, &x, &zero);
    assert!(one[1].iter().all(|v| *v == 0.0), "the silent side stays silent");
}

#[test]
fn silence_stays_silent_with_no_denormals() {
    let mut b = made(1.0);
    let x = sine(100.0, 0.125, 4800);
    run(&mut b, &x, &x);
    let zero = vec![0.0; 5 * 48_000];
    let out = run(&mut b, &zero, &zero);
    let tail = &out[0][4 * 48_000..];
    assert!(tail.iter().all(|v| v.is_finite() && (*v == 0.0 || v.abs() >= f32::MIN_POSITIVE)), "no denormals");
    assert!(tail.iter().all(|v| v.abs() < 1e-6), "silent");
}
