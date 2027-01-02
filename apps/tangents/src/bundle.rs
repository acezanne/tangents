//! A project as one file, to take elsewhere or hand to someone: `<name>.tgp`.
//!
//! # Format (version 1)
//!
//! A zip archive (any unzipper opens it) holding:
//!
//! - `bundle.json`: what it is ([`Manifest`]).
//! - `project/`: the project's folder, as far as it is the project: `tangents.json`,
//!   `session.scraft`, the audio its tracks play (`Audio Files/`), tg-chop's samples
//!   (`Chop Samples/`), the to-dos' captures (`todos/`) and, when asked for, the undo history
//!   (`History/`, its format as on disk, see `crate::history`).
//! - `kits/<id>/`: the custom drum kits it plays, when asked for (as in the data folder, see
//!   `crate::kits`).
//! - `spaces/`: tg-space's own responses it plays (without them it would sound different).
//!
//! Recorded sessions and mixdowns stay behind: they are made from the project, not part of it.
//! Every path in the files within is relative to the project, and the folders the audio came
//! from are not told.
//!
//! **Trimming.** What no loop plays of a file is made digital silence (see [`used`]); its length,
//! and with it every offset in the session, stays, so what plays is the same to the sample. Zip
//! makes next to nothing of silence, and an import leaves it as a hole in the file where the
//! disk knows holes. With the history, "used" is what any step of it uses, so every undo finds its
//! audio; a file nothing uses is left out.
//!
//! **Importing** ([`import`]) takes a bundle as something a stranger made: see there. It always
//! makes a project of its own, and never changes a project or kit that is here.

mod export;
mod import;
#[cfg(test)]
mod tests;
mod used;

pub use export::{Exported, export};
pub use import::{Imported, import};

use crate::kits::KitRef;
use crate::model::project::ProjectFile;
use serde::{Deserialize, Serialize};
use soundcraft_dsp::plugins::drum_sampler::CUSTOM_KIT;
use soundcraft_engine::model::{Insert, Session, Track};
use std::path::Path;

/// The extension, without its dot.
pub const EXTENSION: &str = "tgp";
pub const FORMAT: u32 = 1;
const KIND: &str = "tangents project";
const MANIFEST: &str = "bundle.json";
const PROJECT: &str = "project";

/// The most a bundle unpacks to.
const MAX_TOTAL: u64 = 64 << 30;
/// The most files in it (a long history has many small ones).
const MAX_ENTRIES: usize = 1_000_000;

/// A third-party plugin the project plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plugin {
    pub id: String,
    pub name: String,
}

/// `bundle.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub kind: String,
    pub format: u32,
    /// The tangents that wrote it.
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub trimmed: bool,
    /// The kits in it.
    #[serde(default)]
    pub kits: Vec<KitRef>,
    /// The plugins it needs.
    #[serde(default)]
    pub plugins: Vec<Plugin>,
}

/// What goes into a bundle (the export dialog's choices).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub history: bool,
    /// Only the parts of the audio files that are used.
    pub trim: bool,
    /// Its custom drum kits.
    pub kits: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { history: true, trim: true, kits: true }
    }
}

/// What the dialog says about a project before it is exported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    pub name: String,
    /// The custom kits its drum tracks play.
    pub kits: Vec<KitRef>,
    /// The third-party plugins it plays, by id.
    pub plugins: Vec<String>,
}

pub fn survey(s: &Session, meta: &ProjectFile) -> Survey {
    let mut out = Survey { name: meta.name.clone(), ..Survey::default() };
    for t in &s.tracks {
        if let Some(k) = kit_of(t, &meta.tracks)
            && !out.kits.iter().any(|x| x.id == k.id)
        {
            out.kits.push(k);
        }
        for ins in inserts(t).filter(|i| soundcraft_mix::is_third_party(&i.plugin)) {
            if !out.plugins.contains(&ins.plugin) {
                out.plugins.push(ins.plugin.clone());
            }
        }
    }
    out
}

/// [`survey`] of project `id` as saved.
pub fn survey_saved(store: &crate::model::project::Store, id: &str) -> Result<Survey, String> {
    let meta = store.read(id)?;
    Ok(survey(&read_session(&store.session_path(id))?, &meta))
}

/// The plugins `ids` by the names they have among `known` (the ones installed here; for one
/// that is not, what its id says).
pub fn named(ids: &[String], known: &[crate::studio::Plugin]) -> Vec<Plugin> {
    let name = |id: &String| {
        known.iter().find(|p| p.id == *id).map_or_else(|| id.split_once(':').map_or(id.as_str(), |x| x.1).to_string(), |p| p.name.clone())
    };
    ids.iter().map(|id| Plugin { id: id.clone(), name: name(id) }).collect()
}

/// A track's instrument and effects.
fn inserts(t: &Track) -> impl Iterator<Item = &Insert> {
    t.instrument.iter().chain(t.mixer.inserts.iter().flatten())
}

/// The custom kit drum track `t` plays.
fn kit_of(t: &Track, settings: &crate::model::settings::Tracks) -> Option<KitRef> {
    let ins = t.instrument.as_ref().filter(|i| i.plugin == crate::model::drums::DRUM_SAMPLER)?;
    let custom = ins.params.get("kit").is_some_and(|k| k.round() as usize == CUSTOM_KIT);
    custom.then(|| settings.get(&t.id.0.to_string())?.kit.clone()).flatten()
}

fn read_session(path: &Path) -> Result<Session, String> {
    let text = std::fs::read_to_string(path).map_err(|e| err(path, e))?;
    Session::from_json(&text).map_err(|e| format!("the session cannot be read: {e}"))
}

fn err(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}

/// The last part of a path written on any system.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A file name for a project called `name`, with the extension.
pub fn file_for(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).take(120).collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    format!("{}.{EXTENSION}", if clean.is_empty() { "untitled" } else { clean })
}

/// Whether `path` is named as a bundle.
pub fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}
