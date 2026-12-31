//! The automation strips: under every piano roll, drum and audio track a foldable strip with the curves
//! of the track's automated parameters, and ONE lane along the canvas' bottom edge for all the
//! canvas instruments, on the time axis, zoom, grid and playhead of the editor above.
//!
//! **Tabs.** "all" (the default: every curve over the other, each in its tab's colour; a click on
//! one goes to its tab), then a tab per automated parameter, then "+" (what else the track has
//! that can be automated, as the modulation matrix offers it; picked, it gets a flat curve at the
//! control's value now). A tab's curve in miniature turns it off (kept, not heard) and on, its ×
//! takes it away. "time warp" is one whose curve moves the notes themselves in time (see
//! `time_warp`). Folded, a strip is a chevron, on the axis of the track headers' own, and a miniature of each curve
//! (none drawn: a dotted curve alone), "automation" beside them under the pointer; it lies in
//! the left margin at the bottom of the lane or the canvas, taking no room (a drum grid's cells
//! go all the way down: its is a row under the grid). An audio track's
//! has its gain ready, first and chosen, before anything is drawn (see `Tangents::auto_ready`). In the canvas' lane each instrument is a group with tabs of its own; the active
//! instrument's is open, the others are their label.
//!
//! **One source.** The tabs are not kept anywhere: they are the modulation matrix's rows that
//! read a drawn curve (see `model::auto_tabs`), which is what a recorded movement, "draw a shape"
//! and auto-automate make. The timeline lanes of older projects show as tabs too; the first edit
//! on one makes it a curve of the matrix and takes the lane away, in the same undo step.
//!
//! **Drawing** is the matrix window's (`matrix_window::curve_input_on`), its curve lying on the
//! strip's time axis: points land on the track's grid (alt: free; the brush always is). A brushed
//! line gets a few handles (see `model::curve_handles`): dragged they pull their neighbours (alt:
//! only the one), a double click puts one in or takes one out. With the select tool a drag over nothing picks a span of time: copied, cut, pasted (into the bar the
//! playhead is in, as notes are) and duplicated (right after itself) by the usual keys while the
//! strip has them. What duplicates notes and shapes carries their curves: see `auto_carry`.
//!
//! Folds and heights are view settings (`ProjectFile::autos`), never undo steps: open while there
//! is automation unless folded by hand (or there was no room, see `fit_lanes`).

use super::matrix_window::{CurveDrag, CurveEdit, stroke_under};
use super::{Message, Tangents};
use crate::model::auto_tabs::{self, TabId};
use crate::model::curve_span;
use crate::model::matrix::{self, Matrix, Slot, Target, What};
use crate::model::shapes::{self, Anchor, Pt, Shape};
use crate::model::viewport::GUTTER;
use crate::state::{CANVAS_TOOLS, CanvasTool, Editor, Focus};
use crate::ui::auto_strip::{AutoStrip, Edited, Heard, MINI_W, Mini, Minis, PAD, StripInput};
use crate::ui::icons::{Icon, icon};
use crate::ui::matrix::{CurveInput, Plot, PlotSnap, curve_pick};
use crate::ui::piano_roll::Layer;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Row, button, container, mouse_area, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Point, Size, Task};
use soundcraft_engine::model::{AutoParam, TrackId};
use soundcraft_mix::ModRange;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

/// The canvas' lane, where the strips are named by their track.
pub const CANVAS: u64 = u64::MAX;
/// A strip's header; folded, a thin handle: a drum track's in a row under its grid, the others'
/// in the margin of their lane or the canvas (see [`Tangents::with_auto_strip`]).
pub const HEAD_H: f32 = 22.0;
pub const FOLD_H: f32 = theme::STRIP_FOLD_H;
/// How far a folded handle over a lane is above its lower edge.
const OVER_PAD: f32 = 5.0;
/// A handle's chevron, the room round its words, and where it starts: its chevron's middle on the
/// track headers' chevrons' axis.
const GRIP_CHEVRON: f32 = 10.0;
const GRIP_PAD: f32 = 6.0;
const GRIP_X: f32 = theme::CHEVRON_X - GRIP_PAD - GRIP_CHEVRON / 2.0;
/// Its curves' height: its own, at least, at most.
pub const BODY_H: f32 = 96.0;
pub const BODY_MIN: f32 = 48.0;
pub const BODY_MAX: f32 = 320.0;
/// The most parameters the "+" list shows at once (a plug-in may have thousands: its filter).
const MOST: usize = 200;
/// A live edit of a strip's not yet an undo step.
const LIVE: &str = "automation-draw";

/// What a strip's header and its curves say.
#[derive(Clone, Debug, PartialEq)]
pub enum AutoMsg {
    Fold,
    /// The header dragged by this much (points, down positive) since the last one.
    Drag(f32),
    /// The pointer on the handle, or off it.
    Over(bool),
    DragEnd,
    /// A double click on it: its own height again.
    Double,
    /// A tab chosen (none: "all").
    Tab(Option<TabId>),
    /// The pointer on a tab, or off it.
    Hover(Option<TabId>),
    /// The "+" list, open or shut, and what is typed in its filter.
    Menu(bool),
    Filter(String),
    Add(Target),
    Enable(TabId, bool),
    Remove(TabId),
    Tool(CanvasTool),
    /// A time warp's shuffle: its amount (percent), and laid down (see `time_warp`).
    ShuffleAmount(f32),
    Shuffle,
    Input(StripInput),
}

/// A tab as shown.
#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    pub name: String,
    /// Heard (not turned off).
    pub on: bool,
    pub color: iced::Color,
}

/// An old timeline lane becoming a curve of the matrix (see `Tangents::put_matrix`).
#[derive(Clone, Debug)]
pub struct Adopt {
    pub track: TrackId,
    pub lane: String,
}

/// A press that took a tab's curve out of what it shares (or an old lane) before anything was
/// drawn: what was, to go back to if nothing is.
struct Pending {
    before: Matrix,
    was: TabId,
    curve: u64,
    strokes: Vec<Shape>,
}

/// Curves copied: from `off` ticks after a bar line on, `len` long.
#[derive(Clone, Debug)]
pub struct SpanClip {
    pub off: f64,
    pub len: f64,
    /// `len` as part of a curve's whole when copied (what `strokes` are measured in).
    pub part: f64,
    pub strokes: Vec<Shape>,
}

struct Signal {
    strokes: Vec<Shape>,
    signal: Rc<Vec<f32>>,
    id: u64,
}

/// The strips' own state.
#[derive(Default)]
pub struct Autos {
    /// The tab chosen, by track (none: "all"; no entry: "all", or an audio track's gain).
    chosen: HashMap<u64, Option<TabId>>,
    /// The track whose strip has the keys (with [`Focus::Autos`]).
    pub track: u64,
    pub adopt: Option<Adopt>,
    pending: Option<Pending>,
    /// The span selected on `track`'s tab (ticks), and where the drag making it began.
    pub span: Option<(f64, f64)>,
    span_from: Option<f64>,
    /// Where the pass drawn on starts (ticks).
    pass: f64,
    pub clip: Option<SpanClip>,
    /// The automation of the notes or shapes copied last (see `auto_carry`).
    pub notes: Option<super::auto_carry::Lifted>,
    pub menu: Option<u64>,
    filter: String,
    hover: Option<TabId>,
    /// The strip whose handle the pointer is on.
    pub over: Option<u64>,
    /// Strips open by themselves that were shut for want of room.
    pub shut: HashSet<u64>,
    /// What a track's grid, and a strip's curves, give of their height while a strip is open and
    /// there is no room for all (see `fit_lanes`): only as shown, their own heights are kept.
    pub grid_gives: HashMap<u64, f32>,
    pub strip_gives: HashMap<u64, f32>,
    layers: HashMap<u64, Layer>,
    signals: RefCell<HashMap<u64, Signal>>,
    made: Cell<u64>,
}

/// The matrix's name for what a timeline lane moves (none: nothing it can move).
fn target_of_lane(track: &soundcraft_engine::model::Track, p: &AutoParam) -> Option<Target> {
    let what = if let Some(id) = soundcraft_mix::instrument_lane_param(p) {
        What::Param { slot: Slot::Instrument, param: id.to_string() }
    } else if let Some(id) = soundcraft_mix::variance_lane_param(p) {
        What::Variance { which: u8::from(format!("{}{id}", crate::studio::VARIANCE_LANE) == super::variance::PREDICT_LANE) }
    } else {
        match p {
            AutoParam::Volume => What::Volume,
            AutoParam::Pan(0) => What::Pan,
            AutoParam::SendLevel(n) => What::Send { n: *n },
            AutoParam::Plugin { slot, param } => {
                let plugin = track.mixer.inserts.get(usize::from(*slot))?.as_ref()?.plugin.clone();
                What::Param { slot: Slot::Insert { slot: *slot, plugin }, param: param.clone() }
            }
            _ => return None,
        }
    };
    Some(Target { track: track.id.0, what })
}

/// What the automation commands call a lane.
fn lane_id(p: &AutoParam) -> Option<String> {
    let letter = |n: u8| char::from(b'a' + n.min(25));
    if let Some(id) = soundcraft_mix::instrument_lane_param(p) {
        return Some(format!("instrument:{id}"));
    }
    if let Some(id) = soundcraft_mix::variance_lane_param(p) {
        return Some(format!("{}{id}", crate::studio::VARIANCE_LANE));
    }
    match p {
        AutoParam::Volume => Some("volume".into()),
        AutoParam::Pan(0) => Some("pan".into()),
        AutoParam::SendLevel(n) => Some(format!("send_{}_level", letter(*n))),
        AutoParam::Plugin { slot, param } => Some(format!("plugin:{}:{param}", letter(*slot))),
        _ => None,
    }
}

/// How many values a parameter in steps has (0: it has any).
fn levels_of(r: &ModRange) -> usize {
    match r {
        ModRange::Steps { min, max } => (max - min).max(0.0).round() as usize + 1,
        _ => 0,
    }
}

impl Tangents {
    // ---- which strips, how tall --------------------------------------------------------------

    /// The strip track `t`'s curves are in: its own, or the canvas' lane.
    pub(super) fn auto_key(&self, t: u64) -> u64 {
        if self.studio.instruments().iter().any(|i| i.track.0 == t) { CANVAS } else { t }
    }

    /// Whether strip `key` has any curve.
    fn has_autos(&self, key: u64) -> bool {
        if key == CANVAS {
            return self.studio.instruments().iter().any(|i| !self.auto_ids(i.track.0).is_empty());
        }
        self.auto_ids(key).iter().any(|x| !Self::auto_ready(x))
    }

    /// Whether strip `key` is open.
    pub(super) fn autos_open(&self, key: u64) -> bool {
        match self.projects.meta.autos.get(&key).and_then(|v| v.open) {
            Some(open) => open,
            None => !self.autos.shut.contains(&key) && self.has_autos(key),
        }
    }

    fn auto_body_h(&self, key: u64) -> f32 {
        let gives = self.autos.strip_gives.get(&key).copied().unwrap_or(0.0);
        (self.projects.meta.autos.get(&key).and_then(|v| v.h).unwrap_or(BODY_H) - gives).clamp(BODY_MIN, BODY_MAX)
    }

    /// Strip `key`'s height, header and all.
    pub(super) fn auto_strip_h(&self, key: u64) -> f32 {
        if self.autos_open(key) { HEAD_H + self.auto_body_h(key) } else { self.auto_fold_h(key) }
    }

    /// The room strip `key` takes folded: a drum track's its row, the others lie over the lane.
    fn auto_fold_h(&self, key: u64) -> f32 {
        if key != CANVAS && self.studio.is_drum_track(TrackId(key)) { FOLD_H } else { 0.0 }
    }

    /// The room the folded lane's handle takes in the canvas' corner (see `canvas_list`).
    pub(super) fn canvas_grip_h(&self) -> f32 {
        if self.view.editor == Editor::Canvas && !self.autos_open(CANVAS) { FOLD_H + OVER_PAD } else { 0.0 }
    }

    /// The lane under the canvas (none under the old piano roll).
    pub(super) fn canvas_lane_h(&self) -> f32 {
        if self.view.editor == Editor::Canvas { self.auto_strip_h(CANVAS) } else { 0.0 }
    }

    /// Opens or folds strip `key` by hand.
    pub(super) fn open_autos(&mut self, key: u64, open: bool) {
        self.projects.set_auto_view(key, |v| v.open = Some(open));
        if open && key != CANVAS {
            self.lane_use(TrackId(key));
        }
        if !open && self.view.focus == Focus::Autos && self.auto_key(self.autos.track) == key {
            self.view.focus = Focus::Notes;
        }
    }

    /// Shuts strip `key` for want of room, if nobody opened it by hand; what that gave.
    pub(super) fn shut_autos(&mut self, key: u64) -> f32 {
        let by_hand = self.projects.meta.autos.get(&key).is_some_and(|v| v.open.is_some());
        let using = self.view.focus == Focus::Autos && self.auto_key(self.autos.track) == key;
        if by_hand || using || !self.autos_open(key) {
            return 0.0;
        }
        self.autos.shut.insert(key);
        HEAD_H + self.auto_body_h(key) - self.auto_fold_h(key)
    }

    // ---- the tabs ----------------------------------------------------------------------------

    /// Track `t`'s old timeline lanes with points: what each moves, and its name.
    fn old_lanes(&self, t: u64) -> Vec<(Target, String, AutoParam)> {
        let Some(tr) = self.studio.engine.session().track(TrackId(t)) else { return Vec::new() };
        let lanes = tr.automation.iter().filter(|l| !l.points.is_empty());
        lanes.filter_map(|l| Some((target_of_lane(tr, &l.param)?, lane_id(&l.param)?, l.param.clone()))).collect()
    }

    fn auto_ids(&self, t: u64) -> Vec<TabId> {
        let mut out: Vec<TabId> = self.old_lanes(t).into_iter().map(|(target, ..)| TabId { target, row: None }).collect();
        out.extend(auto_tabs::tabs_of(&self.projects.meta.matrix, t).into_iter().filter(|x| auto_tabs::offered(&x.target.what)));
        let gain = Target { track: t, what: What::Gain };
        let taken = self.projects.meta.autos.get(&t).is_some_and(|v| v.no_gain);
        if !taken && self.studio.is_audio_track(TrackId(t)) && !out.iter().any(|x| x.target == gain) {
            out.push(TabId { target: gain, row: None });
        }
        out
    }

    /// Whether `id` is an audio track's gain tab nothing was drawn on yet: shown ready, flat where
    /// the slider is, there in the matrix (and in the history) from its first edit on. Taken away
    /// it stays away (`AutoView::no_gain`).
    fn auto_ready(id: &TabId) -> bool {
        id.row.is_none() && id.target.what == What::Gain
    }

    /// Track `t`'s tabs after "all", in order.
    pub(super) fn auto_tabs(&self, t: u64) -> Vec<Tab> {
        let ids = self.auto_ids(t);
        let names = auto_tabs::numbered(ids.iter().map(|x| self.param_name(&x.target)).collect());
        let m = &self.projects.meta.matrix;
        let mut out: Vec<Tab> = ids
            .into_iter()
            .zip(names)
            .enumerate()
            .map(|(i, (id, name))| {
                let on = id.row.is_none_or(|r| m.rows.iter().any(|x| x.id == r && x.enabled));
                Tab { on, name, color: theme::track_ink(theme::instrument(1 + i)), id }
            })
            .collect();
        // An audio track's gain is its first (each keeps the colour it had).
        out.sort_by_key(|t| t.id.target.what != What::Gain);
        out
    }

    /// Track `t`'s tab chosen (none: "all"); one that is gone falls back to the parameter's.
    pub(super) fn auto_chosen(&self, t: u64) -> Option<TabId> {
        let ids = self.auto_ids(t);
        let Some(want) = self.autos.chosen.get(&t) else { return ids.into_iter().find(|x| x.target.what == What::Gain) };
        let want = want.as_ref()?;
        ids.iter().find(|x| *x == want).or_else(|| ids.iter().find(|x| x.target == want.target)).cloned()
    }

    /// What track `t`'s "+" offers: all of it that can be automated and has no tab, the sound
    /// first, then the effects, then the mixer.
    pub(super) fn auto_offers(&self, t: u64) -> Vec<super::matrix::Offer> {
        use super::matrix::Kind;
        let Some(tr) = self.studio.engine.session().track(TrackId(t)) else { return Vec::new() };
        let mut out = Vec::new();
        let sends = self.channel_of_track(TrackId(t)).is_some_and(super::matrix::sends_from);
        self.offers_of(tr, sends, &mut out);
        out.retain(|o| auto_tabs::offered(&o.target.what));
        let have = self.auto_ids(t);
        out.retain(|o| !have.iter().any(|x| x.target == o.target));
        out.sort_by_key(|o| match o.kind {
            Kind::Effect => 2,
            Kind::Plugin if matches!(o.target.what, What::Param { slot: Slot::Insert { .. }, .. }) => 2,
            Kind::Variance => 1,
            Kind::Mixer => 3,
            _ => 0,
        });
        self.warp_offers(TrackId(t), &mut out);
        out.retain(|o| !have.iter().any(|x| x.target == o.target));
        out
    }

    // ---- the curves --------------------------------------------------------------------------

    /// The strokes of tab `id`: its row's curve, or its old lane drawn as one.
    fn auto_strokes(&self, id: &TabId) -> Cow<'_, [Shape]> {
        let m = &self.projects.meta.matrix;
        match id.row {
            Some(r) => auto_tabs::curve_of(m, r).and_then(|c| m.curve(c)).map_or(Cow::Borrowed(&[]), |c| Cow::Borrowed(&c.strokes)),
            None if Self::auto_ready(id) => Cow::Owned(auto_tabs::flat(self.target_travel(&id.target).unwrap_or(0.5))),
            None => Cow::Owned(self.lane_strokes(&id.target)),
        }
    }

    /// The old lane on `target` as a stroke (a lane is straight in the parameter's units: where
    /// the control's travel is not, points between keep it so).
    fn lane_strokes(&self, target: &Target) -> Vec<Shape> {
        let total = self.studio.total_ticks().max(1) as f64;
        let Some((_, _, p)) = self.old_lanes(target.track).into_iter().find(|l| l.0 == *target) else { return Vec::new() };
        let Ok(range) = self.resolve_target(target).map(|r| r.range) else { return Vec::new() };
        let Some(lane) = self.studio.engine.session().track(TrackId(target.track)).and_then(|t| t.lane(&p)) else { return Vec::new() };
        let bent = !matches!(range, ModRange::Linear { .. });
        let at = |ticks: f64, v: f32| Anchor::corner(Pt::new((ticks / total).clamp(0.0, 1.0), f64::from(range.travel(v))));
        let pts: Vec<(f64, f32)> = lane.points.iter().map(|p| (self.studio.ticks_at(p.at) as f64, p.value)).collect();
        let mut out = Vec::new();
        for w in pts.windows(2) {
            let n = if bent && (w[0].1 - w[1].1).abs() > f32::EPSILON { 8 } else { 1 };
            out.extend((0..n).map(|k| {
                let f = k as f32 / n as f32;
                at(w[0].0 + (w[1].0 - w[0].0) * f64::from(f), w[0].1 + (w[1].1 - w[0].1) * f)
            }));
        }
        out.extend(pts.last().map(|p| at(p.0, p.1)));
        if let [one] = out[..] {
            return auto_tabs::flat(one.at.d as f32);
        }
        if out.is_empty() { Vec::new() } else { vec![Shape::new(0, out)] }
    }

    /// How long one pass of row `row`'s curve is, and where one starts (ticks): the arrangement,
    /// unless it has a speed or loops on a cycle of its own.
    pub(super) fn auto_unit(&self, row: Option<u64>) -> (f64, f64) {
        let total = self.studio.total_ticks().max(1) as f64;
        let Some(r) = self.projects.meta.matrix.rows.iter().find(|r| Some(r.id) == row) else { return (total, 0.0) };
        let unit = total / self.row_ratio(r).max(1e-6);
        (unit, r.cycle.map_or(0.0, |c| c.at / c.beats.max(1e-9) * unit))
    }

    /// The row's own mapping onto the parameter's travel.
    fn auto_map(&self, id: &TabId) -> Option<(matrix::Standard, f32, f32)> {
        let r = self.projects.meta.matrix.rows.iter().find(|r| Some(r.id) == id.row)?;
        let l = r.targets.iter().find(|l| l.target == id.target)?;
        Some((r.standard(), l.min, l.max))
    }

    fn auto_levels(&self, t: &Target) -> usize {
        self.resolve_target(t).map_or(0, |r| levels_of(&r.range))
    }

    /// Tab `tab` as heard (its signal kept while its strokes are the same).
    fn auto_heard(&self, tab: &Tab) -> Heard {
        let strokes = self.auto_strokes(&tab.id);
        let slot = match tab.id.row {
            Some(r) => r,
            None => {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut h = DefaultHasher::new();
                tab.id.hash(&mut h);
                h.finish() | 1 << 63
            }
        };
        let n = matrix::points_for(self.arrangement_beats());
        let mut all = self.autos.signals.borrow_mut();
        let fresh = all.get(&slot).is_none_or(|s| s.signal.len() != n || s.strokes[..] != strokes[..]);
        if fresh {
            self.autos.made.set(self.autos.made.get() + 1);
            let signal = Rc::new(matrix::curve_signal(&strokes, n));
            all.insert(slot, Signal { strokes: strokes.into_owned(), signal, id: self.autos.made.get() });
        }
        let (signal, id) = all.get(&slot).map(|s| (Rc::clone(&s.signal), s.id)).unwrap_or_default();
        let (unit, start) = self.auto_unit(tab.id.row);
        Heard { id, signal, start, unit, map: self.auto_map(&tab.id), levels: self.auto_levels(&tab.id.target), color: tab.color, on: tab.on }
    }

    /// Where the pass of `id`'s curve that starts at `from` (ticks) lies in a strip `h` tall.
    fn auto_plot(&self, id: &TabId, from: f64, h: f32) -> Plot {
        let (unit, _) = self.auto_unit(id.row);
        let vp = &self.view.vp;
        let per_tick = vp.width_of(self.studio.ticks_per_bar()) / self.studio.ticks_per_bar().max(1) as f32;
        let snap = PlotSnap { from, ticks: unit, steps: self.steps_of(self.grid_of(TrackId(id.target.track))), levels: self.auto_levels(&id.target) };
        Plot {
            x: vp.x_of(0) + from as f32 * per_tick,
            y: PAD,
            w: unit as f32 * per_tick,
            h: (h - 2.0 * PAD).max(1.0),
            whole: false,
            snap: self.view.snap.then_some(snap).or(Some(PlotSnap {
                steps: crate::model::grid::Steps { n: snap.steps.cycle, ..snap.steps },
                ..snap
            })
            .filter(|s| s.levels > 0)),
            bar: Some((self.studio.ticks_per_bar() as f64 / unit).min(1.0)),
        }
    }

    // ---- edits -------------------------------------------------------------------------------

    /// Within matrix `m`: tab `id` on a row and a curve of its own, an old lane made one
    /// (`self.autos.adopt` says which goes). None, and why: there is no room, or the parameter
    /// has a curve already.
    fn auto_alone(&mut self, m: &mut Matrix, id: &TabId) -> Option<(TabId, u64)> {
        let made = if id.row.is_some() {
            auto_tabs::alone(m, id)
        } else if Self::auto_ready(id) {
            let strokes = self.auto_strokes(id).into_owned();
            auto_tabs::add(m, id.target.clone(), "gain shape", strokes, true).and_then(|t| Some((t.clone(), auto_tabs::curve_of(m, t.row?)?)))
        } else {
            let strokes = self.lane_strokes(&id.target);
            let lane = self.old_lanes(id.target.track).into_iter().find(|l| l.0 == id.target)?.1;
            if auto_tabs::tabs_of(m, id.target.track).iter().any(|x| x.target == id.target) {
                self.status = Some(("this parameter has a newer curve: remove that one to edit this".into(), Instant::now()));
                return None;
            }
            let name = format!("{} shape", self.param_name(&id.target));
            let tab = auto_tabs::add(m, id.target.clone(), &name, strokes, true);
            if tab.is_some() {
                self.autos.adopt = Some(Adopt { track: TrackId(id.target.track), lane });
            }
            tab.and_then(|t| Some((t.clone(), auto_tabs::curve_of(m, t.row?)?)))
        };
        if made.is_none() {
            self.report(Err("the matrix is full".into()));
        }
        made
    }

    /// The strokes of tab `id` become what `f` makes of them, one undo step named `what`.
    pub(super) fn edit_auto(&mut self, id: &TabId, what: &str, f: impl FnOnce(&[Shape]) -> Vec<Shape>) {
        let mut m = self.projects.meta.matrix.clone();
        let Some((tab, curve)) = self.auto_alone(&mut m, id) else { return };
        if let Some(c) = m.curve_mut(curve) {
            c.strokes = f(&c.strokes);
        }
        self.autos.chosen.insert(tab.target.track, Some(tab));
        self.mx.curve.selected = None;
        self.edit_matrix(what, |x| *x = m);
    }

    /// Chooses track `t`'s tab; a parameter's takes the keys.
    fn choose_auto(&mut self, t: u64, id: Option<TabId>) {
        self.finish_placing();
        self.autos.span = None;
        self.mx.curve = CurveEdit::default();
        self.mx.curve_open = id.as_ref().and_then(|x| x.row);
        match id {
            Some(id) => {
                self.autos.chosen.insert(t, Some(id));
                self.autos.track = t;
                self.view.focus = Focus::Autos;
                if !self.mx.tool.draws() && self.mx.tool != CanvasTool::Select {
                    self.mx.tool = CanvasTool::Brush;
                }
            }
            None => {
                self.autos.chosen.insert(t, None);
                if self.view.focus == Focus::Autos {
                    self.view.focus = Focus::Notes;
                }
            }
        }
    }

    /// The canvas instrument `t` is one of made the active one (its group opens).
    fn activate_group(&mut self, t: u64) {
        if let Some(i) = self.studio.instruments().iter().position(|x| x.track.0 == t)
            && i != self.studio.active
        {
            self.set_active(i);
        }
    }

    pub(super) fn autos_msg(&mut self, t: u64, m: AutoMsg) -> Task<Message> {
        let key = if t == CANVAS { CANVAS } else { self.auto_key(t) };
        match m {
            AutoMsg::Fold => {
                self.open_autos(key, !self.autos_open(key));
                // An audio track's opens on its gain, ready to draw on.
                if self.autos_open(key) && self.studio.is_audio_track(TrackId(t)) {
                    self.choose_auto(t, self.auto_chosen(t));
                }
            }
            AutoMsg::Drag(dy) => return self.drag_autos(key, dy),
            AutoMsg::DragEnd => self.view.resizing = None,
            AutoMsg::Double => {
                self.view.resizing = None;
                self.projects.set_auto_view(key, |v| v.h = None);
                self.open_autos(key, true);
            }
            AutoMsg::Tab(id) => {
                self.activate_group(t);
                if !self.autos_open(key) {
                    self.open_autos(key, true);
                }
                self.choose_auto(t, id);
            }
            AutoMsg::Hover(id) => self.autos.hover = id,
            AutoMsg::Over(true) => self.autos.over = Some(key),
            AutoMsg::Over(false) => self.autos.over = self.autos.over.filter(|k| *k != key),
            AutoMsg::Menu(open) => {
                self.autos.menu = open.then_some(t);
                self.autos.filter.clear();
                if open {
                    self.view.popup = None;
                    return super::keys::focus_in(super::keys::MAIN_ROOT, crate::ui::menu::FILTER_ID);
                }
            }
            AutoMsg::Filter(s) => self.autos.filter = s,
            AutoMsg::Add(target) => {
                self.autos.menu = None;
                self.activate_group(t);
                let strokes = auto_tabs::flat(self.target_travel(&target).unwrap_or(0.5));
                let name = format!("{} shape", self.param_name(&target));
                let mut made = None;
                self.edit_matrix("automation-add", |m| made = auto_tabs::add(m, target, &name, strokes, true));
                match made {
                    Some(tab) => {
                        self.open_autos(key, true);
                        self.choose_auto(t, Some(tab));
                    }
                    None => self.report(Err("the matrix is full".into())),
                }
            }
            AutoMsg::Enable(id, on) => {
                let mut m = self.projects.meta.matrix.clone();
                let Some((tab, _)) = self.auto_alone(&mut m, &id) else { return Task::none() };
                if let Some(r) = tab.row.and_then(|r| m.row_mut(r)) {
                    r.enabled = on;
                }
                if self.auto_chosen(t).as_ref() == Some(&id) {
                    self.autos.chosen.insert(t, Some(tab));
                }
                self.edit_matrix("automation-enable", |x| *x = m);
            }
            AutoMsg::Remove(id) => {
                if self.auto_chosen(t).as_ref() == Some(&id) {
                    self.choose_auto(t, None);
                }
                if id.target.what == What::Gain {
                    self.projects.set_auto_view(t, |v| v.no_gain = true);
                }
                if id.row.is_some() {
                    self.edit_matrix("automation-remove", |m| auto_tabs::remove(m, &id));
                } else if let Some((_, lane, _)) = self.old_lanes(t).into_iter().find(|l| l.0 == id.target) {
                    let r = self.studio.action("automation-remove", |s, k| s.clear_lane_id(k, TrackId(t), &lane));
                    self.report(r);
                }
            }
            AutoMsg::Tool(tool) => self.auto_tool(tool),
            AutoMsg::ShuffleAmount(v) => self.warp.shuffle = v,
            AutoMsg::Shuffle => {
                if let Some(id) = self.auto_chosen(t).filter(|x| matches!(x.target.what, What::TimeWarp { .. })) {
                    self.warp_shuffle(t, &id);
                }
            }
            AutoMsg::Input(i) => self.auto_input(t, i),
        }
        Task::none()
    }

    fn auto_tool(&mut self, t: CanvasTool) {
        if t != CanvasTool::Curve {
            self.finish_placing();
        }
        self.mx.tool = t;
        self.view.focus = Focus::Autos;
    }

    /// The header dragged: the curves' height follows (up: taller), within the room there is.
    fn drag_autos(&mut self, key: u64, dy: f32) -> Task<Message> {
        let shown = self.auto_strip_h(key);
        let r = self.view.resizing.filter(|r| r.track == key).unwrap_or_else(|| super::heights::Resize {
            track: key,
            from: (shown - HEAD_H).max(0.0),
            moved: 0.0,
            scrolls: self.lanes_scroll.get(),
        });
        let r = super::heights::Resize { moved: r.moved - dy, ..r };
        self.view.resizing = Some(r);
        self.autos.strip_gives.remove(&key);
        if !self.autos_open(key) {
            self.open_autos(key, true);
        }
        let mut h = (r.from + r.moved).clamp(BODY_MIN, BODY_MAX);
        self.projects.set_auto_view(key, |v| v.h = Some(h));
        let over = self.lanes_natural_h() - self.lanes_room(self.editors_h.get());
        if !r.scrolls && self.editors_h.get() > 0.0 && over > super::fit_lanes::SLACK {
            h = (h - over).max(BODY_MIN.max(r.from.min(h)));
            self.projects.set_auto_view(key, |v| v.h = Some(h));
        }
        // In a scrolling area the bottom stays (see `heights`).
        let grew = self.auto_strip_h(key) - shown;
        if r.scrolls && key != CANVAS && grew.abs() > f32::EPSILON {
            let by = iced::widget::operation::AbsoluteOffset { x: 0.0, y: grew };
            return iced::widget::operation::scroll_by(iced::advanced::widget::Id::new(super::pad_keys::LANES), by);
        }
        Task::none()
    }

    // ---- the pointer -------------------------------------------------------------------------

    fn auto_input(&mut self, t: u64, input: StripInput) {
        match input {
            StripInput::Wheel { at, dx, dy, zoom, lines } => {
                let keep = self.view.scroll_y;
                self.wheel(at, dx, if zoom { dy } else { 0.0 }, zoom, lines);
                self.view.scroll_y = keep;
            }
            StripInput::Curve(i) => match self.auto_chosen(t) {
                Some(id) => self.auto_curve(t, &id, i),
                // "all": a click on a curve goes to its tab.
                None => {
                    if let CurveInput::Press { at, size, .. } = i {
                        let tabs = self.auto_tabs(t);
                        let heard: Vec<Heard> = tabs.iter().map(|x| self.auto_heard(x)).collect();
                        if let Some(k) = AutoStrip::nearest(&self.time_of(TrackId(t)), &heard, at, size.height, 8.0) {
                            self.choose_auto(t, Some(tabs[k].id.clone()));
                        }
                    }
                }
            },
        }
    }

    fn auto_curve(&mut self, t: u64, id: &TabId, input: CurveInput) {
        let (size, at) = match input {
            CurveInput::Press { at, size, .. }
            | CurveInput::Drag { at, size, .. }
            | CurveInput::Release { at, size }
            | CurveInput::Wheel { at, size, .. }
            | CurveInput::Context { at, size } => (size, at),
        };
        if let CurveInput::Press { mods, .. } = input {
            if self.autos.track != t || (self.mx.curve_open != id.row && self.autos.pending.is_none()) {
                self.finish_placing();
                self.mx.curve = CurveEdit::default();
                self.autos.span = None;
            }
            self.autos.track = t;
            self.view.focus = Focus::Autos;
            let ticks = self.auto_ticks(at);
            if self.mx.curve.placing.is_none() {
                self.autos.pass = self.auto_pass(id, ticks);
            }
            let plot = self.auto_plot(id, self.autos.pass, size.height);
            if self.mx.tool == CanvasTool::Select {
                let picked =
                    curve_pick(&self.auto_strokes(id), self.mx.curve.selected.filter(|_| id.row.is_none() || self.mx.curve_open == id.row), plot, at);
                if picked == crate::model::canvas::Pick::Empty {
                    // Over nothing: a span of time.
                    self.mx.curve.selected = None;
                    self.autos.span = None;
                    self.autos.span_from = Some(self.auto_snap(t, ticks, mods.alt));
                    return;
                }
            }
            self.autos.span = None;
            if self.autos.pending.is_none() && !self.auto_begin(id) {
                return;
            }
        }
        match input {
            CurveInput::Drag { at, mods, .. } if self.autos.span_from.is_some() => {
                let (from, to) = (self.autos.span_from.unwrap_or_default(), self.auto_snap(t, self.auto_ticks(at), mods.alt));
                self.autos.span = ((to - from).abs() > 0.5).then_some((from.min(to), from.max(to)));
                return;
            }
            CurveInput::Release { .. } if self.autos.span_from.take().is_some() => return,
            _ => {}
        }
        // A click that moved nothing makes nothing (see `autos_follow`); the stroke it was on
        // stays selected.
        if matches!(input, CurveInput::Release { .. })
            && self.mx.curve.drag.as_ref().is_some_and(CurveDrag::may_be_a_click)
            && let Some(p) = &self.autos.pending
            && self.projects.meta.matrix.curve(p.curve).is_some_and(|c| c.strokes == p.strokes)
        {
            let brush = matches!(self.mx.curve.drag, Some(CurveDrag::Brush(_)));
            let selected = if brush { stroke_under(&p.strokes, at, self.mx.curve.plot) } else { self.mx.curve.selected };
            self.mx.curve_open = p.was.row;
            self.mx.curve = CurveEdit { selected, ..CurveEdit::default() };
            return;
        }
        let Some(row) = self.mx.curve_open else { return };
        let Some(curve) = auto_tabs::curve_of(&self.projects.meta.matrix, row) else { return };
        let plot = self.auto_plot(&TabId { row: Some(row), ..id.clone() }, self.autos.pass, size.height);
        self.curve_input_on(curve, input, plot);
    }

    /// A press on tab `id`'s curve: it is on a row and a curve of its own from now on, live
    /// until the first stroke makes that an undo step (nothing drawn: it goes back).
    fn auto_begin(&mut self, id: &TabId) -> bool {
        let before = self.projects.meta.matrix.clone();
        let mut m = before.clone();
        let Some((tab, curve)) = self.auto_alone(&mut m, id) else { return false };
        self.mx.curve_open = tab.row;
        if m != before {
            let strokes = m.curve(curve).map(|c| c.strokes.clone()).unwrap_or_default();
            self.matrix_live(LIVE, |x| *x = m);
            self.autos.pending = Some(Pending { before, was: id.clone(), curve, strokes });
            self.autos.chosen.insert(tab.target.track, Some(tab));
        }
        true
    }

    /// The time at `at` in the arrangement (ticks).
    fn auto_ticks(&self, at: Point) -> f64 {
        self.view.vp.ticks_at(at.x).clamp(0.0, self.studio.total_ticks() as f64)
    }

    /// `ticks` on track `t`'s grid (snap on, not `free`).
    fn auto_snap(&self, t: u64, ticks: f64, free: bool) -> f64 {
        if free || !self.view.snap {
            return ticks;
        }
        (self.steps_of(self.grid_of(TrackId(t))).snap(ticks.round() as i64) as f64).clamp(0.0, self.studio.total_ticks() as f64)
    }

    /// Where the pass of `id`'s curve at `ticks` starts.
    fn auto_pass(&self, id: &TabId, ticks: f64) -> f64 {
        let (unit, start) = self.auto_unit(id.row);
        start + ((ticks - start) / unit).floor().min(((self.studio.total_ticks() as f64 - start) / unit - 1e-6).floor()) * unit
    }

    /// After every message: a press that drew nothing leaves things as they were; strips come
    /// and gone get and lose their layers.
    pub(super) fn autos_follow(&mut self) {
        let idle = self.mx.curve.drag.is_none() && self.mx.curve.placing.is_none();
        if idle && let Some(p) = self.autos.pending.take() {
            let drawn = self.projects.meta.matrix.curve(p.curve).is_some_and(|c| c.strokes != p.strokes);
            if self.mx.live == Some(LIVE) {
                self.mx.live = None;
                if !drawn {
                    self.projects.set_matrix(p.before);
                    self.apply_matrix();
                    self.autos.chosen.insert(p.was.target.track, Some(p.was));
                }
            }
            if !drawn {
                self.autos.adopt = None;
            }
        }
        let mut keys: Vec<u64> = self.lane_tracks().iter().map(|t| t.0).collect();
        keys.push(CANVAS);
        self.autos.layers.retain(|k, _| keys.contains(k));
        self.autos.shut.retain(|k| keys.contains(k));
        for k in keys {
            self.autos.layers.entry(k).or_default();
        }
        // The keys go with the strip: its tab gone, or another instrument's group open.
        let t = self.autos.track;
        if self.view.focus == Focus::Autos {
            let key = self.auto_key(t);
            let shown = key != CANVAS || self.studio.instruments().get(self.studio.active).is_some_and(|i| i.track.0 == t);
            if !shown || self.auto_chosen(t).is_none() {
                self.view.focus = Focus::Notes;
                self.autos.span = None;
            }
        }
        let rows: HashSet<u64> = self.projects.meta.matrix.rows.iter().map(|r| r.id).collect();
        self.autos.signals.borrow_mut().retain(|k, _| k >> 63 == 1 || rows.contains(k));
    }

    // ---- the keys ----------------------------------------------------------------------------

    /// The keys while a strip's tab has them. Whether it took the message.
    pub(super) fn autos_takes(&mut self, m: &Message) -> bool {
        if matches!(m, Message::Escape) && self.autos.menu.take().is_some() {
            return true;
        }
        if self.view.focus != Focus::Autos || self.view.popup.is_some() {
            return false;
        }
        let Some(id) = self.auto_chosen(self.autos.track) else { return false };
        match m {
            Message::SetCanvasTool(t) if t.draws() || *t == CanvasTool::Select => self.auto_tool(*t),
            Message::WaveKey(back) => {
                if self.mx.tool == CanvasTool::Wave {
                    self.set_wave_kind(self.view.wave_kind.cycled(*back));
                } else {
                    self.auto_tool(CanvasTool::Wave);
                }
            }
            Message::Escape => {
                let held = self.mx.curve.drag.take().is_some() | self.mx.curve.placing.take().is_some();
                if !held && self.autos.span.take().is_none() && self.mx.curve.selected.take().is_none() {
                    self.view.focus = Focus::Notes;
                }
            }
            // (Nothing being placed: the events lane may take it.)
            Message::Enter if self.mx.curve.placing.is_some() => self.finish_placing(),
            Message::SelectAll => {
                self.mx.curve.selected = None;
                self.autos.span = Some((0.0, self.studio.total_ticks() as f64));
            }
            Message::DeleteSelection => self.auto_delete(&id),
            Message::Copy => {
                self.auto_copy(&id);
            }
            Message::Cut => {
                if self.auto_copy(&id) {
                    self.auto_delete(&id);
                }
            }
            Message::Paste => self.auto_paste(&id),
            Message::Duplicate => self.auto_duplicate(&id),
            Message::Nudge(_) => {}
            _ => return false,
        }
        true
    }

    /// What is selected on tab `id` (ticks): the span, else the selected stroke's.
    fn auto_selection(&self, id: &TabId) -> Option<(f64, f64)> {
        if let Some(s) = self.autos.span {
            return Some(s);
        }
        let strokes = self.auto_strokes(id);
        let (a, b) = curve_span::extent(strokes.get(self.mx.curve.selected?)?)?;
        let (unit, _) = self.auto_unit(id.row);
        Some((self.autos.pass + a * unit, self.autos.pass + b * unit))
    }

    /// `a..b` (ticks) on the pass of `id`'s curve it starts in, in curve space.
    fn auto_in_curve(&self, id: &TabId, (a, b): (f64, f64)) -> (f64, f64) {
        let (unit, _) = self.auto_unit(id.row);
        let from = self.auto_pass(id, a);
        (((a - from) / unit).clamp(0.0, 1.0), ((b - from) / unit).clamp(0.0, 1.0))
    }

    /// Copies what is selected; whether there was anything.
    fn auto_copy(&mut self, id: &TabId) -> bool {
        let Some(sel) = self.auto_selection(id) else { return false };
        let (a, b) = self.auto_in_curve(id, sel);
        if b - a < 1e-9 {
            return false;
        }
        let bar = self.studio.ticks_per_bar();
        let off = sel.0 - super::note_clip::bar_line(sel.0 as i64, bar) as f64;
        let (unit, _) = self.auto_unit(id.row);
        let strokes = curve_span::copy(&self.auto_strokes(id), a, b);
        self.autos.clip = Some(SpanClip { off, len: (b - a) * unit, part: b - a, strokes });
        self.status = Some((format!("copied {} of automation", bars_text((b - a) * unit / bar as f64)), Instant::now()));
        true
    }

    /// The selected stroke, else the span's curve, gone.
    fn auto_delete(&mut self, id: &TabId) {
        if let Some(sel) = self.autos.span {
            let (a, b) = self.auto_in_curve(id, sel);
            self.edit_auto(id, "automation-cut", |s| curve_span::clear(s, a, b));
        } else if let Some(i) = self.mx.curve.selected {
            self.edit_auto(id, "automation-cut", |s| s.iter().enumerate().filter(|(k, _)| *k != i).map(|x| x.1.clone()).collect());
        }
    }

    /// The copied curve into the bar the playhead is in, in place of what is there.
    fn auto_paste(&mut self, id: &TabId) {
        let Some(c) = self.autos.clip.clone() else { return };
        let bar = self.studio.ticks_per_bar();
        let at = super::note_clip::bar_line(self.studio.ticks_at(self.player.position()), bar) as f64 + c.off;
        self.auto_lay(id, "automation-paste", at, &c);
    }

    /// What is selected once more right after itself, selected then.
    fn auto_duplicate(&mut self, id: &TabId) {
        let (Some(sel), kept) = (self.auto_selection(id), self.autos.clip.clone()) else { return };
        if self.auto_copy(id)
            && let Some(c) = std::mem::replace(&mut self.autos.clip, kept)
        {
            self.status = None;
            self.auto_lay(id, "automation-duplicate", sel.1, &c);
        }
    }

    fn auto_lay(&mut self, id: &TabId, what: &str, at: f64, c: &SpanClip) {
        let total = self.studio.total_ticks() as f64;
        if at >= total - 0.5 {
            self.status = Some(("no room after it".into(), Instant::now()));
            return;
        }
        let (unit, _) = self.auto_unit(id.row);
        let (a, _) = self.auto_in_curve(id, (at, at));
        let len = c.len / unit;
        let clip = crate::model::bars::scaled_strokes(&c.strokes, len / c.part.max(1e-12));
        self.edit_auto(id, what, |s| curve_span::paste(s, &clip, a, len));
        self.autos.span = Some((at, (at + c.len).min(total)));
        self.view.focus = Focus::Autos;
    }

    // ---- shown -------------------------------------------------------------------------------

    /// `over` (track `key`'s lane or grid, or the canvas) with its strip: open, under it; folded,
    /// its handle in the margin at the bottom of it (a drum grid's in a row under it), its chevron
    /// under the track header's; none while the track is `folded`. The handle is one widget in every state, a layer of its own, so a press on it
    /// outlives the strip opening.
    pub(super) fn with_auto_strip<'a>(&'a self, key: u64, over: Element<'a, Message>, folded: bool) -> Element<'a, Message> {
        let open = !folded && self.autos_open(key);
        let room = if folded { 0.0 } else { self.auto_fold_h(key) };
        let strip = match (open, key) {
            (true, CANVAS) => self.auto_canvas_lane(),
            (true, t) => self.auto_strip(TrackId(t)),
            _ => space().height(room).into(),
        };
        let base = iced::widget::column![over, strip].height(if key == CANVAS { Length::Fill } else { Length::Shrink });
        let grip = if folded { space().width(0).height(0).into() } else { super::context::object(self.auto_grip(key, open, !open && room == 0.0)) };
        let block = self.view.block(self.studio.total_ticks());
        let left = GRIP_X + self.header_indent();
        let bottom = if open {
            self.auto_body_h(key) + (HEAD_H - CELL_H) / 2.0
        } else if room > 0.0 {
            0.0
        } else {
            // (Clear of the links' strip under a piano roll's lane.)
            OVER_PAD + if key == CANVAS { 0.0 } else { self.link_strip_h(TrackId(key)) }
        };
        let pad = iced::Padding { top: 0.0, right: block.width() - block.unit(), bottom, left };
        iced::widget::stack![base, container(grip).padding(pad).align_left(Length::Fill).align_bottom(Length::Fill)].into()
    }

    /// Track `t`'s strip, open (a piano roll's, a drum or an audio track's).
    fn auto_strip(&self, t: TrackId) -> Element<'_, Message> {
        let tabs = Row::with_children(self.auto_tab_row(t.0)).spacing(2).align_y(Alignment::Center);
        self.auto_frame(t.0, t.0, tabs.into())
    }

    /// The lane under the canvas, open: a group of tabs per instrument, the active one's open.
    fn auto_canvas_lane(&self) -> Element<'_, Message> {
        let insts = self.studio.instruments();
        let inks = self.inst_inks();
        let mut groups = row![].spacing(10).align_y(Alignment::Center);
        for (i, inst) in insts.iter().enumerate() {
            let on = i == self.studio.active;
            let t = inst.track.0;
            let n = self.auto_ids(t).len();
            let color = inks.get(i).copied().unwrap_or_else(theme::text_dim);
            let mut words = row![
                theme::dot(color, 6.0),
                text(self.channel_name(crate::model::mix::Channel::Inst(i)))
                    .type_size(theme::CAPTION)
                    .color(if on { theme::text() } else { theme::text_dim() })
                    .wrapping(text::Wrapping::None)
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            if n > 0 && !on {
                words = words.push(text(n.to_string()).type_size(theme::CAPTION).color(theme::text_faint()));
            }
            let press = Message::Autos(t, AutoMsg::Tab(self.auto_chosen(t)));
            let label = button(container(words).center_y(Length::Fill)).padding([0, 6]).height(CELL_H).style(theme::trigger(false)).on_press(press);
            let mut group = row![label].spacing(2).align_y(Alignment::Center);
            if on {
                group = group.extend(self.auto_tab_row(t));
            }
            groups = groups.push(group);
        }
        let t = insts.get(self.studio.active).map_or(CANVAS, |i| i.track.0);
        self.auto_frame(CANVAS, t, groups.into())
    }

    /// A tab's curve in miniature, in `color` (fainter while it is off).
    fn auto_mini(&self, tab: &Tab, color: iced::Color) -> Mini {
        let h = self.auto_heard(tab);
        Mini { id: h.id, signal: h.signal, levels: h.levels, color: if tab.on { color } else { theme::fade(color, 0.4) } }
    }

    /// What strip `key` shows folded: a miniature of each of its curves (the canvas' lane: of
    /// each of its instruments', in their order); one with nothing drawn on it is none.
    pub(super) fn auto_minis(&self, key: u64) -> Vec<Mini> {
        let tracks = if key == CANVAS { self.studio.instruments().iter().map(|i| i.track.0).collect() } else { vec![key] };
        let ink = crate::ui::drums::row_name_ink();
        tracks.into_iter().flat_map(|t| self.auto_tabs(t)).filter(|x| !Self::auto_ready(&x.id) && !self.auto_strokes(&x.id).is_empty()).map(|x| self.auto_mini(&x, ink)).collect()
    }

    /// What strip `key`'s handle shows: its curves in miniature (folded), the dotted curve (folded
    /// with none), its word (open, or the pointer on it).
    pub(super) fn auto_grip_shows(&self, key: u64, open: bool) -> (Vec<Mini>, bool, bool) {
        let minis = if open { Vec::new() } else { self.auto_minis(key) };
        let dotted = !open && minis.is_empty();
        (minis, dotted, open || self.autos.over == Some(key))
    }

    /// A strip's handle: its chevron and what it shows; a click folds or opens it, a drag sets
    /// its height. `shaded`: over a lane, on a ground of its own.
    fn auto_grip(&self, key: u64, open: bool, shaded: bool) -> Element<'_, Message> {
        let msg = move |m: AutoMsg| Message::Autos(key, m);
        let ink = crate::ui::drums::row_name_ink();
        let (minis, dotted, word) = self.auto_grip_shows(key, open);
        let mut words = row![icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, GRIP_CHEVRON, ink)].spacing(5);
        if dotted {
            words = words.push(icon(Icon::ModCurve, 15.0, theme::text_dim()));
        } else if !minis.is_empty() {
            words = words.push(Minis { curves: minis, height: FOLD_H }.view());
        }
        if word {
            words = words.push(text(WORD).type_size(crate::ui::drums::ROW_NAME_SIZE).color(ink).wrapping(text::Wrapping::None));
        }
        let grip = button(container(words.align_y(Alignment::Center)).center_y(Length::Fill))
            .padding(iced::Padding::from([0.0, GRIP_PAD]))
            .height(if open { CELL_H } else { FOLD_H })
            .style(theme::trigger(false))
            .on_press(msg(AutoMsg::Fold));
        let id = self.lit_id(|m| *m == super::lit::Mark::Autos(key)).unwrap_or(iced::widget::Id::new(GRIP_ID));
        let grip = container(grip).id(id).style(move |_: &iced::Theme| container::Style {
            background: shaded.then(|| iced::Background::Color(theme::fade(theme::background(), 0.72))),
            border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
            ..container::Style::default()
        });
        let grip = crate::ui::drag_value::drag_value(grip, move |dy, _| msg(AutoMsg::Drag(dy)), msg(AutoMsg::DragEnd))
            .slop(super::heights::SLOP)
            .on_double(msg(AutoMsg::Double));
        crate::ui::over_grip::over_grip(grip, self.autos.over == Some(key), move |on| msg(AutoMsg::Over(on))).into()
    }

    /// `row` as a strip's header, `h` tall, in the tracks' headers' margins.
    fn auto_head<'a>(&self, row: Element<'a, Message>, h: f32) -> Element<'a, Message> {
        let block = self.view.block(self.studio.total_ticks());
        container(container(row).height(h).align_y(Alignment::Center))
            .padding(iced::Padding { left: theme::HEADER_PAD_X + self.header_indent(), right: block.width() - block.unit(), ..iced::Padding::ZERO })
            .width(block.width())
            .into()
    }

    /// "all", track `t`'s tabs, "+".
    fn auto_tab_row(&self, t: u64) -> Vec<Element<'_, Message>> {
        let msg = move |m: AutoMsg| Message::Autos(t, m);
        let chosen = self.auto_chosen(t);
        let high = CELL_H;
        let ink = theme::track_ink(self.track_color(TrackId(t)));
        let word = |s: String, on: bool, off: bool| {
            let ink = if off {
                theme::text_faint()
            } else if on {
                theme::text()
            } else {
                theme::text_dim()
            };
            text(s).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None)
        };
        // A thin line under the tab chosen.
        let lined = move |e: Element<'static, Message>, on: bool| -> Element<'static, Message> {
            let line = container(space().width(Length::Fill).height(1.0)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(if on { theme::accent() } else { iced::Color::TRANSPARENT })),
                ..container::Style::default()
            });
            iced::widget::stack![e].push(container(line).padding([0, 5]).align_bottom(Length::Fill)).into()
        };
        let tabs = self.auto_tabs(t);
        let mut out = Vec::new();
        let all = button(container(word("all".into(), chosen.is_none(), false)).center_y(Length::Fill))
            .padding([0, 7])
            .height(high)
            .style(theme::trigger(false));
        out.push(lined(all.on_press(msg(AutoMsg::Tab(None))).into(), chosen.is_none()));
        for tab in tabs {
            let on = chosen.as_ref() == Some(&tab.id);
            let hover = self.autos.hover.as_ref() == Some(&tab.id);
            // Its curve in miniature, in the track's colour (fainter while off).
            let mini = Minis { curves: vec![self.auto_mini(&tab, ink)], height: high };
            let dot = button(container(mini.view()).center(Length::Fill))
                .width(MINI_W + 6.0)
                .height(high)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press(msg(AutoMsg::Enable(tab.id.clone(), !tab.on)));
            let dot = tipped(dot.into(), if tab.on { "turn this curve off (it is kept)" } else { "turn this curve on" });
            let name = button(container(word(tab.name, on, !tab.on)).center_y(Length::Fill))
                .padding([0, 2])
                .height(high)
                .style(theme::trigger(false))
                .on_press(msg(AutoMsg::Tab(Some(tab.id.clone()))));
            let cross = icon(Icon::Close, 8.0, if hover || on { theme::text_dim() } else { iced::Color::TRANSPARENT });
            let cross = button(container(cross).center(Length::Fill))
                .width(14)
                .height(high)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press(msg(AutoMsg::Remove(tab.id.clone())));
            let cell = row![dot, name, tipped(cross.into(), "remove this curve")].align_y(Alignment::Center);
            let cell = mouse_area(cell).on_enter(msg(AutoMsg::Hover(Some(tab.id)))).on_exit(msg(AutoMsg::Hover(None)));
            out.push(lined(cell.into(), on));
        }
        let menu = self.autos.menu == Some(t);
        let plus = button(container(icon(Icon::Plus, 11.0, if menu { theme::text() } else { theme::text_dim() })).center(Length::Fill))
            .width(HEAD_H - 4.0)
            .height(high)
            .padding(0)
            .style(theme::icon_button(menu))
            .on_press(msg(AutoMsg::Menu(!menu)));
        let plus = tipped(plus.into(), "automate another parameter");
        out.push(
            crate::ui::popover::anchored(plus, menu.then(|| self.auto_menu(t)), crate::ui::popover::Align::Start, msg(AutoMsg::Menu(false))).into(),
        );
        out
    }

    /// The "+" list: what track `t` has left to automate, by where it is, a line between.
    fn auto_menu(&self, t: u64) -> Element<'_, Message> {
        let offers = self.auto_offers(t);
        let labels: Vec<String> = offers.iter().map(|o| format!("{} · {}", o.thing, o.param)).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let shown = crate::ui::menu::filter_labels(&refs, &self.autos.filter);
        let mut items = Vec::new();
        let mut dividers = Vec::new();
        let mut thing: Option<&str> = None;
        for (o, l) in offers.iter().zip(&labels).filter(|(_, l)| shown.contains(&l.as_str())).take(MOST) {
            if thing.is_some_and(|x| x != o.thing) {
                dividers.push(items.len());
            }
            thing = Some(&o.thing);
            items.push(crate::ui::menu::item(l.clone(), Message::Autos(t, AutoMsg::Add(o.target.clone())), false));
        }
        let list = if items.is_empty() {
            container(crate::ui::menu::caption("nothing of that name left")).padding([4, 10]).into()
        } else {
            // (Shorter in a small window, so the filter over it shows too.)
            let most = if self.view.window_h < 760.0 { 220.0 } else { 300.0 };
            crate::ui::menu::grouped(items, &dividers, 240.0, most)
        };
        crate::ui::menu::panel(crate::ui::menu::filtered(&self.autos.filter, |s| Message::Autos(CANVAS, AutoMsg::Filter(s)), list))
    }

    /// Strip `key` open: its header round `tabs`, and track `t`'s curves under it.
    fn auto_frame<'a>(&'a self, key: u64, t: u64, tabs: Element<'a, Message>) -> Element<'a, Message> {
        let block = self.view.block(self.studio.total_ticks());
        // (The handle lies over this room: see `with_auto_strip`.)
        let grip = space().width(theme::text_w(WORD, crate::ui::drums::ROW_NAME_SIZE) + 36.0);
        let bar = iced::widget::scrollable::Scrollbar::hidden();
        let tabs = iced::widget::scrollable(tabs).direction(iced::widget::scrollable::Direction::Horizontal(bar)).width(Length::Fill);
        let mut tools = row![].spacing(1).align_y(Alignment::Center);
        if let Some(id) = self.auto_chosen(t) {
            if let What::TimeWarp { .. } = id.target.what {
                tools = tools.push(self.warp_tools(t));
            }
            for (tool, name, _) in CANVAS_TOOLS.into_iter().filter(|x| x.0.draws() || x.0 == CanvasTool::Select) {
                let on = self.mx.tool == tool;
                let glyph = icon(tool.icon(self.view.wave_kind), 11.0, if on { theme::text() } else { theme::text_dim() });
                let b = button(container(glyph).center(Length::Fill))
                    .width(HEAD_H)
                    .height(HEAD_H - 3.0)
                    .padding(0)
                    .style(theme::tool_button(on))
                    .on_press(Message::Autos(t, AutoMsg::Tool(tool)));
                tools = tools.push(tipped(b.into(), name));
            }
        }
        let head = super::context::object(self.auto_head(row![grip, tabs, tools].spacing(6).align_y(Alignment::Center).into(), HEAD_H));
        iced::widget::column![head, self.auto_body(key, t, block.width())].into()
    }

    fn auto_body(&self, key: u64, t: u64, w: f32) -> Element<'_, Message> {
        let h = self.auto_body_h(key);
        let tabs = self.auto_tabs(t);
        let chosen = self.auto_chosen(t);
        let mine = self.view.focus == Focus::Autos && self.autos.track == t;
        let one = tabs.iter().find(|x| Some(&x.id) == chosen.as_ref());
        let heard: Vec<Heard> = tabs.iter().filter(|x| one.is_none_or(|o| o.id == x.id)).map(|x| self.auto_heard(x)).collect();
        let edited = one.map(|tab| {
            let this = mine && (self.mx.curve_open == tab.id.row);
            let pass = if mine { self.autos.pass } else { self.auto_pass(&tab.id, self.view.vp.ticks_at(GUTTER).max(0.0)) };
            let map = self.auto_map(&tab.id);
            let target = tab.id.target.clone();
            Edited {
                strokes: self.auto_strokes(&tab.id),
                plot: self.auto_plot(&tab.id, pass, h),
                selected: if this { self.mx.curve.selected } else { None },
                draft: if this { self.curve_draft() } else { None },
                color: if tab.on { tab.color } else { theme::fade(tab.color, 0.4) },
                tool: self.mx.tool,
                text: Box::new(move |d| self.target_text(&target, map.map_or(d, |(st, lo, hi)| lo + st.apply(d) * (hi - lo)))),
                label: if this { self.curve_wave_label() } else { None },
            }
        });
        let ends = one.map_or_else(Default::default, |x| match x.id.target.what {
            What::TimeWarp { .. } => ("late".into(), "early".into()),
            _ => (self.target_text(&x.id.target, 1.0), self.target_text(&x.id.target, 0.0)),
        });
        let program = AutoStrip {
            time: self.time_of(TrackId(t)),
            head: self.head(),
            heard,
            edited,
            span: self.autos.span.filter(|_| mine && one.is_some()),
            ends,
            hint: tabs.is_empty().then_some("no automation yet: + adds a parameter"),
            focused: mine,
            muted: self.studio.muted(TrackId(t)),
            layer: self.autos.layers.get(&key),
        };
        let e: Element<'_, StripInput> = iced::widget::canvas(program).width(w).height(h).into();
        e.map(move |i| Message::Autos(t, AutoMsg::Input(i)))
    }

    /// Screenshot steps (see `look`).
    pub(super) fn autos_look(&mut self, name: &str) -> Option<bool> {
        let mut it = name.strip_prefix("autos-")?.split(':');
        let (what, which) = (it.next()?, it.next()?);
        let t = match which {
            "drums" => self.studio.base_drums.0,
            "audio" => self.audio.first()?.track.0,
            "roll" => self.studio.roll_tracks().first()?.track.0,
            i => self.studio.instruments().get(i.parse::<usize>().ok()?)?.track.0,
        };
        let key = self.auto_key(t);
        let arg = it.next().unwrap_or_default();
        let tab = |a: &Self, i: &str| Some(a.auto_tabs(t).get(i.parse::<usize>().ok()?)?.id.clone());
        match what {
            // Curves on the parameters named, `autos-add:<track>:<name>,<name>…`.
            "add" => {
                for (k, n) in arg.split(',').enumerate() {
                    let target = self.auto_offers(t).into_iter().find(|o| o.param == n)?.target;
                    let k = k as f64;
                    let pts = (0..=8)
                        .map(|i| Pt::new(f64::from(i) / 8.0, 0.5 + (0.38 - 0.08 * k) * ((f64::from(i) * 0.9 + k * 1.7).sin())))
                        .collect::<Vec<_>>();
                    let strokes = vec![Shape::new(0, shapes::smooth(&pts))];
                    let name = format!("{n} shape");
                    self.edit_matrix("look-autos", |m| drop(auto_tabs::add(m, target, &name, strokes, true)));
                }
            }
            "tab" if arg == "all" => drop(self.autos_msg(t, AutoMsg::Tab(None))),
            "tab" => drop(self.autos_msg(t, AutoMsg::Tab(Some(tab(self, arg)?)))),
            "off" => drop(self.autos_msg(t, AutoMsg::Enable(tab(self, arg)?, false))),
            "menu" => drop(self.autos_msg(t, AutoMsg::Menu(true))),
            "fold" => self.open_autos(key, false),
            "open" if !self.autos_open(key) => drop(self.autos_msg(key, AutoMsg::Fold)),
            "open" => {}
            // The gain slider at a value, `autos-gain:audio:<gain>`.
            "gain" => {
                let v = arg.parse().ok()?;
                let r = self.studio.action("gain", |s, k| s.set_gain(k, TrackId(t), v));
                self.report(r);
            }
            // A shuffle on the track's time warp, or on a drum row's: `autos-shuffle:<track>:<percent>[:<row>]`.
            "shuffle" => self.warp_look(t, it.next(), arg.parse().ok()?)?,
            // Cmd d on what is selected (its key waits for the text fields' answer, which a
            // picture does not run).
            "dup" => drop(self.update(Message::Duplicate)),
            "tool" => self.auto_tool(CANVAS_TOOLS.iter().find(|c| c.1.split(' ').next() == Some(arg))?.0),
            // A span of the chosen tab, in beats: `autos-span:<track>:<from>:<to>`.
            "span" => {
                let q = self.studio.ticks_per_beat() as f64;
                self.autos.track = t;
                self.view.focus = Focus::Autos;
                self.autos.span = Some((arg.parse::<f64>().ok()? * q, it.next()?.parse::<f64>().ok()? * q));
            }
            // A wavy line brushed on the chosen tab, its handles showing.
            "brush" => {
                self.auto_tool(CanvasTool::Brush);
                let size = Size::new(self.view.block(self.studio.total_ticks()).width(), self.auto_body_h(key));
                let mods = crate::model::transform::Mods::default();
                let at = |k: i32| {
                    let x = k as f32 / 160.0;
                    let y = 0.5 - 0.36 * (x * 9.0).sin() * (1.0 - 0.45 * x) + 0.004 * (k as f32 * 2.3).sin();
                    Point::new(GUTTER + (0.04 + 0.8 * x) * (size.width - 2.0 * GUTTER), y * size.height)
                };
                let id = self.auto_chosen(t)?;
                self.auto_curve(t, &id, CurveInput::Press { at: at(0), size, double: false, mods });
                let id = self.auto_chosen(t)?;
                for k in 1..=160 {
                    self.auto_curve(t, &id, CurveInput::Drag { at: at(k), size, mods });
                }
                self.auto_curve(t, &id, CurveInput::Release { at: at(160), size });
            }
            // A line half drawn on the chosen tab.
            "draw" => {
                self.auto_tool(CanvasTool::Line);
                let size = Size::new(self.view.block(self.studio.total_ticks()).width(), self.auto_body_h(key));
                let id = self.auto_chosen(t)?;
                let at = |x: f32, y: f32| Point::new(GUTTER + x * (size.width - GUTTER) * 0.8, y * size.height);
                let mods = crate::model::transform::Mods::default();
                self.auto_curve(t, &id, CurveInput::Press { at: at(0.25, 0.7), size, double: false, mods });
                let id = self.auto_chosen(t)?;
                self.auto_curve(t, &id, CurveInput::Drag { at: at(0.6, 0.25), size, mods });
            }
            _ => return Some(false),
        }
        Some(true)
    }
}

/// Every handle's id, for where it stands.
pub(super) const GRIP_ID: &str = "automation.handle";
/// The handle's word.
const WORD: &str = "automation";
/// How tall an open header's words and buttons are.
const CELL_H: f32 = HEAD_H - 4.0;

pub(super) fn tipped<'a>(e: Element<'a, Message>, tip: &'static str) -> Element<'a, Message> {
    let tip = container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    tooltip(e, tip, tooltip::Position::Top).gap(4).into()
}

/// "2 bars", "half a bar" as a number: "0.5 bars".
fn bars_text(n: f64) -> String {
    let n = (n * 100.0).round() / 100.0;
    format!("{n} bar{}", if (n - 1.0).abs() < 1e-9 { "" } else { "s" })
}

#[cfg(test)]
pub(super) mod tests;
