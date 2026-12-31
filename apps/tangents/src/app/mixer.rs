//! The panel's mixer and inspector, on the app side: the tabs (which channel is inspected; an
//! instrument's tab is also the active instrument), the strips' faders, pans, mutes and solos,
//! drum pads, effects, the aux sends' xy pad and the aux returns' effects, and the meters read
//! from the player.
//!
//! Every fader drag, pan drag and parameter turn is one undo step (a gesture from press to
//! release); a click (mute, solo, add or remove an effect) is one step of its own.

use super::{Message, Tangents};
use crate::model::mix::{Channel, Meter, SoftMeter, db_to_pos, gain_db, pos_to_db, send_db, send_pos};
use crate::state::{Editor, Popup};
use crate::ui::knob::{KnobInput, step_of};
use crate::ui::tune::Which;
use crate::ui::xy::{self, XyInput};
use crate::ui::{fader, pan};
use soundcraft_engine::model::TrackId;
use soundcraft_playback::MeterSnapshot;
use std::collections::HashMap;
use std::time::Instant;

/// Whose parameters a fader turns: the drum instrument's, or an effect's (channel and slot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Drums,
    Fx(Channel, usize),
}

#[derive(Clone, Debug)]
pub enum MixMsg {
    Tab(Channel),
    /// The next channel's inspector (false: the one before), in the tabs' order, round
    /// (ctrl tab, shift ctrl tab).
    CycleTab(bool),
    Volume(Channel, KnobInput),
    /// The strip's small pan.
    Pan(Channel, KnobInput),
    /// The full-size pan in its popover: a lying fader (its popover stays open on a release).
    PanBig(Channel, KnobInput),
    Mute(Channel),
    Solo(Channel),
    /// The strip's play/stop: stop the track, or start it on the next bar line (see
    /// `track_stops`). Not an undo step.
    PlayStop(Channel),
    /// The inspector's delete: the inspected track goes, as from its own header (one undo step).
    RemoveTrack(Channel),
    /// A copy of the channel's track, above it (next to it among the instruments).
    DuplicateTrack(Channel),
    Param(Target, &'static str, KnobInput),
    /// Main's aux solo switch, and its hold key (see `aux_solo`).
    AuxSolo(crate::ui::switch::SwitchInput),
    /// Drum track (id)'s row muted or not (see `row_mutes`).
    RowMute(u64, usize, bool),
    /// A one-row list in the inspector unfolded or folded again (its key).
    ToggleList(String),
    /// A drum pad chosen (its dot under the pads' levels): its panel shows.
    PickPad(usize),
    /// A drum sound's variation chosen in its panel (sound row, variation).
    Variation(usize, u8),
    /// A choice parameter of drum track `t`'s drum sampler set (a bundled kit's pad variation,
    /// `<pad>_var`): one undo step.
    DrumChoice(u64, &'static str, f32),
    AddFx(String),
    /// Show chain b (true) or a of a drum channel in the panel (see `drum_fx`): the view's.
    ShowChain(Channel, bool),
    /// Row `.1` of drum track `.0` through chain b (true) or a: one undo step.
    PadChain(u64, usize, bool),
    /// As [`MixMsg::AddFx`], to main's mastering preview.
    AddMastering(String),
    RemoveFx(usize),
    /// `ch`'s effect at chain place `from` to place `to` (a drag of its header, alt ↑ / ↓; see
    /// `fx_order`).
    MoveFx(Channel, usize, usize),
    /// Main's effect at chain place `.0` to place `.1`, in its mastering preview (true) or its
    /// inserts.
    PlaceFx(usize, usize, bool),
    /// Main's effect in the slot over the line between its sections: to the mastering preview
    /// (true) or the inserts.
    SectionFx(usize, bool),
    /// `ch`'s effect in `slot` one place up (true) or down (its header's menu).
    NudgeFx(Channel, usize, bool),
    Bypass(usize),
    /// Show or hide an effect's parameters.
    Expand(usize),
    FxFilter(String),
    FxEditor(usize),
    /// The track's xy pad: its sends to aux 1 (across) and aux 2 (up).
    Sends(Channel, XyInput),
    /// Put an effect in aux return `n`, empty it, show its parameters.
    SetAux(usize, String),
    ClearAux(usize),
    ExpandAux(usize),
    /// tg-brick's pad in insert `slot` of the inspected channel: across character, up amount.
    Brick(usize, XyInput),
    /// tg-brick's loudness readout on or off (app-wide).
    BrickLufs,
    /// One of tg-brick's switches (premium) set: one undo step.
    BrickSet(Channel, usize, &'static str, f32),
    /// tg-brick premium's band pad in insert `slot` of a channel: a band's puck (across
    /// character, up amount) or a crossover.
    BrickBands(Channel, usize, crate::ui::brick_bands::BandsInput),
    /// One of tg-tune's pads in insert `slot`: "pitch" (across speed, up strength) or "voice"
    /// (across throat, up glitch).
    Tune(usize, Which, XyInput),
    /// tg-tune's own key: the override on or off, its root or its scale.
    TuneKey(usize, TuneKey),
    /// tg-space's pad in insert `slot` of a channel (an aux's too, from the main tab): across
    /// size, up decay.
    Space(Channel, usize, XyInput),
    /// tg-dub's pad in insert `slot` of a channel: across rate, up intensity.
    Dub(Channel, usize, XyInput),
    /// One of tg-dub's switches (mode, sync, hold) set: one undo step.
    DubSet(Channel, usize, &'static str, f32),
    /// One of tg-duck's pads in insert `slot` of a channel: "duck" (across release, up depth)
    /// or "shape" (across onset, up curve).
    Duck(Channel, usize, crate::ui::duck::Which, XyInput),
    /// One of tg-chop's pads in insert `slot` of a channel: "pitch · shape" (across shape, up
    /// pitch) or "repeat" (across repeat, up the slice's move).
    Chop(Channel, usize, crate::ui::chop::Which, XyInput),
    /// tg-duck's sync switch set: one undo step.
    DuckSet(Channel, usize, &'static str, f32),
    /// One of tg-basics' pads in insert `slot` of a channel: "compress" (across character, up
    /// amount) or "modulate" (across rate, up depth).
    /// The side the pad is on (see `basics::Path`), as for each of tg-basics' messages.
    Basics(Channel, usize, super::basics::Path, crate::ui::basics::Which, XyInput),
    /// tg-basics' graph.
    BasicsEq(Channel, usize, super::basics::Path, crate::ui::basics::EqInput),
    /// One of tg-basics' switches (auto makeup, the modulation's type) or its makeup: one undo
    /// step.
    BasicsSet(Channel, usize, &'static str, f32),
    /// tg-basics' makeup taken over from auto at this value (dB): one undo step.
    BasicsOverride(Channel, usize, super::basics::Path, f32),
    /// The side of a tg-basics its panel shows (`channel · send`): the view's.
    BasicsPath(Channel, usize, super::basics::Path),
    /// A tg-basics' send side back to its defaults (its bin): one undo step.
    BasicsResetSend(Channel, usize),
    /// One of tg-stack's pads in insert `slot` of a channel: the channels (across normal,
    /// up brite) or the tone (across bass, up treble).
    Stack(Channel, usize, crate::ui::stack::Which, XyInput),
    /// tg-stack's speaker switch set: one undo step.
    StackSet(Channel, usize, &'static str, f32),
    /// tg-stack's tuner row opened or closed (the view's: no undo step).
    Tuner(Channel, usize),
    /// tg-duck's source chosen ("ducked by"): a track and its note (none: every note), or
    /// nothing. One undo step.
    DuckSource(Channel, usize, Option<(TrackId, Option<u8>)>),
    /// The place `ids` (along, across) on the contraption in insert `slot` of a channel (see
    /// `app::contraption`).
    Place(Channel, usize, &'static [&'static str; 2], XyInput),
    /// tg-noise's pump key: its channel and the source (none: nothing).
    NoiseKey(Channel, Option<(TrackId, Option<u8>)>),
}

/// tg-brick's pad: across character, up amount.
const BRICK_PAD: [&str; 2] = ["character", "amount"];
/// tg-space's pad: across size, up decay.
pub(super) const SPACE_PAD: [&str; 2] = ["size", "decay"];
/// tg-dub's pad: across rate, up intensity; and where a double-click puts it.
pub(super) const DUB_PAD: [&str; 2] = ["rate", "intensity"];
pub(super) const DUB_RESET: (f32, f32) = (0.5, 0.45);

/// A change to tg-tune's own key.
#[derive(Debug, Clone, PartialEq)]
pub enum TuneKey {
    Override,
    Root(u8),
    Mode(String),
}

/// What the displays of a chain's effects show, by track: the first of each kind in the chain.
#[derive(Default)]
pub struct Displays {
    /// The tg-brick displays.
    pub bricks: HashMap<TrackId, crate::ui::brick::Display>,
    /// The tg-tune pitch traces.
    pub tunes: HashMap<TrackId, crate::ui::tune::Trace>,
    /// The tg-dub tapes.
    pub dubs: HashMap<TrackId, crate::ui::dub::Display>,
    /// The tg-duck traces.
    pub ducks: HashMap<TrackId, crate::ui::duck::Trace>,
    /// The tg-chop states: slot and reading.
    pub chops: HashMap<TrackId, (usize, soundcraft_dsp::ChopReading)>,
    /// The tg-basics compressors: slot and reading.
    pub basics: HashMap<TrackId, (usize, soundcraft_dsp::BasicsReading)>,
    /// The tg-stack tuners (the first tracking one).
    pub amps: HashMap<TrackId, crate::ui::stack::Tuner>,
    /// What the contraptions do as they sound (see `Tangents::con_sounds`).
    pub contraptions: HashMap<TrackId, soundcraft_mix::Contraptions>,
}

/// `map`'s entry for `id` is `v`, or gone with it.
fn keep<T>(map: &mut HashMap<TrackId, T>, id: TrackId, v: Option<T>) {
    match v {
        Some(v) => {
            map.insert(id, v);
        }
        None => {
            map.remove(&id);
        }
    }
}

impl Displays {
    /// Takes track `id`'s fresh readings.
    fn feed(&mut self, id: TrackId, r: &soundcraft_mix::Readings) {
        if let Some((slot, r)) = r.brick {
            self.bricks.entry(id).or_default().feed(slot, r);
        }
        if let Some((slot, r)) = r.tune {
            self.tunes.entry(id).or_default().feed(slot, r);
        }
        if let Some((slot, r)) = r.dub {
            self.dubs.entry(id).or_default().feed(slot, r);
        }
        if let Some((slot, r)) = r.duck {
            self.ducks.entry(id).or_default().feed(slot, r);
        }
        match r.amp {
            Some((slot, r)) => self.amps.entry(id).or_default().feed(slot, r),
            None => {
                self.amps.remove(&id);
            }
        }
        keep(&mut self.basics, id, r.basics);
        keep(&mut self.chops, id, r.chop);
        keep(&mut self.contraptions, id, Some(r.contraptions).filter(|c| c[0].is_some()));
    }

    fn step(&mut self, dt: f32) {
        // (Fed again while it plays; what stopped falls silent.)
        self.shaking().for_each(|r| {
            r.shake = if r.shake > 1.0e-4 { r.shake * (-8.0 * dt).exp() } else { 0.0 };
            // (So what its sensors read: back to their rest.)
            for v in r.sensors.iter_mut().flatten() {
                let off = *v - 0.5;
                *v = if off.abs() > 1.0e-3 { 0.5 + off * (-8.0 * dt).exp() } else { 0.5 };
            }
        });
        self.dubs.values_mut().for_each(|d| d.step(dt));
        self.ducks.values_mut().for_each(|d| d.step(dt));
        self.bricks.values_mut().for_each(|d| d.step(dt));
        self.tunes.values_mut().for_each(|d| d.step(dt));
    }

    fn shaking(&mut self) -> impl Iterator<Item = &mut soundcraft_dsp::ContraptionReading> {
        self.contraptions.values_mut().flatten().flatten().map(|(_, r)| r)
    }

    /// Anything still moving.
    fn live(&self) -> bool {
        self.contraptions.values().flatten().flatten().any(|(_, r)| r.shake > 0.003 || r.sensors.iter().flatten().any(|v| (v - 0.5).abs() > 0.003))
            || self.bricks.values().any(crate::ui::brick::Display::live)
            || self.tunes.values().any(crate::ui::tune::Trace::live)
            || self.dubs.values().any(crate::ui::dub::Display::live)
            || self.ducks.values().any(crate::ui::duck::Trace::live)
            || self.chops.values().any(|(_, r)| r.repeat.is_some() || r.sounding.iter().any(|s| *s))
            || self.basics.values().any(|(_, r)| r.gr_db > 0.05)
    }
}

/// A track's levels along its effects: into its chain (a drum track's chain a, then its b), and
/// out of each insert slot.
#[derive(Clone, Copy, Default)]
struct Stages {
    input: [SoftMeter; 2],
    out: [SoftMeter; soundcraft_engine::model::INSERT_SLOTS],
}

impl Stages {
    fn all(&mut self) -> impl Iterator<Item = &mut SoftMeter> {
        self.input.iter_mut().chain(&mut self.out)
    }
}

/// The meters as drawn: one per track, one for the main output.
#[derive(Default)]
pub struct Meters {
    pub tracks: HashMap<TrackId, Meter>,
    /// The levels along each track's effects (see `soundcraft_mix::Stages`).
    stages: HashMap<TrackId, Stages>,
    pub main: Meter,
    /// The main output's left and right, for its stereo meter.
    pub main_lr: [Meter; 2],
    /// What the effects' own displays show, and a drum track's chain b's (see `drum_fx`).
    pub fx: Displays,
    pub fx_b: Displays,
    /// The compressors of the first tg-basics' send instances, by track, while they run (see
    /// `basics::Path`).
    pub basics_send: HashMap<TrackId, soundcraft_dsp::BasicsReading>,
    snap: MeterSnapshot,
    last: Option<Instant>,
    /// Fixed readings (screenshots): the player is not read.
    pub frozen: bool,
}

impl Meters {
    /// Reads what played since the last tick and moves the meters on.
    pub fn tick(&mut self, player: &soundcraft_playback::Player, now: Instant) {
        let dt = self.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.25);
        self.last = Some(now);
        if self.frozen {
            return;
        }
        let fresh = player.take_meters(&mut self.snap);
        let peak = |m: &soundcraft_mix::StripMeter| m.peak.iter().copied().fold(0.0f32, f32::max);
        let main = fresh.then(|| gain_db(peak(&self.snap.main)));
        self.main.step(main, dt);
        for (c, m) in self.main_lr.iter_mut().enumerate() {
            let p = self.snap.main.peak.get(c).or_else(|| self.snap.main.peak.first()).copied().unwrap_or(0.0);
            m.step(fresh.then(|| gain_db(p)), dt);
        }
        for (id, m) in &self.snap.tracks {
            let p = fresh.then(|| gain_db(peak(m)));
            self.tracks.entry(*id).or_default().step(p, dt);
            let read = m.stages.input.iter().chain(&m.stages.out);
            for (m, p) in self.stages.entry(*id).or_default().all().zip(read) {
                m.step(fresh.then(|| gain_db(*p)), dt);
            }
            if fresh {
                self.fx.feed(*id, &m.readings());
                self.fx_b.feed(*id, &m.chain_b);
                keep(&mut self.basics_send, *id, m.basics_send);
            }
        }
        self.fx.step(dt);
        self.fx_b.step(dt);
    }

    /// Fixed readings (screenshots): `t`'s meter (the main one for none) at `level` dB, its peak
    /// at `peak` dB, a hit's flash of `flash`.
    pub fn show(&mut self, t: Option<TrackId>, level: f32, peak: f32, flash: f32) {
        let m = Meter::fixed(db_to_pos(level), db_to_pos(peak), flash);
        match t {
            Some(t) => {
                self.tracks.insert(t, m);
                self.stages.entry(t).or_default().all().for_each(|s| *s = SoftMeter { level: m.level, glow: m.peak });
            }
            None => {
                self.main = m;
                // The right a little under the left, as a mix is.
                self.main_lr = [m, Meter::fixed(db_to_pos(level - 1.5), db_to_pos(peak - 1.0), flash)];
            }
        }
    }

    pub fn of(&self, t: Option<TrackId>) -> Meter {
        t.and_then(|t| self.tracks.get(&t)).copied().unwrap_or_default()
    }

    /// What goes into `t`'s effects (`b`: a drum track's chain b).
    pub fn fx_in(&self, t: TrackId, b: bool) -> SoftMeter {
        self.stages.get(&t).map(|s| s.input[usize::from(b)]).unwrap_or_default()
    }

    /// What `t` sounds before its effects: the louder of its chains' inputs.
    pub fn sound(&self, t: TrackId) -> SoftMeter {
        let (a, b) = (self.fx_in(t, false), self.fx_in(t, true));
        if b.level > a.level { b } else { a }
    }

    /// What `t`'s insert `slot` lets out.
    pub fn fx_out(&self, t: TrackId, slot: usize) -> SoftMeter {
        self.stages.get(&t).and_then(|s| s.out.get(slot)).copied().unwrap_or_default()
    }

    /// Anything still moving (frames are needed).
    pub fn live(&self) -> bool {
        !self.frozen
            && (self.main.live()
                || self.main_lr.iter().any(Meter::live)
                || self.tracks.values().any(Meter::live)
                || self.stages.values().any(|s| s.input.iter().chain(&s.out).any(SoftMeter::live))
                || self.fx.live()
                || self.fx_b.live()
                || self.basics_send.values().any(|r| r.gr_db > 0.05))
    }
}

impl Tangents {
    pub(super) fn mix(&mut self, m: MixMsg) {
        match m {
            MixMsg::Tab(ch) => {
                // A channel's dot leaves the hotspots.
                self.view.hotspots = false;
                self.set_tab(ch);
            }
            // The hotspots first, then the channels (an aux, reached from main's inspector,
            // sits where main does).
            MixMsg::CycleTab(forward) => self.cycle_stop(forward),
            MixMsg::Volume(ch, input) => self.volume_input(ch, input),
            MixMsg::Pan(ch, input) => self.pan_input(ch, input),
            MixMsg::PanBig(ch, input) => self.pan_big(ch, input),
            MixMsg::AuxSolo(input) => self.aux_solo_msg(input),
            MixMsg::Mute(ch) => {
                let Some(t) = self.studio.channel_track(ch) else { return };
                let on = !self.studio.muted(t);
                let r = self.studio.action("mute", |s, k| s.set_mute(k, t, on));
                self.report(r);
            }
            MixMsg::Solo(ch) => {
                let Some(t) = self.studio.channel_track(ch) else { return };
                let on = !self.studio.soloed(t);
                let r = self.studio.action("solo", |s, k| s.set_solo(k, t, on));
                self.report(r);
                if on && let Channel::Inst(i) = ch {
                    self.show_instrument(i);
                }
            }
            MixMsg::PlayStop(ch) => {
                let Some(t) = self.studio.channel_track(ch).filter(|_| !matches!(ch, Channel::Main | Channel::Aux(_))) else { return };
                // An armed track is not stopped any more: a second press stops it again.
                let on = !self.studio.stopped(t);
                let running = self.player.is_playing();
                self.studio.set_stopped(t, on, running);
                self.projects.note_stopped(&self.studio);
            }
            MixMsg::RemoveTrack(ch) => self.remove_track(ch),
            MixMsg::DuplicateTrack(ch) => self.duplicate_channel(ch),
            MixMsg::Param(target, id, input) => self.param_input(target, id, input),
            MixMsg::Variation(row, v) => self.choose_variation(row, v),
            MixMsg::DrumChoice(t, id, v) => {
                let r = self.studio.action("param", |s, k| s.set_drum_param_of(k, soundcraft_engine::model::TrackId(t), id, v));
                self.report(r);
            }
            MixMsg::PickPad(row) => self.view.pad = row,
            MixMsg::ToggleList(key) => {
                if !self.view.lists_open.remove(&key) {
                    self.view.lists_open.insert(key);
                }
            }
            MixMsg::RowMute(t, row, on) => self.set_row_mute(TrackId(t), row, on),
            MixMsg::AddFx(plugin) => self.add_fx_msg(&plugin, self.shows_chain_b(self.tab())),
            MixMsg::ShowChain(ch, b) => self.show_chain(ch, b),
            MixMsg::PadChain(t, row, b) => self.set_row_chain(TrackId(t), row, b),
            MixMsg::AddMastering(plugin) => self.add_fx_msg(&plugin, true),
            MixMsg::MoveFx(ch, from, to) => self.move_fx(ch, from, to),
            MixMsg::PlaceFx(from, to, mastering) => self.place_fx(from, to, mastering),
            MixMsg::SectionFx(slot, mastering) => self.section_fx(slot, mastering),
            MixMsg::NudgeFx(ch, slot, up) => self.nudge_fx(ch, slot, up),
            MixMsg::RemoveFx(slot) => {
                let ch = self.tab();
                self.remove_effect(ch, slot);
                self.view.fx_open.remove(&slot);
            }
            MixMsg::Bypass(slot) => {
                let ch = self.tab();
                let on = !self.studio.insert(ch, slot).is_some_and(|i| i.bypass);
                let r = self.studio.action("fx-bypass", |s, k| s.set_bypass(k, ch, slot, on));
                self.report(r);
                // A contraption is shown while it plays: switched on it comes up, off it goes.
                let seat = super::contraption::Seat { ch, slot: Some(slot) };
                if !on {
                    self.con_show(seat);
                } else if self.con_is_out(seat) {
                    self.contraption.open = None;
                }
            }
            // Each on its own: the others stay as they are.
            MixMsg::Expand(slot) => {
                let open = self.fx_shown_open(self.tab(), slot);
                self.view.fx_folds = None;
                self.set_fx_open(self.tab(), &[(slot, !open)]);
            }
            MixMsg::FxFilter(s) => self.view.fx_filter = s,
            MixMsg::FxEditor(slot) => {
                let r = self.open_fx_editor(slot);
                self.report(r);
            }
            MixMsg::Sends(ch, input) => self.sends_input(ch, input),
            MixMsg::SetAux(n, plugin) => {
                self.view.popup = None;
                self.replace_aux(n, |s, k| s.set_aux_effect(k, n, &plugin));
                self.con_show(super::contraption::Seat { ch: Channel::Aux(n), slot: Some(0) });
            }
            MixMsg::ClearAux(n) => {
                self.replace_aux(n, |s, k| s.clear_aux(k, n));
                if self.view.aux_open == Some(n) {
                    self.view.aux_open = None;
                }
            }
            MixMsg::ExpandAux(n) => self.view.aux_open = if self.view.aux_open == Some(n) { None } else { Some(n) },
            MixMsg::Brick(slot, input) => self.pad_input(slot, BRICK_PAD, (0.5, 0.0), input),
            MixMsg::Tune(slot, which, input) => self.pad_input(slot, which.ids(), (0.5, 0.5), input),
            MixMsg::Space(ch, slot, input) => self.pad_input_on(ch, slot, SPACE_PAD, (0.5, 0.5), input),
            MixMsg::Dub(ch, slot, input) => self.pad_input_on(ch, slot, DUB_PAD, DUB_RESET, input),
            MixMsg::DubSet(ch, slot, id, v) => {
                self.view.popup = None;
                let r = self.studio.action("tg-dub", |s, k| s.set_fx_param(k, ch, slot, id, v));
                self.report(r);
            }
            MixMsg::Duck(ch, slot, which, input) => self.pad_input_on(ch, slot, which.ids(), which.reset(), input),
            MixMsg::Chop(ch, slot, which, input) => {
                self.pad_input_on(ch, slot, which.ids(), which.reset(), input);
                // The right pad's last fifth down cranks the sends (see `chop`).
                if which == crate::ui::chop::Which::Repeat {
                    self.crank_tick();
                }
            }
            MixMsg::Basics(ch, slot, path, which, input) => self.pad_input_on(ch, slot, path.ids(which.ids()), which.reset(), input),
            MixMsg::BasicsEq(ch, slot, path, input) => self.basics_eq(ch, slot, path, input),
            MixMsg::BasicsOverride(ch, slot, path, db) => {
                if self.studio.fx_param(ch, slot, path.id("auto_makeup")).unwrap_or(1.0) >= 0.5 {
                    let r = self.studio.action("tg-basics", |s, k| {
                        s.set_fx_param(k, ch, slot, path.id("makeup"), db)?;
                        s.set_fx_param(k, ch, slot, path.id("auto_makeup"), 0.0)
                    });
                    self.report(r);
                }
            }
            MixMsg::BasicsPath(ch, slot, path) => self.show_basics_path(ch, slot, path),
            MixMsg::BasicsResetSend(ch, slot) => {
                let r = self.studio.action("tg-basics send", |s, k| s.reset_basics_send(k, ch, slot));
                self.report(r);
                self.show_basics_path(ch, slot, super::basics::Path::Channel);
            }
            MixMsg::Stack(ch, slot, which, input) => self.pad_input_on(ch, slot, which.ids(), which.reset(), input),
            MixMsg::StackSet(ch, slot, id, v) => {
                let r = self.studio.action("tg-stack", |s, k| s.set_fx_param(k, ch, slot, id, v));
                self.report(r);
            }
            MixMsg::Tuner(ch, slot) => {
                let t = &mut self.view.tuners;
                if let Some(i) = t.iter().position(|x| *x == (ch, slot)) {
                    t.remove(i);
                } else {
                    t.push((ch, slot));
                }
                soundcraft_dsp::plugins::stack::set_tuner_open(!t.is_empty());
            }
            MixMsg::BasicsSet(ch, slot, id, v) => {
                let r = self.studio.action("tg-basics", |s, k| s.set_fx_param(k, ch, slot, id, v));
                self.report(r);
            }
            MixMsg::DuckSet(ch, slot, id, v) => {
                let r = self.studio.action("tg-duck", |s, k| s.set_fx_param(k, ch, slot, id, v));
                self.report(r);
            }
            MixMsg::DuckSource(ch, slot, source) => {
                self.view.popup = None;
                let r = self.studio.action("tg-duck", |s, k| s.set_duck_source(k, ch, slot, source));
                self.report(r);
            }
            MixMsg::Place(ch, slot, ids, input) => {
                let info = self.studio.insert(ch, slot).and_then(|i| soundcraft_dsp::plugin_info(&i.plugin));
                let home = |id: &str| info.and_then(|i| i.param(id)).map_or(0.5, |p| p.to_normalized(p.default));
                self.pad_input_on(ch, slot, *ids, (home(ids[0]), home(ids[1])), input);
            }
            MixMsg::NoiseKey(ch, source) => {
                self.view.popup = None;
                let r = self.studio.action("tg-noise key", |s, k| s.set_noise_key(k, ch, source));
                self.report(r);
            }
            MixMsg::TuneKey(slot, change) => self.tune_key(slot, change),
            MixMsg::BrickSet(ch, slot, id, v) => {
                let r = self.studio.action("tg-brick", |s, k| s.set_fx_param(k, ch, slot, id, v));
                self.report(r);
            }
            MixMsg::BrickBands(ch, slot, input) => self.brick_bands(ch, slot, input),
            MixMsg::BrickLufs => {
                self.brick_lufs = !self.brick_lufs;
                if let Some(store) = &self.projects.store {
                    let mut prefs = store.prefs();
                    prefs.brick_lufs = self.brick_lufs;
                    let r = store.write_prefs(&prefs);
                    self.report(r);
                }
            }
        }
    }

    /// Where `ch`'s puck sits on its xy pad (its sends' travel).
    pub(super) fn sends_at(&self, ch: Channel) -> (f32, f32) {
        match &self.xy {
            Some((_, at)) => *at,
            None => (send_pos(self.studio.send(ch, 0)), send_pos(self.studio.send(ch, 1))),
        }
    }

    /// The xy pad: a press puts the puck there (or picks it up), a drag moves it, both sends in
    /// one undo step; a double-click sends nothing.
    fn sends_input(&mut self, ch: Channel, input: XyInput) {
        let set = |app: &mut Tangents, key: &str, (x, y): (f32, f32)| {
            let r = app.studio.set_send(key, ch, 0, send_db(x)).and_then(|()| app.studio.set_send(key, ch, 1, send_db(y)));
            app.report(r);
        };
        match input {
            // Taken before it gets here (see `movement`).
            XyInput::Context(_) => {}
            XyInput::Begin(at) => {
                self.end_xy();
                let key = self.studio.gesture("sends");
                let from = self.sends_at(ch);
                self.xy = Some((key.clone(), at.unwrap_or(from)));
                if let Some(at) = at {
                    set(self, &key, at);
                }
            }
            XyInput::Drag { dx, dy, fine } => {
                let Some((key, at)) = &mut self.xy else { return };
                *at = xy::dragged(*at, dx, dy, fine);
                let (key, at) = (key.clone(), *at);
                set(self, &key, at);
            }
            XyInput::End => self.end_xy(),
            XyInput::Reset => {
                self.end_xy();
                let key = self.studio.gesture("sends");
                set(self, &key, (0.0, 0.0));
                self.studio.end_gesture();
            }
        }
    }

    fn end_xy(&mut self) {
        if self.xy.take().is_some() {
            self.studio.end_gesture();
        }
    }

    /// Adds `plugin` to the channel inspected (`second`: to main's mastering preview, a drum
    /// track's chain b).
    fn add_fx_msg(&mut self, plugin: &str, second: bool) {
        let ch = self.tab();
        self.view.popup = None;
        // The new effect where it shows: the fx tab (see `inspector_tabs`).
        self.show_fx_tab();
        // tg-chop cranks the track's two sends: made (at off) if missing.
        let chop = plugin == soundcraft_dsp::plugins::chop::CHOP_INFO.id;
        let track = self.studio.channel_track(ch).map(|t| t.0);
        let missing: Vec<usize> = track.filter(|_| chop).map_or_else(Vec::new, |t| (0..2).filter(|n| !self.has_send(t, *n)).collect());
        let added = self.add_fx(ch, plugin, second, |s, k, slot| {
            s.store_defaults(k, ch, slot)?;
            // tg-stack's serial number: its wear's own (see `app::stack`).
            if plugin == soundcraft_dsp::plugins::stack::STACK_INFO.id {
                let serial = super::stack::serial_for(s, ch, slot);
                s.set_fx_param(k, ch, slot, "serial", serial)?;
            }
            missing.iter().try_for_each(|n| s.set_send(k, ch, *n, crate::model::mix::send_db(0.0)))
        });
        match added {
            Ok(slot) => {
                self.view.fx_open = [slot].into();
                self.con_show(super::contraption::Seat { ch, slot: Some(slot) });
                // A plugin with a window of its own shows it at once.
                if let Some(t) = self.studio.channel_track(ch) {
                    self.player.update_session(self.studio.engine.session_arc());
                    if self.player.has_editor(t, slot) {
                        let r = self.player.open_editor(t, slot).map_err(|e| format!("editor: {e}"));
                        self.report(r);
                    }
                }
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// The channel inspected (an instrument's tab is always the active instrument's).
    pub(super) fn tab(&self) -> Channel {
        // An arrangement's panel has its own (see `arrange_doc`).
        if self.arr_scoped() {
            return self.arr_tab();
        }
        // A mixdown's chain is on main (see `mastering_panel`).
        if self.page_scoped() {
            return Channel::Main;
        }
        // The piano room's own channel while its document stands in (see `piano_room::doc`).
        if self.room_scoped() {
            return Channel::Inst(self.studio.active);
        }
        match self.view.tab {
            Channel::Inst(_) => Channel::Inst(self.studio.active),
            // A drum tab is always the edited drum track's.
            Channel::Drums | Channel::DrumTrack(_) => self.studio.drum_channel(self.studio.drums),
            // A removed audio track's tab (an undo took it away): the active instrument's.
            Channel::Audio(t) if !self.studio.is_audio_track(TrackId(t)) => Channel::Inst(self.studio.active),
            c => c,
        }
    }

    /// Edits drum track `t` (its grid was touched); a drum tab follows it.
    pub(super) fn focus_drums(&mut self, t: TrackId) {
        let other = self.studio.drums != t;
        if other {
            self.view.drum_sel.clear();
        }
        self.studio.focus_drums(t);
        // The grid's hit tests read the edited track's hits: this one's now (no edit happened,
        // so `sync` would not read them again).
        if other {
            self.hits = self.studio.drum_hits();
        }
        if matches!(self.view.tab, Channel::Drums | Channel::DrumTrack(_)) {
            self.view.tab = self.studio.drum_channel(t);
        }
    }

    /// Inspects `ch`; an instrument's tab also makes it the active instrument.
    pub(super) fn set_tab(&mut self, ch: Channel) {
        // An arrangement's panel: its own tab, nothing of the project's editors.
        if self.arr_scoped() {
            self.arr_set_tab(ch);
            return;
        }
        if self.view.tab != ch {
            self.view.fx_open.clear();
        }
        match ch {
            Channel::Inst(i) => self.set_active(i),
            Channel::Roll(t) => {
                if self.studio.synth != TrackId(t) {
                    self.view.selection.clear();
                }
                self.studio.focus_roll(TrackId(t));
                self.notes = self.studio.notes();
                self.view.tab = ch;
                self.projects.set_tab(ch);
            }
            Channel::Drums | Channel::DrumTrack(_) => {
                if let Some(t) = self.studio.channel_track(ch) {
                    self.focus_drums(t);
                }
                self.view.tab = ch;
                self.projects.set_tab(ch);
            }
            _ => {
                self.view.tab = ch;
                self.projects.set_tab(ch);
            }
        }
    }

    pub(super) fn end_fader(&mut self) {
        if self.fader.take().is_some() {
            self.studio.end_gesture();
        }
    }

    fn volume_input(&mut self, ch: Channel, input: KnobInput) {
        let set = |app: &mut Tangents, key: &str, db: f32| {
            let r = app.studio.set_volume(key, ch, db);
            app.report(r);
        };
        match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) => {}
            KnobInput::Begin => {
                let key = self.studio.gesture("volume");
                self.fader = Some((key, db_to_pos(self.studio.volume(ch))));
            }
            KnobInput::Drag { dy, fine } => {
                let Some((key, n)) = &mut self.fader else { return };
                *n = fader::dragged(*n, dy, fine);
                let (key, db) = (key.clone(), pos_to_db(*n));
                set(self, &key, db);
            }
            KnobInput::End => self.end_fader(),
            KnobInput::Reset => {
                self.end_fader();
                let r = self.studio.action("volume", |s, k| s.set_volume(k, ch, 0.0));
                self.report(r);
            }
            KnobInput::Step { dir, fine } => {
                let db = (self.studio.volume(ch).max(crate::model::mix::DB_LOW) + f32::from(dir) * if fine { 0.1 } else { 1.0 })
                    .min(crate::model::mix::DB_HIGH);
                let r = self.studio.action("volume", |s, k| s.set_volume(k, ch, db));
                self.report(r);
            }
            KnobInput::Lane => {}
        }
    }

    fn pan_input(&mut self, ch: Channel, input: KnobInput) {
        match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) => {}
            KnobInput::Begin => {
                self.end_fader();
                let key = self.studio.gesture("pan");
                self.fader = Some((key, self.studio.pan(ch)));
                self.view.popup = Some(Popup::Pan(ch));
            }
            KnobInput::Drag { dy, fine } => {
                let Some((key, v)) = &mut self.fader else { return };
                *v = pan::dragged(*v, -dy, fine);
                let (key, v) = (key.clone(), *v);
                let r = self.studio.set_pan(&key, ch, v);
                self.report(r);
            }
            // A drag ends with its popover; a click keeps it open for the full-size pan.
            KnobInput::End => {
                self.end_fader();
                self.view.popup = None;
            }
            KnobInput::Lane => self.end_fader(),
            KnobInput::Reset => {
                self.end_fader();
                self.view.popup = None;
                let r = self.studio.action("pan", |s, k| s.set_pan(k, ch, 0.0));
                self.report(r);
            }
            KnobInput::Step { .. } => {}
        }
    }

    /// The pan popover's lying fader: its travel 0 … 1 is the pan from hard left to hard right;
    /// a drag is one undo step, the popover stays open (a click elsewhere closes it).
    fn pan_big(&mut self, ch: Channel, input: KnobInput) {
        match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) | KnobInput::Lane => {}
            KnobInput::Begin => {
                self.end_fader();
                let key = self.studio.gesture("pan");
                self.fader = Some((key, self.studio.pan(ch)));
            }
            KnobInput::Drag { dy, fine } => {
                let Some((key, v)) = &mut self.fader else { return };
                *v = fader::dragged((*v + 1.0) / 2.0, dy, fine) * 2.0 - 1.0;
                let (key, v) = (key.clone(), *v);
                let r = self.studio.set_pan(&key, ch, v);
                self.report(r);
            }
            KnobInput::End => self.end_fader(),
            KnobInput::Reset => {
                self.end_fader();
                let r = self.studio.action("pan", |s, k| s.set_pan(k, ch, 0.0));
                self.report(r);
            }
            KnobInput::Step { dir, fine } => {
                self.end_fader();
                let v = (self.studio.pan(ch) + f32::from(dir) * if fine { 0.002 } else { 0.02 }).clamp(-1.0, 1.0);
                let r = self.studio.action("pan", |s, k| s.set_pan(k, ch, v));
                self.report(r);
            }
        }
    }

    /// Where a tg- pad's puck in `ch`'s insert `slot` sits: its parameters `ids` (across, up) as
    /// they sound at the playhead (a lane wins over the stored value), `defaults` if unset.
    pub(super) fn pad_at(&self, ch: Channel, slot: usize, ids: [&'static str; 2], defaults: (f32, f32)) -> (f32, f32) {
        if let Some((_, (s, i), at)) = &self.pad_drag
            && *s == slot
            && *i == ids
            && self.pad_drag_on.is_none_or(|c| c == ch)
        {
            return *at;
        }
        // A gamepad drives it: the puck follows the sticks.
        if let Some(at) = self.device_at(ch, slot, ids) {
            return at;
        }
        let head = self.player.position();
        // Moved by rows while playing, the puck follows them.
        let moved = |id: &str| {
            let track = self.studio.channel_track(ch)?.0;
            let plugin = self.studio.insert(ch, slot)?.plugin;
            let slot = crate::model::matrix::Slot::Insert { slot: u8::try_from(slot).ok()?, plugin };
            self.moved_target(&crate::model::matrix::Target { track, what: crate::model::matrix::What::Param { slot, param: id.to_string() } })
        };
        // As pad travel (0 … 1) over the parameter's range (most pads' parameters are 0 … 1).
        let v = |id: &str, d: f32| {
            let (lo, hi) = self.pad_range(ch, slot, id);
            moved(id).or_else(|| self.studio.fx_sounding(ch, slot, id, head)).map_or(d, |v| ((v - lo) / (hi - lo).max(1e-9)).clamp(0.0, 1.0))
        };
        (v(ids[0], defaults.0), v(ids[1], defaults.1))
    }

    /// The range a pad's travel covers for parameter `id` of `ch`'s insert `slot`: its own.
    fn pad_range(&self, ch: Channel, slot: usize, id: &str) -> (f32, f32) {
        let info = self.studio.insert(ch, slot).and_then(|i| soundcraft_dsp::plugin_info(&i.plugin)).and_then(|i| i.param(id));
        info.map_or((0.0, 1.0), |p| (p.min, p.max))
    }

    /// Where tg-brick's puck sits: (character, amount).
    pub(super) fn brick_at(&self, ch: Channel, slot: usize) -> (f32, f32) {
        self.pad_at(ch, slot, BRICK_PAD, (0.5, 0.0))
    }

    /// Where one of tg-tune's pucks sits: (speed, strength) or (throat, glitch).
    pub(super) fn tune_at(&self, ch: Channel, slot: usize, which: Which) -> (f32, f32) {
        self.pad_at(ch, slot, which.ids(), (0.5, 0.5))
    }

    /// A tg- pad: a press puts the puck there (or picks it up), a drag moves it, both
    /// parameters in one undo step; a double-click goes back to `reset`. On an automated
    /// parameter the pad writes lane points at the playhead instead (replacing what it passes
    /// while playing), as an automated knob does.
    fn pad_input(&mut self, slot: usize, ids: [&'static str; 2], reset: (f32, f32), input: XyInput) {
        self.pad_input_on(self.tab(), slot, ids, reset, input);
    }

    /// Whether `ch`'s insert `slot` shows open, when it is one that shows open until folded
    /// (main's tg-brick, any tg-basics): open unless the user folded it (kept with the project,
    /// per track and slot). None for any other effect (open when chosen).
    pub(super) fn default_open(&self, ch: Channel, slot: usize) -> Option<bool> {
        let plugin = self.studio.insert(ch, slot)?.plugin;
        let brick = ch == Channel::Main && plugin == soundcraft_dsp::plugins::brick::BRICK_INFO.id;
        if !brick && plugin != soundcraft_dsp::plugins::basics::BASICS_INFO.id {
            return None;
        }
        let key = fold_key(self.studio.channel_track(ch)?, slot);
        Some(!(self.projects.meta.folded.contains(&key) || (brick && self.projects.meta.brick_folded)))
    }

    /// Whether `ch`'s insert `slot` shows open in the inspector.
    pub(super) fn fx_shown_open(&self, ch: Channel, slot: usize) -> bool {
        self.default_open(ch, slot).unwrap_or_else(|| self.view.fx_open.contains(&slot))
    }

    /// Opens or folds `ch`'s inserts: each slot, whether it is to show open.
    pub(super) fn set_fx_open(&mut self, ch: Channel, to: &[(usize, bool)]) {
        let Some(t) = self.studio.channel_track(ch) else { return };
        let mut set = self.projects.meta.folded.clone();
        let mut kept = false;
        for &(slot, open) in to {
            // (Those open until folded are kept with the project: see `default_open`.)
            match (self.default_open(ch, slot).is_some(), open) {
                (true, true) => kept |= set.remove(&fold_key(t, slot)) || self.projects.meta.brick_folded,
                (true, false) => kept |= set.insert(fold_key(t, slot)),
                (false, true) => _ = self.view.fx_open.insert(slot),
                (false, false) => _ = self.view.fx_open.remove(&slot),
            }
        }
        if !kept {
            return;
        }
        self.projects.set_folded(set);
        // The old switch (main's tg-brick) gives way to the set.
        self.projects.set_brick_folded(false);
    }

    /// [`Self::pad_input`] for an effect of channel `ch` (not only the inspected one's).
    pub(super) fn pad_input_on(&mut self, ch: Channel, slot: usize, ids: [&'static str; 2], reset: (f32, f32), input: XyInput) {
        // A gamepad drives it: the mouse moves the sticks' values (see `pad_map`).
        if self.device_pad(ch, slot, ids, reset, input) {
            return;
        }
        let set = |app: &mut Tangents, key: &str, (x, y): (f32, f32)| {
            let mut r = Ok(());
            let playing = app.player.is_playing();
            let at = app.write_at();
            for (id, t) in [(ids[0], x), (ids[1], y)] {
                if r.is_err() {
                    break;
                }
                let (lo, hi) = app.pad_range(ch, slot, id);
                let v = lo + t * (hi - lo);
                r = if app.studio.fx_automated(ch, slot, id) && !app.movement.taking() {
                    let from = if playing { app.pad_written } else { None };
                    app.studio.write_fx_point(key, (ch, slot), id, at, v, from)
                } else {
                    app.studio.set_fx_param(key, ch, slot, id, v)
                };
            }
            app.pad_written = Some(at);
            app.report(r);
        };
        match input {
            // Taken before it gets here (see `movement`).
            XyInput::Context(_) => {}
            XyInput::Begin(at) => {
                self.end_pad();
                // A springing pad's drag is played, not kept: its step is taken back when let go
                // (unless a lane or a take records it).
                let kept = self.movement.taking() || ids.iter().any(|id| self.studio.fx_automated(ch, slot, id));
                self.pad_spring = (self.springs(ch, slot) && !kept).then(|| self.studio.engine.undo_history().len());
                let key = self.studio.gesture("pad");
                let from = self.pad_at(ch, slot, ids, reset);
                self.pad_drag = Some((key.clone(), (slot, ids), at.unwrap_or(from)));
                self.pad_drag_on = Some(ch);
                if let Some(at) = at {
                    set(self, &key, at);
                }
            }
            XyInput::Drag { dx, dy, fine } => {
                let Some((key, _, at)) = &mut self.pad_drag else { return };
                *at = xy::dragged(*at, dx, dy, fine);
                let (key, at) = (key.clone(), *at);
                set(self, &key, at);
            }
            XyInput::End => {
                let key = self.pad_drag.as_ref().map(|d| d.0.clone());
                if let Some(before) = self.pad_spring.take() {
                    // Played: the drag's step taken back (the values where they were, at rest).
                    self.end_pad();
                    if self.studio.engine.undo_history().len() > before {
                        let r = self.studio.undo().map(|_| ());
                        self.report(r);
                        self.drop_redo();
                    }
                    let (x, y) = self.pad_at(ch, slot, ids, reset);
                    if (x - reset.0).abs() > 1e-6 || (y - reset.1).abs() > 1e-6 {
                        let key = self.studio.gesture("pad");
                        set(self, &key, reset);
                        self.studio.end_gesture();
                    }
                    return;
                }
                // Springing back as part of what is recorded (a lane's points, a take).
                if let Some(key) = key.filter(|_| self.springs(ch, slot)) {
                    set(self, &key, reset);
                }
                self.end_pad();
            }
            XyInput::Reset => {
                self.end_pad();
                let key = self.studio.gesture("pad");
                set(self, &key, reset);
                self.studio.end_gesture();
                self.pad_written = None;
            }
        }
    }

    pub(super) fn end_pad(&mut self) {
        if self.pad_drag.take().is_some() {
            self.studio.end_gesture();
        }
        self.pad_written = None;
    }

    /// tg-tune's override: its own key and scale instead of the project's. Turned on, it starts
    /// from the project's key.
    fn tune_key(&mut self, slot: usize, change: TuneKey) {
        let ch = self.tab();
        let r = self.studio.action("tg-tune key", |s, k| match change {
            TuneKey::Override => {
                let on = s.fx_param(ch, slot, "override").unwrap_or(0.0) >= 0.5;
                if !on {
                    let (root, mode) = s.key();
                    s.set_fx_param(k, ch, slot, "key", f32::from(root))?;
                    s.set_fx_param(k, ch, slot, "scale", f32::from(soundcraft_dsp::scales::mask_of(&mode).unwrap_or(0xfff)))?;
                }
                s.set_fx_param(k, ch, slot, "override", if on { 0.0 } else { 1.0 })
            }
            TuneKey::Root(root) => s.set_fx_param(k, ch, slot, "key", f32::from(root % 12)),
            TuneKey::Mode(ref mode) => s.set_fx_param(k, ch, slot, "scale", f32::from(soundcraft_dsp::scales::mask_of(mode).unwrap_or(0xfff))),
        });
        if matches!(self.view.popup, Some(Popup::TuneRoot | Popup::TuneMode)) {
            self.view.popup = None;
        }
        self.report(r);
    }

    /// A drum or effect parameter fader. A click on a pad level's label picks the pad.
    fn param_input(&mut self, target: Target, id: &'static str, input: KnobInput) {
        if let Target::Fx(ch, slot) = target
            && self.device_knob(ch, slot, id, input)
        {
            return;
        }
        let info = match target {
            Target::Drums => self.studio.instrument(self.studio.drums),
            Target::Fx(ch, slot) => self.studio.insert(ch, slot).map(|i| i.plugin),
        }
        .and_then(|p| soundcraft_dsp::plugin_info(&p))
        .and_then(|p| p.param(id));
        let Some(info) = info else { return };
        let current = match target {
            Target::Drums => self.studio.drum_param(id),
            Target::Fx(ch, slot) => self.studio.fx_param(ch, slot, id),
        }
        .unwrap_or(info.default);
        let set = |app: &mut Tangents, key: &str, v: f32| {
            let r = match target {
                Target::Drums => app.studio.set_drum_param(key, id, v),
                Target::Fx(ch, slot) => app.studio.set_fx_param(key, ch, slot, id, v),
            };
            app.report(r);
        };
        match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) => {}
            KnobInput::Begin => {
                let key = self.studio.gesture("param");
                self.fader = Some((key, info.to_normalized(current)));
            }
            KnobInput::Drag { dy, fine } => {
                let Some((key, n)) = &mut self.fader else { return };
                *n = fader::dragged(*n, dy, fine);
                let (key, v) = (key.clone(), info.from_normalized(*n));
                set(self, &key, v);
            }
            KnobInput::End => self.end_fader(),
            KnobInput::Reset | KnobInput::Step { .. } => {
                self.end_fader();
                let v = match input {
                    KnobInput::Step { dir, fine } => info.from_normalized(step_of(info.to_normalized(current), dir, fine)),
                    _ => info.default,
                };
                let key = self.studio.gesture("param");
                set(self, &key, v);
                self.studio.end_gesture();
            }
            KnobInput::Lane => {
                if target == Target::Drums
                    && let Some(row) = crate::model::drums::ROWS.iter().position(|r| id.strip_suffix("_level") == Some(*r))
                {
                    self.view.pad = row;
                }
            }
        }
    }

    fn open_fx_editor(&mut self, slot: usize) -> Result<(), String> {
        let t = self.studio.channel_track(self.tab()).ok_or("no such channel")?;
        // The player makes the plugin's instance when it gets the session.
        self.player.update_session(self.studio.engine.session_arc());
        if !self.player.has_editor(t, slot) {
            return Err("this effect has no window of its own".into());
        }
        self.player.open_editor(t, slot).map_err(|e| format!("editor: {e}"))
    }

    /// Removes `ch`'s track as its own header would: a drum or audio track through the header's
    /// message, an instrument (which has no header of its own) with its canvas shapes. The
    /// default drum track and the last instrument stay.
    fn remove_track(&mut self, ch: Channel) {
        match ch {
            Channel::Inst(i) => self.remove_instrument(i),
            Channel::DrumTrack(t) => {
                let _ = self.update(Message::OnDrums(t, Box::new(Message::RemoveDrumTrack)));
            }
            Channel::Audio(t) => {
                let _ = self.update(Message::Audio(super::audio::AudioMsg::Remove(t)));
            }
            Channel::Roll(t) => self.roll_msg(t, super::roll_tracks::RollMsg::Remove),
            Channel::Drums | Channel::Main | Channel::Aux(_) => {}
        }
    }

    /// Whether the inspector offers to delete `ch`'s track (the default drums, the last
    /// instrument, main and the auxes stay).
    pub(super) fn removable(&self, ch: Channel) -> bool {
        match ch {
            Channel::Inst(_) => self.studio.instruments().len() > 1,
            Channel::DrumTrack(_) | Channel::Audio(_) | Channel::Roll(_) => true,
            Channel::Drums | Channel::Main | Channel::Aux(_) => false,
        }
    }

    /// Which instruments are not heard (muted, or not soloed while something is).
    pub(super) fn quiet(&self) -> Vec<bool> {
        let insts = self.studio.instruments();
        let mutes: Vec<bool> = insts.iter().map(|i| self.studio.muted(i.track)).collect();
        let solos: Vec<bool> = insts.iter().map(|i| self.studio.soloed(i.track)).collect();
        crate::model::mix::quiet(&mutes, &solos, self.studio.solo_outside_instruments())
    }

    /// Scrolls the canvas so instrument `i`'s shapes show (nothing if they do, or it has none).
    pub(super) fn show_instrument(&mut self, i: usize) {
        if self.view.editor != Editor::Canvas {
            return;
        }
        let range = self
            .canvas
            .shapes
            .iter()
            .filter(|s| s.inst == i)
            .filter_map(crate::model::shapes::Shape::bounds)
            .fold(None, |acc: Option<(f64, f64)>, (_, _, lo, hi)| Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi)))));
        let Some((lo, hi)) = range else { return };
        if let Some(y) = self.canvas_view().showing(lo - 1.0, hi + 1.0, self.view.roll_size.height) {
            self.view.canvas_scroll_y = y;
        }
    }
}

impl From<MixMsg> for Message {
    fn from(m: MixMsg) -> Message {
        Message::Mix(m)
    }
}

/// The key of a track's insert in the folded set (see `Tangents::default_open`).
pub fn fold_key(t: TrackId, slot: usize) -> String {
    format!("{}:{slot}", t.0)
}

#[cfg(test)]
mod tests {
    use super::MixMsg;
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::mix::Channel;
    use crate::ui::knob::KnobInput;

    #[test]
    fn ctrl_tab_steps_through_the_inspectors_in_the_tabs_order_round() {
        let mut a = app();
        let _ = a.update(Message::AddAudio);
        let _ = a.update(Message::AddRollTrack);
        let order = a.tab_order();
        assert_eq!(order.first(), Some(&Channel::Inst(0)));
        assert_eq!(order.last(), Some(&Channel::Main));
        assert!(order.iter().any(|c| matches!(c, Channel::Audio(_))) && order.iter().any(|c| matches!(c, Channel::Roll(_))));
        assert!(order.iter().any(|c| matches!(c, Channel::Drums | Channel::DrumTrack(_))));
        let _ = a.update(Message::Mix(MixMsg::Tab(order[0])));
        // Forward through every channel, the hotspots, and round to the first.
        for want in order.iter().skip(1) {
            let _ = a.update(Message::Mix(MixMsg::CycleTab(true)));
            assert_eq!(a.tab(), *want);
        }
        let _ = a.update(Message::Mix(MixMsg::CycleTab(true)));
        assert!(a.view.hotspots);
        let _ = a.update(Message::Mix(MixMsg::CycleTab(true)));
        assert!(!a.view.hotspots && a.tab() == order[0]);
        // Back from the first: the hotspots, main, then the one before it.
        let _ = a.update(Message::Mix(MixMsg::CycleTab(false)));
        assert!(a.view.hotspots);
        let _ = a.update(Message::Mix(MixMsg::CycleTab(false)));
        assert_eq!(a.tab(), Channel::Main);
        let _ = a.update(Message::Mix(MixMsg::CycleTab(false)));
        assert_eq!(a.tab(), order[order.len() - 2]);
        // An aux sits where main does: on to the first, back to the one before main.
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Aux(0))));
        let _ = a.update(Message::Mix(MixMsg::CycleTab(true)));
        assert!(a.view.hotspots, "after main: the hotspots");
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Aux(1))));
        let _ = a.update(Message::Mix(MixMsg::CycleTab(false)));
        assert_eq!(a.tab(), order[order.len() - 2]);
    }

    fn drag(a: &mut crate::app::Tangents, m: impl Fn(KnobInput) -> MixMsg, dys: &[f32]) {
        let _ = a.update(Message::Mix(m(KnobInput::Begin)));
        for dy in dys {
            let _ = a.update(Message::Mix(m(KnobInput::Drag { dy: *dy, fine: false })));
        }
        let _ = a.update(Message::Mix(m(KnobInput::End)));
    }

    #[test]
    fn a_fader_drag_is_one_undo_step_and_double_click_resets() {
        let mut a = app();
        let ch = Channel::Inst(0);
        drag(&mut a, |i| MixMsg::Volume(ch, i), &[10.0, 10.0, 6.0]);
        let db = a.studio.volume(ch);
        assert!(db < -5.0 && db > -15.0, "{db}");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.volume(ch), 0.0);
        assert!(!a.studio.engine.can_undo(), "one step");
        drag(&mut a, |i| MixMsg::Volume(Channel::Main, i), &[-20.0]);
        assert!(a.studio.volume(Channel::Main) > 0.0 && a.studio.main_track().is_some());
        let _ = a.update(Message::Mix(MixMsg::Volume(Channel::Main, KnobInput::Reset)));
        assert_eq!(a.studio.volume(Channel::Main), 0.0);
    }

    #[test]
    fn the_small_pan_opens_the_big_one_on_a_click_and_drags_in_one_step() {
        let mut a = app();
        let ch = Channel::Drums;
        let _ = a.update(Message::Mix(MixMsg::Pan(ch, KnobInput::Begin)));
        let _ = a.update(Message::Mix(MixMsg::Pan(ch, KnobInput::Lane)));
        assert_eq!(a.view.popup, Some(crate::state::Popup::Pan(ch)), "a click: the full-size pan");
        assert!(!a.studio.engine.can_undo(), "a click changes nothing");
        // The full-size pan, a lying fader: dragged right by 0.3 in three moves, let go.
        let big = |a: &mut crate::app::Tangents, i: KnobInput| {
            let m = crate::app::bind::popover_pan(a, ch, i);
            let _ = a.update(m);
        };
        big(&mut a, KnobInput::Begin);
        for _ in 0..3 {
            big(&mut a, KnobInput::Drag { dy: -0.05 * crate::ui::fader::DRAG_RANGE_PX, fine: false });
        }
        big(&mut a, KnobInput::End);
        assert!((a.studio.pan(ch) - 0.3).abs() < 1e-4, "{}", a.studio.pan(ch));
        assert_eq!(a.view.popup, Some(crate::state::Popup::Pan(ch)), "its popover stays open");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.pan(ch), 0.0, "one step");
        drag(&mut a, |i| MixMsg::Pan(ch, i), &[-12.0]);
        assert!(a.studio.pan(ch) > 0.1 && a.view.popup.is_none(), "dragged right; the popover goes with the drag");
    }

    #[test]
    fn tabs_follow_instruments_and_mute_solo_dim_them() {
        let mut a = app();
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::AddInstrument);
        assert_eq!(a.view.tab, Channel::Inst(2));
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Drums)));
        assert_eq!((a.view.tab, a.studio.active), (Channel::Drums, 2), "the drums' tab keeps the active instrument");
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(1))));
        assert_eq!((a.view.tab, a.studio.active), (Channel::Inst(1), 1));
        assert_eq!(a.projects.meta.tab, "inst");
        assert_eq!(a.quiet(), vec![false; 3]);
        let _ = a.update(Message::Mix(MixMsg::Mute(Channel::Inst(0))));
        assert_eq!(a.quiet(), vec![true, false, false]);
        let _ = a.update(Message::Mix(MixMsg::Solo(Channel::Inst(2))));
        assert_eq!(a.quiet(), vec![true, true, false]);
        let _ = a.update(Message::Mix(MixMsg::Solo(Channel::Drums)));
        assert_eq!(a.quiet(), vec![true, true, false], "two solos: the soloed instrument still sounds");
        let _ = a.update(Message::Mix(MixMsg::Solo(Channel::Inst(2))));
        assert_eq!(a.quiet(), vec![true, true, true], "only the drums soloed");
    }

    #[test]
    fn the_xy_pad_sets_both_sends_in_one_step_and_a_double_click_clears_them() {
        use crate::ui::xy::XyInput;
        let mut a = app();
        let ch = Channel::Inst(0);
        let send = |a: &crate::app::Tangents| (a.studio.send(ch, 0), a.studio.send(ch, 1));
        let _ = a.update(Message::Mix(MixMsg::Sends(ch, XyInput::Begin(Some((0.5, 0.25))))));
        let _ = a.update(Message::Mix(MixMsg::Sends(ch, XyInput::Drag { dx: 0.25, dy: -0.25, fine: false })));
        let _ = a.update(Message::Mix(MixMsg::Sends(ch, XyInput::End)));
        assert_eq!(send(&a), (-12.0, -24.0), "across: aux 1; up: aux 2");
        assert_eq!(a.sends_at(ch), (0.75, 0.5));
        let _ = a.update(Message::Undo);
        assert_eq!(send(&a), (-144.0, -144.0));
        assert!(!a.studio.engine.can_undo() && a.studio.aux_track(0).is_none(), "one step, the auxes' making with it");
        let _ = a.update(Message::Mix(MixMsg::Sends(ch, XyInput::Begin(Some((1.0, 1.0))))));
        let _ = a.update(Message::Mix(MixMsg::Sends(ch, XyInput::End)));
        let _ = a.update(Message::Mix(MixMsg::Sends(ch, XyInput::Reset)));
        assert_eq!(send(&a), (-144.0, -144.0));
        let _ = a.update(Message::Mix(MixMsg::SetAux(0, "plate_reverb".into())));
        assert_eq!(a.studio.aux_effect(0).as_deref(), Some("plate_reverb"));
        let _ = a.update(Message::Mix(MixMsg::ClearAux(0)));
        assert!(a.studio.aux_effect(0).is_none());
    }

    #[test]
    fn every_kind_of_track_keeps_what_its_head_pad_sets_and_reopens_with_it() {
        use crate::app::projects::Projects;
        use crate::model::project::Store;
        use crate::model::mix::send_db;
        use crate::ui::xy::XyInput;
        for kind in ["inst", "roll", "drums", "audio"] {
            let root = crate::tempdir::TempDir::new("tangents-head-sends");
            let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
            let mut a = crate::app::Tangents::with(studio, projects);
            let ch = match kind {
                "inst" => Channel::Inst(0),
                "roll" => {
                    let _ = a.update(Message::AddRollTrack);
                    a.studio.roll_channels()[0]
                }
                "drums" => {
                    let _ = a.update(Message::AddDrumTrack);
                    a.studio.drum_channels()[0]
                }
                _ => {
                    let _ = a.update(Message::AddAudio);
                    a.studio.audio_channels()[0]
                }
            };
            let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
            let pad = |a: &mut crate::app::Tangents, i| {
                let m = crate::app::bind::sends_pad(a, ch, i);
                let _ = a.update(m);
            };
            pad(&mut a, XyInput::Begin(Some((0.5, 0.25))));
            pad(&mut a, XyInput::Drag { dx: 0.25, dy: -0.25, fine: false });
            pad(&mut a, XyInput::End);
            let want = (send_db(0.75), send_db(0.5));
            let got = |a: &crate::app::Tangents| (a.studio.send(ch, 0), a.studio.send(ch, 1));
            assert_eq!(got(&a), want, "{kind}: the drop point's sends");
            assert!(want.0 > -144.0 && want.1 > -144.0, "{kind}: not off");
            assert_eq!(a.sends_at(ch), (0.75, 0.5), "{kind}: the puck stays");
            a.projects.save(&mut a.studio).unwrap();
            let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
            let b = crate::app::Tangents::with(again, p2);
            let ch2 = match kind {
                "inst" => Channel::Inst(0),
                "roll" => b.studio.roll_channels()[0],
                "drums" => b.studio.drum_channels()[0],
                _ => b.studio.audio_channels()[0],
            };
            assert_eq!((b.studio.send(ch2, 0), b.studio.send(ch2, 1)), want, "{kind}: reopened");
            let _ = a.update(Message::Undo);
            assert_eq!(got(&a), (-144.0, -144.0), "{kind}: one undo step takes both back");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn drum_pads_and_effects_take_their_parameters() {
        let mut a = app();
        let id = crate::model::drums::ROWS[1];
        let level: &'static str =
            soundcraft_dsp::plugin_info("drum_sampler").unwrap().params.iter().find(|p| p.id == format!("{id}_level")).unwrap().id;
        let _ = a.update(Message::Mix(MixMsg::Param(super::Target::Drums, level, KnobInput::Lane)));
        assert_eq!(a.view.pad, 1, "the label picks the pad");
        drag(&mut a, |i| MixMsg::Param(super::Target::Drums, level, i), &[30.0]);
        assert!(a.studio.drum_param(level).unwrap() < -1.0);
        let fx = crate::mixer::builtin_effects()[0].id.clone();
        let _ = a.update(Message::Mix(MixMsg::AddFx(fx)));
        assert_eq!((a.studio.effects(a.tab()).len(), &a.view.fx_open), (1, &[0].into()));
        let _ = a.update(Message::Mix(MixMsg::Bypass(0)));
        assert!(a.studio.effects(a.tab())[0].bypass);
        let _ = a.update(Message::Mix(MixMsg::RemoveFx(0)));
        assert!(a.studio.effects(a.tab()).is_empty() && a.view.fx_open.is_empty());
    }

    #[test]
    fn play_stop_is_not_an_undo_step_reaches_the_player_and_reopens() {
        use crate::app::projects::Projects;
        use crate::model::project::Store;
        use soundcraft_mix::Phase;
        let root = crate::tempdir::TempDir::new("tangents-stops");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = crate::app::Tangents::with(studio, projects);
        let drums = a.studio.drums;
        let _ = a.update(Message::Mix(MixMsg::PlayStop(Channel::Drums)));
        assert!(a.studio.stopped(drums) && !a.studio.engine.can_undo(), "stopped, not an undo step");
        let handed = a.player.handed_over().stops.unwrap();
        assert_eq!(handed.phase(drums), Phase::Stopped, "the player has it");
        assert_eq!(a.projects.meta.stopped, vec![drums.0]);
        // Stopped transport: a press plays it at the next start (no arming).
        let _ = a.update(Message::Mix(MixMsg::PlayStop(Channel::Drums)));
        assert!(!a.studio.stopped(drums) && !a.studio.armed(drums) && handed.phase(drums) == Phase::Playing);
        let _ = a.update(Message::Mix(MixMsg::PlayStop(Channel::Drums)));
        let _ = a.update(Message::Mix(MixMsg::PlayStop(Channel::Main)));
        // Saved in the tangents file: it opens stopped, and the player of a reopened app has it.
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        assert_eq!(p2.meta.stopped, vec![drums.0]);
        let b = crate::app::Tangents::with(again, p2);
        assert!(b.studio.stopped(drums) && b.player.handed_over().stops.unwrap().phase(drums) == Phase::Stopped);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_bounce_leaves_stopped_tracks_out_soloed_or_not() {
        let dir = crate::tempdir::TempDir::new("tangents-stop-bounce");
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = app();
        let drums = a.studio.drums;
        let peak = |a: &mut crate::app::Tangents, n: &str| a.studio.bounce(&dir.join(n)).unwrap();
        assert!(peak(&mut a, "a.wav") > -30.0, "the kick sounds");
        let _ = a.update(Message::Mix(MixMsg::PlayStop(Channel::Drums)));
        assert!(peak(&mut a, "b.wav") < -100.0, "stopped: silent");
        let _ = a.update(Message::Mix(MixMsg::Solo(Channel::Drums)));
        assert!(peak(&mut a, "c.wav") < -100.0, "soloed and stopped: still silent");
        assert!(a.studio.soloed(drums) && !a.studio.muted(drums), "the session itself is not muted");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn deleting_from_the_inspector_is_deleting_from_the_header_and_undo_brings_it_back() {
        use crate::app::audio::AudioMsg;
        let tracks = |a: &crate::app::Tangents| a.studio.engine.session().tracks.iter().map(|t| t.id).collect::<Vec<_>>();
        // An audio track and an added drum track: the inspector sends the header's own message.
        for kind in ["audio", "drums"] {
            let mut by_header = app();
            let mut by_inspector = app();
            for a in [&mut by_header, &mut by_inspector] {
                let _ = a.update(if kind == "audio" { Message::AddAudio } else { Message::AddDrumTrack });
            }
            let ch = if kind == "audio" { by_inspector.studio.audio_channels()[0] } else { by_inspector.studio.drum_channels()[0] };
            let t = by_inspector.studio.channel_track(ch).unwrap();
            let before = tracks(&by_inspector);
            assert!(by_inspector.removable(ch));
            let _ = by_header.update(match ch {
                Channel::Audio(t) => Message::Audio(AudioMsg::Remove(t)),
                _ => Message::OnDrums(t.0, Box::new(Message::RemoveDrumTrack)),
            });
            let _ = by_inspector.update(Message::Mix(MixMsg::Tab(ch)));
            let _ = by_inspector.update(Message::Mix(MixMsg::RemoveTrack(ch)));
            assert_eq!(tracks(&by_inspector), tracks(&by_header), "{kind}: the same");
            assert!(!tracks(&by_inspector).contains(&t));
            let _ = by_inspector.update(Message::Undo);
            assert_eq!(tracks(&by_inspector), before, "{kind}: one undo step brings it back");
        }
        // The default drums and the last instrument stay; main has no delete.
        let mut a = app();
        assert!(!a.removable(Channel::Drums) && !a.removable(Channel::Inst(0)) && !a.removable(Channel::Main));
        // An instrument goes with its shapes; the later one's shapes move down with it.
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::AddInstrument);
        let insts: Vec<_> = a.studio.instruments().iter().map(|i| i.track).collect();
        let pt = |t, d| crate::model::shapes::Anchor::corner(crate::model::shapes::Pt { t, d });
        let shape = |inst| crate::model::shapes::Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst,
            anchors: vec![pt(0.0, 0.0), pt(2.0, 3.0)],
            ..Default::default()
        };
        a.edit_shapes("test", vec![shape(0), shape(1), shape(2)]);
        let shapes = a.canvas.shapes.clone();
        let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(1))));
        let _ = a.update(Message::Mix(MixMsg::RemoveTrack(Channel::Inst(1))));
        assert_eq!(a.studio.instruments().iter().map(|i| i.track).collect::<Vec<_>>(), vec![insts[0], insts[2]]);
        assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 1], "its shape gone, the third's moved down");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.instruments().iter().map(|i| i.track).collect::<Vec<_>>(), insts);
        assert_eq!(a.canvas.shapes, shapes, "one undo step: the track and its shapes");
        // The first instrument too (it carries the canvas' mark).
        let _ = a.update(Message::Mix(MixMsg::RemoveTrack(Channel::Inst(0))));
        assert_eq!(a.canvas.shapes.iter().map(|s| s.inst).collect::<Vec<_>>(), vec![0, 1]);
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes, shapes);
    }
}
