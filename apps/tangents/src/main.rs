//! tangents: a small sketchpad for electronic dance music on the SoundCraft engine. It depends on
//! the engine and playback crates only (not on SoundCraft's own UI); its interface is an iced
//! application.
//!
//! Usage: `tangents` opens the window (projects live in the platform's data folder, e.g.
//! `~/Library/Application Support/tangents`). Diagnostics, none of which touch saved projects:
//! - `--smoke`: edits a project through the studio (notes, drums, tempo, meter, bars, undo/redo),
//!   saves and reopens it, bounces it offline and fails on any mismatch or a silent bounce;
//! - `--probe`: plays through the audio device and prints the synth and drum tracks' meter peaks,
//!   for the built-in instruments, a live audition, and Surge XT as the drum instrument;
//! - `--screenshot <file.png> [plain|populated|collapsed|menu|drum-menu|drum-mute|automation|automation-collapsed|canvas|canvas-shapes|canvas-playing|roll-ghosts|canvas-anchors|canvas-box|canvas-transformed|spectrum|panel-drums|panel-main|panel-xy|panel-fx-menu|panel-fx|panel-meters|drums2-mixer|drums2-stacked|drums2-hide|drums2-ghost|solo-dim]`: opens the window on a
//!   scene, saves it once settled, closes; `--screenshot-surge <file.png>`: Surge XT as the synth,
//!   playing, its editor open, reporting whether that worked;
//! - `--gamepads [--raw]`: lists the gamepads there are and reads them for ten seconds (no
//!   window); `--raw` says why none arrive (input access, the HID registry, gilrs's log);
//! - `--llm-demo [--list] [intent]`: asks the configured model to map the instrument's parameters
//!   onto eight macro knobs and prints the mapping (see `llm_demo`; nothing applied).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod app;
mod applog;
mod audio_tracks;
mod controls;
mod demo;
mod drum_tracks;
mod duplicate;
mod extract;
mod history;
mod kits;
mod live_tempo;
mod llm_demo;
mod midi_file;
mod midi_rec;
mod midi_report;
mod midi_shapes;
mod mixer;
mod model;
mod pattern;
mod probe;
mod recording;
mod remote;
mod roll_tracks;
mod shot;
mod spaces;
mod state;
mod stretching;
mod studio;
mod tempdir;
mod track_stops;
mod ui;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--smoke") => probe::smoke(),
        Some("--probe") => probe::probe(),
        Some("--gamepads") if args.get(1).map(String::as_str) == Some("--raw") => controls::raw_probe::run(),
        Some("--gamepads") => controls::pads::probe(),
        Some("--llm-demo") => llm_demo::run(args.get(1..).unwrap_or(&[])),
        Some("--midi-report") => midi_report::run(args.get(1..).unwrap_or(&[])),
        Some("--screenshot") => {
            let scene = args.get(2).map_or(Some(shot::Scene::Plain), |s| shot::Scene::parse(s));
            match (args.get(1), scene) {
                (Some(path), Some(scene)) => window(Some(shot::Plan { path: path.into(), scene })),
                _ => usage(),
            }
        }
        Some("--screenshot-surge") => match args.get(1) {
            Some(path) => window(Some(shot::Plan { path: path.into(), scene: shot::Scene::Surge })),
            None => usage(),
        },
        None => window(None),
        Some(_) => usage(),
    };
    soundcraft_engine::shutdown_plugin_hosts();
    code
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: tangents [--smoke | --probe | --gamepads [--raw] | --llm-demo [--list] [intent] | --midi-report <file.mid> [--import | --bounce] | --screenshot <file.png> [plain|populated|collapsed|menu|drum-menu|drum-mute|automation|automation-collapsed|canvas|canvas-shapes|canvas-playing|roll-ghosts] | --screenshot-surge <file.png>]"
    );
    ExitCode::from(2)
}

fn window(plan: Option<shot::Plan>) -> ExitCode {
    // tg-space's worker, here rather than where the first one is made (perhaps the audio thread).
    soundcraft_dsp::plugins::space::start_worker();
    // Screenshots never read or write the user's projects (nor its log).
    let root = if plan.is_some() { None } else { model::project::default_root() };
    if let Some(r) = &root {
        applog::init(applog::folder(r));
    }
    let store = root.map(model::project::Store::new);
    applog::install_panic_hook();
    // A screenshot run fails unless it left a fresh PNG behind.
    let target = plan.as_ref().map(|p| p.path.clone());
    if let Some(path) = &target {
        let _ = std::fs::remove_file(path);
    }
    match app::run(store, plan) {
        Ok(()) if target.as_ref().is_none_or(|p| p.exists()) => ExitCode::SUCCESS,
        Ok(()) => {
            eprintln!("tangents: no screenshot was written");
            ExitCode::FAILURE
        }
        Err(e) => {
            applog::line(&e.to_string());
            ExitCode::FAILURE
        }
    }
}
