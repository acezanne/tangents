//! A history carried into another project's folder (a bundle's, see `crate::bundle`): what its
//! steps name is read first ([`scan`]), then the history is written anew with those names changed
//! ([`carry`]).
//!
//! Only the few fields of a state that name something outside it are opened (its sources, its
//! tracks' settings …); the rest of every object goes across as it is, so a history of thousands
//! of steps takes about as long as copying it. A field or a track seen before is not read again:
//! steps share nearly all of theirs.
//!
//! A history from a bundle is untrusted. [`check`] reads every object it needs, each against its
//! name and within [`Limits`], and adds up what following the references would make of it, before
//! anything follows them.

use super::{AudioKey, DIR, FORMAT, Hash, LOG, Objects, REF_CHUNKS, REF_NODE, REF_STR, REF_TRACK, Record, Step, Tree, is_hash, log_of};
use serde_json::{Map, Value, json};
use soundcraft_engine::model::Track;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

/// The two documents of a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Doc {
    Session,
    Tangents,
}

/// What a history from outside may hold.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// One object, and one state with its references followed, bytes.
    pub object: u64,
    pub state: u64,
    /// Values within values, its references followed.
    pub depth: usize,
}

pub const LIMITS: Limits = Limits { object: 128 << 20, state: 512 << 20, depth: 200 };

/// The fields read of each step's state.
const SESSION_FIELDS: [&str; 4] = ["sources", "tempo", "sample_rate", "room_tone"];
const TANGENTS_FIELDS: [&str; 3] = ["tracks", "chop", "spaces"];

/// A step's state, as far as it names anything: fields by name (absent ones left out), and its
/// tracks.
pub struct Seen {
    pub session: Map<String, Value>,
    pub tangents: Map<String, Value>,
    pub tracks: Vec<Rc<Track>>,
}

/// The history of a project, open to be read here (not by a worker).
pub struct Reader {
    tree: Tree,
    objects: Objects,
}

impl Reader {
    /// The history in project folder `project` (none: it has none). `limits`: it is from outside.
    pub fn open(project: &Path, limits: Option<Limits>) -> Result<Option<Reader>, String> {
        let root = project.join(DIR);
        let Ok(log) = std::fs::read(root.join(LOG)) else { return Ok(None) };
        let text = String::from_utf8_lossy(&log);
        let first = text.lines().next().unwrap_or_default();
        match serde_json::from_str::<Record>(first) {
            Ok(Record::History { format }) if format > FORMAT => return Err(format!("its history was {}", crate::model::project::NEWER)),
            _ if limits.is_some() && !matches!(serde_json::from_str::<Record>(first), Ok(Record::History { .. })) => {
                return Err("its history's log is not one".into());
            }
            _ => {}
        }
        let mut objects = Objects::new(&root);
        if let Some(l) = limits {
            objects.most = l.object;
        }
        let mut r = Reader { tree: Tree::parse(&text), objects };
        if limits.is_some() {
            r.straighten();
        }
        Ok(Some(r))
    }

    /// Where audio went since steps named it (see the log's "audio" records).
    pub fn moved(&self) -> HashMap<AudioKey, String> {
        self.tree.aliases.clone()
    }

    /// A log from outside may name a later step, or itself, as the step before: such a step
    /// starts a line of its own.
    fn straighten(&mut self) {
        let mut before = HashSet::new();
        for id in &self.tree.order {
            if let Some(s) = self.tree.steps.get_mut(id)
                && !s.parent.as_ref().is_none_or(|p| before.contains(p))
            {
                s.parent = None;
            }
            before.insert(id.clone());
        }
    }

    /// The steps whose states can be read back, oldest first, each handed to `see` (false: stop,
    /// an error). Those that cannot be read are no use to anyone and are left out: how many.
    pub fn scan(&mut self, mut see: impl FnMut(Seen) -> Result<(), String>) -> Result<usize, String> {
        let mut fields: HashMap<String, Value> = HashMap::new();
        let mut tracks: HashMap<Hash, Option<Rc<Track>>> = HashMap::new();
        let mut lost = HashSet::new();
        for step in self.tree.steps().filter(|s| s.written()) {
            match self.look(step, &mut fields, &mut tracks) {
                Ok(seen) => see(seen)?,
                Err(_) => {
                    lost.insert(step.id.clone());
                }
            }
        }
        lost.extend(self.tree.steps().filter(|s| !s.written()).map(|s| s.id.clone()));
        let n = lost.len();
        self.tree.damaged = lost;
        Ok(n)
    }

    fn look(&self, step: &Step, fields: &mut HashMap<String, Value>, tracks: &mut HashMap<Hash, Option<Rc<Track>>>) -> Result<Seen, String> {
        let (mut session, listed) = self.session_root(&step.session)?;
        let mut tangents = self.root(&step.tangents)?;
        session.retain(|k, _| SESSION_FIELDS.contains(&k.as_str()));
        tangents.retain(|k, _| TANGENTS_FIELDS.contains(&k.as_str()));
        for v in session.values_mut().chain(tangents.values_mut()) {
            let key = v.to_string();
            *v = match fields.get(&key) {
                Some(x) => x.clone(),
                None => {
                    let x = self.objects.expand(v.take())?;
                    fields.insert(key, x.clone());
                    x
                }
            };
        }
        let mut out = Vec::with_capacity(listed.len());
        for (_, h) in listed {
            let t = match tracks.get(&h) {
                Some(t) => t.clone(),
                None => {
                    let t = self.objects.value(&h).ok().and_then(|v| serde_json::from_value::<Track>(v).ok()).map(Rc::new);
                    tracks.insert(h, t.clone());
                    t
                }
            };
            out.push(t.ok_or("a track that cannot be read")?);
        }
        Ok(Seen { session, tangents, tracks: out })
    }

    fn root(&self, h: &str) -> Result<Map<String, Value>, String> {
        match self.objects.json(h)? {
            // A root that is itself a reference.
            Value::Object(m) if m.contains_key(REF_NODE) => match self.objects.expand(Value::Object(m))? {
                Value::Object(m) => Ok(m),
                _ => Err("a state that is not one".into()),
            },
            Value::Object(m) => Ok(m),
            _ => Err("a state that is not one".into()),
        }
    }

    /// A session's root without its tracks, and those: each one's id and object.
    fn session_root(&self, h: &str) -> Result<(Map<String, Value>, Vec<(u64, Hash)>), String> {
        let mut m = self.root(h)?;
        // The list of tracks may be cut up too, but its references to the tracks stand.
        let list = self.list(m.remove("tracks").ok_or("a session without tracks")?)?;
        let tracks = list
            .iter()
            .map(|x| Some((x.get("id")?.as_u64()?, x.get(REF_TRACK)?.as_str()?.to_string())))
            .collect::<Option<Vec<_>>>()
            .ok_or("a session whose tracks are not named")?;
        Ok((m, tracks))
    }

    /// The elements of a list cut up as `Objects::cut` does, themselves left as they stand.
    fn list(&self, v: Value) -> Result<Vec<Value>, String> {
        match v {
            Value::Array(a) => Ok(a),
            Value::Object(m) => {
                if let Some(Value::String(h)) = m.get(REF_NODE) {
                    return self.list(self.objects.json(h)?);
                }
                let chunks = m.get(REF_CHUNKS).ok_or("not a list")?;
                let mut out = Vec::new();
                for h in self.list(chunks.clone())? {
                    out.extend(self.list(self.objects.json(h.as_str().ok_or("a chunk without a name")?)?)?);
                }
                Ok(out)
            }
            _ => Err("not a list".into()),
        }
    }
}

/// What [`carry`] changes: the named fields of each document, and the tracks.
pub struct Changes<'a> {
    /// The fields of a document to hand to `field`.
    pub session: &'a [&'a str],
    pub tangents: &'a [&'a str],
    /// A field as it is to be: the same for the same value, whichever step it is in.
    pub field: &'a mut dyn FnMut(Doc, &str, Value) -> Value,
    /// A track's JSON changed in place (none: tracks go across as they are).
    pub track: Option<&'a mut dyn FnMut(&mut Value)>,
    /// Called for each step: how far it is (0 to 1); an error stops.
    pub tell: &'a mut dyn FnMut(f32) -> Result<(), String>,
}

/// Writes `from`'s history (the steps the last [`Reader::scan`] could read) into project folder
/// `to`, which has none, with `changes` made. How many steps it holds.
pub fn carry(from: &Reader, to: &Path, changes: &mut Changes) -> Result<usize, String> {
    let root = to.join(DIR);
    let mut c = Carry { from: &from.objects, to: Objects::new(&root), fields: HashMap::new(), tracks: HashMap::new(), there: HashSet::new() };
    let mut steps: Vec<Step> = from.tree.steps().filter(|s| s.written() && !from.tree.damaged.contains(&s.id)).cloned().collect();
    let n = steps.len().max(1);
    for (i, s) in steps.iter_mut().enumerate() {
        (changes.tell)(i as f32 / n as f32)?;
        let (mut m, tracks) = from.session_root(&s.session)?;
        c.fields(Doc::Session, changes.session, &mut m, changes.field)?;
        let mut list = Vec::with_capacity(tracks.len());
        for (id, h) in tracks {
            list.push(json!({ REF_TRACK: c.track(h, &mut changes.track)?, "id": id }));
        }
        m.insert("tracks".into(), c.to.cut(Value::Array(list))?);
        s.session = c.to.put_json(&Value::Object(m))?;
        let mut m = from.root(&s.tangents)?;
        c.fields(Doc::Tangents, changes.tangents, &mut m, changes.field)?;
        s.tangents = c.to.put_json(&Value::Object(m))?;
    }
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let log = root.join(LOG);
    std::fs::write(&log, log_of(&from.tree, &steps, std::iter::empty())?).map_err(|e| format!("{}: {e}", log.display()))?;
    Ok(steps.len())
}

struct Carry<'a> {
    from: &'a Objects,
    to: Objects,
    /// Fields changed already: by document, name and what stood for them.
    fields: HashMap<(Doc, String, String), Value>,
    /// Tracks carried: what each is called there.
    tracks: HashMap<Hash, Hash>,
    /// Objects carried as they are.
    there: HashSet<Hash>,
}

impl Carry<'_> {
    /// Changes the fields `names` of `m` and brings what the others need across.
    fn fields(
        &mut self,
        doc: Doc,
        names: &[&str],
        m: &mut Map<String, Value>,
        field: &mut dyn FnMut(Doc, &str, Value) -> Value,
    ) -> Result<(), String> {
        for (k, v) in m.iter_mut() {
            if !names.contains(&k.as_str()) {
                self.bring_in(v)?;
                continue;
            }
            let key = (doc, k.clone(), v.to_string());
            *v = match self.fields.get(&key) {
                Some(x) => x.clone(),
                None => {
                    let x = self.to.cut(field(doc, k, self.from.expand(v.take())?))?;
                    self.fields.insert(key, x.clone());
                    x
                }
            };
        }
        Ok(())
    }

    fn track(&mut self, h: Hash, change: &mut Option<&mut dyn FnMut(&mut Value)>) -> Result<Hash, String> {
        if let Some(there) = self.tracks.get(&h) {
            return Ok(there.clone());
        }
        let there = match change {
            Some(f) => {
                let mut v = self.from.value(&h)?;
                f(&mut v);
                self.to.store(v)?
            }
            None => {
                self.bring_in(&json!({ REF_NODE: h }))?;
                h.clone()
            }
        };
        self.tracks.insert(h, there.clone());
        Ok(there)
    }

    /// What `v` refers to, brought as it is.
    fn bring_in(&mut self, v: &Value) -> Result<(), String> {
        let mut need = HashSet::new();
        self.from.reach_in(v, &mut need)?;
        for n in need {
            if self.there.insert(n.clone()) {
                self.copy(&n)?;
            }
        }
        Ok(())
    }

    fn copy(&self, h: &str) -> Result<(), String> {
        let (from, to) = (self.from.path(h), self.to.path(h));
        let folder = to.parent().unwrap_or(&self.to.dir);
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        std::fs::copy(&from, &to).map(drop).map_err(|e| format!("{}: {e}", from.display()))
    }
}

/// Whether a history from outside may be followed (see the module text): its steps' objects all
/// there, each what its name says, none larger and no state larger or deeper than `limits`.
pub fn check(r: &Reader, limits: Limits) -> Result<(), String> {
    let mut scale = Scale { objects: &r.objects, limits, known: HashMap::new() };
    for s in r.tree.steps() {
        let id_ok = !s.id.is_empty() && s.id.len() <= 32 && s.id.bytes().all(|b| b.is_ascii_hexdigit());
        if !id_ok || !is_hash(&s.session) || !is_hash(&s.tangents) {
            return Err("its history names a step wrongly".into());
        }
        for h in [&s.session, &s.tangents] {
            scale.object(h, 0)?;
        }
    }
    Ok(())
}

/// What a value makes with its references followed.
#[derive(Clone, Copy, Default)]
struct Weight {
    bytes: u64,
    /// Values within values.
    depth: usize,
}

struct Scale<'a> {
    objects: &'a Objects,
    limits: Limits,
    known: HashMap<Hash, Weight>,
}

impl Scale<'_> {
    fn object(&mut self, h: &str, at: usize) -> Result<Weight, String> {
        if let Some(w) = self.known.get(h) {
            return Ok(*w);
        }
        let bytes = self.objects.get(h)?;
        let mut w = match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => self.value(&v, at + 1)?,
            Err(_) => Weight::default(),
        };
        w = self.sum(Weight { bytes: bytes.len() as u64, depth: 0 }, w)?;
        self.known.insert(h.to_string(), w);
        Ok(w)
    }

    /// `a` with `b` inside it.
    fn sum(&self, a: Weight, b: Weight) -> Result<Weight, String> {
        let w = Weight { bytes: a.bytes.saturating_add(b.bytes), depth: a.depth.max(b.depth + 1) };
        if w.bytes > self.limits.state {
            return Err("a state of its history is too large".into());
        }
        if w.depth > self.limits.depth {
            return Err("its history is nested too deep".into());
        }
        Ok(w)
    }

    fn value(&mut self, v: &Value, at: usize) -> Result<Weight, String> {
        if at > self.limits.depth {
            return Err("its history is nested too deep".into());
        }
        let mut w = Weight::default();
        match v {
            Value::Object(m) => {
                for k in [REF_NODE, REF_TRACK, REF_STR] {
                    if let Some(Value::String(h)) = m.get(k) {
                        return self.object(h, at + 1);
                    }
                }
                if let Some(list) = m.get(REF_CHUNKS) {
                    let x = self.value(list, at + 1)?;
                    w = self.sum(w, x)?;
                    // Its own references are weighed: following them is within the limits.
                    for h in self.objects.expand(list.clone())?.as_array().into_iter().flatten().filter_map(Value::as_str) {
                        let x = self.object(h, at + 1)?;
                        w = self.sum(w, x)?;
                    }
                    return Ok(w);
                }
                for x in m.values() {
                    let x = self.value(x, at + 1)?;
                    w = self.sum(w, x)?;
                }
            }
            Value::Array(a) => {
                for x in a {
                    let x = self.value(x, at + 1)?;
                    w = self.sum(w, x)?;
                }
            }
            _ => {}
        }
        Ok(w)
    }
}
