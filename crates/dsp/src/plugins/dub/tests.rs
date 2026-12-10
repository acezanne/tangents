use super::*;
use crate::util::Rng;

const SR: f32 = 48_000.0;

/// A prepared tg-dub, plain (no wow, no noise, fully wet, one head, no feedback) but for
/// `params`.
fn dub(params: &[(&str, f32)]) -> Dub {
    let mut d = Dub::new();
    for (id, v) in [("wow", 0.0), ("noise", 0.0), ("mix", 100.0), ("intensity", 0.0), ("width", 0.0)].iter().chain(params) {
        assert!(d.set_param(id, *v), "{id}");
    }
    d.prepare(SR, 512, 2);
    d
}

fn mode(name: &str) -> f32 {
    MODES.iter().position(|m| *m == name).expect("a mode") as f32
}

/// `x` on both inputs through `d` in blocks of `block`: left and right.
fn run(d: &mut Dub, x: &[f32], block: usize) -> [Vec<f32>; 2] {
    let mut out = [Vec::with_capacity(x.len()), Vec::with_capacity(x.len())];
    for chunk in x.chunks(block) {
        let mut io = vec![chunk.to_vec(), chunk.to_vec()];
        d.process(&mut io, chunk.len());
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
    }
    out
}

fn impulse(n: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    x[0] = 0.5;
    x
}

/// Where `y` peaks within `at ± 50`.
fn peak_near(y: &[f32], at: usize) -> (usize, f32) {
    (at.saturating_sub(50)..(at + 50).min(y.len())).map(|i| (i, y[i].abs())).fold((0, 0.0), |m, v| if v.1 > m.1 { v } else { m })
}

fn energy(y: &[f32]) -> f32 {
    y.iter().map(|v| v * v).sum()
}

#[test]
fn registered_with_every_parameter_and_no_latency() {
    let mut p = crate::create("tg-dub").expect("tg-dub");
    p.prepare(SR, 256, 2);
    assert_eq!((p.info().id, p.latency()), ("tg-dub", 0));
    for id in ["rate", "intensity", "mode", "spring", "drive", "tone", "wow", "noise", "width", "sync", "hold", "mix"] {
        assert!(p.param(id).is_some(), "{id}");
    }
    assert!(p.dub_reading().is_some());
}

#[test]
fn the_three_heads_play_at_one_two_and_three_times_the_first() {
    let mut d = dub(&[("mode", mode("1+2+3")), ("rate", 0.4)]);
    let d1 = (head_ms(0.4) * 0.001 * SR).round() as usize;
    let y = run(&mut d, &impulse(4 * d1), 256);
    for k in 1..=3 {
        let (at, v) = peak_near(&y[0], k * d1);
        assert!(at.abs_diff(k * d1) <= 2 && v > 0.1, "head {k}: {at} (want {}), {v}", k * d1);
    }
    assert!(y[0][..d1 - 10].iter().all(|v| v.abs() < 1e-6), "nothing before the first head");
    // Head 2 alone: only the middle one.
    let mut d = dub(&[("mode", mode("2")), ("rate", 0.4)]);
    let y = run(&mut d, &impulse(4 * d1), 256);
    assert!(peak_near(&y[0], d1).1 < 1e-4 && peak_near(&y[0], 2 * d1).1 > 0.1 && peak_near(&y[0], 3 * d1).1 < 1e-4);
}

#[test]
fn the_rate_runs_from_slow_to_fast() {
    assert_eq!(head_ms(0.0), SLOW_MS);
    assert!((head_ms(1.0) - FAST_MS).abs() < 1e-3);
    assert!(head_ms(0.3) > head_ms(0.6));
}

#[test]
fn sync_follows_the_tempo() {
    let eighth = 2.0 / (DIVISIONS.len() - 1) as f32;
    assert_eq!(DIVISIONS[division(eighth)].1, "1/8");
    assert!((synced_ms(eighth, 120.0) - 250.0).abs() < 1e-3);
    assert!((synced_ms(1.0, 30.0) - 1000.0).abs() < 1e-3, "a half note at 30 bpm halves to fit");
    let mut d = dub(&[("sync", 1.0), ("rate", eighth)]);
    d.set_transport(&Transport { tempo: 120.0, ..Transport::default() });
    d.reset();
    let y = run(&mut d, &impulse(24_000), 256);
    assert!(peak_near(&y[0], 12_000).0.abs_diff(12_000) <= 2);
    // At 90: a slower tape, after its glide.
    d.set_transport(&Transport { tempo: 90.0, ..Transport::default() });
    run(&mut d, &vec![0.0; 3 * 48_000], 256);
    let y = run(&mut d, &impulse(24_000), 256);
    assert!(peak_near(&y[0], 16_000).0.abs_diff(16_000) <= 2, "{:?}", peak_near(&y[0], 16_000));
}

/// The share of `y`'s energy in its first difference (higher: brighter).
fn brightness(y: &[f32]) -> f32 {
    let d: f32 = y.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    d / energy(y).max(1e-30)
}

#[test]
fn every_repeat_is_darker_than_the_last() {
    let mut d = dub(&[("intensity", 0.6), ("tone", 0.4), ("rate", 0.5)]);
    let d1 = (head_ms(0.5) * 0.001 * SR).round() as usize;
    let mut rng = Rng::new(3);
    let mut x = vec![0.0f32; 6 * d1];
    x.iter_mut().take(240).for_each(|v| *v = 0.4 * rng.bipolar());
    let y = run(&mut d, &x, 256);
    let b: Vec<f32> = (1..=5).map(|k| brightness(&y[0][k * d1 - 100..k * d1 + 600])).collect();
    assert!(b.windows(2).all(|w| w[1] < w[0]), "{b:?}");
}

#[test]
fn past_the_threshold_it_sings_on_its_own_but_within_bounds() {
    let mut d = dub(&[("intensity", 1.0), ("mode", mode("1+2+3"))]);
    let mut rng = Rng::new(9);
    let mut x = vec![0.0f32; 20 * 48_000];
    x.iter_mut().take(480).for_each(|v| *v = 0.5 * rng.bipolar());
    let y = run(&mut d, &x, 512);
    let peak = y.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(y.iter().flatten().all(|v| v.is_finite()));
    assert!(peak < 2.0, "bounded: {peak}");
    let last = &y[0][19 * 48_000..];
    let rms = (energy(last) / last.len() as f32).sqrt();
    assert!(rms > 0.02, "still singing after 20 s: {rms}");
}

#[test]
fn below_it_the_repeats_die_away() {
    let mut d = dub(&[("intensity", 0.5)]);
    let y = run(&mut d, &impulse(10 * 48_000), 512);
    assert!(y[0][9 * 48_000..].iter().all(|v| v.abs() < 1e-5));
}

/// The largest second difference: small for a low sine at any level, about the jump at a click.
fn steepest(y: &[f32]) -> f32 {
    y.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
}

fn crossings(y: &[f32]) -> usize {
    y.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count()
}

#[test]
fn turning_the_rate_glides_the_pitch_without_a_click() {
    let mut d = dub(&[("rate", 0.2)]);
    let sine: Vec<f32> = (0..48_000).map(|i| (i as f32 * TAU * 300.0 / SR).sin() * 0.3).collect();
    let before = run(&mut d, &sine, 128);
    let calm = steepest(&before[0][24_000..]);
    let steady = crossings(&before[0][24_000..28_800]);
    d.set_param("rate", 0.8);
    let during = run(&mut d, &sine, 128);
    let after = run(&mut d, &sine, 128);
    let settled = steepest(&after[0][24_000..]);
    // While the tape speeds up, the repeats on it come out higher.
    let gliding = crossings(&during[0][0..4_800]);
    assert!(gliding > steady + 4, "{gliding} against {steady}");
    let jump = steepest(&during[0]);
    assert!(jump < 2.0 * calm.max(settled), "{jump} against {calm} and {settled}");
    // Then the same pitch again.
    assert!(crossings(&after[0][24_000..28_800]).abs_diff(steady) <= 1);
}

#[test]
fn changing_the_mode_does_not_click() {
    let mut d = dub(&[("mode", mode("1")), ("intensity", 0.3)]);
    let sine: Vec<f32> = (0..48_000).map(|i| (i as f32 * TAU * 300.0 / SR).sin() * 0.3).collect();
    let before = run(&mut d, &sine, 128);
    let calm = steepest(&before[0][24_000..]);
    d.set_param("mode", mode("2+3"));
    let after = run(&mut d, &sine, 128);
    let settled = steepest(&after[0][24_000..]);
    assert!(steepest(&after[0][..24_000]) < 2.0 * calm.max(settled));
}

#[test]
fn width_sends_the_repeats_left_and_right_in_turn() {
    let mut d = dub(&[("width", 1.0), ("intensity", 0.7)]);
    let d1 = (head_ms(0.5) * 0.001 * SR).round() as usize;
    let y = run(&mut d, &impulse(4 * d1), 256);
    let side = |k: usize| (peak_near(&y[0], k * d1).1, peak_near(&y[1], k * d1).1);
    let ((l1, r1), (l2, r2), (l3, r3)) = (side(1), side(2), side(3));
    assert!(l1 > 0.1 && r1 < 0.01 * l1, "first left: {l1} {r1}");
    assert!(r2 > 0.05 && l2 < 0.01 * r2, "second right: {l2} {r2}");
    assert!(l3 > 0.02 && r3 < 0.01 * l3, "third left: {l3} {r3}");
}

#[test]
fn hold_keeps_the_loop_going_and_takes_no_input() {
    let mut d = dub(&[("intensity", 0.3)]);
    let mut x = vec![0.0f32; 48_000];
    x[0] = 0.5;
    run(&mut d, &x, 256);
    d.set_param("hold", 1.0);
    let mut y = run(&mut d, &vec![0.3; 4 * 48_000], 256);
    let late = y[0].split_off(3 * 48_000);
    assert!(energy(&late) > 1e-4, "still going: {}", energy(&late));
    // The constant input went nowhere: what plays is the loop, its DC blocked.
    assert!(late.iter().sum::<f32>().abs() / late.len() as f32 <= 0.01);
}

#[test]
fn the_spring_chirps_the_highs_after_the_lows_and_decays() {
    let mut s = Spring::default();
    s.prepare(SR, SPRING_MS[0]);
    let n = 3 * 48_000;
    let y: Vec<f32> = (0..n).map(|i| s.process(if i == 0 { 1.0 } else { 0.0 })).collect();
    let arrival = |hz: f32| {
        let mut bp = Biquad::design(FilterType::BandPass, hz, 4.0, 0.0, SR);
        let b: Vec<f32> = y[..3000].iter().map(|v| bp.process_sample(*v).abs()).collect();
        b.iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if *v > m.1 { (i, *v) } else { m }).0
    };
    let (low, high) = (arrival(400.0), arrival(3000.0));
    assert!(high > low + 200, "dispersion: 400 Hz at {low}, 3 kHz at {high}");
    assert!(energy(&y[..24_000]) > 1000.0 * energy(&y[2 * 48_000..]), "decays");
    assert!(y.iter().all(|v| v.is_finite()));
    // In the effect: the spring mode rings with the heads off.
    let mut d = dub(&[("mode", mode("spring")), ("spring", 1.0)]);
    let y = run(&mut d, &impulse(48_000), 256);
    assert!(energy(&y[0][2_000..24_000]) > 1e-4);
}

#[test]
fn tiny_signals_end_in_true_silence() {
    for m in ["1+2+3", "1+2+3 + spring"] {
        let mut d = dub(&[("mode", mode(m)), ("intensity", 0.6), ("spring", 1.0)]);
        let mut x = vec![0.0f32; 20 * 48_000];
        x[0] = 1e-20;
        let y = run(&mut d, &x, 512);
        assert!(y.iter().flatten().all(|v| v.is_finite()));
        assert!(y[0][19 * 48_000..].iter().all(|v| *v == 0.0), "{m}");
    }
}

#[test]
fn block_size_does_not_change_a_sample() {
    let params = [("mode", mode("1+3 + spring")), ("intensity", 0.7), ("wow", 0.8), ("noise", 0.5), ("width", 0.6), ("drive", 0.8)];
    let mut rng = Rng::new(4);
    let x: Vec<f32> = (0..96_000).map(|i| if i < 9_000 { 0.4 * rng.bipolar() } else { 0.0 }).collect();
    let want = run(&mut dub(&params), &x, 512);
    for block in [1, 37, 128, 4096] {
        assert!(run(&mut dub(&params), &x, block) == want, "block {block}");
    }
}

#[test]
fn wow_and_hiss_follow_the_timeline_so_a_bounce_wobbles_as_live_does() {
    let params = [("wow", 1.0), ("noise", 1.0), ("intensity", 0.5)];
    let sine: Vec<f32> = (0..48_000).map(|i| (i as f32 * TAU * 300.0 / SR).sin() * 0.3).collect();
    let at = |d: &mut Dub, from: i64, x: &[f32], block: usize| {
        let mut out = Vec::new();
        for (k, chunk) in x.chunks(block).enumerate() {
            d.set_transport(&Transport { playing: true, tempo: 120.0, samples: from + (k * block) as i64, ..Transport::default() });
            let mut io = vec![chunk.to_vec(), chunk.to_vec()];
            d.process(&mut io, chunk.len());
            out.extend_from_slice(&io[0]);
        }
        out
    };
    let a = at(&mut dub(&params), 96_000, &sine, 1024);
    let b = at(&mut dub(&params), 96_000, &sine, 256);
    assert!(a == b);
    let c = at(&mut dub(&params), 0, &sine, 256);
    assert!(a != c, "another place on the timeline, another wobble");
    let plain = at(&mut dub(&[("intensity", 0.5)]), 96_000, &sine, 256);
    assert!(a != plain, "it wobbles");
}

#[test]
fn the_reading_shows_the_sound_moving_along_the_tape() {
    let mut d = dub(&[("mode", mode("1+2+3"))]);
    let d1 = (head_ms(0.5) * 0.001 * SR) as usize;
    run(&mut d, &impulse(d1 / 4), 64);
    let r = d.reading();
    assert_eq!(r.heads, [true, true, true]);
    let at = |r: &DubReading| r.tape.iter().position(|v| *v > 0.05);
    let a = at(&r).expect("on the tape");
    run(&mut d, &vec![0.0; d1 / 2], 64);
    let b = at(&d.reading()).expect("still on the tape");
    assert!(b > a && (b - a).abs_diff(CELLS_PER_HEAD / 2) <= 1, "{a} -> {b}");
    assert!((r.head_ms - head_ms(0.5)).abs() < 0.1);
}

/// Timing for the report: every head, the spring, wow and noise, 128-frame blocks at 48 kHz.
#[test]
#[ignore = "a measurement, not a check: cargo test --release -- --ignored --nocapture dub_cpu"]
fn dub_cpu() {
    let mut d = dub(&[("mode", mode("1+2+3 + spring")), ("intensity", 0.7), ("wow", 0.5), ("noise", 0.3), ("width", 0.5)]);
    let mut rng = Rng::new(1);
    let x: Vec<f32> = (0..128).map(|_| 0.3 * rng.bipolar()).collect();
    let blocks = 48_000 * 20 / 128;
    let start = std::time::Instant::now();
    for _ in 0..blocks {
        let mut io = vec![x.clone(), x.clone()];
        d.process(&mut io, 128);
    }
    let audio = blocks as f64 * 128.0 / 48_000.0;
    println!("tg-dub at full load: {:.2}% of one core", 100.0 * start.elapsed().as_secs_f64() / audio);
}
