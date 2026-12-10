use super::*;
use crate::recording::write_wav;
use crate::tempdir::TempDir;

/// A decaying two-channel response after `lead` samples of silence.
fn response(lead: usize, len: usize, channels: usize) -> Vec<Vec<f32>> {
    (0..channels)
        .map(|c| {
            (0..lead + len)
                .map(|i| if i < lead { 0.0 } else { (((i * 7919 + c * 31) % 97) as f32 / 48.0 - 1.0) * (-((i - lead) as f32) / 2000.0).exp() })
                .collect()
        })
        .collect()
}

#[test]
fn the_library_has_the_generated_then_the_app_and_the_users_with_sidecars() {
    let dir = TempDir::new("spaces-lib");
    let app = dir.join("app");
    write_wav(&app.join("Big_Hall.wav"), &response(0, 4800, 2), 48_000).unwrap();
    std::fs::write(app.join("Big_Hall.wav.json"), r#"{"credit":"someone, somewhere","licence":"CC BY 4.0","format":"stereo"}"#).unwrap();
    std::fs::write(app.join("notes.txt"), "not a sound").unwrap();
    write_wav(&dir.join("data").join(SPACES_DIR).join("mine.wav"), &response(0, 4800, 1), 44_100).unwrap();
    let lib = Library::scan(Some(&dir.join("data")), Some(&app));
    let ids: Vec<&str> = lib.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(&ids[..GENERATED.len()], GENERATED.iter().map(|g| g.id).collect::<Vec<_>>().as_slice());
    assert_eq!(&ids[GENERATED.len()..], ["app:Big_Hall.wav", "user:mine.wav"]);
    let hall = lib.find("app:Big_Hall.wav").unwrap();
    assert_eq!((hall.name.as_str(), hall.meta.format), ("big hall", Some(Format::Stereo)));
    assert_eq!(lib.by_number(hall.number()).map(|e| e.id.as_str()), Some("app:Big_Hall.wav"));
    let l = load(hall).unwrap();
    assert!(soundcraft_dsp::plugins::space::is_published(hall.number()));
    let c = credits(hall, Some(&l));
    assert!(c.iter().any(|l| l == "someone, somewhere"));
    assert!(c.iter().any(|l| l == "licence: CC BY 4.0"));
    assert!(c.iter().any(|l| l.starts_with("modified from the original:") && l.contains("normalised")));
    soundcraft_dsp::plugins::space::publish(hall.number(), None);
    let mine = lib.find("user:mine.wav").unwrap();
    assert!(credits(mine, None).iter().any(|l| l == "your own file"));
}

#[test]
fn import_copies_the_file_and_its_sidecar_under_a_free_name() {
    let dir = TempDir::new("spaces-import");
    let src = dir.join("elsewhere").join("room.wav");
    write_wav(&src, &response(2400, 4800, 2), 48_000).unwrap();
    std::fs::write(dir.join("elsewhere").join("room.wav.json"), r#"{"name":"The Room","url":"https://example.org/room"}"#).unwrap();
    let user = dir.join("data").join(SPACES_DIR);
    let a = import(&user, &src).unwrap();
    let b = import(&user, &src).unwrap();
    assert_eq!((a.as_str(), b.as_str()), ("user:room.wav", "user:room 2.wav"));
    assert!(user.join("room.wav").is_file() && user.join("room 2.wav.json").is_file());
    let lib = Library::scan(Some(&dir.join("data")), None);
    assert_eq!(lib.find(&a).unwrap().name, "the room");
    // Its onset found on loading: the half second of silence goes, and the credits say so.
    let l = load(lib.find(&a).unwrap()).unwrap();
    assert!(l.prepared.unwrap().onset > 0.04);
    assert!(credits(lib.find(&a).unwrap(), Some(&l)).iter().any(|c| c.contains("onset")));
    // Not audio: refused, nothing copied.
    let bad = dir.join("elsewhere").join("bad.wav");
    std::fs::write(&bad, b"nope").unwrap();
    assert!(import(&user, &bad).is_err());
    assert!(!user.join("bad.wav").exists());
}

#[test]
fn four_channels_load_as_bformat_and_a_sidecar_trims() {
    let dir = TempDir::new("spaces-bformat");
    // FuMa: W 3 dB down against a plane wave's X and Y.
    let mut ch = vec![vec![0.0f32; 9600]; 4];
    for i in 100..9600 {
        let v = (-((i - 100) as f32) / 1500.0).exp() * if i % 2 == 0 { 1.0 } else { -0.7 };
        ch[0][i] = v * std::f32::consts::FRAC_1_SQRT_2;
        ch[1][i] = v * 0.8;
        ch[2][i] = v * 0.6;
    }
    let p = dir.join("hall.wav");
    write_wav(&p, &ch, 96_000).unwrap();
    let l = load_file(&p, &Meta::default()).unwrap();
    assert_eq!((l.channels, l.prepared.map(|p| p.format)), (2, Some(Format::BformatFuma)));
    let trimmed = load_file(&p, &Meta { start: Some(0.01), length: Some(0.05), ..Meta::default() }).unwrap();
    assert!(trimmed.seconds <= 0.05 + 1e-6);
}
