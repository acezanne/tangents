//! Writing a bundle.

use super::used::{self, Parts, State};
use super::{MANIFEST, MAX_ENTRIES, MAX_TOTAL, Manifest, Options, PROJECT, Plugin, err, file_name};
use crate::chop_samples::ChopRef;
use crate::history::AudioKey;
use crate::history::carry::{self, Changes, Doc, Reader};
use crate::kits::{self, KitRef};
use crate::model::jottings;
use crate::model::project::{META_FILE, ProjectFile, SESSION_FILE, Store};
use crate::model::settings::Tracks;
use crate::spaces::SpaceRef;
use crate::{audio_files, chop_samples, spaces};
use serde_json::Value;
use soundcraft_engine::model::{FileFormat, RoomTone, Source, SourceId, Track};
use soundcraft_time::SampleRate;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use zip::CompressionMethod::{Deflated, Stored};

/// What was written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    pub file: PathBuf,
    pub bytes: u64,
    /// What to tell about it: what was missing and so is not in it.
    pub notes: Vec<String>,
}

/// An audio file the project names.
struct File {
    path: PathBuf,
    used: Parts,
    /// Its path in the bundle's project, and whether it is a float WAV there where it was another
    /// kind (none: not written, nothing uses it).
    there: Option<(String, bool)>,
}

/// The project's audio files, found as the app finds them.
struct Book {
    dir: PathBuf,
    session: PathBuf,
    files: Vec<File>,
    by_path: HashMap<PathBuf, usize>,
    /// Sources looked up already, by what names them.
    known: HashMap<(AudioKey, String), Option<usize>>,
    /// Where the history says audio went since a step named it.
    moved: HashMap<AudioKey, String>,
}

impl Book {
    /// The file source `s` plays: where the history says it went since a step named it, else where it says.
    fn find(&mut self, s: &Source) -> Option<usize> {
        let key = (AudioKey::of(s), s.path.clone());
        if let Some(i) = self.known.get(&key) {
            return *i;
        }
        let at = |p: &str| soundcraft_engine::io::stored_path(p, &self.session).ok().filter(|p| p.is_file());
        // (Where it went first: a step from before the first save names the file it was placed
        // from, of which the project has a copy since.)
        let path = self.moved.get(&key.0).and_then(|p| at(p)).or_else(|| at(&s.path));
        let i = path.map(|p| {
            let same = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            *self.by_path.entry(same).or_insert_with(|| {
                self.files.push(File { path: p, used: Parts::default(), there: None });
                self.files.len() - 1
            })
        });
        self.known.insert(key, i);
        i
    }

    /// Notes what a state uses.
    fn note(&mut self, sources: &[Source], state: &State) {
        let found: HashMap<SourceId, (usize, u64)> = sources.iter().filter_map(|s| Some((s.id, (self.find(s)?, s.frames)))).collect();
        used::parts(
            state,
            |id| found.get(&id).map(|f| f.1),
            |id, from, to| {
                if let Some((i, _)) = found.get(&id) {
                    self.files[*i].used.add(from, to);
                }
            },
        );
    }

    /// The sources as the bundle has them: those whose file is in it, and those whose file is
    /// not to be found (named, so the project still says what is missing).
    fn there(&mut self, sources: Vec<Source>) -> Vec<Source> {
        sources
            .into_iter()
            .filter_map(|mut s| {
                match self.find(&s) {
                    Some(i) => {
                        let (path, converted) = self.files[i].there.clone()?;
                        s.path = path;
                        s.unsaved = false;
                        if converted {
                            s.format = FileFormat::Wav;
                        }
                    }
                    None => s.path = format!("{}/{}", audio_files::FOLDER, kits::sample_file_name(file_name(&s.path), &[])),
                }
                Some(s)
            })
            .collect()
    }
}

/// Writes project `id`, as saved, into the bundle `out` (which takes the place of a file there
/// once it is whole). `plugins`: the third-party plugins it plays, by name. `tell`: how far it is
/// (0 to 1); false stops, and leaves nothing.
pub fn export(store: &Store, id: &str, out: &Path, o: Options, plugins: Vec<Plugin>, tell: &mut dyn FnMut(f32) -> bool) -> Result<Exported, String> {
    let meta = store.read(id)?;
    let part = {
        let mut p = out.as_os_str().to_owned();
        p.push(".part");
        PathBuf::from(p)
    };
    let made = write(store, &meta, &part, o, plugins, tell).and_then(|notes| {
        let bytes = std::fs::metadata(&part).map_err(|e| err(&part, e))?.len();
        std::fs::rename(&part, out).map_err(|e| err(out, e))?;
        Ok(Exported { file: out.to_path_buf(), bytes, notes })
    });
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

const STOPPED: &str = "export stopped";

fn write(
    store: &Store,
    meta: &ProjectFile,
    part: &Path,
    o: Options,
    plugins: Vec<Plugin>,
    tell: &mut dyn FnMut(f32) -> bool,
) -> Result<Vec<String>, String> {
    let mut go = |f: f32| if tell(f) { Ok(()) } else { Err(STOPPED.to_string()) };
    let mut notes = Vec::new();
    let session_file = store.session_path(&meta.id);
    let session = super::read_session(&session_file)?;
    let mut history = if o.history { Reader::open(&store.dir(&meta.id), None)? } else { None };
    let mut book = Book {
        dir: store.dir(&meta.id),
        session: session_file,
        files: Vec::new(),
        by_path: HashMap::new(),
        known: HashMap::new(),
        moved: history.as_ref().map(Reader::moved).unwrap_or_default(),
    };

    // What is used: by the project as it is, then by every step of its history.
    let tracks: Vec<Rc<Track>> = session.tracks.iter().cloned().map(Rc::new).collect();
    let now =
        State { tracks: &tracks, settings: &meta.tracks, tempo: &session.tempo, rate: session.sample_rate, room_tone: session.room_tone.as_ref() };
    book.note(&session.sources, &now);
    let mut refs = Refs::default();
    refs.note(&tracks, &meta.tracks, meta.chop.values(), meta.spaces.values());
    if let Some(h) = &mut history {
        let (mut sources, mut settings) = (Last::default(), Last::default());
        let lost = h.scan(|mut s| {
            go(0.0)?;
            let take = |from: &mut serde_json::Map<String, Value>, k: &str| from.remove(k).unwrap_or(Value::Null);
            let sources: Rc<Vec<Source>> = sources.of(take(&mut s.session, "sources"))?;
            let settings: Rc<Tracks> = settings.of(take(&mut s.tangents, "tracks"))?;
            let tempo = read(take(&mut s.session, "tempo"))?;
            let rate = SampleRate::new(read(take(&mut s.session, "sample_rate"))?).unwrap_or_default();
            let room_tone: Option<RoomTone> = read(take(&mut s.session, "room_tone"))?;
            let chop: BTreeMap<String, ChopRef> = read(take(&mut s.tangents, "chop"))?;
            let places: BTreeMap<String, SpaceRef> = read(take(&mut s.tangents, "spaces"))?;
            book.note(&sources, &State { tracks: &s.tracks, settings: &settings, tempo: &tempo, rate, room_tone: room_tone.as_ref() });
            refs.note(&s.tracks, &settings, chop.values(), places.values());
            Ok(())
        })?;
        if lost > 0 {
            notes.push(format!("{lost} steps of the history could not be read and were left out"));
        }
    }
    if !o.trim {
        for f in &mut book.files {
            f.used.add(0.0, 1.0);
        }
    }
    for s in &session.sources {
        if book.find(s).is_none() {
            notes.push(format!("{} is missing from the project, so it is not in the file", s.name));
        }
    }

    let total: u64 = book.files.iter().filter(|f| !f.used.is_empty()).filter_map(|f| std::fs::metadata(&f.path).ok()).map(|m| m.len()).sum();
    let mut z = Zip::new(part)?;
    // The audio first: it says what the files are called there.
    let mut names: Vec<String> = Vec::new();
    let mut read = 0u64;
    for f in book.files.iter_mut().filter(|f| !f.used.is_empty()) {
        let given = f.path.file_name().and_then(|n| n.to_str()).unwrap_or("audio.wav");
        // Silence in place of sound goes through memory where the kind of file must change; what
        // it is called then is known only once it is written.
        let tmp = (!f.used.whole() && !given.to_ascii_lowercase().ends_with(".wav")).then(|| crate::tempdir::TempDir::new("tangents-export"));
        let mut step = |n: u64| {
            read += n;
            go(0.9 * read as f32 / total.max(1) as f32)
        };
        let mut converted = false;
        let mut from = f.path.clone();
        if let Some(t) = &tmp {
            let held = t.join("audio");
            let mut w = std::io::BufWriter::new(std::fs::File::create(&held).map_err(|e| err(&held, e))?);
            converted = used::write(&f.path, &f.used, &mut w, &mut step)?;
            w.flush().map_err(|e| err(&held, e))?;
            from = held;
        }
        let name = kits::sample_file_name(&if converted { format!("{}.wav", kits::stem(given)) } else { given.to_string() }, &names);
        let there = format!("{}/{name}", audio_files::FOLDER);
        z.start(&format!("{PROJECT}/{there}"), !packed(&name))?;
        if tmp.is_some() {
            z.copy(&from)?;
        } else {
            converted = used::write(&from, &f.used, &mut z, &mut step)?;
        }
        names.push(name);
        f.there = Some((there, converted));
    }

    // tg-chop's samples, under names every system can write.
    let mut chops: HashMap<String, String> = HashMap::new();
    let mut names = Vec::new();
    for file in refs.chop.iter().filter(|f| kits::is_file_name(f)) {
        let from = book.dir.join(chop_samples::DIR).join(file);
        if from.is_file() {
            let name = kits::sample_file_name(file, &names);
            z.file(&format!("{PROJECT}/{}/{name}", chop_samples::DIR), &from, !packed(&name))?;
            chops.insert(file.clone(), name.clone());
            names.push(name);
        }
    }
    for shot in meta.todos.iter().filter_map(|t| t.shot.as_deref()).filter(|s| jottings::shot_path_ok(s)) {
        let from = book.dir.join(shot);
        if from.is_file() {
            z.file(&format!("{PROJECT}/{shot}"), &from, false)?;
        }
    }
    refs.spaces(store, &mut z)?;
    let kits = if o.kits { refs.kits(store, &mut z, &mut notes)? } else { Vec::new() };

    // The project itself, naming all that as it is there.
    let mut saved = session;
    saved.sources = book.there(std::mem::take(&mut saved.sources));
    for v in &mut saved.videos {
        v.path = file_name(&v.path).to_string();
    }
    z.bytes(&format!("{PROJECT}/{SESSION_FILE}"), saved.to_json().map_err(|e| e.to_string())?.as_bytes())?;
    let mut settings = meta.tracks.clone();
    for t in settings.values_mut() {
        t.origin = t.origin.as_deref().map(|o| file_name(o).to_string());
    }
    let mut chop = meta.chop.clone();
    for c in chop.values_mut() {
        c.file = chops.get(&c.file).unwrap_or(&c.file).clone();
    }
    let mut todos = meta.todos.clone();
    for t in &mut todos {
        // The recorded sessions stay behind.
        (t.mixdown, t.at) = (None, None);
    }
    let own = ProjectFile { tracks: settings, chop, todos, lineage: None, agent: false, artifacts: Vec::new(), history_bytes: 0, ..meta.clone() };
    z.bytes(&format!("{PROJECT}/{META_FILE}"), &serde_json::to_vec_pretty(&own).map_err(|e| e.to_string())?)?;

    let mut with_history = false;
    if let Some(h) = &history {
        let tmp = crate::tempdir::TempDir::new("tangents-export");
        let mut field = |_: Doc, name: &str, v: Value| match name {
            "sources" => retyped(v, |s: Vec<Source>| book.there(s)),
            "videos" => each(v, |v| last_part(v, "path")),
            "tracks" => each(v, |t| last_part(t, "origin")),
            _ => each(v, |c| {
                if let Some(n) = c.get("file").and_then(Value::as_str).and_then(|f| chops.get(f)).cloned() {
                    c["file"] = Value::String(n);
                }
            }),
        };
        let steps = carry::carry(
            h,
            &tmp,
            &mut Changes {
                session: &["sources", "videos"],
                tangents: &["tracks", "chop"],
                field: &mut field,
                track: None,
                tell: &mut |f| go(0.9 + 0.05 * f),
            },
        )?;
        with_history = steps > 0;
        if with_history {
            z.folder(&tmp.join(crate::history::DIR), &format!("{PROJECT}/{}", crate::history::DIR), &mut || go(0.96))?;
        }
    }
    let manifest = Manifest {
        kind: super::KIND.into(),
        format: super::FORMAT,
        app: crate::version::version_string(),
        name: meta.name.clone(),
        history: with_history,
        trimmed: o.trim,
        kits,
        plugins,
    };
    z.bytes(MANIFEST, &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?)?;
    z.finish()?;
    go(1.0)?;
    Ok(notes)
}

/// Whether a file of this name is compressed as it is.
fn packed(name: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    ["mp3", "flac", "ogg", "opus", "m4a", "aac", "mp4", "webm"].contains(&ext.as_str())
}

/// `v` read as a `T` (null: an empty one).
fn read<T: serde::de::DeserializeOwned + Default>(v: Value) -> Result<T, String> {
    if v.is_null() { Ok(T::default()) } else { serde_json::from_value(v).map_err(|e| e.to_string()) }
}

/// What was read last, kept for the next step: it is mostly the same.
struct Last<T>(Option<(Value, Rc<T>)>);

impl<T> Default for Last<T> {
    fn default() -> Self {
        Last(None)
    }
}

impl<T: serde::de::DeserializeOwned + Default> Last<T> {
    fn of(&mut self, v: Value) -> Result<Rc<T>, String> {
        match &self.0 {
            Some((was, t)) if *was == v => Ok(Rc::clone(t)),
            _ => {
                let t = Rc::new(read(v.clone())?);
                self.0 = Some((v, Rc::clone(&t)));
                Ok(t)
            }
        }
    }
}

/// `v`, a `T`, changed by `f` (left as it is when it is not one).
pub(super) fn retyped<T: serde::de::DeserializeOwned + serde::Serialize>(v: Value, f: impl FnOnce(T) -> T) -> Value {
    serde_json::from_value(v.clone()).ok().and_then(|t| serde_json::to_value(f(t)).ok()).unwrap_or(v)
}

/// `v` with `f` done to each of its elements or values.
pub(super) fn each(mut v: Value, mut f: impl FnMut(&mut Value)) -> Value {
    match &mut v {
        Value::Array(a) => a.iter_mut().for_each(&mut f),
        Value::Object(m) => m.values_mut().for_each(&mut f),
        _ => {}
    }
    v
}

/// The path under `key` in `v`, without its folders.
pub(super) fn last_part(v: &mut Value, key: &str) {
    if let Some(Value::String(p)) = v.get_mut(key) {
        *p = file_name(p).to_string();
    }
}

/// What the project names beside its audio.
#[derive(Default)]
struct Refs {
    chop: BTreeSet<String>,
    /// Spaces' ids.
    spaces: BTreeSet<String>,
    /// Kits' ids and names.
    kits: BTreeMap<String, String>,
}

impl Refs {
    fn note<'a>(
        &mut self,
        tracks: &[Rc<Track>],
        settings: &Tracks,
        chop: impl Iterator<Item = &'a ChopRef>,
        places: impl Iterator<Item = &'a SpaceRef>,
    ) {
        self.chop.extend(chop.map(|c| c.file.clone()));
        self.spaces.extend(places.map(|s| s.id.clone()));
        for k in tracks.iter().filter_map(|t| super::kit_of(t, settings)) {
            self.kits.entry(k.id).or_insert(k.name);
        }
    }

    /// The user's own spaces, with their notes.
    fn spaces(&self, store: &Store, z: &mut Zip) -> Result<(), String> {
        let dir = store.data().join(spaces::SPACES_DIR);
        for file in self.spaces.iter().filter_map(|id| id.strip_prefix("user:")).filter(|f| kits::is_file_name(f)) {
            for name in [file.to_string(), format!("{file}.json")] {
                let from = dir.join(&name);
                if from.is_file() {
                    z.file(&format!("{}/{name}", spaces::SPACES_DIR), &from, !packed(&name))?;
                }
            }
        }
        Ok(())
    }

    /// The kits, whole ones; which went in.
    fn kits(&self, store: &Store, z: &mut Zip, notes: &mut Vec<String>) -> Result<Vec<KitRef>, String> {
        let store = kits::Store::new(store.data());
        let mut out = Vec::new();
        for (id, name) in &self.kits {
            let kit = store.load(id).ok();
            let files: Option<Vec<(String, PathBuf)>> = kit.as_ref().and_then(|k| {
                let names: BTreeSet<&String> = k.instruments.iter().flat_map(|i| &i.samples).collect();
                names.into_iter().map(|s| Some((s.clone(), store.sample_path(id, s).filter(|p| p.is_file())?))).collect()
            });
            let (Some(kit), Some(files)) = (kit, files) else {
                notes.push(format!("the kit {name} is missing, or some of its sounds are: it is not in the file"));
                continue;
            };
            z.bytes(&format!("{}/{id}/{}", kits::KITS_DIR, kits::KIT_FILE), &serde_json::to_vec_pretty(&kit).map_err(|e| e.to_string())?)?;
            for (s, from) in files {
                z.file(&format!("{}/{id}/{}/{s}", kits::KITS_DIR, kits::SAMPLES_DIR), &from, !packed(&s))?;
            }
            out.push(KitRef { id: id.clone(), name: kit.name });
        }
        Ok(out)
    }
}

/// The zip being written: no more goes in than an import takes.
struct Zip {
    path: PathBuf,
    z: zip::ZipWriter<std::io::BufWriter<std::fs::File>>,
    bytes: u64,
    entries: usize,
}

impl Zip {
    fn new(path: &Path) -> Result<Zip, String> {
        let f = std::fs::File::create(path).map_err(|e| err(path, e))?;
        Ok(Zip { path: path.to_path_buf(), z: zip::ZipWriter::new(std::io::BufWriter::new(f)), bytes: 0, entries: 0 })
    }

    fn start(&mut self, name: &str, squeeze: bool) -> Result<(), String> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err("the project has too many files for one bundle: export it without its history".into());
        }
        let how = zip::write::SimpleFileOptions::default().compression_method(if squeeze { Deflated } else { Stored }).large_file(true);
        self.z.start_file(name, how).map_err(|e| err(&self.path, e))
    }

    fn bytes(&mut self, name: &str, b: &[u8]) -> Result<(), String> {
        self.start(name, true)?;
        self.write_all(b).map_err(|e| err(&self.path, e))
    }

    fn file(&mut self, name: &str, from: &Path, squeeze: bool) -> Result<(), String> {
        self.start(name, squeeze)?;
        self.copy(from)
    }

    /// The whole of `from` into the file started.
    fn copy(&mut self, from: &Path) -> Result<(), String> {
        let mut f = std::fs::File::open(from).map_err(|e| err(from, e))?;
        std::io::copy(&mut f, self).map(drop).map_err(|e| err(from, e))
    }

    /// Folder `dir` and all in it, as `name` (the history's objects: packed already).
    fn folder(&mut self, dir: &Path, name: &str, go: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
        go()?;
        let mut all: Vec<_> = std::fs::read_dir(dir).map_err(|e| err(dir, e))?.collect::<Result<_, _>>().map_err(|e| err(dir, e))?;
        all.sort_by_key(std::fs::DirEntry::file_name);
        for e in all {
            let there = format!("{name}/{}", e.file_name().to_string_lossy());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                self.folder(&e.path(), &there, go)?;
            } else {
                let log = e.file_name() == "log";
                self.file(&there, &e.path(), log)?;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<(), String> {
        let Zip { path, z, .. } = self;
        let f = z.finish().map_err(|e| err(&path, e))?;
        f.into_inner().map_err(|e| err(&path, e))?.sync_all().map_err(|e| err(&path, e))
    }
}

impl Write for Zip {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.bytes += b.len() as u64;
        if self.bytes > MAX_TOTAL {
            return Err(std::io::Error::other("the project is too large for one bundle"));
        }
        self.z.write(b)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.z.flush()
    }
}
