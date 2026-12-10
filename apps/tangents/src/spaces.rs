//! tg-space's spaces: the impulse responses the convolution reverb can play.
//!
//! **Where.** Three places, in the chooser's order: the generated spaces (made by tangents, no
//! file); the app's own set (`spaces/` in the bundle's resources); and the user's
//! (`<data>/spaces/`), where "custom…" and a drop put a COPY of the chosen file, so a space
//! survives its source moving. Each file may have a sidecar, `<file>.json` ([`Meta`]): its
//! name, format, credit, licence, source address and what was changed from the original, and
//! where to start and how much to keep.
//!
//! **Ids.** A space's id is `gen:<name>`, `app:<file>` or `user:<file>` (never a path); the
//! session's tg-space holds its number ([`number_for`] the id), and the project names it in
//! the tangents file (number → id and name), so a project opened elsewhere finds it by id, and
//! one whose space is missing says which.
//!
//! **Loading** (off the audio thread): anything the engine's decoder reads, at most
//! [`MAX_FILE_BYTES`]; one, two or four channels (a four-channel file is first-order B-format,
//! FuMa or AmbiX told by its level, unless its sidecar says otherwise); started at its onset,
//! cut at twelve seconds, normalised (`soundcraft_dsp::plugins::space::ir::prepare`).

use serde::{Deserialize, Serialize};
use soundcraft_dsp::plugins::space::ir::{self, Format, GENERATED, Prepared, SpaceIr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use soundcraft_dsp::plugins::space::ir::number_for;

pub const SPACES_DIR: &str = "spaces";
/// The largest file read (a 23 s four-channel 96 kHz file in 32-bit float is 35 MB).
pub const MAX_FILE_BYTES: u64 = 96 << 20;
/// The file kinds offered in the dialog.
pub const EXTENSIONS: [&str; 6] = ["wav", "aif", "aiff", "flac", "ogg", "mp3"];

/// A sidecar's say about its file (every field optional).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    /// Who made it, as they ask to be credited ("York Minster, Audiolab, University of York").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// What was changed before it came here (trimmed, converted …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
    /// Where to start and how much to keep (seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
}

/// Where a space comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Generated,
    App,
    User,
}

/// One space the chooser offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub group: Group,
    /// Its file (none: generated).
    pub path: Option<PathBuf>,
    pub meta: Meta,
}

impl Entry {
    pub fn number(&self) -> u32 {
        number_for(&self.id)
    }
}

/// A project's name for a space it plays (in the tangents file, by number).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceRef {
    pub id: String,
    pub name: String,
}

/// Every space there is, in the chooser's order.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub entries: Vec<Entry>,
    /// The user's folder (none: no data folder).
    pub user: Option<PathBuf>,
}

/// The app's own spaces: `../Resources/spaces` beside the executable (in the bundle).
pub fn app_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let d = exe.parent()?.parent()?.join("Resources").join(SPACES_DIR);
    d.is_dir().then_some(d)
}

fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// A file's sidecar: `<file>.json`, then `<stem>.json`; default when neither reads.
pub fn read_meta(file: &Path) -> Meta {
    let mut with = file.as_os_str().to_owned();
    with.push(".json");
    [PathBuf::from(with), file.with_extension("json")]
        .iter()
        .find_map(|p| std::fs::read(p).ok().filter(|b| b.len() < 64 << 10).and_then(|b| serde_json::from_slice(&b).ok()))
        .unwrap_or_default()
}

/// The files of `dir` as entries of `group`, by name.
fn scan(dir: &Path, group: Group, prefix: &str) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Entry> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_audio(p))
        .filter_map(|p| {
            let file = p.file_name()?.to_str()?.to_string();
            let meta = read_meta(&p);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(&file).to_string();
            let name = meta.name.clone().unwrap_or_else(|| stem.replace(['_', '-'], " ")).to_lowercase();
            Some(Entry { id: format!("{prefix}:{file}"), name, group, path: Some(p), meta })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

impl Library {
    /// The generated spaces, the app's and the user's (`data`'s `spaces` folder).
    pub fn scan(data: Option<&Path>, app: Option<&Path>) -> Library {
        let mut entries: Vec<Entry> = GENERATED
            .iter()
            .map(|g| Entry {
                id: g.id.to_string(),
                name: g.name.to_string(),
                group: Group::Generated,
                path: None,
                meta: Meta { credit: Some("generated by tangents".into()), ..Meta::default() },
            })
            .collect();
        if let Some(d) = app {
            entries.extend(scan(d, Group::App, "app"));
        }
        let user = data.map(|d| d.join(SPACES_DIR));
        if let Some(d) = &user {
            entries.extend(scan(d, Group::User, "user"));
        }
        Library { entries, user }
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn by_number(&self, number: u32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.number() == number)
    }
}

/// Copies `src` into `dir` (the user's spaces folder; a free name, its sidecar along if it has
/// one), once it is known to be a response that loads. Returns the new space's id. Off the
/// interface's thread (it decodes the file).
pub fn import(dir: &Path, src: &Path) -> Result<String, String> {
    let file = src.file_name().and_then(|f| f.to_str()).ok_or("the file's name is not text")?;
    if !is_audio(src) {
        return Err(format!("{file}: not a sound file tg-space reads ({})", EXTENSIONS.join(", ")));
    }
    load_file(src, &read_meta(src))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = free_name(dir, file);
    std::fs::copy(src, dir.join(&name)).map_err(|e| format!("{file}: {e}"))?;
    let mut side = src.as_os_str().to_owned();
    side.push(".json");
    let side = PathBuf::from(side);
    if side.is_file() {
        let _ = std::fs::copy(&side, dir.join(format!("{name}.json")));
    }
    Ok(format!("user:{name}"))
}

/// `file`, or `file 2`, `file 3` … (before the extension), whichever is free in `dir`.
fn free_name(dir: &Path, file: &str) -> String {
    if !dir.join(file).exists() {
        return file.to_string();
    }
    let p = Path::new(file);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("space");
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    (2..).map(|n| format!("{stem} {n}{ext}")).find(|n| !dir.join(n).exists()).unwrap_or_else(|| file.to_string())
}

/// A space loaded: its response (at its file's rate), what was done to it, and its shape for
/// the display (dB per bin, the loudest 0).
#[derive(Clone, Debug)]
pub struct Loaded {
    pub ir: Arc<SpaceIr>,
    pub prepared: Option<Prepared>,
    pub envelope: Vec<f32>,
    pub seconds: f32,
    pub channels: usize,
    pub rate: u32,
}

/// Bins of the display's envelope.
pub const ENVELOPE_BINS: usize = 160;

/// Reads `path` as a response (see the module notes).
pub fn load_file(path: &Path, meta: &Meta) -> Result<Loaded, String> {
    let name = path.file_name().and_then(|f| f.to_str()).unwrap_or("space").to_string();
    let len = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?.len();
    if len > MAX_FILE_BYTES {
        return Err(format!("{name}: {} MB, {} MB at most for a space", len >> 20, MAX_FILE_BYTES >> 20));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let (_, buf) = craft_audio::decode(&bytes, ext.as_deref()).map_err(|e| format!("{name}: not audio we can read ({e})"))?;
    let rate = buf.sample_rate;
    if rate == 0 || buf.frames() == 0 {
        return Err(format!("{name}: no audio"));
    }
    let mut channels = buf.channels;
    // The sidecar's start and length.
    let from = meta.start.map_or(0, |s| (s.max(0.0) * rate as f32) as usize);
    let keep = meta.length.map(|l| (l.max(0.0) * rate as f32) as usize);
    for c in &mut channels {
        c.drain(..from.min(c.len()));
        if let Some(k) = keep {
            c.truncate(k);
        }
    }
    let (ir, prepared) = ir::prepare(rate as f32, channels, meta.format).map_err(|e| format!("{name}: {e}"))?;
    Ok(loaded(ir, Some(prepared), rate))
}

fn loaded(ir: SpaceIr, prepared: Option<Prepared>, rate: u32) -> Loaded {
    Loaded { envelope: ir.envelope(ENVELOPE_BINS), seconds: ir.seconds(), channels: ir.channels.len(), rate, prepared, ir: Arc::new(ir) }
}

/// Loads `entry` (a generated one is made, at 48 kHz for the display: the plugin makes its
/// own at the session's rate) and, for a file, hands it to every tg-space under its number.
pub fn load(entry: &Entry) -> Result<Loaded, String> {
    match &entry.path {
        None => {
            let g = ir::generated(entry.number()).ok_or_else(|| format!("{}: not a generated space", entry.name))?;
            Ok(loaded(g.make(48_000.0), None, 48_000))
        }
        Some(p) => {
            let l = load_file(p, &entry.meta)?;
            soundcraft_dsp::plugins::space::publish(entry.number(), Some(Arc::clone(&l.ir)));
            Ok(l)
        }
    }
}

/// Withdraws the file space numbered `number` (its tg-spaces go dry).
pub fn publish_none(number: u32) {
    soundcraft_dsp::plugins::space::publish(number, None);
}

/// The credits of `entry` as loaded: lines for the credits view.
pub fn credits(entry: &Entry, l: Option<&Loaded>) -> Vec<String> {
    let m = &entry.meta;
    let mut out = vec![entry.name.clone()];
    match (&m.credit, entry.group) {
        (Some(c), _) => out.push(c.clone()),
        (None, Group::User) => out.push("your own file".into()),
        (None, _) => {}
    }
    if let Some(lic) = &m.licence {
        out.push(format!("licence: {lic}"));
    }
    if let Some(u) = &m.url {
        out.push(u.clone());
    }
    let mut changes: Vec<String> = m.modified.iter().cloned().collect();
    if let Some(p) = l.and_then(|l| l.prepared) {
        changes.extend(p.changes());
    }
    if entry.group != Group::Generated && !changes.is_empty() {
        out.push(format!("modified from the original: {}", changes.join("; ")));
    }
    if let Some(l) = l {
        let kind = l.prepared.map_or(if l.channels == 1 { "mono" } else { "stereo" }, |p| p.format.label());
        out.push(format!("{kind} · {} kHz · {:.1} s", l.rate / 1000, l.seconds));
    }
    out
}

#[cfg(test)]
mod tests;
