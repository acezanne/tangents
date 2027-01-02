//! Audio tracks in the window: files dropped on it (or chosen with "+ audio") become audio
//! tracks, decoded off the UI thread; their headers and lanes above the drum tracks; a one-shot
//! dragged along time; the inspector's playback section. See `crate::audio_tracks` for what an
//! audio track is in the session.

use super::timing::Item;
use super::{Message, Tangents};
use crate::audio_tracks::{AudioTrack, Layout};
use crate::model::audio::{self, Mode};
use crate::model::mix::Channel;
use crate::model::settings::GRAIN_MS;
use crate::ui::audio_lane::AudioInput;
use crate::ui::fader;
use crate::ui::knob::KnobInput;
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

    /// Decoded audio's length in frames (none once taken).
    pub fn frames(&self) -> Option<usize> {
        self.0.lock().ok().and_then(|d| d.as_ref().map(DecodedImport::frames))
    }
}

/// A dropped or chosen file, ready: the file the track will play (the copy in the project when
/// copying, see `crate::audio_files`), the copy made, and its audio decoded on a worker.
#[derive(Clone, Debug)]
pub struct Arrival {
    pub path: PathBuf,
    pub copy: Option<crate::audio_files::Copied>,
    pub parcel: Parcel,
}

impl Arrival {
    /// Its decoded audio, once.
    pub fn parcel_take(&self) -> Option<DecodedImport> {
        self.parcel.take()
    }

    /// A fresh copy nobody took is removed again (never the original).
    pub fn discard(&self) {
        if let Some(c) = &self.copy {
            crate::audio_files::discard(c);
        }
    }
}

/// Copies `path` into project folder `project` (when given) and decodes what the track will
/// play for a session at `rate`. Thread-safe and slow: run it off the UI thread.
pub fn arrive(path: &std::path::Path, project: Option<&std::path::Path>, rate: u32) -> Result<Arrival, String> {
    let copy = match project {
        Some(dir) => Some(crate::audio_files::copy_in(path, dir).map_err(|e| format!("couldn't copy {} into the project: {e}", short(path)))?),
        None => None,
    };
    let used = copy.as_ref().map_or_else(|| path.to_path_buf(), |c| c.path.clone());
    let Some(s) = used.to_str() else { return Err(format!("{}: the file's name is not text", used.display())) };
    match soundcraft_engine::io::decode_import(s, rate) {
        Ok(d) => Ok(Arrival { path: used, copy, parcel: Parcel(Arc::new(Mutex::new(Some(d)))) }),
        Err(e) => {
            if let Some(c) = &copy {
                crate::audio_files::discard(c);
            }
            Err(format!("couldn't read {}: {e}", short(path)))
        }
    }
}

#[derive(Debug, Clone)]
pub enum AudioMsg {
    /// A file is over the window (or none any more).
    Hover(bool),
    Dropped(PathBuf),
    /// An empty audio track's "choose": the file dialog, and what it gave (the first file goes
    /// into that track, any others onto tracks of their own).
    Open(u64),
    Picked(u64, Vec<PathBuf>),
    /// A file (the one dropped or chosen) copied in and decoded on a worker (or why not), for
    /// track `Some(t)` if it is still empty, else for the newest empty audio track, else a new
    /// one. Longer than a few bars, the loop dialog opens first (see `loop_dialog`).
    Decoded(PathBuf, Option<u64>, Result<Arrival, String>),
    /// A track whose file is missing: "locate file…" (the file dialog), what it gave, and that
    /// file ready (copied in and decoded): the track plays it, as laid out, in one undo step.
    Locate(u64),
    Located(u64, Option<PathBuf>),
    Relinked(u64, PathBuf, Result<Arrival, String>),
    /// The settings' switch: dropped audio copied into the project, or used where it is.
    CopySwitch,
    /// "collect files into project": every file the tracks play from outside the project
    /// copied in and played from there, one undo step.
    Collect,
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
    /// A one-shot's time stretch and grain faders (see `crate::model::audio::stretch_travel`).
    Stretch(u64, KnobInput),
    Grain(u64, KnobInput),
    /// A loop keeps its pitch at any tempo, or not (see `stretching`).
    KeepPitch(u64),
    /// A loop's seams crossfaded, or played as cut (see `soundcraft_mix`'s `seams`).
    Crossfade(u64),
    /// A keep-pitch loop follows the key, the chords; its own pitch steps (see `transpose`).
    FollowKey(u64),
    FollowChords(u64),
    LoopPitch(u64, i8),
}

/// Which of a one-shot's time-stretch faders.
#[derive(Clone, Copy, PartialEq)]
enum TimeFader {
    Stretch,
    Grain,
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
                // A project someone exported comes in beside the others, wherever it is dropped.
                if crate::bundle::is_bundle(&path) {
                    if self.room.open {
                        self.report(Err("drop a project on the welcome screen, not in the piano room".into()));
                        return Task::none();
                    }
                    return self.bundle_msg(super::project_bundle::BundleMsg::Files(vec![path]));
                }
                // Dropped on the piano room: a MIDI file plays on its piano (see `piano_room`).
                if self.room.open {
                    self.room_drop(&path);
                    return Task::none();
                }
                // Dropped on the welcome screen: into a new project.
                if self.gallery.welcome.is_some() {
                    self.gallery_new();
                }
                // A MIDI file becomes notes (see `midi_drop`).
                if self.kits.editor.is_none() && self.midi_dropped(&path) {
                    return Task::none();
                }
                // While a space chooser is open, a drop is a space for it.
                if let Some(t) = self.space_drop(path.clone()) {
                    return t;
                }
                // On a tg-chop slot (the one last pointed at), a drop is its sample.
                if let Some(t) = self.chop_drop(path.clone()) {
                    return t;
                }
                // While the kit editor is open, drops are drum sounds for it.
                if self.kits.editor.is_some() {
                    self.kit_drop(path);
                    return Task::none();
                }
                return self.decode(path, None);
            }
            AudioMsg::Open(t) => {
                let dialog = rfd::AsyncFileDialog::new().set_title("choose audio").add_filter("audio", EXTENSIONS);
                return Task::perform(dialog.pick_files(), move |files| {
                    Message::Audio(AudioMsg::Picked(t, files.unwrap_or_default().iter().map(|f| f.path().to_path_buf()).collect()))
                });
            }
            AudioMsg::Picked(t, paths) => return Task::batch(paths.into_iter().enumerate().map(|(i, p)| self.decode(p, (i == 0).then_some(t)))),
            AudioMsg::Decoded(path, into, got) => match got {
                Ok(a) => return self.arrived(path, a, into),
                Err(e) => self.report(Err(e)),
            },
            AudioMsg::Locate(t) => {
                let dialog = rfd::AsyncFileDialog::new().set_title("locate the audio file").add_filter("audio", EXTENSIONS);
                return Task::perform(dialog.pick_file(), move |f| Message::Audio(AudioMsg::Located(t, f.map(|f| f.path().to_path_buf()))));
            }
            AudioMsg::Located(t, Some(path)) => return self.prepare(path, move |p, r| Message::Audio(AudioMsg::Relinked(t, p, r))),
            AudioMsg::Located(_, None) => {}
            AudioMsg::Relinked(t, path, got) => match got {
                Ok(a) => self.relink(TrackId(t), &path, &a),
                Err(e) => self.report(Err(e)),
            },
            AudioMsg::CopySwitch => self.copy_switch(),
            AudioMsg::Collect => self.collect_files(),
            AudioMsg::Fold(t) => self.toggle_fold(true, t),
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
            AudioMsg::Stretch(t, input) => self.time_input(TrackId(t), TimeFader::Stretch, input),
            AudioMsg::Grain(t, input) => self.time_input(TrackId(t), TimeFader::Grain, input),
            AudioMsg::KeepPitch(t) => self.audio_settings_step(TrackId(t), "keep pitch", |s| s.keep_pitch = !s.keep_pitch),
            AudioMsg::Crossfade(t) => self.audio_settings_step(TrackId(t), "crossfade", |s| s.cut_seams = !s.cut_seams),
            AudioMsg::FollowKey(t) | AudioMsg::FollowChords(t) | AudioMsg::LoopPitch(t, _) => {
                let root = self.effective(TrackId(t)).root;
                self.audio_settings_step(TrackId(t), "transpose", |s| {
                    let mut tr = s.transpose.unwrap_or_default();
                    match m {
                        AudioMsg::FollowKey(_) => tr.follow_key = !tr.follow_key,
                        AudioMsg::FollowChords(_) => tr.follow_chords = !tr.follow_chords,
                        AudioMsg::LoopPitch(_, d) => tr.pitch = (tr.pitch + d).clamp(-super::transpose::PITCH_RANGE, super::transpose::PITCH_RANGE),
                        _ => {}
                    }
                    // A loop from before keeps the key it is in now as its own.
                    tr.key.get_or_insert(root);
                    s.transpose = Some(tr);
                });
                self.apply_transpose(None);
            }
        }
        Task::none()
    }

    /// Fader travel of a one-shot's stretch (100 % while it has none) or grain.
    fn time_travel(&self, t: TrackId, which: TimeFader) -> f32 {
        let s = self.settings_of(t);
        match which {
            TimeFader::Stretch => audio::stretch_travel(s.stretch.unwrap_or(1.0)),
            TimeFader::Grain => audio::grain_travel(s.grain.unwrap_or(GRAIN_MS)),
        }
    }

    /// A drag of a stretch or grain fader is one undo step; a double-click turns the stretch off
    /// (the pitch is vari-speed again) or the grain back to its default.
    fn time_input(&mut self, t: TrackId, which: TimeFader, input: KnobInput) {
        let set = |which: TimeFader, n: Option<f32>| match which {
            TimeFader::Stretch => (Some(n.map(audio::stretch_at)), None),
            TimeFader::Grain => (None, Some(n.map(audio::grain_at))),
        };
        match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) => {}
            KnobInput::Begin => {
                self.end_stretching();
                let key = self.studio.gesture("stretch");
                let mark = self.new_mark();
                self.stretching = Some((key, mark, self.time_travel(t, which)));
            }
            KnobInput::Drag { dy, fine } => {
                let Some((key, mark, n)) = &mut self.stretching else { return };
                *n = fader::dragged(*n, dy, fine);
                let (key, mark, n) = (key.clone(), *mark, *n);
                let (s, g) = set(which, Some(n));
                let r = self.set_time(&key, mark, t, s, g);
                self.report(r);
            }
            KnobInput::End | KnobInput::Lane => self.end_stretching(),
            KnobInput::Reset => {
                self.end_stretching();
                let (s, g) = set(which, None);
                self.time_step(t, s, g);
            }
            KnobInput::Step { dir, fine } => {
                let n = (self.time_travel(t, which) + f32::from(dir) / if fine { 400.0 } else { 40.0 }).clamp(0.0, 1.0);
                let (s, g) = set(which, Some(n));
                self.time_step(t, s, g);
            }
        }
    }

    fn end_stretching(&mut self) {
        if self.stretching.take().is_some() {
            self.studio.end_gesture();
        }
    }

    /// One change of audio track `t`'s settings that its clips follow (a loop's window, its
    /// phase), laid out again: an undo step of its own.
    pub(super) fn audio_settings_step(&mut self, t: TrackId, what: &str, f: impl FnOnce(&mut crate::model::settings::TrackSettings)) {
        let key = self.studio.gesture(what);
        let mark = self.new_mark();
        let r = self.set_audio_settings(&key, mark, t, f);
        self.studio.end_gesture();
        self.report(r);
    }

    /// Within gesture `key`: changes `t`'s settings with `f`, keeps them under canvas mark
    /// `mark` (one undo step with the clips) and lays its clips out again.
    pub(super) fn set_audio_settings(
        &mut self,
        key: &str,
        mark: u64,
        t: TrackId,
        f: impl FnOnce(&mut crate::model::settings::TrackSettings),
    ) -> crate::studio::Res<()> {
        let old = self.settings_of(t);
        let mut s = old.clone();
        f(&mut s);
        if s == old {
            return Ok(());
        }
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        super::settings::apply_grains(&mut self.studio, &self.projects.meta.tracks);
        self.mark_settings(key, mark)?;
        let layout = self.studio.audio_track(t).ok_or("no such audio track")?.layout;
        self.studio.lay_out(key, t, layout)
    }

    /// One change of a one-shot's stretch or grain, as an undo step of its own.
    fn time_step(&mut self, t: TrackId, stretch: Option<Option<f64>>, grain: Option<Option<f64>>) {
        let key = self.studio.gesture("stretch");
        let mark = self.new_mark();
        let r = self.set_time(&key, mark, t, stretch, grain);
        self.studio.end_gesture();
        self.report(r);
    }

    /// Within gesture `key`: sets one-shot `t`'s stretch and/or grain (`Some(None)`: off /
    /// default), keeps the settings under canvas mark `mark` (one undo step with the clip's new
    /// length), and lays the clip out again: as long as the stretch says.
    pub(super) fn set_time(
        &mut self,
        key: &str,
        mark: u64,
        t: TrackId,
        stretch: Option<Option<f64>>,
        grain: Option<Option<f64>>,
    ) -> crate::studio::Res<()> {
        let old = self.settings_of(t);
        let mut s = old.clone();
        if let Some(v) = stretch {
            s.stretch = v.map(|v| v.clamp(soundcraft_mix::STRETCH_RANGE.0, soundcraft_mix::STRETCH_RANGE.1));
        }
        if let Some(v) = grain {
            s.grain = v.map(|v| v.clamp(soundcraft_mix::GRAIN_RANGE.0 * 1000.0, soundcraft_mix::GRAIN_RANGE.1 * 1000.0));
        }
        if s == old {
            return Ok(());
        }
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        super::settings::apply_grains(&mut self.studio, &self.projects.meta.tracks);
        self.mark_settings(key, mark)?;
        let layout = self.studio.audio_track(t).ok_or("no such audio track")?.layout;
        self.studio.lay_out(key, t, layout)
    }

    /// The add menu's "audio": an empty audio track on top, inspected, waiting for a file.
    pub(super) fn add_audio_track(&mut self) {
        match self.studio.action("audio-add", |s, k| s.add_audio_track(k)) {
            Ok(t) => {
                self.sync();
                self.set_tab(Channel::Audio(t.0));
            }
            Err(e) => self.report(Err(e)),
        }
    }

    fn change_audio(&mut self, what: &str, t: u64, f: impl FnOnce(&mut Layout)) {
        let r = self.studio.action(what, |s, k| s.change_audio(k, TrackId(t), f));
        self.report(r);
    }

    /// Copies the file at `path` into the project (unless copying is off) and decodes it on a
    /// worker for the session's rate; then it is placed.
    fn decode(&self, path: PathBuf, into: Option<u64>) -> Task<Message> {
        self.prepare(path, move |p, r| Message::Audio(AudioMsg::Decoded(p, into, r)))
    }

    /// [`arrive`] on a worker, then `then` (with the path given).
    fn prepare(&self, path: PathBuf, then: impl Fn(PathBuf, Result<Arrival, String>) -> Message + Send + 'static) -> Task<Message> {
        let rate = self.studio.engine.session().sample_rate.hz();
        let project = self.copy_target();
        let p = path.clone();
        Task::perform(async move { arrive(&p, project.as_deref(), rate) }, move |r| then(path.clone(), r))
    }

    /// The project folder dropped audio is copied into: none without one, or with copying off
    /// (see `crate::audio_files::copying`).
    pub(super) fn copy_target(&self) -> Option<PathBuf> {
        let store = self.projects.store.as_ref().filter(|_| !self.projects.placeholder)?;
        crate::audio_files::copying(store.prefs().copy_audio_off, self.copy_forced()).then(|| store.dir(&self.projects.meta.id))
    }

    /// Copying cannot be turned off: on a portable data folder.
    pub(super) fn copy_forced(&self) -> bool {
        self.projects.store.as_ref().is_some_and(crate::model::project::Store::portable)
    }

    /// A file arrived (`path` as dropped or chosen): a long one opens the loop dialog (unless
    /// one is open), else it is placed.
    fn arrived(&mut self, path: PathBuf, a: Arrival, into: Option<u64>) -> Task<Message> {
        let rate = self.studio.engine.session().sample_rate.hz();
        let long = a.parcel.frames().is_some_and(|f| crate::model::loop_pick::opens(i64::try_from(f).unwrap_or(i64::MAX), rate, self.studio.bar_seconds()));
        if long && self.loops.dialog.is_none() {
            return self.open_loop_for_file(path, a, into);
        }
        self.place(&a, Some(&path), into.map(TrackId), None);
        Task::none()
    }

    /// Places the file at `path` as it is (decoded here), as [`Tangents::place`] does.
    #[cfg(test)]
    pub(super) fn place_path(&mut self, path: &std::path::Path, into: Option<TrackId>) {
        let a = Arrival { path: path.to_path_buf(), copy: None, parcel: Parcel(Arc::new(Mutex::new(None))) };
        self.place(&a, None, into, None);
    }

    /// Places arrived audio on audio track `into` if it is still empty, else on the newest
    /// empty audio track, else on a new one (on top); and inspects it. `origin`: the file as
    /// dropped (kept as a note); `fit`: a loop picked from it (see `loop_dialog`), in the same
    /// undo step.
    pub(super) fn place(&mut self, a: &Arrival, origin: Option<&std::path::Path>, into: Option<TrackId>, fit: Option<crate::model::loop_pick::Fit>) {
        let path = a.path.as_path();
        let Some(s) = path.to_str() else { return };
        if let Some(d) = a.parcel.take() {
            self.studio.engine.offer_import(d);
        }
        let empty = |t: TrackId| self.audio_of(t).is_some_and(|a| a.source.is_none());
        let into = into.filter(|t| empty(*t)).or_else(|| self.studio.empty_audio_track());
        let key = self.studio.gesture("audio");
        let origin = origin.map(|p| p.display().to_string());
        // An imported file keeps its pitch as a loop when the tempo changes (see `stretching`):
        // in the same undo step.
        let r = self.studio.import_audio_into(&key, s, into).and_then(|t| {
            if let Some(f) = fit {
                self.studio.change_audio(&key, t, |l| {
                    l.mode = Mode::Loop;
                    l.bars = f.whole;
                    l.start = 0.0;
                })?;
            }
            let mark = self.new_mark();
            let root = self.studio.key().0;
            self.set_audio_settings(&key, mark, t, |s| {
                s.keep_pitch = true;
                // The key it comes into is its own (see `transpose`).
                s.transpose = Some(crate::model::settings::Transpose { key: Some(root), ..Default::default() });
                s.origin = origin;
                s.window = fit.map(|f| crate::model::settings::Window { from: f.from, bars: f.bars });
            })
            .map(|()| t)
        });
        self.studio.end_gesture();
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
                if a.layout.mode == Mode::OneShot
                    && let Some(&(start, len)) = a.clips.first()
                    && ticks >= start
                    && ticks <= start + len
                {
                    self.audio_drag = Some(AudioDrag { key: None, track: t, grab: ticks - start });
                }
            }
            AudioInput::Drag { at, free } => self.drag_one_shot(at, free),
            AudioInput::Release => {
                if self.audio_drag.take().is_some_and(|d| d.key.is_some()) {
                    self.studio.end_gesture();
                }
            }
            AudioInput::TimingWheel { dx, dy, pixels, grid } => self.timing_wheel(Item::Audio(t), dx, dy, pixels, grid),
            AudioInput::AltClick => {
                if self.audio_drag.take().is_some_and(|d| d.key.is_some()) {
                    self.studio.end_gesture();
                }
                self.timing_alt_press(Item::Audio(t));
            }
            AudioInput::Wheel { at, dx, dy, zoom, lines } => {
                // As over the drum grids: the vertical wheel scrolls time.
                let (dx, dy) = if zoom { (0.0, dy) } else { (if dx.abs() > dy.abs() { dx } else { dy }, 0.0) };
                self.wheel(at, dx, dy, zoom, lines);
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

    /// Tells the player which one-shots keep playing across wraps, and which loops (longer than
    /// the arrangement) play bar-locked (only what changed, so a track playing on is never let
    /// go of for a moment).
    pub(super) fn apply_free_run(&mut self) {
        let keep = free_tracks(&self.studio, &self.projects.meta.tracks);
        let locked = self.studio.locked_loops();
        let want: Vec<TrackId> = keep.iter().map(|k| k.0).chain(locked.iter().map(|l| l.0)).collect();
        for t in self.free_told.iter().filter(|t| !want.contains(t)) {
            self.free_run.set(*t, None);
        }
        // Audio tracks that are there, at most `MAX_TRACKS`, as many as the table has slots
        // (those that went were let go of above): there is always room.
        for (t, repeat) in &keep {
            let _ = self.free_run.set(*t, Some(*repeat));
        }
        for (t, anchor) in &locked {
            let _ = self.free_run.set_locked(*t, Some(*anchor));
        }
        self.free_told = want;
        // Piano roll parts play their window (see `parts`).
        self.apply_parts();
        self.apply_views();
        let parts = self.studio.part_windows();
        for t in self.parts_told.iter().filter(|t| !parts.iter().any(|p| p.0 == **t)) {
            self.free_run.set_part(*t, None);
        }
        for (t, w) in &parts {
            let _ = self.free_run.set_part(*t, Some(*w));
        }
        self.parts_told = parts.into_iter().map(|p| p.0).collect();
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
        self.read_stacks();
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
        // A group's channels each, as they play (see `crate::multitrack`).
        .flat_map(|(t, r)| studio.playing_tracks(t).into_iter().map(move |m| (m, r)))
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
        app.place_path(&path, None);
        app.audio.first().map(|a| a.track).unwrap_or(TrackId(0))
    }

    #[test]
    fn the_add_menu_adds_each_kind_and_an_empty_audio_track_takes_a_dropped_or_chosen_file() {
        use crate::state::Popup;
        let mut a = app();
        let names = |a: &Tangents| a.studio.engine.session().tracks.len();
        let _ = a.update(Message::Toggle(Popup::Add));
        assert_eq!(a.view.popup, Some(Popup::Add));
        let n = names(&a);
        let _ = a.update(Message::AddInstrument);
        assert_eq!((a.view.popup, a.studio.instruments().len(), names(&a)), (None, 2, n + 1), "instrument: added, the menu closes");
        let _ = a.update(Message::Toggle(Popup::Add));
        let _ = a.update(Message::AddDrumTrack);
        assert_eq!((a.view.popup, a.studio.drum_tracks().len()), (None, 2));
        let _ = a.update(Message::Toggle(Popup::Add));
        let _ = a.update(Message::AddAudio);
        assert_eq!(a.view.popup, None);
        let t = a.audio.first().map(|x| x.track).unwrap();
        let empty = a.audio_of(t).unwrap();
        assert!(empty.source.is_none() && empty.clips.is_empty(), "an empty audio track");
        assert_eq!(a.view.tab, Channel::Audio(t.0), "inspected");
        assert_eq!(a.studio.empty_audio_track(), Some(t));
        // A dropped file goes into it (no new track), named after the file.
        let rate = a.studio.engine.session().sample_rate.hz();
        let path = crate::audio_tracks::tests::wav("take.wav", 3.3, rate);
        let before = names(&a);
        a.place_path(&path, None);
        assert_eq!(names(&a), before, "no new track");
        let filled = a.audio_of(t).unwrap();
        assert!(filled.source.is_some() && filled.layout.mode == Mode::OneShot);
        assert_eq!(a.studio.engine.session().track(t).unwrap().name, "take");
        // A second drop, with no empty track left: a track of its own.
        a.place_path(&path, None);
        assert_eq!(names(&a), before + 1);
        // Undo: the second goes, then the file leaves the empty track (still there, empty).
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Undo);
        assert!(a.audio_of(t).is_some_and(|x| x.source.is_none()), "empty again");
        // "choose" in its header: the chosen file goes into that track, even with another empty one newer.
        let _ = a.update(Message::AddAudio);
        let newer = a.audio.first().map(|x| x.track).unwrap();
        assert_ne!(newer, t);
        a.place_path(&path, Some(t));
        assert!(a.audio_of(t).is_some_and(|x| x.source.is_some()) && a.audio_of(newer).is_some_and(|x| x.source.is_none()));
    }

    #[test]
    fn sixteen_tracks_build_their_view_and_the_panel_widens_without_scrolling() {
        use crate::studio::MAX_TRACKS;
        let mut a = app();
        let narrow = a.view.pane_w;
        // A wide window first: the panel takes what its strips need.
        a.view.avail_w = 1400.0;
        a.view.room = 1400.0 + narrow;
        let mut k = 0;
        while a.studio.track_count() < MAX_TRACKS {
            let _ = a.update(match k % 3 {
                0 => Message::AddInstrument,
                1 => Message::AddDrumTrack,
                _ => Message::AddAudio,
            });
            k += 1;
        }
        let _ = a.update(Message::AddDrumTrack);
        assert_eq!(a.studio.track_count(), MAX_TRACKS, "the 17th is refused");
        let _ = a.view();
        let strips = a.strip_count();
        assert_eq!(strips, MAX_TRACKS + 1);
        assert!(a.view.pane_w > narrow, "wider with sixteen ({} > {narrow})", a.view.pane_w);
        let w = crate::app::panel::strip_width(strips, a.view.pane_w);
        assert_eq!(w, 34.0, "full width strips in a wide window");
        assert!(a.view.room - a.view.pane_w >= crate::app::panel::MIN_CENTRAL_W);
        // Every drum track has its grid's layers, every lane its colour of its own.
        assert!(a.studio.drum_tracks().iter().all(|d| a.drum_caches.contains_key(&d.track)));
        let colours: std::collections::BTreeSet<String> =
            a.studio.drum_tracks().iter().map(|d| crate::ui::palette::hex(a.drum_color(d.track))).collect();
        assert_eq!(colours.len(), a.studio.drum_tracks().len());
        let colours: std::collections::BTreeSet<String> =
            (0..a.studio.instruments().len()).map(|i| crate::ui::palette::hex(a.inst_color(i))).collect();
        assert_eq!(colours.len(), a.studio.instruments().len());
        // A small window: the panel gives way to the editors' least, the strips narrow, nothing
        // overflows.
        a.view.room = 900.0;
        a.fit_pane();
        assert!((a.view.pane_w - crate::ui::theme::PANE_W).abs() < 1.0 || a.view.room - a.view.pane_w >= crate::app::panel::MIN_CENTRAL_W - 1.0);
        let w = crate::app::panel::strip_width(strips, a.view.pane_w);
        assert!(w * strips as f32 <= a.view.pane_w, "{w} × {strips} fits in {}", a.view.pane_w);
        let _ = a.view();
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
        let reopened = Tangents::with(crate::app::scoped::Scoped::into_main(a.studio), crate::app::scoped::Scoped::into_main(a.projects));
        assert_eq!((reopened.keep_of(t), reopened.free_run.mode(t)), (Some(Keep::Repeat), Some(true)));
    }

    #[test]
    fn a_one_shots_stretch_and_grain_are_undo_steps_set_its_length_reach_the_player_and_reopen() {
        use crate::app::projects::Projects;
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("tangents-stretch");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let t = add(&mut a, 7.3);
        let clip_len = |a: &Tangents| a.studio.engine.session().track(t).and_then(|x| x.clips().first().map(|c| (c.length, c.stretch))).unwrap();
        let frames = a.audio_of(t).unwrap().frames;
        assert_eq!((clip_len(&a).0, a.studio.grains_arc().get(t)), (frames, None), "off: plain speed");
        // A drag up: one undo step, the clip as long as the stretch says.
        let drag = |a: &mut Tangents, m: fn(u64, KnobInput) -> AudioMsg, dy: f32| {
            for i in [KnobInput::Begin, KnobInput::Drag { dy: dy / 2.0, fine: false }, KnobInput::Drag { dy: dy / 2.0, fine: false }, KnobInput::End]
            {
                let _ = a.update(Message::Audio(m(t.0, i)));
            }
        };
        drag(&mut a, AudioMsg::Stretch, -40.0);
        let want = audio::stretch_at(0.4 + 40.0 / fader::DRAG_RANGE_PX);
        assert!(want > 2.0 && want < 3.0, "{want}");
        assert_eq!(a.settings_of(t).stretch, Some(want));
        assert_eq!(clip_len(&a).0, (frames as f64 * want).round() as i64, "as long as stretched");
        let g = a.studio.grains_arc().get(t).unwrap();
        assert!((g.stretch - want).abs() < 1e-6 && (g.grain - 0.028).abs() < 1e-6, "the player stretches it: {g:?}");
        // The lane spans the stretched length.
        let span = a.audio_of(t).unwrap().clips[0].1;
        assert_eq!(span, a.studio.ticks_at(clip_len(&a).0));
        // Pitch leaves the length alone now (each grain is resampled).
        let _ = a.audio(AudioMsg::Pitch(t.0, 12.0));
        a.sync();
        assert_eq!(clip_len(&a), ((frames as f64 * want).round() as i64, 0.5));
        let _ = a.update(Message::Undo);
        // The grain: its own undo step; it changes no length.
        drag(&mut a, AudioMsg::Grain, 60.0);
        let ms = a.settings_of(t).grain.unwrap();
        assert!(ms < 28.0 && (a.studio.grains_arc().get(t).unwrap().grain - ms / 1000.0).abs() < 1e-6, "{ms}");
        let _ = a.update(Message::Undo);
        assert_eq!((a.settings_of(t).grain, a.settings_of(t).stretch), (None, Some(want)), "undo: the grain");
        let _ = a.update(Message::Undo);
        assert_eq!((a.settings_of(t).stretch, clip_len(&a).0, a.studio.grains_arc().get(t)), (None, frames, None), "undo: the stretch");
        let _ = a.update(Message::Redo);
        assert_eq!((a.settings_of(t).stretch, clip_len(&a).0), (Some(want), (frames as f64 * want).round() as i64), "redo");
        assert!(a.studio.grains_arc().get(t).is_some());
        // A loop does not stretch; a one-shot again does.
        let _ = a.audio(AudioMsg::SetMode(t.0, Mode::Loop));
        a.sync();
        assert_eq!(a.studio.grains_arc().get(t), None);
        let _ = a.audio(AudioMsg::SetMode(t.0, Mode::OneShot));
        a.sync();
        assert_eq!(clip_len(&a).0, (frames as f64 * want).round() as i64);
        assert!(a.studio.grains_arc().get(t).is_some());
        // Double-click: plain speed again (an undo step).
        let _ = a.update(Message::Audio(AudioMsg::Stretch(t.0, KnobInput::Reset)));
        assert_eq!((a.settings_of(t).stretch, clip_len(&a).0, a.studio.grains_arc().get(t)), (None, frames, None));
        let _ = a.update(Message::Undo);
        // Saved in the tangents file: it opens stretched.
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        assert_eq!(crate::model::settings::of(&p2.meta.tracks, t.0).stretch, Some(want));
        assert!(again.grain_of(t).is_some() && again.grains_arc().get(t).is_some(), "reopened, it stretches");
        let b = Tangents::with(again, p2);
        assert_eq!(b.audio_of(t).unwrap().layout.stretch, Some(want));
        // The apps first: their histories write until they go, then the folder.
        drop((a, b));
        drop(root);
    }

    #[test]
    fn keep_pitch_is_on_for_new_loops_an_undo_step_reaches_the_player_and_reopens() {
        use crate::app::projects::Projects;
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("tangents-keep-pitch");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let t = add(&mut a, 2.0);
        assert_eq!(a.audio_of(t).unwrap().layout.mode, Mode::Loop);
        assert!(a.settings_of(t).keep_pitch && a.studio.keeps_pitch(t), "on for a new loop");
        a.studio.settle_stretches();
        a.stretch_tick();
        let k = a.studio.stretch_table();
        assert!(k.get(t).is_some());
        assert!(a.player.handed_over().stretches.is_some_and(|h| std::sync::Arc::ptr_eq(&h, &k)), "the player has it");
        // Off: an undo step; the copy goes, the player plays by speed.
        let _ = a.audio(AudioMsg::KeepPitch(t.0));
        a.sync();
        assert!(!a.settings_of(t).keep_pitch && a.studio.stretch_table().get(t).is_none());
        assert!(a.player.handed_over().stretches.is_some_and(|h| h.get(t).is_none()));
        let _ = a.update(Message::Undo);
        assert!(a.settings_of(t).keep_pitch && a.studio.keeps_pitch(t), "undo: on again");
        let _ = a.update(Message::Redo);
        assert!(!a.studio.keeps_pitch(t), "redo: off");
        let _ = a.update(Message::Undo);
        // Saved in the tangents file: it opens keeping its pitch.
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        assert!(crate::model::settings::of(&p2.meta.tracks, t.0).keep_pitch && again.keeps_pitch(t));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_file_from_before_keep_pitch_plays_its_loops_by_speed() {
        use crate::model::settings::TrackSettings;
        let old: TrackSettings = serde_json::from_str(r#"{"phase":1.0}"#).unwrap();
        assert!(!old.keep_pitch, "absent: off, as it sounded");
        assert_eq!(serde_json::to_string(&TrackSettings { keep_pitch: true, ..TrackSettings::default() }).unwrap(), r#"{"keep_pitch":true}"#);
        assert_eq!(serde_json::to_string(&TrackSettings::default()).unwrap(), "{}");
    }

    #[test]
    fn a_tangents_file_without_keep_opens_and_keep_round_trips() {
        use crate::model::settings::{Keep, TrackSettings};
        let old: TrackSettings = serde_json::from_str(r#"{"grid":"1/16"}"#).unwrap();
        assert_eq!((old.keep, old.stretch, old.grain), (None, None, None));
        let s = TrackSettings { stretch: Some(2.5), grain: Some(12.0), ..TrackSettings::default() };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text, r#"{"stretch":2.5,"grain":12.0}"#);
        assert_eq!(serde_json::from_str::<TrackSettings>(&text).unwrap(), s);
        let s = TrackSettings { keep: Some(Keep::Once), ..TrackSettings::default() };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text, r#"{"keep":"once"}"#);
        assert_eq!(serde_json::from_str::<TrackSettings>(&text).unwrap(), s);
    }
}
