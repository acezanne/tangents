//! The mixer on the engine: each channel's track, its volume, pan, mute and solo, and its effects
//! (the track's insert chain), read from the session and changed through the engine's `mix.*`
//! commands, so every change is in the document and its undo history.
//!
//! The main channel is a master-fader track (`TrackKind::Master`), which the engine runs over the
//! whole main mix (its volume, then its inserts). A new project has none: the first edit of the
//! main channel makes it, in the same undo step. Until then the main output plays at 0 dB.
//!
//! Two aux returns carry send effects (typically a reverb and a delay). Each is the engine's own
//! send/return: a bus ("aux 1", "aux 2"), and an aux track of the same name that takes the bus as
//! its input, runs the slot's effect as its insert and plays into main. Every track's send slot
//! 1 and 2 feed the buses, post-fader. They are made on first use, in that edit's undo step, and
//! found again by name in a saved project. An aux with no effect is muted, so its sends are
//! silent rather than doubling the dry sound; an effect put in an aux is set fully wet.

use crate::model::mix::{Channel, DB_OFF, pan_of, pans_for};
use crate::studio::{Res, Studio};
use serde_json::json;
use soundcraft_engine::model::{INSERT_SLOTS, Insert, Route, TrackId, TrackKind};

/// The aux returns' names (their bus's and their track's).
pub const AUX: [&str; 2] = ["aux 1", "aux 2"];

/// One effect of a track's chain: its slot, plugin id, whether it is bypassed, and whether it is
/// on a drum track's chain b (see `drum_fx`).
#[derive(Clone, Debug, PartialEq)]
pub struct Fx {
    pub slot: usize,
    pub plugin: String,
    pub bypass: bool,
    pub b: bool,
}

impl Studio {
    /// The main channel's track, if it has been made.
    pub fn main_track(&self) -> Option<TrackId> {
        self.engine.session().tracks.iter().find(|t| t.kind == TrackKind::Master).map(|t| t.id)
    }

    /// The track of `ch` (the main channel's only once made).
    pub fn channel_track(&self, ch: Channel) -> Option<TrackId> {
        match ch {
            Channel::Inst(i) => self.instruments().get(i).map(|i| i.track),
            Channel::Drums => Some(self.base_drums),
            Channel::DrumTrack(t) => Some(TrackId(t)).filter(|t| self.is_drum_track(*t)),
            Channel::Audio(t) => Some(TrackId(t)).filter(|t| self.is_audio_track(*t)),
            Channel::Roll(t) => Some(TrackId(t)).filter(|t| self.is_roll_track(*t)),
            Channel::Main => self.main_track(),
            Channel::Aux(n) => self.aux_track(n),
        }
    }

    /// Aux return `n`'s track, if it has been made.
    pub fn aux_track(&self, n: usize) -> Option<TrackId> {
        let name = AUX.get(n)?;
        self.engine.session().tracks.iter().find(|t| t.kind == TrackKind::Aux && t.name == *name).map(|t| t.id)
    }

    /// Aux return `n`'s track for an edit: made (with its bus, muted while it has no effect) if
    /// need be, in gesture `key`. A bus of that name already there is taken, not doubled.
    pub(crate) fn aux_for_edit(&mut self, key: &str, n: usize) -> Res<TrackId> {
        if let Some(t) = self.aux_track(n) {
            return Ok(t);
        }
        let name = AUX.get(n).ok_or_else(|| "no such aux".to_string())?;
        let v = self.merged(key, "track.new", &json!({"kind": "aux", "name": name}))?;
        let t = v["tracks"][0].as_u64().ok_or_else(|| "track.new: no track".to_string())?;
        self.merged(key, "track.input", &json!({"tracks": [t], "input": name}))?;
        self.merged(key, "mix.mute", &json!({"tracks": [t], "value": true}))?;
        Ok(TrackId(t))
    }

    /// Aux return `n`'s effect: its plugin id (an aux holds one).
    pub fn aux_effect(&self, n: usize) -> Option<String> {
        self.effects(Channel::Aux(n)).into_iter().next().map(|f| f.plugin)
    }

    /// Puts `plugin` in aux return `n` (in place of what was there), fully wet, and unmutes it.
    pub fn set_aux_effect(&mut self, key: &str, n: usize, plugin: &str) -> Res<()> {
        let t = self.aux_for_edit(key, n)?;
        for fx in self.effects(Channel::Aux(n)) {
            self.merged(key, "mix.insert_remove", &json!({"track": t.0, "slot": fx.slot}))?;
            self.clear_slot_lanes(key, t, fx.slot)?;
        }
        self.merged(key, "mix.insert", &json!({"track": t.0, "slot": 0, "plugin": plugin}))?;
        // A return carries only the effect: the dry sound is already in main.
        if let Some(mix) = soundcraft_dsp::plugin_info(plugin).and_then(|i| i.param("mix")) {
            self.merged(key, "mix.insert_param", &json!({"track": t.0, "slot": 0, "param": "mix", "value": mix.max}))?;
        }
        self.set_duck_defaults(key, Channel::Aux(n), 0)?;
        self.merged(key, "mix.mute", &json!({"tracks": [t.0], "value": false})).map(drop)
    }

    /// Empties aux return `n` (and mutes it, so its sends fall silent).
    pub fn clear_aux(&mut self, key: &str, n: usize) -> Res<()> {
        let Some(t) = self.aux_track(n) else { return Ok(()) };
        for fx in self.effects(Channel::Aux(n)) {
            self.merged(key, "mix.insert_remove", &json!({"track": t.0, "slot": fx.slot}))?;
            self.clear_slot_lanes(key, t, fx.slot)?;
        }
        self.merged(key, "mix.mute", &json!({"tracks": [t.0], "value": true})).map(drop)
    }

    /// `ch`'s send to aux `n` in dB (off if it has none).
    pub fn send(&self, ch: Channel, n: usize) -> f32 {
        let bus = AUX.get(n).and_then(|name| self.engine.session().bus_by_name(name)).map(|b| b.id);
        let Some(bus) = bus else { return DB_OFF };
        let track = self.channel_track(ch).and_then(|t| self.engine.session().track(t));
        track.and_then(|t| t.mixer.sends.get(n)).and_then(Option::as_ref).filter(|s| s.target == Route::Bus(bus)).map_or(DB_OFF, |s| s.level_db)
    }

    /// Sets `ch`'s send to aux `n` (making the aux and the send if need be), post-fader.
    pub fn set_send(&mut self, key: &str, ch: Channel, n: usize, db: f32) -> Res<()> {
        if !matches!(ch, Channel::Inst(_) | Channel::Drums | Channel::DrumTrack(_) | Channel::Audio(_) | Channel::Roll(_)) {
            return Err("only a track sends to an aux".into());
        }
        self.aux_for_edit(key, n)?;
        let t = self.track_for_edit(key, ch)?;
        let name = AUX.get(n).ok_or_else(|| "no such aux".to_string())?;
        self.merged(key, "mix.send", &json!({"track": t.0, "slot": n, "bus": name, "level_db": db})).map(drop)
    }

    /// The track of `ch` for an edit: the main channel's is made first if need be (in gesture `key`).
    pub(crate) fn track_for_edit(&mut self, key: &str, ch: Channel) -> Res<TrackId> {
        if let Channel::Aux(n) = ch {
            return self.aux_for_edit(key, n);
        }
        if ch == Channel::Main && self.main_track().is_none() {
            self.merged(key, "track.new", &json!({"kind": "master", "name": "main"}))?;
        }
        self.channel_track(ch).ok_or_else(|| "no such channel".to_string())
    }

    /// `ch`'s volume in dB (0 for a main channel not made yet).
    pub fn volume(&self, ch: Channel) -> f32 {
        self.channel_track(ch).and_then(|t| self.engine.session().track(t)).map_or(0.0, |t| t.mixer.volume_db)
    }

    pub fn set_volume(&mut self, key: &str, ch: Channel, db: f32) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        self.merged(key, "mix.volume", &json!({"tracks": [t.0], "db": db})).map(drop)
    }

    /// `ch`'s pan, -1 (left) to 1 (right), from its panners (see [`pans_for`]).
    pub fn pan(&self, ch: Channel) -> f32 {
        self.channel_track(ch).and_then(|t| self.engine.session().track(t)).map_or(0.0, |t| pan_of(&t.mixer.pan))
    }

    pub fn set_pan(&mut self, key: &str, ch: Channel, pan: f32) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        let panners = self.engine.session().track(t).map_or(0, |t| t.mixer.pan.len());
        if panners == 1 {
            return self.merged(key, "mix.pan", &json!({"tracks": [t.0], "pan": pan})).map(drop);
        }
        let (l, r) = pans_for(pan);
        self.merged(key, "mix.pan", &json!({"tracks": [t.0], "pan": l, "index": 0}))?;
        self.merged(key, "mix.pan", &json!({"tracks": [t.0], "pan": r, "index": 1})).map(drop)
    }

    pub fn soloed(&self, track: TrackId) -> bool {
        self.engine.session().track(track).is_some_and(|t| t.mixer.solo)
    }

    /// Solo on or off (not exclusive: several channels can be soloed together).
    pub fn set_solo(&mut self, key: &str, track: TrackId, on: bool) -> Res<()> {
        self.merged(key, "mix.solo", &json!({"tracks": [track.0], "value": on, "exclusive": false})).map(drop)
    }

    /// Whether a track other than the instruments (a drum or an audio track) is soloed.
    pub fn solo_outside_instruments(&self) -> bool {
        self.drum_tracks().iter().any(|d| self.soloed(d.track))
            || self.audio_tracks().iter().any(|a| self.soloed(a.track))
            || self.roll_tracks().iter().any(|r| self.soloed(r.track))
    }

    /// The piano roll instruments' channels, top to bottom (the newest first).
    pub fn roll_channels(&self) -> Vec<Channel> {
        self.roll_tracks().iter().map(|r| Channel::Roll(r.track.0)).collect()
    }

    /// The audio tracks' channels, top to bottom (the newest first).
    pub fn audio_channels(&self) -> Vec<Channel> {
        self.audio_tracks().iter().map(|a| Channel::Audio(a.track.0)).collect()
    }

    /// An audio track's number among the audio tracks, in the order they were added: its colour.
    pub fn audio_number(&self, t: TrackId) -> usize {
        let s = self.engine.session();
        // A group is one (its channels are not shown, see `crate::multitrack`).
        s.tracks
            .iter()
            .filter(|x| matches!(x.kind, TrackKind::Audio | TrackKind::Folder) && !crate::multitrack::is_member(x))
            .position(|x| x.id == t)
            .unwrap_or(0)
    }

    /// The mixer channel of drum track `t`.
    pub fn drum_channel(&self, t: TrackId) -> Channel {
        if t == self.base_drums { Channel::Drums } else { Channel::DrumTrack(t.0) }
    }

    /// The drum tracks' channels, top to bottom (the default last).
    pub fn drum_channels(&self) -> Vec<Channel> {
        self.drum_tracks().iter().map(|d| self.drum_channel(d.track)).collect()
    }

    /// A drum track's place among the added ones by its name ("drums 2" is 1), 0 for the default:
    /// its tint of the drum colour.
    pub fn drum_number(&self, t: TrackId) -> usize {
        let name = self.engine.session().track(t).map(|t| t.name.clone()).unwrap_or_default();
        name.strip_prefix("drums ").and_then(|n| n.parse::<usize>().ok()).map_or(0, |n| n.saturating_sub(1))
    }

    /// The effects of `ch`'s track, in chain order (a drum track's of both its chains, see
    /// [`Self::chain`]).
    pub fn effects(&self, ch: Channel) -> Vec<Fx> {
        let Some(t) = self.channel_track(ch).and_then(|t| self.engine.session().track(t)) else { return Vec::new() };
        t.mixer
            .inserts
            .iter()
            .enumerate()
            .filter_map(|(slot, i)| {
                i.as_ref().map(|i| Fx { slot, plugin: i.plugin.clone(), bypass: i.bypass, b: soundcraft_mix::drum_chains::on_b(t, i) })
            })
            .collect()
    }

    /// The insert in `slot` of `ch`'s track.
    pub fn insert(&self, ch: Channel, slot: usize) -> Option<Insert> {
        let t = self.channel_track(ch)?;
        self.engine.session().track(t)?.mixer.inserts.get(slot)?.clone()
    }

    /// A built-in effect parameter's value (its default if unset).
    pub fn fx_param(&self, ch: Channel, slot: usize, id: &str) -> Option<f32> {
        let ins = self.insert(ch, slot)?;
        let info = soundcraft_dsp::plugin_info(&ins.plugin)?.param(id)?;
        Some(ins.params.get(id).copied().unwrap_or(info.default))
    }

    /// Whether the effect in `slot` of `ch` is in main's mastering preview (heard, not recorded
    /// into a mixdown; see `soundcraft_mix::mastering`).
    pub fn in_mastering(&self, ch: Channel, slot: usize) -> bool {
        ch == Channel::Main && slot >= self.mastering_slot()
    }

    /// How many of main's effects are inserts (the mastering preview's come after them).
    pub fn main_inserts(&self) -> usize {
        let from = self.mastering_slot();
        self.effects(Channel::Main).iter().filter(|f| f.slot < from).count()
    }

    fn mastering_slot(&self) -> usize {
        let main = self.main_track().and_then(|t| self.engine.session().track(t));
        main.map_or(0, |t| soundcraft_mix::mastering::starts_at(&t.mixer.inserts))
    }

    /// Appends `plugin` to `ch`'s chain (the first free slot; on main to its inserts, a mastering
    /// effect to its mastering preview, see [`Self::add_effect_in`]); returns the slot.
    pub fn add_effect(&mut self, key: &str, ch: Channel, plugin: &str) -> Res<usize> {
        self.add_effect_in(key, ch, plugin, false).map(|(slot, _)| slot)
    }

    /// [`Self::add_effect`]; on main at the end of its mastering preview (`second`, or an
    /// effect that is always there; tg-match in front of a tg-brick there), else at the end of its
    /// inserts. On a drum track at the end of its chain b (`second`) or a. The effects after it may
    /// move to other slots: where each old slot went is returned too.
    pub fn add_effect_in(&mut self, key: &str, ch: Channel, plugin: &str, second: bool) -> Res<(usize, Option<Vec<usize>>)> {
        let inserts = self.main_inserts();
        let t = self.track_for_edit(key, ch)?;
        let mut p = json!({"track": t.0, "plugin": plugin});
        if second && self.has_chain_b(t) {
            p["chain_b"] = json!(true);
        }
        let v = self.merged(key, "mix.insert", &p)?;
        let slot = v["slot"].as_u64().and_then(|s| usize::try_from(s).ok()).ok_or_else(|| "mix.insert: no slot".to_string())?;
        if ch != Channel::Main {
            return if self.effects(ch).iter().any(|f| f.b) { self.place_at_chain_end(key, ch, slot) } else { Ok((slot, None)) };
        }
        let mastering = second || soundcraft_mix::mastering::always(plugin);
        let chain = self.effects(ch);
        let from = chain.iter().position(|f| f.slot == slot).unwrap_or(0);
        // tg-match goes in front of the limiter (tg-brick stays last); the rest at the end.
        let limiter = |f: &Fx| f.plugin == soundcraft_dsp::plugins::brick::BRICK_INFO.id;
        let before_limiter =
            chain.iter().filter(|f| f.slot != slot).position(limiter).filter(|_| plugin == soundcraft_dsp::plugins::matching::MATCH_INFO.id);
        let last = chain.len().saturating_sub(1);
        let to = if mastering { before_limiter.map_or(last, |at| at.max(inserts)) } else { inserts };
        let moved = self.place_main_effect(key, from, to, inserts + usize::from(!mastering))?;
        Ok((chain.get(to).map_or(slot, |f| f.slot), moved))
    }

    /// Within gesture `key`: main's effect at chain place `from` goes to place `to`, and the first
    /// `inserts` of the chain are then its inserts, the rest its mastering preview. Where each old
    /// slot went (None: none moved).
    pub fn place_main_effect(&mut self, key: &str, from: usize, to: usize, inserts: usize) -> Res<Option<Vec<usize>>> {
        let t = self.track_for_edit(key, Channel::Main)?;
        let slots: Vec<usize> = self.effects(Channel::Main).iter().map(|f| f.slot).collect();
        let order = crate::model::fx_order::order_for_move(&slots, from, to, INSERT_SLOTS);
        if order.is_none() && self.main_inserts() == inserts {
            return Ok(None);
        }
        let moved = order.as_deref().map(crate::model::fx_order::moved_to);
        let order = order.unwrap_or_else(|| (0..INSERT_SLOTS).collect());
        let mastering = slots.get(inserts).copied().unwrap_or(INSERT_SLOTS);
        self.merged(key, "mix.insert_order", &json!({"track": t.0, "order": order, "mastering": mastering}))?;
        Ok(moved)
    }

    /// Removes the effect in `slot` of `ch`, and its automation lanes' points with it (a lane
    /// addresses a slot, so they would drive whatever goes there next). Main's other effects stay
    /// in their sections.
    pub fn remove_effect(&mut self, key: &str, ch: Channel, slot: usize) -> Res<()> {
        let inserts = self.main_inserts() - usize::from(ch == Channel::Main && !self.in_mastering(ch, slot) && self.insert(ch, slot).is_some());
        let t = self.track_for_edit(key, ch)?;
        self.merged(key, "mix.insert_remove", &json!({"track": t.0, "slot": slot}))?;
        if ch == Channel::Main {
            self.place_main_effect(key, 0, 0, inserts)?;
        }
        self.clear_slot_lanes(key, t, slot)
    }

    /// Within gesture `key`: the send side of `ch`'s tg-basics in `slot` back to its defaults
    /// (its parameters, its tap and level, its bypass), its lanes emptied (see `app::basics`).
    pub fn reset_basics_send(&mut self, key: &str, ch: Channel, slot: usize) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        let info = &soundcraft_dsp::plugins::basics::BASICS_INFO;
        for p in info.params.iter().filter(|p| p.id.starts_with(soundcraft_dsp::plugins::basics::SEND_PREFIX)) {
            self.set_track_fx_param(key, t, slot, p.id, p.default)?;
        }
        self.clear_slot_lanes_where(key, t, slot, |p| p.starts_with(soundcraft_dsp::plugins::basics::SEND_PREFIX))
    }

    /// Within gesture `key`: empties every automation lane of insert `slot` of track `t`.
    fn clear_slot_lanes(&mut self, key: &str, t: TrackId, slot: usize) -> Res<()> {
        self.clear_slot_lanes_where(key, t, slot, |_| true)
    }

    /// [`Self::clear_slot_lanes`] of the parameters `which` says.
    fn clear_slot_lanes_where(&mut self, key: &str, t: TrackId, slot: usize, which: impl Fn(&str) -> bool) -> Res<()> {
        let Ok(s8) = u8::try_from(slot) else { return Ok(()) };
        let params: Vec<String> = self
            .engine
            .session()
            .track(t)
            .map(|tr| {
                tr.automation
                    .iter()
                    .filter(|l| !l.points.is_empty())
                    .filter_map(|l| match &l.param {
                        soundcraft_engine::model::AutoParam::Plugin { slot, param } if *slot == s8 && which(param) => Some(param.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        for p in params {
            self.merged(key, "automation.clear", &json!({"track": t.0, "param": format!("plugin:{slot}:{p}"), "start": 0, "end": i64::MAX / 2}))?;
        }
        Ok(())
    }

    /// Bypass on or off (the mixer skips a bypassed insert).
    pub fn set_bypass(&mut self, key: &str, ch: Channel, slot: usize, on: bool) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        self.merged(key, "mix.insert_bypass", &json!({"track": t.0, "slot": slot, "value": on})).map(drop)
    }

    pub fn set_fx_param(&mut self, key: &str, ch: Channel, slot: usize, id: &str, value: f32) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        self.set_track_fx_param(key, t, slot, id, value)
    }

    /// Within gesture `key`: several parameters of `ch`'s insert `slot` at once, and (`name`) the
    /// name the insert carries with them, as one command (tg-match's analysis and its
    /// reference's name).
    pub fn set_fx_params(&mut self, key: &str, ch: Channel, slot: usize, values: &[(&str, f32)], name: Option<&str>) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        let params: serde_json::Map<String, serde_json::Value> = values.iter().map(|(id, v)| ((*id).to_string(), json!(v))).collect();
        let mut p = json!({"track": t.0, "slot": slot, "params": params});
        if let Some(name) = name {
            p["preset"] = json!(name);
        }
        self.merged(key, "mix.insert_params", &p).map(drop)
    }

    /// [`Self::set_fx_param`] on track `t`'s insert, whatever channel shows it.
    pub fn set_track_fx_param(&mut self, key: &str, t: TrackId, slot: usize, id: &str, value: f32) -> Res<()> {
        self.merged(key, "mix.insert_param", &json!({"track": t.0, "slot": slot, "param": id, "value": value})).map(drop)
    }

    /// Within gesture `key`: a tg-basics (every parameter stored at its default) as track `t`'s
    /// next insert (a new track's first). Transparent at its defaults.
    pub fn add_basics(&mut self, key: &str, t: TrackId) -> Res<usize> {
        let info = &soundcraft_dsp::plugins::basics::BASICS_INFO;
        let v = self.merged(key, "mix.insert", &json!({"track": t.0, "plugin": info.id}))?;
        let slot = v["slot"].as_u64().and_then(|s| usize::try_from(s).ok()).ok_or_else(|| "mix.insert: no slot".to_string())?;
        for p in info.params {
            self.set_track_fx_param(key, t, slot, p.id, p.default)?;
        }
        Ok(slot)
    }

    /// [`Self::add_basics`] on a track just made, when the project wants it (see
    /// [`Studio::basics_on_new`]).
    pub fn basics_for_new(&mut self, key: &str, t: TrackId) -> Res<()> {
        if self.basics_on_new {
            self.add_basics(key, t)?;
        }
        Ok(())
    }

    /// Stores every parameter of a tangents effect (the tg- family) at its default, so lanes on
    /// them play from the start (the engine automates the parameters an insert stores). Other
    /// effects are left as they come.
    pub fn store_defaults(&mut self, key: &str, ch: Channel, slot: usize) -> Res<()> {
        let Some(info) = self.insert(ch, slot).and_then(|i| soundcraft_dsp::plugin_info(&i.plugin)).filter(|i| is_tg(i.name)) else {
            return Ok(());
        };
        for p in info.params {
            self.set_fx_param(key, ch, slot, p.id, p.default)?;
        }
        self.set_duck_defaults(key, ch, slot)
    }

    /// Whether effect parameter `id` of `ch`'s insert `slot` has a lane with points that plays
    /// (the engine then reads the lane, not the stored value).
    pub fn fx_automated(&self, ch: Channel, slot: usize, id: &str) -> bool {
        self.fx_lane(ch, slot, id).is_some()
    }

    fn fx_lane(&self, ch: Channel, slot: usize, id: &str) -> Option<&soundcraft_engine::model::AutomationLane> {
        let t = self.engine.session().track(self.channel_track(ch)?)?;
        let slot = u8::try_from(slot).ok()?;
        if !t.mixer.automation_mode.reads() {
            return None;
        }
        t.automation
            .iter()
            .find(|l| matches!(&l.param, soundcraft_engine::model::AutoParam::Plugin { slot: s, param } if *s == slot && param == id))
            .filter(|l| !l.points.is_empty())
    }

    /// The parameters of `ch`'s insert `slot` with a lane that plays, each with its value at `at`
    /// (samples).
    pub fn fx_lanes(&self, ch: Channel, slot: usize, at: i64) -> Vec<(String, f32)> {
        let (Some(t), Ok(slot)) = (self.channel_track(ch).and_then(|t| self.engine.session().track(t)), u8::try_from(slot)) else { return Vec::new() };
        if !t.mixer.automation_mode.reads() {
            return Vec::new();
        }
        let lanes = t.automation.iter().filter(|l| !l.points.is_empty());
        lanes
            .filter_map(|l| match &l.param {
                soundcraft_engine::model::AutoParam::Plugin { slot: s, param } if *s == slot => Some((param.clone(), l.value_at(at, 0.0))),
                _ => None,
            })
            .collect()
    }

    /// What effect parameter `id` sounds like at `at` (samples): its lane's value there, else
    /// the stored value, else the default.
    pub fn fx_sounding(&self, ch: Channel, slot: usize, id: &str, at: i64) -> Option<f32> {
        let stored = self.fx_param(ch, slot, id)?;
        Some(self.fx_lane(ch, slot, id).map_or(stored, |l| l.value_at(at, stored)))
    }

    /// Writes a point of the lane of parameter `id` of `ch`'s insert `slot` at `at` (with `from`, the previous point
    /// of the same pass while playing, the points between are replaced).
    pub fn write_fx_point(&mut self, key: &str, (ch, slot): (Channel, usize), id: &str, at: i64, value: f32, from: Option<i64>) -> Res<()> {
        let t = self.track_for_edit(key, ch)?;
        // The engine plays lanes on the parameters an insert stores: one an older project does
        // not store yet (tg-basics' send side, a parameter added since) is stored first.
        if let Some(stored) = self.fx_param(ch, slot, id)
            && self.insert(ch, slot).is_some_and(|i| !i.params.contains_key(id))
        {
            self.set_track_fx_param(key, t, slot, id, stored)?;
        }
        let mut p = json!({"track": t.0, "param": format!("plugin:{slot}:{id}"), "at": at.max(0), "value": value});
        if let Some(from) = from.filter(|f| *f < at) {
            p["from"] = json!(from);
        }
        self.merged(key, "automation.set_point", &p).map(drop)
    }

    /// A drum instrument parameter on the drum track (pads: "bd_level", "sd_tune"...).
    pub fn drum_param(&self, id: &str) -> Option<f32> {
        self.param_of(self.drums, id)
    }

    /// The scanned third-party effects (VST3, CLAP, Audio Units), by name.
    pub fn hosted_effects(&mut self) -> Vec<crate::studio::Plugin> {
        self.hosted_plugins(false)
    }
}

/// The devices that are an instrument and an effect alike: played on a track of their own, or an
/// insert that shakes with the track's sound.
pub const BOTH: [&str; 2] = [soundcraft_dsp::plugins::plate::PLATE_ID, soundcraft_dsp::plugins::workshop::WORKSHOP_ID];

/// The built-in effects: everything of the engine's own that is not an instrument (or is one
/// and an effect too), as far as this build offers it.
pub fn builtin_effects() -> Vec<crate::studio::Plugin> {
    let mut out: Vec<_> = soundcraft_dsp::plugins()
        .iter()
        .filter(|p| (!p.is_instrument || BOTH.contains(&p.id)) && crate::unfinished::offered(p.id))
        .map(|p| crate::studio::Plugin { id: p.id.to_string(), name: p.name.to_lowercase() })
        .collect();
    // The tg- family first (their own group in the chooser), then the rest by name.
    out.sort_by(|a, b| (!is_tg(&a.name), &a.name).cmp(&(!is_tg(&b.name), &b.name)));
    out
}

/// One of tangents' own effects (the "tg-" family).
pub fn is_tg(name: &str) -> bool {
    name.starts_with("tg-")
}

#[cfg(test)]
mod tests {
    use super::{AUX, builtin_effects};
    use crate::model::mix::Channel;
    use crate::model::mix::DB_OFF;
    use crate::studio::Studio;

    #[test]
    fn volume_pan_mute_and_solo_are_undo_steps_and_main_is_made_when_first_used() {
        let mut s = Studio::new().unwrap();
        assert!(s.main_track().is_none());
        assert_eq!(s.volume(Channel::Main), 0.0);
        let key = s.gesture("fader");
        s.set_volume(&key, Channel::Main, -3.0).unwrap();
        s.set_volume(&key, Channel::Main, -6.0).unwrap();
        s.end_gesture();
        assert_eq!(s.volume(Channel::Main), -6.0);
        assert!(s.main_track().is_some());
        s.undo().unwrap();
        assert!(s.main_track().is_none(), "one step, which made it");
        s.action("pan", |s, k| s.set_pan(k, Channel::Inst(0), 0.5)).unwrap();
        assert!((s.pan(Channel::Inst(0)) - 0.5).abs() < 1e-6);
        let drums = s.drums;
        s.action("solo", |s, k| s.set_solo(k, drums, true)).unwrap();
        assert!(s.soloed(drums) && s.solo_outside_instruments());
        s.undo().unwrap();
        assert!(!s.soloed(drums));
    }

    #[test]
    fn sends_make_their_aux_once_in_the_same_step_and_an_empty_aux_is_silent() {
        let mut s = Studio::new().unwrap();
        assert!(s.aux_track(0).is_none());
        assert_eq!(s.send(Channel::Drums, 0), DB_OFF);
        let key = s.gesture("sends");
        s.set_send(&key, Channel::Drums, 0, -20.0).unwrap();
        s.set_send(&key, Channel::Drums, 1, -30.0).unwrap();
        s.set_send(&key, Channel::Drums, 0, -12.0).unwrap();
        s.end_gesture();
        assert_eq!((s.send(Channel::Drums, 0), s.send(Channel::Drums, 1)), (-12.0, -30.0));
        let aux = s.aux_track(0).unwrap();
        assert!(s.muted(aux), "no effect yet: the return is muted");
        let session = s.engine.session();
        assert_eq!(session.busses.iter().filter(|b| b.name == AUX[0]).count(), 1);
        assert_eq!(session.tracks.iter().filter(|t| t.name == AUX[0]).count(), 1);
        s.undo().unwrap();
        assert!(s.aux_track(0).is_none() && s.aux_track(1).is_none(), "one step, which made them");
        assert_eq!(s.send(Channel::Drums, 0), DB_OFF);
        assert!(s.action("x", |s, k| s.set_send(k, Channel::Main, 0, -6.0)).is_err(), "main does not send");
    }

    #[test]
    fn an_aux_takes_one_effect_fully_wet_and_is_found_again_after_saving() {
        let mut s = Studio::new().unwrap();
        s.action("aux", |s, k| s.set_aux_effect(k, 0, "mod_delay")).unwrap();
        s.action("aux", |s, k| s.set_aux_effect(k, 0, "room_reverb")).unwrap();
        assert_eq!(s.aux_effect(0).as_deref(), Some("room_reverb"), "replaced, not chained");
        assert_eq!(s.effects(Channel::Aux(0)).len(), 1);
        assert_eq!(s.fx_param(Channel::Aux(0), 0, "mix"), Some(100.0), "fully wet");
        let aux = s.aux_track(0).unwrap();
        assert!(!s.muted(aux));
        // A saved project: the aux and its bus are taken again, not made twice.
        let dir = crate::tempdir::TempDir::new("tangents-aux");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.scraft");
        s.save(&path).unwrap();
        let mut back = Studio::open(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back.aux_track(0), Some(aux));
        back.action("send", |s, k| s.set_send(k, Channel::Inst(0), 0, -10.0)).unwrap();
        let session = back.engine.session();
        assert_eq!((session.tracks.iter().filter(|t| t.name == AUX[0]).count(), session.busses.iter().filter(|b| b.name == AUX[0]).count()), (1, 1));
        back.action("clear", |s, k| s.clear_aux(k, 0)).unwrap();
        assert!(back.aux_effect(0).is_none() && back.muted(aux));
    }

    #[test]
    fn effects_are_added_set_bypassed_and_removed() {
        let mut s = Studio::new().unwrap();
        let fx = builtin_effects();
        assert!(
            fx.len() > 3 && fx.iter().all(|p| soundcraft_dsp::plugin_info(&p.id).is_some_and(|i| !i.is_instrument || super::BOTH.contains(&i.id)))
        );
        let id = fx[0].id.clone();
        let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), &id)).unwrap();
        let slot2 = s.action("fx", |s, k| s.add_effect(k, Channel::Inst(0), &id)).unwrap();
        assert_eq!((slot, slot2), (0, 1), "appended");
        assert_eq!(s.effects(Channel::Inst(0)).len(), 2);
        let p = &soundcraft_dsp::plugin_info(&id).unwrap().params[0];
        s.action("p", |s, k| s.set_fx_param(k, Channel::Inst(0), 1, p.id, p.max)).unwrap();
        assert_eq!(s.fx_param(Channel::Inst(0), 1, p.id), Some(p.max));
        s.action("b", |s, k| s.set_bypass(k, Channel::Inst(0), 0, true)).unwrap();
        assert!(s.effects(Channel::Inst(0))[0].bypass);
        s.action("rm", |s, k| s.remove_effect(k, Channel::Inst(0), 0)).unwrap();
        assert_eq!(s.effects(Channel::Inst(0)).iter().map(|f| f.slot).collect::<Vec<_>>(), vec![1]);
        let main = s.action("fx", |s, k| s.add_effect(k, Channel::Main, &id)).unwrap();
        assert_eq!((main, s.effects(Channel::Main).len()), (0, 1), "the main channel takes effects too");
    }
}
