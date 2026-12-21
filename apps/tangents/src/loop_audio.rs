//! The loop dialog's audio, off the UI thread (see `app::loop_dialog`): the file in a session of
//! its own (an engine apart from the project's: one audio track playing the file as it is), then
//! its transients and tempo found with the detectors the app and the engine already have:
//! `model::audio::onsets` (the audio lanes' faint ticks) and the engine's `event.beat_detective`
//! (the median gap between transients, folded into 70 … 180 bpm).
//!
//! The session apart also plays the audition: its one clip laid over the chosen range
//! ([`Heard::audition`]), handed to the app's player as the session to play. Its ids start past
//! the project's, so nothing the player keeps per track (stops, stretches) can reach it.

use crate::model::loop_pick::Onset;
use serde_json::json;
use soundcraft_engine::Engine;
use soundcraft_engine::model::{SourceAudio, SourceId, TrackId};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The longest stretch the tempo is estimated over (the engine's own limit: 20 minutes).
const TEMPO_SECONDS: f64 = 20.0 * 60.0;
/// A transient's level is its peak over this long after it (seconds).
const LEVEL_SECONDS: f64 = 0.02;

/// The project's session rate and next id, for the session apart.
#[derive(Clone, Copy, Debug)]
pub struct Like {
    pub rate: soundcraft_time::SampleRate,
    pub next_id: u64,
}

impl Like {
    pub fn of(s: &soundcraft_engine::model::Session) -> Like {
        Like { rate: s.sample_rate, next_id: s.next_id }
    }
}

/// What the dialog reads: a file, or a track's audio already decoded (with its name).
#[derive(Clone)]
pub enum Job {
    File(std::path::PathBuf),
    Audio(Arc<SourceAudio>, String),
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Job::File(p) => write!(f, "File({})", p.display()),
            Job::Audio(_, n) => write!(f, "Audio({n})"),
        }
    }
}

/// The file in a session of its own.
pub struct Heard {
    pub engine: Engine,
    pub track: TrackId,
    pub source: SourceId,
    pub audio: Arc<SourceAudio>,
    pub frames: i64,
}

/// What was found in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub onsets: Vec<Onset>,
    pub bpm: Option<f64>,
}

/// Something made on a worker, handed to the update once (a message is cloned, it is not).
pub struct Shared<T>(Arc<Mutex<Option<T>>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(Arc::clone(&self.0))
    }
}

impl<T> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shared")
    }
}

impl<T> Shared<T> {
    pub fn new(t: T) -> Shared<T> {
        Shared(Arc::new(Mutex::new(Some(t))))
    }

    pub fn take(&self) -> Option<T> {
        self.0.lock().ok().and_then(|mut t| t.take())
    }
}

fn cancelled(c: &AtomicBool) -> Result<(), String> {
    if c.load(Ordering::Relaxed) { Err("cancelled".into()) } else { Ok(()) }
}

/// Reads `job` into a session of its own, like the project's.
pub fn read(job: &Job, like: Like, cancel: &AtomicBool) -> Result<Heard, String> {
    let mut e = Engine::default();
    {
        let s = e.session_mut();
        s.sample_rate = like.rate;
        s.next_id = s.next_id.max(like.next_id);
    }
    let err = |e: soundcraft_engine::EngineError| e.to_string();
    let track = match job {
        Job::File(path) => {
            let p = path.to_str().ok_or_else(|| format!("{}: the file's name is not text", path.display()))?;
            let d = soundcraft_engine::io::decode_import(p, like.rate.hz()).map_err(err)?;
            cancelled(cancel)?;
            e.offer_import(d);
            let v = e.execute("file.import_audio", &json!({"path": p, "at": 0})).map_err(err)?;
            v["imported"][0]["track"].as_u64().ok_or("the file gave no track")?
        }
        Job::Audio(audio, name) => {
            let id = soundcraft_engine::io::add_source(e.session_mut(), name, audio.buffer.clone(), None, soundcraft_engine::model::FileFormat::Wav);
            let v = e.execute("track.new", &json!({"kind": "audio", "format": "stereo", "name": name})).map_err(err)?;
            let t = v["tracks"][0].as_u64().ok_or("no track")?;
            let frames = audio.frames();
            e.execute("clip.lay_out", &json!({"track": t, "clips": [{"source": id.0, "start": 0, "length": frames, "stretch": 1.0}]}))
                .map_err(err)?;
            t
        }
    };
    let track = TrackId(track);
    let s = e.session();
    let source = s.track(track).and_then(|t| t.clips().iter().find_map(|c| c.source())).ok_or("the file has no audio")?;
    let audio = Arc::clone(s.pool.get(source).ok_or("the file has no audio")?);
    let frames = i64::try_from(audio.frames()).unwrap_or(i64::MAX);
    Ok(Heard { engine: e, track, source, audio, frames })
}

/// Finds `h`'s transients (with their levels) and its tempo.
pub fn find(h: &mut Heard, cancel: &AtomicBool) -> Result<Found, String> {
    let b = &h.audio.buffer;
    let rate = b.sample_rate;
    let span = (f64::from(rate) * LEVEL_SECONDS) as usize;
    let at = crate::model::audio::onsets(&b.channels, rate);
    cancelled(cancel)?;
    let onsets = at
        .into_iter()
        .map(|i| {
            let level = b.channels.iter().flat_map(|c| c.iter().skip(i).take(span)).fold(0.0f32, |m, x| m.max(x.abs()));
            Onset { at: i64::try_from(i).unwrap_or(i64::MAX), level }
        })
        .collect();
    let end = h.frames.min(h.engine.session().sample_rate.samples(TEMPO_SECONDS));
    let r = h.engine.execute("event.beat_detective", &json!({"tracks": [h.track.0], "start": 0, "end": end})).map_err(|e| e.to_string())?;
    Ok(Found { onsets, bpm: r["bpm"].as_f64().filter(|b| b.is_finite() && *b > 0.0) })
}

impl Heard {
    /// Its one clip over `range` (frames of the file), from the session's start: what the
    /// audition plays, looped over `(0, range length)`.
    pub fn audition(&mut self, range: (i64, i64)) -> Result<i64, String> {
        let len = (range.1 - range.0).max(1);
        let clip = json!({"source": self.source.0, "start": 0, "length": len, "offset": range.0, "stretch": 1.0});
        self.engine.execute("clip.lay_out", &json!({"track": self.track.0, "clips": [clip]})).map_err(|e| e.to_string())?;
        Ok(len)
    }
}

/// A file's name, for the dialog's title.
pub fn name_of(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Studio;

    /// A loop of clicks at `bpm` (a kick a beat, a tick between), its tempo found (with ÷2 and ×2
    /// on hand), its transients where the beats are.
    #[test]
    fn a_synthesised_loop_gets_its_tempo_and_transients() {
        let s = Studio::new().unwrap();
        let like = Like::of(s.engine.session());
        let rate = like.rate.hz();
        for bpm in [120.0, 128.0, 96.0] {
            let wav = crate::tempdir::TempFile::new("tangents-loop-read", "beat.wav");
            crate::audio_tracks::fixtures::write_wav(&wav, &crate::audio_tracks::fixtures::beat(16.0, rate, bpm), rate).unwrap();
            let stop = AtomicBool::new(false);
            let mut h = read(&Job::File(wav.to_path_buf()), like, &stop).unwrap();
            assert!(h.track.0 >= like.next_id, "ids past the project's");
            assert_eq!(h.frames, i64::from(rate) * 16);
            let f = find(&mut h, &stop).unwrap();
            let got = f.bpm.unwrap();
            assert!((got - bpm).abs() < 1.0, "{bpm}: {got}");
            assert!((crate::model::loop_pick::halve(got) - bpm / 2.0).abs() < 0.5);
            assert!((crate::model::loop_pick::double(got) - bpm * 2.0).abs() < 2.0);
            let beat = 60.0 / bpm * f64::from(rate);
            let strong = crate::model::loop_pick::strong(&f.onsets);
            assert!(strong.len() >= 8, "{bpm}: {} strong", strong.len());
            for a in &strong {
                let k = (*a as f64 / beat).round();
                assert!((*a as f64 - k * beat).abs() < f64::from(rate) * 0.03, "{bpm}: a strong transient at {a} is on a beat");
            }
            // The audition: the range as one clip from the start.
            assert_eq!(h.audition((24_000, 72_000)).unwrap(), 48_000);
            let c = h.engine.session().track(h.track).unwrap().clips()[0].clone();
            assert_eq!((c.start, c.length), (0, 48_000));
        }
    }

    #[test]
    fn a_track_s_audio_is_read_without_its_file_and_a_cancel_stops() {
        let s = Studio::new().unwrap();
        let like = Like::of(s.engine.session());
        let rate = like.rate.hz();
        let wav = crate::tempdir::TempFile::new("tangents-loop-read2", "beat.wav");
        crate::audio_tracks::fixtures::write_wav(&wav, &crate::audio_tracks::fixtures::beat(4.0, rate, 120.0), rate).unwrap();
        let go = AtomicBool::new(false);
        let h = read(&Job::File(wav.to_path_buf()), like, &go).unwrap();
        let mut again = read(&Job::Audio(Arc::clone(&h.audio), "beat".into()), like, &go).unwrap();
        assert_eq!(again.frames, h.frames);
        assert!(find(&mut again, &go).unwrap().bpm.is_some());
        let stop = AtomicBool::new(true);
        assert!(read(&Job::File(wav.to_path_buf()), like, &stop).is_err(), "cancelled");
    }
}
