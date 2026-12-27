//! Setup: where tangents lives on a computer and where it keeps its files (the screen is
//! `app::setup_view`). Three choices: a **local install** (the app copied to the system's
//! program folder, with shortcuts where the system has them, and a data folder of the owner's
//! choosing), a **portable** copy (a `tangents` folder on a drive, holding the app and its own
//! `tangents-data`, see `portable`), or **just run from here** (nothing installed; the files
//! kept beside the app, in the system's data folder, or in a folder picked by hand).
//!
//! **The data folder** (see `model::project::default_root`): the look-only instance's own first
//! (`isolation`), then a portable folder beside the app (`portable`), then the folder a small
//! pointer file names ([`POINTER_FILE`] in the system's data folder), then the system's. A
//! pointed-to folder that is missing or cannot be written to is passed over for the system's,
//! and the app says so once ([`notice`]). [`decide_root`] is the rule, pure.
//!
//! **Remembered.** The choice and what each install made are kept in [`SETUP_FILE`] in the
//! system's data folder ([`Remembered`]); with it there, or a data folder in use already, the
//! screen does not show at start ([`needs_setup`]).
//!
//! **Everywhere it touches** comes from [`Places`]: tests and the look-only instance give their
//! own. The work ([`run`]) places each thing under a temporary name beside where it goes, then
//! renames it into place; something already there that differs is only ever moved aside (with
//! the owner's say-so), never deleted. Removing a local install deletes only what was recorded
//! made ([`remove`]); the owner's files stay.
//!
//! **Under way** (see [`copying`]) a run says its step and how much is done, stops when told to
//! (what is half made is removed), and first clears what an earlier run left half made.

use crate::portable::{self, DIR, Os};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod copying;
pub mod plugins;
use copying::{FAT32_MAX, Fs, Size, Watch, clear_partial};

/// The pointer to a data folder of the owner's choosing, in the system's data folder.
pub const POINTER_FILE: &str = "location.json";
/// The remembered choice and the install record, in the system's data folder.
pub const SETUP_FILE: &str = "setup.json";
/// The folder a portable copy is made in, and (Windows, Linux) the local install's folder.
pub const APP_DIR: &str = "tangents";

// ---- the data folder ----------------------------------------------------------------------

/// The pointer file's contents (`data` null: the system's).
#[derive(Debug, Default, Serialize, Deserialize)]
struct Pointer {
    data: Option<PathBuf>,
}

/// Which data folder the owner's is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    /// The portable folder beside the app.
    Portable(PathBuf),
    /// The folder the pointer file names.
    Pointed(PathBuf),
    /// The system's.
    System(Option<PathBuf>),
    /// The pointer names a folder that is missing or cannot be written to: the system's.
    Unusable { pointed: PathBuf, system: Option<PathBuf> },
}

impl Root {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Root::Portable(p) | Root::Pointed(p) => Some(p),
            Root::System(s) | Root::Unusable { system: s, .. } => s.as_deref(),
        }
    }
}

/// The rule after the look-only instance's own folder: the portable folder, else the pointed-to
/// folder (read only then), if usable, else the system's.
pub fn decide_root(
    portable: &portable::Choice,
    pointer: impl FnOnce() -> Option<PathBuf>,
    usable: impl Fn(&Path) -> bool,
    system: Option<PathBuf>,
) -> Root {
    if let portable::Choice::Portable(p) = portable {
        return Root::Portable(p.clone());
    }
    match pointer() {
        Some(p) if usable(&p) => Root::Pointed(p),
        Some(pointed) => Root::Unusable { pointed, system },
        None => Root::System(system),
    }
}

/// The folder the pointer file in `system` names (none: no file, or it says the system's).
pub fn read_pointer(system: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(system.join(POINTER_FILE)).ok()?;
    serde_json::from_str::<Pointer>(&text).ok()?.data.filter(|p| p.is_absolute())
}

/// Writes the pointer file in `system`: `data`, or none (the system's).
pub fn write_pointer(system: &Path, data: Option<&Path>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Pointer { data: data.map(Path::to_path_buf) }).map_err(|e| e.to_string())?;
    write_atomic(&system.join(POINTER_FILE), text.as_bytes())
}

fn usable(dir: &Path) -> bool {
    dir.is_dir() && portable::can_write(dir)
}

/// The rule for this run (decided once; in tests always the system's: no pointer is read).
pub fn current() -> &'static Root {
    static ROOT: OnceLock<Root> = OnceLock::new();
    ROOT.get_or_init(|| {
        let system = crate::model::project::system_root();
        if cfg!(test) {
            return Root::System(system);
        }
        let sys = system.clone();
        decide_root(portable::current(), || sys.as_deref().and_then(read_pointer), usable, system)
    })
}

/// The owner's data folder (see the module notes).
pub fn owner_root() -> Option<PathBuf> {
    current().path().map(Path::to_path_buf)
}

/// What to say about the rule, the first time asked: only when a pointed-to folder was passed
/// over.
pub fn notice() -> Option<String> {
    static SAID: AtomicBool = AtomicBool::new(false);
    let Root::Unusable { pointed, .. } = current() else { return None };
    (!crate::isolation::on() && !SAID.swap(true, Ordering::AcqRel))
        .then(|| format!("{} is missing or cannot be written to: the system's data folder is used instead", pointed.display()))
}

// ---- remembered ---------------------------------------------------------------------------

/// What was chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Chosen {
    #[default]
    RunHere,
    Local,
    Portable,
    LocalAndPortable,
}

/// What a thing made is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    /// The program (a copied bundle or executable).
    Program,
    /// A folder made to hold the program (removed with it when empty).
    Folder,
    /// A shortcut, menu entry or icon file.
    Shortcut,
    /// The pointer file.
    Pointer,
    /// A data folder (the owner's: never removed).
    Data,
    /// Something that was there, moved aside to make room (kept).
    MovedAside,
    /// One of tangents' plugins in a plugin folder (see [`plugins`]; the folder is never removed).
    Plugin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub path: PathBuf,
    pub what: What,
}

/// One install's record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    /// `local` or `portable`.
    pub kind: String,
    pub when: String,
    pub made: Vec<Made>,
}

/// The remembered choice, the data folder chosen (none: the system's) and the installs made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    pub choice: Chosen,
    pub data: Option<PathBuf>,
    pub installs: Vec<Install>,
}

impl Remembered {
    pub fn read(system: &Path) -> Option<Remembered> {
        serde_json::from_str(&std::fs::read_to_string(system.join(SETUP_FILE)).ok()?).ok()
    }

    pub fn write(&self, system: &Path) -> Result<(), String> {
        std::fs::create_dir_all(system).map_err(|e| format!("{}: {e}", system.display()))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&system.join(SETUP_FILE), text.as_bytes())
    }

    /// The local install's things, newest install first (what "remove" would delete: the
    /// program, its folder, shortcuts, the pointer and its plugins; never data, nor what was
    /// moved aside).
    pub fn local_made(&self) -> Vec<Made> {
        let mut all: Vec<Made> = Vec::new();
        for i in self.installs.iter().rev().filter(|i| i.kind == "local") {
            all.extend(
                i.made.iter().filter(|m| matches!(m.what, What::Program | What::Folder | What::Shortcut | What::Pointer | What::Plugin)).cloned(),
            );
        }
        all
    }
}

/// Whether the setup screen shows at start: not on a portable folder, nor where a choice was
/// remembered, nor where a data folder is in use already (projects or preferences: an owner
/// from before the screen counts as set up, running from here on the system's folder).
pub fn needs_setup(system: Option<&Path>, portable_active: bool) -> bool {
    if portable_active {
        return false;
    }
    let Some(s) = system else { return false };
    let known = [SETUP_FILE, POINTER_FILE, "prefs.json", "projects"];
    !known.iter().any(|f| s.join(f).exists())
}

/// This run's start: whether the screen shows first (never in tests).
pub fn first_start() -> bool {
    !cfg!(test) && needs_setup(crate::model::project::system_root().as_deref(), portable::active())
}

// ---- places -------------------------------------------------------------------------------

/// Everywhere setup may look or write, for one system (tests and the look-only instance give
/// their own).
#[derive(Clone, Debug)]
pub struct Places {
    pub os: Os,
    /// This program's executable.
    pub exe: Option<PathBuf>,
    pub home: Option<PathBuf>,
    /// The system's data folder.
    pub system_root: Option<PathBuf>,
    /// Where programs go, preferred first (macOS: `/Applications`, then the owner's own).
    pub programs: Vec<PathBuf>,
    pub desktop: Option<PathBuf>,
    /// The start menu's programs (Windows), the application menu's entries (Linux).
    pub menu: Option<PathBuf>,
    /// Where drives are found: folders of mount points (macOS, Linux), drive roots (Windows).
    pub volume_roots: Vec<PathBuf>,
    /// Windows: the system's drive (not offered).
    pub system_drive: Option<PathBuf>,
    /// The free space at a folder, in bytes.
    pub free: fn(&Path) -> Option<u64>,
    /// The format of the drive at a folder.
    pub fs: fn(&Path) -> Option<Fs>,
    /// Paths are shown relative to this (the look-only instance's made-up places).
    pub shown_root: Option<PathBuf>,
    /// Where each plugin format's hosts look, preferred first (see [`plugins::folders`]).
    pub plugin_folders: Vec<(plugins::Format, PathBuf)>,
}

impl Places {
    /// The places of `os` from its environment (`env`) and the executable.
    pub fn for_os(os: Os, env: impl Fn(&str) -> Option<String>, exe: Option<PathBuf>) -> Places {
        let var = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = var(if os == Os::Windows { "USERPROFILE" } else { "HOME" });
        let mut p = Places {
            os,
            exe,
            home: home.clone(),
            system_root: None,
            programs: Vec::new(),
            desktop: home.as_ref().map(|h| h.join("Desktop")),
            menu: None,
            volume_roots: Vec::new(),
            system_drive: None,
            free: free_space,
            fs: copying::fs_of,
            shown_root: None,
            plugin_folders: plugins::folders(os, home.as_deref(), var),
        };
        match os {
            Os::Mac => {
                p.system_root = home.as_ref().map(|h| h.join("Library/Application Support/tangents"));
                p.programs = std::iter::once(PathBuf::from("/Applications")).chain(home.as_ref().map(|h| h.join("Applications"))).collect();
                p.volume_roots = vec![PathBuf::from("/Volumes")];
            }
            Os::Windows => {
                let appdata = var("APPDATA");
                p.system_root = appdata.as_ref().map(|a| a.join("tangents"));
                p.programs = var("LOCALAPPDATA").map(|l| l.join("Programs")).into_iter().collect();
                p.menu = appdata.map(|a| a.join("Microsoft").join("Windows").join("Start Menu").join("Programs"));
                p.volume_roots = ('A'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).collect();
                p.system_drive = Some(PathBuf::from(format!("{}\\", env("SystemDrive").unwrap_or_else(|| "C:".into()))));
            }
            Os::Other => {
                let data = var("XDG_DATA_HOME").or_else(|| home.as_ref().map(|h| h.join(".local/share")));
                p.system_root = data.as_ref().map(|d| d.join("tangents"));
                p.programs = home.as_ref().map(|h| h.join(".local/opt")).into_iter().collect();
                p.menu = data.map(|d| d.join("applications"));
                let user = env("USER").unwrap_or_default();
                p.volume_roots = vec![
                    PathBuf::from("/media").join(&user),
                    PathBuf::from("/run/media").join(&user),
                    PathBuf::from("/media"),
                    PathBuf::from("/mnt"),
                ];
            }
        }
        p
    }

    /// This computer's (never in tests: there, nowhere).
    pub fn this() -> Places {
        if cfg!(test) {
            return Places::nowhere();
        }
        let exe = std::env::current_exe().ok().map(|e| std::fs::canonicalize(&e).unwrap_or(e));
        Places::for_os(Os::this(), |k| std::env::var(k).ok(), exe)
    }

    /// No places at all: nothing is offered.
    pub fn nowhere() -> Places {
        Places::for_os(Os::this(), |_| None, None)
    }

    /// The default program folder: the first that can be written to, else the first.
    pub fn default_program(&self) -> Option<PathBuf> {
        self.programs.iter().find(|p| writable_at(p)).or(self.programs.first()).cloned()
    }

    /// The folder the app stands in (see `portable::beside`).
    pub fn beside(&self) -> Option<PathBuf> {
        self.exe.as_deref().and_then(|e| portable::beside(self.os, e))
    }

    /// The folder of the app as it is packed off macOS (see [`PACKED`]): the executable in its
    /// `bin`, the sounds and device data in `Resources` beside that. None on macOS (the bundle
    /// holds them) and for a bare executable (a build run from its checkout finds them there).
    pub fn packed(&self) -> Option<PathBuf> {
        let exe = self.exe.as_ref().filter(|_| self.os != Os::Mac)?;
        let bin = exe.parent().filter(|b| b.file_name().is_some_and(|n| n == PACKED_BIN))?;
        bin.parent().filter(|top| top.join(PACKED[0]).is_dir()).map(Path::to_path_buf)
    }

    /// The app as copied: a macOS bundle, else the executable.
    pub fn source(&self) -> Result<PathBuf, String> {
        let exe = self.exe.as_ref().ok_or("this program's own path is not known")?;
        if self.os != Os::Mac {
            return Ok(exe.clone());
        }
        let bundle =
            exe.parent().and_then(Path::parent).and_then(Path::parent).filter(|b| b.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")));
        bundle.map(Path::to_path_buf).ok_or_else(|| "not running from tangents.app: build the bundle first".into())
    }

    /// The program's name where it is placed.
    pub fn program_name(&self) -> &'static str {
        match self.os {
            Os::Mac => "tangents.app",
            Os::Windows => "tangents.exe",
            Os::Other => "tangents",
        }
    }

    /// A path as shown: under the made-up root as if at `/`, the home folder as `~`.
    pub fn shown(&self, p: &Path) -> String {
        let p = match self.shown_root.as_deref().and_then(|r| p.strip_prefix(r).ok()) {
            Some(rest) => Path::new("/").join(rest),
            None => p.to_path_buf(),
        };
        let home = self.home.as_deref().map(|h| match self.shown_root.as_deref().and_then(|r| h.strip_prefix(r).ok()) {
            Some(rest) => Path::new("/").join(rest),
            None => h.to_path_buf(),
        });
        match home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
            Some(rest) if self.os != Os::Windows => Path::new("~").join(rest).display().to_string(),
            _ => p.display().to_string(),
        }
    }
}

/// The drives offered for a portable copy: mount points under the volume folders (macOS, Linux;
/// not the system's own volume, nor hidden ones), drive roots there are (Windows; not the
/// system's drive).
pub fn drives(p: &Places) -> Vec<PathBuf> {
    if p.os == Os::Windows {
        return p.volume_roots.iter().filter(|d| Some(*d) != p.system_drive.as_ref() && d.is_dir()).cloned().collect();
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for root in &p.volume_roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|d| {
                let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let system = std::fs::canonicalize(d).is_ok_and(|c| c == Path::new("/"));
                !name.starts_with('.') && !name.starts_with("com.apple") && !system && d.is_dir() && !p.volume_roots.contains(d)
            })
            .collect();
        found.sort();
        for d in found {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// Free space by `df` (macOS, Linux) or PowerShell (Windows).
fn free_space(at: &Path) -> Option<u64> {
    let at = nearest(at)?;
    if cfg!(windows) {
        let drive = at.to_string_lossy().chars().next()?;
        let cmd = format!("(Get-PSDrive -Name {drive}).Free");
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &cmd]).output().ok()?;
        return String::from_utf8_lossy(&out.stdout).trim().parse().ok();
    }
    let out = std::process::Command::new("df").arg("-Pk").arg(&at).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let kb: u64 = text.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb * 1024)
}

/// The nearest folder at or above `p` that is there.
pub fn nearest(p: &Path) -> Option<PathBuf> {
    p.ancestors().find(|a| a.is_dir()).map(Path::to_path_buf)
}

/// Whether something could be made at `p` (in the nearest folder there is).
pub fn writable_at(p: &Path) -> bool {
    nearest(p).is_some_and(|d| portable::can_write(&d))
}

// ---- what is asked, and the plan ----------------------------------------------------------

/// Where "just run from here" keeps the files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Here {
    /// A `tangents-data` folder beside the app (the portable rule).
    ThisFolder,
    #[default]
    System,
    Other(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    /// The folder the program goes in.
    pub program: PathBuf,
    pub data: PathBuf,
    pub desktop: bool,
    pub menu: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Portable {
    /// The drive or folder the `tangents` folder is made in.
    pub at: PathBuf,
    /// The data folder to copy there, if asked.
    pub copy_from: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub local: Option<Local>,
    /// The plugins placed with a local install (none without one).
    pub plugins: Vec<plugins::PluginAt>,
    pub portable: Option<Portable>,
    /// Used when neither is asked.
    pub here: Here,
}

impl Request {
    pub fn chosen(&self) -> Chosen {
        match (&self.local, &self.portable) {
            (Some(_), Some(_)) => Chosen::LocalAndPortable,
            (Some(_), None) => Chosen::Local,
            (None, Some(_)) => Chosen::Portable,
            (None, None) => Chosen::RunHere,
        }
    }
}

/// How a copy is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// A macOS bundle, exactly (`ditto`: links, permissions, extended attributes).
    Bundle,
    /// A file or folder as it is.
    Plain,
    /// A data folder, less what belongs to one computer or one run (see [`skipped`]).
    Data,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A folder, made if missing.
    Dir {
        path: PathBuf,
        what: What,
    },
    Copy {
        from: PathBuf,
        to: PathBuf,
        how: How,
        what: What,
    },
    /// A small file written whole (a menu entry, an icon).
    File {
        path: PathBuf,
        bytes: Vec<u8>,
        exec: bool,
    },
    /// A Windows shortcut (`.lnk`) to `target`.
    Shortcut {
        path: PathBuf,
        target: PathBuf,
    },
    /// The pointer file: a folder, or none (the system's).
    Pointer(Option<PathBuf>),
}

impl Step {
    /// Where it puts something.
    pub fn dest(&self) -> Option<&Path> {
        match self {
            Step::Dir { path, .. } | Step::File { path, .. } | Step::Shortcut { path, .. } => Some(path),
            Step::Copy { to, .. } => Some(to),
            Step::Pointer(_) => None,
        }
    }
}

/// The work for one part of a request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// The program placed (to open afterwards).
    pub program: Option<PathBuf>,
}

/// The local install's work.
/// The folder the executable stands in, in the app as it is packed off macOS.
pub const PACKED_BIN: &str = "bin";
/// What stands beside that folder and goes with the app wherever it is copied: the sounds and
/// device data (without them the bundled instruments are silent), the licence, its notice,
/// upstream's licences and the attributions (which the licence asks to travel with the program).
pub const PACKED: [&str; 6] = ["Resources", "LICENSE", "NOTICE", "LICENSE-MIT", "LICENSE-APACHE", "ATTRIBUTION.md"];

/// The copy of the app off macOS into folder `dir`: as it is packed when it is (`dir/bin/<exe>`
/// and all of [`PACKED`] that is there), else the executable alone (`dir/<exe>`). Returns the
/// steps and where the executable goes.
fn program_steps(from: PathBuf, dir: &Path, p: &Places) -> (Vec<Step>, PathBuf) {
    let Some(top) = p.packed() else {
        let to = dir.join(p.program_name());
        return (vec![Step::Copy { from, to: to.clone(), how: How::Plain, what: What::Program }], to);
    };
    let bin = dir.join(PACKED_BIN);
    let to = bin.join(p.program_name());
    let mut steps = vec![Step::Dir { path: bin, what: What::Folder }, Step::Copy { from, to: to.clone(), how: How::Plain, what: What::Program }];
    for name in PACKED.iter().filter(|n| top.join(n).exists()) {
        steps.push(Step::Copy { from: top.join(name), to: dir.join(name), how: How::Plain, what: What::Program });
    }
    (steps, to)
}

pub fn plan_local(l: &Local, p: &Places) -> Result<Plan, String> {
    let from = p.source()?;
    let mut steps = Vec::new();
    let program = match p.os {
        Os::Mac => {
            let to = l.program.join("tangents.app");
            steps.push(Step::Copy { from, to: to.clone(), how: How::Bundle, what: What::Program });
            to
        }
        Os::Windows | Os::Other => {
            let dir = l.program.join(APP_DIR);
            steps.push(Step::Dir { path: dir.clone(), what: What::Folder });
            let (copy, to) = program_steps(from, &dir, p);
            steps.extend(copy);
            steps.extend(shortcuts(l, p, &dir, &to));
            to
        }
    };
    steps.extend(data_steps(&l.data, p));
    Ok(Plan { steps, program: Some(program) })
}

/// The shortcuts of a local install (Windows: `.lnk`; Linux: `.desktop` entries and an icon).
fn shortcuts(l: &Local, p: &Places, dir: &Path, exe: &Path) -> Vec<Step> {
    let mut steps = Vec::new();
    let places = [(l.menu, p.menu.as_ref()), (l.desktop, p.desktop.as_ref())];
    if p.os == Os::Windows {
        for (_, at) in places.into_iter().filter(|(on, _)| *on) {
            if let Some(at) = at {
                steps.push(Step::Shortcut { path: at.join("tangents.lnk"), target: exe.to_path_buf() });
            }
        }
        return steps;
    }
    let icon = dir.join("tangents.png");
    if places.iter().any(|(on, at)| *on && at.is_some()) {
        steps.push(Step::File { path: icon.clone(), bytes: include_bytes!("../assets/icon-window.png").to_vec(), exec: false });
    }
    for (i, (_, at)) in places.into_iter().enumerate().filter(|(_, (on, _))| *on) {
        if let Some(at) = at {
            // The desktop's entry must be executable to be trusted (most desktops).
            steps.push(Step::File { path: at.join("tangents.desktop"), bytes: desktop_entry(exe, &icon).into_bytes(), exec: i == 1 });
        }
    }
    steps
}

/// A Linux application menu entry for `exe`.
pub fn desktop_entry(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=tangents\nComment=a sketchbook for electronic music\nExec=\"{}\"\nIcon={}\nTerminal=false\nCategories=AudioVideo;Audio;Music;\n",
        exe.display(),
        icon.display()
    )
}

/// The data folder `data`: the system's (the pointer says so) or another (made; the pointer
/// names it).
fn data_steps(data: &Path, p: &Places) -> Vec<Step> {
    if p.system_root.as_deref() == Some(data) {
        vec![Step::Pointer(None)]
    } else {
        vec![Step::Dir { path: data.to_path_buf(), what: What::Data }, Step::Pointer(Some(data.to_path_buf()))]
    }
}

/// The portable copy's work: `<at>/tangents` holding the app and `tangents-data` (copied, or
/// made empty).
pub fn plan_portable(pt: &Portable, p: &Places) -> Result<Plan, String> {
    let from = p.source()?;
    let top = pt.at.join(APP_DIR);
    let data = top.join(DIR);
    let mut steps = vec![Step::Dir { path: top.clone(), what: What::Folder }];
    let to = if p.os == Os::Mac {
        let to = top.join(p.program_name());
        steps.push(Step::Copy { from, to: to.clone(), how: How::Bundle, what: What::Program });
        to
    } else {
        // Packed, the executable stands in `bin`: the data folder is found one up from there
        // (see `portable::decide`).
        let (copy, to) = program_steps(from, &top, p);
        steps.extend(copy);
        to
    };
    steps.push(match &pt.copy_from {
        Some(src) => Step::Copy { from: src.clone(), to: data, how: How::Data, what: What::Data },
        None => Step::Dir { path: data, what: What::Data },
    });
    Ok(Plan { steps, program: Some(to) })
}

/// "Just run from here": where the files are kept.
pub fn plan_here(h: &Here, p: &Places) -> Result<Plan, String> {
    let steps = match h {
        Here::ThisFolder => {
            let beside = p.beside().ok_or("this program's own folder is not known")?;
            vec![Step::Dir { path: beside.join(DIR), what: What::Data }]
        }
        Here::System => vec![Step::Pointer(None)],
        Here::Other(d) => data_steps(d, p),
    };
    Ok(Plan { steps, program: None })
}

/// The whole request's work, part by part: local (its plugins a part of their own, [`PLUGINS`])
/// and portable as asked, else running from here.
pub fn plans(r: &Request, p: &Places) -> Result<Vec<(&'static str, Plan)>, String> {
    if r.local.is_none() && r.portable.is_none() {
        return Ok(vec![("here", plan_here(&r.here, p)?)]);
    }
    let local = r.local.as_ref().map(|l| plan_local(l, p).map(|x| ("local", x)));
    let with = r.local.as_ref().filter(|_| !r.plugins.is_empty()).map(|_| plugins::plan_plugins(&r.plugins, p).map(|x| (PLUGINS, x)));
    let portable = r.portable.as_ref().map(|pt| plan_portable(pt, p).map(|x| ("portable", x)));
    local.into_iter().chain(with).chain(portable).collect()
}

/// The part of a request that places a local install's plugins (recorded with the local
/// install: removing that removes them).
pub const PLUGINS: &str = "plugins";

// ---- checks -------------------------------------------------------------------------------

/// What a data copy leaves out: one computer's devices (`machines/`), the log, locks, and
/// temporary files; and setup's own files.
pub fn skipped(rel: &Path) -> bool {
    let top = rel.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let top_level = rel.components().count() == 1;
    (top_level && [portable::MACHINES_DIR, "logs", SETUP_FILE, POINTER_FILE].contains(&top.as_str()))
        || name == crate::lock::LOCK_FILE
        || name.ends_with(".tmp")
        || name.ends_with(".copying")
        || name.contains(".tangents-partial")
        || name.starts_with(".tangents-write")
}

/// What a file or folder holds: its size, and its largest file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    pub size: Size,
    pub largest: Option<(u64, PathBuf)>,
}

/// Measures `p` (links count nothing, nor does what a drive without extended attributes keeps
/// them in; a data copy without what it leaves out).
pub fn measure(p: &Path, how: How) -> Measure {
    fn walk(p: &Path, rel: &Path, how: How, out: &mut Measure) {
        if how == How::Data && !rel.as_os_str().is_empty() && skipped(rel) {
            return;
        }
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        if m.is_dir() {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                walk(&e.path(), &rel.join(e.file_name()), how, out);
            }
        } else if m.is_file() && !beside_attributes(p) {
            out.size = out.size.plus(Size { bytes: m.len(), files: 1 });
            if out.largest.as_ref().is_none_or(|l| l.0 < m.len()) {
                out.largest = Some((m.len(), p.to_path_buf()));
            }
        }
    }
    let mut out = Measure::default();
    walk(p, Path::new(""), how, &mut out);
    out
}

/// A `._name` file: another file's extended attributes, on a drive that has none.
fn beside_attributes(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("._"))
}

/// The bytes in `p`.
pub fn size_of(p: &Path, how: How) -> u64 {
    measure(p, how).size.bytes
}

/// What a plan copies.
pub fn need(plan: &Plan) -> Measure {
    let mut out = Measure::default();
    for s in &plan.steps {
        let m = match s {
            Step::Copy { from, how, .. } => measure(from, *how),
            Step::File { bytes, .. } => Measure { size: Size { bytes: bytes.len() as u64, files: 1 }, largest: None },
            _ => continue,
        };
        out.size = out.size.plus(m.size);
        if m.largest.as_ref().map(|l| l.0) > out.largest.as_ref().map(|l| l.0) {
            out.largest = m.largest;
        }
    }
    out
}

/// Where a plan's first copy goes.
fn copies_to(plan: &Plan) -> Option<&Path> {
    plan.steps.iter().find_map(|s| match s {
        Step::Copy { to, .. } => Some(to.as_path()),
        _ => None,
    })
}

/// That a plan's copy will be slow, and about how slow (none: nothing says so).
pub fn slow_words(plan: &Plan, p: &Places) -> Option<String> {
    let fs = (p.fs)(copies_to(plan)?).filter(|f| *f != Fs::Other)?;
    let size = need(plan).size;
    Some(format!("a {} drive is slow with many small files: {} for {} file{}, roughly", fs.label(), copying::about(size.cost()), size.files, if size.files == 1 { "" } else { "s" }))
}

/// Megabytes, as shown.
pub fn mb(bytes: u64) -> String {
    let m = bytes as f64 / 1_048_576.0;
    if m >= 1024.0 { format!("{:.1} gb", m / 1024.0) } else { format!("{} mb", m.ceil().max(1.0) as u64) }
}

/// Why a plan cannot be done here (none: it can): a place that cannot be written to, or too
/// little space (what it needs, and a margin) where it copies.
pub fn problems(plan: &Plan, p: &Places) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in &plan.steps {
        if let Step::Copy { from, .. } = s
            && std::fs::symlink_metadata(from).is_err()
        {
            out.push(format!("{} is not there", p.shown(from)));
        }
    }
    for d in plan.steps.iter().filter_map(Step::dest) {
        if !writable_at(d) {
            let at = nearest(d).unwrap_or_else(|| d.to_path_buf());
            let why = format!("{} cannot be written to", p.shown(&at));
            if !out.contains(&why) {
                out.push(why);
            }
        }
    }
    if plan.steps.iter().any(|s| matches!(s, Step::Pointer(_))) && p.system_root.as_deref().is_none_or(|s| !writable_at(s)) {
        out.push("the system's data folder cannot be written to".into());
    }
    let need = need(plan);
    let Some(at) = copies_to(plan) else { return out };
    if let Some((_, f)) = need.largest.filter(|l| l.0 > FAT32_MAX && (p.fs)(at) == Some(Fs::Fat32)) {
        out.push(format!("{} is larger than 4 gb, more than a fat32 drive can hold in one file: use a drive in another format (exfat)", p.shown(&f)));
    }
    let bytes = need.size.bytes;
    let margin = bytes / 20 + 8 * 1_048_576;
    // (What an earlier copy left half made there goes first.)
    let stale = || -> u64 {
        let dir = at.parent().unwrap_or(at);
        copying::stale_partials(dir, &crate::lock::alive).iter().map(|s| size_of(s, How::Plain)).sum()
    };
    if bytes > 0
        && let Some(free) = (p.free)(at).filter(|f| *f < bytes + margin && f + stale() < bytes + margin)
    {
        out.push(format!("not enough free space: needs {}, {} free", mb(bytes + margin), mb(free)));
    }
    out
}

/// What is there already and differs: each would be moved aside (with the owner's say-so).
pub fn conflicts(plan: &Plan) -> Vec<PathBuf> {
    plan.steps
        .iter()
        .filter_map(|s| match s {
            Step::Copy { from, to, how, .. } if to.exists() && !same(from, to, *how) => Some(to.clone()),
            Step::File { path, bytes, .. } if path.exists() && std::fs::read(path).ok().as_deref() != Some(bytes.as_slice()) => Some(path.clone()),
            Step::Shortcut { path, .. } if path.exists() => Some(path.clone()),
            _ => None,
        })
        .collect()
}

/// Whether `to` holds what `from` does (the same files at the same sizes; a data folder never
/// counts as the same).
fn same(from: &Path, to: &Path, how: How) -> bool {
    how != How::Data && difference(from, to).is_none()
}

/// The first file that is not in both `from` and `to`, or not of the same size.
fn difference(from: &Path, to: &Path) -> Option<PathBuf> {
    fn list(root: &Path, p: &Path, out: &mut Vec<(PathBuf, u64)>) {
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        let rel = p.strip_prefix(root).unwrap_or(p).to_path_buf();
        if m.is_dir() {
            if let Ok(es) = std::fs::read_dir(p) {
                for e in es.flatten() {
                    list(root, &e.path(), out);
                }
            }
        } else if m.is_symlink() {
            out.push((rel, 0));
        } else if !beside_attributes(p) {
            out.push((rel, m.len()));
        }
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    list(from, from, &mut a);
    list(to, to, &mut b);
    a.sort();
    b.sort();
    let odd = a.iter().find(|f| b.binary_search(f).is_err()).or_else(|| b.iter().find(|f| a.binary_search(f).is_err()));
    odd.map(|f| from.join(&f.0))
}

// ---- doing it -----------------------------------------------------------------------------

/// What a run stopped on request ends with.
pub const CANCELLED: &str = "cancelled";

/// What a run made, and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub made: Vec<Made>,
    /// The step and what went wrong, on which file or folder ([`CANCELLED`]: stopped on request).
    pub error: Option<String>,
    /// Half-made copies of an earlier run, removed first.
    pub cleared: Vec<PathBuf>,
    /// Half-made copies that could not be removed.
    pub left: Vec<PathBuf>,
}

/// Does `plan`. Something there already that differs stops it unless `aside` (then it is moved
/// aside, kept). `system`: where the pointer goes. Stopped or failed, what was half made is
/// removed, and the folders made if they are empty.
pub fn run(plan: &Plan, os: Os, system: Option<&Path>, aside: bool, w: &Watch) -> Outcome {
    let mut out = Outcome { cleared: clear_stale(plan, w), ..Outcome::default() };
    for step in &plan.steps {
        let done = w.go_on().and_then(|()| run_step(step, os, system, aside, &mut out.made, w));
        if let Err(e) = done {
            out.error = Some(if e == CANCELLED { e } else { format!("{}: {e}", w.step.get()) });
            out.made.reverse();
            out.made.retain(|m| m.what != What::Folder || std::fs::remove_dir(&m.path).is_err());
            out.made.reverse();
            break;
        }
    }
    out.left = w.left.take();
    out
}

/// Removes what earlier runs left half made in the folders `plan` copies into. What went.
fn clear_stale(plan: &Plan, w: &Watch) -> Vec<PathBuf> {
    let mut gone = Vec::new();
    for s in &plan.steps {
        let Step::Copy { to, .. } = s else { continue };
        for p in to.parent().map(|d| copying::stale_partials(d, w.alive)).unwrap_or_default() {
            w.step("removing a copy left half made before", false);
            if clear_partial(&p) {
                gone.push(p);
            } else if !w.left.borrow().contains(&p) {
                w.left.borrow_mut().push(p);
            }
        }
    }
    gone
}

impl Step {
    /// What it does, in plain words.
    fn words(&self) -> &'static str {
        match self {
            Step::Dir { .. } => "making folders",
            Step::Copy { how: How::Data, .. } => "copying projects",
            Step::Copy { what: What::Plugin, .. } => "copying plugins",
            Step::Copy { to, .. } if to.file_name().is_some_and(|n| n == PACKED[0]) => "copying sounds",
            Step::Copy { .. } => "copying the app",
            Step::File { .. } | Step::Shortcut { .. } => "making shortcuts",
            Step::Pointer(_) => "noting the data folder",
        }
    }
}

fn run_step(step: &Step, os: Os, system: Option<&Path>, aside: bool, made: &mut Vec<Made>, w: &Watch) -> Result<(), String> {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    w.step(step.words(), matches!(step, Step::Copy { .. }));
    match step {
        Step::Dir { path, what } => {
            if !path.is_dir() {
                std::fs::create_dir_all(path).map_err(|e| err(path, e))?;
                made.push(Made { path: path.clone(), what: *what });
            }
        }
        Step::Copy { from, to, how, what } => {
            let all = measure(from, *how).size;
            if !to.exists() || !same(from, to, *how) {
                place(to, aside, made, w, |tmp| {
                    copy(from, tmp, *how, all, os, w)?;
                    if *how == How::Data {
                        return Ok(());
                    }
                    w.step("checking", false);
                    difference(from, tmp).map_or(Ok(()), |f| Err(format!("{} is not the same in the copy", f.display())))
                })?;
                made.push(Made { path: to.clone(), what: *what });
            }
            w.copied(all);
        }
        Step::File { path, bytes, exec } => {
            if std::fs::read(path).ok().as_deref() != Some(bytes.as_slice()) {
                place(path, aside, made, w, |tmp| {
                    std::fs::write(tmp, bytes).map_err(|e| err(path, e))?;
                    if *exec { set_exec(tmp) } else { Ok(()) }
                })?;
                made.push(Made { path: path.clone(), what: What::Shortcut });
            }
            w.copied(Size { bytes: bytes.len() as u64, files: 1 });
        }
        Step::Shortcut { path, target } => {
            place(path, aside, made, w, |tmp| windows_shortcut(tmp, target))?;
            made.push(Made { path: path.clone(), what: What::Shortcut });
        }
        Step::Pointer(data) => {
            let s = system.ok_or("the system's data folder is not known")?;
            let had = s.join(POINTER_FILE).exists();
            std::fs::create_dir_all(s).map_err(|e| err(s, e))?;
            write_pointer(s, data.as_deref())?;
            if !had && data.is_some() {
                made.push(Made { path: s.join(POINTER_FILE), what: What::Pointer });
            }
        }
    }
    Ok(())
}

/// Something at `to` already: moved aside (`<name> (old <when>)`), kept.
fn make_room(to: &Path, made: &mut Vec<Made>) -> Result<(), String> {
    if std::fs::symlink_metadata(to).is_err() {
        return Ok(());
    }
    let stem = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut ext = to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    // (A plugin moved aside keeps no ending a host would take for a second copy of it.)
    if plugins::Format::names(to) {
        ext += "-old";
    }
    let when = chrono::Local::now().format("%Y-%m-%d %H%M%S");
    let new = to.with_file_name(format!("{stem} (old {when}){ext}"));
    std::fs::rename(to, &new).map_err(|e| format!("could not move {} aside: {e}", to.display()))?;
    made.push(Made { path: new, what: What::MovedAside });
    Ok(())
}

/// Makes `to` all at once: `fill` writes it under a temporary name beside it, then it is
/// renamed into place, what was there moved aside if `aside`, else an error (half a copy is
/// cleared away, never left as the real thing).
fn place(to: &Path, aside: bool, made: &mut Vec<Made>, w: &Watch, fill: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    if !aside && std::fs::symlink_metadata(to).is_ok() {
        return Err(format!("{} is there already", to.display()));
    }
    let parent = to.parent().ok_or_else(|| format!("{}: no folder", to.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = parent.join(copying::partial_name(&name, std::process::id()));
    clear_partial(&tmp);
    let done = fill(&tmp)
        .and_then(|()| w.go_on())
        .and_then(|()| make_room(to, made))
        .and_then(|()| std::fs::rename(&tmp, to).map_err(|e| format!("{}: {e}", to.display())));
    if done.is_err() {
        // (The step that failed is the one said.)
        (w.tell)(copying::Told::Step("removing the half-made copy", false));
        if !clear_partial(&tmp) {
            w.left.borrow_mut().push(tmp);
        }
    }
    done
}

/// Copies `from` (holding `all`) to `to` (not there yet).
fn copy(from: &Path, to: &Path, how: How, all: Size, os: Os, w: &Watch) -> Result<(), String> {
    if how == How::Bundle && os == Os::Mac && cfg!(target_os = "macos") {
        return copying::by_tool(from, to, all, w);
    }
    copy_tree(from, to, Path::new(""), how, w, &mut Size::default())
}

fn copy_tree(from: &Path, to: &Path, rel: &Path, how: How, w: &Watch, done: &mut Size) -> Result<(), String> {
    let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let m = std::fs::symlink_metadata(from).map_err(|e| err(from, e))?;
    if m.file_type().is_symlink() {
        return copy_link(from, to);
    }
    if m.is_dir() {
        std::fs::create_dir(to).map_err(|e| err(to, e))?;
        let mut entries: Vec<_> = std::fs::read_dir(from).map_err(|e| err(from, e))?.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            let r = rel.join(e.file_name());
            if how == How::Data && skipped(&r) {
                continue;
            }
            copy_tree(&e.path(), &to.join(e.file_name()), &r, how, w, done)?;
        }
        let _ = std::fs::set_permissions(to, m.permissions());
        return Ok(());
    }
    copy_file(from, to, w, done)?;
    let _ = std::fs::set_permissions(to, m.permissions());
    done.files += 1;
    w.at(*done);
    Ok(())
}

/// A file piece by piece, so it can be stopped and says how far it is.
fn copy_file(from: &Path, to: &Path, w: &Watch, done: &mut Size) -> Result<(), String> {
    use std::io::{Read as _, Write as _};
    let read = |e: std::io::Error| format!("{}: {e}", from.display());
    let written = |e: std::io::Error| format!("{} could not be written there: {e}", from.display());
    let mut a = std::fs::File::open(from).map_err(read)?;
    let mut b = std::fs::File::create(to).map_err(written)?;
    let mut piece = vec![0u8; 1 << 18];
    loop {
        w.go_on()?;
        let n = a.read(&mut piece).map_err(read)?;
        if n == 0 {
            return Ok(());
        }
        b.write_all(&piece[..n]).map_err(written)?;
        done.bytes += n as u64;
        w.at(*done);
    }
}

/// A link copied as a link (Unix); elsewhere what it points to.
fn copy_link(from: &Path, to: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let target = std::fs::read_link(from).map_err(|e| format!("{}: {e}", from.display()))?;
        std::os::unix::fs::symlink(target, to).map_err(|e| format!("{}: {e}", to.display()))
    }
    #[cfg(not(unix))]
    {
        std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", from.display()))
    }
}

fn set_exec(p: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("{}: {e}", p.display()))
    }
    #[cfg(not(unix))]
    {
        let _ = p;
        Ok(())
    }
}

/// A Windows shortcut, made by the system's own shell object through PowerShell (present on
/// every Windows 10 and 11); not attempted elsewhere.
fn windows_shortcut(at: &Path, target: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("shortcuts are made on windows only".into());
    }
    let q = |p: &Path| p.display().to_string().replace('\'', "''");
    // The shell wants a `.lnk` name: made under it, then renamed to the temporary one.
    let lnk = at.with_extension("lnk");
    let dir = target.parent().map(q).unwrap_or_default();
    let cmd = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{dir}';$s.Save()",
        q(&lnk),
        q(target)
    );
    let st = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
        .status()
        .map_err(|e| format!("powershell: {e}"))?;
    if !st.success() {
        return Err("could not make the shortcut".into());
    }
    std::fs::rename(&lnk, at).map_err(|e| format!("{}: {e}", at.display()))
}

/// Deletes the things listed (a local install's, see [`Remembered::local_made`]): the program,
/// its plugins, shortcuts, the pointer file, then folders made for them if empty. Data and what was moved
/// aside are never touched. Returns what could not be removed.
pub fn remove(items: &[Made]) -> Vec<String> {
    let mut left = Vec::new();
    let order = [What::Program, What::Plugin, What::Shortcut, What::Pointer, What::Folder];
    for what in order {
        let mut of: Vec<&Made> = items.iter().filter(|m| m.what == what).collect();
        // A folder inside another goes first, so the outer one is empty when its turn comes.
        if what == What::Folder {
            of.sort_by_key(|m| std::cmp::Reverse(m.path.components().count()));
        }
        for m in of {
            if let Err(e) = remove_one(m) {
                left.push(e);
            }
        }
    }
    left
}

fn remove_one(m: &Made) -> Result<(), String> {
    let p = &m.path;
    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let err = |e: std::io::Error| format!("{}: {e}", p.display());
    if std::fs::symlink_metadata(p).is_err() {
        return Ok(());
    }
    // What goes with the packed app, in a folder named as tangents names it.
    let in_app = p.parent().and_then(Path::file_name).is_some_and(|d| d == APP_DIR);
    let packed = in_app && PACKED.iter().any(|n| p.file_name().is_some_and(|f| f == *n));
    match m.what {
        // Only what is named as tangents names it.
        What::Program if name.starts_with("tangents") || packed => {
            if p.is_dir() {
                std::fs::remove_dir_all(p).map_err(err)
            } else {
                std::fs::remove_file(p).map_err(err)
            }
        }
        What::Plugin if plugins::Format::names(p) => {
            if p.is_dir() {
                std::fs::remove_dir_all(p).map_err(err)
            } else {
                std::fs::remove_file(p).map_err(err)
            }
        }
        What::Shortcut if name.starts_with("tangents") && p.is_file() => std::fs::remove_file(p).map_err(err),
        What::Pointer if name == POINTER_FILE => std::fs::remove_file(p).map_err(err),
        // A folder only when emptied.
        What::Folder => match std::fs::remove_dir(p) {
            Ok(()) => Ok(()),
            Err(_) => Err(format!("{} is not empty: left as it is", p.display())),
        },
        _ => Err(format!("{} left as it is", p.display())),
    }
}

/// Opens the copy at `program` as a new app (macOS: `open -n`).
pub fn launch(program: &Path) -> Result<(), String> {
    let child = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-n").arg(program).spawn()
    } else {
        std::process::Command::new(program).spawn()
    };
    child.map(|_| ()).map_err(|e| format!("could not open {}: {e}", program.display()))
}

/// Writes `path` whole: to a temporary name beside it, then renamed over.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests;
