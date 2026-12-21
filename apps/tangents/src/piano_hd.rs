//! tg-piano's high-resolution samples (Upright Piano KW, FreePats, CC0; the full-length
//! recordings the bundled bank is cut from), when they are installed: `samples/piano-hd` in the
//! app's resources (the bundle's, else a portable data folder's, else the repository's `assets`). They are large, so they are
//! not in git and not always there.
//!
//! **What is read.** The folder's `.sfz` (see `sfz`): its regions' key ranges, root keys,
//! velocity layers (`hivel`/`lovel`: the layer from 64 up is the hard one; the split is the
//! hard layer's lowest `lovel`) and sustain loops (the bass's `loop_continuous`), and the FLAC
//! files they name, decoded with the engine's decoder at their own rate (stereo is averaged to
//! mono, as the bundled bank is). The SFZ's envelope (`ampeg_release`), stereo `width` and
//! filters are not taken: tg-piano's own release and filter play.
//!
//! **When.** Not at start: the first time something wants it ([`ensure`]: the piano room, a
//! tg-piano's `hd` switched on, a project whose tg-piano has it on), on a thread of its own.
//! Until it is published the standard bank plays, so nothing waits and nothing clicks.

use crate::sfz;
use soundcraft_dsp::plugins::piano::bank::{self, PianoBank, Zone};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The folder (in the bundle's resources, and in the repository).
const APP_DIR: [&str; 2] = ["samples", "piano-hd"];
/// The bank's level, as the bundled bank's (the same recordings).
const GAIN_DB: f32 = -0.92;
/// The panel's tip when the folder is not there.
pub const MISSING: &str = "hd samples not installed";

/// Where the HD samples stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NotYet,
    Loading,
    /// Loaded and published: its size in memory (bytes).
    Ready(usize),
    /// Not there or unreadable: why.
    Missing(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::NotYet);

pub fn status() -> Status {
    STATUS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set(s: Status) {
    *STATUS.lock().unwrap_or_else(PoisonError::into_inner) = s;
}

/// The folder and its `.sfz`, when installed (looked for once).
pub fn installed() -> Option<(PathBuf, PathBuf)> {
    static FOUND: std::sync::OnceLock<Option<(PathBuf, PathBuf)>> = std::sync::OnceLock::new();
    FOUND.get_or_init(find).clone()
}

fn find() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join(APP_DIR[0]).join(APP_DIR[1])));
    // A portable data folder may carry it too (the same layout: `samples/piano-hd` in it).
    let portable = crate::portable::root().map(|d| d.join(APP_DIR[0]).join(APP_DIR[1]));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(APP_DIR[0]).join(APP_DIR[1]));
    [bundled, portable, checkout].into_iter().flatten().find_map(|d| sfz_in(&d).map(|f| (d, f)))
}

/// The first `.sfz` in `dir`.
fn sfz_in(dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz")))
        .collect();
    files.sort();
    files.into_iter().next()
}

/// Whether the toggle can be used: the folder is there and not found unreadable.
pub fn available() -> bool {
    usable(installed().is_some(), &status())
}

/// [`available`] given what is installed and the status.
pub fn usable(installed: bool, status: &Status) -> bool {
    installed && !matches!(status, Status::Missing(_))
}

/// The zones of `regions` (their files in `dir`) and the velocity split.
pub fn zones(
    dir: &Path,
    regions: &[sfz::Region],
    decode: impl Fn(&Path) -> Result<(f32, Vec<f32>), String> + Sync,
) -> Result<(Vec<Zone>, u8), String> {
    let split = regions.iter().filter(|r| r.lovel >= 64).map(|r| r.lovel).min().unwrap_or(64);
    let read = |r: &sfz::Region| -> Result<Zone, String> {
        let (rate, data) = decode(&dir.join(&r.sample)).map_err(|e| format!("{}: {e}", r.sample))?;
        let sustain_loop = r.sustain_loop.and_then(|(a, b)| Some((usize::try_from(a).ok()?, usize::try_from(b).ok()?)));
        Ok(Zone { hard: r.lovel >= 64, lo: r.lokey, hi: r.hikey, key: r.key, rate, data, sustain_loop })
    };
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 6));
    let per = regions.len().div_ceil(threads).max(1);
    let read = &read;
    let results: Vec<Result<Zone, String>> = std::thread::scope(|s| {
        let work: Vec<_> = regions.chunks(per).map(|chunk| s.spawn(move || chunk.iter().map(read).collect::<Vec<_>>())).collect();
        work.into_iter().flat_map(|h| h.join().unwrap_or_else(|_| vec![Err("a decoding thread failed".into())])).collect()
    });
    Ok((results.into_iter().collect::<Result<Vec<_>, _>>()?, split))
}

/// A sound file's rate and its channels averaged to mono.
pub fn decode_mono(path: &Path) -> Result<(f32, Vec<f32>), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let (_, buf) = craft_audio::decode(&bytes, ext.as_deref()).map_err(|e| e.to_string())?;
    let n = buf.channels.len().max(1) as f32;
    let len = buf.channels.iter().map(Vec::len).max().unwrap_or(0);
    let mut mono = vec![0.0f32; len];
    for ch in &buf.channels {
        for (m, x) in mono.iter_mut().zip(ch) {
            *m += x / n;
        }
    }
    if mono.is_empty() {
        return Err("no audio".into());
    }
    Ok((buf.sample_rate as f32, mono))
}

/// Reads the installed bank.
pub fn load() -> Result<PianoBank, String> {
    let (dir, file) = installed().ok_or_else(|| MISSING.to_string())?;
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let regions = sfz::read(&text);
    if regions.is_empty() {
        return Err("the hd samples' sfz has no regions".into());
    }
    let (zones, split) = zones(&dir, &regions, decode_mono)?;
    PianoBank::new(zones, split, GAIN_DB).ok_or_else(|| "no samples in the hd bank".into())
}

/// The bank's audio in memory (bytes).
pub fn bytes_of(b: &PianoBank) -> usize {
    b.zones().iter().map(|z| z.data.len() * std::mem::size_of::<f32>()).sum()
}

fn load_and_publish() {
    match load() {
        Ok(b) => {
            let size = bytes_of(&b);
            bank::publish_set(bank::HD, Some(Arc::new(b)));
            crate::applog::line(&format!("tg-piano hd: {} MB in memory", size / 1_000_000));
            set(Status::Ready(size));
        }
        Err(e) => {
            crate::applog::line(&format!("tg-piano hd: {e}"));
            set(Status::Missing(e));
        }
    }
}

/// Loads and publishes the HD bank once per process, if installed: now when `sync` (waiting
/// for a load already under way), else on a thread of its own.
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
mod tests {
    use super::*;

    /// A generated fixture: a 16-bit stereo WAV of a sine at `hz`, `n` frames at 44.1 kHz.
    fn wav(hz: f32, n: usize) -> Vec<u8> {
        let rate = 44_100u32;
        let mut pcm = Vec::with_capacity(n * 4);
        for i in 0..n {
            let s = (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
            let v = (s * 12_000.0) as i16;
            pcm.extend_from_slice(&v.to_le_bytes());
            pcm.extend_from_slice(&(v / 2).to_le_bytes());
        }
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        b.extend_from_slice(&pcm);
        b
    }

    #[test]
    fn a_generated_bank_reads_into_zones_with_layers_loops_and_mono() {
        let dir = crate::tempdir::TempDir::new("tangents-sfz");
        std::fs::create_dir_all(dir.join("samples")).unwrap();
        std::fs::write(dir.join("samples/C4vL.wav"), wav(261.6, 4410)).unwrap();
        std::fs::write(dir.join("samples/C#4vH.wav"), wav(277.2, 2205)).unwrap();
        let text = "<group> hivel=80 loop_mode=loop_continuous\n<region> lokey=0 hikey=127 pitch_keycenter=60 loop_start=1000 loop_end=3000 sample=samples/C4vL.wav\n\
                    <group> lovel=81 loop_mode=no_loop\n<region> key=61 sample=samples/C#4vH.wav\n";
        let regions = sfz::read(text);
        let (zones, split) = zones(&dir, &regions, decode_mono).unwrap();
        assert_eq!(split, 81);
        assert_eq!(zones.len(), 2);
        let (soft, hard) = (&zones[0], &zones[1]);
        assert!(!soft.hard && hard.hard);
        assert_eq!((soft.data.len(), soft.rate, soft.sustain_loop), (4410, 44_100.0, Some((1000, 3000))));
        assert_eq!((hard.key, hard.lo, hard.hi, hard.sustain_loop), (61, 61, 61, None));
        // Left full, right half: the mono is their mean (0.75 of the left's peak).
        let peak = soft.data.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.75 * 12_000.0 / 32_768.0).abs() < 0.01, "{peak}");
        assert!(PianoBank::new(zones, split, GAIN_DB).is_some());
    }

    #[test]
    fn without_the_folder_the_toggle_is_disabled() {
        assert!(!usable(false, &Status::NotYet));
        assert!(!usable(true, &Status::Missing("bad".into())), "there but unreadable");
        assert!(usable(true, &Status::NotYet) && usable(true, &Status::Ready(1)));
    }

    #[test]
    fn a_missing_file_says_which() {
        let regions = sfz::read("<region> sample=samples/nope.flac");
        let e = zones(Path::new("/nonexistent"), &regions, decode_mono).unwrap_err();
        assert!(e.contains("samples/nope.flac"), "{e}");
    }
}
