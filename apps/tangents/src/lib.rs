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
//! - `--stress [--frames N] [--seconds S] [--json <file>] [scenario]...`: plays heavy projects
//!   through the audio callback's own code (no device) and times every callback against its
//!   buffer period (see `stress`);
//! - `--screenshot <file.png> [scene] [--data-dir <dir>] [step]...`: the look-only instance, drawn
//!   offscreen and isolated (its own data folder, no devices; see `look`), safe beside a running
//!   tangents; the `typing` scene alone opens the window, saves it once settled, closes;
//!   `--screenshot-surge <file.png>`: Surge XT as the synth,
//!   playing, its editor open, reporting whether that worked;
//! - `--screenshot-staff <file.mid> <out.png> [--light] [--size WxH] [--json <out.json>]`: the
//!   staff notation spike, a file transcribed and drawn offscreen (see `ui::staff`, `notation`);
//!   in builds with the `dev-tools` feature only, like `--llm-demo` below;
//! - `--gamepads [--raw]`: lists the gamepads there are and reads them for ten seconds (no
//!   window); `--raw` says why none arrive (input access, the HID registry, gilrs's log);
//! - `tangents <command> …` (`guide`, `project`, `state`, `pattern`, `render`, `bounce`...): the
//!   command line for agents, headless and isolated (see `cli`; `tangents --help`);
//! - `--library-index <dir>`: checks the piano room's library folder (sizes, hashes, licences,
//!   every file read), drops broken files and duplicates, writes its index (see `library::tool`);
//! - `--llm-demo [--list] [intent]`: asks the configured model to map the instrument's parameters
//!   onto eight macro knobs and prints the mapping (see `llm_demo`; nothing applied).
//!
//! On Windows a release build is a GUI-subsystem program (see `main.rs`): no console window opens beside
//! it, and the modes above print only when their output is redirected or piped
//! (`tangents.exe --smoke | more`). Rust's standard streams drop writes to a missing console
//! without an error; what the window has to say goes to the log (`applog`).
//!
//! **A library too.** All of the app is in this library; `main.rs` only calls [`run`]. That is so
//! that the plugins (`apps/tangents-clap`) can show the app's own views in a host's window: what
//! they are given of it is [`plugin_window`], and nothing else here is public.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod app;
#[cfg(test)]
mod app_icon;
mod applog;
mod audio_files;
mod audio_tracks;
mod bring;
mod chop_samples;
mod cli;
mod contraptions;
mod controls;
mod demo;
mod device_data;
mod drum_fx;
mod drum_tracks;
mod ducking;
mod duplicate;
mod encode;
mod extract;
mod gm_bank;
mod history;
mod isolation;
mod kits;
mod knocks;
mod library;
mod live_tempo;
#[cfg(feature = "dev-tools")]
mod llm_demo;
mod lock;
mod look;
mod loop_audio;
mod midi_file;
mod midi_rec;
mod midi_report;
mod midi_shapes;
mod mixer;
mod model;
mod multitrack;
#[cfg(any(test, feature = "dev-tools"))]
mod notation;
mod param_names;
mod pattern;
mod piano_hd;
mod piano_samples;
pub mod plugin_window;
mod portable;
mod probe;
mod recording;
mod remote;
mod roll_tracks;
mod setup;
mod sfz;
mod shot;
mod spaces;
mod state;
mod stress;
mod stretching;
mod studio;
mod tempdir;
mod track_stops;
mod ui;
mod unfinished;
mod version;

use std::process::ExitCode;

/// The program: what `tangents` and its arguments do (see above).
pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        // The command line (`tangents guide`, `tangents state <project>`...; see `cli`).
        Some(first) if cli::takes(first) => cli::main(&args),
        Some("--smoke") => probe::smoke(),
        Some("--probe") => probe::probe(),
        Some("--stress") => stress::run(args.get(1..).unwrap_or(&[])),
        Some("--gamepads") if args.get(1).map(String::as_str) == Some("--raw") => controls::raw_probe::run(),
        Some("--gamepads") => controls::pads::probe(),
        #[cfg(feature = "dev-tools")]
        Some("--llm-demo") => llm_demo::run(args.get(1..).unwrap_or(&[])),
        Some("--library-index") => library::tool::run(args.get(1..).unwrap_or(&[])),
        Some("--midi-report") => midi_report::run(args.get(1..).unwrap_or(&[])),
        // The typing scene needs keys from outside: a real window. Every other look is drawn
        // offscreen, isolated (see `look`).
        Some("--screenshot") if args.get(2).map(String::as_str) == Some("typing") => match args.get(1) {
            Some(path) => window(Some(shot::Plan { path: path.into(), scene: shot::Scene::Typing })),
            None => usage(),
        },
        Some("--screenshot") => look::run(args.get(1..).unwrap_or(&[])),
        // The staff notation spike: a file transcribed and drawn offscreen (see `ui::staff`).
        #[cfg(any(test, feature = "dev-tools"))]
        Some("--screenshot-staff") => ui::staff::shot::run(args.get(1..).unwrap_or(&[])),
        Some("--screenshot-surge") => match args.get(1) {
            Some(path) => window(Some(shot::Plan { path: path.into(), scene: shot::Scene::Surge })),
            None => usage(),
        },
        None => window(None),
        // A developer's tool this build was made without: said, not passed over as a typo.
        Some(tool) if DEV_TOOLS.contains(&tool) && !cfg!(feature = "dev-tools") => {
            eprintln!("tangents: {tool} is a developer's tool, left out of this build (it is in one made with `--features dev-tools`)");
            ExitCode::from(2)
        }
        Some(_) => usage(),
    };
    soundcraft_engine::shutdown_plugin_hosts();
    code
}

/// The switches only a build with the `dev-tools` feature has (see `Cargo.toml`).
const DEV_TOOLS: [&str; 2] = ["--llm-demo", "--screenshot-staff"];

fn usage() -> ExitCode {
    let dev = if cfg!(feature = "dev-tools") { " | --llm-demo [--list] [intent] | --screenshot-staff <file.mid> <out.png> [--light] [--size WxH]" } else { "" };
    eprintln!(
        "usage: tangents [--smoke | --probe | --stress [--frames N] [--seconds S] [--json <file>] [scenario]... | --gamepads [--raw] | --midi-report <file.mid> [--import | --bounce] | --screenshot <file.png> [scene] [--data-dir <dir>] [step]... | --screenshot-surge <file.png>{dev}]"
    );
    ExitCode::from(2)
}

fn window(plan: Option<shot::Plan>) -> ExitCode {
    // tg-space's worker, here rather than where the first one is made (perhaps the audio thread).
    soundcraft_dsp::plugins::space::start_worker();
    // The drum sampler's bundled kits, decoded on a thread of their own: the first drum sampler
    // made (on the window's thread, when a project opens) finds them ready or waits less.
    let _ = std::thread::Builder::new().name("tangents-kits".into()).spawn(soundcraft_dsp::plugins::drum_sampler::warm);
    // Screenshots never read or write the user's projects (nor its log).
    let root = if plan.is_some() { None } else { model::project::default_root() };
    if let Some(r) = &root {
        applog::init(applog::folder(r));
    }
    applog::install_panic_hook();
    // What the engine and the libraries log goes to the same log (see `applog::install_logger`).
    applog::install_logger();
    // On a portable folder each computer keeps its own devices (see `portable`).
    let store = root.map(|r| {
        let machine = portable::is(&r).then(|| portable::this_machine().to_string());
        model::project::Store::new(r).on_machine(machine)
    });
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
