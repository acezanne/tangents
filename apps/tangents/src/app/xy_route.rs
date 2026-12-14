//! The automation an xy pad shows (see `ui::xy_path` for the drawing, `model::xy_route` for the
//! route's arithmetic): for each pad, from its two targets (`context::control_targets` of its
//! press, or a performance pad's two axes), what drives each axis on the timeline and where.
//!
//! **An axis** is driven, first match wins, as the engine decides it:
//! - by the matrix's rows on its target that read the timeline (curves, auto-automate's loops,
//!   canvas shapes, physics; enabled, their source there): together by the sum rule
//!   (`matrix::SUM_RULE`), each at its speed and its loop, through its depth and gain and its
//!   target's range: the route follows the same arithmetic as `soundcraft_mix::Modulation`;
//! - else by controllers only (MIDI, a gamepad, the performance panel through the matrix): live,
//!   no route;
//! - else by an automation lane (the instrument's or an effect's parameter, the variance's), over
//!   one pass of the arrangement;
//! - else nothing: it stays where the pad is.
//!
//! The pad's travel is its own: each value is put on the pad as the pad puts its parameter (the
//! synth's on its taper, an effect's across its range, a send by its level).
//!
//! **Cached.** What the axes are is worked out again only when the matrix's table was rebuilt
//! ([`MatrixState::generation`](super::matrix::MatrixState)), a lane on the pad changed, or the
//! arrangement's length or tempo did; the route only when that, or the still axis' place, did.
//! Each route is new ([`Route::key`]): the pad's drawing of it is kept while it is the same.

use super::{Message, Tangents};
use crate::model::matrix::{Row, Slot, Target, What};
use crate::model::xy_route::{Axis, Drive, Route, common_period};
use crate::ui::xy_path::{self, Glide};
use soundcraft_engine::model::{AutoParam, AutomationLane, TrackId};
use soundcraft_mix::ModRange;
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// The pads' routes kept.
const KEPT: usize = 48;
/// A still axis' place is kept to this part of the pad (so a hand nudging the other axis
/// does not draw the route again for every hair).
const STILL_STEPS: f32 = 512.0;

/// What drives one axis.
#[derive(Clone, Debug)]
enum Kind {
    Moves(Arc<Axis>),
    Live,
    Still,
}

/// One pad's axes as last worked out, and its route.
struct Memo {
    targets: [Target; 2],
    generation: u64,
    len: i64,
    end: i64,
    lanes: [Option<AutomationLane>; 2],
    kinds: [Kind; 2],
    still: [i32; 2],
    route: Option<Arc<Route>>,
}

/// The pads' routes (see the module notes).
#[derive(Default)]
pub struct Routes {
    memo: RefCell<Vec<Memo>>,
    /// Routes made (the tests: made again only when something changed).
    #[cfg(test)]
    pub made: std::cell::Cell<u32>,
}

/// How a target's value (in its units) sits on its pad.
enum PadUnit {
    /// The value is the travel (the variance, a performance control).
    Same,
    /// On the parameter's taper (an instrument's parameter).
    Taper(&'static soundcraft_dsp::ParamInfo),
    /// Straight across the parameter's range (an effect's).
    Across(f32, f32),
    /// A send's level.
    Send,
    /// The matrix's range of it.
    Range(ModRange),
}

impl PadUnit {
    fn travel(&self, v: f32) -> f32 {
        let t = match self {
            PadUnit::Same => v,
            PadUnit::Taper(p) => p.to_normalized(v),
            PadUnit::Across(lo, hi) => (v - lo) / (hi - lo).max(1e-9),
            PadUnit::Send => crate::model::mix::send_pos(v),
            PadUnit::Range(r) => r.travel(v),
        };
        if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// One timeline row on a target: its signal, ratio, depth, gain and the target's range in it.
struct Part {
    signal: Vec<f32>,
    ratio: f64,
    depth: f32,
    gain: f32,
    min: f32,
    max: f32,
}

/// The rows' travel of their target's range after `passes` (the engine's sum rule, clipped).
fn summed(parts: &[Part], passes: f64) -> f32 {
    let mut v = f32::NAN;
    for p in parts {
        let o = soundcraft_mix::mod_shape(soundcraft_mix::sample_signal(&p.signal, passes * p.ratio), p.depth, p.gain);
        let x = p.min + o * (p.max - p.min);
        v = if v.is_nan() { x } else { v + x - (p.min + p.max) / 2.0 };
    }
    if v.is_nan() { 0.5 } else { v.clamp(0.0, 1.0) }
}

/// Milliseconds since the app began (the breathing's clock).
fn clock_ms() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

impl Tangents {
    /// What the xy pad pressed by `press` (see `context::control_targets`) shows of its
    /// automation, its puck at travel `now`.
    pub(super) fn pad_glide(&self, press: &Message, now: (f32, f32)) -> Glide {
        match self.control_targets(press).as_deref() {
            Some([x, y]) => self.glide_of([x, y], now),
            _ => Glide::default(),
        }
    }

    /// [`Self::pad_glide`] for an effect's pad on `ch` (its press read as `ch`'s, wherever shown).
    pub(super) fn fx_glide(&self, ch: crate::model::mix::Channel, press: Message, now: (f32, f32)) -> Glide {
        self.pad_glide(&super::hotspots::via(ch, press), now)
    }

    /// [`Self::pad_glide`] for performance pad `id` at `now`.
    pub(super) fn perf_glide(&self, id: u64, now: [f32; 2]) -> Glide {
        let t = |axis: u8| Target { track: 0, what: What::Perf { id, axis } };
        self.glide_of([&t(0), &t(1)], (now[0], now[1]))
    }

    fn glide_of(&self, targets: [&Target; 2], now: (f32, f32)) -> Glide {
        let (route, live) = self.route_of(targets, now);
        let Some(route) = route else { return Glide { live, ..Glide::default() } };
        let dot = Some(route.at(self.route_passes()));
        // It breathes while playing (a screenshot holds it at its fullest).
        let breath = if self.player.is_playing() && self.shot_play.is_none() { xy_path::breath(clock_ms()) } else { 1.0 };
        Glide { route: Some(route), dot, breath, live: false }
    }

    /// Arrangement passes at the playhead, as the matrix counts them (stopped: the first pass).
    pub(super) fn route_passes(&self) -> f64 {
        let s = self.studio.engine.session();
        let pos = self.shot_play.map_or_else(|| self.player.position(), |t| self.studio.samples_at(t));
        match self.matrix.table.as_ref() {
            Some(t) => t.passes_at(s, pos, self.player.is_playing().then(|| self.heard_now().0)),
            None => self.studio.ticks_at(pos) as f64 / self.studio.total_ticks().max(1) as f64,
        }
    }

    /// The route of the pad on `targets` with its puck at `now`, and whether it is moved live
    /// (no route: controllers only).
    fn route_of(&self, targets: [&Target; 2], now: (f32, f32)) -> (Option<Arc<Route>>, bool) {
        let lanes = targets.map(|t| self.route_lane(t));
        let rows_on = |t: &Target| self.projects.meta.matrix.rows.iter().any(|r| r.enabled && r.targets.iter().any(|l| l.target == *t));
        if lanes.iter().all(Option::is_none) && !targets.iter().any(|t| rows_on(t)) {
            return (None, false);
        }
        let generation = self.matrix.generation;
        let len = self.studio.total_ticks().max(1);
        let end = self.studio.samples_at(len);
        let still = [now.0, now.1].map(|v| (v.clamp(0.0, 1.0) * STILL_STEPS).round() as i32);
        let memo = &self.matrix.routes.memo;
        // Kept: the same axes, and the same still place.
        let kept = memo.borrow().iter().position(|m| {
            m.targets[0] == *targets[0]
                && m.targets[1] == *targets[1]
                && m.generation == generation
                && (m.len, m.end) == (len, end)
                && m.lanes[0].as_ref() == lanes[0]
                && m.lanes[1].as_ref() == lanes[1]
        });
        let kinds = match kept {
            Some(i) => {
                let m = &memo.borrow()[i];
                if m.still == still || m.kinds.iter().all(|k| matches!(k, Kind::Moves(_))) || m.route.is_none() {
                    return (m.route.clone(), m.route.is_none() && m.kinds.iter().any(|k| matches!(k, Kind::Live)));
                }
                m.kinds.clone()
            }
            None => [self.axis_kind(targets[0], lanes[0], len), self.axis_kind(targets[1], lanes[1], len)],
        };
        let drive = |k: &Kind, s: i32| match k {
            Kind::Moves(a) => Drive::Moves(Arc::clone(a)),
            _ => Drive::Still(s as f32 / STILL_STEPS),
        };
        let route = Route::new(drive(&kinds[0], still[0]), drive(&kinds[1], still[1]), 1.0 / len as f64).map(Arc::new);
        #[cfg(test)]
        self.matrix.routes.made.set(self.matrix.routes.made.get() + 1);
        let live = route.is_none() && kinds.iter().any(|k| matches!(k, Kind::Live));
        let m = Memo {
            targets: [targets[0].clone(), targets[1].clone()],
            generation,
            len,
            end,
            lanes: lanes.map(|l| l.cloned()),
            kinds,
            still,
            route: route.clone(),
        };
        let mut memo = memo.borrow_mut();
        if let Some(i) = kept {
            memo[i] = m;
        } else {
            if memo.len() >= KEPT {
                memo.remove(0);
            }
            memo.push(m);
        }
        (route, live)
    }

    /// What drives target `t` (see the module notes), its lane `lane` if it has one; `len`
    /// the arrangement's ticks.
    fn axis_kind(&self, t: &Target, lane: Option<&AutomationLane>, len: i64) -> Kind {
        let rows: Vec<&Row> = self
            .projects
            .meta
            .matrix
            .rows
            .iter()
            .filter(|r| r.enabled && self.source_status(&r.source).is_none() && r.targets.iter().any(|l| l.target == *t))
            .collect();
        let unit = self.pad_unit(t);
        let parts: Vec<Part> = rows
            .iter()
            .filter(|r| r.source.control().is_none())
            .filter_map(|r| {
                let l = r.targets.iter().find(|l| l.target == *t)?;
                let st = r.standard();
                let ratio = self.row_ratio(r);
                let ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
                Some(Part {
                    signal: self.row_signal(r)?,
                    ratio,
                    depth: st.depth.clamp(-1.0, 1.0),
                    gain: st.gain.clamp(0.0, 64.0),
                    min: l.min,
                    max: l.max,
                })
            })
            .collect();
        if !parts.is_empty() {
            let periods: Vec<f64> = parts.iter().map(|p| 1.0 / p.ratio).collect();
            let (period, _) = common_period(&periods, 1.0 / len as f64);
            let n = Axis::points_for(period, &periods);
            // The matrix's travel of the target's range, then its value, then the pad's travel.
            let range = match &t.what {
                What::Perf { .. } => None,
                _ => self.resolve_target(t).ok().map(|m| m.range),
            };
            return Kind::Moves(Arc::new(Axis::sample(period, n, |u| {
                let tr = summed(&parts, u);
                range.map_or(tr, |r| unit.travel(r.value(tr)))
            })));
        }
        if rows.iter().any(|r| r.source.control().is_some()) {
            return Kind::Live;
        }
        let Some(lane) = lane else { return Kind::Still };
        // A lane: over one pass, a sample every sixteenth (at least the route's least).
        let beats = len as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let n = ((beats * 4.0).ceil() as usize).clamp(crate::model::xy_route::MIN_POINTS, crate::model::xy_route::MAX_POINTS);
        Kind::Moves(Arc::new(Axis::sample(1.0, n, |u| {
            let at = self.studio.samples_at((u.rem_euclid(1.0) * len as f64).round() as i64);
            unit.travel(lane.value_at(at, 0.0))
        })))
    }

    /// How target `t`'s values sit on its pad.
    fn pad_unit(&self, t: &Target) -> PadUnit {
        let s = self.studio.engine.session();
        match &t.what {
            What::Variance { .. } | What::Perf { .. } => PadUnit::Same,
            What::Send { .. } => PadUnit::Send,
            What::Param { slot: Slot::Instrument, param } => {
                let plugin = s.track(TrackId(t.track)).and_then(|tr| tr.instrument.as_ref()).map(|i| i.plugin.clone());
                match plugin.and_then(|p| super::matrix::find_param(&p, param)) {
                    Some(p) => PadUnit::Taper(p),
                    None => self.resolve_target(t).map_or(PadUnit::Same, |m| PadUnit::Range(m.range)),
                }
            }
            What::Param { slot: Slot::Insert { plugin, .. }, param } => match super::matrix::find_param(plugin, param) {
                Some(p) => PadUnit::Across(p.min, p.max),
                None => PadUnit::Same,
            },
            _ => self.resolve_target(t).map_or(PadUnit::Same, |m| PadUnit::Range(m.range)),
        }
    }

    /// The automation lane that plays target `t`, if it has one (with points, its track's
    /// automation reading).
    fn route_lane(&self, t: &Target) -> Option<&AutomationLane> {
        let tr = self.studio.engine.session().track(TrackId(t.track))?;
        match &t.what {
            What::Param { slot: Slot::Instrument, param } => soundcraft_mix::driving_lane(tr, param),
            What::Param { slot: Slot::Insert { slot, .. }, param } => {
                if !tr.mixer.automation_mode.reads() {
                    return None;
                }
                tr.automation
                    .iter()
                    .find(|l| matches!(&l.param, AutoParam::Plugin { slot: s, param: p } if s == slot && p == param))
                    .filter(|l| !l.points.is_empty())
            }
            What::Variance { which } => {
                soundcraft_mix::variance_lane(tr, if *which == 0 { soundcraft_mix::VARIANCE_INTENSITY } else { soundcraft_mix::VARIANCE_PREDICT })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;

impl Tangents {
    /// A curve row on `target`: its stroke `f` (0 … 1 across → 0 … 1 up) as 97 points, looping
    /// over `beats` (None: over the arrangement). The look's made-up automation, and the tests'.
    pub(super) fn add_route_curve(&mut self, target: Target, beats: Option<f64>, f: impl Fn(f64) -> f64) {
        use crate::model::matrix::{Cycle, Source};
        use crate::model::shapes::{Anchor, Pt, Shape};
        let anchors = (0..=96).map(|k| f64::from(k) / 96.0).map(|t| Anchor::corner(Pt::new(t, f(t).clamp(0.0, 1.0)))).collect();
        self.edit_matrix("xy path", |m| {
            let id = m.add_curve();
            if let Some(c) = m.curve_mut(id) {
                c.strokes = vec![Shape::new(0, anchors)];
            }
            if let Some(r) = m.add_row(Source::Curve { id }, vec![target]).and_then(|r| m.row_mut(r)) {
                r.cycle = beats.map(|beats| Cycle { beats, at: 0.0 });
            }
        });
    }

    /// The look-only instance's `msg=xy-path:<both|one|sends|perf>`: the synth inspected, its
    /// filter pad automated by made-up loops: `both` (across a loop of 3 beats, up one of 2: a
    /// Lissajous figure over 6), `one` (only across: a straight stroke); `sends` (its sends' pad,
    /// as `both`); `perf` (a performance pad, made if there is none, driven by two loops, and
    /// the panel open). Follow with
    /// `msg=move-playhead:<0..1>` for the dot at a playback position; a hand's trail is a
    /// `drag=` on the pad, then `wait=<ms>` (it fades from half a second to five after).
    pub(super) fn look_xy_path(&mut self, what: &str) -> bool {
        use crate::model::matrix::PerfKind;
        use crate::model::mix::Channel;
        use std::f64::consts::TAU;
        let across = |t: f64| 0.5 + 0.42 * (TAU * t).sin();
        let up = |t: f64| 0.5 + 0.4 * (TAU * t + 0.6).sin();
        if what == "perf" {
            if self.projects.meta.matrix.perf.iter().all(|c| c.kind != PerfKind::Pad) {
                let _ = self.update(Message::Perf(super::perf::PerfMsg::Add(PerfKind::Pad)));
            }
            let Some(id) = self.projects.meta.matrix.perf.iter().rev().find(|c| c.kind == PerfKind::Pad).map(|c| c.id) else { return false };
            let t = |axis: u8| Target { track: 0, what: What::Perf { id, axis } };
            self.add_route_curve(t(0), Some(3.0), across);
            self.add_route_curve(t(1), Some(2.0), up);
            if !self.perf_shown() {
                let _ = self.update(Message::Perf(super::perf::PerfMsg::Toggle));
            }
            return true;
        }
        let _ = self.update(Message::Mix(super::mixer::MixMsg::Tab(Channel::Inst(0))));
        let press = if what == "sends" {
            Message::Mix(super::mixer::MixMsg::Sends(Channel::Inst(0), crate::ui::xy::XyInput::Begin(None)))
        } else {
            Message::SynthPad(crate::ui::synth_pads::Which::Filter, crate::ui::xy::XyInput::Begin(None))
        };
        let Some([x, y]) = self.control_targets(&press).and_then(|t| <[Target; 2]>::try_from(t).ok()) else { return false };
        match what {
            "both" | "sends" => {
                self.add_route_curve(x, Some(3.0), across);
                self.add_route_curve(y, Some(2.0), up);
            }
            "one" => self.add_route_curve(x, Some(4.0), across),
            _ => return false,
        }
        true
    }
}
