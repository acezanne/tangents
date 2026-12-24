//! The app's log: what went wrong, for when something has to be looked into. Every line goes to
//! stderr and, once [`init`] has named the folder (the window, on the real data folder only;
//! never tests or screenshots), to `logs/tangents.log` in the data folder. The file is bounded:
//! past [`LIMIT`] it becomes `tangents.1.log` (the one before is dropped) and a new one starts,
//! so at most about two of them are kept.
//!
//! What is logged: the errors the app shows, its diagnostics, the engine's and the libraries'
//! `log` records (see [`install_logger`]), and a panic's message, place and backtrace. Nothing personal beyond paths the user chose; never the phone link's address or
//! token (nothing that holds them is logged).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, OnceLock, PoisonError};

/// A log file's size before it is turned over.
pub const LIMIT: u64 = 1024 * 1024;

/// The log folder, once named.
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The log folder under the data folder `root`.
pub fn folder(root: &Path) -> PathBuf {
    root.join("logs")
}

/// Logs to files in `dir` from now on (made when first written to).
pub fn init(dir: PathBuf) {
    *DIR.lock().unwrap_or_else(PoisonError::into_inner) = Some(dir);
}

/// The log folder, if one was named.
pub fn dir() -> Option<PathBuf> {
    DIR.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// One entry: to stderr, and to the file when there is one.
pub fn line(msg: &str) {
    // Not `eprintln!`, which panics if the write fails: a Windows release build has no console,
    // and stderr may be gone or a closed pipe. The file is what counts there.
    let _ = writeln!(std::io::stderr(), "tangents: {msg}");
    let dir = DIR.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(d) = dir.as_ref() {
        let _ = append(d, &format!("{} {msg}\n", stamp(std::time::SystemTime::now())));
    }
}

/// Appends `text` to the log in `dir`, turning it over past [`LIMIT`].
pub fn append(dir: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("tangents.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() + text.len() as u64 > LIMIT) {
        std::fs::rename(&path, dir.join("tangents.1.log"))?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
    f.write_all(text.as_bytes())
}

/// A panic is logged (message, place, thread, backtrace) before the usual report.
pub fn install_panic_hook() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".into());
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let trace = std::backtrace::Backtrace::force_capture();
        // To the file only (the usual report says it on stderr). Not waiting for the folder's
        // lock: a panic while a line is written must not hang here.
        let d = match DIR.try_lock() {
            Ok(g) => g.clone(),
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().clone(),
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        if let Some(d) = d {
            let _ = append(&d, &format!("{} panic in thread '{thread}' at {place}: {msg}\n{trace}\n", stamp(std::time::SystemTime::now())));
        }
        before(info);
    }));
}

/// "2026-12-10 14:03:07Z": the time in UTC.
pub fn stamp(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t).format("%Y-%m-%d %H:%M:%SZ").to_string()
}

/// The `log` records of the engine and the libraries, into this log. Ours (the `soundcraft`,
/// `craft` and `tangents` crates) from `info` up, the others' errors only (a graphics layer's
/// warnings would fill the file).
///
/// A record made on the audio thread is never written there: its words are handed to
/// [`drain`] when they are a plain literal (no allocation, no lock held for long), and only
/// counted otherwise.
struct Backend;

static BACKEND: Backend = Backend;
/// How many lines made on the audio thread wait at most; more are counted as missed.
const HELD: usize = 64;
static HOLD: OnceLock<(SyncSender<Held>, Mutex<Receiver<Held>>)> = OnceLock::new();
static MISSED: AtomicU32 = AtomicU32::new(0);

/// A line made on the audio thread.
type Held = (log::Level, &'static str);

fn hold() -> &'static (SyncSender<Held>, Mutex<Receiver<Held>>) {
    HOLD.get_or_init(|| {
        let (tx, rx) = sync_channel(HELD);
        (tx, Mutex::new(rx))
    })
}

fn ours(target: &str) -> bool {
    ["soundcraft", "craft", "tangents"].iter().any(|p| target.starts_with(p))
}

/// Whether a record at `level` from `target` is kept.
fn kept(level: log::Level, target: &str) -> bool {
    level <= if ours(target) { log::Level::Info } else { log::Level::Error }
}

/// The line for a record, or `None` when it is not kept or was made on the audio thread (then
/// it is held for [`drain`], or counted).
fn entry(record: &log::Record<'_>) -> Option<String> {
    if !kept(record.level(), record.target()) {
        return None;
    }
    if soundcraft_mix::on_audio_thread() {
        let held = record.args().as_str().is_some_and(|words| hold().0.try_send((record.level(), words)).is_ok());
        if !held {
            MISSED.fetch_add(1, Ordering::Relaxed);
        }
        return None;
    }
    Some(format!("{} [{}] {}", record.level().as_str().to_lowercase(), record.target(), record.args()))
}

impl log::Log for Backend {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        kept(metadata.level(), metadata.target())
    }

    fn log(&self, record: &log::Record<'_>) {
        if let Some(text) = entry(record) {
            line(&text);
        }
    }

    fn flush(&self) {}
}

/// The lines the audio thread made since the last call, oldest first, and a last one saying how
/// many more it made that could not be kept. For a thread that may write (the window's tick).
pub fn drain() -> Vec<String> {
    let Some((_, rx)) = HOLD.get() else { return Vec::new() };
    let rx = rx.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out: Vec<String> = rx.try_iter().map(|(level, words)| format!("{} [audio thread] {words}", level.as_str().to_lowercase())).collect();
    let missed = MISSED.swap(0, Ordering::Relaxed);
    if missed > 0 {
        out.push(format!("warn [audio thread] {missed} more lines were made there and not kept"));
    }
    out
}

/// [`drain`], written to the log.
pub fn write_held() {
    for text in drain() {
        line(&text);
    }
}

/// From now on `log` records go to this log (once; a logger already set stays).
pub fn install_logger() {
    hold();
    if log::set_logger(&BACKEND).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn stamps_are_utc_dates() {
        assert_eq!(stamp(UNIX_EPOCH), "1970-01-01 00:00:00Z");
        assert_eq!(stamp(UNIX_EPOCH + Duration::from_secs(951_782_400 + 3661)), "2000-02-29 01:01:01Z");
        assert_eq!(stamp(UNIX_EPOCH + Duration::from_secs(1_796_860_800)), "2026-12-10 00:00:00Z");
    }

    fn record(level: log::Level, target: &str, args: std::fmt::Arguments<'_>) -> Option<String> {
        entry(&log::Record::builder().level(level).target(target).args(args).build())
    }

    /// Our crates' lines are kept from `info` up, a library's only when it is an error.
    #[test]
    fn our_records_are_kept_and_a_librarys_chatter_is_not() {
        let ours = record(log::Level::Info, "soundcraft_playback", format_args!("audio device: x")).unwrap();
        assert!(ours.contains("soundcraft_playback") && ours.contains("audio device: x"));
        assert!(record(log::Level::Debug, "soundcraft_playback", format_args!("x")).is_none());
        assert!(record(log::Level::Warn, "wgpu_hal", format_args!("x")).is_none());
        assert!(record(log::Level::Error, "wgpu_hal", format_args!("x")).is_some());
    }

    /// The audio thread writes nothing itself: its lines come out of `drain`, and the ones
    /// that could not be held are counted.
    #[test]
    fn a_record_from_the_audio_thread_is_written_by_another_thread() {
        let made = std::thread::spawn(|| {
            soundcraft_mix::mark_audio_thread();
            let literal = record(log::Level::Warn, "soundcraft_dsp", format_args!("applog test: event queue full"));
            let n = 7;
            let formatted = record(log::Level::Warn, "soundcraft_dsp", format_args!("applog test: {n} events"));
            (literal, formatted)
        })
        .join()
        .unwrap();
        assert_eq!(made, (None, None), "nothing is written on the audio thread");
        let lines = drain();
        assert!(lines.iter().any(|l| l.contains("applog test: event queue full")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("not kept")), "the formatted one is counted: {lines:?}");
        assert!(!lines.iter().any(|l| l.contains("7 events")));
    }

    /// The log turns over past its limit: two files at most, the newest lines in the first.
    #[test]
    fn the_log_stays_bounded() {
        let tmp = crate::tempdir::TempDir::new("tangents-log");
        let dir = tmp.join("logs");
        let line = "x".repeat(1000) + "\n";
        for _ in 0..2500 {
            append(&dir, &line).unwrap();
        }
        append(&dir, "last\n").unwrap();
        let size = |n: &str| std::fs::metadata(dir.join(n)).map_or(0, |m| m.len());
        assert!(size("tangents.log") <= LIMIT && size("tangents.1.log") <= LIMIT);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert!(std::fs::read_to_string(dir.join("tangents.log")).unwrap().ends_with("last\n"));
    }
}
