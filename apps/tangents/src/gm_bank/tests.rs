use super::*;
use soundcraft_dsp::Plugin;
use soundcraft_dsp::plugins::mid::Mid;
use soundcraft_dsp::plugins::mid::names::{PROGRAMS, SOUND_COUNT, SOUNDS};
use std::sync::OnceLock;

const SR: f32 = 48_000.0;

/// The bundled bank, read once for these tests; none when it is not in this checkout (the tests
/// that need it say so and pass).
fn bundled() -> Option<Arc<GmBank>> {
    static BANK: OnceLock<Option<Arc<GmBank>>> = OnceLock::new();
    BANK.get_or_init(|| {
        let dir = app_dir()?;
        let t = std::time::Instant::now();
        let b = load(&dir).expect("the bundled soundfont reads");
        eprintln!("tg-mid's bank: {} regions, {:.1} MB, read in {} ms", b.region_count(), b.bytes() as f64 / 1.0e6, t.elapsed().as_millis());
        Some(Arc::new(b))
    })
    .clone()
}

fn skip(what: &str) {
    eprintln!("skipped ({what}): {FILE} is not in assets/samples/gm");
}

/// `sound`, `key` at `vel` held for `hold` seconds, `frames` rendered (both channels).
fn play(bank: &Arc<GmBank>, params: &[(&str, f32)], key: u8, vel: u8, hold: f32, frames: usize) -> [Vec<f32>; 2] {
    let mut m = Mid::with_bank(Some(bank.clone()));
    for (id, v) in params {
        m.set_param(id, *v);
    }
    m.prepare(SR, 512, 2);
    let off = (hold * SR) as usize;
    let mut out = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
    let mut at = 0;
    while at < frames {
        let n = 512.min(frames - at);
        if at == 0 {
            m.note_on(0, key, vel);
        }
        if off >= at && off < at + n {
            m.note_off(off - at, key);
        }
        let mut io = vec![vec![0.0f32; n]; 2];
        m.process(&mut io, n);
        out[0].extend_from_slice(&io[0]);
        out[1].extend_from_slice(&io[1]);
        at += n;
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, v| a.max(v.abs()))
}

#[test]
fn the_bundled_bank_ships_with_its_licence_and_its_credits() {
    let Some(dir) = app_dir() else { return skip("licence") };
    let licence = std::fs::read_to_string(dir.join("LICENSE.txt")).unwrap();
    assert!(licence.contains("GeneralUser GS") && licence.contains("License v2.0"));
    assert_eq!(WHERE, WHERE.to_lowercase());
    assert!(WHERE.contains("samples/gm"));
    // Its entry in the credits (see `app::credits`), and its reader among the crates.
    let c = crate::app::credits::BUNDLED.iter().find(|b| b.dir == Some("samples/gm")).unwrap();
    assert!(c.name.contains("generaluser gs") && c.author == "s. christian collins" && c.licence.contains("v2.0"));
    let crates = crate::app::credits::crates(crate::app::credits::CRATES);
    assert!(crates.iter().any(|k| k.name == "rustysynth" && k.licence == "MIT"));
}

#[test]
fn every_program_and_every_kit_sounds_and_falls_silent_after_its_release() {
    let Some(bank) = bundled() else { return skip("every sound") };
    assert_eq!(bank.sounds(), (SOUND_COUNT, SOUND_COUNT - PROGRAMS));
    let mut longest = (0.0f32, 0);
    for (s, name) in SOUNDS.iter().enumerate() {
        // A kit's snare, else (the effects kit) its first sound.
        let first = bank.regions_of(s).first().map_or(60, |r| r.keys.0);
        let key = if s < PROGRAMS {
            60
        } else if bank.regions_of(s).iter().any(|r| r.covers(38, 100)) {
            38
        } else {
            first
        };
        let mut m = Mid::with_bank(Some(bank.clone()));
        m.set_param("sound", s as f32);
        m.prepare(SR, 512, 2);
        m.note_on(0, key, 100);
        let mut io = vec![vec![0.0f32; 512]; 2];
        let (mut p, mut blocks) = (0.0f32, 0usize);
        // Held a third of a second, then let go: rendered until every voice has ended (the
        // longest releases in the bank, a cymbal, a gong, run some seconds).
        loop {
            if blocks == (0.3 * SR / 512.0) as usize {
                m.note_off(0, key);
            }
            m.process(&mut io, 512);
            assert!(io.iter().flatten().all(|v| v.is_finite() && v.abs() < 4.0), "{}", name);
            p = p.max(peak(&io[0])).max(peak(&io[1]));
            blocks += 1;
            if blocks > 4 && m.voices_on() == 0 {
                break;
            }
            assert!(blocks < (30.0 * SR / 512.0) as usize, "{} ({s}) still sounds after 30 s", name);
        }
        assert!(p > 1e-3, "{} ({s}) sounds: {p}", name);
        let mut io = vec![vec![0.0f32; 512]; 2];
        m.process(&mut io, 512);
        assert!(io.iter().flatten().all(|v| *v == 0.0), "{} ({s}) is silent once its voices end", name);
        let t = blocks as f32 * 512.0 / SR;
        if t > longest.0 {
            longest = (t, s);
        }
    }
    eprintln!("tg-mid: the longest to fall silent, {} at {:.1} s", SOUNDS[longest.1], longest.0);
}

#[test]
fn a4_is_440_on_the_grand_the_strings_the_trumpet_and_a_lead() {
    let Some(bank) = bundled() else { return skip("pitch") };
    for sound in [0.0, 48.0, 56.0, 80.0] {
        let x = play(&bank, &[("sound", sound)], 69, 100, 1.0, (0.8 * SR) as usize);
        let at = (0.4 * SR) as usize;
        let mono: Vec<f32> = x[0][at..at + 8_192].iter().zip(&x[1][at..]).map(|(a, b)| a + b).collect();
        let hz = soundcraft_dsp::pitch_detect::yin(&mono, SR, 100.0, 2_000.0, 0.15).unwrap_or(0.0);
        let cents = 1200.0 * (hz / 440.0).log2();
        assert!(cents.abs() < 8.0, "{}: {hz:.2} hz ({cents:.1} cents)", SOUNDS[sound as usize]);
    }
}

#[test]
fn sixteen_voices_render_many_times_faster_than_realtime() {
    let Some(bank) = bundled() else { return skip("speed") };
    for (sound, params) in [(0.0, &[][..]), (48.0, &[("chorus", 50.0), ("reverb", 50.0), ("cutoff", 2_000.0)][..])] {
        let mut m = Mid::with_bank(Some(bank.clone()));
        m.set_param("sound", sound);
        for (id, v) in params {
            m.set_param(id, *v);
        }
        m.prepare(SR, 256, 2);
        // Sixteen voices: eight notes of a stereo sound, or sixteen of a mono one.
        let mut io = vec![vec![0.0f32; 256]; 2];
        for k in 0..16u8 {
            m.note_on(0, 48 + 2 * k, 100);
        }
        m.process(&mut io, 256);
        let notes = if m.voices_on() > 16 { 8 } else { 16 };
        m.reset();
        for k in 0..notes {
            m.note_on(0, 48 + 3 * k, 100);
        }
        let seconds = 4.0;
        let blocks = (seconds * SR / 256.0) as usize;
        let t = std::time::Instant::now();
        for _ in 0..blocks {
            m.process(&mut io, 256);
        }
        let took = t.elapsed().as_secs_f32();
        eprintln!("tg-mid {} ({} voices, {params:?}): {:.0}x realtime", SOUNDS[sound as usize], m.voices_on(), seconds / took);
        // Alone about 55x on an M-series laptop; the bar is low enough for a loaded machine running
        // the whole suite at once.
        assert!(seconds / took > 4.0, "{:.1}x", seconds / took);
    }
}

#[test]
fn a_missing_or_broken_bank_fails_soft_and_says_where_it_goes() {
    let dir = crate::tempdir::TempDir::new("tangents-gm-missing");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(load(&dir).unwrap_err().contains(FILE));
    std::fs::write(dir.join(FILE), b"RIFF\x10\x00\x00\x00sfbkLIST").unwrap();
    assert!(load(&dir).is_err());
    std::fs::write(dir.join(FILE), soundfont_dsp_tiny()).unwrap();
    assert!(load(&dir).is_ok(), "a soundfont with a sound reads");
}

fn soundfont_dsp_tiny() -> Vec<u8> {
    soundcraft_dsp::plugins::mid::tiny::bytes()
}

/// Demo renders (not run by default): `TGMID_DEMOS=<folder> cargo test … -- --ignored demos`.
#[test]
#[ignore = "writes demo WAVs"]
fn demos() {
    let Some(bank) = bundled() else { return skip("demos") };
    let Some(dir) = std::env::var_os("TGMID_DEMOS").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).unwrap();
    // A phrase: a few chords and a line.
    let phrase: Vec<(f32, f32, u8)> = vec![
        (0.0, 1.0, 48),
        (0.0, 1.0, 55),
        (0.0, 1.0, 64),
        (1.0, 1.0, 50),
        (1.0, 1.0, 57),
        (1.0, 1.0, 65),
        (2.0, 1.0, 52),
        (2.0, 1.0, 59),
        (2.0, 1.0, 67),
        (3.0, 0.5, 72),
        (3.5, 0.5, 71),
        (4.0, 1.5, 67),
    ];
    let line: Vec<(f32, f32, u8)> = [36u8, 36, 43, 36, 39, 36, 43, 46].iter().enumerate().map(|(i, k)| (i as f32 * 0.5, 0.4, *k)).collect();
    let kit: Vec<(f32, f32, u8)> = (0..16)
        .flat_map(|i| {
            [(i as f32 * 0.25, 0.1, 42u8)].into_iter().chain((i % 4 == 0).then_some((i as f32 * 0.25, 0.1, 36))).chain((i % 8 == 4).then_some((
                i as f32 * 0.25,
                0.1,
                38,
            )))
        })
        .collect();
    let lead: Vec<(f32, f32, u8)> = [72u8, 74, 76, 79, 76, 74, 72, 67].iter().enumerate().map(|(i, k)| (i as f32 * 0.375, 0.35, *k)).collect();
    let slow = vec![(0.0, 2.0, 60), (0.0, 2.0, 64), (0.0, 2.0, 67)];
    let render = |name: &str, params: &[(&str, f32)], notes: &[(f32, f32, u8)], seconds: f32, sweep: Option<(&str, f32, f32)>| {
        let mut m = Mid::with_bank(Some(bank.clone()));
        for (id, v) in params {
            m.set_param(id, *v);
        }
        m.prepare(SR, 256, 2);
        let frames = (seconds * SR) as usize;
        let mut out = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
        let mut at = 0;
        while at < frames {
            let n = 256.min(frames - at);
            if let Some((id, a, b)) = sweep {
                let t = at as f32 / frames as f32;
                m.set_param(id, a * (b / a).powf(t));
            }
            for (start, len, key) in notes {
                let on = (start * SR) as usize;
                let off = ((start + len) * SR) as usize;
                if on >= at && on < at + n {
                    m.note_on(on - at, *key, 100);
                }
                if off >= at && off < at + n {
                    m.note_off(off - at, *key);
                }
            }
            let mut io = vec![vec![0.0f32; n]; 2];
            m.process(&mut io, n);
            out[0].extend_from_slice(&io[0]);
            out[1].extend_from_slice(&io[1]);
            at += n;
        }
        crate::recording::write_wav(&dir.join(format!("{name}.wav")), &out, SR as u32).unwrap();
    };
    render("01-acoustic-grand", &[("sound", 0.0)], &phrase, 7.0, None);
    render("02-electric-piano", &[("sound", 4.0)], &phrase, 7.0, None);
    render("03-nylon-guitar", &[("sound", 24.0)], &phrase, 7.0, None);
    render("04-fingered-bass", &[("sound", 33.0)], &line, 5.0, None);
    render("05-strings", &[("sound", 48.0)], &phrase, 8.0, None);
    render("06-brass", &[("sound", 61.0)], &phrase, 7.0, None);
    render("07-lead-saw", &[("sound", 81.0)], &lead, 4.5, None);
    render("08-pad-warm", &[("sound", 89.0)], &phrase, 9.0, None);
    render("09-standard-kit", &[("sound", PROGRAMS as f32)], &kit, 4.5, None);
    render("10-filter-sweep-saw", &[("sound", 81.0), ("resonance", 60.0)], &[(0.0, 6.0, 45), (0.0, 6.0, 57)], 7.0, Some(("cutoff", 150.0, 12_000.0)));
    render("11-space-off", &[("sound", 4.0)], &phrase, 7.0, None);
    render("12-space-on", &[("sound", 4.0), ("chorus", 70.0), ("reverb", 60.0)], &phrase, 9.0, None);
    render("13-slow-attack-long-release", &[("sound", 48.0), ("attack", 70.0), ("release", 60.0)], &slow, 9.0, None);
}
