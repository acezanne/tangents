use super::*;
use crate::util::Rng;
use std::time::{Duration, Instant};

const SR: f32 = 48_000.0;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut r = Rng::new(seed);
    (0..n).map(|_| r.bipolar() * 0.5).collect()
}

/// A plugin, prepared, with `params`.
fn space(offline: bool, params: &[(&str, f32)]) -> Space {
    let mut s = Space::new();
    s.set_offline(offline);
    for (id, v) in params {
        assert!(s.set_param(id, *v), "{id}");
    }
    s.prepare(SR, 512, 2);
    if !offline {
        until_built(&mut s);
    }
    s
}

/// Waits for the worker's first build (realtime: the effect is dry until it comes).
fn until_built(s: &mut Space) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while s.cur.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
        s.take_ready();
    }
    assert!(s.cur.is_some(), "built");
}

/// `x` (left, right) through `s` in blocks of `block`.
fn run(s: &mut Space, x: [&[f32]; 2], block: usize) -> [Vec<f32>; 2] {
    let mut out = [x[0].to_vec(), x[1].to_vec()];
    let n = x[0].len();
    let mut at = 0;
    while at < n {
        let m = block.min(n - at);
        let mut io = vec![out[0][at..at + m].to_vec(), out[1][at..at + m].to_vec()];
        s.process(&mut io, m);
        s.idle();
        out[0][at..at + m].copy_from_slice(&io[0]);
        out[1][at..at + m].copy_from_slice(&io[1]);
        at += m;
    }
    out
}

/// Publishes a two-tap stereo response under a number of its own (tests run side by side).
fn two_taps(number: u32) -> Arc<SpaceIr> {
    let mut l = vec![0.0f32; 200];
    l[0] = 1.0;
    l[100] = 0.5;
    let (ir, _) = ir::prepare(SR, vec![l.clone(), l], None).expect("a response");
    let ir = Arc::new(ir);
    publish(number, Some(Arc::clone(&ir)));
    ir
}

#[test]
fn registered_with_every_parameter_and_no_latency() {
    let mut p = crate::create("tg-space").expect("tg-space");
    p.prepare(SR, 256, 2);
    assert_eq!(p.info().id, "tg-space");
    assert_eq!(p.latency(), 0);
    for id in ["space", "size", "decay", "length", "pre_delay", "low_cut", "high_cut", "width", "mix"] {
        assert!(p.param(id).is_some(), "{id}");
    }
    assert_eq!(p.param("space"), Some(ir::DEFAULT_SPACE as f32));
}

#[test]
fn an_impulse_comes_back_at_once_as_the_response() {
    two_taps(50_001);
    let mut s = space(true, &[("space", 50_001.0), ("mix", 100.0)]);
    let mut x = vec![0.0f32; 400];
    x[0] = 1.0;
    let y = run(&mut s, [&x, &x], 64);
    // Normalised: 1² + 0.5² over each output.
    let g = 1.0 / 1.25f32.sqrt();
    assert!((y[0][0] - g).abs() < 1e-5, "{}", y[0][0]);
    assert!((y[0][100] - 0.5 * g).abs() < 1e-5);
    assert!(y[0][1..100].iter().all(|v| v.abs() < 1e-6));
    for (l, r) in y[0].iter().zip(&y[1]) {
        assert!((l - r).abs() < 1e-6);
    }
}

#[test]
fn pre_delay_delays_the_wet_only() {
    two_taps(50_002);
    let mut s = space(true, &[("space", 50_002.0), ("mix", 50.0), ("pre_delay", 10.0)]);
    let mut x = vec![0.0f32; 1000];
    x[0] = 1.0;
    let y = run(&mut s, [&x, &x], 128);
    let g = 1.0 / 1.25f32.sqrt();
    assert!((y[0][0] - 0.5).abs() < 1e-6, "the dry half at once");
    assert!((y[0][480] - 0.5 * g).abs() < 1e-4, "the wet 10 ms later: {}", y[0][480]);
}

#[test]
fn no_mix_is_exactly_dry() {
    let mut s = space(true, &[("mix", 0.0)]);
    let x = noise(5000, 1);
    let y = run(&mut s, [&x, &x], 100);
    assert_eq!(y[0], x);
}

#[test]
fn bounce_equals_live_and_block_size_does_not_matter() {
    let params = [
        ("space", 3.0),
        ("size", 0.7),
        ("decay", 0.4),
        ("pre_delay", 12.0),
        ("low_cut", 80.0),
        ("high_cut", 9000.0),
        ("width", 150.0),
        ("mix", 40.0),
    ];
    let (xl, xr) = (noise(30_000, 1), noise(30_000, 2));
    let bounce = run(&mut space(true, &params), [&xl, &xr], 512);
    let live = run(&mut space(false, &params), [&xl, &xr], 128);
    let odd = run(&mut space(false, &params), [&xl, &xr], 37);
    for (a, b) in bounce.iter().flatten().zip(live.iter().flatten()) {
        assert!((a - b).abs() < 1e-6, "{a} against {b}");
    }
    for (a, b) in odd.iter().flatten().zip(live.iter().flatten()) {
        assert!((a - b).abs() < 1e-6, "{a} against {b}");
    }
}

#[test]
fn the_tail_rings_then_dies_within_the_reported_tail() {
    let mut s = space(true, &[("space", 1.0), ("mix", 100.0)]);
    let mut x = vec![0.0f32; 4 * 48_000];
    x[0] = 1.0;
    let y = run(&mut s, [&x, &x], 256);
    let tail = s.tail_samples();
    assert!(tail < x.len());
    assert!(y[0][100..4800].iter().any(|v| v.abs() > 1e-3), "it rings");
    assert!(y[0][tail..].iter().all(|v| *v == 0.0), "and stops");
}

#[test]
fn bad_input_gives_finite_output() {
    let mut s = space(false, &[("mix", 100.0)]);
    let mut x = noise(4000, 3);
    x[10] = f32::NAN;
    x[20] = f32::INFINITY;
    x[30] = 1e-40;
    let y = run(&mut s, [&x, &x], 128);
    assert!(y.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn a_space_not_published_is_dry_until_it_is() {
    let n = 50_003;
    let mut s = space(false, &[("space", n as f32), ("mix", 100.0)]);
    let x = noise(2048, 4);
    let y = run(&mut s, [&x, &x], 128);
    assert!(y.iter().flatten().all(|v| *v == 0.0), "no response: nothing wet");
    two_taps(n);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut heard = false;
    while !heard && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        heard = run(&mut s, [&x, &x], 128).iter().flatten().any(|v| *v != 0.0);
    }
    assert!(heard, "the worker picked it up");
    publish(n, None);
}

/// The largest second difference in `y`: tiny for a low sine at any level, about the size of
/// the jump at a click.
fn steepest(y: &[f32]) -> f32 {
    y.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn reshaping_while_playing_swaps_without_a_click() {
    let mut s = space(false, &[("space", 2.0), ("mix", 100.0)]);
    // 300 Hz: a whole number of periods in every piece fed below (160 samples each).
    let sine: Vec<f32> = (0..48_000).map(|i| (i as f32 * std::f32::consts::TAU * 300.0 / SR).sin() * 0.5).collect();
    let before = run(&mut s, [&sine, &sine], 128);
    let calm = steepest(&before[0][24_000..]);
    s.set_param("decay", 0.9);
    s.set_param("size", 0.8);
    let first = s.cur.as_ref().map(|b| b.req);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut swapped = Vec::new();
    while Instant::now() < deadline && s.cur.as_ref().map(|b| b.req) == first {
        std::thread::sleep(Duration::from_millis(2));
        swapped.extend(run(&mut s, [&sine[..1280], &sine[..1280]], 128)[0].iter().copied());
    }
    assert!(s.cur.as_ref().map(|b| b.req) != first, "swapped");
    let after = run(&mut s, [&sine, &sine], 128);
    let settled = steepest(&after[0][24_000..]);
    swapped.extend(&after[0][..24_000]);
    // A sine through either space moves at most so fast; a click would jump.
    let jump = steepest(&swapped);
    assert!(jump < 2.0 * calm.max(settled), "{jump} against {calm} before and {settled} after");
    assert!(s.old.is_none(), "the fade is over");
}

#[test]
fn offline_reshapes_at_most_every_gap_and_deterministically() {
    let render = || {
        let mut s = space(true, &[("space", 1.0), ("mix", 100.0)]);
        let x = noise(48_000, 5);
        let mut out = Vec::new();
        for (i, chunk) in x.chunks(480).enumerate() {
            s.set_param("decay", 0.3 + 0.004 * i as f32);
            let mut io = vec![chunk.to_vec(), chunk.to_vec()];
            s.process(&mut io, chunk.len());
            s.idle();
            out.extend(io.swap_remove(0));
        }
        out
    };
    assert_eq!(render(), render());
}

#[test]
fn width_zero_is_mono_and_mono_io_works() {
    let mut s = space(true, &[("space", 4.0), ("mix", 100.0), ("width", 0.0)]);
    let (xl, xr) = (noise(6000, 1), noise(6000, 2));
    let y = run(&mut s, [&xl, &xr], 256);
    for (a, b) in y[0].iter().zip(&y[1]) {
        assert!((a - b).abs() < 1e-6);
    }
    let mut m = Space::new();
    m.prepare(SR, 256, 1);
    until_built(&mut m);
    let mut io = vec![noise(256, 9)];
    m.process(&mut io, 256);
    assert!(io[0].iter().all(|v| v.is_finite()));
}

/// Timing for the report: building a 12 s true-stereo response from 96 kHz at 48 kHz, reshaped.
#[test]
#[ignore = "a measurement, not a check: cargo test --release -- --ignored --nocapture build_time"]
fn build_time_for_twelve_seconds_true_stereo() {
    let base = Arc::new(SpaceIr { rate: 96_000.0, channels: (0..4).map(|c| noise(12 * 96_000, c)).collect() });
    let req = Request { space: 9_999, rate: SR, shape: ir::Shape { size: 0.6, decay: 0.4, length: 12.0 } };
    let t = Instant::now();
    let b = build(Some(&base), req);
    let conv = b.conv.as_ref().expect("built");
    println!(
        "12 s true stereo, 96 -> 48 kHz, reshaped: built in {:?}; kernel {} MiB, state {} MiB",
        t.elapsed(),
        conv.kernel.bytes() >> 20,
        conv.bytes() >> 20
    );
}
