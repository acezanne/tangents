//! Physics tangents in the app: the shape popup's physics section, picking a tangent's target,
//! the matrix's physics transformer, the settings as matrix targets, and the canvas' ghost
//! paths and balls (see `model::physics` for what a tangent is, `soundcraft_mix::physics` for
//! the ball).
//!
//! **The panel.** A lone selected shape's panel ends with its tangents, called its derivatives
//! there (see `shape_panel::derivatives`): each based on physics, with gravity (centre detent:
//! off), inertia, friction and attraction, on the shape's curve or a derivative of it (see `model::derive`), and its targets:
//! the shape's notes (they follow it; one tangent of a shape at most) and any controls (pick
//! mode: the next control clicked becomes a target; esc cancels). A setting that does nothing as
//! the others stand says so in its tip. Each slider drag is one undo step; adding, removing and
//! retargeting are one each.
//!
//! **Rows.** Each target of a tangent is a matrix row (`Source::Tangent`; one for all of a shape's
//! linked copies, which share the tangent): it shows in the matrix
//! window and in the control's modulation list, and has its speed, depth, gain and range like any
//! row; removing the last one there removes the tangent, unless the notes follow it (and removing
//! the tangent its rows; the panel's own removal of a target keeps the tangent). Any row
//! can carry a physics transformer of its own (the matrix window's row: "physics"), applied to
//! its source first.
//!
//! **The settings as targets.** Each setting of a tangent that is not on notes, and of a row's
//! physics transformer, is a matrix target (`What::Physics`, offered under "physics"): rows on
//! it are baked into the ball's path whenever the matrix is built (curves, shapes, takes and
//! loops over time; a controller at its value now, the path solved again when it moves).
//! A tangent's settings cannot be driven through its own ball.
//!
//! **The canvas.** The selected shape's tangents that change anything draw their ball's path
//! as a thin dashed glow in the tangent's colour; while playing every shape's do (quieter),
//! and a small glowing ball rides each path under the playhead.

use super::{Message, Tangents};
use crate::model::matrix::{self, Matrix, Row, Source, Target, What};
use crate::model::physics::{self as phys, Settings, Tangent};
use crate::model::shapes::Shape;
use crate::ui::canvas::BallPath;
use crate::ui::theme;
use iced::{Color, Element};
use soundcraft_mix::physics::{Param, Physics};

#[derive(Default)]
pub struct PhysState {
    /// The tangent whose settings are open in the shape's popup.
    pub open: Option<u64>,
    /// A slider's drag on a tangent: its gesture and the canvas mark it commits under.
    drag: Option<(String, u64)>,
    /// A bound slider held (see `bind`): its setting and where it is (travel).
    knob: Option<(u64, Param, f32)>,
    /// When the paths were last solved again for a loop tried on a setting (see
    /// [`Tangents::physics_tick`]).
    pub(super) rebaked: Option<std::time::Instant>,
    /// Pick mode is picking a target for this tangent.
    pub picking: Option<u64>,
    /// … in place of this one (its row, its place in it); none: one more.
    pub retarget: Option<(u64, usize)>,
    /// The open tangent's target whose range and gain show (its row, its place in it).
    pub target: Option<(u64, usize)>,
    /// The controllers' values the physics paths were last solved with (row, value).
    pub baked: Vec<(u64, f32)>,
    /// The open tangent's selected anchor (its handles show; see `bend`).
    pub bend_sel: Option<usize>,
    /// The open tangent's path fitted, last made (see `bend`).
    pub fits: super::bend::FitCache,
}

#[derive(Clone, Debug)]
pub enum PhysMsg {
    /// A new tangent on the lone selected shape.
    Add,
    /// A line of the panel: its tangent's settings open (again: closed).
    Open(u64),
    /// A setting of a tangent or of a row's physics transformer (by id), and the drag's end.
    Set(u64, Param, f32),
    Done,
    /// A tangent's notes target, on or off.
    Notes(u64),
    /// The curve a tangent's ball follows: the shape's own (0) or that derivative of it.
    Order(u64, u8),
    /// The target icon: pick mode for this tangent, for one more target or in place of one (its
    /// row, its place in it).
    Pick(u64, Option<(u64, usize)>),
    /// A target's range and gain shown, or folded; a target removed (the tangent stays).
    Target((u64, usize)),
    Drop((u64, usize)),
    Remove(u64),
    /// A tangent's own curve dropped: its path solved from its settings again (see `bend`).
    Reset(u64),
    /// A row's physics transformer on or off.
    Row(u64, bool),
}

/// A loop tried on a physics setting is solved again at most this often.
pub const REBAKE: std::time::Duration = std::time::Duration::from_millis(100);

/// Tangent `k`'s colour (its place on its shape).
pub fn tangent_color(k: usize) -> Color {
    const ORDER: [usize; 8] = [1, 2, 4, 3, 7, 11, 6, 14];
    theme::track_ink(theme::INSTRUMENTS[ORDER[k % ORDER.len()]])
}

/// A driven setting's source while the matrix is built.
struct Driver {
    signal: Option<Vec<f32>>,
    live: f32,
    ratio: f64,
    depth: f32,
    gain: f32,
    param: Param,
    lo: f32,
    hi: f32,
}

impl Tangents {
    /// The settings of `owner` (a tangent or a row's physics transformer), as set.
    pub fn physics_settings(&self, owner: u64) -> Option<Settings> {
        phys::find(&self.canvas.shapes, owner)
            .map(|(_, t)| t.settings)
            .or_else(|| self.projects.meta.matrix.rows.iter().find(|r| r.id == owner).and_then(Row::physics))
    }

    /// Whether `owner`'s settings are a target there is (a tangent not on notes, or a row with
    /// a physics transformer).
    pub(super) fn physics_owner_is(&self, owner: u64) -> bool {
        match phys::find(&self.canvas.shapes, owner) {
            Some((_, t)) => !t.notes,
            None => self.projects.meta.matrix.rows.iter().any(|r| r.id == owner && r.physics().is_some()),
        }
    }

    /// `owner`'s settings at each of `n` points over `passes` arrangement passes from the
    /// first, as the rows on them move them (see the module notes); None where no row does or
    /// at `depth` 1 (a driver's own physics is not driven again).
    pub(super) fn physics_drive(&self, owner: u64, base: Settings, passes: f64, n: usize, depth: u8) -> Option<Vec<Physics>> {
        if depth > 0 {
            return None;
        }
        let mut drivers = Vec::new();
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && self.source_status(&r.source).is_none()) {
            for l in &r.targets {
                let What::Physics { owner: o, param } = l.target.what else { continue };
                let Some(param) = Param::from_index(param).filter(|_| o == owner) else { continue };
                // A tangent's own row cannot drive it (its ball would chase itself).
                if r.source == (Source::Tangent { id: owner }) {
                    continue;
                }
                let st = r.standard();
                let (signal, live) = match &r.source {
                    Source::Control { .. } => (None, self.live_value(r.id).unwrap_or(0.5)),
                    _ => match self.row_signal_at(r, depth + 1) {
                        Some(s) => (Some(s), 0.0),
                        None => continue,
                    },
                };
                drivers.push(Driver { signal, live, ratio: self.row_ratio(r), depth: st.depth, gain: st.gain, param, lo: l.min, hi: l.max });
            }
        }
        // A loop tried on a setting (auto-automate, see `autoauto`): it sets it, over the rows.
        let mut tried = [None; 4];
        for (t, cell) in &self.matrix.preview {
            if let What::Physics { owner: o, param } = t.what
                && o == owner
                && let Some(slot) = tried.get_mut(usize::from(param))
            {
                *slot = Some(soundcraft_mix::live_value(cell));
            }
        }
        if drivers.is_empty() && tried.iter().all(Option::is_none) {
            return None;
        }
        let base = Param::ALL.iter().fold(base, |s, &q| match tried[usize::from(q.index())] {
            Some(t) => {
                let (lo, hi) = q.range();
                s.with(q, lo + t.clamp(0.0, 1.0) * (hi - lo))
            }
            None => s,
        });
        let base = base.physics();
        Some(
            (0..n)
                .map(|k| {
                    let p = passes * k as f64 / n.max(1) as f64;
                    let mut set = [f32::NAN; 4];
                    for d in drivers.iter().filter(|d| tried[usize::from(d.param.index())].is_none()) {
                        let v = d.signal.as_ref().map_or(d.live, |s| soundcraft_mix::sample_signal(s, p * d.ratio));
                        let x = d.lo + soundcraft_mix::mod_shape(v, d.depth, d.gain) * (d.hi - d.lo);
                        let slot = &mut set[usize::from(d.param.index())];
                        *slot = if slot.is_nan() { x } else { *slot + x - (d.lo + d.hi) / 2.0 };
                    }
                    Param::ALL.iter().fold(base, |s, &q| {
                        let t = set[usize::from(q.index())];
                        let (lo, hi) = q.range();
                        if t.is_nan() { s } else { s.with(q, lo + t.clamp(0.0, 1.0) * (hi - lo)) }
                    })
                })
                .collect(),
        )
    }

    /// Tangent `id`'s ball over one pass of the arrangement (`n` points), as its row reads it.
    pub(super) fn tangent_source(&self, id: u64, n: usize, depth: u8) -> Option<Vec<f32>> {
        let (_, t) = phys::find(&self.canvas.shapes, id)?;
        let on: Vec<&Shape> = phys::carriers(&self.canvas.shapes, id).collect();
        let beats = self.arrangement_beats();
        // Its own curve: read as drawn (no ball, nothing to drive).
        if let Some(c) = &t.curve {
            return Some(phys::curve_signal(&on, c, beats, n));
        }
        let drive = self.physics_drive(id, t.settings, 1.0, n, depth);
        let base = t.settings.physics();
        let bar = self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        Some(phys::tangent_signal(&on, t.order, (beats, bar), n, |k| drive.as_ref().map_or(base, |d| d[k])))
    }

    /// `signal` (one cycle of row `row`, `beats` long as drawn) through the row's physics
    /// transformer, if it has one.
    pub(super) fn row_physics(&self, row: &Row, signal: Vec<f32>, beats: f64, depth: u8) -> Vec<f32> {
        let Some(p) = row.physics() else { return signal };
        // The ball runs in the beats the cycle plays over (the speed squeezes or stretches it).
        let speed = matrix::speed_ratio(row.standard().speed);
        let ratio = self.row_ratio(row);
        let drive = self.physics_drive(row.id, p, 1.0 / ratio.max(1e-9), signal.len(), depth);
        let base = p.physics();
        phys::transform(&signal, beats / speed.max(1e-9), |k| drive.as_ref().map_or(base, |d| d[k]))
    }

    /// Controllers on physics settings: their values now (to solve the paths again when they
    /// move).
    fn physics_live(&self) -> Vec<(u64, f32)> {
        self.projects
            .meta
            .matrix
            .rows
            .iter()
            .filter(|r| r.enabled && r.source.control().is_some() && r.targets.iter().any(|l| matches!(l.target.what, What::Physics { .. })))
            .map(|r| (r.id, self.live_value(r.id).unwrap_or(0.5)))
            .collect()
    }

    /// Each tick: a controller on a physics setting that moved (by more than a 128th) has the
    /// paths solved again.
    /// A loop tried on a setting (auto-automate) is solved again as it moves, at most every
    /// [`REBAKE`] (so it is heard, without solving every frame).
    pub(super) fn physics_tick(&mut self) {
        let mut now = self.physics_live();
        let tried: Vec<(u64, f32)> = self
            .matrix
            .preview
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| matches!(t.what, What::Physics { .. }))
            .map(|(k, (_, c))| (u64::MAX - k as u64, soundcraft_mix::live_value(c)))
            .collect();
        let trying = !tried.is_empty();
        now.extend(tried);
        if now.is_empty() && self.phys.baked.is_empty() {
            return;
        }
        let moved =
            now.len() != self.phys.baked.len() || now.iter().zip(&self.phys.baked).any(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 1.0 / 128.0);
        let soon = trying && self.phys.rebaked.is_some_and(|t| t.elapsed() < REBAKE);
        if moved && !soon {
            self.phys.baked = now;
            self.phys.rebaked = trying.then(std::time::Instant::now);
            self.apply_matrix();
        }
    }

    /// While rows drive setting `param` of `owner`: its value at the playhead (None: none
    /// does).
    pub(super) fn physics_shown(&self, owner: u64, param: u8) -> Option<f32> {
        let p = Param::from_index(param)?;
        let on = |r: &Row| r.enabled && r.targets.iter().any(|l| l.target.what == (What::Physics { owner, param }));
        if !self.projects.meta.matrix.rows.iter().any(on) {
            return None;
        }
        const N: usize = 64;
        let base = self.physics_settings(owner)?;
        let drive = self.physics_drive(owner, base, 1.0, N, 0)?;
        let at = (self.song_beat() / self.arrangement_beats().max(1e-9)).rem_euclid(1.0);
        let k = ((at * N as f64) as usize).min(N - 1);
        Some(drive.get(k)?.get(p))
    }

    /// A bound slider on setting `p` of `owner` (see `bind`): a press to its release one
    /// gesture (a tangent's) or one live edit (a row's); a double-click resets it, the wheel
    /// steps it.
    pub(super) fn physics_knob(&mut self, owner: u64, p: Param, input: crate::ui::knob::KnobInput) {
        use crate::ui::knob::KnobInput;
        let spec = crate::model::binding::Spec::of_physics(p);
        let travel = self.physics_travel(owner, p.index()).unwrap_or(0.5);
        let set = |a: &mut Self, at: f32| a.physics_set(owner, p, spec.value(at) as f32);
        match input {
            KnobInput::Begin => {
                self.physics_msg(PhysMsg::Done);
                self.phys.knob = Some((owner, p, travel));
            }
            KnobInput::Drag { dy, fine } => {
                let from = self.phys.knob.filter(|k| k.0 == owner && k.1 == p).map_or(travel, |k| k.2);
                let at = crate::ui::fader::dragged(from, dy, fine);
                self.phys.knob = Some((owner, p, at));
                set(self, at);
            }
            KnobInput::End => {
                self.phys.knob = None;
                self.physics_msg(PhysMsg::Done);
            }
            KnobInput::Reset => {
                self.phys.knob = None;
                self.physics_set(owner, p, p.default_value());
                self.physics_msg(PhysMsg::Done);
            }
            KnobInput::Step { dir, fine } => {
                self.phys.knob = None;
                set(self, crate::ui::knob::step_of(travel, dir, fine));
                self.physics_msg(PhysMsg::Done);
            }
            KnobInput::Lane | KnobInput::Context(_) => {}
        }
    }

    /// Setting `p` of `owner` as a bound slider's axes.
    pub(super) fn physics_axes(owner: u64, p: Param) -> Vec<Vec<Target>> {
        vec![vec![Target { track: 0, what: What::Physics { owner, param: p.index() } }]]
    }

    /// The physics targets the matrix offers: each setting of every tangent not on notes and of
    /// every row's physics transformer.
    pub(super) fn physics_offers(&self) -> Vec<super::matrix::Offer> {
        let mut out = Vec::new();
        let mut push = |thing: String, owner: u64| {
            for p in Param::ALL {
                out.push(super::matrix::Offer {
                    track: "physics".into(),
                    thing: thing.clone(),
                    param: p.name().into(),
                    kind: super::matrix::Kind::Physics,
                    target: Target { track: 0, what: What::Physics { owner, param: p.index() } },
                });
            }
        };
        // Linked copies' once, on the first of them.
        let mut seen = std::collections::HashSet::new();
        for (i, s) in self.canvas.shapes.iter().enumerate() {
            for (k, t) in s.tangents.iter().enumerate().filter(|(_, t)| !t.notes && seen.insert(t.id)) {
                push(format!("{} · tangent {}", self.source_label(&Source::Shape { index: i }), k + 1), t.id);
            }
        }
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.physics().is_some()) {
            push(format!("row · {}", self.source_label(&r.source)), r.id);
        }
        out
    }

    /// A tangent's label as a matrix source: "piano · shape 2 · tangent 1".
    pub(super) fn tangent_label(&self, id: u64) -> Option<String> {
        let (i, _) = phys::find(&self.canvas.shapes, id)?;
        let k = self.canvas.shapes[i].tangents.iter().position(|t| t.id == id)?;
        Some(format!("{} · tangent {}", self.source_label(&Source::Shape { index: i }), k + 1))
    }

    /// A tangent's colour (its place on its shape).
    pub(super) fn tangent_color_of(&self, id: u64) -> Option<Color> {
        let (i, _) = phys::find(&self.canvas.shapes, id)?;
        self.canvas.shapes[i].tangents.iter().position(|t| t.id == id).map(tangent_color)
    }

    /// Where a physics setting is in its travel (0…1).
    pub(super) fn physics_travel(&self, owner: u64, param: u8) -> Option<f32> {
        let p = Param::from_index(param)?;
        let (lo, hi) = p.range();
        Some((self.physics_settings(owner)?.get(p) - lo) / (hi - lo))
    }

    /// The ball paths the canvas draws (see the module notes).
    pub(super) fn ball_paths(&self) -> Vec<BallPath> {
        let playing = self.playing();
        let mut out = Vec::new();
        for (i, s) in self.canvas.shapes.iter().enumerate() {
            let selected = self.view.shape_sel.len() == 1 && self.view.shape_sel[0] == i;
            if (!selected && !playing) || !s.tangents.iter().any(Tangent::changes) {
                continue;
            }
            // As the shape shows (its offset and scale applied), as it renders.
            let Some(s) = self.shown_shape(i) else { continue };
            for (k, t) in s.tangents.iter().enumerate().filter(|(_, t)| t.changes()) {
                if let Some(pts) = phys::path_points(&s, t) {
                    out.push(BallPath { shape: i, pts, color: tangent_color(k), selected, edited: t.curve.is_some() });
                }
            }
        }
        out
    }

    /// One setting's slider row (for a tangent or a row: `owner`).
    /// A bound slider (see `bind`): the app's lying fader, its readout, the driven value while
    /// rows (or a loop tried) move it; its lane under the shape's panel.
    pub(super) fn physics_slider(&self, owner: u64, p: Param) -> Element<'_, Message> {
        let look = super::shape_panel::stacked();
        // Where it does nothing now, its tip says why (always a tip: the tree keeps its shape).
        let tip = Some(self.physics_settings(owner).and_then(|s| phys::inert(&s, p)).unwrap_or(phys::about(p)));
        match self.binding(Self::physics_axes(owner, p), p.name(), tip) {
            Some(b) => self.bound_hslider(&b, Some(self.shape_panel_host()), look),
            None => iced::widget::Space::new().height(look.height).into(),
        }
    }

    /// A tangent's targets: the first in a word, how many more ("notes", "cutoff +2", "—").
    pub(super) fn tangent_target_word(&self, t: &Tangent) -> String {
        if t.notes {
            return match self.derivative_targets(t.id).count() {
                0 => "notes".into(),
                more => format!("notes +{more}"),
            };
        }
        let mut all = self.derivative_targets(t.id);
        let Some((_, _, l)) = all.next() else { return "—".into() };
        let word = self.target_label(&l.target).rsplit(" · ").next().unwrap_or("").to_string();
        match all.count() {
            0 => word,
            more => format!("{word} +{more}"),
        }
    }

    /// The shapes and the matrix changed together by `f` (tangent ids come from the matrix):
    /// one undo step.
    pub(super) fn physics_edit(&mut self, what: &str, f: impl FnOnce(&mut Matrix, &mut Vec<Shape>)) {
        let (mut m, mut shapes) = (self.projects.meta.matrix.clone(), self.canvas.shapes.clone());
        f(&mut m, &mut shapes);
        if m == self.projects.meta.matrix && shapes == self.canvas.shapes {
            return;
        }
        let key = self.studio.gesture(what);
        self.projects.set_matrix(m);
        let mark = self.new_mark();
        let r = self.commit(&key, mark, shapes);
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    pub(super) fn physics_msg(&mut self, m: PhysMsg) {
        match m {
            PhysMsg::Add => {
                let [i] = self.view.shape_sel.as_slice() else { return };
                let i = *i;
                let mut made = None;
                self.physics_edit("physics-add", |m, shapes| {
                    let Some(s) = shapes.get_mut(i).filter(|s| s.tangents.len() < phys::MAX_TANGENTS) else { return };
                    let id = m.next_id();
                    let notes = !s.tangents.iter().any(|t| t.notes);
                    s.tangents.push(Tangent::new(id, notes));
                    made = Some(id);
                });
                if let Some(id) = made {
                    self.open_tangent(id);
                }
            }
            PhysMsg::Open(id) => {
                // Open under the pulse or the transform, it is out of sight: shown, not folded.
                let shown = self.phys.open == Some(id) && !self.pulse_open() && !self.xf_shown();
                if shown { self.phys.open = None } else { self.open_tangent(id) }
                self.phys.bend_sel = None;
            }
            PhysMsg::Set(owner, p, v) => self.physics_set(owner, p, v),
            PhysMsg::Done => {
                if self.phys.drag.take().is_some() {
                    self.studio.end_gesture();
                }
                self.matrix_done();
            }
            PhysMsg::Notes(id) => self.physics_edit("physics-notes", |m, shapes| {
                let Some((i, t)) = phys::find(shapes, id) else { return };
                let on = !t.notes;
                for x in &mut shapes[i].tangents {
                    x.notes = if x.id == id { on } else { x.notes && !on };
                }
                // On notes: the targets on its settings go (its own rows stay, targets beside them).
                if on {
                    m.drop_physics(id);
                }
            }),
            PhysMsg::Order(id, order) => {
                self.phys.bend_sel = None;
                let order = order.min(crate::model::derive::MOST);
                self.physics_edit("derivative-curve", |_, shapes| {
                    if let Some(t) = shapes.iter_mut().flat_map(|s| s.tangents.iter_mut()).find(|t| t.id == id && (t.order != order || t.curve.is_some())) {
                        t.order = order;
                        t.curve = None;
                    }
                });
            }
            PhysMsg::Target(at) => self.phys.target = if self.phys.target == Some(at) { None } else { Some(at) },
            PhysMsg::Drop((row, n)) => {
                self.phys.target = None;
                self.physics_edit("derivative-target", |m, _| {
                    let Some(r) = m.row_mut(row).filter(|r| n < r.targets.len()) else { return };
                    r.targets.remove(n);
                    if r.targets.is_empty() {
                        m.rows.retain(|r| r.id != row);
                        m.drop_physics(row);
                    }
                });
            }
            PhysMsg::Pick(id, at) => {
                let Some((i, _)) = phys::find(&self.canvas.shapes, id) else { return };
                if self.ctx.picking.is_some() && self.phys.picking == Some(id) && self.phys.retarget == at {
                    self.ctx.picking = None;
                    self.phys.picking = None;
                    return;
                }
                self.ctx.menu = None;
                self.ctx.axes.clear();
                self.ctx.picking = Some(i);
                self.phys.picking = Some(id);
                self.phys.retarget = at;
                self.phys.open = Some(id);
            }
            PhysMsg::Remove(id) => {
                self.physics_edit("physics-remove", |_, shapes| {
                    for s in shapes.iter_mut() {
                        s.tangents.retain(|t| t.id != id);
                    }
                });
                if self.phys.open == Some(id) {
                    self.phys.open = None;
                }
            }
            PhysMsg::Reset(id) => {
                self.phys.bend_sel = None;
                self.physics_edit("physics-reset", |_, shapes| {
                    if let Some(t) = shapes.iter_mut().flat_map(|s| s.tangents.iter_mut()).find(|t| t.id == id) {
                        t.curve = None;
                    }
                });
            }
            PhysMsg::Row(id, on) => self.edit_matrix("matrix-physics", |m| {
                if let Some(r) = m.row_mut(id) {
                    r.set_physics(on.then(Settings::default));
                }
                if !on {
                    m.drop_physics(id);
                }
            }),
        }
    }

    /// A setting moved: a tangent's within one gesture until the release (its shape commits
    /// under one mark), a row's as the matrix's live edit.
    fn physics_set(&mut self, owner: u64, p: Param, v: f32) {
        if let Some((i, t)) = phys::find(&self.canvas.shapes, owner) {
            if t.settings.get(p) == v {
                return;
            }
            if self.phys.drag.is_none() {
                let key = self.studio.gesture("physics");
                let mark = self.new_mark();
                self.phys.drag = Some((key, mark));
            }
            let Some((key, mark)) = self.phys.drag.clone() else { return };
            let mut shapes = self.canvas.shapes.clone();
            if let Some(x) = shapes[i].tangents.iter_mut().find(|x| x.id == owner) {
                x.settings = x.settings.with(p, v);
            }
            let r = self.commit(&key, mark, shapes);
            self.report(r);
            self.apply_matrix();
            return;
        }
        self.matrix_live("matrix-physics", |m| {
            if let Some(r) = m.row_mut(owner)
                && let Some(s) = r.physics()
            {
                r.set_physics(Some(s.with(p, v)));
            }
        });
    }

    /// Tangent `id`'s settings open in the panel, its other parts folded (see `shape_panel`).
    fn open_tangent(&mut self, id: u64) {
        self.pulse_fold();
        self.xf_set_open(false);
        self.phys.open = Some(id);
        self.phys.target = None;
    }

    /// Pick mode for a tangent connects it: `targets` are more of its targets, a row each (one it
    /// has already is switched on), or the first stands in place of the one picked for, within the
    /// same range. Its first target takes it off the notes. One undo step. False when no tangent
    /// was being picked for.
    pub(super) fn connect_tangent(&mut self, targets: Vec<Target>) -> bool {
        let Some(id) = self.phys.picking.take() else { return false };
        let mut at = self.phys.retarget.take();
        // Its own settings cannot be its target.
        let targets: Vec<Target> = targets.into_iter().filter(|t| !matches!(t.what, What::Physics { owner, .. } if owner == id)).collect();
        if targets.is_empty() {
            self.report(Err("a tangent cannot move its own settings".into()));
            return true;
        }
        let mut full = false;
        self.physics_edit("physics-target", |m, shapes| {
            let Some((i, _)) = phys::find(shapes, id) else { return };
            let source = Source::Tangent { id };
            let first = !m.rows.iter().any(|r| r.source == source);
            for target in targets {
                let place = at.take().and_then(|(row, n)| m.row_mut(row).filter(|r| r.source == source)?.targets.get_mut(n));
                if let Some(l) = place {
                    l.target = target;
                } else if let Some(r) = m.rows.iter_mut().find(|r| r.source == source && r.targets.iter().any(|l| l.target == target)) {
                    r.enabled = true;
                } else {
                    full |= m.add_row(source.clone(), vec![target]).is_none();
                }
            }
            if let Some(x) = shapes[i].tangents.iter_mut().find(|x| x.id == id && first && !full) {
                x.notes = false;
            }
        });
        if full {
            self.report(Err(format!("{} matrix rows at most", matrix::MAX_ROWS)));
        }
        true
    }
}

/// Look steps (see `look`): `physics-shape` (a zig-zag curve melody over two bars, in view,
/// selected), `tangent:<target>:<gravity>,<inertia>,<friction>,<attraction>` (a tangent on the
/// lone selected shape with those settings, targeted as a hand would: `notes`, `none`, or
/// through pick mode `cutoff`, `volume`, `pan`, `aux-solo`), `physics-open:<n>` (its nth
/// tangent's settings open in the panel, 0: none), `derivative-math:<0…3>` (the open one on
/// that curve: the shape's own, or that derivative), `derivative-target` (its first control's range and gain open), `matrix-gain:<g>` (the
/// first matrix row's gain), `row-physics:<g>,<i>,<f>,<a>` (the first
/// matrix row given a physics transformer). False when `name` is none of them.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> bool {
    use crate::model::shapes::{Anchor, Pt};
    let numbers = |s: &str| -> Option<Settings> {
        let v: Vec<f32> = s.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
        let [g, i, f, a] = v.as_slice() else { return None };
        Some(Settings { gravity: *g, inertia: *i, friction: *f, attraction: *a })
    };
    if name == "physics-shape" {
        let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
        let (v, h) = (app.canvas_view(), app.view.roll_size.height);
        let (lo, hi) = (v.to_pt(0.0, h * 0.7).d.round(), v.to_pt(0.0, h * 0.3).d.round());
        // Two bars at least (one added to a one-bar arrangement), then over the arrangement (8
        // beats of drawing squeezed into it if it is shorter).
        if app.studio.total_ticks() < 2 * app.studio.ticks_per_bar() {
            let _ = app.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        }
        // Over the arrangement (8 beats of drawing squeezed into it if it is shorter).
        let beats = app.studio.total_ticks() as f64 / app.studio.ticks_per_beat().max(1) as f64;
        let k = (beats / 8.0).min(1.0);
        let pts = [(0.0, lo), (1.0, hi), (1.5, lo + (hi - lo) * 0.3), (2.5, hi - 1.0), (3.0, lo), (5.0, lo), (5.5, hi), (7.0, lo + (hi - lo) * 0.5)];
        let anchors = pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t * k, d))).collect();
        let mut shapes = app.canvas.shapes.clone();
        shapes.push(Shape::new(app.studio.active, anchors));
        app.edit_shapes("look", shapes);
        app.view.shape_sel = vec![app.canvas.shapes.len() - 1];
        return true;
    }
    if let Some(n) = name.strip_prefix("physics-open:") {
        let Ok(n) = n.parse::<usize>() else { return false };
        let [i] = app.view.shape_sel.as_slice() else { return false };
        app.phys.open = n.checked_sub(1).and_then(|k| app.canvas.shapes.get(*i)?.tangents.get(k)).map(|t| t.id);
        return true;
    }
    if let Some(order) = name.strip_prefix("derivative-math:") {
        let (Ok(order), Some(id)) = (order.parse::<u8>(), app.phys.open) else { return false };
        app.physics_msg(PhysMsg::Order(id, order));
        return true;
    }
    if let Some(gain) = name.strip_prefix("matrix-gain:") {
        let (Ok(gain), Some(id)) = (gain.parse::<f32>(), app.projects.meta.matrix.rows.first().map(|r| r.id)) else { return false };
        app.edit_matrix("look", |m| m.rows.iter_mut().filter(|r| r.id == id).for_each(|r| r.standard_mut().gain = gain));
        return true;
    }
    if name == "derivative-target" {
        let at = app.phys.open.and_then(|id| app.derivative_targets(id).next().map(|(r, n, _)| (r.id, n)));
        let Some(at) = at else { return false };
        app.physics_msg(PhysMsg::Target(at));
        return true;
    }
    if let Some(rest) = name.strip_prefix("row-physics:") {
        let Some(s) = numbers(rest) else { return false };
        let Some(id) = app.projects.meta.matrix.rows.first().map(|r| r.id) else { return false };
        app.physics_msg(PhysMsg::Row(id, true));
        for p in Param::ALL {
            app.physics_msg(PhysMsg::Set(id, p, s.get(p)));
        }
        app.physics_msg(PhysMsg::Done);
        return true;
    }
    let Some((target, rest)) = name.strip_prefix("tangent:").and_then(|r| r.split_once(':')) else { return false };
    let Some(s) = numbers(rest) else { return false };
    let [shape] = app.view.shape_sel.as_slice() else { return false };
    let shape = *shape;
    let _ = app.update(Message::Phys(PhysMsg::Add));
    let Some(t) = app.canvas.shapes.get(shape).and_then(|x| x.tangents.last()).cloned() else { return false };
    for p in Param::ALL {
        let _ = app.update(Message::Phys(PhysMsg::Set(t.id, p, s.get(p))));
    }
    let _ = app.update(Message::Phys(PhysMsg::Done));
    let press = |m: &str| -> Option<(Message, Message)> {
        use crate::model::mix::Channel;
        use crate::ui::knob::KnobInput;
        let inst = Channel::Inst(app.studio.active);
        Some(match m {
            "cutoff" => {
                (super::bind::inst_knob(app, "cutoff", KnobInput::Begin), super::bind::inst_knob(app, "cutoff", KnobInput::End))
            }
            "volume" => {
                (super::bind::strip_volume(app, inst, KnobInput::Begin), super::bind::strip_volume(app, inst, KnobInput::End))
            }
            "pan" => (super::bind::strip_pan(app, inst, KnobInput::Begin), super::bind::strip_pan(app, inst, KnobInput::End)),
            "aux-solo" => {
                use crate::ui::switch::SwitchInput;
                let host = Some(app.aux_solo_host());
                (super::bind::aux_switch(app, SwitchInput::Press, host.clone()), super::bind::aux_switch(app, SwitchInput::Release, host))
            }
            _ => return None,
        })
    };
    match target {
        "notes" => {
            if !app.canvas.shapes[shape].tangents.iter().any(|x| x.id == t.id && x.notes) {
                let _ = app.update(Message::Phys(PhysMsg::Notes(t.id)));
            }
        }
        "none" => {
            if t.notes {
                let _ = app.update(Message::Phys(PhysMsg::Notes(t.id)));
            }
        }
        other => {
            let Some((down, up)) = press(other) else { return false };
            let _ = app.update(Message::Phys(PhysMsg::Pick(t.id, None)));
            let _ = app.update(down);
            let _ = app.update(up);
        }
    }
    app.phys.open = Some(t.id);
    true
}

#[cfg(test)]
mod tests;
