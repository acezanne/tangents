//! The open-project lock: while the app has a project open, a small file in its folder says
//! which process holds it (its pid and when it started). The command line (`cli`) refuses to
//! write to a project that a running tangents holds. A lock left by a process that is gone (a
//! crash) is stale and ignored. The app takes the lock when a project opens and lets it go when
//! another opens, or when it quits.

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

/// A lock this process holds: its file goes when it is dropped (if it is still this process's).
#[derive(Debug)]
pub struct Held {
    path: PathBuf,
}

impl Held {
    /// The project folder it locks.
    pub fn dir(&self) -> Option<&Path> {
        self.path.parent()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if read(&self.path).is_some_and(|h| h.pid == std::process::id()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// When this process started (unix seconds), noted the first time it is asked.
fn started() -> i64 {
    static AT: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *AT.get_or_init(crate::model::project::now)
}

fn read(path: &Path) -> Option<Holder> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Locks project folder `dir` for this process (replacing a lock already there).
pub fn take(dir: &Path) -> Result<Held, String> {
    let path = dir.join(LOCK_FILE);
    let me = Holder { pid: std::process::id(), started: started() };
    let text = serde_json::to_string(&me).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Held { path })
}

/// The live process holding project folder `dir`, if any (another than this one). A lock whose
/// process is gone, or that cannot be read, is stale: none.
pub fn holder(dir: &Path) -> Option<Holder> {
    holder_with(dir, alive)
}

/// [`holder`] with the liveness check given (tests).
pub fn holder_with(dir: &Path, alive: impl Fn(u32) -> bool) -> Option<Holder> {
    let h = read(&dir.join(LOCK_FILE))?;
    (h.pid != std::process::id() && alive(h.pid)).then_some(h)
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
}
