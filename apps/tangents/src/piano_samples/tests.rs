use super::*;
use soundcraft_dsp::Plugin;
use soundcraft_dsp::plugins::piano::Piano;
use std::sync::OnceLock;

const SR: f32 = 48_000.0;

/// The bundled bank, read once for these tests.
fn bundled() -> Arc<PianoBank> {
    static BANK: OnceLock<Arc<PianoBank>> = OnceLock::new();
    BANK.get_or_init(|| Arc::new(load(&app_dir().expect("the samples ship with the app (assets/samples/piano)")).unwrap())).clone()
}

/// `key` at `vel` struck at the start, `frames` rendered.
fn play(key: u8, vel: u8, frames: usize) -> Vec<f32> {
    let mut p = Piano::with_bank(Some(bundled()));
    p.prepare(SR, 512, 2);
    p.note_on(0, key, vel);
    let mut out = Vec::with_capacity(frames);
    while out.len() < frames {
        let mut io = vec![vec![0.0f32; 512]; 2];
        p.process(&mut io, 512);
        out.extend_from_slice(&io[0]);
    }
    out.truncate(frames);
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn the_bundled_upright_loads_with_its_licence_and_its_credit() {
    let dir = app_dir().unwrap();
    let licence = std::fs::read_to_string(dir.join("LICENSE.txt")).unwrap();
    assert!(licence.contains("CC0"), "the CC0 text beside the samples");
    assert!(std::fs::read_to_string(dir.join("readme.txt")).unwrap().contains("Upright piano KW"));
    let b = bundled();
    assert_eq!(b.zones().len(), 66);
    assert!(b.zones().iter().any(|z| z.hard) && b.zones().iter().any(|z| !z.hard));
    assert!(b.zones().iter().all(|z| z.rate == 44_100.0 && !z.data.is_empty()));
    assert_eq!(b.split, 81.0);
    // Its entry in the credits (see `app::credits`).
    let c = crate::app::credits::BUNDLED.iter().find(|b| b.dir == Some("samples/piano")).unwrap();
    assert!(c.name == "upright piano kw" && c.author.contains("freepats") && c.licence == "cc0 1.0");
}

#[test]
fn a4_is_440_and_a_key_between_roots_is_in_tune() {
    // A4 is a root; A#4 plays B4's sample a semitone down; E4 D#4's a semitone up; E2 low.
    for (key, want) in [(69u8, 440.0f32), (70, 466.16), (64, 329.63), (40, 82.41)] {
        let out = play(key, 100, 24_000);
        let frame = &out[9_600..9_600 + 4_096];
        let got = soundcraft_dsp::pitch_detect::yin(frame, SR, 50.0, 2_000.0, 0.15).unwrap_or(0.0);
        assert!((got / want - 1.0).abs() < 0.01, "key {key}: {got:.2} hz, want {want}");
    }
}

#[test]
fn the_soft_and_the_hard_layer_differ_in_level_and_brightness() {
    // 50 is the soft layer alone, 120 the hard one alone (the crossfade is 69 … 93).
    let soft = play(60, 50, 24_000);
    let hard = play(60, 120, 24_000);
    let level = 20.0 * (rms(&hard) / rms(&soft)).log10();
    assert!(level > 8.0, "{level:.1} dB");
    // Brightness: the spectrum's centroid over 0 … 8 kHz.
    let centroid = |x: &[f32]| {
        let n = 8_192;
        let db = soundcraft_dsp::spectrum::magnitude_db(&x[2_400..2_400 + n], n);
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for (k, d) in db.iter().enumerate() {
            let hz = soundcraft_dsp::spectrum::bin_hz(k, n, SR);
            if hz > 8_000.0 {
                break;
            }
            let m = 10f32.powf(d / 20.0);
            num += hz * m;
            den += m;
        }
        num / den.max(1e-12)
    };
    let (cs, ch) = (centroid(&soft), centroid(&hard));
    assert!(ch > 1.1 * cs, "hard {ch:.0} hz vs soft {cs:.0} hz");
}

#[test]
fn missing_samples_fail_soft_and_say_where_they_go() {
    let dir = crate::tempdir::TempDir::new("tangents-piano-missing");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(load(&dir).is_err());
    std::fs::write(dir.join(MAP), r#"{"split": 81, "zones": [{"file": "none.mp3", "layer": "H", "lo": 0, "hi": 127, "key": 60}]}"#).unwrap();
    assert!(load(&dir).unwrap_err().contains("none.mp3"));
    assert_eq!(WHERE, WHERE.to_lowercase());
    assert!(WHERE.contains("samples/piano"));
}
