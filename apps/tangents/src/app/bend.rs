//! Editing a physics tangent's curve by hand (the curve and its fit: `model::bend`).
//!
//! **Handles.** The tangent open in the lone selected shape's panel (its chip), when its path
//! shows (it changes anything), shows its path's bezier anchors on the canvas: small dots
//! ringed in its colour (a circle where the path is smooth, a square at a corner: a bounce),
//! and the selected anchor's two handles. A pure physics path is drawn exactly as solved; the
//! anchors are its fit, made when it is solved again (cached, not per frame). While a tangent
//! is open its anchors and handles are taken before the shape's own.
//!
//! **Dragging.** An anchor drags in time and value: its time snaps to the grid with snap on
//! (alt: free; its value is always free), it cannot pass its neighbours, and the first and the
//! last stay at the shape's start and end in time (their value moves). A handle bends its
//! segment: a smooth joint stays smooth (the other handle turns with it, keeping its own
//! length), alt breaks it into a corner; a corner stays one. A handle stays within its segment
//! in time (the curve keeps one value at each time). Double-click the path to add an anchor
//! (the curve unchanged); double-click an anchor, or delete with one selected, to remove it
//! (not the ends). Every drag is one undo step, and the notes or the matrix follow as it goes.
//!
//! **The override.** The first edit makes the curve the tangent's own (`Tangent::curve`, kept
//! in its shape's frame): from then on it is what is drawn, played and read by the matrix. The
//! settings stay, live and stored, but move nothing while the curve is the user's: the physics
//! section's header in the panel reads "edited" (in the tangent's colour) instead of "physics",
//! and an open ring marks the path's start on the canvas. Reset to physics (a click on that
//! header, "tangent n: reset to physics" in the shape's context menu, or a double-click on the
//! ring) drops the curve: the path is solved from the settings as they are now (one undo step; undo brings the
//! curve back).

use super::Tangents;
use super::canvas::CanvasDrag;
use super::physics::{PhysMsg, tangent_color};
use crate::model::bend::{self, Curve, Space};
use crate::model::canvas::{GRIP_TOL, HIT_TOL};
use crate::model::notes::DRAG_THRESHOLD;
use crate::model::physics as phys;
use crate::model::shapes::{self, Pt, Shape, Side};
use crate::model::transform::Mods;
use crate::ui::canvas::{BADGE_R, BendMarks, badge_spot};
use iced::Point;
use std::hash::{Hash, Hasher};

/// The open tangent's curve, as it shows.
struct Open {
    id: u64,
    k: usize,
    space: Space,
    curve: Curve,
}

/// A drag on the open tangent's curve: the anchor (and handle) held, the curve and its frame
/// when it began, and the gesture once the pointer has really moved.
#[derive(Clone, Debug)]
pub struct BendDrag {
    id: u64,
    anchor: usize,
    side: Option<Side>,
    orig: Curve,
    space: Space,
    from: Point,
    gesture: Option<(String, u64)>,
}

/// The fit last made (a key of the shape and settings it was made for, see
/// [`Tangents::solved_fit`]).
pub type FitCache = std::sync::Mutex<Option<(u64, Curve)>>;

impl Tangents {
    /// The tangent's path fitted, made again only when its shape or settings changed.
    fn solved_fit(&self, s: &Shape, t: &phys::Tangent) -> Option<Curve> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        crate::ui::canvas::hash_shapes(std::slice::from_ref(s), &mut h);
        let set = &t.settings;
        t.order.hash(&mut h);
        [set.gravity, set.inertia, set.friction, set.attraction].map(f32::to_bits).hash(&mut h);
        let key = h.finish();
        if let Ok(c) = self.phys.fits.lock()
            && let Some((k, c)) = c.as_ref()
            && *k == key
        {
            return Some(c.clone());
        }
        let c = phys::solved_curve(s, t)?;
        if let Ok(mut cache) = self.phys.fits.lock() {
            *cache = Some((key, c.clone()));
        }
        Some(c)
    }

    /// The open tangent whose anchors show (see the module notes).
    fn bend_open(&self) -> Option<Open> {
        if self.view.canvas_tool != crate::state::CanvasTool::Select {
            return None;
        }
        let [i] = self.view.shape_sel.as_slice() else { return None };
        let id = self.phys.open?;
        let s = self.shown_shape(*i).filter(|s| self.shape_editable(s))?;
        let (k, t) = s.tangents.iter().enumerate().find(|(_, t)| t.id == id)?;
        if !t.changes() {
            return None;
        }
        let space = phys::Frame::of(&s)?.space();
        if space.span <= 1e-9 {
            return None;
        }
        let curve = match &t.curve {
            Some(c) => c.clone(),
            None => self.solved_fit(&s, t)?,
        };
        (curve.len() >= 2).then_some(Open { id, k, space, curve })
    }

    /// What the canvas draws of the open tangent (see `ui::canvas::BendMarks`).
    pub(super) fn bend_marks(&self) -> Option<BendMarks> {
        let o = self.bend_open()?;
        let sel = self.phys.bend_sel.filter(|i| *i < o.curve.len());
        Some(BendMarks { anchors: o.space.on_canvas(&o.curve), color: tangent_color(o.k), sel })
    }

    /// The edited tangent of the lone selected shape whose mark is under `at`.
    fn badge_under(&self, at: Point) -> Option<u64> {
        let [i] = self.view.shape_sel.as_slice() else { return None };
        let s = self.shown_shape(*i)?;
        let f = phys::Frame::of(&s)?;
        let v = self.canvas_view();
        s.tangents.iter().find_map(|t| {
            let pts = bend::flatten(&f.space().on_canvas(t.curve.as_ref()?));
            let scr = |q: Pt| {
                let (x, y) = v.to_screen(q);
                Point::new(x, y)
            };
            let (p, toward) = (scr(*pts.first()?), scr(pts[pts.len().min(4) - 1]));
            (badge_spot(p, toward).distance(at) <= BADGE_R + 3.0).then_some(t.id)
        })
    }

    /// A press with the select tool on the open tangent's curve (see the module notes): true
    /// when it took it.
    pub(super) fn bend_press(&mut self, at: Point, double: bool) -> bool {
        if double && let Some(id) = self.badge_under(at) {
            self.physics_msg(PhysMsg::Reset(id));
            return true;
        }
        let Some(o) = self.bend_open() else { return false };
        let v = self.canvas_view();
        let to = move |q: Pt| v.to_screen(q);
        let on = o.space.on_canvas(&o.curve);
        let p = (at.x, at.y);
        match bend::grip_under(&on, self.phys.bend_sel, p, GRIP_TOL, to) {
            Some((i, None)) if double => {
                if let Some(c) = bend::removed(&o.curve, i) {
                    self.phys.bend_sel = None;
                    self.bend_write("bend-remove", o.id, c);
                }
                true
            }
            Some((anchor, side)) => {
                if side.is_none() {
                    self.phys.bend_sel = Some(anchor);
                }
                let d = BendDrag { id: o.id, anchor, side, orig: o.curve, space: o.space, from: at, gesture: None };
                self.canvas.drag = Some(CanvasDrag::Bend(d));
                true
            }
            None if double => {
                let Some(on_path) = shapes::nearest(&Shape::new(0, on), p, to).filter(|n| n.dist <= HIT_TOL) else { return false };
                // The shape's own path nearer: its double-click (an anchor of its own).
                let shape = self.view.shape_sel.first().and_then(|i| self.shown_shape(*i)).and_then(|s| shapes::nearest(&s, p, to));
                if shape.is_some_and(|s| s.dist < on_path.dist) {
                    return false;
                }
                self.phys.bend_sel = Some(on_path.seg + 1);
                self.bend_write("bend-add", o.id, bend::inserted(&o.curve, on_path.seg, on_path.u));
                true
            }
            None => {
                self.phys.bend_sel = None;
                false
            }
        }
    }

    /// Delete with an anchor of the open tangent selected: it goes (not an end). True when it
    /// took the key.
    pub(super) fn bend_delete(&mut self) -> bool {
        let Some(i) = self.phys.bend_sel else { return false };
        let Some(o) = self.bend_open() else { return false };
        match bend::removed(&o.curve, i) {
            Some(c) => {
                self.phys.bend_sel = None;
                self.bend_write("bend-remove", o.id, c);
            }
            None => self.status = Some(("a tangent's ends stay".into(), std::time::Instant::now())),
        }
        true
    }

    /// One step of a drag on the open tangent's curve: the curve as the pointer has it now,
    /// heard and drawn.
    pub(super) fn bend_drag(&mut self, mut d: BendDrag, at: Point, mods: Mods) -> BendDrag {
        if d.gesture.is_none() {
            if d.from.distance(at) < DRAG_THRESHOLD {
                return d;
            }
            d.gesture = Some((self.studio.gesture("bend"), self.new_mark()));
        }
        let Some((key, mark)) = d.gesture.clone() else { return d };
        let v = self.canvas_view();
        let delta = v.to_pt(at.x, at.y).sub(v.to_pt(d.from.x, d.from.y));
        let sp = d.space;
        let unit = |p: Pt| Pt::new((p.t - sp.t0) / sp.span, (p.d - sp.lo) / sp.extent);
        let on = sp.on_canvas(&d.orig);
        let Some(a) = on.get(d.anchor) else { return d };
        let curve = match d.side {
            None => {
                let mut q = a.at.add(delta);
                if self.view.snap && !mods.alt {
                    let step = self.steps().beats().max(1e-9);
                    q.t = (q.t / step).round() * step;
                }
                bend::moved_anchor(&d.orig, d.anchor, unit(q))
            }
            Some(side) => {
                let h = match side {
                    Side::In => a.h_in,
                    Side::Out => a.h_out,
                };
                let end = a.at.add(h.unwrap_or_default()).add(delta);
                let (sx, sy) = (f64::from(v.vp.px_per_beat) * sp.span, f64::from(v.row_h) * sp.extent);
                bend::bent(&d.orig, d.anchor, side, unit(end), mods.alt, sx, sy)
            }
        };
        self.bend_set(&key, mark, d.id, curve);
        d
    }

    /// The drag let go: its gesture ends (one undo step).
    pub(super) fn bend_release(&mut self, d: &BendDrag) {
        if d.gesture.is_some() {
            self.studio.end_gesture();
        }
    }

    /// Within gesture `key`: tangent `id`'s curve is `c`; the notes and the matrix follow.
    fn bend_set(&mut self, key: &str, mark: u64, id: u64, c: Curve) {
        let mut shapes = self.canvas.shapes.clone();
        let Some(t) = shapes.iter_mut().flat_map(|s| s.tangents.iter_mut()).find(|t| t.id == id) else { return };
        if t.curve.as_ref() == Some(&c) {
            return;
        }
        t.curve = Some(c);
        let r = self.commit(key, mark, shapes);
        self.report(r);
        self.apply_matrix();
    }

    /// Tangent `id`'s curve set to `c`: one undo step.
    fn bend_write(&mut self, what: &str, id: u64, c: Curve) {
        self.physics_edit(what, |_, shapes| {
            if let Some(t) = shapes.iter_mut().flat_map(|s| s.tangents.iter_mut()).find(|t| t.id == id) {
                t.curve = Some(c);
            }
        });
    }
}

/// Look steps (see `look`): `bend-select:<i>` (the open tangent's anchor i selected: its
/// handles show), `bend-hold` (its middle anchor held and pulled down, not let go),
/// `bend-edit` (so, let go: the curve the user's own), `bend-reset` (back to physics). None when `name` is none of them.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use crate::ui::canvas::CanvasInput;
    let press = |app: &mut Tangents, at: Point| {
        let _ = app.update(super::Message::Canvas(CanvasInput::Press { at, mods: Mods::default(), double: false }));
    };
    let middle = |app: &Tangents| {
        let m = app.bend_marks()?.anchors;
        let (x, y) = app.canvas_view().to_screen(m[m.len() / 2].at);
        Some(Point::new(x, y))
    };
    if let Some(i) = name.strip_prefix("bend-select:") {
        let Ok(i) = i.parse::<usize>() else { return Some(false) };
        let Some(a) = app.bend_marks().and_then(|m| m.anchors.get(i).copied()) else { return Some(false) };
        let (x, y) = app.canvas_view().to_screen(a.at);
        press(app, Point::new(x, y));
        let _ = app.update(super::Message::Canvas(CanvasInput::Release { at: Point::new(x, y) }));
        return Some(true);
    }
    if name == "bend-reset" {
        let Some(id) = app.phys.open else { return Some(false) };
        app.physics_msg(PhysMsg::Reset(id));
        return Some(true);
    }
    if name == "bend-hold" || name == "bend-edit" {
        let Some(p) = middle(app) else { return Some(false) };
        press(app, p);
        for k in 1..=6 {
            let at = Point::new(p.x, p.y + 7.0 * k as f32);
            let _ = app.update(super::Message::Canvas(CanvasInput::Drag { at, mods: Mods { alt: true, ..Mods::default() } }));
        }
        if name == "bend-edit" {
            let _ = app.update(super::Message::Canvas(CanvasInput::Release { at: Point::new(p.x, p.y + 42.0) }));
        }
        return Some(true);
    }
    None
}

#[cfg(test)]
pub(super) mod tests;
