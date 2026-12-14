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

use crate::model::shapes::{Pt, Shape};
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

/// One of the four values (the automatable ones; the anchor is not).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Dx,
    Dy,
    Sx,
    Sy,
}

impl Field {
    pub const ALL: [Field; 4] = [Field::Dx, Field::Dy, Field::Sx, Field::Sy];

    /// Its label, lowercase.
    pub fn label(self) -> &'static str {
        match self {
            Field::Dx => "x offset",
            Field::Dy => "y offset",
            Field::Sx => "x scale",
            Field::Sy => "y scale",
        }
    }

    /// Its travel (low, high) and its neutral value.
    pub fn range(self) -> (f64, f64, f64) {
        match self {
            Field::Dx => (-DX_MAX, DX_MAX, 0.0),
            Field::Dy => (-DY_MAX, DY_MAX, 0.0),
            Field::Sx | Field::Sy => (S_MIN, S_MAX, 100.0),
        }
    }

    /// Value `v` as a share of the travel (0 … 1). Scales go by ratio (a log taper: 10 % …
    /// 100 % … 400 %, 100 % at 62 % of the way).
    pub fn norm(self, v: f64) -> f64 {
        let (lo, hi, _) = self.range();
        match self {
            Field::Dx | Field::Dy => ((v - lo) / (hi - lo)).clamp(0.0, 1.0),
            Field::Sx | Field::Sy => ((v.clamp(lo, hi) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0),
        }
    }

    /// The value at share `u` of the travel (the inverse of [`Field::norm`]).
    pub fn value(self, u: f64) -> f64 {
        let (lo, hi, _) = self.range();
        let u = u.clamp(0.0, 1.0);
        match self {
            Field::Dx | Field::Dy => lo + u * (hi - lo),
            Field::Sx | Field::Sy => lo * (hi / lo).powf(u),
        }
    }

    /// The value as its readout: "+1.50 beats", "-3 st", "125 %".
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
        }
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

/// A shape's transform over the arrangement, as the matrix drives it: per field, its value at
/// `n` even points over one pass of `beats` (None: the shape's own value, as set).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moving {
    pub beats: f64,
    pub fields: [Option<std::sync::Arc<[f64]>>; 4],
}

/// The moving transforms, by shape id.
pub type Automation = std::collections::HashMap<u64, Moving>;

impl Moving {
    /// The transform at song beat `t` (`own`: the shape's values, for the fields not driven),
    /// the anchor as set.
    pub fn at(&self, own: &Xf, t: f64) -> Xf {
        let mut x = *own;
        for (f, sig) in Field::ALL.iter().zip(&self.fields) {
            let Some(sig) = sig else { continue };
            if sig.is_empty() || self.beats <= 0.0 {
                continue;
            }
            let u = (t / self.beats).clamp(0.0, 1.0) * sig.len() as f64;
            let i = (u.floor() as usize).min(sig.len() - 1);
            x = x.with(*f, sig[i]);
        }
        x
    }

    pub fn is_still(&self) -> bool {
        self.fields.iter().all(Option::is_none)
    }
}

/// The path of `shape` cut so no piece is longer than [`MOVING_STEP`] in time (vertical and
/// backward pieces as they are).
fn fine_path(shape: &Shape) -> Vec<Pt> {
    let pts = shape.flatten();
    let mut out = Vec::with_capacity(pts.len());
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        out.push(a);
        let n = ((b.t - a.t).abs() / MOVING_STEP).ceil() as usize;
        for k in 1..n {
            out.push(a.lerp(b, k as f64 / n as f64));
        }
    }
    out.extend(pts.last());
    out
}

/// `shape` as it plays while its transform moves (`moving`, `k` degrees a semitone): every
/// point of its path takes the values at its own time as drawn (its *base* time), so a note
/// (which starts where the path is at its start) takes them at its base start; a block chord
/// takes them at its start. Still: [`applied`].
pub fn applied_moving<'a>(shape: &'a Shape, moving: Option<&Moving>, k: f64) -> Cow<'a, Shape> {
    let Some(m) = moving.filter(|m| !m.is_still()) else { return applied(shape, k) };
    let Some(b) = shape.bounds() else { return Cow::Borrowed(shape) };
    if shape.block.is_some() {
        let xf = m.at(&shape.xf, b.0);
        let mut out = applied_with(shape, &xf, k).into_owned();
        out.xf = Xf::default();
        return Cow::Owned(out);
    }
    let anchors = fine_path(shape)
        .into_iter()
        .map(|p| {
            let (t, d) = m.at(&shape.xf, p.t).affine(b, k).apply(p.t, p.d);
            crate::model::shapes::Anchor::corner(Pt::new(t, d))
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
                Some(m) => applied_with(s, &m.at(&s.xf, t), k).into_owned(),
                None => applied(s, k).into_owned(),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
