//! tg-chop's sample slots in the app: the two bundled samples, the user's files, and how each
//! reaches the effect (see `soundcraft_dsp::plugins::chop::samples`).
//!
//! **Numbers.** A slot's parameter (`left_sample`, `right_sample`) holds a number; the app
//! publishes the sample under it for every tg-chop in the process. The bundled ones are
//! [`LEFT_DEFAULT`] (the siren) and [`RIGHT_DEFAULT`] (the airhorn), published at start. A
//! user's file is copied into the project's folder ([`DIR`]) and gets a number from
//! [`FIRST_USER`] on; the tangents file names it (number → file and name), so the project opened
//! again, or a version of it (its folder is copied whole), finds it.
//!
//! **Loading** (off the audio thread): anything the engine's decoder reads, at most
//! [`MAX_FILE_BYTES`] and [`MAX_SECONDS`]; resampled to the engine's rate (windowed sinc); one
//! or two channels kept (a mono sample plays on both sides).

use serde::{Deserialize, Serialize};
use soundcraft_dsp::plugins::chop::samples::{self, ChopSample};
pub use soundcraft_dsp::plugins::chop::{LEFT_DEFAULT, RIGHT_DEFAULT};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A project's folder of chop samples.
pub const DIR: &str = "Chop Samples";
/// The bundled samples' folder (in the bundle's resources, and in the repository).
const APP_DIR: [&str; 2] = ["samples", "chop"];
/// The first number for a user's file.
pub const FIRST_USER: u32 = 1000;
pub const MAX_FILE_BYTES: u64 = 64 << 20;
pub const MAX_SECONDS: f64 = 60.0;
/// The file kinds offered in the dialog.
pub const EXTENSIONS: [&str; 6] = ["wav", "aif", "aiff", "flac", "ogg", "mp3"];

/// A bundled sample: its number, file and name.
pub struct Bundled {
    pub number: u32,
    pub file: &'static str,
    pub name: &'static str,
}

pub const BUNDLED: [Bundled; 2] =
    [Bundled { number: LEFT_DEFAULT, file: "dubsiren.wav", name: "siren" }, Bundled { number: RIGHT_DEFAULT, file: "airhorn.wav", name: "airhorn" }];

/// A user's sample as the project names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChopRef {
    /// Its file in the project's [`DIR`].
    pub file: String,
    pub name: String,
}

/// The bundled samples' folder: `../Resources/samples/chop` beside the executable (in the
/// bundle), else the repository's copy (running from a checkout).
pub fn app_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join(APP_DIR[0]).join(APP_DIR[1])));
    let checkout = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(APP_DIR[0]).join(APP_DIR[1]));
    [bundled, checkout].into_iter().flatten().find(|d| d.join(BUNDLED[0].file).is_file())
}

/// What to call sample `number`: a bundled one's name, the project's name for a user's.
pub fn name_of(number: u32, refs: &std::collections::BTreeMap<String, ChopRef>) -> Option<String> {
    BUNDLED.iter().find(|b| b.number == number).map(|b| b.name.to_string()).or_else(|| refs.get(&number.to_string()).map(|r| r.name.clone()))
}

/// Reads `path` as a chop sample at `rate` (see the module notes).
pub fn decode(path: &Path, rate: u32) -> Result<ChopSample, String> {
    let name = path.file_name().and_then(|f| f.to_str()).unwrap_or("sample").to_string();
    let len = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?.len();
    if len > MAX_FILE_BYTES {
        return Err(format!("{name}: {} MB, {} MB at most for a chop sample", len >> 20, MAX_FILE_BYTES >> 20));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let (_, buf) = craft_audio::decode(&bytes, ext.as_deref()).map_err(|e| format!("{name}: not audio we can read ({e})"))?;
    let from = buf.sample_rate;
    if from == 0 || buf.frames() == 0 || buf.channels.is_empty() {
        return Err(format!("{name}: no audio"));
    }
    let seconds = buf.frames() as f64 / f64::from(from);
    if seconds > MAX_SECONDS {
        return Err(format!("{name}: {seconds:.0} s long, {MAX_SECONDS:.0} s at most for a chop sample"));
    }
    let mut channels = buf.channels;
    channels.truncate(2);
    let rate = if rate == 0 { from } else { rate };
    let channels = soundcraft_dsp::offline::resample(&channels, from, rate);
    ChopSample::new(rate as f32, channels).ok_or_else(|| format!("{name}: no audio"))
}

/// Publishes the bundled samples at `rate`; what could not be read.
pub fn publish_bundled(rate: u32) -> Vec<String> {
    let Some(dir) = app_dir() else { return vec!["tg-chop's samples are missing".into()] };
    let mut bad = Vec::new();
    for b in &BUNDLED {
        match decode(&dir.join(b.file), rate) {
            Ok(s) => samples::publish(b.number, Some(Arc::new(s))),
            Err(e) => bad.push(e),
        }
    }
    bad
}

/// Publishes the project's own samples (`refs`, files in `project`'s [`DIR`]) at `rate`; what
/// could not be read.
pub fn publish_project(project: &Path, refs: &std::collections::BTreeMap<String, ChopRef>, rate: u32) -> Vec<String> {
    let mut bad = Vec::new();
    for (n, r) in refs {
        let Ok(n) = n.parse::<u32>() else { continue };
        match decode(&project.join(DIR).join(&r.file), rate) {
            Ok(s) => samples::publish(n, Some(Arc::new(s))),
            Err(e) => {
                samples::publish(n, None);
                bad.push(e);
            }
        }
    }
    bad
}

/// Copies `src` into `project`'s [`DIR`] (under a free name) once it is known to load; its file
/// name there.
pub fn import(project: &Path, src: &Path) -> Result<String, String> {
    let file = src.file_name().and_then(|f| f.to_str()).ok_or("the file's name is not text")?;
    let ok = src.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)));
    if !ok {
        return Err(format!("{file}: not a sound file tg-chop reads ({})", EXTENSIONS.join(", ")));
    }
    decode(src, 0)?;
    let dir = project.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = free_name(&dir, file);
    std::fs::copy(src, dir.join(&name)).map_err(|e| format!("{file}: {e}"))?;
    Ok(name)
}

/// `file`, or `file 2`, `file 3` … (before the extension), whichever is free in `dir`.
fn free_name(dir: &Path, file: &str) -> String {
    if !dir.join(file).exists() {
        return file.to_string();
    }
    let p = Path::new(file);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("sample");
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    (2..).map(|n| format!("{stem} {n}{ext}")).find(|n| !dir.join(n).exists()).unwrap_or_else(|| file.to_string())
}

/// The next free user number among `refs`.
pub fn next_number(refs: &std::collections::BTreeMap<String, ChopRef>) -> u32 {
    refs.keys().filter_map(|k| k.parse::<u32>().ok()).max().map_or(FIRST_USER, |n| n.max(FIRST_USER - 1) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_samples_load_at_the_engines_rate_mono_on_both_sides() {
        let dir = app_dir().expect("the samples ship with the app (assets/samples/chop)");
        assert!(dir.join("README.md").is_file(), "with their credits");
        let credited: Vec<&str> = crate::app::credits::BUNDLED.iter().filter(|b| b.dir == Some("samples/chop")).map(|b| b.author).collect();
        assert!(credited.iter().any(|a| a.contains("zoltan87")) && credited.iter().any(|a| a.contains("jacksonacademyashmore")));
        let siren = decode(&dir.join("dubsiren.wav"), 48_000).unwrap();
        assert_eq!((siren.rate, siren.channels.len()), (48_000.0, 2));
        assert!((siren.len() as f64 / 48_000.0 - 8.0).abs() < 0.05, "{}", siren.len());
        let horn = decode(&dir.join("airhorn.wav"), 48_000).unwrap();
        assert_eq!(horn.channels.len(), 1, "mono: played on both sides");
        assert!((horn.len() as f64 / 48_000.0 - 1.61).abs() < 0.02, "22.05 kHz resampled: {}", horn.len());
        assert!(publish_bundled(48_000).is_empty());
        assert!(samples::is_published(LEFT_DEFAULT) && samples::is_published(RIGHT_DEFAULT));
    }

    #[test]
    fn a_users_file_is_copied_into_the_project_under_a_free_name() {
        let project = crate::tempdir::TempDir::new("tangents-chop-import");
        std::fs::create_dir_all(&project).unwrap();
        let src = app_dir().unwrap().join("airhorn.wav");
        assert_eq!(import(&project, &src).unwrap(), "airhorn.wav");
        assert_eq!(import(&project, &src).unwrap(), "airhorn 2.wav");
        assert!(import(&project, &project.join("nothing.txt")).is_err());
        let mut refs = std::collections::BTreeMap::new();
        assert_eq!(next_number(&refs), FIRST_USER);
        refs.insert(FIRST_USER.to_string(), ChopRef { file: "airhorn 2.wav".into(), name: "airhorn 2".into() });
        assert_eq!(next_number(&refs), FIRST_USER + 1);
        assert!(publish_project(&project, &refs, 44_100).is_empty());
        assert_eq!(name_of(FIRST_USER, &refs).as_deref(), Some("airhorn 2"));
        assert_eq!(name_of(LEFT_DEFAULT, &refs).as_deref(), Some("siren"));
    }
}
