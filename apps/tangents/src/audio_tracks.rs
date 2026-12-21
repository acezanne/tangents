//! Audio tracks: a file dropped on the window becomes an audio track of its own, shown above the
//! drum tracks (newest on top), with its own mixer strip.
//!
//! Everything about an audio track is in the session, so it saves, plays, bounces and undoes with
//! the rest: the file is a source of the session (written into the project's `Audio Files` folder
//! when the project is saved), and the track's clips say how it plays (see [`crate::model::audio`]):
//!
//! - a **loop** is a row of clips, one per repetition, from its start to the arrangement's end,
//!   each `bars` cycles long and sharing one loop id; their vari-speed fits the file to that
//!   length at the current tempo, so a tempo change lays them out again;
//! - a **one-shot** is one clip at its start, as long as the file at its own speed (times its
//!   pitch's vari-speed). It may run past the arrangement's end: playback and the bounce stop at
//!   the end (the loop restarts it with the arrangement).
//!
//! Reading an audio track back from its clips gives its mode, start, loop length and pitch, so an
//! undo or a reopened project needs nothing else. Every change lays the clips out again with the
//! engine's `clip.lay_out` (one command per track, an undo step with the rest of the gesture).

use crate::model::audio::{self, Mode};
use crate::studio::{Res, Studio};
use serde_json::{Value, json};
use soundcraft_engine::model::{SourceId, TrackId, TrackKind};

/// An audio track as shown.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioTrack {
    pub track: TrackId,
    /// Its file (none if the track has no clip).
    pub source: Option<SourceId>,
    /// The file's length in frames at the session's rate.
    pub frames: i64,
    pub layout: Layout,
    /// The file's audio is not there (the project was opened without it).
    pub missing: bool,
    /// The clips as laid out: (start, length) in ticks.
    pub clips: Vec<(i64, i64)>,
}

/// How an audio track plays, in musical terms (so it survives a tempo or meter change).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub mode: Mode,
    /// Where it starts, in bars from the arrangement's start.
    pub start: f64,
    /// A loop's length in bars.
    pub bars: f64,
    /// A one-shot's pitch shift (vari-speed), in semitones.
    pub semitones: f32,
    /// A one-shot's time stretch (its length over the file's; see `Studio::set_grains`): its
    /// length no longer follows its pitch. None: vari-speed.
    pub stretch: Option<f64>,
    /// A loop's window into its file (from bar, bars; none: all of it) and bar phase (see
    /// `settings::TrackSettings::phase`), from the track's settings (`Studio::set_loop_extras`).
    pub window: Option<(f64, f64)>,
    pub phase: Option<f64>,
}

/// A loop's extras, kept from the settings (see [`Layout`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopExtra {
    pub window: Option<(f64, f64)>,
    pub phase: Option<f64>,
}

/// `window` within a file `whole` bars long: from a whole bar, at least half a bar, inside it.
pub fn window_in(window: Option<(f64, f64)>, whole: f64) -> (f64, f64) {
    match window {
        None => (0.0, whole),
        Some((from, bars)) => {
            // At least a sixteenth note (the part editor's shortest loop).
            let bars = bars.clamp((1.0 / 16.0_f64).min(whole), whole);
            (from.clamp(0.0, (whole - bars).max(0.0)), bars)
        }
    }
}

impl Default for Layout {
    fn default() -> Self {
        Layout { mode: Mode::OneShot, start: 0.0, bars: 1.0, semitones: 0.0, stretch: None, window: None, phase: None }
    }
}

/// Bars rounded to a 96th, so reading a length back from samples gives the bars it was set to.
fn tidy(bars: f64) -> f64 {
    (bars * 96.0).round() / 96.0
}

impl Studio {
    /// The audio tracks, top to bottom as shown: the newest first.
    pub fn audio_tracks(&self) -> Vec<AudioTrack> {
        let s = self.engine.session();
        // A group (a multitrack take, see `crate::multitrack`) is one; its channels are not shown.
        let mut out: Vec<AudioTrack> = s
            .tracks
            .iter()
            .filter(|t| matches!(t.kind, TrackKind::Audio | TrackKind::Folder) && !crate::multitrack::is_member(t))
            .map(|t| self.read_audio(t.id))
            .collect();
        out.reverse();
        out
    }

    pub fn is_audio_track(&self, t: TrackId) -> bool {
        self.engine.session().track(t).is_some_and(|t| matches!(t.kind, TrackKind::Audio | TrackKind::Folder))
    }

    /// The audio tracks as they play: every audio track but the groups, each group's channels
    /// instead (see `crate::multitrack`).
    pub fn sounding_audio(&self) -> Vec<AudioTrack> {
        let s = self.engine.session();
        s.tracks.iter().filter(|t| t.kind == TrackKind::Audio).map(|t| self.read_audio(t.id)).collect()
    }

    /// Audio track `t`, read from its clips.
    pub fn audio_track(&self, t: TrackId) -> Option<AudioTrack> {
        self.is_audio_track(t).then(|| self.read_audio(t))
    }

    fn read_audio(&self, t: TrackId) -> AudioTrack {
        // A group plays as its first channel does (they all play alike): read from it.
        if self.is_group(t) {
            let members = self.members(t);
            let missing = members.iter().any(|m| self.read_audio(*m).missing);
            return match members.first() {
                Some(m) => AudioTrack { track: t, missing, ..self.read_audio(*m) },
                None => AudioTrack { track: t, source: None, frames: 0, layout: Layout::default(), missing: false, clips: Vec::new() },
            };
        }
        let s = self.engine.session();
        let tpb = self.ticks_per_bar() as f64;
        let clips: Vec<_> = s.track(t).map(|tr| tr.clips().iter().filter(|c| c.is_audio()).cloned().collect()).unwrap_or_default();
        let source = clips.first().and_then(|c| c.source());
        let frames = source.and_then(|id| s.source(id)).map_or(0, |x| i64::try_from(x.frames).unwrap_or(0));
        let missing = source.is_some_and(|id| s.pool.get(id).is_none());
        let ticks: Vec<(i64, i64)> = clips
            .iter()
            .map(|c| {
                let a = self.ticks_at(c.start);
                (a, self.ticks_at(c.start.saturating_add(c.length)) - a)
            })
            .collect();
        // Kept for a loop too, so it stretches again as a one-shot.
        let stretch = self.grain_of(t).map(|g| g.stretch);
        let extra = self.loop_extra(t);
        let layout = match clips.first() {
            None => Layout::default(),
            Some(first) => {
                let start = tidy(ticks[0].0 as f64 / tpb);
                if first.loop_id.is_some() {
                    // The first tile is whole (only the last is cut at the end).
                    let bars = tidy(self.loop_bars_from(first.stretch, frames).unwrap_or(ticks[0].1 as f64 / tpb));
                    Layout { mode: Mode::Loop, start, bars, semitones: 0.0, stretch, window: extra.window, phase: extra.phase }
                } else {
                    Layout {
                        mode: Mode::OneShot,
                        start,
                        bars: 1.0,
                        semitones: audio::semitones_of(first.stretch),
                        stretch,
                        window: extra.window,
                        phase: extra.phase,
                    }
                }
            }
        };
        AudioTrack { track: t, source, frames, layout, missing, clips: ticks }
    }

    /// A loop's length in bars from its tiles' vari-speed: the file at that speed.
    fn loop_bars_from(&self, stretch: f64, frames: i64) -> Option<f64> {
        if frames <= 0 || !stretch.is_finite() {
            return None;
        }
        let len = (frames as f64 * stretch).round() as i64;
        let bar = self.samples_at(self.ticks_per_bar()).max(1);
        Some(len as f64 / bar as f64)
    }

    /// The seconds of a bar at the tempo now.
    pub fn bar_seconds(&self) -> f64 {
        let (num, den) = self.meter();
        60.0 / self.bpm().max(1.0) * f64::from(num) * 4.0 / f64::from(den.max(1))
    }

    /// Every audio track's layout, to lay them out again after the tempo, the meter or the
    /// arrangement's length change ([`Studio::lay_out_all`]).
    pub(crate) fn audio_layouts(&self) -> Vec<(TrackId, Layout)> {
        self.audio_tracks().into_iter().filter(|a| a.source.is_some()).map(|a| (a.track, a.layout)).collect()
    }

    pub(crate) fn lay_out_all(&mut self, key: &str, layouts: &[(TrackId, Layout)]) -> Res<()> {
        for (t, l) in layouts {
            self.lay_out(key, *t, *l)?;
        }
        Ok(())
    }

    /// Lays audio track `t`'s clips out for `layout` (see the module text).
    pub fn lay_out(&mut self, key: &str, t: TrackId, layout: Layout) -> Res<()> {
        // A group: every channel alike.
        if self.is_group(t) {
            for m in self.members(t) {
                self.lay_out(key, m, layout)?;
            }
            return Ok(());
        }
        let a = self.audio_track(t).ok_or("no such audio track")?;
        let source = a.source.ok_or("the audio track has no file")?;
        let frames = a.frames.max(1);
        let tpb = self.ticks_per_bar();
        let end = self.total_ticks();
        let start = ((layout.start * tpb as f64).round() as i64).clamp(0, (end - 1).max(0));
        let clips: Vec<Value> = match layout.mode {
            Mode::Loop => {
                let whole = layout.bars.clamp(0.5, audio::MAX_FILE_BARS);
                let whole_ticks = ((whole * tpb as f64).round() as i64).max(1);
                let stretch = (self.samples_at(whole_ticks) as f64 / frames as f64).max(1e-6);
                let (from, bars) = window_in(layout.window, whole);
                let len = ((bars * tpb as f64).round() as i64).max(1);
                // Source frames `ticks` into the file at its speed.
                let frames_in = |ticks: i64| (self.samples_at(ticks) as f64 / stretch).round() as i64;
                let skip = frames_in((from * tpb as f64).round() as i64);
                let clip = |at: i64, ticks: i64, into: i64| {
                    let a = self.samples_at(at);
                    json!({"source": source.0, "start": a, "length": (self.samples_at(at + ticks) - a).max(1), "offset": skip + frames_in(into), "stretch": stretch, "loop": true})
                };
                if len > end {
                    // Longer than the arrangement: one clip, bar-locked (`Studio::locked_loops`).
                    vec![clip(if layout.phase.is_some() { 0 } else { start }, len, 0)]
                } else {
                    match layout.phase {
                        // Its window on the bars `phase` + every loop length: tiles from there,
                        // and the end of one before it from the start.
                        Some(p) => {
                            let p = ((p * tpb as f64).round() as i64).rem_euclid(len);
                            let mut out = if p > 0 { vec![clip(0, p.min(end), len - p)] } else { Vec::new() };
                            out.extend(audio::tiles(p, len, end).into_iter().map(|(at, ticks)| clip(at, ticks, 0)));
                            out
                        }
                        None => audio::tiles(start, len, end).into_iter().map(|(at, ticks)| clip(at, ticks, 0)).collect(),
                    }
                }
            }
            Mode::OneShot => {
                let stretch = audio::stretch_for(layout.semitones);
                // Time-stretched, its pitch leaves its length alone.
                let length = ((frames as f64 * layout.stretch.unwrap_or(stretch)).round() as i64).max(1);
                vec![json!({"source": source.0, "start": self.samples_at(start), "length": length, "stretch": stretch})]
            }
        };
        self.merged(key, "clip.lay_out", &json!({"track": t.0, "clips": clips})).map(drop)
    }

    /// Imports the audio file at `path` as a new audio track (on top), a loop if its length is
    /// near whole cycles at the tempo now, else a one-shot; both from the arrangement's start.
    /// Audio decoded off the UI thread for this file can be handed over first
    /// (`Engine::offer_import`). Returns the track.
    pub fn import_audio(&mut self, key: &str, path: &str) -> Res<TrackId> {
        self.import_audio_into(key, path, None)
    }

    /// [`Studio::import_audio`] into audio track `into` if given (an empty one, from the add
    /// menu: it takes the file's name), else a new track.
    pub fn import_audio_into(&mut self, key: &str, path: &str, into: Option<TrackId>) -> Res<TrackId> {
        let mut p = json!({"path": path, "at": 0});
        if let Some(t) = into {
            if self.audio_track(t).is_none_or(|a| a.source.is_some()) {
                return Err("that audio track has a file already".into());
            }
            p["track"] = json!(t.0);
        } else {
            self.room_for_a_track()?;
        }
        let v = self.merged(key, "file.import_audio", &p)?;
        let first = v["imported"].get(0).cloned().unwrap_or(Value::Null);
        let t = TrackId(first["track"].as_u64().ok_or("file.import_audio placed no track")?);
        let frames = first["frames"].as_f64().unwrap_or(0.0);
        let seconds = frames / f64::from(self.engine.session().sample_rate.hz().max(1));
        if into.is_some() {
            let stem = std::path::Path::new(path).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("audio").to_string();
            self.merged(key, "track.rename", &json!({"track": t.0, "name": stem}))?;
        }
        // A new track listens to nothing (a dropped file is not an input to monitor).
        self.merged(key, "mix.input_monitor", &json!({"tracks": [t.0], "value": false}))?;
        let layout = match audio::loop_bars(seconds, self.bar_seconds()) {
            Some(bars) => Layout { mode: Mode::Loop, bars, ..Layout::default() },
            None => Layout::default(),
        };
        self.lay_out(key, t, layout)?;
        Ok(t)
    }

    /// Changes audio track `t`'s layout with `f` and lays it out again.
    pub fn change_audio(&mut self, key: &str, t: TrackId, f: impl FnOnce(&mut Layout)) -> Res<()> {
        let mut l = self.audio_track(t).ok_or("no such audio track")?.layout;
        let before = l;
        f(&mut l);
        if l == before {
            return Ok(());
        }
        self.lay_out(key, t, l)
    }

    /// Loop or one-shot. A loop made from a one-shot takes the nearest length to the file's at
    /// the tempo now (½ bar at least).
    pub fn set_audio_mode(&mut self, key: &str, t: TrackId, mode: Mode) -> Res<()> {
        let a = self.audio_track(t).ok_or("no such audio track")?;
        let seconds = a.frames as f64 / f64::from(self.engine.session().sample_rate.hz().max(1));
        let natural = seconds / self.bar_seconds().max(1e-6);
        let bars = audio::loop_bars(seconds, self.bar_seconds()).unwrap_or(if natural < 0.75 {
            0.5
        } else {
            natural.round().clamp(1.0, audio::MAX_SET_BARS)
        });
        self.change_audio(key, t, |l| {
            if l.mode != mode {
                l.mode = mode;
                if mode == Mode::Loop {
                    l.bars = bars;
                    l.start = l.start.floor();
                }
            }
        })
    }

    /// A new audio track without a file (on top), to drop or choose one into, or record into.
    pub fn add_audio_track(&mut self, key: &str) -> Res<TrackId> {
        self.room_for_a_track()?;
        let v = self.merged(key, "track.new", &json!({"kind": "audio", "format": "stereo", "name": "audio"}))?;
        let t = TrackId(v["tracks"][0].as_u64().ok_or("track.new returned no track")?);
        self.merged(key, "mix.input_monitor", &json!({"tracks": [t.0], "value": false}))?;
        self.basics_for_new(key, t)?;
        Ok(t)
    }

    /// Each loop's extras (from the track settings): its window and phase. Needs a lay-out to
    /// take effect ([`Studio::lay_out`]).
    pub fn set_loop_extras(&mut self, extras: impl IntoIterator<Item = (TrackId, LoopExtra)>) {
        self.loop_extras = extras.into_iter().collect();
    }

    pub fn loop_extra(&self, t: TrackId) -> LoopExtra {
        // A group's channel: the group's.
        self.loop_extras.get(&t).or_else(|| self.loop_extras.get(&self.shown_as(t))).copied().unwrap_or_default()
    }

    /// The loops longer than the arrangement, which play bar-locked on the free clock (see
    /// `soundcraft_mix::FreeRun::set_locked`), each with its anchor: where its window begins.
    /// (A group's channels each, as they play; see `crate::multitrack`.)
    pub fn locked_loops(&self) -> Vec<(TrackId, i64)> {
        let end = self.total_ticks();
        let tpb = self.ticks_per_bar() as f64;
        self.sounding_audio()
            .into_iter()
            .filter(|a| a.layout.mode == Mode::Loop && a.source.is_some())
            .filter_map(|a| {
                let (_, bars) = window_in(a.layout.window, a.layout.bars);
                ((bars * tpb).round() as i64 > end).then(|| {
                    let at = a.layout.phase.map_or(a.clips.first().map_or(0, |c| c.0), |p| (p * tpb).round() as i64);
                    (a.track, self.samples_at(at))
                })
            })
            .collect()
    }

    /// Where a loop's window begins, as drawn: whole windows (start, ticks) from at or before
    /// the arrangement's start to its end (one past it when longer than the arrangement).
    pub fn loop_parts(&self, a: &AudioTrack) -> Vec<(i64, i64)> {
        let tpb = self.ticks_per_bar() as f64;
        let end = self.total_ticks();
        let (_, bars) = window_in(a.layout.window, a.layout.bars);
        let len = ((bars * tpb).round() as i64).max(1);
        let first = match a.layout.phase {
            Some(p) => {
                let p = (p * tpb).round() as i64;
                p - len * (p as f64 / len as f64).ceil() as i64
            }
            None => a.clips.first().map_or(0, |c| c.0),
        };
        let mut out = Vec::new();
        let mut at = first;
        while at < end && out.len() < 512 {
            out.push((at, len));
            at += len;
        }
        out
    }

    /// A recorded take (the file at `path`) becomes audio track `t`'s audio, laid out by
    /// `layout` (a loop of its bars). What it had before stays in the session's files, so an
    /// undo brings it back. Its input stops being heard: it plays the take.
    pub fn place_take(&mut self, key: &str, t: TrackId, path: &str, layout: Layout) -> Res<()> {
        if self.audio_track(t).ok_or("no such audio track")?.source.is_some() {
            self.merged(key, "clip.lay_out", &json!({"track": t.0, "clips": []}))?;
        }
        self.merged(key, "file.import_audio", &json!({"path": path, "at": 0, "track": t.0}))?;
        self.merged(key, "mix.input_monitor", &json!({"tracks": [t.0], "value": false}))?;
        self.lay_out(key, t, layout)
    }

    /// The newest audio track without a file, if any: where a dropped file goes.
    pub fn empty_audio_track(&self) -> Option<TrackId> {
        self.audio_tracks().into_iter().find(|a| a.source.is_none() && !self.is_group(a.track)).map(|a| a.track)
    }

    pub fn remove_audio_track(&mut self, key: &str, t: TrackId) -> Res<()> {
        if !self.is_audio_track(t) {
            return Err("not an audio track".into());
        }
        // A group goes with its channels.
        let mut all = vec![t.0];
        all.extend(self.members(t).iter().map(|m| m.0));
        self.merged(key, "track.delete", &json!({"tracks": all})).map(drop)
    }
}

/// Made-up audio for `--smoke`, the screenshots and the tests: no files are shipped.
pub mod fixtures {
    use crate::studio::Res;

    /// `seconds` of a beat at `bpm`: a soft kick on every beat, a tick on the off-beats, a low hum.
    pub fn beat(seconds: f64, rate: u32, bpm: f64) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        let beat = (60.0 / bpm * f64::from(rate)) as usize;
        let half = beat / 2;
        (0..n)
            .map(|i| {
                let (k, h) = (i % beat.max(1), (i + half) % beat.max(1));
                let t = k as f32 / rate as f32;
                let kick = if k < beat / 2 {
                    (t * 2.0 * std::f32::consts::PI * (48.0 + 90.0 * (-t * 30.0).exp())).sin() * (-t * 9.0).exp() * 0.8
                } else {
                    0.0
                };
                let tick = if h < 900 { noise(i) * (-(h as f32) / 140.0).exp() * 0.35 } else { 0.0 };
                kick + tick + (i as f32 * 0.0123).sin() * 0.03
            })
            .collect()
    }

    /// `seconds` of something like wind and far voices: filtered noise that swells and fades.
    pub fn field(seconds: f64, rate: u32) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        let mut lp = 0.0f32;
        (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                lp += (noise(i) - lp) * 0.04;
                let swell = 0.35 + 0.3 * (t * 0.7).sin() * (t * 0.23).sin() + 0.25 * ((t * 1.9).sin().max(0.0)).powi(6);
                let fade = (t / 0.8).min(1.0) * ((seconds as f32 - t) / 1.5).clamp(0.0, 1.0);
                lp * 2.2 * swell * fade
            })
            .collect()
    }

    /// A number in -1..1 that looks random, from `i`.
    fn noise(i: usize) -> f32 {
        let mut x = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        x ^= x >> 31;
        x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^= x >> 29;
        (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }

    /// A 16-bit mono WAV file.
    pub fn write_wav(path: &std::path::Path, samples: &[f32], rate: u32) -> Res<()> {
        let data: Vec<u8> = samples.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
        let len = u32::try_from(data.len()).map_err(|_| "too long for a wav".to_string())?;
        let mut b = Vec::with_capacity(data.len() + 44);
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
        b.extend_from_slice(&data);
        std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
pub mod tests {
    use super::Layout;
    use crate::model::audio::Mode;
    use crate::studio::Studio;
    use soundcraft_engine::model::TrackId;

    /// A mono WAV of `seconds` (clicks on the beat at 120 bpm) in a temp dir.
    /// (The folder goes when the file returned is dropped.)
    pub fn wav(name: &str, seconds: f64, rate: u32) -> crate::tempdir::TempFile {
        let path = crate::tempdir::TempFile::new("tangents-audio", name);
        super::fixtures::write_wav(&path, &super::fixtures::beat(seconds, rate, 120.0), rate).unwrap();
        path
    }

    fn import(s: &mut Studio, path: &std::path::Path) -> TrackId {
        s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap())).unwrap()
    }

    #[test]
    fn a_bar_long_file_is_a_loop_over_the_arrangement_and_a_long_one_a_one_shot() {
        let mut s = Studio::new().unwrap();
        s.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
        let rate = s.engine.session().sample_rate.hz();
        let l = import(&mut s, &wav("beat.wav", 2.0, rate));
        let a = s.audio_track(l).unwrap();
        assert_eq!((a.layout.mode, a.layout.bars, a.layout.start), (Mode::Loop, 1.0, 0.0));
        let tpb = s.ticks_per_bar();
        assert_eq!(a.clips, (0..4).map(|i| (i * tpb, tpb)).collect::<Vec<_>>(), "one tile a bar, to the end");
        let o = import(&mut s, &wav("field.wav", 11.0, rate));
        let b = s.audio_track(o).unwrap();
        assert_eq!((b.layout.mode, b.clips.len()), (Mode::OneShot, 1));
        assert!(b.clips[0].1 > s.total_ticks(), "it runs past the end at its own speed");
        assert_eq!(s.audio_tracks().iter().map(|a| a.track).collect::<Vec<_>>(), vec![o, l], "newest on top");
        assert!(s.instruments().iter().all(|i| i.track != o) && !s.is_drum_track(o));
        // One undo step each: the newest goes.
        s.undo().unwrap();
        assert_eq!(s.audio_tracks().len(), 1);
    }

    #[test]
    fn loops_follow_the_tempo_the_length_and_their_own_length() {
        let mut s = Studio::new().unwrap();
        s.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let rate = s.engine.session().sample_rate.hz();
        let t = import(&mut s, &wav("beat.wav", 2.0, rate));
        s.action("tempo", |s, k| s.set_tempo(k, 100.0)).unwrap();
        let a = s.audio_track(t).unwrap();
        assert_eq!((a.layout.mode, a.layout.bars, a.clips.len()), (Mode::Loop, 1.0, 2), "still a bar a tile");
        let bar = s.samples_at(s.ticks_per_bar());
        let clip = s.engine.session().track(t).unwrap().clips()[0].clone();
        assert!((clip.length - bar).abs() <= 1 && (clip.stretch - 1.2).abs() < 1e-3, "slower: stretched to the bar ({})", clip.stretch);
        s.action("plus", |s, k| s.duplicate_last_bar(k).map(drop)).unwrap();
        assert_eq!(s.audio_track(t).unwrap().clips.len(), 3, "the loop goes on into a new bar");
        s.action("x", |s, k| s.change_audio(k, t, |l| l.bars = 2.0)).unwrap();
        let tpb = s.ticks_per_bar();
        assert_eq!(s.audio_track(t).unwrap().clips, vec![(0, 2 * tpb), (2 * tpb, tpb)], "two bars, the last cut");
        s.action("meter", |s, k| s.set_meter(k, 3, 4)).unwrap();
        assert_eq!(s.audio_track(t).unwrap().layout.bars, 2.0, "a meter change keeps the bars");
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!(s.audio_track(t).unwrap().layout.bars, 1.0);
    }

    #[test]
    fn a_one_shot_keeps_its_speed_and_pitch_is_varispeed() {
        let mut s = Studio::new().unwrap();
        let rate = s.engine.session().sample_rate.hz();
        let t = import(&mut s, &wav("words.wav", 5.0, rate));
        let frames = s.audio_track(t).unwrap().frames;
        let len = |s: &Studio| s.engine.session().track(t).unwrap().clips()[0].length;
        assert_eq!(len(&s), frames);
        s.action("tempo", |s, k| s.set_tempo(k, 90.0)).unwrap();
        assert_eq!(len(&s), frames, "the tempo does not touch a one-shot");
        s.action("pitch", |s, k| s.change_audio(k, t, |l| l.semitones = 12.0)).unwrap();
        assert_eq!((len(&s), s.audio_track(t).unwrap().layout.semitones), (frames / 2, 12.0), "an octave up: half as long");
        s.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
        s.action("move", |s, k| s.change_audio(k, t, |l| l.start = 2.0)).unwrap();
        assert_eq!(s.audio_track(t).unwrap().layout.start, 2.0);
        s.action("bars", |s, k| s.set_bars(k, 3)).unwrap();
        assert_eq!(s.audio_track(t).unwrap().layout.start, 2.0, "still inside: stays");
        assert_eq!(s.audio_track(t).unwrap().clips[0].0, 2 * s.ticks_per_bar());
        // To a loop and back.
        s.action("mode", |s, k| s.set_audio_mode(k, t, Mode::Loop)).unwrap();
        let a = s.audio_track(t).unwrap();
        assert_eq!((a.layout.mode, a.layout.bars), (Mode::Loop, 2.0), "5 s at 90 bpm is 1.875 bars: the nearest, 2");
        s.action("mode", |s, k| s.set_audio_mode(k, t, Mode::OneShot)).unwrap();
        // A loop has no pitch of its own (it is fitted to the tempo): back as a one-shot, none.
        assert_eq!(
            s.audio_track(t).unwrap().layout,
            Layout { mode: Mode::OneShot, start: 2.0, bars: 1.0, semitones: 0.0, stretch: None, window: None, phase: None }
        );
    }

    #[test]
    fn audio_tracks_save_reopen_bounce_and_survive_a_missing_file() {
        let mut s = Studio::new().unwrap();
        s.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
        let rate = s.engine.session().sample_rate.hz();
        let t = import(&mut s, &wav("beat.wav", 2.0, rate));
        let dir = crate::tempdir::TempDir::new("tangents-audio-save");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.scraft");
        s.save(&path).unwrap();
        assert!(std::fs::read_dir(dir.join("Audio Files")).unwrap().count() >= 1, "the file is copied into the project");
        let back = Studio::open(&path).unwrap();
        assert_eq!(back.audio_tracks(), s.audio_tracks(), "reopened equal");
        let mut loud = back;
        loud.action("mute drums", |s, k| {
            let d = s.drums;
            s.set_mute(k, d, true)
        })
        .unwrap();
        let wav_out = dir.join("bounce.wav");
        let peak = loud.bounce(&wav_out).unwrap();
        assert!(peak > -12.0, "the loop is in the bounce ({peak} dBFS)");
        // The audio gone: the project still opens, the track says so and stays.
        std::fs::remove_dir_all(dir.join("Audio Files")).unwrap();
        let gone = Studio::open(&path).unwrap();
        let a = gone.audio_track(t).unwrap();
        assert!(a.missing && a.layout.mode == Mode::Loop && a.clips.len() == 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
