//! Audio files copied into the project: a dropped (or chosen) file is copied into the project's
//! `Audio Files` folder, where recordings and saved audio go too, and its track plays the copy,
//! so moving or deleting the original never breaks the project.
//!
//! - **Once per content.** A file whose bytes are already in the folder is not copied again:
//!   the copy there is used (same length first, then the same SHA-256).
//! - **All or nothing.** The copy is written under a temporary name in the folder and renamed
//!   when complete, so the folder never holds half a file.
//! - **The original is only read.** Nothing here writes, moves or removes it; only a fresh copy
//!   nobody took (a dialog cancelled) is removed again ([`discard`]).

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The project's audio folder (the engine writes saved audio there too).
pub const FOLDER: &str = "Audio Files";

/// A file copied in: the copy (or the one already there), and whether it was made just now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub path: PathBuf,
    pub fresh: bool,
}

/// Whether `path` is in project folder `project`'s audio folder.
pub fn inside(path: &Path, project: &Path) -> bool {
    path.starts_with(project.join(FOLDER))
}

/// Copies `src` into `project`'s audio folder (see the module text): the copy's path.
pub fn copy_in(src: &Path, project: &Path) -> Result<Copied, String> {
    let dir = project.join(FOLDER);
    if inside(src, project) {
        return Ok(Copied { path: src.to_path_buf(), fresh: false });
    }
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let meta = std::fs::metadata(src).map_err(|e| err(src, e))?;
    if !meta.is_file() {
        return Err(format!("{}: not a file", src.display()));
    }
    if let Some(same) = already(src, meta.len(), &dir)? {
        return Ok(Copied { path: same, fresh: false });
    }
    std::fs::create_dir_all(&dir).map_err(|e| err(&dir, e))?;
    let name = src.file_name().and_then(|n| n.to_str()).filter(|n| !n.starts_with('.')).unwrap_or("audio.wav");
    let to = free_name(&dir, name);
    let tmp = dir.join(format!(".{name}.part-{}", std::process::id()));
    let copied = std::fs::copy(src, &tmp)
        .map_err(|e| err(&tmp, e))
        .and_then(|n| if n == meta.len() { Ok(()) } else { Err(format!("{}: copied {n} of {} bytes", src.display(), meta.len())) });
    let done = copied.and_then(|()| std::fs::rename(&tmp, &to).map_err(|e| err(&to, e)));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(Copied { path: to, fresh: true })
}

/// Removes a copy made just now that nothing took (only a fresh one, only in the folder).
pub fn discard(c: &Copied) {
    let in_folder = c.path.parent().and_then(Path::file_name).is_some_and(|n| n == FOLDER);
    if c.fresh && in_folder {
        let _ = std::fs::remove_file(&c.path);
    }
}

/// A file in `dir` with `src`'s bytes (`len` long), if there is one.
fn already(src: &Path, len: u64, dir: &Path) -> Result<Option<PathBuf>, String> {
    let Ok(list) = std::fs::read_dir(dir) else { return Ok(None) };
    let mut mine = None;
    for e in list.flatten() {
        let p = e.path();
        let hidden = p.file_name().and_then(|n| n.to_str()).is_none_or(|n| n.starts_with('.'));
        if hidden || !e.metadata().is_ok_and(|m| m.is_file() && m.len() == len) {
            continue;
        }
        let ours = match mine {
            Some(h) => h,
            None => *mine.insert(digest(src)?),
        };
        if digest(&p).is_ok_and(|h| h == ours) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// `name` in `dir`, or `stem 2.ext`, `stem 3.ext`, … the first not there.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
    let ext = p.extension().and_then(|s| s.to_str()).map_or_else(String::new, |e| format!(".{e}"));
    let mut k = 1;
    loop {
        let candidate = if k == 1 { dir.join(name) } else { dir.join(format!("{stem} {k}{ext}")) };
        if !candidate.exists() || k > 100_000 {
            return candidate;
        }
        k += 1;
    }
}

/// The SHA-256 of the file at `p`.
fn digest(p: &Path) -> Result<[u8; 32], String> {
    let mut f = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", p.display()))?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n).unwrap_or(&[]));
    }
    Ok(h.finalize().into())
}

/// Whether dropped audio is copied in: on unless the setting turns it off; always on a portable
/// data folder (the project must travel with it).
pub fn copying(off: bool, portable: bool) -> bool {
    portable || !off
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::TempDir;

    #[test]
    fn a_copy_is_made_once_per_content_and_the_original_is_left_alone() {
        let outside = TempDir::new("tangents-files-out");
        let project = TempDir::new("tangents-files-project");
        std::fs::create_dir_all(&*outside).unwrap();
        let a = outside.join("loop.wav");
        std::fs::write(&a, b"RIFF one").unwrap();
        let first = copy_in(&a, &project).unwrap();
        assert!(first.fresh && first.path == project.join(FOLDER).join("loop.wav"));
        assert_eq!(std::fs::read(&first.path).unwrap(), b"RIFF one");
        // The same bytes under another name: the copy there.
        let b = outside.join("again.wav");
        std::fs::write(&b, b"RIFF one").unwrap();
        assert_eq!(copy_in(&b, &project).unwrap(), Copied { path: first.path.clone(), fresh: false });
        // Another file of the same name: a name of its own.
        let c = TempDir::new("tangents-files-other");
        std::fs::create_dir_all(&*c).unwrap();
        std::fs::write(c.join("loop.wav"), b"RIFF two").unwrap();
        let second = copy_in(&c.join("loop.wav"), &project).unwrap();
        assert_eq!(second.path, project.join(FOLDER).join("loop 2.wav"));
        // Already in the folder: itself.
        assert_eq!(copy_in(&first.path, &project).unwrap().path, first.path);
        // No temporary file left; the originals as they were.
        let names: Vec<String> =
            std::fs::read_dir(project.join(FOLDER)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(std::fs::read(&a).unwrap(), b"RIFF one");
        // A fresh copy nobody took goes; one that was there stays.
        discard(&Copied { path: first.path.clone(), fresh: false });
        assert!(first.path.exists());
        discard(&second);
        assert!(!second.path.exists());
        assert!(c.join("loop.wav").exists(), "never the original");
    }

    #[test]
    fn a_failed_copy_leaves_nothing() {
        let project = TempDir::new("tangents-files-fail");
        assert!(copy_in(Path::new("/nonexistent/tangents/x.wav"), &project).is_err());
        assert!(!project.join(FOLDER).exists());
    }

    #[test]
    fn the_switch_and_portable_mode() {
        assert!(copying(false, false));
        assert!(!copying(true, false));
        assert!(copying(true, true), "portable: always");
    }
}
