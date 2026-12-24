use super::bank::{PianoBank, Zone};
use super::*;
use crate::Plugin;

const SR: f32 = 48_000.0;

/// A zone of a decaying tone at `key`'s pitch: a sine (soft), or with its harmonics (hard).
fn zone(key: u8, lo: u8, hi: u8, hard: bool, seconds: f32) -> Zone {
    let rate = 44_100.0;
    let hz = 440.0 * 2f32.powf((f32::from(key) - 69.0) / 12.0);
    let n = (rate * seconds) as usize;
    let data = (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let w = std::f32::consts::TAU * hz * t;
            let tone = if hard { 0.5 * w.sin() + 0.25 * (2.0 * w).sin() + 0.2 * (3.0 * w).sin() } else { 0.8 * w.sin() };
            tone * (-t * 0.7).exp()
        })
        .collect();
    Zone { hard, lo, hi, key, rate, data, sustain_loop: None }
}

fn test_bank() -> Arc<PianoBank> {
    let mut zones = Vec::new();
    // Roots every three semitones over the middle of the keyboard, both layers.
    for key in (48..=84).step_by(3) {
        zones.push(zone(key, key - 1, key + 1, false, 4.0));
        zones.push(zone(key, key - 1, key + 1, true, 4.0));
    }
    Arc::new(PianoBank::new(zones, 81, 0.0).unwrap())
}

fn piano() -> Piano {
    let mut p = Piano::with_bank(Some(test_bank()));
    p.prepare(SR, 512, 2);
    p
}

/// Renders `frames` frames, with `notes` (offset, key, velocity) struck in the first block.
fn render(p: &mut Piano, notes: &[(usize, u8, u8)], frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let mut done = 0;
    while done < frames {
        let n = 512.min(frames - done);
        for &(at, key, vel) in notes {
            if at >= done && at < done + n {
                p.note_on(at - done, key, vel);
            }
        }
        let mut io = vec![vec![0.0f32; n]; 2];
        p.process(&mut io, n);
        assert_eq!(io[0], io[1], "the same on both sides");
        out.extend_from_slice(&io[0]);
        done += n;
    }
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// Upward zero crossings a second.
fn hz(x: &[f32]) -> f32 {
    let ups = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    ups as f32 * SR / x.len() as f32
}

/// The share of a signal's energy in its first difference (a brightness measure).
fn brightness(x: &[f32]) -> f32 {
    let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&d) / rms(x).max(1e-9)
}

fn level(vel: u8, lo: f32, hi: f32) -> f32 {
    let mut p = piano();
    p.set_param("range_lo", lo);
    p.set_param("range_hi", hi);
    rms(&render(&mut p, &[(0, 60, vel)], 9_600))
}

#[test]
fn a_key_on_a_root_and_a_key_between_roots_sound_at_their_pitch() {
    for (key, want) in [(69u8, 440.0f32), (67, 392.0), (70, 466.16), (60, 261.63)] {
        let mut p = piano();
        let out = render(&mut p, &[(0, key, 100)], 48_000);
        let got = hz(&out[2_400..]);
        assert!((got / want - 1.0).abs() < 0.01, "key {key}: {got} hz, want {want}");
    }
    let b = test_bank();
    assert_eq!(b.zone_for(70, false).map(|(_, z)| z.key), Some(69), "the nearest zone covering it");
    assert_eq!(b.zone_for(20, true).map(|(_, z)| z.key), Some(48), "below the bank: its lowest zone");
}

#[test]
fn soft_and_hard_differ_in_level_and_brightness_and_crossfade_smoothly() {
    let soft = render(&mut piano(), &[(0, 60, 40)], 9_600);
    let hard = render(&mut piano(), &[(0, 60, 120)], 9_600);
    assert!(rms(&hard) > 4.0 * rms(&soft), "{} vs {}", rms(&hard), rms(&soft));
    assert!(brightness(&hard) > 1.5 * brightness(&soft), "{} vs {}", brightness(&hard), brightness(&soft));
    // Around the split no step larger than the curve's own between neighbouring velocities.
    let mut last = level(60, 0.0, 127.0);
    for v in 61..=110u8 {
        let now = level(v, 0.0, 127.0);
        let db = 20.0 * (now / last).log10();
        assert!((-1.0..1.0).contains(&db), "velocity {v}: {db:.2} dB from the one below");
        last = now;
    }
    let (s, h) = layers(81.0, 81.0);
    assert!((s - h).abs() < 1e-6 && (s * s + h * h - 1.0).abs() < 1e-5, "equal power at the split");
}

#[test]
fn the_dynamic_range_maps_velocities_into_its_heads() {
    let flat: Vec<f32> = [1u8, 40, 90, 127].iter().map(|v| level(*v, 70.0, 70.0)).collect();
    assert!(flat.iter().all(|l| (l / flat[0] - 1.0).abs() < 1e-4), "{flat:?}");
    let spread = |lo: f32, hi: f32| 20.0 * (level(127, lo, hi) / level(20, lo, hi)).log10();
    let (full, narrow) = (spread(0.0, 127.0), spread(60.0, 100.0));
    assert!(full > 3.0 * narrow && narrow > 0.5, "{full:.1} dB vs {narrow:.1} dB");
    assert_eq!(ranged(127.0, 100.0, 60.0), 100.0, "crossed heads: the lower one is the floor");
    assert_eq!(level(127, 0.0, 0.0), 0.0, "both at 0: silent");
}

#[test]
fn closing_the_filter_takes_the_highs() {
    let open = render(&mut piano(), &[(0, 72, 120)], 9_600);
    let mut p = piano();
    p.set_param("cutoff", 300.0);
    p.reset();
    let shut = render(&mut p, &[(0, 72, 120)], 9_600);
    assert!(rms(&shut[2_000..]) < 0.25 * rms(&open[2_000..]), "{} vs {}", rms(&shut), rms(&open));
}

/// The level (dB) of 50 ms windows of `x` from `a` on and from `b` on.
fn drop_db(x: &[f32], a: usize, b: usize) -> f32 {
    20.0 * (rms(&x[a..a + 2_400]) / rms(&x[b..b + 2_400])).log10()
}

#[test]
fn compression_flattens_the_strike_against_its_ring_and_the_makeup_keeps_the_level() {
    let dry = render(&mut piano(), &[(0, 60, 127)], 144_000);
    let mut p = piano();
    p.set_param("compress", 100.0);
    let wet = render(&mut p, &[(0, 60, 127)], 144_000);
    let (d, w) = (drop_db(&dry, 2_400, 120_000), drop_db(&wet, 2_400, 120_000));
    assert!(w < d / 3.0, "strike over ring: {d:.1} dB dry, {w:.1} dB compressed");
    let lift = 20.0 * (rms(&wet[..48_000]) / rms(&dry[..48_000])).log10();
    assert!(lift.abs() < 4.0, "the level moved {lift:.1} dB");
    assert!(p.gain_reduction_db() > 0.0);
    // Halfway, halfway between; off, nothing at all.
    assert!(makeup_db(0.5) > 0.0 && makeup_db(0.5) < makeup_db(1.0) && makeup_db(0.0) == 0.0);
    let mut off = piano();
    off.set_param("compress", 0.0);
    assert_eq!(render(&mut off, &[(0, 60, 127)], 9_600), dry[..9_600].to_vec());
}

#[test]
fn the_gate_silences_a_quiet_tail() {
    // A firm note ringing on: its strike passes, its quiet tail is shut.
    let plain = render(&mut piano(), &[(0, 60, 127)], 144_000);
    let mut g = piano();
    g.set_param("gate", 100.0);
    let gated = render(&mut g, &[(0, 60, 127)], 144_000);
    assert!(rms(&gated[..9_600]) > 0.9 * rms(&plain[..9_600]));
    assert!(rms(&plain[120_000..]) > 1e-3);
    assert!(rms(&gated[120_000..]) < 1e-6, "{}", rms(&gated[120_000..]));
    // Off, the gate leaves everything as it is.
    assert_eq!(gate_threshold(0.0), None);
}

#[test]
fn without_samples_it_plays_silence() {
    let mut p = Piano::with_bank(None);
    p.prepare(SR, 512, 2);
    let out = render(&mut p, &[(0, 60, 100), (10, 64, 127)], 4_800);
    assert!(out.iter().all(|x| *x == 0.0));
    // Nothing published either (this test binary publishes no bank).
    let mut q = crate::create(PIANO_ID).unwrap();
    q.prepare(SR, 512, 2);
    q.note_on(0, 60, 100);
    let mut io = vec![vec![0.0f32; 512]; 2];
    q.process(&mut io, 512);
    assert!(io[0].iter().all(|x| *x == 0.0));
}

#[test]
fn a_flood_of_notes_keeps_to_the_cap_without_clicks() {
    let mut p = piano();
    let notes: Vec<(usize, u8, u8)> = (0..400).map(|i| (i * 37, 48 + (i * 7 % 37) as u8, 60 + (i % 60) as u8)).collect();
    let out = render(&mut p, &notes, 20_000);
    assert!(p.voices_on() <= SLOTS);
    assert!(out.iter().all(|x| x.is_finite()));
    // No jump between neighbouring samples larger than the loudest tone's own slope allows.
    let steepest = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(steepest < 0.25 * peak(&out).max(1e-3) + 0.05, "{steepest} vs peak {}", peak(&out));
    // Let go: everything ends.
    p.all_notes_off();
    let _ = render(&mut p, &[], 96_000);
    assert_eq!(p.voices_on(), 0);
}

#[test]
fn a_note_off_releases_without_a_click_and_the_pedal_holds() {
    let mut p = piano();
    let _ = render(&mut p, &[(0, 60, 100)], 4_800);
    p.note_off(0, 60);
    let out = render(&mut p, &[], 48_000);
    let steepest = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(steepest < 0.05, "{steepest}");
    assert!(rms(&out[40_000..]) < 1e-5, "it ends");
    let mut q = piano();
    q.midi(0, [0xB0, 64, 127]);
    let _ = render(&mut q, &[(0, 60, 100)], 4_800);
    q.note_off(0, 60);
    let held = render(&mut q, &[], 48_000);
    assert!(rms(&held[40_000..]) > 1e-3, "the pedal holds it");
}

/// A bank of one zone at `key`, both layers, `gain_db` loud; looped from `lp` when given.
fn one_zone_bank(key: u8, seconds: f32, gain_db: f32, lp: Option<(usize, usize)>) -> Arc<PianoBank> {
    let zones = [false, true].map(|hard| Zone { sustain_loop: lp, ..zone(key, 0, 127, hard, seconds) });
    Arc::new(PianoBank::new(zones.to_vec(), 81, gain_db).unwrap())
}

#[test]
fn hd_plays_the_other_bank_from_the_next_strike_and_what_rings_rings_on() {
    // The HD bank 12 dB louder, so which one plays shows in the level.
    let mut p = Piano::with_banks(Some(one_zone_bank(60, 2.0, 0.0, None)), Some(one_zone_bank(60, 2.0, 12.0, None)));
    p.prepare(SR, 512, 2);
    let std = rms(&render(&mut p, &[(0, 60, 100)], 4800));
    p.set_param(HD_PARAM, 1.0);
    // Switched while the first note rings: no jump in it.
    let after = render(&mut p, &[], 512);
    let jump = after.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(jump < 0.05, "no click when switching: {jump}");
    let mut q = Piano::with_banks(Some(one_zone_bank(60, 2.0, 0.0, None)), Some(one_zone_bank(60, 2.0, 12.0, None)));
    q.prepare(SR, 512, 2);
    q.set_param(HD_PARAM, 1.0);
    let hd = rms(&render(&mut q, &[(0, 60, 100)], 4800));
    assert!((20.0 * (hd / std).log10() - 12.0).abs() < 0.5, "hd strikes play the hd bank: {std} → {hd}");
    // On, without an hd bank: the standard one.
    let mut r = Piano::with_banks(Some(one_zone_bank(60, 2.0, 0.0, None)), None);
    r.prepare(SR, 512, 2);
    r.set_param(HD_PARAM, 1.0);
    assert!((rms(&render(&mut r, &[(0, 60, 100)], 4800)) - std).abs() < 1e-4);
}

#[test]
fn a_looped_sample_plays_on_while_held() {
    // Half a second of samples, looped over its middle: still sounding after three seconds.
    let rate = 44_100.0;
    let lp = Some(((0.2 * rate) as usize, (0.4 * rate) as usize));
    let mut p = Piano::with_banks(Some(one_zone_bank(60, 0.5, 0.0, lp)), None);
    p.prepare(SR, 512, 2);
    let x = render(&mut p, &[(0, 60, 100)], (3.0 * SR) as usize);
    let late = &x[x.len() - 4800..];
    assert!(rms(late) > 1e-3, "rings on through its loop: {}", rms(late));
    let mut q = Piano::with_banks(Some(one_zone_bank(60, 0.5, 0.0, None)), None);
    q.prepare(SR, 512, 2);
    let y = render(&mut q, &[(0, 60, 100)], (3.0 * SR) as usize);
    assert_eq!(rms(&y[y.len() - 4800..]), 0.0, "unlooped it ends with its sample");
}

#[test]
fn the_filter_played_live_darkens_and_gives_the_pad_back() {
    let level = |cc: &[u8]| {
        let mut p = piano();
        cc.iter().for_each(|v| p.midi(0, [0xB0, crate::LIVE_FILTER_CC, *v]));
        rms(&render(&mut p, &[(0, 72, 120)], 9_600)[4_800..])
    };
    assert!(level(&[20]) < 0.5 * level(&[]), "{} {}", level(&[20]), level(&[]));
    assert!(level(&[20, 0]) > 0.9 * level(&[]));
}
