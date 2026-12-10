use super::*;
use crate::util::Rng;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut r = Rng::new(seed);
    (0..n).map(|_| r.bipolar()).collect()
}

/// Plain convolution, in f64.
fn direct(x: &[f32], h: &[f32]) -> Vec<f32> {
    (0..x.len()).map(|n| (0..h.len().min(n + 1)).map(|k| f64::from(x[n - k]) * f64::from(h[k])).sum::<f64>() as f32).collect()
}

/// `x` (left, right) through `conv` in blocks of `block`.
fn run(conv: &mut Conv, x: [&[f32]; 2], block: usize) -> [Vec<f32>; 2] {
    let n = x[0].len();
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut at = 0;
    while at < n {
        let m = block.min(n - at);
        conv.process([&x[0][at..at + m], &x[1][at..at + m]], [&mut l[at..at + m], &mut r[at..at + m]], m);
        at += m;
    }
    [l, r]
}

fn close(a: &[f32], b: &[f32], what: &str) {
    let peak = b.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x - y).abs() <= 2e-5 * peak.max(1.0) * 4.0, "{what}: sample {i}: {x} against {y}");
    }
}

#[test]
fn matches_plain_convolution_at_every_length_with_no_latency() {
    // Lengths about every boundary: inside the direct part, the head, the tail, a partial last
    // partition.
    for len in [1, 10, H, H + 1, 300, 2 * T - 1, 2 * T, 2 * T + 1, 2 * T + 3 * T + 17, 9000] {
        let h = noise(len, 7 + len as u32);
        let k = Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)]));
        let mut c = Conv::new(k);
        let x = noise(len + 3 * T + 100, 3);
        let y = run(&mut c, [&x, &x], 128);
        close(&y[0], &direct(&x, &h), &format!("length {len}"));
        close(&y[1], &direct(&x, &h), &format!("length {len}, right"));
    }
}

#[test]
fn the_first_sample_already_carries_the_first_tap() {
    let h = vec![0.75, 0.25];
    let mut c = Conv::new(Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)])));
    let (mut l, mut r) = ([0.0f32; 3], [0.0f32; 3]);
    c.process([&[1.0, 0.0, 0.0], &[0.0, 0.0, 0.0]], [&mut l, &mut r], 3);
    assert_eq!(l, [0.75, 0.25, 0.0]);
    assert_eq!(r, [0.0; 3]);
}

#[test]
fn block_size_does_not_change_a_sample() {
    let h = noise(6000, 11);
    let k = Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)]));
    let (xl, xr) = (noise(20_000, 1), noise(20_000, 2));
    let want = run(&mut Conv::new(Arc::clone(&k)), [&xl, &xr], 128);
    for block in [1, 7, 64, 333, 1024, 4096] {
        let got = run(&mut Conv::new(Arc::clone(&k)), [&xl, &xr], block);
        assert!(got == want, "block {block}");
    }
}

#[test]
fn true_stereo_crosses_each_input_to_each_output() {
    let (ll, lr, rl, rr) = (noise(3000, 1), noise(3000, 2), noise(3000, 3), noise(3000, 4));
    let k = Arc::new(Kernel::new(&[(0, 0, &ll), (0, 1, &lr), (1, 0, &rl), (1, 1, &rr)]));
    let (xl, xr) = (noise(8000, 5), noise(8000, 6));
    let y = run(&mut Conv::new(k), [&xl, &xr], 100);
    let add = |a: Vec<f32>, b: Vec<f32>| a.iter().zip(&b).map(|(a, b)| a + b).collect::<Vec<f32>>();
    close(&y[0], &add(direct(&xl, &ll), direct(&xr, &rl)), "left");
    close(&y[1], &add(direct(&xl, &lr), direct(&xr, &rr)), "right");
}

#[test]
fn reset_forgets_everything() {
    let h = noise(5000, 9);
    let k = Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)]));
    let x = noise(9000, 4);
    let mut c = Conv::new(Arc::clone(&k));
    run(&mut c, [&x, &x], 256);
    c.reset();
    let again = run(&mut c, [&x, &x], 256);
    assert!(again == run(&mut Conv::new(k), [&x, &x], 256));
}

#[test]
fn the_work_is_spread_evenly_across_blocks() {
    // A 4 s response at 48 kHz: the most any head block does is close to the mean.
    let h = noise(4 * 48_000, 2);
    let k = Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)]));
    let mut c = Conv::new(k);
    let x = noise(H, 1);
    let mut works = Vec::new();
    let (mut l, mut r) = (vec![0.0; H], vec![0.0; H]);
    for _ in 0..(8 * T / H) {
        c.process([&x, &x], [&mut l, &mut r], H);
        works.push(c.work);
    }
    let steady = &works[2 * STEPS..];
    let mean = steady.iter().sum::<u64>() as f64 / steady.len() as f64;
    let max = *steady.iter().max().unwrap_or(&0) as f64;
    assert!(max <= 1.1 * mean, "max {max} against mean {mean}");
}

#[test]
fn silence_stays_silent_and_finite() {
    let h = noise(5000, 9);
    let mut c = Conv::new(Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)])));
    let x = vec![0.0; 10_000];
    let y = run(&mut c, [&x, &x], 512);
    assert!(y.iter().flatten().all(|v| *v == 0.0));
}

/// Timing for the report: a 4 s stereo response at 48 kHz in 128-frame blocks.
#[test]
#[ignore = "a measurement, not a check: cargo test --release -- --ignored --nocapture cpu"]
fn cpu_for_four_seconds_stereo_at_48k() {
    let h = noise(4 * 48_000, 2);
    let k = Arc::new(Kernel::new(&[(0, 0, &h), (1, 1, &h)]));
    let mut c = Conv::new(Arc::clone(&k));
    let x = noise(128, 1);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    let blocks = 48_000 * 20 / 128;
    let mut worst = std::time::Duration::ZERO;
    let start = std::time::Instant::now();
    for _ in 0..blocks {
        let t = std::time::Instant::now();
        c.process([&x, &x], [&mut l, &mut r], 128);
        worst = worst.max(t.elapsed());
    }
    let total = start.elapsed();
    let audio = blocks as f64 * 128.0 / 48_000.0;
    println!(
        "4 s stereo at 48 kHz, 128 frames: {:.2}% of one core on average, worst block {:?} of {:.2} ms; kernel {} KiB, state {} KiB",
        100.0 * total.as_secs_f64() / audio,
        worst,
        128.0 / 48.0,
        k.bytes() >> 10,
        c.bytes() >> 10
    );
}
