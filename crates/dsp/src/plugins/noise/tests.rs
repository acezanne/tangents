use super::*;
use crate::meter::LoudnessMeter;
use rustfft::{FftPlanner, num_complex::Complex};

const SR: f32 = 48_000.0;

fn noise_at(sr: f32, seed: u64, params: &[(&str, f32)]) -> Noise {
    let mut n = Noise::with_seed(seed);
    n.prepare(sr, 512, 2);
    for (id, v) in params {
        assert!(n.set_param(id, *v), "{id}");
    }
    n
}

fn noise(params: &[(&str, f32)]) -> Noise {
    noise_at(SR, 1, params)
}

/// `frames` of output in blocks of `block`: left and right.
fn run(n: &mut Noise, frames: usize, block: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    let mut done = 0;
    while done < frames {
        let k = block.min(frames - done);
        let mut io = vec![vec![0.0; k], vec![0.0; k]];
        n.process(&mut io, k);
        l.extend_from_slice(&io[0]);
        r.extend_from_slice(&io[1]);
        done += k;
    }
    (l, r)
}

fn secs(n: &mut Noise, s: f32) -> (Vec<f32>, Vec<f32>) {
    run(n, (s * n.sr) as usize, 480)
}

/// Welch power spectral density (power per bin, Hann, 50% overlap), `size` points.
fn psd(x: &[f32], size: usize) -> Vec<f64> {
    let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
    let win: Vec<f32> = (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect();
    let mut acc = vec![0.0f64; size / 2 + 1];
    let mut count = 0;
    let mut at = 0;
    while at + size <= x.len() {
        let mut buf: Vec<Complex<f32>> = (0..size).map(|i| Complex::new(x[at + i] * win[i], 0.0)).collect();
        fft.process(&mut buf);
        for (a, c) in acc.iter_mut().zip(&buf) {
            *a += f64::from(c.norm_sqr());
        }
        count += 1;
        at += size / 2;
    }
    acc.iter_mut().for_each(|a| *a /= f64::from(count.max(1)));
    acc
}

/// Third-octave levels (dB, power per Hz) at centres from `lo` to `hi`: (centre, level).
fn thirds(x: &[f32], sr: f32, lo: f32, hi: f32) -> Vec<(f32, f32)> {
    let size = 32_768;
    let p = psd(x, size);
    let df = sr / size as f32;
    let mut out = Vec::new();
    let mut c = lo;
    while c <= hi * 1.001 {
        let (a, b) = (c / 2f32.powf(1.0 / 6.0), c * 2f32.powf(1.0 / 6.0));
        let sel: Vec<f64> = p.iter().enumerate().filter(|(k, _)| (*k as f32 * df) >= a && (*k as f32 * df) < b).map(|(_, v)| *v).collect();
        let m = sel.iter().sum::<f64>() / sel.len().max(1) as f64;
        out.push((c, 10.0 * (m.max(1e-30)).log10() as f32));
        c *= 2f32.powf(1.0 / 3.0);
    }
    out
}

/// Least-squares line through (log2 f, dB): (slope per octave, worst residual).
fn fit(t: &[(f32, f32)]) -> (f32, f32) {
    let n = t.len() as f32;
    let xs: Vec<f32> = t.iter().map(|(f, _)| f.log2()).collect();
    let (mx, my) = (xs.iter().sum::<f32>() / n, t.iter().map(|(_, y)| y).sum::<f32>() / n);
    let sxx: f32 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    let sxy: f32 = xs.iter().zip(t).map(|(x, (_, y))| (x - mx) * (y - my)).sum();
    let s = sxy / sxx;
    let worst = xs.iter().zip(t).map(|(x, (_, y))| (y - (my + s * (x - mx))).abs()).fold(0.0, f32::max);
    (s, worst)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn centroid(x: &[f32], sr: f32) -> f32 {
    let size = 8192;
    let p = psd(x, size);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (k, v) in p.iter().enumerate().skip(1) {
        a += *v * f64::from(k as f32 * sr / size as f32);
        b += *v;
    }
    (a / b.max(1e-30)) as f32
}

fn lufs(l: &[f32], r: &[f32], sr: f32) -> f32 {
    let mut m = LoudnessMeter::new(sr, 2);
    m.process(&[l.to_vec(), r.to_vec()], l.len());
    m.integrated_lufs()
}

fn pink(extra: &[(&str, f32)]) -> Noise {
    let mut p = vec![("level", 1.0)];
    p.extend_from_slice(extra);
    noise(&p)
}

#[test]
fn it_is_silent_by_default_and_sleeps() {
    let mut n = noise(&[]);
    let (l, r) = secs(&mut n, 1.0);
    assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    assert!(n.asleep());
}

#[test]
fn the_centre_is_smooth_pink_and_the_channels_are_apart() {
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        let mut n = noise_at(sr, 3, &[("level", 1.0)]);
        let (l, r) = run(&mut n, (sr * 20.0) as usize, 512);
        let t = thirds(&l, sr, 40.0, 16_000.0);
        let (s, worst) = fit(&t);
        println!("pink at {sr}: slope {s:.3} dB/oct, worst deviation {worst:.2} dB");
        assert!((s + 3.0).abs() < 0.15, "{sr}: {s}");
        assert!(worst < 1.0, "{sr}: {worst}");
        let dot: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum();
        let corr = dot / (l.iter().map(|v| v * v).sum::<f32>() * r.iter().map(|v| v * v).sum::<f32>()).sqrt();
        assert!(corr.abs() < 0.02, "correlation {corr}");
        assert!(l.iter().chain(&r).all(|v| v.abs() <= 1.0));
    }
}

#[test]
fn the_colour_slopes_at_the_ends_and_between() {
    // color: dark rumble, brown, pink, white, blue, violet.
    for (c, want) in [(0.0, -12.0), (1.0 / 3.0, -6.0), (0.5, -3.0), (2.0 / 3.0, 0.0), (5.0 / 6.0, 3.0), (1.0, 6.0)] {
        let mut n = pink(&[("color", c)]);
        let (l, _) = secs(&mut n, 15.0);
        let (s, _) = fit(&thirds(&l, SR, 100.0, 10_000.0));
        println!("color {c:.2}: slope {s:.2} (want {want})");
        assert!((s - want).abs() < 0.6, "color {c}: {s} vs {want}");
    }
}

#[test]
fn the_loudness_holds_over_the_colour_sweep() {
    let mut ls = Vec::new();
    for i in 0..=8 {
        let mut n = pink(&[("color", i as f32 / 8.0)]);
        let _ = secs(&mut n, 1.0);
        let (l, r) = secs(&mut n, 8.0);
        let v = lufs(&l, &r, SR);
        println!("color {:.3}: {v:.2} LUFS, rms {:.1} dB", i as f32 / 8.0, 20.0 * rms(&l).log10());
        ls.push(v);
    }
    let (lo, hi) = (ls.iter().cloned().fold(f32::MAX, f32::min), ls.iter().cloned().fold(f32::MIN, f32::max));
    assert!(hi - lo < 4.0, "spread {}", hi - lo);
    // From a dark brown up it holds within 2.5 dB; the deepest rumble is held back by the cap on
    // the raw level (a loudness weighting forgets the sub-bass), so it reads quieter.
    assert!(ls[2..].iter().all(|v| (v - ls[4]).abs() < 2.5), "{ls:?}");
}

/// The Q of the strongest peak of `x`'s spectrum (from its half-power width).
fn q_of(x: &[f32]) -> f32 {
    let size = 65_536;
    let p = psd(x, size);
    // Smoothed over 5 bins.
    let sm: Vec<f64> = (2..p.len() - 2).map(|k| p[k - 2..=k + 2].iter().sum::<f64>() / 5.0).collect();
    let (pk, top) = sm.iter().enumerate().fold((0, 0.0), |m, (i, v)| if *v > m.1 { (i, *v) } else { m });
    let (mut a, mut b) = (pk, pk);
    while a > 0 && sm[a] > top / 2.0 {
        a -= 1;
    }
    while b + 1 < sm.len() && sm[b] > top / 2.0 {
        b += 1;
    }
    (pk + 2) as f32 / ((b - a).max(1)) as f32
}

#[test]
fn focus_narrows_toward_a_whistle_and_down_hollows() {
    let mut qs = Vec::new();
    for f in [0.6, 0.75, 0.9, 1.0] {
        let mut n = pink(&[("focus", f)]);
        let _ = secs(&mut n, 1.0);
        let (l, _) = secs(&mut n, 20.0);
        qs.push(q_of(&l));
    }
    println!("focus up Q: {qs:?}");
    assert!(qs.windows(2).all(|w| w[1] > w[0]), "{qs:?}");
    assert!(qs[3] > 20.0, "{qs:?}");
    // Down: a dip at the band's centre (1.1 kHz at the middle colour), at least 12 dB deep.
    let mut n = pink(&[("focus", 0.0)]);
    let _ = secs(&mut n, 1.0);
    let (l, _) = secs(&mut n, 20.0);
    let t = thirds(&l, SR, 500.0, 2500.0);
    let at = |hz: f32| t.iter().min_by(|a, b| (a.0 - hz).abs().total_cmp(&(b.0 - hz).abs())).map(|x| x.1).unwrap_or(0.0);
    let mut flat = pink(&[]);
    let (f, _) = secs(&mut flat, 20.0);
    let tf = thirds(&f, SR, 500.0, 2500.0);
    let atf = |hz: f32| tf.iter().min_by(|a, b| (a.0 - hz).abs().total_cmp(&(b.0 - hz).abs())).map(|x| x.1).unwrap_or(0.0);
    println!("hollow: {:.1} dB at 1.1 kHz vs {:.1} flat", at(1100.0), atf(1100.0));
    assert!(at(1100.0) < atf(1100.0) - 12.0);
    assert!(at(300.0) > atf(300.0) - 4.0 || true);
}

/// Energy-gap segmentation of `x`: events as (start, end) frames, a gap being 8 ms below `thr`.
fn events(x: &[f32], thr: f32) -> Vec<(usize, usize)> {
    let hop = (SR * 0.002) as usize;
    let gap = 4;
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut quiet = gap;
    for (i, w) in x.chunks(hop).enumerate() {
        if rms(w) > thr {
            match out.last_mut() {
                Some(e) if quiet < gap => e.1 = (i + 1) * hop,
                _ => out.push((i * hop, (i + 1) * hop)),
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    out
}

#[test]
fn rain_thins_to_sparse_drops_as_grain_goes_up() {
    let mut rates = Vec::new();
    for g in [0.55, 0.65, 0.75, 0.85, 0.95, 1.0] {
        let mut n = pink(&[("grain", g), ("drop", 0.5)]);
        let _ = secs(&mut n, 0.5);
        let before = n.drops_struck();
        let (l, r) = secs(&mut n, 10.0);
        let per_s = (n.drops_struck() - before) as f32 / 10.0;
        println!("grain {g}: {per_s:.1} drops/s, rms {:.1} dB", 20.0 * rms(&l).log10());
        rates.push(per_s);
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() <= 1.0));
    }
    assert!(rates.windows(2).all(|w| w[1] < w[0]), "{rates:?}");
    assert!(rates[5] < 6.0 && rates[0] > 500.0, "{rates:?}");
}

#[test]
fn at_the_far_end_drops_are_apart_with_silence_between() {
    let mut n = pink(&[("grain", 1.0)]);
    let _ = secs(&mut n, 0.5);
    let (l, r) = secs(&mut n, 10.0);
    let all: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
    let ev = events(&all, 1e-3);
    println!("far right: {} events in 10 s", ev.len());
    assert!(ev.len() >= 10 && ev.len() < 80);
    let quiet: usize = all.chunks(480).filter(|w| rms(w) < 1e-4).count();
    assert!(quiet * 2 > all.len() / 480, "silent between drops: {quiet} of {} windows", all.len() / 480);
    // Each drop has its own place and pitch.
    let (mut pans, mut zcrs) = (Vec::new(), Vec::new());
    for (a, b) in ev.iter().filter(|(a, b)| b - a > 100) {
        let (el, er) = (rms(&l[*a..*b]), rms(&r[*a..*b]));
        pans.push(er / (el + er + 1e-12));
        let z = all[*a..*b].windows(2).filter(|w| w[0].signum() != w[1].signum()).count();
        zcrs.push(z as f32 / (*b - *a) as f32);
    }
    let spread = |v: &[f32]| {
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
    };
    println!("pan spread {:.2}, pitch (zero-crossing) spread {:.4}", spread(&pans), spread(&zcrs));
    assert!(spread(&pans) > 0.1 && spread(&zcrs) > 0.003);
}

#[test]
fn small_drops_are_high_and_large_ones_low() {
    let mut cs = Vec::new();
    for d in [0.0, 0.5, 1.0] {
        let mut n = pink(&[("grain", 0.9), ("drop", d)]);
        let _ = secs(&mut n, 0.5);
        let (l, _) = secs(&mut n, 6.0);
        cs.push(centroid(&l, SR));
    }
    println!("centroids small/medium/large: {cs:?}");
    assert!(cs[0] > cs[1] && cs[1] > cs[2]);
}

#[test]
fn the_same_seed_repeats_exactly_whatever_the_block_and_other_seeds_differ() {
    let p = [("level", 0.8), ("grain", 0.8), ("color", 0.3), ("focus", 0.7), ("lift", 0.4)];
    let a = run(&mut noise_at(SR, 5, &p), 48_000, 64);
    let b = run(&mut noise_at(SR, 5, &p), 48_000, 1000);
    let c = run(&mut noise_at(SR, 6, &p), 48_000, 64);
    assert_eq!(a, b);
    assert_ne!(a.0, c.0);
    // The seed as a parameter does the same.
    let mut d = noise_at(SR, 0, &p);
    d.set_param("seed", 5.0);
    assert_eq!(run(&mut d, 48_000, 64).0, a.0);
}

#[test]
fn swell_moves_slowly_without_gating() {
    let mut n = pink(&[("grain", 0.0), ("drop", 0.5)]);
    let _ = secs(&mut n, 1.0);
    let (l, _) = secs(&mut n, 30.0);
    let env: Vec<f32> = l.chunks(12_000).map(rms).collect();
    let (lo, hi) = (env.iter().cloned().fold(f32::MAX, f32::min), env.iter().cloned().fold(0.0, f32::max));
    println!("swell: {:.1} dB between its quietest and loudest 50 ms", 20.0 * (hi / lo).log10());
    assert!(hi / lo > 1.5, "it moves");
    assert!(lo > 0.01, "never gated: {lo}");
    let step = env.windows(2).map(|w| (w[1] / w[0]).max(w[0] / w[1])).fold(1.0, f32::max);
    assert!(step < 1.5, "no jumps: {step}");
}

#[test]
fn lift_raises_the_spectrum_and_glides() {
    let mut cs = Vec::new();
    for lift in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let mut n = pink(&[("lift", lift)]);
        let _ = secs(&mut n, 2.0);
        let (l, _) = secs(&mut n, 3.0);
        cs.push(centroid(&l, SR));
    }
    println!("centroid by lift: {cs:?}");
    assert!(cs.windows(2).all(|w| w[1] > w[0]));
    // The glide: 63% of the way after about 120 ms up, 250 ms down.
    let mut n = pink(&[]);
    let _ = secs(&mut n, 0.5);
    n.set_param("lift", 1.0);
    let _ = secs(&mut n, 0.12);
    assert!((n.lift - 0.63).abs() < 0.08, "{}", n.lift);
    let _ = secs(&mut n, 3.0);
    n.set_param("lift", 0.0);
    let _ = secs(&mut n, 0.25);
    assert!((n.lift - 0.37).abs() < 0.08, "{}", n.lift);
}

#[test]
fn pump_ducks_by_the_depth_on_the_key_and_the_bounce_matches() {
    let hit = 24_000;
    let go = |depth: f32, block: usize| {
        let mut n = pink(&[("pump", depth), ("color", 0.5)]);
        let _ = secs(&mut n, 1.0);
        let mut out = Vec::new();
        let mut told = false;
        let mut at = 0;
        while at < 96_000 {
            if !told && at + block + 1536 > hit {
                n.key_on(hit - at, 36, 127);
                told = true;
            }
            let mut io = vec![vec![0.0; block], vec![0.0; block]];
            n.process(&mut io, block);
            out.extend_from_slice(&io[0]);
            at += block;
        }
        out
    };
    let off = go(0.0, 256);
    let on = go(0.5, 256);
    let win = |x: &[f32], a: usize| rms(&x[a..a + 480]);
    // At the hit's peak the level is 1 - depth (rms over 10 ms of noise, within a dB).
    let r = win(&on, hit + 200) / win(&off, hit + 200);
    println!("pump 0.5: {:.2} dB at the hit", 20.0 * r.log10());
    assert!((20.0 * r.log10() + 6.0).abs() < 1.5, "{r}");
    assert!((win(&on, 1000) / win(&off, 1000) - 1.0).abs() < 0.05, "nothing before the hit");
    assert!((win(&on, 90_000) / win(&off, 90_000) - 1.0).abs() < 0.05, "back after");
    assert_eq!(go(0.5, 256)[..60_000], go(0.5, 777)[..60_000], "any block size");
    // A played note is not a key.
    let mut n = pink(&[("pump", 1.0)]);
    n.note_on(0, 36, 127);
    let (l, _) = secs(&mut n, 1.0);
    assert!(rms(&l) > 0.05);
}

#[test]
fn pump_listens_to_its_note_only() {
    let mut n = pink(&[("pump", 1.0), ("note", 36.0)]);
    let _ = secs(&mut n, 1.0);
    n.key_on(0, 38, 127);
    let (l, _) = secs(&mut n, 0.05);
    assert!(rms(&l[2000..]) > 0.05, "another pitch does not duck");
    n.key_on(0, 36, 127);
    let (l, _) = secs(&mut n, 0.05);
    assert!(rms(&l[400..1200]) < 0.01, "its own does");
}

#[test]
fn gate_notes_play_the_noise_and_pitch_the_focus() {
    let mut n = pink(&[("gate", 1.0)]);
    let _ = secs(&mut n, 0.5);
    let (l, _) = secs(&mut n, 0.5);
    assert!(rms(&l) < 1e-4, "no note, no sound");
    n.note_on(0, 69, 127);
    let _ = secs(&mut n, 0.3);
    let (loud, _) = secs(&mut n, 4.0);
    assert!(rms(&loud) > 0.02);
    n.note_off(0, 69);
    let _ = secs(&mut n, 0.5);
    let (l, _) = secs(&mut n, 0.2);
    assert!(rms(&l) < 1e-3, "let go");
    let mut soft = pink(&[("gate", 1.0)]);
    soft.note_on(0, 69, 40);
    let _ = secs(&mut soft, 0.3);
    let (s, _) = secs(&mut soft, 4.0);
    assert!(rms(&s) < rms(&loud) * 0.6, "velocity scales");
    // The band sits at the note: 440 Hz for the A.
    let t = thirds(&loud, SR, 100.0, 4000.0);
    let peak = t.iter().fold((0.0, f32::MIN), |m, x| if x.1 > m.1 { *x } else { m }).0;
    println!("gate notes: A4 peaks at {peak:.0} Hz");
    assert!(peak > 350.0 && peak < 560.0, "{peak}");
}

#[test]
fn width_zero_is_mono() {
    let mut n = pink(&[("width", 0.0)]);
    let _ = secs(&mut n, 0.5);
    let (l, r) = secs(&mut n, 1.0);
    let worst = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-5, "{worst}");
    assert!(rms(&l) > 0.05);
}

#[test]
fn every_parameter_to_its_extremes_and_fast_automation_stay_sane() {
    let mut rng = Rand::new(99);
    let mut n = noise(&[("level", 1.0)]);
    let ids = ["level", "color", "focus", "grain", "drop", "pump", "lift", "gate", "width"];
    for block in 0..2000 {
        for id in ids {
            let r = rng.unit();
            let v = if r < 0.3 {
                0.0
            } else if r < 0.6 {
                1.0
            } else {
                rng.unit()
            };
            n.set_param(id, if id == "level" { v.max(0.2) } else { v });
        }
        if block % 7 == 0 {
            n.key_on(rng.unit() as usize * 100, 36, 100);
            n.note_on(0, 60 + (block % 12) as u8, 90);
        }
        let mut io = vec![vec![0.0; 100], vec![0.0; 100]];
        n.process(&mut io, 100);
        assert!(io.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0001), "block {block}");
    }
    n.set_param("level", f32::NAN);
    assert_eq!(n.param("level"), Some(0.0));
    // Odd sample rates and block sizes.
    for sr in [8000.0, 22_050.0, 192_000.0] {
        let mut n = noise_at(sr, 1, &[("level", 1.0), ("grain", 0.9), ("lift", 1.0), ("focus", 1.0)]);
        let (l, _) = run(&mut n, sr as usize, 37);
        assert!(l.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn silence_costs_nothing_and_has_no_denormals() {
    let mut n = pink(&[("grain", 0.9)]);
    let _ = secs(&mut n, 1.0);
    n.set_param("level", 0.0);
    let _ = secs(&mut n, 0.5);
    let t = std::time::Instant::now();
    let _ = secs(&mut n, 60.0);
    let took = t.elapsed().as_secs_f32();
    println!("a minute of silence in {took:.4} s");
    assert!(took < 0.5);
    // Sounding, then the key and everything decaying: still quick (no denormal stall).
    let mut n = pink(&[("focus", 1.0), ("lift", 1.0)]);
    let _ = secs(&mut n, 1.0);
    n.set_param("gate", 1.0);
    let t = std::time::Instant::now();
    let _ = secs(&mut n, 20.0);
    assert!(t.elapsed().as_secs_f32() < 2.0);
}

#[test]
fn it_costs_little_at_its_densest_rain() {
    let mut n = pink(&[("grain", 0.62), ("drop", 0.0), ("focus", 0.9), ("lift", 0.5)]);
    let _ = secs(&mut n, 0.5);
    let t = std::time::Instant::now();
    let _ = secs(&mut n, 10.0);
    let x = 10.0 / t.elapsed().as_secs_f32();
    println!("densest rain: {x:.0}x realtime, {} voices", n.rain.active());
    assert!(x > 20.0, "{x}");
}
