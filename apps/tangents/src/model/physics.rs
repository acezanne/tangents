//! Physics tangents on canvas shapes and the matrix's physics transformer: what they hold (kept
//! in the tangents file, undoable) and how a shape's ball is found, pure and unit tested. The
//! ball itself is `soundcraft_mix::physics` (one model for shapes, matrix rows and controllers).
//!
//! **A tangent** ([`Tangent`]) is a derivative on a shape: one of the shape's curves
//! ([`Tangent::order`]: the curve itself, or its first, second or third derivative, see
//! `model::derive`) and one ball following that curve, with its own four settings (at their
//! defaults the ball is on the curve: the curve alone). It has its own
//! target: the shape's own notes ([`Tangent::notes`]: they follow the ball instead of the
//! drawing; at most one tangent of a shape does), or the parameters of a matrix row whose
//! source is the tangent (`matrix::Source::Tangent`), which the app makes when a target is
//! picked. A shape carries at most [`MAX_TANGENTS`]. Tangent ids come from the matrix's ids
//! (`Matrix::next_id`), so a tangent is found by its id alone wherever its shape moves in the
//! canvas' list. Linked copies (see `model::link`) share their tangents, ids and all: one tangent,
//! its rows once in the matrix, played over each copy's span ([`shares`]). Any other copy of a
//! shape, and one unlinked, gets new ids and rows of its own ([`keep`]).
//!
//! **The frame.** A shape's ball lives in its *extent*: its vertical span in scale degrees, at
//! least [`MIN_EXTENT`] (centred on it), as 0…1 (see the physics module's units). Time is the
//! shape's own span in beats, sampled [`POINTS_PER_BEAT`] times a beat; the source at a time is
//! where the path is latest at that time (as the renderer reads pitches), held across gaps.
//!
//! **Notes.** A shape whose notes tangent is not at its defaults plays the ball's path: the
//! same shape with its points on the ball ([`played`]); the renderer then snaps it to the scale
//! and the grid as any drawing. The ball starts on the curve at the shape's start, moving with
//! it, every pass.
//!
//! **Modulation.** A tangent's row reads the ball over the arrangement, normalised as a shape
//! source is (its extent's 0…1, clipped), the shape's ends held before and after it (and between linked
//! copies, see [`Turns`]), looped with the state carried across the arrangement's wrap
//! ([`tangent_signal`]).
//!
//! **Drawn by hand.** A tangent may carry its own curve ([`Tangent::curve`], see `model::bend`):
//! bezier anchors in its frame, first made from the ball's path fitted ([`solved_curve`]). It
//! is then what the tangent plays and draws ([`path_points`]) and what its row reads
//! ([`curve_signal`]: no ball, its last value held round the wrap to its start); the settings
//! stay as they are and come back into play when the curve is dropped. Without one, the ball's
//! path is read exactly as solved (never through the fit).

use crate::model::bend::{self, Curve, Space};
use crate::model::matrix::{Link, MAX_TARGETS, Matrix, Row, Source, Target, What};
use crate::model::shapes::{Anchor, Pt, Shape};
use serde::{Deserialize, Serialize};
use soundcraft_mix::physics::{self as ph, Param, Physics};

/// Tangents a shape may carry.
pub const MAX_TANGENTS: usize = 8;
/// The smallest extent a shape's ball moves in (scale degrees): a flat line still has room.
pub const MIN_EXTENT: f64 = 4.0;
/// Points a beat the ball is sampled at (a 64th-note triplet).
pub const POINTS_PER_BEAT: f64 = 48.0;

fn one() -> f32 {
    1.0
}

fn friction() -> f32 {
    ph::DEFAULT_FRICTION
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The four settings as the file keeps them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub gravity: f32,
    #[serde(default)]
    pub inertia: f32,
    #[serde(default = "friction")]
    pub friction: f32,
    #[serde(default = "one")]
    pub attraction: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings::from(Physics::default())
    }
}

impl From<Physics> for Settings {
    fn from(p: Physics) -> Settings {
        Settings { gravity: p.gravity, inertia: p.inertia, friction: p.friction, attraction: p.attraction }
    }
}

impl Settings {
    pub fn physics(&self) -> Physics {
        Physics { gravity: self.gravity, inertia: self.inertia, friction: self.friction, attraction: self.attraction }.sane()
    }

    pub fn is_default(&self) -> bool {
        self.physics().is_default()
    }

    pub fn get(&self, p: Param) -> f32 {
        self.physics().get(p)
    }

    pub fn with(&self, p: Param, v: f32) -> Settings {
        Settings::from(self.physics().with(p, v))
    }
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

/// A derivative on a shape (see the module notes): a curve of the shape's, and a ball on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Kept")]
pub struct Tangent {
    pub id: u64,
    /// The ball's settings, applied to the curve below.
    #[serde(flatten)]
    pub settings: Settings,
    /// The curve the ball follows: the shape's own (0) or its first, second or third derivative,
    /// in its frame (see `model::derive`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order: u8,
    /// Its ball plays the shape's notes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub notes: bool,
    /// The user's own curve in place of the ball's path (see `model::bend`), in its frame;
    /// none: the path solved from the settings. The settings stay as they are under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<Curve>,
}

/// A tangent as a file has it. Files from before a derivative was a curve and a ball at once
/// say `math` for one based on math (its order; the settings were kept under it without
/// effect) and nothing for a ball on the shape's own curve.
#[derive(Deserialize)]
struct Kept {
    id: u64,
    #[serde(flatten)]
    settings: Settings,
    #[serde(default)]
    order: u8,
    #[serde(default)]
    math: Option<u8>,
    #[serde(default)]
    notes: bool,
    #[serde(default)]
    curve: Option<Curve>,
}

impl From<Kept> for Tangent {
    fn from(k: Kept) -> Tangent {
        let most = crate::model::derive::MOST;
        match k.math {
            // As it sounded: the derivative alone.
            Some(order) => Tangent { id: k.id, settings: Settings::default(), order: order.min(most), notes: k.notes, curve: k.curve },
            None => Tangent { id: k.id, settings: k.settings, order: k.order.min(most), notes: k.notes, curve: k.curve },
        }
    }
}

impl Tangent {
    pub fn new(id: u64, notes: bool) -> Tangent {
        Tangent { id, settings: Settings::default(), order: 0, notes, curve: None }
    }

    /// Whether it changes anything: a curve of its own, a derivative that is not the curve
    /// itself, or its settings off their defaults.
    pub fn changes(&self) -> bool {
        self.curve.is_some() || self.order > 0 || !self.settings.is_default()
    }
}

/// Whether two shapes share their tangents: linked copies on one instrument and layer (on
/// another, a copy moves controls of its own).
pub fn shares(a: &Shape, b: &Shape) -> bool {
    a.link != 0 && (a.link, a.inst, a.mod_curve) == (b.link, b.inst, b.mod_curve)
}

/// The shapes carrying tangent `id`: one, or linked copies.
pub fn carriers(shapes: &[Shape], id: u64) -> impl Iterator<Item = &Shape> {
    shapes.iter().filter(move |s| s.tangents.iter().any(|t| t.id == id))
}

/// The first shape carrying tangent `id`, and the tangent: (shape's place, tangent).
pub fn find(shapes: &[Shape], id: u64) -> Option<(usize, Tangent)> {
    shapes.iter().enumerate().find_map(|(i, s)| s.tangents.iter().find(|t| t.id == id).map(|t| (i, t.clone())))
}

/// A shape's frame: its time span and its extent (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub t0: f64,
    pub t1: f64,
    /// The extent's bottom and height, in scale degrees.
    pub lo: f64,
    pub extent: f64,
}

impl Frame {
    pub fn of(shape: &Shape) -> Option<Frame> {
        let (t0, t1, d0, d1) = shape.bounds()?;
        let extent = (d1 - d0).max(MIN_EXTENT);
        Some(Frame { t0, t1, lo: (d0 + d1) / 2.0 - extent / 2.0, extent })
    }

    /// Degree `d` in the extent (0…1 its bottom to top).
    pub fn unit(&self, d: f64) -> f64 {
        (d - self.lo) / self.extent
    }

    pub fn degree(&self, u: f64) -> f64 {
        self.lo + u * self.extent
    }

    /// Points from the start to the end (at least two).
    pub fn points(&self) -> usize {
        ((self.t1 - self.t0).max(0.0) * POINTS_PER_BEAT).ceil() as usize + 1
    }

    pub fn time(&self, k: usize) -> f64 {
        self.t0 + k as f64 / POINTS_PER_BEAT
    }

    /// Its time and extent, for a curve kept in it (see `model::bend`).
    pub fn space(&self) -> Space {
        Space { t0: self.t0, span: self.t1 - self.t0, lo: self.lo, extent: self.extent }
    }
}

/// The path's value at `t` reached latest along it, if a segment spans `t`.
fn latest(pts: &[Pt], t: f64) -> Option<f64> {
    if let [p] = pts {
        return ((p.t - t).abs() < 1e-9).then_some(p.d);
    }
    pts.windows(2).rev().find(|w| w[0].t.min(w[1].t) <= t && t <= w[0].t.max(w[1].t)).map(|w| {
        let dt = w[1].t - w[0].t;
        if dt.abs() < 1e-12 { w[1].d } else { w[0].d + (w[1].d - w[0].d) * (t - w[0].t) / dt }
    })
}

/// The shape as the ball's source: its value in its extent at each of the frame's points.
pub fn source(shape: &Shape, f: &Frame) -> Vec<f32> {
    let pts = shape.flatten();
    let mut last = pts.first().map_or(0.5, |p| f.unit(p.d));
    (0..f.points())
        .map(|k| {
            let t = f.time(k).min(f.t1);
            if let Some(d) = latest(&pts, t) {
                last = f.unit(d);
            }
            last as f32
        })
        .collect()
}

/// The ball's path over the shape's `order`th derivative (0: the shape's own curve; in its
/// extent, one value a point of the frame) under the settings `at(k)`; None for a shape without
/// points.
pub fn ball_with(shape: &Shape, order: u8, at: impl Fn(usize) -> Physics) -> Option<(Frame, Vec<f32>)> {
    let f = Frame::of(shape)?;
    let src = crate::model::derive::derivative(&source(shape, &f), order);
    let mut out = vec![0.0; src.len()];
    ph::path_with(&src, 1.0 / POINTS_PER_BEAT, at, -ph::MARGIN, 1.0 + ph::MARGIN, &mut out);
    Some((f, out))
}

/// Tangent `t`'s solved path in canvas space (beats, degrees).
fn solved_points(shape: &Shape, t: &Tangent) -> Option<Vec<Pt>> {
    let (f, ys) = solved(shape, t)?;
    Some(ys.iter().enumerate().map(|(k, y)| Pt::new(f.time(k).min(f.t1), f.degree(f64::from(*y)))).collect())
}

/// Tangent `t`'s path as solved (not its own curve), in the shape's frame, a value a point: the
/// ball's under its settings on the curve it follows.
pub fn solved(shape: &Shape, t: &Tangent) -> Option<(Frame, Vec<f32>)> {
    let p = t.settings.physics();
    ball_with(shape, t.order, |_| p)
}

/// The solved path fitted with bezier anchors (see `model::bend`), in the shape's frame: the
/// handles a tangent shows before it is edited, and its curve once it is. None for a shape
/// without a span.
pub fn solved_curve(shape: &Shape, t: &Tangent) -> Option<Curve> {
    let (f, ys) = solved(shape, t)?;
    let span = f.t1 - f.t0;
    if span <= 1e-9 {
        return None;
    }
    let ts: Vec<f64> = (0..ys.len()).map(|k| (f.time(k).min(f.t1) - f.t0) / span).collect();
    let ys: Vec<f64> = ys.iter().map(|y| f64::from(*y)).collect();
    Some(bend::fit(&ts, &ys))
}

/// A tangent's path as `n` even values in the shape's frame (0 … 1 its box; a ball may leave it):
/// for a small picture of it.
pub fn sketch(shape: &Shape, t: &Tangent, n: usize) -> Vec<f32> {
    let at = |k: usize| k as f64 / n.saturating_sub(1).max(1) as f64;
    if let Some(c) = &t.curve {
        return (0..n).map(|k| bend::value_at(c, at(k)) as f32).collect();
    }
    let Some((_, ys)) = solved(shape, t) else { return Vec::new() };
    (0..n).filter_map(|k| ys.get((at(k) * (ys.len() - 1) as f64).round() as usize).copied()).collect()
}

/// A tangent's path in canvas space: its own curve if it has one (flattened), else its path
/// solved (exactly, not through the fit).
pub fn path_points(shape: &Shape, t: &Tangent) -> Option<Vec<Pt>> {
    match &t.curve {
        Some(c) => Some(bend::flatten(&Frame::of(shape)?.space().on_canvas(c))),
        None => solved_points(shape, t),
    }
}

/// Which of several shapes a signal over the arrangement reads at a time: linked copies carry one
/// tangent, each playing it over its own span (see the module notes).
struct Turns {
    /// By their starts, each with its shape's place in the list.
    frames: Vec<(usize, Frame)>,
    /// The place in `frames` of the one that ends last among the first k + 1.
    ended: Vec<usize>,
    /// A bar's length in beats.
    bar: f64,
}

impl Turns {
    fn new(shapes: &[&Shape], bar: f64) -> Turns {
        let mut frames: Vec<(usize, Frame)> = shapes.iter().enumerate().filter_map(|(i, s)| Some((i, Frame::of(s)?))).collect();
        frames.sort_by(|a, b| a.1.t0.total_cmp(&b.1.t0));
        let mut ended: Vec<usize> = Vec::with_capacity(frames.len());
        for (k, (_, f)) in frames.iter().enumerate() {
            let last = ended.last().copied().filter(|e| frames[*e].1.t1 > f.t1);
            ended.push(last.unwrap_or(k));
        }
        Turns { frames, ended, bar }
    }

    /// The one that spans `t` (the latest begun), as its place in `frames`.
    fn over(&self, t: f64) -> Option<usize> {
        let begun = self.frames.partition_point(|(_, f)| f.t0 <= t);
        let last = *self.ended.get(begun.checked_sub(1)?)?;
        if self.frames[last].1.t1 < t {
            return None;
        }
        (0..begun).rev().find(|k| self.frames[*k].1.t1 >= t)
    }

    /// The one read at `t`, and the time to read it at: the one that spans `t`; else the last to
    /// end holds its end, up to the bar line the next one's bar begins at, from where that one's
    /// start holds (as it did when the arrangement was that bar alone, and went round there).
    fn at(&self, t: f64) -> Option<(usize, f64)> {
        if let Some(k) = self.over(t) {
            return Some((k, t));
        }
        let begun = self.frames.partition_point(|(_, f)| f.t0 <= t);
        let next = self.frames.get(begun).map(|(_, f)| (begun, f.t0));
        let last = begun.checked_sub(1).and_then(|k| self.ended.get(k)).map(|k| (*k, self.frames[*k].1.t1));
        match (last, next) {
            (Some(_), Some((_, t0))) if self.bar > 0.0 && t >= ((t0 + 1e-9) / self.bar).floor() * self.bar => next,
            (None, _) => next,
            _ => last,
        }
    }
}

/// A tangent's own curve over one pass of an arrangement `beats` long, `n` points, as its row
/// reads it: its extent's 0…1, clipped; the curve over the span of each of the `shapes` that
/// carry it (linked copies), its last value held from an end to the next start and round the wrap
/// (so the signal turns with its shape, see `app::the_one`).
pub fn curve_signal(shapes: &[&Shape], c: &[crate::model::shapes::Anchor], beats: f64, n: usize) -> Vec<f32> {
    let n = n.max(1);
    let turns = Turns::new(shapes, 0.0);
    if turns.frames.is_empty() {
        return vec![0.5; n];
    }
    let held = c.last().map_or(0.5, |a| a.at.d);
    (0..n)
        .map(|k| {
            let t = beats * k as f64 / n as f64;
            let v = turns.over(t).map_or(held, |i| {
                let f = turns.frames[i].1;
                bend::value_at(c, (t - f.t0) / (f.t1 - f.t0).max(1e-12))
            });
            v.clamp(0.0, 1.0) as f32
        })
        .collect()
}

/// What a tangent's ball follows on `shape` (its `order`th derivative, 0: its own curve), read
/// at times within its span, in its extent.
fn followed<'a>(shape: &'a Shape, f: Frame, order: u8) -> Box<dyn FnMut(f64) -> f32 + 'a> {
    if order > 0 {
        let ys = crate::model::derive::derivative(&source(shape, &f), order);
        let last = ys.len().saturating_sub(1);
        return Box::new(move |t| {
            let u = (t - f.t0) * POINTS_PER_BEAT;
            let i = (u as usize).min(last);
            let (a, b) = (ys[i], ys[(i + 1).min(last)]);
            (a + (b - a) * (u - i as f64).clamp(0.0, 1.0) as f32).clamp(0.0, 1.0)
        });
    }
    let pts = shape.flatten();
    let first = pts.iter().min_by(|a, b| a.t.total_cmp(&b.t)).map_or(0.5, |p| p.d);
    let mut last = latest(&pts, f.t0).unwrap_or(first);
    Box::new(move |t| {
        if let Some(d) = latest(&pts, t) {
            last = d;
        }
        f.unit(last) as f32
    })
}

/// The tangent that plays `shape`'s notes, if it has one that changes anything.
pub fn notes_tangent(shape: &Shape) -> Option<&Tangent> {
    shape.tangents.iter().find(|t| t.notes && t.changes())
}

/// The shape as it plays: with a notes tangent, its points on the ball (or on its own curve; a
/// plain polyline; its other settings kept), else itself.
pub fn played(shape: &Shape) -> std::borrow::Cow<'_, Shape> {
    let Some(t) = notes_tangent(shape) else { return std::borrow::Cow::Borrowed(shape) };
    let Some(pts) = path_points(shape, t) else { return std::borrow::Cow::Borrowed(shape) };
    let anchors = pts.into_iter().map(Anchor::corner).collect();
    // (The ball's points carry no notes begun by hand: on its pulse, see `model::pulse`.)
    std::borrow::Cow::Owned(Shape { anchors, wave: None, env: None, tidy: None, free: false, ..shape.clone() })
}

/// A tangent's ball on the `order`th derivative (0: the curve itself) of the `shapes` that carry
/// it (one, or linked copies, each over its own span) over one pass of an arrangement `beats`
/// long in bars of `bar` beats, `n` points (see the module notes): the extent's 0…1, clipped; the
/// settings `at(k)` for the interval ending at point `k`.
pub fn tangent_signal(shapes: &[&Shape], order: u8, (beats, bar): (f64, f64), n: usize, at: impl Fn(usize) -> Physics) -> Vec<f32> {
    let n = n.max(1);
    let turns = Turns::new(shapes, bar);
    if turns.frames.is_empty() {
        return vec![0.5; n];
    }
    let mut read: Vec<_> = turns.frames.iter().map(|(i, f)| followed(shapes[*i], *f, order)).collect();
    let src: Vec<f32> = (0..n).map(|k| turns.at(beats * k as f64 / n as f64).map_or(0.5, |(i, t)| read[i](t))).collect();
    let mut out = vec![0.0; n];
    ph::periodic_path(&src, beats.max(1e-9) / n as f64, at, -ph::MARGIN, 1.0 + ph::MARGIN, &mut out);
    out.iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
    out
}

/// A matrix signal (0…1 over one cycle of `beats`) through the physics transformer: the loop
/// with the state carried across its wrap, clipped to 0…1.
pub fn transform(signal: &[f32], beats: f64, at: impl Fn(usize) -> Physics) -> Vec<f32> {
    let n = signal.len();
    let mut out = vec![0.0; n];
    if n == 0 {
        return out;
    }
    ph::periodic_path(signal, beats.max(1e-9) / n as f64, at, -ph::MARGIN, 1.0 + ph::MARGIN, &mut out);
    out.iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
    out
}

/// An id for a copy of tangent `of`, with a copy of each of its rows (as many as fit); the rows
/// that move its settings, or its rows' own physics, move the copy's too (as many targets as fit).
pub fn copied(m: &mut Matrix, of: u64) -> u64 {
    let id = m.next_id();
    let mut ids = vec![(of, id)];
    let rows: Vec<Row> = m.rows.iter().filter(|r| r.source == (Source::Tangent { id: of })).cloned().collect();
    for mut r in rows {
        if m.rows.len() >= crate::model::matrix::MAX_ROWS {
            break;
        }
        let row = m.next_id();
        ids.push((r.id, row));
        r.id = row;
        r.source = Source::Tangent { id };
        m.rows.push(r);
    }
    for r in &mut m.rows {
        let more: Vec<Link> = r
            .targets
            .iter()
            .filter_map(|l| {
                let What::Physics { owner, param } = l.target.what else { return None };
                let owner = ids.iter().find(|x| x.0 == owner)?.1;
                Some(Link { target: Target { what: What::Physics { owner, param }, ..l.target.clone() }, ..l.clone() })
            })
            .collect();
        let room = MAX_TARGETS.saturating_sub(r.targets.len());
        r.targets.extend(more.into_iter().take(room));
    }
    id
}

/// After the canvas' shapes changed from `old` to `new`, the tangents' bookkeeping (one undo
/// step with the change): at most [`MAX_TANGENTS`] a shape and one playing its notes; a tangent
/// found on several shapes (copied, tiled, cut in two, unlinked) stays one on linked copies
/// ([`shares`]); it keeps its id on the first of those, or on the first shape if none is linked,
/// and each other shape (or set of linked copies) gets a new id and copies of its rows; a tangent
/// gone takes its rows and the matrix's targets on its settings with it. Whether the matrix
/// changed.
pub fn keep(m: &mut Matrix, old: &[Shape], new: &mut [Shape]) -> bool {
    let before = m.clone();
    // Who shares: a set of linked copies, or a shape alone.
    let sets: Vec<(u64, usize, bool, usize)> =
        new.iter().enumerate().map(|(i, s)| (s.link, s.inst, s.mod_curve, if s.link == 0 { i + 1 } else { 0 })).collect();
    // Whose each id is from now on.
    let mut owner = std::collections::HashMap::new();
    for linked in [true, false] {
        for (s, set) in new.iter().zip(&sets).filter(|(s, _)| (s.link != 0) == linked) {
            for t in s.tangents.iter().take(MAX_TANGENTS) {
                owner.entry(t.id).or_insert(*set);
            }
        }
    }
    let mut made = std::collections::HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for (s, set) in new.iter_mut().zip(&sets) {
        s.tangents.truncate(MAX_TANGENTS);
        let mut notes = false;
        for t in &mut s.tangents {
            if t.notes {
                t.notes = !notes;
                notes = true;
            }
            if owner.get(&t.id) != Some(set) {
                t.id = *made.entry((t.id, *set)).or_insert_with(|| copied(m, t.id));
            }
            seen.insert(t.id);
        }
    }
    let gone: Vec<u64> = old.iter().flat_map(|s| s.tangents.iter().map(|t| t.id)).filter(|id| !seen.contains(id)).collect();
    for id in gone {
        m.rows.retain(|r| r.source != (Source::Tangent { id }));
        m.drop_physics(id);
    }
    *m != before
}

/// A file from before linked copies shared their tangents: a copy's own tangent that is still as
/// the first copy's, its rows too, becomes that one, its rows gone. One set apart by hand stays.
pub fn joined(m: &mut Matrix, shapes: &mut [Shape]) {
    let rows = |m: &Matrix, id: u64| -> Vec<Row> {
        let own = m.rows.iter().filter(|r| r.source == (Source::Tangent { id })).cloned();
        own.map(|r| Row { id: 0, source: Source::Tangent { id: 0 }, ..r }).collect()
    };
    // Whether anything moves its settings, or those of its rows' own physics.
    let moved = |m: &Matrix, id: u64| {
        let ids: Vec<u64> = m.rows.iter().filter(|r| r.source == (Source::Tangent { id })).map(|r| r.id).chain([id]).collect();
        m.rows.iter().flat_map(|r| &r.targets).any(|l| matches!(l.target.what, What::Physics { owner, .. } if ids.contains(&owner)))
    };
    for i in 1..shapes.len() {
        let Some(k) = (0..i).find(|k| shares(&shapes[*k], &shapes[i])) else { continue };
        if shapes[k].tangents.len() != shapes[i].tangents.len() {
            continue;
        }
        for n in 0..shapes[i].tangents.len() {
            let (first, own) = (shapes[k].tangents[n].clone(), shapes[i].tangents[n].clone());
            let (id, gone) = (first.id, own.id);
            if id == gone || (Tangent { id, ..own }) != first || rows(m, id) != rows(m, gone) || moved(m, gone) {
                continue;
            }
            shapes[i].tangents[n].id = id;
            m.rows.retain(|r| r.source != (Source::Tangent { id: gone }));
        }
    }
}

/// Tangents (not playing notes) whose last row `after` took away (a row removed in the matrix):
/// `shapes` without them, if any went.
pub fn orphans_removed(before: &Matrix, after: &Matrix, shapes: &[Shape]) -> Option<Vec<Shape>> {
    let rows = |m: &Matrix, id: u64| m.rows.iter().filter(|r| r.source == (Source::Tangent { id })).count();
    let mut out = shapes.to_vec();
    let mut any = false;
    for s in &mut out {
        let n = s.tangents.len();
        s.tangents.retain(|t| t.notes || rows(before, t.id) == 0 || rows(after, t.id) > 0);
        any |= s.tangents.len() != n;
    }
    any.then_some(out)
}

/// A setting as the popup shows it: gravity "off", "↓ 40 %", "↑ 40 %"; the others a percentage.
pub fn value_text(p: Param, v: f32) -> String {
    match p {
        Param::Gravity if v.abs() < 0.005 => "off".into(),
        Param::Gravity if v < 0.0 => format!("↓{:.0}%", -v * 100.0),
        Param::Gravity => format!("↑{:.0}%", v * 100.0),
        _ => format!("{:.0}%", v * 100.0),
    }
}

/// Gravity's slider is detented at its centre: a value within this of 0 is off.
pub const GRAVITY_DETENT: f32 = 0.04;

/// A gravity slider's raw value with the centre detent.
pub fn detented(v: f32) -> f32 {
    if v.abs() < GRAVITY_DETENT { 0.0 } else { v }
}

/// What a setting does, in a few words (its slider's tip).
pub fn about(p: Param) -> &'static str {
    match p {
        Param::Gravity => "pulls the ball down (or up)",
        Param::Inertia => "the ball's weight: it swings past the curve",
        Param::Friction => "how soon its swinging dies down",
        Param::Attraction => "how strongly the curve holds the ball",
    }
}

/// What a setting does where it does nothing now (a word for its tooltip), else None.
pub fn inert(s: &Settings, p: Param) -> Option<&'static str> {
    let s = s.physics();
    match p {
        Param::Friction if s.inertia <= 0.0 => Some("no inertia: nothing swings to slow down"),
        Param::Gravity if s.inertia <= 0.0 && s.attraction >= 1.0 => Some("a massless ball held fully: lower attraction or add inertia"),
        Param::Attraction if s.inertia <= 0.0 && s.gravity == 0.0 => Some("a massless ball without gravity stays on the curve"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poly(pts: &[(f64, f64)]) -> Shape {
        Shape::new(0, pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect())
    }

    fn heavy() -> Settings {
        Settings { inertia: 0.5, friction: 0.15, ..Settings::default() }
    }

    #[test]
    fn the_frame_is_the_extent_at_least_a_few_degrees() {
        let f = Frame::of(&poly(&[(1.0, 2.0), (3.0, 10.0)])).unwrap();
        assert_eq!((f.t0, f.t1, f.lo, f.extent), (1.0, 3.0, 2.0, 8.0));
        assert_eq!(f.points(), 97);
        let flat = Frame::of(&poly(&[(0.0, 5.0), (1.0, 5.0)])).unwrap();
        assert_eq!((flat.lo, flat.extent), (3.0, MIN_EXTENT));
        assert!((flat.unit(5.0) - 0.5).abs() < 1e-12 && (flat.degree(0.5) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn the_source_is_where_the_path_is_latest_held_across_gaps() {
        // Out and back: at t 0.5 the path is latest on its way back (degree 4 → 0 at the end).
        let s = poly(&[(0.0, 0.0), (1.0, 4.0), (0.5, 4.0)]);
        let f = Frame::of(&s).unwrap();
        let src = source(&s, &f);
        assert_eq!(src.len(), f.points());
        assert!((src[24] - 1.0).abs() < 1e-6, "on the way back at the top: {}", src[24]);
        assert!(src[0].abs() < 1e-6);
    }

    #[test]
    fn a_default_tangent_plays_the_drawing_and_a_heavy_one_its_ball() {
        let mut s = poly(&[(0.0, 0.0), (1.0, 7.0), (2.0, 0.0), (3.0, 7.0)]);
        s.tangents.push(Tangent::new(5, true));
        assert!(matches!(played(&s), std::borrow::Cow::Borrowed(_)), "defaults: the shape itself");
        s.tangents[0].settings = heavy();
        let p = played(&s);
        assert!(p.anchors.len() > 100 && p.wave.is_none());
        let top = p.anchors.iter().map(|a| a.at.d).fold(f64::MIN, f64::max);
        assert!(top > 7.2, "overshoots the drawn top: {top}");
        assert_eq!((p.inst, p.velocity), (s.inst, s.velocity));
        // A tangent that is not on the notes leaves them alone.
        s.tangents[0].notes = false;
        assert!(matches!(played(&s), std::borrow::Cow::Borrowed(_)));
        assert_eq!(find(&[poly(&[(0.0, 0.0)]), s.clone()], 5).map(|f| f.0), Some(1));
    }

    #[test]
    fn a_tangents_signal_is_the_ball_over_the_arrangement_normalised_like_a_shape() {
        let s = poly(&[(4.0, 0.0), (5.0, 8.0), (6.0, 0.0)]);
        let plain = tangent_signal(&[&s], 0, (8.0, 4.0), 384, |_| Physics::default());
        let shape = crate::model::matrix::shape_signal(&s, 8.0, 384);
        let err = plain.iter().zip(&shape).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 0.03, "defaults: the shape source ({err})");
        let ball = tangent_signal(&[&s], 0, (8.0, 4.0), 384, |_| heavy().physics());
        assert!(ball.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(ball.iter().zip(&shape).any(|(a, b)| (a - b).abs() > 0.1), "the ball differs");
        // Transformer: a looped signal, clipped.
        let sig: Vec<f32> = (0..200).map(|k| if k < 100 { 0.0 } else { 1.0 }).collect();
        let t = transform(&sig, 4.0, |_| heavy().physics());
        assert!(t.iter().all(|v| (0.0..=1.0).contains(v)) && t != sig);
        assert_eq!(transform(&sig, 4.0, |_| Physics::default()), sig);
    }

    #[test]
    fn copies_get_new_ids_and_rows_and_the_gone_take_theirs() {
        let mut m = Matrix::default();
        let id = m.next_id();
        let mut a = poly(&[(0.0, 0.0), (1.0, 3.0)]);
        a.tangents = vec![Tangent::new(id, true), Tangent { notes: true, ..Tangent::new(m.next_id(), false) }];
        let row = m.add_row(Source::Tangent { id }, vec![Target { track: 1, what: What::Volume }]).unwrap();
        let other = a.tangents[1].id;
        m.add_row(Source::Curve { id: 99 }, vec![Target { track: 0, what: What::Physics { owner: other, param: 1 } }]);
        let old = vec![a.clone()];
        // Duplicated: the copy gets new ids, a copy of the row; one notes tangent a shape.
        let mut new = vec![a.clone(), a.shifted(4.0, 0.0)];
        assert!(keep(&mut m, &old, &mut new));
        assert!(new[0].tangents[0].notes && !new[0].tangents[1].notes, "one plays the notes");
        assert_eq!(new[0].tangents[0].id, id);
        let copy = new[1].tangents[0].id;
        assert!(copy != id && copy != new[1].tangents[1].id);
        assert_eq!(m.rows.iter().filter(|r| r.source == (Source::Tangent { id: copy })).count(), 1);
        assert!(m.rows.iter().any(|r| r.id == row));
        // The copy deleted: its row goes; the original's stays.
        let old = new.clone();
        let mut fewer = vec![new[0].clone()];
        assert!(keep(&mut m, &old, &mut fewer));
        assert!(!m.rows.iter().any(|r| r.source == (Source::Tangent { id: copy })));
        assert!(m.rows.iter().any(|r| r.id == row));
        // The other tangent removed: the target on its setting goes, and its row with it.
        let old = fewer.clone();
        fewer[0].tangents.truncate(1);
        keep(&mut m, &old, &mut fewer);
        assert!(!m.rows.iter().any(|r| r.targets.iter().any(|l| matches!(l.target.what, What::Physics { .. }))));
        // A row removed in the matrix takes its tangent with it (not a notes one).
        let mut b = poly(&[(0.0, 0.0), (1.0, 3.0)]);
        let t = m.next_id();
        b.tangents = vec![Tangent::new(t, false)];
        let before = m.clone();
        let r = m.add_row(Source::Tangent { id: t }, vec![Target { track: 1, what: What::Pan }]).unwrap();
        let with = m.clone();
        m.rows.retain(|x| x.id != r);
        let left = orphans_removed(&with, &m, std::slice::from_ref(&b)).unwrap();
        assert!(left[0].tangents.is_empty());
        assert!(orphans_removed(&before, &with, std::slice::from_ref(&b)).is_none(), "a row added takes nothing");
    }

    #[test]
    fn linked_copies_share_a_tangent_and_one_let_go_takes_a_copy_with_all_that_moves_it() {
        let mut m = Matrix::default();
        let id = m.next_id();
        let a = Shape { id: 1, link: 1, tangents: vec![Tangent::new(id, false)], ..poly(&[(0.0, 0.0), (4.0, 3.0)]) };
        m.add_row(Source::Tangent { id }, vec![Target { track: 1, what: What::Volume }]);
        m.add_row(Source::Curve { id: 99 }, vec![Target { track: 0, what: What::Physics { owner: id, param: 1 } }]);
        let one = m.clone();
        let at = |k: u64| Shape { id: k + 1, ..a.shifted(4.0 * k as f64, 0.0) };
        let mut v = vec![at(0), at(1), at(2)];
        assert!(!keep(&mut m, std::slice::from_ref(&a), &mut v), "the matrix as it was");
        assert!(v.iter().all(|s| s.tangents[0].id == id));
        // The first unlinked: the two that stay linked keep it, the first gets its own.
        let old = v.clone();
        v[0].link = 0;
        assert!(keep(&mut m, &old, &mut v));
        let own = v[0].tangents[0].id;
        assert!(own != id && v[1].tangents[0].id == id && v[2].tangents[0].id == id);
        assert_eq!(m.rows.iter().filter(|r| r.source == (Source::Tangent { id: own })).count(), 1);
        let moved: Vec<&What> =
            m.rows.iter().flat_map(|r| &r.targets).map(|l| &l.target.what).filter(|w| matches!(w, What::Physics { .. })).collect();
        assert_eq!(moved, [&What::Physics { owner: id, param: 1 }, &What::Physics { owner: own, param: 1 }], "its setting moves too");
        // On another instrument a linked copy moves controls of its own.
        let (mut m, mut v) = (one.clone(), vec![at(0), Shape { inst: 1, ..at(1) }]);
        assert!(keep(&mut m, std::slice::from_ref(&a), &mut v) && v[0].tangents[0].id != v[1].tangents[0].id);
    }

    #[test]
    fn an_older_files_linked_copies_come_to_share_unless_set_apart() {
        let mut m = Matrix::default();
        let id = m.next_id();
        let a = Shape { id: 1, link: 1, tangents: vec![Tangent::new(id, false)], ..poly(&[(0.0, 0.0), (4.0, 3.0)]) };
        m.add_row(Source::Tangent { id }, vec![Target { track: 1, what: What::Volume }]);
        let one = m.clone();
        let mut b = Shape { id: 2, ..a.shifted(4.0, 0.0) };
        b.tangents[0].id = copied(&mut m, id);
        let was = (m.clone(), vec![a, b]);
        let (mut m, mut v) = was.clone();
        joined(&mut m, &mut v);
        assert!(m.rows == one.rows && v[1].tangents[0].id == id);
        // Its row changed by hand: as it is.
        let (mut m, mut v) = was;
        m.rows[1].enabled = false;
        let set = (m.clone(), v.clone());
        joined(&mut m, &mut v);
        assert_eq!((m, v), set);
    }

    #[test]
    fn linked_copies_play_on_as_the_one_did_going_round() {
        // Within its bar, a gap before and after it.
        let s = poly(&[(0.5, 0.0), (2.0, 8.0), (3.0, 5.0)]);
        let v: Vec<Shape> = (0..3).map(|k| s.shifted(4.0 * f64::from(k), 0.0)).collect();
        let all: Vec<&Shape> = v.iter().collect();
        let near = |one: &[f32], many: &[f32]| many.iter().enumerate().all(|(k, x)| (x - one[k % one.len()]).abs() < 0.01);
        for order in 0..=crate::model::derive::MOST {
            let one = tangent_signal(&[&s], order, (4.0, 4.0), 192, |_| heavy().physics());
            assert!(near(&one, &tangent_signal(&all, order, (12.0, 4.0), 576, |_| heavy().physics())), "order {order}");
        }
        let c = solved_curve(&s, &Tangent::new(1, false)).unwrap();
        assert!(near(&curve_signal(&[&s], &c, 4.0, 192), &curve_signal(&all, &c, 12.0, 576)));
    }

    #[test]
    fn the_ball_follows_the_curve_chosen_and_an_old_file_sounds_as_it_did() {
        let s = poly(&[(0.0, 0.0), (1.0, 7.0), (2.0, 0.0), (3.0, 7.0)]);
        let f = Frame::of(&s).unwrap();
        let of = |order: u8, settings: Settings| solved(&s, &Tangent { order, settings, ..Tangent::new(1, false) }).unwrap().1;
        // At its defaults the ball is on the curve: the derivative alone.
        let first = crate::model::derive::derivative(&source(&s, &f), 1);
        assert_eq!(of(1, Settings::default()), first);
        assert_eq!(of(0, Settings::default()), source(&s, &f));
        // Heavy, it swings about the curve chosen: neither that curve nor the ball on another.
        let swung = of(1, heavy());
        assert!(swung != first && swung != of(0, heavy()));
        let far = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(far(&swung, &first) > 0.05, "{}", far(&swung, &first));
        // Its row reads the same over the arrangement.
        let plain = tangent_signal(&[&s], 1, (4.0, 4.0), 192, |_| Physics::default());
        assert!(plain != tangent_signal(&[&s], 0, (4.0, 4.0), 192, |_| Physics::default()));
        assert!(far(&plain, &tangent_signal(&[&s], 1, (4.0, 4.0), 192, |_| heavy().physics())) > 0.05);
        assert!(Tangent { order: 2, ..Tangent::new(1, true) }.changes() && !Tangent::new(1, true).changes());
        // A file from before: based on math, its settings did nothing (the derivative alone, as
        // it sounded); a ball was on the shape's own curve.
        let math: Tangent = serde_json::from_str(r#"{"id":4,"inertia":0.5,"friction":0.15,"math":2,"notes":true}"#).unwrap();
        assert_eq!(math, Tangent { order: 2, ..Tangent::new(4, true) });
        let ball: Tangent = serde_json::from_str(r#"{"id":4,"inertia":0.5,"friction":0.15}"#).unwrap();
        assert_eq!((ball.order, ball.settings.inertia), (0, 0.5));
        // Now: its curve's order beside its settings, kept.
        let both = Tangent { order: 3, settings: heavy(), ..Tangent::new(9, false) };
        let text = serde_json::to_string(&both).unwrap();
        assert!(!text.contains("math"), "{text}");
        assert_eq!(serde_json::from_str::<Tangent>(&text).unwrap(), both);
    }

    #[test]
    fn settings_read_and_write_as_the_file_has_them() {
        let t = Tangent { id: 3, settings: Settings { gravity: -0.5, ..Settings::default() }, order: 0, notes: true, curve: None };
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Tangent>(&text).unwrap(), t);
        let bare: Tangent = serde_json::from_str(r#"{"id":4}"#).unwrap();
        assert!(bare.settings.is_default() && !bare.notes);
        assert_eq!(value_text(Param::Gravity, 0.0), "off");
        assert_eq!(value_text(Param::Gravity, -0.4), "↓40%");
        assert_eq!(value_text(Param::Inertia, 0.25), "25%");
        assert_eq!(detented(0.03), 0.0);
        assert!(inert(&Settings::default(), Param::Friction).is_some());
        assert!(inert(&heavy(), Param::Friction).is_none());
    }
}
