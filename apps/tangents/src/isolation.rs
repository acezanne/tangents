//! The look-only instance (`--screenshot`): a second tangents beside the owner's, safe to run
//! while theirs is open. Once [`enter`] has run, nothing reaches the machine's hardware or the
//! owner's things: no audio device (a detached player and recorder), no MIDI port opened, read
//! or listed, no controller thread (gamepads, MIDI learn), no plugin scan or hosting, no phone
//! server, no system trash; and every path comes from the data folder it was given (see
//! `model::project::default_root`), never the owner's. Rendering is offscreen (see `look`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Whether this is the look-only instance.
pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// Whether devices stay shut: in tests, and in the look-only instance.
pub fn offline() -> bool {
    cfg!(test) || on()
}

/// The data folder the look-only instance uses instead of the owner's, once entered.
pub fn root() -> Option<&'static Path> {
    ROOT.get().map(PathBuf::as_path)
}

/// The data folder: the look-only instance's own (`isolated`) once it is one (`on`; none if it
/// has none: never the system's), else the system's.
pub fn resolve(isolated: Option<&Path>, on: bool, system: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    match isolated {
        Some(r) => Some(r.to_path_buf()),
        None if on => None,
        None => system(),
    }
}

/// Whether `dir` is, or is inside, or holds, the owner's data folder (`real`).
pub fn touches(dir: &Path, real: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (d, r) = (canon(dir), canon(real));
    d.starts_with(&r) || r.starts_with(&d)
}

/// Becomes the look-only instance on data folder `dir` (made if missing). Refused when `dir` is
/// the owner's data folder (the system's or a portable one), inside it, or holds it.
pub fn enter(dir: &Path) -> Result<(), String> {
    let owners = [crate::model::project::system_root(), crate::portable::root().map(Path::to_path_buf)];
    if owners.iter().flatten().any(|r| touches(dir, r)) {
        return Err(format!("{} is the tangents data folder (or holds it): the look-only instance needs a folder of its own", dir.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if ROOT.set(dir.clone()).is_err() && ROOT.get() != Some(&dir) {
        return Err("the look-only instance is on another data folder already".into());
    }
    ON.store(true, Ordering::Release);
    Ok(())
}

/// The command line on the owner's own data folder (`tangents … --real`): isolated as the
/// look-only instance is (no devices, plugins or servers), but on the owner's folder. Returns it.
pub fn enter_owner() -> Result<PathBuf, String> {
    let real = crate::model::project::owner_root().ok_or("this system has no tangents data folder")?;
    std::fs::create_dir_all(&real).map_err(|e| format!("{}: {e}", real.display()))?;
    let real = std::fs::canonicalize(&real).map_err(|e| format!("{}: {e}", real.display()))?;
    if ROOT.set(real.clone()).is_err() && ROOT.get() != Some(&real) {
        return Err("isolated on another data folder already".into());
    }
    ON.store(true, Ordering::Release);
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_only_instance_never_takes_the_owners_folder() {
        let real = crate::tempdir::TempDir::new("tangents-owner");
        let inside = real.join("projects");
        std::fs::create_dir_all(&inside).unwrap();
        assert!(touches(&real, &real) && touches(&inside, &real), "the folder or inside it");
        assert!(touches(real.parent().unwrap(), &real), "a folder holding it");
        let other = crate::tempdir::TempDir::new("tangents-look-test");
        assert!(!touches(&other, &real));
        // Its own folder wins; once isolated without one there is none, never the system's.
        let system = || Some(real.to_path_buf());
        assert_eq!(resolve(Some(&other), true, system), Some(other.to_path_buf()));
        assert_eq!(resolve(None, true, system), None);
        assert_eq!(resolve(None, false, system), Some(real.to_path_buf()));
        // The owner's own folder is refused before anything is made or read there.
        if let Some(owner) = crate::model::project::system_root() {
            assert!(enter(&owner).is_err() && enter(&owner.join("projects")).is_err());
            assert!(!on() && root().is_none());
        }
    }

    /// Every path the app writes or reads comes from the data folder it was given: projects,
    /// sessions, the history, the preferences, the last project, the kits, the spaces, the log.
    #[test]
    fn every_path_comes_from_the_data_folder() {
        let dir = crate::tempdir::TempDir::new("tangents-paths");
        let root = dir.to_path_buf();
        let store = crate::model::project::Store::new(root.clone());
        let (studio, projects, _) = crate::app::Projects::boot(Some(store.clone()));
        let a = crate::app::Tangents::with(studio, projects);
        let id = a.projects.meta.id.clone();
        let paths = [
            store.dir(&id),
            store.session_path(&id),
            store.data().to_path_buf(),
            crate::kits::Store::new(store.data()).dir("k"),
            store.data().join(crate::spaces::SPACES_DIR),
            crate::applog::folder(store.data()),
            a.takes_dir(),
        ];
        for p in &paths {
            assert!(p.starts_with(&root), "{} is outside {}", p.display(), root.display());
        }
        // The preferences are read and written there.
        store.write_prefs(&store.prefs()).unwrap();
        assert!(std::fs::read_dir(&root).unwrap().count() > 0);
        drop(a);
        drop(dir);
    }
}
