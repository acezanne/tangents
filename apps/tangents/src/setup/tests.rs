//! Setup's tests. Everything they touch is in throwaway folders (`TempDir`: run them with
//! `TMPDIR` in the scratch folder); every place setup would write is one of [`Places`]' given
//! here, never the computer's own.

use super::*;
use crate::tempdir::TempDir;
use std::collections::HashMap;

fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let map: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
    move |k| map.get(k).cloned()
}

fn plenty(_: &Path) -> Option<u64> {
    Some(1 << 40)
}

fn little(_: &Path) -> Option<u64> {
    Some(1024)
}

/// The places of `os` laid out inside `base` (a Linux-like home for Windows too, so they can
/// be written), the app at `exe` under it.
fn places_in(base: &Path, os: Os, exe: &str) -> Places {
    let home = base.join("home");
    let b = |s: &str| base.join(s).display().to_string();
    let env = env_of(&[
        ("HOME", &b("home")),
        ("USERPROFILE", &b("home")),
        ("APPDATA", &b("home/AppData/Roaming")),
        ("LOCALAPPDATA", &b("home/AppData/Local")),
        ("XDG_DATA_HOME", &b("home/.local/share")),
        ("USER", "u"),
    ]);
    let mut p = Places::for_os(os, env, Some(base.join(exe)));
    if os == Os::Mac {
        p.programs = vec![base.join("Applications"), home.join("Applications")];
    }
    p.volume_roots = vec![base.join("Volumes")];
    p.free = plenty;
    p.fs = some_drive;
    p
}

fn write(p: &Path, s: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, s).unwrap();
}

/// A run nobody watches.
fn quiet() -> Watch<'static> {
    static GO: AtomicBool = AtomicBool::new(false);
    Watch::new(&|_| (), &GO)
}

fn some_drive(_: &Path) -> Option<Fs> {
    Some(Fs::Other)
}

// ---- the data folder ----------------------------------------------------------------------

#[test]
fn the_data_folder_portable_then_pointer_then_system() {
    let sys = Some(PathBuf::from("/sys/tangents"));
    let stick = PathBuf::from("/Volumes/Stick/tangents-data");
    let other = PathBuf::from("/Users/u/Music/tangents");
    let yes = |_: &Path| true;
    // Portable first: the pointer is not even read.
    let read = std::cell::Cell::new(false);
    let root = decide_root(
        &portable::Choice::Portable(stick.clone()),
        || {
            read.set(true);
            Some(other.clone())
        },
        yes,
        sys.clone(),
    );
    assert_eq!(root, Root::Portable(stick.clone()));
    assert!(!read.get(), "the pointer is not read when a portable folder is there");
    // Then the pointer, when its folder is usable.
    assert_eq!(decide_root(&portable::Choice::System, || Some(other.clone()), yes, sys.clone()), Root::Pointed(other.clone()));
    // An unwritable portable folder does not stop the pointer.
    assert_eq!(decide_root(&portable::Choice::Unwritable(stick), || Some(other.clone()), yes, sys.clone()), Root::Pointed(other.clone()));
    // Missing or unwritable: the system's, saying which.
    let no = |_: &Path| false;
    let r = decide_root(&portable::Choice::System, || Some(other.clone()), no, sys.clone());
    assert_eq!(r, Root::Unusable { pointed: other, system: sys.clone() });
    assert_eq!(r.path(), sys.as_deref());
    // No pointer: the system's.
    assert_eq!(decide_root(&portable::Choice::System, || None, yes, sys.clone()), Root::System(sys));
    // Tests never read a pointer: the owner's folder is the system's.
    assert_eq!(current(), &Root::System(crate::model::project::system_root()));
    assert!(notice().is_none());
    // The look-only instance's own folder still comes before all of it.
    let own = PathBuf::from("/tmp/look");
    assert_eq!(crate::isolation::resolve(Some(&own), true, || Some(PathBuf::from("/pointed"))), Some(own));
}

#[test]
fn the_pointer_file_names_a_folder_or_the_systems() {
    let dir = TempDir::new("tangents-setup-pointer");
    assert_eq!(read_pointer(&dir), None, "no file");
    let to = dir.join("elsewhere");
    write_pointer(&dir, Some(&to)).unwrap();
    assert_eq!(read_pointer(&dir), Some(to.clone()));
    // Pointed-to and usable once it is there and writable.
    assert!(!usable(&to));
    std::fs::create_dir_all(&to).unwrap();
    assert!(usable(&to));
    write_pointer(&dir, None).unwrap();
    assert_eq!(read_pointer(&dir), None, "null: the system's");
    std::fs::write(dir.join(POINTER_FILE), r#"{"data":"relative/path"}"#).unwrap();
    assert_eq!(read_pointer(&dir), None, "a relative path is not taken");
    std::fs::write(dir.join(POINTER_FILE), "garbage").unwrap();
    assert_eq!(read_pointer(&dir), None);
}

#[test]
fn an_owner_with_a_data_folder_counts_as_set_up() {
    let dir = TempDir::new("tangents-setup-first");
    let sys = dir.join("tangents");
    assert!(needs_setup(Some(&sys), false), "nothing there: first start");
    std::fs::create_dir_all(&sys).unwrap();
    assert!(needs_setup(Some(&sys), false), "an empty folder too");
    assert!(!needs_setup(Some(&sys), true), "never on a portable folder");
    assert!(!needs_setup(None, false), "no system folder: nothing to set up");
    for f in ["prefs.json", "projects", SETUP_FILE, POINTER_FILE] {
        let d = TempDir::new("tangents-setup-known");
        if f == "projects" {
            std::fs::create_dir_all(d.join(f)).unwrap();
        } else {
            std::fs::write(d.join(f), "{}").unwrap();
        }
        assert!(!needs_setup(Some(&d), false), "{f}: already set up");
    }
    // Tests never start on it.
    assert!(!first_start());
    // Remembered: closing without a choice is running from here on the system's folder.
    let r = Remembered::default();
    assert_eq!((r.choice, r.data.as_ref()), (Chosen::RunHere, None));
    r.write(&sys).unwrap();
    assert_eq!(Remembered::read(&sys), Some(r));
    assert!(!needs_setup(Some(&sys), false));
}

// ---- places on each system ------------------------------------------------------------------

#[test]
fn each_systems_places() {
    let mac = Places::for_os(Os::Mac, env_of(&[("HOME", "/Users/u")]), Some("/Users/u/Downloads/tangents.app/Contents/MacOS/tangents".into()));
    assert_eq!(mac.system_root, Some("/Users/u/Library/Application Support/tangents".into()));
    assert_eq!(mac.programs, [PathBuf::from("/Applications"), PathBuf::from("/Users/u/Applications")]);
    assert_eq!((mac.menu.as_ref(), mac.volume_roots.clone()), (None, vec![PathBuf::from("/Volumes")]));
    assert_eq!(mac.source(), Ok(PathBuf::from("/Users/u/Downloads/tangents.app")));
    assert_eq!(mac.beside(), Some("/Users/u/Downloads".into()));
    assert_eq!(mac.shown(Path::new("/Users/u/Music")), "~/Music");
    let bare = Places::for_os(Os::Mac, env_of(&[("HOME", "/Users/u")]), Some("/x/target/release/tangents".into()));
    assert!(bare.source().is_err(), "a bare executable is not a bundle");

    let win = Places::for_os(
        Os::Windows,
        env_of(&[
            ("USERPROFILE", r"C:\Users\u"),
            ("APPDATA", r"C:\Users\u\AppData\Roaming"),
            ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
            ("SystemDrive", "C:"),
        ]),
        Some(r"E:\tangents\tangents.exe".into()),
    );
    assert_eq!(win.system_root, Some(PathBuf::from(r"C:\Users\u\AppData\Roaming").join("tangents")));
    assert_eq!(win.programs, [PathBuf::from(r"C:\Users\u\AppData\Local").join("Programs")], "per user: no administrator");
    assert_eq!(win.menu, Some(PathBuf::from(r"C:\Users\u\AppData\Roaming").join("Microsoft").join("Windows").join("Start Menu").join("Programs")));
    assert_eq!(win.desktop, Some(PathBuf::from(r"C:\Users\u").join("Desktop")));
    assert_eq!(win.volume_roots.len(), 26);
    assert_eq!(win.system_drive, Some(PathBuf::from(r"C:\")));
    assert_eq!(win.source(), Ok(PathBuf::from(r"E:\tangents\tangents.exe")));

    let lin = Places::for_os(Os::Other, env_of(&[("HOME", "/home/u"), ("USER", "u")]), Some("/opt/t/tangents".into()));
    assert_eq!(lin.system_root, Some("/home/u/.local/share/tangents".into()));
    assert_eq!(lin.programs, [PathBuf::from("/home/u/.local/opt")]);
    assert_eq!(lin.menu, Some("/home/u/.local/share/applications".into()));
    assert_eq!(lin.volume_roots, ["/media/u", "/run/media/u", "/media", "/mnt"].map(PathBuf::from));
    // This computer's layout gives the data folder the app uses.
    let here = Places::for_os(Os::this(), |k| std::env::var(k).ok(), None);
    assert_eq!(here.system_root, crate::model::project::system_root());
    // In tests the computer's own places are never taken.
    assert!(Places::this().exe.is_none() && Places::this().home.is_none());
}

#[test]
fn drives_leave_out_the_system_and_hidden_ones() {
    let dir = TempDir::new("tangents-setup-drives");
    let vols = dir.join("Volumes");
    for d in ["Stick", "Card", ".hidden", "com.apple.TimeMachine.localsnapshots"] {
        std::fs::create_dir_all(vols.join(d)).unwrap();
    }
    std::os::unix::fs::symlink("/", vols.join("Macintosh HD")).unwrap();
    std::fs::write(vols.join("a file"), "").unwrap();
    let p = places_in(&dir, Os::Mac, "a/tangents.app/Contents/MacOS/tangents");
    assert_eq!(drives(&p), [vols.join("Card"), vols.join("Stick")]);
    // Linux: a mount folder listed as a root itself is not a drive of the one above it.
    let mut lin = places_in(&dir, Os::Other, "a/tangents");
    let user = dir.join("media/u");
    std::fs::create_dir_all(user.join("STICK")).unwrap();
    lin.volume_roots = vec![user.clone(), dir.join("media")];
    assert_eq!(drives(&lin), [user.join("STICK")]);
    // Windows: drive roots there are, not the system's.
    let mut win = places_in(&dir, Os::Windows, "a/tangents.exe");
    win.volume_roots = vec![dir.join("C"), dir.join("E"), dir.join("F")];
    win.system_drive = Some(dir.join("C"));
    std::fs::create_dir_all(dir.join("C")).unwrap();
    std::fs::create_dir_all(dir.join("E")).unwrap();
    assert_eq!(drives(&win), [dir.join("E")]);
    // None at all.
    let mut none = p.clone();
    none.volume_roots = vec![dir.join("nothing")];
    assert!(drives(&none).is_empty());
}

// ---- plans on each system -------------------------------------------------------------------

fn dests(plan: &Plan) -> Vec<String> {
    plan.steps
        .iter()
        .map(|s| match s {
            Step::Dir { path, .. } => format!("dir {}", path.display()),
            Step::Copy { to, how, .. } => format!("copy {how:?} {}", to.display()),
            Step::File { path, .. } => format!("file {}", path.display()),
            Step::Shortcut { path, .. } => format!("lnk {}", path.display()),
            Step::Pointer(d) => format!("pointer {:?}", d),
        })
        .collect()
}

#[test]
fn local_install_on_each_system() {
    let base = Path::new("/b");
    // macOS: the bundle into the program folder; no menu or desktop entries.
    let mac = places_in(base, Os::Mac, "dl/tangents.app/Contents/MacOS/tangents");
    let l = Local { program: base.join("Applications"), data: mac.system_root.clone().unwrap(), desktop: true, menu: true };
    let plan = plan_local(&l, &mac).unwrap();
    assert_eq!(dests(&plan), ["copy Bundle /b/Applications/tangents.app", "pointer None"]);
    assert_eq!(plan.program, Some("/b/Applications/tangents.app".into()));
    // Windows: a folder of its own, the shortcuts; another data folder is pointed to.
    let win = places_in(base, Os::Windows, "dl/tangents.exe");
    let prog = win.programs[0].clone();
    let l = Local { program: prog.clone(), data: "/b/Music/tangents".into(), desktop: true, menu: true };
    let plan = plan_local(&l, &win).unwrap();
    let exe = prog.join("tangents").join("tangents.exe");
    assert_eq!(
        dests(&plan),
        [
            format!("dir {}", prog.join("tangents").display()),
            format!("copy Plain {}", exe.display()),
            format!("lnk {}", win.menu.as_ref().unwrap().join("tangents.lnk").display()),
            "lnk /b/home/Desktop/tangents.lnk".into(),
            "dir /b/Music/tangents".into(),
            "pointer Some(\"/b/Music/tangents\")".into(),
        ]
    );
    let Step::Shortcut { target, .. } = &plan.steps[2] else { panic!() };
    assert_eq!(target, &exe);
    // Linux: a folder of its own, its icon, the menu entry; the desktop's only when asked.
    let lin = places_in(base, Os::Other, "dl/tangents");
    let l = Local { program: lin.programs[0].clone(), data: lin.system_root.clone().unwrap(), desktop: false, menu: true };
    let plan = plan_local(&l, &lin).unwrap();
    assert_eq!(
        dests(&plan),
        [
            "dir /b/home/.local/opt/tangents",
            "copy Plain /b/home/.local/opt/tangents/tangents",
            "file /b/home/.local/opt/tangents/tangents.png",
            "file /b/home/.local/share/applications/tangents.desktop",
            "pointer None",
        ]
    );
    let Step::File { bytes, exec, .. } = &plan.steps[3] else { panic!() };
    let entry = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        entry.contains("Exec=\"/b/home/.local/opt/tangents/tangents\"") && entry.contains("Icon=/b/home/.local/opt/tangents/tangents.png") && !exec
    );
    let l = Local { desktop: true, menu: false, ..l };
    let plan = plan_local(&l, &lin).unwrap();
    assert!(matches!(plan.steps.last(), Some(Step::Pointer(None))));
    assert!(matches!(&plan.steps[3], Step::File { path, exec: true, .. } if path == Path::new("/b/home/Desktop/tangents.desktop")));
}

#[test]
fn portable_and_run_from_here_on_each_system() {
    let base = Path::new("/b");
    for (os, exe, name, how) in [
        (Os::Mac, "dl/tangents.app/Contents/MacOS/tangents", "tangents.app", How::Bundle),
        (Os::Windows, "dl/tangents.exe", "tangents.exe", How::Plain),
        (Os::Other, "dl/tangents", "tangents", How::Plain),
    ] {
        let p = places_in(base, os, exe);
        let pt = Portable { at: "/b/Volumes/Stick".into(), copy_from: Some("/b/data".into()) };
        let plan = plan_portable(&pt, &p).unwrap();
        assert_eq!(
            dests(&plan),
            [
                "dir /b/Volumes/Stick/tangents".to_string(),
                format!("copy {how:?} /b/Volumes/Stick/tangents/{name}"),
                "copy Data /b/Volumes/Stick/tangents/tangents-data".into()
            ],
            "{os:?}"
        );
        // The copy's data folder is beside its app: the portable rule takes it.
        let placed = plan.program.clone().unwrap();
        let exe_in = if os == Os::Mac { placed.join("Contents/MacOS/tangents") } else { placed };
        assert_eq!(portable::beside(os, &exe_in).map(|b| b.join(DIR)), Some("/b/Volumes/Stick/tangents/tangents-data".into()), "{os:?}");
        let fresh = plan_portable(&Portable { copy_from: None, ..pt }, &p).unwrap();
        assert_eq!(dests(&fresh)[2], "dir /b/Volumes/Stick/tangents/tangents-data");
        // Running from here.
        assert_eq!(dests(&plan_here(&Here::ThisFolder, &p).unwrap()), ["dir /b/dl/tangents-data"], "{os:?}");
        assert_eq!(dests(&plan_here(&Here::System, &p).unwrap()), ["pointer None"]);
        assert_eq!(dests(&plan_here(&Here::Other("/b/x".into()), &p).unwrap()), ["dir /b/x", "pointer Some(\"/b/x\")"]);
    }
    // Both ticked: a plan each, the local program the one to open.
    let p = places_in(base, Os::Other, "dl/tangents");
    let r = Request {
        local: Some(Local { program: "/b/opt".into(), data: p.system_root.clone().unwrap(), desktop: false, menu: false }),
        plugins: Vec::new(),
        portable: Some(Portable { at: "/b/Volumes/Stick".into(), copy_from: None }),
        here: Here::ThisFolder,
    };
    let both = plans(&r, &p).unwrap();
    assert_eq!(both[0].1.program, Some("/b/opt/tangents/tangents".into()));
    assert_eq!(both.iter().map(|(kind, plan)| (*kind, plan.steps.len())).collect::<Vec<_>>(), [("local", 3), ("portable", 3)]);
    assert_eq!(r.chosen(), Chosen::LocalAndPortable);
    assert_eq!(Request::default().chosen(), Chosen::RunHere);
}

// ---- checks ---------------------------------------------------------------------------------

#[test]
fn unwritable_places_and_too_little_space_are_said() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new("tangents-setup-checks");
    write(&dir.join("dl/tangents"), &"x".repeat(4096));
    let mut p = places_in(&dir, Os::Other, "dl/tangents");
    let locked = dir.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let l = Local { program: locked.join("opt"), data: p.system_root.clone().unwrap(), desktop: false, menu: false };
    let plan = plan_local(&l, &p).unwrap();
    let why = problems(&plan, &p);
    assert_eq!(why, [format!("{} cannot be written to", locked.display())]);
    // Room, but too little space.
    let l = Local { program: dir.join("opt"), ..l };
    let plan = plan_local(&l, &p).unwrap();
    assert!(problems(&plan, &p).is_empty());
    assert_eq!(need(&plan).size.bytes, 4096);
    p.free = little;
    let why = problems(&plan, &p);
    assert!(why.len() == 1 && why[0].starts_with("not enough free space: needs 9 mb"), "{why:?}");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(mb(5 * 1024 * 1_048_576), "5.0 gb");
}

#[test]
fn a_data_copy_leaves_one_computers_things_behind() {
    let dir = TempDir::new("tangents-setup-data");
    let src = dir.join("data");
    for f in [
        "prefs.json",
        "projects/a/tangents.json",
        "projects/a/tangents.lock",
        "projects/a/tangents.json.tmp",
        "machines/k.json",
        "logs/tangents.log",
        SETUP_FILE,
        POINTER_FILE,
        "kits/k/kit.json",
    ] {
        write(&src.join(f), "x");
    }
    let to = dir.join("stick/tangents-data");
    let plan = Plan { steps: vec![Step::Copy { from: src.clone(), to: to.clone(), how: How::Data, what: What::Data }], program: None };
    assert_eq!(need(&plan).size, Size { bytes: 3, files: 3 });
    let out = run(&plan, Os::Other, None, false, &quiet());
    assert_eq!(out.error, None);
    let mut got: Vec<String> = Vec::new();
    for e in walk(&to) {
        got.push(e.strip_prefix(&to).unwrap().display().to_string());
    }
    got.sort();
    assert_eq!(got, ["kits/k/kit.json", "prefs.json", "projects/a/tangents.json"]);
    assert_eq!(out.made, [Made { path: to.clone(), what: What::Data }]);
    // The source is as it was.
    assert!(src.join("machines/k.json").exists() && src.join("logs/tangents.log").exists());
    // Copying data again over a folder that is there is never "the same".
    assert_eq!(conflicts(&plan), [to]);
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(p).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

// ---- doing it -------------------------------------------------------------------------------

#[test]
fn a_copy_is_all_or_nothing_and_never_overwrites() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new("tangents-setup-copy");
    let src = dir.join("src");
    write(&src.join("a"), "a");
    write(&src.join("b/unreadable"), "b");
    std::fs::set_permissions(src.join("b/unreadable"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let to = dir.join("out/thing");
    let plan = Plan { steps: vec![Step::Copy { from: src.clone(), to: to.clone(), how: How::Plain, what: What::Program }], program: None };
    let out = run(&plan, Os::Other, None, false, &quiet());
    assert!(out.error.is_some(), "a file that cannot be read stops it");
    assert!(!to.exists(), "nothing half made in its place");
    let left: Vec<_> = std::fs::read_dir(dir.join("out")).unwrap().flatten().collect();
    assert!(left.is_empty(), "the temporary copy is cleared: {left:?}");
    assert!(out.made.is_empty());
    std::fs::set_permissions(src.join("b/unreadable"), std::fs::Permissions::from_mode(0o644)).unwrap();

    // Something different there: refused, untouched.
    write(&to.join("mine"), "the owner's");
    assert_eq!(conflicts(&plan), std::slice::from_ref(&to));
    let out = run(&plan, Os::Other, None, false, &quiet());
    assert!(out.error.as_deref().is_some_and(|e| e.contains("is there already")));
    assert_eq!(std::fs::read_to_string(to.join("mine")).unwrap(), "the owner's");
    // With the owner's say-so it is moved aside, kept, and the copy takes its place.
    let out = run(&plan, Os::Other, None, true, &quiet());
    assert_eq!(out.error, None);
    assert!(to.join("a").exists() && !to.join("mine").exists());
    let aside = out.made.iter().find(|m| m.what == What::MovedAside).unwrap();
    assert!(aside.path.file_name().unwrap().to_string_lossy().starts_with("thing (old "));
    assert_eq!(std::fs::read_to_string(aside.path.join("mine")).unwrap(), "the owner's");
    // The same thing there already: nothing to do, nothing in the way.
    assert!(conflicts(&plan).is_empty());
    let again = run(&plan, Os::Other, None, false, &quiet());
    assert_eq!(again, Outcome::default());
}

#[test]
fn run_from_here_in_this_folder_makes_the_portable_folder() {
    let dir = TempDir::new("tangents-setup-here");
    write(&dir.join("app/tangents"), "exe");
    let p = places_in(&dir, Os::Other, "app/tangents");
    let exe = dir.join("app/tangents");
    let is_dir = |q: &Path| q.is_dir();
    assert_eq!(portable::decide(Os::Other, Some(&exe), is_dir, portable::can_write), portable::Choice::System);
    let out = run(&plan_here(&Here::ThisFolder, &p).unwrap(), Os::Other, p.system_root.as_deref(), false, &quiet());
    assert_eq!(out.error, None);
    let made = dir.join("app").join(DIR);
    assert!(made.is_dir());
    assert_eq!(portable::decide(Os::Other, Some(&exe), is_dir, portable::can_write), portable::Choice::Portable(made));
    assert!(p.system_root.as_ref().is_none_or(|s| !s.exists()), "nothing written in the system's folder");
}

#[test]
fn a_local_install_is_recorded_and_removed_leaving_the_owners_files() {
    let dir = TempDir::new("tangents-setup-remove");
    write(&dir.join("dl/tangents"), "exe");
    let mut p = places_in(&dir, Os::Other, "dl/tangents");
    p.desktop = Some(dir.join("home/Desktop"));
    let sys = p.system_root.clone().unwrap();
    let data = dir.join("Music/tangents");
    let l = Local { program: p.programs[0].clone(), data: data.clone(), desktop: true, menu: true };
    let plan = plan_local(&l, &p).unwrap();
    // A desktop entry of the owner's own is in the way: moved aside, kept.
    write(&dir.join("home/Desktop/tangents.desktop"), "the owner's own");
    assert_eq!(conflicts(&plan), [dir.join("home/Desktop/tangents.desktop")]);
    let out = run(&plan, Os::Other, Some(&sys), true, &quiet());
    assert_eq!(out.error, None);
    let prog = dir.join("home/.local/opt/tangents/tangents");
    assert_eq!(std::fs::read_to_string(&prog).unwrap(), "exe");
    assert_eq!(read_pointer(&sys), Some(data.clone()));
    let mut r = Remembered { choice: Chosen::Local, data: Some(data.clone()), installs: Vec::new() };
    r.installs.push(Install { kind: "local".into(), when: "now".into(), made: out.made.clone() });
    r.write(&sys).unwrap();
    let r = Remembered::read(&sys).unwrap();
    let listed = r.local_made();
    let kinds: Vec<What> = listed.iter().map(|m| m.what).collect();
    assert_eq!(kinds, [What::Folder, What::Program, What::Shortcut, What::Shortcut, What::Shortcut, What::Pointer], "{listed:?}");
    assert!(!listed.iter().any(|m| m.path == data), "data is never listed");
    // Something of the owner's put in the program's folder keeps the folder.
    write(&data.join("projects/p/tangents.json"), "work");
    let left = remove(&listed);
    assert!(left.is_empty(), "{left:?}");
    for m in &listed {
        assert!(!m.path.exists(), "{} removed", m.path.display());
    }
    assert!(data.join("projects/p/tangents.json").exists(), "the owner's data stays");
    let aside = out.made.iter().find(|m| m.what == What::MovedAside).unwrap();
    assert_eq!(std::fs::read_to_string(&aside.path).unwrap(), "the owner's own", "what was moved aside stays");
    assert_eq!(read_pointer(&sys), None);
    // Only tangents' own names are removed, and a folder only when empty.
    let mine = dir.join("keep/notes.txt");
    write(&mine, "x");
    let refused = remove(&[Made { path: mine.clone(), what: What::Program }, Made { path: dir.join("keep"), what: What::Folder }]);
    assert_eq!(refused.len(), 2);
    assert!(mine.exists());
}

/// The app as it is packed off macOS (the executable in `bin`, the sounds, device data and
/// licences beside it) is installed and copied whole: the bundled instruments are not left
/// silent, the licence travels with the program, and removing the install removes all of it.
#[test]
fn the_packed_app_is_installed_and_copied_with_its_sounds_and_licences() {
    let dir = TempDir::new("tangents-setup-packed");
    write(&dir.join("dl/tangents/bin/tangents"), "exe");
    write(&dir.join("dl/tangents/Resources/samples/gm/bank.sf2"), "sounds");
    write(&dir.join("dl/tangents/LICENSE"), "licence");
    write(&dir.join("dl/tangents/ATTRIBUTION.md"), "credits");
    write(&dir.join("dl/tangents/tangents-data/projects/p/tangents.json"), "the owner's work");
    let p = places_in(&dir, Os::Other, "dl/tangents/bin/tangents");
    assert_eq!(p.packed(), Some(dir.join("dl/tangents")));
    let sys = p.system_root.clone().unwrap();
    let l = Local { program: p.programs[0].clone(), data: sys.clone(), desktop: false, menu: false };
    let out = run(&plan_local(&l, &p).unwrap(), Os::Other, Some(&sys), true, &quiet());
    assert_eq!(out.error, None);
    let app = dir.join("home/.local/opt/tangents");
    assert_eq!(std::fs::read_to_string(app.join("bin/tangents")).unwrap(), "exe");
    assert_eq!(std::fs::read_to_string(app.join("Resources/samples/gm/bank.sf2")).unwrap(), "sounds", "where the app looks for them");
    assert!(app.join("LICENSE").is_file() && app.join("ATTRIBUTION.md").is_file());
    assert!(!app.join("tangents-data").exists(), "the owner's data is not part of the program");
    let listed: Vec<Made> = out.made.iter().filter(|m| matches!(m.what, What::Program | What::Folder)).cloned().collect();
    let left = remove(&listed);
    assert!(left.is_empty() && !app.exists(), "removed whole: {left:?}");
    // A portable copy: the same, with its data folder beside `bin` and `Resources`, where the
    // copy then finds it.
    let pt = Portable { at: dir.join("Volumes/stick"), copy_from: None };
    std::fs::create_dir_all(&pt.at).unwrap();
    let plan = plan_portable(&pt, &p).unwrap();
    let out = run(&plan, Os::Other, Some(&sys), true, &quiet());
    assert_eq!(out.error, None);
    let top = dir.join("Volumes/stick/tangents");
    assert_eq!(plan.program, Some(top.join("bin/tangents")));
    assert!(top.join("Resources/samples/gm/bank.sf2").is_file() && top.join("LICENSE").is_file() && top.join("tangents-data").is_dir());
    let choice = crate::portable::decide(Os::Other, plan.program.as_deref(), Path::is_dir, |_| true);
    assert_eq!(choice, crate::portable::Choice::Portable(top.join("tangents-data")));
    // A bare executable (a build run from its checkout) is copied alone, as before.
    write(&dir.join("build/tangents"), "exe");
    let bare = places_in(&dir, Os::Other, "build/tangents");
    assert_eq!(bare.packed(), None);
}

/// A macOS bundle is copied exactly (links, permissions, extended attributes): its ad-hoc
/// signature still holds.
#[test]
fn a_bundle_copy_keeps_its_signature() {
    if !cfg!(target_os = "macos") || !Path::new("/usr/bin/codesign").exists() {
        return;
    }
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;
    let dir = TempDir::new("tangents-setup-bundle");
    let app = dir.join("dl/tangents.app");
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::copy("/usr/bin/true", macos.join("tangents")).unwrap();
    std::fs::set_permissions(macos.join("tangents"), std::fs::Permissions::from_mode(0o755)).unwrap();
    write(
        &app.join("Contents/Info.plist"),
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>tangents</string><key>CFBundleIdentifier</key><string>audio.tangents.test</string></dict></plist>",
    );
    write(&app.join("Contents/Resources/samples/a.txt"), "a");
    std::os::unix::fs::symlink("samples/a.txt", app.join("Contents/Resources/link.txt")).unwrap();
    let ok = |c: &mut Command| c.status().is_ok_and(|s| s.success());
    let _ = ok(Command::new("xattr").args(["-w", "audio.tangents.test", "kept"]).arg(app.join("Contents/Resources/samples/a.txt")));
    if !ok(Command::new("codesign").args(["--force", "-s", "-"]).arg(&app)) {
        return;
    }
    assert!(ok(Command::new("codesign").arg("-v").arg(&app)));
    let p = places_in(&dir, Os::Mac, "dl/tangents.app/Contents/MacOS/tangents");
    let l = Local { program: dir.join("Applications"), data: p.system_root.clone().unwrap(), desktop: false, menu: false };
    let plan = plan_local(&l, &p).unwrap();
    let out = run(&Plan { steps: plan.steps[..1].to_vec(), program: None }, Os::Mac, None, false, &quiet());
    assert_eq!(out.error, None);
    let copy = dir.join("Applications/tangents.app");
    assert!(ok(Command::new("codesign").arg("-v").arg(&copy)), "the copy's signature is valid");
    assert!(std::fs::symlink_metadata(copy.join("Contents/Resources/link.txt")).unwrap().file_type().is_symlink());
    let mode = std::fs::metadata(copy.join("Contents/MacOS/tangents")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    let attr = Command::new("xattr").args(["-p", "audio.tangents.test"]).arg(copy.join("Contents/Resources/samples/a.txt")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&attr.stdout).trim(), "kept");
    // Copied again: the same, nothing to do.
    assert!(conflicts(&plan).is_empty());
}

// ---- under way ------------------------------------------------------------------------------

use super::copying::{FAT32_MAX as LARGEST, Meter, STALL, Told, by_tool, fs_in_mounts, partial_name, partial_pid};
use std::time::{Duration, Instant};

fn one_copy(from: &Path, to: &Path) -> Plan {
    Plan {
        steps: vec![
            Step::Dir { path: to.parent().unwrap().to_path_buf(), what: What::Folder },
            Step::Copy { from: from.to_path_buf(), to: to.to_path_buf(), how: How::Plain, what: What::Program },
        ],
        program: None,
    }
}

#[test]
fn the_meter_counts_by_bytes_and_says_a_slow_drive_and_a_stall() {
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    let total = Size { bytes: 100_000_000, files: 1000 };
    let mut m = Meter::new(total, t0);
    m.step(true, t0);
    assert_eq!((m.fraction(), m.stalled(at(1)), m.slow(at(1))), (0.0, None, None));
    m.at(Size { bytes: 25_000_000, files: 100 }, at(20));
    assert!((m.fraction() - 0.25).abs() < 1e-6);
    // Mostly small files: far more than three times as long to go.
    let left = m.slow(at(20)).unwrap();
    assert!(left > 100.0 && left < 300.0, "{left}");
    assert_eq!(m.stalled(at(20) + STALL / 2), None);
    assert!(m.stalled(at(20) + STALL).is_some());
    m.wait_on(at(60));
    assert_eq!(m.stalled(at(61)), None, "waited on");
    assert!(m.stalled(at(60) + STALL).is_some());
    // The same again is not progress; checking does not write, so it does not stall.
    m.at(Size { bytes: 25_000_000, files: 100 }, at(95));
    assert!(m.stalled(at(96)).is_some());
    m.step(false, at(96));
    assert_eq!(m.stalled(at(900)), None);
    // Never past the end; a fast drive is not called slow.
    m.at(Size { bytes: 200_000_000, files: 2000 }, at(97));
    assert_eq!((m.fraction(), m.done), (1.0, total));
    let mut fast = Meter::new(total, t0);
    fast.at(Size { bytes: 60_000_000, files: 600 }, at(6));
    assert_eq!(fast.slow(at(6)), None);
    assert_eq!(Meter::new(Size::default(), t0).fraction(), 0.0);
}

#[test]
fn a_run_says_its_steps_and_every_byte() {
    let dir = TempDir::new("tangents-setup-told");
    write(&dir.join("src/a"), "aaaa");
    write(&dir.join("src/b/c"), "cc");
    let told = std::cell::RefCell::new(Vec::new());
    let (tell, stop) = (|t: Told| told.borrow_mut().push(t), AtomicBool::new(false));
    let out = run(&one_copy(&dir.join("src"), &dir.join("stick/tangents/thing")), Os::Other, None, false, &Watch::new(&tell, &stop));
    assert_eq!(out.error, None);
    let told = told.into_inner();
    let steps: Vec<&str> = told.iter().filter_map(|t| if let Told::Step(s, _) = t { Some(*s) } else { None }).collect();
    assert_eq!(steps, ["making folders", "copying the app", "checking"]);
    let done: Vec<Size> = told.iter().filter_map(|t| if let Told::Done(s) = t { Some(*s) } else { None }).collect();
    assert!(done.windows(2).all(|w| w[0].bytes <= w[1].bytes && w[0].files <= w[1].files));
    assert_eq!(done.last(), Some(&Size { bytes: 6, files: 2 }));
}

#[test]
fn cancelled_the_half_made_copy_and_the_folder_made_for_it_go() {
    let dir = TempDir::new("tangents-setup-cancel");
    for i in 0..5 {
        write(&dir.join(format!("src/{i}")), "some bytes");
    }
    std::fs::create_dir_all(dir.join("stick")).unwrap();
    let stop = AtomicBool::new(false);
    let seen = std::cell::Cell::new(false);
    let tell = |t: Told| {
        if matches!(t, Told::Done(s) if s.files == 2) {
            let half = dir.join("stick/tangents").join(partial_name("thing", std::process::id()));
            seen.set(half.exists());
            stop.store(true, Ordering::Relaxed);
        }
    };
    let out = run(&one_copy(&dir.join("src"), &dir.join("stick/tangents/thing")), Os::Other, None, false, &Watch::new(&tell, &stop));
    assert_eq!((out.error.as_deref(), out.made.len(), out.left.len()), (Some(CANCELLED), 0, 0));
    assert!(seen.get(), "it was under way");
    assert_eq!(std::fs::read_dir(dir.join("stick")).unwrap().count(), 0);
}

/// What an earlier run left half made goes, only that, and not one a live tangents is making.
#[test]
fn a_stale_half_made_copy_is_cleared_and_a_live_one_left_alone() {
    let dir = TempDir::new("tangents-setup-stale");
    write(&dir.join("src/a"), "a");
    let top = dir.join("stick/tangents");
    let (stale, live) = (partial_name("tangents.app", 4711), partial_name("tangents.app", 4712));
    let others = ["tangents.app.tangents-partial-4711", ".x.tangents-partial-", ".x.tangents-partial-47a", ".tangents-partial-4711"];
    for n in others.iter().copied().chain([stale.as_str(), live.as_str()]) {
        write(&top.join(n).join("half"), "x");
    }
    let above = dir.join("stick").join(&stale);
    write(&above, "outside the target folder");
    let mut w = quiet();
    w.alive = &|pid| pid == 4712;
    let out = run(&one_copy(&dir.join("src"), &top.join("thing")), Os::Other, None, false, &w);
    assert_eq!(out.error, None);
    assert_eq!(out.cleared, [top.join(&stale)]);
    assert!(!top.join(&stale).exists() && top.join(&live).exists() && above.exists());
    assert!(others.iter().all(|n| top.join(n).exists()));
    assert_eq!((partial_pid(&stale), partial_pid("notes")), (Some(4711), None));
}

#[test]
fn a_file_too_large_for_the_drive_and_too_little_space_are_refused() {
    let dir = TempDir::new("tangents-setup-large");
    write(&dir.join("dl/tangents"), "exe");
    let song = dir.join("data/projects/a/long take.wav");
    write(&song, "");
    // (Sparse: it takes no room.)
    std::fs::File::options().write(true).open(&song).unwrap().set_len(LARGEST + 1).unwrap();
    let mut p = places_in(&dir, Os::Other, "dl/tangents");
    let pt = Portable { at: dir.join("Volumes/stick"), copy_from: Some(dir.join("data")) };
    let plan = plan_portable(&pt, &p).unwrap();
    assert!(problems(&plan, &p).is_empty() && slow_words(&plan, &p).is_none());
    p.fs = |_| Some(Fs::ExFat);
    assert!(problems(&plan, &p).is_empty() && slow_words(&plan, &p).unwrap().contains("exfat"));
    p.fs = |_| Some(Fs::Fat32);
    let why = problems(&plan, &p);
    assert!(why.len() == 1 && why[0].contains("long take.wav") && why[0].contains("4 gb"), "{why:?}");
    p.fs = some_drive;
    p.free = little;
    assert!(problems(&plan, &p)[0].starts_with("not enough free space"));
}

#[test]
fn a_drives_format_is_read_from_the_mounts() {
    let mac = "/dev/disk3s1s1 on / (apfs, sealed, local)\n/dev/disk4s1 on /Volumes/MY STICK (msdos, local, nodev)\n/dev/disk5s1 on /Volumes/CARD (exfat, local)";
    let of = |at: &str| fs_in_mounts(mac, Path::new(at));
    assert_eq!((of("/Volumes/MY STICK/tangents"), of("/Volumes/CARD"), of("/Users/u")), (Some(Fs::Fat32), Some(Fs::ExFat), Some(Fs::Other)));
    let linux = "/dev/sda1 / ext4 rw 0 0\n/dev/sdb1 /media/u/MY\\040STICK vfat rw 0 0";
    assert_eq!(fs_in_mounts(linux, Path::new("/media/u/MY STICK/x")), Some(Fs::Fat32));
}

/// The system's copy tool ends with the copy: stopped, it is gone, and what it made too; it
/// failing says which file.
#[test]
fn the_copy_tool_never_outlives_the_copy() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new("tangents-setup-tool");
    let tool = dir.join("tool");
    let made = |script: &str| {
        write(&tool, &format!("#!/bin/sh\n{script}\n"));
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    write(&dir.join("src"), "0123456789");
    let to = dir.join(partial_name("x", 1));
    made(&format!("mkdir \"$2\"; printf 01234 > \"$2/half\"; echo $$ > '{}'; exec sleep 60", dir.join("pid").display()));
    let stop = AtomicBool::new(false);
    let all = Size { bytes: 10, files: 1 };
    let half = std::cell::Cell::new(false);
    let tell = |t: Told| {
        if matches!(t, Told::Done(s) if s.bytes == 5) && dir.join("pid").exists() {
            half.set(true);
            stop.store(true, Ordering::Relaxed);
        }
    };
    let mut w = Watch::new(&tell, &stop);
    w.tool.clone_from(&tool);
    assert_eq!(by_tool(&dir.join("src"), &to, all, &w), Err(CANCELLED.into()));
    assert!(half.get() && !to.exists(), "read off what is there, then removed");
    let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
    let there = std::process::Command::new("kill").args(["-0", pid.trim()]).stderr(std::process::Stdio::null()).status().unwrap();
    assert!(!there.success(), "the tool is gone");
    // Failing: the file is named, by the name it has here.
    stop.store(false, Ordering::Relaxed);
    made("echo \"ditto: $2/a.wav: No space left on device\" >&2; exit 1");
    let e = by_tool(&dir.join("src"), &to, all, &w).unwrap_err();
    assert_eq!(e, format!("{}/a.wav: No space left on device", dir.join("src").display()));
}

/// Each system's plugin folders: Audio Units on macOS only, a folder of the owner's own
/// wherever the system has one, and on Windows the shared folders first, passed over for the
/// owner's when they cannot be written to.
#[test]
fn plugin_folders_are_the_systems_own() {
    use plugins::Format;
    let mac = Places::for_os(Os::Mac, env_of(&[("HOME", "/Users/u")]), None);
    assert_eq!(mac.plugin_formats(), Format::ALL);
    let first = |p: &Places, f: Format| p.plugin_folders.iter().find(|(g, _)| *g == f).map(|(_, d)| d.clone()).unwrap();
    for f in Format::ALL {
        assert!(first(&mac, f).starts_with("/Users/u/Library/Audio/Plug-Ins"), "{f:?}: the owner's own first");
    }
    let lin = Places::for_os(Os::Other, env_of(&[("HOME", "/home/u")]), None);
    assert_eq!(lin.plugin_formats(), [Format::Clap, Format::Vst3]);

    let dir = TempDir::new("tangents-setup-plugin-folders");
    let b = |s: &str| dir.join(s).display().to_string();
    let win = Places::for_os(Os::Windows, env_of(&[("COMMONPROGRAMFILES", &b("Common Files")), ("LOCALAPPDATA", &b("Local"))]), None);
    assert_eq!(win.plugin_formats(), [Format::Clap, Format::Vst3]);
    std::fs::create_dir_all(dir.join("Local")).unwrap();
    std::fs::create_dir_all(dir.join("Common Files")).unwrap();
    assert!(win.default_plugin_folder(Format::Vst3).unwrap().starts_with(dir.join("Common Files")), "shared, where it can be written to");
    // The shared folder closed to this user, as it is without an administrator.
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(dir.join("Common Files"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let own = win.default_plugin_folder(Format::Vst3).unwrap();
    std::fs::set_permissions(dir.join("Common Files"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(own.starts_with(dir.join("Local")), "else the owner's own");
}

/// The plugins a local install places: each format into its folder from the app's own
/// resources; one of an older build there is moved aside under a name no host scans, another
/// maker's plugins are left alone, and removing the install removes only tangents' own.
#[test]
fn plugins_are_placed_with_a_local_install_and_removed_with_it() {
    use plugins::{Format, PluginAt, plan_plugins};
    let dir = TempDir::new("tangents-setup-plugins");
    write(&dir.join("dl/tangents/bin/tangents"), "exe");
    write(&dir.join("dl/tangents/Resources/plugins/tangents.clap"), "the clap plugin");
    write(&dir.join("dl/tangents/Resources/plugins/tangents.vst3/Contents/x86_64-linux/tangents.so"), "the vst3 plugin");
    let p = places_in(&dir, Os::Other, "dl/tangents/bin/tangents");
    let sys = p.system_root.clone().unwrap();
    assert!(p.plugin(Format::Clap).is_some() && p.plugin(Format::Vst3).is_some() && p.plugin(Format::Au).is_none());
    let at = |format: Format| PluginAt { format, folder: p.default_plugin_folder(format).unwrap() };
    // A format this copy does not carry is refused, not passed over in silence.
    assert!(plan_plugins(&[PluginAt { format: Format::Au, folder: dir.join("au") }], &p).is_err());

    let r = Request {
        local: Some(Local { program: p.programs[0].clone(), data: sys.clone(), desktop: false, menu: false }),
        plugins: vec![at(Format::Clap), at(Format::Vst3)],
        ..Request::default()
    };
    let parts = plans(&r, &p).unwrap();
    assert_eq!(parts.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), ["local", PLUGINS]);
    assert!(
        plans(&Request { local: None, portable: Some(Portable { at: dir.join("stick"), copy_from: None }), ..r.clone() }, &p)
            .unwrap()
            .iter()
            .all(|(k, _)| *k != PLUGINS),
        "only with a local install"
    );
    let plan = &parts[1].1;
    assert!(problems(plan, &p).is_empty(), "{:?}", problems(plan, &p));

    // An older build's plugin and another maker's are in the clap folder already.
    let clap = dir.join("home/.clap");
    write(&clap.join("tangents.clap"), "an older build");
    write(&clap.join("other.clap"), "another maker's");
    assert_eq!(conflicts(plan), [clap.join("tangents.clap")]);
    let out = run(plan, Os::Other, Some(&sys), true, &quiet());
    assert_eq!(out.error, None);
    assert_eq!(std::fs::read_to_string(clap.join("tangents.clap")).unwrap(), "the clap plugin");
    assert!(dir.join("home/.vst3/tangents.vst3/Contents/x86_64-linux/tangents.so").exists());
    let aside = out.made.iter().find(|m| m.what == What::MovedAside).unwrap();
    assert_eq!(std::fs::read_to_string(&aside.path).unwrap(), "an older build", "kept");
    assert!(aside.path.extension().is_some_and(|e| e != "clap"), "{}: a host must not take it for a plugin", aside.path.display());
    // Again: they are there as carried, nothing is in the way.
    assert!(conflicts(plan).is_empty());

    let r = Remembered { installs: vec![Install { kind: "local".into(), when: "now".into(), made: out.made.clone() }], ..Remembered::default() };
    let listed = r.local_made();
    assert_eq!(listed.len(), 2, "{listed:?}");
    let left = remove(&listed);
    assert!(left.is_empty(), "{left:?}");
    assert!(!clap.join("tangents.clap").exists() && !dir.join("home/.vst3/tangents.vst3").exists());
    assert!(clap.join("other.clap").exists() && aside.path.exists() && dir.join("home/.vst3").is_dir(), "the folders and what else is in them stay");
    // Only a plugin named as tangents' are is ever removed as one.
    assert_eq!(remove(&[Made { path: clap.join("other.clap"), what: What::Plugin }]).len(), 1);
    assert!(clap.join("other.clap").exists());
}
