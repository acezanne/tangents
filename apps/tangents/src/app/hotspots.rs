//! Hotspots: an ad-hoc controller gathered from the inspectors.
//!
//! Every inspector's control rows (the synth's filter pads, its oscillators; tg-piano's touch;
//! an audio track's playback; each effect...) have a small header: their words, a hairline,
//! an outline flame and a chevron. The flame makes the row a hotspot: the panel's flame tab (at
//! the left of the channels' dots) shows every hotspot, grouped by channel in the mixer's order,
//! each group's rows in their inspector's order. A row there is the same control as in its
//! inspector: its messages go through [`HotMsg::Via`], which handles them as if its channel
//! were inspected (its instrument, its drum track), so a pad moved there moves the sound, writes
//! automation, makes its undo step and opens its menus as in the inspector.
//!
//! A row is known by its channel's key (`t12`: its track's id; `main`; `aux0`) and its kind
//! (`synth.pads`, `fx.1.tg-space`: an effect by its slot and plugin), so it keeps across
//! renames, saves and the effects' order; a row that is gone (its effect or track removed, its
//! instrument changed) is dropped, from the hotspots and the folds alike; the instrument switch
//! keeps a dormant instrument's with it and puts them back when it plays again (see
//! `inst_switch`). A duplicated track is
//! a new track: no hotspots of its own.
//!
//! What is gathered and folded is the project's (in its tangents file), a view setting, no undo
//! step. Folds: the inspector's (each row; the effects keep their own opening, one at a time,
//! main's tg-brick and tg-basics open until folded) and the hotspots panel's (each row and each
//! channel's group) are apart, so a row folded away in its inspector can be open here.

use super::{Message, Tangents};
use crate::model::mix::Channel;
use iced::Task;
use soundcraft_engine::model::TrackId;

/// A row of an inspector (see the module text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// The built-in synth: its two pads, oscillators (the voice switch over them), envelopes.
    SynthPads,
    Osc,
    Envs,
    /// tg-piano: its two pads; its touch sliders.
    PianoPads,
    Touch,
    /// tg-mid: its sound; its two pads; its envelope and output.
    MidSound,
    MidPads,
    MidShape,
    /// tg-noise: its sticks and triggers; its lift, gate, key and width.
    NoiseDeck,
    NoiseUnder,
    /// tg-pop: its stick; its plate and springs; where the stick stands and the pickup; how it
    /// is played and the stored bend.
    PopStick,
    PopPlate,
    PopPickup,
    PopPlay,
    /// tg-plate: a part of its panel (as an effect they are one row).
    Plate,
    /// tg-workshop's bench.
    Workshop,
    /// Any other instrument: its sound (a plugin's window, or a built-in's faders).
    Plugin,
    /// The drum sampler: every pad's level; the chosen pad's sound.
    DrumLevels,
    DrumPad,
    /// An audio track: a multitrack group's channels; its playback.
    Channels,
    Playback,
    /// An effect: its slot and plugin.
    Fx(usize, String),
    /// Main's aux return `n`.
    Aux(usize),
}

impl RowKind {
    pub fn key(&self) -> String {
        match self {
            RowKind::SynthPads => "synth.pads".into(),
            RowKind::Osc => "synth.osc".into(),
            RowKind::Envs => "synth.env".into(),
            RowKind::PianoPads => "piano.pads".into(),
            RowKind::Touch => "piano.touch".into(),
            RowKind::MidSound => "mid.sound".into(),
            RowKind::MidPads => "mid.pads".into(),
            RowKind::MidShape => "mid.env".into(),
            RowKind::NoiseDeck => "noise.deck".into(),
            RowKind::NoiseUnder => "noise.under".into(),
            RowKind::PopStick => "pop.stick".into(),
            RowKind::PopPlate => "pop.plate".into(),
            RowKind::PopPickup => "pop.pickup".into(),
            RowKind::PopPlay => "pop.play".into(),
            RowKind::Plate => "plate".into(),
            RowKind::Workshop => "workshop".into(),
            RowKind::Plugin => "plugin".into(),
            RowKind::DrumLevels => "drums.levels".into(),
            RowKind::DrumPad => "drums.pad".into(),
            RowKind::Channels => "audio.channels".into(),
            RowKind::Playback => "audio.playback".into(),
            RowKind::Fx(slot, plugin) => format!("fx.{slot}.{plugin}"),
            RowKind::Aux(n) => format!("aux.{n}"),
        }
    }

    /// The header's words (an effect's and an aux's header is their own).
    pub fn words(&self) -> &'static str {
        match self {
            RowKind::SynthPads => "pads",
            RowKind::Osc => "oscillators",
            RowKind::Envs => "envelopes",
            RowKind::PianoPads => "pads",
            RowKind::Touch => "touch",
            RowKind::MidSound => "sound",
            RowKind::MidPads => "pads",
            RowKind::MidShape => "envelope · output",
            RowKind::NoiseDeck => "sticks · triggers",
            RowKind::NoiseUnder => "lift · gate · key",
            RowKind::PopStick => "stick",
            RowKind::PopPlate => "plate · springs",
            RowKind::PopPickup => "mount · pickup",
            RowKind::PopPlay => "play · bend",
            RowKind::Plate => "plate",
            RowKind::Workshop => "contraption",
            RowKind::Plugin => "sound",
            RowKind::DrumLevels => "pads · level, on above",
            RowKind::DrumPad => "pad",
            RowKind::Channels => "channels · on, solo and pan above the level",
            RowKind::Playback => "playback",
            RowKind::Fx(..) => "effect",
            RowKind::Aux(_) => "aux",
        }
    }
}

/// A row's key: its channel's and its kind's.
pub fn row_key(chan: &str, kind: &RowKind) -> String {
    format!("{chan}:{}", kind.key())
}

#[derive(Clone, Debug)]
pub enum HotMsg {
    /// The hotspots tab: shown, or back to the channel inspected before (`h`).
    Toggle,
    /// A row's flame: in the hotspots or out (its key).
    Flame(String),
    /// A row's chevron in its inspector (its key).
    Fold(String),
    /// A row's or a channel group's chevron in the hotspots panel (its key).
    HotFold(String),
    /// A group's name: that channel's inspector.
    Jump(Channel),
    /// A control's message in the hotspots panel, for channel `ch` (see the module text).
    Via(Channel, Box<Message>),
}

/// `m` from a control in the hotspots panel, of channel `ch`.
pub fn via(ch: Channel, m: Message) -> Message {
    Message::Hot(HotMsg::Via(ch, Box::new(m)))
}

/// What [`Tangents::enter`] changed, to put back.
struct Saved {
    tab: Channel,
    synth: (TrackId, soundcraft_engine::model::ClipId, usize),
    drums: (TrackId, soundcraft_engine::model::ClipId),
    lane: (String, bool, Vec<i64>, Option<TrackId>),
    open: (std::collections::BTreeSet<usize>, Option<usize>),
    automated: Vec<String>,
}

impl Tangents {
    /// A channel's key: its track's id (`t12`); main's and the auxes' by name.
    pub(super) fn chan_key(&self, ch: Channel) -> String {
        match ch {
            Channel::Main => "main".into(),
            Channel::Aux(n) => format!("aux{n}"),
            _ => self.studio.channel_track(ch).map_or_else(String::new, |t| format!("t{}", t.0)),
        }
    }

    /// Every channel with an inspector, in the mixer's order (the auxes after main).
    pub(super) fn hot_channels(&self) -> Vec<Channel> {
        let mut all = self.tab_order();
        all.extend((0..crate::mixer::AUX.len()).map(Channel::Aux));
        all
    }

    /// The instrument and drum track a control of `ch` is about (the active ones where `ch` has
    /// none).
    pub(super) fn scope_tracks(&self, ch: Channel) -> (TrackId, TrackId) {
        let t = self.studio.channel_track(ch);
        match ch {
            Channel::Inst(_) | Channel::Roll(_) => (t.unwrap_or(self.studio.synth), self.studio.drums),
            Channel::Drums | Channel::DrumTrack(_) => (self.studio.synth, t.unwrap_or(self.studio.drums)),
            _ => (self.studio.synth, self.studio.drums),
        }
    }

    /// The instrument's rows of `ch` (an instrument's, a drum track's, an audio track's), in
    /// its inspector's order; none for main and the auxes.
    pub(super) fn sound_rows(&self, ch: Channel) -> Vec<RowKind> {
        let Some(t) = self.studio.channel_track(ch) else { return Vec::new() };
        let id = self.studio.instrument(t);
        match ch {
            Channel::Inst(_) | Channel::Roll(_) => match id.as_deref() {
                Some(crate::studio::SYNTH) => vec![RowKind::SynthPads, RowKind::Osc, RowKind::Envs],
                Some(soundcraft_dsp::plugins::piano::PIANO_ID) => vec![RowKind::PianoPads, RowKind::Touch],
                Some(soundcraft_dsp::plugins::mid::MID_ID) => vec![RowKind::MidSound, RowKind::MidPads, RowKind::MidShape],
                Some(soundcraft_dsp::plugins::noise::NOISE_ID) => vec![RowKind::NoiseDeck, RowKind::NoiseUnder],
                Some(soundcraft_dsp::plugins::pop::POP_ID) => vec![RowKind::PopStick, RowKind::PopPlate, RowKind::PopPickup, RowKind::PopPlay],
                Some(soundcraft_dsp::plugins::plate::PLATE_ID) => vec![RowKind::Plate],
                Some(soundcraft_dsp::plugins::workshop::WORKSHOP_ID) => vec![RowKind::Workshop],
                _ => vec![RowKind::Plugin],
            },
            Channel::Drums | Channel::DrumTrack(_) => match id.as_deref() {
                Some(crate::model::drums::DRUM_SAMPLER) => vec![RowKind::DrumLevels, RowKind::DrumPad],
                Some(_) => vec![RowKind::Plugin],
                None => Vec::new(),
            },
            Channel::Audio(_) => {
                let mut rows = Vec::new();
                if self.multi_of(t).is_some() {
                    rows.push(RowKind::Channels);
                }
                rows.push(RowKind::Playback);
                rows
            }
            Channel::Main | Channel::Aux(_) => Vec::new(),
        }
    }

    /// Every row of `ch`'s inspector, in its order: its sound's (main: its aux returns with an
    /// effect), then its effects.
    pub(super) fn rows_of(&self, ch: Channel) -> Vec<RowKind> {
        let mut rows = self.sound_rows(ch);
        if ch == Channel::Main {
            rows.extend((0..crate::mixer::AUX.len()).filter(|n| self.studio.aux_effect(*n).is_some()).map(RowKind::Aux));
        }
        // (A drum track's chain a, then its b, see `drum_fx`.)
        rows.extend([false, true].into_iter().flat_map(|b| self.studio.chain(ch, b)).map(|f| RowKind::Fx(f.slot, f.plugin)));
        rows
    }

    /// The hotspots, grouped: each channel with any (the mixer's order) and its rows (its
    /// inspector's order).
    pub(super) fn hot_groups(&self) -> Vec<(Channel, Vec<RowKind>)> {
        let hot = &self.projects.meta.hotspots;
        if hot.is_empty() {
            return Vec::new();
        }
        self.hot_channels()
            .into_iter()
            .filter_map(|ch| {
                let chan = self.chan_key(ch);
                let rows: Vec<RowKind> = self.rows_of(ch).into_iter().filter(|k| hot.contains(&row_key(&chan, k))).collect();
                (!rows.is_empty()).then_some((ch, rows))
            })
            .collect()
    }

    pub(super) fn is_hot(&self, key: &str) -> bool {
        self.projects.meta.hotspots.iter().any(|k| k == key)
    }

    /// Drops the hotspots and folds of rows that are gone (an effect or a track removed, an
    /// instrument changed). After every message; nothing to do without any.
    pub(super) fn prune_rows(&mut self) {
        let m = &self.projects.meta;
        if m.hotspots.is_empty() && m.rows_folded.is_empty() && m.hot_folded.is_empty() {
            return;
        }
        let mut valid = std::collections::HashSet::new();
        for ch in self.hot_channels() {
            let chan = self.chan_key(ch);
            if chan.is_empty() {
                continue;
            }
            for k in self.rows_of(ch) {
                valid.insert(row_key(&chan, &k));
            }
            valid.insert(chan);
        }
        let m = &self.projects.meta;
        let stale = m.hotspots.iter().chain(&m.rows_folded).chain(&m.hot_folded).any(|k| !valid.contains(k));
        if stale {
            self.projects.edit_rows(|hot, rows, groups| {
                // The voice was a row of its own: a hotspot of it is the oscillators' now (its
                // folds are gone).
                for k in hot.iter_mut() {
                    if let Some(chan) = k.strip_suffix(":synth.out") {
                        *k = row_key(chan, &RowKind::Osc);
                    }
                }
                let mut seen = std::collections::HashSet::new();
                hot.retain(|k| seen.insert(k.clone()));
                hot.retain(|k| valid.contains(k));
                rows.retain(|k| valid.contains(k));
                groups.retain(|k| valid.contains(k));
            });
        }
    }

    pub(super) fn hot_msg(&mut self, m: HotMsg) -> Task<Message> {
        match m {
            HotMsg::Toggle => {
                self.view.hotspots = !self.view.hotspots;
                self.view.popup = None;
            }
            HotMsg::Flame(key) => self.projects.edit_rows(|hot, _, _| match hot.iter().position(|k| *k == key) {
                Some(i) => {
                    hot.remove(i);
                }
                None => hot.push(key),
            }),
            HotMsg::Fold(key) => self.projects.edit_rows(|_, rows, _| flip(rows, key)),
            HotMsg::HotFold(key) => self.projects.edit_rows(|_, _, groups| flip(groups, key)),
            HotMsg::Jump(ch) => {
                self.view.hotspots = false;
                self.set_tab(ch);
            }
            HotMsg::Via(ch, m) => return self.via(ch, *m),
        }
        Task::none()
    }

    /// `m` handled as if `ch` were inspected (its instrument active, its drum track edited),
    /// then everything as it was. Its press already passed the control interceptors (a menu,
    /// pick mode: see `dispatch`), which read through `Via`.
    fn via(&mut self, ch: Channel, m: Message) -> Task<Message> {
        let saved = self.enter(ch);
        let task = self.handle(m);
        self.leave(saved);
        task
    }

    fn enter(&mut self, ch: Channel) -> Saved {
        let s = &self.studio;
        let saved = Saved {
            tab: self.view.tab,
            synth: (s.synth, s.synth_clip, s.active),
            drums: (s.drums, s.drum_clip),
            lane: (self.view.lane_param.clone(), self.view.lane_open, self.view.lane_selection.clone(), s.lane_track),
            open: (self.view.fx_open.clone(), self.view.aux_open),
            automated: self.automated.clone(),
        };
        match ch {
            Channel::Inst(i) => self.studio.set_active(i),
            Channel::Roll(t) => self.studio.focus_roll(TrackId(t)),
            Channel::Drums | Channel::DrumTrack(_) => {
                if let Some(t) = self.studio.channel_track(ch) {
                    self.studio.focus_drums(t);
                }
            }
            _ => {}
        }
        self.view.tab = ch;
        if self.studio.synth != saved.synth.0 {
            self.automated = self.studio.automated(self.studio.synth);
        }
        saved
    }

    fn leave(&mut self, saved: Saved) {
        let other = self.studio.synth != saved.synth.0;
        self.view.tab = saved.tab;
        (self.studio.synth, self.studio.synth_clip, self.studio.active) = saved.synth;
        (self.studio.drums, self.studio.drum_clip) = saved.drums;
        (self.view.lane_param, self.view.lane_open, self.view.lane_selection, self.studio.lane_track) = saved.lane;
        (self.view.fx_open, self.view.aux_open) = saved.open;
        self.automated = saved.automated;
        if other {
            // The lane is the active instrument's again (a control there may have read the
            // other's).
            self.refresh_lane();
        }
    }

    /// The panel's next stop for ctrl tab and the d-pad (false: the one before): the hotspots
    /// first, then the channels in the tabs' order, round.
    pub(super) fn cycle_stop(&mut self, forward: bool) {
        let order = self.tab_order();
        let now = match self.tab() {
            Channel::Aux(_) => Channel::Main,
            c => c,
        };
        // Stop 0 is the hotspots, then the channels.
        let n = order.len() + 1;
        let at = if self.view.hotspots { 0 } else { order.iter().position(|c| *c == now).map_or(0, |i| i + 1) };
        let next = if forward { (at + 1) % n } else { (at + n - 1) % n };
        if next == 0 {
            self.view.hotspots = true;
        } else {
            self.view.hotspots = false;
            self.set_tab(order[next - 1]);
        }
    }
}

fn flip(set: &mut std::collections::BTreeSet<String>, key: String) {
    if !set.remove(&key) {
        set.insert(key);
    }
}

/// The look's steps (see `look`): `hotspots` (the tab), `inspect:<channel>` (its inspector),
/// `add-fx:<channel>:<plugin>` (an effect added to it), `fx-auto:<channel>:<n>:<param>` (its
/// n-th effect's parameter given a lane), `hotspot:<channel>:<row>` (a row's
/// flame), `collapse:<channel>:<row>` (its fold in its inspector), `hot-collapse:<channel>`
/// and `hot-collapse:<channel>:<row>` (a group's or a row's fold in the hotspots panel).
/// A channel: `i0` (an instrument), `a0` (an audio track, top first), `d0` (a drum track,
/// the default last), `r0` (a piano roll track), `drums`, `main`. A row: its kind's key
/// (`synth.pads`), or `fx0` (the channel's first effect), `fx1`...
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    if name == "hotspots" {
        let _ = app.update(Message::Hot(HotMsg::Toggle));
        return Some(true);
    }
    let (what, rest) = name.split_once(':')?;
    if what == "add-fx" {
        let (chan, plugin) = rest.split_once(':')?;
        let Some(ch) = look_channel(app, chan) else { return Some(false) };
        let _ = app.update(Message::Mix(super::mixer::MixMsg::Tab(ch)));
        let _ = app.update(Message::Mix(super::mixer::MixMsg::AddFx(plugin.into())));
        return Some(true);
    }
    if what == "fx-auto" {
        let mut at = rest.split(':');
        let ch = at.next().and_then(|c| look_channel(app, c));
        let fx = at.next().and_then(|n| n.parse::<usize>().ok()).and_then(|n| app.studio.effects(ch?).into_iter().nth(n));
        let param = fx.as_ref().and_then(|f| soundcraft_dsp::plugin_info(&f.plugin)?.param(at.next()?));
        let (Some(ch), Some(fx), Some(p)) = (ch, fx, param) else { return Some(false) };
        let r = app.studio.action("look", |s, k| s.write_fx_point(k, (ch, fx.slot), p.id, 0, p.from_normalized(0.7), None));
        app.report(r);
        return Some(true);
    }
    if what == "inspect" {
        let Some(ch) = look_channel(app, rest) else { return Some(false) };
        let _ = app.update(Message::Mix(super::mixer::MixMsg::Tab(ch)));
        return Some(true);
    }
    if !matches!(what, "hotspot" | "collapse" | "hot-collapse") {
        return None;
    }
    let (chan, row) = match rest.split_once(':') {
        Some((c, r)) => (c, Some(r)),
        None => (rest, None),
    };
    let Some(ch) = look_channel(app, chan) else { return Some(false) };
    let chan = app.chan_key(ch);
    let key = match row {
        None => chan,
        Some(r) => {
            let rows = app.rows_of(ch);
            let fx: Vec<&RowKind> = rows.iter().filter(|k| matches!(k, RowKind::Fx(..))).collect();
            let kind = match r.strip_prefix("fx").and_then(|n| n.parse::<usize>().ok()) {
                Some(n) => fx.get(n).copied().cloned(),
                None => rows.iter().find(|k| k.key() == r).cloned(),
            };
            let Some(kind) = kind else { return Some(false) };
            row_key(&chan, &kind)
        }
    };
    let m = match what {
        "hotspot" => HotMsg::Flame(key),
        "collapse" => HotMsg::Fold(key),
        _ => HotMsg::HotFold(key),
    };
    let _ = app.update(Message::Hot(m));
    Some(true)
}

fn look_channel(app: &Tangents, s: &str) -> Option<Channel> {
    let nth = |p: &str| s.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    match s {
        "drums" => Some(Channel::Drums),
        "main" => Some(Channel::Main),
        _ if s.starts_with('i') => nth("i").map(Channel::Inst),
        _ if s.starts_with('a') => app.studio.audio_channels().get(nth("a")?).copied(),
        _ if s.starts_with('d') => app.studio.drum_channels().get(nth("d")?).copied(),
        _ if s.starts_with('r') => app.studio.roll_channels().get(nth("r")?).copied(),
        _ => None,
    }
}

/// A knob's press, for tests.
#[cfg(test)]
pub(super) fn knob(id: &'static str, input: crate::ui::knob::KnobInput) -> Message {
    Message::Knob(crate::ui::knob::KnobEvent { id, input })
}

#[cfg(test)]
mod tests;
