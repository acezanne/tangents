use super::*;

const SR: f32 = 48_000.0;

fn made() -> Basics {
    let mut b = Basics::new();
    b.prepare(SR, 512, 2);
    b
}

fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SR).sin()).collect()
}

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect()
}

/// Runs `x` (both channels) through in 512-frame blocks.
fn run(b: &mut Basics, l: &[f32], r: &[f32]) -> [Vec<f32>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for (a, c) in l.chunks(512).zip(r.chunks(512)) {
        let mut io = vec![a.to_vec(), c.to_vec()];
        b.process(&mut io, a.len());
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
    }
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn at_its_defaults_it_is_bit_transparent() {
    let mut b = made();
    let (l, r) = (noise(48_000, 1), noise(48_000, 2));
    let out = run(&mut b, &l, &r);
    assert!(out[0] == l && out[1] == r, "bit for bit");
    // Moved and back to the defaults: transparent again once the fades are done.
    b.set_param("b2_gain", 6.0);
    b.set_param("comp_amount", 0.5);
    b.set_param("mod_depth", 0.7);
    b.set_param("lowpass", 0.4);
    run(&mut b, &l[..4800], &r[..4800]);
    for (id, v) in [("b2_gain", 0.0), ("comp_amount", 0.0), ("mod_depth", 0.0), ("lowpass", 0.0)] {
        b.set_param(id, v);
    }
    // The modulation's depth glides out (about 0.3 s to nothing).
    run(&mut b, &l, &r);
    let out = run(&mut b, &l, &r);
    assert!(out[0] == l && out[1] == r, "transparent again");
}

#[test]
fn four_bands_by_default_a_shelf_two_bells_a_shelf() {
    let get = |id: &str| BASICS_INFO.param(id).unwrap().default;
    let bands: Vec<Band> = (0..BANDS).map(|n| Band::of(&get, n)).collect();
    assert_eq!(bands.iter().filter(|b| b.on).count(), 4);
    assert_eq!(bands.iter().map(|b| b.kind).take(4).collect::<Vec<_>>(), [LOW_SHELF, BELL, BELL, HIGH_SHELF]);
    assert!(bands.iter().all(|b| b.gain == 0.0));
    assert!((bands[0].hz - 100.0).abs() < 2.0 && (bands[3].hz - 8000.0).abs() < 100.0, "{} {}", bands[0].hz, bands[3].hz);
}

#[test]
fn a_bell_boosts_its_centre_by_its_gain_and_the_curve_says_so() {
    let mut b = made();
    b.set_param("b2_freq", band_travel(1000.0));
    b.set_param("b2_gain", 6.0);
    b.set_param("b2_q", 2.0);
    let x = sine(1000.0, 0.25, 48_000);
    let out = run(&mut b, &x, &x);
    let gain = db(rms(&out[0][4800..]) / rms(&x[4800..]));
    assert!((gain - 6.0).abs() < 0.1, "{gain}");
    let far = run(&mut b, &sine(100.0, 0.25, 48_000), &sine(100.0, 0.25, 48_000));
    assert!(db(rms(&far[0][9600..]) / rms(&sine(100.0, 0.25, 48_000)[9600..])).abs() < 0.2, "a decade off: flat");
    let get = |id: &str| b.param(id).unwrap();
    let curve = response_db(get, &[1000.0, 100.0], SR);
    assert!((curve[0] - 6.0).abs() < 0.05 && curve[1].abs() < 0.2, "{curve:?}");
}

#[test]
fn the_filters_fall_at_twelve_db_an_octave() {
    let mut b = made();
    assert!((lowpass_hz(0.5) - 2000.0).abs() < 1.0);
    b.set_param("lowpass", 0.8); // 502 Hz
    let hz = lowpass_hz(0.8);
    let get = |id: &str| b.param(id).unwrap();
    let c = response_db(get, &[hz * 2.0, hz * 4.0, hz / 8.0], SR);
    assert!((c[0] - c[1] - 12.0).abs() < 1.0, "{c:?}");
    assert!(c[2].abs() < 0.1, "flat below");
    let x = sine(8_000.0, 0.5, 48_000);
    let out = run(&mut b, &x, &x);
    assert!(db(rms(&out[0][4800..]) / rms(&x[4800..])) < -30.0);
    let mut b = made();
    b.set_param("highpass", 0.5); // 200 Hz
    let hz = highpass_hz(0.5);
    assert!((hz - 200.0).abs() < 0.5);
    let get = |id: &str| b.param(id).unwrap();
    let c = response_db(get, &[hz / 4.0, hz / 8.0, hz * 8.0], SR);
    assert!((c[0] - c[1] - 12.0).abs() < 1.0 && c[2].abs() < 0.1, "{c:?}");
}

#[test]
fn the_compressor_follows_its_curve() {
    // Hard character: 8:1, knee 3 dB; amount 0.5: threshold -18 dBFS.
    let mut b = made();
    b.set_param("comp_character", 1.0);
    b.set_param("comp_amount", 0.5);
    b.set_param("auto_makeup", 0.0);
    let x = sine(200.0, db_amp(-6.0), 96_000);
    let out = run(&mut b, &x, &x);
    let want = reduction(-6.0, -18.0, 8.0, 3.0);
    assert!((want - 10.5).abs() < 0.01, "{want}");
    let got = db(peak(&out[0][48_000..]) / peak(&x[48_000..]));
    assert!((got + want).abs() < 1.0, "{got} vs -{want}");
    assert!((b.reading().gr_db - want).abs() < 1.0, "{:?}", b.reading());
    // Below the threshold: nothing.
    let quiet = sine(200.0, db_amp(-30.0), 48_000);
    let mut b2 = made();
    b2.set_param("comp_amount", 0.5);
    let out = run(&mut b2, &quiet, &quiet);
    assert!(db(peak(&out[0][24_000..]) / peak(&quiet[24_000..])).abs() < 0.05);
}

fn db_amp(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

#[test]
fn auto_makeup_never_lifts_a_peak_past_full_scale_and_brings_full_scale_back_to_itself() {
    for x in [0.0, 0.3, 0.7, 1.0] {
        for y in [0.2, 0.5, 0.8, 1.0] {
            let mut b = made();
            b.set_param("comp_character", x);
            b.set_param("comp_amount", y);
            // A drum-like input: bursts at many levels, and full scale held.
            let mut l = Vec::new();
            for (k, lvl) in [-40.0, -24.0, -12.0, -3.0, 0.0].iter().enumerate() {
                let s = sine(150.0 + 50.0 * k as f32, db_amp(*lvl), 24_000);
                l.extend(s.iter().enumerate().map(|(i, v)| v * (-(i as f32) / 6000.0).exp()));
            }
            let held = sine(220.0, 1.0, 96_000);
            l.extend_from_slice(&held);
            let out = run(&mut b, &l, &l);
            // No output sample above the input's peak so far by more than the lift, nor past 0 dBFS.
            let mut most = 0.0f32;
            for (k, (o, i)) in out[0].iter().zip(&l).enumerate() {
                most = most.max(i.abs());
                assert!(o.abs() <= (most * db_amp(PEAK_LIFT_DB)).min(1.0).max(most) * 1.0001 + 1e-7, "x {x} y {y}: {o} over {most} at {k}");
            }
            let settled = db(peak(&out[0][l.len() - 24_000..]));
            // Back to where it came in (a sine's ripple of reduction leaves a little less).
            assert!(settled >= -3.0, "x {x} y {y}: full scale at {settled} dBFS");
            assert!(settled <= 0.0);
        }
    }
}

#[test]
fn set_makeup_overrides_auto() {
    let mut b = made();
    b.set_param("comp_amount", 0.5);
    b.set_param("auto_makeup", 0.0);
    b.set_param("makeup", 6.0);
    let quiet = sine(200.0, db_amp(-30.0), 48_000);
    let out = run(&mut b, &quiet, &quiet);
    assert!((db(peak(&out[0][24_000..]) / peak(&quiet[24_000..])) - 6.0).abs() < 0.1);
    assert_eq!(b.reading().makeup_db, 6.0);
    b.set_param("auto_makeup", 1.0);
    run(&mut b, &quiet, &quiet);
    assert!(b.reading().makeup_db <= auto_makeup(0.5, 0.5) + 1e-6);
}

#[test]
fn each_modulation_changes_the_sound_and_the_bottom_is_dry() {
    let x = noise(48_000, 7);
    for (kind, name) in MODS.iter().enumerate() {
        let mut b = made();
        b.set_param("mod_type", kind as f32);
        b.set_param("mod_depth", 1.0);
        b.set_param("mod_rate", 0.6);
        let out = run(&mut b, &x, &x);
        let diff: Vec<f32> = out[0].iter().zip(&x).map(|(a, b)| a - b).collect();
        assert!(db(rms(&diff[4800..]) / rms(&x[4800..])) > -20.0, "{} audible", name);
        assert!(out[0] != out[1], "{}: stereo (the sweeps in quadrature)", name);
        assert!(peak(&out[0]) < 4.0, "{} bounded", name);
        b.set_param("mod_depth", 0.0);
        run(&mut b, &x, &x);
        let out = run(&mut b, &x, &x);
        assert!(out[0] == x, "{}: dry at the bottom", name);
    }
}

#[test]
fn a_change_of_type_does_not_click() {
    let x = sine(220.0, 0.5, 96_000);
    let biggest_step = |types: &[(usize, f32)]| {
        let mut b = made();
        b.set_param("mod_depth", 1.0);
        b.set_param("mod_rate", 0.2);
        let mut out = Vec::new();
        for (k, chunk) in x.chunks(512).enumerate() {
            if let Some((t, _)) = types.iter().find(|(_, at)| (*at * 96_000.0 / 512.0) as usize == k) {
                b.set_param("mod_type", *t as f32);
            }
            let mut io = vec![chunk.to_vec(), chunk.to_vec()];
            b.process(&mut io, chunk.len());
            out.extend_from_slice(&io[0]);
        }
        out[9600..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
    };
    let steady = biggest_step(&[]);
    let switched = biggest_step(&[(0, 0.3), (1, 0.6), (2, 0.8)]);
    assert!(switched < steady * 2.0 + 0.02, "steady {steady}, switching {switched}");
}

#[test]
fn sixteen_idle_instances_cost_next_to_nothing() {
    let mut all: Vec<Basics> = (0..16).map(|_| made()).collect();
    let mut io = vec![noise(512, 3), noise(512, 4)];
    let blocks = 2000;
    let t = std::time::Instant::now();
    for _ in 0..blocks {
        for b in &mut all {
            b.process(&mut io, 512);
        }
    }
    let per_block = t.elapsed().as_secs_f64() / f64::from(blocks);
    let budget = 512.0 / 48_000.0;
    eprintln!("16 idle tg-basics: {:.2} µs a 512-frame block, {:.4} % of its time", per_block * 1e6, 100.0 * per_block / budget);
    assert!(per_block < budget * 0.01, "{per_block}");
}

#[test]
fn auto_makeup_gives_back_what_a_quieter_signal_lost_up_to_its_own_peak() {
    // Hard and deep, on a signal peaking at -12 dBFS: compressed, then made up to its peak.
    let mut b = made();
    b.set_param("comp_character", 1.0);
    b.set_param("comp_amount", 1.0);
    let x = sine(200.0, db_amp(-12.0), 192_000);
    let out = run(&mut b, &x, &x);
    let tail = &out[0][144_000..];
    let level = db(peak(tail));
    assert!((level + 12.0).abs() < 0.3, "back to its peak: {level}");
    assert!(b.reading().gr_db > 15.0 && b.reading().makeup_db > 15.0, "{:?}", b.reading());
    // A drum-like signal, its hits passing the attack: its loudness back, its peaks not past full scale.
    let mut b = made();
    b.set_param("comp_character", 0.6);
    b.set_param("comp_amount", 0.6);
    let mut l = Vec::new();
    for _ in 0..16 {
        let hit = sine(60.0, db_amp(-6.0), 12_000);
        l.extend(hit.iter().enumerate().map(|(i, v)| v * (-(i as f32) / 2000.0).exp()));
    }
    let out = run(&mut b, &l, &l);
    assert!(peak(&out[0]) <= 1.0001);
    let (dry, wet) = (db(rms(&l[96_000..])), db(rms(&out[0][96_000..])));
    assert!((wet - dry).abs() < 1.5, "rms {dry} -> {wet} dB, makeup {} dB", b.reading().makeup_db);
}

/// Drum hits with a sharp front (2 ms of noise), near `level` dBFS, over a quieter held tone.
fn hits(level: f32, n: usize) -> Vec<f32> {
    let bed = sine(220.0, db_amp(level - 14.0), n * 12_000);
    let hit = sine(80.0, db_amp(level - 2.0), 12_000);
    let front = noise(96, 7);
    let click = |k: usize| front.get(k).map_or(0.0, |v| 0.5 * db_amp(level) * v);
    bed.iter().enumerate().map(|(i, b)| b + click(i % 12_000) + hit[i % 12_000] * (-((i % 12_000) as f32) / 3000.0).exp()).collect()
}

#[test]
fn auto_makeup_is_heard_on_material_with_transients() {
    for x in [0.0, 0.5, 1.0] {
        for y in [0.3, 0.6, 1.0] {
            for level in [0.0, -6.0] {
                let l = hits(level, 24);
                let loudness = |auto: f32| {
                    let mut b = made();
                    b.set_param("comp_character", x);
                    b.set_param("comp_amount", y);
                    b.set_param("auto_makeup", auto);
                    let out = run(&mut b, &l, &l);
                    db(rms(&out[0][96_000..]))
                };
                let (dry, off, on) = (db(rms(&l[96_000..])), loudness(0.0), loudness(1.0));
                let lost = dry - off;
                assert!(lost < 1.0 || on - off > 0.6 * lost, "x {x} y {y}: {lost} dB lost, {} given back", on - off);
                assert!(on < dry + 0.5, "x {x} y {y}: not louder than it came: {} vs {dry}", on);
            }
        }
    }
}

/// Runs `x` (both channels) through the send instance in 512-frame blocks.
fn run_send(b: &mut Basics, l: &[f32], r: &[f32]) -> [Vec<f32>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for (a, c) in l.chunks(512).zip(r.chunks(512)) {
        let mut io = vec![a.to_vec(), c.to_vec()];
        if b.send_path().is_some_and(|p| p.run) {
            b.process_send(&mut io, a.len());
        }
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
    }
    out
}

#[test]
fn every_parameter_has_its_send_twin_and_the_path_has_three_of_its_own() {
    assert_eq!(BASICS_INFO.params.len(), 2 * CORE + 3);
    for p in BASICS_INFO.params.iter().take(CORE) {
        let s = send_id(p.id).unwrap();
        assert_eq!(s, format!("{SEND_PREFIX}{}", p.id));
        assert_eq!(channel_id(s), Some(p.id));
        let twin = BASICS_INFO.param(s).unwrap();
        assert_eq!((twin.min, twin.max, twin.default, twin.choices), (p.min, p.max, p.default, p.choices));
        assert_eq!(twin.name, format!("Send {}", p.name));
    }
    for id in ["send.pre", "send.level", "send.bypass"] {
        assert!(BASICS_INFO.param(id).is_some() && channel_id(id).is_none(), "{id}");
    }
    assert_eq!(send_id("send.pre"), None);
}

#[test]
fn the_send_instance_leaves_the_channel_alone_and_sounds_as_a_channel_instance_would() {
    let x = noise(48_000, 7);
    let y = noise(48_000, 8);
    let plain = run(&mut made(), &x, &y);
    let mut b = made();
    let mut twin = made();
    for (id, v) in [("lowpass", 0.7), ("b2_gain", 9.0), ("comp_amount", 0.6), ("saturation", 0.5), ("mod_depth", 0.8)] {
        assert!(b.set_param(send_id(id).unwrap(), v));
        twin.set_param(id, v);
    }
    assert!(b.send_path().unwrap().run);
    // The channel instance is untouched, bit for bit.
    assert_eq!(run(&mut b, &x, &y), plain);
    // The send instance does to the feed what a channel instance so set does to its signal.
    let mut b = made();
    for (id, v) in [("lowpass", 0.7), ("b2_gain", 9.0), ("comp_amount", 0.6), ("saturation", 0.5), ("mod_depth", 0.8)] {
        b.set_param(send_id(id).unwrap(), v);
    }
    assert_eq!(run_send(&mut b, &x, &y), run(&mut twin, &x, &y));
    assert!(b.send_path().unwrap().reading.gr_db > 0.0);
    assert_eq!(b.latency(), 0, "no latency, the send instance's included");
}

#[test]
fn at_its_defaults_the_send_instance_has_nothing_to_do_and_comes_in_and_goes_without_a_click() {
    let mut b = made();
    let p = b.send_path().unwrap();
    assert_eq!(p, SendPath { pre: false, gain: 1.0, run: false, reading: BasicsReading::default() });
    let x = sine(300.0, 0.5, 48_000);
    assert_eq!(run_send(&mut b, &x, &x), [x.clone(), x.clone()], "untouched");
    // In: the lowpass fades in; out again: it fades out, then is idle.
    b.set_param("send.lowpass", 0.9);
    let out = run_send(&mut b, &x, &x);
    let jump = out[0].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(jump < 0.05, "no click coming in: {jump}");
    b.set_param("send.lowpass", 0.0);
    let out = run_send(&mut b, &x, &x);
    let jump = out[0].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(jump < 0.05, "no click going: {jump}");
    assert!(!b.send_path().unwrap().run, "settled at its defaults: idle");
    // Its bypass crossfades.
    b.set_param("send.lowpass", 0.9);
    let _ = run_send(&mut b, &x, &x);
    b.set_param("send.bypass", 1.0);
    let out = run_send(&mut b, &x, &x);
    let jump = out[0].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(jump < 0.05, "no click on bypass: {jump}");
    assert!(!b.send_path().unwrap().run, "bypassed");
    assert_eq!(&out[0][24_000..], &x[24_000..], "bypassed: the feed as it came");
}

#[test]
fn the_send_paths_tap_and_level() {
    let mut b = made();
    b.set_param("send.pre", 1.0);
    b.set_param("send.level", -6.0);
    let p = b.send_path().unwrap();
    assert!(p.pre && !p.run);
    assert!((p.gain - db_amp(-6.0)).abs() < 1e-6);
    b.set_param("send.level", SEND_LEVEL_OFF);
    assert_eq!(b.send_path().unwrap().gain, 0.0, "at the bottom: off");
    b.set_param("send.level", 40.0);
    assert!((b.send_path().unwrap().gain - db_amp(SEND_LEVEL_MAX)).abs() < 1e-5, "clamped");
}

#[test]
fn every_setting_at_its_most_adds_no_latency() {
    let mut b = made();
    for p in BASICS_INFO.params {
        b.set_param(p.id, p.max);
    }
    let x = noise(4096, 9);
    let _ = run(&mut b, &x, &x);
    let _ = run_send(&mut b, &x, &x);
    assert_eq!(b.latency(), 0);
}
