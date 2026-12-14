//! The select tool's point subselection: a marquee selects the shapes it touches, as ever, and
//! also the points (anchors) inside it, across every touched shape. Subselected points are drawn
//! filled (the others of their shapes hollow). Dragging one of them moves them all by the same
//! amount (snap on: the grabbed point lands on the grid and a pitch line, the others follow it),
//! one undo step; a shape whose every point moves is moved whole. Arrows nudge them. A press on
//! another point drags it alone and lets the subselection go; a click on empty canvas or escape
//! lets it go too. Waves and distorted shapes make their points, so they have none to pick.

use super::Tangents;
use super::canvas_edit::EditDrag;
use crate::model::canvas::GRIP_TOL;
use crate::model::shapes::{Pt, Shape};
use iced::Point;

/// `orig` (shapes by index) with the points `points` (shape, anchor) moved by `(dt, dd)`; a
/// shape with all its points in moves whole (its drawing, smoothing and ink with it).
pub fn moved_points(orig: &[(usize, Shape)], points: &[(usize, usize)], dt: f64, dd: f64) -> Vec<(usize, Shape)> {
    orig.iter()
        .map(|(i, s)| {
            let mine: Vec<usize> = points.iter().filter(|(k, _)| k == i).map(|(_, a)| *a).collect();
            if mine.len() >= s.anchors.len() && (0..s.anchors.len()).all(|a| mine.contains(&a)) {
                return (*i, s.shifted(dt, dd));
            }
            let mut s = s.clone();
            for a in mine {
                if let Some(an) = s.anchors.get_mut(a) {
                    an.at = an.at.add(Pt::new(dt, dd));
                }
            }
            (*i, s)
        })
        .collect()
}

impl Tangents {
    /// The point subselection as it stands: points of selected shapes whose points are edited
    /// by hand, that are still there.
    pub(super) fn points(&self) -> Vec<(usize, usize)> {
        let shapes = &self.canvas.shapes;
        self.view
            .point_sel
            .iter()
            .copied()
            .filter(|(i, a)| self.view.shape_sel.contains(i) && shapes.get(*i).is_some_and(|s| !s.is_made() && *a < s.anchors.len()))
            .collect()
    }

    /// The points inside the screen rectangle from `from` to `to`, of the selected shapes.
    pub(super) fn points_in(&self, from: Point, to: Point) -> Vec<(usize, usize)> {
        let v = self.canvas_view();
        let (x0, x1, y0, y1) = (from.x.min(to.x), from.x.max(to.x), from.y.min(to.y), from.y.max(to.y));
        let mut out = Vec::new();
        let shown = self.shown_shapes();
        for &i in &self.view.shape_sel {
            let Some(s) = shown.get(i).filter(|s| !s.is_made()) else { continue };
            for (a, an) in s.anchors.iter().enumerate() {
                let (x, y) = v.to_screen(an.at);
                if (x0..=x1).contains(&x) && (y0..=y1).contains(&y) {
                    out.push((i, a));
                }
            }
        }
        out
    }

    /// The subselected point under the screen point `at`, if any (the topmost shape's).
    pub(super) fn point_under(&self, at: Point) -> Option<(usize, usize)> {
        let v = self.canvas_view();
        let shown = self.shown_shapes();
        self.points().into_iter().rev().find(|(i, a)| {
            shown.get(*i).and_then(|s| s.anchors.get(*a)).is_some_and(|an| {
                let (x, y) = v.to_screen(an.at);
                (x - at.x).hypot(y - at.y) <= GRIP_TOL
            })
        })
    }

    /// One step of a subselection drag held by point `grab`: every subselected point moved as
    /// the grabbed one is (snapped as a lone point is).
    pub(super) fn points_dragged(&self, d: &EditDrag, grab: (usize, usize), at: Point) -> Vec<(usize, Shape)> {
        let v = self.canvas_view();
        let Some(g) = d.orig.iter().find(|(i, _)| *i == grab.0).and_then(|(_, s)| s.anchors.get(grab.1)).map(|a| a.at) else { return Vec::new() };
        let (a, b) = (v.to_pt(d.from.x, d.from.y), v.to_pt(at.x, at.y));
        let to = self.snap(g.add(b.sub(a)));
        moved_points(&d.orig, &self.points(), to.t - g.t, to.d - g.d)
    }

    /// Arrows: the subselection nudged (false: there is none).
    pub(super) fn nudge_points(&mut self, dt: f64, dd: f64) -> bool {
        let points = self.points();
        if points.is_empty() {
            return false;
        }
        let mut idx: Vec<usize> = points.iter().map(|p| p.0).collect();
        idx.sort_unstable();
        idx.dedup();
        // On the shapes as they show (see `model::shape_xf`), carried back.
        let base: Vec<(usize, Shape)> = idx.iter().map(|i| (*i, self.canvas.shapes[*i].clone())).collect();
        let orig: Vec<(usize, Shape)> = idx.iter().filter_map(|i| self.shown_shape(*i).map(|s| (*i, s))).collect();
        let mut all = self.canvas.shapes.clone();
        for (i, s) in self.backed(&base, moved_points(&orig, &points, dt, dd)) {
            all[i] = s;
        }
        self.edit_shapes("nudge-points", all);
        true
    }
}

#[cfg(test)]
mod tests;
