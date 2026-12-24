//! tg-brick's premium mode: each section alone, the chain at rest, the switch, the ceiling.

use super::super::tests::{brick, drum_loop, integrated, pink, run, true_peak_db};
use super::super::{BRICK_INFO, Brick, CEILING_DB};
use super::bands::{self, MIN_OCTAVES, SPLIT_HI, SPLIT_LO, split_range, splits};
use super::{
    BAND_PADS, COMP0, EQ0, HIGHPASS, LOWPASS, MONO_BELOW, SPLIT_HI as SPLIT_HI_AT, SPLIT_IDS, SPLIT_LO as SPLIT_LO_AT, TAPE, WIDTH, tape, width,
};
use crate::plugins::basics::{BAND_IDS, BASICS_INFO, band_travel};
use crate::util::Rng;
use crate::{Plugin, db_to_gain, gain_to_db};
use std::f64::consts::PI;

const SR: f32 = 48_000.0;

/// A tg-brick with premium on, the limiter open (amount 0) and `params` set.
fn premium(sr: f32, ch: usize, params: &[(&str, f32)]) -> Brick {
    let mut b = Brick::new();
    b.set_param("premium", 1.0);
    for (id, v) in params {
        assert!(b.set_param(id, *v), "{id}");
    }
    b.prepare(sr, 512, ch);
    b
}

fn sine(hz: f32, amp: f32, n: usize, sr: f32) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(sr)).sin() as f32).collect()
}

/// The level (dBFS, as a sine's peak) of the component at `hz` in `x` (Hann-windowed).
fn tone_db(x: &[f32], hz: f32, sr: f32) -> f32 {
    let (mut re, mut im, mut norm) = (0.0f64, 0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / x.len() as f64).cos();
        let ph = 2.0 * PI * f64::from(hz) * i as f64 / f64::from(sr);
        re += f64::from(*v) * w * ph.cos();
        im += f64::from(*v) * w * ph.sin();
        norm += w;
    }
    (20.0 * (2.0 * (re * re + im * im).sqrt() / norm).max(1e-12).log10()) as f32
}

fn rms_db(x: &[f32]) -> f32 {
    (10.0 * (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).max(1e-24).log10()) as f32
}

#[test]
fn the_table_has_each_parameter_where_the_chain_reads_it_and_tg_basics_equalizer() {
    let id = |i: usize| BRICK_INFO.params[i].id;
    assert_eq!(BRICK_INFO.params.len(), super::COUNT);
    assert_eq!((id(HIGHPASS), id(LOWPASS), id(TAPE), id(WIDTH), id(MONO_BELOW)), ("highpass", "lowpass", "tape", "width", "mono_below"));
    assert_eq!([id(SPLIT_LO_AT), id(SPLIT_HI_AT)], SPLIT_IDS);
    for (b, pad) in BAND_PADS.iter().enumerate() {
        assert_eq!([id(COMP0 + 2 * b), id(COMP0 + 2 * b + 1)], *pad);
    }
    // The equalizer is tg-basics': the same ids in the same order, ranges and defaults (one
    // graph draws both).
    for (n, ids) in BAND_IDS.iter().enumerate() {
        for (k, want) in ids.iter().enumerate() {
            let (own, theirs) = (&BRICK_INFO.params[EQ0 + 5 * n + k], BASICS_INFO.param(want).unwrap());
            assert_eq!((own.id, own.min, own.max, own.default, own.choices), (theirs.id, theirs.min, theirs.max, theirs.default, theirs.choices));
        }
    }
}

#[test]
fn premium_with_nothing_set_is_the_input_later_bit_for_bit() {
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        for ch in [1usize, 2, 3] {
            let mut r = Rng::new(9);
            let input: Vec<Vec<f32>> = (0..ch).map(|_| (0..20_000).map(|_| r.bipolar() * 1.6).collect()).collect();
            let mut b = premium(sr, ch, &[]);
            let lat = b.latency();
            assert!(lat > brick(sr, ch, 0.0, 0.5).latency(), "the chain has latency of its own");
            let out = run(&mut b, &input);
            for (o, i) in out.iter().zip(&input) {
                assert!(o[..lat].iter().all(|v| *v == 0.0));
                for n in lat..o.len() {
                    assert_eq!(o[n].to_bits(), i[n - lat].to_bits(), "sr {sr} ch {ch} at {n}");
                }
            }
            assert_eq!(b.reading().premium.map(|p| p.bands.gr_db), Some([0.0; 3]));
        }
    }
}

#[test]
fn the_reported_latency_is_the_measured_one_with_the_chain_working() {
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        // Everything that keeps an impulse's peak in its place: the bands' split turns phases.
        let mut b = premium(sr, 2, &[("tape", 0.6), ("width", 0.8), ("b2_gain", 4.0), ("amount", 0.3)]);
        let mut x = vec![0.0f32; 4096];
        x[100] = 0.05;
        let out = run(&mut b, &[x.clone(), x]);
        let at = out[0].iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m }).0;
        assert_eq!(at - 100, b.latency(), "sr {sr}");
    }
}

#[test]
fn the_crossovers_keep_their_ranges_and_their_distance() {
    let room = 2f32.powf(MIN_OCTAVES);
    for lo in [0.0, 0.2, 0.301, 0.5, 0.8, 1.0] {
        for hi in [0.0, 0.3, 0.5, 0.699, 0.9, 1.0] {
            let (a, b) = splits(lo, hi);
            assert!((SPLIT_LO.0..=SPLIT_LO.1).contains(&a) && b <= SPLIT_HI.1 * 1.0001, "{lo} {hi}: {a} {b}");
            assert!(b >= a * room * 0.9999, "{lo} {hi}: {a} {b}");
            // Within what a drag is given, the crossovers are where their travels say.
            let (min, max) = split_range(0, hi);
            let inside = lo.clamp(min, max);
            let (min, max) = split_range(1, inside);
            let (a, b) = splits(inside, hi.clamp(min, max));
            assert!((band_travel(a) - inside).abs() < 1e-4 && (band_travel(b) - hi.clamp(min, max)).abs() < 1e-4, "{lo} {hi}");
        }
    }
}

#[test]
fn the_three_bands_sum_to_the_mix_at_every_frequency() {
    // Every band on, far under its threshold: only the split is heard, and it is flat.
    let on = [("low_amount", 0.05), ("mid_amount", 0.05), ("high_amount", 0.05)];
    let (lo, hi) = splits(0.301, 0.699);
    for hz in [30.0, 80.0, lo, 400.0, 1_000.0, hi, 6_000.0, 15_000.0] {
        let x = sine(hz, 0.01, 24_000, SR);
        let mut b = premium(SR, 2, &on);
        let out = run(&mut b, &[x.clone(), x.clone()]);
        let (i, o) = (rms_db(&x[8_000..20_000]), rms_db(&out[0][12_000..24_000]));
        assert!((i - o).abs() < 0.05, "{hz} hz: {i} -> {o}");
    }
}

/// A low tone in bursts (half a second loud, half a second 20 dB down) with a steady high one.
fn bursts(secs: f32) -> Vec<f32> {
    let n = (SR * secs) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let loud = t.fract() < 0.5;
            let low = if loud { 0.5 } else { 0.05 } * (std::f32::consts::TAU * 80.0 * t).sin();
            low + 0.05 * (std::f32::consts::TAU * 6_000.0 * t).sin()
        })
        .collect()
}

#[test]
fn a_band_compresses_what_is_in_it_keeps_its_level_and_leaves_the_others() {
    let x = bursts(8.0);
    let mut b = premium(SR, 2, &[("low_amount", 0.6), ("low_character", 0.7)]);
    let out = run(&mut b, &[x.clone(), x.clone()]);
    let lat = b.latency();
    // A late second's loud and quiet halves (settled; clear of the edges).
    let half = (SR / 2.0) as usize;
    let part = |v: &[f32], from: usize, lat: usize| v[from + lat + half / 4..from + lat + half * 3 / 4].to_vec();
    let (loud_at, quiet_at) = (12 * half, 13 * half);
    let range = |v: &[f32], lat: usize| tone_db(&part(v, loud_at, lat), 80.0, SR) - tone_db(&part(v, quiet_at, lat), 80.0, SR);
    let (before, after) = (range(&x, 0), range(&out[0], lat));
    assert!((before - 20.0).abs() < 0.5, "{before}");
    assert!(after < before - 4.0, "the bursts come closer: {before} -> {after} db");
    // Its level is kept: the low band is as loud over the whole as it was.
    let whole = |v: &[f32], lat: usize| tone_db(&v[6 * half + lat..14 * half + lat], 80.0, SR);
    assert!((whole(&x, 0) - whole(&out[0], lat)).abs() < 1.5, "{} -> {}", whole(&x, 0), whole(&out[0], lat));
    // The high tone, in another band, is as it was.
    let high = |v: &[f32], lat: usize| tone_db(&part(v, loud_at, lat), 6_000.0, SR);
    assert!((high(&x, 0) - high(&out[0], lat)).abs() < 0.2, "{} -> {}", high(&x, 0), high(&out[0], lat));
    let r = b.reading().premium.unwrap().bands;
    assert!(r.makeup_db[0] > 1.0 && r.makeup_db[1] == 0.0 && r.gr_db[2] == 0.0, "{r:?}");
    // While the loud half plays the low band shows its reduction, the others none.
    let mut b = premium(SR, 2, &[("low_amount", 0.6), ("mid_amount", 0.6), ("high_amount", 0.3)]);
    let _ = run(&mut b, &[x[..half / 2].to_vec(), x[..half / 2].to_vec()]);
    let r = b.reading().premium.unwrap().bands;
    assert!(r.gr_db[0] > 3.0 && r.gr_db[1] < 0.5 && r.gr_db[2] < 0.5, "{r:?}");
    assert!(r.level_db[0] > r.level_db[2] + 10.0, "{r:?}");
}

/// The harmonics over the fundamental (dB) of a 1 kHz sine at -6 dBFS through tape at `s`.
fn tape_thd(s: f32) -> f32 {
    let x = sine(1_000.0, 0.5, 48_000, SR);
    let mut b = premium(SR, 1, &[("tape", s)]);
    let out = run(&mut b, &[x]);
    let tail = &out[0][24_000..];
    let harm: f64 = (2..=9).map(|h| 10f64.powf(f64::from(tone_db(tail, 1_000.0 * h as f32, SR)) / 10.0)).sum();
    (10.0 * harm.log10()) as f32 - tone_db(tail, 1_000.0, SR)
}

#[test]
fn tape_adds_odd_harmonics_that_grow_with_it_from_nothing() {
    let (none, little, half, full) = (tape_thd(0.0), tape_thd(0.15), tape_thd(0.5), tape_thd(1.0));
    eprintln!("tape harmonics: off {none:.1} db, 0.15 {little:.1} db, 0.5 {half:.1} db, 1 {full:.1} db");
    assert!(none < -120.0, "off: {none}");
    assert!(little > -70.0 && little < -40.0, "a little warmth: {little}");
    assert!(half > little + 6.0 && full > half + 6.0, "{little} {half} {full}");
    // Odd ones: the third well over the second.
    let x = sine(1_000.0, 0.5, 48_000, SR);
    let mut b = premium(SR, 1, &[("tape", 0.5)]);
    let out = run(&mut b, &[x]);
    let tail = &out[0][24_000..];
    assert!(tone_db(tail, 3_000.0, SR) > tone_db(tail, 2_000.0, SR) + 30.0);
}

#[test]
fn tapes_harmonics_past_half_the_rate_do_not_fold_back() {
    // 9 kHz driven hard: its fifth harmonic (45 kHz) would fold to 3 kHz, its seventh to 15.
    let x = sine(9_000.0, 0.7, 48_000, SR);
    let mut b = premium(SR, 1, &[("tape", 1.0)]);
    let out = run(&mut b, &[x]);
    let tail = &out[0][24_000..];
    let fund = tone_db(tail, 9_000.0, SR);
    let (a, c) = (tone_db(tail, 3_000.0, SR) - fund, tone_db(tail, 15_000.0, SR) - fund);
    eprintln!("tape aliases of 9 khz: {a:.1} db at 3 khz, {c:.1} db at 15 khz");
    assert!(a < -80.0 && c < -80.0, "{a} {c}");
}

#[test]
fn tape_keeps_the_loudness_and_leaves_a_quiet_mix_nearly_alone() {
    let x = pink(SR, 6.0, -14.0, 21);
    let dry = integrated(&x, SR);
    for s in [0.2, 0.6, 1.0] {
        let mut b = premium(SR, 2, &[("tape", s)]);
        let wet = integrated(&run(&mut b, &x), SR);
        assert!((wet - dry).abs() < 1.0, "tape {s}: {dry} -> {wet} lufs");
    }
    // Low on the control, a mid tone at -40 dBFS is within a twentieth of a dB (no filter in its way).
    let t = sine(1_000.0, 0.01, 48_000, SR);
    let mut b = premium(SR, 1, &[("tape", 0.1)]);
    let out = run(&mut b, std::slice::from_ref(&t));
    let (i, o) = (tone_db(&t[10_000..40_000], 1_000.0, SR), tone_db(&out[0][10_000..40_000], 1_000.0, SR));
    assert!((i - o).abs() < 0.05, "{i} -> {o}");
}

#[test]
fn width_moves_the_side_only_and_mono_below_puts_the_bass_in_the_middle() {
    // Left: a low and a high tone; right: the same, the tones' signs turned (all side) plus a
    // middle part.
    let n = 24_000;
    let (low, high, mid) = (sine(60.0, 0.1, n, SR), sine(4_000.0, 0.1, n, SR), sine(700.0, 0.1, n, SR));
    let l: Vec<f32> = (0..n).map(|i| mid[i] + low[i] + high[i]).collect();
    let r: Vec<f32> = (0..n).map(|i| mid[i] - low[i] - high[i]).collect();
    let go = |params: &[(&str, f32)]| {
        let mut b = premium(SR, 2, params);
        let out = run(&mut b, &[l.clone(), r.clone()]);
        let lat = b.latency();
        let tail = |v: &[f32]| v[lat + 8_000..].to_vec();
        let (ol, or) = (tail(&out[0]), tail(&out[1]));
        let sum: Vec<f32> = ol.iter().zip(&or).map(|(a, b)| 0.5 * (a + b)).collect();
        let side: Vec<f32> = ol.iter().zip(&or).map(|(a, b)| 0.5 * (a - b)).collect();
        (tone_db(&sum, 700.0, SR), tone_db(&side, 60.0, SR), tone_db(&side, 4_000.0, SR), b.reading().premium.unwrap().correlation)
    };
    let (m0, lo0, hi0, c0) = go(&[]);
    // Mono: no side left, the middle as it was; the reading says the channels are one.
    let (m, lo, hi, c) = go(&[("width", 0.0)]);
    assert!((m - m0).abs() < 0.01 && lo < -100.0 && hi < -100.0, "{m} {lo} {hi}");
    assert!(c.unwrap() > 0.999 && c0.unwrap() < c.unwrap() - 0.5, "{c0:?} {c:?}");
    // Widest: the highs' side twice as much, the lows' hardly more; the middle as it was.
    let (m, lo, hi, c) = go(&[("width", 1.0)]);
    assert!((m - m0).abs() < 0.01 && (hi - hi0 - 6.0).abs() < 0.3 && lo - lo0 < 1.0, "{m} {} {}", lo - lo0, hi - hi0);
    assert!(c.unwrap() < c0.unwrap(), "wider: less alike");
    // The bass to the middle: the low side gone, the high side kept.
    let (m, lo, hi, _) = go(&[("mono_below", 0.7)]);
    assert!(width::mono_hz(0.7) > 150.0);
    assert!((m - m0).abs() < 0.01 && lo < lo0 - 12.0 && (hi - hi0).abs() < 0.1, "{m} {} {}", lo - lo0, hi - hi0);
}

#[test]
fn the_equalizer_is_tg_basics_on_the_mix() {
    // A bell up at 1 kHz lifts 1 kHz by its gain and leaves 100 Hz; the highpass takes 30 Hz down.
    let level = |hz: f32, params: &[(&str, f32)]| {
        let x = sine(hz, 0.01, 24_000, SR);
        let mut b = premium(SR, 2, params);
        let out = run(&mut b, &[x.clone(), x]);
        tone_db(&out[0][12_000..], hz, SR) - gain_to_db(0.01)
    };
    let bell = [("b2_freq", band_travel(1_000.0)), ("b2_gain", 6.0)];
    assert!((level(1_000.0, &bell) - 6.0).abs() < 0.1 && level(100.0, &bell).abs() < 0.2);
    let want = crate::plugins::basics::response_db(|id| if id == "highpass" { 0.3 } else { 0.0 }, &[30.0], SR)[0];
    assert!(want < -6.0 && (level(30.0, &[("highpass", 0.3)]) - want).abs() < 0.1, "{want}");
}

#[test]
fn switching_premium_fades_out_and_in_and_changes_the_latency_between_blocks() {
    let x = sine(220.0, 0.4, 96_000, SR);
    let mut b = brick(SR, 2, 0.3, 0.5);
    let plain = b.latency();
    let mut out = Vec::new();
    let mut latencies = Vec::new();
    for (k, block) in x.chunks(256).enumerate() {
        if k == 100 {
            b.set_param("premium", 1.0);
        }
        if k == 250 {
            b.set_param("premium", 0.0);
        }
        let mut io = vec![block.to_vec(), block.to_vec()];
        b.process(&mut io, block.len());
        out.extend_from_slice(&io[0]);
        latencies.push(b.latency());
    }
    let with = *latencies.iter().max().unwrap();
    assert!(with > plain && latencies[99] == plain && latencies[240] == with && *latencies.last().unwrap() == plain, "{plain} {with}");
    // No step beyond the tone's own, and the level is back within a tenth of a second.
    let own = out[20_000..25_000].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(step < own * 1.5, "largest step {step}, the tone's {own}");
    let level = |from: usize| out[from..from + 2_400].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let steady = level(20_000);
    for at in [100 * 256 + 4_800, 250 * 256 + 4_800] {
        assert!((level(at) - steady).abs() < 0.01 * steady, "{at}: {} of {steady}", level(at));
    }
    // It went silent in between (the lines emptied), both ways.
    for at in [100 * 256, 250 * 256] {
        let silent = out[at..at + 2_400].iter().filter(|v| **v == 0.0).count();
        assert!(silent > plain, "{at}: {silent} samples of silence");
    }
}

#[test]
fn premium_set_before_anything_plays_is_on_from_the_first_block() {
    // A host prepares the plugin, then sets its parameters, then asks for its latency and plays.
    let params = [("low_amount", 0.5), ("tape", 0.4), ("amount", 0.5)];
    let x = pink(SR, 0.5, -12.0, 3);
    let mut from_start = premium(SR, 2, &params);
    let mut set_late = Brick::new();
    set_late.prepare(SR, 512, 2);
    for (id, v) in params.iter().chain(&[("premium", 1.0)]) {
        set_late.set_param(id, *v);
    }
    let lat = from_start.latency();
    assert_eq!(set_late.latency(), lat, "its latency is known before the first block");
    // No fade out and in around a gap: it sounds as soon as its latency has passed, and (its
    // sections come in over a moment) soon as the one that had premium on when prepared.
    let (late, start) = (run(&mut set_late, &x), run(&mut from_start, &x));
    assert!(late[0][lat + 1..lat + 512].iter().all(|v| *v != 0.0), "it sounds from the first block");
    let apart = late[0][12_000..].iter().zip(&start[0][12_000..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(apart < 1e-3, "{apart}");
    // The same after a reset (playback starts again), with the switch changed while stopped.
    set_late.reset();
    set_late.set_param("premium", 0.0);
    assert_eq!(set_late.latency(), brick(SR, 2, 0.5, 0.5).latency());
}

/// How far over the ceiling a pushed chain's true peak may read here: what the limiter alone
/// reads over on full-scale noise that reaches half the rate. The chain, with its highs up
/// 12 dB, hands it some of that; the limiter itself is as it was.
const OVER_DB: f32 = 0.4;

#[test]
fn the_limiter_ends_the_chain_and_is_the_one_tg_brick_has_without_it() {
    let hard = [
        ("b1_gain", 12.0),
        ("b4_gain", 12.0),
        ("low_amount", 0.9),
        ("mid_amount", 0.9),
        ("high_amount", 0.9),
        ("tape", 1.0),
        ("width", 1.0),
        ("mono_below", 0.5),
    ];
    for sr in [44_100.0f32, 48_000.0] {
        let mut x = drum_loop(sr, 1.5, 0.0);
        // Not the same left and right: the stereo stage has something to widen.
        for (i, v) in x[1].iter_mut().enumerate() {
            *v *= if (i / 1000) % 2 == 0 { 0.4 } else { -0.9 };
        }
        for c in &mut x {
            c.extend(std::iter::repeat_n(0.0, (sr * 0.05) as usize));
        }
        // At amount 0 the limiter is out, as ever: what comes out is what the chain made.
        let chain = run(&mut premium(sr, 2, &hard), &x);
        assert!(chain.iter().flatten().all(|v| v.is_finite()));
        assert!(chain.iter().any(|c| true_peak_db(c) > CEILING_DB + 3.0), "the chain is loud enough to need the limiter");
        for amount in [0.5f32, 1.0] {
            let mut params = hard.to_vec();
            params.push(("amount", amount));
            let out = run(&mut premium(sr, 2, &params), &x);
            // Nothing follows the limiter and it is fed the chain's output: tg-brick without
            // premium, given that output, makes the same samples (later by its own latency).
            let mut alone = brick(sr, 2, amount, 0.5);
            let lat = alone.latency();
            let same = run(&mut alone, &chain);
            for (o, s) in out.iter().zip(&same) {
                let worst = o.iter().zip(&s[lat..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
                assert!(worst < 1e-6, "sr {sr} amount {amount}: {worst} from the limiter alone");
                let tp = true_peak_db(o);
                assert!(tp <= CEILING_DB + OVER_DB, "sr {sr} amount {amount}: {tp} dBTP");
            }
        }
    }
}

#[test]
fn what_is_not_a_number_does_not_stay_in_the_chain() {
    let mut b = premium(SR, 2, &[("b2_gain", 6.0), ("low_amount", 0.5), ("tape", 0.5), ("width", 0.8), ("mono_below", 0.4), ("amount", 0.4)]);
    let mut io = vec![vec![f32::NAN; 512], vec![f32::INFINITY; 512]];
    b.process(&mut io, 512);
    let x = sine(440.0, 0.3, 48_000, SR);
    let out = run(&mut b, &[x.clone(), x]);
    assert!(out.iter().flatten().all(|v| v.is_finite()));
    assert!(rms_db(&out[0][24_000..]) > -20.0, "it plays on");
}

#[test]
fn the_curve_is_smooth_where_its_two_forms_meet_and_bounded() {
    let mut last = tape::curve(0.0);
    assert_eq!(last, 0.0);
    for i in 1..=20_000 {
        let v = i as f32 * 0.001;
        let y = tape::curve(v);
        assert!(y > last && y < 3.0 && (tape::curve(-v) + y).abs() < 1e-6, "{v}");
        // No step at the seam: a thousandth along never moves it by more.
        assert!(y - last <= 0.001 * 1.0001, "{v}: {}", y - last);
        last = y;
    }
    assert!((tape::drive(0.0) - tape::DRIVE_MIN).abs() < 1e-6 && tape::drive(1.0) > tape::drive(0.5));
    assert!((bands::threshold(1.0) + bands::MAX_THRESHOLD).abs() < 1e-6 && bands::character(0.5, 0).2 > bands::character(0.5, 2).2);
    assert!(db_to_gain(0.0) == 1.0);
}

/// CPU per instance with the whole chain working, stereo at 48 kHz (run with --release --ignored
/// --nocapture).
#[test]
#[ignore]
fn cost() {
    let x = pink(SR, 10.0, -10.0, 5);
    for (name, params) in [
        ("premium, nothing set", vec![]),
        ("eq and bands", vec![("b2_gain", 3.0), ("low_amount", 0.5), ("mid_amount", 0.5), ("high_amount", 0.5)]),
        (
            "the whole chain",
            vec![("b2_gain", 3.0), ("low_amount", 0.5), ("mid_amount", 0.5), ("high_amount", 0.5), ("tape", 0.5), ("width", 0.7), ("amount", 0.7)],
        ),
    ] {
        let mut b = premium(SR, 2, &params);
        let t = std::time::Instant::now();
        let _ = run(&mut b, &x);
        let secs = t.elapsed().as_secs_f64();
        eprintln!("{name}: 10 s of stereo audio in {:.1} ms: {:.2}% of one core", secs * 1000.0, secs / 10.0 * 100.0);
    }
}
