//! Making a kit from a folder, a zip or a handful of files, as well as names allow: the
//! importer gathers the audio ([`gather`]), then proposes which file goes to which instrument
//! ([`propose`]) for the owner to review before anything is saved.
//!
//! **Gathering.** Folders are walked (eight levels at most, no links followed); a zip is read in
//! memory as untrusted input: entries with absolute paths or `..` are ignored, as are entries
//! that are not audio (anything but WAV, AIFF, FLAC, MP3, OGG, any case: `.rx2`, text, images),
//! macOS resource forks (`__MACOSX`) and hidden files. Caps: [`MAX_ENTRIES`] entries looked at,
//! [`super::MAX_SAMPLE_BYTES`] a file (declared and actually read, so a zip bomb stops at the
//! cap), [`MAX_GATHERED_BYTES`] in all. Nothing is written anywhere until the kit is saved, and
//! then only in the kit's own folder.
//!
//! **Names.** A file's name (without its extension) is cut into words: at separators, where
//! lowercase meets uppercase (`SnareDrum`), and between letters and digits (`BT0A0A7`). The first
//! word that starts with a known drum name or abbreviation decides (`kick`, `bd`, `bt`, `snare`,
//! `sd`, `st`, `clap`, `handclp`, `rim`, `sst`, `ch`, `hhc`, `oh`, `hhop`, `tom`, `lt`, `csh`,
//! `ride`, `cowb`, `cabasa`, `conga`…; the longest match wins). What follows it must be short
//! (`Kickme`, `Chhl`, `Tomhh`), digits, or anything in an all-capitals machine code
//! (`HHCD0`, `ST0T7SA`); otherwise the word is not taken as a drum. Failing the file's name, its
//! folder's is tried (`Kicks/01.wav`). Every file of one instrument is a variation of it, in
//! natural order (numbers by value, then letters), the plain name first.
//!
//! **Toms.** Named `lt`/`mt`/`ht` (or low/mid/high) they go to those rows. Plain `tom` files with
//! pitch suffixes (`Toml`, `Tom`, `Tomh`, `Tomhh`: more `h` higher, more `l` lower) are spread
//! over the three rows by that; plain ones without any go to the mid tom, all of them variations.
//!
//! **Percussion.** Tambourine, shaker (cabasa, maracas) and cowbell have their rows; any other
//! (conga, clave, perc…) takes the first of those three still free. With every row taken, the
//! rest waits in the tray.
//!
//! **Sets.** When the audio sits in several folders side by side (`Set1`, `Set2`…), each is a
//! set: the first is proposed as the kit, the others are offered instead, or all merged (more
//! variations each, up to the cap; the rest in the tray).
//!
//! **Listening.** A file whose name says nothing (`01.wav`) is listened to: long ones with many
//! onsets are loops, not drum sounds, and go to the tray flagged so; otherwise the extractor's
//! classes (`extract::drums`) guess kick or hat with some confidence (assigned), anything else
//! goes to the tray with its guess.

use super::{MAX_INSTRUMENTS, MAX_SAMPLE_BYTES, MAX_VARIATIONS, ROLES, Source};
use crate::model::drums::ROWS;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Entries (files, zip entries) looked at, at most.
pub const MAX_ENTRIES: usize = 10_000;
/// Audio gathered in all, at most.
pub const MAX_GATHERED_BYTES: u64 = 512 << 20;
/// Folders deep, at most.
const MAX_DEPTH: usize = 8;
/// A zip entry inflating more than this many times its stored size is refused (audio rarely
/// packs tighter than ten to one).
const MAX_RATIO: u64 = 100;
/// Longer than this with this many onsets: a loop.
const LOOP_SECONDS: f64 = 2.5;
const LOOP_ONSETS: usize = 4;

pub const AUDIO: [&str; 7] = ["wav", "wave", "aif", "aiff", "flac", "mp3", "ogg"];

/// Whether `name` is an audio file we read (by its extension, any case).
pub fn is_audio(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.iter().any(|a| e.eq_ignore_ascii_case(a)))
}

/// One audio file found.
#[derive(Clone, Debug)]
pub struct Item {
    /// Its path within what was gathered (`Set1/BT0A0A7.WAV`), with `/`.
    pub path: String,
    pub source: Source,
}

impl Item {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    pub fn stem(&self) -> String {
        super::stem(self.name())
    }

    /// The folders it is in, outermost first.
    fn folders(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.path.split('/').collect();
        v.pop();
        v
    }
}

/// What was gathered: the audio, a name for the kit, and what was passed over (for the owner).
#[derive(Clone, Debug, Default)]
pub struct Gathered {
    pub name: String,
    pub items: Vec<Item>,
    /// Files that are not audio (or not ours), passed over.
    pub skipped: usize,
    /// Why something was refused (too big, unsafe, unreadable).
    pub notes: Vec<String>,
}

struct Budget {
    entries: usize,
    bytes: u64,
}

impl Budget {
    fn take_entry(&mut self) -> bool {
        self.entries += 1;
        self.entries <= MAX_ENTRIES
    }
}

/// A name for a kit from a file or folder name (`Roland TR-909.zip` → "Roland TR-909").
pub fn kit_name(path: &Path) -> String {
    let base = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) { path.file_stem() } else { path.file_name() };
    let name = base.and_then(|s| s.to_str()).unwrap_or("").replace('_', " ");
    let name = name.trim();
    if name.is_empty() { "imported kit".into() } else { name.chars().take(60).collect() }
}

/// Gathers the audio in `paths`: folders walked, zips read, audio files taken as they are.
pub fn gather(paths: &[PathBuf]) -> Gathered {
    let mut g = Gathered::default();
    let mut budget = Budget { entries: 0, bytes: 0 };
    for p in paths {
        let is_zip = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if g.name.is_empty() && (is_zip || p.is_dir()) {
            g.name = kit_name(p);
        }
        if is_zip {
            if let Err(e) = gather_zip(p, &mut g, &mut budget) {
                g.notes.push(e);
            }
        } else if p.is_dir() {
            let base = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            walk(p, &base, 0, &mut g, &mut budget);
        } else {
            take_file(p, p.file_name().and_then(|s| s.to_str()).unwrap_or(""), &mut g, &mut budget);
        }
    }
    if g.name.is_empty() {
        g.name = "new kit".into();
    }
    if budget.entries > MAX_ENTRIES {
        g.notes.push(format!("more than {MAX_ENTRIES} files: the rest were not looked at"));
    }
    g
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name.eq_ignore_ascii_case("__MACOSX")
}

fn take_file(p: &Path, rel: &str, g: &mut Gathered, budget: &mut Budget) {
    if !budget.take_entry() {
        return;
    }
    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if hidden(name) || !is_audio(name) {
        g.skipped += 1;
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(p) else { return };
    if !meta.is_file() {
        return;
    }
    if meta.len() > MAX_SAMPLE_BYTES {
        g.notes.push(format!("{rel}: {} MB, {} MB at most for a drum sound", meta.len() >> 20, MAX_SAMPLE_BYTES >> 20));
        return;
    }
    if budget.bytes + meta.len() > MAX_GATHERED_BYTES {
        g.notes.push(format!("{rel}: more than {} MB of audio in all", MAX_GATHERED_BYTES >> 20));
        return;
    }
    budget.bytes += meta.len();
    g.items.push(Item { path: rel.replace('\\', "/"), source: Source::File(p.to_path_buf()) });
}

fn walk(dir: &Path, rel: &str, depth: usize, g: &mut Gathered, budget: &mut Budget) {
    if depth > MAX_DEPTH {
        g.notes.push(format!("{rel}: folders deeper than {MAX_DEPTH} were not looked at"));
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| natural_key(&e.file_name().to_string_lossy()));
    for e in entries {
        if budget.entries > MAX_ENTRIES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if hidden(&name) {
            continue;
        }
        let path = e.path();
        let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        // No links followed: a folder link could lead anywhere, or round in a circle.
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            walk(&path, &child, depth + 1, g, budget);
        } else if kind.is_file() {
            take_file(&path, &child, g, budget);
        }
    }
}

/// Reads the audio entries of zip `path` (see the module text for the caps).
fn gather_zip(path: &Path, g: &mut Gathered, budget: &mut Budget) -> Result<(), String> {
    use std::io::Read;
    let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("zip").to_string();
    let file = std::fs::File::open(path).map_err(|e| format!("{label}: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{label}: not a zip we can read ({e})"))?;
    for i in 0..zip.len() {
        if !budget.take_entry() {
            break;
        }
        let Ok(mut entry) = zip.by_index(i) else { continue };
        if entry.is_dir() {
            continue;
        }
        let raw = String::from_utf8_lossy(entry.name_raw()).into_owned();
        // Absolute paths (a root, a drive) and `..` have no safe name: passed over.
        let absolute = raw.starts_with(['/', '\\']) || raw.as_bytes().get(1) == Some(&b':');
        let Some(safe) = entry.enclosed_name().filter(|_| !absolute) else {
            g.notes.push(format!("{label}: {raw}: an unsafe path, passed over"));
            continue;
        };
        let rel: Vec<String> = safe.components().filter_map(|c| c.as_os_str().to_str().map(str::to_string)).collect();
        let name = rel.last().cloned().unwrap_or_default();
        if rel.iter().any(|c| hidden(c)) || !is_audio(&name) {
            g.skipped += 1;
            continue;
        }
        let rel = rel.join("/");
        let (size, packed) = (entry.size(), entry.compressed_size());
        if size > MAX_SAMPLE_BYTES {
            g.notes.push(format!("{rel}: {} MB, {} MB at most for a drum sound", size >> 20, MAX_SAMPLE_BYTES >> 20));
            continue;
        }
        if packed > 0 && size / packed > MAX_RATIO {
            g.notes.push(format!("{rel}: inflates {}-fold: passed over", size / packed));
            continue;
        }
        if budget.bytes + size > MAX_GATHERED_BYTES {
            g.notes.push(format!("{label}: more than {} MB of audio in all: the rest were not read", MAX_GATHERED_BYTES >> 20));
            break;
        }
        // Read no more than was declared (and the cap): a lying header stops here.
        let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
        let read = (&mut entry).take(size.min(MAX_SAMPLE_BYTES) + 1).read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 != size {
            g.notes.push(format!("{rel}: damaged or not as declared, passed over"));
            continue;
        }
        budget.bytes += size;
        g.items.push(Item { path: rel, source: Source::Bytes(Arc::new(bytes)) });
    }
    Ok(())
}

// ---- names -------------------------------------------------------------------------------------

/// What a name says a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A row's own instrument.
    Row(usize),
    /// A tom without its height in the name: its pitch suffix decides (see the module text).
    Tom,
    /// Other percussion, by its name ("conga", "clave", "perc").
    Perc(&'static str),
    /// A loop, by its name.
    Loop,
}

const KICK: usize = 0;
const SNARE: usize = 1;
const RIM: usize = 2;
const CLAP: usize = 3;
const LT: usize = 4;
const MT: usize = 5;
const HT: usize = 6;
const CH: usize = 7;
const OH: usize = 8;
const RIDE: usize = 9;
const CRASH: usize = 10;
const TAMB: usize = 11;
const SHAKER: usize = 12;
const COWBELL: usize = 13;

/// Drum names and abbreviations (lowercase).
const VOCAB: &[(&str, Kind)] = &[
    ("kick", Kind::Row(KICK)),
    ("kik", Kind::Row(KICK)),
    ("kck", Kind::Row(KICK)),
    ("bd", Kind::Row(KICK)),
    ("bassdrum", Kind::Row(KICK)),
    ("bdrum", Kind::Row(KICK)),
    ("bt", Kind::Row(KICK)),
    ("bass", Kind::Row(KICK)),
    ("snare", Kind::Row(SNARE)),
    ("snar", Kind::Row(SNARE)),
    ("snr", Kind::Row(SNARE)),
    ("sd", Kind::Row(SNARE)),
    ("sn", Kind::Row(SNARE)),
    ("st", Kind::Row(SNARE)),
    ("rim", Kind::Row(RIM)),
    ("rimshot", Kind::Row(RIM)),
    ("rs", Kind::Row(RIM)),
    ("sidestick", Kind::Row(RIM)),
    ("sst", Kind::Row(RIM)),
    ("stick", Kind::Row(RIM)),
    ("clap", Kind::Row(CLAP)),
    ("cp", Kind::Row(CLAP)),
    ("clp", Kind::Row(CLAP)),
    ("handclap", Kind::Row(CLAP)),
    ("handclp", Kind::Row(CLAP)),
    ("hclp", Kind::Row(CLAP)),
    ("lt", Kind::Row(LT)),
    ("lowtom", Kind::Row(LT)),
    ("ltom", Kind::Row(LT)),
    ("floortom", Kind::Row(LT)),
    ("floor", Kind::Row(LT)),
    ("mt", Kind::Row(MT)),
    ("midtom", Kind::Row(MT)),
    ("mtom", Kind::Row(MT)),
    ("ht", Kind::Row(HT)),
    ("hitom", Kind::Row(HT)),
    ("hightom", Kind::Row(HT)),
    ("htom", Kind::Row(HT)),
    ("tom", Kind::Tom),
    ("ch", Kind::Row(CH)),
    ("chh", Kind::Row(CH)),
    ("cht", Kind::Row(CH)),
    ("hh", Kind::Row(CH)),
    ("hhc", Kind::Row(CH)),
    ("hhcl", Kind::Row(CH)),
    ("hhclose", Kind::Row(CH)),
    ("hhclosed", Kind::Row(CH)),
    ("hat", Kind::Row(CH)),
    ("hihat", Kind::Row(CH)),
    ("closedhat", Kind::Row(CH)),
    ("closed", Kind::Row(CH)),
    ("oh", Kind::Row(OH)),
    ("ohh", Kind::Row(OH)),
    ("hho", Kind::Row(OH)),
    ("hhop", Kind::Row(OH)),
    ("hhopen", Kind::Row(OH)),
    ("openhat", Kind::Row(OH)),
    ("open", Kind::Row(OH)),
    ("ride", Kind::Row(RIDE)),
    ("rd", Kind::Row(RIDE)),
    ("rde", Kind::Row(RIDE)),
    ("crash", Kind::Row(CRASH)),
    ("cr", Kind::Row(CRASH)),
    ("csh", Kind::Row(CRASH)),
    ("crsh", Kind::Row(CRASH)),
    ("cymbal", Kind::Row(CRASH)),
    ("cym", Kind::Row(CRASH)),
    ("tamb", Kind::Row(TAMB)),
    ("tambourine", Kind::Row(TAMB)),
    ("tb", Kind::Row(TAMB)),
    ("shaker", Kind::Row(SHAKER)),
    ("shk", Kind::Row(SHAKER)),
    ("sh", Kind::Row(SHAKER)),
    ("cabasa", Kind::Row(SHAKER)),
    ("maracas", Kind::Row(SHAKER)),
    ("maraca", Kind::Row(SHAKER)),
    ("cowbell", Kind::Row(COWBELL)),
    ("cowb", Kind::Row(COWBELL)),
    ("cb", Kind::Row(COWBELL)),
    ("conga", Kind::Perc("conga")),
    ("cga", Kind::Perc("conga")),
    ("bongo", Kind::Perc("bongo")),
    ("clave", Kind::Perc("clave")),
    ("claves", Kind::Perc("clave")),
    ("perc", Kind::Perc("perc")),
    ("percussion", Kind::Perc("perc")),
    ("agogo", Kind::Perc("agogo")),
    ("woodblock", Kind::Perc("block")),
    ("block", Kind::Perc("block")),
    ("guiro", Kind::Perc("guiro")),
    ("triangle", Kind::Perc("triangle")),
    ("timbale", Kind::Perc("timbale")),
    ("snap", Kind::Perc("snap")),
    ("loop", Kind::Loop),
    ("break", Kind::Loop),
    ("breakbeat", Kind::Loop),
    ("amen", Kind::Loop),
];

/// Short endings that keep a drum name a drum name: pitch (`h`, `ll`), length (`s`), and the like.
const ENDINGS: &[&str] = &["h", "hh", "hhh", "l", "ll", "lll", "s", "m", "me", "lo", "hi", "low", "high", "mid", "a", "b", "c", "d", "x"];

/// A name's words (see the module text), with whether each was all capitals.
fn words(stem: &str) -> Vec<(String, bool)> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in stem.chars() {
        let split = match prev {
            _ if !c.is_alphanumeric() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                prev = None;
                continue;
            }
            Some(p) => (p.is_lowercase() && c.is_uppercase()) || (p.is_ascii_digit() != c.is_ascii_digit()),
            None => false,
        };
        if split && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(c);
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter().map(|w| (w.to_lowercase(), w.chars().any(char::is_alphabetic) && !w.chars().any(char::is_lowercase))).collect()
}

/// What word `w` names, and what follows the name in it.
fn match_word(w: &str, caps: bool) -> Option<(Kind, String)> {
    if !w.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let (word, kind) = VOCAB.iter().filter(|(v, _)| w.starts_with(v)).max_by_key(|(v, _)| v.len())?;
    let rest = &w[word.len()..];
    let ok = rest.is_empty() || ENDINGS.contains(&rest) || (caps && word.len() >= 2) || rest.chars().all(|c| c.is_ascii_digit());
    ok.then(|| (*kind, rest.to_string()))
}

/// What a file's name (or else its folders', innermost first) says it is, and the ending after
/// the name.
pub fn name_kind(item: &Item) -> Option<(Kind, String)> {
    let from = |s: &str| words(s).iter().find_map(|(w, caps)| match_word(w, *caps));
    from(&item.stem()).or_else(|| item.folders().iter().rev().find_map(|f| from(f).map(|(k, _)| (k, String::new()))))
}

/// A tom ending's pitch: each `h` up, each `l` down.
fn pitch_of(ending: &str) -> i32 {
    ending.chars().map(|c| match c {
        'h' => 1,
        'l' => -1,
        _ => 0,
    })
    .sum()
}

/// A key that sorts names naturally (numbers by value).
pub fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut digits = String::new();
    let mut letters = String::new();
    let flush_letters = |letters: &mut String, out: &mut Vec<(u8, u64, String)>| {
        if !letters.is_empty() {
            out.push((1, 0, std::mem::take(letters)));
        }
    };
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() {
            flush_letters(&mut letters, &mut out);
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push((0, digits.parse().unwrap_or(u64::MAX), std::mem::take(&mut digits)));
            }
            letters.push(c);
        }
    }
    if !digits.is_empty() {
        out.push((0, digits.parse().unwrap_or(u64::MAX), digits));
    }
    flush_letters(&mut letters, &mut out);
    out
}

// ---- listening ---------------------------------------------------------------------------------

/// What listening to a file found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub seconds: f64,
    pub onsets: usize,
    /// The row it sounds like, and whether that is a confident guess.
    pub row: Option<(usize, bool)>,
}

/// Listens to a decoded sound (see the module text).
pub fn listen(d: &super::Decoded) -> Heard {
    use crate::extract::drums::{Class, classify, onsets};
    let seconds = d.seconds();
    let onsets = onsets(&d.data, d.rate).len();
    let classes = classify(&d.data, d.rate);
    let row = match classes.as_slice() {
        [Class::Kick] => Some((KICK, true)),
        [Class::ClosedHat] => Some((CH, true)),
        [Class::OpenHat] => Some((OH, true)),
        [Class::Snare] => Some((SNARE, false)),
        [Class::Kick, _] => Some((KICK, false)),
        _ => None,
    };
    Heard { seconds, onsets, row }
}

// ---- the proposal ------------------------------------------------------------------------------

/// Why a file waits in the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its name says nothing we know, and listening did not tell.
    Unknown,
    /// It sounds like this row, not surely.
    Guess(usize),
    /// A loop, not a drum sound.
    Loop,
    /// Its instrument has no row free (fourteen at most).
    NoRow,
    /// Its instrument has [`MAX_VARIATIONS`] already.
    Full,
}

impl Why {
    pub fn text(self) -> String {
        match self {
            Why::Unknown => "name unknown".into(),
            Why::Guess(r) => format!("sounds like a {}?", ROLES.get(r).copied().unwrap_or("drum")),
            Why::Loop => "loop, not a drum sound".into(),
            Why::NoRow => "no row free".into(),
            Why::Full => format!("{MAX_VARIATIONS} variations at most"),
        }
    }
}

/// A proposed instrument: its name, pattern name, row and files (indices into the items).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposed {
    pub name: String,
    pub alias: String,
    pub row: usize,
    pub items: Vec<usize>,
}

/// What the importer proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub name: String,
    /// The sets found (folder names), and the one proposed (none: all merged).
    pub sets: Vec<String>,
    pub set: Option<usize>,
    pub instruments: Vec<Proposed>,
    /// Files not placed, and why.
    pub tray: Vec<(usize, Why)>,
}

/// The sets of `items`: the folders side by side under their common folder, when there are
/// several holding at least three files each. Each item's set, by index.
pub fn sets(items: &[Item]) -> (Vec<String>, Vec<Option<usize>>) {
    let dirs: Vec<Vec<&str>> = items.iter().map(Item::folders).collect();
    let common = dirs.first().map_or(0, |first| (0..first.len()).take_while(|&k| dirs.iter().all(|d| d.get(k) == first.get(k))).count());
    let key: Vec<Option<&str>> = dirs.iter().map(|d| d.get(common).copied()).collect();
    let mut names: Vec<&str> = Vec::new();
    for k in key.iter().flatten() {
        if !names.contains(k) {
            names.push(k);
        }
    }
    let count = |n: &str| key.iter().filter(|k| **k == Some(n)).count();
    if names.len() < 2 || names.iter().any(|n| count(n) < 3) {
        return (Vec::new(), vec![None; items.len()]);
    }
    names.sort_by_key(|n| natural_key(n));
    let of = key.iter().map(|k| k.and_then(|k| names.iter().position(|n| *n == k))).collect();
    (names.into_iter().map(str::to_string).collect(), of)
}

/// The proposal for `g` with set `set` (none: all of them merged; ignored when there are no
/// sets). `hear` listens to a file whose name says nothing (none: it could not be read).
pub fn propose(g: &Gathered, set: Option<usize>, hear: &mut dyn FnMut(&Item) -> Option<Heard>) -> Proposal {
    let (set_names, set_of) = sets(&g.items);
    let set = set.filter(|s| *s < set_names.len());
    let chosen: Vec<usize> = (0..g.items.len()).filter(|&i| set_names.is_empty() || set.is_none() || set_of.get(i).copied().flatten() == set).collect();
    // Each file's place: a row, a tom by pitch, other percussion, or the tray.
    let mut rows: Vec<Vec<(usize, i32)>> = vec![Vec::new(); ROWS.len()];
    let mut toms: Vec<(usize, i32)> = Vec::new();
    let mut perc: Vec<(&'static str, Vec<usize>)> = Vec::new();
    let mut tray: Vec<(usize, Why)> = Vec::new();
    for &i in &chosen {
        let item = &g.items[i];
        match name_kind(item) {
            Some((Kind::Row(r), _)) => rows[r].push((i, 0)),
            Some((Kind::Tom, ending)) => toms.push((i, pitch_of(&ending))),
            Some((Kind::Perc(name), _)) => match perc.iter_mut().find(|(n, _)| *n == name) {
                Some((_, v)) => v.push(i),
                None => perc.push((name, vec![i])),
            },
            Some((Kind::Loop, _)) => tray.push((i, Why::Loop)),
            None => match hear(item) {
                Some(h) if h.seconds >= LOOP_SECONDS && h.onsets >= LOOP_ONSETS => tray.push((i, Why::Loop)),
                Some(Heard { row: Some((r, true)), .. }) => rows[r].push((i, 0)),
                Some(Heard { row: Some((r, false)), .. }) => tray.push((i, Why::Guess(r))),
                _ => tray.push((i, Why::Unknown)),
            },
        }
    }
    // Toms: spread by pitch when their endings differ, else all on the mid tom.
    let spread = toms.iter().any(|t| t.1 != toms[0].1);
    for (i, p) in toms {
        let row = if !spread || p == 0 { MT } else if p < 0 { LT } else { HT };
        rows[row].push((i, p.abs()));
    }
    let natural = |i: &usize| natural_key(&g.items[*i].stem());
    let mut instruments: Vec<Proposed> = Vec::new();
    for (row, files) in rows.iter_mut().enumerate() {
        if files.is_empty() {
            continue;
        }
        files.sort_by_key(|(i, p)| (*p, natural(i)));
        let named_tom = row == MT && !spread && files.iter().all(|(i, _)| matches!(name_kind(&g.items[*i]), Some((Kind::Tom, _))));
        let name = if named_tom { "tom".to_string() } else { ROLES[row].to_string() };
        instruments.push(Proposed { name, alias: ROWS[row].into(), row, items: files.iter().map(|f| f.0).collect() });
    }
    // Other percussion: the first percussion row still free.
    for (name, mut files) in perc {
        files.sort_by_key(natural);
        match [COWBELL, TAMB, SHAKER].into_iter().find(|r| !instruments.iter().any(|x| x.row == *r)) {
            Some(row) => instruments.push(Proposed { name: name.into(), alias: name.into(), row, items: files }),
            None => tray.extend(files.into_iter().map(|i| (i, Why::NoRow))),
        }
    }
    for x in &mut instruments {
        if x.items.len() > MAX_VARIATIONS {
            tray.extend(x.items.split_off(MAX_VARIATIONS).into_iter().map(|i| (i, Why::Full)));
        }
    }
    instruments.truncate(MAX_INSTRUMENTS);
    instruments.sort_by_key(|x| x.row);
    tray.sort_by_key(|(i, _)| natural_key(&g.items[*i].path));
    Proposal { name: g.name.clone(), sets: set_names, set, instruments, tray }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::tempdir::TempDir;

    /// Items named `names` (paths in what was gathered), with no bytes.
    pub fn items(names: &[&str]) -> Gathered {
        Gathered { name: "test".into(), items: names.iter().map(|n| Item { path: (*n).into(), source: Source::Bytes(Arc::new(Vec::new())) }).collect(), ..Default::default() }
    }

    fn deaf(_: &Item) -> Option<Heard> {
        None
    }

    /// The proposal as (row, names) and the tray as (name, why).
    fn layout(g: &Gathered, p: &Proposal) -> (Vec<(usize, Vec<String>)>, Vec<(String, Why)>) {
        (
            p.instruments.iter().map(|x| (x.row, x.items.iter().map(|i| g.items[*i].stem()).collect())).collect(),
            p.tray.iter().map(|(i, w)| (g.items[*i].stem(), *w)).collect(),
        )
    }

    fn row_of(p: &Proposal, row: usize) -> Option<&Proposed> {
        p.instruments.iter().find(|x| x.row == row)
    }

    #[test]
    fn linndrum_names_with_pitch_endings() {
        let names = [
            "Cabasa", "Chh", "Chhl", "Chhs", "Clap", "Conga", "Congah", "Congahh", "Congal", "Congall", "Congalll", "Cowb", "Crash", "Kick", "Kickme", "Ohh",
            "Reallinn", "Ride", "SnareDrum", "SnareDrumh", "SnareDruml", "Sst", "Ssth", "Sstl", "Tamb", "Tom", "Tomh", "Tomhh", "Toml", "Tomll",
        ];
        let paths: Vec<String> = names.iter().map(|n| format!("Linn Linndrum/{n}.wav")).collect();
        let g = items(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let p = propose(&g, None, &mut deaf);
        let (rows, tray) = layout(&g, &p);
        let want: Vec<(usize, Vec<&str>)> = vec![
            (KICK, vec!["Kick", "Kickme"]),
            (SNARE, vec!["SnareDrum", "SnareDrumh", "SnareDruml"]),
            (RIM, vec!["Sst", "Ssth", "Sstl"]),
            (CLAP, vec!["Clap"]),
            (LT, vec!["Toml", "Tomll"]),
            (MT, vec!["Tom"]),
            (HT, vec!["Tomh", "Tomhh"]),
            (CH, vec!["Chh", "Chhl", "Chhs"]),
            (OH, vec!["Ohh"]),
            (RIDE, vec!["Ride"]),
            (CRASH, vec!["Crash"]),
            (TAMB, vec!["Tamb"]),
            (SHAKER, vec!["Cabasa"]),
            (COWBELL, vec!["Cowb"]),
        ];
        assert_eq!(rows, want.into_iter().map(|(r, v)| (r, v.into_iter().map(String::from).collect())).collect::<Vec<_>>());
        // Every row taken: the congas wait, as does the one name nobody knows.
        let mut t: Vec<(String, Why)> = tray;
        t.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(t.iter().filter(|x| x.1 == Why::NoRow).count(), 6);
        assert!(t.contains(&("Reallinn".into(), Why::Unknown)));
        assert_eq!(p.name, "test");
        assert!(p.sets.is_empty());
    }

    #[test]
    fn rhythm_ace_numbers_are_variations_and_other_percussion_takes_a_free_row() {
        let names = ["Clave", "HHcl", "HHop", "Kick1", "Kick2", "Kick3", "Perc1", "Perc2", "Perc3", "Perc4", "Perc5", "Perc6", "Perc7", "Snare1", "Snare2", "Snare3"];
        let paths: Vec<String> = names.iter().map(|n| format!("Acetone Rhythm-Ace/{n}.wav")).collect();
        let g = items(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let p = propose(&g, None, &mut deaf);
        let (rows, tray) = layout(&g, &p);
        assert!(tray.is_empty(), "{tray:?}");
        let names_of = |r: usize| rows.iter().find(|x| x.0 == r).map(|x| x.1.clone()).unwrap_or_default();
        assert_eq!(names_of(KICK), ["Kick1", "Kick2", "Kick3"]);
        assert_eq!(names_of(SNARE), ["Snare1", "Snare2", "Snare3"]);
        assert_eq!((names_of(CH), names_of(OH)), (vec!["HHcl".to_string()], vec!["HHop".to_string()]));
        assert_eq!(row_of(&p, COWBELL).map(|x| x.name.as_str()), Some("clave"), "the first free percussion row");
        assert_eq!(row_of(&p, TAMB).map(|x| (x.name.as_str(), x.items.len())), Some(("perc", 7)));
        assert_eq!(row_of(&p, TAMB).map(|x| x.alias.as_str()), Some("perc"));
    }

    /// The 909 archive's first set (machine codes) and the names of its other two.
    fn tr909() -> Vec<String> {
        let mut v = Vec::new();
        for t in ["0", "3", "7", "A"] {
            for a in ["0D0", "0D3", "AD0", "ADA", "0DA", "0A7"] {
                v.push(format!("Set1/BT{t}A{a}.WAV"));
            }
        }
        for n in 1..=4 {
            v.push(format!("Set1/CLOP{n}.WAV"));
            v.push(format!("Set1/OPCL{n}.WAV"));
        }
        for d in ["0", "2", "4", "6", "8", "A"] {
            v.push(format!("Set1/CSHD{d}.WAV"));
            v.push(format!("Set1/HHCD{d}.WAV"));
            v.push(format!("Set1/HHOD{d}.WAV"));
            v.push(format!("Set1/RIDED{d}.WAV"));
        }
        v.extend(["Set1/HANDCLP1.WAV", "Set1/HANDCLP2.WAV", "Set1/RIM127.WAV", "Set1/RIM63.WAV", "Set1/TR909SET.TXT"].map(String::from));
        for tom in ["HT", "MT", "LT"] {
            for t in ["0", "3", "7", "A"] {
                for d in ["0", "3", "7", "A"] {
                    v.push(format!("Set1/{tom}{t}D{d}.WAV"));
                }
            }
        }
        for t in ["0", "3", "7", "A"] {
            for s in ["S0", "S3", "S7", "SA"] {
                v.push(format!("Set1/ST{t}T0{s}.WAV"));
            }
        }
        for n in 1..=17 {
            v.push(format!("Set2/BDRUM{n}.WAV"));
        }
        for n in 1..=22 {
            v.push(format!("Set2/TOM{n}.WAV"));
        }
        v.extend(["Set2/CLAP1.WAV", "Set2/CRASH1.WAV", "Set2/HHCLOSE1.WAV", "Set2/HHOPEN1.WAV", "Set2/RIDE1.WAV", "Set2/RIMSHOT.WAV", "Set2/SNARE1.WAV"].map(String::from));
        for n in 1..=33 {
            v.push(format!("Set3/Bd{n:02}.wav"));
        }
        for p in ["Ch", "Clp", "Ht", "Lt", "Mt", "Oh", "Ride", "Rs", "Sn"] {
            for n in 1..=4 {
                v.push(format!("Set3/{p}{n:02}.wav"));
            }
        }
        v
    }

    #[test]
    fn tr909_machine_codes_and_its_three_sets() {
        let paths: Vec<String> = tr909().into_iter().map(|p| format!("Roland TR-909/{p}")).collect();
        let mut g = items(&paths.iter().map(String::as_str).filter(|p| is_audio(p)).collect::<Vec<_>>());
        g.skipped = 1;
        let p = propose(&g, Some(0), &mut deaf);
        assert_eq!(p.sets, ["Set1", "Set2", "Set3"]);
        let (rows, tray) = layout(&g, &p);
        let count = |r: usize| rows.iter().find(|x| x.0 == r).map_or(0, |x| x.1.len());
        assert_eq!(
            [KICK, SNARE, RIM, CLAP, LT, MT, HT, CH, OH, RIDE, CRASH].map(count),
            [24, 16, 2, 2, 16, 16, 16, 6, 6, 6, 6],
            "bass drum, snare, rim, clap, the toms, hats, ride and crash of set 1"
        );
        assert_eq!(rows.iter().find(|x| x.0 == KICK).unwrap().1[0], "BT0A0A7", "in natural order");
        assert_eq!(rows.iter().find(|x| x.0 == RIM).unwrap().1, ["RIM63", "RIM127"], "numbers by value");
        assert_eq!(tray.iter().filter(|t| t.1 == Why::Unknown).count(), 8, "the open/close hat transitions are left to the owner");
        // Set 2: plain tom numbers all go to the mid tom, named "tom".
        let p2 = propose(&g, Some(1), &mut deaf);
        let mt = row_of(&p2, MT).unwrap();
        assert_eq!((mt.name.as_str(), mt.items.len()), ("tom", 22));
        assert!(row_of(&p2, LT).is_none() && row_of(&p2, KICK).unwrap().items.len() == 17);
        assert_eq!(g.items[row_of(&p2, KICK).unwrap().items[1]].stem(), "BDRUM2", "BDRUM2 before BDRUM10");
        // Merged: 24 + 17 + 33 bass drums, 64 kept, the rest in the tray.
        let all = propose(&g, None, &mut deaf);
        assert_eq!(row_of(&all, KICK).unwrap().items.len(), MAX_VARIATIONS);
        assert_eq!(all.tray.iter().filter(|t| t.1 == Why::Full).count(), 24 + 17 + 33 - MAX_VARIATIONS);
        let p3 = propose(&g, Some(2), &mut deaf);
        assert_eq!([KICK, SNARE, RIM, CLAP, LT, MT, HT, CH, OH, RIDE].map(|r| row_of(&p3, r).map_or(0, |x| x.items.len())), [33, 4, 4, 4, 4, 4, 4, 4, 4, 4]);
    }

    #[test]
    fn numbers_only_are_listened_to_and_doubtful_ones_wait() {
        let paths: Vec<String> = (1..=6).map(|n| format!("Cheetah MD16/{n:02}.wav")).collect();
        let g = items(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let mut heard = |item: &Item| {
            let n: usize = item.stem().parse().unwrap();
            Some(match n {
                1 | 2 => Heard { seconds: 0.4, onsets: 1, row: Some((KICK, true)) },
                3 => Heard { seconds: 0.1, onsets: 1, row: Some((CH, true)) },
                4 => Heard { seconds: 0.3, onsets: 1, row: Some((SNARE, false)) },
                5 => Heard { seconds: 0.3, onsets: 1, row: None },
                _ => Heard { seconds: 8.0, onsets: 30, row: Some((KICK, true)) },
            })
        };
        let p = propose(&g, None, &mut heard);
        let (rows, tray) = layout(&g, &p);
        assert_eq!(rows, vec![(KICK, vec!["01".to_string(), "02".to_string()]), (CH, vec!["03".to_string()])]);
        assert_eq!(tray, vec![("04".into(), Why::Guess(SNARE)), ("05".into(), Why::Unknown), ("06".into(), Why::Loop)]);
        // Sidstation-like numbers and nothing heard: all in the tray, none lost.
        let p = propose(&g, None, &mut deaf);
        assert!(p.instruments.is_empty() && p.tray.len() == 6);
    }

    #[test]
    fn amen_loops_are_flagged_and_rex_files_ignored() {
        let dir = TempDir::new("tangents-import-amen");
        std::fs::create_dir_all(dir.join("amen/REX2")).unwrap();
        std::fs::create_dir_all(dir.join("amen/WAV")).unwrap();
        std::fs::create_dir_all(dir.join("amen/__MACOSX")).unwrap();
        std::fs::write(dir.join("amen/REX2/cw_amen01_175.rx2"), b"rex").unwrap();
        std::fs::write(dir.join("amen/__MACOSX/._cw.wav"), b"fork").unwrap();
        std::fs::write(dir.join("amen/.DS_Store"), b"x").unwrap();
        std::fs::write(dir.join("amen/WAV/cw_amen01_175.WAV"), super::super::tests::tone_wav(200.0, 100)).unwrap();
        std::fs::write(dir.join("amen/WAV/break_02.wav"), super::super::tests::tone_wav(200.0, 100)).unwrap();
        let g = gather(&[dir.join("amen")]);
        assert_eq!(g.name, "amen");
        assert_eq!(g.items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["amen/WAV/break_02.wav", "amen/WAV/cw_amen01_175.WAV"]);
        assert_eq!(g.skipped, 1, "the .rx2 (hidden files and resource forks are not even counted)");
        let p = propose(&g, None, &mut |_| Some(Heard { seconds: 4.2, onsets: 16, row: Some((KICK, true)) }));
        assert!(p.instruments.is_empty());
        assert!(p.tray.iter().all(|t| t.1 == Why::Loop), "{:?}", p.tray);
    }

    /// Writes a zip of `entries` (name, bytes), deflated.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            z.start_file(*name, opts).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn a_zip_is_read_safely() {
        let dir = TempDir::new("tangents-import-zip");
        let wav = super::super::tests::tone_wav(100.0, 2000);
        let zip = dir.join("Roland TR-909.zip");
        write_zip(&zip, &[
            ("Roland TR-909/Set1/BT0A0A7.WAV", &wav),
            ("Roland TR-909/Set1/TR909SET.TXT", b"text"),
            ("../../evil.wav", &wav),
            ("/abs/evil2.wav", &wav),
            ("__MACOSX/Roland TR-909/._BT0A0A7.WAV", b"fork"),
            ("Roland TR-909/kick.Wav", &wav),
        ]);
        let g = gather(std::slice::from_ref(&zip));
        assert_eq!(g.name, "Roland TR-909");
        let paths: Vec<&str> = g.items.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, ["Roland TR-909/Set1/BT0A0A7.WAV", "Roland TR-909/kick.Wav"], "only audio, by any case, with safe paths");
        assert!(g.notes.iter().any(|n| n.contains("unsafe")), "{:?}", g.notes);
        assert!(matches!(&g.items[0].source, Source::Bytes(b) if b.len() == wav.len()));
        // Nothing was written beside the zip (or above it).
        let beside: Vec<_> = std::fs::read_dir(&*dir).unwrap().collect();
        assert_eq!(beside.len(), 1);
        assert!(!dir.parent().unwrap().join("evil.wav").exists());
        // A bomb: a big run of zeros inflates far beyond its stored size.
        let bomb = dir.join("bomb.zip");
        write_zip(&bomb, &[("big.wav", &vec![0u8; 8 << 20]), ("small.wav", &wav)]);
        let g = gather(&[bomb]);
        assert_eq!(g.items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["small.wav"]);
        assert!(g.notes.iter().any(|n| n.contains("inflates")), "{:?}", g.notes);
        // Not a zip at all.
        let fake = dir.join("fake.zip");
        std::fs::write(&fake, b"PK nonsense").unwrap();
        let g = gather(&[fake]);
        assert!(g.items.is_empty() && g.notes.iter().any(|n| n.contains("not a zip")));
    }

    #[test]
    fn oversized_files_are_refused_with_a_reason() {
        let dir = TempDir::new("tangents-import-big");
        let f = std::fs::File::create(dir.join("huge kick.wav")).unwrap();
        f.set_len(MAX_SAMPLE_BYTES + 1).unwrap();
        let g = gather(&[dir.to_path_buf()]);
        assert!(g.items.is_empty());
        assert!(g.notes.iter().any(|n| n.contains("MB at most")), "{:?}", g.notes);
    }

    #[test]
    fn words_and_natural_order() {
        let w = |s: &str| words(s).into_iter().map(|(w, _)| w).collect::<Vec<_>>();
        assert_eq!(w("SnareDrumh"), ["snare", "drumh"]);
        assert_eq!(w("BT0A0A7"), ["bt", "0", "a", "0", "a", "7"]);
        assert_eq!(w("HHcl"), ["hhcl"]);
        assert_eq!(w("909 kick_hard-03"), ["909", "kick", "hard", "03"]);
        let kind = |s: &str| name_kind(&items(&[s]).items[0]).map(|k| k.0);
        assert_eq!(kind("Snapper.wav"), None, "a long ending is not a drum name's");
        assert_eq!(kind("TR808 BD 01.wav"), Some(Kind::Row(KICK)));
        assert_eq!(kind("STAT0S0.WAV"), Some(Kind::Row(SNARE)), "a machine code");
        assert_eq!(kind("HHOD4.WAV"), Some(Kind::Row(OH)));
        assert_eq!(kind("Kicks/01.wav"), Some(Kind::Row(KICK)), "its folder's name");
        assert_eq!(kind("Tomll.wav"), Some(Kind::Tom));
        let mut v = vec!["Bd10", "Bd2", "bd1", "Bd"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, ["Bd", "bd1", "Bd2", "Bd10"]);
    }

    /// What the importer makes of real archives (read in place, never extracted): run by hand,
    /// `TANGENTS_KIT_ZIPS="a.zip;b.zip" cargo test -- --ignored what_real_archives_become --nocapture`.
    #[test]
    #[ignore = "reads archives named in TANGENTS_KIT_ZIPS"]
    fn what_real_archives_become() {
        let Ok(list) = std::env::var("TANGENTS_KIT_ZIPS") else { return };
        for zip in list.split(';').filter(|s| !s.is_empty()) {
            let g = gather(&[std::path::PathBuf::from(zip)]);
            let t0 = std::time::Instant::now();
            let p = propose(&g, Some(0), &mut |item| {
                let b = item.source.read().ok()?;
                crate::kits::decode(item.name(), &b).ok().map(|d| listen(&d))
            });
            println!("## {} : {} audio, {} skipped, notes {:?}, sets {:?} ({} ms)", g.name, g.items.len(), g.skipped, g.notes, p.sets, t0.elapsed().as_millis());
            for x in &p.instruments {
                let first: Vec<&str> = x.items.iter().take(3).map(|k| g.items[*k].name()).collect();
                println!("  {:>2} {:<12} {:<14} {:>3}  e.g. {:?}", x.row, crate::kits::ROLES[x.row], x.name, x.items.len(), first);
            }
            let mut why: Vec<(String, usize)> = Vec::new();
            for (_, w) in &p.tray {
                let t = w.text();
                match why.iter_mut().find(|(k, _)| *k == t) {
                    Some(e) => e.1 += 1,
                    None => why.push((t, 1)),
                }
            }
            println!("  tray: {why:?}");
        }
    }
}
