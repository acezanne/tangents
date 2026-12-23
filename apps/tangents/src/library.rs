//! The piano room's library: classical MIDI files, cleanly licensed, bundled as they came (see
//! `assets/library/LICENSES.md`), to search by words or by notes and open on the piano.
//!
//! **What is there.** `assets/library/` holds the files, unmodified, one folder per source
//! (`mutopia/`, `pdmx/`), `library.json` (the manifest: per piece its id, composer, title,
//! catalogue number, movement, key, instrumentation, source and URL, licence, credit line, file,
//! size and SHA-256) and `index.bin` (per piece its length, note count, pitch range and a small
//! picture of its notes, the [`Info`]; written by `tangents --library-index <dir>`, see `tool`,
//! deterministic). Only files whose terms are public domain, CC0 or the Public Domain Mark,
//! CC BY or CC BY-SA are there; the manifest says which, and the tests hold every file to it.
//!
//! **Where.** `../Resources/library` beside the executable (in the macOS bundle and the Windows
//! and Linux folders), else the checkout's `assets/library`. Without it the room hides the
//! library (its button and shortcut) and says so in a tip.
//!
//! **Searching.** Words: `text` (composer, title, catalogue number, movement, key, kind). Notes:
//! `melody`, a port of urtext's matcher; its corpus is read from the files themselves, once, off
//! the UI thread, the first time the search opens (see [`Library::melodic`]).

pub mod melody;
pub mod notes;
#[cfg(test)]
mod tests;
pub mod text;
pub mod tool;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// The manifest's and the index's names in the library folder.
pub const MANIFEST: &str = "library.json";
pub const INDEX: &str = "index.bin";
pub const LICENSES: &str = "LICENSES.md";

/// The licences a bundled file may carry: public domain (as stated by its source), the Public
/// Domain Mark, CC0, CC BY and CC BY-SA (any version).
pub fn licence_allowed(id: &str) -> bool {
    matches!(id, "pd" | "pdm" | "cc0")
        || id.starts_with("cc-by-sa-")
        || (id.starts_with("cc-by-") && id["cc-by-".len()..].chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// The licence's short mark on a tile.
pub fn licence_mark(id: &str) -> &'static str {
    if id.starts_with("cc-by-sa-") {
        "cc by-sa"
    } else if id.starts_with("cc-by-") {
        "cc by"
    } else if id == "cc0" {
        "cc0"
    } else {
        "pd"
    }
}

/// One file of the library, as the manifest has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub id: String,
    pub composer: String,
    pub title: String,
    #[serde(default)]
    pub catalogue: Option<String>,
    #[serde(default)]
    pub movement: Option<String>,
    #[serde(default)]
    pub collection: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    /// Instrumentation as the source states it ("Piano", "Organ"...).
    #[serde(default)]
    pub kind: Option<String>,
    /// The printed edition the source names.
    #[serde(default)]
    pub edition: Option<String>,
    pub source: String,
    pub url: String,
    pub licence: String,
    pub licence_name: String,
    pub credit: String,
    #[serde(default)]
    pub maintainer: Option<String>,
    /// Lower first, where two files hold the same music (a cleaner source before another).
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub views: Option<u32>,
    /// The year it was composed, where the source states it (its tile then says how long ago).
    /// None of the bundled sources does: a printed edition's year (see `edition`) is not it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composed: Option<i32>,
    /// Relative to the library folder.
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

impl Piece {
    /// The composer's family name, lowercase ("bach", "beethoven").
    pub fn composer_short(&self) -> String {
        self.composer.rsplit(' ').next().unwrap_or(&self.composer).to_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub pieces: Vec<Piece>,
}

/// A piece's picture: [`SHAPE_W`] columns (time, first note to last) by [`SHAPE_H`] rows (pitch,
/// its lowest to its highest, the top row highest), each cell's density in two bits (0 none … 3
/// densest), four cells a byte, row by row.
pub const SHAPE_W: usize = 96;
pub const SHAPE_H: usize = 24;
pub const SHAPE_BYTES: usize = SHAPE_W * SHAPE_H / 4;

/// What the index keeps of a piece.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// How long it plays as written (seconds, its first note to its last note's end).
    pub seconds: f32,
    pub notes: u32,
    /// Its lowest and highest pitch.
    pub lo: u8,
    pub hi: u8,
    /// Its first and last note's tick (the picture's span; a match is placed on it).
    pub first: i64,
    pub last: i64,
    pub shape: Box<[u8; SHAPE_BYTES]>,
}

impl Info {
    /// Where tick `t` falls on the picture (0 … 1).
    pub fn place(&self, t: i64) -> f32 {
        let span = (self.last - self.first).max(1) as f64;
        (((t - self.first) as f64 / span) as f32).clamp(0.0, 1.0)
    }
}

/// The index file: a header, then per piece (in the manifest's order) the first eight bytes of
/// its file's SHA-256 (to tie it to the manifest), its [`Info`].
const MAGIC: &[u8; 8] = b"TGLIB01\n";
const RECORD: usize = 8 + 4 + 4 + 1 + 1 + 8 + 8 + SHAPE_BYTES;

pub fn encode_index(pieces: &[Piece], infos: &[Info]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + RECORD * infos.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(infos.len() as u32).to_le_bytes());
    for (p, i) in pieces.iter().zip(infos) {
        out.extend_from_slice(&hash_prefix(&p.sha256));
        out.extend_from_slice(&i.seconds.to_le_bytes());
        out.extend_from_slice(&i.notes.to_le_bytes());
        out.push(i.lo);
        out.push(i.hi);
        out.extend_from_slice(&i.first.to_le_bytes());
        out.extend_from_slice(&i.last.to_le_bytes());
        out.extend_from_slice(&i.shape[..]);
    }
    out
}

fn hash_prefix(hex: &str) -> [u8; 8] {
    let mut b = [0u8; 8];
    for (k, slot) in b.iter_mut().enumerate() {
        *slot = hex.get(2 * k..2 * k + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0);
    }
    b
}

pub fn decode_index(pieces: &[Piece], bytes: &[u8]) -> Result<Vec<Info>, String> {
    let bad = || "the library's index does not match its manifest (run `tangents --library-index`)".to_string();
    if bytes.get(..8) != Some(&MAGIC[..]) {
        return Err(bad());
    }
    let n = bytes.get(8..12).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes).ok_or_else(bad)? as usize;
    if n != pieces.len() || bytes.len() != 12 + n * RECORD {
        return Err(bad());
    }
    let mut out = Vec::with_capacity(n);
    for (k, p) in pieces.iter().enumerate() {
        let r = bytes.get(12 + k * RECORD..12 + (k + 1) * RECORD).ok_or_else(bad)?;
        if r[..8] != hash_prefix(&p.sha256) {
            return Err(bad());
        }
        let f32_at = |a: usize| r.get(a..a + 4).and_then(|b| b.try_into().ok()).map(f32::from_le_bytes).unwrap_or(0.0);
        let u32_at = |a: usize| r.get(a..a + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes).unwrap_or(0);
        let i64_at = |a: usize| r.get(a..a + 8).and_then(|b| b.try_into().ok()).map(i64::from_le_bytes).unwrap_or(0);
        let mut shape = Box::new([0u8; SHAPE_BYTES]);
        shape.copy_from_slice(&r[34..34 + SHAPE_BYTES]);
        out.push(Info { seconds: f32_at(8), notes: u32_at(12), lo: r[16], hi: r[17], first: i64_at(18), last: i64_at(26), shape });
    }
    Ok(out)
}

/// The library as loaded: the manifest, each piece's [`Info`], the words to search, and (once
/// built) the notes to search.
pub struct Library {
    pub dir: PathBuf,
    pub pieces: Vec<Piece>,
    pub infos: Vec<Info>,
    pub text: text::Index,
    melodic: OnceLock<Arc<melody::Corpus>>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library").field("dir", &self.dir).field("pieces", &self.pieces.len()).finish_non_exhaustive()
    }
}

impl Library {
    /// The library in `dir` (its manifest and index).
    pub fn load(dir: &Path) -> Result<Library, String> {
        let text = std::fs::read_to_string(dir.join(MANIFEST)).map_err(|e| format!("{MANIFEST}: {e}"))?;
        let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("{MANIFEST}: {e}"))?;
        let bytes = std::fs::read(dir.join(INDEX)).map_err(|e| format!("{INDEX}: {e}"))?;
        let infos = decode_index(&m.pieces, &bytes)?;
        Ok(Library::new(dir.to_path_buf(), m.pieces, infos))
    }

    pub fn new(dir: PathBuf, pieces: Vec<Piece>, infos: Vec<Info>) -> Library {
        let text = text::Index::new(&pieces);
        Library { dir, pieces, infos, text, melodic: OnceLock::new() }
    }

    /// A piece's file.
    pub fn path(&self, k: usize) -> Option<PathBuf> {
        self.pieces.get(k).map(|p| self.dir.join(&p.file))
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.pieces.iter().position(|p| p.id == id)
    }

    /// The notes to search, if built.
    pub fn melodic(&self) -> Option<Arc<melody::Corpus>> {
        self.melodic.get().cloned()
    }

    /// Builds the notes to search from the files (a second or so for the whole library; call it
    /// off the UI thread). Built once: a second call returns the first's.
    pub fn build_melodic(&self) -> Arc<melody::Corpus> {
        self.melodic.get_or_init(|| Arc::new(melody::Corpus::from_library(self))).clone()
    }
}

/// The library folder: `../Resources/library` beside the executable, else the checkout's.
pub fn dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join("library")));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("library"));
    [bundled, checkout].into_iter().flatten().find(|d| d.join(MANIFEST).is_file() && d.join(INDEX).is_file())
}

/// The library, loaded once per run (None: not there, or not readable).
pub fn shared() -> Option<Arc<Library>> {
    static LIB: OnceLock<Option<Arc<Library>>> = OnceLock::new();
    LIB.get_or_init(|| dir().and_then(|d| Library::load(&d).map_err(|e| eprintln!("tangents: the library: {e}")).ok()).map(Arc::new)).clone()
}
