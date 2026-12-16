//! "extract melody to shape", "extract bass to canvas" and "extract drums": notes from an audio
//! track's sound, from the track header's popup (see `crate::extract` for the analysis).
//!
//! The sounding part of the track (a loop's window, a one-shot's file) is mixed to mono here and
//! analysed on a thread of its own; the status bar says "extracting…" meanwhile. What comes back
//! is placed where the track plays it, snapped as the popup says (remembered in the tangents
//! file), and added in one undo step:
//!
//! - a melody becomes canvas shapes on a new instrument track named after the source ("… melody"),
//!   which the canvas renders into its notes (see `crate::extract::shapes_of`);
//! - a sung bass line the same ("… bass"), found syllable by syllable (`crate::extract::bass`):
//!   every note kept when snapping (one snapped onto another's grid line moves to the next), a
//!   shape per run of touching notes, so each renders exactly as found;
//! - either is retuned first and moved by the popup's octave (auto: a bass line into c2-b2, a
//!   melody as sung; see `crate::extract::retune`);
//! - drums become a new drum track ("drums N", the default kit, as the add menu makes it), its
//!   kick, snare and hat rows holding the hits at their velocities.
//!
//! Either needs room for one more track; the source track stays as it is and keeps playing.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::audio_tracks::window_in;
use crate::extract::{self, Place, Snapping, bass, drums, melody};
use crate::model::audio::Mode;
use crate::model::render::ScaleMap;
use crate::state::Popup;
use crate::studio::Res;
use crate::ui::menu::{self, caption};
use crate::ui::theme;
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Melody,
    Bass,
    Drums,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractMsg {
    /// Snap to the grid on or off.
    Grid,
    /// Snap a melody to the scale on or off.
    Scale,
    /// The octaves a melody or bass line moves (none: auto).
    Octave(Option<i8>),
    /// Extract from audio track (id).
    Run(u64, Kind),
    /// A group's source (see `crate::multitrack`): the whole group (none), or one of its
    /// channels (its track).
    From(u64, Option<u64>),
}

/// What the analysis found.
enum Found {
    Melody(Vec<melody::Note>),
    Drums(Vec<drums::Hit>),
}

/// An extraction under way.
pub struct Job {
    kind: Kind,
    /// The source track's name.
    name: String,
    place: Place,
    done: Arc<Mutex<Option<Found>>>,
}

#[derive(Default)]
pub struct ExtractState {
    pub job: Option<Job>,
    /// A group's source as picked in its popup: (group, channel track); none, or another
    /// group's: the whole group.
    pub from: Option<(u64, u64)>,
}

impl ExtractState {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

/// The sounding part of audio track `t` (mono) at its file's rate, where it plays, and the track's
/// name.
///
/// A group (see `crate::multitrack`): its whole sum through its channels' levels, mutes and
/// solos (`from` none), or channel `from` alone.
pub fn sounding(studio: &crate::studio::Studio, t: TrackId, from: Option<TrackId>) -> Res<(Vec<f32>, u32, Place, String)> {
    let a = studio.audio_track(t).ok_or("not an audio track")?;
    let s = studio.engine.session();
    let name = s.track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase());
    let summed;
    let (chans, rate): (&[Vec<f32>], u32) = if studio.is_group(t) {
        let one = from.filter(|m| studio.members(t).contains(m));
        match one {
            Some(m) => {
                let src = studio.audio_track(m).and_then(|x| x.source).and_then(|id| s.pool.get(id)).ok_or("this channel has no audio")?;
                (&src.buffer.channels, src.buffer.sample_rate)
            }
            None => {
                let (mono, rate) = studio.group_sum(t).ok_or("this group has no audio")?;
                summed = [mono];
                (&summed, rate)
            }
        }
    } else {
        let src = a.source.and_then(|id| s.pool.get(id)).ok_or("this track has no audio")?;
        (&src.buffer.channels, src.buffer.sample_rate)
    };
    let len = chans.iter().map(Vec::len).max().unwrap_or(0);
    if len == 0 {
        return Err("this track has no audio".into());
    }
    let total = studio.total_ticks();
    let tpb = studio.ticks_per_bar() as f64;
    let (from, to, at, ticks, semitones) = match a.layout.mode {
        Mode::Loop => {
            let (w0, wb) = window_in(a.layout.window, a.layout.bars);
            let whole = a.layout.bars.max(1e-9);
            let f0 = (w0 / whole * len as f64).round() as usize;
            let f1 = (((w0 + wb) / whole * len as f64).round() as usize).clamp(f0, len);
            (f0, f1, studio.loop_parts(&a).iter().map(|p| p.0).collect(), wb * tpb, 0.0)
        }
        Mode::OneShot => {
            let (start, length) = a.clips.first().copied().ok_or("this track has no audio")?;
            (0, len, vec![start], length as f64, f64::from(a.layout.semitones))
        }
    };
    let n = to - from;
    if n == 0 {
        return Err("this track has no audio".into());
    }
    let k = chans.len().max(1) as f32;
    let mono: Vec<f32> = (from..to).map(|i| chans.iter().map(|c| c.get(i).copied().unwrap_or(0.0)).sum::<f32>() / k).collect();
    let place = Place { at, frames: n as f64, ticks_per_frame: ticks / n as f64, total, semitones };
    Ok((mono, rate, place, name))
}

impl Tangents {
    pub(super) fn extract_msg(&mut self, m: ExtractMsg) {
        let meta = &self.projects.meta;
        let (grid, scale) = (meta.extract_grid, meta.extract_scale);
        match m {
            ExtractMsg::Grid => self.projects.set_extract_snap(!grid, scale),
            ExtractMsg::Scale => self.projects.set_extract_snap(grid, !scale),
            ExtractMsg::Octave(o) => self.projects.set_extract_octave(o),
            ExtractMsg::Run(t, kind) => {
                self.view.popup = None;
                self.start_extract(TrackId(t), kind);
            }
            ExtractMsg::From(t, m) => self.extract.from = m.map(|m| (t, m)),
        }
    }

    /// Starts the analysis of track `t` (one at a time), if there is room for the track it makes.
    fn start_extract(&mut self, t: TrackId, kind: Kind) {
        if self.extract.job.is_some() {
            self.status = Some(("still extracting…".into(), Instant::now()));
            return;
        }
        if let Err(e) = self.studio.room_for_a_track() {
            self.status = Some((format!("no room for another track ({e})"), Instant::now()));
            return;
        }
        let from = self.extract.from.filter(|f| f.0 == t.0).map(|f| TrackId(f.1));
        let (mono, rate, place, name) = match sounding(&self.studio, t, from) {
            Ok(x) => x,
            Err(e) => {
                self.status = Some((e, Instant::now()));
                return;
            }
        };
        let done: Arc<Mutex<Option<Found>>> = Arc::default();
        let out = Arc::clone(&done);
        let spawned = std::thread::Builder::new().name("tangents-extract".into()).spawn(move || {
            let found = match kind {
                Kind::Melody => Found::Melody(melody::melody(&mono, rate)),
                Kind::Bass => Found::Melody(bass::bass(&mono, rate)),
                Kind::Drums => Found::Drums(drums::hits(&mono, rate)),
            };
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
        });
        match spawned {
            Ok(_) => {
                self.extract.job = Some(Job { kind, name, place, done });
                self.status = Some(("extracting…".into(), Instant::now()));
            }
            Err(e) => self.report(Err(format!("extract: {e}"))),
        }
    }

    /// Upkeep: an analysis that is done is added (one undo step), and the status says what came.
    pub(super) fn extract_tick(&mut self) {
        let Some(job) = &self.extract.job else { return };
        let found = job.done.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(found) = found else {
            // Still at it: keep saying so.
            self.status = Some(("extracting…".into(), Instant::now()));
            return;
        };
        let Some(job) = self.extract.job.take() else { return };
        let line = match found {
            Found::Melody(notes) => self.add_melody(&job, &notes),
            Found::Drums(hits) => self.add_drums(&job, &hits),
        };
        match line {
            Ok(line) => self.status = Some((line, Instant::now())),
            Err(e) => self.report(Err(e)),
        }
        self.sync();
    }

    /// The snapping the popup says, on the project's grid and scale (a new track has no own).
    fn snapping_parts(&self) -> (crate::model::grid::Steps, ScaleMap) {
        let (root, mode) = self.studio.key();
        (self.view.grid.steps_in(self.studio.ticks_per_bar()), ScaleMap::new(root, &mode))
    }

    /// A melody or a bass line (`job.kind`) as shapes on a new instrument track.
    fn add_melody(&mut self, job: &Job, found: &[melody::Note]) -> Res<String> {
        let is_bass = job.kind == Kind::Bass;
        let (what, line, gesture) =
            if is_bass { ("extract bass to canvas", "bass", "extract-bass") } else { ("extract melody to shape", "melody", "extract-melody") };
        let (steps, scale) = self.snapping_parts();
        let meta = &self.projects.meta;
        let snap = Snapping { steps, grid: meta.extract_grid, scale: &scale, in_scale: meta.extract_scale, keep_all: is_bass };
        let found = extract::retune(found, is_bass, meta.extract_octave);
        let notes: Vec<_> = extract::snap_notes(&extract::place_notes(&found, &job.place), &snap, job.place.total).into_iter().map(|n| n.0).collect();
        if notes.is_empty() {
            return Ok(format!("{what}: nothing found"));
        }
        self.studio.room_for_a_track()?;
        let name = format!("{} {line}", job.name);
        let key = self.studio.gesture(gesture);
        let r = (|| -> Res<usize> {
            let inst = self.studio.add_instrument_named(&key, &name)?;
            let mut all = self.canvas.shapes.clone();
            // A bass line's notes as found (a shape per run of touching notes); a melody's
            // phrases bridge short rests.
            let join = if is_bass { 0 } else { steps.nominal() / 2 };
            let new = self.shapes_from_notes(extract::shapes_of(&notes, &scale, join, inst), &scale, steps);
            let n = new.len();
            all.extend(new);
            let mark = self.new_mark();
            self.commit(&key, mark, all)?;
            Ok(n)
        })();
        self.studio.end_gesture();
        let shapes = r?;
        self.studio.monitor_all();
        self.player.update_session(self.studio.engine.session_arc());
        Ok(format!("{what}: {} notes in {shapes} {} → {name}", notes.len(), if shapes == 1 { "shape" } else { "shapes" }))
    }

    fn add_drums(&mut self, job: &Job, found: &[drums::Hit]) -> Res<String> {
        let what = "extract drums";
        let (steps, _) = self.snapping_parts();
        let hits = extract::snap_hits(&extract::place_hits(found, &job.place), steps, self.projects.meta.extract_grid, job.place.total);
        if hits.is_empty() {
            return Ok(format!("{what}: nothing found"));
        }
        let kit = crate::model::drums::default_instrument(self.builtin.iter().map(|p| p.id.as_str()));
        let t = self.studio.action("extract-drums", |s, k| {
            let t = s.add_drum_track(k, kit)?;
            let hits: Vec<crate::studio::FullHit> = hits.iter().map(|&(r, s, l, v)| (r, s, l, v, 0)).collect();
            s.add_drum_hits(k, t, &hits)?;
            Ok(t)
        })?;
        self.studio.monitor_all();
        self.player.update_session(self.studio.engine.session_arc());
        self.focus_drums(t);
        let parts: Vec<String> = [drums::Class::Kick, drums::Class::Snare, drums::Class::ClosedHat, drums::Class::OpenHat]
            .iter()
            .map(|c| (hits.iter().filter(|h| h.0 == c.row()).count(), c.name()))
            .filter(|(k, _)| *k > 0)
            .map(|(k, n)| format!("{k} {n}"))
            .collect();
        let name = self.studio.engine.session().track(t).map_or_else(String::new, |x| x.name.clone());
        Ok(format!("{what}: {} → {name}", parts.join(", ")))
    }

    /// The popup of audio track `t`'s extract button.
    pub(super) fn extract_panel(&self, t: u64) -> Element<'_, Message> {
        let msg = Message::Extract;
        let busy = self.extract.busy();
        let go = |label: &'static str, kind: Kind| {
            button(container(text(label).type_size(theme::CAPTION)).center_x(Length::Fill))
                .padding([2, 10])
                .width(Length::Fill)
                .style(theme::pill)
                .on_press_maybe((!busy).then_some(msg(ExtractMsg::Run(t, kind))))
        };
        let meta = &self.projects.meta;
        let toggle = |label: &'static str, on: bool, m: ExtractMsg| crate::ui::controls::toggle(label, on, Some(msg(m)));
        let snaps = row![
            caption("snap to"),
            space().width(Length::Fill),
            toggle("grid", meta.extract_grid, ExtractMsg::Grid),
            toggle("scale", meta.extract_scale, ExtractMsg::Scale)
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let choices: Vec<(String, bool, Option<Message>)> = [None, Some(0), Some(-1), Some(-2)]
            .into_iter()
            .map(|o: Option<i8>| (o.map_or_else(|| "auto".into(), |o| o.to_string()), meta.extract_octave == o, Some(msg(ExtractMsg::Octave(o)))))
            .collect();
        let octave = row![caption("octave"), space().width(Length::Fill), crate::ui::controls::group(choices)].spacing(6).align_y(Alignment::Center);
        let rule = container(space().height(1)).width(Length::Fill).style(theme::hairline(theme::line_strong())).height(1);
        // A group: from the whole group (its sum through the submixer) or one channel.
        let from = self.multi_of(TrackId(t)).map(|g| {
            let now = self.extract.from.filter(|f| f.0 == t).map(|f| f.1);
            let mut choices: Vec<(String, bool, Option<Message>)> = vec![("group".into(), now.is_none(), Some(msg(ExtractMsg::From(t, None))))];
            choices.extend(
                g.chans.iter().map(|c| (crate::multitrack::label(c), now == Some(c.track), Some(msg(ExtractMsg::From(t, Some(c.track)))))),
            );
            row![caption("from"), space().width(Length::Fill), crate::ui::controls::group(choices)].spacing(6).align_y(Alignment::Center)
        });
        let mut col = column![
            caption("notes from this audio"),
            go("extract melody to shape", Kind::Melody),
            go("extract bass to canvas", Kind::Bass),
            go("extract drums", Kind::Drums),
            rule,
            snaps,
            octave,
            text("scale, octave: melody and bass only").type_size(theme::CAPTION).color(theme::text_faint())
        ]
        .spacing(8);
        if let Some(from) = from {
            col = col.push(from);
        }
        if busy {
            col = col.push(text("extracting…").type_size(theme::CAPTION).color(theme::text_dim()));
        }
        menu::panel(col.padding(6).width(240))
    }

    /// The look's `msg=extract:<track>:<melody|bass|drums>[:<from>]`: the extraction run to its
    /// end here (the look runs no background upkeep while a step waits). `from`, for a group:
    /// `group` (its whole sum, the default) or a channel's input number (`1`, `2`...).
    pub(super) fn look_extract(&mut self, what: &str) -> bool {
        let mut it = what.split(':');
        let (Some(t), Some(kind)) = (it.next().and_then(|t| t.parse::<u64>().ok()), it.next()) else { return false };
        let from = it.next().and_then(|f| f.parse::<usize>().ok()).and_then(|n| {
            self.multi_of(TrackId(t))?.chans.into_iter().find(|c| c.input + 1 == n).map(|c| c.track)
        });
        self.extract.from = from.map(|m| (t, m));
        let kind = match kind {
            "melody" => Kind::Melody,
            "bass" => Kind::Bass,
            "drums" => Kind::Drums,
            _ => return false,
        };
        self.start_extract(TrackId(t), kind);
        let until = Instant::now() + std::time::Duration::from_secs(60);
        while self.extract.busy() && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.extract_tick();
        }
        !self.extract.busy()
    }

    /// Whether audio track `t`'s extract popup is open.
    pub(super) fn extract_open(&self, t: u64) -> bool {
        self.view.popup == Some(Popup::Extract(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::extract::drums::tests::{Noise, hat, kick, mix, snare};
    use crate::extract::melody::tests::synth;
    use std::time::Duration;

    /// A new audio track playing `samples` (a file of the session's rate), from the start.
    fn audio(a: &mut Tangents, file: &str, samples: &[f32]) -> TrackId {
        let rate = a.studio.engine.session().sample_rate.hz();
        let dir = crate::tempdir::TempDir::new("tangents-extract");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(file);
        crate::audio_tracks::fixtures::write_wav(&path, samples, rate).unwrap();
        let t = a.studio.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap())).unwrap();
        a.sync();
        t
    }

    fn run(a: &mut Tangents, t: TrackId, kind: Kind) {
        let _ = a.update(Message::Extract(ExtractMsg::Run(t.0, kind)));
        let until = Instant::now() + Duration::from_secs(30);
        while a.extract.busy() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            a.extract_tick();
        }
        assert!(!a.extract.busy(), "the extraction finished");
    }

    #[test]
    fn a_group_extracts_from_its_sum_or_one_channel() {
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        let secs = a.studio.bar_seconds();
        let q = secs / 4.0;
        // Two channels, a different tune each.
        let tunes = [[60.0, 63.0, 67.0, 72.0], [55.0, 58.0, 53.0, 51.0]];
        let dir = crate::tempdir::TempDir::new("tangents-extract-group");
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<String> = tunes
            .iter()
            .enumerate()
            .map(|(i, tune)| {
                let notes: Vec<(f64, f64, f64, f32)> = tune.iter().enumerate().map(|(k, m)| (k as f64 * q, q * 0.9, *m, 0.5)).collect();
                let path = dir.join(format!("chan{i}.wav"));
                crate::audio_tracks::fixtures::write_wav(&path, &synth(&notes, secs, rate, true), rate).unwrap();
                path.to_str().unwrap().to_string()
            })
            .collect();
        let t = a.studio.action("audio", |s, k| s.add_audio_track(k)).unwrap();
        let layout = crate::audio_tracks::Layout { mode: Mode::Loop, bars: 1.0, ..Default::default() };
        a.studio
            .action("record", |s, k| {
                let m = s.regroup(k, t, &[0, 1], &[])?;
                for (m, p) in m.iter().zip(&paths) {
                    s.place_take(k, *m, p, layout)?;
                }
                Ok(())
            })
            .unwrap();
        a.sync();
        let chans: Vec<u64> = a.multi_of(t).unwrap().chans.iter().map(|c| c.track).collect();
        // The popup offers the group and each channel.
        let _ = a.update(Message::Toggle(Popup::Extract(t.0)));
        let _ = a.view();
        let found = |a: &mut Tangents, from: Option<u64>| {
            let _ = a.update(Message::Extract(ExtractMsg::From(t.0, from)));
            run(a, t, Kind::Melody);
            a.canvas.shapes.last().map(|s| s.anchors.iter().map(|x| (x.at.d * 1000.0).round() as i64).collect::<Vec<_>>()).unwrap()
        };
        let one = found(&mut a, Some(chans[0]));
        let two = found(&mut a, Some(chans[1]));
        assert_ne!(one, two, "each channel its own tune");
        // The whole group with the second channel muted in the submixer: the first's tune.
        let _ = a.update(Message::Rec(crate::app::record::RecMsg::Sub(t.0, crate::app::multitrack::SubMsg::Mute(1))));
        assert_eq!(found(&mut a, None), one, "the group's sum, through its submix");
        // The look step's source.
        assert!(a.look_extract(&format!("{}:melody:2", t.0)));
        assert_eq!(a.canvas.shapes.last().map(|s| s.anchors.iter().map(|x| (x.at.d * 1000.0).round() as i64).collect::<Vec<_>>()).unwrap(), two);
    }

    #[test]
    fn a_melody_becomes_a_shape_on_a_new_track_in_one_undo_step() {
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        let secs = a.studio.bar_seconds();
        let q = secs / 4.0;
        // A bar of quarter notes in C minor: c4, eb4, g4, c5.
        let x = synth(
            &[(0.0, q * 0.9, 60.0, 0.5), (q, q * 0.9, 63.0, 0.5), (2.0 * q, q * 0.9, 67.0, 0.5), (3.0 * q, q * 0.9, 72.0, 0.5)],
            secs,
            rate,
            true,
        );
        let t = audio(&mut a, "tune.wav", &x);
        // The header's popup opens and draws.
        let _ = a.update(Message::Toggle(Popup::Extract(t.0)));
        assert!(a.extract_open(t.0));
        let _ = a.view();
        let (instruments, shapes, tracks) = (a.studio.instruments().len(), a.canvas.shapes.len(), a.studio.track_count());
        run(&mut a, t, Kind::Melody);
        assert!(!a.extract_open(t.0), "going closes the popup");
        let _ = a.view();
        assert_eq!(a.studio.instruments().len(), instruments + 1, "{:?}", a.status);
        let inst = a.studio.instruments()[instruments];
        assert_eq!(a.studio.engine.session().track(inst.track).unwrap().name, "tune melody");
        assert!(a.canvas.shapes.len() > shapes && a.canvas.shapes[shapes..].iter().all(|s| s.inst == instruments));
        let mut got: Vec<_> = a.canvas.rendered.iter().filter(|r| r.inst == instruments).map(|r| (r.key.start, r.key.pitch)).collect();
        got.sort_unstable();
        let tpq = soundcraft_time::TICKS_PER_QUARTER;
        assert_eq!(got, vec![(0, 60), (tpq, 63), (2 * tpq, 67), (3 * tpq, 72)]);
        assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("extract melody to shape: 4 notes")), "{:?}", a.status);
        // The source is as it was, and plays.
        assert!(a.studio.audio_track(t).is_some_and(|x| x.source.is_some()) && !a.studio.muted(t));
        // One undo step takes the track and the shapes away.
        a.studio.undo().unwrap();
        a.sync();
        assert_eq!((a.studio.instruments().len(), a.canvas.shapes.len(), a.studio.track_count()), (instruments, shapes, tracks));
    }

    #[test]
    fn an_extracted_melody_is_curves_or_steps_as_set_the_same_notes() {
        let go = |steps: bool| {
            let mut a = app();
            let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::ShapesAsCurves(!steps)));
            let rate = a.studio.engine.session().sample_rate.hz();
            let secs = a.studio.bar_seconds();
            let q = secs / 4.0;
            let x = synth(
                &[(0.0, q * 0.95, 60.0, 0.5), (q, q * 0.95, 63.0, 0.5), (2.0 * q, q * 0.95, 67.0, 0.5), (3.0 * q, q * 0.95, 72.0, 0.5)],
                secs,
                rate,
                true,
            );
            let t = audio(&mut a, "tune.wav", &x);
            let shapes = a.canvas.shapes.len();
            run(&mut a, t, Kind::Melody);
            let mut got: Vec<_> = a.canvas.rendered.iter().map(|r| (r.key.start, r.key.pitch)).collect();
            got.sort_unstable();
            (a.canvas.shapes[shapes..].to_vec(), got)
        };
        let ((curve, heard), (stairs, heard_too)) = (go(false), go(true));
        assert_eq!(heard, heard_too, "the same notes");
        assert!(curve.iter().any(|s| s.anchors.iter().any(|x| x.has_handles())), "{curve:?}");
        assert!(stairs.iter().all(|s| s.anchors.iter().all(|x| !x.has_handles())), "{stairs:?}");
    }

    #[test]
    fn a_sung_bass_line_becomes_every_note_and_the_octave_is_kept() {
        use crate::extract::bass::tests::{LINE, sung};
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        // The first five notes: a bar at 120 bpm, the arrangement's length.
        let line = &LINE[..5];
        let x = sung(line, a.studio.bar_seconds(), rate, 30.0, 40.0);
        let t = audio(&mut a, "sung.wav", &x);
        let _ = a.update(Message::Toggle(Popup::Extract(t.0)));
        let _ = a.view();
        let instruments = a.studio.instruments().len();
        run(&mut a, t, Kind::Bass);
        let inst = a.studio.instruments()[instruments];
        assert_eq!(a.studio.engine.session().track(inst.track).unwrap().name, "sung bass");
        let pitches = |a: &Tangents, i: usize| {
            let mut got: Vec<_> = a.canvas.rendered.iter().filter(|r| r.inst == i).map(|r| (r.key.start, r.key.pitch)).collect();
            got.sort_unstable();
            got.into_iter().map(|g| g.1).collect::<Vec<u8>>()
        };
        // Every syllable, in c2-b2 (auto).
        let got = pitches(&a, instruments);
        assert_eq!(got.len(), line.len(), "{:?}", a.status);
        assert!(got.iter().zip(line).all(|(g, w)| (f64::from(*g) - w.2).abs() <= 1.0), "within a semitone of the sung: {got:?}");
        assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("extract bass to canvas: 5 notes")), "{:?}", a.status);
        // An octave down, remembered.
        let _ = a.update(Message::Extract(ExtractMsg::Octave(Some(-1))));
        assert_eq!(a.projects.meta.extract_octave, Some(-1));
        run(&mut a, t, Kind::Bass);
        let lower = pitches(&a, instruments + 1);
        assert_eq!(lower, got.iter().map(|p| p - 12).collect::<Vec<u8>>(), "sung in c2-b2 here: auto left it, -1 is an octave down");
    }

    #[test]
    fn drums_become_a_drum_track_and_the_snap_toggles_are_kept() {
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        let secs = a.studio.bar_seconds();
        let e = secs / 8.0;
        let mut nz = Noise(11);
        // Eighths: kick, hat, snare, hat, twice; the hits a little late (8 ms), as played.
        let mut hits = Vec::new();
        for i in 0..8 {
            let s = match i % 4 {
                0 => kick(rate, 0.8),
                2 => snare(rate, 0.6, &mut nz),
                _ => hat(rate, 0.4, 0.02, &mut nz),
            };
            hits.push((i as f64 * e + 0.008, s));
        }
        let t = audio(&mut a, "beat.wav", &mix(&hits, secs, rate));
        let before = a.studio.drum_tracks().len();
        run(&mut a, t, Kind::Drums);
        let all = a.studio.drum_tracks();
        assert_eq!(all.len(), before + 1, "{:?}", a.status);
        let d = all[0].track;
        let eighth = soundcraft_time::TICKS_PER_QUARTER / 2;
        let mut got = a.studio.drum_hits_of(d);
        got.sort_unstable_by_key(|h| (h.1, h.0));
        let want: Vec<(usize, i64)> = (0..8).map(|i| ([0, 7, 1, 7][i % 4], i as i64 * eighth)).collect();
        assert_eq!(got, want, "on the grid");
        assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("extract drums: 2 kick, 2 snare, 4 closed hat")), "{:?}", a.status);
        a.studio.undo().unwrap();
        a.sync();
        assert_eq!(a.studio.drum_tracks().len(), before);
        // Grid snap off: the hits keep their time; the choice is in the tangents file.
        let _ = a.update(Message::Extract(ExtractMsg::Grid));
        assert!(!a.projects.meta.extract_grid && a.projects.meta.extract_scale);
        run(&mut a, t, Kind::Drums);
        let d = a.studio.drum_tracks()[0].track;
        let late = a.studio.drum_hits_of(d).iter().map(|h| h.1 % eighth).collect::<Vec<_>>();
        assert!(late.iter().all(|l| (5..40).contains(l)), "about 8 ms late: {late:?}");
    }

    #[test]
    fn nothing_found_no_room_and_no_audio_are_said() {
        let mut a = app();
        let rate = a.studio.engine.session().sample_rate.hz();
        let t = audio(&mut a, "quiet.wav", &vec![0.0; rate as usize]);
        let tracks = a.studio.track_count();
        run(&mut a, t, Kind::Melody);
        assert_eq!(a.status.as_ref().map(|s| s.0.as_str()), Some("extract melody to shape: nothing found"));
        run(&mut a, t, Kind::Drums);
        assert_eq!(a.status.as_ref().map(|s| s.0.as_str()), Some("extract drums: nothing found"));
        assert_eq!(a.studio.track_count(), tracks, "nothing added");
        // An empty audio track has nothing to extract.
        let empty = a.studio.action("empty", |s, k| s.add_audio_track(k)).unwrap();
        run(&mut a, empty, Kind::Drums);
        assert!(a.status.as_ref().is_some_and(|s| s.0 == "this track has no audio"));
        // At the tracks' limit: nothing starts.
        while a.studio.track_count() < crate::studio::MAX_TRACKS {
            a.studio.action("d", |s, k| s.add_drum_track(k, crate::model::drums::DRUM_SYNTH)).unwrap();
        }
        run(&mut a, t, Kind::Drums);
        assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("no room for another track")), "{:?}", a.status);
        assert_eq!(a.studio.track_count(), crate::studio::MAX_TRACKS);
    }
}
