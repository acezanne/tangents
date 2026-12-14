//! Grouping canvas shapes (the rules are `model::group`'s), as drawing programs do it.
//!
//! - **Group** (the shape menu, cmd g) puts two or more selected units (shapes, or groups) in
//!   a new group; **ungroup** (the menu, cmd shift g) undoes the selected groups one level. An
//!   undo step each.
//! - A click on any member selects its whole group (a marquee too); the group's box and handles
//!   move, stretch and turn all of it together, about the group's box. Duplicate, delete, "move
//!   to" (its note shapes; its curves stay curves) and the bar buttons take all of it.
//! - **Inside a group**: a double-click on a member enters its group (isolation): its members
//!   are picked one by one (a group in it as one), everything else is drawn dimmed. Escape, or
//!   a click outside the group, leaves it.
//! - **Direct select**: cmd-click picks the member under the pointer alone, without entering.
//!   (Alt is the canvas's timing modifier: alt wheel nudges, alt double-click resets.) A member
//!   picked so, or inside its group, is edited alone; "remove from group" in its menu takes it
//!   out. A group left with one member is no more.
//! - Members on a hidden layer stay hidden and are not picked, but are selected and move with
//!   their group.

use super::Tangents;
use crate::model::group;

impl Tangents {
    /// The selection grown to whole groups (at the level being edited).
    pub(super) fn with_groups(&self, sel: &[usize]) -> Vec<usize> {
        group::closure(&self.canvas.shapes, sel, &self.view.group_iso)
    }

    /// Whether the selection can be grouped, and whether it holds a group (to ungroup).
    pub(super) fn group_state(&self) -> (bool, bool) {
        let (s, sel, iso) = (&self.canvas.shapes, &self.view.shape_sel, &self.view.group_iso);
        (group::can_group(s, sel, iso), group::has_group(s, sel, iso))
    }

    /// Whether the selection is part of a group but not all of it (picked inside it): "remove
    /// from group".
    pub(super) fn group_member_picked(&self) -> bool {
        let sel = &self.view.shape_sel;
        let deeper = |i: &usize| self.canvas.shapes.get(*i).is_some_and(|s| s.group.len() > self.view.group_iso.len());
        let inside = !self.view.group_iso.is_empty()
            && sel.iter().any(|i| self.canvas.shapes.get(*i).is_some_and(|s| s.group.starts_with(&self.view.group_iso)));
        (sel.iter().any(deeper) && self.with_groups(sel) != *sel) || inside
    }

    /// Groups (`true`) or ungroups the selection: one undo step.
    pub(super) fn group_selection(&mut self, on: bool) {
        let (s, sel, iso) = (&self.canvas.shapes, self.view.shape_sel.clone(), self.view.group_iso.clone());
        let all = match on {
            true if group::can_group(s, &sel, &iso) => group::grouped(s, &sel, &iso),
            false if group::has_group(s, &sel, &iso) => group::ungrouped(s, &sel, &iso),
            _ => return,
        };
        self.edit_shapes(if on { "group" } else { "ungroup" }, all);
    }

    /// The selection taken out of its groups (to the level being edited): one undo step.
    pub(super) fn remove_from_group(&mut self) {
        let iso = self.view.group_iso.clone();
        // Inside a group: out of it altogether.
        let level = if iso.is_empty() { iso.clone() } else { iso[..iso.len() - 1].to_vec() };
        let all = group::removed(&self.canvas.shapes, &self.view.shape_sel, &level);
        if all != self.canvas.shapes {
            self.edit_shapes("remove-from-group", all);
        }
        self.leave_group_if_gone();
    }

    /// Into the group of shape `i` (one level deeper): `i` selected alone there.
    pub(super) fn enter_group(&mut self, i: usize) {
        let Some(u) = self.canvas.shapes.get(i).and_then(|s| group::unit(s, &self.view.group_iso)).filter(|u| !u.is_empty()) else { return };
        self.view.group_iso = u;
        self.view.shape_sel = self.with_groups(&[i]);
        self.view.anchor_sel = None;
    }

    /// Out of the group being edited (its whole selected again). False if not inside one.
    pub(super) fn leave_group(&mut self) -> bool {
        if self.view.group_iso.is_empty() {
            return false;
        }
        let iso = std::mem::take(&mut self.view.group_iso);
        self.view.shape_sel = self.canvas.shapes.iter().enumerate().filter(|(_, s)| s.group.starts_with(&iso)).map(|(i, _)| i).collect();
        self.view.anchor_sel = None;
        true
    }

    /// Out of a group that is no more (dissolved, undone).
    pub(super) fn leave_group_if_gone(&mut self) {
        let iso = &self.view.group_iso;
        if !iso.is_empty() && !self.canvas.shapes.iter().any(|s| s.group.starts_with(iso)) {
            self.view.group_iso.clear();
        }
    }

    /// The shapes outside the group being edited (drawn dimmed); none outside a group.
    pub(super) fn outside_group(&self) -> Vec<usize> {
        let iso = &self.view.group_iso;
        // None inside a group that is no more (undone, dissolved).
        if iso.is_empty() || !self.canvas.shapes.iter().any(|s| s.group.starts_with(iso)) {
            return Vec::new();
        }
        self.canvas.shapes.iter().enumerate().filter(|(_, s)| !s.group.starts_with(iso)).map(|(i, _)| i).collect()
    }

    /// The groups not heard: muted, or (while any is soloed) not soloed.
    pub(super) fn groups_quiet(&self) -> Vec<u64> {
        let (m, so) = (&self.projects.meta.group_muted, &self.projects.meta.group_soloed);
        group::ids(&self.canvas.shapes).into_iter().filter(|g| m.contains(g) || (!so.is_empty() && !so.contains(g))).collect()
    }

    /// Whether the selection is one or more whole groups (its box drawn as a group's).
    pub(super) fn selection_is_group(&self) -> bool {
        let sel = &self.view.shape_sel;
        sel.len() > 1 && group::has_group(&self.canvas.shapes, sel, &self.view.group_iso) && self.with_groups(sel) == *sel
    }
}

/// Screenshot steps (see `look`): `group-demo` (a line on the synth, one on a second instrument
/// and a modulation curve, grouped and selected), `group-enter` (inside that group, its first
/// member picked), `group-two` (a second group of two lines, nothing selected). None: not one of
/// these.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use crate::model::shapes::{Anchor, Pt, Shape};
    match name {
        "group-demo" => {
            let _ = app.update(super::Message::SetEditor(crate::state::Editor::Canvas));
            while app.studio.bars() < 4 {
                let _ = app.update(super::Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
            }
            if app.studio.instruments().len() < 2 {
                let _ = app.update(super::Message::AddInstrument);
            }
            let (v, h) = (app.canvas_view(), app.view.roll_size.height);
            let d = |f: f32| v.to_pt(0.0, h * f).d.round();
            let w = app.view.roll_size.width;
            let t = |f: f32| (v.to_pt(w * f, 0.0).t * 4.0).round().max(0.0) / 4.0;
            let line = |inst: usize, a: (f64, f64), b: (f64, f64)| {
                Shape::new(inst, vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))])
            };
            let mut curve = line(0, (t(0.08), d(0.75)), (t(0.45), d(0.45)));
            curve.mod_curve = true;
            let mut all = app.canvas.shapes.clone();
            let first = all.len();
            all.extend([line(0, (t(0.08), d(0.35)), (t(0.3), d(0.25))), line(1, (t(0.22), d(0.55)), (t(0.45), d(0.6))), curve]);
            app.edit_shapes("look", all);
            let _ = app.update(super::Message::SetCanvasTool(crate::state::CanvasTool::Select));
            app.view.shape_sel = (first..first + 3).collect();
            app.group_selection(true);
            app.view.shape_sel = app.with_groups(&[first]);
            Some(true)
        }
        // A second group (two lines on the synth), beside the first; neither selected.
        "group-two" => {
            let (v, h) = (app.canvas_view(), app.view.roll_size.height);
            let d = |f: f32| v.to_pt(0.0, h * f).d.round();
            let w = app.view.roll_size.width;
            let t = |f: f32| (v.to_pt(w * f, 0.0).t * 4.0).round().max(0.0) / 4.0;
            let line = |a: (f64, f64), b: (f64, f64)| Shape::new(0, vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))]);
            let mut all = app.canvas.shapes.clone();
            let first = all.len();
            all.extend([line((t(0.55), d(0.3)), (t(0.72), d(0.4))), line((t(0.6), d(0.55)), (t(0.85), d(0.5)))]);
            app.edit_shapes("look", all);
            app.view.group_iso.clear();
            app.view.shape_sel = vec![first, first + 1];
            app.group_selection(true);
            app.view.shape_sel.clear();
            Some(true)
        }
        "group-enter" => {
            let i = app.canvas.shapes.iter().position(|s| !s.group.is_empty())?;
            app.view.group_iso.clear();
            app.enter_group(i);
            Some(true)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
