//! tg-synth's filter types and slopes, the ladder's drive and its own singing, the sub oscillator
//! and the drift.

use super::ladder::{Ladder, OVER, Setting};
use crate::Plugin;

const SR: f32 = 48_000.0;

/// The synth with `set` over a sine held as played, no envelope on the filter.
fn synth(set: &[(&str, f32)]) -> Box<dyn Plugin> {
    let mut s = crate::create("subtractive_synth").expect("the synth");
    s.prepare(SR, 256, 1);
    let own = [("osc1_wave", 2.0), ("osc_mix", 0.0), ("resonance", 0.0), ("filter_env_amount", 0.0), ("velocity", 0.0), ("amp_sustain", 100.0)];
    for (id, v) in own.iter().chain(set) {
        assert!(s.set_param(id, *v), "{id}");
    }
    s
}

fn render(s: &mut dyn Plugin, len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(len);
    let mut io = vec![vec![0.0f32; 256]];
    while out.len() < len {
        s.process(&mut io, 256);
        out.extend_from_slice(&io[0]);
    }
    out
}

fn play(set: &[(&str, f32)], note: u8, len: usize) -> Vec<f32> {
    let mut s = synth(set);
    s.note_on(0, note, 100);
    render(s.as_mut(), len)
}

fn db(x: &[f32]) -> f32 {
    10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).max(1e-20).log10()
}

/// The level of the partial at `hz` in `x` (dB).
fn partial(x: &[f32], hz: f32) -> f32 {
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let t = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(SR);
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
        c += f64::from(*v) * w * t.cos();
        s += f64::from(*v) * w * t.sin();
    }
    (20.0 * (4.0 * (c * c + s * s).sqrt() / x.len() as f64).max(1e-10).log10()) as f32
}

#[test]
fn each_type_falls_at_the_slope_chosen() {
    for kind in [0.0, 1.0] {
        for (slope, per_octave) in [(0.0, 12.0), (1.0, 24.0)] {
            let set = [("filter_type", kind), ("filter_slope", slope), ("cutoff", 200.0)];
            // An octave well above the cutoff.
            let [a, b] = [96, 108].map(|n| db(&play(&set, n, 24_000)[12_000..]));
            assert!((a - b - per_octave).abs() < 2.0, "type {kind}, slope {slope}: {} dB an octave", a - b);
        }
    }
}

#[test]
fn the_ladder_sings_in_tune_at_full_resonance_and_dies_away_below_it() {
    let rate = SR * OVER as f32;
    for hz in [110.0f32, 880.0, 7040.0] {
        let g = (std::f32::consts::PI * hz / rate).tan();
        let ring = |resonance: f32| {
            let (mut l, set) = (Ladder::default(), Setting::new(resonance, 0.0));
            (0..rate as usize * 2).map(|i| l.next(if i < 20 { 1.0 } else { 0.0 }, g, &set)[1]).collect::<Vec<f32>>()
        };
        let x = ring(1.0);
        let tail = &x[rate as usize..];
        let ups = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
        assert!((ups / hz - 1.0).abs() < 0.02, "{hz} Hz sings at {ups}");
        assert!(tail.iter().all(|v| v.abs() < 1.0), "and stays put");
        assert!(db(&ring(0.8)[rate as usize..]) < -80.0, "{hz} Hz: silent below full resonance");
    }
}

#[test]
fn drive_thickens_the_ladder_without_running_away_in_level() {
    let set = |drive: f32| [("filter_type", 1.0), ("filter_slope", 1.0), ("cutoff", 4000.0), ("drive", drive)];
    let [soft, hot] = [0.0, 100.0].map(|d| play(&set(d), 45, 24_000)[12_000..].to_vec());
    // The third harmonic of a 110 Hz sine against the sine itself.
    let third = |x: &[f32]| partial(x, 330.0) - partial(x, 110.0);
    assert!(third(&soft) < -30.0 && third(&hot) > -15.0, "{} {}", third(&soft), third(&hot));
    assert!((db(&hot) - db(&soft)).abs() < 5.0, "{} {}", db(&soft), db(&hot));
}

#[test]
fn the_sub_sounds_an_octave_under_the_first_oscillator() {
    let [without, with] = [0.0, 100.0].map(|v| partial(&play(&[("sub", v), ("cutoff", 4000.0)], 57, 24_000)[12_000..], 110.0));
    assert!(with > without + 40.0, "{without} {with}");
}

#[test]
fn switching_type_or_slope_under_a_note_does_not_click() {
    let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    for id in ["filter_type", "filter_slope"] {
        for other in [0.0, 1.0] {
            let mut s = synth(&[("cutoff", 1000.0), (if id == "filter_type" { "filter_slope" } else { "filter_type" }, other)]);
            s.note_on(0, 57, 100);
            let own = step(&render(s.as_mut(), 9600)[4800..]);
            for to in [1.0, 0.0] {
                s.set_param(id, to);
                let x = render(s.as_mut(), 9600);
                assert!(step(&x) < own * 1.5, "{id} to {to}: {} against {own}", step(&x));
            }
        }
    }
}

#[test]
fn drift_makes_each_note_its_own_and_a_render_the_same_every_time() {
    let set = [("drift", 100.0), ("cutoff", 4000.0), ("amp_release", 1.0)];
    let mut s = synth(&set);
    let mut take = || {
        s.reset();
        [0; 2].map(|_| {
            s.note_on(0, 57, 100);
            let x = render(s.as_mut(), 4800);
            s.note_off(0, 57);
            let _ = render(s.as_mut(), 4800);
            x
        })
    };
    let [a, b] = take();
    assert_ne!(a, b, "two notes differ");
    assert_eq!([a, b], take(), "a second render is the first again");
}

#[test]
fn the_filters_stay_finite_and_bounded_at_every_extreme() {
    for i in 0..64u32 {
        let bit = |n: u32, lo: f32, hi: f32| if i >> n & 1 == 1 { hi } else { lo };
        let set = [
            ("osc1_wave", 0.0),
            ("filter_type", 1.0),
            ("filter_slope", bit(0, 0.0, 1.0)),
            ("cutoff", bit(1, 20.0, 20_000.0)),
            ("resonance", bit(2, 0.0, 100.0)),
            ("drive", bit(3, 0.0, 100.0)),
            ("filter_env_amount", bit(4, -100.0, 100.0)),
            ("drift", bit(5, 0.0, 100.0)),
            ("sub", 100.0),
        ];
        for note in [0, 60, 127] {
            assert!(play(&set, note, 9600).iter().all(|v| v.is_finite() && v.abs() < 1.0), "{set:?} at {note}");
        }
    }
}
