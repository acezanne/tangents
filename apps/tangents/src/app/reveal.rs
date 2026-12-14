//! Showing a file in the system's file browser: Finder with it selected on macOS (`open -R`),
//! Explorer with it selected on Windows (`explorer /select,`), the folder it is in elsewhere
//! (`xdg-open`; desktops have no common way to select a file).
//!
//! Opening an address (a link in the credits) in the system's browser goes the same way: `open`
//! on macOS, `explorer` on Windows, `xdg-open` elsewhere ([`open_command`]).
//!
//! The opener is injectable: in tests and in the look-only instance (`isolation::offline`) it
//! only remembers what it was asked to show, and launches nothing.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Which system a command is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
    Other,
}

impl System {
    pub fn this() -> System {
        if cfg!(target_os = "macos") {
            System::Mac
        } else if cfg!(windows) {
            System::Windows
        } else {
            System::Other
        }
    }
}

/// The program and arguments that show `file` on `sys`.
pub fn command(sys: System, file: &Path) -> (&'static str, Vec<OsString>) {
    match sys {
        System::Mac => ("open", vec!["-R".into(), file.into()]),
        System::Windows => {
            let mut a = OsString::from("/select,");
            a.push(file);
            ("explorer", vec![a])
        }
        System::Other => ("xdg-open", vec![file.parent().unwrap_or(file).into()]),
    }
}

/// The program and arguments that open `address` (a web address) in the system's browser.
pub fn open_command(sys: System, address: &str) -> (&'static str, Vec<OsString>) {
    let prog = match sys {
        System::Mac => "open",
        System::Windows => "explorer",
        System::Other => "xdg-open",
    };
    (prog, vec![address.into()])
}

/// Shows files: for real, or (offline) by remembering them.
#[derive(Debug)]
pub enum Opener {
    System,
    Mock(Vec<PathBuf>),
}

impl Default for Opener {
    fn default() -> Opener {
        if crate::isolation::offline() { Opener::Mock(Vec::new()) } else { Opener::System }
    }
}

impl Opener {
    /// Shows `file` selected in its folder.
    pub fn reveal(&mut self, file: &Path) -> Result<(), String> {
        match self {
            Opener::Mock(shown) => {
                shown.push(file.to_path_buf());
                Ok(())
            }
            Opener::System => {
                let (prog, args) = command(System::this(), file);
                let mut child = std::process::Command::new(prog).args(args).spawn().map_err(|e| format!("could not show {}: {e}", file.display()))?;
                // Waited for elsewhere, so it is not left behind.
                let _ = std::thread::Builder::new().name("tangents reveal".into()).spawn(move || child.wait());
                Ok(())
            }
        }
    }

    /// Opens `address` (a web address) in the system's browser; offline, only remembers it.
    pub fn open(&mut self, address: &str) -> Result<(), String> {
        match self {
            Opener::Mock(shown) => {
                shown.push(PathBuf::from(address));
                Ok(())
            }
            Opener::System => {
                let (prog, args) = open_command(System::this(), address);
                let mut child = std::process::Command::new(prog).args(args).spawn().map_err(|e| format!("could not open {address}: {e}"))?;
                // Waited for elsewhere, so it is not left behind.
                let _ = std::thread::Builder::new().name("tangents opener".into()).spawn(move || child.wait());
                Ok(())
            }
        }
    }

    /// What it was asked to show (offline).
    #[cfg(test)]
    pub fn shown(&self) -> &[PathBuf] {
        match self {
            Opener::Mock(s) => s,
            Opener::System => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_is_told_to_show_the_file_and_tests_launch_nothing() {
        let f = Path::new("/music/night drive.wav");
        let (p, a) = command(System::Mac, f);
        assert_eq!((p, a), ("open", vec![OsString::from("-R"), OsString::from("/music/night drive.wav")]));
        let (p, a) = command(System::Windows, Path::new(r"C:\music\x.wav"));
        assert_eq!((p, a), ("explorer", vec![OsString::from(r"/select,C:\music\x.wav")]));
        let (p, a) = command(System::Other, f);
        assert_eq!((p, a), ("xdg-open", vec![OsString::from("/music")]));
        let mut o = Opener::default();
        assert!(matches!(o, Opener::Mock(_)));
        o.reveal(f).unwrap();
        assert_eq!(o.shown(), [f.to_path_buf()]);
    }

    #[test]
    fn an_address_opens_in_the_browser_and_tests_launch_nothing() {
        let url = "https://github.com/acezanne/tangents";
        assert_eq!(open_command(System::Mac, url), ("open", vec![OsString::from(url)]));
        assert_eq!(open_command(System::Windows, url), ("explorer", vec![OsString::from(url)]));
        assert_eq!(open_command(System::Other, url), ("xdg-open", vec![OsString::from(url)]));
        let mut o = Opener::default();
        o.open(url).unwrap();
        assert_eq!(o.shown(), [PathBuf::from(url)]);
    }
}
