//! Drum variance in the app (the music is `soundcraft_mix`'s `variance`, decided step by step on
//! the audio thread): the inspector's "variance" section, the player's table, what the drum grid
//! shows, the variance lanes and what a bounce plays.
//!
//! **The section** sits under the overrides, above "code pattern", folded by default; its header
//! shows a dot while variance is on. Open: an LED to turn it on, "lane" to draw the intensity
//! in the automation lane, "new" for another variation at the same settings (a new seed), and
//! the pad: up intensity ("plain" to "busy"), across predictability ("ruled" to "random").
//! Turning it on or off, "new" and a pad gesture are one undo step each; the settings (on, where
//! the puck rests, the seed) are the track's, in the tangents file.
//!
//! **Realtime.** After every message ([`Tangents::feed_variance`]) each drum track with variance
//! gets its kit (rows, grid, seed) and the puck where it is now written into the player's table.
//! The audio thread reads the puck at each step it schedules, so a drag is heard from the next
//! step not yet scheduled.
//!
//! **Lanes.** Intensity and predictability can be automated: the lane's parameter list offers a
//! drum track's `variance · intensity` and `variance · predictability` beside the synth's
//! parameters. Where a lane has points it decides that control at every step (the puck follows
//! it); grabbing the pad then writes points at the playhead, as an automated knob does (one undo
//! step), instead of moving the resting puck.
//!
//! **The grid** shows the variation of the pass heard (the first while stopped), each step at
//! its controls now (the lanes' values there, else the puck), from the same function the audio
//! thread runs: it changes as the puck moves, and lights what plays.
//!
//! **A bounce or an export** plays the same per-step variation with the lanes and the resting
//! puck (`soundcraft_engine::Engine::variance`): the same every time. A puck moved by hand while
//! playing, without a lane, is not in it.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::drums::ROWS;
use crate::model::settings::{self, VARIANCE_DEFAULT, VarianceSetting};
use crate::studio::VARIANCE_LANE;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::xy::{self, XyInput};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_dsp::{ParamInfo, Taper, Unit};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::Variance;
use soundcraft_mix::variance_engine::{Bar, Controls, Kit, SrcHit, step};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The lane names of a drum track's variance parameters.
pub const INTENSITY_LANE: &str = "variance:intensity";
pub const PREDICT_LANE: &str = "variance:predict";

/// The variance parameters as the lane shows them.
pub static LANE_PARAMS: [ParamInfo; 2] = [
    ParamInfo {
        id: INTENSITY_LANE,
        name: "intensity",
        min: 0.0,
        max: 1.0,
        default: VARIANCE_DEFAULT.1,
        unit: Unit::None,
        taper: Taper::Linear,
        choices: &[],
    },
    ParamInfo {
        id: PREDICT_LANE,
        name: "predictability",
        min: 0.0,
        max: 1.0,
        default: VARIANCE_DEFAULT.0,
        unit: Unit::None,
        taper: Taper::Linear,
        choices: &[],
    },
];

/// A hit of a variation as the grid shows it: row, start in the arrangement, length, and
/// whether it is a written hit kept (else one the variation added or changed).
pub type Mark = (usize, i64, i64, bool);

/// The pad held.
pub struct PadDrag {
    pub track: TrackId,
    /// The puck: (predictability, intensity).
    pub at: (f32, f32),
    /// Writing lane points: the gesture, and the last point written (samples).
    writing: Option<(String, Option<i64>)>,
}

#[derive(Default)]
pub struct VarianceState {
    /// The player's table.
    pub table: Arc<Variance>,
    /// The tracks with a slot in it.
    held: Vec<TrackId>,
    /// From which kits and resting controls the bounce's table was made.
    bounce: Option<u64>,
    /// What each drum grid with variance on shows.
    pub shown: HashMap<TrackId, Vec<Mark>>,
    pub drag: Option<PadDrag>,
}

#[derive(Debug, Clone)]
pub enum VarianceMsg {
    Fold,
    On(u64),
    New(u64),
    Pad(u64, XyInput),
}

impl VarianceState {
    /// Another project is open: its studio has no bounce table yet, so the next feed makes it,
    /// even from the same kits and controls (a version of the project left).
    pub(super) fn forget_bounce(&mut self) {
        self.bounce = None;
    }
}

/// A fresh seed.
fn new_seed() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    t.rotate_left(29) ^ 0x7661_7269_616e_6365
}

impl Tangents {
    /// Drum track `t`'s variance setting.
    pub(super) fn variance_of(&self, t: TrackId) -> Option<VarianceSetting> {
        settings::of(&self.projects.meta.tracks, t.0).variance
    }

    /// Where `t`'s puck is, (predictability, intensity): held, else each control where its lane
    /// is at the playhead, else where it rests.
    pub(super) fn variance_at(&self, t: TrackId) -> (f32, f32) {
        if let Some(d) = self.variance.drag.as_ref().filter(|d| d.track == t) {
            return d.at;
        }
        let v = self.variance_of(t).unwrap_or_default();
        let pos = self.player.position();
        let lane = |id: &str, rest: f32| self.studio.sounding(t, id, pos).unwrap_or(rest);
        (lane(PREDICT_LANE, v.predict), lane(INTENSITY_LANE, v.intensity))
    }

    /// The live controls of `t`: the puck held, else where it rests (lanes are read where they
    /// play).
    fn live_controls(&self, t: TrackId, v: &VarianceSetting) -> Controls {
        match self.variance.drag.as_ref().filter(|d| d.track == t) {
            Some(d) => Controls { predict: d.at.0, intensity: d.at.1 },
            None => v.controls(),
        }
    }

    /// Drum track `t`'s kit with seed `seed`.
    fn kit_of(&self, t: TrackId, seed: u64) -> Kit {
        let bar_ticks = self.studio.ticks_per_bar().max(1);
        let map = self.studio.drum_map_of(t);
        let mutes = self.studio.row_mutes_of(t);
        let usable = (0..ROWS.len()).filter(|r| map.sounds(*r) && !mutes.get(*r).copied().unwrap_or(false)).fold(0u16, |acc, r| acc | (1 << r));
        Kit {
            bar_ticks,
            bars: self.studio.bars().max(1),
            steps: self.grid_of(t).steps_in(bar_ticks).n,
            beats: (bar_ticks / self.studio.ticks_per_beat().max(1)).max(1),
            notes: std::array::from_fn(|r| map.note(r)),
            usable,
            seed,
        }
    }

    /// The bar the player plays now (stopped: will play first), counted as the audio thread
    /// counts bars: on the free clock from where playback started.
    fn variance_bar_now(&self, bar_ticks: i64, bars: i64) -> i64 {
        let pos = self.player.position();
        let j = (self.studio.ticks_at(pos).max(0) / bar_ticks.max(1)).min(bars - 1);
        if !self.player.is_playing() {
            return j;
        }
        let (_, end) = self.studio.loop_range();
        crate::model::audio::pass_of(self.player.free_position(), pos, end) * bars + j
    }

    /// The bar track `t`'s phrase counts from: where it came in on the bar (or comes in, armed),
    /// else where playback started.
    fn variance_origin(&self, t: TrackId, bar_ticks: i64, bars: i64) -> i64 {
        match self.studio.stops.phase(t) {
            soundcraft_mix::Phase::Landed { origin, ahead } => {
                let (_, end) = self.studio.loop_range();
                let at = origin - ahead;
                let j = (self.studio.ticks_at(at).max(0) / bar_ticks.max(1)).min(bars - 1);
                crate::model::audio::pass_of(origin, at, end) * bars + j
            }
            soundcraft_mix::Phase::Armed if self.player.is_playing() => self.variance_bar_now(bar_ticks, bars) + 1,
            _ => 0,
        }
    }

    /// Drum track `t`'s written hits in pass `pass` (kit `kit`): bar `j`'s in `out[j]`, ticks
    /// from the bar's start, sorted as the audio thread sorts them.
    fn written_bars(&self, t: TrackId, kit: &Kit, pass: i64) -> Vec<Vec<SrcHit>> {
        let bars = usize::try_from(kit.bars).unwrap_or(1);
        let mut out = vec![Vec::new(); bars];
        let mut put = |start: i64, pitch: u8, length: i64, velocity: u8, var: u8| {
            let j = start.div_euclid(kit.bar_ticks);
            if let Some(bar) = usize::try_from(j).ok().and_then(|j| out.get_mut(j)) {
                bar.push(SrcHit {
                    tick: start - j * kit.bar_ticks,
                    row: kit.row_of(pitch),
                    pitch,
                    length: length.max(1),
                    velocity: velocity.max(1),
                    var,
                });
            }
        };
        let map = self.studio.drum_map_of(t);
        for (row, start, length, velocity, var) in self.studio.drum_hits_full(t) {
            put(start, map.note(row), length, velocity, var);
        }
        if let Some((gens, n)) = self.pattern.generated.get(&t).filter(|(g, _)| !g.is_empty()) {
            let k = pass.rem_euclid(i64::from((*n).max(1)));
            for g in super::pattern::of_pass(gens, k, kit.bar_ticks * kit.bars).iter() {
                put(g.start, g.pitch, g.length, g.velocity, g.var);
            }
        }
        for bar in &mut out {
            bar.sort_unstable();
        }
        out
    }

    /// Drum track `t`'s variation in pass `pass` as the grid shows it, each step at its
    /// controls (the lanes', else `live`).
    fn marks(&self, t: TrackId, kit: &Kit, live: Controls, pass: i64) -> Vec<Mark> {
        let Some(tr) = self.studio.engine.session().track(t) else { return Vec::new() };
        let a0 = self.variance_origin(t, kit.bar_ticks, kit.bars);
        let mut out = Vec::new();
        for (j, src) in (0i64..).zip(self.written_bars(t, kit, pass)) {
            let abs = pass * kit.bars + j;
            let b = Bar { kit, src: &src, abs, phrase: abs - a0 };
            let first = j * kit.bar_ticks;
            for k in 0..kit.steps.max(1) {
                let c = soundcraft_mix::variance_controls_at(tr, self.studio.samples_at(first + kit.at(k)), live);
                step(&b, k, c, &mut |o| {
                    if usize::from(o.row) < ROWS.len() {
                        out.push((usize::from(o.row), first + o.tick, o.length, o.kept));
                    }
                });
            }
        }
        out
    }

    /// Keeps the player's table, what the grids show and what a bounce plays (see the module
    /// text).
    pub(super) fn feed_variance(&mut self) {
        let table = Arc::clone(&self.variance.table);
        let pass = self.ear().map_or(0, |e| e.pass);
        let mut held = Vec::new();
        let mut shown = HashMap::new();
        let mut resting = Vec::new();
        for d in self.studio.drum_tracks() {
            let t = d.track;
            let Some(v) = self.variance_of(t) else { continue };
            let kit = self.kit_of(t, v.seed);
            if !table.set(t, Some(&kit)) {
                self.status = Some(("variance: too many drum tracks with variance".into(), std::time::Instant::now()));
                continue;
            }
            let live = self.live_controls(t, &v);
            table.set_controls(t, live);
            table.set_on(t, v.on);
            held.push(t);
            if v.on {
                shown.insert(t, self.marks(t, &kit, live, pass));
                resting.push((t, kit, v.controls()));
            }
        }
        for t in std::mem::replace(&mut self.variance.held, held) {
            if !self.variance.held.contains(&t) {
                table.set(t, None);
            }
        }
        self.variance.shown = shown;
        // A bounce: the same kits, the puck at rest.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (t, kit, c) in &resting {
            (t.0, kit, c.intensity.to_bits(), c.predict.to_bits()).hash(&mut h);
        }
        let key = h.finish();
        if self.variance.bounce != Some(key) {
            self.variance.bounce = Some(key);
            self.studio.engine.variance = (!resting.is_empty()).then(|| {
                let v = Variance::default();
                for (t, kit, c) in &resting {
                    v.set(*t, Some(kit));
                    v.set_controls(*t, *c);
                    v.set_on(*t, true);
                }
                Arc::new(v)
            });
        }
    }

    /// Drum track `t`'s variation marks in the pass shown, while its variance is on.
    pub(super) fn variation_marks(&self, t: TrackId) -> Option<&[Mark]> {
        self.variance.shown.get(&t).map(Vec::as_slice)
    }

    /// Shows drum track `t`'s variance parameter `id` in the lane.
    pub(super) fn show_variance_lane(&mut self, t: TrackId, id: &str) {
        // Also a "midi out" device's parameter, by its address (see `device`).
        if !id.starts_with(VARIANCE_LANE) && soundcraft_mix::device_out::DeviceAddr::parse(id).is_none() {
            return;
        }
        if self.studio.lane_track != Some(t) || self.view.lane_param != id {
            self.studio.lane_track = Some(t);
            self.view.lane_param = id.to_string();
            self.view.lane_selection.clear();
        }
        self.view.lane_open = true;
        self.view.popup = None;
        self.refresh_lane();
    }

    pub(super) fn variance_msg(&mut self, m: VarianceMsg) {
        match m {
            VarianceMsg::Fold => self.view.variance_open = !self.view.variance_open,
            VarianceMsg::On(id) => {
                let t = TrackId(id);
                let next = match self.variance_of(t) {
                    Some(v) => VarianceSetting { on: !v.on, ..v },
                    None => VarianceSetting { on: true, seed: new_seed(), ..VarianceSetting::default() },
                };
                self.put_variance(t, next);
            }
            VarianceMsg::New(id) => {
                let t = TrackId(id);
                let v = self.variance_of(t).unwrap_or_default();
                self.put_variance(t, VarianceSetting { seed: new_seed(), ..v });
            }
            VarianceMsg::Pad(id, input) => self.variance_pad(TrackId(id), input),
        }
    }

    /// Gives track `t` variance setting `v`: one undo step.
    fn put_variance(&mut self, t: TrackId, v: VarianceSetting) {
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        if s.variance == Some(v) {
            return;
        }
        s.variance = Some(v);
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let shapes = self.canvas.shapes.clone();
        self.edit_shapes("variance", shapes);
    }

    /// Which of `t`'s variance controls have a lane: (predictability, intensity).
    fn variance_lanes(&self, t: TrackId) -> (bool, bool) {
        // During a take the pad sets the values (the take records them), lanes or not.
        if self.movement.taking() {
            return (false, false);
        }
        let auto = self.studio.automated(t);
        (auto.iter().any(|a| a == PREDICT_LANE), auto.iter().any(|a| a == INTENSITY_LANE))
    }

    /// Writes a pad gesture's lane points at the playhead (see the module text).
    fn write_variance_lanes(&mut self, t: TrackId, (x, y): (f32, f32)) {
        let (px, py) = self.variance_lanes(t);
        let Some((key, last)) = self.variance.drag.as_ref().and_then(|d| d.writing.clone()) else { return };
        let at = self.write_at();
        let from = if self.player.is_playing() { last } else { None };
        for (lane, id, v) in [(px, PREDICT_LANE, x), (py, INTENSITY_LANE, y)] {
            if lane {
                let r = self.studio.write_point_of(&key, t, id, at, v, from).map(drop);
                self.report(r);
            }
        }
        if let Some((_, last)) = self.variance.drag.as_mut().and_then(|d| d.writing.as_mut()) {
            *last = Some(at);
        }
    }

    /// The pad: the puck moves (heard from the next step) while held; letting go keeps it as
    /// one undo step. Where a lane drives a control, the gesture writes its points instead. A
    /// double-click puts the puck back at the default.
    fn variance_pad(&mut self, t: TrackId, input: XyInput) {
        let v = self.variance_of(t).unwrap_or(VarianceSetting { seed: new_seed(), ..VarianceSetting::default() });
        let (px, py) = self.variance_lanes(t);
        match input {
            // Taken before it gets here (see `movement`).
            XyInput::Context(_) => {}
            XyInput::Begin(at) => {
                let at = at.unwrap_or_else(|| self.variance_at(t));
                let writing = (px || py).then(|| (self.studio.gesture("variance-write"), None));
                if writing.is_some() {
                    self.show_variance_lane(t, if py { INTENSITY_LANE } else { PREDICT_LANE });
                }
                self.variance.drag = Some(PadDrag { track: t, at, writing });
                self.write_variance_lanes(t, at);
            }
            XyInput::Drag { dx, dy, fine } => {
                let Some(d) = self.variance.drag.as_mut().filter(|d| d.track == t) else { return };
                d.at = xy::dragged(d.at, dx, dy, fine);
                let at = d.at;
                self.write_variance_lanes(t, at);
            }
            XyInput::End => {
                let Some(d) = self.variance.drag.take().filter(|d| d.track == t) else { return };
                let (x, y) = d.at;
                // The controls no lane drives rest where the puck was let go.
                let rest = VarianceSetting { predict: if px { v.predict } else { x }, intensity: if py { v.intensity } else { y }, ..v };
                match d.writing {
                    Some((key, _)) => {
                        if self.variance_of(t) != Some(rest) {
                            let mut all = self.projects.meta.tracks.clone();
                            let mut s = settings::of(&all, t.0);
                            s.variance = Some(rest);
                            settings::put(&mut all, t.0, s);
                            self.projects.set_tracks(all);
                            let mark = self.new_mark();
                            let r = self.mark_settings(&key, mark);
                            self.report(r);
                        }
                        self.studio.end_gesture();
                    }
                    None => self.put_variance(t, rest),
                }
            }
            XyInput::Reset => {
                self.variance.drag = None;
                let (x, y) = VARIANCE_DEFAULT;
                self.put_variance(t, VarianceSetting { predict: if px { v.predict } else { x }, intensity: if py { v.intensity } else { y }, ..v });
            }
        }
    }

    /// The inspected drum track's variance section.
    pub(super) fn variance_section(&self) -> Option<Element<'_, Message>> {
        let (t, drums) = self.override_track()?;
        if !drums {
            return None;
        }
        let v = self.variance_of(t);
        let on = v.is_some_and(|v| v.on);
        let open = self.view.variance_open;
        let mut head = row![text("variance").type_size(theme::CAPTION).color(if open { theme::text_dim() } else { theme::text_faint() })]
            .spacing(7)
            .align_y(Alignment::Center);
        if on {
            head = head.push(theme::dot(theme::accent(), 5.0));
        }
        let chevron = icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 11.0, theme::text_faint());
        let head = button(row![head, space().width(Length::Fill), chevron].align_y(Alignment::Center))
            .padding([4, 6])
            .width(Length::Fill)
            .style(theme::trigger(false))
            .on_press(Message::Variance(VarianceMsg::Fold));
        if !open {
            return Some(head.into());
        }
        let id = t.0;
        let toggle =
            button(row![crate::ui::controls::led(on, theme::accent(), true), text("on").type_size(TEXT_SM)].spacing(5).align_y(Alignment::Center))
                .padding([2, 4])
                .style(crate::ui::controls::toggle_style(on))
                .on_press(Message::Variance(VarianceMsg::On(id)));
        let new = button(text("new").type_size(theme::CAPTION))
            .padding([3, 10])
            .style(theme::pill)
            .on_press_maybe(on.then_some(Message::Variance(VarianceMsg::New(id))));
        let lane =
            button(text("lane").type_size(theme::CAPTION)).padding([3, 10]).style(theme::pill).on_press(Message::LaneVariance(id, INTENSITY_LANE.into()));
        let (px, py) = self.variance_lanes(t);
        let note = match (on, px || py) {
            (false, _) => "off: the hits as written",
            (true, true) => "following its lane",
            (true, false) => "",
        };
        let top = row![toggle, text(note).type_size(theme::CAPTION).color(theme::text_faint()), space().width(Length::Fill), lane, new]
            .spacing(6)
            .align_y(Alignment::Center);
        let (x, y) = self.variance_at(t);
        // Moved by rows while playing, the puck follows them.
        let axes = variance_axes(id);
        let follow = |axis: usize, at: f32| self.moved_by(&super::bind::pad_press(axes.clone()), axis).unwrap_or(at);
        let (x, y) = (follow(0, x), follow(1, y));
        let route = self.pad_glide(&super::bind::pad_press(axes.clone()), (x, y));
        let pad = crate::ui::variance::Pad { predict: x, intensity: y, on, route };
        let values = pad.values();
        // A bound pad; its auto-automate lane opens under it (no height at rest).
        let host = self.variance_host(t);
        let slot = self.auto_slot(&host);
        let pad = self.bound_pad(axes, Some(host), |on| crate::ui::variance::view(pad, on), move |i| Message::Variance(VarianceMsg::Pad(id, i)));
        // The pad alone in its row: the inspector's content wide (see `pads::alone`); the option
        // rows hang past the content by their words' inset, so it is brought back to the edges.
        let pad = crate::ui::pads::alone(None, pad, values, self.pad_side(false));
        let (inset, chevron) = (super::panel::ROW_INSET, super::panel::CHEVRON_MARGIN);
        let pad = container(pad).padding(Padding { left: inset, right: inset + chevron, ..Padding::ZERO });
        let top = container(top).padding(Padding { left: 6.0, right: 2.0, top: 2.0, bottom: 0.0 });
        let body = column![top, pad].spacing(6).padding(Padding { bottom: 2.0, ..Padding::ZERO });
        Some(column![head, column![body, slot]].spacing(2).into())
    }

    /// Drum track `t`'s variance pad as a host (its lane opens under the pad).
    pub(super) fn variance_host(&self, t: TrackId) -> super::autoauto::HostAt {
        super::autoauto::RowAt::place(&format!("variance t{}", t.0), self.studio.drum_channel(t))
    }
}

/// Drum track `id`'s variance pad's axes: predictability across, intensity up.
pub(super) fn variance_axes(id: u64) -> Vec<Vec<crate::model::matrix::Target>> {
    use crate::model::matrix::{Target, What};
    vec![vec![Target { track: id, what: What::Variance { which: 1 } }], vec![Target { track: id, what: What::Variance { which: 0 } }]]
}

/// Drum track `id`'s variance pad: its input as the pad sends it (for tests).
#[cfg(test)]
pub(crate) fn variance_pad_msg(a: &Tangents, id: u64, input: XyInput) -> Message {
    use super::bind::{BoundEvent, BoundInput};
    let host = Some(a.variance_host(TrackId(id)));
    let apply = Some(Box::new(Message::Variance(VarianceMsg::Pad(id, input))));
    Message::Bound(Box::new(BoundEvent { axes: variance_axes(id), input: BoundInput::Xy(input), host, apply }))
}

#[cfg(test)]
mod tests {
    use super::{INTENSITY_LANE, VarianceMsg};
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::settings;
    use crate::ui::xy::XyInput;
    use soundcraft_engine::model::TrackId;
    use soundcraft_playback::Player;
    use soundcraft_time::Range;

    type App = crate::app::Tangents;

    fn on(a: &mut App, t: TrackId) {
        let _ = a.update(Message::Variance(VarianceMsg::On(t.0)));
    }

    fn pad(a: &mut App, t: TrackId, i: XyInput) {
        let m = super::variance_pad_msg(a, t.0, i);
        let _ = a.update(m);
    }

    fn setting(a: &App, t: TrackId) -> settings::VarianceSetting {
        a.variance_of(t).unwrap()
    }

    /// Kick on 1 and 3, snare on 2 and 4, eighth hats, every bar of drum track `t`.
    fn groove(a: &mut App, t: TrackId) {
        let bar = a.studio.ticks_per_bar();
        let mut hits = Vec::new();
        for b in 0..a.studio.bars() {
            let at = b * bar;
            hits.extend([(0, at, 240, 100, 0), (0, at + 1920, 240, 100, 0), (1, at + 960, 240, 100, 0), (1, at + 2880, 240, 100, 0)]);
            hits.extend((0..8).map(|i| (7, at + i * 480, 240, 90, 0)));
        }
        let key = a.studio.gesture("hits");
        a.studio.add_drum_hits(&key, t, &hits).unwrap();
        a.studio.end_gesture();
        let _ = a.update(Message::Tick(std::time::Instant::now()));
    }

    /// The left channel of the arrangement's first `frames` played live, in blocks of `block`,
    /// `each` called before every block (with the frames done).
    fn live(a: &mut App, frames: usize, block: usize, mut each: impl FnMut(&mut App, usize)) -> Vec<f32> {
        let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
        player.set_variance(std::sync::Arc::clone(&a.variance.table));
        player.set_swing(a.studio.swing_arc());
        let (s, e) = a.studio.loop_range();
        player.play(s, None, Some(Range::new(s, e)));
        let mut out = Vec::new();
        while out.len() < frames {
            each(a, out.len());
            out.extend(driver.render(block).chunks(2).map(|f| f[0]));
        }
        out.truncate(frames);
        out
    }

    /// The left channel of the arrangement's first `frames` bounced.
    fn bounce(a: &App, frames: usize) -> Vec<f32> {
        let (s, _) = a.studio.loop_range();
        let mut r = soundcraft_mix::RangeRender::new(a.studio.engine.session(), None, Range::new(s, s + frames as i64), 1024);
        r.set_variance(a.studio.engine.variance.clone());
        r.set_swing(Some(a.studio.swing_arc()));
        let mut out = Vec::new();
        while let Some((c, n)) = r.next_block(a.studio.engine.session()) {
            out.extend_from_slice(&c[0][..n]);
        }
        out
    }

    fn max_diff(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn turning_it_on_and_the_pad_are_undo_steps_kept_in_the_file() {
        let mut a = app();
        let t = a.studio.base_drums;
        assert!(a.variance_of(t).is_none());
        on(&mut a, t);
        let v = setting(&a, t);
        assert!(v.on && v.seed != 0);
        assert_eq!((v.predict, v.intensity), settings::VARIANCE_DEFAULT);
        // A gesture: one step, playing while held.
        pad(&mut a, t, XyInput::Begin(Some((0.9, 0.8))));
        pad(&mut a, t, XyInput::Drag { dx: -0.1, dy: 0.0, fine: false });
        let held = a.variance.table.get(t).unwrap().1;
        assert!((held.intensity - 0.8).abs() < 1e-6, "held: it plays at once");
        assert_eq!(setting(&a, t).intensity, settings::VARIANCE_DEFAULT.1, "held: not kept yet");
        pad(&mut a, t, XyInput::End);
        let v2 = setting(&a, t);
        assert!((v2.predict - 0.8).abs() < 1e-6 && (v2.intensity - 0.8).abs() < 1e-6);
        let _ = a.update(Message::Undo);
        assert_eq!(setting(&a, t), v, "one step back");
        let _ = a.update(Message::Undo);
        assert!(a.variance_of(t).is_none_or(|v| !v.on), "turning on undone");
        assert!(a.variance.table.get(t).is_none(), "and the player plays the hits as written");
        let _ = a.update(Message::Redo);
        let _ = a.update(Message::Redo);
        assert_eq!(setting(&a, t), v2);
        // "new": another seed, the same settings.
        let _ = a.update(Message::Variance(VarianceMsg::New(t.0)));
        let v3 = setting(&a, t);
        assert!(v3.seed != v2.seed && v3.intensity == v2.intensity);
        let json = serde_json::to_string(&a.projects.meta.tracks).unwrap();
        let back: settings::Tracks = serde_json::from_str(&json).unwrap();
        assert_eq!(settings::of(&back, t.0).variance, Some(v3), "saved and read back");
    }

    #[test]
    fn the_grid_shows_kept_and_added_hits_and_follows_the_puck() {
        let mut a = app();
        let t = a.studio.base_drums;
        groove(&mut a, t);
        assert!(a.variation_marks(t).is_none(), "off: the written hits");
        on(&mut a, t);
        pad(&mut a, t, XyInput::Begin(Some((0.0, 0.0))));
        let plain = a.variation_marks(t).unwrap().to_vec();
        assert!(plain.iter().all(|m| m.3), "intensity 0: the written hits");
        let cells: std::collections::BTreeSet<(usize, i64)> = plain.iter().map(|m| (m.0, m.1)).collect();
        assert_eq!(cells, a.studio.drum_hits_of(t).into_iter().collect(), "the written hits, all of them");
        pad(&mut a, t, XyInput::Drag { dx: 0.0, dy: -0.7, fine: false });
        let busy = a.variation_marks(t).unwrap().to_vec();
        assert!(busy.iter().any(|m| !m.3), "while dragging: added hits shown at once");
        let hits = a.studio.drum_hits_of(t);
        assert!(busy.iter().filter(|m| m.3).all(|m| hits.contains(&(m.0, m.1))));
        pad(&mut a, t, XyInput::End);
    }

    #[test]
    fn a_bounce_plays_what_is_heard_and_off_is_the_written_hits() {
        let mut a = app();
        let t = a.studio.base_drums;
        groove(&mut a, t);
        let frames = usize::try_from(a.studio.loop_range().1).unwrap();
        let dry = bounce(&a, frames);
        on(&mut a, t);
        pad(&mut a, t, XyInput::Begin(Some((0.5, 0.7))));
        pad(&mut a, t, XyInput::End);
        let varied = bounce(&a, frames);
        assert_ne!(dry, varied);
        let heard = live(&mut a, frames, 256, |_, _| {});
        assert!(max_diff(&heard, &varied) < 1e-4, "live = bounce: {}", max_diff(&heard, &varied));
        assert_eq!(bounce(&a, frames), varied, "the same every time");
        on(&mut a, t);
        assert_eq!(bounce(&a, frames), dry, "off: bit-identical");
    }

    #[test]
    fn a_puck_move_is_heard_within_a_step() {
        let mut a = app();
        let t = a.studio.base_drums;
        groove(&mut a, t);
        on(&mut a, t);
        pad(&mut a, t, XyInput::Begin(Some((0.0, 0.0))));
        pad(&mut a, t, XyInput::End);
        let bar = usize::try_from(a.studio.samples_at(a.studio.ticks_per_bar())).unwrap();
        let step = bar / 16;
        let block = 256;
        let still = live(&mut a, bar * 2, block, |_, _| {});
        // A third of the way into the first bar the puck goes to the top.
        let at = bar / 3;
        let mut moved = false;
        let heard = live(&mut a, bar * 2, block, |a, done| {
            if !moved && done >= at {
                moved = true;
                pad(a, t, XyInput::Begin(Some((0.0, 1.0))));
            }
        });
        let first = heard.iter().zip(&still).position(|(x, y)| (x - y).abs() > 1e-4).unwrap();
        assert!(first >= at, "nothing changes before the move");
        assert!(first <= at + step + block, "heard from the next step: {} frames after", first - at);
        pad(&mut a, t, XyInput::End);
    }

    #[test]
    fn an_intensity_lane_drives_it_live_and_in_the_bounce_and_the_pad_writes_it() {
        let mut a = app();
        let t = a.studio.base_drums;
        groove(&mut a, t);
        on(&mut a, t);
        pad(&mut a, t, XyInput::Begin(Some((0.0, 0.0))));
        pad(&mut a, t, XyInput::End);
        let end = a.studio.loop_range().1;
        let frames = usize::try_from(end).unwrap();
        let plain = bounce(&a, frames);
        // A ramp from 0 to 1 over the arrangement.
        let key = a.studio.gesture("lane");
        a.studio.write_point_of(&key, t, INTENSITY_LANE, 0, 0.0, None).unwrap();
        a.studio.write_point_of(&key, t, INTENSITY_LANE, end, 1.0, None).unwrap();
        a.studio.end_gesture();
        let _ = a.update(Message::Tick(std::time::Instant::now()));
        let ramped = bounce(&a, frames);
        assert_ne!(plain, ramped, "the lane plays");
        let early = usize::try_from(a.studio.samples_at(a.studio.ticks_per_beat() / 2)).unwrap();
        assert!(max_diff(&plain[..early], &ramped[..early]) < 1e-6, "at the ramp's foot it is the written hits");
        let heard = live(&mut a, frames, 512, |_, _| {});
        assert!(max_diff(&heard, &ramped) < 1e-4, "live = bounce with the lane");
        // The puck follows the lane; the pad writes points.
        a.player.locate(end / 2);
        let (_, y) = a.variance_at(t);
        assert!((y - 0.5).abs() < 0.05, "the puck at the lane's value: {y}");
        let before = a.studio.lane_points(t, INTENSITY_LANE).len();
        a.player.locate(end / 4);
        pad(&mut a, t, XyInput::Begin(Some((0.0, 0.9))));
        pad(&mut a, t, XyInput::End);
        assert_eq!(a.studio.lane_points(t, INTENSITY_LANE).len(), before + 1, "a point written");
        assert_eq!(a.view.lane_param, INTENSITY_LANE);
        assert_eq!(a.studio.lane_owner(), t);
        assert_eq!(setting(&a, t).intensity, 0.0, "the resting puck stays");
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.lane_points(t, INTENSITY_LANE).len(), before, "one step");
    }

    #[test]
    fn an_export_with_repeats_plays_the_passes_as_heard() {
        use crate::app::export::ExportMsg;
        let mut a = app();
        let t = a.studio.base_drums;
        groove(&mut a, t);
        on(&mut a, t);
        pad(&mut a, t, XyInput::Begin(Some((1.0, 0.7))));
        pad(&mut a, t, XyInput::End);
        let pass = usize::try_from(a.studio.loop_range().1).unwrap();
        let dir = crate::tempdir::TempDir::new("tangents-variance");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.wav");
        let _ = a.update(Message::Export(ExportMsg::Repeats(3)));
        let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while a.export.job.is_some() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let _ = a.export_tick();
        }
        let (w, _) = crate::recording::read_wav(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(w[0].len() >= 4 * pass, "four passes");
        let heard = live(&mut a, 4 * pass, 512, |_, _| {});
        assert!(max_diff(&w[0][..4 * pass], &heard) < 1e-3, "the export is what plays: {}", max_diff(&w[0][..4 * pass], &heard));
        assert_ne!(heard[..pass], heard[pass..2 * pass], "random: the next pass is another");
    }

    #[test]
    fn a_duplicate_carries_the_settings_and_the_lanes() {
        let mut a = app();
        let t = a.studio.base_drums;
        groove(&mut a, t);
        on(&mut a, t);
        pad(&mut a, t, XyInput::Begin(Some((0.3, 0.6))));
        pad(&mut a, t, XyInput::End);
        let key = a.studio.gesture("lane");
        a.studio.write_point_of(&key, t, INTENSITY_LANE, 0, 0.9, None).unwrap();
        a.studio.end_gesture();
        let before: Vec<TrackId> = a.studio.drum_tracks().iter().map(|d| d.track).collect();
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::DuplicateDrumTrack)));
        let copy = a.studio.drum_tracks().iter().map(|d| d.track).find(|x| !before.contains(x)).unwrap();
        assert_eq!(a.variance_of(copy), a.variance_of(t));
        assert_eq!(a.studio.lane_points(copy, INTENSITY_LANE), a.studio.lane_points(t, INTENSITY_LANE));
        assert!(a.variance.table.get(copy).is_some(), "and it plays");
    }
}
