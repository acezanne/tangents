//! The portable data folder: a folder named [`DIR`] beside the app is its data folder instead of
//! the system's (see `model::project::default_root`). Beside the app is the folder holding the
//! executable, or on macOS, running from a bundle (`X.app/Contents/MacOS/…`), the folder holding
//! `X.app`. The folder must be there already (tangents never makes it) and writable; one that is
//! there but cannot be written to is passed over for the system's, and the app says so once.
//! The look-only instance's own folder (see `isolation`) still comes first.
//!
//! **Per computer.** On a portable folder the device choices (audio and MIDI devices, gamepads,
//! the export folder) differ from one computer to the next: they are kept apart in
//! `machines/<key>.json` (see [`MachinePrefs`]), the key a hash of the computer's name and
//! system ([`machine_key`]); the rest of the preferences are shared in `prefs.json`.

use crate::model::project::Prefs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The portable data folder's name.
pub const DIR: &str = "tangents-data";
/// The per-computer preferences' folder in the data folder.
pub const MACHINES_DIR: &str = "machines";

/// Which system a layout is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Other,
}

impl Os {
    pub fn this() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Other
        }
    }
}

/// What the rule decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// No portable folder: the system's.
    System,
    /// The portable folder.
    Portable(PathBuf),
    /// A portable folder that cannot be written to: the system's instead.
    Unwritable(PathBuf),
}

/// The folder the app stands in: the executable's, or on macOS the one holding its bundle.
pub fn beside(os: Os, exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if os == Os::Mac {
        let named = |p: &Path, n: &str| p.file_name().is_some_and(|f| f == n);
        let contents = dir.parent().filter(|c| named(dir, "MacOS") && named(c, "Contents"));
        let bundle = contents.and_then(Path::parent).filter(|b| b.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")));
        if let Some(b) = bundle {
            return b.parent().map(Path::to_path_buf);
        }
    }
    Some(dir.to_path_buf())
}

/// The rule, given the executable's path and how to tell whether a folder is there and
/// writable.
pub fn decide(os: Os, exe: Option<&Path>, is_dir: impl Fn(&Path) -> bool, writable: impl Fn(&Path) -> bool) -> Choice {
    let Some(stands) = exe.and_then(|e| beside(os, e)) else { return Choice::System };
    // The app as it is packed off macOS stands in `bin`, beside its `Resources`: its data folder
    // is beside those two (where `setup::plan_portable` puts it), or as ever beside the
    // executable.
    let packed = stands.parent().filter(|top| os != Os::Mac && stands.file_name().is_some_and(|n| n == "bin") && is_dir(&top.join("Resources")));
    let dir = packed.map(|top| top.join(DIR)).filter(|d| is_dir(d)).unwrap_or_else(|| stands.join(DIR));
    if !is_dir(&dir) {
        Choice::System
    } else if writable(&dir) {
        Choice::Portable(dir)
    } else {
        Choice::Unwritable(dir)
    }
}

/// Whether a file can be made (and removed) in `dir`.
pub(crate) fn can_write(dir: &Path) -> bool {
    let probe = dir.join(format!(".tangents-write-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// The rule for this run (decided once; never in tests, which keep to their own folders).
pub fn current() -> &'static Choice {
    static CHOICE: OnceLock<Choice> = OnceLock::new();
    CHOICE.get_or_init(|| {
        if cfg!(test) {
            return Choice::System;
        }
        let exe = std::env::current_exe().ok().map(|e| std::fs::canonicalize(&e).unwrap_or(e));
        decide(Os::this(), exe.as_deref(), Path::is_dir, can_write)
    })
}

/// The portable folder, when the rule applies.
pub fn root() -> Option<&'static Path> {
    match current() {
        Choice::Portable(p) => Some(p),
        _ => None,
    }
}

/// Whether `data` is the portable folder in use.
pub fn is(data: &Path) -> bool {
    root().is_some_and(|p| p == data)
}

/// Whether this run works on the portable folder (not the look-only instance's).
pub fn active() -> bool {
    root().is_some() && !crate::isolation::on()
}

/// What to say about the rule, the first time asked: only when a portable folder was passed
/// over.
pub fn notice() -> Option<String> {
    static SAID: AtomicBool = AtomicBool::new(false);
    let Choice::Unwritable(dir) = current() else { return None };
    (!crate::isolation::on() && !SAID.swap(true, Ordering::AcqRel))
        .then(|| format!("{} cannot be written to: the system's data folder is used instead", dir.display()))
}

/// FNV-1a, 64 bits: stable across builds and versions (std's hasher is not).
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The key of the computer named `host` running `os`: a hash, so the name is not written.
pub fn machine_key(host: &str, os: &str) -> String {
    let text = format!("tangents machine\0{}\0{os}", host.trim().to_lowercase());
    format!("{:016x}", fnv1a(text.as_bytes()))
}

/// This computer's name: `COMPUTERNAME` on Windows, the local host name on macOS (`scutil`,
/// steadier than `hostname`, which may follow the network), `/etc/hostname` elsewhere.
fn host_name() -> Option<String> {
    let run = |prog: &str, args: &[&str]| {
        let out = std::process::Command::new(prog).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let name = if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else if cfg!(target_os = "macos") {
        run("scutil", &["--get", "LocalHostName"]).or_else(|| run("hostname", &[]))
    } else {
        std::fs::read_to_string("/etc/hostname").or_else(|_| std::fs::read_to_string("/proc/sys/kernel/hostname")).ok()
    };
    name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// This computer's key (worked out once).
pub fn this_machine() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| machine_key(&host_name().unwrap_or_default(), std::env::consts::OS))
}

/// The preferences that belong to a computer, not to the folder: its devices and its folders.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachinePrefs {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub midi_outputs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_dir: Option<String>,
    pub audio: soundcraft_playback::AudioConfig,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub device_rate_as_is: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub midi_inputs_off: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dead_zone: Option<f32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub game_controller_off: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gamepad_keys_off: Vec<String>,
    #[serde(skip_serializing_if = "crate::model::rig::Rig::is_empty")]
    pub rig: crate::model::rig::Rig,
}

impl MachinePrefs {
    /// Takes the computer's part out of `p` (left at the defaults).
    pub fn take(p: &mut Prefs) -> MachinePrefs {
        let d = Prefs::default();
        MachinePrefs {
            midi_outputs: std::mem::replace(&mut p.midi_outputs, d.midi_outputs),
            export_dir: std::mem::replace(&mut p.export_dir, d.export_dir),
            audio: std::mem::replace(&mut p.audio, d.audio),
            device_rate_as_is: std::mem::replace(&mut p.device_rate_as_is, d.device_rate_as_is),
            midi_inputs_off: std::mem::replace(&mut p.midi_inputs_off, d.midi_inputs_off),
            dead_zone: std::mem::replace(&mut p.dead_zone, d.dead_zone),
            game_controller_off: std::mem::replace(&mut p.game_controller_off, d.game_controller_off),
            gamepad_keys_off: std::mem::replace(&mut p.gamepad_keys_off, d.gamepad_keys_off),
            rig: std::mem::replace(&mut p.rig, d.rig),
        }
    }

    /// Puts the computer's part into `p`.
    pub fn put(self, p: &mut Prefs) {
        p.midi_outputs = self.midi_outputs;
        p.export_dir = self.export_dir;
        p.audio = self.audio;
        p.device_rate_as_is = self.device_rate_as_is;
        p.midi_inputs_off = self.midi_inputs_off;
        p.dead_zone = self.dead_zone;
        p.game_controller_off = self.game_controller_off;
        p.gamepad_keys_off = self.gamepad_keys_off;
        p.rig = self.rig;
    }
}

/// The file of computer `key`'s preferences in data folder `data`.
pub fn machine_file(data: &Path, key: &str) -> PathBuf {
    data.join(MACHINES_DIR).join(format!("{key}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decide_with(os: Os, exe: &str, there: &[&str], writable: &[&str]) -> Choice {
        decide(os, Some(Path::new(exe)), |p| there.iter().any(|t| Path::new(t) == p), |p| writable.iter().any(|t| Path::new(t) == p))
    }

    #[test]
    fn the_folder_beside_the_app_on_each_system() {
        // macOS: from a bundle, beside the bundle; a bare executable, beside it.
        let mac = "/Volumes/Stick/tangents.app/Contents/MacOS/tangents";
        let at = "/Volumes/Stick/tangents-data";
        assert_eq!(decide_with(Os::Mac, mac, &[at], &[at]), Choice::Portable(at.into()));
        assert_eq!(beside(Os::Mac, Path::new("/Volumes/Stick/bin/tangents")), Some("/Volumes/Stick/bin".into()));
        assert_eq!(beside(Os::Mac, Path::new("/x/Contents/MacOS/tangents")), Some("/x/Contents/MacOS".into()), "not a .app");
        // Not inside the bundle.
        let inside = "/Volumes/Stick/tangents.app/Contents/MacOS/tangents-data";
        assert_eq!(decide_with(Os::Mac, mac, &[inside], &[inside]), Choice::System);
        // Windows and Linux: beside the executable (a bundle's layout means nothing there).
        let win = "E:/tangents/tangents.exe";
        assert_eq!(decide_with(Os::Windows, win, &["E:/tangents/tangents-data"], &["E:/tangents/tangents-data"]), Choice::Portable("E:/tangents/tangents-data".into()));
        let lin = "/media/u/stick/tangents/tangents";
        let lin_at = "/media/u/stick/tangents/tangents-data";
        assert_eq!(decide_with(Os::Other, lin, &[lin_at], &[lin_at]), Choice::Portable(lin_at.into()));
        assert_eq!(beside(Os::Other, Path::new(mac)), Some("/Volumes/Stick/tangents.app/Contents/MacOS".into()));
    }

    #[test]
    fn a_missing_or_unwritable_folder_leaves_the_systems() {
        let exe = "/opt/tangents/tangents";
        let at = "/opt/tangents/tangents-data";
        assert_eq!(decide_with(Os::Other, exe, &[], &[]), Choice::System, "never made");
        assert_eq!(decide_with(Os::Other, exe, &[at], &[]), Choice::Unwritable(at.into()));
        assert_eq!(decide(Os::Other, None, |_| true, |_| true), Choice::System, "no executable path");
    }

    #[test]
    fn the_look_only_instance_comes_first() {
        let portable = PathBuf::from("/Volumes/Stick/tangents-data");
        let own = PathBuf::from("/tmp/look");
        let data = || Some(portable.clone());
        assert_eq!(crate::isolation::resolve(Some(&own), true, data), Some(own.clone()));
        assert_eq!(crate::isolation::resolve(None, true, data), None);
        assert_eq!(crate::isolation::resolve(None, false, data), Some(portable.clone()));
        // Tests never take a portable folder.
        assert_eq!(current(), &Choice::System);
        assert!(!active() && notice().is_none());
    }

    #[test]
    fn a_machine_key_is_steady_and_hides_the_name() {
        let k = machine_key("Studio-Mac", "macos");
        assert_eq!(k, machine_key(" studio-mac\n", "macos"));
        assert_ne!(k, machine_key("studio-mac", "windows"));
        assert_ne!(k, machine_key("laptop", "macos"));
        assert_eq!(k.len(), 16);
        assert!(!k.contains("studio"));
        // Pinned: the same key in every build.
        assert_eq!(machine_key("", "linux"), machine_key("", "linux"));
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    fn listed(dir: &Path) -> Vec<String> {
        let mut all = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                all.extend(listed(&e.path()).into_iter().map(|n| format!("{name}/{n}")));
            } else {
                all.push(name);
            }
        }
        all.sort();
        all
    }

    fn with_devices(out: &str, rate: u32) -> Prefs {
        let mut p = Prefs { brick_lufs: true, midi_outputs: vec![out.into()], export_dir: Some(format!("/{out}")), dead_zone: Some(0.2), ..Prefs::default() };
        p.audio.output = Some(out.into());
        p.audio.sample_rate = Some(rate);
        p
    }

    #[test]
    fn each_computer_keeps_its_own_devices() {
        use crate::model::project::Store;
        let dir = crate::tempdir::TempDir::new("tangents-portable-machines");
        let a = Store::new(dir.to_path_buf()).on_machine(Some(machine_key("studio", "macos")));
        let b = Store::new(dir.to_path_buf()).on_machine(Some(machine_key("laptop", "windows")));
        a.write_prefs(&with_devices("desk", 48000)).unwrap();
        // The other computer shares the rest but none of the devices.
        let mut on_b = b.prefs();
        assert!(on_b.brick_lufs);
        assert_eq!((on_b.audio.output.as_deref(), on_b.midi_outputs.len(), on_b.export_dir.as_deref()), (None, 0, None));
        on_b.audio.output = Some("phones".into());
        on_b.brick_lufs = false;
        b.write_prefs(&on_b).unwrap();
        let on_a = a.prefs();
        assert_eq!(on_a.audio, with_devices("desk", 48000).audio, "its own devices back");
        assert_eq!((on_a.midi_outputs, on_a.dead_zone, on_a.brick_lufs), (vec!["desk".to_string()], Some(0.2), false), "the shared part is shared");
        assert_eq!(b.prefs().audio.output.as_deref(), Some("phones"));
        let files = listed(&dir);
        assert_eq!(files, [format!("machines/{}.json", machine_key("laptop", "windows")), format!("machines/{}.json", machine_key("studio", "macos")), "prefs.json".into()]);
        let shared = std::fs::read_to_string(dir.join("prefs.json")).unwrap();
        assert!(!shared.contains("desk") && !shared.contains("phones"), "no device in the shared file: {shared}");
    }

    #[test]
    fn old_prefs_load_unchanged_and_off_a_portable_folder_nothing_changes() {
        use crate::model::project::Store;
        // Prefs written as ever, before a computer had its own file: read whole on a portable
        // folder, and by the system's store exactly as written.
        let dir = crate::tempdir::TempDir::new("tangents-portable-old");
        let old = with_devices("desk", 44100);
        Store::new(dir.to_path_buf()).write_prefs(&old).unwrap();
        let before = std::fs::read_to_string(dir.join("prefs.json")).unwrap();
        assert_eq!(before, serde_json::to_string_pretty(&old).unwrap(), "the same file as before");
        assert_eq!(listed(&dir), ["prefs.json"], "and only it");
        let portable = Store::new(dir.to_path_buf()).on_machine(Some(machine_key("x", "macos")));
        assert_eq!(portable.prefs(), old);
        assert_eq!(Store::new(dir.to_path_buf()).prefs(), old);
    }
}
