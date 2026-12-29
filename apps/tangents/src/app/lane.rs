//! The automation lane: which parameter it shows, what pointer input on it does, and its keyboard
//! edits (the canvas only reports the pointer):
//!
//! - on a point: select it (shift: add/remove), drag to move the selection (time snaps to the
//!   grid unless alt/option is held; points never pass a point that stays); double-click removes;
//! - on empty space, draw tool: add a point (time snapped unless alt/option, value free) and keep
//!   dragging it; select tool: marquee (shift adds);
//! - keyboard, while the lane has the focus (a press in it gives it; a press in the piano roll
//!   takes it back): delete/backspace removes the selection, ←/→ move it a grid step (shift: a
//!   beat), ↑/↓ change its values (shift: ten times more), cmd a selects every point, escape
//!   clears;
//! - a knob of an automated parameter writes a point at the playhead (see `edit::knob`).
//!
//! A gesture (an add and its drag, a move, a nudge) is one undo step.

use super::Tangents;
use crate::model::automation::{self, LanePoint, LaneView, VALUE_STEP};
use crate::model::notes::{DRAG_THRESHOLD, rect_from};
use crate::model::shapes::Pt;
use crate::model::viewport::GUTTER;
use crate::model::wave::Wave;
use crate::state::{Focus, Tool};
use crate::ui::lane::LaneInput;
use iced::{Point, Rectangle};
use soundcraft_dsp::{ParamInfo, PluginInfo};

#[derive(Debug, Clone)]
pub enum LaneDrag {
    /// Moving the points `origs` (the lane was `base` when it began) by the grabbed one; `now`
    /// is where they are.
    Points {
        base: Vec<LanePoint>,
        origs: Vec<i64>,
        grabbed: LanePoint,
        from: Point,
        now: Vec<LanePoint>,
        key: String,
        started: bool,
    },
    Marquee {
        from: Point,
        to: Point,
        base: Vec<i64>,
        shift: bool,
    },
    /// The wave stamp's box (lane pixels), its cycle length in ticks (None: one across) and the
    /// wheel's travel not yet a step.
    Stamp {
        from: Point,
        to: Point,
        period: Option<f64>,
        wheel: f32,
    },
}

impl LaneDrag {
    pub fn marquee(&self) -> Option<Rectangle> {
        match self {
            LaneDrag::Marquee { from, to, .. } => Some(rect_from(*from, *to)),
            LaneDrag::Points { .. } | LaneDrag::Stamp { .. } => None,
        }
    }

    /// The point whose value is shown while it moves.
    pub fn dragging(&self) -> Option<i64> {
        match self {
            LaneDrag::Points { grabbed, now, origs, started: true, .. } => {
                origs.iter().position(|a| *a == grabbed.at).and_then(|i| now.get(i)).map(|p| p.at)
            }
            _ => None,
        }
    }
}

/// The parameters the synth's instrument offers the lane.
#[derive(Debug, Clone)]
pub enum LaneParams {
    /// A built-in instrument: its descriptors.
    Builtin(&'static PluginInfo),
    /// A hosted instrument (VST3, CLAP, Audio Unit): its parameters, without a VST3's
    /// per-controller proxies.
    Hosted(String, Vec<&'static ParamInfo>),
    /// No lane: why, in one line.
    Unavailable(String),
}

/// Whether a hosted plug-in's parameter is offered: named, with a range, not a midi controller's
/// stand-in.
pub(super) fn offered(p: &ParamInfo) -> bool {
    !p.name.trim().is_empty() && p.min.is_finite() && p.max.is_finite() && p.min < p.max && !crate::param_names::is_midi_proxy(p.name)
}

impl LaneParams {
    pub fn for_instrument(id: Option<&str>) -> LaneParams {
        let Some(id) = id else { return LaneParams::Unavailable("the synth has no instrument".into()) };
        if let Some(info) = soundcraft_dsp::plugin_info(id) {
            return LaneParams::Builtin(info);
        }
        if soundcraft_mix::is_third_party(id)
            && let Some(info) = soundcraft_engine::cmd::plugin_info(id)
        {
            let params: Vec<&'static ParamInfo> = info.params.iter().filter(|p| offered(p)).collect();
            return LaneParams::Hosted(id.to_string(), params);
        }
        let why = if soundcraft_mix::is_third_party(id) {
            "this plug-in did not load, so its parameters are out of reach"
        } else {
            "this instrument keeps its parameters to itself"
        };
        LaneParams::Unavailable(why.into())
    }

    pub fn all(&self) -> Vec<&'static ParamInfo> {
        match self {
            // The drum sampler's custom kit number and tg-space's space number are not things
            // to automate (a number names a kit or a file).
            // tg-duck's source and note (tg-plate's and tg-workshop's too, and the tracks of their
            // knocks) name a track and a pitch; tg-chop's sample numbers name
            // its slots' files; tg-stack's serial names the instance (its wear's seed).
            // tg-match's parameters past its settings hold an analysis.
            LaneParams::Builtin(info) => info
                .params
                .iter()
                .filter(|p| {
                    p.id != "custom"
                        && !(info.id == "tg-space" && p.id == "space")
                        && !(matches!(info.id, "tg-duck" | "tg-plate" | "tg-workshop") && soundcraft_dsp::plugins::contraption::is_link(p.id))
                        && !(info.id == "tg-chop" && matches!(p.id, "left_sample" | "right_sample"))
                        && !(info.id == "tg-stack" && p.id == "serial")
                        && !(info.id == "tg-match" && soundcraft_dsp::plugins::matching::is_data(p.id))
                })
                .collect(),
            LaneParams::Hosted(_, p) => p.clone(),
            LaneParams::Unavailable(_) => Vec::new(),
        }
    }

    pub fn find(&self, id: &str) -> Option<&'static ParamInfo> {
        self.all().into_iter().find(|p| p.id == id)
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            LaneParams::Builtin(info) => Some(info.id),
            LaneParams::Hosted(id, _) => Some(id),
            LaneParams::Unavailable(_) => None,
        }
    }
}

/// The automatable parameters of an instrument (empty when the lane cannot reach it).
pub fn lane_params(id: Option<&str>) -> Vec<&'static ParamInfo> {
    LaneParams::for_instrument(id).all()
}

impl Tangents {
    /// The lane's parameter descriptor, if the lane can be used: one of the synth's, or a drum
    /// track's variance control (see `variance`).
    pub(super) fn lane_info(&self) -> Option<&'static ParamInfo> {
        if self.view.lane_param.starts_with(crate::studio::VARIANCE_LANE) {
            return self.studio.lane_track.and_then(|_| super::variance::LANE_PARAMS.iter().find(|p| p.id == self.view.lane_param));
        }
        // A "midi out" device's parameter (by address) on the lane's track.
        if soundcraft_mix::device_out::DeviceAddr::parse(&self.view.lane_param).is_some() {
            return self.device_lane_params(self.studio.lane_owner()).into_iter().find(|p| p.id == self.view.lane_param);
        }
        self.lane_params.find(&self.view.lane_param)
    }

    /// Re-reads the lane (after an edit, an undo, another parameter or instrument).
    pub(super) fn refresh_lane(&mut self) {
        let id = self.studio.instrument(self.studio.synth);
        if self.lane_params.id() != id.as_deref() {
            self.lane_params = LaneParams::for_instrument(id.as_deref());
        }
        self.automated = self.studio.automated(self.studio.synth);
        // A drum track's variance lane while that drum track is there; else the synth's.
        let drums: Vec<_> = self.studio.drum_tracks().iter().map(|d| d.track).collect();
        let device = soundcraft_mix::device_out::DeviceAddr::parse(&self.view.lane_param).is_some();
        if self.studio.lane_track.is_some_and(|t| !drums.contains(&t) && !(device && !self.device_lane_params(t).is_empty())) {
            self.studio.lane_track = None;
        }
        if self.studio.lane_track.is_none() && self.view.lane_param.starts_with(crate::studio::VARIANCE_LANE) {
            self.view.lane_param.clear();
        }
        if self.lane_info().is_none() {
            // Another instrument: an automated parameter, else the cutoff, else the first.
            let all = self.lane_params.all();
            let pick = self
                .automated
                .iter()
                .find(|a| all.iter().any(|p| p.id == a.as_str()))
                .cloned()
                .or_else(|| all.iter().find(|p| p.id == "cutoff").map(|p| p.id.to_string()))
                .or_else(|| all.first().map(|p| p.id.to_string()));
            if let Some(p) = pick {
                self.view.lane_param = p;
            }
        }
        self.lane_points = self.studio.lane_points(self.studio.lane_owner(), &self.view.lane_param);
        self.view.lane_selection = automation::resolve(&self.view.lane_selection, &self.lane_points);
    }

    /// Shows parameter `id` in the lane (from its dropdown or a knob).
    pub(super) fn show_in_lane(&mut self, id: &str) {
        if self.studio.lane_track.take().is_some() || self.view.lane_param != id {
            self.view.lane_param = id.to_string();
            self.view.lane_selection.clear();
        }
        self.view.lane_open = true;
        self.view.popup = None;
        self.refresh_lane();
    }

    fn lane_view(&self) -> LaneView {
        LaneView { vp: self.view.vp, height: automation::LANE_H }
    }

    pub(super) fn lane_input(&mut self, input: LaneInput) {
        match input {
            LaneInput::Press { at, shift, free } => self.lane_press(at, shift, free),
            LaneInput::Drag { at, free } => self.lane_drag_to(at, free),
            LaneInput::Release { .. } => self.lane_release(),
            LaneInput::DoubleClick { at } => self.lane_double_click(at),
            LaneInput::Wheel { dy, .. } if matches!(self.lane_drag, Some(LaneDrag::Stamp { .. })) => self.stamp_wheel(dy),
            LaneInput::Wheel { at, dx, dy, zoom, lines } => {
                // As over the drums: the vertical wheel scrolls time.
                let (dx, dy) = if zoom { (0.0, dy) } else { (if dx.abs() > dy.abs() { dx } else { dy }, 0.0) };
                self.wheel(at, dx, dy, zoom, lines);
            }
            LaneInput::Resized(_) => {}
        }
    }

    fn snapped(&self, ticks: f64, free: bool) -> i64 {
        let total = self.studio.total_ticks();
        let t = ticks.round() as i64;
        let t = if free { t } else { self.steps().snap(t) };
        t.clamp(0, total)
    }

    fn lane_press(&mut self, at: Point, shift: bool, free: bool) {
        self.view.popup = None;
        self.view.focus = Focus::Lane;
        let Some(info) = self.lane_info() else { return };
        if at.x < GUTTER {
            return;
        }
        let v = self.lane_view();
        if self.view.lane_stamp {
            self.lane_drag = Some(LaneDrag::Stamp { from: at, to: at, period: None, wheel: 0.0 });
            return;
        }
        if let Some(i) = automation::hit(&self.lane_points, info, &v, at) {
            let p = self.lane_points[i];
            let selected = self.view.lane_selection.contains(&p.at);
            if shift {
                if selected {
                    self.view.lane_selection.retain(|a| *a != p.at);
                    return;
                }
                self.view.lane_selection.push(p.at);
            } else if !selected {
                self.view.lane_selection = vec![p.at];
            }
            let key = self.studio.gesture("lane-move");
            self.begin_point_drag(p, at, key);
            return;
        }
        match self.view.tool {
            Tool::Select => {
                let base = if shift { self.view.lane_selection.clone() } else { Vec::new() };
                self.lane_drag = Some(LaneDrag::Marquee { from: at, to: at, base, shift });
            }
            Tool::Draw => {
                let t = self.view.vp.ticks_at(at.x);
                if t < 0.0 || t > self.studio.total_ticks() as f64 {
                    return;
                }
                let ticks = self.snapped(t, free);
                let value = info.from_normalized(v.norm_at(at.y));
                let key = self.studio.gesture("lane-add");
                let param = self.view.lane_param.clone();
                match self.studio.add_point(&key, &param, ticks, value) {
                    Ok(a) => {
                        self.refresh_lane();
                        self.view.lane_selection = vec![a];
                        if let Some(p) = self.lane_points.iter().find(|p| p.at == a).copied() {
                            self.begin_point_drag(p, at, key);
                        }
                    }
                    Err(e) => self.report(Err(e)),
                }
            }
        }
    }

    fn begin_point_drag(&mut self, grabbed: LanePoint, from: Point, key: String) {
        let origs = automation::resolve(&self.view.lane_selection, &self.lane_points);
        let origs = if origs.is_empty() { vec![grabbed.at] } else { origs };
        let now = self.lane_points.iter().filter(|p| origs.contains(&p.at)).copied().collect();
        self.lane_drag = Some(LaneDrag::Points { base: self.lane_points.clone(), origs, grabbed, from, now, key, started: false });
    }

    fn lane_drag_to(&mut self, at: Point, free: bool) {
        match self.lane_drag.take() {
            Some(LaneDrag::Marquee { from, base, shift, .. }) => {
                if let Some(info) = self.lane_info() {
                    let hits = automation::in_rect(&self.lane_points, info, &self.lane_view(), &rect_from(from, at));
                    let mut sel = if shift { base.clone() } else { Vec::new() };
                    sel.extend(hits.into_iter().filter(|h| !base.contains(h) || !shift));
                    sel.dedup();
                    self.view.lane_selection = sel;
                }
                self.lane_drag = Some(LaneDrag::Marquee { from, to: at, base, shift });
            }
            Some(LaneDrag::Stamp { from, period, wheel, .. }) => self.lane_drag = Some(LaneDrag::Stamp { from, to: at, period, wheel }),
            Some(LaneDrag::Points { base, origs, grabbed, from, now, key, started }) => {
                let started = started || at.distance(from) >= DRAG_THRESHOLD;
                let now = if started { self.drag_points(&base, &origs, &grabbed, from, at, free, &now, &key) } else { now };
                self.lane_drag = Some(LaneDrag::Points { base, origs, grabbed, from, now, key, started });
            }
            None => {}
        }
    }

    /// One step of a point drag; returns where the points are now.
    #[allow(clippy::too_many_arguments)]
    fn drag_points(
        &mut self,
        base: &[LanePoint],
        origs: &[i64],
        grabbed: &LanePoint,
        from: Point,
        at: Point,
        free: bool,
        now: &[LanePoint],
        key: &str,
    ) -> Vec<LanePoint> {
        let Some(info) = self.lane_info() else { return now.to_vec() };
        let v = self.lane_view();
        let raw = v.vp.ticks_at(at.x) - v.vp.ticks_at(from.x);
        let target = self.snapped(grabbed.ticks as f64 + raw, free);
        let dn = v.norm_at(at.y) - v.norm_at(from.y);
        let moves = automation::moved(base, origs, target - grabbed.ticks, dn, info, self.studio.total_ticks());
        let pairs: Vec<(LanePoint, LanePoint)> = now.iter().copied().zip(moves.iter().map(|(_, n)| *n)).collect();
        if pairs.iter().all(|(a, b)| a.ticks == b.ticks && a.value == b.value) {
            return now.to_vec();
        }
        let param = self.view.lane_param.clone();
        match self.studio.move_points(key, &param, &pairs) {
            Ok(ats) => {
                self.refresh_lane();
                self.view.lane_selection = ats.clone();
                ats.iter().filter_map(|a| self.lane_points.iter().find(|p| p.at == *a).copied()).collect()
            }
            Err(e) => {
                self.report(Err(e));
                now.to_vec()
            }
        }
    }

    fn lane_release(&mut self) {
        match self.lane_drag.take() {
            Some(LaneDrag::Marquee { from, to, shift, .. }) if !shift && from.distance(to) < DRAG_THRESHOLD => self.view.lane_selection.clear(),
            Some(LaneDrag::Points { .. }) => self.studio.end_gesture(),
            Some(LaneDrag::Stamp { from, to, period, .. }) => self.stamp(from, to, period),
            _ => {}
        }
    }

    /// The wave the stamp makes of a box from `from` to `to` (lane pixels): time in ticks
    /// (snapped to the grid), value in the lane's normalised travel; a box with no height spans
    /// the middle half. None if it has no length.
    fn stamp_wave(&self, from: Point, to: Point, period: Option<f64>) -> Option<Wave> {
        let v = self.lane_view();
        let t = |x: f32| self.snapped(v.vp.ticks_at(x).max(0.0), false) as f64;
        let (t0, t1) = (t(from.x), t(to.x));
        if (t1 - t0).abs() < 1.0 {
            return None;
        }
        let (d0, d1) = (f64::from(v.norm_at(from.y)), f64::from(v.norm_at(to.y)));
        let (d0, d1) = if (d1 - d0).abs() < 0.02 { (0.25, 0.75) } else { (d0, d1) };
        let seed = super::context::new_seed(t0 as u64 ^ (t1 as u64) << 20);
        let w = Wave::in_box(self.view.wave_kind, Pt::new(t0, d0), Pt::new(t1, d1), 1.0, seed);
        Some(period.map_or(w, |p| w.with_period(p)))
    }

    /// The points a stamped wave becomes: (ticks, normalised value), in time order, a jump as
    /// two points a tick apart (positions are unique).
    pub(super) fn stamp_points(w: &Wave) -> Vec<(i64, f32)> {
        let mut out: Vec<(i64, f32)> = Vec::new();
        for a in w.anchors() {
            let mut t = a.at.t.round() as i64;
            if let Some(&(last, _)) = out.last() {
                t = t.max(last + 1);
            }
            out.push((t, a.at.d.clamp(0.0, 1.0) as f32));
        }
        out
    }

    /// Stamps the wave dragged: the lane's points across its span replaced by the wave's, one
    /// undo step.
    fn stamp(&mut self, from: Point, to: Point, period: Option<f64>) {
        let (Some(info), Some(w)) = (self.lane_info(), self.stamp_wave(from, to, period)) else { return };
        let pts = Self::stamp_points(&w);
        let (Some(first), Some(last)) = (pts.first().map(|p| p.0), pts.last().map(|p| p.0)) else { return };
        let param = self.view.lane_param.clone();
        let r = self.studio.action("lane-wave", |s, k| {
            s.clear_span(k, &param, first, last)?;
            pts.iter().map(|(t, n)| s.add_point(k, &param, *t, info.from_normalized(*n))).collect::<Result<Vec<i64>, _>>()
        });
        match r {
            Ok(ats) => {
                self.refresh_lane();
                self.view.lane_selection = ats;
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// The wheel while a wave is stamped: its cycles, a step a notch (as the wave tool's).
    fn stamp_wheel(&mut self, dy: f32) {
        let bar = self.studio.ticks_per_bar() as f64;
        let Some(LaneDrag::Stamp { from, to, period, wheel }) = self.lane_drag.clone() else { return };
        let wheel = wheel + dy;
        let notches = (wheel / 16.0).trunc();
        let wheel = wheel - notches * 16.0;
        let period = match (notches as i32, self.stamp_wave(from, to, period)) {
            (0, _) | (_, None) => period,
            (n, Some(w)) => Some(crate::model::wave::stepped_period(w.period(), bar, -n)),
        };
        self.lane_drag = Some(LaneDrag::Stamp { from, to, period, wheel });
    }

    /// The wave being stamped, in lane pixels (for drawing).
    pub(super) fn lane_draft(&self) -> Vec<Point> {
        let Some(LaneDrag::Stamp { from, to, period, .. }) = &self.lane_drag else { return Vec::new() };
        let Some(w) = self.stamp_wave(*from, *to, *period) else { return Vec::new() };
        let v = self.lane_view();
        Self::stamp_points(&w).into_iter().map(|(t, n)| Point::new(v.vp.x_of(t), v.y_of(n))).collect()
    }

    /// The readout of the wave being stamped (its frequency).
    pub(super) fn lane_stamp_label(&self) -> Option<String> {
        let Some(LaneDrag::Stamp { from, to, period, .. }) = &self.lane_drag else { return None };
        let w = self.stamp_wave(*from, *to, *period)?;
        Some(crate::model::wave::freq_label(&w, self.studio.ticks_per_bar() as f64))
    }

    fn lane_double_click(&mut self, at: Point) {
        self.lane_drag = None;
        self.studio.end_gesture();
        let Some(info) = self.lane_info() else { return };
        if let Some(i) = automation::hit(&self.lane_points, info, &self.lane_view(), at) {
            let a = self.lane_points[i].at;
            let param = self.view.lane_param.clone();
            let r = self.studio.action("lane-delete", |s, k| s.delete_points(k, &param, &[a]));
            self.report(r);
            self.view.lane_selection.retain(|x| *x != a);
        }
    }

    /// Delete/backspace with the lane focused.
    pub(super) fn delete_lane_selection(&mut self) {
        let sel = automation::resolve(&self.view.lane_selection, &self.lane_points);
        if sel.is_empty() {
            return;
        }
        let param = self.view.lane_param.clone();
        let r = self.studio.action("lane-delete", |s, k| s.delete_points(k, &param, &sel));
        self.report(r);
        self.view.lane_selection.clear();
    }

    /// Arrow keys with the lane focused: time by grid steps or beats, value by small steps.
    pub(super) fn nudge_lane(&mut self, n: super::keys::Nudge) {
        let Some(info) = self.lane_info() else { return };
        let steps = self.steps();
        let shift = |t: i64| steps.shift(t, n.steps) + n.beats * self.studio.ticks_per_beat() - t;
        let dt = self.view.lane_selection.first().map_or(0, |at| shift(self.studio.ticks_at(*at)));
        let dn = match n.semitones {
            0 => 0.0,
            s if s.abs() >= 12 => s.signum() as f32 * VALUE_STEP * 10.0,
            s => s.signum() as f32 * VALUE_STEP,
        };
        let Some(moves) = automation::nudged(&self.lane_points, &self.view.lane_selection, dt, dn, info, self.studio.total_ticks()) else { return };
        let param = self.view.lane_param.clone();
        let r = self.studio.action("lane-nudge", |s, k| s.move_points(k, &param, &moves));
        match r {
            Ok(ats) => {
                self.refresh_lane();
                self.view.lane_selection = ats;
            }
            Err(e) => self.report(Err(e)),
        }
    }

    pub(super) fn clear_lane(&mut self) {
        let param = self.view.lane_param.clone();
        let r = self.studio.action("lane-clear", |s, k| s.clear_lane(k, &param));
        self.report(r);
        self.view.lane_selection.clear();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::keys::Nudge;
    use crate::app::{Message, Tangents};
    use crate::model::automation::LANE_H;
    use crate::state::{Focus, Tool};
    use crate::ui::lane::LaneInput;
    use iced::Point;

    const S: i64 = 240;

    fn lane_at(a: &Tangents, ticks: i64, n: f32) -> Point {
        let v = crate::model::automation::LaneView { vp: a.view.vp, height: LANE_H };
        Point::new(a.view.vp.x_of(ticks), v.y_of(n))
    }

    fn click(a: &mut Tangents, p: Point) {
        let _ = a.update(Message::Lane(LaneInput::Press { at: p, shift: false, free: false }));
        let _ = a.update(Message::Lane(LaneInput::Release { at: p }));
    }

    fn drag(a: &mut Tangents, from: Point, to: Point) {
        let _ = a.update(Message::Lane(LaneInput::Press { at: from, shift: false, free: false }));
        let mid = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
        let _ = a.update(Message::Lane(LaneInput::Drag { at: mid, free: false }));
        let _ = a.update(Message::Lane(LaneInput::Drag { at: to, free: false }));
        let _ = a.update(Message::Lane(LaneInput::Release { at: to }));
    }

    fn ticks(a: &Tangents) -> Vec<i64> {
        a.studio.lane_points(a.studio.synth, "cutoff").iter().map(|p| p.ticks).collect()
    }

    #[test]
    fn points_are_added_snapped_moved_in_order_and_removed_one_undo_each() {
        let mut a = crate::app::roll::tests_support::app();
        assert_eq!(a.view.lane_param, "cutoff");
        // Clicks add points on the grid, with their value from the height.
        let p = lane_at(&a, 2 * S + 30, 0.25);
        click(&mut a, p);
        let p = lane_at(&a, 6 * S - 20, 0.75);
        click(&mut a, p);
        assert_eq!(ticks(&a), vec![2 * S, 6 * S]);
        assert_eq!(a.view.focus, Focus::Lane, "a press in the lane gives it the keyboard");
        let info = a.lane_info().unwrap();
        let pts = a.studio.lane_points(a.studio.synth, "cutoff");
        assert!((info.to_normalized(pts[0].value) - 0.25).abs() < 0.02);
        assert!(a.studio.automated(a.studio.synth).contains(&"cutoff".to_string()));
        // Dragging the first point right stops before the second: no reordering.
        let (from, to) = (lane_at(&a, 2 * S, 0.25), lane_at(&a, 12 * S, 0.25));
        drag(&mut a, from, to);
        let t = ticks(&a);
        assert_eq!(t.len(), 2);
        assert!(t[0] < t[1] && t[0] > 2 * S, "{t:?}");
        let _ = a.update(Message::Undo);
        assert_eq!(ticks(&a), vec![2 * S, 6 * S], "the drag was one undo step");
        // Arrows move the selection (the lane has the focus), delete removes it.
        let p = lane_at(&a, 2 * S, 0.25);
        click(&mut a, p);
        let _ = a.update(Message::Nudge(Nudge { steps: 1, beats: 0, semitones: 0 }));
        assert_eq!(ticks(&a), vec![3 * S, 6 * S]);
        let before = a.studio.lane_points(a.studio.synth, "cutoff")[0].value;
        let _ = a.update(Message::Nudge(Nudge { steps: 0, beats: 0, semitones: 12 }));
        assert!(a.studio.lane_points(a.studio.synth, "cutoff")[0].value > before, "shift-up raises the value");
        let _ = a.update(Message::DeleteSelection);
        assert_eq!(ticks(&a), vec![6 * S]);
        // Double-click removes a point.
        let p = lane_at(&a, 6 * S, 0.75);
        let _ = a.update(Message::Lane(LaneInput::DoubleClick { at: p }));
        assert!(ticks(&a).is_empty());
        let _ = a.update(Message::Undo);
        assert_eq!(ticks(&a), vec![6 * S]);
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn marquee_selects_and_the_keyboard_follows_the_last_editor_pressed() {
        let mut a = crate::app::roll::tests_support::app();
        for t in [0, 4 * S, 8 * S] {
            let p = lane_at(&a, t, 0.5);
            click(&mut a, p);
        }
        let _ = a.update(Message::SetTool(Tool::Select));
        let (from, to) = (Point::new(a.view.vp.x_of(3 * S), 1.0), Point::new(a.view.vp.x_of(9 * S), LANE_H - 1.0));
        drag(&mut a, from, to);
        assert_eq!(a.view.lane_selection.len(), 2);
        // Select all in the lane, then a press in the piano roll hands the keys to the notes.
        let _ = a.update(Message::SelectAll);
        assert_eq!(a.view.lane_selection.len(), 3);
        let p = Point::new(a.view.vp.x_of(S), 300.0);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Press { at: p, shift: false }));
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Release { at: p }));
        assert_eq!(a.view.focus, Focus::Notes);
        let _ = a.update(Message::DeleteSelection);
        assert_eq!(ticks(&a).len(), 3, "delete went to the notes, not the points");
        // The clear action empties the lane in one step.
        let _ = a.update(Message::ClearLane);
        assert!(ticks(&a).is_empty());
        let _ = a.update(Message::Undo);
        assert_eq!(ticks(&a).len(), 3);
    }

    #[test]
    fn an_automated_knob_writes_at_the_playhead_and_shows_the_lane_value() {
        use crate::ui::knob::{KnobEvent, KnobInput};
        let mut a = crate::app::roll::tests_support::app();
        let p = lane_at(&a, 0, 0.2);
        click(&mut a, p);
        a.player.locate(a.studio.samples_at(4 * S + 10));
        let before = a.studio.sounding(a.studio.synth, "cutoff", a.player.position()).unwrap();
        for input in [KnobInput::Begin, KnobInput::Drag { dy: -40.0, fine: false }, KnobInput::Drag { dy: -20.0, fine: false }, KnobInput::End] {
            let _ = a.update(Message::Knob(KnobEvent { id: "cutoff", input }));
        }
        assert_eq!(ticks(&a), vec![0, 4 * S], "one point at the playhead, snapped to the grid");
        let after = a.studio.sounding(a.studio.synth, "cutoff", a.player.position()).unwrap();
        assert!(after > before, "the knob raised the sounding value: {before} -> {after}");
        let _ = a.update(Message::Undo);
        assert_eq!(ticks(&a), vec![0], "one undo step");
        // Showing a knob's parameter in the lane.
        let _ = a.update(Message::Knob(KnobEvent { id: "resonance", input: KnobInput::Lane }));
        assert_eq!(a.view.lane_param, "resonance");
        assert!(a.lane_points.is_empty());
    }

    #[test]
    fn the_wave_stamp_replaces_the_span_with_the_wave_as_points_in_one_step() {
        use crate::model::wave::WaveKind;
        let mut a = crate::app::roll::tests_support::app();
        for (t, n) in [(2 * S, 0.5), (12 * S, 0.1)] {
            let p = lane_at(&a, t, n);
            click(&mut a, p);
        }
        assert_eq!(ticks(&a), vec![2 * S, 12 * S]);
        let _ = a.update(Message::LaneStamp);
        a.view.wave_kind = WaveKind::Sine;
        // A box over the second half bar, the whole height; the wheel one notch up: two cycles.
        let bar = a.studio.ticks_per_bar();
        let (start, end) = (bar / 2, bar);
        let (from, to) = (lane_at(&a, start, 0.0), lane_at(&a, end, 1.0));
        let _ = a.update(Message::Lane(LaneInput::Press { at: from, shift: false, free: false }));
        let _ = a.update(Message::Lane(LaneInput::Drag { at: to, free: false }));
        assert!(a.lane_draft().len() > 8, "drawn while dragged");
        assert_eq!(a.lane_stamp_label().as_deref(), Some("2 per bar · 1 cycles"));
        let _ = a.update(Message::Lane(LaneInput::Wheel { at: to, dx: 0.0, dy: -16.0, zoom: false, lines: true }));
        assert_eq!(a.lane_stamp_label().as_deref(), Some("4 per bar · 2 cycles"));
        let _ = a.update(Message::Lane(LaneInput::Release { at: to }));
        let t = ticks(&a);
        assert_eq!(t[0], 2 * S, "outside the span: kept");
        assert_eq!((t[1], *t.last().unwrap()), (start, end));
        assert!(t.len() > 10, "{t:?}");
        assert!(t.windows(2).all(|w| w[0] < w[1]), "in time order");
        // Two cycles: the top a sixteenth of the bar in, the bottom three sixteenths in.
        let info = a.lane_info().unwrap();
        let pts = a.studio.lane_points(a.studio.synth, "cutoff");
        let norm_at = |tk: i64| pts.iter().min_by_key(|p| (p.ticks - tk).abs()).map(|p| info.to_normalized(p.value)).unwrap();
        let (top, bottom) = (norm_at(start + bar / 16), norm_at(start + 3 * bar / 16));
        assert!(top > 0.95 && bottom < 0.05, "{top} {bottom}");
        let _ = a.update(Message::Undo);
        assert_eq!(ticks(&a), vec![2 * S, 12 * S], "one undo step");
        // A pulse: its jumps are pairs of points a tick apart.
        a.view.wave_kind = WaveKind::Pulse;
        let _ = a.update(Message::Lane(LaneInput::Press { at: from, shift: false, free: false }));
        let _ = a.update(Message::Lane(LaneInput::Drag { at: to, free: false }));
        let _ = a.update(Message::Lane(LaneInput::Release { at: to }));
        let t = ticks(&a);
        assert!(t.windows(2).any(|w| w[1] - w[0] == 1), "{t:?}");
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    /// A hosted plug-in that is not a VST3 (here an Audio Unit macOS ships with) offers its
    /// parameters to the lane and the matrix like a VST3 does.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_hosted_audio_unit_offers_its_parameters() {
        use super::LaneParams;
        const LOWPASS: &str = "au:aufx:lpas:appl";
        if soundcraft_engine::cmd::plugin_info(LOWPASS).is_none() {
            return;
        }
        let lane = LaneParams::for_instrument(Some(LOWPASS));
        assert!(matches!(lane, LaneParams::Hosted(..)), "{lane:?}");
        let cutoff = lane.all().into_iter().find(|p| p.unit == soundcraft_dsp::Unit::Hz).expect("a cutoff");
        assert!(crate::app::matrix::find_param(LOWPASS, cutoff.id).is_some(), "a matrix target");
        assert!(matches!(LaneParams::for_instrument(Some("au:aumu:none:none")), LaneParams::Unavailable(_)));
    }
}
