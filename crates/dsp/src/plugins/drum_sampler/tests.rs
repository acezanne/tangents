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
    &kits().hit(kit, pad, 0).expect("every pad").data
}

#[test]
fn every_kit_has_every_pad_at_48k() {
    for k in BUNDLED {
        for (p, pad) in PADS.iter().enumerate() {
            for (v, var) in variation_names(k, p).enumerate() {
                let h = kits().hit(k, p, v).expect("every variation");
                assert_eq!(h.rate, 48_000.0, "{} {pad} {var}", name(k));
                assert!(h.data.len() > 480, "{} {pad} {var} is too short", name(k));
                // tg-live keeps a balance between its pads; the others are at full scale.
                let least = if k == LIVE_KIT { 0.3 } else { 0.5 };
                assert!(peak(&h.data) > least && peak(&h.data) <= 1.0, "{} {pad} {var}", name(k));
            }
        }
    }
}

#[test]
fn each_gm_note_plays_its_pad_in_every_kit() {
    for kit in BUNDLED {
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
        for (i, a) in BUNDLED.into_iter().enumerate() {
            for b in BUNDLED.into_iter().skip(i + 1) {
                assert_ne!(hit(a, pad), hit(b, pad), "{} {} vs {}", PADS[pad], name(a), name(b));
            }
        }
    }
    let pattern: Vec<(usize, u8, u8)> = MAP.iter().enumerate().map(|(i, &(n, _))| (i * 2400, n, 100)).collect();
    let renders: Vec<_> = BUNDLED.into_iter().map(|k| run(&mut drums(SR, k), &pattern, 60_000)).collect();
    for a in 0..renders.len() {
        for b in a + 1..renders.len() {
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

/// A kit split over two instances (each struck by its own pads, told of the other's) sounds as
/// one: the hats cut each other across the halves, a pad that changes halves cuts its last hit.
#[test]
fn two_halves_of_a_kit_sound_as_one() {
    let half = |d: &mut DrumSampler, hits: &[(usize, u8, u8, bool)], mine: bool, len: usize| {
        let mut buf = vec![vec![0.0f32; BLOCK]; 2];
        let mut out = Vec::new();
        while out.len() < len {
            let from = out.len();
            for &(at, note, vel, b) in hits.iter().filter(|h| (from..from + BLOCK).contains(&h.0)) {
                if b == mine {
                    d.note_on(at - from, note, vel);
                } else {
                    d.struck_elsewhere(at - from, note, None);
                }
            }
            d.process(&mut buf, BLOCK);
            out.extend_from_slice(&buf[0]);
        }
        out
    };
    // Open hat on one half, closed on the other; the kick crosses over between its two hits.
    let hits = [(0, 46, 127, true), (0, 36, 127, false), (2400, 42, 90, false), (4800, 36, 127, true), (7200, 46, 100, true)];
    let (len, whole): (usize, Vec<_>) = (19_200, hits.iter().map(|h| (h.0, h.1, h.2)).collect());
    let one = run(&mut drums(SR, 1), &whole, len);
    let (a, b) = (half(&mut drums(SR, 1), &hits, false, len), half(&mut drums(SR, 1), &hits, true, len));
    for (i, x) in one[0].iter().enumerate() {
        assert!((a[i] + b[i] - x).abs() < 1.0e-5, "at {i}: {} + {} is not {x}", a[i], b[i]);
    }
    assert!(energy(&b[..2400]) > 0.0 && energy(&a[..2400]) > 0.0, "both halves play");
}

/// The variation named for the next live note is used up by it on both halves.
#[test]
fn a_named_variation_is_not_left_over_on_the_other_half() {
    let mut d = drums(SR, 0);
    d.midi(0, [0xB0, VARIATION_CC, PREVIEW_VALUE]);
    d.struck_elsewhere(0, 38, None);
    let after = run(&mut d, &[(0, 36, 127)], 4800);
    assert_eq!(after[0], run(&mut drums(SR, 0), &[(0, 36, 127)], 4800)[0], "the kick plays as it does");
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
    for kit in BUNDLED {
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
    for kit in BUNDLED.into_iter().skip(1) {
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
    for kit in BUNDLED {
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

/// A recognisable custom hit: `len` frames of a ramp scaled by `amp`.
fn ramp(len: usize, amp: f32) -> Vec<f32> {
    (0..len).map(|i| amp * (1.0 - i as f32 / len as f32)).collect()
}

/// Renders `len` frames of `(frame, note, velocity, variant)` hits.
fn run_var(d: &mut DrumSampler, hits: &[(usize, u8, u8, u8)], len: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut buf = vec![vec![0.0f32; BLOCK]; 2];
    let mut done = 0;
    while done < len {
        let n = BLOCK.min(len - done);
        for &(at, note, vel, var) in hits.iter().filter(|h| (done..done + n).contains(&h.0)) {
            d.note_on_variant(at - done, note, vel, var);
        }
        d.process(&mut buf, n);
        out.extend_from_slice(&buf[0][..n]);
        done += n;
    }
    out
}

fn custom(number: u32) -> DrumSampler {
    let mut d = drums(SR, CUSTOM_KIT);
    assert!(d.set_param("custom", number as f32));
    d
}

#[test]
fn a_custom_kit_plays_the_variation_a_note_names() {
    let number = 9_001;
    let vars = vec![(SR, ramp(1000, 0.5)), (SR, ramp(1500, 0.25)), (SR, ramp(700, 0.75))];
    let mut pads = vec![Vec::new(); PAD_COUNT];
    pads[0] = vars.clone();
    publish_custom_kit(number, Some(Arc::new(CustomKit::new(pads))));
    assert!(custom_kit_published(number));
    assert_eq!(KITS[CUSTOM_KIT], "custom");
    for var in 0..5u8 {
        let mut d = custom(number);
        let out = run_var(&mut d, &[(0, 36, 127, var)], 2048);
        // Unity level, centre pan, the kit's own rate: the output is the sample itself.
        let want = &vars[usize::from(var) % 3].1;
        let err = want.iter().zip(&out).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(err < 1.0e-5, "variation {var} (wrapping modulo 3) plays its sample");
        assert!(out[want.len() + 4..].iter().all(|x| x.abs() < 1.0e-6), "and ends with it");
    }
    // A plain note-on plays the first; an empty pad and an unknown kit are silent.
    let mut d = custom(number);
    let plain = run(&mut d, &[(0, 36, 127)], 1024);
    assert!((plain[0][0] - 0.5).abs() < 1.0e-5);
    assert_eq!(peak(&run_var(&mut custom(number), &[(0, 38, 127, 0)], 1024)), 0.0, "the snare pad has no samples");
    assert_eq!(peak(&run_var(&mut custom(number + 1), &[(0, 36, 127, 0)], 1024)), 0.0, "no kit under that number");
    publish_custom_kit(number, None);
    assert!(!custom_kit_published(number));
}

#[test]
fn a_republished_custom_kit_is_heard_from_the_next_hit() {
    let number = 9_002;
    let one = |amp: f32| {
        let mut pads = vec![Vec::new(); PAD_COUNT];
        pads[7] = vec![(SR, ramp(400, amp))];
        Some(Arc::new(CustomKit::new(pads)))
    };
    publish_custom_kit(number, one(0.5));
    let mut d = custom(number);
    let a = run_var(&mut d, &[(0, 42, 127, 0)], 512);
    publish_custom_kit(number, one(0.25));
    let b = run_var(&mut d, &[(0, 42, 127, 0)], 512);
    assert!((a[0] - 0.5).abs() < 1.0e-5 && (b[0] - 0.25).abs() < 1.0e-5, "{} then {}", a[0], b[0]);
    // A kit withdrawn while a hit plays: the hit finishes (the voice holds the kit), the next is silent.
    let c = run_var(&mut d, &[(0, 42, 127, 0)], 128);
    publish_custom_kit(number, None);
    let rest = run_var(&mut d, &[(300, 42, 127, 0)], 512);
    assert!(c[100].abs() > 0.1 && rest[100].abs() > 0.1, "the sounding hit carries on");
    assert!(rest[300..].iter().all(|x| x.abs() < 1.0e-6), "nothing new plays");
    // Stock kits ignore variations.
    let mut stock = drums(SR, 0);
    let s = run_var(&mut stock, &[(0, 36, 127, 5)], 2048);
    let want = hit(0, 0);
    assert!(s.iter().zip(want).all(|(a, b)| (a - b).abs() < 1.0e-5));
}

#[test]
fn a_controller_picks_the_next_live_notes_variation_or_the_preview() {
    let number = 9_003;
    let mut pads = vec![Vec::new(); PAD_COUNT];
    pads[1] = vec![(SR, ramp(300, 0.5)), (SR, ramp(300, 0.25))];
    publish_custom_kit(number, Some(Arc::new(CustomKit::new(pads))));
    let mut d = custom(number);
    d.midi(0, [0xB0, VARIATION_CC, 1]);
    let a = run(&mut d, &[(0, 38, 127)], 512);
    let b = run(&mut d, &[(0, 38, 127)], 512);
    assert!((a[0][0] - 0.25).abs() < 1.0e-5 && (b[0][0] - 0.5).abs() < 1.0e-5, "the second, then the first again");
    // The preview kit plays on any pad, from any kit, stock ones included.
    publish_custom_kit(PREVIEW_KIT, Some(Arc::new(CustomKit::new(vec![vec![(SR, ramp(200, 0.75))]; PAD_COUNT]))));
    let mut stock = drums(SR, 2);
    stock.midi(0, [0xB0, VARIATION_CC, PREVIEW_VALUE]);
    let p = run(&mut stock, &[(0, 56, 127)], 256);
    assert!((p[0][0] - 0.75).abs() < 1.0e-5 && p[0][210].abs() < 1.0e-6);
    publish_custom_kit(PREVIEW_KIT, None);
    publish_custom_kit(number, None);
}

#[test]
fn a_hit_never_misses_its_kit_while_another_thread_publishes() {
    let number = 9_004;
    let kit = |a: f32, b: f32| {
        let mut pads = vec![Vec::new(); PAD_COUNT];
        pads[7] = vec![(SR, ramp(64, a)), (SR, ramp(64, b))];
        Some(Arc::new(CustomKit::new(pads)))
    };
    // The old kit's variations, then the new kit's.
    let (old, new) = ([0.5, 0.25], [0.75, 0.125]);
    publish_custom_kit(number, kit(old[0], old[1]));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hammer = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut n = 0u32;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let (a, b) = if n.is_multiple_of(2) { (new[0], new[1]) } else { (old[0], old[1]) };
                publish_custom_kit(number, kit(a, b));
                // Other kits come and go too.
                publish_custom_kit(9_005, kit(0.9, 0.9));
                publish_custom_kit(9_005, None);
                n += 1;
            }
            n
        })
    };
    let mut kept = None;
    for i in 0..3000u32 {
        let var = (i % 4) as u8;
        // A fresh sampler resolves its kit from nothing (the hardest case); a kept one swaps.
        let mut fresh = custom(number);
        let d = if i % 2 == 0 { &mut fresh } else { kept.get_or_insert_with(|| custom(number)) };
        let out = run_var(d, &[(0, 42, 127, var)], 64);
        let v = usize::from(var) % 2;
        let first = out[0];
        assert!((first - old[v]).abs() < 1.0e-5 || (first - new[v]).abs() < 1.0e-5, "hit {i}, variation {var}: {first}");
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let rounds = hammer.join().unwrap();
    assert!(rounds > 10, "the other thread published meanwhile ({rounds} rounds)");
    publish_custom_kit(number, None);
}

mod shape;

/// FNV-1a of `b`.
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, x| (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3))
}

/// Per kit and pad, the FNV-1a of the file it played before variations (`tg_808/bd.wav` ...).
const BEFORE: [[u64; PAD_COUNT]; 4] = [
    [
        0xee7c_dfa9_21ed_a1f2, 0xcd40_ecf1_d256_348f, 0xc946_1237_1227_a8f8, 0x7998_64d1_cdb8_323f, 0x946d_9203_e038_6d15, 0x5787_a668_16ab_048e,
        0xe827_9f4a_6acf_25ca, 0x491d_babe_928f_9406, 0xea76_a61a_5286_6330, 0x6ee0_bcb9_3659_29e0, 0xb6ab_9278_a1a4_3d68, 0xbd16_d2d4_6d48_66d7,
        0xd3f2_70f4_b8c5_e7b2, 0xf6d5_b08f_ea83_314a,
    ],
    [
        0x9ef1_dc17_ad35_0c60, 0x23f5_5e0c_a7fa_9cdb, 0xf4ea_0eff_378e_1bab, 0x255d_609b_2e88_e621, 0x328d_9621_719b_225b, 0xb965_08a5_c624_bb97,
        0x5c2f_d276_f5d5_2973, 0x61e8_a321_39a5_a0ae, 0x8cf7_8709_fe16_235d, 0x6ee0_bcb9_3659_29e0, 0x0cab_efb7_fc41_704e, 0xbd16_d2d4_6d48_66d7,
        0xd3f2_70f4_b8c5_e7b2, 0xf6d5_b08f_ea83_314a,
    ],
    [
        0xa975_eeb0_e685_d70f, 0xf4c2_9095_8ac5_d436, 0xf4f9_fcc7_9485_284b, 0xbf6d_f68e_49cb_0da2, 0xb741_09b9_3372_66a9, 0x7a0c_b434_f71b_dfa7,
        0x2b33_9769_d348_7dea, 0xbe8c_fd3d_97d5_dded, 0x03ff_fb41_cc9a_7772, 0x2d9f_17f3_2b0f_b22d, 0xbc52_3d23_069e_4bf7, 0xbd16_d2d4_6d48_66d7,
        0x5acc_e9e1_fe84_b78a, 0xf6d5_b08f_ea83_314a,
    ],
    [
        0xb99f_09f4_4f87_b343, 0xcd7e_e652_24b8_c3e4, 0xc946_1237_1227_a8f8, 0x7998_64d1_cdb8_323f, 0xdb97_489d_f74a_7909, 0x0920_70ad_9b49_a845,
        0xe61c_70ee_8527_bc85, 0x1af4_7cf0_eed7_32d7, 0xe415_44cb_db42_3b8a, 0x6ee0_bcb9_3659_29e0, 0x9148_9d50_1e86_724b, 0xbd16_d2d4_6d48_66d7,
        0xd3f2_70f4_b8c5_e7b2, 0xf6d5_b08f_ea83_314a,
    ],
];

#[test]
fn kits_keep_their_numbers_and_tg_live_has_two_to_four_variations_a_pad() {
    // A project saves the kit's number: these never change, new ones go after them.
    assert_eq!(KITS, ["tg-808", "tg-909", "tg-707", "tg-606", "custom", "tg-live"]);
    assert_eq!((KITS[CUSTOM_KIT], KITS[LIVE_KIT]), ("custom", "tg-live"));
    let mut order = KIT_ORDER;
    assert_eq!(order.last(), Some(&CUSTOM_KIT), "shown last");
    order.sort_unstable();
    assert_eq!(order, [0, 1, 2, 3, 4, 5], "each shown once");
    for (p, pad) in PADS.iter().enumerate() {
        let names: Vec<_> = variation_names(LIVE_KIT, p).collect();
        assert!((3..=5).contains(&names.len()) && names[0] == "1", "{pad}: {names:?}");
        assert!(names.iter().all(|n| *n == n.to_lowercase()), "{names:?}");
        assert_eq!(variation_names(CUSTOM_KIT, p).count(), 0, "custom's are its own");
    }
}

#[test]
fn tg_lives_longer_hits_leave_the_other_kits_tail_alone() {
    let tail = |kit| drums(SR, kit).tail_samples();
    let longest = |kits: &[usize]| kits.iter().flat_map(|k| (0..PAD_COUNT).map(move |p| hit(*k, p).len())).max();
    assert_eq!(Some(tail(0)), longest(&[0, 1, 2, 3]));
    assert_eq!(Some(tail(LIVE_KIT)), longest(&BUNDLED));
    assert!(tail(LIVE_KIT) > tail(0));
}

/// The first note of pad `pad` in [`MAP`].
fn note_of(pad: usize) -> u8 {
    MAP.iter().find(|(_, p)| *p == pad).map(|(n, _)| *n).expect("a note")
}

#[test]
fn variation_0_is_every_pads_sound_as_before() {
    for (k, before) in BEFORE.iter().enumerate() {
        for ((p, pad), want) in PADS.iter().enumerate().zip(before) {
            // The bytes it played before, and the same render whether the parameter is untouched
            // or set to 0.
            assert_eq!(fnv(kits::file(k, p, 0).expect("a file")), *want, "{} {pad}", name(k));
            let hits = [(0, note_of(p), 100)];
            let plain = run(&mut drums(SR, k), &hits, 4_096);
            let mut d = drums(SR, k);
            assert!(d.set_param(&format!("{pad}_var"), 0.0));
            assert!(run(&mut d, &hits, 4_096) == plain, "{} {pad}", name(k));
            assert!(peak(&plain[0]) > 0.01, "{} {pad} heard", name(k));
        }
    }
}

#[test]
fn every_variation_sounds_different_from_the_pads_own() {
    let mut count = 0;
    for k in BUNDLED {
        for (p, pad) in PADS.iter().enumerate() {
            let hits = [(0, note_of(p), 100)];
            let own = run(&mut drums(SR, k), &hits, 24_000);
            for (v, var) in variation_names(k, p).enumerate().skip(1) {
                let mut d = drums(SR, k);
                assert!(d.set_param(&format!("{pad}_var"), v as f32));
                let other = run(&mut d, &hits, 24_000);
                assert!(peak(&other[0]) > 0.01, "{} {pad} {var} heard", name(k));
                assert!(other != own, "{} {pad} {var}", name(k));
                count += 1;
            }
        }
    }
    assert!(count > 80, "{count} variations");
}

#[test]
fn a_variation_the_pad_lacks_is_its_own_sound_and_the_next_hit_takes_a_change() {
    // tg-909's rim has none of its own: any value plays its sound.
    let rim = [(0, 37, 100)];
    let own = run(&mut drums(SR, 1), &rim, 8_192);
    for v in [1.0, 5.0, 9.0, -3.0, f32::NAN] {
        let mut d = drums(SR, 1);
        let _ = d.set_param("rim_var", v);
        assert!(run(&mut d, &rim, 8_192) == own, "{v}");
    }
    let mut d = drums(SR, 1);
    let _ = d.set_param("bd_var", 99.0);
    assert_eq!(d.param("bd_var"), Some(MAX_VARIATIONS as f32 - 1.0), "clamped to the last choice");
    // tg-808's kick has five: the sixth plays its own.
    let kick = [(0, 36, 100)];
    let own = run(&mut drums(SR, 0), &kick, 8_192);
    let mut d = drums(SR, 0);
    assert!(d.set_param("bd_var", 5.0));
    assert!(run(&mut d, &kick, 8_192) == own);
    // Changed while a hit sounds: that hit keeps its take, the next plays the new one.
    let mut d = drums(SR, 0);
    let both = run_with(&mut d, &[(0, 36, 100), (4_096, 36, 100)], 8_192, |d, at| {
        if at == 1_024 {
            assert!(d.set_param("bd_var", 3.0));
        }
    });
    assert!(both[0][..4_096] == own[0][..4_096], "the sounding hit unchanged");
    assert!(both[0][4_096 + 256..4_096 + 512] != own[0][256..512], "the next hit another take");
}

#[test]
fn the_custom_kit_ignores_the_variation_parameter() {
    let number = 9_401;
    publish_custom_kit(number, Some(Arc::new(CustomKit::new(vec![vec![(SR, ramp(2_000, 0.5)), (SR, ramp(2_000, 0.25))]]))));
    let mut a = custom(number);
    let plain = run(&mut a, &[(0, 36, 100)], 4_096);
    let mut b = custom(number);
    assert!(b.set_param("bd_var", 1.0));
    assert!(run(&mut b, &[(0, 36, 100)], 4_096) == plain);
    publish_custom_kit(number, None);
}
