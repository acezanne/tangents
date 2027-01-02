//! The command line's grammar (clap). `tangents --help` and `tangents <command> --help` are the
//! source of truth for flags, values and defaults.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

const AFTER_HELP: &str = "\
Without a command, tangents opens its window. The diagnostics stay as they were: --smoke,
--probe, --gamepads [--raw], --midi-report, --screenshot <out.png> [scene] [steps].

Every command works in the data folder given by --data-dir (or the owner's own with --real).
Edits go into a new version of the project (made the first time and reused after: an agent's
project), unless --in-place. A project the running app has open is refused. Each edit is one
undo step labelled \"agent: …\" and is saved at once.

Start with `tangents guide`. Exit codes: 0 ok, 1 failed, 2 usage error.";

/// tangents: make and edit music sketches from the command line.
#[derive(Debug, Parser)]
#[command(name = "tangents", version, about = "tangents: make and edit music sketches from the command line", after_help = AFTER_HELP, disable_help_subcommand = false, propagate_version = true)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Command,
}

/// Flags every command takes.
#[derive(Debug, Args, Clone, Default)]
pub struct Global {
    /// The tangents data folder to work in (projects live in its `projects` folder)
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,
    /// Work in the owner's own data folder instead of --data-dir
    #[arg(long, global = true)]
    pub real: bool,
    /// Edit the named project itself, not a new version of it
    #[arg(long, global = true)]
    pub in_place: bool,
    /// Print results as JSON
    #[arg(long, global = true)]
    pub json: bool,
    /// With --json: one line
    #[arg(long, global = true)]
    pub compact: bool,
    /// Run an edit without writing anything (no version, no save): see what it would do
    #[arg(long, global = true)]
    pub dry_run: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List, make, version and describe projects
    #[command(subcommand)]
    Project(ProjectCmd),
    /// Everything about a project in one dump: tempo, key, bars, tracks, patterns, history
    State(ProjectArg),
    /// A track's code pattern (Strudel-style mini-notation): set, get, check
    #[command(subcommand)]
    Pattern(PatternCmd),
    /// Print or set the tempo in bpm (40 to 240)
    Tempo(NumberArg),
    /// Print or set the key: a root and a mode, e.g. "c minor", "f# dorian" (no mode: major)
    Key(KeyArg),
    /// Print or set the arrangement's length in bars (longer: it plays on; shorter: cut)
    Bars(CountArg),
    /// Print or set the shuffle, 0 to 1 (kept with the project; not an undo step, as in the app)
    Swing(NumberArg),
    /// Add or list tracks
    #[command(subcommand)]
    Track(TrackCmd),
    /// Undo the project's last step (an agent's project, or with --in-place)
    Undo(ProjectArg),
    /// Redo the step undone last
    Redo(ProjectArg),
    /// The project's steps from the first to now (and what redo would bring back)
    History(ProjectArg),
    /// Render the arrangement offline to a WAV file and measure it (the mix and each track)
    Bounce(BounceArgs),
    /// What plays, as text: each track's notes and drum hits, bar by bar
    Render(RenderArgs),
    /// A picture of the project as the app shows it (drawn offscreen)
    Screenshot(ShotArgs),
    /// A project's recorded sessions: list them, unroll one into an arrangement, compare, export
    #[command(subcommand)]
    Session(SessionCmd),
    /// A one-page guide for agents: the model, the pattern notation, a safe workflow
    Guide,
    /// The command catalog (with --json: each command's usage and whether it edits)
    Commands,
    /// Serve these commands as MCP tools over stdio, for an agent host (JSON-RPC, until stdin closes)
    Mcp,
}

#[derive(Debug, Subcommand)]
pub enum ProjectCmd {
    /// The projects in the data folder, by name
    List,
    /// A new, empty project (an agent's project)
    New {
        /// Its name
        name: String,
    },
    /// A new version of a project (the versions feature): a copy that remembers where it came from
    Version {
        /// The project, by id or name
        project: String,
        /// The version's name (default: "<name> v2", the family's next number)
        #[arg(long)]
        name: Option<String>,
    },
    /// A project's facts: id, name, folder, lineage, lock, history
    Info(ProjectArg),
    /// Make a project's tangents file again from its history, when it is missing or damaged
    /// (`project list` says so); the unreadable file is kept beside it
    Recover {
        /// The project's id (a damaged project has no name to go by)
        id: String,
    },
    /// Write a project, as saved, into one file to take elsewhere (.tgp): its audio, its undo
    /// history and its custom drum kits with it
    Export(ProjectExport),
    /// Bring in a project someone exported (.tgp), as a new project; nothing here is changed
    Import {
        /// The file to read
        #[arg(value_name = "FILE.tgp")]
        file: PathBuf,
    },
}

#[derive(Debug, Args)]
pub struct ProjectExport {
    /// The project, by id or name
    pub project: String,
    /// The file to write (one there is replaced)
    #[arg(long, value_name = "FILE.tgp")]
    pub out: PathBuf,
    /// Leave the undo history out
    #[arg(long)]
    pub no_history: bool,
    /// Keep the audio files whole, not only the parts the project uses
    #[arg(long)]
    pub no_trim: bool,
    /// Leave the custom drum kits out
    #[arg(long)]
    pub no_kits: bool,
}

#[derive(Debug, Subcommand)]
pub enum SessionCmd {
    /// The project's sessions, oldest first (and whether each has an arrangement)
    List(ProjectArg),
    /// Unroll a session into a linear arrangement, kept in the session's folder (replaces one
    /// made before; the project itself is never written), and compare it with the recording
    Unroll(SessionArg),
    /// Compare a session's arrangement with its recorded master, window by window
    Compare(SessionArg),
    /// Export a session's arrangement: a .zip (mixdown, stems, MIDI, master, README) or a .wav
    /// (the mixdown alone)
    Export(SessionExport),
}

#[derive(Debug, Args)]
pub struct SessionArg {
    /// The project, by id or name
    pub project: String,
    /// The session, by id, name or number
    pub session: String,
    /// Print "progress <0..1> <what>" lines while it works
    #[arg(long)]
    pub progress: bool,
}

#[derive(Debug, Args)]
pub struct SessionExport {
    #[command(flatten)]
    pub on: SessionArg,
    /// The file to write: .zip or .wav
    #[arg(long, value_name = "FILE")]
    pub out: PathBuf,
}

#[derive(Debug, Args)]
pub struct ProjectArg {
    /// The project, by id or name
    pub project: String,
}

#[derive(Debug, Args)]
pub struct NumberArg {
    /// The project, by id or name
    pub project: String,
    /// The new value (none: print it)
    #[arg(allow_negative_numbers = true)]
    pub value: Option<f64>,
}

#[derive(Debug, Args)]
pub struct CountArg {
    /// The project, by id or name
    pub project: String,
    /// The new value (none: print it)
    #[arg(allow_negative_numbers = true)]
    pub value: Option<i64>,
}

#[derive(Debug, Args)]
pub struct KeyArg {
    /// The project, by id or name
    pub project: String,
    /// The new key, e.g. "a minor" (none: print it)
    pub key: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum PatternCmd {
    /// Apply a pattern to a synth or drum track (one undo step; "" takes it away)
    Set {
        /// The project, by id or name
        project: String,
        /// The track, by id or name
        track: String,
        /// The pattern, e.g. "bd*4, ~ sd ~ sd" or "0 2 [4 5] ~"
        text: String,
    },
    /// Print a track's applied pattern
    Get {
        /// The project, by id or name
        project: String,
        /// The track, by id or name
        track: String,
    },
    /// Check a pattern without touching any project; explains an error with its position
    Check {
        /// The pattern
        text: String,
        /// Read it for a drum track or an instrument (notes)
        #[arg(long, value_enum, default_value_t = PatternKind::Notes)]
        kind: PatternKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PatternKind {
    Drums,
    Notes,
}

#[derive(Debug, Subcommand)]
pub enum TrackCmd {
    /// Add a track (one undo step)
    Add {
        /// The project, by id or name
        project: String,
        /// synth: an instrument drawn on the canvas; roll: a piano roll instrument; drums
        #[arg(long, value_enum)]
        kind: TrackKindArg,
        /// Its name (default: the app's)
        #[arg(long)]
        name: Option<String>,
    },
    /// The project's tracks, by id
    List(ProjectArg),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TrackKindArg {
    Synth,
    Roll,
    Drums,
}

#[derive(Debug, Args)]
pub struct BounceArgs {
    /// The project, by id or name
    pub project: String,
    /// The WAV file to write (24-bit, the session's rate)
    #[arg(long, value_name = "FILE.wav")]
    pub out: PathBuf,
    /// How many times the arrangement plays (1 to 64)
    #[arg(long, default_value_t = 1)]
    pub passes: u32,
    /// Seconds of tail after the last pass, at most (until silence; 0 to 10)
    #[arg(long, default_value_t = 0.0)]
    pub tail: f64,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    /// The project, by id or name
    pub project: String,
    /// Show at most this many bars
    #[arg(long, default_value_t = 16)]
    pub bars: i64,
}

#[derive(Debug, Args)]
pub struct ShotArgs {
    /// The project, by id or name
    pub project: String,
    /// The PNG file to write
    #[arg(long, value_name = "FILE.png")]
    pub out: PathBuf,
    /// The window's size in points, e.g. 1440x900
    #[arg(long, value_name = "WxH")]
    pub size: Option<String>,
}

/// Parses the command line (without the program's name).
pub fn parse(args: &[std::ffi::OsString]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once(std::ffi::OsString::from("tangents")).chain(args.iter().cloned()))
}
