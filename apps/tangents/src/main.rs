//! tangents: a proof-of-concept UI layer on the SoundCraft engine. It depends on
//! `soundcraft-engine` and `soundcraft-playback` only (not on SoundCraft's own UI) and paints its
//! interface itself.
//!
//! Usage: `tangents` opens the window; `tangents --smoke` builds the same session, bounces it
//! offline through the engine and fails when the result is silent; `tangents --screenshot out.png`
//! opens the window, saves one of its first frames and closes.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod app;
mod paint;
mod shot;
mod studio;

use std::process::ExitCode;

/// Below this peak (dBFS) the smoke bounce counts as silent.
const SILENT_DB: f64 = -90.0;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--smoke") => smoke(),
        Some("--probe") => probe(),
        Some("--screenshot") => match args.get(1) {
            Some(path) => window(Some(shot::Shot::new(path.into()))),
            None => usage(),
        },
        None => window(None),
        Some(_) => usage(),
    };
    soundcraft_engine::shutdown_plugin_hosts();
    code
}

fn usage() -> ExitCode {
    eprintln!("usage: tangents [--smoke | --screenshot <file.png>]");
    ExitCode::from(2)
}

fn smoke() -> ExitCode {
    let mut studio = match studio::Studio::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tangents --smoke: building the session failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    let notes = studio.notes().len();
    let path = std::env::temp_dir().join(format!("tangents-smoke-{}.wav", std::process::id()));
    let result = studio.bounce(&path);
    let _ = std::fs::remove_file(&path);
    match result {
        Ok(peak) if peak > SILENT_DB => {
            println!("tangents --smoke: {notes} notes, {:.0} bpm, one bar bounced, peak {peak:.1} dBFS", studio.bpm());
            ExitCode::SUCCESS
        }
        Ok(peak) => {
            eprintln!("tangents --smoke: the bounce is silent (peak {peak:.1} dBFS)");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("tangents --smoke: bounce failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn window(shot: Option<shot::Shot>) -> ExitCode {
    let studio = match studio::Studio::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tangents: building the session failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("tangents").with_inner_size([1120.0, 720.0]).with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };
    let result = eframe::run_native("tangents", options, Box::new(move |_cc| Ok(Box::new(app::TangentsApp::new(studio, shot)))));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tangents: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Live-playback probe (diagnostic): plays the bar through the real audio device and prints the
/// peak the player's meters report, for the built-in synth, for Surge XT after a live switch,
/// and for Surge XT set before the player exists.
fn probe() -> ExitCode {
    let measure = |label: &str, studio: &studio::Studio, player: &soundcraft_playback::Player| {
        let Some((a, b)) = studio.clip_range() else { return };
        let mut snap = soundcraft_playback::MeterSnapshot::default();
        player.play(a, None, Some(soundcraft_time::Range::new(a, b)));
        let (mut main, mut track) = (0.0_f32, 0.0_f32);
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = player.idle();
            if player.take_meters(&mut snap) {
                main = main.max(snap.main.peak[0]).max(snap.main.peak[1]);
                if let Some(t) = snap.tracks.get(&studio.track) {
                    track = track.max(t.peak[0]).max(t.peak[1]);
                }
            }
        }
        player.stop();
        std::thread::sleep(std::time::Duration::from_millis(300));
        println!("probe {label}: main peak {main:.4}, track peak {track:.4}, instrument {:?}, trouble {:?}", studio.instrument(), player.trouble());
    };
    let Ok(mut studio) = studio::Studio::new() else { return ExitCode::FAILURE };
    let player = soundcraft_playback::Player::new(studio.engine.session_arc());
    measure("built-in synth", &studio, &player);
    let Some(surge) = studio.find_surge_vst3() else {
        println!("probe: no Surge XT VST3 found");
        return ExitCode::SUCCESS;
    };
    if let Err(e) = studio.set_instrument(&surge) {
        println!("probe: switch failed: {e}");
    }
    player.update_session(studio.engine.session_arc());
    measure("surge after live switch", &studio, &player);
    measure("surge after live switch, second play", &studio, &player);
    drop(player);
    let Ok(mut fresh) = studio::Studio::new() else { return ExitCode::FAILURE };
    let _ = fresh.set_instrument(&surge);
    let player = soundcraft_playback::Player::new(fresh.engine.session_arc());
    measure("surge set before the player", &fresh, &player);
    ExitCode::SUCCESS
}
