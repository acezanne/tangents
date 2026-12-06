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
