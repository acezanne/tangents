//! Multitrack groups on the app side (see `crate::multitrack`): a kept take of several channels
//! made into the group's channels, the channels read back for the lane, the submixer in the
//! inspector, and the monitoring of the picked inputs.
//!
//! The submixer is the channels' own strips: each fader and pan sends the mixer's own messages
//! for the channel's track (`MixMsg::Volume`, `MixMsg::Pan`), so it moves live, each drag is an
//! undo step, and a right click offers automation and mapping, exactly as on any strip. A
//! channel's mute and solo are the group's own (see `crate::multitrack`): a click is one undo
//! step, heard at once.

use crate::ui::theme::Typeset as _;
use super::mixer::MixMsg;
use super::record::RecMsg;
use super::{Message, Tangents};
use crate::model::mix::{Channel, db_text, db_to_pos};
use crate::model::settings::{Chan, Group};
use crate::ui::controls;
use crate::ui::fader::Fader;
use crate::ui::knob::KnobInput;
use crate::ui::theme;
use iced::widget::{Column, Row, button, column, container, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::{SourceAudio, SourceId, TrackId};
use std::sync::Arc;

/// A submixer click on channel (its place in the group).
#[derive(Debug, Clone)]
pub enum SubMsg {
    Mute(usize),
    Solo(usize),
}

/// A group's channels' audio, one channel each, for the lane.
pub struct Stack {
    sources: Vec<Option<SourceId>>,
    /// Every channel, one each (none: a channel's file is missing).
    pub audio: Option<Arc<SourceAudio>>,
}

/// A submixer strip's width, and its fader's height.
const STRIP_W: f32 = 30.0;
/// The room between the solo and the pan (the pan wire apart from the buttons).
const PAN_GAP: f32 = 4.0;
const FADER_H: f32 = 78.0;
/// The most strips side by side in the inspector; more wrap onto another row.
const STRIPS_PER_ROW: usize = 8;

fn sub(t: TrackId, m: SubMsg) -> Message {
    Message::Rec(RecMsg::Sub(t.0, m))
}

impl Tangents {
    /// Group `t`'s channels (none: not a group). Channels the tangents file does not know (a
    /// project changed elsewhere) are added with their place as their input.
    pub(super) fn multi_of(&self, t: TrackId) -> Option<Group> {
        if !self.studio.is_group(t) {
            return None;
        }
        let members = self.studio.members(t);
        let known = self.settings_of(t).group.unwrap_or_default();
        let mut chans: Vec<Chan> = known.chans.into_iter().filter(|c| members.contains(&TrackId(c.track))).collect();
        for (i, m) in members.iter().enumerate() {
            if !chans.iter().any(|c| c.track == m.0) {
                chans.push(Chan { track: m.0, input: i, ..Chan::default() });
            }
        }
        Some(Group { chans })
    }

    /// The groups' channels' audio, read again when their files change (each revision).
    pub(super) fn read_stacks(&mut self) {
        let s = self.studio.engine.session_arc();
        let groups: Vec<(TrackId, Vec<Option<SourceId>>)> = self
            .audio
            .iter()
            .filter_map(|a| {
                let m = self.multi_of(a.track)?;
                Some((a.track, m.chans.iter().map(|c| self.studio.audio_track(TrackId(c.track)).and_then(|x| x.source)).collect()))
            })
            .collect();
        self.stacks.retain(|t, _| groups.iter().any(|g| g.0 == *t));
        for (t, sources) in groups {
            if self.stacks.get(&t).is_some_and(|x| x.sources == sources) {
                continue;
            }
            let mut channels = Vec::new();
            let mut rate = 0;
            for src in &sources {
                let Some(a) = src.and_then(|id| s.pool.get(id)) else {
                    channels.clear();
                    break;
                };
                rate = a.buffer.sample_rate;
                channels.push(a.buffer.channels.first().cloned().unwrap_or_default());
            }
            let audio = (!channels.is_empty() && channels.len() == sources.len())
                .then(|| Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: rate, channels })));
            self.stacks.insert(t, Stack { sources, audio });
        }
    }

    /// A submixer click: a channel's mute or solo within the group, one undo step.
    pub(super) fn submix(&mut self, t: TrackId, m: SubMsg) {
        let Some(mut g) = self.multi_of(t) else { return };
        match m {
            SubMsg::Mute(c) => {
                let Some(ch) = g.chans.get_mut(c) else { return };
                ch.mute = !ch.mute;
            }
            SubMsg::Solo(c) => {
                let Some(ch) = g.chans.get_mut(c) else { return };
                ch.solo = !ch.solo;
            }
        }
        let key = self.studio.gesture("submix");
        let mark = self.new_mark();
        let r = self.studio.apply_chan_mutes(&key, &g.chans).and_then(|()| {
            let mut s = self.settings_of(t);
            s.group = Some(g);
            let mut all = self.projects.meta.tracks.clone();
            crate::model::settings::put(&mut all, t.0, s);
            self.projects.set_tracks(all);
            self.mark_settings(&key, mark)
        });
        self.studio.end_gesture();
        self.report(r);
    }

    /// Within gesture `key`: the take's channels (`paths`, recorded from inputs `ins`) become
    /// group `t`'s, each laid out by `layout`; a channel recorded from an input the group had
    /// keeps its strip, its mute and its solo. Returns the group's channels.
    pub(super) fn place_group_take(
        &mut self,
        key: &str,
        t: TrackId,
        ins: &[usize],
        paths: &[String],
        layout: crate::audio_tracks::Layout,
    ) -> Result<Group, String> {
        let before = self.multi_of(t).map(|g| g.chans).unwrap_or_default();
        let members = self.studio.regroup(key, t, ins, &before)?;
        for (m, p) in members.iter().zip(paths) {
            self.studio.place_take(key, *m, p, layout)?;
        }
        let chans: Vec<Chan> = ins
            .iter()
            .zip(&members)
            .map(|(i, m)| {
                let was = before.iter().find(|c| c.input == *i).cloned().unwrap_or_default();
                Chan { track: m.0, input: *i, ..was }
            })
            .collect();
        self.studio.apply_chan_mutes(key, &chans)?;
        Ok(Group { chans })
    }

    /// Track `t`'s inputs heard while its helper is open and monitoring is on: a group hears
    /// each picked input through its channel recorded from it (a picked input with no channel
    /// yet is not heard until its first take). One undo step when it changes, as the engine
    /// keeps it.
    pub(super) fn route_group_monitor(&mut self, t: TrackId, on: bool, ins: &[usize]) {
        let Some(g) = self.multi_of(t) else { return };
        let r = self.studio.action("monitor", |s, k| {
            for c in &g.chans {
                let hear = on && ins.contains(&c.input);
                if hear {
                    s.merged(k, "track.input", &serde_json::json!({"tracks": [c.track], "input": format!("In {}", c.input + 1)}))?;
                }
                s.merged(k, "mix.input_monitor", &serde_json::json!({"tracks": [c.track], "value": hear}))?;
            }
            Ok(())
        });
        self.report(r);
    }

    /// The inspector's submixer of a group: per channel its mute (lit while it plays), solo and
    /// pan above (the mixer strip's order), its level (with its meter), its input's number under
    /// them.
    pub(super) fn submixer(&self, t: TrackId) -> Option<Element<'_, Message>> {
        let g = self.multi_of(t)?;
        let color = theme::track_ink(self.audio_color(t));
        let quiet = crate::multitrack::heard(&g.chans);
        let mut rows = Column::new().spacing(theme::ITEM_GAP);
        let mut strips = Row::new().spacing(0);
        for (i, c) in g.chans.iter().enumerate() {
            if i > 0 && i % STRIPS_PER_ROW == 0 {
                rows = rows.push(std::mem::replace(&mut strips, Row::new().spacing(0)).width(Length::Fill));
            }
            let ch = Channel::Audio(c.track);
            let q = quiet.get(i).copied().unwrap_or(false);
            let on = button(container(controls::led(!c.mute, color, true)).center(Length::Fill))
                .width(STRIP_W)
                .height(14)
                .padding(0)
                .style(controls::toggle_style(!c.mute))
                .on_press(sub(t, SubMsg::Mute(i)));
            let solo = button(container(text("s").type_size(theme::CAPTION)).center(Length::Fill))
                .width(STRIP_W)
                .height(14)
                .padding(0)
                .style(controls::toggle_style(c.solo))
                .on_press(sub(t, SubMsg::Solo(i)));
            // Bound controls (see `bind`), hosted by the channels' row (its messages say so):
            // their auto-automate lane opens under it.
            let vol = self.volume_axes(ch);
            let db = self.moved_or(&super::bind::knob_press(vol.clone()), 0, self.studio.volume(ch));
            let mut f = Fader::new(db_to_pos(db), db_text(db));
            (f.color, f.width, f.height, f.dim, f.top_readout) = (color, STRIP_W, FADER_H, q, true);
            f.marks = vec![db_to_pos(0.0)];
            f.meter = Some(self.meters.of(Some(TrackId(c.track))));
            let level = self.bound_fader(vol, None, f, move |k| Message::Mix(MixMsg::Volume(ch, k)));
            // The pan above the level, as on the mixer's strips: the same bead on its wire, the
            // full-size pan in a popover on a click, double-click to centre.
            let label = crate::multitrack::label(c);
            let p = self.strip_pan(ch, format!("{} · {label}", self.channel_name(Channel::Audio(t.0))), q, STRIP_W, None);
            let p = iced::widget::tooltip(p, container(text(format!("{label} · pan: drag, double-click to centre")).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), iced::widget::tooltip::Position::Top).gap(4);
            let name = text(label).type_size(theme::CAPTION).color(if q { theme::text_faint() } else { theme::text_dim() });
            let strip = column![on, solo, space().height(PAN_GAP), p, level, name].spacing(3).align_x(Alignment::Center);
            strips = strips.push(container(strip).width(Length::Fill).center_x(Length::Fill));
        }
        rows = rows.push(strips.width(Length::Fill));
        let missing = self.stacks.get(&t).is_some_and(|s| s.audio.is_none());
        let mut body = Column::new().spacing(theme::ITEM_GAP).push(rows);
        if missing {
            body = body.push(text("a channel's file is missing: it is silent.").type_size(theme::CAPTION).color(theme::text_faint()));
        }
        Some(body.width(Length::Fill).into())
    }

    /// A multitrack take recording onto `t`: per channel, (tick, min, max) of what has come in
    /// since it began, where it lands on the arrangement (at most a few thousand points).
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
        let region = self.studio.looped_region();
        // (Whole passes played before the take began.)
        let passes = (take.start - take.origin).div_euclid((le - ls).max(1)) * (le - ls);
        let live = r.live_take(t)?;
        let skip = (((take.start - first) as f64 / per_block).floor().max(0.0)) as usize;
        let out = live
            .iter()
            .map(|blocks| {
                let upto = blocks.len();
                let blocks = blocks.get(skip.min(upto)..upto).unwrap_or(&[]);
                let group = blocks.len().div_ceil(4000).max(1);
                blocks
                    .chunks(group)
                    .enumerate()
                    .map(|(j, g)| {
                        let p = first + ((skip + j * group) as f64 * per_block).round() as i64;
                        let at = crate::multitrack::arranged(p, take.origin, (ls, le - ls));
                        let at = region.map_or(at, |(a, b)| crate::model::region::fold((p - take.origin - passes) as f64, (a as f64, b as f64)) as i64);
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
    /// picked, levels coming in), `msg=multi-live` (that take recording, a bar and a half in),
    /// `msg=multi` (a four-channel take kept, the group inspected: its submixer) and
    /// `msg=multi-mixer` (that group beside the other tracks in the mixer), all made up on a
    /// detached input.
    pub(super) fn look_multi(&mut self, name: &str) -> bool {
        let _ = self.update(Message::AddAudio);
        let Some(t) = self.audio.first().map(|x| x.track) else { return false };
        let rate = self.studio.engine.session().sample_rate.hz();
        self.use_recorder(soundcraft_playback::record::Recorder::detached(rate, 4));
        let bar = self.studio.samples_at(self.studio.ticks_per_bar());
        let origin = self.studio.samples_at(self.studio.loop_range().0);
        let (h, at) = (origin + bar / 2, 1_000_000_000u64);
        self.rec.fake_clock = Some((h, at));
        // The helper open, its settings made before the take that starts with it.
        self.rec.open = Some(t);
        for m in [RecMsg::Multi(t.0), RecMsg::Pick(t.0, 3)] {
            self.record(m);
        }
        let kept = matches!(name, "multi" | "multi-mixer" | "multi-chop");
        if kept {
            self.record(RecMsg::Pick(t.0, 2));
        }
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
        let Some(start) = self.rec.take.as_ref().map(|k| k.start) else { return false };
        let to = match name {
            "multi-rec" => start + bar / 8,
            "multi-live" => start + bar + bar / 2,
            _ => start + bar / 2 + 2 * bar + bar / 4,
        };
        feed(self, h, to);
        self.rec.fake_clock = Some((to, ns(to)));
        self.rec_tick();
        self.sync();
        if kept {
            // Stopped, its two whole bars kept.
            self.rec_space();
            self.rec_tick();
            self.rec_lane_keep();
            let _ = self.update(Message::Mix(MixMsg::Tab(Channel::Audio(t.0))));
            let chans: Vec<u64> = self.multi_of(t).map(|g| g.chans.iter().map(|c| c.track).collect()).unwrap_or_default();
            if let (Some(a), Some(b)) = (chans.get(1), chans.get(2)) {
                let _ = self.update(Message::Mix(MixMsg::Pan(Channel::Audio(*a), KnobInput::Step { dir: -10, fine: false })));
                let _ = self.update(Message::Mix(MixMsg::Volume(Channel::Audio(*b), KnobInput::Step { dir: -4, fine: false })));
            }
            let _ = self.update(sub(t, SubMsg::Mute(3)));
            // Made-up meters, as a take plays.
            for (k, c) in chans.iter().enumerate() {
                self.meters.show(Some(TrackId(*c)), -14.0 - 4.0 * k as f32, -9.0 - 3.0 * k as f32, 0.0);
            }
            self.meters.show(Some(t), -8.0, -5.0, 0.0);
        }
        if name == "multi-chop" {
            let _ = self.update(Message::Mix(MixMsg::AddFx(soundcraft_dsp::plugins::chop::CHOP_INFO.id.to_string())));
        }
        true
    }
}

#[cfg(test)]
mod tests;
