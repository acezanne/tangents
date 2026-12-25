use super::analysis::{Analyser, Unfit};
use super::profile::{band_hz, band_pos, has_data};
use super::*;
use crate::biquad::{Biquad, FilterType};
use crate::meter::LoudnessMeter;
use crate::util::{PinkNoise, Rng};

type Stereo = [Vec<f32>; 2];

/// Pink noise in stereo: a mid and a quieter side of their own (`side` its gain).
fn noise(rate: f32, secs: f32, side: f32, seed: u32) -> Stereo {
    let n = (rate * secs) as usize;
    let mut gens = [(Rng::new(seed), PinkNoise::new()), (Rng::new(seed + 77), PinkNoise::new())];
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for _ in 0..n {
        let [m, s] = &mut gens;
        let (m, s) = (m.1.next(m.0.bipolar()), s.1.next(s.0.bipolar()) * side);
        l.push(m + s);
        r.push(m - s);
    }
    [l, r]
}

/// `x` through `filters` (each channel its own copy) at `gain`.
fn through(x: &Stereo, filters: &[Biquad], gain: f32) -> Stereo {
    let run = |c: &Vec<f32>| {
        let mut f = filters.to_vec();
        c.iter().map(|v| f.iter_mut().fold(*v, |v, f| f.process_sample(v)) * gain).collect()
    };
    [run(&x[0]), run(&x[1])]
}

fn profile(rate: f32, x: &Stereo) -> Profile {
    let mut a = Analyser::new(rate);
    a.feed(&x[0], &x[1]);
    a.finish().unwrap()
}

/// A device at `rate` with the two profiles and `set` stored, as a session does it: every
/// parameter before the first sound.
fn device(rate: f32, reference: Option<&Profile>, mix: Option<&Profile>, set: &[(&str, f32)]) -> Match {
    let mut m = Match::new();
    m.prepare(rate, 512, 2);
    load(&mut m, reference, mix);
    for (id, v) in set {
        assert!(m.set_param(id, *v), "{id}");
    }
    m
}

fn load(m: &mut Match, reference: Option<&Profile>, mix: Option<&Profile>) {
    for (which, p) in [(Side::Reference, reference), (Side::Mix, mix)] {
        for (id, v) in p.map(|p| stored(which, p)).unwrap_or_default() {
            assert!(m.set_param(id, v), "{id}");
        }
    }
}

/// `x` through `m` in blocks of `sizes` (in turn, over and over).
fn run(m: &mut Match, x: &Stereo, sizes: &[usize]) -> Stereo {
    let len = x[0].len();
    let mut out = [Vec::with_capacity(len), Vec::with_capacity(len)];
    let (mut at, mut k) = (0, 0);
    while at < len {
        let n = sizes[k % sizes.len()].min(len - at);
        k += 1;
        let mut io = vec![x[0][at..at + n].to_vec(), x[1][at..at + n].to_vec()];
        m.process(&mut io, n);
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
        at += n;
    }
    out
}

/// `x` with `more` frames of silence after it (what runs the device's delay out).
fn padded(x: &Stereo, more: usize) -> Stereo {
    let pad = |c: &Vec<f32>| c.iter().copied().chain(std::iter::repeat_n(0.0, more)).collect();
    [pad(&x[0]), pad(&x[1])]
}

/// `x` from frame `from` on.
fn from(x: &Stereo, from: usize) -> Stereo {
    [x[0][from..].to_vec(), x[1][from..].to_vec()]
}

fn lufs(rate: f32, x: &Stereo) -> f32 {
    let mut m = LoudnessMeter::new(rate, 2);
    m.process(x, x[0].len());
    m.integrated_lufs()
}

/// A device's gain at each of `freqs`, dB, by the transform of its answer to a click (the level
/// and the side are left alone, so it is the filter's and the amount's alone).
fn gains_db(m: &mut Match, rate: f32, freqs: &[f32]) -> Vec<f32> {
    let n = m.latency() + m.tail_samples();
    let mut click = [vec![0.0f32; n], vec![0.0f32; n]];
    click[0][0] = 1.0;
    click[1][0] = 1.0;
    let out = run(m, &click, &[512]);
    freqs
        .iter()
        .map(|hz| {
            let w = std::f64::consts::TAU * f64::from(*hz) / f64::from(rate);
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (k, v) in out[0].iter().enumerate() {
                re += f64::from(*v) * (w * k as f64).cos();
                im -= f64::from(*v) * (w * k as f64).sin();
            }
            (10.0 * (re * re + im * im).log10()) as f32
        })
        .collect()
}

/// A profile with band `i` at `db(i)`, as loud as `lufs`, its side at -10 dB.
fn made(db: impl Fn(usize) -> f32, lufs: f32) -> Profile {
    Profile { bands: std::array::from_fn(db), lufs, side_db: -10.0, secs: 30.0 }
}

/// Nothing analysed, one profile only, or amount at 0: the input comes out bit for bit, as late
/// as the device says, zeros' signs and tiny values included.
#[test]
fn with_nothing_to_do_the_sound_passes_bit_for_bit() {
    let rate = 48_000.0;
    let mut x = noise(rate, 0.6, 0.4, 3);
    for (i, v) in x[0].iter_mut().enumerate().take(4000) {
        *v = [0.0, -0.0, 1.0e-39, -1.0e-30, 1.0][i % 5];
    }
    let reference = made(|i| -30.0 + 0.2 * i as f32, -14.0);
    let mix = made(|_| -34.0, -20.0);
    let cases: [(&str, Match); 4] = [
        ("nothing analysed", device(rate, None, None, &[])),
        ("a reference and no mix", device(rate, Some(&reference), None, &[])),
        ("a mix and no reference", device(rate, None, Some(&mix), &[])),
        ("amount at 0", device(rate, Some(&reference), Some(&mix), &[("amount", 0.0)])),
    ];
    for (name, mut m) in cases {
        let late = m.latency();
        assert_eq!(late, 4352, "{name}");
        let out = run(&mut m, &padded(&x, late), &[512, 100, 1, 333]);
        for c in 0..2 {
            assert!(out[c][..late].iter().all(|v| v.to_bits() == 0), "{name}: silence first");
            let same = out[c][late..].iter().zip(&x[c]).all(|(a, b)| a.to_bits() == b.to_bits());
            assert!(same, "{name}: channel {c} differs");
        }
    }
    // With both and an amount, it does something.
    let mut m = device(rate, Some(&reference), Some(&mix), &[]);
    let out = run(&mut m, &padded(&x, 4352), &[512]);
    assert!(out[0][4352..].iter().zip(&x[0]).any(|(a, b)| (a - b).abs() > 1e-3));
    // An amount brought down to 0 while it plays ends bit for bit again.
    m.set_param("amount", 0.0);
    let _ = run(&mut m, &x, &[512]);
    let out = run(&mut m, &padded(&x, 4352), &[512]);
    assert!(out[1][4352..].iter().zip(&x[1]).all(|(a, b)| a.to_bits() == b.to_bits()));
}

/// The brief's case: the mix is the reference through a known tilt (a low shelf up, a high shelf
/// down, all of it lower). Matched, its average spectrum is within 1 dB of the reference's in
/// every band of the corrected range, at three sample rates.
#[test]
fn a_tilted_mix_comes_back_to_the_reference() {
    for rate in [44_100.0f32, 48_000.0, 96_000.0] {
        let reference = noise(rate, 12.0, 0.35, 11);
        let tilt = [Biquad::design(FilterType::LowShelf, 180.0, 0.6, 4.5, rate), Biquad::design(FilterType::HighShelf, 4000.0, 0.6, -4.0, rate)];
        let mix = through(&reference, &tilt, 0.6);
        let (r, x) = (profile(rate, &reference), profile(rate, &mix));
        for (smoothing, most) in [(0.0, 1.0), (0.35, 1.0)] {
            let mut m = device(rate, Some(&r), Some(&x), &[("smoothing", smoothing), ("limit", 9.0)]);
            let late = m.latency();
            let out = from(&run(&mut m, &padded(&mix, late), &[512]), late);
            let y = profile(rate, &out);
            let (low, high) = (band_pos(30.0).ceil() as usize, band_pos(16_000.0).floor() as usize);
            let off = |p: &Profile| (low..=high).map(|i| (p.bands[i] - r.bands[i]).abs()).fold(0.0, f32::max);
            assert!(off(&x) > 4.0, "{rate}: the mix is off by {} dB before", off(&x));
            assert!(off(&y) < most, "{rate} at smoothing {smoothing}: {} dB off after", off(&y));
        }
    }
}

/// No frequency is boosted or cut by more than the limit: where the reference has energy and the
/// mix has none, where it is the other way round, and outside the corrected range.
#[test]
fn the_limit_holds_at_every_frequency() {
    let rate = 48_000.0;
    let reference = noise(rate, 6.0, 0.3, 5);
    // The mix: nothing over 2 kHz, far too much under 120 Hz.
    let lp = Biquad::design(FilterType::LowPass, 2000.0, 0.707, 0.0, rate);
    let bass = Biquad::design(FilterType::LowShelf, 120.0, 0.7, 20.0, rate);
    let mix = through(&reference, &[lp, lp, lp, lp, lp, lp, bass], 1.0);
    let (r, x) = (profile(rate, &reference), profile(rate, &mix));
    assert!(x.bands[band_pos(12_000.0) as usize] < r.bands[band_pos(12_000.0) as usize] - 60.0, "the mix has nothing up there");
    let freqs: Vec<f32> = (0..400).map(|k| 10.0 * 2400f32.powf(k as f32 / 399.0)).collect();
    for limit in [1.5f32, 6.0, 12.0] {
        for smoothing in [0.0, 0.5, 1.0] {
            let mut m =
                device(rate, Some(&r), Some(&x), &[("limit", limit), ("smoothing", smoothing), ("level", 0.0), ("width", 0.0), ("high", 9000.0)]);
            let g = gains_db(&mut m, rate, &freqs);
            let (most, at) = g.iter().zip(&freqs).map(|(g, hz)| (g.abs(), *hz)).fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a });
            assert!(most <= limit + 0.05, "limit {limit} at smoothing {smoothing}: {most} dB at {at} Hz");
            // It is used where the two are far apart, and nothing happens far outside the range
            // (30 Hz to 9 kHz here; the correction fades out over an octave beyond each end).
            let near = |hz: f32| g[freqs.iter().position(|f| *f >= hz).unwrap()];
            assert!(near(8000.0) > limit * 0.5 && near(50.0) < -limit * 0.5, "{limit} {smoothing}: {} {}", near(8000.0), near(50.0));
            let (under, over) = (near(10.5).abs(), g.last().map_or(0.0, |g| g.abs()));
            assert!(under < 0.05 + 0.02 * limit && over < 0.05 + 0.02 * limit, "{limit} {smoothing}: {under} {over}");
        }
    }
}

/// With level on, the matched mix is as loud as the reference (within 0.5 dB), whatever the
/// correction and the side's gain did to its loudness; with it off the level is left alone.
#[test]
fn the_level_lands_on_the_references_loudness() {
    let rate = 48_000.0;
    let reference = noise(rate, 10.0, 0.5, 21);
    let dull = [Biquad::design(FilterType::HighShelf, 2500.0, 0.6, -5.0, rate), Biquad::design(FilterType::LowShelf, 100.0, 0.6, 3.0, rate)];
    let narrow = {
        let x = through(&reference, &dull, 0.25);
        let (m, s): (Vec<f32>, Vec<f32>) = x[0].iter().zip(&x[1]).map(|(l, r)| ((l + r) * 0.5, (l - r) * 0.2)).unzip();
        [m.iter().zip(&s).map(|(m, s)| m + s).collect(), m.iter().zip(&s).map(|(m, s)| m - s).collect()]
    };
    let (r, x) = (profile(rate, &reference), profile(rate, &narrow));
    let (want, was) = (lufs(rate, &reference), lufs(rate, &narrow));
    assert!((r.lufs - want).abs() < 0.05 && want - was > 9.0, "{} {want} {was}", r.lufs);
    for (set, name) in [(&[][..], "as it comes"), (&[("width", 0.0)][..], "width off"), (&[("limit", 2.0), ("smoothing", 1.0)][..], "a small tilt")] {
        let mut m = device(rate, Some(&r), Some(&x), set);
        let late = m.latency();
        let out = from(&run(&mut m, &padded(&narrow, late), &[512]), late);
        let got = lufs(rate, &out);
        assert!((got - want).abs() < 0.5, "{name}: {got} for {want}");
    }
    // Off: the correction alone, no gain of the level's.
    let mut m = device(rate, Some(&r), Some(&x), &[("level", 0.0), ("width", 0.0), ("limit", 0.0)]);
    let out = from(&run(&mut m, &padded(&narrow, 4352), &[512]), 4352);
    assert!(out[0].iter().zip(&narrow[0]).all(|(a, b)| a.to_bits() == b.to_bits()));
}

/// Width moves the side and nothing else: the mid stays, the side's balance comes to the
/// reference's; a mono mix stays mono, and a mono reference moves nothing.
#[test]
fn width_moves_the_side_only() {
    let rate = 48_000.0;
    let wide = noise(rate, 6.0, 0.5, 31);
    let narrow = [
        wide[0].iter().zip(&wide[1]).map(|(l, r)| 0.5 * (l + r) + 0.3 * (l - r)).collect::<Vec<f32>>(),
        wide[0].iter().zip(&wide[1]).map(|(l, r)| 0.5 * (l + r) - 0.3 * (l - r)).collect::<Vec<f32>>(),
    ];
    let (r, x) = (profile(rate, &wide), profile(rate, &narrow));
    assert!((r.side_db - x.side_db - 4.44).abs() < 0.05, "{} {}", r.side_db, x.side_db);
    // (The limit at 0: the filter out of the way, so the mid can be compared sample by sample.)
    let set = [("level", 0.0), ("limit", 0.0)];
    let mut m = device(rate, Some(&r), Some(&x), &set);
    let late = m.latency();
    let out = from(&run(&mut m, &padded(&narrow, late), &[512]), late);
    let mid_off =
        out[0].iter().zip(&out[1]).zip(narrow[0].iter().zip(&narrow[1])).map(|((a, b), (c, d))| ((a + b) - (c + d)).abs()).fold(0.0, f32::max);
    assert!(mid_off < 1e-6, "the mid moved by {mid_off}");
    let y = profile(rate, &out);
    assert!((y.side_db - r.side_db).abs() < 0.1, "{} for {}", y.side_db, r.side_db);
    // Half the width: half the way, in decibels.
    let mut m = device(rate, Some(&r), Some(&x), &[("level", 0.0), ("limit", 0.0), ("width", 0.5)]);
    let y = profile(rate, &from(&run(&mut m, &padded(&narrow, late), &[512]), late));
    assert!((y.side_db - (x.side_db + 2.22)).abs() < 0.1, "{}", y.side_db);
    // A mono mix: the same on both sides before and after, whatever else is done to it.
    let mono = [narrow[0].clone(), narrow[0].clone()];
    let xm = profile(rate, &mono);
    assert!(!xm.has_side());
    let mut m = device(rate, Some(&r), Some(&xm), &[]);
    let out = run(&mut m, &mono, &[512]);
    assert!(out[0].iter().zip(&out[1]).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(out[0][late + 20_000..].iter().zip(&mono[0][20_000..]).any(|(a, b)| (a - b).abs() > 1e-3), "it was matched all the same");
    // A mono reference: the mix's side is left as it is.
    let rm = profile(rate, &[wide[0].clone(), wide[0].clone()]);
    let m = device(rate, Some(&rm), Some(&x), &[]);
    assert_eq!(m.plan().side_db, 0.0);
}

/// What cannot be analysed says so, and nothing that can be stored makes the device panic or
/// put out anything that is not finite.
#[test]
fn hostile_sounds_are_refused_or_survived() {
    let rate = 48_000.0;
    let feed = |rate: f32, x: &Stereo| {
        let mut a = Analyser::new(rate);
        a.feed(&x[0], &x[1]);
        a.finish()
    };
    // Silence, and too short: a clear refusal.
    let silence = [vec![0.0; 96_000], vec![0.0; 96_000]];
    assert_eq!(feed(rate, &silence), Err(Unfit::Silent));
    assert_eq!(feed(rate, &noise(rate, 0.1, 0.3, 1)), Err(Unfit::Short));
    assert_eq!(feed(rate, &[Vec::new(), Vec::new()]), Err(Unfit::Short));
    assert!(Unfit::Short.to_string().contains("short") && Unfit::Silent.to_string().contains("silent"));
    // Very short, but long enough: a profile, every value finite.
    let brief = feed(rate, &noise(rate, 0.3, 0.3, 2)).unwrap();
    assert!(brief.known() && brief.has_level() && brief.bands.iter().all(|b| b.is_finite()));
    // Non-finite samples count as silence.
    let mut bad = noise(rate, 2.0, 0.3, 3);
    bad[0][500] = f32::NAN;
    bad[1][900] = f32::INFINITY;
    bad[0][1300] = f32::NEG_INFINITY;
    let p = feed(rate, &bad).unwrap();
    assert!(p.lufs.is_finite() && p.side_db.is_finite() && p.bands.iter().all(|b| b.is_finite()));
    // A mono file: heard on both sides, and it has no side.
    let mut a = Analyser::new(rate);
    a.feed_interleaved(&bad[1][2000..], 1);
    let mono = a.finish().unwrap();
    assert!(!mono.has_side() && mono.known());
    // Interleaved stereo is the same sound as its two channels.
    let x = noise(rate, 2.0, 0.3, 4);
    let mut a = Analyser::new(rate);
    a.feed_interleaved(&x[0].iter().zip(&x[1]).flat_map(|(l, r)| [*l, *r]).collect::<Vec<f32>>(), 2);
    assert_eq!(a.finish().unwrap(), feed(rate, &x).unwrap());
    // A reference at another sample rate: its bands are on the same frequencies, and those its
    // rate does not reach are left alone.
    let low = feed(22_050.0, &noise(22_050.0, 8.0, 0.3, 5)).unwrap();
    let top = (0..BANDS).rfind(|i| has_data(low.bands[*i])).unwrap();
    assert!(band_hz(top) < 11_025.0 && band_hz(top + 1) > 9800.0, "{}", band_hz(top));
    // (From 250 Hz up, where eight seconds of noise give each band a steady reading.)
    let full = feed(rate, &noise(rate, 8.0, 0.3, 5)).unwrap();
    let agree = (24..top - 2).map(|i| ((low.bands[i] - low.bands[30]) - (full.bands[i] - full.bands[30])).abs()).fold(0.0, f32::max);
    assert!(agree < 1.5, "the same kind of noise at two rates reads alike: {agree}");
    let mut m = device(rate, Some(&low), Some(&full), &[("high", 20_000.0)]);
    let plan = m.plan();
    assert!(plan.to <= top as f32 && plan.full_db(top as f32 + 6.5) == 0.0);
    // Whatever is stored and whatever comes in, what comes out is finite.
    let wild = Profile { bands: std::array::from_fn(|i| if i % 3 == 0 { 30.0 } else { -140.0 }), lufs: 20.0, side_db: 20.0, secs: 1.0 };
    for (r, x) in [(&wild, &full), (&full, &wild), (&wild, &wild), (&mono, &full), (&brief, &low)] {
        m = device(rate, Some(r), Some(x), &[("limit", 12.0), ("smoothing", 0.0)]);
        for id in ["amount", "smoothing", "limit", "low", "high", "width", "ref_07", "mix_lufs"] {
            for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30] {
                assert!(m.set_param(id, v));
            }
        }
        let out = run(&mut m, &bad, &[512, 7]);
        assert!(out.iter().flatten().all(|v| v.is_finite()));
    }
    // More channels than two, one, none; blocks shorter than asked.
    for ch in [0usize, 1, 3] {
        let mut m = Match::new();
        m.prepare(rate, 512, ch);
        load(&mut m, Some(&wild), Some(&full));
        let mut io = vec![vec![0.5f32; 300]; ch.max(1)];
        m.process(&mut io, 512);
        m.process(&mut [], 512);
        assert!(io.iter().flatten().all(|v| v.is_finite()));
    }
}

/// The same sound gives the same output in blocks of any size, a change of a setting at the same
/// sample included: what an export gives is what was heard.
#[test]
fn the_output_does_not_depend_on_the_block_size() {
    let rate = 44_100.0;
    let x = noise(rate, 1.5, 0.4, 41);
    let reference = made(|i| -30.0 + 4.0 * (i as f32 * 0.2).sin(), -12.0);
    let mix = made(|i| -33.0 - 0.1 * i as f32, -20.0);
    let play = |sizes: &[usize]| {
        let mut m = device(rate, Some(&reference), Some(&mix), &[]);
        // 22050 frames, then the limit and the amount change, then the rest.
        let head = [x[0][..22_050].to_vec(), x[1][..22_050].to_vec()];
        let mut out = run(&mut m, &head, sizes);
        m.set_param("limit", 2.0);
        m.set_param("amount", 0.6);
        let tail = run(&mut m, &from(&x, 22_050), sizes);
        out[0].extend(&tail[0]);
        out[1].extend(&tail[1]);
        out
    };
    let whole = play(&[512]);
    for sizes in [&[480][..], &[1][..], &[64, 1000, 3, 256, 257][..], &[4096][..]] {
        let other = play(sizes);
        assert!(whole.iter().flatten().zip(other.iter().flatten()).all(|(a, b)| a.to_bits() == b.to_bits()), "{sizes:?}");
    }
    assert!(whole[0][30_000..].iter().zip(&x[0][30_000 - 4352..]).any(|(a, b)| (a - b).abs() > 1e-3));
    // Every value sent again before each block (as a host may) asks for nothing new.
    let mut m = device(rate, Some(&reference), Some(&mix), &[]);
    let (mut again, mut at): (Stereo, usize) = ([Vec::new(), Vec::new()], 0);
    while at < 30_000 {
        load(&mut m, Some(&reference), Some(&mix));
        let part = run(&mut m, &[x[0][at..at + 500].to_vec(), x[1][at..at + 500].to_vec()], &[500]);
        again[0].extend(&part[0]);
        again[1].extend(&part[1]);
        at += 500;
    }
    let once = run(&mut device(rate, Some(&reference), Some(&mix), &[]), &[x[0][..30_000].to_vec(), x[1][..30_000].to_vec()], &[500]);
    assert!(once.iter().flatten().zip(again.iter().flatten()).all(|(a, b)| a.to_bits() == b.to_bits()));
    // And started again (as a player and an export start it) it plays the same from the top.
    let mut m = device(rate, Some(&reference), Some(&mix), &[]);
    let first = run(&mut m, &x, &[512]);
    m.reset();
    let again = run(&mut m, &x, &[300]);
    assert!(first.iter().flatten().zip(again.iter().flatten()).all(|(a, b)| a.to_bits() == b.to_bits()));
}

/// A correction that arrives while the sound plays comes in without a click: a tone's output
/// never steps further from one sample to the next than the tone itself does at its loudest.
/// One that is there when the sound starts is whole from the first sample.
#[test]
fn a_new_correction_fades_in_and_a_stored_one_is_there_at_once() {
    let rate = 48_000.0;
    let hz = 220.0;
    let n = 48_000;
    let tone: Vec<f32> = (0..n).map(|i| 0.25 * (std::f32::consts::TAU * hz * i as f32 / rate).sin()).collect();
    let x = [tone.clone(), tone];
    // The reference has 8 dB more around the tone than the mix (and as much less elsewhere).
    let at = band_pos(hz);
    let reference = made(|i| if (i as f32 - at).abs() < 9.0 { -26.0 } else { -34.0 }, -20.0);
    let mix = made(|_| -30.0, -20.0);
    let set = [("level", 0.0), ("width", 0.0), ("limit", 6.0), ("smoothing", 0.0)];
    let mut m = device(rate, Some(&reference), Some(&mix), &set);
    let gain = db_to_gain(m.plan().full_db(at));
    assert!(gain > 1.5, "{gain}");
    let late = m.latency();
    // There at once: the tone's first whole cycle out is already at its gain.
    let out = run(&mut m, &x, &[512]);
    let peak = |v: &[f32]| v.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    let cycle = (rate / hz) as usize + 1;
    let first = peak(&out[0][late + cycle..late + 2 * cycle]);
    assert!((first / (0.25 * gain) - 1.0).abs() < 0.02, "{first} for {}", 0.25 * gain);
    // Arriving while it plays: no step larger than the loudest tone's own.
    let mut m = device(rate, None, None, &set);
    let before = run(&mut m, &x, &[512]);
    assert!((peak(&before[0][late + 1000..]) - 0.25).abs() < 1e-6);
    load(&mut m, Some(&reference), Some(&mix));
    let after = run(&mut m, &x, &[512]);
    let joined: Vec<f32> = before[0].iter().chain(&after[0]).copied().collect();
    let step = joined.windows(2).skip(late).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let own = 0.25 * gain * std::f32::consts::TAU * hz / rate;
    assert!(step <= own * 1.02, "a step of {step}, the tone's own {own}");
    assert!((peak(&after[0][n / 2..]) / (0.25 * gain) - 1.0).abs() < 0.02);
    // It took its time: a few blocks after it arrived the tone is still as it was.
    assert!(peak(&after[0][..600]) < 0.25 * 1.02);
    // And leaving (the mix's profile taken away, as an undo does): the same, back to the tone.
    for (id, _) in stored(Side::Mix, &mix) {
        m.set_param(id, MATCH_INFO.param(id).unwrap().default);
    }
    let gone = run(&mut m, &x, &[512]);
    let joined: Vec<f32> = after[0].iter().chain(&gone[0]).copied().collect();
    let step = joined.windows(2).skip(n).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(step <= own * 1.02 && (peak(&gone[0][n / 2..]) - 0.25).abs() < 1e-6, "{step}");
}

/// The delay is the same at every frequency and is what the device reports: a click comes out
/// centred on it.
#[test]
fn the_reported_delay_is_the_filters() {
    for rate in [44_100.0f32, 96_000.0] {
        let reference = made(|i| -30.0 + 0.15 * i as f32, -20.0);
        let mix = made(|_| -30.0, -20.0);
        let mut m = device(rate, Some(&reference), Some(&mix), &[("level", 0.0), ("width", 0.0)]);
        let late = m.latency();
        assert_eq!(late, Sizes::at(rate).latency());
        let n = late + m.tail_samples();
        let mut click = [vec![0.0f32; n], vec![0.0f32; n]];
        click[0][100] = 1.0;
        let out = run(&mut m, &click, &[512]);
        let peak = (0..n).max_by(|a, b| out[0][*a].abs().total_cmp(&out[0][*b].abs())).unwrap();
        assert_eq!(peak, 100 + late);
        assert!((1..2000).all(|k| (out[0][peak - k] - out[0][peak + k]).abs() < 1e-6), "the same before and after: linear phase");
        assert!(out[1].iter().all(|v| *v == 0.0), "the other channel heard nothing");
    }
}

/// The parameters that hold an analysis: every band has one, a profile comes back as it was
/// stored, and they are told apart from the settings.
#[test]
fn a_profile_is_stored_in_parameters_and_read_back() {
    let rate = 48_000.0;
    let p = profile(rate, &noise(rate, 1.0, 0.3, 9));
    let mut m = Match::new();
    for which in [Side::Reference, Side::Mix] {
        let pairs = stored(which, &p);
        assert_eq!(pairs.len(), BANDS + 3);
        for (id, v) in &pairs {
            assert!(is_data(id) && m.set_param(id, *v), "{id}");
        }
        assert_eq!(profile_of(which, |id| m.param(id)), p);
    }
    assert!(SETTINGS.iter().all(|id| MATCH_INFO.param(id).is_some() && !is_data(id)));
    assert_eq!(MATCH_INFO.params.len(), SETTINGS.len() + 2 * (BANDS + 3));
    assert!(!is_data("nothing"));
    // Nothing stored: nothing analysed.
    assert_eq!(profile_of(Side::Reference, |_| None), Profile::NONE);
    assert_eq!(settings_of(|_| None), Match::new().settings());
}
