//! The open-project lock: one writer a project. While the app has a project open, and while the
//! command line (`cli`) writes to one, the process holds the system's advisory lock on a small
//! file in the project's folder; the file also says which process that is (its pid and when it
//! started). A second tangents is refused the project: the app does not open it, the command
//! line does not write to it. The system lets the lock go when its process ends, however it
//! ends, so a crash leaves nothing behind that holds.
//!
//! Where the folder's file system has no locks (some network shares), and for a project a
//! tangents from before the lock has open, the file's text alone decides: its process holds
//! the project while it runs and is a tangents.

use std::path::{Path, PathBuf};

/// The lock's file name in a project folder (never copied with the project).
pub const LOCK_FILE: &str = "tangents.lock";

/// What a lock file says.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Holder {
    pub pid: u32,
    /// When the holding process started (unix seconds).
    pub started: i64,
}

/// A lock this process holds: its file goes when it is dropped, and the system's lock with it.
#[derive(Debug)]
pub struct Held {
    path: PathBuf,
    /// The open file whose lock this process holds (none: the file system has no locks).
    file: Option<std::fs::File>,
}

impl Held {
    /// The project folder it locks.
    pub fn dir(&self) -> Option<&Path> {
        self.path.parent()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        here().retain(|p| p != &self.path);
        // The file goes before the lock does (the lock ends as `file` is dropped), so nobody
        // finds a file to lock that is about to go; `take` checks for the other order.
        if self.file.is_some() || read(&self.path).is_some_and(|h| h.pid == std::process::id()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// The lock files this process holds. Its own lock never holds a project against itself, and on
/// a system where a locked file cannot be read, this is how it knows the lock is its own.
fn here() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    static HELD: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// When this process started (unix seconds), noted the first time it is asked.
fn started() -> i64 {
    static AT: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *AT.get_or_init(crate::model::project::now)
}

fn read(path: &Path) -> Option<Holder> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// A holder nothing is known about (its lock file cannot be read while it is locked).
const SOMEONE: Holder = Holder { pid: 0, started: 0 };

/// "open in another tangents (pid 12)", for a refusal.
pub fn held_text(h: &Holder) -> String {
    if h.pid == 0 { "open in another tangents".into() } else { format!("open in another tangents (pid {})", h.pid) }
}

/// Whether the file `file` was opened from is still the one at `path` (it is not when its
/// holder let go, and removed it, between the opening and the locking).
fn still_there(file: &std::fs::File, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |m: std::io::Result<std::fs::Metadata>| m.ok().map(|m| (m.dev(), m.ino()));
        id(file.metadata()).is_some_and(|a| id(std::fs::metadata(path)) == Some(a))
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        path.exists()
    }
}

/// Locks project folder `dir` for this process. Refused, with who holds it, while another
/// tangents does; a lock left by a process that is gone is replaced.
pub fn take(dir: &Path) -> Result<Held, String> {
    use std::io::Write;
    let path = dir.join(LOCK_FILE);
    if let Some(h) = holder(dir) {
        return Err(held_text(&h));
    }
    let me = Holder { pid: std::process::id(), started: started() };
    let text = serde_json::to_string(&me).map_err(|e| e.to_string())?;
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    // Tried again when the file went between the opening and the locking (its holder let go).
    for _ in 0..8 {
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).map_err(said)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(held_text(&read(&path).unwrap_or(SOMEONE))),
            // No locks on this file system: the file's text alone says who holds the project.
            Err(std::fs::TryLockError::Error(_)) => {
                drop(file);
                std::fs::write(&path, &text).map_err(said)?;
                here().push(path.clone());
                return Ok(Held { path, file: None });
            }
        }
        if !still_there(&file, &path) {
            continue;
        }
        file.set_len(0).and_then(|()| file.write_all(text.as_bytes())).and_then(|()| file.flush()).map_err(said)?;
        here().push(path.clone());
        return Ok(Held { path, file: Some(file) });
    }
    Err(format!("{}: could not be locked", path.display()))
}

/// Whether another open file holds the system's lock on `path` (none: the file system cannot
/// say). A file that is not there is locked by nobody.
fn locked(path: &Path) -> Option<bool> {
    let Ok(file) = std::fs::File::open(path) else { return Some(false) };
    match file.try_lock_shared() {
        Ok(()) => Some(false),
        Err(std::fs::TryLockError::WouldBlock) => Some(true),
        Err(std::fs::TryLockError::Error(_)) => None,
    }
}

/// The live process holding project folder `dir`, if any (another than this one). A lock whose
/// process is gone, or that cannot be read and is not locked, is stale: none.
pub fn holder(dir: &Path) -> Option<Holder> {
    holder_with(dir, alive)
}

/// [`holder`] with the liveness check given (tests): it is asked only when the system's lock
/// does not already say the project is held.
pub fn holder_with(dir: &Path, alive: impl Fn(u32) -> bool) -> Option<Holder> {
    let path = dir.join(LOCK_FILE);
    if here().contains(&path) {
        return None;
    }
    holder_of(&path, alive)
}

/// [`holder_with`], this process's own locks counting like any other's.
fn holder_of(path: &Path, alive: impl Fn(u32) -> bool) -> Option<Holder> {
    let said = read(path);
    if locked(path) == Some(true) {
        return Some(said.unwrap_or(SOMEONE));
    }
    said.filter(|h| h.pid != std::process::id() && alive(h.pid))
}

/// Whether process `pid` runs and is a tangents (a pid used again by another program is not).
pub fn alive(pid: u32) -> bool {
    let out = if cfg!(windows) {
        std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output()
    } else {
        std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "comm="]).output()
    };
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_lowercase().contains("tangents"),
        // Cannot tell: the lock stands (refusing is the safe side).
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_names_its_process_and_goes_when_dropped() {
        let dir = crate::tempdir::TempDir::new("tangents-lock");
        let held = take(&dir).unwrap();
        assert_eq!(held.dir(), Some(dir.to_path_buf().as_path()));
        let h = read(&dir.join(LOCK_FILE)).unwrap();
        assert_eq!(h.pid, std::process::id());
        assert!(holder(&dir).is_none(), "this process's own lock does not hold it");
        drop(held);
        assert!(!dir.join(LOCK_FILE).exists());
    }

    #[test]
    fn another_live_process_holds_a_dead_one_does_not() {
        let dir = crate::tempdir::TempDir::new("tangents-lock2");
        let other = Holder { pid: std::process::id() + 1, started: 1 };
        std::fs::write(dir.join(LOCK_FILE), serde_json::to_string(&other).unwrap()).unwrap();
        assert_eq!(holder_with(&dir, |_| true), Some(other.clone()));
        assert_eq!(holder_with(&dir, |_| false), None, "stale");
        // A real pid that is surely not a tangents (this test binary is "tangents-<hash>", so
        // take pid 1: launchd or init).
        assert!(!alive(1) || cfg!(windows));
        std::fs::write(dir.join(LOCK_FILE), "not json").unwrap();
        assert_eq!(holder_with(&dir, |_| true), None, "unreadable: stale");
    }

    /// The system's lock decides: a project one tangents holds is refused to a second, whatever
    /// the file says and whether or not the holder can be found by name; once it lets go, or is
    /// gone without having cleaned up, the project can be taken.
    #[test]
    fn a_held_project_is_refused_to_a_second_opener_until_it_is_let_go() {
        let dir = crate::tempdir::TempDir::new("tangents-lock3");
        let path = dir.join(LOCK_FILE);
        let held = take(&dir).unwrap();
        assert!(holder_of(&path, |_| false).is_some(), "held, though no such process is found");
        assert!(take(&dir).is_err(), "a second opener is refused");
        assert!(path.is_file(), "and the refusal leaves the lock alone");
        drop(held);
        assert_eq!(holder_of(&path, |_| true), None);
        // A crash: the file is left, saying a process that is gone; nothing holds its lock.
        let gone = Holder { pid: std::process::id() + 1, started: 1 };
        std::fs::write(&path, serde_json::to_string(&gone).unwrap()).unwrap();
        assert_eq!(holder_of(&path, |_| false), None);
        // A lock the file says is this process's, held by nobody: stale too.
        std::fs::write(&path, serde_json::to_string(&Holder { pid: std::process::id(), started: 1 }).unwrap()).unwrap();
        let again = take(&dir).unwrap();
        assert_eq!(read(&path).map(|h| h.pid), Some(std::process::id()));
        drop(again);
        assert!(!path.exists());
    }
}
