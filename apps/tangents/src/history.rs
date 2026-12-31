//! The editing history on disk: every undo step of a project, kept in the project's `History`
//! folder, so undo reaches back without limit, across quitting and reopening, until trimmed.
//!
//! Steps form a tree (each names its parent): editing after an undo starts a new branch and the
//! steps undone stay, off the current line. Every step holds the whole state it leads to (the
//! engine's session and the tangents file), stored as content-addressed objects, so a step can be
//! restored on its own and unchanged parts are written once. Writing happens on a worker thread,
//! in order; the audio thread never sees any of it. See `app::history` for how the app's undo and
//! redo walk it.
//!
//! # Format (version 1)
//!
//! `<project>/History/` holds:
//!
//! - `objects/<2 hex>/<30 hex>`: blobs, each named by the first 128 bits of the SHA-256 of its
//!   content (lowercase hex; the name is the hash, split after two characters). On disk a blob is
//!   one tag byte then the content: tag 0 stored as is, tag 1 compressed with zlib (deflate). A
//!   blob whose content does not hash to its name is damaged and treated as missing.
//! - `log`: the history, one JSON record per line (UTF-8, each line ends with `\n`). Records are
//!   only ever appended; a trim rewrites the file whole (through a temporary file and a rename).
//!   A line that is not a complete record (a torn last line after a crash, or a kind this version
//!   does not know) is skipped. Kinds:
//!   - `{"kind":"history","format":1}`: the first line.
//!   - `{"kind":"step","id","parent","time","label","tracks","row","session","tangents","mark","bytes"}`:
//!     a step. `id` is 16 hex digits, unique; `parent` the step it follows (null: the first one
//!     kept); `time` UTC, RFC 3339 to the second; `label` what was done (may be empty); `tracks`
//!     the ids of the tracks it changed; `row` (optional, newer steps only) the drum row it changed
//!     when it changed one row alone, by its shorthand ("bd"); `session` and `tangents` the root
//!     objects of the state it
//!     leads to; `mark` the canvas mark that state holds; `bytes` what the step added on disk.
//!     A step record makes it the current step.
//!   - `{"kind":"head","id","time"}`: the current step moved (undo, redo).
//!   - `{"kind":"audio","source":{"id","name","frames","channels"},"path"}`: where the audio of a
//!     source was found when the project was opened (its path in the saved session, relative to
//!     the project), for steps that name it by an older path.
//!
//! A state is a JSON document cut into objects: the root object of a session is the session's
//! JSON with each track replaced by `{"\u0000t": <hash>, "id": <track id>}` (the track's own
//! object). Within any object, a value may be a reference: `{"\u0000n": <hash>}` (the JSON
//! value in that object), `{"\u0000s": <hash>}` (a string: the object's bytes, UTF-8) or
//! `{"\u0000c": <list>}` (an array: the concatenation of the arrays in the objects whose hashes
//! `<list>` holds; `<list>` may itself be a reference). Long strings (plugin states), long arrays
//! (notes) and large objects become references, so a change rewrites only the objects on its path.
//! The tangents file's root object is its JSON, cut the same way.

#[cfg(test)]
mod tests;

use crate::model::project::ProjectFile;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use soundcraft_engine::model::Session;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

/// The history's folder in a project.
pub const DIR: &str = "History";
const OBJECTS: &str = "objects";
const LOG: &str = "log";
/// The format this version writes and reads.
pub const FORMAT: u32 = 1;

const REF_NODE: &str = "\u{0}n";
const REF_STR: &str = "\u{0}s";
const REF_CHUNKS: &str = "\u{0}c";
const REF_TRACK: &str = "\u{0}t";
/// Strings longer than this become objects of their own.
const LONG_STRING: usize = 1024;
/// Arrays longer than this are cut into chunks.
const LONG_ARRAY: usize = 64;
/// Objects and arrays whose JSON is longer than this become objects of their own.
const LARGE_NODE: usize = 1024;
/// A chunk ends after an element whose hash is 31 modulo this (so 32 elements on average),
/// and never holds more than `MAX_CHUNK`.
const CHUNK_MODULUS: u64 = 32;
const MAX_CHUNK: usize = 128;

pub type Hash = String;

/// The name of `bytes`: the first 128 bits of their SHA-256, in hex.
pub fn hash_of(bytes: &[u8]) -> Hash {
    use sha2::Digest;
    let d = sha2::Sha256::digest(bytes);
    d.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn is_hash(h: &str) -> bool {
    h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// UTC now, RFC 3339 to the second.
pub fn now_utc() -> String {
    let secs = crate::model::project::now();
    chrono::DateTime::from_timestamp(secs, 0).map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default()
}

fn unix_of(time: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(time).ok().map(|d| d.timestamp())
}

/// A fresh step id: 16 hex digits.
pub fn new_step_id() -> String {
    let mut b = [0u8; 8];
    if getrandom::fill(&mut b).is_err() {
        // No system randomness: the clock and a counter (ids need only be unique in a project).
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        b = (n ^ COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).rotate_left(40)).to_be_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A source's audio, told apart from other audio by more than its id (ids can come back on
/// another branch for other audio).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AudioKey {
    pub id: u64,
    pub name: String,
    pub frames: u64,
    pub channels: u16,
}

impl AudioKey {
    pub fn of(s: &soundcraft_engine::model::Source) -> AudioKey {
        AudioKey { id: s.id.0, name: s.name.clone(), frames: s.frames, channels: s.channels }
    }
}

/// A step of the history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub parent: Option<String>,
    pub time: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<u64>,
    /// The drum row it changed, when one row alone ("bd"; none in older logs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    /// Empty while the step is still being written.
    pub session: Hash,
    pub tangents: Hash,
    #[serde(default)]
    pub mark: u64,
    #[serde(default)]
    pub bytes: u64,
}

impl Step {
    /// Whether its state is on disk (else it is still on its way).
    pub fn written(&self) -> bool {
        !self.session.is_empty()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Record {
    History { format: u32 },
    Step(Step),
    Head { id: String, time: String },
    Audio { source: AudioKey, path: String },
    /// Step `id` and all that follows it are no longer part of the history (a step taken back
    /// for good, see [`History::forget`]). A tangents from before this record reads past it
    /// and still shows the step.
    Forget { id: String },
}

/// What a step restores of the tangents file (see `app::history::meta_at`). The rest of the file
/// is how the project is looked at and what it is called: a change there is no step.
const STEP_FIELDS: [&str; 10] =
    ["shapes", "grid", "tracks", "matrix", "sections", "scratchpad", "progressions", "structures", "note_links", "chords"];

/// The history as known: its steps, the current one, and what the log says about audio.
#[derive(Debug, Default)]
pub struct Tree {
    steps: HashMap<String, Step>,
    /// Ids in the order the steps were made.
    order: Vec<String>,
    /// Each step's children, in the order they were made.
    kids: HashMap<String, Vec<String>>,
    head: Option<String>,
    /// When each step was last current (a counter): redo goes to the child current last.
    visits: HashMap<String, u64>,
    seq: u64,
    aliases: HashMap<AudioKey, String>,
    /// Steps whose state could not be read back.
    damaged: HashSet<String>,
    /// The history folder's size in bytes.
    pub bytes: u64,
}

impl Tree {
    pub fn head(&self) -> Option<&str> {
        self.head.as_deref()
    }

    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.get(id)
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Every step, oldest first.
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.order.iter().filter_map(|id| self.steps.get(id))
    }

    /// The step before `id`, if the history still holds it.
    pub fn parent(&self, id: &str) -> Option<&str> {
        self.steps.get(id)?.parent.as_deref().filter(|p| self.steps.contains_key(*p))
    }

    /// The steps made after `id`, oldest first.
    pub fn children(&self, id: &str) -> Vec<&str> {
        self.kids.get(id).map(|k| k.iter().filter(|c| self.steps.contains_key(*c)).map(String::as_str).collect()).unwrap_or_default()
    }

    /// The step redo goes to from `id`: of the steps made after it, the one current last.
    pub fn redo_child(&self, id: &str) -> Option<&str> {
        self.children(id).into_iter().max_by_key(|c| self.visits.get(*c).copied().unwrap_or(0))
    }

    /// The steps from the first one kept to the current one (stage 2's timeline reads it).
    pub fn line(&self) -> Vec<&Step> {
        let mut out = Vec::new();
        let mut at = self.head.as_deref();
        let mut seen = HashSet::new();
        while let Some(id) = at {
            if !seen.insert(id) {
                break;
            }
            let Some(s) = self.steps.get(id) else { break };
            out.push(s);
            at = self.parent(id);
        }
        out.reverse();
        out
    }

    /// The steps redo walks from the current one, in order (the current line's later part).
    pub fn redo_line(&self) -> Vec<&Step> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut at = self.head.as_deref();
        while let Some(id) = at.and_then(|a| self.redo_child(a)) {
            if !seen.insert(id) {
                break;
            }
            let Some(s) = self.steps.get(id) else { break };
            out.push(s);
            at = Some(id);
        }
        out
    }

    /// The end of the line that starts at `id` (following redo), and how many steps it has.
    pub fn tip_from<'a>(&'a self, id: &'a str) -> (&'a str, usize) {
        let mut at = id;
        let mut n = 1;
        let mut seen = HashSet::new();
        while let Some(c) = self.redo_child(at) {
            if !seen.insert(c) {
                break;
            }
            at = c;
            n += 1;
        }
        (at, n)
    }

    /// When step `id` was last current (0: never in this log).
    pub fn visited(&self, id: &str) -> u64 {
        self.visits.get(id).copied().unwrap_or(0)
    }

    /// Steps off the current line (undone, then edited past: kept, not deleted).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn branched(&self) -> Vec<&Step> {
        let on: HashSet<&str> = self.line().iter().map(|s| s.id.as_str()).collect();
        let mut later = HashSet::new();
        // Steps that follow the current one on its redo line are not abandoned either.
        let mut at = self.head.clone();
        while let Some(id) = at {
            let next = self.redo_child(&id).map(str::to_string);
            if let Some(n) = &next
                && !later.insert(n.clone())
            {
                break;
            }
            at = next;
        }
        self.steps().filter(|s| !on.contains(s.id.as_str()) && !later.contains(&s.id)).collect()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn damaged(&self, id: &str) -> bool {
        self.damaged.contains(id)
    }

    pub fn alias(&self, k: &AudioKey) -> Option<&str> {
        self.aliases.get(k).map(String::as_str)
    }

    /// Makes `id` current, and the line to it the one redo follows from every step before it:
    /// the steps along the way that are one of several after their own (then `id`) are visited,
    /// in order. Returns them (the steps a log records as current).
    fn go_to(&mut self, id: &str) -> Vec<String> {
        let mut path = vec![id.to_string()];
        let mut at = id.to_string();
        while let Some(p) = self.parent(&at).map(str::to_string) {
            if path.len() > self.steps.len() {
                break;
            }
            if self.kids.get(&p).is_some_and(|k| k.len() > 1) {
                path.push(at.clone());
            }
            at = p;
        }
        path.dedup();
        path.reverse();
        // `id` itself last (it may also be a choice).
        path.retain(|x| x != id);
        path.push(id.to_string());
        for x in &path {
            self.visit(x);
        }
        path
    }

    fn visit(&mut self, id: &str) {
        self.seq += 1;
        self.visits.insert(id.to_string(), self.seq);
        self.head = Some(id.to_string());
    }

    fn add(&mut self, s: Step) {
        let id = s.id.clone();
        if !self.steps.contains_key(&id) {
            self.order.push(id.clone());
            if let Some(p) = &s.parent {
                self.kids.entry(p.clone()).or_default().push(id.clone());
            }
        }
        self.steps.insert(id.clone(), s);
        self.visit(&id);
    }

    fn apply(&mut self, r: Record) {
        match r {
            Record::History { .. } => {}
            Record::Step(s) => self.add(s),
            Record::Head { id, .. } => {
                if self.steps.contains_key(&id) {
                    self.visit(&id);
                }
            }
            Record::Audio { source, path } => {
                self.aliases.insert(source, path);
            }
            Record::Forget { id } => self.forget(&id),
        }
    }

    /// Step `id` and every step after it leave the tree. Was one of them current, the step
    /// before `id` is.
    fn forget(&mut self, id: &str) {
        if !self.steps.contains_key(id) {
            return;
        }
        let before = self.steps.get(id).and_then(|s| s.parent.clone());
        let mut gone = HashSet::new();
        let mut next = vec![id.to_string()];
        while let Some(x) = next.pop() {
            if gone.insert(x.clone()) {
                next.extend(self.kids.remove(&x).unwrap_or_default());
            }
        }
        self.steps.retain(|k, _| !gone.contains(k));
        self.order.retain(|k| !gone.contains(k));
        self.visits.retain(|k, _| !gone.contains(k));
        self.damaged.retain(|k| !gone.contains(k));
        for kids in self.kids.values_mut() {
            kids.retain(|k| !gone.contains(k));
        }
        if self.head.as_ref().is_some_and(|h| gone.contains(h)) {
            self.head = before.filter(|b| self.steps.contains_key(b));
        }
    }

    /// The history in a log's text: complete records only.
    fn parse(text: &str) -> Tree {
        let mut t = Tree::default();
        let mut rest = text;
        while let Some(end) = rest.find('\n') {
            let line = &rest[..end];
            rest = &rest[end + 1..];
            if let Ok(r) = serde_json::from_str::<Record>(line) {
                t.apply(r);
            }
        }
        t
    }
}

/// How much of the history a trim keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The steps of the last so many days.
    Days(u32),
    /// The last so many steps.
    Steps(usize),
    /// Only the current step (the project as it is).
    Nothing,
}

/// The choices a trim offers.
pub const KEEPS: [Keep; 3] = [Keep::Days(7), Keep::Steps(100), Keep::Nothing];

impl Keep {
    pub fn label(self) -> String {
        match self {
            Keep::Days(d) => format!("keep the last {d} days"),
            Keep::Steps(n) => format!("keep the last {n} steps"),
            Keep::Nothing => "keep only the project as it is".into(),
        }
    }
}

/// What a trim would free (or freed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Freed {
    pub steps_left: usize,
    /// History objects no longer needed.
    pub objects: u64,
    /// Audio files nothing kept uses any more (and how many).
    pub audio: u64,
    pub audio_files: usize,
}

impl Freed {
    pub fn total(&self) -> u64 {
        self.objects + self.audio
    }
}

/// The history's size, and what each trim choice would free.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Survey {
    pub bytes: u64,
    pub steps: usize,
    pub choices: Vec<(Keep, Freed)>,
}

/// The state of a step, read back.
pub struct State {
    pub session: Session,
    pub meta: ProjectFile,
}

/// What is not to be thrown away by a trim besides the steps kept: the audio the open project
/// uses now (its sources' files, as found) and the saved session file.
#[derive(Clone, Debug, Default)]
pub struct InUse {
    pub files: Vec<PathBuf>,
}

enum Job {
    Step { step: Step, session: Arc<Session>, meta: Box<ProjectFile> },
    Opened { id: String, session: Arc<Session>, meta: Box<ProjectFile>, mark: u64, reply: Sender<()> },
    Head { id: String },
    Forget { id: String },
    Audio { key: AudioKey, path: String },
    Flush(Sender<()>),
    Survey { in_use: InUse, reply: Sender<Result<Survey, String>> },
    Trim { keep: Keep, in_use: InUse, trash: Option<PathBuf>, reply: Sender<Result<Freed, String>> },
}

struct Shared {
    tree: Tree,
    trouble: Option<String>,
}

/// A project's history: the tree as known, and the worker writing it.
pub struct History {
    project: PathBuf,
    shared: Arc<Mutex<Shared>>,
    tx: Option<Sender<Job>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl History {
    /// The history of the project in folder `project` (read now; an absent or unreadable one is
    /// empty). Nothing is written until the first step.
    pub fn open(project: &Path) -> History {
        let root = project.join(DIR);
        let text = std::fs::read(root.join(LOG)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let mut tree = Tree::parse(&text);
        tree.bytes = folder_size(&root);
        let shared = Arc::new(Mutex::new(Shared { tree, trouble: None }));
        let (tx, rx) = channel();
        let worker = Worker::new(project.to_path_buf(), Arc::clone(&shared));
        let handle = std::thread::Builder::new().name("tangents history".into()).spawn(move || worker.run(rx)).ok();
        let tx = handle.as_ref().map(|_| tx);
        History { project: project.to_path_buf(), shared, tx, worker: handle }
    }

    fn send(&self, job: Job) {
        let sent = self.tx.as_ref().is_some_and(|tx| tx.send(job).is_ok());
        if !sent {
            lock(&self.shared).trouble.get_or_insert_with(|| "the history is not being written".into());
        }
    }

    /// Reads the tree.
    pub fn read<R>(&self, f: impl FnOnce(&Tree) -> R) -> R {
        f(&lock(&self.shared).tree)
    }

    /// A problem writing the history since the last call (it never stops editing or saving).
    pub fn take_trouble(&self) -> Option<String> {
        lock(&self.shared).trouble.take()
    }

    /// A new step after `parent`, leading to `session` and `meta`: current at once, written in
    /// the background.
    pub fn append(&self, parent: Option<String>, label: &str, session: Arc<Session>, meta: &ProjectFile, mark: u64) -> String {
        self.append_about(parent, label, None, session, meta, mark)
    }

    /// [`History::append`], noting the drum row the step changed (see [`Step::row`]).
    pub fn append_about(
        &self,
        parent: Option<String>,
        label: &str,
        row: Option<String>,
        session: Arc<Session>,
        meta: &ProjectFile,
        mark: u64,
    ) -> String {
        let step = Step {
            id: new_step_id(),
            parent,
            time: now_utc(),
            label: label.to_string(),
            tracks: Vec::new(),
            row,
            session: String::new(),
            tangents: String::new(),
            mark,
            bytes: 0,
        };
        let id = step.id.clone();
        lock(&self.shared).tree.add(step.clone());
        self.send(Job::Step { step, session, meta: Box::new(volatile_cleared(meta)) });
        id
    }

    /// The project was opened at `session` and `meta`: when that is not the current step's state
    /// (a project from before the history, or saved past it), a step "opened" leads to it. Waits
    /// for the answer; returns the current step.
    pub fn opened(&self, session: Arc<Session>, meta: &ProjectFile, mark: u64) -> Option<String> {
        let (reply, rx) = channel();
        self.send(Job::Opened { id: new_step_id(), session, meta: Box::new(volatile_cleared(meta)), mark, reply });
        let _ = rx.recv();
        self.read(|t| t.head.clone())
    }

    /// Step `id` is current now (an undo or redo).
    pub fn set_head(&self, id: &str) {
        let mut s = lock(&self.shared);
        if s.tree.head.as_deref() == Some(id) || !s.tree.steps.contains_key(id) {
            return;
        }
        s.tree.visit(id);
        drop(s);
        self.send(Job::Head { id: id.to_string() });
    }

    /// Step `id` and all that follows it are taken out of the history: a step taken back for
    /// good (a take thrown away, whose files go), which redo must not lead to again, now or after
    /// the project is opened anew. Their objects go with the next trim.
    pub fn forget(&self, id: &str) {
        let mut s = lock(&self.shared);
        if !s.tree.steps.contains_key(id) {
            return;
        }
        s.tree.forget(id);
        drop(s);
        self.send(Job::Forget { id: id.to_string() });
    }

    /// Step `id` is current for now, not yet written (the timeline's handle on its way):
    /// [`History::commit_head`] writes where it stops. Redo from any step before it leads to it.
    pub fn preview_head(&self, id: &str) {
        let mut s = lock(&self.shared);
        if s.tree.steps.contains_key(id) {
            s.tree.go_to(id);
        }
    }

    /// Writes that step `id` is current, and that the line to it is the one used last (after
    /// [`History::preview_head`], or for a jump).
    pub fn commit_head(&self, id: &str) {
        let path = {
            let mut s = lock(&self.shared);
            if !s.tree.steps.contains_key(id) {
                return;
            }
            s.tree.go_to(id)
        };
        for c in path {
            self.send(Job::Head { id: c });
        }
    }

    /// The audio of source `key` is at `path` (relative to the project) as saved.
    pub fn note_audio(&self, key: AudioKey, path: &str) {
        let mut s = lock(&self.shared);
        if s.tree.aliases.get(&key).map(String::as_str) == Some(path) {
            return;
        }
        s.tree.aliases.insert(key.clone(), path.to_string());
        drop(s);
        self.send(Job::Audio { key, path: path.to_string() });
    }

    /// Waits until everything sent so far is on disk (or failed).
    pub fn flush(&self) {
        let (reply, rx) = channel();
        self.send(Job::Flush(reply));
        let _ = rx.recv();
    }

    /// The state step `id` leads to. An error (the step is unknown, or its objects are missing
    /// or damaged) marks it damaged.
    pub fn load(&self, id: &str) -> Result<State, String> {
        self.flush();
        let step = self.read(|t| t.step(id).cloned()).ok_or("that step is no longer in the history")?;
        let r = (|| {
            if !step.written() {
                return Err("that step was never written".to_string());
            }
            let objects = Objects::new(&self.project.join(DIR));
            let session = objects.session(&step.session)?;
            let meta: ProjectFile = serde_json::from_value(objects.value(&step.tangents)?).map_err(|e| e.to_string())?;
            Ok(State { session, meta })
        })();
        if r.is_err() {
            lock(&self.shared).tree.damaged.insert(id.to_string());
        }
        r
    }

    /// The history's size and what each trim choice would free (on the worker; waits).
    #[cfg(test)]
    pub fn survey(&self, in_use: InUse) -> Result<Survey, String> {
        self.survey_later(in_use).recv().map_err(|_| "the history is not being written".to_string())?
    }

    /// [`History::survey`], answered on the receiver returned.
    pub fn survey_later(&self, in_use: InUse) -> Receiver<Result<Survey, String>> {
        let (reply, rx) = channel();
        self.send(Job::Survey { in_use, reply });
        rx
    }

    /// Trims the history to `keep`: the current step always stays; objects nothing kept needs are
    /// deleted, and audio files nothing kept (nor `in_use`) uses go to `trash` (deleted when
    /// there is none or moving fails). Not undoable. Waits.
    pub fn trim(&self, keep: Keep, in_use: InUse, trash: Option<PathBuf>) -> Result<Freed, String> {
        let (reply, rx) = channel();
        self.send(Job::Trim { keep, in_use, trash, reply });
        rx.recv().map_err(|_| "the history is not being written".to_string())?
    }
}

impl Drop for History {
    fn drop(&mut self) {
        // Whatever is still on its way is written first.
        self.tx = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// The tangents file as the history keeps it: without what a save writes into it (times, the
/// list's summary, the history's size), without its lineage (where it came from, written once
/// the first step is) and without its artifacts (mixdowns made: markers on the timeline, kept
/// in the tangents file alone), which say nothing of the state.
fn volatile_cleared(meta: &ProjectFile) -> ProjectFile {
    ProjectFile {
        updated: 0,
        history_bytes: 0,
        bars: 0,
        bpm: 0.0,
        synth_instrument: String::new(),
        drum_instrument: String::new(),
        lineage: None,
        agent: false,
        artifacts: Vec::new(),
        // Nor is what was playing, and where, and what floated, when it was saved.
        playing: None,
        playhead: 0,
        floating: None,
        // The project's own words (tags, notes, to-dos) are not part of its music's states.
        tags: Vec::new(),
        notes: String::new(),
        todos: Vec::new(),
        ..meta.clone()
    }
}

/// The current step of the history in project folder `project`, and its canvas mark (none: no
/// history, or no step in it). Reads the log only.
pub fn head_of(project: &Path) -> Option<(String, u64)> {
    let bytes = std::fs::read(project.join(DIR).join(LOG)).ok()?;
    let tree = Tree::parse(&String::from_utf8_lossy(&bytes));
    let head = tree.head()?;
    Some((head.to_string(), tree.step(head)?.mark))
}

/// The format of the history in project folder `project` when a newer tangents wrote it (none:
/// it is this build's, or there is no history). A newer history is not opened: this build would
/// not know all it says, and a trim would throw away what it does not know.
pub fn newer(project: &Path) -> Option<u32> {
    use std::io::BufRead;
    let mut first = String::new();
    std::io::BufReader::new(std::fs::File::open(project.join(DIR).join(LOG)).ok()?).read_line(&mut first).ok()?;
    match serde_json::from_str::<Record>(first.trim_end()).ok()? {
        Record::History { format } if format > FORMAT => Some(format),
        _ => None,
    }
}

/// Makes project `id`'s tangents file again from the current step of its history, when the file
/// is missing or cannot be read (a write cut short, say) and the session is there. The file that
/// could not be read is kept beside it ([`crate::model::project::META_BAD`]). What a step does
/// not hold is not recovered: the project's tags, notes and to-dos, its mixdowns' markers and
/// which project it is a version of.
pub fn recover_meta(store: &crate::model::project::Store, id: &str) -> Result<ProjectFile, String> {
    use crate::model::project::{META_BAD, META_FILE, NEWER};
    let dir = store.dir(id);
    if store.read(id).is_ok() {
        return Err("its tangents file can be read: nothing to recover".into());
    }
    if store.newer(id).is_some() || newer(&dir).is_some() {
        return Err(format!("it was {NEWER}: update tangents to open it"));
    }
    if !store.session_path(id).is_file() {
        return Err("its session is missing".into());
    }
    if let Some(h) = crate::lock::holder(&dir) {
        return Err(format!("it is {}", crate::lock::held_text(&h)));
    }
    let (head, _) = head_of(&dir).ok_or("its history holds no step to recover it from")?;
    let state = History::open(&dir).load(&head).map_err(|e| format!("its history cannot be read: {e}"))?;
    let mut meta = state.meta;
    if meta.id != id {
        return Err("its history names another project".into());
    }
    meta.updated = crate::model::project::now();
    let file = dir.join(META_FILE);
    if file.is_file() {
        std::fs::rename(&file, dir.join(META_BAD)).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let last = store.last_note();
    let written = store.write(&meta);
    store.put_last_note(last.as_deref());
    written.map(|()| meta)
}

/// Starts the history of project folder `project` (none there yet) with one step, `label`,
/// leading to `session` and `meta`, and waits for it to be on disk: its id and its state's root
/// objects (session, tangents file). A new version's common ancestor with its parent.
pub fn write_first(project: &Path, label: &str, session: Session, meta: &ProjectFile, mark: u64) -> Result<(String, Hash, Hash), String> {
    let h = History::open(project);
    let id = h.append(None, label, Arc::new(session), meta, mark);
    h.flush();
    if let Some(e) = h.take_trouble() {
        return Err(e);
    }
    let step = h.read(|t| t.step(&id).cloned()).filter(Step::written).ok_or("the first step was not written")?;
    Ok((id, step.session, step.tangents))
}

/// The steps nothing follows: where each line ends.
pub fn fork_ends(t: &Tree) -> Vec<&str> {
    let parents: HashSet<&str> = t.steps().filter_map(|s| s.parent.as_deref()).collect();
    t.order.iter().map(String::as_str).filter(|id| !parents.contains(id)).collect()
}

/// How many steps the line ending at `leaf` has since it left another (since the start, when
/// it never did).
pub fn fork_len(t: &Tree, leaf: &str) -> usize {
    let mut n = 1;
    let mut at = leaf;
    while let Some(p) = t.parent(at) {
        if t.children(p).len() > 1 || n > t.len() {
            break;
        }
        n += 1;
        at = p;
    }
    n
}

fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

// ---- objects ---------------------------------------------------------------------------------

/// The object store.
struct Objects {
    dir: PathBuf,
    /// Objects known to be there.
    known: HashSet<Hash>,
    /// Contents stored in this run, by a quick in-memory hash (SipHash, two keys: 128 bits), so
    /// unchanged parts are not hashed with SHA-256 again.
    seen: HashMap<(u64, u64, usize), Hash>,
    keys: (std::collections::hash_map::RandomState, std::collections::hash_map::RandomState),
    /// Bytes written since the last `take_written`.
    written: u64,
}

impl Objects {
    fn new(history: &Path) -> Objects {
        Objects { dir: history.join(OBJECTS), known: HashSet::new(), seen: HashMap::new(), keys: Default::default(), written: 0 }
    }

    fn path(&self, h: &str) -> PathBuf {
        self.dir.join(&h[..2]).join(&h[2..])
    }

    fn take_written(&mut self) -> u64 {
        std::mem::take(&mut self.written)
    }

    /// Stores `bytes` (once: an object already there is not written again).
    fn put(&mut self, bytes: &[u8]) -> Result<Hash, String> {
        use std::hash::BuildHasher;
        let quick = (self.keys.0.hash_one(bytes), self.keys.1.hash_one(bytes), bytes.len());
        if let Some(h) = self.seen.get(&quick)
            && self.known.contains(h)
        {
            return Ok(h.clone());
        }
        let h = hash_of(bytes);
        self.seen.insert(quick, h.clone());
        if self.known.contains(&h) {
            return Ok(h);
        }
        let path = self.path(&h);
        // A file left empty by a crash is written again.
        if std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() > 0) {
            self.known.insert(h.clone());
            return Ok(h);
        }
        let mut data = Vec::with_capacity(bytes.len() / 3 + 16);
        if bytes.len() > 64 {
            data.push(1);
            let mut z = flate2::write::ZlibEncoder::new(data, flate2::Compression::default());
            z.write_all(bytes).map_err(|e| e.to_string())?;
            data = z.finish().map_err(|e| e.to_string())?;
        } else {
            data.push(0);
            data.extend_from_slice(bytes);
        }
        let folder = path.parent().unwrap_or(&self.dir);
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let tmp = self.dir.join(format!("{h}.tmp"));
        let r = (|| {
            // Written whole under another name, then renamed: an object is all there or not at
            // all. Not synced one by one (that would cost a few milliseconds each): the log's
            // record is, after them; an object lost to a crash makes its step "damaged", which
            // its hash finds out.
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&data)?;
            std::fs::rename(&tmp, &path)
        })();
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {e}", path.display()));
        }
        self.written += data.len() as u64;
        self.known.insert(h.clone());
        Ok(h)
    }

    /// The content of object `h`, checked against its name. A damaged object is removed, so the
    /// same content stored again is written anew.
    fn get(&self, h: &str) -> Result<Vec<u8>, String> {
        if !is_hash(h) {
            return Err(format!("not an object name: {h}"));
        }
        let path = self.path(h);
        let raw = std::fs::read(&path).map_err(|e| format!("history object {h}: {e}"))?;
        let bytes = match raw.split_first() {
            Some((0, rest)) => rest.to_vec(),
            Some((1, rest)) => {
                let mut out = Vec::new();
                std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(rest), &mut out).map_err(|e| format!("history object {h}: {e}"))?;
                out
            }
            _ => Vec::new(),
        };
        if raw.is_empty() || hash_of(&bytes) != h {
            let _ = std::fs::remove_file(&path);
            return Err(format!("history object {h} is damaged"));
        }
        Ok(bytes)
    }

    fn json(&self, h: &str) -> Result<Value, String> {
        serde_json::from_slice(&self.get(h)?).map_err(|e| format!("history object {h}: {e}"))
    }

    /// The JSON value stored under root `h`, its references followed.
    fn value(&self, h: &str) -> Result<Value, String> {
        self.expand(self.json(h)?)
    }

    fn session(&self, h: &str) -> Result<Session, String> {
        let v = self.value(h)?;
        let text = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        Session::from_json(&text).map_err(|e| e.to_string())
    }

    /// `v` with every reference replaced by what it names.
    fn expand(&self, v: Value) -> Result<Value, String> {
        match v {
            Value::Object(m) => {
                if let Some(Value::String(h)) = m.get(REF_NODE) {
                    return self.value(h);
                }
                if let Some(Value::String(h)) = m.get(REF_TRACK) {
                    return self.value(h);
                }
                if let Some(Value::String(h)) = m.get(REF_STR) {
                    return String::from_utf8(self.get(h)?).map(Value::String).map_err(|e| e.to_string());
                }
                if let Some(list) = m.get(REF_CHUNKS) {
                    let list = self.expand(list.clone())?;
                    let mut out = Vec::new();
                    for h in list.as_array().ok_or("a chunk list that is not a list")? {
                        let h = h.as_str().ok_or("a chunk name that is not text")?;
                        match self.value(h)? {
                            Value::Array(a) => out.extend(a),
                            _ => return Err("a chunk that is not a list".into()),
                        }
                    }
                    return Ok(Value::Array(out));
                }
                let mut out = Map::new();
                for (k, x) in m {
                    out.insert(k, self.expand(x)?);
                }
                Ok(Value::Object(out))
            }
            Value::Array(a) => a.into_iter().map(|x| self.expand(x)).collect::<Result<Vec<_>, _>>().map(Value::Array),
            other => Ok(other),
        }
    }

    /// Every object `h` needs (itself included), added to `into` (objects already in it are not
    /// read again).
    fn reach(&self, h: &str, into: &mut HashSet<Hash>) -> Result<(), String> {
        if !into.insert(h.to_string()) {
            return Ok(());
        }
        let bytes = self.get(h)?;
        // Strings' objects are not JSON (or are, by chance: their references are not followed).
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { return Ok(()) };
        self.reach_in(&v, into)
    }

    fn reach_in(&self, v: &Value, into: &mut HashSet<Hash>) -> Result<(), String> {
        match v {
            Value::Object(m) => {
                for k in [REF_NODE, REF_TRACK] {
                    if let Some(Value::String(h)) = m.get(k) {
                        return self.reach(h, into);
                    }
                }
                if let Some(Value::String(h)) = m.get(REF_STR) {
                    into.insert(h.clone());
                    return Ok(());
                }
                if let Some(list) = m.get(REF_CHUNKS) {
                    self.reach_in(list, into)?;
                    let list = self.expand(list.clone())?;
                    for h in list.as_array().into_iter().flatten().filter_map(Value::as_str) {
                        self.reach(h, into)?;
                    }
                    return Ok(());
                }
                m.values().try_for_each(|x| self.reach_in(x, into))
            }
            Value::Array(a) => a.iter().try_for_each(|x| self.reach_in(x, into)),
            _ => Ok(()),
        }
    }

    /// `v` cut into objects (see the format notes): what stands for it in its parent.
    fn cut(&mut self, v: Value) -> Result<Value, String> {
        match v {
            Value::String(s) if s.len() > LONG_STRING => Ok(json!({ REF_STR: self.put(s.as_bytes())? })),
            Value::Array(a) if a.len() > LONG_ARRAY => {
                // A chunk's JSON is its elements' compact JSON, joined: each is written once.
                let mut list = Vec::new();
                let mut chunk = vec![b'['];
                let mut n = 0;
                for x in a {
                    let (_, bytes) = self.cut_bytes(x)?;
                    if n > 0 {
                        chunk.push(b',');
                    }
                    chunk.extend_from_slice(&bytes);
                    n += 1;
                    if fnv(&bytes) % CHUNK_MODULUS == CHUNK_MODULUS - 1 || n >= MAX_CHUNK {
                        chunk.push(b']');
                        list.push(Value::String(self.put(&chunk)?));
                        chunk = vec![b'['];
                        n = 0;
                    }
                }
                if n > 0 {
                    chunk.push(b']');
                    list.push(Value::String(self.put(&chunk)?));
                }
                let list = self.cut(Value::Array(list))?;
                Ok(json!({ REF_CHUNKS: list }))
            }
            Value::Array(a) => {
                let a = a.into_iter().map(|x| self.cut(x)).collect::<Result<Vec<_>, _>>()?;
                self.maybe_node(Value::Array(a))
            }
            Value::Object(m) => {
                let mut out = Map::new();
                for (k, x) in m {
                    out.insert(k, self.cut(x)?);
                }
                self.maybe_node(Value::Object(out))
            }
            other => Ok(other),
        }
    }

    /// [`Objects::cut`], and the compact JSON of what it gives.
    fn cut_bytes(&mut self, v: Value) -> Result<(Value, Vec<u8>), String> {
        let bytes = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
        // So short it holds no long string, long array or large node: as it is.
        if bytes.len() <= 2 * LONG_ARRAY + 1 {
            return Ok((v, bytes));
        }
        let cut = self.cut(v)?;
        let bytes = serde_json::to_vec(&cut).map_err(|e| e.to_string())?;
        Ok((cut, bytes))
    }

    fn maybe_node(&mut self, v: Value) -> Result<Value, String> {
        let bytes = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
        if bytes.len() > LARGE_NODE { Ok(json!({ REF_NODE: self.put(&bytes)? })) } else { Ok(v) }
    }

    fn put_json(&mut self, v: &Value) -> Result<Hash, String> {
        let bytes = serde_json::to_vec(v).map_err(|e| e.to_string())?;
        self.put(&bytes)
    }

    /// Stores `v` cut into objects; returns its root object.
    fn store(&mut self, v: Value) -> Result<Hash, String> {
        let cut = self.cut(v)?;
        match cut.as_object().and_then(|m| m.get(REF_NODE)).and_then(Value::as_str) {
            Some(h) if cut.as_object().is_some_and(|m| m.len() == 1) => Ok(h.to_string()),
            _ => self.put_json(&cut),
        }
    }
}

/// FNV-1a, 64 bits: where chunks end (any stable hash would do).
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

// ---- the worker ------------------------------------------------------------------------------

struct Worker {
    project: PathBuf,
    root: PathBuf,
    shared: Arc<Mutex<Shared>>,
    objects: Objects,
    /// The last session stored and its tracks' objects (unchanged tracks are not cut again).
    last: Option<(Arc<Session>, Vec<(u64, Hash)>)>,
    /// Each step's tracks' objects, for the steps stored in this run.
    tracks_of: HashMap<String, Vec<(u64, Hash)>>,
    /// The log, open for appending once written to.
    log: Option<std::fs::File>,
}

impl Worker {
    fn new(project: PathBuf, shared: Arc<Mutex<Shared>>) -> Worker {
        let root = project.join(DIR);
        Worker { objects: Objects::new(&root), project, root, shared, last: None, tracks_of: HashMap::new(), log: None }
    }

    fn run(mut self, rx: Receiver<Job>) {
        while let Ok(job) = rx.recv() {
            self.job(job);
        }
    }

    fn trouble(&self, e: String) {
        crate::applog::line(&format!("history: {e}"));
        lock(&self.shared).trouble = Some(format!("history not written: {e}"));
    }

    fn job(&mut self, job: Job) {
        match job {
            Job::Step { step, session, meta } => {
                let id = step.id.clone();
                match self.write_step(step, &session, &meta) {
                    Ok(done) => {
                        let mut s = lock(&self.shared);
                        s.tree.bytes += done.bytes;
                        if let Some(x) = s.tree.steps.get_mut(&id) {
                            *x = done;
                        }
                    }
                    Err(e) => {
                        lock(&self.shared).tree.damaged.insert(id);
                        self.trouble(e);
                    }
                }
            }
            Job::Opened { id, session, meta, mark, reply } => {
                if let Err(e) = self.opened(id, &session, &meta, mark) {
                    self.trouble(e);
                }
                let _ = reply.send(());
            }
            Job::Head { id } => {
                let r = self.append(&Record::Head { id, time: now_utc() });
                if let Err(e) = r {
                    self.trouble(e);
                }
            }
            Job::Forget { id } => {
                self.tracks_of.remove(&id);
                if let Err(e) = self.append(&Record::Forget { id }) {
                    self.trouble(e);
                }
            }
            Job::Audio { key, path } => {
                if let Err(e) = self.append(&Record::Audio { source: key, path }) {
                    self.trouble(e);
                }
            }
            Job::Flush(reply) => {
                let _ = reply.send(());
            }
            Job::Survey { in_use, reply } => {
                let _ = reply.send(self.survey(&in_use));
            }
            Job::Trim { keep, in_use, trash, reply } => {
                let r = self.trim(keep, &in_use, trash.as_deref());
                let _ = reply.send(r);
            }
        }
    }

    /// Appends `r` to the log (starting it when there is none), on disk before it returns.
    fn append(&mut self, r: &Record) -> Result<(), String> {
        let path = self.root.join(LOG);
        if self.log.is_none() {
            std::fs::create_dir_all(&self.root).map_err(|e| format!("{}: {e}", self.root.display()))?;
            let fresh = std::fs::metadata(&path).map_or(true, |m| m.len() == 0);
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if fresh {
                let head = serde_json::to_string(&Record::History { format: FORMAT }).map_err(|e| e.to_string())?;
                f.write_all(format!("{head}\n").as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
            } else if let Ok(text) = std::fs::read(&path)
                && text.last() != Some(&b'\n')
            {
                // A torn last record: the next one starts on a line of its own.
                f.write_all(b"\n").map_err(|e| format!("{}: {e}", path.display()))?;
            }
            self.log = Some(f);
        }
        let line = format!("{}\n", serde_json::to_string(r).map_err(|e| e.to_string())?);
        let f = self.log.as_mut().ok_or("no log")?;
        f.write_all(line.as_bytes()).and_then(|()| f.sync_data()).map_err(|e| format!("{}: {e}", path.display()))?;
        lock(&self.shared).tree.bytes += line.len() as u64;
        Ok(())
    }

    /// Stores a session: each track its own object (unchanged ones reused), then the rest.
    fn store_session(&mut self, s: &Arc<Session>) -> Result<(Hash, Vec<(u64, Hash)>), String> {
        let mut tracks = Vec::with_capacity(s.tracks.len());
        for t in &s.tracks {
            let same = self.last.as_ref().and_then(|(prev, hashes)| {
                let i = prev.tracks.iter().position(|p| p.id == t.id)?;
                (prev.tracks[i] == *t).then(|| hashes.get(i).map(|x| x.1.clone())).flatten()
            });
            let h = match same {
                Some(h) => h,
                None => self.objects.store(serde_json::to_value(t).map_err(|e| e.to_string())?)?,
            };
            tracks.push((t.id.0, h));
        }
        let mut rest = (**s).clone();
        rest.tracks.clear();
        let mut v = serde_json::to_value(&rest).map_err(|e| e.to_string())?;
        if let Some(m) = v.as_object_mut() {
            m.insert("tracks".into(), Value::Array(tracks.iter().map(|(id, h)| json!({ REF_TRACK: h, "id": id })).collect()));
        }
        let root = self.objects.store(v)?;
        self.last = Some((Arc::clone(s), tracks.clone()));
        Ok((root, tracks))
    }

    /// The tracks' objects of step `id`'s session (read from its root when not stored in this run).
    fn tracks_of(&mut self, id: &str) -> Option<Vec<(u64, Hash)>> {
        if let Some(t) = self.tracks_of.get(id) {
            return Some(t.clone());
        }
        let root = lock(&self.shared).tree.step(id)?.session.clone();
        let v = self.objects.json(&root).ok()?;
        let list = self.objects.expand(v.get("tracks")?.clone()).ok()?;
        let t: Vec<(u64, Hash)> =
            list.as_array()?.iter().filter_map(|x| Some((x.get("id")?.as_u64()?, x.get(REF_TRACK)?.as_str()?.to_string()))).collect();
        self.tracks_of.insert(id.to_string(), t.clone());
        Some(t)
    }

    fn write_step(&mut self, mut step: Step, session: &Arc<Session>, meta: &ProjectFile) -> Result<Step, String> {
        self.objects.take_written();
        let (root, tracks) = self.store_session(session)?;
        let tangents = self.objects.store(serde_json::to_value(meta).map_err(|e| e.to_string())?)?;
        let before = step.parent.clone().and_then(|p| self.tracks_of(&p));
        step.tracks = match before {
            Some(b) => {
                // A group's channel is its group (see `crate::multitrack`).
                let mut changed: Vec<u64> =
                    tracks.iter().filter(|t| !b.contains(t)).map(|t| crate::multitrack::shown_as(session, soundcraft_engine::model::TrackId(t.0)).0).collect();
                changed.extend(b.iter().filter(|(id, _)| !tracks.iter().any(|t| t.0 == *id)).map(|t| t.0));
                changed.sort_unstable();
                changed.dedup();
                changed
            }
            None => Vec::new(),
        };
        step.session = root;
        step.tangents = tangents;
        step.bytes = self.objects.take_written();
        self.tracks_of.insert(step.id.clone(), tracks);
        self.append(&Record::Step(step.clone()))?;
        Ok(step)
    }

    fn opened(&mut self, id: String, session: &Arc<Session>, meta: &ProjectFile, mark: u64) -> Result<(), String> {
        let head = lock(&self.shared).tree.head.clone();
        let current = head.as_deref().and_then(|h| lock(&self.shared).tree.step(h).cloned());
        let (root, tracks) = self.store_session(session)?;
        let tangents = self.objects.store(serde_json::to_value(meta).map_err(|e| e.to_string())?)?;
        // The session's name is the file's when opened: not a change.
        let same = |was: &str, is: &str, but: &str| {
            was == is || {
                let without = |h: &str| self.objects.json(h).ok().map(|mut v| v.as_object_mut().map(|m| m.remove(but)).map(|_| v));
                matches!((without(was), without(is)), (Some(a), Some(b)) if a == b)
            }
        };
        // Of the tangents file, what a step restores: the tab shown, the zoom (a changed length
        // is fitted, see `app::bars`), heights, colours and the project's name are no undo
        // steps, so a project saved with only those changed opens on the step it was left on.
        let content = |h: &str| self.objects.json(h).ok().map(|v| STEP_FIELDS.map(|k| v.get(k).cloned()));
        let same_content = |was: &str, is: &str| was == is || matches!((content(was), content(is)), (Some(a), Some(b)) if a == b);
        if let Some(c) = &current
            && same(&c.session, &root, "name")
            && same_content(&c.tangents, &tangents)
        {
            self.tracks_of.insert(c.id.clone(), tracks);
            return Ok(());
        }
        let label = if current.is_some() { "opened" } else { "history starts" };
        let step = Step {
            id,
            parent: head,
            time: now_utc(),
            label: label.into(),
            tracks: Vec::new(),
            row: None,
            session: String::new(),
            tangents: String::new(),
            mark,
            bytes: 0,
        };
        lock(&self.shared).tree.add(step.clone());
        let id = step.id.clone();
        match self.write_step(step, session, meta) {
            Ok(done) => {
                let mut s = lock(&self.shared);
                s.tree.bytes += done.bytes;
                s.tree.steps.insert(id, done);
                Ok(())
            }
            Err(e) => {
                lock(&self.shared).tree.damaged.insert(id);
                Err(e)
            }
        }
    }

    // ---- trimming ----------------------------------------------------------------------------

    /// The steps `keep` keeps (the current one always).
    fn kept(&self, keep: Keep) -> Vec<Step> {
        let s = lock(&self.shared);
        let t = &s.tree;
        let head = t.head.clone();
        let all: Vec<&Step> = t.steps().collect();
        let now = crate::model::project::now();
        let chosen: Vec<&Step> = match keep {
            Keep::Days(d) => all.into_iter().filter(|x| unix_of(&x.time).is_some_and(|at| now - at <= i64::from(d) * 86_400)).collect(),
            Keep::Steps(n) => {
                let skip = all.len().saturating_sub(n);
                all.into_iter().skip(skip).collect()
            }
            Keep::Nothing => Vec::new(),
        };
        let mut out: Vec<Step> = chosen.into_iter().filter(|x| x.written()).cloned().collect();
        if keep != Keep::Nothing {
            // Forks stay: the end of every line of two steps or more (and of the current line),
            // tied to the nearest step kept before it. A one-step fork ages out with the window.
            let current_tip = head.as_deref().map(|h| t.tip_from(h).0.to_string());
            for leaf in fork_ends(t) {
                let s = t.step(leaf).filter(|s| s.written());
                let Some(s) = s else { continue };
                let n = fork_len(t, leaf);
                if n < 2 && current_tip.as_deref() != Some(leaf) {
                    continue;
                }
                // The step it leaves from stays too, so it stays where it was.
                let mut from = Some(leaf);
                for _ in 0..n {
                    from = from.and_then(|f| t.parent(f));
                }
                for k in [Some(s), from.and_then(|f| t.step(f)).filter(|f| f.written())].into_iter().flatten() {
                    if !out.iter().any(|x| x.id == k.id) {
                        out.push(k.clone());
                    }
                }
            }
        }
        if let Some(h) = head.and_then(|h| t.step(&h).cloned())
            && !out.iter().any(|x| x.id == h.id)
        {
            out.push(h);
        }
        // In the order they were made.
        let at: HashMap<&str, usize> = t.order.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
        out.sort_by_key(|s| at.get(s.id.as_str()).copied().unwrap_or(usize::MAX));
        out
    }

    /// The objects the steps need (a step whose objects cannot be read keeps what it reached).
    fn reachable(&self, steps: &[Step]) -> HashSet<Hash> {
        let mut set = HashSet::new();
        for s in steps {
            for h in [&s.session, &s.tangents] {
                if !h.is_empty() {
                    let _ = self.objects.reach(h, &mut set);
                }
            }
        }
        set
    }

    /// Every object on disk and its size.
    fn all_objects(&self) -> Vec<(Hash, u64, PathBuf)> {
        let mut out = Vec::new();
        let Ok(dirs) = std::fs::read_dir(&self.objects.dir) else { return out };
        for d in dirs.filter_map(Result::ok) {
            let prefix = d.file_name().to_string_lossy().into_owned();
            if prefix.len() != 2 || !d.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            for f in std::fs::read_dir(d.path()).into_iter().flatten().filter_map(Result::ok) {
                let name = format!("{prefix}{}", f.file_name().to_string_lossy());
                if is_hash(&name) {
                    out.push((name, f.metadata().map_or(0, |m| m.len()), f.path()));
                }
            }
        }
        out
    }

    /// The files the sources of the kept steps' sessions name (as found in the project), with
    /// the paths the log gives their audio. A kept step whose sources cannot be read makes all
    /// of it [`Used::unknown`]: nobody can say then which files it plays.
    fn audio_used(&self, steps: &[Step]) -> Used {
        let mut out = Used::default();
        let aliases = lock(&self.shared).tree.aliases.clone();
        for s in steps {
            // A session without sources uses no audio; one that cannot be read may use any.
            let Ok(root) = self.objects.json(&s.session) else {
                out.unknown = true;
                continue;
            };
            let Some(sources) = root.get("sources").cloned() else { continue };
            let Ok(sources) = self.objects.expand(sources) else {
                out.unknown = true;
                continue;
            };
            for src in sources.as_array().into_iter().flatten() {
                if let Some(p) = src.get("path").and_then(Value::as_str) {
                    out.add(&self.project.join(p));
                }
                let key = serde_json::from_value::<soundcraft_engine::model::Source>(src.clone()).ok().map(|x| AudioKey::of(&x));
                if let Some(p) = key.and_then(|k| aliases.get(&k).cloned()) {
                    out.add(&self.project.join(p));
                }
            }
        }
        out
    }

    /// The project's own audio files a trim may throw away: in `Audio Files`, and takes.
    fn audio_files(&self) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        for (dir, takes) in [("Audio Files", false), ("Takes", true)] {
            for f in std::fs::read_dir(self.project.join(dir)).into_iter().flatten().filter_map(Result::ok) {
                let name = f.file_name().to_string_lossy().into_owned();
                let file = f.file_type().is_ok_and(|t| t.is_file());
                if file && (!takes || name.starts_with("take-")) {
                    out.push((normal(&f.path()), f.metadata().map_or(0, |m| m.len())));
                }
            }
        }
        out
    }

    /// What trimming to `keep` would free, and the objects and files it would remove.
    fn plan(&self, keep: Keep, in_use: &InUse) -> (Freed, Vec<Step>, Vec<PathBuf>, Vec<PathBuf>) {
        let kept = self.kept(keep);
        let needed = self.reachable(&kept);
        let mut freed = Freed { steps_left: kept.len(), ..Freed::default() };
        let mut objects = Vec::new();
        for (h, size, path) in self.all_objects() {
            if !needed.contains(&h) {
                freed.objects += size;
                objects.push(path);
            }
        }
        let mut used = self.audio_used(&kept);
        for p in &in_use.files {
            used.add(p);
        }
        let mut audio = Vec::new();
        for (path, size) in self.audio_files() {
            if !used.has(&path) {
                freed.audio += size;
                freed.audio_files += 1;
                audio.push(path);
            }
        }
        (freed, kept, objects, audio)
    }

    fn survey(&self, in_use: &InUse) -> Result<Survey, String> {
        let (bytes, steps) = {
            let s = lock(&self.shared);
            (s.tree.bytes, s.tree.len())
        };
        let choices = KEEPS.iter().map(|k| (*k, self.plan(*k, in_use).0)).collect();
        Ok(Survey { bytes, steps, choices })
    }

    fn trim(&mut self, keep: Keep, in_use: &InUse, trash: Option<&Path>) -> Result<Freed, String> {
        let (freed, kept, objects, audio) = self.plan(keep, in_use);
        let ids: HashSet<&str> = kept.iter().map(|s| s.id.as_str()).collect();
        let (head, aliases, parents, visits) = {
            let s = lock(&self.shared);
            let parents: HashMap<String, Option<String>> = s.tree.steps.iter().map(|(id, st)| (id.clone(), st.parent.clone())).collect();
            (s.tree.head.clone(), s.tree.aliases.clone(), parents, s.tree.visits.clone())
        };
        // The new log: the steps kept, in the order they were made, each after the nearest step
        // kept before it (none: it starts a line); then which was current when, so redo keeps
        // following the line used last, the current step last of all.
        let mut text = format!("{}\n", serde_json::to_string(&Record::History { format: FORMAT }).map_err(|e| e.to_string())?);
        let mut steps = kept.clone();
        for s in &mut steps {
            let mut p = s.parent.clone();
            let mut hops = 0;
            while let Some(q) = p.clone().filter(|q| !ids.contains(q.as_str())) {
                hops += 1;
                p = if hops > parents.len() { None } else { parents.get(&q).cloned().flatten() };
            }
            s.parent = p;
        }
        for s in &steps {
            text.push_str(&serde_json::to_string(&Record::Step(s.clone())).map_err(|e| e.to_string())?);
            text.push('\n');
        }
        let mut seen: Vec<&Step> = steps.iter().filter(|s| visits.contains_key(&s.id) && head.as_deref() != Some(&s.id)).collect();
        seen.sort_by_key(|s| visits.get(&s.id).copied().unwrap_or(0));
        let time = now_utc();
        for id in seen.iter().map(|s| s.id.as_str()).chain(head.as_deref().filter(|h| ids.contains(h))) {
            text.push_str(&serde_json::to_string(&Record::Head { id: id.to_string(), time: time.clone() }).map_err(|e| e.to_string())?);
            text.push('\n');
        }
        let used = self.audio_used(&kept);
        for (k, p) in &aliases {
            if used.has(&self.project.join(p)) {
                text.push_str(&serde_json::to_string(&Record::Audio { source: k.clone(), path: p.clone() }).map_err(|e| e.to_string())?);
                text.push('\n');
            }
        }
        let path = self.root.join(LOG);
        let tmp = self.root.join("log.tmp");
        std::fs::create_dir_all(&self.root).map_err(|e| format!("{}: {e}", self.root.display()))?;
        let r = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &path)
        })();
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {e}", path.display()));
        }
        self.log = None;
        // Only now that the log no longer names them: the objects, then the audio.
        for p in &objects {
            let _ = std::fs::remove_file(p);
        }
        self.objects.known.clear();
        self.last = None;
        self.tracks_of.retain(|id, _| ids.contains(id.as_str()));
        let aside = self.root.join(TRIMMED);
        empty_old(&aside, chrono::Utc::now().date_naive());
        let today = aside.join(chrono::Utc::now().date_naive().to_string());
        for p in &audio {
            discard(p, trash, &today);
        }
        let tree = Tree::parse(&text);
        let mut s = lock(&self.shared);
        let damaged: HashSet<String> = s.tree.damaged.iter().filter(|d| tree.steps.contains_key(*d)).cloned().collect();
        s.tree = Tree { damaged, bytes: folder_size(&self.root), ..tree };
        Ok(freed)
    }
}

/// The audio files in use: by name, and by which file on the disk a name reaches. A session can
/// name a file in other letters than the folder lists it under (another case, another Unicode
/// form, after a copy between computers or a rename in the file manager) and still play it; such
/// a file is in use.
#[derive(Default)]
struct Used {
    paths: HashSet<PathBuf>,
    files: HashSet<FileId>,
    /// Some kept step's audio could not be read: every file counts as in use.
    unknown: bool,
}

impl Used {
    fn add(&mut self, p: &Path) {
        self.files.extend(file_id(p));
        self.paths.insert(normal(p));
    }

    fn has(&self, p: &Path) -> bool {
        self.unknown || self.paths.contains(&normal(p)) || file_id(p).is_some_and(|id| self.files.contains(&id))
    }
}

/// Which file on the disk a path reaches (none: there is no such file).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum FileId {
    /// The volume and the file's number on it.
    #[cfg(unix)]
    Node(u64, u64),
    /// The path as the system spells it.
    #[cfg(not(unix))]
    Real(PathBuf),
}

fn file_id(p: &Path) -> Option<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(p).ok().map(|m| FileId::Node(m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        std::fs::canonicalize(p).ok().map(FileId::Real)
    }
}

/// `p` without `.` and `..` parts (files compared by name, existing or not).
fn normal(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Moves file `p` into `trash` (under a free name); when there is no trash or the move fails
/// (another volume), into `aside`, a folder in the history's (see [`TRIMMED`]). Never deleted
/// here: a file a trim took by mistake can be put back.
fn discard(p: &Path, trash: Option<&Path>, aside: &Path) {
    if trash.is_some_and(|t| moved_into(p, t)) {
        return;
    }
    let _ = std::fs::create_dir_all(aside);
    let _ = moved_into(p, aside);
}

/// Moves `p` into folder `to` under a free name; whether it did.
fn moved_into(p: &Path, to: &Path) -> bool {
    let Some(name) = p.file_name() else { return false };
    let name = name.to_string_lossy();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    for n in 0..1000 {
        let at = if n == 0 { to.join(&*name) } else { to.join(format!("{stem} {n}{ext}")) };
        if !at.exists() {
            return std::fs::rename(p, &at).is_ok();
        }
    }
    false
}

/// Where a trim sets aside the audio it cannot move to the system's trash: this folder in the
/// history's, in one folder per day (named by its date). A day's folder is deleted by the first
/// trim more than [`TRIMMED_DAYS`] after it.
pub const TRIMMED: &str = "trimmed";
pub const TRIMMED_DAYS: i64 = 30;

/// Deletes the days' folders in `aside` that are more than [`TRIMMED_DAYS`] before `today`.
/// Anything there that is not named by a date is left alone.
fn empty_old(aside: &Path, today: chrono::NaiveDate) {
    for f in std::fs::read_dir(aside).into_iter().flatten().filter_map(Result::ok) {
        let day = f.file_name().to_str().and_then(|n| n.parse::<chrono::NaiveDate>().ok());
        if day.is_some_and(|d| (today - d).num_days() > TRIMMED_DAYS) {
            let _ = std::fs::remove_dir_all(f.path());
        }
    }
}

/// The sources of the saved session file at `path` whose audio is in the project (relative
/// paths of files that are there), with their paths.
pub fn saved_audio(path: &Path) -> Vec<(AudioKey, String)> {
    #[derive(Deserialize)]
    struct Sources {
        #[serde(default)]
        sources: Vec<soundcraft_engine::model::Source>,
    }
    let dir = path.parent().unwrap_or(Path::new(""));
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(s) = serde_json::from_str::<Sources>(&text) else { return Vec::new() };
    s.sources.iter().filter(|x| Path::new(&x.path).is_relative() && dir.join(&x.path).is_file()).map(|x| (AudioKey::of(x), x.path.clone())).collect()
}

/// The system's trash, where a trim's audio goes (macOS: `~/.Trash`; elsewhere, and on a
/// portable data folder, whose files never go to the computer's: none, and the audio is set
/// aside in the history's folder, see [`TRIMMED`]).
pub fn system_trash() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") || crate::isolation::offline() || crate::portable::active() {
        return None;
    }
    let t = PathBuf::from(std::env::var_os("HOME")?).join(".Trash");
    t.is_dir().then_some(t)
}

/// "12.3 mb", "840 kb".
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} gb", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} mb", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} kb", b / 1e3)
    } else {
        format!("{bytes} bytes")
    }
}
