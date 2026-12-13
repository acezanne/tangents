//! tg-piano's samples in the app: the bundled upright (Upright Piano KW, FreePats, CC0), read
//! once per process and published for every tg-piano (see `soundcraft_dsp::plugins::piano`).
//!
//! **Where.** `../Resources/samples/piano` beside the executable (in the bundle), else the
//! repository's copy (`assets/samples/piano`, running from a checkout): `piano.json` (the zone
//! map: each file's layer, key range and root key; the velocity split; the bank's gain), the MP3
//! files it names, the bank's `LICENSE.txt` and `readme.txt`.
//!
//! **Loading** (off the audio thread, once: [`ensure`]): the files decoded with the engine's
//! decoder at their own rate (the piano repitches from it), a few threads at a time. Missing or
//! unreadable, tg-piano is still listed and plays silence; its panel says where the samples go
//! ([`status`]).

use serde::Deserialize;
use soundcraft_dsp::plugins::piano::bank::{self, PianoBank, Zone};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The bundled folder (in the bundle's resources, and in the repository).
const APP_DIR: [&str; 2] = ["samples", "piano"];
/// The zone map's file.
pub const MAP: &str = "piano.json";
/// Settings → about.
pub const CREDIT: &str = "tg-piano's upright: upright piano kw, freepats project, cc0";
/// Where the samples go, as the panel says it when they are missing.
pub const WHERE: &str = "tg-piano's samples are missing: they go in samples/piano in the app's resources folder";

#[derive(Deserialize)]
struct Map {
    split: u8,
    #[serde(rename = "gainDb", default)]
    gain_db: f32,
    zones: Vec<MapZone>,
}

#[derive(Deserialize)]
struct MapZone {
    file: String,
    layer: String,
    lo: u8,
    hi: u8,
    key: u8,
}

/// Where the samples stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NotYet,
    Loading,
    Ready,
    /// Missing or unreadable: why.
    Missing(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::NotYet);

/// Where the samples stand now.
pub fn status() -> Status {
    STATUS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set(s: Status) {
    *STATUS.lock().unwrap_or_else(PoisonError::into_inner) = s;
}

/// The bundled folder: `../Resources/samples/piano` beside the executable (in the bundle), else
/// the repository's copy (running from a checkout).
pub fn app_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join(APP_DIR[0]).join(APP_DIR[1])));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(APP_DIR[0]).join(APP_DIR[1]));
    [bundled, checkout].into_iter().flatten().find(|d| d.join(MAP).is_file())
}

/// Reads the bank in `dir` (its map and every file it names).
pub fn load(dir: &Path) -> Result<PianoBank, String> {
    let text = std::fs::read_to_string(dir.join(MAP)).map_err(|e| format!("{MAP}: {e}"))?;
    let map: Map = serde_json::from_str(&text).map_err(|e| format!("{MAP}: {e}"))?;
    let read = |z: &MapZone| -> Result<Zone, String> {
        let path = dir.join(&z.file);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", z.file))?;
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        let (_, buf) = craft_audio::decode(&bytes, ext.as_deref()).map_err(|e| format!("{}: {e}", z.file))?;
        let data = buf.channels.into_iter().next().ok_or_else(|| format!("{}: no audio", z.file))?;
        Ok(Zone { hard: z.layer.eq_ignore_ascii_case("h"), lo: z.lo, hi: z.hi, key: z.key, rate: buf.sample_rate as f32, data })
    };
    // A few threads, each a share of the files.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 6));
    let per = map.zones.len().div_ceil(threads).max(1);
    let results: Vec<Result<Zone, String>> = std::thread::scope(|s| {
        let work: Vec<_> = map.zones.chunks(per).map(|chunk| s.spawn(move || chunk.iter().map(read).collect::<Vec<_>>())).collect();
        work.into_iter().flat_map(|h| h.join().unwrap_or_else(|_| vec![Err("a decoding thread failed".into())])).collect()
    });
    let zones = results.into_iter().collect::<Result<Vec<_>, _>>()?;
    PianoBank::new(zones, map.split, map.gain_db).ok_or_else(|| "no samples in the bank".into())
}

/// Reads the bundled bank and publishes it.
fn load_and_publish() {
    let r = app_dir().ok_or_else(|| WHERE.to_string()).and_then(|d| load(&d));
    match r {
        Ok(b) => {
            bank::publish(Some(Arc::new(b)));
            set(Status::Ready);
        }
        Err(e) => {
            crate::applog::line(&format!("tg-piano: {e}"));
            set(Status::Missing(e));
        }
    }
}

/// Loads and publishes the bundled bank once per process: now when `sync` (or when it is
/// already loading elsewhere, waits for it), else on a thread of its own.
pub fn ensure(sync: bool) {
    {
        let mut s = STATUS.lock().unwrap_or_else(PoisonError::into_inner);
        match *s {
            Status::NotYet => *s = Status::Loading,
            Status::Loading if sync => {
                drop(s);
                while status() == Status::Loading {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                return;
            }
            _ => return,
        }
    }
    if sync {
        load_and_publish();
    } else {
        std::thread::spawn(load_and_publish);
    }
}

#[cfg(test)]
mod tests;
