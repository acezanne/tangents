//! The projects' index for the project panel (see `project_panel`): for every project, what a
//! search may find in it (its name, tags and notes, its tempo and key, the instruments and
//! effects it uses, the audio files it names) and what relates it to others (its family).
//!
//! Built off the UI thread the first time the panel needs it, from the projects' tangents files
//! and sessions, read only (nothing is ever written; a project that cannot be read is skipped);
//! kept in memory for the run, not cached on disk. Searching it and ranking the related
//! projects are quick enough to do as one types.

use crate::model::project::{ProjectFile, Store};
use std::path::Path;

/// One project, as the index knows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub bpm: f64,
    /// "a minor" (lowercase), empty when not known.
    pub key: String,
    pub tags: Vec<String>,
    pub notes: String,
    /// Instruments and effects by name ("tg-mid", "subtractive synth"), once each.
    pub sounds: Vec<String>,
    /// The audio files it names, by file name.
    pub files: Vec<String>,
    /// Its family (the first project's id) and the project it was made from.
    pub family: String,
    pub parent: Option<String>,
    pub updated: i64,
}

/// A plug-in id as words: "subtractive_synth" → "subtractive synth".
fn words(id: &str) -> String {
    id.replace('_', " ").to_lowercase()
}

/// What a session file says that the index keeps: its key, sounds and audio files (from its
/// JSON, so no audio is read).
pub fn from_session(text: &str) -> (String, Vec<String>, Vec<String>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Default::default() };
    let key = v["key_signatures"].get(0).and_then(|k| k.get(1)).and_then(|k| k.as_str()).unwrap_or_default().to_lowercase();
    let mut sounds: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let w = words(s);
        if !w.is_empty() && !sounds.contains(&w) {
            sounds.push(w);
        }
    };
    for t in v["tracks"].as_array().into_iter().flatten() {
        if let Some(p) = t["instrument"]["plugin"].as_str() {
            add(p);
        }
        for i in t["mixer"]["inserts"].as_array().into_iter().flatten() {
            if let Some(p) = i["plugin"].as_str() {
                add(p);
            }
        }
    }
    let mut files: Vec<String> = Vec::new();
    for s in v["sources"].as_array().into_iter().flatten() {
        if let Some(p) = s["path"].as_str()
            && let Some(n) = Path::new(p).file_name().and_then(|n| n.to_str())
            && !files.iter().any(|f| f == n)
        {
            files.push(n.to_string());
        }
    }
    (key, sounds, files)
}

/// The entry for `meta`, with what its session (if read) says.
pub fn entry(meta: &ProjectFile, session: Option<&str>) -> Entry {
    let (key, sounds, files) = session.map(from_session).unwrap_or_default();
    Entry {
        id: meta.id.clone(),
        name: meta.name.clone(),
        bpm: meta.bpm,
        key,
        tags: meta.tags.clone(),
        notes: meta.notes.clone(),
        sounds,
        files,
        family: meta.family().to_string(),
        parent: meta.lineage.as_ref().map(|l| l.parent.clone()),
        updated: meta.updated,
    }
}

/// Every readable project in `store` (the work the background thread does).
pub fn build(store: &Store) -> Vec<Entry> {
    store
        .list()
        .iter()
        .map(|m| {
            let session = std::fs::read_to_string(store.session_path(&m.id)).ok();
            entry(m, session.as_deref())
        })
        .collect()
}

/// What a search hit matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Name,
    Tags,
    Notes,
    Sound,
    Files,
}

/// A project a search found, what matched, and the matching bit ("124 bpm", "uses loop.wav").
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: String,
    pub group: Group,
    pub what: String,
}

/// A short stretch of `text` round where `q` (lowercase) is in it, on one line.
fn snippet(text: &str, q: &str) -> String {
    let chars: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let qc: Vec<char> = q.chars().collect();
    let at = (0..lower.len()).find(|&i| lower[i..].starts_with(&qc)).unwrap_or(0);
    let from = at.saturating_sub(14);
    let to = (at + qc.len() + 24).min(chars.len());
    let mut s: String = chars[from..to].iter().collect();
    if from > 0 {
        s = format!("…{s}");
    }
    if to < chars.len() {
        s.push('…');
    }
    s
}

/// The projects matching `query` (nothing for an empty one), grouped by what matched, each
/// project once in its first group (name, tags, notes, sound, files), at most `max` in all.
pub fn search(index: &[Entry], query: &str, max: usize) -> Vec<Hit> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let number = q.parse::<f64>().ok();
    let mut hits: Vec<Hit> = Vec::new();
    for e in index {
        let hit = |group, what: String| Some(Hit { id: e.id.clone(), group, what });
        let found = if e.name.to_lowercase().contains(&q) {
            hit(Group::Name, e.name.clone())
        } else if let Some(t) = e.tags.iter().find(|t| t.contains(&q)) {
            hit(Group::Tags, format!("tag {t}"))
        } else if e.notes.to_lowercase().contains(&q) {
            hit(Group::Notes, snippet(&e.notes, &q))
        } else if number.is_some_and(|n| (e.bpm - n).abs() < 0.5) {
            hit(Group::Sound, format!("{} bpm", e.bpm.round()))
        } else if !e.key.is_empty() && e.key.contains(&q) {
            hit(Group::Sound, e.key.clone())
        } else if let Some(s) = e.sounds.iter().find(|s| s.contains(&q) && !COMMON.contains(&s.as_str())) {
            hit(Group::Sound, format!("uses {s}"))
        } else if let Some(f) = e.files.iter().find(|f| f.to_lowercase().contains(&q)) {
            hit(Group::Files, format!("uses {f}"))
        } else {
            None
        };
        hits.extend(found);
    }
    // By group, then the most recently changed first (the index is in that order already).
    hits.sort_by_key(|h| h.group);
    hits.truncate(max);
    hits
}

/// A project related to the open one, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Related {
    pub id: String,
    pub why: String,
    /// The strength of the relation (higher first).
    pub score: u32,
}

/// The most related projects shown.
pub const RELATED_MAX: usize = 12;

/// Projects related to `me` (by id in `index`), strongest first, at most [`RELATED_MAX`]:
/// its lineage (the one it was made from, its copies, the family's other versions), shared tags,
/// shared audio files, then close in sound (the same key and a tempo within 4 bpm, or the same
/// instruments). Each once, with its strongest reason.
pub fn related(index: &[Entry], me: &str) -> Vec<Related> {
    let Some(m) = index.iter().find(|e| e.id == me) else { return Vec::new() };
    let mut out: Vec<Related> = Vec::new();
    for e in index.iter().filter(|e| e.id != me) {
        let reason: Option<(u32, String)> = if m.parent.as_deref() == Some(e.id.as_str()) {
            Some((100, "this is a copy of it".into()))
        } else if e.parent.as_deref() == Some(m.id.as_str()) {
            Some((95, "copy of this".into()))
        } else if !m.family.is_empty() && e.family == m.family {
            Some((90, "another version".into()))
        } else if let Some(t) = m.tags.iter().find(|t| e.tags.contains(t)) {
            Some((80, format!("shares tag {t}")))
        } else if let Some(f) = m.files.iter().find(|f| e.files.contains(f)) {
            Some((70, format!("uses {f}")))
        } else if !m.key.is_empty() && e.key == m.key && (e.bpm - m.bpm).abs() <= 4.0 {
            Some((60, format!("{} · {}", e.key, e.bpm.round())))
        } else {
            let shared: Vec<&String> = m.sounds.iter().filter(|s| e.sounds.contains(s) && !COMMON.contains(&s.as_str())).collect();
            shared.first().map(|s| (40 + shared.len().min(10) as u32, format!("also uses {s}")))
        };
        if let Some((score, why)) = reason {
            out.push(Related { id: e.id.clone(), why, score });
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.score));
    out.truncate(RELATED_MAX);
    out
}

/// What nearly every project uses (a new project's own instruments and effects): no relation.
const COMMON: &[&str] = &["subtractive synth", "drum sampler", "tg-basics", "tg-brick", "tg-space", "tg-dub"];

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, name: &str) -> Entry {
        Entry { id: id.into(), name: name.into(), bpm: 120.0, key: "c minor".into(), family: id.into(), ..Entry::default() }
    }

    #[test]
    fn a_session_gives_its_key_sounds_and_files() {
        let text = r#"{"key_signatures":[[0,"A minor"]],
            "tracks":[{"instrument":{"plugin":"tg_mid"},"mixer":{"inserts":[{"plugin":"tg-basics"},null]}},
                      {"instrument":null,"mixer":{"inserts":[null]}}],
            "sources":[{"path":"Audio Files/loop.wav"},{"path":"/elsewhere/Vox.aif"},{"path":"Audio Files/loop.wav"}]}"#;
        let (key, sounds, files) = from_session(text);
        assert_eq!(key, "a minor");
        assert_eq!(sounds, vec!["tg mid", "tg-basics"]);
        assert_eq!(files, vec!["loop.wav", "Vox.aif"]);
        assert_eq!(from_session("not json"), Default::default(), "unreadable: nothing, no panic");
    }

    #[test]
    fn nothing_is_found_before_typing_and_hits_group_by_what_matched() {
        let mut a = e("a", "night drive");
        a.bpm = 124.0;
        a.key = "a minor".into();
        let mut b = e("b", "harbour");
        b.tags = vec!["dub".into()];
        b.notes = "the kick is too loud in the drive section".into();
        let mut c = e("c", "glass");
        c.files = vec!["drive loop.wav".into()];
        let mut d = e("d", "kick study");
        d.sounds = vec!["tg-noise".into()];
        let index = vec![a, b, c, d];
        assert!(search(&index, "", 50).is_empty());
        assert!(search(&index, "   ", 50).is_empty());
        let hits = search(&index, "drive", 50);
        assert_eq!(hits.iter().map(|h| (h.id.as_str(), h.group)).collect::<Vec<_>>(), vec![("a", Group::Name), ("b", Group::Notes), ("c", Group::Files)]);
        assert!(hits[1].what.contains("drive"), "the matching bit: {}", hits[1].what);
        assert_eq!(search(&index, "124", 50)[0], Hit { id: "a".into(), group: Group::Sound, what: "124 bpm".into() });
        assert_eq!(search(&index, "A Minor", 50)[0].what, "a minor");
        assert_eq!(search(&index, "dub", 50)[0].group, Group::Tags);
        assert_eq!(search(&index, "noise", 50)[0].what, "uses tg-noise");
        assert_eq!(search(&index, "e", 2).len(), 2, "capped");
    }

    #[test]
    fn related_projects_rank_lineage_then_tags_files_and_sound() {
        let mut me = e("me", "me");
        me.parent = Some("mum".into());
        me.family = "mum".into();
        me.tags = vec!["dub".into()];
        me.files = vec!["loop.wav".into()];
        me.sounds = vec!["tg-mid".into(), "tg-basics".into()];
        let mut mum = e("mum", "mum");
        mum.family = "mum".into();
        let mut kid = e("kid", "kid");
        kid.parent = Some("me".into());
        kid.family = "mum".into();
        let mut tagged = e("tagged", "t");
        tagged.tags = vec!["dub".into()];
        let mut file = e("file", "f");
        file.files = vec!["loop.wav".into()];
        let mut sound = e("sound", "s");
        sound.key = "c minor".into();
        sound.bpm = 122.0;
        let mut far = e("far", "far");
        far.key = "e major".into();
        far.sounds = vec!["tg-basics".into()];
        let mut mid = e("mid", "mid");
        mid.key = "d major".into();
        mid.sounds = vec!["tg-mid".into()];
        let index = vec![far, mid.clone(), sound, file, tagged, kid, mum, me];
        let r = related(&index, "me");
        let ids: Vec<&str> = r.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["mum", "kid", "tagged", "file", "sound", "mid"], "{r:?}");
        assert_eq!(r[1].why, "copy of this");
        assert_eq!(r[2].why, "shares tag dub");
        assert_eq!(r[3].why, "uses loop.wav");
        assert_eq!(r[4].why, "c minor · 122");
        assert_eq!(r[5].why, "also uses tg-mid");
        // Alone: nothing related.
        assert!(related(&[e("x", "x")], "x").is_empty());
        let many: Vec<Entry> = (0..30).map(|i| e(&format!("p{i}"), "p")).collect();
        assert_eq!(related(&many, "p0").len(), RELATED_MAX, "the same key and tempo: capped");
    }
}
