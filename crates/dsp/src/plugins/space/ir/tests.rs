use super::*;

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

/// A first-order B-format impulse from azimuth `az` (radians, left positive), FuMa or AmbiX,
/// after `delay` samples of silence and with a quieter diffuse bit after.
fn bformat(az: f32, fuma: bool, delay: usize) -> Vec<Vec<f32>> {
    let n = delay + 2000;
    let (w, x, y) = (if fuma { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 }, az.cos(), az.sin());
    let mut ch = vec![vec![0.0f32; n]; 4];
    let order = if fuma { [0, 1, 2, 3] } else { [0, 3, 1, 2] }; // W X Y Z → channel
    for (i, v) in [w, x, y, 0.0].into_iter().enumerate() {
        ch[order[i]][delay] = v;
        ch[order[i]][delay + 500] = 0.1 * v;
    }
    ch
}

#[test]
fn bformat_order_is_told_from_the_direct_sound() {
    assert_eq!(detect_bformat(&bformat(0.2, true, 100)), Format::BformatFuma);
    assert_eq!(detect_bformat(&bformat(-0.2, false, 100)), Format::BformatAmbix);
}

#[test]
fn bformat_decodes_to_a_stereo_image_the_right_way_round() {
    for fuma in [true, false] {
        let (ir, done) = prepare(48_000.0, bformat(1.2, fuma, 50), None).unwrap();
        let f = done.format;
        assert!(done.guessed && done.changes()[0].contains("decoded"));
        assert_eq!(f, if fuma { Format::BformatFuma } else { Format::BformatAmbix });
        assert_eq!(ir.channels.len(), 2);
        assert!(energy(&ir.channels[0]) > 4.0 * energy(&ir.channels[1]), "a source on the left is louder on the left");
        // From the front: both sides alike.
        let (front, _) = prepare(48_000.0, bformat(0.0, fuma, 50), None).unwrap();
        assert!((energy(&front.channels[0]) - energy(&front.channels[1])).abs() < 1e-4);
    }
    // FuMa and AmbiX of the same sound field decode alike.
    let (a, _) = prepare(48_000.0, bformat(0.7, true, 50), None).unwrap();
    let (b, _) = prepare(48_000.0, bformat(0.7, false, 50), None).unwrap();
    for (x, y) in a.channels.iter().flatten().zip(b.channels.iter().flatten()) {
        assert!((x - y).abs() < 1e-5);
    }
}

#[test]
fn a_hint_overrides_the_guess_and_short_files_are_refused() {
    let (_, done) = prepare(48_000.0, bformat(0.0, true, 10), Some(Format::BformatAmbix)).unwrap();
    assert_eq!((done.format, done.guessed), (Format::BformatAmbix, false));
    let (ir, done) = prepare(48_000.0, bformat(0.0, true, 10), Some(Format::TrueStereo)).unwrap();
    assert_eq!((done.format, ir.channels.len()), (Format::TrueStereo, 4));
    assert!(prepare(48_000.0, vec![vec![1.0; 10]], Some(Format::Stereo)).is_err());
    assert!(prepare(48_000.0, vec![vec![1.0; 10]; 3], None).is_err());
    assert!(prepare(48_000.0, vec![vec![0.0; 10]], None).is_err(), "silence");
    assert!(prepare(0.0, vec![vec![1.0; 10]], None).is_err());
}

#[test]
fn leading_silence_goes_a_millisecond_before_the_onset() {
    let mut x = vec![0.0f32; 48_000];
    x[20_000] = 1.0;
    x[20_100] = 0.5;
    x[100] = 1e-4; // under the onset level: noise before the sound
    let (ir, done) = prepare(48_000.0, vec![x], None).unwrap();
    let first = ir.channels[0].iter().position(|v| *v != 0.0).unwrap();
    assert_eq!(first, 48, "one millisecond kept");
    assert!((done.onset - (20_000 - 48) as f32 / 48_000.0).abs() < 1e-6);
    assert!(done.changes().iter().any(|c| c.contains("onset")));
}

#[test]
fn long_files_are_cut_at_the_cap_with_a_fade() {
    let x: Vec<f32> = (0..(20.0 * 8000.0) as usize).map(|i| if i % 3 == 0 { 0.5 } else { -0.25 }).collect();
    let (ir, done) = prepare(8000.0, vec![x], None).unwrap();
    assert_eq!(ir.len(), (MAX_SECONDS * 8000.0) as usize);
    assert!(done.cut);
    assert!(ir.channels[0].last().unwrap().abs() < 1e-3, "faded out");
}

#[test]
fn normalised_to_unit_power_gain_per_output() {
    let mono: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.37).sin() * (-(i as f32) / 300.0).exp()).collect();
    let (ir, _) = prepare(48_000.0, vec![mono.clone()], None).unwrap();
    assert!((energy(&ir.channels[0]) - 1.0).abs() < 1e-3);
    let (st, _) = prepare(48_000.0, vec![mono.clone(), mono.iter().map(|v| v * 0.5).collect()], None).unwrap();
    assert!((energy(&st.channels[0]) + energy(&st.channels[1]) - 2.0).abs() < 1e-3);
}

#[test]
fn size_stretches_time_and_keeps_the_level() {
    let g = generated(DEFAULT_SPACE).unwrap().make(48_000.0);
    let e = |ir: &SpaceIr| ir.channels.iter().map(|c| energy(c)).sum::<f32>();
    let same = reshaped(&g, 48_000.0, Shape::default());
    assert_eq!(same.len(), g.len());
    let big = reshaped(&g, 48_000.0, Shape { size: 1.0, ..Shape::default() });
    let small = reshaped(&g, 48_000.0, Shape { size: 0.0, ..Shape::default() });
    assert!((big.len() as f32 / g.len() as f32 - 2.0).abs() < 0.01);
    assert!((small.len() as f32 / g.len() as f32 - 0.5).abs() < 0.01);
    for ir in [&same, &big, &small] {
        let db = 10.0 * (e(ir) / e(&g)).log10();
        assert!(db.abs() < 1.0, "{db} dB");
    }
}

#[test]
fn decay_tilts_the_tail_and_length_cuts_it() {
    let g = generated(DEFAULT_SPACE).unwrap().make(48_000.0);
    let late = |ir: &SpaceIr| energy(&ir.channels[0][48_000..72_000]);
    let short = reshaped(&g, 48_000.0, Shape { decay: 0.0, ..Shape::default() });
    let long = reshaped(&g, 48_000.0, Shape { decay: 1.0, ..Shape::default() });
    assert!(late(&short) < 0.01 * late(&g));
    assert!(late(&long) > 10.0 * late(&g));
    let cut = reshaped(&g, 48_000.0, Shape { length: 0.5, ..Shape::default() });
    assert_eq!(cut.len(), 24_000);
    assert!(cut.channels[0].last().unwrap().abs() < 1e-4);
}

#[test]
fn resampling_keeps_length_in_seconds() {
    let g = generated(2).unwrap().make(96_000.0);
    let r = reshaped(&g, 48_000.0, Shape::default());
    assert!((r.seconds() - g.seconds()).abs() < 0.001);
    assert!(r.channels.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn generated_spaces_are_stereo_decorrelated_normalised_and_repeatable() {
    for g in &GENERATED {
        let ir = g.make(48_000.0);
        assert_eq!(ir, g.make(48_000.0), "{}", g.name);
        assert_eq!(ir.channels.len(), 2);
        let (l, r) = (&ir.channels[0], &ir.channels[1]);
        let corr = l.iter().zip(r).map(|(a, b)| a * b).sum::<f32>() / (energy(l) * energy(r)).sqrt();
        assert!(corr.abs() < 0.2, "{}: correlation {corr}", g.name);
        assert!((energy(l) + energy(r) - 2.0).abs() < 1e-2, "{}", g.name);
        assert!(ir.seconds() <= MAX_SECONDS);
    }
}

#[test]
fn space_numbers_are_stable_and_apart_from_the_generated() {
    assert_eq!(number_for("gen:hall"), DEFAULT_SPACE);
    let a = number_for("folder:york minster.wav");
    assert_eq!(a, number_for("folder:york minster.wav"));
    assert!((1024..1 << 24).contains(&a));
    assert_ne!(a, number_for("folder:york minster 2.wav"));
}

#[test]
fn envelope_is_in_db_with_the_loudest_at_zero() {
    let g = generated(DEFAULT_SPACE).unwrap().make(48_000.0);
    let e = g.envelope(64);
    assert_eq!(e.len(), 64);
    assert!(e.contains(&0.0));
    assert!(e[60] < e[5] - 20.0);
}
