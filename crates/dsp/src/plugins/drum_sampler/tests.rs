use super::*;

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;

/// GM notes that play a pad, with the pad each one plays.
const MAP: [(u8, usize); 23] = [
    (35, 0),
    (36, 0),
    (38, 1),
    (40, 1),
    (37, 2),
    (39, 3),
    (41, 4),
    (43, 4),
    (45, 4),
    (47, 5),
    (48, 5),
    (50, 6),
    (42, 7),
    (44, 7),
    (46, 8),
    (51, 9),
    (59, 9),
    (49, 10),
    (57, 10),
    (54, 11),
    (56, 13),
    (70, 12),
    (82, 12),
];

fn drums(sr: f32, kit: usize) -> DrumSampler {
    let mut d = DrumSampler::new();
    d.prepare(sr, BLOCK, 2);
    assert!(d.set_param("kit", kit as f32));
    // Unity master level, so the output can be compared with the kit's own files.
    assert!(d.set_param("level", 0.0));
    d.reset();
    d
}

/// Renders `len` frames, playing `(frame, note, velocity)` hits; returns both channels.
fn run(d: &mut DrumSampler, hits: &[(usize, u8, u8)], len: usize) -> [Vec<f32>; 2] {
    run_with(d, hits, len, |_, _| {})
}

/// [`run`], calling `between(d, frame)` before each block.
fn run_with(d: &mut DrumSampler, hits: &[(usize, u8, u8)], len: usize, mut between: impl FnMut(&mut DrumSampler, usize)) -> [Vec<f32>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let mut buf = vec![vec![0.5f32; BLOCK]; 2];
    let mut done = 0;
    while done < len {
        let n = BLOCK.min(len - done);
        between(d, done);
        for &(at, note, vel) in hits.iter().filter(|h| (done..done + n).contains(&h.0)) {
            d.note_on(at - done, note, vel);
        }
        d.process(&mut buf, n);
        out[0].extend_from_slice(&buf[0][..n]);
        out[1].extend_from_slice(&buf[1][..n]);
        done += n;
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

/// Index one past the last frame louder than -80 dBFS.
fn length(x: &[f32]) -> usize {
    x.iter().rposition(|v| v.abs() > 1.0e-4).map_or(0, |i| i + 1)
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
}

/// The kit's label, for messages.
fn name(kit: usize) -> &'static str {
    KITS[kit]
}

fn hit(kit: usize, pad: usize) -> &'static [f32] {
    &kits()[kit][pad].data
}

#[test]
fn every_kit_has_every_pad_at_48k() {
    for (k, kit) in kits().iter().enumerate() {
        for (p, h) in kit.iter().enumerate() {
            assert_eq!(h.rate, 48_000.0, "{} {}", name(k), PADS[p]);
            assert!(h.data.len() > 480, "{} {} is too short", name(k), PADS[p]);
            assert!(peak(&h.data) > 0.5 && peak(&h.data) <= 1.0, "{} {}", name(k), PADS[p]);
        }
    }
}

#[test]
fn each_gm_note_plays_its_pad_in_every_kit() {
    for kit in 0..KIT_COUNT {
        for &(note, pad) in &MAP {
            assert_eq!(pad_for_note(note), Some(pad));
            let mut d = drums(SR, kit);
            let out = run(&mut d, &[(0, note, 127)], 4096);
            assert!(peak(&out[0]) > 0.3, "{} note {note}", name(kit));
            assert_eq!(out[0], out[1], "centred pads are equal left and right");
            // At the kits' own rate with no tuning the output is the pad's file, sample for sample.
            let want = hit(kit, pad);
            let n = want.len().min(4096);
            let err = out[0][..n].iter().zip(&want[..n]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(err < 1.0e-5, "{} note {note} is not pad {}", name(kit), PADS[pad]);
        }
    }
}

#[test]
fn kits_sound_different() {
    // Pads every machine has its own voice for differ between every pair of kits.
    for pad in [0, 1, 4, 7, 8, 10] {
        for a in 0..KIT_COUNT {
            for b in a + 1..KIT_COUNT {
                assert_ne!(hit(a, pad), hit(b, pad), "{} {} vs {}", PADS[pad], name(a), name(b));
            }
        }
    }
    let pattern: Vec<(usize, u8, u8)> = MAP.iter().enumerate().map(|(i, &(n, _))| (i * 2400, n, 100)).collect();
    let renders: Vec<_> = (0..KIT_COUNT).map(|k| run(&mut drums(SR, k), &pattern, 60_000)).collect();
    for a in 0..KIT_COUNT {
        for b in a + 1..KIT_COUNT {
            assert_ne!(renders[a][0], renders[b][0]);
        }
    }
}

#[test]
fn unmapped_notes_are_silent() {
    for note in (0..=127u8).filter(|n| pad_for_note(*n).is_none()) {
        let mut d = drums(SR, 0);
        let out = run(&mut d, &[(0, note, 127)], 1024);
        assert_eq!(peak(&out[0]), 0.0, "note {note}");
    }
    let mut d = drums(SR, 0);
    assert_eq!(peak(&run(&mut d, &[(0, 36, 0)], 1024)[0]), 0.0, "velocity 0 is a note-off");
}

#[test]
fn closed_hat_chokes_open_hat() {
    let mut alone = drums(SR, 0);
    let mut choked = drums(SR, 0);
    // A near-silent closed hat, so what is left after the choke is the open hat's own tail.
    assert!(choked.set_param("hh_level", -48.0));
    let open = run(&mut alone, &[(0, 46, 127)], 19_200);
    let both = run(&mut choked, &[(0, 46, 127), (2400, 42, 127)], 19_200);
    let after = 2400 + 960; // 20 ms after the choke
    assert!(energy(&open[0][after..]) > 0.0);
    assert!(energy(&both[0][after..]) < energy(&open[0][after..]) * 1.0e-3);
    assert_eq!(open[0][..2400], both[0][..2400]);
    assert!(max_jump(&both[0][2400..3400]) <= max_jump(&open[0]) * 1.01, "the choke fades, it does not cut");
}

#[test]
fn velocity_scales_level() {
    let loud = run(&mut drums(SR, 1), &[(0, 38, 127)], 4800);
    let soft = run(&mut drums(SR, 1), &[(0, 38, 64)], 4800);
    let ratio = peak(&soft[0]) / peak(&loud[0]);
    assert!((ratio - 64.0 / 127.0).abs() < 1.0e-3, "{ratio}");
}

#[test]
fn tune_resamples_the_hit() {
    for kit in 0..KIT_COUNT {
        let base = run(&mut drums(SR, kit), &[(0, 47, 127)], 96_000);
        let mut up = drums(SR, kit);
        assert!(up.set_param("mt_tune", 12.0));
        let up = run(&mut up, &[(0, 47, 127)], 96_000);
        let mut down = drums(SR, kit);
        assert!(down.set_param("mt_tune", -12.0));
        let down = run(&mut down, &[(0, 47, 127)], 96_000);
        let (b, u, d) = (length(&base[0]) as f32, length(&up[0]) as f32, length(&down[0]) as f32);
        assert!((u / b - 0.5).abs() < 0.02, "{}: up an octave plays in half the time ({u} vs {b})", name(kit));
        assert!((d / b - 2.0).abs() < 0.04, "{}: down an octave plays twice as long ({d} vs {b})", name(kit));
    }
}

#[test]
fn decay_shortens_the_tail() {
    let full = run(&mut drums(SR, 0), &[(0, 49, 127)], 96_000);
    let mut short = drums(SR, 0);
    assert!(short.set_param("cr_decay", 20.0));
    let short = run(&mut short, &[(0, 49, 127)], 96_000);
    assert!(length(&short[0]) < length(&full[0]) / 2);
    // The attack is barely touched (the envelope starts at full level).
    assert!(peak(&short[0][..480]) > 0.8 * peak(&full[0][..480]));
    let half = length(&full[0]) / 2;
    assert!(energy(&short[0][half..]) < energy(&full[0][half..]) * 0.01);
}

#[test]
fn kit_switch_mid_hit_is_seamless() {
    let hits = [(0, 46, 127), (0, 36, 127), (0, 49, 110)];
    let plain = run(&mut drums(SR, 0), &hits, 24_000);
    for kit in 1..KIT_COUNT {
        let mut d = drums(SR, 0);
        let switched = run_with(&mut d, &hits, 24_000, |d, at| {
            if at == 2048 {
                assert!(d.set_param("kit", kit as f32));
            }
        });
        // Sounding hits finish in the kit they started in: the switch leaves no trace.
        assert_eq!(plain, switched);
        // The next hit uses the new kit.
        d.reset();
        let next = run(&mut d, &[(0, 36, 127)], 1024);
        let want = hit(kit, 0);
        assert!((next[0][100] - want[100]).abs() < 1.0e-5);
    }
}

#[test]
fn retriggers_fade_instead_of_clicking() {
    for kit in 0..KIT_COUNT {
        for &(note, _) in &MAP {
            let single = run(&mut drums(SR, kit), &[(0, note, 127)], 4800);
            let hits: Vec<_> = (0..8).map(|i| (i * 307, note, 127)).collect();
            let rolled = run(&mut drums(SR, kit), &hits, 4800);
            // The overlap of a fading hit and a new one stays within twice the hit's own steepest step.
            assert!(max_jump(&rolled[0]) <= 2.0 * max_jump(&single[0]) + 1.0e-3, "{} note {note}", name(kit));
        }
    }
}

#[test]
fn output_is_finite_and_never_subnormal() {
    let pattern: Vec<_> = MAP.iter().enumerate().map(|(i, &(n, _))| (i * 97, n, (i * 13 % 127 + 1) as u8)).collect();
    let mut d = drums(SR, 0);
    for (i, info) in DRUM_SAMPLER_PARAMS.iter().enumerate() {
        let v = [info.min, info.max, f32::NAN, f32::INFINITY][i % 4];
        d.set_param(info.id, v);
    }
    let out = run(&mut d, &pattern, 200_000);
    for x in out.iter().flatten() {
        assert!(x.is_finite() && !x.is_subnormal(), "{x}");
    }
    assert_eq!(peak(&out[0][190_000..]), 0.0, "every hit ends");
}

#[test]
fn plays_at_the_same_pitch_and_duration_at_any_host_rate() {
    let at = |sr: f32| {
        let out = run(&mut drums(sr, 0), &[(0, 50, 127)], (sr * 2.0) as usize);
        let secs = length(&out[0]) as f32 / sr;
        let window = &out[0][..(sr * 0.2) as usize];
        let crossings = window.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        (secs, crossings as f32)
    };
    let (s48, c48) = at(48_000.0);
    for sr in [44_100.0, 96_000.0] {
        let (s, c) = at(sr);
        assert!((s / s48 - 1.0).abs() < 0.01, "{sr}: {s} s vs {s48} s");
        assert!((c / c48 - 1.0).abs() < 0.05, "{sr}: {c} vs {c48} crossings");
    }
}

#[test]
fn pan_moves_a_pad_between_channels_and_mono_ignores_it() {
    let mut d = drums(SR, 0);
    assert!(d.set_param("sd_pan", -100.0));
    d.reset();
    let out = run(&mut d, &[(0, 38, 127)], 4800);
    assert!(peak(&out[0]) > 0.3);
    assert_eq!(peak(&out[1]), 0.0);
    let mut m = DrumSampler::new();
    m.prepare(SR, BLOCK, 1);
    assert!(m.set_param("sd_pan", -100.0) && m.set_param("level", 0.0));
    m.reset();
    m.note_on(0, 38, 127);
    let mut buf = vec![vec![0.0f32; BLOCK]];
    m.process(&mut buf, BLOCK);
    let want = hit(0, 1);
    assert!((buf[0][200] - want[200]).abs() < 1.0e-5);
}

#[test]
fn hostile_wav_bytes_decode_to_nothing() {
    for bytes in [&b""[..], b"RIFF", b"RIFF\0\0\0\0WAVEfmt \xff\xff\xff\xff", b"RIFF\0\0\0\0WAVEdata\x04\0\0\0abcd"] {
        assert!(kits::decode_wav(bytes).is_none());
    }
}
