//! A pad's attack, highpass and lowpass (see `shape.rs`).

use super::*;
use crate::plugins::basics::Basics;

/// A hit of `kit`'s `pad` as the sampler played it before the attack and the filters: the
/// sample at the host rate, times velocity, decay envelope (1) and fade (1), times the pad's
/// gain and the master level (both unity), in that order: the same operations, so the same bits.
fn plain(kit: usize, pad: usize, vel: u8, len: usize) -> Vec<f32> {
    let data = hit(kit, pad);
    let v = f32::from(vel) / 127.0;
    (0..len).map(|i| if i < data.len() { (hermite(data, i as f64) * v * 1.0 * 1.0) * 1.0 * 1.0 } else { 0.0 }).collect()
}

#[test]
fn at_their_defaults_attack_and_filters_leave_the_output_bit_for_bit() {
    for kit in 0..KIT_COUNT {
        for (note, pad) in [(36, 0), (38, 1), (42, 7), (49, 10)] {
            let out = run(&mut drums(SR, kit), &[(0, note, 100)], 9600);
            assert_eq!(out[0], plain(kit, pad, 100, 9600), "{} {}", name(kit), PADS[pad]);
            // Set to 0 by hand, the same.
            let mut d = drums(SR, kit);
            for s in ["attack", "hp", "lp"] {
                assert!(d.set_param(&format!("{}_{s}", PADS[pad]), 0.0));
            }
            assert_eq!(run(&mut d, &[(0, note, 100)], 9600), out);
        }
    }
    // A pad's filters leave the other pads' hits as they were.
    let hits = [(0, 38, 127), (300, 42, 90)];
    let alone = run(&mut drums(SR, 0), &hits, 9600);
    let mut d = drums(SR, 0);
    assert!(d.set_param("bd_hp", 0.5) && d.set_param("bd_lp", 0.5) && d.set_param("bd_attack", 0.5));
    assert_eq!(run(&mut d, &hits, 9600), alone);
}

#[test]
fn the_parameters_before_keep_their_places_the_new_ones_follow() {
    let ids: Vec<&str> = DRUM_SAMPLER_PARAMS.iter().map(|p| p.id).collect();
    assert_eq!(ids[..4], ["level", "kit", "bd_level", "bd_tune"]);
    assert_eq!(ids[CUSTOM], "custom");
    assert_eq!(CUSTOM, 2 + PAD_COUNT * PER_PAD, "custom where it was");
    for (pad, name) in PADS.iter().enumerate() {
        assert_eq!(ids[pad_param(pad) + P_PAN], format!("{name}_pan"));
        assert_eq!(ids[shape_param(pad) + S_ATTACK], format!("{name}_attack"));
        assert_eq!(ids[shape_param(pad) + S_HP], format!("{name}_hp"));
        assert_eq!(ids[shape_param(pad) + S_LP], format!("{name}_lp"));
        assert_eq!(ids[var_param(pad)], format!("{name}_var"), "the variations after the shapes");
    }
    assert_eq!(var_param(0), shape_param(PAD_COUNT));
    assert_eq!(ids.len(), var_param(PAD_COUNT));
    for p in &DRUM_SAMPLER_PARAMS[CUSTOM + 1..] {
        assert_eq!(p.default, 0.0, "{}: off", p.id);
    }
}

#[test]
fn the_attack_fades_the_onset_in_more_the_longer_it_is() {
    assert_eq!(attack_ms(0.0), 0.0);
    assert!((attack_ms(1.0) - ATTACK_MAX_MS).abs() < 1.0e-3);
    assert!(attack_ms(0.25) < 4.0, "the short end fine-grained: {}", attack_ms(0.25));
    // The energy in the hit's first 20 ms falls with the attack's travel.
    let first = (SR * 0.02) as usize;
    let mut last = f32::INFINITY;
    for t in [0.0, 0.2, 0.4, 0.6, 0.8, 1.0] {
        let mut d = drums(SR, 0);
        assert!(d.set_param("sd_attack", t));
        let out = run(&mut d, &[(0, 38, 127)], 9600);
        let e = energy(&out[0][..first]);
        assert!(e < last, "{t}: {e} not under {last}");
        last = e;
        if t > 0.0 {
            assert_eq!(out[0][0], 0.0, "{t}: it starts from silence");
            // Done after its time: the hit as it was from there (times 1).
            let at = (attack_ms(t) / 1000.0 * SR).ceil() as usize + 2;
            if at < 9000 {
                let want = plain(0, 1, 127, 9600);
                assert_eq!(out[0][at..], want[at..], "{t}");
            }
        }
    }
}

#[test]
fn retriggers_with_an_attack_do_not_click() {
    for (note, pad) in [(36, 0), (38, 1), (42, 7)] {
        let mut d = drums(SR, 0);
        assert!(d.set_param(&format!("{}_attack", PADS[pad]), 0.4));
        let single = run(&mut d, &[(0, note, 127)], 4800);
        let mut d = drums(SR, 0);
        assert!(d.set_param(&format!("{}_attack", PADS[pad]), 0.4));
        let hits: Vec<_> = (0..8).map(|i| (i * 307, note, 127)).collect();
        let rolled = run(&mut d, &hits, 4800);
        let plain = run(&mut drums(SR, 0), &[(0, note, 127)], 4800);
        assert!(max_jump(&rolled[0]) <= 2.0 * max_jump(&single[0]).max(max_jump(&plain[0])) + 1.0e-3, "{}", PADS[pad]);
    }
}

/// `out`'s left channel through tg-basics with its highpass and lowpass at `hp`, `lp`.
fn through_basics(out: &[Vec<f32>; 2], hp: f32, lp: f32) -> Vec<f32> {
    let mut b = Basics::new();
    b.prepare(SR, BLOCK, 2);
    assert!(b.set_param("highpass", hp) && b.set_param("lowpass", lp));
    b.reset();
    let mut l = Vec::new();
    for (left, right) in out[0].chunks(BLOCK).zip(out[1].chunks(BLOCK)) {
        let mut block = vec![left.to_vec(), right.to_vec()];
        b.process(&mut block, left.len());
        l.extend_from_slice(&block[0]);
    }
    l
}

#[test]
fn the_filters_are_tg_basics_highpass_and_lowpass() {
    for (hp, lp) in [(0.5, 0.0), (0.0, 0.6), (0.3, 0.4), (1.0, 1.0)] {
        for (note, pad) in [(36, 0), (38, 1), (46, 8)] {
            let dry = run(&mut drums(SR, 0), &[(0, note, 127)], 9600);
            let mut d = drums(SR, 0);
            assert!(d.set_param(&format!("{}_hp", PADS[pad]), hp) && d.set_param(&format!("{}_lp", PADS[pad]), lp));
            d.reset();
            let wet = run(&mut d, &[(0, note, 127)], 9600);
            let want = through_basics(&dry, hp, lp);
            let err = wet[0].iter().zip(&want).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(err < 1.0e-4, "{} hp {hp} lp {lp}: {err}", PADS[pad]);
            assert!(energy(&wet[0]) < energy(&dry[0]), "{} hp {hp} lp {lp}: it takes something off", PADS[pad]);
        }
    }
    // A highpass takes the kick's body off, a lowpass the hat's sizzle.
    let kick = run(&mut drums(SR, 0), &[(0, 36, 127)], 9600);
    let mut d = drums(SR, 0);
    assert!(d.set_param("bd_hp", 0.8));
    assert!(energy(&run(&mut d, &[(0, 36, 127)], 9600)[0]) < 0.1 * energy(&kick[0]));
    let hat = run(&mut drums(SR, 0), &[(0, 42, 127)], 9600);
    let mut d = drums(SR, 0);
    assert!(d.set_param("hh_lp", 0.8));
    let dull = energy(&run(&mut d, &[(0, 42, 127)], 9600)[0]);
    assert!(dull < 0.3 * energy(&hat[0]), "{dull} vs {}", energy(&hat[0]));
}

#[test]
fn moving_or_switching_a_filter_mid_hit_does_not_click() {
    // An open hat (long, bright): the filters moved and switched under it, block by block.
    let hits = [(0, 46, 127)];
    let dry = run(&mut drums(SR, 0), &hits, 24_000);
    let bound = max_jump(&dry[0]);
    for (id, moves) in [("oh_lp", [0.0, 0.7, 0.1, 0.9, 0.0, 0.5]), ("oh_hp", [0.0, 0.8, 0.2, 1.0, 0.0, 0.6])] {
        let mut d = drums(SR, 0);
        let out = run_with(&mut d, &hits, 24_000, |d, at| {
            if at % 2048 == 0 {
                assert!(d.set_param(id, moves[(at / 2048) % moves.len()]));
            }
        });
        assert!(max_jump(&out[0]) <= 1.5 * bound + 1.0e-3, "{id}: {} vs the hit's own {bound}", max_jump(&out[0]));
    }
}

#[test]
fn with_attack_and_filters_on_the_output_stays_finite_and_settles_to_zero() {
    let pattern: Vec<_> = MAP.iter().enumerate().map(|(i, &(n, _))| (i * 97, n, 127)).collect();
    let mut d = drums(SR, 0);
    for (pad, _) in PADS.iter().enumerate() {
        let id = |s: &str| format!("{}_{s}", PADS[pad]);
        assert!(
            d.set_param(&id("attack"), 0.3) && d.set_param(&id("hp"), 0.2 + pad as f32 * 0.05) && d.set_param(&id("lp"), 0.9 - pad as f32 * 0.05)
        );
    }
    let out = run(&mut d, &pattern, 200_000);
    for x in out.iter().flatten() {
        assert!(x.is_finite() && !x.is_subnormal(), "{x}");
    }
    // Every hit ends; the filters' rings die away to nothing heard (their state is flushed
    // under 1e-25, as tg-basics' is: never subnormal).
    assert!(peak(&out[0][190_000..]) < 1.0e-20, "{}", peak(&out[0][190_000..]));
}
