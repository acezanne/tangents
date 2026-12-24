//! Sessions: recordings of a performance on a project, each a small sub-project of its own in the
//! project's `Sessions` folder (see `app::sessions` for the recording, `app::session_page` for
//! the page). Stage 1 keeps what was played (the master mix) and what was done (the event log);
//! a later stage unrolls them into an editable arrangement.
//!
//! # Format (version 1)
//!
//! `<project>/Sessions/<id>/` holds:
//!
//! - `session.json` ([`SessionMeta`]): written when the recording begins (`complete: false`)
//!   and again when it ends. Renaming rewrites it (through a temporary file and a rename).
//! - `master.wav`: the recording, stereo at `rate`, from its first frame to its last; its header
//!   is brought up to date every second while recording. With `mastering` in `session.json`
//!   ([`Mastering`]) it is the main mix after main's inserts and before its mastering preview,
//!   24-bit, `pad_db` lower than it was before main's fader (headroom; peaks past even that are
//!   limited, and said so); it is heard and exported with the pad undone, through the chain kept
//!   there, then main's fader. Without (recordings before 24 dec 2026) it is the main output as
//!   heard, mastering included, 32-bit float, and is played and exported as it is.
//! - `master.peaks`: one byte per 1024 frames, the louder channel's peak (square root scaled to
//!   0…255), for the waveform.
//! - `events.jsonl`: the event log, one JSON object per line, appended as it happens and flushed
//!   every second. The first line is `{"kind":"tangents-session-log","format":1,"rate":<hz>,
//!   "clock":"master frames"}`. Every other line has `f` (the master frame it landed at: the
//!   file's own clock, which the audio thread advances block by block), `ms` (wall time since
//!   the recording began) and `k`, the kind:
//!   - `start`: `pos` (the transport, in samples), `step` (the history step current then),
//!     `playing`; then the starting state: a `mute`/`solo` line per track, a `rows` line per
//!     drum track with muted rows.
//!   - `transport`: `play` (bool), `pos`.
//!   - `pass`: `n` (the loop started over: pass n begins; the first is 1).
//!   - `mute`, `solo`: `track`, `on`. `row`: a drum row's mute, `track`, `row`, `on`.
//!   - `move`: a control moved by the pointer: `target` (as the matrix names targets), `v` (its
//!     travel 0…1).
//!   - `ctl`: a controller's raw value: `control` (as the matrix names controllers), `v`.
//!   - `cell`: a live connection's value (a matrix row on a controller, a device panel's
//!     gamepad binding): `row`, `v`, and `target` for a device binding.
//!   - `step`: the project's history step `id` became current (`label`).
//!   - `chord`: the chord sounding from here on: `root` (pitch class; null: off), `tones`, `words`
//!     (as the chord lane shows it); one at the start, then at each change. `part`: so, the `name`
//!     of the part, progression or structure playing (null: none). (Neither in recordings made
//!     before 23 dec 2026.)
//!   - `edit`: the first change of the arrangement's structure while recording.
//!   - `end`: `frames`.
//!
//!   A line that cannot be read (a torn last line after a crash, a kind not known) is skipped.
//!
//! Samples and the project's other audio are not copied: a session points at its project.
//! A new version of a project does not take its sessions along.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use soundcraft_dsp::db_to_gain;
use soundcraft_engine::model::Insert;
use soundcraft_mix::mastering::Chain;
use soundcraft_playback::mastered::{Effects, Through};

pub const FORMAT: u32 = 1;
pub const DIR: &str = crate::model::project::EXPORTS_DIR;
pub const META: &str = "session.json";
pub const LOG: &str = "events.jsonl";
pub const MASTER: &str = "master.wav";
pub const PEAKS: &str = "master.peaks";

/// What a session's events add up to (the page's one line).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Controls moved by the pointer: moves, and how many controls.
    pub moves: u64,
    pub controls: u64,
    /// Controller values (raw and live connections), and how many controllers.
    pub controller_moves: u64,
    pub controllers: u64,
    /// Track mutes and solos, drum row mutes.
    pub mutes: u64,
    /// Transport starts and stops after the first.
    pub transport: u64,
    /// History steps that became current.
    pub steps: u64,
}

/// A session's `session.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub format: u32,
    pub id: String,
    /// The project it was recorded on.
    pub project: String,
    pub name: String,
    /// "session n": its number in the project.
    pub number: u32,
    /// When it began (unix seconds).
    pub created: i64,
    /// The project's history step current when it began.
    #[serde(default)]
    pub start_step: Option<String>,
    pub rate: u32,
    /// Its length: frames of `master.wav`, seconds, bars at `bpm`.
    pub frames: u64,
    pub seconds: f64,
    pub bars: f64,
    pub bpm: f64,
    pub beats_per_bar: u32,
    /// The arrangement's loop, in bars, and the passes it went round (the last one partial).
    pub loop_bars: i64,
    pub passes: u64,
    /// The arrangement's structure changed while recording: only the audio is exact.
    pub edited: bool,
    /// Ended properly (false while recording, or left by a crash).
    pub complete: bool,
    /// Completed from what a crash left.
    #[serde(default)]
    pub recovered: bool,
    /// Frames a busy disk lost (written as silence).
    #[serde(default)]
    pub dropped: u64,
    /// The output latency when it began (what was heard was this much later), if known.
    #[serde(default)]
    pub latency_ms: Option<f64>,
    #[serde(default)]
    pub summary: Summary,
    /// How the file was kept and what it is heard through (none: its mastering is recorded in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mastering: Option<Mastering>,
}

/// A recording's mastering (see the module notes on `master.wav`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mastering {
    /// The file is this much lower than the sound was (dB, negative).
    pub pad_db: f32,
    /// Main's fader when it began: it comes after the mastering effects.
    #[serde(default)]
    pub fader_db: f32,
    /// Peaks past the pad's headroom were limited.
    #[serde(default)]
    pub limited: bool,
    /// The mastering effects and their settings: main's when it ended, then this recording's own.
    #[serde(default)]
    pub chain: Vec<Insert>,
}

/// Headroom kept in a 24-bit recording.
const PAD_DB: f32 = -12.0;
/// A fader lower than this is left in the file (undone, it would lift the file's noise).
const LOW_FADER_DB: f32 = -24.0;

impl Mastering {
    /// Of a recording made with main's fader at `fader_db`, no effects yet.
    pub fn new(fader_db: f32) -> Mastering {
        Mastering { pad_db: PAD_DB, fader_db: if fader_db < LOW_FADER_DB { 0.0 } else { fader_db }, limited: false, chain: Vec::new() }
    }

    /// The gain the main mix (at main's fader) is written at.
    pub fn capture_gain(&self) -> f32 {
        db_to_gain(self.pad_db - self.fader_db)
    }

    /// The gain that makes the file as loud as the main mix was, without its mastering.
    pub fn undo_gain(&self) -> f32 {
        db_to_gain(self.fader_db - self.pad_db)
    }

    /// What the file is heard through, its effects being `chain`.
    pub fn through(&self, chain: Arc<Mutex<dyn Effects>>) -> Through {
        Through { pre: db_to_gain(-self.pad_db), post: db_to_gain(self.fader_db), chain }
    }
}

/// The recording in `dir` as a file that sounds as it is heard: its `master.wav` as it is when its
/// mastering is recorded in, else rendered through its chain to `to` (32-bit float); with how many
/// of the chain's effects are not available here. `tell`: see `mastered::render`.
pub fn heard(dir: &Path, meta: &SessionMeta, to: &Path, tell: impl FnMut(f32) -> bool) -> Result<(PathBuf, usize), String> {
    let master = dir.join(MASTER);
    let Some(m) = &meta.mastering else { return Ok((master, 0)) };
    let chain = Chain::new(meta.rate, meta.bpm, &m.chain);
    let missing = chain.missing();
    soundcraft_playback::mastered::render(&master, to, &m.through(Arc::new(Mutex::new(chain))), tell)?;
    Ok((to.to_path_buf(), missing))
}

impl SessionMeta {
    /// Frames in a bar at its tempo.
    pub fn bar_frames(&self) -> f64 {
        f64::from(self.rate.max(1)) * 60.0 / self.bpm.max(1.0) * f64::from(self.beats_per_bar.max(1))
    }

    /// Bars in `frames`.
    pub fn bars_in(&self, frames: u64) -> f64 {
        frames as f64 / self.bar_frames().max(1.0)
    }
}

/// `m:ss` (`h:mm:ss` past an hour).
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// `bar.beat` of the time `frames` after a start on a bar line (both from 1).
pub fn bar_beat(frames: u64, meta: &SessionMeta) -> String {
    let beats = frames as f64 / (meta.bar_frames() / f64::from(meta.beats_per_bar.max(1))).max(1.0);
    let per = u64::from(meta.beats_per_bar.max(1));
    let b = beats.floor() as u64;
    format!("{}.{}", b / per + 1, b % per + 1)
}

/// A project's sessions folder.
pub fn dir_of(project: &Path) -> PathBuf {
    project.join(DIR)
}

fn io_err(p: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", p.display())
}

/// Reads a session's `session.json`.
pub fn read(dir: &Path) -> Result<SessionMeta, String> {
    let p = dir.join(META);
    let t = std::fs::read_to_string(&p).map_err(|e| io_err(&p, e))?;
    serde_json::from_str(&t).map_err(|e| io_err(&p, e))
}

/// Writes a session's `session.json` (through a temporary file).
pub fn write(dir: &Path, meta: &SessionMeta) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    let tmp = dir.join("session.json.tmp");
    std::fs::write(&tmp, text).map_err(|e| io_err(&tmp, e))?;
    std::fs::rename(&tmp, dir.join(META)).map_err(|e| io_err(dir, e))
}

/// Every session of the project in folder `project`, oldest first. One a crash left unfinished
/// is completed from its files (and marked recovered), unless it is `live` (being recorded).
/// Folders without a `session.json` (and the stage-0 placeholder's loose WAV files) are left
/// alone and not listed.
pub fn list(project: &Path, live: Option<&str>) -> Vec<SessionMeta> {
    let Ok(entries) = std::fs::read_dir(dir_of(project)) else { return Vec::new() };
    let mut out: Vec<SessionMeta> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let dir = e.path();
            let meta = read(&dir).ok()?;
            if meta.complete || live == Some(meta.id.as_str()) {
                return Some(meta);
            }
            Some(recover(&dir, meta))
        })
        .collect();
    out.sort_by(|a, b| a.created.cmp(&b.created).then(a.number.cmp(&b.number)));
    out
}

/// A session a crash left: its length from its master file, its summary from its log, marked
/// recovered and complete (written back; kept as it is when that fails).
pub fn recover(dir: &Path, mut meta: SessionMeta) -> SessionMeta {
    meta.frames = soundcraft_playback::session_rec::frames_in(&dir.join(MASTER));
    meta.seconds = meta.frames as f64 / f64::from(meta.rate.max(1));
    meta.bars = meta.bars_in(meta.frames);
    let (summary, passes, edited) = summarize(&dir.join(LOG));
    meta.summary = summary;
    meta.passes = passes.max(meta.passes);
    meta.edited |= edited;
    meta.complete = true;
    meta.recovered = true;
    if let Err(e) = write(dir, &meta) {
        crate::applog::line(&format!("session recovery: {e}"));
    }
    meta
}

/// A log's summary, its passes and whether it says the structure changed, read line by line.
pub fn summarize(log: &Path) -> (Summary, u64, bool) {
    let mut s = Summary::default();
    let (mut passes, mut edited) = (0, false);
    let Ok(f) = std::fs::File::open(log) else { return (s, passes, edited) };
    let mut controls = std::collections::HashSet::new();
    let mut controllers = std::collections::HashSet::new();
    let mut started = false;
    for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        match v.get("k").and_then(|k| k.as_str()) {
            Some("start") => {
                started = true;
                passes = passes.max(1);
            }
            Some("move") => {
                s.moves += 1;
                controls.insert(v.get("target").map(ToString::to_string).unwrap_or_default());
            }
            Some("ctl") => {
                s.controller_moves += 1;
                controllers.insert(v.get("control").map(ToString::to_string).unwrap_or_default());
            }
            Some("cell") => s.controller_moves += 1,
            Some("mute" | "solo" | "row") if started && v.get("init").is_none() => s.mutes += 1,
            Some("transport") => s.transport += 1,
            Some("pass") => passes = passes.max(v.get("n").and_then(serde_json::Value::as_u64).unwrap_or(0)),
            Some("step") => s.steps += 1,
            Some("edit") => edited = true,
            _ => {}
        }
    }
    s.controls = controls.len() as u64;
    s.controllers = controllers.len() as u64;
    (s, passes, edited)
}

/// The number for the next session of the project in folder `project`.
pub fn next_number(project: &Path) -> u32 {
    let Ok(entries) = std::fs::read_dir(dir_of(project)) else { return 1 };
    entries.filter_map(Result::ok).filter_map(|e| read(&e.path()).ok()).map(|m| m.number).max().unwrap_or(0) + 1
}

/// Renames a session (an empty name: "session n").
pub fn rename(dir: &Path, name: &str) -> Result<SessionMeta, String> {
    let mut m = read(dir)?;
    let name = name.trim();
    m.name = if name.is_empty() { format!("session {}", m.number) } else { name.to_string() };
    write(dir, &m)?;
    Ok(m)
}

/// Deletes a session's folder (only a folder inside a sessions folder, holding a session).
pub fn delete(dir: &Path) -> Result<(), String> {
    let inside = dir.parent().and_then(Path::file_name).is_some_and(|n| n == DIR);
    if !inside || !dir.join(META).is_file() {
        return Err(io_err(dir, "is not a session"));
    }
    std::fs::remove_dir_all(dir).map_err(|e| io_err(dir, e))
}

/// The event log while recording: appended line by line, flushed by [`Log::flush`].
pub struct Log {
    file: std::io::BufWriter<std::fs::File>,
    start: std::time::Instant,
    /// Lines written since the last flush.
    unflushed: bool,
}

impl Log {
    /// Creates the log in `dir`, its first line written.
    pub fn create(dir: &Path, rate: u32) -> Result<Log, String> {
        let p = dir.join(LOG);
        let f = std::fs::File::options().write(true).create_new(true).open(&p).map_err(|e| io_err(&p, e))?;
        let mut log = Log { file: std::io::BufWriter::new(f), start: std::time::Instant::now(), unflushed: false };
        log.line(&serde_json::json!({"kind": "tangents-session-log", "format": FORMAT, "rate": rate, "clock": "master frames"}))?;
        log.flush()?;
        Ok(log)
    }

    /// Wall time counts from now (the recording began).
    pub fn begin(&mut self) {
        self.start = std::time::Instant::now();
    }

    fn line(&mut self, v: &serde_json::Value) -> Result<(), String> {
        serde_json::to_writer(&mut self.file, v).map_err(|e| e.to_string())?;
        self.file.write_all(b"\n").map_err(|e| e.to_string())?;
        self.unflushed = true;
        Ok(())
    }

    /// An event of kind `k` at master frame `f`, with `fields` (an object) besides.
    pub fn event(&mut self, f: u64, k: &str, fields: serde_json::Value) -> Result<(), String> {
        let ms = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut v = serde_json::json!({"f": f, "ms": ms, "k": k});
        if let (Some(o), serde_json::Value::Object(extra)) = (v.as_object_mut(), fields) {
            o.extend(extra);
        }
        self.line(&v)
    }

    pub fn flush(&mut self) -> Result<(), String> {
        self.unflushed = false;
        self.file.flush().map_err(|e| e.to_string())
    }

    pub fn dirty(&self) -> bool {
        self.unflushed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, number: u32) -> SessionMeta {
        SessionMeta {
            format: FORMAT,
            id: id.into(),
            project: "p".into(),
            name: format!("session {number}"),
            number,
            created: i64::from(number),
            start_step: None,
            rate: 48_000,
            frames: 0,
            seconds: 0.0,
            bars: 0.0,
            bpm: 120.0,
            beats_per_bar: 4,
            loop_bars: 2,
            passes: 0,
            edited: false,
            complete: false,
            recovered: false,
            dropped: 0,
            latency_ms: None,
            summary: Summary::default(),
            mastering: None,
        }
    }

    #[test]
    fn times_and_bars_read_as_the_toolbar_shows_them() {
        let m = meta("a", 1);
        assert_eq!(m.bar_frames(), 96_000.0);
        assert_eq!(bar_beat(0, &m), "1.1");
        assert_eq!(bar_beat(96_000 + 24_000 * 2 + 5, &m), "2.3");
        assert_eq!(clock(83.9), "1:23");
        assert_eq!(clock(3_725.0), "1:02:05");
    }

    #[test]
    fn an_unfinished_session_is_recovered_from_its_files_unless_live() {
        let d = crate::tempdir::TempDir::new("tangents-sessions-model");
        let project = d.to_path_buf();
        let s = dir_of(&project).join("a");
        write(&s, &meta("a", 1)).unwrap();
        // A master of 48 000 frames (its header never updated), a log torn mid-line.
        let mut wav = vec![0u8; 44];
        wav.extend(std::iter::repeat_n(0u8, 48_000 * 8));
        std::fs::write(s.join(MASTER), wav).unwrap();
        std::fs::write(
            s.join(LOG),
            "{\"kind\":\"tangents-session-log\",\"format\":1}\n{\"f\":0,\"ms\":0,\"k\":\"start\"}\n{\"f\":10,\"ms\":1,\"k\":\"move\",\"target\":{\"track\":1},\"v\":0.5}\n{\"f\":20,\"ms\":2,\"k\":\"pass\",\"n\":2}\n{\"f\":30,\"k\":\"mo",
        )
        .unwrap();
        assert!(!list(&project, Some("a"))[0].complete, "the live one is left as it is");
        let l = list(&project, None);
        assert_eq!(l.len(), 1);
        let m = &l[0];
        assert!(m.complete && m.recovered);
        assert_eq!((m.frames, m.seconds, m.bars, m.passes), (48_000, 1.0, 0.5, 2));
        assert_eq!((m.summary.moves, m.summary.controls), (1, 1));
        assert_eq!(read(&s).unwrap(), *m, "written back");
        // Numbering, renaming, deleting.
        assert_eq!(next_number(&project), 2);
        assert_eq!(rename(&s, "  ").unwrap().name, "session 1");
        assert_eq!(rename(&s, "night take").unwrap().name, "night take");
        assert!(delete(&project).is_err(), "only a session's folder");
        delete(&s).unwrap();
        assert!(list(&project, None).is_empty());
    }
}
