//! Custom drum kits: the user's own sample sets for the built-in drum sampler, beside its
//! stock tg- kits.
//!
//! **Model.** A [`Kit`] is a name and up to fourteen instruments. Each instrument has a display
//! name, a short pattern name (`alias`, what a code pattern calls it), the drum row it plays on
//! (its `row`: kick, snare, rim, clap, the three toms, closed and open hat, ride, crash and three
//! percussion rows, as the stock kits have them), and its samples, in order: its variations,
//! the first the default. A hit plays the variation it names (no velocity layers, no round
//! robin). The row is the instrument's role: variance, extract-to-drums, row mutes and MIDI out
//! go by rows, so they work with a custom kit as with a stock one. Fourteen rows is the cap: the
//! sampler has fourteen pads (each with its level, tune, decay and pan), on the General MIDI
//! notes MIDI out sends.
//!
//! **Storage.** Kits are the user's, across projects: `<data>/kits/<id>/kit.json` and COPIES of
//! the samples in `<data>/kits/<id>/samples/`, so a kit survives its source files moving. A
//! project names its kit in the tangents file (id and name, [`KitRef`]); the session's sampler
//! holds the kit's `number` (its `custom` parameter). Editing a kit changes it for every project
//! that uses it. A kit missing when a project opens leaves the track as it is: it plays silence
//! and says so, and the reference stays.
//!
//! **Caps.** Accepted: anything the engine's decoder reads (WAV of any bit depth and rate,
//! mono or stereo, AIFF, FLAC, MP3, OGG), each file at most [`MAX_SAMPLE_BYTES`] and
//! [`MAX_SAMPLE_SECONDS`] long, a kit at most [`MAX_KIT_BYTES`] in all, [`MAX_VARIATIONS`] per
//! instrument.
//!
//! **Playing.** [`publish`] decodes a kit's samples (off the audio thread) and hands them to the
//! sampler under the kit's number (`soundcraft_dsp::plugins::drum_sampler`).

pub mod import;

use crate::model::drums::ROWS;
use serde::{Deserialize, Serialize};
use soundcraft_dsp::plugins::drum_sampler::{CustomKit, PREVIEW_KIT, publish_custom_kit};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const KITS_DIR: &str = "kits";
pub const KIT_FILE: &str = "kit.json";
pub const SAMPLES_DIR: &str = "samples";
const VERSION: u32 = 1;

/// Instruments in a kit: one per row.
pub const MAX_INSTRUMENTS: usize = ROWS.len();
/// Variations per instrument (what a hit can name: see `soundcraft_mix::variation_of`).
pub const MAX_VARIATIONS: usize = soundcraft_mix::MAX_VARIATIONS as usize;
/// The largest sample file, and the longest sample.
pub const MAX_SAMPLE_BYTES: u64 = 32 << 20;
pub const MAX_SAMPLE_SECONDS: f64 = 20.0;
/// The most a kit's samples take on disk.
pub const MAX_KIT_BYTES: u64 = 256 << 20;

/// What each row plays, as the editor's role chooser names it.
pub const ROLES: [&str; 14] =
    ["kick", "snare", "rim", "clap", "low tom", "mid tom", "high tom", "closed hat", "open hat", "ride", "crash", "tambourine", "shaker", "cowbell"];

/// A project's reference to a custom kit (in a drum track's settings in the tangents file).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitRef {
    pub id: String,
    pub name: String,
}

/// One instrument of a kit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instrument {
    pub name: String,
    /// Its name in code patterns (`bd`, `conga`); empty: none but its row's.
    #[serde(default)]
    pub alias: String,
    /// The row it plays on (its role; see [`ROLES`]).
    pub row: usize,
    /// Its samples (file names in the kit's `samples` folder), the variations, in order.
    #[serde(default)]
    pub samples: Vec<String>,
}

/// A custom kit (its `kit.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kit {
    #[serde(default)]
    pub version: u32,
    pub id: String,
    /// The number the sampler knows it by (unique among the user's kits).
    pub number: u32,
    pub name: String,
    #[serde(default)]
    pub instruments: Vec<Instrument>,
}

/// A sample's name: its file name without the extension.
pub fn stem(file: &str) -> String {
    Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file).to_string()
}

/// A name as a code pattern takes it: lowercase letters, digits and `_`, from a letter.
pub fn pattern_name(name: &str) -> String {
    let s: String = name.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    s.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).to_string()
}

impl Kit {
    /// A new kit: the stock kits' fourteen instruments, no samples yet.
    pub fn new(id: String, number: u32, name: &str) -> Kit {
        let instruments = (0..ROWS.len()).map(|row| Instrument { name: ROLES[row].into(), alias: ROWS[row].into(), row, samples: Vec::new() }).collect();
        Kit { version: VERSION, id, number, name: name.to_string(), instruments }
    }

    /// The instrument on `row`, if the kit has one.
    pub fn on_row(&self, row: usize) -> Option<&Instrument> {
        self.instruments.iter().find(|i| i.row == row)
    }

    /// How many variations `row` has.
    pub fn variations(&self, row: usize) -> usize {
        self.on_row(row).map_or(0, |i| i.samples.len())
    }

    /// The names of `row`'s variations (file stems).
    pub fn variation_names(&self, row: usize) -> Vec<String> {
        self.on_row(row).map(|i| i.samples.iter().map(|s| stem(s)).collect()).unwrap_or_default()
    }

    /// Every name a code pattern may use for a row of this kit: each instrument's alias and
    /// name (as [`pattern_name`] makes them), then the rows' own (`bd`, `sd`…).
    pub fn pattern_names(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for i in &self.instruments {
            for n in [pattern_name(&i.alias), pattern_name(&i.name)] {
                if !n.is_empty() && !out.iter().any(|(m, _)| *m == n) {
                    out.push((n, i.row));
                }
            }
        }
        out
    }

    /// Keeps the kit sound: rows in range and each used once (a later duplicate goes to a free
    /// row, or is dropped when there is none), at most [`MAX_VARIATIONS`] samples each, names
    /// not empty.
    pub fn tidy(&mut self) {
        let mut used = [false; ROWS.len()];
        let mut out = Vec::new();
        for mut i in std::mem::take(&mut self.instruments) {
            let row = if i.row < ROWS.len() && !used[i.row] { Some(i.row) } else { used.iter().position(|u| !u) };
            let Some(row) = row else { continue };
            used[row] = true;
            i.row = row;
            i.samples.truncate(MAX_VARIATIONS);
            if i.name.trim().is_empty() {
                i.name = ROLES[row].into();
            }
            out.push(i);
        }
        out.sort_by_key(|i| i.row);
        self.instruments = out;
        if self.name.trim().is_empty() {
            self.name = "untitled kit".into();
        }
    }
}

/// The user's kits folder.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

fn io_err(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}

/// Whether `id` is a kit id (a folder name of ours: letters and digits).
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Store {
    /// The kits folder in tangents' data folder `data`.
    pub fn new(data: &Path) -> Store {
        Store { root: data.join(KITS_DIR) }
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// Every readable kit, by name.
    pub fn list(&self) -> Vec<Kit> {
        let Ok(entries) = std::fs::read_dir(&self.root) else { return Vec::new() };
        let mut out: Vec<Kit> = entries.filter_map(Result::ok).filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|id| is_id(id)).filter_map(|id| self.load(&id).ok()).collect();
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        out
    }

    pub fn load(&self, id: &str) -> Result<Kit, String> {
        if !is_id(id) {
            return Err(format!("not a kit id: {id}"));
        }
        let path = self.dir(id).join(KIT_FILE);
        let text = std::fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
        let mut kit: Kit = serde_json::from_str(&text).map_err(|e| io_err(&path, e))?;
        if kit.id != id {
            return Err(io_err(&path, "names another kit"));
        }
        kit.tidy();
        // Samples named outside the kit's folder are not the kit's.
        for i in &mut kit.instruments {
            i.samples.retain(|s| is_file_name(s));
        }
        Ok(kit)
    }

    /// A number no other kit has: drawn at random below the sampler's limit, so a deleted
    /// kit's number (still in some project's sampler) is not handed to the next kit.
    pub fn free_number(&self) -> u32 {
        let used: Vec<u32> = self.list().iter().map(|k| k.number).collect();
        let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) ^ std::process::id() as u64;
        loop {
            // xorshift
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let n = (x % u64::from(soundcraft_dsp::plugins::drum_sampler::MAX_CUSTOM_KIT - 1)) as u32 + 1;
            if !used.contains(&n) {
                return n;
            }
        }
    }

    /// A fresh kit id.
    pub fn new_id() -> String {
        crate::model::project::new_id()
    }

    /// Writes `kit` with its samples, `sources[i][j]` the bytes of instrument `i`'s variation
    /// `j` (as named in `kit`). Built in a folder beside it and swapped in whole, so a failure
    /// leaves the kit as it was. Refuses kits over the caps.
    pub fn save(&self, kit: &Kit, sources: &[Vec<Source>]) -> Result<(), String> {
        if !is_id(&kit.id) {
            return Err(format!("not a kit id: {}", kit.id));
        }
        let total: u64 = sources.iter().flatten().map(Source::len).sum();
        if total > MAX_KIT_BYTES {
            return Err(format!("the kit's samples take {} MB: {} MB at most", total >> 20, MAX_KIT_BYTES >> 20));
        }
        std::fs::create_dir_all(&self.root).map_err(|e| io_err(&self.root, e))?;
        let dir = self.dir(&kit.id);
        let fresh = self.root.join(format!(".{}.new", kit.id));
        let old = self.root.join(format!(".{}.old", kit.id));
        let _ = std::fs::remove_dir_all(&fresh);
        let samples = fresh.join(SAMPLES_DIR);
        std::fs::create_dir_all(&samples).map_err(|e| io_err(&samples, e))?;
        let written = (|| {
            for (inst, vars) in kit.instruments.iter().zip(sources) {
                for (name, src) in inst.samples.iter().zip(vars) {
                    if !is_file_name(name) {
                        return Err(format!("not a sample name: {name}"));
                    }
                    let to = samples.join(name);
                    match src {
                        Source::Bytes(b) => std::fs::write(&to, &b[..]).map_err(|e| io_err(&to, e))?,
                        Source::File(from) => std::fs::copy(from, &to).map(drop).map_err(|e| io_err(from, e))?,
                    }
                }
            }
            let text = serde_json::to_string_pretty(kit).map_err(|e| e.to_string())?;
            let path = fresh.join(KIT_FILE);
            std::fs::write(&path, text).map_err(|e| io_err(&path, e))
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_dir_all(&fresh);
            return Err(e);
        }
        let _ = std::fs::remove_dir_all(&old);
        if dir.exists() {
            std::fs::rename(&dir, &old).map_err(|e| io_err(&dir, e))?;
        }
        std::fs::rename(&fresh, &dir).map_err(|e| io_err(&dir, e))?;
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    }

    /// Adds `source` (it came as `file`) to stored kit `id` as the last variation on `row` (so
    /// the numbers of those there stay), and writes the kit. Refused, the kit as it was: a full
    /// row, or a sound the row has already.
    pub fn add_sample(&self, id: &str, row: usize, file: &str, source: &Source) -> Result<Kit, String> {
        let role = ROLES.get(row).ok_or("no such drum")?;
        let mut kit = self.load(id)?;
        let bytes = source.read()?;
        decode(file, &bytes)?;
        let stored = |s: &str| self.sample_path(id, s).map(Source::File).ok_or_else(|| format!("{s}: not a sample name"));
        let there = kit.on_row(row).map(|i| i.samples.clone()).unwrap_or_default();
        if there.len() >= MAX_VARIATIONS {
            return Err(format!("{MAX_VARIATIONS} sounds at most for one drum"));
        }
        for s in &there {
            let s = stored(s)?;
            if s.len() == bytes.len() as u64 && s.read().is_ok_and(|b| b == bytes) {
                return Err(format!("its {role} has this sound already"));
            }
        }
        let taken: Vec<String> = kit.instruments.iter().flat_map(|i| i.samples.iter().cloned()).collect();
        let name = sample_file_name(file, &taken);
        match kit.instruments.iter_mut().find(|i| i.row == row) {
            Some(i) => i.samples.push(name.clone()),
            None => kit.instruments.push(Instrument { name: (*role).into(), alias: ROWS[row].into(), row, samples: vec![name.clone()] }),
        }
        kit.tidy();
        let of = |s: &String| if *s == name { Ok(Source::Bytes(Arc::clone(&bytes))) } else { stored(s) };
        let sources = kit.instruments.iter().map(|i| i.samples.iter().map(of).collect()).collect::<Result<Vec<Vec<Source>>, String>>()?;
        self.save(&kit, &sources)?;
        Ok(kit)
    }

    /// Deletes kit `id` (projects using it then say it is missing).
    pub fn delete(&self, id: &str) -> Result<(), String> {
        if !is_id(id) {
            return Err(format!("not a kit id: {id}"));
        }
        let dir = self.dir(id);
        std::fs::remove_dir_all(&dir).map_err(|e| io_err(&dir, e))
    }

    /// The path of a stored sample of kit `id`.
    pub fn sample_path(&self, id: &str, file: &str) -> Option<PathBuf> {
        (is_id(id) && is_file_name(file)).then(|| self.dir(id).join(SAMPLES_DIR).join(file))
    }
}

/// Where a sample's bytes come from when a kit is saved.
#[derive(Clone, Debug)]
pub enum Source {
    /// Read already (from a zip, or checked).
    Bytes(Arc<Vec<u8>>),
    /// A file to copy (one stored in a kit already, or the user's).
    File(PathBuf),
}

impl Source {
    pub fn len(&self) -> u64 {
        match self {
            Source::Bytes(b) => b.len() as u64,
            Source::File(p) => std::fs::metadata(p).map_or(0, |m| m.len()),
        }
    }

    pub fn read(&self) -> Result<Arc<Vec<u8>>, String> {
        match self {
            Source::Bytes(b) => Ok(Arc::clone(b)),
            Source::File(p) => {
                let len = std::fs::metadata(p).map_err(|e| io_err(p, e))?.len();
                if len > MAX_SAMPLE_BYTES {
                    return Err(format!("{}: {} MB, {} MB at most for a drum sound", p.display(), len >> 20, MAX_SAMPLE_BYTES >> 20));
                }
                std::fs::read(p).map(Arc::new).map_err(|e| io_err(p, e))
            }
        }
    }
}

/// The kits read so far in this process, by id: what a track's code pattern compiles against
/// (its instruments' names and variation counts) without a store at hand.
static BOOK: std::sync::Mutex<Vec<Kit>> = std::sync::Mutex::new(Vec::new());

/// Remembers `kit` (replacing what was known of it).
pub fn remember(kit: &Kit) {
    let mut b = BOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    b.retain(|k| k.id != kit.id);
    b.push(kit.clone());
}

/// Forgets kit `id` (deleted).
pub fn forget(id: &str) {
    BOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|k| k.id != id);
}

/// Kit `id`, if it was read in this process.
pub fn known(id: &str) -> Option<Kit> {
    BOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|k| k.id == id).cloned()
}

/// A plain file name (no folders, no `..`, not hidden).
pub fn is_file_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':', '\0']) && name.len() <= 128
}

/// A file name for a sample in a kit, from `original` (its folder and odd characters gone),
/// not one of `taken`.
pub fn sample_file_name(original: &str, taken: &[String]) -> String {
    let base = original.rsplit(['/', '\\']).next().unwrap_or(original);
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()) => (s, e.to_ascii_lowercase()),
        _ => (base, "wav".to_string()),
    };
    let clean: String = stem.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '(' | ')') { c } else { '_' }).collect();
    let clean = clean.trim().chars().take(80).collect::<String>();
    let clean = if clean.chars().any(char::is_alphanumeric) { clean } else { "sample".to_string() };
    let mut name = format!("{clean}.{ext}");
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
        name = format!("{clean} {n}.{ext}");
        n += 1;
    }
    name
}

/// A decoded sample: mono (channels averaged) at its own rate.
#[derive(Clone, Debug)]
pub struct Decoded {
    pub rate: u32,
    pub data: Vec<f32>,
}

impl Decoded {
    pub fn seconds(&self) -> f64 {
        self.data.len() as f64 / f64::from(self.rate.max(1))
    }
}

/// Decodes a sample file's bytes (`name` for its format), within the caps.
pub fn decode(name: &str, bytes: &[u8]) -> Result<Decoded, String> {
    if bytes.len() as u64 > MAX_SAMPLE_BYTES {
        return Err(format!("{name}: {} MB, {} MB at most for a drum sound", bytes.len() >> 20, MAX_SAMPLE_BYTES >> 20));
    }
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let (_, buf) = craft_audio::decode(bytes, ext.as_deref()).map_err(|e| format!("{name}: not audio we can read ({e})"))?;
    let (frames, channels) = (buf.frames(), buf.channels.len());
    if frames == 0 || channels == 0 || buf.sample_rate == 0 {
        return Err(format!("{name}: no audio"));
    }
    let seconds = frames as f64 / f64::from(buf.sample_rate);
    if seconds > MAX_SAMPLE_SECONDS {
        return Err(format!("{name}: {seconds:.0} s long, {MAX_SAMPLE_SECONDS:.0} s at most for a drum sound"));
    }
    let scale = 1.0 / channels as f32;
    let data = (0..frames).map(|f| buf.channels.iter().map(|c| c.get(f).copied().unwrap_or(0.0)).sum::<f32>() * scale).map(|x| if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 }).collect();
    Ok(Decoded { rate: buf.sample_rate, data })
}

/// The sampler's kit from a stored kit: each row's variations decoded. Samples that cannot be
/// read are left out (and named in the second part).
pub fn load_sounds(store: &Store, kit: &Kit) -> (CustomKit, Vec<String>) {
    let mut pads: Vec<Vec<(f32, Vec<f32>)>> = vec![Vec::new(); ROWS.len()];
    let mut bad = Vec::new();
    for i in &kit.instruments {
        let Some(pad) = pads.get_mut(i.row) else { continue };
        for s in &i.samples {
            let r = store.sample_path(&kit.id, s).ok_or_else(|| format!("{s}: not a sample name")).and_then(|p| Source::File(p).read()).and_then(|b| decode(s, &b));
            match r {
                Ok(d) => pad.push((d.rate as f32, d.data)),
                Err(e) => {
                    bad.push(e);
                    // Keeps the later variations' numbers: a silent stand-in.
                    pad.push((48_000.0, vec![0.0]));
                }
            }
        }
    }
    (CustomKit::new(pads), bad)
}

/// Decodes kit `kit` and hands it to every drum sampler under its number. Off the audio thread;
/// returns the samples that could not be read.
pub fn publish(store: &Store, kit: &Kit) -> Vec<String> {
    let (sounds, bad) = load_sounds(store, kit);
    publish_custom_kit(kit.number, Some(Arc::new(sounds)));
    bad
}

/// Withdraws kit `number` (its tracks fall silent).
pub fn withdraw(number: u32) {
    publish_custom_kit(number, None);
}

/// Makes `d` the sound every drum sampler's next previewed note plays (see the sampler's
/// `PREVIEW_KIT`).
pub fn publish_preview(d: &Decoded) {
    let pads = vec![vec![(d.rate as f32, d.data.clone())]; ROWS.len()];
    publish_custom_kit(PREVIEW_KIT, Some(Arc::new(CustomKit::new(pads))));
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::tempdir::TempDir;

    /// A short WAV (16-bit mono) of a decaying tone at `hz`.
    pub fn tone_wav(hz: f32, frames: usize) -> Vec<u8> {
        let rate = 48_000u32;
        let data: Vec<i16> = (0..frames)
            .map(|i| {
                let t = i as f32 / rate as f32;
                ((t * hz * std::f32::consts::TAU).sin() * (1.0 - i as f32 / frames as f32) * 20_000.0) as i16
            })
            .collect();
        let mut b = Vec::new();
        let len = (data.len() * 2) as u32;
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&len.to_le_bytes());
        for s in data {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b
    }

    /// A kit "test" with a kick of three variations (tones 60, 90, 120 Hz) and a snare of one.
    pub fn sample_kit(store: &Store) -> Kit {
        let mut kit = Kit::new(Store::new_id(), store.free_number(), "test");
        kit.instruments[0].samples = vec!["k1.wav".into(), "k2.wav".into(), "k3.wav".into()];
        kit.instruments[1].samples = vec!["snare.wav".into()];
        kit.instruments[1].name = "fat snare".into();
        kit.instruments[1].alias = "fat".into();
        let sources = vec![
            [60.0, 90.0, 120.0].iter().map(|hz| Source::Bytes(Arc::new(tone_wav(*hz, 4800)))).collect(),
            vec![Source::Bytes(Arc::new(tone_wav(400.0, 2400)))],
        ];
        store.save(&kit, &sources).unwrap();
        kit
    }

    #[test]
    fn a_kit_is_saved_with_copies_of_its_samples_and_reads_back() {
        let dir = TempDir::new("tangents-kits");
        let store = Store::new(&dir);
        let kit = sample_kit(&store);
        assert_eq!(store.list(), vec![store.load(&kit.id).unwrap()]);
        let back = store.load(&kit.id).unwrap();
        assert_eq!(back, kit);
        assert_eq!(back.variation_names(0), ["k1", "k2", "k3"]);
        assert_eq!((back.variations(0), back.variations(1), back.variations(7)), (3, 1, 0));
        assert!(store.sample_path(&kit.id, "k2.wav").unwrap().is_file(), "a copy in the kit's folder");
        // Saving again (an edit) swaps the folder whole; nothing is left beside it.
        let mut edit = back.clone();
        edit.instruments[0].samples.truncate(1);
        store.save(&edit, &[vec![Source::File(store.sample_path(&kit.id, "k1.wav").unwrap())], vec![Source::File(store.sample_path(&kit.id, "snare.wav").unwrap())]]).unwrap();
        assert_eq!(store.load(&kit.id).unwrap().variations(0), 1);
        let names: Vec<String> = std::fs::read_dir(dir.join(KITS_DIR)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, std::slice::from_ref(&kit.id));
        assert!(!store.sample_path(&kit.id, "k2.wav").unwrap().exists(), "the dropped sample is gone");
        // A second kit gets its own number.
        assert_ne!(store.free_number(), kit.number);
        store.delete(&kit.id).unwrap();
        assert!(store.list().is_empty() && store.load(&kit.id).is_err());
    }

    #[test]
    fn a_kit_over_the_caps_or_naming_odd_files_is_refused() {
        let dir = TempDir::new("tangents-kits-caps");
        let store = Store::new(&dir);
        let mut kit = Kit::new(Store::new_id(), 1, "x");
        kit.instruments[0].samples = vec!["../escape.wav".into()];
        assert!(store.save(&kit, &[vec![Source::Bytes(Arc::new(tone_wav(60.0, 100)))]]).is_err());
        assert!(!dir.join("escape.wav").exists() && !dir.join(KITS_DIR).join("escape.wav").exists());
        assert!(store.load("../x").is_err() && store.delete("..").is_err());
        // Long and oversized sounds.
        let long = tone_wav(60.0, 48_000 * 21);
        assert!(decode("long.wav", &long).unwrap_err().contains("20 s at most"));
        assert!(decode("junk.wav", b"not audio").is_err());
        assert!(decode("big.wav", &vec![0u8; (MAX_SAMPLE_BYTES + 1) as usize]).unwrap_err().contains("MB at most"));
    }

    #[test]
    fn names_and_rows_stay_sound() {
        let mut kit = Kit::new("a".into(), 1, "");
        assert_eq!(kit.instruments.len(), 14, "a new kit has the stock kits' instruments");
        assert_eq!((kit.instruments[0].name.as_str(), kit.instruments[0].alias.as_str()), ("kick", "bd"));
        kit.instruments[2].row = 0;
        kit.instruments[3].name = " ".into();
        kit.instruments.push(Instrument { name: "conga".into(), alias: "cga".into(), row: 99, samples: Vec::new() });
        kit.tidy();
        assert_eq!(kit.instruments.len(), 14, "fourteen rows: the fifteenth has none free");
        let rows: Vec<usize> = kit.instruments.iter().map(|i| i.row).collect();
        assert_eq!(rows, (0..14).collect::<Vec<_>>(), "each row once");
        assert_eq!(kit.on_row(3).unwrap().name, "clap", "an empty name is its role's");
        assert_eq!(kit.name, "untitled kit");
        let names = kit.pattern_names();
        assert!(names.contains(&("bd".into(), 0)) && names.contains(&("kick".into(), 0)) && names.contains(&("closedhat".into(), 7)));
        assert_eq!(pattern_name("Hi Conga 2!"), "hiconga2");
        assert_eq!(sample_file_name("a/b/Kick.WAV", &[]), "Kick.wav");
        assert_eq!(sample_file_name("Kick.wav", &["kick.wav".into()]), "Kick 2.wav");
        assert_eq!(sample_file_name("../..", &[]), "sample.wav");
        assert!(is_file_name(&sample_file_name("..\\x:y.wav", &[])));
    }
}
