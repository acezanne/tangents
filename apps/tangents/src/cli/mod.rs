//! `tangents <command>`: the app without a window, for an agent working through shell
//! commands (see `tangents guide`). Arguments are parsed here ([`args`]); every command on a
//! project runs through the app's own command layer (`app::agent`), on the app opened headless
//! and isolated (`isolation`: no devices, plugins or servers) on a data folder that is given
//! (`--data-dir`) or, only when asked (`--real`), the owner's.
//!
//! Conventions (SoundCraft's command line's): results on stdout, JSON with `--json` (one line
//! with `--compact`), errors on stderr as `error: <message>`; exit 0 ok, 1 failed, 2 usage.
//! An edit goes into a new version of the project unless the project is an agent's own (made
//! here) or `--in-place` says so; a project the running app holds (see `lock`) is not written.
//! Each edit is one undo step, saved at once as the app saves (session, tangents file, preview,
//! history).

pub mod args;
pub mod guide;
pub mod mcp;
pub mod measure;

use crate::app::agent::{self, Command, Reply, TrackKind2};
use crate::bundle;
use crate::model::project::{Listed, ProjectFile, Store};
use crate::studio::Studio;
use args::{Cli, Command as Cmd, Global, PatternCmd, PatternKind, ProjectCmd, SessionArg, SessionCmd, TrackCmd, TrackKindArg};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The commands and global flags that make a command line this module's (anything else is the
/// app's own: no argument opens the window, the `--` diagnostics stay).
const WORDS: &[&str] = &[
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
    "session",
    "guide",
    "commands",
    "mcp",
    "help",
    "--help",
    "-h",
    "--version",
    "-V",
    "--data-dir",
    "--real",
    "--in-place",
    "--json",
    "--compact",
    "--dry-run",
];

/// Whether `first` (the first argument) starts a command line of this module's.
pub fn takes(first: &str) -> bool {
    WORDS.contains(&first) || first.starts_with("--data-dir=")
}

/// Why a command did not run: a usage error (exit 2) or a failure (exit 1).
#[derive(Debug, PartialEq)]
pub enum Fail {
    Usage(String),
    Failed(String),
}

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Failed(s)
    }
}

impl From<&str> for Fail {
    fn from(s: &str) -> Fail {
        Fail::Failed(s.to_string())
    }
}

/// Runs the command line `args` (without the program's name), writing results to `out` and
/// messages to `err`. Returns the exit code: 0 ok, 1 failed, 2 usage error.
pub fn run<I, T>(args: I, out: &mut dyn Write, err: &mut dyn Write) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let cli = match args::parse(&args) {
        Ok(c) => c,
        Err(e) => {
            // Help and the version come back as errors too: on stdout, exit 0.
            let to: &mut dyn Write = if e.use_stderr() { err } else { out };
            let _ = write!(to, "{}", e.render());
            return e.exit_code();
        }
    };
    match dispatch(&cli, out) {
        Ok(()) => 0,
        Err(Fail::Usage(m)) => {
            let _ = writeln!(err, "error: {m}");
            2
        }
        Err(Fail::Failed(m)) => {
            let _ = writeln!(err, "error: {m}");
            1
        }
    }
}

/// `std::process::ExitCode` for `main`.
pub fn main(args: &[String]) -> std::process::ExitCode {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    let code = run(args, &mut out, &mut err);
    let _ = out.flush();
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Prints `reply` (JSON or text); `extra`: a line before the text, fields added to the JSON.
fn print(out: &mut dyn Write, g: &Global, reply: &Reply, extra: Option<(&str, &Value)>) {
    if g.json {
        let mut v = reply.json.clone();
        if let (Some(o), Some((_, x))) = (v.as_object_mut(), extra)
            && let Some(x) = x.as_object()
        {
            for (k, y) in x {
                o.insert(k.clone(), y.clone());
            }
        }
        print_json(out, &v, g.compact);
        return;
    }
    if let Some((line, _)) = extra {
        let _ = writeln!(out, "{line}");
    }
    if !reply.text.is_empty() {
        let _ = writeln!(out, "{}", reply.text);
    }
}

fn print_json(out: &mut dyn Write, v: &Value, compact: bool) {
    let text = if compact { serde_json::to_string(v) } else { serde_json::to_string_pretty(v) };
    let _ = writeln!(out, "{}", text.unwrap_or_default());
}

/// The data folder: `--data-dir`, or the owner's with `--real` (never by default).
pub fn data_root(g: &Global, owner: Option<PathBuf>) -> Result<PathBuf, Fail> {
    match (&g.data_dir, g.real) {
        (Some(_), true) => Err(Fail::Usage("--data-dir and --real: give one".into())),
        (None, false) => Err(Fail::Usage(
            "where are the projects? give --data-dir <dir> (a folder of your own, made if missing), or --real for the owner's own tangents folder"
                .into(),
        )),
        (Some(d), false) => {
            if let Some(real) = &owner
                && crate::isolation::touches(d, real)
            {
                return Err(Fail::Usage(format!("{} is the owner's tangents folder (or holds it): use --real to work there", d.display())));
            }
            Ok(d.clone())
        }
        (None, true) => owner.ok_or_else(|| Fail::Failed("this system has no tangents data folder".into())),
    }
}

/// Opens the data folder for the commands that need one: isolated (outside tests), made if
/// missing. The kits it holds are known before any project opens.
fn open_store(g: &Global) -> Result<Store, Fail> {
    let root = data_root(g, crate::model::project::owner_root())?;
    let root = if cfg!(test) {
        std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        root
    } else if g.real {
        crate::isolation::enter_owner()?
    } else {
        crate::isolation::enter(&root)?;
        crate::isolation::root().map(Path::to_path_buf).ok_or("no data folder")?
    };
    soundcraft_dsp::plugins::space::start_worker();
    Ok(Store::new(root))
}

/// A project by id or name (any case).
fn find_project(store: &Store, what: &str) -> Result<ProjectFile, Fail> {
    let all: Vec<ProjectFile> = store.entries().into_iter().filter_map(|l| if let Listed::Project(p) = l { Some(*p) } else { None }).collect();
    if let Some(p) = all.iter().find(|p| p.id == what) {
        return Ok(p.clone());
    }
    let named: Vec<&ProjectFile> = all.iter().filter(|p| p.name.eq_ignore_ascii_case(what.trim())).collect();
    match named.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(Fail::Failed(format!("no project `{what}` in {} (see `tangents project list`)", store.data().display()))),
        many => Err(Fail::Failed(format!(
            "`{what}` names several projects: use an id ({})",
            many.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

/// Refuses project `p` when the running app holds it.
fn refuse_locked(store: &Store, p: &ProjectFile) -> Result<(), Fail> {
    match crate::lock::holder(&store.dir(&p.id)) {
        Some(h) => {
            let who = if h.pid == 0 { String::new() } else { format!(" (pid {})", h.pid) };
            Err(Fail::Failed(format!(
                "`{}` is open in tangents{who}: close it there first, or leave out --in-place to work on a new version",
                p.name
            )))
        }
        None => Ok(()),
    }
}

/// Where an edit goes: the project itself (an agent's, or `--in-place`), else a new version of
/// it, made now (an agent's from then on). With `--dry-run` nothing is made.
struct Written {
    meta: ProjectFile,
    made_from: Option<String>,
}

impl Written {
    /// The line saying where it was written, and the same for JSON.
    fn extra(&self, dry: bool) -> (String, Value) {
        let what = match (&self.made_from, dry) {
            (_, true) => format!("dry run: nothing written ({} {})", self.meta.name, self.meta.id),
            (Some(src), false) => format!("new version: {} ({}) of {src}; keep using it", self.meta.name, self.meta.id),
            (None, false) => format!("in: {} ({})", self.meta.name, self.meta.id),
        };
        let v = json!({"project": {"id": self.meta.id, "name": self.meta.name}, "version_made": self.made_from.is_some(), "dry_run": dry});
        (what, v)
    }
}

fn write_target(store: &Store, src: &ProjectFile, g: &Global, undo: bool) -> Result<Written, Fail> {
    let own = g.in_place || src.agent;
    if g.dry_run {
        return Ok(Written { meta: src.clone(), made_from: None });
    }
    if own {
        refuse_locked(store, src)?;
        return Ok(Written { meta: src.clone(), made_from: None });
    }
    if undo {
        return Err(Fail::Failed(format!(
            "`{}` is not an agent's project: undo and redo work on the version your edits went to (see `tangents project list`), or pass --in-place",
            src.name
        )));
    }
    let all = store.list();
    let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    let family: Vec<String> = all.iter().filter(|p| p.family() == src.family()).map(|p| p.name.clone()).collect();
    let name = Store::version_name(&src.name, &family, &names);
    let meta = make_version(store, src, &name)?;
    Ok(Written { meta, made_from: Some(src.name.clone()) })
}

/// A new version of `src` named `name`, an agent's.
fn make_version(store: &Store, src: &ProjectFile, name: &str) -> Result<ProjectFile, Fail> {
    let id = crate::model::project::new_id();
    let mut meta = store.new_version(&src.id, &id, name)?;
    meta.agent = true;
    store.write(&meta)?;
    Ok(meta)
}

fn dispatch(cli: &Cli, out: &mut dyn Write) -> Result<(), Fail> {
    let g = &cli.global;
    let on = |project: &String, c: Command| (project.clone(), c);
    let (project, command) = match &cli.command {
        Cmd::Guide => {
            let _ = write!(out, "{}", guide::GUIDE);
            return Ok(());
        }
        Cmd::Commands => {
            catalog(out, g);
            return Ok(());
        }
        Cmd::Mcp => return mcp::serve(g, std::io::stdin().lock(), out),
        Cmd::Pattern(PatternCmd::Check { text, kind }) => {
            let r = agent::check_pattern(text, *kind == PatternKind::Drums);
            return match r {
                Ok(reply) => {
                    print(out, g, &reply, None);
                    Ok(())
                }
                Err(e) if g.json => {
                    print_json(out, &json!({"ok": false, "error": e}), g.compact);
                    Err(Fail::Failed(e.lines().next().unwrap_or_default().to_string()))
                }
                Err(e) => Err(Fail::Failed(e)),
            };
        }
        Cmd::Project(p) => return project_cmd(p, g, out),
        Cmd::Session(c) => return session_cmd(c, g, out),
        Cmd::Screenshot(s) => return screenshot(g, &s.project, &s.out, s.size.as_deref(), out),
        Cmd::State(p) => on(&p.project, Command::State),
        Cmd::History(p) => on(&p.project, Command::History),
        Cmd::Undo(p) => on(&p.project, Command::Undo),
        Cmd::Redo(p) => on(&p.project, Command::Redo),
        Cmd::Pattern(PatternCmd::Set { project, track, text }) => on(project, Command::PatternSet { track: track.clone(), text: text.clone() }),
        Cmd::Pattern(PatternCmd::Get { project, track }) => on(project, Command::PatternGet { track: track.clone() }),
        Cmd::Tempo(a) => on(&a.project, Command::Tempo(a.value)),
        Cmd::Swing(a) => on(&a.project, Command::Swing(a.value)),
        Cmd::Bars(a) => on(&a.project, Command::Bars(a.value)),
        Cmd::Key(a) => on(&a.project, Command::Key((!a.key.is_empty()).then(|| a.key.join(" ")))),
        Cmd::Track(TrackCmd::List(p)) => on(&p.project, Command::TrackList),
        Cmd::Track(TrackCmd::Add { project, kind, name }) => {
            let kind = match kind {
                TrackKindArg::Synth => TrackKind2::Synth,
                TrackKindArg::Roll => TrackKind2::Roll,
                TrackKindArg::Drums => TrackKind2::Drums,
            };
            on(project, Command::TrackAdd { kind, name: name.clone() })
        }
        Cmd::Render(r) => on(&r.project, Command::Render { bars: r.bars }),
        Cmd::Bounce(b) => on(&b.project, Command::Bounce { out: b.out.clone(), passes: b.passes, tail: b.tail }),
    };
    if let Command::Swing(Some(v)) = command
        && !(0.0..=1.0).contains(&v)
    {
        return Err(Fail::Usage(format!("swing {v}: from 0 to 1")));
    }
    let store = open_store(g)?;
    let src = find_project(&store, &project)?;
    if !command.mutates() {
        let mut a = agent::open_project(&store, &src.id, false)?;
        let reply = a.agent(&command)?;
        print(out, g, &reply, None);
        return Ok(());
    }
    let last = store.last_note();
    let target = write_target(&store, &src, g, matches!(command, Command::Undo | Command::Redo))?;
    let r = edit(&store, &target, &command, g.dry_run);
    store.put_last_note(last.as_deref());
    let reply = r?;
    let (line, v) = target.extra(g.dry_run);
    print(out, g, &reply, Some((&line, &v)));
    Ok(())
}

/// Runs edit `c` on the project `w` names and saves it (a dry run: nothing written).
fn edit(store: &Store, w: &Written, c: &Command, dry: bool) -> Result<Reply, Fail> {
    // One writer a project: held while this command writes (see `lock`), so neither the app nor
    // a second command opens it meanwhile.
    let _held = if dry {
        None
    } else {
        Some(crate::lock::take(&store.dir(&w.meta.id)).map_err(|e| Fail::Failed(format!("`{}` is {e}: try again when it is done", w.meta.name)))?)
    };
    let mut a = agent::open_project(store, &w.meta.id, !dry)?;
    let reply = a.agent(c)?;
    if !dry {
        a.projects.save(&mut a.studio)?;
        if let Some(h) = &a.projects.history {
            h.flush();
        }
    }
    drop(a);
    Ok(reply)
}

fn project_cmd(p: &ProjectCmd, g: &Global, out: &mut dyn Write) -> Result<(), Fail> {
    let store = open_store(g)?;
    match p {
        ProjectCmd::List => {
            let mut rows: Vec<Value> = store
                .entries()
                .into_iter()
                .map(|l| match l {
                    Listed::Project(m) => project_json(&store, &m),
                    Listed::Damaged { id, reason, .. } => json!({"id": id, "name": null, "damaged": reason}),
                })
                .collect();
            rows.sort_by(|a, b| {
                let k = |v: &Value| (v["name"].as_str().unwrap_or_default().to_lowercase(), v["id"].as_str().unwrap_or_default().to_string());
                k(a).cmp(&k(b))
            });
            if g.json {
                print_json(out, &json!({"projects": rows}), g.compact);
            } else if rows.is_empty() {
                let _ = writeln!(out, "no projects in {} (make one: tangents project new <name>)", store.data().display());
            } else {
                for r in &rows {
                    let _ = writeln!(out, "{}", project_line(r));
                }
            }
        }
        ProjectCmd::New { name } => {
            if name.trim().is_empty() {
                return Err(Fail::Usage("a project needs a name".into()));
            }
            let last = store.last_note();
            let made = agent::new_project(&store, name);
            store.put_last_note(last.as_deref());
            let m = made?;
            let v = project_json(&store, &m);
            if g.json {
                print_json(out, &v, g.compact);
            } else {
                let _ = writeln!(out, "made {}", project_line(&v));
            }
        }
        ProjectCmd::Version { project, name } => {
            let src = find_project(&store, project)?;
            let all = store.list();
            let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
            let family: Vec<String> = all.iter().filter(|p| p.family() == src.family()).map(|p| p.name.clone()).collect();
            let name = name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| Store::version_name(&src.name, &family, &names));
            let last = store.last_note();
            let made = make_version(&store, &src, &name);
            store.put_last_note(last.as_deref());
            let m = made?;
            let v = project_json(&store, &m);
            if g.json {
                print_json(out, &v, g.compact);
            } else {
                let _ = writeln!(out, "made {}", project_line(&v));
            }
        }
        ProjectCmd::Export(a) => {
            let m = find_project(&store, &a.project)?;
            let with = bundle::Options { history: !a.no_history, trim: !a.no_trim, kits: !a.no_kits };
            let ids = bundle::survey_saved(&store, &m.id)?.plugins;
            // (A scan of the plugins here only when it plays any.)
            let known = if ids.is_empty() { Vec::new() } else { Studio::new().map(|mut s| s.hosted_plugins(true).into_iter().chain(s.hosted_plugins(false)).collect()).unwrap_or_default() };
            let plugins = bundle::named(&ids, &known);
            let e = bundle::export(&store, &m.id, &a.out, with, plugins.clone(), &mut |_| true)?;
            if g.json {
                let v = json!({"out": e.file.display().to_string(), "bytes": e.bytes, "plugins": plugins, "notes": e.notes});
                print_json(out, &v, g.compact);
            } else {
                let _ = writeln!(out, "exported {} ({})", e.file.display(), crate::history::size_text(e.bytes));
                say_plugins(out, &plugins);
                e.notes.iter().for_each(|n| drop(writeln!(out, "  {n}")));
            }
        }
        ProjectCmd::Import { file } => {
            if g.dry_run {
                return Err(Fail::Usage("import has no dry run: it makes a new project and changes none".into()));
            }
            let i = bundle::import(&store, file, &mut |_| true)?;
            if g.json {
                print_json(out, &json!({"id": i.id, "name": i.name, "kits": i.kits, "plugins": i.plugins, "notes": i.notes}), g.compact);
            } else {
                let _ = writeln!(out, "imported {}  {}", i.id, i.name);
                i.kits.iter().for_each(|k| drop(writeln!(out, "  added the kit {k}")));
                say_plugins(out, &i.plugins);
                i.notes.iter().for_each(|n| drop(writeln!(out, "  {n}")));
            }
        }
        ProjectCmd::Info(a) => {
            let m = find_project(&store, &a.project)?;
            let mut v = project_json(&store, &m);
            let dir = store.dir(&m.id);
            let steps = crate::history::History::open(&dir).read(|t| t.len());
            if let Some(o) = v.as_object_mut() {
                o.insert("folder".into(), json!(dir.display().to_string()));
                o.insert("created".into(), json!(m.created));
                o.insert("updated".into(), json!(m.updated));
                o.insert("bars".into(), json!(m.bars));
                o.insert("bpm".into(), json!(m.bpm));
                o.insert("history_steps".into(), json!(steps));
                o.insert("sessions".into(), json!(crate::model::sessions::list(&dir, None).len()));
            }
            if g.json {
                print_json(out, &v, g.compact);
            } else {
                let _ = writeln!(out, "{}", project_line(&v));
                for k in ["folder", "bars", "bpm", "history_steps", "sessions", "created", "updated"] {
                    let _ = writeln!(out, "  {k}: {}", v[k].as_str().map_or_else(|| v[k].to_string(), str::to_string));
                }
            }
        }
        ProjectCmd::Recover { id } => {
            if g.dry_run {
                return Err(Fail::Usage("recover has no dry run: `project list` says what is damaged".into()));
            }
            let m = crate::history::recover_meta(&store, id.trim()).map_err(|e| Fail::Failed(format!("`{}` was not recovered: {e}", id.trim())))?;
            let v = project_json(&store, &m);
            if g.json {
                print_json(out, &v, g.compact);
            } else {
                let _ = writeln!(out, "recovered from its history (tags, notes and to-dos are not in it): {}", project_line(&v));
            }
        }
    }
    Ok(())
}

/// A session of project `p` by id, name (any case) or number.
fn find_session(store: &Store, p: &ProjectFile, what: &str) -> Result<crate::model::sessions::SessionMeta, Fail> {
    let all = crate::model::sessions::list(&store.dir(&p.id), None);
    let w = what.trim();
    let hit = all.iter().find(|m| m.id == w).or_else(|| all.iter().find(|m| m.name.eq_ignore_ascii_case(w))).or_else(|| {
        let n: u32 = w.trim_start_matches("session").trim().parse().ok()?;
        all.iter().find(|m| m.number == n)
    });
    hit.cloned().ok_or_else(|| Fail::Failed(format!("no session `{what}` in {} (see `tangents session list`)", p.name)))
}

/// A progress printer for `--progress` (lines on stdout as they come), or a silent one.
fn progress_to<'a>(on: bool, out: &'a mut dyn Write) -> impl FnMut(f32, &str) -> bool + 'a {
    let mut last = -1.0f32;
    move |f: f32, what: &str| {
        if on && (f - last >= 0.01 || f >= 1.0) {
            last = f;
            let _ = writeln!(out, "progress {f:.3} {what}");
            let _ = out.flush();
        }
        true
    }
}

fn session_json(store: &Store, p: &ProjectFile, m: &crate::model::sessions::SessionMeta) -> Value {
    let dir = crate::app::arrangement::session_dir(store, &p.id, &m.id);
    let arr = crate::model::unroll::ArrangeMeta::read(&dir).ok();
    json!({
        "id": m.id, "number": m.number, "name": m.name, "seconds": m.seconds, "bars": m.bars, "passes": m.passes,
        "edited": m.edited, "arrangement": arr.is_some(),
        "comparison": arr.as_ref().and_then(crate::model::unroll::ArrangeMeta::comparison_text),
    })
}

fn session_cmd(c: &SessionCmd, g: &Global, out: &mut dyn Write) -> Result<(), Fail> {
    let store = open_store(g)?;
    let (on, file) = match c {
        SessionCmd::List(a) => {
            let p = find_project(&store, &a.project)?;
            let rows: Vec<Value> = crate::model::sessions::list(&store.dir(&p.id), None).iter().map(|m| session_json(&store, &p, m)).collect();
            if g.json {
                print_json(out, &json!({"sessions": rows}), g.compact);
            } else if rows.is_empty() {
                let _ = writeln!(out, "no sessions in {}", p.name);
            }
            for r in rows.iter().filter(|_| !g.json) {
                let arr = if r["arrangement"] == true { "  · unrolled" } else { "" };
                let _ = writeln!(out, "{}  {}  {:.1} s  {:.1} bars{arr}", r["id"].as_str().unwrap_or_default(), r["name"].as_str().unwrap_or_default(), r["seconds"].as_f64().unwrap_or(0.0), r["bars"].as_f64().unwrap_or(0.0));
            }
            return Ok(());
        }
        SessionCmd::Unroll(a) | SessionCmd::Compare(a) => (a, None),
        SessionCmd::Export(e) => (&e.on, Some(&e.out)),
    };
    let SessionArg { project, session, progress } = on;
    let p = find_project(&store, project)?;
    let m = find_session(&store, &p, session)?;
    let dir = crate::app::arrangement::session_dir(&store, &p.id, &m.id);
    let v = match (c, file) {
        (SessionCmd::Unroll(_), _) => {
            let am = crate::app::arrangement::make(&store, &p.id, &m.id, &mut progress_to(*progress, out))?;
            serde_json::to_value(&am).map_err(|e| e.to_string())?
        }
        (_, Some(to)) => {
            if !crate::app::arrangement::exists(&dir) {
                return Err(Fail::Failed(format!("{} has no arrangement yet: `tangents session unroll` it first", m.name)));
            }
            let files = crate::app::arrangement::export(&dir, to, &mut progress_to(*progress, out))?;
            json!({"out": to.display().to_string(), "files": files})
        }
        _ => {
            if !crate::app::arrangement::exists(&dir) {
                return Err(Fail::Failed(format!("{} has no arrangement yet: `tangents session unroll` it first", m.name)));
            }
            let c = crate::app::arrangement::compare(&dir, &m, &dir.join(crate::model::unroll::BOUNCE_FILE))?;
            let am = crate::model::unroll::ArrangeMeta { comparison: Some(c), ..crate::model::unroll::ArrangeMeta::default() };
            json!({"comparison": am.comparison, "text": am.comparison_text()})
        }
    };
    if g.json {
        print_json(out, &v, g.compact);
        return Ok(());
    }
    match c {
        SessionCmd::Unroll(_) => {
            let am: crate::model::unroll::ArrangeMeta = serde_json::from_value(v).map_err(|e| e.to_string())?;
            let _ = writeln!(out, "unrolled {} into {}", m.name, dir.join(crate::model::unroll::SESSION_FILE).display());
            for t in &am.tracks {
                let _ = writeln!(out, "  {}: {} clips{}", t.name, t.clips, if t.lanes.is_empty() { String::new() } else { format!(", lanes: {}", t.lanes.join(", ")) });
            }
            let _ = writeln!(out, "{}", am.comparison_text().unwrap_or_default());
            for n in &am.not_carried {
                let _ = writeln!(out, "not carried over: {n}");
            }
            for n in &am.caveats {
                let _ = writeln!(out, "note: {n}");
            }
        }
        SessionCmd::Export(_) => {
            let _ = writeln!(out, "exported {}", v["out"].as_str().unwrap_or_default());
            for f in v["files"].as_array().into_iter().flatten() {
                let _ = writeln!(out, "  {}", f.as_str().unwrap_or_default());
            }
        }
        _ => {
            let _ = writeln!(out, "{}", v["text"].as_str().unwrap_or_default());
        }
    }
    Ok(())
}

/// Says which third-party plugins a bundle needs.
fn say_plugins(out: &mut dyn Write, plugins: &[bundle::Plugin]) {
    if !plugins.is_empty() {
        let names: Vec<&str> = plugins.iter().map(|p| p.name.as_str()).collect();
        let _ = writeln!(out, "  it plays third-party plugins: without them it sounds different ({})", names.join(", "));
    }
}

fn project_json(store: &Store, m: &ProjectFile) -> Value {
    let lock = crate::lock::holder(&store.dir(&m.id));
    json!({
        "id": m.id,
        "name": m.name,
        "agent": m.agent,
        "parent": m.lineage.as_ref().map(|l| l.parent_name.clone()),
        "open_in_app": lock.map(|h| h.pid),
    })
}

fn project_line(v: &Value) -> String {
    let mut s = format!("{}  {}", v["id"].as_str().unwrap_or_default(), v["name"].as_str().unwrap_or("(damaged)"));
    if v["agent"].as_bool() == Some(true) {
        s.push_str("  · agent's");
    }
    if let Some(p) = v["parent"].as_str() {
        s.push_str(&format!("  · version of {p}"));
    }
    if let Some(pid) = v["open_in_app"].as_u64() {
        s.push_str(&format!("  · open in tangents (pid {pid})"));
    }
    if let Some(d) = v["damaged"].as_str() {
        s.push_str(&format!("  · damaged: {d}"));
    }
    s
}

/// The project drawn as the app shows it, offscreen (see `look`); nothing is written but the PNG.
fn screenshot(g: &Global, project: &str, to: &Path, size: Option<&str>, out: &mut dyn Write) -> Result<(), Fail> {
    let store = open_store(g)?;
    let src = find_project(&store, project)?;
    let a = agent::open_project(&store, &src.id, false)?;
    let errors = crate::ui::gpu_guard::count();
    let mut look = crate::look::Look::new(a)?;
    look.app.projects.placeholder = true;
    if let Some(s) = size {
        look.step(&format!("size={s}"))?;
    }
    look.settle(&[]);
    let (w, h) = look.save(to)?;
    let errors = crate::ui::gpu_guard::count() - errors;
    if errors > 0 {
        return Err(Fail::Failed(format!("{errors} graphics error(s) while drawing")));
    }
    if g.json {
        print_json(out, &json!({"out": to.display().to_string(), "width": w, "height": h}), g.compact);
    } else {
        let _ = writeln!(out, "screenshot: {} ({w}x{h} px)", to.display());
    }
    Ok(())
}

/// Which commands edit (their usage, and whether they write).
const EDITS: &[&str] = &["pattern set", "tempo", "key", "bars", "swing", "track add", "undo", "redo", "project new", "project version", "project import"];

/// Which commands write files without editing a project's document: exports, a session's
/// arrangement, and a project's file made again from its history.
const WRITES: &[&str] = &["bounce", "screenshot", "session unroll", "session export", "project recover", "project export"];

/// Whether `command` writes files of its own (see [`WRITES`]).
fn writes_files(command: &str) -> bool {
    WRITES.contains(&command)
}

/// A command that runs (a group's commands, not the group), by its words: `pattern set`.
struct Leaf {
    name: String,
    command: clap::Command,
    edits: bool,
}

/// Every command, from the grammar: what the catalog lists and the MCP server serves.
fn leaves() -> Vec<Leaf> {
    use clap::CommandFactory;
    let mut root = Cli::command();
    root.build();
    let mut rows = Vec::new();
    // clap's own `help` holds a copy of every command.
    for c in root.get_subcommands().filter(|c| c.get_name() != "help") {
        let subs: Vec<&clap::Command> = c.get_subcommands().filter(|s| s.get_name() != "help").collect();
        if subs.is_empty() {
            rows.push((c.get_name().to_string(), c.clone()));
        } else {
            for s in subs {
                rows.push((format!("{} {}", c.get_name(), s.get_name()), s.clone()));
            }
        }
    }
    rows.into_iter().map(|(name, command)| Leaf { edits: EDITS.contains(&name.as_str()), name, command }).collect()
}

fn catalog(out: &mut dyn Write, g: &Global) {
    let items: Vec<Value> = leaves()
        .iter_mut()
        .map(|Leaf { name, command, edits }| {
            let usage = command.render_usage().to_string().replace("Usage: ", "");
            let usage = format!("tangents {name}{}", usage.split_once(' ').map_or(String::new(), |(_, rest)| format!(" {rest}")));
            json!({"command": name, "usage": usage, "about": command.get_about().map(ToString::to_string), "edits": edits, "writes_files": writes_files(name)})
        })
        .collect();
    if g.json {
        print_json(out, &json!({"commands": items}), g.compact);
        return;
    }
    for i in &items {
        let _ = writeln!(
            out,
            "{:<18} {}{}",
            i["command"].as_str().unwrap_or_default(),
            i["about"].as_str().unwrap_or_default(),
            if i["edits"] == true { "  [edits]" } else { "" }
        );
    }
}

#[cfg(test)]
mod tests;
