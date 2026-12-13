use super::*;

/// 48 points a beat, as the host samples signals.
const BPP: f64 = 1.0 / 48.0;
const LO: f64 = -0.5;
const HI: f64 = 1.5;

fn run(src: &[f32], p: Physics) -> Vec<f32> {
    let mut out = vec![0.0; src.len()];
    path(src, BPP, &p, LO, HI, &mut out);
    out
}

fn ph(gravity: f32, inertia: f32, friction: f32, attraction: f32) -> Physics {
    Physics { gravity, inertia, friction, attraction }
}

/// 0.2 for `beats`, then 0.8 for `beats`.
fn step(beats: f64) -> Vec<f32> {
    let n = (beats / BPP) as usize;
    (0..2 * n).map(|k| if k < n { 0.2 } else { 0.8 }).collect()
}

/// Up and down between 0 and 1, each way `half` beats, `cycles` times.
fn zigzag(half: f64, cycles: usize) -> Vec<f32> {
    let n = (half / BPP) as usize;
    (0..2 * n * cycles)
        .map(|k| {
            let u = (k % (2 * n)) as f32 / n as f32;
            if u <= 1.0 { u } else { 2.0 - u }
        })
        .collect()
}

fn sine(beats: f64, period: f64) -> Vec<f32> {
    let n = (beats / BPP) as usize;
    (0..n).map(|k| (0.5 + 0.4 * (std::f64::consts::TAU * k as f64 * BPP / period).sin()) as f32).collect()
}

/// Swings of the ball around `level` after point `from`: its turning points more than half a
/// percent of the range away from it.
fn crossings(y: &[f32], level: f32, from: usize) -> usize {
    y[from..].windows(3).filter(|w| (w[1] - w[0]) * (w[2] - w[1]) < 0.0 && (w[1] - level).abs() > 0.006).count()
}

fn max(y: &[f32]) -> f32 {
    y.iter().copied().fold(f32::MIN, f32::max)
}

fn min(y: &[f32]) -> f32 {
    y.iter().copied().fold(f32::MAX, f32::min)
}

fn mean(y: &[f32]) -> f32 {
    y.iter().sum::<f32>() / y.len() as f32
}

#[test]
fn all_defaults_are_the_curve_bit_for_bit() {
    let src = zigzag(0.5, 4);
    assert!(Physics::default().is_default());
    assert_eq!(run(&src, Physics::default()), src);
    let mut out = vec![0.0; src.len()];
    periodic_path(&src, BPP, |_| Physics::default(), LO, HI, &mut out);
    assert_eq!(out, src);
    // Not default once anything moves.
    assert!(!ph(0.0, 0.0, 0.3, 1.0).is_default());
}

#[test]
fn without_inertia_and_with_full_attraction_the_ball_is_rigid() {
    let src = zigzag(0.25, 4);
    // Friction and gravity do nothing to a rigid ball.
    for p in [ph(0.0, 0.0, 0.1, 1.0), ph(1.0, 0.0, 0.9, 1.0), ph(-1.0, 0.0, 0.0, 1.0)] {
        let out = run(&src, p);
        let err = src.iter().zip(&out).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 1e-6, "{p:?}: {err}");
    }
}

#[test]
fn inertia_lags_and_overshoots_at_a_step_more_the_heavier() {
    let src = step(4.0);
    let at = src.len() / 2;
    let mut last_over = 0.0;
    for i in [0.3, 0.5, 0.8] {
        let y = run(&src, ph(0.0, i, DEFAULT_FRICTION, 1.0));
        // Just after the step it is still on its way.
        assert!(y[at + 2] < 0.75, "inertia {i}: lags ({})", y[at + 2]);
        let over = max(&y[at..]) - 0.8;
        assert!(over > 0.01, "inertia {i}: overshoots ({over})");
        // It gets there.
        assert!((y[src.len() - 1] - 0.8).abs() < 0.05, "inertia {i}: settles ({})", y[src.len() - 1]);
        last_over = over;
    }
    assert!(last_over > 0.0);
    // Heavier: later to reach the middle.
    let reach = |i: f32| run(&src, ph(0.0, i, DEFAULT_FRICTION, 1.0))[at..].iter().position(|v| *v > 0.5).unwrap();
    assert!(reach(0.3) < reach(0.5) && reach(0.5) < reach(0.8));
}

#[test]
fn at_a_bend_the_ball_leaves_along_the_tangent_and_swings_back() {
    // A peak: up for two beats, down for two.
    let src = zigzag(2.0, 2);
    let y = run(&src, ph(0.0, 0.5, 0.2, 1.0));
    let peak = (2.0 / BPP) as usize;
    // Past the peak it carries on up for a while (the old tangent), above the curve.
    assert!(y[peak + 6] > y[peak], "still rising after the bend");
    assert!(max(&y) > 1.0, "overshoots the top: {}", max(&y));
    // Then it comes back under the curve's next stretch.
    let back = (3.0 / BPP) as usize;
    assert!((y[back] - src[back]).abs() < 0.25, "back near the curve: {} vs {}", y[back], src[back]);
    // On a long slope it rides with a lag, not off the curve.
    let ramp: Vec<f32> = (0..400).map(|k| k as f32 / 400.0).collect();
    let r = run(&ramp, ph(0.0, 0.5, DEFAULT_FRICTION, 1.0));
    assert!((r[300] - ramp[300]).abs() < 0.05);
}

#[test]
fn friction_takes_the_ringing_away() {
    let src = step(8.0);
    let at = src.len() / 2;
    let rings = |f: f32| crossings(&run(&src, ph(0.0, 0.5, f, 1.0)), 0.8, at);
    let (springy, middle, sluggish) = (rings(0.05), rings(DEFAULT_FRICTION), rings(0.95));
    assert!(springy >= 6, "low friction rings on: {springy}");
    assert!(middle <= 3, "the default rings once or twice: {middle}");
    assert!(sluggish <= 1, "high friction glides: {sluggish}");
    // A sluggish ball takes much longer to get there.
    let reach = |f: f32| run(&src, ph(0.0, 0.5, f, 1.0))[at..].iter().position(|v| *v > 0.7).unwrap_or(usize::MAX);
    assert!(reach(0.95) > 3 * reach(DEFAULT_FRICTION), "{} vs {}", reach(0.95), reach(DEFAULT_FRICTION));
}

#[test]
fn gravity_sags_and_floats_also_without_inertia() {
    let flat = vec![0.5f32; 48 * 8];
    for i in [0.0, 0.4] {
        let down = run(&flat, ph(-0.6, i, DEFAULT_FRICTION, 0.6));
        let up = run(&flat, ph(0.6, i, DEFAULT_FRICTION, 0.6));
        let end = flat.len() - 1;
        assert!(down[end] < 0.45, "inertia {i}: sags ({})", down[end]);
        assert!(up[end] > 0.55, "inertia {i}: floats ({})", up[end]);
        assert!((down[end] - 0.5 + up[end] - 0.5).abs() < 1e-4, "symmetric");
    }
    // At full attraction a heavier ball sags too; a weaker magnet lets it sag further.
    let sag = |a: f32| 0.5 - run(&flat, ph(-0.5, 0.5, DEFAULT_FRICTION, a))[flat.len() - 1];
    assert!(sag(1.0) > 0.02 && sag(0.5) > sag(1.0), "{} {}", sag(1.0), sag(0.5));
    // Strong gravity on a weak magnet: it falls to the edge.
    let fall = run(&flat, ph(-1.0, 0.3, DEFAULT_FRICTION, 0.2));
    assert!(fall[flat.len() - 1] < -0.4, "fell: {}", fall[flat.len() - 1]);
}

#[test]
fn a_ball_dropped_off_a_plateau_is_caught_again() {
    // Low, then a high plateau, then the curve comes back down.
    let n = 48 * 4;
    let src: Vec<f32> = (0..3 * n).map(|k| if (n..2 * n).contains(&k) { 0.9 } else { 0.0 }).collect();
    let p = ph(-1.0, 0.5, 0.4, 0.8);
    let y = run(&src, p);
    let plateau = &y[n + n / 4..2 * n];
    assert!(mean(plateau) < 0.55, "does not hold the plateau: {}", mean(plateau));
    let low = &y[3 * n - 48..];
    assert!((mean(low) - mean(&y[n - 48..n])).abs() < 0.05, "caught again as before: {} vs {}", mean(low), mean(&y[n - 48..n]));
    assert!(mean(low) > -0.3, "on the curve, sagging: {}", mean(low));
}

#[test]
fn without_attraction_the_ball_is_free_and_bounces_softly_at_the_edges() {
    let src = step(4.0);
    let at = src.len() / 2;
    // Nothing pulls it to the new level.
    let y = run(&src, ph(0.0, 0.5, DEFAULT_FRICTION, 0.0));
    assert!((y[src.len() - 1] - 0.2).abs() < 0.1, "stays: {}", y[src.len() - 1]);
    assert!((y[at] - 0.2).abs() < 0.02);
    // Gravity drops it to the floor, where it bounces and settles.
    let y = run(&vec![0.5; 48 * 8], ph(-1.0, 0.6, 0.1, 0.0));
    assert!(min(&y) >= LO as f32 && max(&y) <= HI as f32);
    let first = y.iter().position(|v| *v <= LO as f32 + 0.01).expect("reaches the floor");
    assert!(y[first..].iter().any(|v| *v > LO as f32 + 0.02), "bounces back up");
    assert!((y[y.len() - 1] - LO as f32).abs() < 0.02, "settles there");
    // A massless free ball under gravity drifts to the edge.
    let y = run(&vec![0.5; 48 * 4], ph(0.5, 0.0, DEFAULT_FRICTION, 0.0));
    assert!((y[y.len() - 1] - HI as f32).abs() < 0.01);
}

#[test]
fn every_setting_at_every_tempo_and_block_stays_finite_and_in_range() {
    let sources = [zigzag(0.125, 8), step(1.0), sine(4.0, 0.5), (0..400).map(|k| ((k * 7919) % 101) as f32 / 100.0).collect()];
    let levels = [0.0, 0.25, 0.5, 0.75, 1.0];
    let mut count = 0;
    for g in [-1.0, -0.5, 0.0, 0.5, 1.0] {
        for i in [0.0, 0.01, 0.1, 0.5, 1.0] {
            for f in levels {
                for a in levels {
                    let p = ph(g, i, f, a);
                    for src in &sources {
                        let y = run(src, p);
                        assert!(y.iter().all(|v| v.is_finite() && *v >= LO as f32 && *v <= HI as f32), "{p:?}");
                        count += 1;
                    }
                    // The controls thread: real time steps at any tempo (beats = seconds × bps)
                    // and any block.
                    for (bpm, block) in [(40.0, 0.001), (128.0, 0.004), (300.0, 0.05), (174.0, 1.5)] {
                        let mut ball = Ball::riding(0.5, 0.0);
                        for k in 0..200 {
                            let c = if k % 40 < 20 { 0.0 } else { 1.0 };
                            let y = ball.advance(c, block * bpm / 60.0, &p, LO, HI);
                            assert!(y.is_finite() && (LO..=HI).contains(&y) && ball.v.is_finite(), "{p:?} at {bpm}: {y}");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, 5 * 5 * 5 * 5 * sources.len());
    // Nonsense in, sense out.
    let mut ball = Ball::riding(f64::NAN, f64::INFINITY);
    let y = ball.advance(f64::NAN, BPP, &ph(f32::NAN, f32::INFINITY, -3.0, 7.0), LO, HI);
    assert!(y.is_finite());
    assert!(ph(f32::NAN, 2.0, -1.0, 0.5).sane() == ph(0.0, 1.0, 0.0, 0.5));
}

#[test]
fn a_path_is_the_same_whole_or_in_blocks_of_any_size() {
    let src = sine(8.0, 1.5);
    let p = ph(-0.4, 0.6, 0.2, 0.7);
    let whole = run(&src, p);
    for block in [1usize, 7, 64, 333] {
        let mut ball = Ball::riding(f64::from(src[0]), f64::from(src[1] - src[0]) / BPP);
        let mut out = vec![src[0]];
        for chunk in src[1..].chunks(block) {
            for c in chunk {
                out.push(ball.advance(f64::from(*c), BPP, &p, LO, HI) as f32);
            }
        }
        assert_eq!(out, whole, "block {block}");
    }
}

#[test]
fn settings_changed_mid_run_move_the_ball_without_a_jump() {
    let src = sine(8.0, 2.0);
    let half = src.len() / 2;
    let a = ph(0.0, 0.2, 0.2, 1.0);
    let b = ph(-1.0, 0.9, 0.9, 0.3);
    let mut out = vec![0.0; src.len()];
    path_with(&src, BPP, |k| if k < half { a } else { b }, LO, HI, &mut out);
    let biggest = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let source_step = src.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(biggest < 4.0 * source_step + 0.01, "no jump: {biggest} vs {source_step}");
    // A slider swept across its whole range while running, too.
    for p in Param::ALL {
        let (lo, hi) = p.range();
        let base = ph(0.0, 0.5, 0.3, 0.6);
        path_with(&src, BPP, |k| base.with(p, lo + (hi - lo) * k as f32 / src.len() as f32), LO, HI, &mut out);
        let biggest = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(biggest < 0.1, "{p:?}: {biggest}");
    }
}

#[test]
fn a_loop_wraps_seamlessly_once_settled() {
    let src = sine(4.0, 1.0);
    let mut out = vec![0.0; src.len()];
    periodic_path(&src, BPP, |_| ph(0.0, 0.5, 0.4, 1.0), LO, HI, &mut out);
    let wrap = (out[0] - out[src.len() - 1]).abs();
    let usual = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(wrap <= usual * 1.5, "wrap {wrap} vs {usual}");
    // And it is not just the curve.
    assert!(out.iter().zip(&src).any(|(a, b)| (a - b).abs() > 0.02));
}

#[test]
fn params_have_names_ranges_and_indices() {
    for p in Param::ALL {
        assert_eq!(Param::from_index(p.index()), Some(p));
        assert!(!p.name().is_empty());
        let (lo, hi) = p.range();
        assert!(lo < hi && (lo..=hi).contains(&p.default_value()));
    }
    assert_eq!(Param::from_index(4), None);
    assert_eq!(Physics::default().with(Param::Gravity, 3.0).gravity, 1.0);
    assert!((period(0.5) - 1.0).abs() < 1e-12 && period(0.0) == 0.0);
    assert!((zeta(DEFAULT_FRICTION) - (ZETA_LO * ZETA_HI).sqrt()).abs() < 1e-9);
}

/// Writes source and ball for the owner's preset sheet: `TANGENTS_PHYSICS_CSV=<file> cargo test
/// -p soundcraft-mix physics_sheet -- --ignored`.
#[test]
#[ignore]
fn physics_sheet() {
    let Ok(file) = std::env::var("TANGENTS_PHYSICS_CSV") else { return };
    let presets = [
        ("default", Physics::default()),
        ("inertia 0.5", ph(0.0, 0.5, DEFAULT_FRICTION, 1.0)),
        ("inertia 0.5 friction 0.15", ph(0.0, 0.5, 0.15, 1.0)),
        ("inertia 0.8 friction 0.9", ph(0.0, 0.8, 0.9, 1.0)),
        ("inertia 0.3 friction 0.05", ph(0.0, 0.3, 0.05, 1.0)),
        ("gravity -0.6 attraction 0.6", ph(-0.6, 0.0, DEFAULT_FRICTION, 0.6)),
        ("gravity +0.6 inertia 0.5", ph(0.6, 0.5, DEFAULT_FRICTION, 1.0)),
        ("gravity -0.8 inertia 0.5 attr 0.4", ph(-0.8, 0.5, 0.3, 0.4)),
        ("inertia 0.6 attraction 0.2", ph(0.0, 0.6, 0.3, 0.2)),
        ("gravity -0.5 inertia 0.5 friction 0.3", ph(-0.5, 0.5, 0.3, 1.0)),
        ("gravity -0.3 inertia 0.5 attraction 0", ph(-0.3, 0.5, 0.2, 0.0)),
    ];
    let zz = zigzag(1.0, 4);
    let smooth: Vec<f32> = (0..zz.len())
        .map(|k| {
            let t = k as f64 * BPP;
            (0.5 + 0.3 * (t * 0.8).sin() + 0.15 * (t * 2.3).sin()) as f32
        })
        .collect();
    let steps: Vec<f32> = (0..zz.len()).map(|k| [0.1f32, 0.9, 0.3, 1.0, 0.0, 0.6, 0.2, 0.8][(k / 48) % 8]).collect();
    let mut csv = String::from("preset,source,k,t,src,ball\n");
    for (name, p) in presets {
        for (sname, src) in [("zigzag", &zz), ("smooth", &smooth), ("steps", &steps)] {
            for (k, (s, b)) in src.iter().zip(run(src, p)).enumerate() {
                csv.push_str(&format!("{name},{sname},{k},{},{s},{b}\n", k as f64 * BPP));
            }
        }
    }
    std::fs::write(file, csv).unwrap();
}
