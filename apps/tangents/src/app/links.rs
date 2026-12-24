//! Linked copies on the canvas (see `model::link` for what they are and `ui::links` for how they
//! show): their lines, the scissors that unlink one, and the scissors' tooltip. The copies are
//! linked where they are made, and edits reach all of them in `Tangents::commit`.

use super::Tangents;
use crate::ui::links;

impl Tangents {
    /// The selected shapes' lines to their linked copies on the canvas; none (and no work) while
    /// nothing linked is selected.
    pub(super) fn link_groups(&self) -> Vec<links::Group> {
        let picked: Vec<u64> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).map(|s| s.link).filter(|l| *l != 0).collect();
        if picked.is_empty() {
            return Vec::new();
        }
        let (insts, curves, groups) = (self.inst_flags(), self.curve_flags(), self.group_view_flags().1);
        let hidden = |s: &crate::model::shapes::Shape| {
            let layer = if s.mod_curve { curves.1 } else { insts.get(s.inst).is_some_and(|f| f.1) };
            !picked.contains(&s.link) || layer || s.group.iter().any(|g| groups.contains(g))
        };
        links::groups(&self.shown_shapes(), self.canvas_view(), self.view.roll_size, hidden, self.editable_mask())
    }

    /// The scissors on shape `i`'s line: it is linked to nothing from now on (one undo step).
    pub(super) fn unlink(&mut self, i: usize) {
        let mut all = self.canvas.shapes.clone();
        let Some(s) = all.get_mut(i).filter(|s| s.link != 0) else { return };
        s.link = 0;
        self.hover_item(super::margin::Owner::Canvas, None);
        self.edit_shapes("unlink", all);
    }
}

/// Screenshot steps (see `look`): `links-demo` (a curve and two linked copies, nothing selected),
/// `links-two` (a second line and its copy), `links-track` (the synth duplicated),
/// `links-select` (the first shape selected), `links-hide` (only the first bar's kept, the second instrument hidden).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use super::Message;
    use crate::model::shapes::{Anchor, Pt, Shape, smooth};
    use crate::state::{CanvasTool, Editor};
    match name {
        "links-demo" => {
            let _ = app.update(Message::SetEditor(Editor::Canvas));
            while app.studio.bars() < 4 {
                let _ = app.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
            }
            let _ = app.update(Message::SetCanvasTool(CanvasTool::Select));
            app.edit_shapes("look", vec![Shape::new(0, smooth(&[Pt::new(0.5, 2.0), Pt::new(1.5, 7.0), Pt::new(2.75, 4.0), Pt::new(3.5, 8.0)]))]);
            app.view.shape_sel = vec![0];
            let _ = app.update(Message::Duplicate);
            let _ = app.update(Message::Duplicate);
            app.view.shape_sel.clear();
            app.centre_canvas();
            Some(true)
        }
        "links-two" => {
            let mut all = app.canvas.shapes.clone();
            let n = all.len();
            all.push(Shape::new(0, vec![Anchor::corner(Pt::new(1.0, 2.5)), Anchor::corner(Pt::new(3.0, 3.5))]));
            app.edit_shapes("look", all);
            app.view.shape_sel = vec![n];
            let _ = app.update(Message::Duplicate);
            app.view.shape_sel.clear();
            Some(true)
        }
        "links-track" => {
            app.duplicate_channel(crate::model::mix::Channel::Inst(0));
            app.view.shape_sel.clear();
            Some(true)
        }
        "links-select" => {
            app.view.shape_sel = vec![0];
            Some(true)
        }
        "links-hide" => {
            let all = app.canvas.shapes.iter().filter(|s| s.anchors.first().is_some_and(|a| a.at.t < 4.0)).cloned().collect();
            app.edit_shapes("look", all);
            let t = app.studio.instruments().get(1)?.track;
            app.projects.toggle_view_flag(t, true);
            Some(true)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
