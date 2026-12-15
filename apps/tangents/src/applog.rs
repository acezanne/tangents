//! The app's log: what went wrong, for when something has to be looked into. Every line goes to
//! stderr and, once [`init`] has named the folder (the window, on the real data folder only;
//! never tests or screenshots), to `logs/tangents.log` in the data folder. The file is bounded:
//! past [`LIMIT`] it becomes `tangents.1.log` (the one before is dropped) and a new one starts,
//! so at most about two of them are kept.
//!
//! What is logged: the errors the app shows, its diagnostics, and a panic's message, place and
//! backtrace. Nothing personal beyond paths the user chose; never the phone link's address or
//! token (nothing that holds them is logged).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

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
    let secs = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, s) = (secs / 86_400, secs % 86_400);
    // Days since 1970 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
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
