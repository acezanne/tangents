use super::*;
use crate::util::Rng;

const SR: f32 = 48_000.0;

/// A prepared amp: mint, the speaker off, serial 7, but for `params`.
fn amp(params: &[(&str, f32)]) -> Sunnnnnnn {
    let mut a = Sunnnnnnn::new();
    for (id, v) in [("condition", 0.0), ("cab", OFF as f32), ("serial", 7.0)].iter().chain(params) {
        assert!(a.set_param(id, *v), "{id}");
    }
    a.prepare(SR, 512, 2);
    a
}

/// `x` on both inputs through `a` in blocks of `block`: the left output.
fn run(a: &mut Sunnnnnnn, x: &[f32], block: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(x.len());
    for chunk in x.chunks(block) {
        let mut io = vec![chunk.to_vec(), chunk.to_vec()];
        a.process(&mut io, chunk.len());
        assert_eq!(io[0], io[1], "a mono signal stays mono");
        out.extend_from_slice(&io[0]);
    }
    out
}

fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SR).sin()).collect()
}

fn rms(y: &[f32]) -> f32 {
    (y.iter().map(|v| v * v).sum::<f32>() / y.len().max(1) as f32).sqrt()
}

fn peak(y: &[f32]) -> f32 {
    y.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn db(v: f32) -> f32 {
    20.0 * v.max(1e-12).log10()
}

/// The amplitude of `hz` in `y` (a correlation over the whole slice).
fn tone(y: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in y.iter().enumerate() {
        let ph = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(SR);
        re += f64::from(*v) * ph.cos();
        im += f64::from(*v) * ph.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / y.len() as f64) as f32
}

/// Total harmonic distortion (harmonics 2 … 9 over the fundamental) of a steady `hz` tone.
fn thd(y: &[f32], hz: f32) -> f32 {
    let f = tone(y, hz);
    let h: f32 = (2..10).map(|k| tone(y, hz * k as f32).powi(2)).sum();
    h.sqrt() / f.max(1e-12)
}

/// The last half second of an output, a whole number of periods of `hz`.
fn settled(y: &[f32], hz: f32) -> &[f32] {
    let period = SR / hz;
    let n = ((0.5 * SR / period).floor() * period).round() as usize;
    &y[y.len() - n..]
}

/// A 1.5 s tone through an amp set by `params`: its settled end.
fn steady(params: &[(&str, f32)], hz: f32, level: f32) -> Vec<f32> {
    let mut a = amp(params);
    let y = run(&mut a, &sine(hz, level, (1.5 * SR) as usize), 256);
    settled(&y, hz).to_vec()
}

/// A plucked string (Karplus–Strong): `hz`, `secs` long, damped by `keep` per pass.
fn pluck(hz: f32, secs: f32, keep: f32, seed: u32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let len = (SR / hz).round().max(2.0) as usize;
    let mut rng = Rng::new(seed);
    let mut ring: Vec<f32> = (0..len).map(|_| rng.bipolar()).collect();
    let mut out = Vec::with_capacity(n);
    let mut at = 0;
    for _ in 0..n {
        let next = (at + 1) % len;
        let v = ring[at];
        ring[at] = keep * 0.5 * (v + ring[next]);
        out.push(v);
        at = next;
    }
    out
}

/// A riff: low power chords (root, fifth, octave), muted chugs and a single-note line, about
/// `secs` long, peaking at -12 dBFS.
fn riff(secs: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let mut x = vec![0.0f32; n];
    let mut put = |at: f32, dur: f32, root: f32, chord: bool, keep: f32, seed: u32| {
        let start = (at * SR) as usize;
        let notes: &[f32] = if chord { &[1.0, 1.5, 2.0] } else { &[1.0] };
        for (k, m) in notes.iter().enumerate() {
            let s = pluck(root * m, dur, keep, seed + k as u32);
            for (i, v) in s.iter().enumerate() {
                if let Some(o) = x.get_mut(start + i + 60 * k) {
                    *o += v * if chord { 0.5 } else { 0.8 };
                }
            }
        }
    };
    let e2 = 82.41;
    let beat = 0.25;
    let mut t = 0.0;
    // Chugs on E, then G, A, E open.
    for (root, hits) in [(e2, 6), (98.0, 2), (110.0, 2), (e2, 4)] {
        for _ in 0..hits {
            put(t, beat, root, true, 0.985, (t * 1000.0) as u32);
            t += beat;
        }
    }
    put(t, 1.2, e2, true, 0.999, 9);
    t += 1.2;
    // A line: E3 G3 A3 B3 D4 E4 D4 B3, then the open E2 left to ring.
    for hz in [164.8, 196.0, 220.0, 246.9, 293.7, 329.6, 293.7, 246.9] {
        put(t, beat * 1.5, hz, false, 0.998, (hz * 3.0) as u32);
        t += beat;
    }
    put(t, (secs - t).max(0.1), e2, false, 0.9995, 77);
    let p = peak(&x).max(1e-9);
    x.iter_mut().for_each(|v| *v *= 0.25 / p);
    x
}

// ---- the plugin -----------------------------------------------------------------------------

#[test]
fn registered_with_every_parameter_and_no_latency() {
    let mut p = crate::create("tg-sunnnnnnn").expect("tg-sunnnnnnn");
    p.prepare(SR, 256, 2);
    assert_eq!((p.info().id, p.latency()), ("tg-sunnnnnnn", 0));
    for id in ["master", "normal", "brite", "bass", "mid", "treble", "presence", "condition", "cab", "serial", "input"] {
        assert!(p.param(id).is_some(), "{id}");
    }
    assert_eq!(CABS, ["4×12 close", "2×15 ribbon", "4×12 room", "off"]);
    assert!(p.tail_samples() > 0);
}

#[test]
fn every_setting_and_every_signal_stays_finite_and_bounded() {
    let n = 12_000;
    let mut rng = Rng::new(3);
    let noise: Vec<f32> = (0..n).map(|_| rng.bipolar()).collect();
    let mut impulses = vec![0.0f32; n];
    for i in (0..n).step_by(997) {
        impulses[i] = if i % 2 == 0 { 1.0 } else { -1.0 };
    }
    let signals: [(&str, Vec<f32>); 6] = [
        ("silence", vec![0.0; n]),
        ("dc", vec![1.0; n]),
        ("full-scale sine", sine(1000.0, 1.0, n)),
        ("full-scale low sine", sine(41.0, 1.0, n)),
        ("impulses", impulses),
        ("noise", noise),
    ];
    for corner in 0..64u32 {
        let pick = |bit: u32| if corner & (1 << bit) != 0 { 1.0 } else { 0.0 };
        let params = [
            ("master", 1.0),
            ("normal", pick(0)),
            ("brite", pick(1)),
            ("bass", pick(2)),
            ("mid", pick(3)),
            ("treble", pick(4)),
            ("presence", pick(5)),
            ("condition", pick(0) * pick(5)),
            ("cab", (corner % 4) as f32),
        ];
        for (name, x) in &signals {
            let mut a = amp(&params);
            let y = run(&mut a, x, 333);
            assert!(y.iter().all(|v| v.is_finite()), "{name}, corner {corner}: not finite");
            // Master's top is +6 dB on a full-power stage; the cabinets' peaks add a little.
            assert!(peak(&y) < 8.0, "{name}, corner {corner}: peak {}", peak(&y));
        }
    }
}

#[test]
fn hostile_values_and_inputs_do_not_break_it() {
    let mut a = amp(&[("normal", 1.0), ("brite", 1.0), ("condition", 1.0)]);
    for id in ["master", "normal", "brite", "bass", "mid", "treble", "presence", "condition", "cab", "serial", "input"] {
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1e30, 1e30] {
            assert!(a.set_param(id, v));
        }
    }
    let mut x = sine(220.0, 0.8, 4800);
    x[100] = f32::NAN;
    x[200] = f32::INFINITY;
    let y = run(&mut a, &x, 64);
    assert!(y.iter().all(|v| v.is_finite()));
    // Odd rates.
    for sr in [8000.0, 22_050.0, 192_000.0] {
        a.prepare(sr, 64, 2);
        let y = run(&mut a, &sine(440.0, 0.5, 4096), 64);
        assert!(y.iter().all(|v| v.is_finite()) && peak(&y) < 8.0, "{sr}");
    }
}

#[test]
fn silence_in_is_silence_out_and_the_amp_sleeps() {
    let mut a = amp(&[("normal", 1.0), ("brite", 1.0), ("condition", 1.0), ("cab", 2.0)]);
    let y = run(&mut a, &vec![0.0; 96_000], 512);
    assert!(y.iter().all(|v| *v == 0.0), "never woken: nothing at all");
    assert!(a.asleep);
}

// ---- the tone stack -------------------------------------------------------------------------

/// A complex number, for an independent solve of the stack.
#[derive(Clone, Copy, Debug)]
struct C(f64, f64);

impl C {
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
    fn sub(self, o: C) -> C {
        C(self.0 - o.0, self.1 - o.1)
    }
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn div(self, o: C) -> C {
        let d = o.0 * o.0 + o.1 * o.1;
        C((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
    fn abs(self) -> f64 {
        (self.0 * self.0 + self.1 * self.1).sqrt()
    }
}

/// The stack's output at `hz` by Gaussian elimination on the complex nodal equations (no
/// polynomials): an independent check of `stack::analog`.
fn stack_direct(k: &Knobs, hz: f64) -> f64 {
    let s = C(0.0, std::f64::consts::TAU * hz);
    let t = stack::audio_taper(k.treble);
    let l = stack::audio_taper(k.bass).max(1e-3);
    let m = k.mid.max(1e-3);
    let g = |r: f64| C(1.0 / r, 0.0);
    let cap = |c: f64| s.mul(C(c, 0.0));
    let (gt, gs, gb, gm) = (g(stack::R_TREBLE), g(stack::R_SLOPE), g(stack::R_BASS * l), g(stack::R_MID * m));
    let (ct, cb, cm) = (cap(stack::C_TREBLE), cap(stack::C_BASS), cap(stack::C_MID));
    let z = C(0.0, 0.0);
    let neg = |c: C| z.sub(c);
    let mut a = [
        [gt.add(ct), z, neg(gt), z, ct],
        [z, gs.add(cb).add(cm), neg(cb), neg(cm), gs],
        [neg(gt), neg(cb), gt.add(cb).add(gb), neg(gb), z],
        [z, neg(cm), neg(gb), gb.add(gm).add(cm), z],
    ];
    for i in 0..4 {
        let p = (i..4).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs())).unwrap();
        a.swap(i, p);
        for r in 0..4 {
            if r != i {
                let f = a[r][i].div(a[i][i]);
                for c in i..5 {
                    a[r][c] = a[r][c].sub(f.mul(a[i][c]));
                }
            }
        }
    }
    let v = |i: usize| a[i][4].div(a[i][i]);
    let out = v(2).add(v(0).sub(v(2)).mul(C(t, 0.0)));
    20.0 * out.abs().log10()
}

#[test]
fn the_stack_solved_by_polynomials_matches_a_direct_solve() {
    for (b, m, t) in [(0.5, 0.5, 0.5), (0.0, 1.0, 0.2), (1.0, 0.0, 1.0), (0.3, 0.7, 0.9)] {
        let k = Knobs { bass: b, mid: m, treble: t, drift: [1.0; 4] };
        for hz in [30.0, 100.0, 400.0, 1000.0, 3000.0, 9000.0] {
            let (poly, direct) = (stack::response_db(&k, hz), stack_direct(&k, hz));
            assert!((poly - direct).abs() < 0.01, "b{b} m{m} t{t} at {hz}: {poly} vs {direct}");
        }
    }
}

#[test]
fn bass_mid_and_treble_move_their_bands_and_noon_scoops_the_mids() {
    let at = |b: f64, m: f64, t: f64, hz: f64| stack::response_db(&Knobs { bass: b, mid: m, treble: t, drift: [1.0; 4] }, hz);
    // Each knob moves its own band most.
    let swing = |f: &dyn Fn(f64) -> f64| f(1.0) - f(0.0);
    let bass = |hz: f64| swing(&|v| at(v, 0.5, 0.5, hz));
    let mid = |hz: f64| swing(&|v| at(0.5, v, 0.5, hz));
    let treble = |hz: f64| swing(&|v| at(0.5, 0.5, v, hz));
    assert!(bass(60.0) > 10.0 && bass(60.0) > 3.0 * bass(3000.0).abs(), "bass: {} at 60, {} at 3k", bass(60.0), bass(3000.0));
    assert!(mid(800.0) > 8.0 && mid(800.0) > mid(60.0) + 6.0, "mid: {} at 800, {} at 60", mid(800.0), mid(60.0));
    assert!(treble(5000.0) > 10.0 && treble(5000.0) > 3.0 * treble(100.0).abs(), "treble: {} at 5k, {} at 100", treble(5000.0), treble(100.0));
    // Everything at noon: the mids sit well under the lows and the highs.
    let (low, mids, high) = (at(0.5, 0.5, 0.5, 80.0), at(0.5, 0.5, 0.5, 900.0), at(0.5, 0.5, 0.5, 5000.0));
    assert!(mids < low - 6.0 && mids < high - 3.0, "scoop: {low:.1} / {mids:.1} / {high:.1}");
    // The digital filter follows the analog one below a few kilohertz.
    let mut a = amp(&[]);
    let k = Knobs::default();
    a.amps[0].stack.set(&k, f64::from(SR) * FACTOR as f64);
    let fs = SR * FACTOR as f32;
    for hz in [100.0f32, 1000.0, 4000.0] {
        let x: Vec<f32> = (0..(fs as usize / 2)).map(|i| (std::f32::consts::TAU * hz * i as f32 / fs).sin()).collect();
        let y: Vec<f32> = x.iter().map(|v| a.amps[0].stack.run(*v)).collect();
        let tail = &y[y.len() / 2..];
        let got = db(rms(tail) * std::f32::consts::SQRT_2);
        let want = stack::response_db(&k, f64::from(hz)) as f32;
        assert!((got - want).abs() < 0.3, "{hz}: {got} vs {want}");
    }
}

// ---- the amp --------------------------------------------------------------------------------

#[test]
fn low_volume_is_clean_high_volume_saturates_and_compresses() {
    let level = 0.25;
    let clean = steady(&[("normal", 0.25), ("brite", 0.0)], 220.0, level);
    let edge = steady(&[("normal", 0.5), ("brite", 0.0)], 220.0, level);
    let full = steady(&[("normal", 1.0), ("brite", 0.0)], 220.0, level);
    let (t0, t1, t2) = (thd(&clean, 220.0), thd(&edge, 220.0), thd(&full, 220.0));
    assert!(t0 < 0.01, "clean: {:.2} %", 100.0 * t0);
    assert!(t1 > t0 && t1 < 0.08, "edge: {:.2} %", 100.0 * t1);
    assert!(t2 > 0.12, "full: {:.2} %", 100.0 * t2);
    // The pot's travel from a quarter to full is +16 dB at the first grid; the output rises
    // far less (the power stage compresses).
    let pot = 20.0 * (stack::audio_taper(1.0) / stack::audio_taper(0.25)).log10() as f32;
    let rise = db(rms(&full)) - db(rms(&clean));
    assert!(rise < pot * 0.6, "the output rose {rise:.1} db for {pot:.1} db more drive");
}

#[test]
fn the_brite_channel_is_brighter_turned_down_and_even_at_full() {
    let ratio = |normal: f32, brite: f32| {
        let lo = steady(&[("normal", normal), ("brite", brite), ("master", 0.9)], 200.0, 0.01);
        let hi = steady(&[("normal", normal), ("brite", brite), ("master", 0.9)], 5000.0, 0.01);
        db(rms(&hi)) - db(rms(&lo))
    };
    let (n, b) = (ratio(0.4, 0.0), ratio(0.0, 0.4));
    assert!(b > n + 4.0, "brite at 0.4 is brighter: {b:.1} vs normal {n:.1}");
    let (n, b) = (ratio(1.0, 0.0), ratio(0.0, 1.0));
    assert!((b - n).abs() < 1.0, "at full they are alike: {b:.1} vs {n:.1}");
}

#[test]
fn presence_lifts_the_highs_only() {
    let at = |presence: f32, hz: f32| db(rms(&steady(&[("normal", 0.3), ("presence", presence)], hz, 0.05)));
    let lift = |hz: f32| at(1.0, hz) - at(0.0, hz);
    assert!(lift(6000.0) > 2.5, "6 kHz: {:.1} db", lift(6000.0));
    assert!(lift(150.0).abs() < 0.5, "150 Hz: {:.1} db", lift(150.0));
}

#[test]
fn a_high_note_at_full_drive_does_not_alias() {
    // 3.1 kHz at full drive, the speaker off: the harmonics past the host's Nyquist would fold
    // to frequencies that are not harmonics; measure them against the fundamental.
    let hz = 3100.0;
    let y = steady(&[("normal", 1.0), ("brite", 1.0), ("treble", 1.0), ("presence", 1.0)], hz, 0.5);
    let f = tone(&y, hz);
    let mut worst = f32::MIN;
    for k in 8..=30 {
        let h = hz * k as f32;
        let folded = (h % SR).min(SR - h % SR);
        if folded < 20.0 || (folded / hz - (folded / hz).round()).abs() * hz < 60.0 {
            continue;
        }
        worst = worst.max(db(tone(&y, folded) / f));
    }
    eprintln!("worst alias: {worst:.1} db under the fundamental");
    assert!(worst < -60.0, "worst alias {worst:.1} db");
}

#[test]
fn a_step_in_any_control_glides() {
    // A quiet low tone, clean; then each control jumps: no sample-to-sample step much larger
    // than the tone's own.
    for (id, from, to) in [
        ("master", 0.1, 1.0),
        ("input", -12.0, 24.0),
        ("normal", 0.1, 0.6),
        ("brite", 0.0, 0.8),
        ("bass", 0.0, 1.0),
        ("mid", 0.0, 1.0),
        ("treble", 0.0, 1.0),
        ("presence", 0.0, 1.0),
        ("cab", 3.0, 1.0),
    ] {
        let mut a = amp(&[(id, from), ("normal", if id == "normal" { from } else { 0.35 })]);
        let x = sine(110.0, 0.1, (0.6 * SR) as usize);
        let _ = run(&mut a, &x, 128);
        a.set_param(id, to);
        let y = run(&mut a, &x, 128);
        let steady_step = y[y.len() / 2..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let jump = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(jump < 2.0 * steady_step + 1e-3, "{id}: a step of {jump} where the tone steps {steady_step}");
    }
}

#[test]
fn stereo_runs_two_amps_mono_one() {
    let mut a = amp(&[("normal", 0.6)]);
    let l = sine(220.0, 0.2, 4800);
    let mut io = vec![l.clone(), vec![0.0; 4800]];
    a.process(&mut io, 4800);
    assert!(peak(&io[0]) > 0.01 && peak(&io[1]) < 1e-6, "each side its own amp");
    let mut io = vec![l.clone(), l];
    a.process(&mut io, 4800);
    assert_eq!(io[0], io[1]);
}

// ---- the speaker ----------------------------------------------------------------------------

/// A sine's level (dB) through one cabinet setting.
fn through_cab(which: usize, hz: f32) -> f32 {
    let mut c = cab::Cabs::default();
    c.prepare(SR, which);
    let x = sine(hz, 0.5, (0.4 * SR) as usize);
    let y: Vec<f32> = x.iter().map(|v| c.run(*v)).collect();
    db(rms(&y[y.len() / 2..]) / rms(&x[x.len() / 2..]))
}

#[test]
fn each_cabinet_is_band_limited_and_distinct_and_off_is_flat() {
    let bands = [60.0, 120.0, 400.0, 1000.0, 2000.0, 3500.0, 6000.0, 10_000.0];
    let curves: Vec<Vec<f32>> = (0..4).map(|w| bands.iter().map(|hz| through_cab(w, *hz)).collect()).collect();
    for (w, c) in curves.iter().enumerate().take(3) {
        eprintln!("{}: {:?}", CABS[w], c.iter().map(|v| format!("{v:.1}")).collect::<Vec<_>>());
        // The speaker's top: 10 kHz far under 1 kHz.
        assert!(c[7] < c[3] - 18.0, "{}: 10 kHz {:.1} vs 1 kHz {:.1}", CABS[w], c[7], c[3]);
        // The low cut under the cabinet's resonance.
        assert!(through_cab(w, 30.0) < c[0].max(c[1]) - 6.0, "{}: 30 Hz cut", CABS[w]);
    }
    // Off: flat.
    assert!(curves[OFF].iter().all(|v| v.abs() < 0.01), "off: {:?}", curves[OFF]);
    // The ribbon is the darkest at 3.5 kHz, the close mic the most forward there; the 2×15 the
    // deepest at 60 Hz; the room keeps the most of 6 kHz.
    let at = |w: usize, b: usize| curves[w][b];
    assert!(at(1, 5) < at(0, 5) - 3.0 && at(1, 5) < at(2, 5) - 3.0, "ribbon darker");
    assert!(at(1, 0) > at(0, 0) + 3.0 && at(1, 0) > at(2, 0) + 3.0, "2×15 deeper");
    assert!(at(2, 6) > at(0, 6) && at(2, 6) > at(1, 6), "room more open at 6 kHz");
    // Each pair differs clearly somewhere.
    for a in 0..4 {
        for b in a + 1..4 {
            let most = curves[a].iter().zip(&curves[b]).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
            assert!(most > 4.0, "{} and {} alike", CABS[a], CABS[b]);
        }
    }
    // Their levels match over the guitar's band, roughly.
    for (w, name) in CABS.iter().enumerate().take(3) {
        let n = 32;
        let power: f32 =
            (0..n).map(|k| 10f32.powf(cab_response_db(w, 80.0 * (5000.0f32 / 80.0).powf((k as f32 + 0.5) / n as f32), SR) / 10.0)).sum::<f32>()
                / n as f32;
        assert!(db(power.sqrt()).abs() < 1.5, "{name}: {:.1} db", db(power.sqrt()));
    }
}

#[test]
fn the_room_has_its_first_reflections() {
    let mut c = cab::Cabs::default();
    c.prepare(SR, 2);
    let mut x = vec![0.0f32; 4800];
    x[0] = 1.0;
    let y: Vec<f32> = x.iter().map(|v| c.run(*v)).collect();
    // The floor's bounce arrives 2.9 ms after the direct sound has died down.
    let early = rms(&y[100..130]);
    let floor = rms(&y[(0.0029 * SR) as usize + 5..(0.0029 * SR) as usize + 60]);
    assert!(floor > 0.3 * early, "a reflection: {floor} vs {early}");
}

// ---- condition ------------------------------------------------------------------------------

/// A short riff and then silence through an amp at `condition`, played as the transport does
/// (from timeline sample 0): the output.
fn worn(condition: f32, serial: f32, block: usize) -> Vec<f32> {
    let mut a = amp(&[("normal", 0.8), ("brite", 0.6), ("condition", condition), ("serial", serial), ("cab", 0.0)]);
    a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
    let mut x = riff(2.0);
    x.extend(std::iter::repeat_n(0.0, (5.0 * SR) as usize));
    run(&mut a, &x, block)
}

#[test]
fn mint_adds_nothing_and_trash_hums_and_hisses_within_its_ceiling() {
    let span = |y: &[f32], from: f32, to: f32| -> Vec<f32> { y[(from * SR) as usize..(to * SR) as usize].to_vec() };
    let mint = worn(0.0, 7.0, 512);
    // Mint: after the notes have rung out (the riff's last note is let ring), exactly nothing.
    assert!(span(&mint, 4.7, 7.0).iter().all(|v| *v == 0.0), "mint is silent once the notes end");
    let half = worn(0.5, 7.0, 512);
    let trash = worn(1.0, 7.0, 512);
    // The noise alone: between the riff's end (2 s, its tail still in the amp) and the
    // fade (4 s): take 3.4 … 3.9 s, then subtract what mint plays there.
    let noise = |y: &[f32]| {
        let a = span(y, 3.4, 3.9);
        let m = span(&mint, 3.4, 3.9);
        db(rms(&a.iter().zip(&m).map(|(x, y)| x - y).collect::<Vec<_>>()))
    };
    let (h, t) = (noise(&half), noise(&trash));
    eprintln!("noise floor (awake, master 0.5, normal 0.8, brite 0.6): half {h:.1} dbfs, trash {t:.1} dbfs");
    assert!(t > -80.0 && t < -45.0, "trash: {t:.1} dbfs");
    assert!(h < t - 6.0, "half under trash: {h:.1} vs {t:.1}");
    // The hum: 120 Hz stands out of the trash noise.
    let n = span(&trash, 3.4, 3.9);
    assert!(tone(&n, 120.0) > 4.0 * tone(&n, 1000.0), "a 120 Hz ripple");
    // Asleep again two and a half seconds (and a block) after the input stopped: exactly nothing.
    assert!(span(&trash, 4.7, 7.0).iter().all(|v| *v == 0.0), "trash falls silent too");
}

#[test]
fn the_wear_is_deterministic_by_serial_and_follows_the_timeline() {
    let a = worn(1.0, 42.0, 512);
    let b = worn(1.0, 42.0, 512);
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()), "bit-identical");
    // Other block sizes (a bounce's): the same within float rounding.
    let c = worn(1.0, 42.0, 1024);
    let diff = a.iter().zip(&c).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-4, "live ≈ bounce: {diff}");
    // Another serial: another amp.
    let d = worn(1.0, 43.0, 512);
    assert!(a.iter().zip(&d).any(|(x, y)| (x - y).abs() > 1e-5));
}

#[test]
fn trash_sags_harder_and_recovers_slower_than_mint() {
    let droop = |c: f32| {
        let mut a = amp(&[("normal", 1.0), ("brite", 1.0), ("condition", c)]);
        let _ = run(&mut a, &sine(110.0, 0.5, (0.5 * SR) as usize), 256);
        let low = a.supply.level;
        let _ = run(&mut a, &vec![0.0; (0.1 * SR) as usize], 256);
        (1.0 - low, 1.0 - a.supply.level)
    };
    let (mint, mint_after) = droop(0.0);
    let (trash, trash_after) = droop(1.0);
    assert!(trash > 2.5 * mint && mint > 0.01, "droop: mint {mint:.3}, trash {trash:.3}");
    assert!(trash_after / trash > mint_after / mint.max(1e-9), "recovery: mint {mint_after:.4}, trash {trash_after:.4}");
}

#[test]
fn rough_condition_crackles_and_rings_only_past_its_threshold() {
    let w = Wear::new(5);
    let events = |rough: f32, moving: bool| (0..20_000).filter(|k| w.crackle(*k, 64, SR, rough, moving).is_some()).count();
    assert_eq!(events(0.0, true), 0);
    let (rest, turning) = (events(1.0, false), events(1.0, true));
    assert!(rest > 0 && turning > 5 * rest, "{rest} at rest, {turning} while turning");
    assert_eq!(Wear::rough(ROUGH_FROM - 0.01), 0.0);
}

// ---- cost -----------------------------------------------------------------------------------

#[test]
fn it_runs_many_times_faster_than_realtime() {
    let secs = 10.0;
    let x = riff(secs);
    let mut y = x.clone();
    y.rotate_left(1000);
    for (label, stereo) in [("mono", false), ("stereo", true)] {
        let mut a = amp(&[("normal", 0.8), ("condition", 0.7), ("cab", 2.0)]);
        let start = std::time::Instant::now();
        for (l, r) in x.chunks(512).zip(y.chunks(512)) {
            let mut io = vec![l.to_vec(), if stereo { r.to_vec() } else { l.to_vec() }];
            a.process(&mut io, l.len());
        }
        let took = start.elapsed().as_secs_f32();
        eprintln!("tg-sunnnnnnn {label}: {secs} s at 48 kHz in {took:.3} s: {:.0}× realtime", secs / took);
        assert!(secs / took > 3.0, "{label}: {:.1}× realtime", secs / took);
    }
}

#[test]
#[ignore = "a survey of the voicing: cargo test -- --ignored --nocapture survey"]
fn survey() {
    for v in [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0] {
        let y = steady(&[("normal", v), ("brite", 0.0)], 220.0, 0.25);
        eprintln!("normal {v:.1}: out {:6.1} db rms, thd {:5.1} %", db(rms(&y)), 100.0 * thd(&y, 220.0));
    }
}

/// Writes 32-bit float mono WAV.
fn write_wav(path: &std::path::Path, x: &[f32]) {
    let mut b = Vec::with_capacity(44 + 4 * x.len());
    let data = (4 * x.len()) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(SR as u32).to_le_bytes());
    b.extend_from_slice(&(SR as u32 * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for v in x {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

#[test]
#[ignore = "renders the demos into $TG_DEMO_DIR"]
fn demos() {
    let Ok(dir) = std::env::var("TG_DEMO_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let x = riff(8.0);
    write_wav(&dir.join("00-dry-riff.wav"), &x);
    let render = |name: &str, params: &[(&str, f32)], x: &[f32]| {
        let mut a = amp(params);
        a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
        let y = run(&mut a, x, 512);
        eprintln!("{name}: peak {:.1} dbfs, rms {:.1} dbfs", db(peak(&y)), db(rms(&y)));
        write_wav(&dir.join(format!("{name}.wav")), &y);
    };
    let base = [("condition", 0.2), ("cab", 0.0), ("bass", 0.5), ("mid", 0.5), ("treble", 0.55), ("presence", 0.4)];
    let with = |more: &[(&'static str, f32)]| -> Vec<(&'static str, f32)> { base.iter().copied().chain(more.iter().copied()).collect() };
    render("01-clean", &with(&[("normal", 0.3), ("brite", 0.2), ("master", 0.95)]), &x);
    render("02-edge-of-breakup", &with(&[("normal", 0.55), ("brite", 0.4), ("master", 0.8)]), &x);
    render("03-full-roar", &with(&[("normal", 1.0), ("brite", 0.8), ("presence", 0.6), ("master", 0.7)]), &x);
    for (k, name) in ["04-cab-4x12-close", "05-cab-2x15-ribbon", "06-cab-4x12-room", "07-cab-off"].iter().enumerate() {
        render(name, &with(&[("normal", 0.7), ("brite", 0.5), ("master", 0.65), ("cab", k as f32)]), &x);
    }
    for (c, name) in [(0.0, "08-condition-mint"), (0.5, "09-condition-half"), (1.0, "10-condition-trash")] {
        render(name, &with(&[("normal", 0.7), ("brite", 0.5), ("master", 0.7), ("condition", c)]), &x);
    }
    // Trash, nothing played: one inaudible tick (-80 dBFS) wakes it; its noise for two seconds,
    // then the fade, then silence. Volumes up, so the hiss is heard as it would be.
    let mut tick = vec![0.0f32; (4.0 * SR) as usize];
    tick[0] = 1e-4;
    render("11-trash-silent-input", &with(&[("normal", 0.8), ("brite", 0.6), ("master", 0.7), ("condition", 1.0)]), &tick);
}

// ---- input gain -----------------------------------------------------------------------------

/// An FNV-1a hash of the output's bits: what the amp played, exactly.
fn bits_hash(y: &[f32]) -> u64 {
    y.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3))
}

/// The golden renders: a riff through a few settings (worn too), played as the transport does.
fn golden() -> Vec<u64> {
    let settings: [&[(&str, f32)]; 3] = [
        &[],
        &[("normal", 1.0), ("brite", 0.8), ("master", 0.7), ("condition", 0.7), ("cab", 0.0), ("serial", 12.0)],
        &[("normal", 0.4), ("brite", 0.1), ("presence", 0.9), ("cab", 2.0)],
    ];
    settings
        .iter()
        .map(|params| {
            let mut a = amp(params);
            a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
            bits_hash(&run(&mut a, &riff(3.0), 512))
        })
        .collect()
}

/// The hashes `golden` gave before the input gain was added.
const GOLDEN: [u64; 3] = [0x970a_cee9_92d1_45c3, 0xccab_1bab_2340_7d77, 0xd0cc_6250_da4d_9c68];

#[test]
fn input_at_its_default_plays_bit_for_bit_as_before() {
    assert_eq!(golden(), GOLDEN);
    assert_eq!(input_gain(0.0).to_bits(), 1.0f32.to_bits());
    let p = SUNNNNNNN_INFO.param("input").expect("input");
    assert_eq!((p.min, p.max, p.default, p.unit), (-12.0, 24.0, 0.0, Unit::Db));
    // Set to 0 dB explicitly (a project that saved it): the same.
    let mut a = amp(&[("input", 0.0)]);
    a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
    assert_eq!(bits_hash(&run(&mut a, &riff(3.0), 512)), GOLDEN[0]);
}

#[test]
fn input_drives_a_quiet_source_into_breakup() {
    // A -24 dBFS sine at the default volumes: the thd climbs with the input gain.
    let level = 10f32.powf(-24.0 / 20.0);
    let mut last = 0.0;
    for g in [-12.0, 0.0, 6.0, 12.0, 18.0, 24.0] {
        let t = thd(&steady(&[("input", g)], 220.0, level), 220.0);
        assert!(t >= last, "{g} db: thd {:.2} % after {:.2} %", 100.0 * t, 100.0 * last);
        last = t;
    }
    assert!(last > 0.1, "+24 db: {:.1} %", 100.0 * last);
    // +24 dB on a -24 dBFS sine is a 0 dBFS sine at 0 dB (mint: no noise to tell them apart).
    for (normal, brite) in [(0.5, 0.25), (1.0, 1.0)] {
        let pushed = steady(&[("normal", normal), ("brite", brite), ("input", 24.0)], 220.0, 10f32.powf(-24.0 / 20.0));
        let full = steady(&[("normal", normal), ("brite", brite)], 220.0, 1.0);
        let (a, b) = (thd(&pushed, 220.0), thd(&full, 220.0));
        assert!((a - b).abs() < 0.002, "{normal}/{brite}: {:.2} % vs {:.2} %", 100.0 * a, 100.0 * b);
        assert!((db(rms(&pushed)) - db(rms(&full))).abs() < 0.05);
    }
}

#[test]
fn input_extremes_stay_finite_and_bounded() {
    let n = 12_000;
    let mut rng = Rng::new(5);
    let noise: Vec<f32> = (0..n).map(|_| rng.bipolar()).collect();
    for g in [-12.0, 0.0, 24.0] {
        for (normal, brite, presence) in [(0.0, 0.0, 0.0), (1.0, 1.0, 1.0), (1.0, 0.0, 1.0)] {
            for x in [sine(41.0, 1.0, n), sine(1000.0, 1.0, n), vec![1.0; n], noise.clone()] {
                let mut a = amp(&[("input", g), ("normal", normal), ("brite", brite), ("presence", presence), ("master", 1.0), ("condition", 1.0)]);
                let y = run(&mut a, &x, 333);
                assert!(y.iter().all(|v| v.is_finite()) && peak(&y) < 8.0, "{g} db: peak {}", peak(&y));
            }
        }
    }
}

#[test]
fn master_is_a_clean_level_after_the_amp() {
    // The volumes fixed, master swept: the thd does not move, the level follows master's db.
    let at = |m: f32| steady(&[("normal", 0.8), ("brite", 0.5), ("master", m)], 220.0, 0.25);
    let reference = at(1.0);
    let (t0, r0) = (thd(&reference, 220.0), rms(&reference));
    for m in [0.2, 0.5, 0.8] {
        let y = at(m);
        assert!((thd(&y, 220.0) - t0).abs() < 1e-4, "master {m}: thd {} vs {t0}", thd(&y, 220.0));
        let want = master_db(m).unwrap() - master_db(1.0).unwrap();
        assert!((db(rms(&y)) - db(r0) - want).abs() < 0.01, "master {m}");
    }
}

#[test]
#[ignore = "prints the golden hashes and the input survey: cargo test -- --ignored --nocapture input_survey"]
fn input_survey() {
    eprintln!("golden: {:x?}", golden());
    // Master: the thd of a sine at fixed volumes while master sweeps.
    for m in [0.2, 0.5, 0.8, 1.0] {
        let y = steady(&[("normal", 0.8), ("brite", 0.5), ("master", m)], 220.0, 0.25);
        eprintln!("master {m:.1}: out {:6.1} db rms, thd {:6.2} %", db(rms(&y)), 100.0 * thd(&y, 220.0));
    }
    // Volumes full: thd for quieter sources.
    for level_db in [0.0f32, -6.0, -12.0, -18.0, -24.0, -36.0] {
        let level = 10f32.powf(level_db / 20.0);
        let y = steady(&[("normal", 1.0), ("brite", 1.0)], 220.0, level);
        eprintln!("volumes full, sine {level_db:5.1} dbfs: out {:6.1} db rms, thd {:6.2} %", db(rms(&y)), 100.0 * thd(&y, 220.0));
    }
    // The default volumes: thd for quieter sources.
    for level_db in [0.0f32, -12.0, -24.0] {
        let level = 10f32.powf(level_db / 20.0);
        let y = steady(&[], 220.0, level);
        eprintln!("default volumes, sine {level_db:5.1} dbfs: out {:6.1} db rms, thd {:6.2} %", db(rms(&y)), 100.0 * thd(&y, 220.0));
    }
    // The input swept: a -24 dBFS sine and the riff at -24 dBFS peak, the default volumes.
    let quiet = 10f32.powf(-24.0 / 20.0);
    let x: Vec<f32> = riff(4.0).iter().map(|v| v * 4.0 * quiet).collect();
    for g in [-12.0, 0.0, 6.0, 12.0, 18.0, 24.0] {
        let y = steady(&[("input", g)], 220.0, quiet);
        let mut a = amp(&[("input", g)]);
        let r = run(&mut a, &x, 512);
        eprintln!(
            "input {g:+5.1} db, sine -24 dbfs: out {:6.1} db rms, thd {:6.2} %; riff: out {:6.1} db rms, {:6.1} dbfs peak",
            db(rms(&y)),
            100.0 * thd(&y, 220.0),
            db(rms(&r)),
            db(peak(&r))
        );
    }
}

#[test]
#[ignore = "renders the input demos into $TG_DEMO_DIR"]
fn input_demos() {
    let Ok(dir) = std::env::var("TG_DEMO_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    // A quiet source: the riff peaking at -24 dBFS.
    let x: Vec<f32> = riff(8.0).iter().map(|v| v * 0.25).collect();
    for (name, g) in [("input-0db", 0.0), ("input-plus18db", 18.0)] {
        let params = [("condition", 0.2), ("cab", 0.0), ("normal", 0.6), ("brite", 0.4), ("treble", 0.55), ("master", 0.75), ("input", g)];
        let mut a = amp(&params);
        a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
        let y = run(&mut a, &x, 512);
        eprintln!("{name}: peak {:.1} dbfs, rms {:.1} dbfs", db(peak(&y)), db(rms(&y)));
        write_wav(&dir.join(format!("{name}.wav")), &y);
    }
}

// ---- the pitch tracker ----------------------------------------------------------------------

/// `x` through a fresh tracker: its last reading.
fn track(x: &[f32]) -> Option<pitch::Pitch> {
    let mut t = pitch::Tracker::default();
    t.prepare(SR);
    for v in x {
        t.push(*v);
    }
    t.found
}

fn cents(got: f32, want: f32) -> f32 {
    1200.0 * (got / want).log2()
}

/// A plucked tone made of its harmonics (1 … 10), each decaying faster the higher it is; `weak`
/// scales the fundamental.
fn harmonic_pluck(hz: f32, secs: f32, weak: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            (1..=10)
                .filter(|k| hz * *k as f32 <= 0.45 * SR)
                .map(|k| {
                    let a = if k == 1 { weak } else { 1.0 / k as f32 };
                    0.2 * a * (-t * (1.0 + 0.6 * k as f32)).exp() * (std::f32::consts::TAU * hz * k as f32 * t + 0.7 * k as f32).sin()
                })
                .sum()
        })
        .collect()
}

#[test]
fn the_tracker_reads_notes_from_b0_to_e6_within_two_cents() {
    let mut worst = 0.0f32;
    // B0 (30.9 Hz) … E6 (1319 Hz), sines and harmonic plucks (one with a weak fundamental).
    for midi in [23, 28, 33, 40, 45, 52, 57, 64, 69, 76, 81, 88] {
        let hz = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
        for (what, x) in [("sine", sine(hz, 0.3, (0.6 * SR) as usize)), ("pluck", harmonic_pluck(hz, 0.6, 1.0)), ("weak", harmonic_pluck(hz, 0.6, 0.15))] {
            let got = track(&x).unwrap_or_else(|| panic!("{what} {midi}: no reading"));
            let c = cents(got.hz, hz);
            assert!(c.abs() < 2.0, "{what} {midi} ({hz:.1} Hz): {:.1} Hz, {c:.2} cents", got.hz);
            worst = worst.max(c.abs());
        }
    }
    // Karplus-Strong plucks: their pitch is the rate over the loop (`pluck` averages each
    // sample with the next one, so the loop is half a sample short of its length).
    for len in [1300usize, 580, 291, 145, 72, 48] {
        let hz = SR / (len as f32 - 0.5);
        let x: Vec<f32> = pluck(SR / len as f32, 0.6, 0.996, len as u32).iter().map(|v| 0.3 * v).collect();
        let got = track(&x).unwrap_or_else(|| panic!("karplus {len}: no reading"));
        let c = cents(got.hz, hz);
        assert!(c.abs() < 2.0, "karplus {hz:.1} Hz: {:.1}, {c:.2} cents", got.hz);
        worst = worst.max(c.abs());
    }
    eprintln!("tracker: worst {worst:.2} cents");
}

#[test]
fn the_tracker_reads_detuning_and_ignores_silence_and_noise() {
    for off in [-20.0f32, -7.0, 3.0, 10.0, 35.0] {
        let hz = 110.0 * 2f32.powf(off / 1200.0);
        let got = track(&harmonic_pluck(hz, 0.6, 0.5)).unwrap();
        let c = cents(got.hz, 110.0);
        assert!((c - off).abs() < 1.5, "{off}: read {c:.2}");
    }
    assert!(track(&vec![0.0; 24_000]).is_none());
    let mut rng = Rng::new(9);
    let noise: Vec<f32> = (0..24_000).map(|_| 0.3 * rng.bipolar()).collect();
    assert!(track(&noise).is_none(), "noise: {:?}", track(&noise));
}

#[test]
fn the_steadied_readout_holds_its_note() {
    let mut s = pitch::Steady::default();
    let at = |cents: f32| Some(pitch::Pitch { hz: 440.0 * 2f32.powf(cents / 1200.0), clarity: 0.95 });
    // A note played between A and A♯, wobbling: it stays on A.
    for c in [45.0, 55.0, 48.0, 58.0, 52.0, 47.0] {
        let (n, _) = s.feed(at(c)).unwrap();
        assert_eq!(n, 69);
    }
    // A few dropped readings keep it; many clear it.
    assert!(s.feed(None).is_some());
    for _ in 0..5 {
        s.feed(None);
    }
    assert!(s.feed(None).is_none());
    let (n, c) = s.feed(at(-12.0)).unwrap();
    assert_eq!(n, 69);
    assert!((c + 12.0).abs() < 0.1);
}

#[test]
fn the_tracker_runs_only_while_a_tuner_is_open_or_the_loop_is_on() {
    // Closed: nothing tracks, nothing is read.
    let mut a = amp(&[]);
    let x = sine(220.0, 0.3, 24_000);
    let _ = run(&mut a, &x, 512);
    assert_eq!((a.amp_reading(), a.tracker.analyses), (None, 0));
    // The loop on: it tracks (and reads the note).
    let mut b = amp(&[("feedback", 1.0)]);
    let _ = run(&mut b, &x, 512);
    let r = b.amp_reading().unwrap();
    assert!(cents(r.hz, 220.0).abs() < 2.0 && r.count > 0, "{r:?}");
    // A tuner open: every amp tracks; closed again, it stops.
    set_tuner_open(true);
    let _ = run(&mut a, &x, 512);
    let r = a.amp_reading();
    set_tuner_open(false);
    assert!(r.is_some_and(|r| cents(r.hz, 220.0).abs() < 2.0), "{r:?}");
    let _ = run(&mut a, &x, 512);
    assert_eq!(a.amp_reading(), None);
}

// ---- room feedback --------------------------------------------------------------------------

/// A held power chord (A2) then a single sustained note (E3), decaying, `secs` long.
fn held(secs: f32, level: f32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    let mut x = vec![0.0f32; n];
    for (k, m) in [1.0, 1.5, 2.0].iter().enumerate() {
        for (i, v) in pluck(110.0 * m, 4.0, 0.9993, 3 + k as u32).iter().enumerate() {
            if let Some(o) = x.get_mut(i + 60 * k) {
                *o += 0.5 * v;
            }
        }
    }
    let at = (0.5 * secs * SR) as usize;
    for (i, v) in pluck(164.8, secs * 0.5, 0.9995, 11).iter().enumerate() {
        if let Some(o) = x.get_mut(at + i) {
            *o += 0.8 * v;
        }
    }
    let p = peak(&x).max(1e-9);
    x.iter_mut().for_each(|v| *v *= level / p);
    x
}

/// A plucked note (`hz`) at `level` through the amp, `secs` long, played as the transport does.
fn plucked(params: &[(&str, f32)], hz: f32, level: f32, secs: f32) -> Vec<f32> {
    let mut a = amp(params);
    a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
    let x: Vec<f32> = pluck(hz, secs, 0.997, 5).iter().map(|v| v * level).collect();
    run(&mut a, &x, 512)
}

fn span(y: &[f32], from: f32, to: f32) -> &[f32] {
    &y[((from * SR) as usize).min(y.len())..((to * SR) as usize).min(y.len())]
}

/// The strongest frequency (1 Hz steps, 40 Hz … 1.5 kHz) in `y`.
fn dominant(y: &[f32]) -> f32 {
    let y = &y[..y.len().min(24_000)];
    (40..1500).map(|f| (f as f32, tone(y, f as f32))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0
}

/// When the bloom arrives: the first 10 ms window after `from` seconds whose level is within
/// 2 dB of where the output settles (its level at 3.5 … 4.5 s).
fn onset(y: &[f32], from: f32) -> f32 {
    let w = (0.01 * SR) as usize;
    let settled = db(rms(span(y, 3.5, 4.5)));
    let start = (from * SR) as usize;
    (start..y.len().saturating_sub(w)).step_by(w).find(|i| db(rms(&y[*i..*i + w])) > settled - 2.0).map_or(f32::INFINITY, |i| i as f32 / SR)
}

const HOT: [(&str, f32); 4] = [("normal", 1.0), ("brite", 0.8), ("cab", 0.0), ("master", 0.7)];

fn hot(more: &[(&'static str, f32)]) -> Vec<(&'static str, f32)> {
    HOT.iter().copied().chain(more.iter().copied()).collect()
}

#[test]
fn room_feedback_sustains_a_dying_note_more_with_more_intensity() {
    let hz = 110.0;
    let energy = |more: &[(&'static str, f32)]| db(rms(span(&plucked(&hot(more), hz, 0.1, 5.0), 2.0, 4.0)));
    let off = energy(&[]);
    let (one, five, eleven) = (energy(&[("feedback", 1.0), ("feedback_amount", 1.0)]), energy(&[("feedback", 1.0)]), energy(&[("feedback", 1.0), ("feedback_amount", 11.0)]));
    eprintln!("2 … 4 s after the pluck: off {off:.1} db, 1: {one:.1}, 5: {five:.1}, 11: {eleven:.1}");
    assert!(one >= off - 0.1 && five > one + 1.0 && eleven > five + 1.0, "off {off:.1}, 1 {one:.1}, 5 {five:.1}, 11 {eleven:.1}");
    // What it sings is the note or one of its harmonics.
    let y = plucked(&hot(&[("feedback", 1.0), ("feedback_amount", 11.0)]), hz, 0.1, 5.0);
    let f = dominant(span(&y, 3.0, 4.0));
    let k = (f / hz).round();
    assert!(k >= 1.0 && (f / hz - k).abs() < 0.05, "it sings {f} Hz");
}

/// A moderate drive: the pluck dies away before the loop takes over.
const WARM: [(&str, f32); 4] = [("normal", 0.6), ("brite", 0.4), ("cab", 0.0), ("master", 0.7)];

fn warm(more: &[(&'static str, f32)]) -> Vec<(&'static str, f32)> {
    WARM.iter().copied().chain(more.iter().copied()).collect()
}

#[test]
fn the_speaker_setting_moves_the_feedback() {
    let hz = 110.0;
    let seen: Vec<(f32, f32)> = (0..4)
        .map(|cab| {
            let y = plucked(&warm(&[("feedback", 1.0), ("feedback_amount", 11.0), ("cab", cab as f32)]), hz, 0.05, 5.0);
            let o = onset(&y, 0.5);
            let f = dominant(span(&y, 3.0, 4.0));
            eprintln!("{}: blooms at {o:.2} s, sings {f} Hz", CABS[cab]);
            (o, f)
        })
        .collect();
    for a in 0..3 {
        for b in a + 1..3 {
            let differ = (seen[a].0 - seen[b].0).abs() >= 0.05 || seen[a].1 != seen[b].1;
            assert!(differ, "{} and {} feed back alike: {:?} {:?}", CABS[a], CABS[b], seen[a], seen[b]);
        }
    }
}

#[test]
fn a_tiny_change_in_the_input_changes_the_bloom_and_each_render_is_exact() {
    let params = warm(&[("feedback", 1.0), ("feedback_amount", 11.0)]);
    let render = |level: f32, hz: f32| plucked(&params, hz, level, 5.0);
    let a = render(0.05, 110.0);
    assert_eq!(bits_hash(&a), bits_hash(&render(0.05, 110.0)), "deterministic");
    // The bloom's course: the level in 20 ms windows from 0.5 to 2.5 s, and its settled pitch.
    let course = |y: &[f32]| -> (Vec<f32>, f32) {
        let w = (0.02 * SR) as usize;
        let levels = (0..100).map(|k| db(rms(&y[(0.5 * SR) as usize + k * w..][..w]))).collect();
        (levels, dominant(span(y, 3.0, 4.0)))
    };
    let (base, f0) = course(&a);
    for (what, y) in [("0.5 db quieter", render(0.05 * 10f32.powf(-0.5 / 20.0), 110.0)), ("5 cents sharp", render(0.05, 110.0 * 2f32.powf(5.0 / 1200.0)))] {
        let (levels, f) = course(&y);
        let most = levels.iter().zip(&base).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        let at = levels.iter().zip(&base).position(|(x, y)| (x - y).abs() == most).unwrap_or(0);
        let (o, o0) = (onset(&y, 0.5), onset(&a, 0.5));
        eprintln!(
            "{what}: blooms at {o:.2} s against {o0:.2} s; its course differs by up to {most:.1} db (at {:.2} s); sings {f} Hz against {f0} Hz",
            0.5 + 0.02 * at as f32
        );
        assert!((o - o0).abs() >= 0.02 || most > 1.0 || f != f0, "{what}: the same bloom");
    }
}

#[test]
fn room_feedback_dies_to_silence_and_stays_bounded() {
    // A note, then silence: the loop fades with the amp's wake and the amp sleeps.
    for condition in [0.0, 1.0] {
        let mut a = amp(&hot(&[("feedback", 1.0), ("feedback_amount", 11.0), ("condition", condition), ("input", 24.0)]));
        a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
        let mut x: Vec<f32> = pluck(110.0, 1.0, 0.99, 3).iter().map(|v| 0.2 * v).collect();
        x.extend(std::iter::repeat_n(0.0, (8.0 * SR) as usize));
        let y = run(&mut a, &x, 512);
        assert!(y.iter().all(|v| v.is_finite()) && peak(&y) < 8.0);
        assert!(span(&y, 7.0, 9.0).iter().all(|v| *v == 0.0), "condition {condition}: silent at the end");
        assert!(a.asleep, "condition {condition}: asleep");
    }
    // Silence in, the loop on at its most: nothing.
    let mut a = amp(&hot(&[("feedback", 1.0), ("feedback_amount", 11.0), ("input", 24.0)]));
    assert!(run(&mut a, &vec![0.0; 48_000], 512).iter().all(|v| *v == 0.0));
}

#[test]
fn room_feedback_is_stable_everywhere() {
    let n = 24_000;
    let mut rng = Rng::new(4);
    let noise: Vec<f32> = (0..n).map(|_| rng.bipolar()).collect();
    for cab in 0..4 {
        for condition in [0.0, 1.0] {
            for (normal, brite, input) in [(1.0, 1.0, 24.0), (0.3, 0.0, 0.0)] {
                for x in [sine(41.0, 1.0, n), held(0.5, 1.0), noise.clone(), vec![1.0; n]] {
                    let params = [
                        ("feedback", 1.0),
                        ("feedback_amount", 11.0),
                        ("cab", cab as f32),
                        ("condition", condition),
                        ("normal", normal),
                        ("brite", brite),
                        ("input", input),
                        ("presence", 1.0),
                        ("master", 1.0),
                    ];
                    let mut a = amp(&params);
                    let y = run(&mut a, &x, 333);
                    assert!(y.iter().all(|v| v.is_finite()) && peak(&y) < 8.0, "cab {cab}, condition {condition}: {}", peak(&y));
                }
            }
        }
    }
}

#[test]
#[ignore = "a survey of the room feedback: cargo test -- --ignored --nocapture feedback_survey"]
fn feedback_survey() {
    for (cab, name) in CABS.iter().enumerate() {
        for i in [1.0, 3.0, 5.0, 6.0, 7.0, 9.0, 11.0] {
            let y = plucked(&hot(&[("feedback", 1.0), ("feedback_amount", i), ("cab", cab as f32)]), 110.0, 0.1, 5.0);
            let e: Vec<String> = (0..5).map(|s| format!("{:6.1}", db(rms(span(&y, s as f32, s as f32 + 1.0))))).collect();
            eprintln!("{name} {i:4.0}: {} sings {}", e.join(" "), dominant(span(&y, 3.0, 4.0)));
        }
    }
    for (cab, name) in CABS.iter().enumerate() {
        for i in [5.0, 9.0, 11.0] {
            let y = plucked(&warm(&[("feedback", 1.0), ("feedback_amount", i), ("cab", cab as f32)]), 110.0, 0.05, 5.0);
            let e: Vec<String> = (0..5).map(|s| format!("{:6.1}", db(rms(span(&y, s as f32, s as f32 + 1.0))))).collect();
            eprintln!("warm {name} {i:4.0}: {} sings {}, blooms {:.2}", e.join(" "), dominant(span(&y, 3.0, 4.0)), onset(&y, 0.5));
        }
    }
    let y = plucked(&warm(&[]), 110.0, 0.05, 5.0);
    let e: Vec<String> = (0..5).map(|s| format!("{:6.1}", db(rms(span(&y, s as f32, s as f32 + 1.0))))).collect();
    eprintln!("warm off : {}", e.join(" "));
    let y = plucked(&hot(&[]), 110.0, 0.1, 5.0);
    let e: Vec<String> = (0..5).map(|s| format!("{:6.1}", db(rms(span(&y, s as f32, s as f32 + 1.0))))).collect();
    eprintln!("off      : {}", e.join(" "));
}

#[test]
#[ignore = "renders the feedback demos into $TG_DEMO_DIR"]
fn feedback_demos() {
    let Ok(dir) = std::env::var("TG_DEMO_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let x = held(10.0, 0.1);
    for (name, more) in [
        ("feedback-off", vec![]),
        ("feedback-5", vec![("feedback", 1.0)]),
        ("feedback-11", vec![("feedback", 1.0), ("feedback_amount", 11.0)]),
        ("feedback-11-2x15", vec![("feedback", 1.0), ("feedback_amount", 11.0), ("cab", 1.0)]),
        ("feedback-11-room", vec![("feedback", 1.0), ("feedback_amount", 11.0), ("cab", 2.0)]),
    ] {
        let params = hot(&[("condition", 0.2), ("master", 0.6)].into_iter().chain(more).collect::<Vec<_>>());
        let mut a = amp(&params);
        a.set_transport(&Transport { playing: true, samples: 0, ..Transport::default() });
        let start = std::time::Instant::now();
        let y = run(&mut a, &x, 512);
        let took = start.elapsed().as_secs_f32();
        eprintln!("{name}: peak {:.1} dbfs, rms {:.1} dbfs, {:.0}× realtime", db(peak(&y)), db(rms(&y)), 10.0 / took);
        write_wav(&dir.join(format!("{name}.wav")), &y);
    }
}
