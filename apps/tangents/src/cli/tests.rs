use super::*;
use crate::tempdir::TempDir;

/// Runs the command line; (exit code, stdout, stderr).
fn cli(args: &[&str]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(args.iter().copied(), &mut out, &mut err);
    (code, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned())
}

/// `cli` in data folder `d`, expected to succeed; its stdout.
fn ok(d: &TempDir, args: &[&str]) -> String {
    let dir = d.to_string_lossy().into_owned();
    let mut all = vec!["--data-dir", dir.as_str()];
    all.extend_from_slice(args);
    let (code, out, err) = cli(&all);
    assert_eq!(code, 0, "{args:?}: {err}");
    out
}

fn fails(d: &TempDir, args: &[&str]) -> (i32, String) {
    let dir = d.to_string_lossy().into_owned();
    let mut all = vec!["--data-dir", dir.as_str()];
    all.extend_from_slice(args);
    let (code, _, err) = cli(&all);
    assert_ne!(code, 0, "{args:?} should fail");
    (code, err)
}

fn json(d: &TempDir, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let out = ok(d, &all);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: not JSON ({e}): {out}"))
}

fn store_of(d: &TempDir) -> Store {
    Store::new(d.to_path_buf())
}

/// A project of the owner's (not an agent's) named `name`.
fn owners_project(d: &TempDir, name: &str) -> ProjectFile {
    let store = store_of(d);
    let mut m = agent::new_project(&store, name).unwrap();
    m.agent = false;
    store.write(&m).unwrap();
    m
}

#[test]
fn the_top_level_help_is_the_snapshot_and_lists_every_command() {
    let (code, out, _) = cli(&["--help"]);
    assert_eq!(code, 0);
    assert_eq!(out, include_str!("help.txt"), "the --help text changed: update cli/help.txt if that was meant");
    for c in [
        "project",
        "state",
        "pattern",
        "tempo",
        "key",
        "bars",
        "swing",
        "track",
        "undo",
        "redo",
        "history",
        "bounce",
        "render",
        "screenshot",
        "guide",
        "commands",
        "mcp",
    ] {
        assert!(out.contains(&format!("\n  {c} ")), "{c} in --help");
        assert!(takes(c));
    }
    assert!(!takes("--smoke") && !takes("--screenshot"), "the diagnostics stay the app's");
    let (code, out, _) = cli(&["pattern", "set", "--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("<PROJECT> <TRACK> <TEXT>"));
}

#[test]
fn usage_errors_exit_2_and_the_real_folder_needs_asking() {
    let (code, _, err) = cli(&["state", "x"]);
    assert_eq!(code, 2);
    assert!(err.starts_with("error: ") && err.contains("--data-dir"), "{err}");
    assert_eq!(cli(&["--data-dir", "/tmp/x", "--real", "state", "x"]).0, 2);
    assert_eq!(cli(&["frobnicate"]).0, 2);
    assert_eq!(cli(&["tempo"]).0, 2, "a missing project");
    assert_eq!(cli(&["--data-dir", "/nonexistent-tangents-x", "swing", "p", "3"]).0, 2, "out of range");
    // Only the resolved paths: the owner's folder is never touched here.
    let owner = PathBuf::from("/Users/someone/Library/Application Support/tangents");
    let g = |dir: Option<&str>, real: bool| Global { data_dir: dir.map(PathBuf::from), real, ..Global::default() };
    assert_eq!(data_root(&g(None, true), Some(owner.clone())), Ok(owner.clone()));
    assert_eq!(data_root(&g(Some("/tmp/agent"), false), Some(owner.clone())), Ok(PathBuf::from("/tmp/agent")));
    assert!(matches!(data_root(&g(Some(&owner.join("projects").to_string_lossy()), false), Some(owner.clone())), Err(Fail::Usage(_))));
    assert!(matches!(data_root(&g(None, false), Some(owner)), Err(Fail::Usage(_))));
}

#[test]
fn guide_check_and_catalog_need_no_project() {
    let (code, out, _) = cli(&["guide"]);
    assert_eq!(code, 0);
    assert!(out.contains("PATTERN NOTATION") && out.contains("EXIT CODES"));
    let (code, out, _) = cli(&["pattern", "check", "bd*2 [~ sn]", "--kind", "drums"]);
    assert_eq!(code, 0);
    assert!(out.contains("3 event(s)") && out.contains("bd@0 bd@0.25 sd@0.75"), "{out}");
    let (code, _, err) = cli(&["pattern", "check", "bd zz", "--kind", "drums"]);
    assert_eq!(code, 1);
    assert!(err.contains("unknown drum 'zz'") && err.contains("column 4") && err.contains("^^"), "{err}");
    let (code, out, _) = cli(&["--json", "pattern", "check", "0 2 [4 5] ~"]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["events"].as_array().map(Vec::len), Some(4));
    let (code, out, _) = cli(&["commands", "--json", "--compact"]);
    assert_eq!(code, 0);
    assert_eq!(out.trim_end().lines().count(), 1);
    let v: Value = serde_json::from_str(&out).unwrap();
    let names: Vec<&str> = v["commands"].as_array().unwrap().iter().filter_map(|c| c["command"].as_str()).collect();
    for n in ["project list", "pattern set", "pattern check", "track add", "bounce", "guide"] {
        assert!(names.contains(&n), "{n} in {names:?}");
    }
    assert!(v["commands"].as_array().unwrap().iter().any(|c| c["command"] == "pattern set" && c["edits"] == true));
}

/// The whole loop an agent runs: make, pattern, read back, hear (as numbers), undo.
#[test]
fn an_agent_makes_a_beat_end_to_end() {
    let d = TempDir::new("tangents-cli-e2e");
    let out = ok(&d, &["project", "new", "night drive"]);
    assert!(out.starts_with("made ") && out.contains("night drive"), "{out}");
    let p = "night drive";
    ok(&d, &["bars", p, "2"]);
    let out = ok(&d, &["pattern", "set", p, "drums", "bd*4, ~ sd ~ sd, hh*8"]);
    assert!(out.starts_with("in: night drive"), "an agent's project is edited itself: {out}");
    ok(&d, &["pattern", "set", p, "synth", "c2*4 . eb2 g1"]);
    // The state reflects them.
    let s = json(&d, &["state", p]);
    let tracks = s["tracks"].as_array().unwrap();
    let drums = tracks.iter().find(|t| t["kind"] == "drums").unwrap();
    assert_eq!(drums["pattern"], "bd*4, ~ sd ~ sd, hh*8");
    assert!(drums["pattern_notes"].as_u64().unwrap() >= 28, "{drums}");
    assert_eq!(tracks.iter().find(|t| t["kind"] == "synth").unwrap()["pattern"], "c2*4 . eb2 g1");
    assert_eq!(s["bars"], 2);
    // So does the render.
    let r = ok(&d, &["render", p]);
    assert!(r.contains("  sd  |....x.......x...|....x.......x...|"), "{r}");
    assert!(r.contains("  hh  |x.x.x.x.x.x.x.x.|x.x.x.x.x.x.x.x.|"), "{r}");
    assert!(r.contains("bar 2: c2@2.1.1/0.5"), "{r}");
    // The bounce: two bars at 120 bpm, not silent, each track measured.
    let wav = d.join("mix.wav");
    let b = json(&d, &["bounce", p, "--out", &wav.to_string_lossy()]);
    assert!((b["mix"]["seconds"].as_f64().unwrap() - 4.0).abs() < 1e-3, "{b}");
    assert_eq!(b["mix"]["silent"], false);
    assert_eq!(b["tracks"].as_array().unwrap().len(), 2);
    let m = measure::measure(&wav).unwrap();
    assert!(m.peak_db > -40.0 && m.frames == u64::from(m.rate) * 4);
    // Out of range: refused, nothing written.
    assert_eq!(fails(&d, &["tempo", p, "500"]).0, 1);
    assert_eq!(fails(&d, &["pattern", "set", p, "drums", "bd zz"]).0, 1);
    ok(&d, &["tempo", p, "128"]);
    let h = ok(&d, &["history", p]);
    assert!(h.contains("agent: bars") && h.contains("agent: pattern") && h.contains("agent: tempo  <- now"), "{h}");
    // Undo, across processes: the tempo, then the synth's pattern.
    assert!(ok(&d, &["undo", p]).contains("undid: agent: tempo"));
    assert_eq!(json(&d, &["tempo", p])["bpm"], 120.0);
    ok(&d, &["undo", p]);
    let s = json(&d, &["state", p]);
    assert!(s["tracks"].as_array().unwrap().iter().find(|t| t["kind"] == "synth").unwrap().get("pattern").is_none(), "{s}");
    assert!(ok(&d, &["redo", p]).contains("redid: agent: pattern"));
    let s = json(&d, &["state", p]);
    assert_eq!(s["history"]["can_redo"], true);
    // Opened again in the app: the pattern is there, its notes read.
    let store = store_of(&d);
    let id = find_project(&store, p).unwrap().id;
    let a = agent::open_project(&store, &id, false).unwrap();
    assert!(a.patterns_read(), "an opened project reads its patterns");
}

#[test]
fn json_is_valid_and_stable() {
    let d = TempDir::new("tangents-cli-json");
    ok(&d, &["project", "new", "a"]);
    let one = ok(&d, &["--json", "state", "a"]);
    let two = ok(&d, &["--json", "state", "a"]);
    assert_eq!(one, two);
    assert!(serde_json::from_str::<Value>(&one).is_ok());
    let compact = ok(&d, &["--json", "--compact", "state", "a"]);
    assert_eq!(compact.trim_end().lines().count(), 1);
    assert_eq!(serde_json::from_str::<Value>(&compact).unwrap(), serde_json::from_str::<Value>(&one).unwrap());
    let list = json(&d, &["project", "list"]);
    assert_eq!(list["projects"][0]["name"], "a");
    let t = json(&d, &["track", "add", "a", "--kind", "drums", "--name", "perc"]);
    assert_eq!(t["added"]["name"], "perc");
    assert_eq!(t["version_made"], false);
    let tracks = json(&d, &["track", "list", "a"]);
    let ids: Vec<u64> = tracks["tracks"].as_array().unwrap().iter().filter_map(|t| t["id"].as_u64()).collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "sorted by id");
    let h = ok(&d, &["history", "a"]);
    assert_eq!(h.lines().filter(|l| l.contains("agent:")).count(), 1, "one step for the add and its name: {h}");
    let k = json(&d, &["key", "a", "f#", "dorian"]);
    assert_eq!(k["key"], "f# dorian");
}

#[test]
fn edits_go_into_a_new_version_unless_in_place() {
    let d = TempDir::new("tangents-cli-version");
    let src = owners_project(&d, "song");
    let store = store_of(&d);
    let before = std::fs::read(store.dir(&src.id).join(crate::model::project::META_FILE)).unwrap();
    let out = ok(&d, &["pattern", "set", "song", "drums", "bd*4"]);
    assert!(out.starts_with("new version: song v2 ("), "{out}");
    assert_eq!(std::fs::read(store.dir(&src.id).join(crate::model::project::META_FILE)).unwrap(), before, "the source is untouched");
    let v = find_project(&store, "song v2").unwrap();
    assert!(v.agent && v.lineage.as_ref().is_some_and(|l| l.parent == src.id));
    // The version is the agent's now: the next edit goes there, no third project.
    assert!(ok(&d, &["tempo", "song v2", "100"]).starts_with("in: song v2"));
    assert_eq!(store.list().len(), 2);
    // Undo on the owner's project without --in-place is refused, with a hint.
    let (code, err) = fails(&d, &["undo", "song"]);
    assert!(code == 1 && err.contains("--in-place"), "{err}");
    // A dry run writes nothing.
    let out = ok(&d, &["--dry-run", "tempo", "song", "90"]);
    assert!(out.starts_with("dry run: nothing written") && out.contains("90 bpm"), "{out}");
    assert_eq!(store.list().len(), 2);
    assert_eq!(std::fs::read(store.dir(&src.id).join(crate::model::project::META_FILE)).unwrap(), before);
    // --in-place edits the project itself.
    assert!(ok(&d, &["--in-place", "tempo", "song", "90"]).starts_with("in: song ("));
    assert_eq!(store.read(&src.id).unwrap().bpm, 90.0);
    // A version made on purpose.
    assert!(ok(&d, &["project", "version", "song", "--name", "song remix"]).contains("song remix"));
    assert!(ok(&d, &["project", "info", "song remix"]).contains("version of song"));
}

/// A project a newer tangents wrote (its tangents file, or its history) is neither opened nor
/// written by this one: it would drop what it does not know and save the rest.
#[test]
fn a_project_from_a_newer_tangents_is_left_alone() {
    use crate::model::project::{META_FILE, NEWER, VERSION};
    let d = TempDir::new("tangents-cli-newer");
    let m = owners_project(&d, "song");
    let store = store_of(&d);
    let file = store.dir(&m.id).join(META_FILE);
    let ours = std::fs::read_to_string(&file).unwrap();
    let mut v: Value = serde_json::from_str(&ours).unwrap();
    v["version"] = json!(VERSION + 1);
    v["something_new"] = json!({"kept": true});
    let newer = serde_json::to_string_pretty(&v).unwrap();
    std::fs::write(&file, &newer).unwrap();
    assert!(store.read(&m.id).unwrap_err().contains(NEWER));
    assert!(ok(&d, &["project", "list"]).contains(NEWER), "listed, with why it does not open");
    let (_, err) = fails(&d, &["project", "recover", &m.id]);
    assert!(err.contains(NEWER), "not made again from an older state either: {err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer, "the file is as the newer tangents left it");
    // The same for a history a newer tangents wrote, under a tangents file this one reads.
    std::fs::write(&file, &ours).unwrap();
    let log = store.dir(&m.id).join(crate::history::DIR).join("log");
    let text = std::fs::read_to_string(&log).unwrap();
    let first = text.lines().next().unwrap();
    let mut head: Value = serde_json::from_str(first).unwrap();
    head["format"] = json!(crate::history::FORMAT + 1);
    let changed = text.replacen(first, &head.to_string(), 1);
    std::fs::write(&log, &changed).unwrap();
    let (_, err) = fails(&d, &["--in-place", "tempo", "song", "100"]);
    assert!(err.contains(NEWER), "{err}");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), changed, "nothing was added to it");
}

/// A tangents file cut short by a power loss: the project is listed as damaged, and made again
/// from its history; the file that could not be read is kept.
#[test]
fn a_lost_tangents_file_is_made_again_from_the_history() {
    use crate::model::project::{META_BAD, META_FILE};
    let d = TempDir::new("tangents-cli-recover");
    let m = owners_project(&d, "song");
    let store = store_of(&d);
    assert!(ok(&d, &["--in-place", "tempo", "song", "90"]).starts_with("in: song ("));
    let (_, err) = fails(&d, &["project", "recover", &m.id]);
    assert!(err.contains("nothing to recover"), "a project that reads is left alone: {err}");
    let file = store.dir(&m.id).join(META_FILE);
    std::fs::write(&file, "").unwrap();
    assert!(store.read(&m.id).is_err());
    assert!(ok(&d, &["project", "list"]).contains("damaged"));
    assert!(ok(&d, &["project", "recover", &m.id]).contains("recovered"));
    let back = store.read(&m.id).unwrap();
    assert_eq!((back.id.as_str(), back.name.as_str()), (m.id.as_str(), "song"));
    assert!(store.dir(&m.id).join(META_BAD).is_file(), "the unreadable file is kept");
    // It opens, with what was last done to it.
    assert!(ok(&d, &["--json", "state", "song"]).contains("90"));
}

#[test]
fn a_project_the_app_holds_is_refused_a_stale_lock_is_not() {
    let d = TempDir::new("tangents-cli-lock");
    let m = agent::new_project(&store_of(&d), "held").unwrap();
    let lock = store_of(&d).dir(&m.id).join(crate::lock::LOCK_FILE);
    // A live process named like tangents (a copy of `sleep`).
    let bin = d.join("tangents-sleeper");
    std::fs::copy("/bin/sleep", &bin).unwrap();
    let mut child = std::process::Command::new(&bin).arg("30").spawn().unwrap();
    std::fs::write(&lock, format!("{{\"pid\":{},\"started\":1}}", child.id())).unwrap();
    let (code, err) = fails(&d, &["tempo", "held", "100"]);
    assert!(code == 1 && err.contains("is open in tangents"), "{err}");
    assert!(ok(&d, &["state", "held"]).contains("held"), "reading is fine");
    assert!(ok(&d, &["project", "list"]).contains("open in tangents"));
    let _ = child.kill();
    let _ = child.wait();
    // Its process gone: stale, ignored.
    assert!(ok(&d, &["tempo", "held", "100"]).starts_with("in: held"));
}
