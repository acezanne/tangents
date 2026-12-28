//! Transforming shapes: the selection's bounding box and its handles, and the affine maps a drag
//! on them makes (scale, rotate, skew), plus mirroring.
//!
//! Time and pitch have different units (beats, scale degrees), so a rotation or a skew only looks
//! like what the pointer did in *screen* space. Drags are therefore worked out on the screen (in
//! points, at the current zoom and line spacing) and then carried over to canvas space with
//! [`Affine::conjugate`]: `canvas = view⁻¹ · screen · view`, where `view` is the canvas-to-screen
//! map ([`crate::model::canvas::CanvasView::affine`]). An affine map takes a bezier curve to the
//! bezier of the mapped control points, so applying it to anchors (as points) and handles (as
//! directions) transforms curves exactly.
//!
//! Box handles: four corners scale both axes, four edges one axis (time-stretch or
//! pitch-stretch), a knob above the top edge rotates (below the bottom edge when there is no room
//! above). Shift keeps proportions (scale) or steps
//! by 15° (rotate); alt scales about the centre; cmd on an edge skews instead of scaling. With snap
//! on the edge being dragged lands on a grid or pitch line (the caller passes the snapping).

use crate::model::shapes::{Anchor, Pt, Shape};

/// A 2-D affine map: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    /// Scaling by `sx`, `sy` about `(cx, cy)`.
    pub fn scale_about(sx: f64, sy: f64, cx: f64, cy: f64) -> Affine {
        Affine { a: sx, d: sy, e: cx - sx * cx, f: cy - sy * cy, ..Affine::IDENTITY }
    }

    /// Rotation by `angle` radians about `(cx, cy)` (on screen, y down: positive turns clockwise).
    pub fn rotate_about(angle: f64, cx: f64, cy: f64) -> Affine {
        let (s, c) = angle.sin_cos();
        Affine { a: c, b: s, c: -s, d: c, e: cx - c * cx + s * cy, f: cy - s * cx - c * cy }
    }

    /// Horizontal skew: points move right by `k` times their height below `y0`.
    pub fn skew_x(k: f64, y0: f64) -> Affine {
        Affine { c: k, e: -k * y0, ..Affine::IDENTITY }
    }

    /// Vertical skew: points move down by `k` times their distance right of `x0`.
    pub fn skew_y(k: f64, x0: f64) -> Affine {
        Affine { b: k, f: -k * x0, ..Affine::IDENTITY }
    }

    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// The map's linear part only: for directions (handles).
    pub fn apply_vec(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y, self.b * x + self.d * y)
    }

    /// `self` after `first`: the map that applies `first`, then `self`.
    pub fn after(&self, first: &Affine) -> Affine {
        let (a, b) = self.apply_vec(first.a, first.b);
        let (c, d) = self.apply_vec(first.c, first.d);
        let (e, f) = self.apply(first.e, first.f);
        Affine { a, b, c, d, e, f }
    }

    pub fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// The inverse map (none for a flat one).
    pub fn inverse(&self) -> Option<Affine> {
        let det = self.det();
        if det.abs() < 1e-12 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        let e = -(a * self.e + c * self.f);
        let f = -(b * self.e + d * self.f);
        Some(Affine { a, b, c, d, e, f })
    }

    /// The map `self` (in screen space) as a map of canvas space, where `view` takes canvas
    /// space to the screen.
    pub fn conjugate(&self, view: &Affine) -> Affine {
        view.inverse().map_or(Affine::IDENTITY, |back| back.after(&self.after(view)))
    }
}

/// `shape` with `m` (a map of canvas space) applied to its anchors and handles.
pub fn transformed(shape: &Shape, m: &Affine) -> Shape {
    // A block chord stretches, mirrors and leans as a block (see `model::block`).
    if let Some(b) = &shape.block {
        return shape.with_block(b.mapped(m));
    }
    let pt = |p: Pt| {
        let (t, d) = m.apply(p.t, p.d);
        Pt::new(t, d)
    };
    let dir = |h: Option<Pt>| {
        h.map(|h| {
            let (t, d) = m.apply_vec(h.t, h.d);
            Pt::new(t, d)
        })
    };
    // A wave stretched or mirrored in pitch stays a wave, made again in its new box. A
    // distorted shape (or a wave turned or skewed) keeps its drawing: its envelope's corners
    // move (an affine map of the envelope's map is the envelope of the moved corners), as long
    // as time still runs forward; else (reversed in time) it becomes a plain shape.
    if let Some(w) = shape.wave
        && shape.env.is_none()
        && m.b.abs() < 1e-12
        && m.c.abs() < 1e-12
        && let Some(w) = w.mapped(m.a, m.e, m.d, m.f)
    {
        // (What its notes were given of their own goes to where their times are mapped.)
        let marked: Vec<Anchor> = shape.anchors.iter().filter(|a| a.note.is_some()).map(|a| Anchor { at: pt(a.at), ..*a }).collect();
        let anchors = crate::model::note_grips::carry_marks(&marked, w.anchors());
        return Shape { mod_curve: shape.mod_curve, group: shape.group.clone(), nudge_ms: shape.nudge_ms, id: shape.id, link: shape.link, xf: shape.xf, anchors, wave: Some(w), ..shape.pulsed(Vec::new()) };
    }
    if shape.is_made()
        && let Some(e) = shape.envelope()
    {
        if let Some(s) = shape.distorted(e.moved(pt).quad) {
            return s;
        }
        // Too far a turn or skew would fold time back: it holds (a time mirror makes it plain).
        if m.a > 0.0 {
            return shape.clone();
        }
    }
    let anchors = shape.anchors.iter().map(|a| Anchor { at: pt(a.at), h_in: dir(a.h_in), h_out: dir(a.h_out), note: a.note }).collect();
    // A brush stroke's ink stays (its profile goes by shares of the length), its nib turned.
    Shape { ink: shape.ink.as_ref().map(|i| Box::new(i.mapped(m))), mod_curve: shape.mod_curve, group: shape.group.clone(), nudge_ms: shape.nudge_ms, id: shape.id, link: shape.link, xf: shape.xf, ..shape.pulsed(anchors) }
}

/// The shapes reversed in time about the middle of their span: the last note first. Each path
/// is also turned round, so it still runs forwards in time as drawn.
pub fn mirror_time(shapes: &[Shape]) -> Vec<Shape> {
    let Some((t0, t1, ..)) = bounds(shapes.iter()) else { return shapes.to_vec() };
    let m = Affine::scale_about(-1.0, 1.0, (t0 + t1) / 2.0, 0.0);
    shapes.iter().map(|s| transformed(s, &m).reversed()).collect()
}

/// The shapes turned upside down about the middle of their pitch range.
pub fn mirror_pitch(shapes: &[Shape]) -> Vec<Shape> {
    let Some((_, _, d0, d1)) = bounds(shapes.iter()) else { return shapes.to_vec() };
    let m = Affine::scale_about(1.0, -1.0, 0.0, (d0 + d1) / 2.0);
    shapes.iter().map(|s| transformed(s, &m)).collect()
}

/// Earliest and latest time, lowest and highest degree the paths reach.
pub fn bounds<'a>(shapes: impl Iterator<Item = &'a Shape>) -> Option<(f64, f64, f64, f64)> {
    shapes.filter_map(Shape::bounds).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3)))
}

/// A rectangle on the screen (`x0 <= x1`, `y0 <= y1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn centre(&self) -> (f64, f64) {
        ((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0)
    }

    pub fn grown(&self, by: f64) -> Rect {
        Rect { x0: self.x0 - by, y0: self.y0 - by, x1: self.x1 + by, y1: self.y1 + by }
    }
}

/// How far (points) the drawn box stands off its shapes, so its handles do not sit on anchors.
pub const BOX_PAD: f64 = 8.0;
/// How far above the box the rotate knob is.
pub const KNOB_RISE: f64 = 20.0;

/// A handle of the selection box. The sides say which edges it moves: `x` -1 the left, 1 the
/// right, 0 neither; `y` -1 the top, 1 the bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxHandle {
    Scale { x: i8, y: i8 },
    Rotate,
}

impl BoxHandle {
    pub fn is_corner(self) -> bool {
        matches!(self, BoxHandle::Scale { x, y } if x != 0 && y != 0)
    }
}

/// The box's handles and where they are drawn, around the shapes' box `r`; the knob goes below
/// when above would be higher than `top`.
pub fn box_handles(r: &Rect, top: f64) -> Vec<(BoxHandle, (f64, f64))> {
    let g = r.grown(BOX_PAD);
    let (cx, cy) = g.centre();
    let at = |s: i8, lo: f64, mid: f64, hi: f64| match s {
        -1 => lo,
        0 => mid,
        _ => hi,
    };
    let mut out: Vec<(BoxHandle, (f64, f64))> = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)]
        .into_iter()
        .map(|(x, y)| (BoxHandle::Scale { x, y }, (at(x, g.x0, cx, g.x1), at(y, g.y0, cy, g.y1))))
        .collect();
    out.push((BoxHandle::Rotate, (cx, knob_y(r, top))));
    out
}

/// The rotate knob's height: above the box, or below it when that would be higher than `top`.
pub fn knob_y(r: &Rect, top: f64) -> f64 {
    let g = r.grown(BOX_PAD);
    if g.y0 - KNOB_RISE >= top { g.y0 - KNOB_RISE } else { g.y1 + KNOB_RISE }
}

/// The box handle within `tol` of `p`, if any (`top` as for [`box_handles`]).
pub fn hit_box(r: &Rect, p: (f64, f64), tol: f64, top: f64) -> Option<BoxHandle> {
    box_handles(r, top).into_iter().find(|(_, q)| (q.0 - p.0).hypot(q.1 - p.1) <= tol).map(|(h, _)| h)
}

/// Modifier keys held during a box drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub cmd: bool,
    /// The control key itself (on macOS not cmd): on the canvas, a highlighted curve's anchors
    /// instead of its note handles (see `model::note_grips`).
    pub ctrl: bool,
}

/// Below this extent (points) an axis of the box is flat and is not scaled or skewed along.
const FLAT: f64 = 0.5;

fn ratio(new: f64, old: f64) -> f64 {
    if old.abs() < FLAT { 1.0 } else { new / old }
}

/// The screen-space map a drag of handle `h` from `from` to `to` makes of the shapes' box `r`.
/// `snap` takes a screen point to where snapping would put it (the identity when snap is off);
/// scaling snaps the edge being dragged, rotation and skew are free.
pub fn drag_map(h: BoxHandle, r: &Rect, from: (f64, f64), to: (f64, f64), m: Mods, snap: impl Fn((f64, f64)) -> (f64, f64)) -> Affine {
    let (cx, cy) = r.centre();
    let BoxHandle::Scale { x: sx, y: sy } = h else {
        let mut angle = (to.1 - cy).atan2(to.0 - cx) - (from.1 - cy).atan2(from.0 - cx);
        if m.shift {
            let step = 15f64.to_radians();
            angle = (angle / step).round() * step;
        }
        return Affine::rotate_about(angle, cx, cy);
    };
    let edge_x = if sx < 0 { r.x0 } else { r.x1 };
    let edge_y = if sy < 0 { r.y0 } else { r.y1 };
    let fixed_x = if m.alt {
        cx
    } else if sx < 0 {
        r.x1
    } else {
        r.x0
    };
    let fixed_y = if m.alt {
        cy
    } else if sy < 0 {
        r.y1
    } else {
        r.y0
    };
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if m.cmd && !h.is_corner() {
        // Skew: the dragged edge slides along itself, the opposite one (or the middle) stays.
        return if sy != 0 {
            let k = ratio(dx, edge_y - fixed_y);
            if (edge_y - fixed_y).abs() < FLAT { Affine::IDENTITY } else { Affine::skew_x(k, fixed_y) }
        } else {
            let k = ratio(dy, edge_x - fixed_x);
            if (edge_x - fixed_x).abs() < FLAT { Affine::IDENTITY } else { Affine::skew_y(k, fixed_x) }
        };
    }
    let (nx, ny) = snap((edge_x + dx, edge_y + dy));
    let mut kx = if sx != 0 { ratio(nx - fixed_x, edge_x - fixed_x) } else { 1.0 };
    let mut ky = if sy != 0 { ratio(ny - fixed_y, edge_y - fixed_y) } else { 1.0 };
    if m.shift {
        // Proportional: the axis pulled further sets both (an edge pulls the other axis along).
        let flat_x = (r.x1 - r.x0).abs() < FLAT;
        let flat_y = (r.y1 - r.y0).abs() < FLAT;
        let k = match (sx, sy) {
            (0, _) => ky,
            (_, 0) => kx,
            _ if flat_x => ky,
            _ if flat_y => kx,
            _ if (kx - 1.0).abs() >= (ky - 1.0).abs() => kx,
            _ => ky,
        };
        (kx, ky) = (k, k);
    }
    let px = if sx == 0 { cx } else { fixed_x };
    let py = if sy == 0 { cy } else { fixed_y };
    Affine::scale_about(kx, ky, px, py)
}

#[cfg(test)]
mod tests {
    use super::{Affine, BoxHandle, Mods, Rect, bounds, drag_map, hit_box, mirror_pitch, mirror_time, transformed};
    use crate::model::render::{ScaleMap, render};
    use crate::model::shapes::{Anchor, Pt, Shape, smooth};

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    fn same(a: &[Shape], b: &[Shape]) -> bool {
        let pts = |s: &Shape| s.anchors.iter().flat_map(|a| [Some(a.at), a.h_in, a.h_out]).collect::<Vec<_>>();
        a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| {
                let (p, q) = (pts(x), pts(y));
                p.len() == q.len()
                    && p.iter().zip(&q).all(|(u, v)| match (u, v) {
                        (Some(u), Some(v)) => close((u.t, u.d), (v.t, v.d)),
                        (None, None) => true,
                        _ => false,
                    })
            })
    }

    fn shapes() -> Vec<Shape> {
        vec![
            Shape {
                nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
                tangents: Vec::new(),
                wave: None,
                env: None,
                velocity: None,
                tidy: None,
                ink: None,
                inst: 0,
                anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.5, -1.0), Pt::new(3.0, 2.0)]),
                ..Default::default()
            },
            Shape {
                nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
                tangents: Vec::new(),
                wave: None,
                env: None,
                velocity: None,
                tidy: None,
                ink: None,
                inst: 1,
                anchors: vec![Anchor::corner(Pt::new(1.0, 4.0)), Anchor::corner(Pt::new(2.0, 6.0))],
                ..Default::default()
            },
        ]
    }

    /// 96 points a beat, 14 a degree, up the screen.
    const VIEW: Affine = Affine { a: 96.0, b: 0.0, c: 0.0, d: -14.0, e: 120.0, f: 400.0 };

    #[test]
    fn maps_compose_and_invert() {
        let maps = [
            Affine::scale_about(2.0, -0.5, 10.0, 20.0),
            Affine::rotate_about(0.7, 50.0, -3.0),
            Affine::skew_x(0.4, 12.0),
            Affine::skew_y(-1.3, 7.0),
            Affine { e: 3.0, f: 4.0, ..Affine::IDENTITY },
        ];
        for m in maps {
            let back = m.inverse().unwrap();
            for p in [(0.0, 0.0), (13.0, -7.5), (100.0, 42.0)] {
                let q = m.apply(p.0, p.1);
                assert!(close(back.apply(q.0, q.1), p), "{m:?}");
            }
            assert!(close(back.after(&m).apply(5.0, 6.0), (5.0, 6.0)));
        }
        let r = Affine::rotate_about(std::f64::consts::FRAC_PI_2, 0.0, 0.0);
        assert!(close(r.apply(1.0, 0.0), (0.0, 1.0)), "a quarter turn clockwise on screen");
    }

    #[test]
    fn a_transform_then_its_inverse_gives_the_shapes_back() {
        let orig = shapes();
        for screen in [Affine::rotate_about(0.4, 300.0, 350.0), Affine::skew_x(0.8, 360.0), Affine::scale_about(1.7, 0.6, 200.0, 380.0)] {
            let m = screen.conjugate(&VIEW);
            let there: Vec<Shape> = orig.iter().map(|s| transformed(s, &m)).collect();
            assert!(!same(&there, &orig));
            let back = screen.inverse().unwrap().conjugate(&VIEW);
            let again: Vec<Shape> = there.iter().map(|s| transformed(s, &back)).collect();
            assert!(same(&again, &orig));
        }
    }

    #[test]
    fn a_screen_rotation_is_a_rotation_on_the_screen() {
        // Rotating a quarter turn on screen: a flat line of 96 points becomes an upright one of
        // 96 points, i.e. 96 / 14 degrees tall, whatever the units.
        let line = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(1.0, 0.0))],
            ..Default::default()
        };
        let (cx, cy) = VIEW.apply(0.5, 0.0);
        let m = Affine::rotate_about(-std::f64::consts::FRAC_PI_2, cx, cy).conjugate(&VIEW);
        let r = transformed(&line, &m);
        let (a, b) = (r.anchors[0].at, r.anchors[1].at);
        assert!((a.t - 0.5).abs() < 1e-9 && (b.t - 0.5).abs() < 1e-9);
        assert!(((a.d - b.d).abs() - 96.0 / 14.0).abs() < 1e-9);
    }

    #[test]
    fn mirroring_twice_is_the_identity() {
        let s = shapes();
        assert!(same(&mirror_time(&mirror_time(&s)), &s));
        assert!(same(&mirror_pitch(&mirror_pitch(&s)), &s));
        assert_eq!(bounds(mirror_time(&s).iter()).map(|b| (b.0, b.1)), bounds(s.iter()).map(|b| (b.0, b.1)), "in place");
        assert!(!same(&mirror_time(&s), &s));
    }

    #[test]
    fn a_time_mirror_plays_the_pitches_backwards() {
        // A step up: a beat on c, then a beat on e (degrees 0 and 2 of c major).
        let scale = ScaleMap::new(0, "major");
        let step = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: [(0.0, 0.0), (1.0, 0.0), (1.0, 2.0), (2.0, 2.0)].iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect(),
            ..Default::default()
        };
        let notes = |s: &[Shape]| {
            render(s, &scale, crate::model::grid::Steps::per_cycle(16), 4 * 960)
                .iter()
                .map(|n| (n.key.pitch, n.key.start, n.key.length))
                .collect::<Vec<_>>()
        };
        assert_eq!(notes(std::slice::from_ref(&step)), vec![(48, 0, 960), (52, 960, 960)]);
        let mut back = notes(&mirror_time(std::slice::from_ref(&step)));
        back.sort_by_key(|n| n.1);
        assert_eq!(back, vec![(52, 0, 960), (48, 960, 960)], "e then c");
        let mut down = notes(&mirror_pitch(std::slice::from_ref(&step)));
        down.sort_by_key(|n| n.1);
        assert_eq!(down, vec![(52, 0, 960), (48, 960, 960)], "upside down: a step down");
    }

    #[test]
    fn box_drags_scale_rotate_and_skew_as_the_handles_say() {
        let r = Rect { x0: 100.0, y0: 100.0, x1: 200.0, y1: 150.0 };
        let free = |p: (f64, f64)| p;
        let none = Mods::default();
        // The right edge pulled 50 to the right: one and a half times as wide, left edge fixed.
        let m = drag_map(BoxHandle::Scale { x: 1, y: 0 }, &r, (208.0, 125.0), (258.0, 140.0), none, free);
        assert!(close(m.apply(100.0, 100.0), (100.0, 100.0)) && close(m.apply(200.0, 150.0), (250.0, 150.0)));
        // Alt: about the centre.
        let m = drag_map(BoxHandle::Scale { x: 1, y: 0 }, &r, (208.0, 125.0), (258.0, 125.0), Mods { alt: true, ..none }, free);
        assert!(close(m.apply(100.0, 100.0), (50.0, 100.0)));
        // A corner with shift keeps proportions.
        let m = drag_map(BoxHandle::Scale { x: 1, y: 1 }, &r, (208.0, 158.0), (308.0, 160.0), Mods { shift: true, ..none }, free);
        assert!(close(m.apply(200.0, 150.0), (300.0, 200.0)));
        // Snapping puts the dragged edge on the snapped place.
        let m = drag_map(BoxHandle::Scale { x: 0, y: -1 }, &r, (150.0, 92.0), (150.0, 71.0), none, |p| (p.0, (p.1 / 10.0).round() * 10.0));
        assert!(close(m.apply(150.0, 100.0), (150.0, 80.0)) && close(m.apply(150.0, 150.0), (150.0, 150.0)));
        // Rotate, in 15 degree steps with shift.
        let m = drag_map(BoxHandle::Rotate, &r, (150.0, 72.0), (190.0, 80.0), Mods { shift: true, ..none }, free);
        let angle = m.b.atan2(m.a).to_degrees();
        assert!((angle / 15.0 - (angle / 15.0).round()).abs() < 1e-9 && angle > 0.0);
        assert!(close(m.apply(150.0, 125.0), (150.0, 125.0)), "about the centre");
        // Cmd on the top edge skews: the top slides, the bottom stays.
        let m = drag_map(BoxHandle::Scale { x: 0, y: -1 }, &r, (150.0, 92.0), (180.0, 92.0), Mods { cmd: true, ..none }, free);
        assert!(close(m.apply(100.0, 100.0), (130.0, 100.0)) && close(m.apply(100.0, 150.0), (100.0, 150.0)));
        // A flat box (a horizontal line) is not stretched along its flat axis.
        let flat = Rect { x0: 100.0, y0: 100.0, x1: 200.0, y1: 100.0 };
        let m = drag_map(BoxHandle::Scale { x: 1, y: 1 }, &flat, (208.0, 108.0), (308.0, 150.0), none, free);
        assert!(close(m.apply(200.0, 100.0), (300.0, 100.0)));
        assert_eq!(hit_box(&r, (150.0, 72.0), 6.0, 0.0), Some(BoxHandle::Rotate));
        assert_eq!(hit_box(&r, (150.0, 178.0), 6.0, 80.0), Some(BoxHandle::Rotate), "no room above: below");
        assert_eq!(hit_box(&r, (92.0, 92.0), 6.0, 0.0), Some(BoxHandle::Scale { x: -1, y: -1 }));
        assert_eq!(hit_box(&r, (150.0, 125.0), 6.0, 0.0), None);
    }
}
