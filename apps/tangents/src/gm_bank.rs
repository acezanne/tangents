//! tg-mid's bank in the app: the bundled General MIDI SoundFont (GeneralUser GS by S. Christian
//! Collins), read once per process and published for every tg-mid (see
//! `soundcraft_dsp::plugins::mid`).
//!
//! **Where.** `../Resources/samples/gm` beside the executable (in the bundle), else the
//! repository's copy (`assets/samples/gm`, running from a checkout): [`FILE`] and the bank's
//! `LICENSE.txt`, both as their author ships them.
//!
//! **Loading** (off the audio thread, once: [`ensure`]): the file read and parsed (rustysynth's
//! SoundFont reader), its sounds flattened into regions. Missing or unreadable, tg-mid is still
//! listed and plays silence; its panel says where the bank goes ([`status`]).

use soundcraft_dsp::plugins::mid::bank::{self, GmBank};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The bundled folder (in the bundle's resources, and in the repository).
const APP_DIR: [&str; 2] = ["samples", "gm"];
/// The bank's file.
pub const FILE: &str = "GeneralUser-GS.sf2";
/// Settings → about.
pub const CREDIT: &str = "tg-mid's sounds: generaluser gs by s. christian collins, generaluser gs licence v2.0";
/// Settings → about: the SoundFont reader.
pub const READER_CREDIT: &str = "tg-mid reads soundfonts with rustysynth by nobuaki tanaka, mit licence";
/// Where the bank goes, as the panel says it when it is missing.
pub const WHERE: &str = "tg-mid's sounds are missing: they go in samples/gm in the app's resources folder";

/// Where the bank stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NotYet,
    Loading,
    Ready,
    /// Missing or unreadable: why.
    Missing(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::NotYet);

/// Where the bank stands now.
pub fn status() -> Status {
    STATUS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set(s: Status) {
    *STATUS.lock().unwrap_or_else(PoisonError::into_inner) = s;
}

/// The bundled folder: `../Resources/samples/gm` beside the executable (in the bundle), else the
/// repository's copy (running from a checkout).
pub fn app_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join(APP_DIR[0]).join(APP_DIR[1])));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(APP_DIR[0]).join(APP_DIR[1]));
    [bundled, checkout].into_iter().flatten().find(|d| d.join(FILE).is_file())
}

/// Reads the bank in `dir`.
pub fn load(dir: &Path) -> Result<GmBank, String> {
    let bytes = std::fs::read(dir.join(FILE)).map_err(|e| format!("{FILE}: {e}"))?;
    GmBank::read(&bytes).map_err(|e| format!("{FILE}: {e}"))
}

/// Reads the bundled bank and publishes it.
fn load_and_publish() {
    let t = std::time::Instant::now();
    let r = app_dir().ok_or_else(|| WHERE.to_string()).and_then(|d| load(&d));
    match r {
        Ok(b) => {
            let (sounds, kits) = b.sounds();
            crate::applog::line(&format!(
                "tg-mid: {sounds} sounds ({kits} kits), {} regions, {:.1} MB, read in {} ms",
                b.region_count(),
                b.bytes() as f64 / 1.0e6,
                t.elapsed().as_millis()
            ));
            bank::publish(Some(Arc::new(b)));
            set(Status::Ready);
        }
        Err(e) => {
            crate::applog::line(&format!("tg-mid: {e}"));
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
