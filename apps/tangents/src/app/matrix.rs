//! The global modulation matrix in the app: what it offers as targets, how its rows become the
//! mix engine's table, and its edits (see `model::matrix` for what it holds and the signal
//! maths, `soundcraft_mix::Modulation` for how the engine plays it).
//!
//! **Where it lives.** In the tangents file (`ProjectFile::matrix`), global to the project.
//! Every edit is one undo step: the matrix rides on the canvas marks (`canvas::Snapshot`), as
//! the shapes and the tracks' own settings do, so an undo or redo brings back the matrix of its
//! step.
//!
//! **To the engine.** After every change of the document (and of the matrix) the rows are
//! resolved against the session and sampled ([`Tangents::apply_matrix`]): each enabled row
//! whose source is there and with at least one target there becomes a connection. The table
//! goes to the player (swapped whole, kept like the stretches' tables) and to the engine, so a
//! bounce or an export plays it as playback does. It is only rebuilt when what it holds
//! changed.
//!
//! **Missing things.** A target whose track, send, effect (another plugin in its slot counts
//! as gone) or parameter is not there, or a row whose curve or canvas shape is gone, says so
//! ([`Tangents::target_status`], [`Tangents::source_status`]) and contributes nothing; an undo
//! that brings the thing back brings the connection back. Removing an effect takes its targets
//! (and its automation lanes) away in the same undo step. Duplicating a track does not
//! duplicate the rows on it (stage one).
//!
//! **Lanes.** A parameter with matrix connections follows the matrix; its stored value and an
//! automation lane on it are ignored while it is connected and come back when the last
//! connection goes (the engine decides this per parameter, every grid cell).

use super::Tangents;
use crate::model::matrix::{self, Link, Matrix, Row, Slot, Source, Target, What};
use soundcraft_dsp::{ParamInfo, Taper, Unit};
use soundcraft_engine::model::{Route, Track, TrackId, TrackKind};
use crate::model::chord_params::ChordParam;
use soundcraft_mix::{ModScope, INSTRUMENT_SLOT, ModConnection, ModDriver, ModLink, ModParam, ModRange, ModSensor, ModTarget, Modulation, PerfSlot};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

/// The matrix's state in the app (the matrix itself is in the tangents file).
#[derive(Default)]
pub struct MatrixState {
    /// What the last table was built from, to skip rebuilding an equal one.
    built: Option<(i64, Vec<ModConnection>, Vec<ModDriver>, Vec<(u64, u8)>, Vec<ModSensor>)>,
    /// The table last handed over.
    pub table: Option<Arc<Modulation>>,
    /// The performance controls' axes as driven slots (see `soundcraft_mix::PerfSlot`), kept
    /// for good: the panel holds them and reads them back.
    pub slots: HashMap<(u64, u8), PerfSlot>,
    /// The hand on targets (a take being recorded, or a modulated control held): each a live
    /// value that drives its target instead of the rows on it (see `movement`).
    pub hand: Vec<(Target, Arc<AtomicU32>)>,
    /// Targets a device panel holds for now (tg-chop's sample buttons held down): each driven
    /// by its live value, out of the history; under the hand.
    pub held: Vec<(Target, Arc<AtomicU32>)>,
    /// Auto-automate's loop previewed: each a live value its lane keeps up to date (see
    /// `autoauto`); under the hand.
    pub preview: Vec<(Target, Arc<AtomicU32>)>,
    /// The table's targets as they are moved at the playhead (in their units; NaN where no
    /// row sets one), read each tick while playing: the controls follow them. Empty: stopped.
    pub moved: Vec<f32>,
    /// Main's aux solo in the last table (see `aux_solo`).
    solo: bool,
    /// The part playing, as the mixer reads it for the rows tied to parts, and what it was last
    /// told (see `chord_auto`).
    pub part: Arc<soundcraft_mix::PartCell>,
    pub part_told: PartTold,
    /// The rows driving the chord and the part (see `chord_drive`).
    pub drive: super::chord_drive::DriveState,
    /// Counts the tables built: what the xy pads' routes were worked out from (see `xy_route`).
    pub generation: u64,
    /// The xy pads' routes (see `xy_route`).
    pub routes: super::xy_route::Routes,
    /// Rows not in the matrix yet, laid over it (a loop auto-automate is trying on shapes, see
    /// `shape_targets::Overlay`).
    pub overlay: Vec<super::shape_targets::Overlay>,
}

/// The part playing, and the one to come from a sample on.
pub type PartTold = (Option<soundcraft_mix::PartNow>, Option<(i64, Option<soundcraft_mix::PartNow>)>);

/// The engine's side of the matrix: connections, drivers of performance controls, and the
/// slots they drive (by control and axis).
pub struct Built {
    pub conns: Vec<ModConnection>,
    pub drivers: Vec<ModDriver>,
    pub slots: Vec<(u64, u8)>,
}

/// What kind of thing a target is (the picker's type filter).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Mixer,
    Instrument,
    DrumRow,
    Effect,
    Plugin,
    Variance,
    /// A performance control (its value: the rows it feeds follow).
    Perf,
    /// A physics setting of a tangent or of a row's transformer (see `physics`).
    Physics,
    /// The chord field's chord and the part playing: selectors (see `chord_drive`).
    Chords,
    /// A canvas shape's offset and scale (see `shape_targets`).
    Shape,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Mixer => "mixer",
            Kind::Instrument => "instrument",
            Kind::DrumRow => "drum row",
            Kind::Effect => "effect",
            Kind::Plugin => "plugin",
            Kind::Variance => "variance",
            Kind::Perf => "performance",
            Kind::Physics => "physics",
            Kind::Shape => "shape",
            Kind::Chords => "chords",
        }
    }
}

/// A target the matrix offers: its track's label, its thing ("mixer", "hh", the effect's name),
/// the parameter's name, and the target.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub track: String,
    pub thing: String,
    pub param: String,
    pub kind: Kind,
    pub target: Target,
}

impl Offer {
    /// "track · thing · parameter".
    pub fn label(&self) -> String {
        format!("{} · {} · {}", self.track, self.thing, self.param)
    }

    /// Whether every word of `query` is in the label (any case).
    pub fn matches(&self, query: &str) -> bool {
        let l = self.label().to_lowercase();
        query.split_whitespace().all(|w| l.contains(&w.to_lowercase()))
    }
}

/// How a parameter's control travel (0…1) maps to its value.
pub fn range_of(p: &ParamInfo) -> ModRange {
    use soundcraft_dsp::plugins::drum_sampler::{CUSTOM_KIT, KITS};
    match (p.unit, p.taper) {
        // The drum sampler's kits, up to "custom": saved rows keep places in this travel, so a kit
        // added since (tg-live) stays out of it rather than move the kits they pick.
        (Unit::Choice, _) if p.id == "kit" && p.choices == KITS => ModRange::Steps { min: p.min, max: CUSTOM_KIT as f32 },
        (Unit::Choice | Unit::Toggle, _) => ModRange::Steps { min: p.min, max: p.max },
        (_, Taper::Log) if p.min > 0.0 => ModRange::Log { min: p.min, max: p.max },
        _ => ModRange::Linear { min: p.min, max: p.max },
    }
}

/// The parameters plugin `id` offers: a built-in's (but the drum sampler's custom kit number),
/// a hosted one's (VST3, CLAP, Audio Unit) without a VST3's MIDI controller stand-ins. Empty for
/// one that did not load.
pub fn plugin_params(id: &str) -> Vec<&'static ParamInfo> {
    super::lane::LaneParams::for_instrument(Some(id)).all()
}

pub(super) fn find_param(id: &str, param: &str) -> Option<&'static ParamInfo> {
    // (A hosted plug-in may have thousands: found first, then asked whether it is offered.)
    if soundcraft_mix::is_third_party(id) {
        return soundcraft_engine::cmd::plugin_info(id)?.params.iter().find(|p| p.id == param).filter(|p| super::lane::offered(p));
    }
    plugin_params(id).into_iter().find(|p| p.id == param)
}

/// Why a target or source does not play, in a few words.
pub type Missing = &'static str;

impl Tangents {
    /// A track's label for the matrix: its name, as the mixer shows it.
    fn track_label(&self, t: &Track) -> String {
        // A group's channel: the group's name and the channel's input (see `crate::multitrack`).
        if let Some(g) = t.folder {
            let group = self.studio.engine.session().track(g).map_or_else(String::new, |x| x.name.to_lowercase());
            let input = self.multi_of(g).and_then(|x| x.chans.into_iter().find(|c| c.track == t.id.0)).map(|c| crate::multitrack::label(&c));
            return format!("{group} {}", input.unwrap_or_default());
        }
        match t.kind {
            TrackKind::Master => "main".into(),
            _ => t.name.to_lowercase(),
        }
    }

    /// Every target the matrix offers, grouped by track (instruments, drum tracks, audio tracks,
    /// the auxes, main), within a track: mixer, instrument, drum rows, effects, variance.
    pub fn matrix_offers(&self) -> Vec<Offer> {
        let s = self.studio.engine.session();
        let mut out = Vec::new();
        for ch in self.every_channel() {
            let Some(t) = self.studio.channel_track(ch).and_then(|id| s.track(id)) else { continue };
            self.offers_of(t, sends_from(ch), &mut out);
            // A group's channels after it: their level and pan (see `crate::multitrack`).
            for m in self.studio.members(t.id) {
                if let Some(m) = s.track(m) {
                    self.offers_of(m, false, &mut out);
                }
            }
        }
        // The physics settings of tangents and rows (see `physics`).
        out.extend(self.physics_offers());
        // Canvas shapes' offsets and scales (see `shape_targets`).
        out.extend(self.shape_offers());
        // The chord field's chord and the part playing (selectors, see `chord_drive`).
        for (thing, param, what) in [("chord field", "chord", What::Chord), ("parts", "part", What::Part)] {
            out.push(Offer { track: "chords".into(), thing: thing.into(), param: param.into(), kind: Kind::Chords, target: Target { track: 0, what } });
        }
        for p in ChordParam::ALL {
            let target = super::chord_auto::target(p);
            out.push(Offer { track: "chords".into(), thing: "chord field".into(), param: p.label().into(), kind: Kind::Chords, target });
        }
        // The performance panel's controls, last.
        for c in &self.projects.meta.matrix.perf {
            let axes: &[(u8, &str)] = if c.kind == matrix::PerfKind::Pad { &[(0, "across"), (1, "up")] } else { &[(0, "value")] };
            for &(axis, word) in axes {
                out.push(Offer {
                    track: "performance".into(),
                    thing: c.name.clone(),
                    param: word.into(),
                    kind: Kind::Perf,
                    target: Target { track: 0, what: What::Perf { id: c.id, axis } },
                });
            }
        }
        out
    }

    /// Every channel, in the mixer's order: instruments, drum tracks, audio tracks, the auxes,
    /// main.
    pub(super) fn every_channel(&self) -> Vec<crate::model::mix::Channel> {
        use crate::model::mix::Channel;
        let mut chans: Vec<Channel> = (0..self.studio.instruments().len()).map(Channel::Inst).collect();
        chans.extend(
            self.studio.drum_tracks().iter().map(|d| if d.track == self.studio.base_drums { Channel::Drums } else { Channel::DrumTrack(d.track.0) }),
        );
        chans.extend(self.studio.audio_tracks().iter().map(|a| Channel::Audio(a.track.0)));
        chans.extend(self.studio.roll_channels());
        chans.extend([Channel::Aux(0), Channel::Aux(1), Channel::Main]);
        chans
    }

    /// The channel of track `track`: one of [`Self::every_channel`], or a group's channel (its
    /// strip is the group's submixer's, see `crate::multitrack`).
    pub(super) fn channel_of_track(&self, track: TrackId) -> Option<crate::model::mix::Channel> {
        if self.studio.is_member(track) {
            return Some(crate::model::mix::Channel::Audio(track.0));
        }
        self.every_channel().into_iter().find(|c| self.studio.channel_track(*c) == Some(track))
    }

    /// The channel of track `track` when it is one that sends to the auxes (an instrument, drum
    /// or audio track).
    fn sending_channel(&self, track: u64) -> Option<crate::model::mix::Channel> {
        use crate::model::mix::Channel;
        let id = TrackId(track);
        if let Some(i) = self.studio.instruments().iter().position(|i| i.track == id) {
            return Some(Channel::Inst(i));
        }
        if self.studio.is_drum_track(id) {
            return Some(if id == self.studio.base_drums { Channel::Drums } else { Channel::DrumTrack(track) });
        }
        if self.studio.is_roll_track(id) {
            return Some(Channel::Roll(track));
        }
        self.studio.is_audio_track(id).then_some(Channel::Audio(track))
    }

    /// Within gesture `key`: every send target of `m` on a track without that send yet gets
    /// it, at "off" (as the sends pad shows it untouched), so the modulation has a send to move.
    fn make_sends(&mut self, key: &str, m: &Matrix) -> crate::studio::Res<()> {
        let mut wanted: Vec<(u64, u8)> = m
            .rows
            .iter()
            .flat_map(|r| &r.targets)
            .filter_map(|l| if let What::Send { n } = l.target.what { Some((l.target.track, n)) } else { None })
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        for (track, n) in wanted {
            let missing = self.studio.engine.session().track(TrackId(track)).is_some_and(|t| self.send_slot(t, n).is_none());
            if missing && let Some(ch) = self.sending_channel(track) {
                self.studio.set_send(key, ch, usize::from(n), crate::model::mix::send_db(0.0))?;
            }
        }
        Ok(())
    }

    pub(super) fn offers_of(&self, t: &Track, sends: bool, out: &mut Vec<Offer>) {
        let name = self.track_label(t);
        let id = t.id.0;
        let mut push = |thing: &str, param: &str, kind: Kind, what: What| {
            out.push(Offer { track: name.clone(), thing: thing.into(), param: param.into(), kind, target: Target { track: id, what } });
        };
        if self.studio.is_audio_track(t.id) {
            push("mixer", "gain", Kind::Mixer, What::Gain);
        }
        push("mixer", "volume", Kind::Mixer, What::Volume);
        // Main's pan is not offered: the mixer applies a modulated pan where a track is routed,
        // and main is not routed anywhere (see `soundcraft_mix`).
        if t.kind != TrackKind::Master {
            push("mixer", "pan", Kind::Mixer, What::Pan);
        } else {
            push("mixer", "aux solo", Kind::Mixer, What::AuxSolo);
        }
        // Where a slide goes out as a pitch bend (a plug-in, MIDI out): its range.
        if self.bend_range_applies(id) {
            push("instrument", "bend range", Kind::Instrument, What::BendRange);
        }
        // Every track that can send offers both sends, made or not (connecting makes one).
        if sends {
            for (n, aux) in crate::mixer::AUX.iter().enumerate() {
                push("mixer", &format!("send {aux}"), Kind::Mixer, What::Send { n: n as u8 });
            }
        }
        if let Some(ins) = &t.instrument {
            let drums = self.studio.is_drum_track(t.id);
            let builtin = !soundcraft_mix::is_third_party(&ins.plugin);
            let params = plugin_params(&ins.plugin);
            let thing = if drums { "kit".to_string() } else { plugin_name(&ins.plugin) };
            if drums {
                let map = self.studio.drum_map_of(t.id);
                for (r, row) in crate::model::drums::ROWS.iter().enumerate() {
                    let prefix = format!("{row}_");
                    for p in params.iter().filter(|p| p.id.starts_with(&prefix)) {
                        let what = What::Param { slot: Slot::Instrument, param: p.id.to_string() };
                        push(row, &p.name.to_lowercase().replace(&format!("{row} "), ""), Kind::DrumRow, what);
                    }
                    if let Some(&pitch) = map.notes.get(r) {
                        push(row, "velocity", Kind::DrumRow, What::Velocity { pitch });
                    }
                    if let Ok(row_i) = u8::try_from(r) {
                        push(row, "mute", Kind::DrumRow, What::RowMute { row: row_i });
                    }
                }
            }
            let rowed = |p: &&&ParamInfo| drums && crate::model::drums::ROWS.iter().any(|row| p.id.starts_with(&format!("{row}_")));
            for p in params.iter().filter(|p| !rowed(p)) {
                let kind = if builtin { Kind::Instrument } else { Kind::Plugin };
                push(&thing, &p.name.to_lowercase(), kind, What::Param { slot: Slot::Instrument, param: p.id.to_string() });
            }
            if drums {
                push("variance", "intensity", Kind::Variance, What::Variance { which: 0 });
                push("variance", "predictability", Kind::Variance, What::Variance { which: 1 });
            }
        }
        // A "midi out" track's device parameters (by address, see `device`).
        for p in self.device_lane_params(t.id) {
            let name = self.device_param_name(t.id, p.id).unwrap_or_else(|| p.name.to_string());
            push("device", &name, Kind::Plugin, What::Param { slot: Slot::Instrument, param: p.id.to_string() });
        }
        for (slot, ins) in t.mixer.inserts.iter().enumerate() {
            let (Some(ins), Ok(slot)) = (ins, u8::try_from(slot)) else { continue };
            let kind = if soundcraft_mix::is_third_party(&ins.plugin) { Kind::Plugin } else { Kind::Effect };
            // (On a drum track's chain b it says so, see `drum_fx`.)
            let on_b = soundcraft_mix::drum_chains::on_b(t, ins);
            let thing = if on_b { format!("{} b", plugin_name(&ins.plugin)) } else { plugin_name(&ins.plugin) };
            for p in plugin_params(&ins.plugin) {
                let what = What::Param { slot: Slot::Insert { slot, plugin: ins.plugin.clone() }, param: p.id.to_string() };
                push(&thing, &p.name.to_lowercase(), kind, what);
            }
        }
        // What a canvas shape plays on it (see `sends`).
        if super::sends::plays_notes(&self.studio, t.id) {
            push("track", "notes", Kind::Instrument, What::Notes);
        }
    }

    /// The send slot of `t` that feeds aux `n`, if it has one.
    fn send_slot(&self, t: &Track, n: u8) -> Option<usize> {
        let s = self.studio.engine.session();
        let bus = crate::mixer::AUX.get(usize::from(n)).and_then(|name| s.bus_by_name(name)).map(|b| b.id)?;
        let i = usize::from(n);
        t.mixer.sends.get(i).and_then(Option::as_ref).filter(|x| x.target == Route::Bus(bus)).map(|_| i)
    }

    /// The engine's target for `target`, or why it is missing.
    pub fn resolve_target(&self, target: &Target) -> Result<ModTarget, Missing> {
        if let What::Perf { .. } = target.what {
            return Err(PERF_TARGET);
        }
        if let What::Physics { .. } = target.what {
            return Err(PHYSICS_TARGET);
        }
        if let What::ShapeXf { .. } = target.what {
            return Err(super::shape_targets::SHAPE_TARGET);
        }
        if target.what.selector() {
            return Err(SELECTOR_TARGET);
        }
        if let What::ChordSet { param } = target.what {
            // The mixer reads it whatever track it is on: main's, or the first there is.
            let first = || self.studio.engine.session().tracks.first().map(|t| t.id);
            let main = self.studio.main_track().or_else(first).ok_or("no main")?;
            let mix = match param {
                ChordParam::Depth => ModParam::ChordDepth,
                ChordParam::Dim => ModParam::ChordDim,
                _ => return Err(STEPPED_TARGET),
            };
            return Ok(ModTarget { track: main, param: mix, range: param.range(), rest: None });
        }
        let s = self.studio.engine.session();
        let t = s.track(TrackId(target.track)).ok_or("track gone")?;
        let (param, range) = match &target.what {
            What::Volume => (ModParam::Volume, ModRange::Fader { low: crate::model::mix::DB_LOW, high: crate::model::mix::DB_HIGH }),
            What::Pan => (ModParam::Pan, ModRange::Linear { min: -1.0, max: 1.0 }),
            What::Send { n } => {
                // Connecting makes the send (`make_sends`): one missing is not made yet.
                let i = self.send_slot(t, *n).ok_or(NO_SEND_YET)?;
                (
                    ModParam::Send(u8::try_from(i).unwrap_or(u8::MAX)),
                    ModRange::Fader { low: crate::model::mix::SEND_LOW, high: crate::model::mix::SEND_HIGH },
                )
            }
            What::Param { slot: Slot::Instrument, param } if soundcraft_mix::device_out::DeviceAddr::parse(param).is_some() => {
                let p = self.device_lane_params(t.id).into_iter().find(|p| p.id == param).ok_or("device parameter gone")?;
                (ModParam::Plugin { slot: INSTRUMENT_SLOT, param: param.clone() }, range_of(p))
            }
            What::Param { slot: Slot::Instrument, param } => {
                let ins = t.instrument.as_ref().ok_or("instrument gone")?;
                let p = find_param(&ins.plugin, param).ok_or("parameter gone")?;
                (ModParam::Plugin { slot: INSTRUMENT_SLOT, param: param.clone() }, range_of(p))
            }
            What::Param { slot: Slot::Insert { slot, plugin }, param } => {
                let ins = t.mixer.inserts.get(usize::from(*slot)).and_then(Option::as_ref).filter(|i| &i.plugin == plugin).ok_or("effect gone")?;
                let p = find_param(&ins.plugin, param).ok_or("parameter gone")?;
                (ModParam::Plugin { slot: usize::from(*slot), param: param.clone() }, range_of(p))
            }
            What::Velocity { pitch } => {
                if !self.studio.is_drum_track(t.id) {
                    return Err("not a drum track");
                }
                (ModParam::Velocity(*pitch), ModRange::Linear { min: 0.0, max: 1.0 })
            }
            What::Variance { which } => {
                if !self.studio.is_drum_track(t.id) {
                    return Err("not a drum track");
                }
                (ModParam::Variance((*which).min(1)), ModRange::Linear { min: 0.0, max: 1.0 })
            }
            What::RowMute { row } => {
                if !self.studio.is_drum_track(t.id) {
                    return Err("not a drum track");
                }
                let pitch = *self.studio.drum_map_of(t.id).notes.get(usize::from(*row)).ok_or("no such row")?;
                (ModParam::RowMute(pitch), ModRange::Steps { min: 0.0, max: 1.0 })
            }
            What::Perf { .. } => return Err(PERF_TARGET),
            What::Physics { .. } => return Err(PHYSICS_TARGET),
            What::ShapeXf { .. } => return Err(super::shape_targets::SHAPE_TARGET),
            What::Chord | What::Part => return Err(SELECTOR_TARGET),
            What::ChordSet { .. } => return Err(STEPPED_TARGET),
            What::TimeWarp { .. } => return Err(super::time_warp::WARP_TARGET),
            What::Notes => return Err(super::sends::NOTES_TARGET),
            What::AuxSolo if t.kind == TrackKind::Master => (ModParam::AuxSolo, ModRange::Steps { min: 0.0, max: 1.0 }),
            What::AuxSolo => return Err("not main"),
            What::Gain if self.studio.is_audio_track(t.id) => (ModParam::Gain, ModRange::Linear { min: 0.0, max: soundcraft_mix::GAIN_MAX }),
            What::Gain => return Err("not an audio track"),
            What::BendRange => (ModParam::BendRange, ModRange::Steps { min: soundcraft_mix::BEND_RANGE_MIN, max: soundcraft_mix::BEND_RANGE_MAX }),
        };
        Ok(ModTarget { track: t.id, param, range, rest: None })
    }

    /// Why `target` does not play (None: it does, or it is a send not made yet: connecting
    /// makes it).
    pub fn target_status(&self, target: &Target) -> Option<Missing> {
        if let What::Perf { id, .. } = target.what {
            return self.projects.meta.matrix.perf_control(id).is_none().then_some("control gone");
        }
        if let What::Physics { owner, .. } = target.what {
            return (!self.physics_owner_is(owner)).then_some("physics gone");
        }
        if let What::ShapeXf { shape, field } = target.what {
            return match self.canvas.shapes.iter().find(|s| s.id == shape) {
                None => Some("shape gone"),
                Some(s) if !field.of_shape(s) => Some("not on this shape"),
                Some(_) => None,
            };
        }
        if target.what == What::Notes {
            return self.notes_status(target.track);
        }
        if target.what.selector() || matches!(target.what, What::ChordSet { .. } | What::TimeWarp { .. }) {
            return None;
        }
        self.resolve_target(target).err().filter(|e| *e != NO_SEND_YET)
    }

    /// The label of `target`, as the picker offers it ("track · thing · parameter"), or a
    /// plain one when it is not offered (gone).
    pub fn target_label(&self, target: &Target) -> String {
        if let Some(o) = self.matrix_offers().into_iter().find(|o| &o.target == target) {
            return o.label();
        }
        let what = match &target.what {
            What::Volume => "volume".to_string(),
            What::Pan => "pan".to_string(),
            What::Send { n } => format!("send {}", n + 1),
            What::Param { param, .. } => param.clone(),
            What::Velocity { pitch } => format!("velocity {pitch}"),
            What::RowMute { row } => super::row_mutes::name(*row),
            What::Variance { which } => if *which == 0 { "intensity" } else { "predictability" }.to_string(),
            What::AuxSolo => "aux solo".to_string(),
            What::BendRange => "bend range".to_string(),
            What::Gain => "gain".to_string(),
            What::Notes => "notes".to_string(),
            What::TimeWarp { pitch } => self.warp_name(TrackId(target.track), *pitch),
            What::ChordSet { param } => return format!("chords · chord field · {}", param.label()),
            What::Chord => return "chords · chord field · chord".into(),
            What::Part => return "chords · parts · part".into(),
            What::Perf { axis, .. } => return format!("performance · gone · {}", if *axis == 0 { "across" } else { "up" }),
            What::Physics { param, .. } => {
                let p = soundcraft_mix::physics::Param::from_index(*param).map_or("setting", |p| p.name());
                return format!("physics · gone · {p}");
            }
            What::ShapeXf { shape, field } => return self.shape_target_label(*shape, *field),
        };
        format!("track {} · {what}", target.track)
    }

    /// Why `source` does not play (None: it does).
    pub fn source_status(&self, source: &Source) -> Option<Missing> {
        match source {
            Source::Curve { id } => self.projects.meta.matrix.curve(*id).is_none().then_some("curve gone"),
            Source::Shape { index } => match self.canvas.shapes.get(*index) {
                None => Some("source missing"),
                // A muted group's curve drives nothing (see `groups`).
                Some(s) if !crate::model::group::audible(s, &self.projects.meta.group_muted, &self.projects.meta.group_soloed) => Some("its group is muted"),
                Some(_) => None,
            },
            Source::Tangent { id } => crate::model::physics::find(&self.canvas.shapes, *id).is_none().then_some("tangent gone"),
            Source::Control { control } => match control {
                crate::controls::Control::Panel { id, .. } => self.projects.meta.matrix.perf_control(*id).is_none().then_some("control gone"),
                crate::controls::Control::Motion { .. } => Some("not available on this computer"),
                // A contraption's sensor: its device there, the sensor on (see `sensors`).
                c @ crate::controls::Control::Sensor { .. } => self.sensor_status(c),
                // A device panel holds its pad: every other mapping of it waits.
                c @ crate::controls::Control::Pad { .. } if self.held_by(c).is_some() => self.held_by(c),
                // Not connected: it rests where it was (or where it starts) until it is.
                _ => None,
            },
        }
    }

    /// The label of `source`: a curve's name, a shape's "instrument · shape n".
    pub fn source_label(&self, source: &Source) -> String {
        match source {
            Source::Curve { id } => self.projects.meta.matrix.curve(*id).map_or_else(|| "curve gone".into(), |c| c.name.clone()),
            Source::Control { control } => self.control_label(control),
            Source::Tangent { id } => self.tangent_label(*id).unwrap_or_else(|| "tangent gone".into()),
            Source::Shape { index } => match self.canvas.shapes.get(*index) {
                Some(sh) => {
                    let s = self.studio.engine.session();
                    let inst = self
                        .studio
                        .instruments()
                        .get(sh.inst)
                        .and_then(|i| s.track(i.track))
                        .map_or_else(|| "instrument".into(), |t| t.name.to_lowercase());
                    if sh.mod_curve {
                        let n = self.canvas.shapes.iter().take(*index + 1).filter(|x| x.mod_curve).count();
                        return format!("canvas curve {n}");
                    }
                    let n = self.canvas.shapes.iter().take(*index + 1).filter(|x| x.inst == sh.inst && !x.mod_curve).count();
                    format!("{inst} · shape {n}")
                }
                None => "source missing".into(),
            },
        }
    }

    /// The arrangement's length in beats.
    pub fn arrangement_beats(&self) -> f64 {
        self.studio.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// `source` over one pass of the arrangement, as drawn (no transformer), or None if gone.
    #[cfg(test)]
    pub fn source_signal(&self, source: &Source) -> Option<Vec<f32>> {
        self.source_signal_at(source, 0)
    }

    /// [`Self::source_signal`], `depth` rows deep in physics settings driven by rows (see
    /// `physics`).
    fn source_signal_at(&self, source: &Source, depth: u8) -> Option<Vec<f32>> {
        let beats = self.arrangement_beats();
        let n = matrix::points_for(beats);
        match source {
            Source::Curve { id } => self.projects.meta.matrix.curve(*id).map(|c| matrix::curve_signal(&c.strokes, n)),
            // As it shows (its offset and scale, see `model::shape_xf`), in its drawing's range.
            Source::Shape { index } => self
                .canvas
                .shapes
                .get(*index)
                .map(|sh| matrix::shape_signal_shown(&crate::model::shape_xf::applied(sh, self.per_semitone()), sh, beats, n)),
            Source::Tangent { id } => self.tangent_source(*id, n, depth),
            // Live: no signal over the arrangement.
            Source::Control { .. } => None,
        }
    }

    /// A controller's label: a panel control's by its name ("pad 1 · across", "slider 1").
    pub fn control_label(&self, c: &crate::controls::Control) -> String {
        use crate::controls::Control;
        match c {
            Control::Panel { id, axis } => match self.projects.meta.matrix.perf_control(*id) {
                Some(p) if p.kind == matrix::PerfKind::Pad => format!("{} · {}", p.name, if *axis == 0 { "across" } else { "up" }),
                Some(p) => p.name.clone(),
                None => "control gone".into(),
            },
            Control::Sensor { .. } => self.sensor_label(c),
            c => c.label(),
        }
    }

    /// Row `row`'s signal before the depth: the source, or its tangent. A row with a cycle (see
    /// `matrix::Cycle`): its curve over one cycle, turned to the song's phase.
    pub fn row_signal(&self, row: &Row) -> Option<Vec<f32>> {
        self.row_signal_at(row, 0)
    }

    /// [`Self::row_signal`], `depth` rows deep (see `physics`): its source through its physics
    /// transformer, if it has one, then the tangent.
    pub(super) fn row_signal_at(&self, row: &Row, depth: u8) -> Option<Vec<f32>> {
        let (sig, beats) = self.row_source_at(row, depth)?;
        let sig = self.row_physics(row, sig, beats, depth);
        Some(if row.standard().tangent { matrix::tangent(&sig, beats) } else { sig })
    }

    /// Row `row`'s source over its cycle (the arrangement, or its own: see `matrix::Cycle`), and
    /// the cycle's length in beats.
    pub fn row_source(&self, row: &Row) -> Option<(Vec<f32>, f64)> {
        self.row_source_at(row, 0)
    }

    fn row_source_at(&self, row: &Row, depth: u8) -> Option<(Vec<f32>, f64)> {
        match (row.cycle, &row.source) {
            (Some(c), Source::Curve { id }) => {
                let curve = self.projects.meta.matrix.curve(*id)?;
                Some((c.phased(&matrix::curve_signal(&curve.strokes, matrix::points_for(c.beats))), c.beats))
            }
            _ => Some((self.source_signal_at(&row.source, depth)?, self.arrangement_beats())),
        }
    }

    /// How many times row `row` plays its signal over a pass of the arrangement (its speed, and
    /// its cycle if it has one).
    pub fn row_ratio(&self, row: &Row) -> f64 {
        matrix::speed_ratio(row.standard().speed) * row.cycle.map_or(1.0, |c| c.ratio(self.arrangement_beats()))
    }

    /// The rows that reach track `track` now, each with its links that do: enabled ones with their
    /// source there, on a parameter of the track's or on its notes (a shape's sent there, see
    /// `sends`; a row that sends nothing is none).
    fn matrix_reach(&self, track: u64) -> impl Iterator<Item = (&Row, Vec<&Target>)> {
        let rows = self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && self.source_status(&r.source).is_none());
        rows.filter_map(move |r| {
            let on = |t: &&Target| match t.what {
                _ if t.track != track => false,
                What::Notes => self.send_status(&r.source, track).is_none(),
                _ => self.target_status(t).is_none(),
            };
            let links: Vec<&Target> = r.targets.iter().map(|l| &l.target).filter(on).collect();
            (!links.is_empty()).then_some((r, links))
        })
    }

    /// The rows that reach track `track` now (see [`Self::matrix_driven`]), as the matrix' button
    /// draws them.
    pub(super) fn matrix_cables(&self, track: u64) -> Vec<crate::ui::hero_buttons::Cable> {
        let cable = |r: &Row| crate::ui::hero_buttons::Cable { id: r.id, color: self.row_color(&r.source), enabled: true };
        self.matrix_reach(track).map(|(r, _)| cable(r)).collect()
    }

    /// The parameters of track `track` the matrix drives now (enabled rows with their source
    /// there), by name, each once; "notes": a shape's are sent to it.
    pub fn matrix_driven(&self, track: u64) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (_, links) in self.matrix_reach(track) {
            for target in links {
                let name = self.param_name(target);
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        out
    }

    /// The parameters of `slot` of track `track` the matrix drives now, by id.
    pub(super) fn matrix_params(&self, track: u64, slot: &Slot) -> Vec<String> {
        let ids = self.matrix_reach(track).flat_map(|(_, links)| links).filter_map(|t| match &t.what {
            What::Param { slot: s, param } if s == slot => Some(param.clone()),
            _ => None,
        });
        ids.collect()
    }

    /// A target's parameter's name, cheaply (no list of offers built): "volume", "send 1",
    /// "cutoff", "velocity 36".
    pub(super) fn param_name(&self, target: &Target) -> String {
        let s = self.studio.engine.session();
        let t = s.track(TrackId(target.track));
        match &target.what {
            What::Param { slot, param } => {
                let plugin = match slot {
                    Slot::Instrument => t.and_then(|t| t.instrument.as_ref()).map(|i| i.plugin.clone()),
                    Slot::Insert { plugin, .. } => Some(plugin.clone()),
                };
                plugin.and_then(|p| find_param(&p, param)).map_or_else(|| param.clone(), |p| p.name.to_lowercase())
            }
            What::Volume => "volume".into(),
            What::Pan => "pan".into(),
            What::Send { n } => format!("send {}", n + 1),
            What::Velocity { pitch } => format!("velocity {pitch}"),
            What::RowMute { row } => super::row_mutes::name(*row),
            What::Variance { which } => if *which == 0 { "intensity" } else { "predictability" }.into(),
            What::AuxSolo => "aux solo".into(),
            What::BendRange => "bend range".into(),
            What::Gain => "gain".into(),
            What::Notes => "notes".into(),
            What::TimeWarp { pitch } => self.warp_name(TrackId(target.track), *pitch),
            What::ShapeXf { field, .. } => field.label().into(),
            What::ChordSet { param } => param.label().into(),
            What::Chord => "chord".into(),
            What::Part => "part".into(),
            What::Physics { param, .. } => soundcraft_mix::physics::Param::from_index(*param).map_or("physics", |p| p.name()).into(),
            What::Perf { id, axis } => {
                let c = self.projects.meta.matrix.perf_control(*id);
                let name = c.map_or("control", |c| c.name.as_str());
                let pad = c.is_some_and(|c| c.kind == matrix::PerfKind::Pad);
                if pad { format!("{name} {}", if *axis == 0 { "across" } else { "up" }) } else { name.to_string() }
            }
        }
    }

    /// The engine's side of the matrix (see [`Built`]): enabled rows with their source there
    /// and a target there become connections; their links to performance controls become
    /// drivers of those controls' slots (a controller's row drives no control: it would chase
    /// itself); a controller row on a driven performance control reads the driven value. The
    /// hand on a target ([`MatrixState::hand`]) takes it from the rows.
    pub fn matrix_built(&self) -> Built {
        let m = &self.projects.meta.matrix;
        let held = |t: &Target| self.matrix.hand.iter().chain(&self.matrix.preview).any(|(h, _)| h == t);
        let mut slots: Vec<(u64, u8)> = Vec::new();
        let mut drivers = Vec::new();
        for r in m.rows.iter().filter(|r| r.enabled && r.source.control().is_none()) {
            let perf: Vec<&Link> =
                r.targets.iter().filter(|l| matches!(l.target.what, What::Perf { .. }) && self.target_status(&l.target).is_none()).collect();
            if perf.is_empty() {
                continue;
            }
            let Some(sig) = self.row_signal(r) else { continue };
            let sig: Arc<[f32]> = sig.into();
            let st = r.standard();
            for l in perf {
                let What::Perf { id, axis } = l.target.what else { continue };
                let slot = slots.iter().position(|k| *k == (id, axis)).unwrap_or_else(|| {
                    slots.push((id, axis));
                    slots.len() - 1
                });
                let Ok(slot) = u8::try_from(slot) else { continue };
                drivers.push(ModDriver {
                    signal: Arc::clone(&sig),
                    ratio: self.row_ratio(r),
                    depth: st.depth,
                    gain: st.gain,
                    slot,
                    min: l.min,
                    max: l.max,
                    scope: self.row_scope(r),
                });
            }
        }
        let mut conns: Vec<ModConnection> = m
            .rows
            .iter()
            .filter(|r| r.enabled)
            .filter_map(|r| {
                let targets: Vec<ModLink> = r
                    .targets
                    .iter()
                    .filter(|l| !held(&l.target))
                    .filter_map(|l| self.resolve_target(&l.target).ok().map(|target| ModLink { target, min: l.min, max: l.max }))
                    .collect();
                if targets.is_empty() {
                    return None;
                }
                let st = r.standard();
                if let Source::Control { control } = &r.source {
                    // Live: its cell (see `controllers`); no speed.
                    self.source_status(&r.source).is_none().then_some(())?;
                    let live = Some(Arc::clone(self.ctl.cells.get(&r.id)?));
                    let driven = match control {
                        crate::controls::Control::Panel { id, axis } => {
                            slots.iter().position(|k| *k == (*id, *axis)).and_then(|i| u8::try_from(i).ok())
                        }
                        _ => None,
                    };
                    return Some(ModConnection { signal: Arc::from(Vec::new()), ratio: 1.0, depth: st.depth, gain: st.gain, targets, live, driven, scope: self.row_scope(r) });
                }
                let (ratio, depth, gain) = (self.row_ratio(r), st.depth, st.gain);
                Some(ModConnection { signal: self.row_signal(r)?.into(), ratio, depth, gain, targets, live: None, driven: None, scope: self.row_scope(r) })
            })
            .collect();
        // A device panel's gamepad layout: each binding has its parameter alone.
        for (i, c) in self.device_conns().into_iter().enumerate() {
            conns.insert(i, c);
        }
        // Then what a device panel holds (it has the target alone, unless the hand is on it).
        for (t, cell) in self.matrix.held.iter().filter(|(t, _)| !held(t)) {
            if let Ok(target) = self.resolve_target(t) {
                conns.insert(
                    0,
                    ModConnection {
                        signal: Arc::from(Vec::new()),
                        ratio: 1.0,
                        depth: 1.0,
                        gain: 1.0,
                        targets: vec![ModLink::full(target)],
                        live: Some(Arc::clone(cell)),
                        driven: None,
                        scope: ModScope::default(),
                    },
                );
            }
        }
        // The hand last (a parameter's first connection sets it; it has the target alone), and
        // auto-automate's loop previewed (see `autoauto`), which no hand is on.
        let preview = self.matrix.preview.iter().filter(|(t, _)| !self.matrix.hand.iter().any(|(h, _)| h == t));
        for (t, cell) in self.matrix.hand.iter().chain(preview) {
            if let Ok(target) = self.resolve_target(t) {
                conns.push(ModConnection {
                    signal: Arc::from(Vec::new()),
                    ratio: 1.0,
                    depth: 1.0,
                    gain: 1.0,
                    targets: vec![ModLink::full(target)],
                    live: Some(Arc::clone(cell)),
                    driven: None,
                    scope: ModScope::default(),
                });
            }
        }
        self.rest_values(&mut conns);
        Built { conns, drivers, slots }
    }

    /// A parameter moved only by rows tied to parts needs its own value where the document
    /// stores none (an instrument's or an effect's at its default): the mixer goes back to it
    /// when no part of theirs plays.
    fn rest_values(&self, conns: &mut [ModConnection]) {
        for l in conns.iter_mut().filter(|c| c.scope.parts.is_some()).flat_map(|c| &mut c.targets) {
            // (A drum row's mute is not in the document at all: its own setting.)
            if let ModParam::RowMute(pitch) = l.target.param {
                let own = soundcraft_mix::NoteMutes::muted(self.studio.muted_pitches_of(l.target.track), pitch);
                l.target.rest = Some(f32::from(u8::from(own)));
                continue;
            }
            let ModParam::Plugin { slot, param } = &l.target.param else { continue };
            let Some(t) = self.studio.engine.session().track(l.target.track) else { continue };
            let (plugin, params, lane) = if *slot == INSTRUMENT_SLOT {
                let Some(i) = &t.instrument else { continue };
                (&i.plugin, &i.params, soundcraft_mix::instrument_param(param))
            } else {
                let Some(i) = t.mixer.inserts.get(*slot).and_then(Option::as_ref) else { continue };
                (&i.plugin, &i.params, soundcraft_engine::model::AutoParam::Plugin { slot: u8::try_from(*slot).unwrap_or(u8::MAX), param: param.clone() })
            };
            if !params.contains_key(param.as_str()) && !t.automation.iter().any(|a| a.param == lane) {
                l.target.rest = find_param(plugin, param).map(|p| p.default);
            }
        }
    }

    /// Whether a row on `t` can be tied to parts: not on a time warp, nor on what the app draws into the notes or a
    /// ball's path beforehand (canvas shapes, physics settings), which it moves always.
    pub fn part_scopes(&self, t: &Target) -> bool {
        !matches!(t.what, What::ShapeXf { .. } | What::Physics { .. } | What::TimeWarp { .. } | What::Notes)
    }

    /// Row `row` tied to part `part` or no longer (none: tied to none, as every row at first).
    pub(super) fn tie_row(&mut self, row: u64, part: Option<u64>) {
        self.edit_matrix("matrix-parts", |m| {
            let Some(r) = m.row_mut(row) else { return };
            match part {
                None => r.parts.clear(),
                Some(p) if r.parts.contains(&p) => r.parts.retain(|x| *x != p),
                Some(p) => {
                    r.parts.push(p);
                    r.parts.sort_unstable();
                }
            }
        });
    }

    /// Builds the matrix's table and hands it to the player and the engine, when it changed.
    pub(super) fn apply_matrix(&mut self) {
        // The matrix window's drawings follow too, while it is open.
        self.refresh_previews();
        // Controller rows: their cells, and the controls thread told what to serve.
        self.serve_controls();
        // The selectors' rows (see `chord_drive`).
        self.drive_build();
        self.chord_rows_build();
        self.warp_follow();
        let len = self.studio.total_ticks();
        let Built { conns, drivers, slots } = self.matrix_built();
        // The sensors the rows read: the engine keeps their cells (see `sensors`).
        let sensors = self.sensors_built();
        // Main's aux solo where nothing else decides it travels with the table (see `aux_solo`).
        let solo = self.aux_solo_rest();
        let same = self.matrix.solo == solo
            && self
                .matrix
                .built
                .as_ref()
                .is_some_and(|(l, c, d, s, n)| *l == len && same_connections(c, &conns) && same_drivers(d, &drivers) && *s == slots && same_sensors(n, &sensors));
        if same {
            return;
        }
        self.matrix.generation += 1;
        let cells: Vec<PerfSlot> = slots.iter().map(|k| self.matrix.slots.entry(*k).or_default().clone()).collect();
        let table = Modulation::new(0, len, conns.clone()).with_drivers(drivers.clone(), cells).with_part(Arc::clone(&self.matrix.part)).with_aux_solo(solo);
        let table = Arc::new(table.with_sensors(sensors.clone()));
        self.matrix.built = Some((len, conns, drivers, slots, sensors));
        self.matrix.solo = solo;
        self.player.set_modulation(Arc::clone(&table));
        self.studio.engine.modulation = (!table.is_empty() || solo || !table.sensors().is_empty()).then(|| Arc::clone(&table));
        self.matrix.table = Some(table);
    }

    /// Changes the matrix as one undo step (sends it now targets are made in the same step).
    pub fn edit_matrix(&mut self, what: &str, f: impl FnOnce(&mut Matrix)) {
        let mut m = self.projects.meta.matrix.clone();
        f(&mut m);
        if m == self.projects.meta.matrix {
            return;
        }
        // A tangent whose row went goes with it (see `physics`).
        let shapes = crate::model::physics::orphans_removed(&self.projects.meta.matrix, &m, &self.canvas.shapes);
        let key = self.studio.gesture(what);
        let r = self.make_sends(&key, &m).and_then(|()| match shapes {
            Some(shapes) => {
                self.projects.set_matrix(m);
                let mark = self.new_mark();
                self.commit(&key, mark, shapes)
            }
            None => self.put_matrix(&key, m),
        });
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    /// Within gesture `key`: the matrix becomes `m`, kept under a new canvas mark.
    pub(super) fn put_matrix(&mut self, key: &str, m: Matrix) -> crate::studio::Res<()> {
        let sent = self.send_rows();
        self.projects.set_matrix(m);
        // Shapes the matrix moves play as it now moves them (see `shape_targets`), those it sends
        // to other tracks play there (see `sends`).
        if self.xf_automation() != self.canvas.auto || self.send_rows() != sent {
            self.rerender(key)?;
        }
        // An old timeline lane drawn on is this matrix's now (see `auto_strip`).
        if let Some(a) = self.autos.adopt.take() {
            self.studio.clear_lane_id(key, a.track, &a.lane)?;
        }
        let mark = self.new_mark();
        self.mark_settings(key, mark)
    }

    /// Removes the effect in `slot` of `ch`, its automation lanes and the matrix's targets on it,
    /// as one undo step.
    pub(super) fn remove_effect(&mut self, ch: crate::model::mix::Channel, slot: usize) {
        let key = self.studio.gesture("fx-remove");
        let track = self.studio.channel_track(ch);
        let mut r = self.studio.remove_effect(&key, ch, slot);
        if r.is_ok()
            && let (Some(t), Ok(s)) = (track, u8::try_from(slot))
        {
            let mut m = self.projects.meta.matrix.clone();
            m.drop_insert(t.0, s);
            if m != self.projects.meta.matrix {
                r = self.put_matrix(&key, m);
            }
        }
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    /// Runs `f` (which replaces aux `n`'s effect, or clears it) with the matrix's targets on the
    /// aux's effect taken away, as one undo step.
    pub(super) fn replace_aux(&mut self, n: usize, f: impl FnOnce(&mut crate::studio::Studio, &str) -> crate::studio::Res<()>) {
        let key = self.studio.gesture("aux");
        let track = self.studio.aux_track(n);
        let mut r = f(&mut self.studio, &key);
        if r.is_ok()
            && let Some(t) = track
        {
            let mut m = self.projects.meta.matrix.clone();
            for slot in 0..u8::MAX {
                m.drop_insert(t.0, slot);
            }
            if m != self.projects.meta.matrix {
                r = self.put_matrix(&key, m);
            }
        }
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }
}

/// A plugin's short name for labels.
pub(super) fn plugin_name(id: &str) -> String {
    if id == crate::studio::SYNTH || id == crate::model::drums::DRUM_SAMPLER {
        return crate::studio::shown_name(id, id);
    }
    soundcraft_dsp::plugin_info(id)
        .map(|i| i.short_name.to_lowercase())
        .or_else(|| soundcraft_engine::cmd::plugin_info(id).map(|i| i.name.to_lowercase()))
        .unwrap_or_else(|| id.to_lowercase())
}

fn same_sensors(a: &[ModSensor], b: &[ModSensor]) -> bool {
    let same = |x: &ModSensor, y: &ModSensor| (x.track, x.slot, x.sensor, x.read, x.physics) == (y.track, y.slot, y.sensor, y.read, y.physics) && Arc::ptr_eq(&x.cell, &y.cell);
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
}

fn same_connections(a: &[ModConnection], b: &[ModConnection]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.ratio == y.ratio
                && x.depth == y.depth
                && x.gain == y.gain
                && x.targets == y.targets
                && (Arc::ptr_eq(&x.signal, &y.signal) || x.signal == y.signal)
                && x.driven == y.driven
                && x.scope == y.scope
                && match (&x.live, &y.live) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        })
}

fn same_drivers(a: &[ModDriver], b: &[ModDriver]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            (x.ratio, x.depth, x.gain, x.slot, x.min, x.max) == (y.ratio, y.depth, y.gain, y.slot, y.min, y.max)
                && x.scope == y.scope
                && (Arc::ptr_eq(&x.signal, &y.signal) || x.signal == y.signal)
        })
}

/// A performance control as a target: not one the engine sets (it drives the control's slot).
const PERF_TARGET: Missing = "a performance control";

/// A physics setting as a target: not one the engine sets (the app bakes it into its ball).
const PHYSICS_TARGET: Missing = "a physics setting";

/// The chord or the part as a target: not one the engine sets (the app chooses, see
/// `chord_drive`).
const SELECTOR_TARGET: Missing = "a selector";

/// A chord setting that changes in steps: not one the engine sets (the app tells it the notes'
/// pitches, see `chord_auto`).
const STEPPED_TARGET: Missing = "a chord setting";

/// A send a track has not made yet (connecting makes it; not a missing target).
const NO_SEND_YET: Missing = "send not made yet";

/// Whether channel `ch` sends to the auxes (a track: not an aux return, not main).
pub(super) fn sends_from(ch: crate::model::mix::Channel) -> bool {
    use crate::model::mix::Channel;
    matches!(ch, Channel::Inst(_) | Channel::Drums | Channel::DrumTrack(_) | Channel::Audio(_))
}

#[cfg(test)]
pub(super) mod tests;
