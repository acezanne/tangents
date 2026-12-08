//! Audio tracks in the window: files dropped on it (or chosen with "+ audio") become audio
//! tracks, decoded off the UI thread; their headers and lanes above the drum tracks; a one-shot
//! dragged along time; the inspector's playback section. See `crate::audio_tracks` for what an
//! audio track is in the session.

use super::{Message, Tangents};
use crate::audio_tracks::{AudioTrack, Layout};
use crate::model::audio::{self, Mode};
use crate::model::mix::Channel;
use crate::ui::audio_lane::AudioInput;
use iced::{Point, Task};
use soundcraft_engine::io::DecodedImport;
use soundcraft_engine::model::{SourceId, TrackId};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The file types offered by "+ audio" (anything else dropped is still tried: the engine's
/// decoder decides).
pub const EXTENSIONS: &[&str] = &["wav", "wave", "aif", "aiff", "aifc", "flac", "mp3", "ogg", "oga", "opus", "m4a", "aac", "caf"];

/// Onsets are found for files up to this long (frames at 48 kHz: ten minutes); longer ones show
/// none (it would take a while, and the ticks would be a blur).
const MAX_ONSET_FRAMES: usize = 48_000 * 600;

/// Audio decoded on a worker, handed to the update once (a message is cloned, the audio isn't).
#[derive(Clone)]
pub struct Parcel(Arc<Mutex<Option<DecodedImport>>>);

impl std::fmt::Debug for Parcel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Parcel")
    }
}

impl Parcel {
    fn take(&self) -> Option<DecodedImport> {
        self.0.lock().ok().and_then(|mut d| d.take())
    }
}

#[derive(Debug, Clone)]
pub enum AudioMsg {
    /// A file is over the window (or none any more).
    Hover(bool),
    Dropped(PathBuf),
    /// "+ audio": the file dialog, and what it gave.
    Open,
    Picked(Vec<PathBuf>),
    /// A file decoded on a worker (or why not).
    Decoded(PathBuf, Result<Parcel, String>),
    Fold(u64),
    Mute(u64),
    Remove(u64),
    Lane(u64, AudioInput),
    SetMode(u64, Mode),
    /// A loop's length, one step longer or shorter; set.
    StepBars(u64, bool),
    SetBars(u64, f64),
    /// A one-shot's pitch: a step (semitones), or back to none.
    Pitch(u64, f32),
    PitchReset(u64),
}

/// A one-shot being dragged: its gesture, track, and where it was grabbed (ticks from its start).
pub struct AudioDrag {
    key: Option<String>,
    track: TrackId,
    grab: i64,
}

impl Tangents {
    pub(super) fn audio(&mut self, m: AudioMsg) -> Task<Message> {
        match m {
            AudioMsg::Hover(on) => self.drop_hover = on,
            AudioMsg::Dropped(path) => {
                self.drop_hover = false;
                return self.decode(path);
            }
            AudioMsg::Open => {
                let dialog = rfd::AsyncFileDialog::new().set_title("add audio").add_filter("audio", EXTENSIONS);
                return Task::perform(dialog.pick_files(), |files| {
                    Message::Audio(AudioMsg::Picked(files.unwrap_or_default().iter().map(|f| f.path().to_path_buf()).collect()))
                });
            }
            AudioMsg::Picked(paths) => return Task::batch(paths.into_iter().map(|p| self.decode(p))),
            AudioMsg::Decoded(path, got) => match got {
                Ok(parcel) => self.place(&path, parcel.take()),
                Err(e) => self.report(Err(e)),
            },
            AudioMsg::Fold(t) => {
                if let Some(i) = self.view.folded_audio.iter().position(|x| *x == t) {
                    self.view.folded_audio.remove(i);
                } else {
                    self.view.folded_audio.push(t);
                }
            }
            AudioMsg::Mute(t) => {
                let t = TrackId(t);
                let on = !self.studio.muted(t);
                let r = self.studio.action("mute", |s, k| s.set_mute(k, t, on));
                self.report(r);
            }
            AudioMsg::Remove(t) => {
                let name = self.studio.engine.session().track(TrackId(t)).map(|t| t.name.clone()).unwrap_or_default();
                let r = self.studio.action("audio-remove", |s, k| s.remove_audio_track(k, TrackId(t)));
                if r.is_ok() {
                    self.status = Some((format!("removed {} — undo brings it back", name.to_lowercase()), std::time::Instant::now()));
                }
                self.report(r);
            }
            AudioMsg::Lane(t, input) => self.audio_input(TrackId(t), input),
            AudioMsg::SetMode(t, mode) => {
                let r = self.studio.action("audio-mode", |s, k| s.set_audio_mode(k, TrackId(t), mode));
                self.report(r);
            }
            AudioMsg::StepBars(t, up) => self.change_audio("audio-bars", t, |l| l.bars = audio::step_bars(l.bars, up)),
            AudioMsg::SetBars(t, bars) => self.change_audio("audio-bars", t, |l| l.bars = bars),
            AudioMsg::Pitch(t, d) => {
                self.change_audio("audio-pitch", t, |l| l.semitones = (l.semitones + d).round().clamp(-audio::PITCH_RANGE, audio::PITCH_RANGE));
            }
            AudioMsg::PitchReset(t) => self.change_audio("audio-pitch", t, |l| l.semitones = 0.0),
        }
        Task::none()
    }

    fn change_audio(&mut self, what: &str, t: u64, f: impl FnOnce(&mut Layout)) {
        let r = self.studio.action(what, |s, k| s.change_audio(k, TrackId(t), f));
        self.report(r);
    }

    /// Decodes the file at `path` on a worker for the session's rate; then it is placed.
    fn decode(&self, path: PathBuf) -> Task<Message> {
        let rate = self.studio.engine.session().sample_rate.hz();
        let p = path.clone();
        Task::perform(
            async move {
                let Some(s) = p.to_str() else { return Err(format!("{}: the file's name is not text", p.display())) };
                soundcraft_engine::io::decode_import(s, rate).map(|d| Parcel(Arc::new(Mutex::new(Some(d))))).map_err(|e| format!("couldn't read {}: {e}", short(&p)))
            },
            move |r| Message::Audio(AudioMsg::Decoded(path.clone(), r)),
        )
    }

    /// Places decoded audio as a new audio track (on top), and inspects it.
    fn place(&mut self, path: &std::path::Path, decoded: Option<DecodedImport>) {
        let Some(s) = path.to_str() else { return };
        if let Some(d) = decoded {
            self.studio.engine.offer_import(d);
        }
        let r = self.studio.action("audio", |st, k| st.import_audio(k, s));
        self.studio.engine.drop_offered_imports();
        match r {
            Ok(t) => {
                self.sync();
                self.set_tab(Channel::Audio(t.0));
            }
            Err(e) => self.report(Err(format!("couldn't add {}: {e}", short(path)))),
        }
    }

    fn audio_input(&mut self, t: TrackId, input: AudioInput) {
        match input {
            AudioInput::Press { at } => {
                self.view.popup = None;
                if self.view.tab != Channel::Audio(t.0) {
                    self.set_tab(Channel::Audio(t.0));
                }
                let Some(a) = self.audio_of(t) else { return };
                let ticks = self.view.vp.ticks_at(at.x).round() as i64;
                if a.layout.mode == Mode::OneShot && let Some(&(start, len)) = a.clips.first() && ticks >= start && ticks <= start + len {
                    self.audio_drag = Some(AudioDrag { key: None, track: t, grab: ticks - start });
                }
            }
            AudioInput::Drag { at, free } => self.drag_one_shot(at, free),
            AudioInput::Release => {
                if self.audio_drag.take().is_some_and(|d| d.key.is_some()) {
                    self.studio.end_gesture();
                }
            }
            AudioInput::Wheel { at, dx, dy, zoom } => {
                // As over the drum grids: the vertical wheel scrolls time.
                let (dx, dy) = if zoom { (0.0, dy) } else { (if dx.abs() > dy.abs() { dx } else { dy }, 0.0) };
                self.wheel(at, dx, dy, zoom);
            }
        }
    }

    /// Moves the one-shot being dragged so the grabbed point is under `at` (snapped to the
    /// track's grid unless `free`). The whole drag is one undo step.
    fn drag_one_shot(&mut self, at: Point, free: bool) {
        let Some(d) = &self.audio_drag else { return };
        let t = d.track;
        let total = self.studio.total_ticks();
        let raw = (self.view.vp.ticks_at(at.x).round() as i64 - d.grab).clamp(0, (total - 1).max(0));
        let ticks = if free { raw } else { self.grid_of(t).steps_in(self.studio.ticks_per_bar()).snap(raw).clamp(0, (total - 1).max(0)) };
        let bars = ticks as f64 / self.studio.ticks_per_bar().max(1) as f64;
        let key = match &d.key {
            Some(k) => k.clone(),
            None => self.studio.gesture("audio-move"),
        };
        if let Some(d) = &mut self.audio_drag {
            d.key = Some(key.clone());
        }
        let r = self.studio.change_audio(&key, t, |l| l.start = bars);
        self.report(r);
    }

    /// Track `t`'s keep-playing setting, if it is a one-shot (a loop has none).
    pub(super) fn keep_of(&self, t: TrackId) -> Option<crate::model::settings::Keep> {
        let a = self.audio_of(t)?;
        if a.layout.mode != Mode::OneShot {
            return None;
        }
        self.settings_of(t).keep
    }

    /// Tells the player which one-shots keep playing across wraps (only what changed, so a
    /// track playing on is never let go of for a moment).
    pub(super) fn apply_free_run(&mut self) {
        let want = free_tracks(&self.studio, &self.projects.meta.tracks);
        for (t, _) in self.free_told.iter().filter(|(t, _)| !want.iter().any(|(w, _)| w == t)) {
            self.free_run.set(*t, None);
        }
        for (t, repeat) in &want {
            if !self.free_run.set(*t, Some(*repeat)) {
                eprintln!("tangents: too many audio tracks keep playing; {} starts again with the loop", t.0);
            }
        }
        self.free_told = want;
    }

    /// Audio track `t` as read at the last revision.
    pub(super) fn audio_of(&self, t: TrackId) -> Option<&AudioTrack> {
        self.audio.iter().find(|a| a.track == t)
    }

    /// The audio tracks, their own lane layers, and their files' onsets, read again after a
    /// change. Every lane has its layers before its first frame (see `read_drum_tracks`).
    pub(super) fn read_audio_tracks(&mut self) {
        self.audio = self.studio.audio_tracks();
        let tracks = &self.audio;
        self.audio_caches.retain(|t, _| tracks.iter().any(|a| a.track == *t));
        for a in tracks {
            self.audio_caches.entry(a.track).or_default();
        }
        let s = self.studio.engine.session();
        let sources: Vec<SourceId> = tracks.iter().filter_map(|a| a.source).collect();
        self.onsets.retain(|id, _| sources.contains(id));
        for id in sources {
            if self.onsets.contains_key(&id) {
                continue;
            }
            let found = s.pool.get(id).filter(|x| x.frames() <= MAX_ONSET_FRAMES).map(|x| audio::onsets(&x.buffer.channels, x.buffer.sample_rate));
            if let Some(o) = found {
                self.onsets.insert(id, o);
            }
        }
    }
}

/// The one-shots of `studio` that keep playing across wraps by `tracks`' settings: (track,
/// repeats at its end).
pub fn free_tracks(studio: &crate::studio::Studio, tracks: &crate::model::settings::Tracks) -> Vec<(TrackId, bool)> {
    studio
        .audio_tracks()
        .iter()
        .filter(|a| a.layout.mode == Mode::OneShot)
        .filter_map(|a| crate::model::settings::of(tracks, a.track.0).keep.map(|k| (a.track, k.repeats())))
        .collect()
}

/// A path's file name, for messages.
fn short(p: &std::path::Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Studio;

    fn app() -> Tangents {
        crate::app::roll::tests_support::app()
    }

    fn add(app: &mut Tangents, seconds: f64) -> TrackId {
        let rate = app.studio.engine.session().sample_rate.hz();
        let path = crate::audio_tracks::tests::wav("x.wav", seconds, rate);
        app.place(&path, None);
        app.audio.first().map(|a| a.track).unwrap_or(TrackId(0))
    }

    #[test]
    fn every_audio_lane_has_its_own_layers_from_the_first_frame() {
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        let bar = a.studio.bar_seconds();
        let l = add(&mut a, bar);
        let o = add(&mut a, 7.3);
        assert_eq!(a.audio.iter().map(|x| x.track).collect::<Vec<_>>(), vec![o, l], "newest on top");
        assert!(a.audio_caches.contains_key(&l) && a.audio_caches.contains_key(&o));
        assert_eq!(a.view.tab, Channel::Audio(o.0), "a new track is inspected");
        // A project opened with audio tracks: their layers exist before any edit.
        let mut s = Studio::new().unwrap();
        let path = crate::audio_tracks::tests::wav("y.wav", 3.0, rate);
        s.action("a", |s, k| s.import_audio(k, path.to_str().unwrap())).unwrap();
        let fresh = Tangents::with(s, crate::app::Projects::boot(None).1);
        assert_eq!(fresh.audio.len(), 1);
        assert!(fresh.audio_caches.contains_key(&fresh.audio[0].track));
        // Removed: its layers go; undo brings both back.
        let _ = a.audio(AudioMsg::Remove(o.0));
        a.sync();
        assert!(!a.audio_caches.contains_key(&o) && a.audio.len() == 1);
        a.studio.undo().unwrap();
        a.sync();
        assert!(a.audio_caches.contains_key(&o) && a.audio.len() == 2);
    }

    #[test]
    fn a_one_shot_drags_along_time_in_one_undo_step() {
        let mut a = app();
        a.studio.action("bars", |s, k| s.set_bars(k, 8)).unwrap();
        a.sync();
        let t = add(&mut a, 3.3);
        let vp = a.view.vp;
        let x0 = vp.x_of(0) + 2.0;
        let _ = a.audio(AudioMsg::Lane(t.0, AudioInput::Press { at: Point::new(x0, 20.0) }));
        let bar = a.studio.ticks_per_bar();
        let _ = a.audio(AudioMsg::Lane(t.0, AudioInput::Drag { at: Point::new(vp.x_of(2 * bar) + 2.0, 20.0), free: false }));
        let _ = a.audio(AudioMsg::Lane(t.0, AudioInput::Drag { at: Point::new(vp.x_of(3 * bar) + 2.0, 20.0), free: false }));
        let _ = a.audio(AudioMsg::Lane(t.0, AudioInput::Release));
        a.sync();
        assert_eq!(a.audio_of(t).unwrap().layout.start, 3.0);
        a.studio.undo().unwrap();
        a.sync();
        assert_eq!(a.audio_of(t).unwrap().layout.start, 0.0, "one step back to where it was");
    }

    #[test]
    fn keep_playing_and_repeat_are_undo_steps_reach_the_player_and_reopen() {
        use crate::app::settings::Ov;
        use crate::model::settings::Keep;
        let mut a = app();
        let t = add(&mut a, 7.3);
        assert_eq!((a.keep_of(t), a.free_run.mode(t)), (None, None), "off by default");
        let _ = a.update(Message::Override(t.0, Ov::Keep(Some(Keep::Repeat))));
        assert_eq!((a.keep_of(t), a.free_run.mode(t)), (Some(Keep::Repeat), Some(true)));
        let _ = a.update(Message::Override(t.0, Ov::Keep(Some(Keep::Once))));
        assert_eq!((a.keep_of(t), a.free_run.mode(t)), (Some(Keep::Once), Some(false)), "repeat off");
        let _ = a.update(Message::Undo);
        assert_eq!((a.keep_of(t), a.free_run.mode(t)), (Some(Keep::Repeat), Some(true)), "undo: repeat again");
        let _ = a.update(Message::Undo);
        assert_eq!((a.keep_of(t), a.free_run.mode(t)), (None, None), "undo: off");
        let _ = a.update(Message::Redo);
        assert_eq!(a.free_run.mode(t), Some(true), "redo");
        // A loop does not keep playing (the setting waits for it to be a one-shot again).
        let _ = a.audio(AudioMsg::SetMode(t.0, Mode::Loop));
        a.sync();
        assert_eq!((a.keep_of(t), a.free_run.mode(t)), (None, None));
        let _ = a.audio(AudioMsg::SetMode(t.0, Mode::OneShot));
        a.sync();
        assert_eq!(a.free_run.mode(t), Some(true));
        // Saved in the tangents file, handed to the player on opening.
        let reopened = Tangents::with(a.studio, a.projects);
        assert_eq!((reopened.keep_of(t), reopened.free_run.mode(t)), (Some(Keep::Repeat), Some(true)));
    }

    #[test]
    fn a_tangents_file_without_keep_opens_and_keep_round_trips() {
        use crate::model::settings::{Keep, TrackSettings};
        let old: TrackSettings = serde_json::from_str(r#"{"grid":"1/16"}"#).unwrap();
        assert_eq!(old.keep, None);
        let s = TrackSettings { keep: Some(Keep::Once), ..TrackSettings::default() };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text, r#"{"keep":"once"}"#);
        assert_eq!(serde_json::from_str::<TrackSettings>(&text).unwrap(), s);
    }
}
