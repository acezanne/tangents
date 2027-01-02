//! Reading a bundle. It is taken as something a stranger made:
//!
//! - Only the paths the format knows are unpacked ([`place`]); any other file in the zip is
//!   passed over, and one that points out of it (an absolute path, `..`, a link) or is there
//!   twice refuses the bundle. Each file has a size it may have ([`Place::most`]), and never
//!   unpacks to more than it says.
//! - It is unpacked and made into a project in a hidden folder beside the projects, which becomes
//!   the project at the very end, under an id of its own; a failure, or stopping it, leaves
//!   nothing behind. Nothing that is here is written to: a kit that is here already is used, one
//!   that differs from the one here comes in as another kit, and a space here keeps its name.
//! - Nothing in its files may name a file outside the project: every path is taken by its last
//!   part, in the project's own folders. Its history is checked before it is followed (see
//!   `crate::history::carry`), and written anew.

use super::export::{each, last_part};
use super::{FORMAT, KIND, MANIFEST, MAX_ENTRIES, MAX_TOTAL, Manifest, PROJECT, Plugin, err, file_name};
use crate::history::carry::{self, Changes, Doc, LIMITS, Reader};
use crate::kits::{self, Kit, KitRef};
use crate::model::jottings;
use crate::model::project::{self, Listed, META_FILE, NEWER, ProjectFile, SESSION_FILE, Store};
use crate::{audio_files, chop_samples, history, spaces};
use serde_json::{Value, json};
use soundcraft_engine::model::Session;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// What came in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub id: String,
    pub name: String,
    /// The third-party plugins it plays.
    pub plugins: Vec<Plugin>,
    /// Kits were added to the user's.
    pub kits: Vec<String>,
    /// What to tell about it.
    pub notes: Vec<String>,
}

/// The largest JSON document read.
const MAX_JSON: u64 = 256 << 20;
const MAX_AUDIO: u64 = 16 << 30;
const STOPPED: &str = "import stopped";

/// Where a file of a bundle goes (under the folder it is unpacked in: as in the bundle), and how
/// large it may be.
struct Place {
    path: PathBuf,
    most: u64,
}

/// The place of the file called `name` (none: not one of a bundle's).
fn place(name: &str) -> Option<Place> {
    let parts: Vec<&str> = name.split('/').collect();
    if !parts.iter().all(|p| kits::is_file_name(p)) {
        return None;
    }
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let id = |s: &str| s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let most = match parts.as_slice() {
        [MANIFEST] => 4 << 20,
        [PROJECT, META_FILE | SESSION_FILE] => MAX_JSON,
        [PROJECT, audio_files::FOLDER, _] => MAX_AUDIO,
        [PROJECT, chop_samples::DIR, _] => chop_samples::MAX_FILE_BYTES,
        [PROJECT, jottings::SHOTS_DIR, f] if f.to_ascii_lowercase().ends_with(".png") => 64 << 20,
        [PROJECT, history::DIR, "log"] => MAX_JSON,
        [PROJECT, history::DIR, "objects", a, b] if hex(a, 2) && hex(b, 30) => LIMITS.object,
        [kits::KITS_DIR, k, kits::KIT_FILE] if id(k) => 4 << 20,
        [kits::KITS_DIR, k, kits::SAMPLES_DIR, _] if id(k) => kits::MAX_SAMPLE_BYTES,
        [spaces::SPACES_DIR, _] => spaces::MAX_FILE_BYTES,
        _ => return None,
    };
    Some(Place { path: parts.iter().collect(), most })
}

/// A folder removed with all in it unless it was moved away.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Imports the bundle `file` into `store` as a new project. `tell`: how far it is (0 to 1); false
/// stops, and leaves nothing.
pub fn import(store: &Store, file: &Path, tell: &mut dyn FnMut(f32) -> bool) -> Result<Imported, String> {
    let mut go = |f: f32| if tell(f) { Ok(()) } else { Err(STOPPED.to_string()) };
    let id = project::new_id();
    let dest = store.dir(&id);
    if dest.exists() {
        return Err(err(&dest, "is there already"));
    }
    let staging = Staging(store.data().join("projects").join(format!(".{id}.importing")));
    let bundle = staging.0.join("bundle");
    std::fs::create_dir_all(&bundle).map_err(|e| err(&bundle, e))?;
    let manifest = unpack(file, &bundle, &mut |f| go(0.8 * f))?;

    let from = bundle.join(PROJECT);
    let (meta, session) = documents(&from)?;
    let mut out = Imported { id: id.clone(), plugins: manifest.plugins, ..Imported::default() };
    out.name = free_name(store, &meta.name);
    let brought = Kits::of(store, &bundle, &mut out.notes);

    let made = staging.0.join("project");
    std::fs::create_dir_all(&made).map_err(|e| err(&made, e))?;
    let reader = Reader::open(&from, Some(LIMITS))?;
    if let Some(mut h) = reader {
        carry::check(&h, LIMITS)?;
        let lost = h.scan(|_| go(0.8))?;
        if lost > 0 {
            out.notes.push(format!("{lost} steps of its history could not be read and were left out"));
        }
        let mut field = |_: Doc, name: &str, v: Value| match name {
            "sources" => each(v, |s| {
                if let Some(Value::String(p)) = s.get_mut("path") {
                    *p = audio_path(p);
                }
            }),
            "videos" => each(v, |v| last_part(v, "path")),
            "tracks" => each(v, |t| brought.settings(t)),
            "chop" => each(v, |c| last_part(c, "file")),
            "id" => Value::String(id.clone()),
            "name" => v,
            "agent" => Value::Bool(false),
            "lineage" => Value::Null,
            // To-dos and mixdowns are no part of a step.
            _ => json!([]),
        };
        let mut track = |t: &mut Value| brought.track(t);
        let mut changes = Changes {
            session: &["sources", "videos"],
            tangents: &["tracks", "chop", "id", "agent", "lineage", "todos", "artifacts"],
            field: &mut field,
            track: if brought.numbers.is_empty() { None } else { Some(&mut track) },
            tell: &mut |f| go(0.8 + 0.15 * f),
        };
        carry::carry(&h, &made, &mut changes)?;
    }
    for dir in [audio_files::FOLDER, chop_samples::DIR, jottings::SHOTS_DIR] {
        let (a, b) = (from.join(dir), made.join(dir));
        if a.is_dir() {
            std::fs::rename(&a, &b).map_err(|e| err(&b, e))?;
        }
    }
    let (meta, session) = brought.project(meta, session, &id, &out.name)?;
    let gone = session.sources.iter().filter(|s| !made.join(&s.path).is_file()).count();
    if gone > 0 {
        out.notes.push(format!("{gone} of its audio files are not in the bundle"));
    }
    let put = |name: &str, text: String| {
        let p = made.join(name);
        std::fs::write(&p, text).map_err(|e| err(&p, e))
    };
    put(SESSION_FILE, session.to_json().map_err(|e| e.to_string())?)?;
    put(META_FILE, serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?)?;
    go(0.97)?;

    // All of it is good: the kits and spaces first, so the project never names one that is not
    // there yet.
    let added = brought.save(store)?;
    add_spaces(store, &bundle, &mut out.notes);
    if let Err(e) = std::fs::rename(&made, &dest) {
        let kits = kits::Store::new(store.data());
        for k in &added {
            let _ = kits.delete(&k.id);
        }
        return Err(err(&dest, e));
    }
    out.kits = added.into_iter().map(|k| k.name).collect();
    for k in meta.tracks.values().filter_map(|t| t.kit.as_ref()) {
        let note = format!("its kit {} is not here", k.name);
        if kits::Store::new(store.data()).load(&k.id).is_err() && !out.notes.contains(&note) {
            out.notes.push(note);
        }
    }
    if let Ok(p) = crate::model::preview::compute(store, &id) {
        let _ = crate::model::preview::write(store, &id, &p);
    }
    tell(1.0);
    Ok(out)
}

/// Unpacks `file` into `to` (see the module text); what it says it is.
fn unpack(file: &Path, to: &Path, go: &mut dyn FnMut(f32) -> Result<(), String>) -> Result<Manifest, String> {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("the file").to_string();
    let bad = |e: &dyn std::fmt::Display| format!("{name}: {e}");
    let f = std::fs::File::open(file).map_err(|e| err(file, e))?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|_| bad(&"not a tangents project file"))?;
    if z.len() > MAX_ENTRIES {
        return Err(bad(&"too many files in it"));
    }
    // What it is, before anything else is looked at.
    let manifest: Manifest = {
        let m = z.by_name(MANIFEST).map_err(|_| bad(&"not a tangents project file"))?;
        let mut text = Vec::new();
        m.take(4 << 20).read_to_end(&mut text).map_err(|e| bad(&e))?;
        serde_json::from_slice(&text).map_err(|_| bad(&"not a tangents project file"))?
    };
    if manifest.kind != KIND {
        return Err(bad(&"not a tangents project file"));
    }
    if manifest.format > FORMAT {
        return Err(bad(&format!("{NEWER}: update tangents to open it")));
    }
    // Every name and size before the first byte is written.
    let mut wanted = Vec::new();
    let mut names = HashSet::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(|e| bad(&e))?;
        let n = e.name().map_err(|e| bad(&e))?.to_string();
        let out = n.starts_with(['/', '\\']) || n.contains(['\\', '\0']) || n.split('/').any(|p| p == "..") || n.as_bytes().get(1) == Some(&b':');
        if out || e.is_symlink() {
            return Err(bad(&"a file in it points outside it: it is not one tangents made"));
        }
        if e.is_dir() {
            continue;
        }
        let Some(p) = place(&n) else { continue };
        if !names.insert(n.to_lowercase()) {
            return Err(bad(&format!("{n} is in it twice")));
        }
        total = total.saturating_add(e.size());
        if e.size() > p.most || total > MAX_TOTAL {
            return Err(bad(&format!("{n} is too large")));
        }
        wanted.push((i, n, p));
    }
    let mut done = 0u64;
    for (i, n, p) in wanted {
        let e = z.by_index(i).map_err(|e| bad(&e))?;
        let size = e.size();
        let path = to.join(&p.path);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| err(dir, e))?;
        }
        // The names are apart already: a file there now is one this disk takes for the same.
        let f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| err(&path, e))?;
        // One byte more than it says would show that it says too little.
        let got = pour(e.take(size.saturating_add(1)), f, &mut |b| go((done + b) as f32 / total.max(1) as f32))
            .map_err(|e| if e == STOPPED { e } else { bad(&format!("{n}: {e}")) })?;
        if got != size {
            return Err(bad(&format!("{n} is not as large as it says")));
        }
        done += got;
    }
    Ok(manifest)
}

/// Copies `from` into `to`, runs of zeros left as holes (a trimmed file is mostly silence). How
/// many bytes.
fn pour(mut from: impl Read, mut to: std::fs::File, go: &mut dyn FnMut(u64) -> Result<(), String>) -> Result<u64, String> {
    let mut buf = vec![0u8; 1 << 16];
    let mut at = 0u64;
    loop {
        // Whole blocks, so a run of zeros lines up with the disk's.
        let mut n = 0;
        while n < buf.len() {
            match from.read(&mut buf[n..]).map_err(|e| e.to_string())? {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            break;
        }
        if buf[..n].iter().all(|b| *b == 0) {
            to.seek(SeekFrom::Current(n as i64)).map_err(|e| e.to_string())?;
        } else {
            to.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        at += n as u64;
        go(at)?;
    }
    to.set_len(at).map_err(|e| e.to_string())?;
    Ok(at)
}

/// The project's two documents, read as this tangents reads them.
fn documents(dir: &Path) -> Result<(ProjectFile, Session), String> {
    #[derive(serde::Deserialize)]
    struct Peek {
        version: u32,
    }
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|_| format!("there is no {name} in it"));
    let meta = text(META_FILE)?;
    if serde_json::from_str::<Peek>(&meta).is_ok_and(|p| p.version > project::VERSION) {
        return Err(format!("it was {NEWER}: update tangents to open it"));
    }
    let meta = serde_json::from_str(&meta).map_err(|e| format!("its {META_FILE} cannot be read: {e}"))?;
    let session = Session::from_json(&text(SESSION_FILE)?).map_err(|e| format!("its session cannot be read: {e}"))?;
    Ok((meta, session))
}

/// The path of an audio file in the project, whatever path names it.
fn audio_path(p: &str) -> String {
    let name = file_name(p);
    format!("{}/{}", audio_files::FOLDER, if kits::is_file_name(name) { name } else { "missing" })
}

/// `name`, or the first of "name 2", "name 3" … no project here has.
fn free_name(store: &Store, name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
    let name = if name.trim().is_empty() { "untitled".to_string() } else { name.trim().to_string() };
    let taken: HashSet<String> = store.entries().iter().filter(|l| matches!(l, Listed::Project(_))).map(|l| l.name().to_lowercase()).collect();
    std::iter::once(name.clone()).chain((2..).map(|n| format!("{name} {n}"))).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or(name)
}

/// What becomes of the bundle's kits.
#[derive(Default)]
struct Kits {
    /// A kit's id in the bundle, and the kit here it is.
    ids: HashMap<String, KitRef>,
    /// The numbers the samplers know them by that are others here.
    numbers: HashMap<u32, u32>,
    /// The ones to add, and where their sounds are.
    fresh: Vec<(Kit, Vec<Vec<kits::Source>>)>,
}

impl Kits {
    fn of(store: &Store, bundle: &Path, notes: &mut Vec<String>) -> Kits {
        let (here, theirs) = (kits::Store::new(store.data()), kits::Store::new(bundle));
        let mut out = Kits::default();
        let mine = here.list();
        let mut numbers: HashSet<u32> = mine.iter().map(|k| k.number).collect();
        for kit in theirs.list() {
            let sounds = sounds(&theirs, &kit);
            let (id, number) = (kit.id.clone(), kit.number);
            let same = mine.iter().find(|k| same_kit(&here, k, &kit, &sounds));
            let is = if let Some(k) = same {
                k.clone()
            } else {
                let mut k = kit;
                if sounds.iter().flatten().any(|s| s.len() == 0) {
                    notes.push(format!("the kit {} in it is not whole: it was left out", k.name));
                    continue;
                }
                if here.dir(&id).exists() {
                    k.id = kits::Store::new_id();
                }
                while k.number == 0 || k.number >= soundcraft_dsp::plugins::drum_sampler::MAX_CUSTOM_KIT || numbers.contains(&k.number) {
                    k.number = here.free_number();
                }
                numbers.insert(k.number);
                // Told apart from one here of the same name.
                let base = k.name.clone();
                let taken = |n: &str| mine.iter().any(|m| m.name.eq_ignore_ascii_case(n));
                for n in 2.. {
                    if !taken(&k.name) {
                        break;
                    }
                    k.name = format!("{base} {n}");
                }
                out.fresh.push((k.clone(), sounds));
                k
            };
            if is.number != number {
                out.numbers.insert(number, is.number);
            }
            out.ids.insert(id, KitRef { id: is.id, name: is.name });
        }
        out
    }

    /// A track's settings as they are here.
    fn settings(&self, t: &mut Value) {
        last_part(t, "origin");
        if let Some(k) = t.get_mut("kit")
            && let Some(is) = k.get("id").and_then(Value::as_str).and_then(|id| self.ids.get(id))
        {
            *k = json!(is);
        }
    }

    /// A track whose sampler plays one of the kits: by its number here.
    fn track(&self, t: &mut Value) {
        let Some(ins) = t.get_mut("instrument").filter(|i| i.get("plugin").and_then(Value::as_str) == Some(crate::model::drums::DRUM_SAMPLER)) else {
            return;
        };
        if let Some(n) = ins.get_mut("params").and_then(|p| p.get_mut("custom"))
            && let Some(is) = n.as_f64().and_then(|x| self.numbers.get(&(x.round() as u32)))
        {
            *n = json!(*is as f32);
        }
    }

    /// The project as it is here: under its own `id` and `name`, nothing in it naming a file
    /// outside it.
    fn project(&self, meta: ProjectFile, mut session: Session, id: &str, name: &str) -> Result<(ProjectFile, Session), String> {
        session.name = name.to_string();
        for s in &mut session.sources {
            s.path = audio_path(&s.path);
            s.unsaved = false;
        }
        for v in &mut session.videos {
            v.path = file_name(&v.path).to_string();
        }
        for t in &mut session.tracks {
            if let Some(i) = t.instrument.as_mut().filter(|i| i.plugin == crate::model::drums::DRUM_SAMPLER)
                && let Some(n) = i.params.get_mut("custom")
                && let Some(is) = self.numbers.get(&(n.round() as u32))
            {
                *n = *is as f32;
            }
        }
        let now = project::now();
        let mut meta = ProjectFile {
            id: id.to_string(),
            name: name.to_string(),
            created: meta.created.clamp(0, now),
            updated: now,
            lineage: None,
            agent: false,
            artifacts: Vec::new(),
            history_bytes: 0,
            ..meta
        };
        for t in meta.tracks.values_mut() {
            t.origin = t.origin.as_deref().map(|o| file_name(o).to_string());
            if let Some(is) = t.kit.as_ref().and_then(|k| self.ids.get(&k.id)) {
                t.kit = Some(is.clone());
            }
        }
        for c in meta.chop.values_mut() {
            c.file = file_name(&c.file).to_string();
        }
        for t in &mut meta.todos {
            t.shot = t.shot.take().filter(|s| jottings::shot_path_ok(s));
        }
        Ok((meta, session))
    }

    /// Adds the new ones to the user's; all or none.
    fn save(self, store: &Store) -> Result<Vec<Kit>, String> {
        let here = kits::Store::new(store.data());
        let mut added: Vec<Kit> = Vec::new();
        for (kit, sounds) in self.fresh {
            if let Err(e) = here.save(&kit, &sounds) {
                for k in &added {
                    let _ = here.delete(&k.id);
                }
                return Err(format!("the kit {}: {e}", kit.name));
            }
            added.push(kit);
        }
        Ok(added)
    }
}

/// Where the sounds of `kit` in `store` are.
fn sounds(store: &kits::Store, kit: &Kit) -> Vec<Vec<kits::Source>> {
    kit.instruments.iter().map(|i| i.samples.iter().filter_map(|s| store.sample_path(&kit.id, s)).map(kits::Source::File).collect()).collect()
}

/// Whether `a`, a kit here, has the instruments and sounds of `b`.
fn same_kit(here: &kits::Store, a: &Kit, b: &Kit, theirs: &[Vec<kits::Source>]) -> bool {
    a.instruments == b.instruments
        && sounds(here, a)
            .iter()
            .flatten()
            .zip(theirs.iter().flatten())
            .all(|(x, y)| x.len() == y.len() && x.len() > 0 && matches!((x.read(), y.read()), (Ok(x), Ok(y)) if x == y))
}

/// Adds the bundle's spaces to the user's, those whose names are free here and that are a
/// response tg-space reads.
fn add_spaces(store: &Store, bundle: &Path, notes: &mut Vec<String>) {
    let (from, to) = (bundle.join(spaces::SPACES_DIR), store.data().join(spaces::SPACES_DIR));
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    for e in std::fs::read_dir(&from).into_iter().flatten().filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.to_ascii_lowercase().ends_with(".json") {
            files.insert(name, e.path());
        }
    }
    for (name, path) in files {
        let there = to.join(&name);
        if there.exists() {
            if std::fs::read(&there).ok() != std::fs::read(&path).ok() {
                notes.push(format!("another space here is called {name} too: the project plays that one"));
            }
            continue;
        }
        let added = spaces::load_file(&path, &spaces::read_meta(&path))
            .and_then(|_| std::fs::create_dir_all(&to).and_then(|()| std::fs::rename(&path, &there)).map_err(|e| err(&there, e)));
        match added {
            Ok(()) => {
                let side = format!("{name}.json");
                if !to.join(&side).exists() {
                    let _ = std::fs::rename(from.join(&side), to.join(&side));
                }
            }
            Err(e) => notes.push(format!("the space {name} in it was left out: {e}")),
        }
    }
}
