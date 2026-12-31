//! Capture: everything played in the room, kept.
//!
//! **What.** Each visit's playing, by hand (the computer's keys, the pointer), by the midi
//! devices and by the code, note by note with the pedal, goes into a file of its own under
//! `<data>/piano-room/captures/` (one JSON object a line). A midi file played is kept as a
//! reference to it (path, content hash, size, modified time) and the spans of it played (from →
//! to in the file, how fast, as written or at a fixed tempo, and when on the room's clock), never
//! as its notes; scrubbing through it is kept as spans too, each run one way one span. The code is
//! kept as the notes it played (its text changes as it is edited; the notes are what was heard).
//!
//! **Its grid.** Whether a part was played to the metronome, and to which tempo and signature,
//! is kept for each part of the timeline: a `grid` line where each region begins (see `grid`).
//! The older `tempo`, `meter` and `metronome` lines are still written beside them (a capture
//! made before the `grid` lines is read from those).
//!
//! **Listening back.** While a capture plays again, what is played along sounds but is not kept
//! (see [`Tangents::room_heard`]).
//!
//! **Safe.** Lines are only ever appended, written after a second of quiet (or when many are
//! waiting), when the room is left and when the app quits; a line cut short by a crash is
//! skipped when read. Nothing is written without a data folder, nothing is ever deleted.
//!
//! **Read again.** A capture chosen in the list fills the roll: its notes, and the spans' notes
//! from the files referred to (as they were timed); a file gone or changed shows its spans as
//! hollow outlines.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::roll::{Bar, FloatRoll, Gap};
use super::{Tangents, sound};
use crate::app::Message;
use crate::app::scoped::Scoped;

/// Where captures are kept in the data folder.
pub const DIR: &str = "piano-room/captures";
/// Quiet before what waits is written.
const QUIET: Duration = Duration::from_secs(1);
/// Lines waiting that are written at once.
const MANY: usize = 512;

/// One line of a capture. Times `t` are seconds on the room's clock of that visit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Line {
    /// The first line: when (local, RFC 3339), the tempo and signature, the instrument.
    Start { at: String, bpm: f32, meter: (u8, u8), instrument: Option<String> },
    /// A note played (with its bar and beat while the metronome is on), let go.
    On {
        t: f64,
        p: u8,
        v: u8,
        src: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bar: Option<(i64, u32)>,
    },
    Off { t: f64, p: u8, src: String },
    /// The sustain pedal (0–127), another controller.
    Pedal { t: f64, v: u8, src: String },
    Cc { t: f64, c: u8, v: u8, src: String },
    Tempo { t: f64, bpm: f32 },
    Meter { t: f64, num: u8, den: u8 },
    Metronome { t: f64, on: bool },
    /// A region of the timeline begins at `t` (see `grid`): on the metronome's grid (its tempo,
    /// its signature, where its bar 1 is) or off it. A later line for the same `t` holds.
    Grid {
        t: f64,
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bpm: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        num: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        den: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        t0: Option<f64>,
    },
    Instrument { t: f64, id: Option<String> },
    /// A midi file played: referred to by `id` in its spans.
    File {
        id: u32,
        path: String,
        hash: String,
        size: u64,
        mtime: u64,
        /// A piece of the library: its id (its path and hash beside it, as any file's).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lib: Option<String>,
    },
    /// A span of it played: from → to in the file (seconds as timed: `fixed` bpm, else as
    /// written), at `speed` (file seconds a room second), beginning at `t`.
    Span { file: u32, t: f64, from: f64, to: f64, speed: f64, fixed: Option<f64> },
    End { t: f64 },
    /// A rest (see `rest`): the timeline stood still at `t` while nothing was played, and
    /// `secs` of real time were left out of it there (the lines after it are on the timeline).
    Rest { t: f64, secs: f64 },
    /// The bars found in free playing corrected (see `beats`): the latest of these lines holds.
    Bars {
        #[serde(flatten)]
        fix: super::beats::Corrections,
    },
    /// A project started from bars chosen here: their span (seconds), how many, its tempo, its
    /// name.
    Made {
        t: f64,
        from: f64,
        to: f64,
        bars: u32,
        bpm: f64,
        #[serde(default)]
        name: String,
    },
}

/// The source's name in a capture.
fn source(from: u8) -> String {
    match from {
        sound::FROM_HAND => "hand".into(),
        sound::FROM_CODE => "code".into(),
        sound::FROM_CHORDS => "chords".into(),
        d => format!("device {d}"),
    }
}

/// A file's content hash (64-bit FNV-1a, hex).
pub fn hash(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}")
}

/// A file's size and modified time (seconds since 1970).
fn stat(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((m.len(), mtime))
}

/// A span of a file being played (or scrubbed): begun at `t0` at `from`, last seen at (`t`,
/// `at`), going `dir`.
#[derive(Debug, Clone, Copy)]
struct Open {
    file: u32,
    t0: f64,
    from: f64,
    t: f64,
    at: f64,
    dir: f64,
    paused: bool,
}

/// The capture of this visit, and the list of those kept.
#[derive(Debug, Default)]
pub struct Capture {
    /// Off: nothing is kept (the switch; kept in the prefs).
    pub off: bool,
    /// This visit's file (made at its first line).
    pub path: Option<PathBuf>,
    waiting: Vec<String>,
    last: Option<Instant>,
    /// Files referred to so far (path, id).
    files: Vec<(PathBuf, u32)>,
    open: Option<Open>,
    /// The file playing's last look (room time, position, paused).
    seen: Option<(f64, f64, bool)>,
    pub notes: usize,
    /// Those kept, newest first.
    pub list: Vec<Entry>,
}

/// A capture kept, as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// Date and time, how long, how many notes.
    pub name: String,
    pub secs: f64,
    pub notes: usize,
}

/// What a capture read holds: its notes on its clock, the missing files' spans, its length.
#[derive(Debug, Default)]
pub struct Read {
    pub bars: Vec<Bar>,
    /// The sustain pedal's moves (time, value), the files' spans' too.
    pub pedal: Vec<(f64, u8)>,
    pub gaps: Vec<Gap>,
    pub end: f64,
    pub notes: usize,
    pub at: Option<String>,
    /// The found bars' corrections last kept.
    pub fix: super::beats::Corrections,
    /// Its timeline's regions (see `grid`).
    pub regions: super::grid::Regions,
}

/// The lines of `text` (a line cut short skipped).
pub fn lines(text: &str) -> Vec<Line> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// A capture's lines read back into notes: those played, and those of the files' spans as they
/// were timed (a file gone, or not the same any more: its spans as gaps).
pub fn read(lines: &[Line]) -> Read {
    let mut out = Read::default();
    let mut held: Vec<(u8, usize)> = Vec::new();
    let mut files: Vec<(u32, Result<super::midi_play::Schedule, String>)> = Vec::new();
    for l in lines {
        match l {
            Line::Start { at, .. } => out.at = Some(at.clone()),
            Line::On { t, p, v, .. } => {
                held.push((*p, out.bars.len()));
                out.bars.push(Bar { pitch: *p, start: *t, end: None, vel: *v });
                out.notes += 1;
                out.end = out.end.max(*t);
            }
            Line::Off { t, p, .. } => {
                if let Some(i) = held.iter().position(|h| h.0 == *p) {
                    let b = &mut out.bars[held.swap_remove(i).1];
                    b.end = Some(t.max(b.start + FloatRoll::MIN_LEN));
                }
                out.end = out.end.max(*t);
            }
            Line::Pedal { t, v, .. } => out.pedal.push((*t, *v)),
            Line::File { id, path, hash: h, size, .. } => {
                let path = PathBuf::from(path);
                let s = std::fs::read(&path)
                    .map_err(|_| "gone".to_string())
                    .and_then(|b| if b.len() as u64 == *size && hash(&b) == *h { super::midi_play::Schedule::read(&b) } else { Err("changed".into()) })
                    .map_err(|why| format!("{} {why} since (its spans outlined)", path.file_name().map_or_else(String::new, |n| n.to_string_lossy().to_lowercase())));
                files.push((*id, s));
            }
            Line::Span { file, t, from, to, speed, fixed } => {
                let Some((_, s)) = files.iter().find(|f| f.0 == *file) else { continue };
                let speed = speed.max(1e-6);
                let span = (to - from).abs() / speed;
                out.end = out.end.max(t + span);
                match s {
                    Ok(s) => {
                        let s = s.timed(*fixed);
                        for e in s.events.iter().filter(|e| e.kind == 0xB0 && e.d1 == sound::SUSTAIN) {
                            let inside = if to >= from { e.at >= *from && e.at < *to } else { e.at <= *from && e.at > *to };
                            if inside {
                                out.pedal.push((t + (e.at - from).abs() / speed, e.d2));
                            }
                        }
                        for (p, a, b, v) in notes_of(&s) {
                            let inside = if to >= from { a >= *from && a < *to } else { a <= *from && a > *to };
                            if inside {
                                let start = t + (a - from).abs() / speed;
                                out.bars.push(Bar { pitch: p, start, end: Some(start + (b - a) / speed), vel: v });
                                out.notes += 1;
                            }
                        }
                    }
                    Err(words) => out.gaps.push(Gap { from: *t, to: t + span, words: words.clone() }),
                }
            }
            Line::End { t } => out.end = out.end.max(*t),
            Line::Bars { fix } => out.fix = fix.clone(),
            _ => {}
        }
    }
    let end = out.end;
    for i in held {
        let b = &mut out.bars[i.1];
        b.end = Some(end.max(b.start + FloatRoll::MIN_LEN));
    }
    out.bars.sort_by(|a, b| a.start.total_cmp(&b.start));
    out.pedal.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.regions = super::grid::Regions::read(lines);
    out
}

/// A schedule's notes: (pitch, start, end, velocity).
fn notes_of(s: &super::midi_play::Schedule) -> Vec<(u8, f64, f64, u8)> {
    let mut held: Vec<(u8, f64, u8)> = Vec::new();
    let mut out = Vec::new();
    for e in &s.events {
        match e.kind {
            0x90 if e.d2 > 0 => held.push((e.d1, e.at, e.d2)),
            0x80 | 0x90 => {
                if let Some(i) = held.iter().position(|h| h.0 == e.d1) {
                    let (p, a, v) = held.swap_remove(i);
                    out.push((p, a, e.at, v));
                }
            }
            _ => {}
        }
    }
    out
}

/// The captures kept in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Entry> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let r = read(&lines(&text));
            let when = path.file_stem()?.to_string_lossy().replace('_', " ");
            let name = format!("{when} · {} · {} notes", super::panel::clock(r.end), r.notes);
            Some(Entry { path, name, secs: r.end, notes: r.notes })
        })
        .collect();
    out.sort_by(|a, b| b.path.cmp(&a.path));
    out
}

impl Capture {
    pub fn new(off: bool) -> Capture {
        Capture { off, ..Default::default() }
    }

    /// `line` kept (this visit's file made at the first, in `dir`, beginning with `start`'s
    /// lines).
    fn put(&mut self, dir: Option<&Path>, line: &Line, start: impl FnOnce() -> Vec<Line>) {
        let Some(dir) = dir.filter(|_| !self.off) else { return };
        if self.path.is_none() {
            let stem = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
            let mut path = dir.join(format!("{stem}.jsonl"));
            let mut n = 2;
            while path.exists() {
                path = dir.join(format!("{stem}-{n}.jsonl"));
                n += 1;
            }
            self.path = Some(path);
            self.waiting.extend(start().iter().filter_map(|l| serde_json::to_string(l).ok()));
        }
        if matches!(line, Line::On { .. }) {
            self.notes += 1;
        }
        self.waiting.extend(serde_json::to_string(line).ok());
    }

    /// `line` waiting to be appended (to the file `path` names).
    pub fn waiting_push(&mut self, line: &Line) {
        self.waiting.extend(serde_json::to_string(line).ok());
    }

    /// What waits appended to this visit's file.
    pub fn flush(&mut self) -> Result<(), String> {
        let (Some(path), false) = (&self.path, self.waiting.is_empty()) else { return Ok(()) };
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
        let mut text = self.waiting.join("\n");
        text.push('\n');
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_data().map_err(|e| e.to_string())?;
        self.waiting.clear();
        Ok(())
    }
}

impl Tangents {
    /// Where captures are kept (none without a data folder).
    pub(super) fn room_captures_dir(&self) -> Option<PathBuf> {
        self.data_dir().map(|d| d.join(DIR))
    }

    /// `line` kept in this visit's capture.
    pub(super) fn room_put(&mut self, line: &Line) {
        let dir = self.room_captures_dir();
        let start = || Line::Start {
            at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            bpm: self.room.code.bpm,
            meter: self.room.meter,
            instrument: Scoped::alt(&self.studio).and_then(|s| s.instrument(s.synth)),
        };
        // The file begins with its start and the timeline's regions so far.
        let mut first = vec![start()];
        first.extend(self.room.regions.all().iter().map(super::grid::Regions::line));
        self.room.capture.put(dir.as_deref(), line, || first);
        self.room.capture.last = Some(Instant::now());
    }

    /// The tempo, the signature, the metronome or the instrument changed: kept.
    pub(super) fn room_put_change(&mut self) {
        if self.room.capture.path.is_none() {
            return;
        }
        let t = f64::from(self.room.time);
        let (bpm, (num, den), on) = (self.room.code.bpm, self.room.meter, self.room.metronome);
        let id = Scoped::alt(&self.studio).and_then(|s| s.instrument(s.synth));
        for l in [Line::Tempo { t, bpm }, Line::Meter { t, num, den }, Line::Metronome { t, on }, Line::Instrument { t, id }] {
            self.room_put(&l);
        }
    }

    /// What reached the piano since the last look (see `sound::RoomLink::tap`): into the roll's
    /// timeline of this visit, and (all but a file's notes) into the capture.
    ///
    /// While a capture plays again (listening back), what is played by hand, a device or the
    /// code sounds but is set aside: not in the roll, not in the capture, and the capture playing
    /// plays on.
    pub(super) fn room_heard(&mut self) {
        let taps = self.room.link.drain();
        let mut heard_notes = false;
        for e in taps {
            // A rest reached by now begins where it did (see `rest`).
            let raw = self.room.real_at(e.at);
            self.room.settle(raw);
            let live = e.from != sound::FROM_FILE;
            // Played by hand, a device or the code: a capture loaded goes, the view comes back
            // to now.
            // The library's search hears what is played by hand or on a device.
            if live && e.kind == 0x90 && !matches!(e.from, sound::FROM_CODE | sound::FROM_CHORDS) && self.room.find.open {
                self.find_heard(e.d1, e.at);
                heard_notes = true;
            }
            if live && self.room_aside(&e) {
                // (A later "append combined at the end" would take these, with what plays
                // again under them, as a new part at the timeline's end.)
                continue;
            }
            if live && e.kind == 0x90 {
                super::trace::say(format_args!("note on {} (velocity {}) from {}", e.d1, e.d2, source(e.from)));
                if self.room.loaded.is_some() {
                    self.room_unload();
                }
                // The timeline runs again, the note where it stood.
                self.room_resume(raw);
                let t = self.room.clock_at(e.at);
                let r = &mut self.room;
                if r.replay.as_ref().is_none_or(super::FilePlay::paused) {
                    r.view = None;
                    if let Some(p) = r.replay.take() {
                        p.stop();
                    }
                    // Following now again: the timeline goes on as the metronome's switch says
                    // from this note on.
                    self.room_grid_follow(t);
                }
            } else if e.kind == 0x90 {
                // A file's note: the timeline runs again too.
                self.room_resume(raw);
            }
            let t = self.room.clock_at(e.at);
            // (Kept to a tenth of a millisecond.)
            let tk = (t * 1e4).round() / 1e4;
            let target = if self.room.loaded.is_some() { self.room.live.as_mut() } else { Some(&mut self.room.roll) };
            if let Some(roll) = target {
                match (e.kind, e.d1) {
                    (0x90, _) => roll.strike(e.d1, e.d2, t),
                    (0x80, _) => roll.off(e.d1, t),
                    (0xB0, sound::SUSTAIN) => roll.pedal.push((t, e.d2)),
                    _ => {}
                }
            }
            self.room.stir(raw, true);
            if !live {
                continue;
            }
            let src = source(e.from);
            let bar = self.room.grid_at(t).map(|c| c.position(t));
            let line = match (e.kind, e.d1) {
                (0x90, p) => Line::On { t: tk, p, v: e.d2, src, bar },
                (0x80, p) => Line::Off { t: tk, p, src },
                (0xB0, 64) => Line::Pedal { t: tk, v: e.d2, src },
                (_, c) => Line::Cc { t: tk, c, v: e.d2, src },
            };
            self.room_put(&line);
        }
        if heard_notes {
            self.find_refresh();
            // (The room's ticks take the pictures when they are made.)
            let _ = self.find_pictures();
        }
    }

    /// Whether `e` (played by hand, a device or the code) is set aside: played while a capture
    /// plays again, or the end of a note that was.
    fn room_aside(&mut self, e: &sound::Tapped) -> bool {
        let r = &mut self.room;
        let listening = r.replay.as_ref().is_some_and(|p| !p.paused());
        let key = (e.from, e.d1);
        match e.kind {
            // (A chord tried over a loop is not a note of the timeline: see `moves`.)
            0x90 if listening || (e.from == sound::FROM_CHORDS && r.loop_span().is_some()) => {
                r.aside.push(key);
                true
            }
            0x80 => match r.aside.iter().position(|k| *k == key) {
                Some(i) => {
                    r.aside.swap_remove(i);
                    true
                }
                None => false,
            },
            0xB0 => listening,
            _ => false,
        }
    }

    /// Every tick: the file's spans followed; what waits written after a quiet second.
    pub(super) fn room_capture_tick(&mut self, now: Instant) {
        self.room_follow_file();
        let c = &self.room.capture;
        if !c.waiting.is_empty() && (c.waiting.len() >= MANY || c.last.is_none_or(|l| now.saturating_duration_since(l) >= QUIET)) {
            self.room_capture_flush();
        }
    }

    /// What waits written (a failure said once in the status line).
    pub(super) fn room_capture_flush(&mut self) {
        if let Err(e) = self.room.capture.flush() {
            self.room.capture.waiting.clear();
            self.status = Some((format!("could not keep the capture: {e}"), Instant::now()));
        }
    }

    /// The visit's capture closed: its last span, its end, written; the list again.
    pub(in crate::app) fn room_capture_close(&mut self) {
        self.room.capture.seen = None;
        self.room_close_span();
        if self.room.capture.path.is_some() {
            self.room_put(&Line::End { t: f64::from(self.room.time) });
        }
        self.room_capture_flush();
        let c = &mut self.room.capture;
        (c.path, c.files, c.notes, c.last) = (None, Vec::new(), 0, None);
        self.room_capture_list();
    }

    /// The list of captures read again.
    pub(super) fn room_capture_list(&mut self) {
        self.room.capture.list = self.room_captures_dir().map_or_else(Vec::new, |d| list(&d));
    }

    /// The file playing followed: each run one way at one pace, a span.
    fn room_follow_file(&mut self) {
        let t = f64::from(self.room.time);
        let Some(f) = &self.room.file else {
            self.room_close_span();
            self.room.capture.seen = None;
            return;
        };
        let (at, paused) = (f.position(), f.paused());
        let seen = self.room.capture.seen.replace((t, at, paused));
        let Some((t0, at0, paused0)) = seen else { return };
        let moved = at - at0;
        if moved.abs() < 1e-9 || paused != paused0 {
            self.room_close_span();
            if moved.abs() < 1e-9 {
                return;
            }
        }
        let dir = moved.signum();
        if let Some(o) = &mut self.room.capture.open
            && o.dir == dir
            && o.paused == paused
        {
            (o.t, o.at) = (t, at);
            return;
        }
        self.room_close_span();
        let Some(file) = self.room_file_ref() else { return };
        self.room.capture.open = Some(Open { file, t0, from: at0, t, at, dir, paused });
    }

    /// The file playing's reference in the capture (kept at its first span).
    fn room_file_ref(&mut self) -> Option<u32> {
        let path = self.room.file_path.clone()?;
        if self.room.capture.off || self.room_captures_dir().is_none() {
            return None;
        }
        if let Some((_, id)) = self.room.capture.files.iter().find(|f| f.0 == path) {
            return Some(*id);
        }
        let bytes = std::fs::read(&path).ok()?;
        let (size, mtime) = stat(&path)?;
        let id = self.room.capture.files.len() as u32;
        self.room.capture.files.push((path.clone(), id));
        let lib = self.room.find.piece.clone();
        self.room_put(&Line::File { id, path: path.to_string_lossy().into_owned(), hash: hash(&bytes), size, mtime, lib });
        Some(id)
    }

    /// The span open kept.
    fn room_close_span(&mut self) {
        let Some(o) = self.room.capture.open.take() else { return };
        let secs = o.t - o.t0;
        if secs <= 0.0 {
            return;
        }
        let fixed = self.room.midi_fixed.then_some(f64::from(self.room.code.bpm));
        self.room_put(&Line::Span { file: o.file, t: o.t0, from: o.from, to: o.at, speed: (o.at - o.from).abs() / secs, fixed });
    }

    /// A capture chosen in the list: into the roll (again: this visit's back).
    pub(super) fn room_capture_load(&mut self, path: &Path) {
        // What was played before it goes into this visit's roll first.
        self.room_heard();
        if self.room.loaded.as_deref() == Some(&*path.to_string_lossy()) {
            self.room_unload();
            return;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.status = Some((format!("could not read the capture: {e}"), Instant::now()));
                return;
            }
        };
        let read = read(&lines(&text));
        self.room_found_switch(Some(read.fix.clone()));
        self.room_stop_file();
        self.room_stop_replay();
        self.room_scrub_quiet();
        let r = &mut self.room;
        let roll = FloatRoll { bars: read.bars, pedal: read.pedal, lo: r.roll.lo, hi: r.roll.hi };
        let live = std::mem::replace(&mut r.roll, roll);
        let regions = std::mem::replace(&mut r.regions, read.regions);
        if r.live.is_none() {
            r.live = Some(live);
            r.live_regions = Some(regions);
        }
        r.gaps = read.gaps;
        r.loaded = Some(path.to_string_lossy().into_owned());
        r.view = Some(r.roll.bars.first().map_or(0.0, |b| b.start));
        // (Shown, not playing: the click rests.)
        self.room_click_sync();
    }

    /// This visit's roll back (a capture loaded let go).
    pub(super) fn room_unload(&mut self) {
        self.room_stop_replay();
        let r = &mut self.room;
        if let Some(live) = r.live.take() {
            r.roll = live;
        }
        if let Some(regions) = r.live_regions.take() {
            r.regions = regions;
        }
        r.gaps.clear();
        let was = r.loaded.take().is_some();
        r.view = None;
        if was {
            self.room_found_switch(None);
        }
    }

    /// The capture's switch.
    pub(super) fn room_capture_switch(&mut self, on: bool) {
        if !on {
            self.room_capture_close();
        }
        self.room.capture.off = !on;
        self.room_save_prefs();
    }

    /// The captures' folder shown in the system's file browser.
    pub(super) fn room_capture_reveal(&mut self) {
        let Some(d) = self.room_captures_dir() else { return };
        let _ = std::fs::create_dir_all(&d);
        let shown = self.room.capture.list.first().map_or(d, |e| e.path.clone());
        if let Err(e) = self.export.opener.reveal(&shown) {
            self.status = Some((e, Instant::now()));
        }
    }

    /// A missing file's spans in the roll.
    pub(super) fn room_gaps(&self) -> Vec<Gap> {
        self.room.gaps.clone()
    }

    /// The capture's dot by the roll: lit while this visit is being kept.
    pub(super) fn room_capture_dot(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, text};
        let on = !self.room.capture.off && self.room_captures_dir().is_some();
        let dot = container(text(""))
            .width(7.0)
            .height(7.0)
            .style(move |_t: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(if on { crate::ui::theme::rec() } else { crate::ui::theme::text_faint() })),
                border: iced::Border { radius: 3.5.into(), ..Default::default() },
                ..Default::default()
            });
        let words = if on { "capturing: everything played here is kept (the panel's captures)" } else { "not capturing (the panel's captures)" };
        super::panel::tip(dot, words)
    }
}
