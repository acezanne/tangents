//! What a copy in progress tells and is told (see `setup::run`): how much there is and how much
//! is done ([`Meter`]), whether to stop ([`Watch`]), what the drive is ([`Fs`]) and how long it
//! will roughly take; what an earlier copy left half made ([`stale_partials`]); and the system's
//! copy tool run so that it never outlives the app ([`by_tool`]).

use super::CANCELLED;
use std::cell::{Cell, RefCell};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Nothing written for this long: stalled (said, not a failure).
pub const STALL: Duration = Duration::from_secs(30);
/// The speed is judged after this long.
const JUDGE: Duration = Duration::from_secs(5);
/// Slower than this is a slow drive, bytes a second.
const SLOW: f64 = 5e6;
/// A cheap stick, roughly: this long to make a file, and this many bytes a second.
const PER_FILE: f64 = 0.3;
const PER_SEC: f64 = 10e6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
}

impl Size {
    pub fn plus(self, o: Size) -> Size {
        Size { bytes: self.bytes + o.bytes, files: self.files + o.files }
    }

    fn at_most(self, o: Size) -> Size {
        Size { bytes: self.bytes.min(o.bytes), files: self.files.min(o.files) }
    }

    /// Seconds a cheap stick takes for it (many small files cost more than their bytes say).
    pub fn cost(self) -> f64 {
        self.files as f64 * PER_FILE + self.bytes as f64 / PER_SEC
    }
}

/// "under a minute", "about 11 minutes".
pub fn about(secs: f64) -> String {
    match (secs / 60.0).round() as u64 {
        _ if secs < 50.0 => "under a minute".into(),
        0 | 1 => "about a minute".into(),
        m if m < 90 => format!("about {m} minutes"),
        m => format!("about {} hours", (m as f64 / 60.0).round()),
    }
}

/// How far a copy is, on the clock given.
#[derive(Clone, Debug)]
pub struct Meter {
    pub total: Size,
    pub done: Size,
    started: Instant,
    moved: Instant,
    /// The step under way writes bytes (one that does not cannot stall).
    writing: bool,
}

impl Meter {
    pub fn new(total: Size, now: Instant) -> Meter {
        Meter { total, done: Size::default(), started: now, moved: now, writing: false }
    }

    pub fn step(&mut self, writing: bool, now: Instant) {
        self.writing = writing;
        self.moved = now;
    }

    pub fn at(&mut self, done: Size, now: Instant) {
        if done != self.done {
            self.done = done.at_most(self.total);
            self.moved = now;
        }
    }

    /// "Keep waiting": the wait counts from now again.
    pub fn wait_on(&mut self, now: Instant) {
        self.moved = now;
    }

    /// Done, 0 … 1, by bytes.
    pub fn fraction(&self) -> f32 {
        if self.total.bytes == 0 { 0.0 } else { (self.done.bytes as f64 / self.total.bytes as f64).clamp(0.0, 1.0) as f32 }
    }

    /// Seconds without a byte, once that is a stall.
    pub fn stalled(&self, now: Instant) -> Option<u64> {
        let still = now.saturating_duration_since(self.moved);
        (self.writing && still >= STALL).then_some(still.as_secs())
    }

    /// Seconds left, when the drive has shown itself slow and there is a minute or more to go.
    pub fn slow(&self, now: Instant) -> Option<f64> {
        let gone = now.saturating_duration_since(self.started);
        let secs = gone.as_secs_f64();
        if gone < JUDGE || self.done.cost() <= 0.0 || self.done.bytes as f64 / secs >= SLOW {
            return None;
        }
        let left = secs * (self.total.cost() - self.done.cost()).max(0.0) / self.done.cost();
        (left >= 60.0).then_some(left)
    }
}

/// What a run says as it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// All there is to copy.
    Total(Size),
    /// The step under way, and whether it writes bytes.
    Step(&'static str, bool),
    /// Copied so far.
    Done(Size),
}

/// A run's way out and in: what it says, whether to stop, and what tests give their own of.
pub struct Watch<'a> {
    pub tell: &'a dyn Fn(Told),
    pub stop: &'a AtomicBool,
    /// Whether a process is a live tangents.
    pub alive: &'a dyn Fn(u32) -> bool,
    /// The system's copy tool.
    pub tool: PathBuf,
    /// Copied by the steps before this one.
    pub(super) before: Cell<Size>,
    pub(super) step: Cell<&'static str>,
    /// Half-made copies that could not be removed.
    pub(super) left: RefCell<Vec<PathBuf>>,
}

impl<'a> Watch<'a> {
    pub fn new(tell: &'a dyn Fn(Told), stop: &'a AtomicBool) -> Watch<'a> {
        Watch {
            tell,
            stop,
            alive: &crate::lock::alive,
            tool: "ditto".into(),
            before: Cell::default(),
            step: Cell::new("starting"),
            left: RefCell::default(),
        }
    }

    pub(super) fn step(&self, words: &'static str, writing: bool) {
        self.step.set(words);
        (self.tell)(Told::Step(words, writing));
    }

    /// `so_far` of the step under way.
    pub(super) fn at(&self, so_far: Size) {
        (self.tell)(Told::Done(self.before.get().plus(so_far)));
    }

    /// A step's copy is all there.
    pub(super) fn copied(&self, all: Size) {
        self.at(all);
        self.before.set(self.before.get().plus(all));
    }

    pub(super) fn go_on(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) { Err(CANCELLED.into()) } else { Ok(()) }
    }
}

// ---- the drive ----------------------------------------------------------------------------

/// A drive's format, as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fs {
    Fat32,
    ExFat,
    Other,
}

/// The largest file a fat32 drive holds.
pub const FAT32_MAX: u64 = u32::MAX as u64;

impl Fs {
    pub fn named(kind: &str) -> Fs {
        match kind.to_lowercase().as_str() {
            "msdos" | "vfat" | "fat32" | "fat" | "fat16" => Fs::Fat32,
            "exfat" => Fs::ExFat,
            _ => Fs::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Fs::Fat32 => "fat32",
            Fs::ExFat => "exfat",
            Fs::Other => "other",
        }
    }
}

/// The format of the mount holding `at`, from `mount`'s lines (macOS) or `/proc/mounts` (Linux).
pub fn fs_in_mounts(text: &str, at: &Path) -> Option<Fs> {
    let line = |l: &str| -> Option<(PathBuf, Fs)> {
        if let Some((head, tail)) = l.rsplit_once(" (") {
            let (_, on) = head.split_once(" on ")?;
            return Some((on.into(), Fs::named(tail.split([',', ')']).next()?)));
        }
        let mut f = l.split_whitespace().skip(1);
        let on = f.next()?.replace("\\040", " ");
        Some((on.into(), Fs::named(f.next()?)))
    };
    text.lines().filter_map(line).filter(|(on, _)| at.starts_with(on)).max_by_key(|(on, _)| on.components().count()).map(|m| m.1)
}

/// The format of the drive holding `at` (none: not known).
pub(super) fn fs_of(at: &Path) -> Option<Fs> {
    let at = super::nearest(at)?;
    if cfg!(windows) {
        let drive = at.to_string_lossy().chars().next()?;
        let cmd = format!("(Get-Volume -DriveLetter {drive}).FileSystem");
        let out = Command::new("powershell").args(["-NoProfile", "-Command", &cmd]).output().ok()?;
        return Some(Fs::named(String::from_utf8_lossy(&out.stdout).trim()));
    }
    let at = std::fs::canonicalize(&at).unwrap_or(at);
    let text = std::fs::read_to_string("/proc/mounts")
        .ok()
        .or_else(|| Command::new("mount").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()))?;
    fs_in_mounts(&text, &at)
}

// ---- half-made copies -----------------------------------------------------------------------

const PARTIAL: &str = ".tangents-partial-";

/// The temporary name process `pid` makes `name` under.
pub(super) fn partial_name(name: &str, pid: u32) -> String {
    format!(".{name}{PARTIAL}{pid}")
}

/// The process a temporary name is of (none: not one of ours).
pub(super) fn partial_pid(name: &str) -> Option<u32> {
    let (what, pid) = name.strip_prefix('.')?.rsplit_once(PARTIAL)?;
    (!what.is_empty() && pid.chars().all(|c| c.is_ascii_digit())).then(|| pid.parse().ok()).flatten()
}

/// The half-made copies in folder `dir` whose process is no live tangents (this one's own are
/// left from a run before: only one is under way at a time).
pub(super) fn stale_partials(dir: &Path, alive: &dyn Fn(u32) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let stale = |n: &str| partial_pid(n).is_some_and(|pid| pid == std::process::id() || !alive(pid));
    entries.flatten().filter(|e| stale(&e.file_name().to_string_lossy())).map(|e| e.path()).collect()
}

/// Removes a half-made copy (only ever one named so); whether it is gone.
pub(super) fn clear_partial(tmp: &Path) -> bool {
    if !tmp.file_name().is_some_and(|n| partial_pid(&n.to_string_lossy()).is_some()) {
        return false;
    }
    // (Something may still be writing into it for a moment: tried again.)
    for _ in 0..3 {
        if std::fs::symlink_metadata(tmp).is_err() {
            return true;
        }
        let _ = std::fs::remove_dir_all(tmp).or_else(|_| std::fs::remove_file(tmp));
    }
    std::fs::symlink_metadata(tmp).is_err()
}

// ---- the system's copy tool -------------------------------------------------------------------

/// Runs the tool ($1) from $2 to $3 while its input stays open. The app holds the other end:
/// closed (a cancel, or the app gone, however it went) the tool is stopped and what it made
/// removed, so nothing goes on without the app.
const TOOL_SCRIPT: &str = r#"exec 3<&0
"$1" "$2" "$3" 3<&- &
p=$!
(cat <&3 >/dev/null; kill $p) 2>/dev/null &
w=$!
wait $p
r=$?
if [ $r -gt 128 ]; then rm -rf "$3"; fi
kill $w 2>/dev/null
exit $r"#;

/// Copies `from` (holding `all`) to `to` with the system's copy tool, exactly: links,
/// permissions, extended attributes. How far it is is read off what is there.
pub(super) fn by_tool(from: &Path, to: &Path, all: Size, w: &Watch) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: the system copy tool could not be started: {e}", from.display());
    let mut child = Command::new("/bin/sh")
        .args(["-c", TOOL_SCRIPT, "sh"])
        .args([w.tool.as_path(), from, to])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let mut hold = child.stdin.take();
    let said = child.stderr.take().map(|mut e| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = e.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        })
    });
    let mut look = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.success(),
            Ok(None) => {}
            Err(_) => break false,
        }
        if w.go_on().is_err() {
            hold = None;
        } else if Instant::now() >= look {
            let t = Instant::now();
            w.at(super::measure(to, super::How::Bundle).size.at_most(all));
            // Looking takes a tenth of the time at the most.
            look = Instant::now() + (t.elapsed() * 10).max(Duration::from_millis(400));
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    drop(hold);
    let said = said.and_then(|t| t.join().ok()).unwrap_or_default();
    w.go_on()?;
    if status {
        return Ok(());
    }
    let why = said.lines().rev().find(|l| l.contains('/')).or_else(|| said.lines().last()).unwrap_or("the system copy tool stopped");
    let why = why.strip_prefix("ditto: ").unwrap_or(why).replace(&to.display().to_string(), &from.display().to_string());
    Err(if why.contains('/') { why } else { format!("{}: {why}", from.display()) })
}
