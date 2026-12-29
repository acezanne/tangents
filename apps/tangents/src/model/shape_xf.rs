//! A shape's offset and scale: four numbers and an anchor laid over its geometry, never baked
//! into it (the anchors stay as drawn; the shape is drawn and plays transformed).
//!
//! - **x offset**, beats (± [`DX_MAX`]); **y offset**, semitones (± [`DY_MAX`]). The canvas is in
//!   scale degrees, so the semitones are carried over at the scale's density (`len / 12` degrees
//!   a semitone: twelve semitones are exactly an octave of degrees in any scale) and the notes
//!   re-snap to the scale's lines as every drawn point does (see `model::render`).
//! - **x scale** and **y scale**, percent ([`S_MIN`] … [`S_MAX`], 100: as drawn), about the
//!   **anchor**: one of nine points of the shape's own untransformed bounding box (row by row
//!   from the top left, 4 the centre, the default).
//!
//! The map is `p ↦ a + s·(p − a) + o`: scale about the anchor `a`, then offset by `o`. With the
//! neutral values (no offset, 100 %) nothing is touched at all: [`applied`] hands the shape back
//! as it is, so its notes are bit-identical.
//!
//! Edits on the canvas happen on the shape as it shows and come back through [`back`]: the
//! inverse map, then a slide that puts the anchor (which moves with the box) where it has to be,
//! so the pointer tracks exactly.

use crate::model::shapes::{Anchor, CURVE_STEPS, Pt, Shape};
use crate::model::transform::{self, Affine};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// The x offset's reach, beats either way.
pub const DX_MAX: f64 = 16.0;
/// The y offset's reach, semitones either way.
pub const DY_MAX: f64 = 24.0;
/// The scales' travel, percent.
pub const S_MIN: f64 = 10.0;
pub const S_MAX: f64 = 400.0;
/// The anchor in the middle of the box.
pub const CENTRE: u8 = 4;

/// One of a shape's automatable values: the four of its transform (the anchor is not), and its
/// other settings the panel has sliders for: the velocity of its notes, its smooth and simplify
/// (see `model::tidy`), a block chord's steps and roll (see `model::block`). Each is a matrix
/// target per shape (see `app::shape_targets`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Dx,
    Dy,
    Sx,
    Sy,
    Velocity,
    Smooth,
    Simplify,
    Steps,
    Roll,
    /// Whether its notes play on its own instrument (0 or 1; see `Shape::silent`).
    Notes,
}

impl Field {
    /// The transform's four.
    pub const XF: [Field; 4] = [Field::Dx, Field::Dy, Field::Sx, Field::Sy];
    /// Every one, in the order [`Moving::fields`] has them.
    pub const ALL: [Field; 10] =
        [Field::Dx, Field::Dy, Field::Sx, Field::Sy, Field::Velocity, Field::Smooth, Field::Simplify, Field::Steps, Field::Roll, Field::Notes];

    /// Whether it is one of the transform's (applied as a map of the drawing; the others are
    /// baked into the notes, see [`baked_at`]).
    pub fn is_xf(self) -> bool {
        matches!(self, Field::Dx | Field::Dy | Field::Sx | Field::Sy)
    }

    /// Its place in [`Field::ALL`].
    pub fn index(self) -> usize {
        Field::ALL.iter().position(|f| *f == self).unwrap_or(0)
    }

    /// Whether shape `s` has it: the transform's and the velocity always; smooth and simplify
    /// where its points are drawn (not made); steps and roll on a block chord.
    pub fn of_shape(self, s: &Shape) -> bool {
        match self {
            Field::Smooth | Field::Simplify => !s.is_made(),
            Field::Steps | Field::Roll => s.block.is_some(),
            Field::Notes => !s.mod_curve,
            _ => true,
        }
    }

    /// Its label, lowercase.
    pub fn label(self) -> &'static str {
        match self {
            Field::Dx => "x offset",
            Field::Dy => "y offset",
            Field::Sx => "x scale",
            Field::Sy => "y scale",
            Field::Velocity => "velocity",
            Field::Smooth => "smooth",
            Field::Simplify => "simplify",
            Field::Steps => "steps",
            Field::Roll => "roll",
            Field::Notes => "notes on",
        }
    }

    /// Its travel (low, high) and its neutral value.
    pub fn range(self) -> (f64, f64, f64) {
        match self {
            Field::Dx => (-DX_MAX, DX_MAX, 0.0),
            Field::Dy => (-DY_MAX, DY_MAX, 0.0),
            Field::Sx | Field::Sy => (S_MIN, S_MAX, 100.0),
            Field::Velocity => (1.0, 127.0, f64::from(crate::studio::VELOCITY)),
            Field::Smooth | Field::Simplify => (0.0, 1.0, 0.0),
            Field::Steps => (0.0, f64::from(crate::model::block::STEPS_MAX), f64::from(crate::model::block::STEPS_DEFAULT)),
            Field::Roll => (-f64::from(crate::model::block::ROLL_MAX), f64::from(crate::model::block::ROLL_MAX), 0.0),
            Field::Notes => (0.0, 1.0, 1.0),
        }
    }

    /// Whether its values are whole steps (the matrix moves it in zones, as `ModRange::Steps`).
    pub fn stepped(self) -> bool {
        matches!(self, Field::Steps | Field::Notes)
    }

    /// Value `v` as a share of the travel (0 … 1). Scales go by ratio (a log taper: 10 % …
    /// 100 % … 400 %, 100 % at 62 % of the way).
    pub fn norm(self, v: f64) -> f64 {
        let (lo, hi, _) = self.range();
        match self {
            Field::Sx | Field::Sy => ((v.clamp(lo, hi) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0),
            // The middle of its zone.
            Field::Steps | Field::Notes => {
                let n = hi - lo + 1.0;
                ((v.round().clamp(lo, hi) - lo + 0.5) / n).clamp(0.0, 1.0)
            }
            _ => ((v - lo) / (hi - lo)).clamp(0.0, 1.0),
        }
    }

    /// The value at share `u` of the travel (the inverse of [`Field::norm`]; a stepped one's
    /// zones as `ModRange::Steps` has them: each whole value an equal share).
    pub fn value(self, u: f64) -> f64 {
        let (lo, hi, _) = self.range();
        let u = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Field::Sx | Field::Sy => lo * (hi / lo).powf(u),
            Field::Steps | Field::Notes => lo + (u * (hi - lo + 1.0)).floor().min(hi - lo),
            Field::Velocity => (lo + u * (hi - lo)).round(),
            _ => lo + u * (hi - lo),
        }
    }

    /// The value as its readout: "+1.50 beats", "-3 st", "125 %", "96", "off", "35 %", "3",
    /// "↑40%".
    pub fn text(self, v: f64) -> String {
        match self {
            Field::Dx => {
                if v.abs() < 0.005 { "0 beats".into() } else { format!("{v:+.2} beats") }
            }
            Field::Dy => {
                if v.abs() < 0.05 {
                    return "0 st".into();
                }
                if (v - v.round()).abs() < 0.05 { format!("{:+} st", v.round() as i64) } else { format!("{v:+.1} st") }
            }
            Field::Sx | Field::Sy => format!("{} %", v.round() as i64),
            Field::Velocity | Field::Steps => format!("{}", v.round() as i64),
            Field::Smooth | Field::Simplify => {
                if v <= 0.0 { "off".into() } else { format!("{:.0} %", v * 100.0) }
            }
            Field::Notes => if v >= 0.5 { "on" } else { "off" }.into(),
            Field::Roll => {
                if v.abs() < 0.025 { "off".into() } else { format!("{}{:.0}%", if v > 0.0 { "↑" } else { "↓" }, v.abs() * 100.0) }
            }
        }
    }
}

/// Shape `s`'s value of field `f` as set (None: it has no such field).
pub fn shape_value(s: &Shape, f: Field) -> Option<f64> {
    if !f.of_shape(s) {
        return None;
    }
    Some(match f {
        Field::Dx | Field::Dy | Field::Sx | Field::Sy => s.xf.get(f),
        Field::Velocity => f64::from(s.velocity.unwrap_or(crate::studio::VELOCITY)),
        Field::Smooth => f64::from(crate::model::tidy::Tidy::of(s).smooth),
        Field::Simplify => f64::from(crate::model::tidy::Tidy::of(s).simplify),
        Field::Steps => f64::from(s.block.as_ref()?.steps),
        Field::Roll => f64::from(s.block.as_ref()?.roll),
        Field::Notes => f64::from(u8::from(!s.silent)),
    })
}

/// Shape `s` with field `f` at `v` (held within its travel; a field it has not: itself).
pub fn shape_with(s: &Shape, f: Field, v: f64) -> Shape {
    let (lo, hi, n) = f.range();
    let v = if v.is_finite() { v.clamp(lo, hi) } else { n };
    match f {
        Field::Dx | Field::Dy | Field::Sx | Field::Sy => Shape { xf: s.xf.with(f, v), ..s.clone() },
        Field::Velocity => {
            let v = v.round() as u8;
            Shape { velocity: (v != crate::studio::VELOCITY).then_some(v), ..s.clone() }
        }
        Field::Smooth => crate::model::tidy::tidy(s, Some(v as f32), None),
        Field::Simplify => crate::model::tidy::tidy(s, None, Some(v as f32)),
        Field::Notes => Shape { silent: v < 0.5, ..s.clone() },
        Field::Steps => match s.block.as_deref() {
            Some(b) => {
                let n = v.round() as u8;
                if n == b.steps { s.clone() } else { s.with_block(b.with_steps(n)) }
            }
            None => s.clone(),
        },
        Field::Roll => match s.block.as_deref() {
            Some(b) => s.with_block(crate::model::block::Block { roll: v as f32, ..b.clone() }),
            None => s.clone(),
        },
    }
}

/// A shape's offset, scale and anchor (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Xf {
    /// x offset, beats.
    #[serde(default)]
    pub dx: f64,
    /// y offset, semitones.
    #[serde(default)]
    pub dy: f64,
    /// x scale, percent.
    #[serde(default = "hundred")]
    pub sx: f64,
    /// y scale, percent.
    #[serde(default = "hundred")]
    pub sy: f64,
    /// The scale's anchor, 0 … 8 row by row from the top left (4: the centre).
    #[serde(default = "centre")]
    pub anchor: u8,
}

fn hundred() -> f64 {
    100.0
}

fn centre() -> u8 {
    CENTRE
}

impl Default for Xf {
    fn default() -> Xf {
        Xf { dx: 0.0, dy: 0.0, sx: 100.0, sy: 100.0, anchor: CENTRE }
    }
}

impl Xf {
    /// No offset, 100 %: the shape as drawn (whatever the anchor).
    pub fn is_neutral(&self) -> bool {
        self.dx == 0.0 && self.dy == 0.0 && self.sx == 100.0 && self.sy == 100.0
    }

    /// Neutral and anchored in the centre: nothing to save.
    pub fn is_default(&self) -> bool {
        *self == Xf::default()
    }

    pub fn get(&self, f: Field) -> f64 {
        match f {
            Field::Dx => self.dx,
            Field::Dy => self.dy,
            Field::Sx => self.sx,
            Field::Sy => self.sy,
            _ => f.range().2,
        }
    }

    /// With field `f` at `v` (held within its travel).
    pub fn with(&self, f: Field, v: f64) -> Xf {
        let (lo, hi, _) = f.range();
        let v = if v.is_finite() { v.clamp(lo, hi) } else { f.range().2 };
        let mut x = *self;
        match f {
            Field::Dx => x.dx = v,
            Field::Dy => x.dy = v,
            Field::Sx => x.sx = v,
            Field::Sy => x.sy = v,
            _ => {}
        }
        x
    }

    /// The anchor's point in box `(t0, t1, d0, d1)`: column 0 left … 2 right, row 0 top …
    /// 2 bottom.
    pub fn anchor_in(&self, (t0, t1, d0, d1): (f64, f64, f64, f64)) -> Pt {
        let a = self.anchor.min(8);
        let (col, row) = (f64::from(a % 3), f64::from(a / 3));
        Pt::new(t0 + (t1 - t0) * col / 2.0, d1 - (d1 - d0) * row / 2.0)
    }

    /// The map of canvas space for a shape whose untransformed box is `bounds`, `k` degrees a
    /// semitone.
    pub fn affine(&self, bounds: (f64, f64, f64, f64), k: f64) -> Affine {
        let a = self.anchor_in(bounds);
        let m = Affine::scale_about(self.sx / 100.0, self.sy / 100.0, a.t, a.d);
        Affine { e: m.e + self.dx, f: m.f + self.dy * k, ..m }
    }
}

/// Degrees a semitone in a scale of `len` degrees an octave.
pub fn per_semitone(len: i64) -> f64 {
    len.max(1) as f64 / 12.0
}

/// `shape`'s geometry carried through `m`, everything else as it is.
fn mapped(shape: &Shape, m: &Affine) -> Shape {
    let t = transform::transformed(shape, m);
    let pt = |p: Pt| {
        let (t, d) = m.apply(p.t, p.d);
        Pt::new(t, d)
    };
    Shape {
        anchors: t.anchors,
        wave: t.wave,
        env: t.env,
        block: t.block,
        ink: t.ink,
        tidy: shape.tidy.as_ref().map(|x| Box::new(x.moved(pt))),
        ..shape.clone()
    }
}

/// `shape` as it shows and plays with transform `xf` (`k` degrees a semitone): itself, untouched,
/// when `xf` is neutral. The result carries no transform of its own.
pub fn applied_with<'a>(shape: &'a Shape, xf: &Xf, k: f64) -> Cow<'a, Shape> {
    if xf.is_neutral() {
        return Cow::Borrowed(shape);
    }
    let Some(b) = shape.bounds() else { return Cow::Borrowed(shape) };
    let mut out = mapped(shape, &xf.affine(b, k));
    out.xf = Xf::default();
    Cow::Owned(out)
}

/// `shape` with its own transform (see [`applied_with`]).
pub fn applied(shape: &Shape, k: f64) -> Cow<'_, Shape> {
    applied_with(shape, &shape.xf, k)
}

/// The shapes with their own transforms applied: borrowed when none has one.
pub fn all_applied(shapes: &[Shape], k: f64) -> Cow<'_, [Shape]> {
    if shapes.iter().all(|s| s.xf.is_neutral()) {
        return Cow::Borrowed(shapes);
    }
    Cow::Owned(shapes.iter().map(|s| applied(s, k).into_owned()).collect())
}

/// The base shape that shows as `shown` under `base`'s transform (`base` is the shape before
/// the edit, `shown` the edit made on the shape as it showed): the inverse map, then a slide so
/// the anchor (which moves with the new box) puts it exactly where it was shown. `base`'s
/// transform stays on it.
pub fn back(shown: &Shape, base: &Shape, k: f64) -> Shape {
    back_with(shown, base, &base.xf, k)
}

/// [`back`] for a shape shown with transform `now` (its values at the playhead while the matrix
/// moves it): `base`'s own transform stays on it.
pub fn back_with(shown: &Shape, base: &Shape, now: &Xf, k: f64) -> Shape {
    let (own, xf) = (base.xf, *now);
    if xf.is_neutral() {
        return Shape { xf: own, ..shown.clone() };
    }
    let Some(b0) = base.bounds() else { return Shape { xf: own, ..shown.clone() } };
    let m0 = xf.affine(b0, k);
    let Some(inv) = m0.inverse() else { return Shape { xf: own, ..shown.clone() } };
    let mut s = mapped(shown, &inv);
    s.xf = xf;
    let (Some(b1), Some(p)) = (s.bounds(), s.flatten().first().copied()) else { return s };
    // The same linear part: the two maps differ by a constant slide.
    let (x0, y0) = m0.apply(p.t, p.d);
    let (x1, y1) = xf.affine(b1, k).apply(p.t, p.d);
    let (dt, dd) = (x0 - x1, y0 - y1);
    let mut out = if dt.abs() < 1e-12 && dd.abs() < 1e-12 { s } else { s.shifted(dt, dd) };
    out.xf = own;
    out
}

// ---- moving: the transform under automation -------------------------------------------------

/// How finely (beats) a path is cut when its transform moves over time, so each piece takes the
/// values at its own time: a 48th of a beat, as the matrix samples its signals.
pub const MOVING_STEP: f64 = 1.0 / 48.0;

/// Per field (in the order of [`Field::ALL`]), its value at `n` even points over one pass of the
/// arrangement (None: the shape's own value, as set; one point: the same all along).
pub type Fields = [Option<std::sync::Arc<[f64]>>; 10];

/// A shape's values over the arrangement, as the matrix drives them: per field (in the order of
/// [`Field::ALL`]), its value at `n` even points over one pass of `beats` (None: the shape's own
/// value, as set).
///
/// `later`: live values (a controller, the hand; see `app::shape_live`) in force from a base
/// beat on (ascending, each after 0): from each, its fields instead of `fields`, until the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moving {
    pub beats: f64,
    pub fields: Fields,
    pub later: Vec<(f64, Fields)>,
}

/// The moving transforms, by shape id.
pub type Automation = std::collections::HashMap<u64, Moving>;

impl Moving {
    /// The transform at song beat `t` (`own`: the shape's values, for the fields not driven),
    /// the anchor as set.
    pub fn at(&self, own: &Xf, t: f64) -> Xf {
        let mut x = *own;
        for f in Field::XF {
            if let Some(v) = self.value(f, t) {
                x = x.with(f, v);
            }
        }
        x
    }

    /// The fields in force at base beat `t` (see [`Moving::later`]).
    fn fields_at(&self, t: f64) -> &Fields {
        self.later.iter().rev().find(|(from, _)| t >= *from).map_or(&self.fields, |(_, f)| f)
    }

    /// Every set of fields it has (the first, then the later ones).
    fn all_fields(&self) -> impl Iterator<Item = &Fields> {
        std::iter::once(&self.fields).chain(self.later.iter().map(|(_, f)| f))
    }

    /// Whether field `f` is driven anywhere.
    pub fn drives(&self, f: Field) -> bool {
        self.all_fields().any(|x| x[f.index()].is_some())
    }

    /// Field `f`'s value at song beat `t`, if it is driven.
    pub fn value(&self, f: Field, t: f64) -> Option<f64> {
        let sig = self.fields_at(t).get(f.index())?.as_ref()?;
        if sig.is_empty() || self.beats <= 0.0 {
            return None;
        }
        let u = (t / self.beats).clamp(0.0, 1.0) * sig.len() as f64;
        let i = (u.floor() as usize).min(sig.len() - 1);
        Some(sig[i])
    }

    /// No transform field driven (the others may be).
    pub fn xf_still(&self) -> bool {
        Field::ALL.iter().filter(|f| f.is_xf()).all(|f| !self.drives(*f))
    }

    /// Whether a field that changes the shape's notes as drawn is driven: smooth, simplify,
    /// steps or roll, or its notes on or off (rendered per version, see [`versions`]; the velocity
    /// is set per note).
    pub fn reshapes(&self) -> bool {
        RESHAPING.iter().any(|f| self.drives(*f))
    }

    /// The reshaping fields' values at song beat `t`, each on its level (see [`level`]): which
    /// version of the shape a note starting there (as drawn) comes from.
    /// A field driven elsewhere but not at `t` (live values, see [`Moving::later`]) is
    /// [`OWN`] there: the shape's own value.
    pub fn version_at(&self, t: f64) -> Vec<i64> {
        RESHAPING.iter().filter(|f| self.drives(**f)).map(|f| self.value(*f, t).map_or(OWN, |v| level(*f, v))).collect()
    }
}

/// A version's level for a field at the shape's own value (see [`Moving::version_at`]).
const OWN: i64 = i64::MIN;

/// The fields that change a shape's notes as drawn (or whether they play).
const RESHAPING: [Field; 5] = [Field::Smooth, Field::Simplify, Field::Steps, Field::Roll, Field::Notes];

/// How finely a reshaping field's moving value is taken (one version of the shape a level):
/// a fiftieth of smooth's and simplify's travel, a twentieth of a step of roll, whole steps.
fn level(f: Field, v: f64) -> i64 {
    match f {
        Field::Steps | Field::Notes => v.round() as i64,
        Field::Roll => (v * 20.0).round() as i64,
        _ => (v * 50.0).round() as i64,
    }
}

fn unlevel(f: Field, l: i64) -> f64 {
    match f {
        Field::Steps | Field::Notes => l as f64,
        Field::Roll => l as f64 / 20.0,
        _ => l as f64 / 50.0,
    }
}

impl Moving {
    /// `shape` with its reshaping fields at their values at song beat `t` (as the canvas shows
    /// it there): itself when none is driven.
    pub fn reshaped_at(&self, shape: &Shape, t: f64) -> Shape {
        RESHAPING.iter().fold(shape.clone(), |s, f| match self.value(*f, t) {
            Some(v) => shape_with(&s, *f, unlevel(*f, level(*f, v))),
            None => s,
        })
    }

    /// The versions of `shape` its reshaping fields take over the arrangement: each the shape
    /// with those values (see [`shape_with`]) and its key (see [`Moving::version_at`]).
    pub fn versions(&self, shape: &Shape) -> Vec<(Vec<i64>, Shape)> {
        let n = self.all_fields().flat_map(|x| RESHAPING.iter().filter_map(|f| x[f.index()].as_ref().map(|s| s.len()))).max().unwrap_or(0);
        let mut keys: Vec<Vec<i64>> = Vec::new();
        // Each point of the pass, and where each later set of fields begins.
        let times = (0..n).map(|i| (i as f64 + 0.5) / n as f64 * self.beats).chain(self.later.iter().map(|(from, _)| *from));
        for t in times {
            let k = self.version_at(t);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        // A field driven somewhere but not here takes the shape's own value (its level).
        let driven: Vec<Field> = RESHAPING.iter().copied().filter(|f| self.drives(*f)).collect();
        keys.into_iter()
            .map(|k| {
                let s = driven.iter().zip(&k).filter(|(_, l)| **l != OWN).fold(shape.clone(), |s, (f, l)| shape_with(&s, *f, unlevel(*f, *l)));
                (k, s)
            })
            .collect()
    }
}

/// Where in time (beats, as drawn) the point of `shape` that plays at song beat `t` is, its
/// transform moving as `moving` has it (None: as set): the inverse of the transform's map
/// across, taken at the values there (a few rounds, as they move with it).
pub fn base_time(shape: &Shape, moving: Option<&Moving>, t: f64) -> f64 {
    let Some(b) = shape.bounds() else { return t };
    let own = shape.xf;
    let xf_at = |x: f64| moving.map_or(own, |m| m.at(&own, x));
    if xf_at(t).is_neutral() && moving.is_none_or(Moving::xf_still) {
        return t;
    }
    let mut x = t;
    for _ in 0..4 {
        let xf = xf_at(x);
        let a = xf.anchor_in(b).t;
        let s = (xf.sx / 100.0).max(1e-6);
        x = a + (t - xf.dx - a) / s;
    }
    x
}

/// The path of `shape` cut so no piece is longer than [`MOVING_STEP`] in time (vertical and
/// backward pieces as they are), as corners; one where an anchor of `shape` is keeps what its
/// note was given of its own (see `shapes::NoteMark`).
fn fine_path(shape: &Shape) -> Vec<Anchor> {
    let mut pts: Vec<Anchor> = shape.flatten().into_iter().map(Anchor::corner).collect();
    // (Where each anchor is in the polyline: see `Shape::flatten`.)
    let mut at = 0;
    for (i, a) in shape.anchors.iter().enumerate() {
        if i > 0 {
            at += if shape.is_straight(i - 1) { 1 } else { CURVE_STEPS };
        }
        if let Some(p) = pts.get_mut(at) {
            p.note = a.note;
        }
    }
    let mut out = Vec::with_capacity(pts.len());
    for w in pts.windows(2) {
        let (a, b) = (w[0].at, w[1].at);
        out.push(w[0]);
        let n = ((b.t - a.t).abs() / MOVING_STEP).ceil() as usize;
        for k in 1..n {
            out.push(Anchor::corner(a.lerp(b, k as f64 / n as f64)));
        }
    }
    out.extend(pts.last());
    out
}

/// `shape` as it plays while its transform moves (`moving`, `k` degrees a semitone): every
/// point of its path takes the values at its own time as drawn (its *base* time), so a note
/// (which starts where the path is at its start) takes them at its base start; a block chord
/// takes them at its start. What the notes were given of their own goes with them (an unlocked
/// shape has no notes but those, see `model::pulse`). Still: [`applied`].
pub fn applied_moving<'a>(shape: &'a Shape, moving: Option<&Moving>, k: f64) -> Cow<'a, Shape> {
    let Some(m) = moving.filter(|m| !m.xf_still()) else { return applied(shape, k) };
    let Some(b) = shape.bounds() else { return Cow::Borrowed(shape) };
    if shape.block.is_some() {
        let xf = m.at(&shape.xf, b.0);
        let mut out = applied_with(shape, &xf, k).into_owned();
        out.xf = Xf::default();
        return Cow::Owned(out);
    }
    let anchors = fine_path(shape)
        .into_iter()
        .map(|a| {
            let (t, d) = m.at(&shape.xf, a.at.t).affine(b, k).apply(a.at.t, a.at.d);
            Anchor { at: Pt::new(t, d), ..a }
        })
        .collect();
    Cow::Owned(Shape { anchors, wave: None, env: None, block: None, tidy: None, xf: Xf::default(), ..shape.clone() })
}

/// The shapes as they show at song beat `t` (each moving one with its values there).
pub fn all_at<'a>(shapes: &'a [Shape], auto: &Automation, t: f64, k: f64) -> Cow<'a, [Shape]> {
    if auto.is_empty() {
        return all_applied(shapes, k);
    }
    Cow::Owned(
        shapes
            .iter()
            .map(|s| match auto.get(&s.id) {
                Some(m) => applied_with(&m.reshaped_at(s, t), &m.at(&s.xf, t), k).into_owned(),
                None => applied(s, k).into_owned(),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
