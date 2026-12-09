//! A temporary folder that goes with its owner: created fresh (named for what uses it, unique),
//! removed with everything in it when dropped, also when a test fails or a smoke step returns
//! early with an error.

use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// A new empty folder in the system's temporary folder, `<what>-<unique>`.
    pub fn new(what: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("{what}-{}", crate::model::project::new_id()));
        let _ = std::fs::create_dir_all(&path);
        TempDir { path }
    }

}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A file in a [`TempDir`] of its own: the folder goes when it is dropped (tests).
#[cfg(test)]
#[derive(Debug)]
pub struct TempFile {
    _dir: TempDir,
    path: PathBuf,
}

#[cfg(test)]
impl TempFile {
    /// A path named `name` in a fresh folder for `what` (the file is the caller's to write).
    pub fn new(what: &str, name: &str) -> TempFile {
        let dir = TempDir::new(what);
        let path = dir.join(name);
        TempFile { _dir: dir, path }
    }
}

#[cfg(test)]
impl std::ops::Deref for TempFile {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
impl AsRef<Path> for TempFile {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::{TempDir, TempFile};

    #[test]
    fn a_temp_dir_goes_when_dropped() {
        let d = TempDir::new("tangents-tempdir");
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/c.txt"), "x").unwrap();
        let path = d.to_path_buf();
        assert!(path.is_dir());
        drop(d);
        assert!(!path.exists());
        let f = TempFile::new("tangents-tempfile", "x.wav");
        std::fs::write(&*f, "y").unwrap();
        let dir = f.parent().unwrap().to_path_buf();
        drop(f);
        assert!(!dir.exists(), "a file's folder goes with it");
        // Dropped while unwinding too.
        let p = std::panic::catch_unwind(|| {
            let d = TempDir::new("tangents-tempdir-panic");
            let p = d.to_path_buf();
            std::fs::write(d.join("x"), "x").unwrap();
            std::panic::panic_any(p);
        });
        let p = *p.unwrap_err().downcast::<std::path::PathBuf>().unwrap();
        assert!(!p.exists());
    }
}
