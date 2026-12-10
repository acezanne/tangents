use super::*;

const SR: f32 = 48_000.0;

fn duck(params: &[(&str, f32)]) -> Duck {
    let mut d = Duck::new();
    for (id, v) in params {
        assert!(d.set_param(id, *v), "{id}");
    }
    d.prepare(SR, 512, 2);
    d
}

/// The gain over `frames` of ones, in blocks of `block`, with hits at the given absolute
/// samples (velocity), each handed over `ahead` samples early (as the host does).
fn gains(d: &mut Duck, frames: usize, block: usize, hits: &[(usize, u8)], ahead: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let mut told = vec![false; hits.len()];
    let mut pos = 0;
    while pos < frames {
        let n = block.min(frames - pos);
        for (i, (at, v)) in hits.iter().enumerate() {
            if !told[i] && *at < pos + n + ahead {
                told[i] = true;
                d.note_on(at.saturating_sub(pos), 36, *v);
            }
        }
        let mut io = vec![vec![1.0; n], vec![1.0; n]];
        d.process(&mut io, n);
        assert_eq!(io[0], io[1], "linked");
        out.extend_from_slice(&io[0]);
        pos += n;
    }
    out
}

fn ms(x: f32) -> usize {
    (x * SR / 1000.0) as usize
}

fn db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}

#[test]
fn a_hit_ducks_by_the_depth_and_comes_back_over_the_release() {
    // 12 dB, 100 ms, linear.
    let mut d = duck(&[("depth", 0.5), ("release", 0.411_4), ("curve", 0.5), ("velocity", 0.0)]);
    let rel = d.release_samples() as usize;
    assert!((rel as f32 - ms(100.0) as f32).abs() < 200.0, "{rel}");
    let g = gains(&mut d, ms(300.0), 256, &[(1000, 127)], ms(32.0));
    assert_eq!(g[999], 1.0, "nothing before the hit");
    let peak = g[1000 + ms(1.0)];
    assert!((db(peak) + 12.0).abs() < 0.1, "{}", db(peak));
    // Linear in the reduction: half way back, half the dB.
    let half = g[1000 + ms(1.0) + rel / 2];
    assert!((db(half) + 6.0).abs() < 0.3, "{}", db(half));
    assert_eq!(g[1000 + ms(1.0) + rel + 2], 1.0, "back");
}

#[test]
fn the_ramp_is_never_a_click_and_the_onset_anticipates_or_swells() {
    let mut d = duck(&[("depth", std::f32::consts::FRAC_1_SQRT_2)]);
    let g = gains(&mut d, ms(50.0), 128, &[(2000, 127)], ms(32.0));
    let steps = g.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(steps < 0.07, "at least a 1 ms ramp: {steps}");
    // Anticipation: 30 ms early, all the way down on the hit.
    let mut d = duck(&[("depth", std::f32::consts::FRAC_1_SQRT_2), ("onset", 0.0)]);
    let g = gains(&mut d, ms(80.0), 128, &[(ms(40.0), 127)], ms(32.0));
    let start = g.iter().position(|v| *v < 1.0).unwrap();
    assert!((start as i64 - ms(10.0) as i64).abs() <= 2, "starts 30 ms before the hit: {start}");
    assert!((db(g[ms(40.0)]) + 24.0).abs() < 0.1, "down on the hit");
    // An attack: still on its way 30 ms after the hit.
    let mut d = duck(&[("depth", std::f32::consts::FRAC_1_SQRT_2), ("onset", 1.0)]);
    let g = gains(&mut d, ms(150.0), 128, &[(ms(10.0), 127)], ms(32.0));
    assert_eq!(g[ms(10.0) - 1], 1.0);
    let mid = db(g[ms(40.0)]);
    assert!(mid > -14.0 && mid < -10.0, "half way at 30 of 60 ms: {mid}");
}

#[test]
fn the_same_hits_duck_alike_whatever_the_block() {
    let hits = [(500, 127), (ms(120.0), 90), (ms(250.0), 40)];
    let a = gains(&mut duck(&[("onset", 0.1)]), ms(400.0), 64, &hits, ms(32.0));
    let b = gains(&mut duck(&[("onset", 0.1)]), ms(400.0), 1024, &hits, ms(32.0));
    assert_eq!(a, b);
}

#[test]
fn velocity_scales_the_depth_and_the_note_filters() {
    let mut d = duck(&[("depth", std::f32::consts::FRAC_1_SQRT_2), ("velocity", 100.0)]);
    let g = gains(&mut d, ms(20.0), 256, &[(100, 64)], 0);
    assert!((db(g[100 + ms(1.0)]) + 24.0 * 64.0 / 127.0).abs() < 0.2, "{}", db(g[100 + ms(1.0)]));
    let mut d = duck(&[("note", 38.0)]);
    let g = gains(&mut d, ms(20.0), 256, &[(100, 127)], 0);
    assert!(g.iter().all(|v| *v == 1.0), "36 is not the snare");
}

#[test]
fn a_synced_release_is_a_note_value_and_the_top_is_silence() {
    let mut d = duck(&[("sync", 1.0), ("release", 1.0 / 6.0)]);
    d.set_transport(&Transport { tempo: 120.0, ..Transport::default() });
    assert_eq!(d.release_samples() as usize, ms(250.0), "an 1/8 at 120");
    let mut d = duck(&[("depth", 1.0), ("hold", 10.0)]);
    let g = gains(&mut d, ms(20.0), 256, &[(10, 127)], 0);
    assert_eq!(g[10 + ms(5.0)], 0.0, "silent while held");
    assert!(d.reading().hits == 1 && d.reading().ring.iter().any(|v| *v > MAX_DEPTH_DB));
}

#[test]
fn the_curve_runs_from_snappy_through_linear_to_an_s() {
    assert!(curve(0.5, 0.0) < 0.2 && (curve(0.5, 0.5) - 0.5).abs() < 1e-6 && (curve(0.5, 1.0) - 0.5).abs() < 1e-6);
    assert!(curve(0.9, 1.0) > curve(0.9, 0.5), "stays down longer");
    assert!(curve(0.1, 1.0) < curve(0.1, 0.5), "and comes back at the end");
    assert_eq!((curve(1.0, 0.3), curve(0.0, 0.8)), (1.0, 0.0));
}

#[test]
fn only_the_lows_duck_with_the_split_and_none_is_the_input() {
    let mut d = duck(&[("low", 120.0), ("depth", 1.0), ("hold", 100.0)]);
    let n = ms(100.0);
    let hi: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * 4000.0 * i as f32 / SR).sin()).collect();
    d.note_on(0, 36, 127);
    let mut io = vec![hi.clone(), hi.clone()];
    d.process(&mut io, n);
    let kept = io[0][ms(20.0)..].iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert!(kept > 0.9, "4 kHz passes: {kept}");
    let lo: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * 40.0 * i as f32 / SR).sin()).collect();
    let mut d = duck(&[("low", 400.0), ("depth", 1.0), ("hold", 100.0)]);
    d.note_on(0, 36, 127);
    let mut io = vec![lo.clone(), lo];
    d.process(&mut io, n);
    let left = io[0][ms(40.0)..].iter().map(|v| v.abs()).fold(0.0f32, f32::max);
    assert!(left < 0.2, "40 Hz ducked: {left}");
    // No hit: untouched.
    let mut d = duck(&[("low", 120.0)]);
    let mut io = vec![hi.clone(), hi.clone()];
    d.process(&mut io, n);
    assert_eq!(io[0], hi);
}

#[test]
fn it_costs_little() {
    // Ten seconds of stereo, a hit every quarter at 120, the low split on: well under 1% of
    // real time (release builds; generous for slow machines).
    let mut d = duck(&[("low", 120.0), ("onset", 0.2)]);
    let n = 10 * SR as usize;
    let mut io = vec![vec![0.3f32; 512], vec![0.3f32; 512]];
    let t = std::time::Instant::now();
    let mut pos = 0;
    while pos < n {
        if pos % 24_000 < 512 {
            d.note_on(0, 36, 120);
        }
        d.process(&mut io, 512);
        pos += 512;
    }
    let took = t.elapsed().as_secs_f64();
    assert!(took < 0.1, "{took:.4} s for 10 s");
}
