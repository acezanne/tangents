//! Multitrack takes on the app side (see `crate::multitrack`): a kept take split into its
//! channels' files, the channels read back for the lane, the submixer in the inspector, and the
//! mixdown made again when the submix changes.
//!
//! A submix change is one undo step: the new mixdown becomes the track's audio (as a take does)
//! and the channels' settings are marked with it. A fader or pan drag shows its value as it moves
//! and is heard when it is let go (the mixdown is made then); a click, a double-click or a wheel
//! step is heard at once.

use super::record::RecMsg;
use super::{Message, Tangents};
use crate::model::mix::{DB_LOW, db_text, db_to_pos, pos_to_db};
use crate::model::settings::{Chan, Multi};
use crate::recording;
use crate::ui::controls;
use crate::ui::fader::{self, Fader};
use crate::ui::knob::KnobInput;
use crate::ui::menu::caption;
use crate::ui::pan;
use crate::ui::theme;
use iced::widget::{Column, Row, button, column, container, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::{SourceAudio, SourceId, TrackId};
use std::path::Path;
use std::sync::Arc;

/// A submixer control of channel (its place in the take).
#[derive(Debug, Clone)]
pub enum SubMsg {
    Level(usize, KnobInput),
    Pan(usize, KnobInput),
    Mute(usize),
    Solo(usize),
}

/// A multitrack take's channels as read from their files (for the lane and the mixdown).
pub struct Stack {
    files: Vec<String>,
    /// Every channel, one each (none: a file is missing or unreadable).
    pub audio: Option<Arc<SourceAudio>>,
}

/// A submixer strip's width, and its fader's height.
const STRIP_W: f32 = 30.0;
const FADER_H: f32 = 92.0;

fn sub(t: TrackId, m: SubMsg) -> Message {
    Message::Rec(RecMsg::Sub(t.0, m))
}

impl Tangents {
    /// Audio track `t`'s multitrack take, while the track plays its mixdown.
    pub(super) fn multi_of(&self, t: TrackId) -> Option<Multi> {
        let m = self.settings_of(t).multi?;
        let a = self.audio_of(t)?;
        (a.source == Some(SourceId(m.source))).then_some(m)
    }

    /// A kept multitrack take's channels (`kept`, recorded from inputs `ins`) each into a mono
    /// file beside `raw`; the submix of the take they replace carries over channel by channel.
    pub(super) fn split_take(&self, t: TrackId, raw: &Path, ins: &[usize], kept: &[Vec<f32>], rate: u32) -> Result<Vec<Chan>, String> {
        let before = self.multi_of(t).map(|m| m.chans).unwrap_or_default();
        let id = crate::model::project::new_id();
        let mut out = Vec::new();
        for (input, ch) in ins.iter().zip(kept) {
            let path = raw.with_file_name(format!("chan-{}-{id}-{}.wav", t.0, input + 1));
            recording::write_wav(&path, std::slice::from_ref(ch), rate)?;
            let file = path.to_str().ok_or("the take's path is not text")?.to_string();
            let was = before.iter().find(|c| c.input == *input).cloned().unwrap_or_default();
            out.push(Chan { input: *input, file, ..was });
        }
        Ok(out)
    }

    /// The multitrack takes' channels, read again when their files change (each revision).
    pub(super) fn read_stacks(&mut self) {
        let groups: Vec<(TrackId, Vec<String>)> =
            self.audio.iter().filter_map(|a| self.multi_of(a.track).map(|m| (a.track, m.chans.into_iter().map(|c| c.file).collect()))).collect();
        self.stacks.retain(|t, _| groups.iter().any(|g| g.0 == *t));
        for (t, files) in groups {
            if self.stacks.get(&t).is_some_and(|s| s.files == files) {
                continue;
            }
            let audio =
                read_channels(&files).map(|(channels, sample_rate)| Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate, channels })));
            self.stacks.insert(t, Stack { files, audio });
        }
    }

    /// Changes channel `c` of `t`'s take (shown at once; heard with [`Self::remix`]).
    fn set_chan(&mut self, t: TrackId, c: usize, f: impl FnOnce(&mut Chan)) {
        let mut s = self.settings_of(t);
        let Some(ch) = s.multi.as_mut().and_then(|m| m.chans.get_mut(c)) else { return };
        f(ch);
        let mut all = self.projects.meta.tracks.clone();
        crate::model::settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
    }

    pub(super) fn submix(&mut self, t: TrackId, m: SubMsg) {
        let Some(multi) = self.multi_of(t) else { return };
        let let_go = matches!(m, SubMsg::Level(_, KnobInput::End | KnobInput::Lane) | SubMsg::Pan(_, KnobInput::End | KnobInput::Lane));
        let done = match m {
            SubMsg::Mute(c) => {
                self.set_chan(t, c, |ch| ch.mute = !ch.mute);
                true
            }
            SubMsg::Solo(c) => {
                self.set_chan(t, c, |ch| ch.solo = !ch.solo);
                true
            }
            SubMsg::Level(c, input) => {
                let now = multi.chans.get(c).map_or(0.0, |ch| db_to_pos(ch.level_db));
                match self.sub_input(now, input, fader::dragged, db_to_pos(0.0), 48.0) {
                    Some((n, done)) => {
                        self.set_chan(t, c, |ch| ch.level_db = if n <= 0.0 { DB_LOW } else { pos_to_db(n) });
                        done
                    }
                    None => false,
                }
            }
            SubMsg::Pan(c, input) => {
                let now = multi.chans.get(c).map_or(0.0, |ch| ch.pan);
                // The pan speaks sideways: right is up (`dy` is minus the drag).
                match self.sub_input(now, input, |p, dy, fine| pan::dragged(p, -dy, fine), 0.0, 20.0) {
                    Some((p, done)) => {
                        self.set_chan(t, c, |ch| ch.pan = p.clamp(-1.0, 1.0));
                        done
                    }
                    None => false,
                }
            }
        };
        // A drag is heard when let go, if it moved anything; a click, at once.
        let changed = self.settings_of(t).multi != Some(multi);
        self.rec.sub_moved |= changed && !done;
        let moved = let_go && std::mem::take(&mut self.rec.sub_moved);
        if (done && changed) || moved {
            let r = self.remix(t);
            self.report(r);
        }
    }

    /// A fader's or pan's input: its new value and whether it is let go (none: no new value).
    fn sub_input(&mut self, now: f32, input: KnobInput, drag: impl Fn(f32, f32, bool) -> f32, reset: f32, steps: f32) -> Option<(f32, bool)> {
        match input {
            KnobInput::Begin => {
                self.rec.sub_drag = Some(now);
                None
            }
            KnobInput::Drag { dy, fine } => {
                let n = self.rec.sub_drag.as_mut()?;
                *n = drag(*n, dy, fine);
                Some((*n, false))
            }
            KnobInput::End | KnobInput::Lane => {
                self.rec.sub_drag = None;
                None
            }
            KnobInput::Reset => Some((reset, true)),
            KnobInput::Step { dir, .. } => Some((now + f32::from(dir) / steps, true)),
            KnobInput::Context(_) => None,
        }
    }

    /// The take mixed down again by its submix, and played: one undo step.
    fn remix(&mut self, t: TrackId) -> Result<(), String> {
        let m = self.settings_of(t).multi.ok_or("no multitrack take")?;
        let stack = self.stacks.get(&t).and_then(|s| s.audio.clone()).ok_or("a channel's file is missing: the mix stays as it was")?;
        let channels: Vec<&[f32]> = stack.buffer.channels.iter().map(Vec::as_slice).collect();
        let path = self.takes_dir().join(format!("take-{}-{}.wav", t.0, crate::model::project::new_id()));
        recording::write_wav(&path, &crate::multitrack::mixdown(&channels, &m.chans), stack.buffer.sample_rate)?;
        let path = path.to_str().ok_or("the take's path is not text")?.to_string();
        let layout = self.audio_of(t).ok_or("no such audio track")?.layout;
        let key = self.studio.gesture("submix");
        let mark = self.new_mark();
        let r = (|| -> Result<(), String> {
            self.studio.place_take(&key, t, &path, layout)?;
            let source = self.studio.audio_track(t).and_then(|a| a.source).ok_or("the mixdown did not land")?;
            let mut s = self.settings_of(t);
            if let Some(m) = s.multi.as_mut() {
                m.source = source.0;
            }
            let mut all = self.projects.meta.tracks.clone();
            crate::model::settings::put(&mut all, t.0, s);
            self.projects.set_tracks(all);
            self.mark_settings(&key, mark)
        })();
        self.studio.end_gesture();
        r
    }

    /// The inspector's submixer of a multitrack take: per channel its mute (lit while it plays)
    /// and solo above, its level and pan, its input's number under them.
    pub(super) fn submixer(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let m = self.multi_of(t)?;
        let color = theme::track_ink(self.audio_color(t));
        let missing = self.stacks.get(&t).is_none_or(|s| s.audio.is_none());
        let any_solo = m.chans.iter().any(|c| c.solo);
        let mut strips = Row::new().spacing(0);
        for (i, c) in m.chans.iter().enumerate() {
            let live = (!missing).then_some(());
            let quiet = crate::multitrack::gain_of(c, any_solo) == 0.0;
            let on = button(container(controls::led(!c.mute, color, !missing)).center(Length::Fill))
                .width(STRIP_W)
                .height(14)
                .padding(0)
                .style(controls::toggle_style(!c.mute))
                .on_press_maybe(live.map(|()| sub(t, SubMsg::Mute(i))));
            let solo = button(container(text("s").size(theme::CAPTION)).center(Length::Fill))
                .width(STRIP_W)
                .height(14)
                .padding(0)
                .style(controls::toggle_style(c.solo))
                .on_press_maybe(live.map(|()| sub(t, SubMsg::Solo(i))));
            let mut f = Fader::new(db_to_pos(c.level_db), db_text(c.level_db));
            (f.color, f.width, f.height, f.dim, f.top_readout) = (color, STRIP_W, FADER_H, quiet, true);
            f.marks = vec![db_to_pos(0.0)];
            let level: Element<'_, Message> =
                if missing { fader::view(f, |_| Message::Dismiss) } else { fader::view(f, move |k| sub(t, SubMsg::Level(i, k))) };
            let p = pan::view(pan::Pan { value: c.pan, dim: quiet, width: STRIP_W }, move |k| sub(t, SubMsg::Pan(i, k)));
            let name = text(crate::multitrack::label(c)).size(theme::CAPTION).color(if quiet { theme::text_faint() } else { theme::text_dim() });
            let strip = column![on, solo, level, p, name].spacing(3).align_x(Alignment::Center);
            strips = strips.push(container(strip).width(Length::Fill).center_x(Length::Fill));
        }
        let mut body =
            Column::new().spacing(theme::ITEM_GAP).push(caption("channels · level and pan, on and solo above")).push(strips.width(Length::Fill));
        let words = if missing {
            "a channel's file is missing: the take plays as it was last mixed."
        } else {
            "the channels play together through this track's strip. a change is heard when the fader is let go."
        };
        body = body.push(text(words).size(theme::CAPTION).color(theme::text_faint()));
        Some(body.width(Length::Fill).into())
    }

    /// A multitrack take recording onto `t`: per channel, (tick, min, max) of what has come in
    /// since its first bar, on the bars it lands on (at most a few thousand points).
    pub(super) fn live_stack(&self, t: TrackId) -> Option<Vec<Vec<(i64, f32, f32)>>> {
        let take = self.rec.take.as_ref().filter(|k| k.track == t && k.multi.is_some())?;
        let r = self.rec.recorder.as_ref()?;
        let started = r.take_started()?;
        let session_rate = self.studio.engine.session().sample_rate.hz();
        let heard = match self.rec.fake_clock {
            Some(c) => c,
            None => self.player.heard().unwrap_or((self.player.free_position(), soundcraft_playback::clock::now_ns())),
        };
        let first = soundcraft_playback::clock::position_at(heard, started, session_rate);
        let per_block = soundcraft_playback::record::LIVE_BLOCK as f64 * f64::from(session_rate) / f64::from(r.sample_rate.max(1));
        // (Samples, as the free clock's.)
        let (ls, le) = self.studio.loop_range();
        let live = r.live_take(t)?;
        let skip = (((take.start - first) as f64 / per_block).floor().max(0.0)) as usize;
        let end = take.end.map(|e| (((e - first) as f64 / per_block).ceil().max(0.0)) as usize);
        let out = live
            .iter()
            .map(|blocks| {
                let upto = end.map_or(blocks.len(), |e| e.min(blocks.len()));
                let blocks = blocks.get(skip.min(upto)..upto).unwrap_or(&[]);
                let group = blocks.len().div_ceil(4000).max(1);
                blocks
                    .chunks(group)
                    .enumerate()
                    .map(|(j, g)| {
                        let p = first + ((skip + j * group) as f64 * per_block).round() as i64;
                        let at = crate::multitrack::arranged(p, take.origin, (ls, le - ls));
                        let (lo, hi) = g.iter().fold((0.0f32, 0.0f32), |(lo, hi), &(a, b)| (lo.min(a), hi.max(b)));
                        (self.studio.ticks_at(at), lo, hi)
                    })
                    .collect()
            })
            .collect();
        Some(out)
    }
}

impl Tangents {
    /// The look's `msg=multi-rec` (an audio track's helper in multitrack, four inputs, 1, 2 and 4
    /// picked, levels coming in), `msg=multi-live` (that take recording, a bar and a half in) and
    /// `msg=multi` (a four-channel take kept, the track inspected: its submixer), all made up on
    /// a detached input.
    pub(super) fn look_multi(&mut self, name: &str) -> bool {
        let _ = self.update(Message::AddAudio);
        let Some(t) = self.audio.first().map(|x| x.track) else { return false };
        let rate = self.studio.engine.session().sample_rate.hz();
        self.use_recorder(soundcraft_playback::record::Recorder::detached(rate, 4));
        let _ = self.update(Message::Rec(RecMsg::Toggle(t.0)));
        for m in [RecMsg::Wait(t.0, false), RecMsg::Wait(t.0, false), RecMsg::Multi(t.0), RecMsg::Pick(t.0, 3)] {
            self.record(m);
        }
        if name == "multi" {
            self.record(RecMsg::Pick(t.0, 2));
        }
        let bar = self.studio.samples_at(self.studio.ticks_per_bar());
        let origin = self.studio.samples_at(self.studio.loop_range().0);
        let (h, at) = (origin + bar / 2, 1_000_000_000u64);
        self.rec.fake_clock = Some((h, at));
        let ns = |p: i64| (at as i64 + (p - h) * 1_000_000_000 / i64::from(rate)) as u64;
        let sounds = [
            crate::audio_tracks::fixtures::beat(8.0, rate, self.studio.bpm()),
            crate::audio_tracks::fixtures::field(8.0, rate),
            (0..(8 * rate) as usize)
                .map(|i| (i as f32 * 55.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3 * (1.0 + (i as f32 / rate as f32 * 1.3).sin()) / 2.0)
                .collect(),
            crate::audio_tracks::fixtures::beat(8.0, rate, self.studio.bpm() * 2.0).iter().map(|x| x * 0.4).collect::<Vec<f32>>(),
        ];
        let feed = |a: &Tangents, from: i64, to: i64| {
            let Some(r) = a.rec.recorder.as_ref() else { return };
            let mut p = from;
            while p < to {
                let n = (to - p).min(4096);
                let data: Vec<f32> = (p..p + n)
                    .flat_map(|q| sounds.iter().map(move |s| s.get(usize::try_from(q - h).unwrap_or(0) % s.len().max(1)).copied().unwrap_or(0.0)))
                    .collect();
                r.feed(&data, ns(p));
                p += n;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        if name == "multi-rec" {
            feed(self, h, h + bar / 8);
            self.rec_tick();
            return true;
        }
        self.record(RecMsg::Start(t.0));
        let Some((start, end)) = self.rec.take.as_ref().map(|k| (k.start, k.end.unwrap_or(k.start + 2 * bar))) else { return false };
        let to = if name == "multi-live" { start + bar + bar / 2 } else { end + bar / 4 };
        feed(self, h, to);
        self.rec.fake_clock = Some((to, ns(to)));
        self.rec_tick();
        self.sync();
        if name == "multi" {
            let _ = self.update(Message::Rec(RecMsg::Toggle(t.0)));
            let _ = self.update(Message::Mix(super::mixer::MixMsg::Tab(crate::model::mix::Channel::Audio(t.0))));
            for m in [
                SubMsg::Pan(1, KnobInput::Step { dir: -10, fine: false }),
                SubMsg::Level(2, KnobInput::Step { dir: -4, fine: false }),
                SubMsg::Mute(3),
            ] {
                let _ = self.update(sub(t, m));
            }
        }
        true
    }
}

/// Mono files' audio (each one's first channel), at the first one's rate; none if one is
/// missing or unreadable.
fn read_channels(files: &[String]) -> Option<(Vec<Vec<f32>>, u32)> {
    let mut rate = 0;
    let mut out = Vec::new();
    for f in files {
        let (mut ch, r) = recording::read_wav(Path::new(f)).ok()?;
        if rate == 0 {
            rate = r;
        }
        out.push(if ch.is_empty() { Vec::new() } else { ch.swap_remove(0) });
    }
    (!out.is_empty()).then_some((out, rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::projects::Projects;
    use crate::model::project::Store;
    use crate::tempdir::TempDir;
    use soundcraft_engine::model::TrackKind;
    use soundcraft_playback::record::Recorder;

    const T0: u64 = 1_000_000_000;

    /// Input channel `c`'s sample at free-clock `p`: a level of its own, plus where it is (so a
    /// file shows exactly which samples of which input it holds).
    fn tone(c: usize, p: i64) -> f32 {
        0.1 * (c as f32 + 1.0) + p.rem_euclid(1000) as f32 / 20_000.0
    }

    struct Rig {
        a: Tangents,
        t: TrackId,
        rate: u32,
        bar: i64,
        origin: i64,
    }

    /// An app on a project in `root` with an empty audio track, its helper open on a detached
    /// four-channel input, no wait, the free clock heard at `T0` half a bar in.
    fn rig(root: &TempDir) -> Rig {
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::AddAudio);
        let t = a.audio.first().map(|x| x.track).unwrap();
        let rate = a.studio.engine.session().sample_rate.hz();
        a.use_recorder(Recorder::detached(rate, 4));
        a.rec.open = Some(t);
        for _ in 0..2 {
            a.record(RecMsg::Wait(t.0, false));
        }
        let bar = a.studio.samples_at(a.studio.ticks_per_bar());
        let origin = a.studio.samples_at(a.studio.loop_range().0);
        a.rec.fake_clock = Some((origin + bar / 2, T0));
        Rig { a, t, rate, bar, origin }
    }

    impl Rig {
        fn ns(&self, p: i64) -> u64 {
            let (h, at) = self.a.rec.fake_clock.unwrap();
            (at as i64 + (p - h) * 1_000_000_000 / i64::from(self.rate)) as u64
        }

        fn feed(&mut self, from: i64, to: i64) {
            let mut p = from;
            while p < to {
                let n = (to - p).min(4096);
                let data: Vec<f32> = (p..p + n).flat_map(|q| (0..4).map(move |c| tone(c, q))).collect();
                self.a.rec.recorder.as_ref().unwrap().feed(&data, self.ns(p));
                p += n;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let ns = self.ns(to);
            self.a.rec.fake_clock = Some((to, ns));
        }

        /// A take from start to its end: its first sample on the free clock.
        fn take(&mut self) -> i64 {
            self.a.record(RecMsg::Start(self.t.0));
            let (start, end) = {
                let k = self.a.rec.take.as_ref().unwrap();
                (k.start, k.end.unwrap())
            };
            let from = self.a.rec.fake_clock.unwrap().0;
            self.feed(from, end + self.bar / 4);
            self.a.rec_tick();
            assert!(self.a.rec.take.is_none(), "{:?}", self.a.rec.note);
            self.a.sync();
            start
        }

        /// What the track plays: its file's left and right.
        fn played(&self) -> (Vec<f32>, Vec<f32>) {
            let a = self.a.audio_of(self.t).unwrap();
            let src = self.a.studio.engine.session().pool.get(a.source.unwrap()).cloned().unwrap();
            (src.channel(0).unwrap().to_vec(), src.channel(src.buffer.channels.len() - 1).unwrap().to_vec())
        }

        fn sub(&mut self, m: SubMsg) {
            let _ = self.a.update(sub(self.t, m));
        }
    }

    #[test]
    fn picked_channels_record_into_files_of_their_own_one_track_one_undo_step() {
        let root = TempDir::new("tangents-multi");
        let mut r = rig(&root);
        let tracks = r.a.studio.track_count();
        r.a.record(RecMsg::Multi(r.t.0));
        assert_eq!(crate::multitrack::picks(&r.a.rec_of(r.t), 4), vec![0, 1], "first on: inputs 1 and 2");
        r.a.record(RecMsg::Pick(r.t.0, 3));
        assert_eq!(crate::multitrack::picks(&r.a.rec_of(r.t), 4), vec![0, 1, 3]);
        let start = r.take();
        assert_eq!(r.a.rec.note.as_deref(), Some("kept 2 bars"));
        let m = r.a.multi_of(r.t).expect("a group");
        assert_eq!(m.chans.iter().map(|c| c.input).collect::<Vec<_>>(), vec![0, 1, 3]);
        for c in &m.chans {
            let (ch, rate) = recording::read_wav(Path::new(&c.file)).unwrap();
            assert_eq!((ch.len(), rate, ch[0].len() as i64), (1, r.rate, 2 * r.bar), "mono, the take's two bars");
            assert!(
                (0..ch[0].len()).step_by(997).all(|i| (ch[0][i] - tone(c.input, start + i as i64)).abs() < 1e-6),
                "input {} from the bar line",
                c.input
            );
        }
        assert_eq!(r.a.studio.track_count(), tracks, "one track: the group");
        let (l, rr) = r.played();
        let sum = |i: usize| [0, 1, 3].iter().map(|c| tone(*c, start + i as i64)).sum::<f32>();
        assert!((l[0] - sum(0)).abs() < 1e-5 && (rr[500] - sum(500)).abs() < 1e-5, "it plays them together: {} vs {}", l[0], sum(0));
        assert_eq!(r.a.stacks.get(&r.t).and_then(|s| s.audio.as_ref()).map(|a| a.buffer.channels.len()), Some(3), "stacked in the lane");
        // One undo step: the track empty again, no group; redo: all back.
        let _ = r.a.update(Message::Undo);
        assert!(r.a.audio_of(r.t).unwrap().source.is_none() && r.a.multi_of(r.t).is_none());
        let _ = r.a.update(Message::Redo);
        assert_eq!(r.a.multi_of(r.t), Some(m));
        drop(r);
    }

    #[test]
    fn the_submixer_changes_what_plays_and_bounces_one_undo_step_each_and_reopens() {
        let root = TempDir::new("tangents-multi-sub");
        let mut r = rig(&root);
        r.a.record(RecMsg::Multi(r.t.0));
        r.a.record(RecMsg::Pick(r.t.0, 3));
        let start = r.take();
        let at = |c: usize| tone(c, start);
        // Mute: heard at once; undo brings it back.
        r.sub(SubMsg::Mute(1));
        assert!((r.played().0[0] - (at(0) + at(3))).abs() < 1e-5);
        let _ = r.a.update(Message::Undo);
        assert!((r.played().0[0] - (at(0) + at(1) + at(3))).abs() < 1e-5 && !r.a.multi_of(r.t).unwrap().chans[1].mute);
        // Solo.
        r.sub(SubMsg::Solo(2));
        assert!((r.played().0[0] - at(3)).abs() < 1e-5);
        let _ = r.a.update(Message::Undo);
        // A level step down on the first.
        r.sub(SubMsg::Level(0, KnobInput::Step { dir: -1, fine: false }));
        let db = r.a.multi_of(r.t).unwrap().chans[0].level_db;
        assert!(db < -1.0, "{db}");
        assert!((r.played().0[0] - (at(0) * 10f32.powf(db / 20.0) + at(1) + at(3))).abs() < 1e-5);
        // A pan drag: shown as it moves, heard when let go, one step.
        let before = r.a.audio_of(r.t).unwrap().source;
        r.sub(SubMsg::Pan(2, KnobInput::Begin));
        r.sub(SubMsg::Pan(2, KnobInput::Drag { dy: -60.0, fine: false }));
        assert!(r.a.multi_of(r.t).unwrap().chans[2].pan > 0.9);
        assert_eq!(r.a.audio_of(r.t).unwrap().source, before, "not yet heard");
        r.sub(SubMsg::Pan(2, KnobInput::End));
        let (l, rr) = r.played();
        assert!((l[0] - (at(0) * 10f32.powf(db / 20.0) + at(1))).abs() < 1e-5 && (rr[0] - l[0] - at(3)).abs() < 1e-5, "the third hard right");
        let _ = r.a.update(Message::Undo);
        assert_eq!(r.a.multi_of(r.t).unwrap().chans[2].pan, 0.0);
        assert!(r.a.multi_of(r.t).unwrap().chans[0].level_db < -1.0, "the level step is its own");
        // The bounce: the group in it; every channel muted, silent.
        let others: Vec<TrackId> =
            r.a.studio
                .engine
                .session()
                .tracks
                .iter()
                .filter(|x| x.id != r.t && matches!(x.kind, TrackKind::Instrument | TrackKind::Audio | TrackKind::Midi))
                .map(|x| x.id)
                .collect();
        for o in others {
            r.a.studio.action("mute", |s, k| s.set_mute(k, o, true)).unwrap();
        }
        let wav = root.join("bounce.wav");
        let loud = r.a.studio.bounce(&wav).unwrap();
        for c in 0..3 {
            r.sub(SubMsg::Mute(c));
        }
        let quiet = r.a.studio.bounce(&wav).unwrap();
        assert!(loud > -12.0 && quiet < loud - 40.0, "{loud} {quiet}");
        for _ in 0..3 {
            let _ = r.a.update(Message::Undo);
        }
        // Saved and opened again: the group, its submix and its channels.
        let m = r.a.multi_of(r.t).unwrap();
        r.a.projects.save(&mut r.a.studio).unwrap();
        let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut b = Tangents::with(again, p2);
        b.read_audio_tracks();
        assert_eq!(b.multi_of(r.t), Some(m));
        assert!(b.stacks.get(&r.t).is_some_and(|s| s.audio.is_some()));
        // A channel's file gone: it still plays, the submixer says so and stays still.
        std::fs::remove_file(&b.multi_of(r.t).unwrap().chans[0].file).unwrap();
        b.stacks.clear();
        b.read_audio_tracks();
        assert!(b.stacks.get(&r.t).is_some_and(|s| s.audio.is_none()) && b.audio_of(r.t).unwrap().source.is_some());
        drop((r, b));
    }

    #[test]
    fn multitrack_off_records_as_before() {
        let root = TempDir::new("tangents-multi-off");
        let mut r = rig(&root);
        r.a.record(RecMsg::Multi(r.t.0));
        r.a.record(RecMsg::Multi(r.t.0));
        let start = r.take();
        assert!(r.a.settings_of(r.t).multi.is_none() && r.a.stacks.is_empty());
        let (l, _) = r.played();
        assert_eq!(l.len() as i64, 2 * r.bar);
        assert!((l[0] - tone(0, start)).abs() < 1e-6, "input 1 alone, as ever");
        // A plain take over a group ends the group.
        r.a.record(RecMsg::Multi(r.t.0));
        let _ = r.take();
        assert!(r.a.multi_of(r.t).is_some());
        r.a.record(RecMsg::Multi(r.t.0));
        let _ = r.take();
        assert!(r.a.multi_of(r.t).is_none() && r.a.stacks.is_empty());
        // Nothing picked: no take, a word why.
        r.a.record(RecMsg::Multi(r.t.0));
        for i in [0, 1] {
            r.a.record(RecMsg::Pick(r.t.0, i));
        }
        r.a.record(RecMsg::Start(r.t.0));
        assert!(r.a.rec.take.is_none() && r.a.rec.note.as_deref() == Some("pick the input channels to record"));
        let _ = r.origin;
        drop(r);
    }

    #[test]
    fn the_lane_shows_the_channels_as_they_come_in() {
        let root = TempDir::new("tangents-multi-live");
        let mut r = rig(&root);
        r.a.record(RecMsg::Multi(r.t.0));
        r.a.record(RecMsg::Start(r.t.0));
        let start = r.a.rec.take.as_ref().unwrap().start;
        let from = r.a.rec.fake_clock.unwrap().0;
        r.feed(from, start + r.bar / 2);
        let live = r.a.live_stack(r.t).expect("live");
        assert_eq!(live.len(), 2);
        let first = live[0].first().unwrap().0;
        let bar_ticks = r.a.studio.ticks_per_bar();
        let (ls, le) = r.a.studio.loop_range();
        let want = r.a.studio.ticks_at(crate::multitrack::arranged(start, r.origin, (ls, le - ls)));
        assert!(want < r.a.studio.total_ticks(), "inside the arrangement");
        assert!((first - want).abs() <= bar_ticks / 100, "from the take's first bar: {first} vs {want}");
        assert!(live[1].iter().all(|p| p.2 > live[0].iter().map(|q| q.2).fold(0.0, f32::max) - 0.06), "the second input louder");
        let _ = r.a.rec_escape();
        assert!(r.a.live_stack(r.t).is_none());
    }
}
