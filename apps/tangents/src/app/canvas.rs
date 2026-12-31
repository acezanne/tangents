//! The canvas: what pointer input and keys do there, and how shapes stay in step with the notes
//! they render.
//!
//! Tools: *brush* (freehand; the stroke is simplified with Ramer–Douglas–Peucker and smoothed
//! into bezier anchors), *line* (press, drag, release), *curve* (click to place anchors, drag to
//! pull smooth handles, enter or double-click to finish, escape to cancel) and *select* (select,
//! move, edit anchors and handles, scale, rotate, skew, mirror: see `app::canvas_edit`). With
//! snap on, anchors (a brush stroke's ends) land on grid and pitch lines, and moves keep the
//! selection's start on the grid and the grabbed shape's first anchor on a line; with snap off
//! shapes are free, and only their notes are quantised.
//!
//! # Shapes, notes and undo
//!
//! The shapes are app state (saved in the tangents file); the notes they render are in the
//! engine's session, in each instrument's clip, on the rendered layer (see `studio`). Every shape
//! edit is one engine gesture that (1) replaces the rendered layer with the new rendering and
//! (2) writes a fresh *canvas mark* into the session, after keeping a snapshot of the shapes
//! (and the grid they were rendered on) under that mark. The mark makes the gesture a real undo
//! step even when the notes come out the same, and after any undo or redo the mark in the session
//! names the snapshot to show: shapes and rendered notes always travel together. A drag is one
//! gesture (one mark, one undo step). Changes that re-render without touching the shapes (key,
//! mode, metre, bars) join their own undo step; a grid change re-renders under a fresh mark, so
//! its undo brings the old grid back with the old notes.

use super::Tangents;
use super::canvas_edit::EditDrag;
use crate::model::canvas::{self, snapped};
use crate::model::grid::Grid;
use crate::model::ink;
use crate::model::notes::{DRAG_THRESHOLD, NoteKey, RULER_H};
use crate::model::render::{self, Rendered, ScaleMap};
use crate::model::settings::{self, Global, Tracks};
use crate::model::shape_xf;
use crate::model::shapes::{self, Anchor, Pt, Shape};
use crate::model::transform::Mods;
use crate::model::viewport::GUTTER;
use crate::model::wave::{self, Wave, WaveKind};
use crate::state::{CanvasTool, Editor, Focus};
use crate::studio::{Res, VELOCITY};
use crate::ui::canvas::{Caches, CanvasInput};
use iced::Point;
use std::collections::{HashMap, HashSet};

/// How far (points) a simplified brush stroke may stray from the pointer's path.
const BRUSH_TOLERANCE: f32 = 2.5;

/// Shapes as they were at one canvas mark, and the grid and tracks' own settings they were
/// rendered with.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub shapes: Vec<Shape>,
    pub grid: Grid,
    pub tracks: Tracks,
    /// The modulation matrix (see `matrix`).
    pub matrix: crate::model::matrix::Matrix,
    /// The song parts (see `sections`).
    pub sections: Vec<crate::model::sections::Section>,
    /// The chord scratchpad (see `chord_panel`).
    pub scratchpad: Vec<crate::model::chords::Abs>,
    /// The progression rows (see `super_matrix`).
    pub progressions: Vec<crate::model::progressions::Progression>,
    pub structures: Vec<crate::model::structures::Structure>,
    /// The linked copies of notes and hits (see `note_links`).
    pub note_links: Vec<crate::model::note_link::Group>,
    /// The canvas groups muted and soloed (see `groups`).
    pub group_muted: Vec<u64>,
    pub group_soloed: Vec<u64>,
    /// The chord field's transposition depth (see `model::depth`).
    pub depth: crate::model::depth::Depth,
    /// Its other settings (see `model::chord_params`).
    pub chord_set: crate::model::chord_params::Set,
}

#[derive(Clone, Debug)]
pub enum CanvasDrag {
    /// Brush: the pointer's path so far (screen points), when it was at each (seconds from
    /// the press, which was at `from`): its speed makes the stroke's thickness (`model::ink`).
    Brush {
        pts: Vec<Point>,
        times: Vec<f32>,
        from: std::time::Instant,
    },
    Line {
        from: Pt,
        to: Pt,
    },
    /// Curve tool: pulling the handles of the anchor just placed.
    Pull {
        at: Point,
    },
    /// Wave tool: the box from `from` to `to`, its cycle length (None: one cycle across the
    /// box) and the pointer (for the readout).
    Wave {
        from: Pt,
        to: Pt,
        period: Option<f64>,
        at: Point,
    },
    /// Select tool: a wave's frequency handle (or a pulse's width handle, `width`) held.
    WaveGrip {
        i: usize,
        width: bool,
        orig: Box<Shape>,
        from: Point,
        at: Point,
        gesture: Option<(String, u64)>,
    },
    /// Select tool: moving, bending or transforming shapes.
    Edit(EditDrag),
    /// Select tool: an anchor or handle of the open physics tangent's curve (see `bend`).
    Bend(super::bend::BendDrag),
    /// Select tool: a block chord's inner voice dragged up or down (see `block_voices`).
    Voice(super::block_voices::VoiceDrag),
    /// Select tool: a marquee from `from` to `to`, adding to the shapes in `base`.
    Marquee {
        from: Point,
        to: Point,
        base: Vec<usize>,
    },
    Ruler,
    /// Block chord tool: the box from `from` to `to` (see `model::block`).
    Block {
        from: Pt,
        to: Pt,
    },
    /// Knife: a press at `from`, the pointer at `to` (screen points); a click cuts there, a
    /// stroke takes out what it crosses, between note handles or (`fine`: ctrl held) between
    /// curve points (see `knife`).
    Knife {
        from: Point,
        to: Point,
        fine: bool,
    },
}

/// The canvas' state in the app.
#[derive(Default)]
pub struct CanvasState {
    /// The linked tracks' notes as the links were last in step with them, and the document's
    /// revision then (see `note_links`).
    pub link_base: Option<(crate::model::note_link::Score, u64)>,
    pub shapes: Vec<Shape>,
    pub drag: Option<CanvasDrag>,
    /// The curve being placed.
    pub curve: Option<Vec<Anchor>>,
    history: HashMap<u64, Snapshot>,
    /// The mark the shown shapes belong to, and the last one handed out.
    mark: u64,
    next_mark: u64,
    /// Every instrument's rendered notes (read at every revision).
    pub rendered: Vec<Rendered>,
    pub caches: Caches,
    /// The wheel's travel not yet a whole frequency step (see `wave_wheel`).
    wheel: f32,
    /// The variation of the random or perlin wave being drawn.
    seed: u64,
    /// The shapes' transforms as the matrix moves them (see `shape_targets`).
    pub auto: shape_xf::Automation,
    /// The shapes rendered with a loop being tried (see `shape_targets::Preview`), and whether
    /// it is to be rendered again.
    pub preview: Option<super::shape_targets::Preview>,
    pub preview_due: bool,
    /// Controllers and the hand on shapes (see `shape_live`).
    pub live: super::shape_live::LiveState,
    /// The pointer drawing near the arrangement's end (see `wrap_draw`).
    pub wrap: super::wrap_draw::WrapDraw,
    /// The note handles last worked out, and what they were worked out for (see
    /// `note_handles`).
    pub grips: std::cell::RefCell<Option<(u64, Option<super::note_handles::Shown>, super::note_handles::Removed)>>,
    /// The knife's landmarks last worked out, and what for (see `knife`).
    pub knife_marks: std::cell::RefCell<Option<(u64, crate::ui::canvas::KnifeMarks)>>,
    /// The slides' marks last worked out, and what for (see `slides`).
    pub slide_marks: std::cell::RefCell<Option<(u64, Vec<crate::model::note_grips::slide::SlideMark>)>>,
}

/// A new project's canvas shows c1 to c2 (MIDI 24 and 36), with this share of the visible height
/// as padding above and below.
pub const HOME_LO: u8 = 24;
pub const HOME_HI: u8 = 36;
const HOME_PAD: f32 = 0.1;

impl CanvasState {
    /// The canvas of a project just opened (`meta`): its shapes, under the session's mark.
    pub fn new(meta: &crate::model::project::ProjectFile, mark: u64, grid: Grid) -> CanvasState {
        let m = meta;
        let snap = Snapshot {
            shapes: m.shapes.clone(),
            grid,
            tracks: m.tracks.clone(),
            matrix: m.matrix.clone(),
            sections: m.sections.clone(),
            scratchpad: m.scratchpad.clone(),
            progressions: m.progressions.clone(),
            structures: m.structures.clone(),
            note_links: m.note_links.clone(),
            group_muted: m.group_muted.clone(),
            group_soloed: m.group_soloed.clone(),
            depth: m.chords.depth,
            chord_set: crate::model::chord_params::Set::of(&m.chords),
        };
        let mut history = HashMap::new();
        history.insert(mark, snap);
        CanvasState { shapes: m.shapes.clone(), history, mark, next_mark: mark, ..CanvasState::default() }
    }

    /// The mark the shapes shown belong to.
    pub fn mark(&self) -> u64 {
        self.mark
    }

    /// The snapshot kept under `mark`, if any.
    pub fn snapshot(&self, mark: u64) -> Option<&Snapshot> {
        self.history.get(&mark)
    }

    /// Keeps `snap` under `mark` (a state read back from the editing history).
    pub fn keep(&mut self, mark: u64, snap: Snapshot) {
        self.history.insert(mark, snap);
        self.reserve(mark);
    }

    /// Never hands out marks up to `mark` again (the history holds snapshots under them).
    pub fn reserve(&mut self, mark: u64) {
        self.next_mark = self.next_mark.max(mark);
    }
}

/// Wave `w` of shape `s` with its handle held at `p` (the shape's space): the frequency handle
/// sets the cycle (stepped by `bar`; `free`: not), the width handle a pulse's width.
pub fn gripped(s: &Shape, w: Wave, p: Pt, width: bool, free: bool, bar: f64) -> Wave {
    let t = drawing_time(s, p);
    if width {
        Wave { width: ((t - w.t0) / w.period().min(w.span())).clamp(0.02, 0.98), ..w }
    } else {
        let raw = (t - w.t0).max(w.span() / wave::MAX_CYCLES);
        w.with_period(if free { raw } else { wave::ladder_period(raw, bar) })
    }
}

/// The time in a shape's drawing under canvas point `p`: through its envelope's middle line
/// when it is distorted (where the frequency handle is dragged).
pub fn drawing_time(s: &Shape, p: Pt) -> f64 {
    let Some(e) = &s.env else { return p.t };
    let q = e.quad;
    let (left, right) = (q[0].lerp(q[3], 0.5), q[1].lerp(q[2], 0.5));
    let u = if (right.t - left.t).abs() < 1e-9 { 0.0 } else { (p.t - left.t) / (right.t - left.t) };
    e.src[0] + u * (e.src[1] - e.src[0])
}

/// The notes `shapes` render to in `studio`'s length: each instrument's in its own key, scale
/// and grid (`tracks`' overrides, else the project's key and grid `g`).
pub fn render_for(studio: &crate::studio::Studio, shapes: &[Shape], g: Grid, tracks: &Tracks) -> Vec<Rendered> {
    render_moving(studio, shapes, g, tracks, &shape_xf::Automation::new())
}

/// [`render_for`] with the shapes' transforms moving as `auto` has them (see `shape_targets`).
pub fn render_moving(studio: &crate::studio::Studio, shapes: &[Shape], g: Grid, tracks: &Tracks, auto: &shape_xf::Automation) -> Vec<Rendered> {
    let (root, mode) = studio.key();
    let global = Global { root, mode, grid: g, swing: 0.0 };
    let (bar, total) = (studio.ticks_per_bar(), studio.total_ticks());
    let mut out = Vec::new();
    for (i, inst) in studio.instruments().iter().enumerate() {
        // A shape with a notes tangent plays its ball (see `model::physics`).
        // Modulation curves play no notes (they are the matrix's sources), nor do shapes whose
        // notes are off (`Shape::silent`; where they are sent they play, see `sends`).
        // Shapes a code pattern samples (`x`) are curves only: they render no notes themselves.
        if !shapes.iter().any(|s| s.inst == i && !s.mod_curve) || super::pattern::follows_shapes(tracks, inst.track) {
            continue;
        }
        let own = settings::of(tracks, inst.track.0);
        let e = own.effective(&global);
        let (scale, steps) = (ScaleMap::new(e.root, &e.mode), e.grid.steps_in(bar));
        // Each shape as its offset and scale have it (see `model::shape_xf`), in this scale.
        let k = shape_xf::per_semitone(scale.len());
        // Shapes whose smooth, simplify, steps or roll the matrix moves render on their own,
        // version by version (see [`reshaped_notes`]).
        let reshaped = |s: &&Shape| auto.get(&s.id).is_some_and(shape_xf::Moving::reshapes);
        let mine: Vec<Shape> = shapes
            .iter()
            .filter(|s| s.inst == i && !s.mod_curve && !s.silent && !reshaped(s))
            .map(|s| crate::model::physics::played(&shape_xf::applied_moving(s, auto.get(&s.id), k)).into_owned())
            .collect();
        let to: HashMap<NoteKey, NoteKey> = own.detail.iter().flat_map(|d| d.0.iter().map(|x| (x.at(), x.key()))).collect();
        // Shapes whose ink shows render on their own: their notes changed by it (see
        // `model::ink`), but for those a track's detail names (it has them as they were set).
        // Block chords play their own notes (see `model::block`).
        let (blocks, mine): (Vec<Shape>, Vec<Shape>) = mine.into_iter().partition(|s| s.block.is_some());
        let (inked, plain): (Vec<Shape>, Vec<Shape>) = mine.into_iter().partition(|s| s.ink.as_ref().is_some_and(|i| i.shows()));
        let notes = render::render(&plain, &scale, steps, total);
        let mut seen: HashSet<NoteKey> = notes.iter().map(|r| r.key).collect();
        out.extend(notes.into_iter().map(|r| Rendered { inst: r.inst, key: to.get(&r.key).copied().unwrap_or(r.key) }));
        for s in &inked {
            let keys = render::render(std::slice::from_ref(s), &scale, steps, total).into_iter().map(|r| r.key).filter(|k| seen.insert(*k));
            let (named, free): (Vec<NoteKey>, Vec<NoteKey>) = keys.partition(|k| to.contains_key(k));
            let expressed = ink::express(s, &free, total);
            out.extend(named.iter().filter_map(|k| to.get(k)).chain(&expressed).map(|key| Rendered { inst: s.inst, key: *key }));
        }
        for s in &blocks {
            let Some(b) = &s.block else { continue };
            let keys = b.notes(&scale, steps, total).into_iter().filter(|k| seen.insert(*k));
            out.extend(keys.map(|k| Rendered { inst: s.inst, key: to.get(&k).copied().unwrap_or(k) }).collect::<Vec<_>>());
        }
        for s in shapes.iter().filter(|s| s.inst == i && !s.mod_curve).filter(reshaped) {
            let Some(m) = auto.get(&s.id) else { continue };
            let keys = reshaped_notes(s, m, &scale, steps, total, k).into_iter().filter(|k| seen.insert(*k));
            out.extend(keys.map(|k| Rendered { inst: s.inst, key: to.get(&k).copied().unwrap_or(k) }).collect::<Vec<_>>());
        }
    }
    out.sort();
    out
}

/// The notes of shape `s` whose smooth, simplify, steps or roll the matrix moves (`m`): each
/// version of it ([`shape_xf::Moving::versions`]) rendered as the shape would be, a note kept
/// from the version its start (as drawn, see [`shape_xf::base_time`]) falls in: each note takes
/// the values at its start, as the transform's do.
fn reshaped_notes(s: &Shape, m: &shape_xf::Moving, scale: &ScaleMap, steps: crate::model::grid::Steps, total: i64, k: f64) -> Vec<NoteKey> {
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let mut out = Vec::new();
    for (key, v) in m.versions(s).into_iter().filter(|(_, v)| !v.silent) {
        let p = crate::model::physics::played(&shape_xf::applied_moving(&v, Some(m), k)).into_owned();
        let notes = match &p.block {
            Some(b) => b.notes(scale, steps, total),
            None => {
                let keys: Vec<NoteKey> = render::render(std::slice::from_ref(&p), scale, steps, total).into_iter().map(|r| r.key).collect();
                if p.ink.as_ref().is_some_and(|i| i.shows()) { ink::express(&p, &keys, total) } else { keys }
            }
        };
        out.extend(notes.into_iter().filter(|n| m.version_at(shape_xf::base_time(s, Some(m), n.start as f64 / q)) == key));
    }
    out
}

/// Within a gesture that rendered: the rendered notes a track's detail names take its
/// velocities (see `TrackSettings::detail`; the others keep theirs).
pub fn set_detail_velocities(studio: &mut crate::studio::Studio, tracks: &Tracks) -> Res<()> {
    for inst in studio.instruments() {
        if let Some(d) = settings::of(tracks, inst.track.0).detail.filter(|d| !d.0.is_empty()) {
            let v: Vec<(NoteKey, u8)> = d.0.iter().map(|x| (x.key(), x.velocity())).collect();
            studio.set_rendered_velocities(inst.clip, &v)?;
        }
    }
    Ok(())
}

/// Each shape's velocity on the notes it renders (those its own velocity has not been set on
/// note by note, see [`set_detail_velocities`], which comes first). Without one: the default.
///
/// A velocity the matrix moves: each note takes it at its start (as drawn, see
/// [`shape_xf::base_time`]).
pub fn set_shape_velocities(studio: &mut crate::studio::Studio, shapes: &[Shape], g: Grid, tracks: &Tracks, auto: &shape_xf::Automation) -> Res<()> {
    let insts = studio.instruments();
    let moving = |s: &Shape| auto.get(&s.id).is_some_and(|m| m.drives(shape_xf::Field::Velocity));
    for s in shapes.iter().filter(|s| s.velocity.is_some_and(|v| v != VELOCITY) || moving(s)) {
        let Some(inst) = insts.get(s.inst) else { continue };
        let notes = shape_notes(studio, s, g, tracks, auto);
        studio.set_rendered_velocities(inst.clip, &notes)?;
    }
    Ok(())
}

/// The notes shape `s` renders, each at the shape's velocity (see [`set_shape_velocities`]).
pub fn shape_notes(studio: &crate::studio::Studio, s: &Shape, g: Grid, tracks: &Tracks, auto: &shape_xf::Automation) -> Vec<(NoteKey, u8)> {
    let q = soundcraft_time::TICKS_PER_QUARTER as f64;
    let moving = auto.get(&s.id).filter(|m| m.drives(shape_xf::Field::Velocity));
    let own = s.velocity.unwrap_or(VELOCITY);
    render_moving(studio, std::slice::from_ref(s), g, tracks, auto)
        .into_iter()
        .map(|r| {
            let v = moving
                .and_then(|m| m.value(shape_xf::Field::Velocity, shape_xf::base_time(s, Some(m), r.key.start as f64 / q)))
                .map_or(own, |v| v.round().clamp(1.0, 127.0) as u8);
            (r.key, v.clamp(1, 127))
        })
        .collect()
}

/// The rendered notes' manual offsets as the shapes have them (see `Shape::nudge_ms`): each
/// nudged shape's notes get its offset, every other rendered note none.
pub fn set_shape_nudges(studio: &mut crate::studio::Studio, key: &str, shapes: &[Shape], g: Grid, tracks: &Tracks, auto: &shape_xf::Automation) -> Res<()> {
    let ch = crate::studio::RENDER_CHANNEL;
    for (i, inst) in studio.instruments().into_iter().enumerate() {
        let mut want: HashMap<crate::studio::NudgeId, f64> = HashMap::new();
        for s in shapes.iter().filter(|s| s.inst == i) {
            let own = s.nudge_ms.map(f64::from).and_then(soundcraft_mix::timing::kept_ms);
            // A curve's notes with offsets of their own (see `note_handles`).
            let notes = note_nudges(studio, s, g, tracks, auto);
            if own.is_none() && notes.is_empty() {
                continue;
            }
            for r in render_moving(studio, std::slice::from_ref(s), g, tracks, auto) {
                if let Some(ms) = notes.get(&r.key.start).copied().or(own) {
                    want.insert((ch, r.key.start, r.key.pitch), ms);
                }
            }
        }
        put_nudges(studio, key, inst.clip, ch, &want)?;
    }
    Ok(())
}

/// Within gesture `key`: the manual offsets of `clip`'s notes on channel `ch` become `want`.
pub fn put_nudges(
    studio: &mut crate::studio::Studio,
    key: &str,
    clip: soundcraft_engine::model::ClipId,
    ch: u8,
    want: &HashMap<crate::studio::NudgeId, f64>,
) -> Res<()> {
    let have: HashMap<crate::studio::NudgeId, f64> = studio.nudges_of(clip).into_iter().filter(|(id, _)| id.0 == ch).collect();
    let mut set: Vec<(crate::studio::NudgeId, Option<f64>)> = have.keys().filter(|id| !want.contains_key(id)).map(|id| (*id, None)).collect();
    set.extend(want.iter().filter(|(id, ms)| have.get(id) != Some(ms)).map(|(id, ms)| (*id, Some(*ms))));
    set.sort_by_key(|(id, _)| *id);
    studio.set_nudges(key, clip, &set)
}

/// The offsets (ms) curve `s`'s notes have of their own (see `model::note_grips`), by their
/// start (ticks), as it renders in `studio`.
pub fn note_nudges(studio: &crate::studio::Studio, s: &Shape, g: Grid, tracks: &Tracks, auto: &shape_xf::Automation) -> HashMap<i64, f64> {
    if !s.anchors.iter().any(|a| a.note.is_some_and(|m| m.nudge_ms.is_some())) {
        return HashMap::new();
    }
    let Some(inst) = studio.instruments().get(s.inst).map(|x| x.track) else { return HashMap::new() };
    let (root, mode) = studio.key();
    let e = settings::of(tracks, inst.0).effective(&Global { root, mode, grid: g, swing: 0.0 });
    let (scale, steps) = (ScaleMap::new(e.root, &e.mode), e.grid.steps_in(studio.ticks_per_bar()));
    let k = shape_xf::per_semitone(scale.len());
    let p = crate::model::physics::played(&shape_xf::applied_moving(s, auto.get(&s.id), k)).into_owned();
    crate::model::note_grips::grips(&p, &scale, steps, studio.total_ticks())
        .iter()
        .filter_map(|n| crate::model::note_grips::nudge_at(&p, n.from).map(f64::from).and_then(soundcraft_mix::timing::kept_ms).map(|ms| (n.key.start, ms)))
        .collect()
}

impl Tangents {
    /// The active instrument's scale (the canvas' pitch lines follow it).
    pub(super) fn scale_map(&self) -> ScaleMap {
        let (root, mode) = self.key_of_active();
        ScaleMap::new(root, &mode)
    }

    /// Grid `g`'s steps in this project's bars.
    pub(super) fn steps_of(&self, g: Grid) -> crate::model::grid::Steps {
        g.steps_in(self.studio.ticks_per_bar())
    }

    /// Degrees a semitone on the canvas (its lines follow the active instrument's scale).
    pub(super) fn per_semitone(&self) -> f64 {
        shape_xf::per_semitone(self.scale_map().len())
    }

    /// The shapes as they show (and are picked): each with its offset and scale (see
    /// `model::shape_xf`); the shapes themselves when none has one.
    pub(super) fn shown_shapes(&self) -> std::borrow::Cow<'_, [Shape]> {
        shape_xf::all_at(&self.canvas.shapes, self.shown_auto(), self.head_beats(), self.per_semitone())
    }

    /// Shape `s`'s transform as it shows: moved by the matrix, its values at the playhead.
    pub(super) fn xf_now(&self, s: &Shape) -> shape_xf::Xf {
        self.shown_auto().get(&s.id).map_or(s.xf, |m| m.at(&s.xf, self.head_beats()))
    }

    /// Shape `i` as it shows.
    pub(super) fn shown_shape(&self, i: usize) -> Option<Shape> {
        self.canvas.shapes.get(i).map(|s| shape_xf::applied_with(s, &self.xf_now(s), self.per_semitone()).into_owned())
    }

    /// The selected shapes that show away from their drawing: their drawing (the canvas draws
    /// it as a ghost).
    pub(super) fn shape_ghosts(&self) -> Vec<Shape> {
        self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).filter(|s| !self.xf_now(s).is_neutral()).cloned().collect()
    }

    /// Edits made on shapes as they showed (see [`Tangents::shown_shapes`]) carried back onto
    /// their drawing: `orig` the shapes before the edit, by index.
    pub(super) fn backed(&self, orig: &[(usize, Shape)], changed: Vec<(usize, Shape)>) -> Vec<(usize, Shape)> {
        let k = self.per_semitone();
        changed
            .into_iter()
            .map(|(i, s)| match orig.iter().find(|(j, _)| *j == i) {
                Some((_, base)) => (i, shape_xf::back_with(&s, base, &self.xf_now(base), k)),
                None => (i, s),
            })
            .collect()
    }

    pub(super) fn canvas_view(&self) -> canvas::CanvasView {
        self.view.canvas(self.scale_map().len(), self.studio.total_ticks())
    }

    /// `p` on the grid, while snap is on: the drawing tool's own grid if it has one (see
    /// `draw_aids`), else the active instrument's.
    pub(super) fn snap(&self, p: Pt) -> Pt {
        if self.view.snap { snapped(p, self.draw_steps().beats()) } else { p }
    }

    pub(super) fn canvas_input(&mut self, input: CanvasInput) {
        match input {
            CanvasInput::Press { at, mods, double } => {
                // Alt + double-click on a note handle: its note's timing back to the shape's; on a
                // shape: its timing back to automatic (see `timing`).
                if mods.alt
                    && double
                    && let Some((i, t)) = self.note_grip_under(at, mods.ctrl)
                {
                    self.timing_clear(super::timing::Item::CurveNote(i, t));
                    return;
                }
                if mods.alt
                    && double
                    && let Some(i) = self.shape_under(at)
                {
                    self.timing_clear(super::timing::Item::Shape(i));
                    return;
                }
                self.canvas_press(at, mods, double);
            }
            CanvasInput::Outside { at, dist, mods } => {
                self.margin_candidate(super::margin::Owner::Canvas, dist, super::Message::Canvas(CanvasInput::Marquee { at, mods }))
            }
            CanvasInput::Hover(i) => self.hover_item(super::margin::Owner::Canvas, i.map(super::tips::Item::Shape)),
            CanvasInput::HeadTip(on) => {
                let head = self.tips.hover.is_some_and(|h| h.1 == super::tips::Item::Head);
                if on || head {
                    self.hover_item(super::margin::Owner::Canvas, on.then_some(super::tips::Item::Head));
                }
            }
            CanvasInput::Unlink(i) => self.unlink(i),
            CanvasInput::UnlinkTip(i) => match (i, self.tips.hover.map(|h| h.1)) {
                (Some(i), _) => self.hover_item(super::margin::Owner::Canvas, Some(super::tips::Item::Scissors(i))),
                (None, Some(super::tips::Item::Scissors(_))) => self.hover_item(super::margin::Owner::Canvas, None),
                _ => {}
            },
            CanvasInput::HeadMenu { window } => {
                let ticks = self.head_ticks();
                self.open_head_menu(window, ticks);
            }
            CanvasInput::Marquee { at, mods } => {
                // Begun in the margin (see `margin`): on empty space, whatever is at `at`.
                self.view.popup = None;
                self.begin_marquee(at, mods.shift);
            }
            CanvasInput::Drag { at, mods } => self.canvas_drag(at, mods),
            CanvasInput::Release { at } => self.canvas_release(at),
            CanvasInput::Context { at, window } => {
                if matches!(self.canvas.drag, Some(CanvasDrag::Wave { .. })) {
                    // A right click while a wave is drawn drops it.
                    self.canvas.drag = None;
                    return;
                }
                self.canvas_context(at, window);
            }
            CanvasInput::Wheel { at, dx, dy, zoom, lines, mods } => {
                if self.wave_wheel(at, dy, lines, mods) {
                    return;
                }
                // Shift over a note handle: its note's accidental, not the view (see
                // `accidentals`).
                if mods.shift
                    && !mods.alt
                    && !zoom
                    && let Some((i, t)) = self.note_grip_under(at, mods.ctrl)
                {
                    self.accidental_wheel(i, t, dx, dy, !lines);
                    return;
                }
                // Alt over a note handle: its note's timing; over a shape: its timing, not the
                // view (see `timing`).
                if mods.alt
                    && !zoom
                    && let Some((i, t)) = self.note_grip_under(at, mods.ctrl)
                {
                    self.timing_wheel(super::timing::Item::CurveNote(i, t), dx, dy, !lines, mods.shift);
                    return;
                }
                if mods.alt
                    && !zoom
                    && let Some(i) = self.shape_under(at)
                {
                    self.timing_wheel(super::timing::Item::Shape(i), dx, dy, !lines, mods.shift);
                    return;
                }
                if zoom || dx.abs() > dy.abs() {
                    let keep = self.view.scroll_y;
                    self.wheel(at, dx, if zoom { dy } else { 0.0 }, zoom, lines);
                    self.view.scroll_y = keep;
                } else {
                    let max = self.canvas_view().max_scroll_y(self.view.roll_size.height);
                    self.view.canvas_scroll_y = (self.view.canvas_scroll_y + dy).clamp(0.0, max);
                }
            }
            CanvasInput::Bars(step) => self.bar_step(step),
            CanvasInput::BarsOpen(open) => self.view.bars_open = open,
            CanvasInput::Strip(i) => self.strip_input(i),
            CanvasInput::ChordOver(at) => self.chord_over(at),
            CanvasInput::Resized(size) => {
                // Taller or shorter, it shows the pitch range it showed (see `fit_lanes`).
                let old = std::mem::replace(&mut self.lane_fit.canvas_h, size.height);
                let keep = (old > RULER_H && (size.height - old).abs() > 0.25).then(|| self.canvas_span(old));
                self.view.roll_size = size;
                self.fit_if_needed();
                if self.view.new_home && size.height > RULER_H {
                    self.home_canvas(size.height);
                }
                self.view.canvas_row_h = self.canvas_row_h_now();
                if let Some(k) = keep.filter(|_| !self.view.new_home && !self.view.canvas_centre && size.height > RULER_H) {
                    self.keep_canvas_range(k, size.height);
                }
                if self.view.new_home && size.height > RULER_H {
                    self.scroll_to_home(size.height);
                }
                if self.view.canvas_centre && size.height > RULER_H {
                    self.centre_canvas();
                }
                self.clamp_view();
            }
        }
    }

    /// A new project's canvas: its own vertical factor so that the octave c1..c2 (padded by
    /// `HOME_PAD` of the visible height above and below) fills the canvas.
    fn home_canvas(&mut self, h: f32) {
        let vis = (h - RULER_H).max(1.0);
        let want = vis * (1.0 - 2.0 * HOME_PAD) / self.scale_map().len().max(1) as f32;
        let base = crate::model::canvas::row_h_for(h, self.scale_map().len()) * self.view.v_zoom;
        self.view.canvas_v = crate::app::edge_handles::clamp_canvas_v(want / base);
    }

    /// Scrolls the canvas to c1..c2 (MIDI 24..36) with its padding, once (see `home_canvas`).
    fn scroll_to_home(&mut self, h: f32) {
        let scale = self.scale_map();
        let (lo, hi) = (crate::extract::degree_of(&scale, HOME_LO), crate::extract::degree_of(&scale, HOME_HI));
        self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        self.view.new_home = false;
        self.view.canvas_centre = false;
    }

    /// Centres the canvas on the shapes (or the root octave).
    pub(super) fn centre_canvas(&mut self) {
        let h = self.view.roll_size.height;
        if h <= RULER_H {
            return;
        }
        let n = self.scale_map().len() as f64;
        let (lo, hi) = self
            .canvas
            .shapes
            .iter()
            .filter_map(Shape::bounds)
            .fold(None, |acc: Option<(f64, f64)>, (_, _, lo, hi)| Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi)))))
            .unwrap_or((-0.25 * n, 1.25 * n));
        self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        self.view.canvas_centre = false;
    }

    /// Whether one of the selection's handles is under `at`.
    fn grip_under(&self, at: Point, ctrl: bool) -> bool {
        let usable = self.editable_mask();
        let sel = &self.view.shape_sel;
        let notes = self.shown_note_grips(ctrl);
        !sel.is_empty() && crate::model::canvas::pick_notes(self.canvas_view(), &self.shown_shapes(), sel, self.view.anchor_sel, (at.x, at.y), usable, notes.as_deref()).is_grip()
    }

    fn canvas_press(&mut self, at: Point, mods: Mods, double: bool) {
        self.view.popup = None;
        self.view.focus = Focus::Notes;
        // A removed note's hollow ring (see `note_handles`): a double-click brings it back, a
        // single click does nothing (no drag, no stroke begun).
        if self.canvas.curve.is_none()
            && self.note_pick(at, mods.ctrl).is_none()
            && let Some((i, t)) = self.removed_under(at, mods.ctrl)
        {
            if double {
                self.restore_note(i, t);
            }
            return;
        }
        // The selection's handles are taken wherever they are drawn (over the ruler and the
        // pitch gutter too, see `Pick::is_grip`).
        if self.view.canvas_tool == CanvasTool::Select && self.grip_under(at, mods.ctrl) {
            self.select_press(at, mods, double);
            return;
        }
        // With a drawing tool too, a highlighted shape's note handles are taken (see
        // `note_handles`), unless ctrl is held or a curve is being placed.
        if self.view.canvas_tool != CanvasTool::Select
            && self.canvas.curve.is_none()
            && let Some(g) = self.note_pick(at, mods.ctrl)
        {
            // (A double-click on a ring: its note removed, see `note_handles`.)
            match g {
                super::canvas_edit::Grip::Note { shape, index } if double => {
                    self.remove_note(shape, index);
                }
                g => self.note_press(g, at),
            }
            return;
        }
        if at.y < RULER_H {
            if at.x >= GUTTER {
                self.canvas.drag = Some(CanvasDrag::Ruler);
                self.header_press(at);
            }
            return;
        }
        if at.x < GUTTER {
            return;
        }
        let v = self.canvas_view();
        let pt = self.wrap_clamp(v.to_pt(at.x, at.y));
        let at = self.wrap_clamp_at(at);
        match self.view.canvas_tool {
            CanvasTool::Select => self.select_press(at, mods, double),
            CanvasTool::Brush => self.canvas.drag = Some(CanvasDrag::Brush { pts: vec![at], times: vec![0.0], from: std::time::Instant::now() }),
            CanvasTool::Line => {
                let p = self.snap(pt);
                self.canvas.drag = Some(CanvasDrag::Line { from: p, to: p });
            }
            CanvasTool::Wave => {
                let p = self.snap(pt);
                self.canvas.seed = super::context::new_seed(self.canvas.seed);
                self.canvas.wheel = 0.0;
                self.canvas.drag = Some(CanvasDrag::Wave { from: p, to: p, period: None, at });
            }
            CanvasTool::Curve => {
                if double && self.canvas.curve.is_some() {
                    self.finish_curve();
                    return;
                }
                let a = Anchor::corner(self.snap(pt));
                self.canvas.curve.get_or_insert_with(Vec::new).push(a);
                self.canvas.drag = Some(CanvasDrag::Pull { at });
            }
            CanvasTool::Knife => self.canvas.drag = Some(CanvasDrag::Knife { from: at, to: at, fine: mods.ctrl }),
            CanvasTool::Block => {
                let p = self.snap(pt);
                self.canvas.drag = Some(CanvasDrag::Block { from: p, to: p });
            }
        }
        self.wrap_follow(at, mods);
    }

    pub(super) fn canvas_drag(&mut self, at: Point, mods: Mods) {
        let v = self.canvas_view();
        // Wrapping round: drawing goes on into the extension, up to its end.
        let drawing = self.drawing_stroke();
        let at = if drawing { self.wrap_clamp_at(at) } else { at };
        let pt = if drawing { self.wrap_clamp(v.to_pt(at.x, at.y)) } else { v.to_pt(at.x, at.y) };
        if drawing {
            self.wrap_follow(at, mods);
        }
        match self.canvas.drag.take() {
            Some(CanvasDrag::Ruler) => {
                self.header_drag(at.x, mods.alt);
                self.canvas.drag = Some(CanvasDrag::Ruler);
            }
            Some(CanvasDrag::Knife { from, .. }) => self.canvas.drag = Some(CanvasDrag::Knife { from, to: at, fine: mods.ctrl }),
            Some(CanvasDrag::Brush { mut pts, mut times, from }) => {
                if pts.last().is_none_or(|l| l.distance(at) >= 1.0) {
                    pts.push(at);
                    times.push(from.elapsed().as_secs_f32());
                }
                self.canvas.drag = Some(CanvasDrag::Brush { pts, times, from });
            }
            Some(CanvasDrag::Line { from, .. }) => self.canvas.drag = Some(CanvasDrag::Line { from, to: self.snap(pt) }),
            Some(CanvasDrag::Block { from, .. }) => self.canvas.drag = Some(CanvasDrag::Block { from, to: self.snap(pt) }),
            Some(CanvasDrag::Wave { from, period, .. }) => self.canvas.drag = Some(CanvasDrag::Wave { from, to: self.snap(pt), period, at }),
            Some(CanvasDrag::WaveGrip { i, width, orig, from, gesture, .. }) => {
                let gesture = self.wave_grip(i, width, &orig, from, at, mods, gesture);
                self.canvas.drag = Some(CanvasDrag::WaveGrip { i, width, orig, from, at, gesture });
            }
            Some(CanvasDrag::Pull { at: from }) => {
                if from.distance(at) >= DRAG_THRESHOLD
                    && let Some(last) = self.canvas.curve.as_mut().and_then(|c| c.last_mut())
                {
                    let h = Pt::new(pt.t - last.at.t, pt.d - last.at.d);
                    last.h_out = Some(h);
                    last.h_in = Some(Pt::new(-h.t, -h.d));
                }
                self.canvas.drag = Some(CanvasDrag::Pull { at: from });
            }
            Some(CanvasDrag::Edit(d)) => self.canvas.drag = Some(CanvasDrag::Edit(self.edit_drag(d, at, mods))),
            Some(CanvasDrag::Bend(d)) => self.canvas.drag = Some(CanvasDrag::Bend(self.bend_drag(d, at, mods))),
            Some(CanvasDrag::Voice(d)) => self.canvas.drag = Some(CanvasDrag::Voice(self.voice_drag(d, at, mods))),
            Some(CanvasDrag::Marquee { from, base, .. }) => {
                self.marquee_to(from, at, &base);
                self.canvas.drag = Some(CanvasDrag::Marquee { from, to: at, base });
            }
            None => {}
        }
    }

    fn canvas_release(&mut self, _at: Point) {
        match self.canvas.drag.take() {
            Some(CanvasDrag::Ruler) => self.header_release(),
            Some(CanvasDrag::Brush { pts, times, .. }) => self.finish_brush(&pts, &times),
            Some(CanvasDrag::Knife { from, to, fine }) => self.knife_cut(from, to, fine),
            Some(CanvasDrag::Line { from, to }) => {
                let v = self.canvas_view();
                let (a, b) = (v.to_screen(from), v.to_screen(to));
                if (a.0 - b.0).hypot(a.1 - b.1) >= DRAG_THRESHOLD {
                    self.add_shape(vec![Anchor::corner(from), Anchor::corner(to)], CanvasTool::Line);
                }
            }
            Some(CanvasDrag::Block { from, to }) => {
                let v = self.canvas_view();
                if (v.x_of(to.t) - v.x_of(from.t)).abs() >= DRAG_THRESHOLD {
                    self.add(Shape::of_block(self.studio.active, crate::model::block::Block::new(from, to)));
                }
            }
            Some(CanvasDrag::Wave { from, to, period, .. }) => {
                let v = self.canvas_view();
                if (v.x_of(to.t) - v.x_of(from.t)).abs() >= DRAG_THRESHOLD {
                    let w = self.draft_wave(from, to, period);
                    self.add(self.stamped(Shape::of_wave(self.studio.active, w), CanvasTool::Wave));
                }
            }
            Some(CanvasDrag::Edit(d)) if d.gesture.is_some() => self.studio.end_gesture(),
            Some(CanvasDrag::Bend(d)) => self.bend_release(&d),
            Some(CanvasDrag::WaveGrip { gesture: Some(_), .. }) => self.studio.end_gesture(),
            Some(CanvasDrag::Voice(d)) if d.gesture.is_some() => self.studio.end_gesture(),
            _ => {}
        }
        // A curve being placed keeps the extension until it is finished.
        if self.canvas.curve.is_none() {
            self.wrap_end();
        }
    }

    /// One beat … a bar: this project's bar in beats.
    pub(super) fn bar_beats(&self) -> f64 {
        self.studio.ticks_per_bar() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// The wave the wave tool draws from `from` to `to`, cycles `period` long (None: one cycle
    /// across). A box with no height gets two degrees each way around the pointer's line.
    pub(super) fn draft_wave(&self, from: Pt, to: Pt, period: Option<f64>) -> Wave {
        let (a, b) = if (to.d - from.d).abs() < 0.5 { (Pt::new(from.t, from.d - 2.0), Pt::new(to.t, from.d + 2.0)) } else { (from, to) };
        let w = Wave::in_box(self.view.wave_kind, a, b, 1.0, self.canvas.seed);
        // The wheel's period, else the locked one (see `draw_aids`), else one cycle across.
        period.or_else(|| self.view.draw_aids.wave_period.map(|bars| bars * self.bar_beats())).map_or(w, |p| w.with_period(p))
    }

    /// The wave tool's kind, kept in the prefs.
    pub(super) fn set_wave_kind(&mut self, k: WaveKind) {
        self.view.wave_kind = k;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.wave_kind != Some(k) {
                prefs.wave_kind = Some(k);
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// The wheel's frequency steps: while a wave is drawn, its cycles; with alt over the lone
    /// selected wave (select tool), its frequency (an undo step a notch). A mouse wheel steps a
    /// notch at a time, a trackpad every few points. False if the wheel is not for that.
    fn wave_wheel(&mut self, at: Point, dy: f32, lines: bool, mods: Mods) -> bool {
        let bar = self.bar_beats();
        let drawing = matches!(self.canvas.drag, Some(CanvasDrag::Wave { .. }));
        let target = match self.view.shape_sel.as_slice() {
            [i] if !drawing && mods.alt && self.view.canvas_tool == CanvasTool::Select => {
                let v = self.canvas_view();
                let over = self.canvas.shapes.get(*i).is_some_and(|s| {
                    s.wave.is_some()
                        && shapes::hit_test(std::slice::from_ref(s), (at.x, at.y), canvas::HIT_TOL * 2.0, move |q| v.to_screen(q)).is_some()
                });
                over.then_some(*i)
            }
            _ => None,
        };
        if !drawing && target.is_none() {
            return false;
        }
        self.canvas.wheel += dy;
        let unit = if lines { 16.0 } else { 40.0 };
        let notches = (self.canvas.wheel / unit).trunc();
        self.canvas.wheel -= notches * unit;
        // Up (the wheel away) is faster.
        let by = -(notches as i32);
        if by == 0 {
            return true;
        }
        if let Some(CanvasDrag::Wave { from, to, period, at }) = self.canvas.drag.take() {
            let now = self.draft_wave(from, to, period).period();
            self.canvas.drag = Some(CanvasDrag::Wave { from, to, period: Some(wave::stepped_period(now, bar, by)), at });
        } else if let Some(i) = target
            && let Some(s) = self.canvas.shapes.get(i).cloned()
            && let Some(w) = s.wave
        {
            let mut all = self.canvas.shapes.clone();
            all[i] = s.with_wave(w.with_period(wave::stepped_period(w.period(), bar, by)));
            self.edit_shapes("wave-frequency", all);
        }
        true
    }

    /// A wave's handle dragged to `at`: the frequency (stepped by the bar; shift: free) or the
    /// pulse width. The drag is one undo step, begun once the pointer really moves.
    #[allow(clippy::too_many_arguments)]
    fn wave_grip(
        &mut self,
        i: usize,
        width: bool,
        orig: &Shape,
        from: Point,
        at: Point,
        mods: Mods,
        gesture: Option<(String, u64)>,
    ) -> Option<(String, u64)> {
        if orig.wave.is_none() {
            return gesture;
        }
        if gesture.is_none() && from.distance(at) < DRAG_THRESHOLD {
            return None;
        }
        let gesture = gesture.or_else(|| Some((self.studio.gesture(if width { "pulse-width" } else { "wave-frequency" }), self.new_mark())));
        let v = self.canvas_view();
        // Held on the wave as it shows (see `model::shape_xf`), carried back.
        let k = self.per_semitone();
        let shown = shape_xf::applied(orig, k).into_owned();
        let Some(sw) = shown.wave else { return gesture };
        let w = gripped(&shown, sw, v.to_pt(at.x, at.y), width, mods.shift, self.bar_beats());
        if let Some((key, mark)) = &gesture {
            let (key, mark) = (key.clone(), *mark);
            self.replace(&key, mark, &[(i, shape_xf::back(&shown.with_wave(w), orig, k))]);
        }
        gesture
    }

    /// The readout by the pointer: the frequency of the wave being drawn or held.
    pub(super) fn canvas_label(&self) -> Option<(Point, String)> {
        let bar = self.bar_beats();
        match &self.canvas.drag {
            Some(CanvasDrag::Wave { from, to, period, at }) => Some((*at, wave::freq_label(&self.draft_wave(*from, *to, *period), bar))),
            Some(CanvasDrag::WaveGrip { i, width, at, .. }) => {
                let w = self.canvas.shapes.get(*i)?.wave?;
                Some((*at, if *width { format!("width {:.0} %", w.width * 100.0) } else { wave::freq_label(&w, bar) }))
            }
            Some(CanvasDrag::Voice(d)) => self.voice_label(d),
            _ => None,
        }
    }

    fn finish_brush(&mut self, pts: &[Point], times: &[f32]) {
        let v = self.canvas_view();
        let travel: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        if travel < DRAG_THRESHOLD {
            let Some(p) = pts.first() else { return };
            self.add_shape(vec![Anchor::corner(self.snap(v.to_pt(p.x, p.y)))], CanvasTool::Brush);
            return;
        }
        let shape = self.brush_shape(pts, times, true);
        self.add(self.stamped(shape, CanvasTool::Brush));
    }

    /// The shape a brush stroke along `pts` (screen points) makes: simplified within a hair of
    /// the pointer's path and curved through what is left (its ends snapped, if `snap`); that is
    /// its drawing, and it gets the brush's smoothing on top (see `model::tidy`, so the shape's
    /// own smooth back at 0 gives the drawing back). Its ink is the speed along it (`times`, in
    /// seconds; none: even), with the brush's expression and tip (see `model::ink`).
    pub(super) fn brush_shape(&self, pts: &[Point], times: &[f32], snap: bool) -> Shape {
        let v = self.canvas_view();
        let raw: Vec<(f32, f32)> = pts.iter().map(|p| (p.x, p.y)).collect();
        let mut kept: Vec<Pt> = shapes::simplify(&raw, BRUSH_TOLERANCE).into_iter().map(|(x, y)| v.to_pt(x, y)).collect();
        if snap {
            let last = kept.len().saturating_sub(1);
            for i in [0, last] {
                if let Some(p) = kept.get_mut(i) {
                    *p = self.snap(*p);
                }
            }
        }
        let aspect = v.row_h / v.vp.px_per_beat.max(1e-3);
        let ink = ink::Ink::drawn(&raw, times, self.view.brush_expression, self.view.brush_tip, aspect);
        let drawn = Shape { ink: Some(Box::new(ink)), ..Shape::new(self.studio.active, shapes::smooth(&kept)) };
        crate::model::tidy::tidy(&drawn, Some(self.view.brush_smooth), None)
    }

    /// Whether a curve is being placed (enter ends it).
    pub(super) fn curve_open(&self) -> bool {
        self.canvas.curve.is_some() || self.view.wrap_ext.is_some() || matches!(self.canvas.drag, Some(CanvasDrag::Pull { .. }))
    }

    /// Ends the curve being placed: a shape if it has two anchors or more.
    pub(super) fn finish_curve(&mut self) {
        if matches!(self.canvas.drag, Some(CanvasDrag::Pull { .. })) {
            self.canvas.drag = None;
        }
        if let Some(anchors) = self.canvas.curve.take()
            && anchors.len() >= 2
        {
            self.add_shape(anchors, CanvasTool::Curve);
        }
        self.wrap_end();
    }

    /// Escape on the canvas: drops the curve being placed, else the selected anchor, else the
    /// selection.
    pub(super) fn canvas_escape(&mut self) {
        if self.canvas.curve.take().is_some() {
            self.wrap_end();
            return;
        }
        if !self.view.point_sel.is_empty() {
            self.view.point_sel.clear();
            return;
        }
        if self.view.anchor_sel.is_none() && self.leave_group() {
            return;
        }
        if self.view.anchor_sel.take().is_none() {
            self.view.shape_sel.clear();
        }
    }

    /// Adds a shape of `anchors` drawn with `tool` (with its drawing aids, see `draw_aids`).
    fn add_shape(&mut self, anchors: Vec<Anchor>, tool: CanvasTool) {
        self.add(self.stamped(Shape::new(self.studio.active, anchors), tool));
    }

    /// Adds `shape`, selected: one undo step. Drawn on past the end, it wraps round (see
    /// `wrap_draw`): it and its copy at the start, selected together.
    fn add(&mut self, shape: Shape) {
        let mut all = self.canvas.shapes.clone();
        let made = self.wrap_drawn(shape, &all);
        let n = all.len();
        all.extend(made.iter().cloned());
        self.edit_shapes("draw-shape", all);
        self.view.shape_sel = (n..self.canvas.shapes.len()).collect();
        self.view.anchor_sel = None;
        if let Some(first) = made.first() {
            self.audition_shape(first);
        }
    }

    /// The canvas' shapes become `shapes`: one undo step.
    pub(super) fn edit_shapes(&mut self, what: &str, shapes: Vec<Shape>) {
        let key = self.studio.gesture(what);
        let mark = self.new_mark();
        let r = self.commit(&key, mark, shapes);
        self.studio.end_gesture();
        self.report(r);
    }

    /// Within gesture `key`: keeps the track settings now under `mark` (the shapes unchanged, so
    /// nothing renders again), so an undo brings back the ones before.
    pub(super) fn mark_settings(&mut self, key: &str, mark: u64) -> Res<()> {
        self.canvas.history.insert(
            mark,
            Snapshot {
                shapes: self.canvas.shapes.clone(),
                grid: self.view.grid,
                tracks: self.projects.meta.tracks.clone(),
                matrix: self.projects.meta.matrix.clone(),
                sections: self.projects.meta.sections.clone(),
                scratchpad: self.projects.meta.scratchpad.clone(),
                progressions: self.projects.meta.progressions.clone(),
                structures: self.projects.meta.structures.clone(),
                note_links: self.projects.meta.note_links.clone(),
                group_muted: self.projects.meta.group_muted.clone(),
                group_soloed: self.projects.meta.group_soloed.clone(),
                depth: self.projects.meta.chords.depth,
                chord_set: crate::model::chord_params::Set::of(&self.projects.meta.chords),
            },
        );
        self.canvas.mark = mark;
        self.studio.set_canvas_mark(key, mark)
    }

    pub(super) fn new_mark(&mut self) -> u64 {
        self.canvas.next_mark += 1;
        self.canvas.next_mark
    }

    /// Within gesture `key`: shows `shapes`, keeps them under `mark`, renders them into the
    /// engine and writes the mark (see the module notes). What it changes of a shape changes its
    /// linked copies too (see `model::link`): the one place edits go through.
    pub(super) fn commit(&mut self, key: &str, mark: u64, mut shapes: Vec<Shape>) -> Res<()> {
        crate::model::shapes::adopt_ids(&self.canvas.shapes, &mut shapes);
        let mut matrix = self.projects.meta.matrix.clone();
        crate::model::link::follow(&self.canvas.shapes, &mut shapes, &mut matrix);
        self.projects.set_matrix(matrix);
        self.commit_laid(key, mark, shapes)
    }

    /// [`Tangents::commit`] for the arrangement laid out anew (grown, turned): each shape is
    /// where `shapes` has it, its linked copies do not follow.
    pub(super) fn commit_laid(&mut self, key: &str, mark: u64, shapes: Vec<Shape>) -> Res<()> {
        // The matrix's rows on canvas shapes follow them to their new places; the tangents'
        // copies get ids and rows of their own, the gone take theirs (see `model::physics`).
        let mut matrix = self.projects.meta.matrix.clone();
        let mut shapes = shapes;
        // New shapes and copies get their ids (see `shapes::assign_ids`).
        crate::model::shapes::adopt_ids(&self.canvas.shapes, &mut shapes);
        let was: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        crate::model::shapes::assign_ids_past(&mut shapes, self.clip_ids());
        matrix.follow_shapes(&self.canvas.shapes, &shapes);
        // Rows on shapes' transforms: a copy gets its own, the gone take theirs (see
        // `shape_targets`).
        let copies: Vec<(u64, u64)> = was.iter().zip(&shapes).filter(|(w, s)| **w != 0 && **w != s.id).map(|(w, s)| (s.id, *w)).collect();
        matrix.copy_shape_rows(&copies);
        matrix.drop_shape_targets(&shapes.iter().map(|s| s.id).collect());
        crate::model::physics::keep(&mut matrix, &self.canvas.shapes, &mut shapes);
        // A group left with one shape is no more (see `model::group`).
        crate::model::group::dissolve_singles(&mut shapes);
        crate::model::link::dissolve_singles(&mut shapes);
        // Its flags go with it (a later group may get its number).
        self.projects.keep_group_flags(&crate::model::group::ids(&shapes));
        self.projects.set_matrix(matrix);
        self.canvas.history.insert(
            mark,
            Snapshot {
                shapes: shapes.clone(),
                grid: self.view.grid,
                tracks: self.projects.meta.tracks.clone(),
                matrix: self.projects.meta.matrix.clone(),
                sections: self.projects.meta.sections.clone(),
                scratchpad: self.projects.meta.scratchpad.clone(),
                progressions: self.projects.meta.progressions.clone(),
                structures: self.projects.meta.structures.clone(),
                note_links: self.projects.meta.note_links.clone(),
                group_muted: self.projects.meta.group_muted.clone(),
                group_soloed: self.projects.meta.group_soloed.clone(),
                depth: self.projects.meta.chords.depth,
                chord_set: crate::model::chord_params::Set::of(&self.projects.meta.chords),
            },
        );
        self.canvas.shapes = shapes;
        self.canvas.mark = mark;
        self.projects.set_shapes(&self.canvas.shapes);
        self.rerender(key)?;
        self.studio.set_canvas_mark(key, mark)
    }

    /// Within gesture `key`: renders the shapes into the engine again (after a change of key,
    /// metre, bars or grid).
    pub(super) fn rerender(&mut self, key: &str) -> Res<()> {
        // Shapes moved by the matrix move as it has them (see `shape_targets`).
        self.refresh_xf_automation();
        let auto = self.canvas.auto.clone();
        self.render_with(key, &auto)
    }

    /// Within gesture `key`: renders the shapes into the engine with their values moving as
    /// `auto` has them.
    pub(super) fn render_with(&mut self, key: &str, auto: &shape_xf::Automation) -> Res<()> {
        // Shapes of a muted group (or outside the soloed ones) play nothing (see `groups`).
        let shapes = crate::model::group::audible_shapes(&self.canvas.shapes, &self.projects.meta.group_muted, &self.projects.meta.group_soloed);
        let notes = render_moving(&self.studio, &shapes, self.view.grid, &self.projects.meta.tracks, auto);
        self.studio.replace_rendered(key, &notes)?;
        set_detail_velocities(&mut self.studio, &self.projects.meta.tracks)?;
        set_shape_velocities(&mut self.studio, &shapes, self.view.grid, &self.projects.meta.tracks, auto)?;
        set_shape_nudges(&mut self.studio, key, &shapes, self.view.grid, &self.projects.meta.tracks, auto)?;
        // What the matrix sends to other tracks' notes goes along (see `sends`).
        let sends = self.sends(auto);
        super::slides::set_shape_slides(&mut self.studio, key, (&shapes, &sends), self.view.grid, &self.projects.meta.tracks, auto)?;
        // Code patterns follow the shapes (`x`), the scale and the bars too.
        self.regenerate_with(key, &sends)
    }

    /// Runs `f` and a re-render as one undo step.
    pub(super) fn rendered_action(&mut self, what: &str, f: impl FnOnce(&mut crate::studio::Studio, &str) -> Res<()>) {
        let key = self.studio.gesture(what);
        let r = f(&mut self.studio, &key).and_then(|()| self.rerender(&key));
        self.studio.end_gesture();
        self.report(r);
    }

    /// A new grid. With shapes on the canvas their notes change, so it is an undo step under a
    /// fresh mark (its undo brings the old grid back too).
    pub(super) fn set_grid(&mut self, g: Grid) {
        self.view.grid = g;
        self.projects.set_grid(g);
        if !self.canvas.shapes.is_empty() {
            let shapes = self.canvas.shapes.clone();
            self.edit_shapes("grid", shapes);
        }
    }

    /// After any change of the document: when the session's canvas mark is not the one shown (an
    /// undo or redo), show the shapes (and grid) kept under it.
    pub(super) fn adopt_canvas_mark(&mut self) {
        let mark = self.studio.canvas_mark();
        if mark == self.canvas.mark {
            return;
        }
        self.canvas.mark = mark;
        if let Some(snap) = self.canvas.history.get(&mark).cloned() {
            self.canvas.shapes = snap.shapes;
            if snap.grid != self.view.grid {
                self.view.grid = snap.grid;
                self.projects.set_grid(snap.grid);
            }
            let tracks = settings::restored(&snap.tracks, &self.projects.meta.tracks);
            self.projects.set_tracks(tracks);
            self.projects.set_matrix(snap.matrix);
            self.projects.set_sections(snap.sections);
            self.projects.set_scratchpad(snap.scratchpad);
            self.projects.set_progressions(snap.progressions);
            self.projects.set_structures(snap.structures);
            // (The pens stay as they are: see `note_links`.)
            let links = crate::model::note_link::with_pens(snap.note_links, &self.projects.meta.note_links);
            self.projects.set_note_links(links);
            self.projects.set_group_flags(snap.group_muted, snap.group_soloed);
            self.projects.set_depth(snap.depth);
            let field = snap.chord_set.onto(&self.projects.meta.chords);
            self.projects.set_chords(field);
            self.projects.set_shapes(&self.canvas.shapes);
        }
        self.canvas.curve = None;
        // The moving transforms as the matrix restored has them (the engine has their notes).
        self.refresh_xf_automation();
        let n = self.canvas.shapes.len();
        self.view.shape_sel.retain(|i| *i < n);
        if let [s] = self.view.shape_sel.as_slice()
            && self.view.anchor_sel.is_some_and(|a| a < self.canvas.shapes[*s].anchors.len())
        {
            return;
        }
        self.view.anchor_sel = None;
    }

    /// The shape being drawn, for the canvas to show.
    pub(super) fn draft(&self) -> Option<Shape> {
        self.draft_shape().map(|s| self.stamped(s, self.view.canvas_tool))
    }

    fn draft_shape(&self) -> Option<Shape> {
        let inst = self.studio.active;
        let anchors = match (&self.canvas.drag, &self.canvas.curve) {
            // As it will be, smoothed, but its ends with the pointer (snapped at the release).
            (Some(CanvasDrag::Brush { pts, times, .. }), _) => return Some(self.brush_shape(pts, times, false)),
            (Some(CanvasDrag::Line { from, to }), _) => vec![Anchor::corner(*from), Anchor::corner(*to)],
            (Some(CanvasDrag::Wave { from, to, period, .. }), _) => return Some(Shape::of_wave(inst, self.draft_wave(*from, *to, *period))),
            (Some(CanvasDrag::Block { from, to }), _) => return Some(Shape::of_block(inst, crate::model::block::Block::new(*from, *to))),
            (_, Some(c)) => c.clone(),
            _ => return None,
        };
        Some(Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), wave: None, env: None, velocity: None, tidy: None, ink: None, inst, anchors, ..Default::default() })
    }

    /// Briefly plays the first note a shape renders to.
    pub(super) fn audition_shape(&mut self, shape: &Shape) {
        let notes = render_for(&self.studio, std::slice::from_ref(shape), self.view.grid, &self.projects.meta.tracks);
        if let Some(n) = notes.first()
            && let Some(inst) = self.studio.instruments().get(shape.inst)
        {
            let ch = self.studio.audition_channel(inst.track);
            self.audition.play(ch, n.key.pitch, VELOCITY, super::audition::LENGTH);
        }
    }

    /// Switches the editor between the piano roll and the canvas (a curve being placed ends).
    pub(super) fn set_editor(&mut self, e: Editor) {
        self.finish_curve();
        self.canvas.drag = None;
        self.drag = None;
        self.view.editor = e;
        self.projects.set_editor(e);
        if e == Editor::Canvas {
            // The lane is hidden there: the keys go back to the notes.
            self.view.focus = Focus::Notes;
            self.lane_drag = None;
            self.view.canvas_centre = true;
            self.centre_canvas();
        }
    }

    pub(super) fn set_canvas_tool(&mut self, t: CanvasTool) {
        if t != CanvasTool::Curve {
            self.finish_curve();
        }
        // The quick switch's toggle goes back to the last tool other than select.
        if t != CanvasTool::Select {
            self.qt.last = t;
        }
        self.view.canvas_tool = t;
        if self.view.editor != Editor::Canvas {
            self.set_editor(Editor::Canvas);
        }
    }

    /// Makes instrument `i` the active one: new shapes get it; the piano roll, synth pane and
    /// lane show it.
    pub(super) fn set_active(&mut self, i: usize) {
        self.studio.set_active(i);
        self.projects.set_active(self.studio.active);
        // The panel inspects the active instrument.
        self.view.tab = crate::model::mix::Channel::Inst(self.studio.active);
        self.projects.set_tab(self.view.tab);
        self.view.selection.clear();
        self.view.lane_selection.clear();
        self.notes = self.studio.notes();
        self.ghosts = self.studio.ghosts();
        self.refresh_lane();
        // Its key may have another number of degrees: the canvas rows fit again.
        self.clamp_view();
    }

    /// Adds an instrument (the built-in synth) and makes it active. One undo step.
    /// Removes instrument `i` and its canvas shapes (the later instruments' shapes move down
    /// with them), one undo step: an undo brings the track and its shapes back. The last
    /// instrument stays.
    pub(super) fn remove_instrument(&mut self, i: usize) {
        let all = self.studio.instruments();
        let Some(inst) = all.get(i).copied() else { return };
        if all.len() < 2 {
            self.report(Err("the last instrument stays".into()));
            return;
        }
        let name = self.studio.engine.session().track(inst.track).map(|t| t.name.to_lowercase()).unwrap_or_default();
        let shapes: Vec<Shape> = self
            .canvas
            .shapes
            .iter()
            .filter(|s| s.inst != i)
            .cloned()
            .map(|mut s| {
                if s.inst > i {
                    s.inst -= 1;
                }
                s
            })
            .collect();
        let key = self.studio.gesture("instrument-remove");
        let mark = self.new_mark();
        let r = self.studio.remove_instrument(&key, inst.track).and_then(|()| self.commit(&key, mark, shapes));
        self.studio.end_gesture();
        match r {
            Ok(()) => {
                self.view.shape_sel.clear();
                self.view.anchor_sel = None;
                self.player.update_session(self.studio.engine.session_arc());
                self.set_active(i.min(all.len() - 2));
                self.status = Some((format!("{name} removed  ·  ⌘z brings it back"), std::time::Instant::now()));
            }
            Err(e) => self.report(Err(e)),
        }
    }

    pub(super) fn add_instrument(&mut self) {
        let r = self.studio.action("instrument-add", |s, k| s.add_instrument(k));
        match r {
            Ok(i) => {
                self.studio.monitor_all();
                self.player.update_session(self.studio.engine.session_arc());
                self.set_active(i);
            }
            Err(e) => self.report(Err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::roll::tests_support::app;
    use crate::app::{Message, Tangents};
    use crate::model::grid::Grid;
    use crate::model::notes::NoteKey;
    use crate::model::shapes::Pt;
    use crate::model::transform::Mods;
    use crate::state::{CanvasTool, Editor};
    use crate::ui::canvas::CanvasInput;
    use iced::Point;

    const S: i64 = 240;

    fn canvas_app() -> Tangents {
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
        a
    }

    fn at(a: &Tangents, t: f64, d: f64) -> Point {
        let (x, y) = a.canvas_view().to_screen(Pt::new(t, d));
        Point::new(x, y)
    }

    fn stroke(a: &mut Tangents, pts: &[Point]) {
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: pts[0], mods: Mods::default(), double: false }));
        for p in &pts[1..] {
            let _ = a.update(Message::Canvas(CanvasInput::Drag { at: *p, mods: Mods::default() }));
        }
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: pts[pts.len() - 1] }));
    }

    fn rendered(a: &Tangents) -> Vec<NoteKey> {
        a.studio.rendered().into_iter().map(|r| r.key).collect()
    }

    #[test]
    fn a_line_renders_notes_and_undo_takes_shape_and_notes_together() {
        let mut a = canvas_app();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        // Slightly off the lines: snap puts it on degree 0 (c3 in c minor), beat 0 to 1.
        let (p0, p1) = (at(&a, 0.02, 0.2), at(&a, 0.98, -0.1));
        stroke(&mut a, &[p0, Point::new((p0.x + p1.x) / 2.0, p0.y), p1]);
        assert_eq!(a.canvas.shapes.len(), 1);
        assert_eq!(rendered(&a), vec![NoteKey { pitch: 48, start: 0, length: 4 * S }]);
        assert!(a.studio.notes().is_empty(), "the hand-drawn layer stays empty");
        assert_eq!(a.studio.ghosts().len(), 1);
        // A hand-drawn note on the same spot is a separate layer.
        a.studio.action("hand", |s, k| s.add_note(k, &NoteKey { pitch: 48, start: 0, length: 4 * S })).unwrap();
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes.len(), 1);
        let _ = a.update(Message::Undo);
        assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty(), "shape and notes go in one step");
        let _ = a.update(Message::Redo);
        assert_eq!(a.canvas.shapes.len(), 1);
        assert_eq!(rendered(&a).len(), 1);
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn moving_is_one_step_and_arrows_move_by_degrees_octaves_and_steps() {
        let mut a = canvas_app();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 0.0), at(&a, 1.0, 0.0));
        stroke(&mut a, &[p0, p1]);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        // Drag it up two degrees and right a beat, through several steps.
        let grab = at(&a, 0.5, 0.0);
        let path = [grab, at(&a, 0.8, 1.0), at(&a, 1.5, 2.1)];
        stroke(&mut a, &path);
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(1.0, 2.0));
        assert_eq!(rendered(&a), vec![NoteKey { pitch: 51, start: 4 * S, length: 4 * S }], "e flat: the third of c minor");
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 0.0), "the whole drag is one undo step");
        let nudge = |steps, semitones| Message::Nudge(crate::app::keys::Nudge { steps, beats: 0, semitones });
        let _ = a.update(nudge(0, 1));
        let _ = a.update(nudge(0, 12));
        let _ = a.update(nudge(1, 0));
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.25, 8.0));
        assert_eq!(rendered(&a)[0].pitch, 62, "an octave and a degree up: d4");
        let _ = a.update(Message::DeleteSelection);
        assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty());
    }

    #[test]
    fn brush_curve_and_select() {
        let mut a = canvas_app();
        // Brush: a wobbly stroke becomes a few smooth anchors.
        let pts: Vec<Point> = (0..=40).map(|i| at(&a, f64::from(i) * 0.05, (f64::from(i) * 0.3).sin() * 2.0)).collect();
        stroke(&mut a, &pts);
        assert_eq!(a.canvas.shapes.len(), 1);
        let n = a.canvas.shapes[0].anchors.len();
        assert!((3..24).contains(&n), "{n} anchors");
        assert_eq!(a.canvas.shapes[0].anchors[0].at, Pt::new(0.0, 0.0), "the ends snap");
        // Curve: two clicks and a drag, finished by a double click.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Curve));
        let c0 = at(&a, 0.0, 5.0);
        stroke(&mut a, &[c0]);
        let c1 = at(&a, 1.0, 7.0);
        stroke(&mut a, &[c1, Point::new(c1.x + 30.0, c1.y)]);
        let c2 = at(&a, 2.0, 5.0);
        stroke(&mut a, &[c2]);
        let _ = a.update(Message::Canvas(CanvasInput::Press { at: c2, mods: Mods::default(), double: true }));
        let _ = a.update(Message::Canvas(CanvasInput::Release { at: c2 }));
        assert_eq!(a.canvas.shapes.len(), 2);
        assert_eq!(a.canvas.shapes[1].anchors.len(), 3);
        assert!(a.canvas.shapes[1].anchors[1].h_out.is_some(), "the drag pulled handles");
        // Escape drops a curve in progress; enter finishes one. (Nothing selected: a press on a
        // selected shape's note handle would take that, see `note_handles`.)
        a.view.shape_sel.clear();
        stroke(&mut a, &[c0]);
        let _ = a.update(Message::Escape);
        assert!(a.canvas.curve.is_none() && a.canvas.shapes.len() == 2);
        stroke(&mut a, &[c0]);
        stroke(&mut a, &[c2]);
        let _ = a.update(Message::Enter);
        assert_eq!(a.canvas.shapes.len(), 3);
        // Select picks the shape under the pointer, or none.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Select));
        let off = at(&a, 3.5, -10.0);
        stroke(&mut a, &[off]);
        assert!(a.view.shape_sel.is_empty());
        stroke(&mut a, &[c1]);
        assert_eq!(a.view.shape_sel, vec![1]);
    }

    #[test]
    fn key_bars_and_grid_re_render_and_undo_restores_the_grid() {
        let mut a = canvas_app();
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 0.0), at(&a, 1.0, 4.0));
        stroke(&mut a, &[p0, p1]);
        assert_eq!(rendered(&a).len(), 4, "a run of sixteenths");
        let _ = a.update(Message::SetGrid(Grid { den: 8, triplet: false }));
        assert_eq!(rendered(&a).len(), 2);
        let _ = a.update(Message::Undo);
        assert_eq!(a.view.grid, Grid::default(), "the grid comes back with its notes");
        assert_eq!(rendered(&a).len(), 4);
        let _ = a.update(Message::SetRoot(2));
        assert_eq!(rendered(&a)[0].pitch, 50, "d minor");
        let _ = a.update(Message::Undo);
        assert_eq!(rendered(&a)[0].pitch, 48);
        // A long line, then the arrangement grows and shrinks (drawn with wrapping round off,
        // so it stands out past the end; see `wrap_draw`).
        a.view.wrap_off = true;
        let (p0, p1) = (at(&a, 0.0, 2.0), at(&a, 8.0, 2.0));
        stroke(&mut a, &[p0, p1]);
        assert_eq!(rendered(&a).iter().find(|n| n.pitch == 51).map(|n| n.length), Some(16 * S), "cut at the one bar");
        let _ = a.update(Message::Canvas(CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        assert_eq!(rendered(&a).iter().find(|n| n.pitch == 51).map(|n| n.length), Some(32 * S), "grows with the bars");
    }

    #[test]
    fn instruments_get_their_own_shapes_notes_and_colour() {
        let mut a = canvas_app();
        let _ = a.update(Message::AddInstrument);
        assert_eq!((a.studio.instruments().len(), a.studio.active), (2, 1));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 0.0), at(&a, 1.0, 0.0));
        stroke(&mut a, &[p0, p1]);
        assert_eq!(a.canvas.shapes[0].inst, 1);
        assert_eq!(a.studio.rendered()[0].inst, 1);
        assert_eq!(a.studio.ghosts().len(), 1);
        let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
        assert!(a.studio.ghosts().is_empty(), "the first instrument has none");
        // Undo the line and the instrument.
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.instruments().len(), 1);
        assert_eq!(a.studio.active, 0);
        assert!(a.status.is_none(), "{:?}", a.status);
    }

    #[test]
    fn shapes_and_the_editor_survive_save_and_reopen() {
        use crate::app::Projects;
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("tangents-canvas");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::AddInstrument);
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let (p0, p1) = (at(&a, 0.0, 1.0), at(&a, 2.0, 3.0));
        stroke(&mut a, &[p0, p1]);
        let notes = a.studio.rendered();
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, note) = Projects::boot(Some(Store::new(root.to_path_buf())));
        assert!(note.is_none());
        let b = Tangents::with(again, p2);
        assert_eq!(b.view.editor, Editor::Canvas);
        assert_eq!(b.canvas.shapes, a.canvas.shapes);
        assert_eq!(b.studio.rendered(), notes);
        assert_eq!((b.studio.instruments().len(), b.studio.active), (2, 1));
        assert!(!b.studio.engine.can_undo());
        let _ = std::fs::remove_dir_all(root);
    }
}
