//! Shapes made from notes as curves or steps (settings › look & feel › drawing, see
//! `model::fit_curve`), and the selection panel's (in its title line) and the context menu's "steps" toggle on a
//! shape: on, its path becomes the staircase of the notes it plays now (the shape as it was kept
//! on it, through a save); off, the kept shape comes back exactly (one made as steps gets the
//! curve that plays its notes). Each toggle is one undo step. Editing a shape in steps keeps
//! what it was: off brings that back, the edits to the steps gone.

use super::{Message, Tangents};
use crate::model::fit_curve;
use crate::model::grid::Steps;
use crate::model::render::ScaleMap;
use crate::model::shapes::Shape;
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{button, row, text};
use iced::{Alignment, Element};

/// The toggle's tip.
pub const TIP: &str = "steps: the notes it plays now, as steps. again: back to the curve it was";

impl Tangents {
    /// Shapes a producer made from notes (staircases, in `scale` on the grid `steps`) as the
    /// setting has them: curves, or steps.
    pub(super) fn shapes_from_notes(&self, shapes: Vec<Shape>, scale: &ScaleMap, steps: Steps) -> Vec<Shape> {
        fit_curve::from_notes(shapes, !self.look.prefs.shapes_as_steps, scale, steps, self.studio.total_ticks())
    }

    /// The scale and grid instrument `inst`'s shapes render in.
    fn shape_parts(&self, inst: usize) -> (ScaleMap, Steps) {
        let grid = self.studio.instruments().get(inst).map_or(self.view.grid, |i| self.grid_of(i.track));
        (self.inst_scale(inst), grid.steps_in(self.studio.ticks_per_bar()))
    }

    /// Canvas shapes `idx` into steps (`on`) or back: one undo step.
    pub(super) fn set_steps(&mut self, idx: &[usize], on: bool) {
        let total = self.studio.total_ticks();
        let mut all = self.canvas.shapes.clone();
        let mut refused = 0;
        for &i in idx {
            let Some(s) = all.get(i).filter(|s| steppable(s) && s.stairs.is_some() != on) else { continue };
            let (scale, steps) = self.shape_parts(s.inst);
            let new = if on { fit_curve::to_steps(s, &scale, steps, total) } else { fit_curve::from_steps(s, &scale, steps, total) };
            match new {
                Some(n) => all[i] = n,
                None => refused += 1,
            }
        }
        if all != self.canvas.shapes {
            self.edit_shapes(if on { "shape-steps" } else { "shape-curve" }, all);
        }
        if refused > 0 {
            let why = if on { "steps: a rest among its notes, one staircase can't play them" } else { "steps: no curve plays these notes exactly" };
            self.report(Err(why.into()));
        }
    }

    /// The selection panel's steps toggle, quiet in its title line (bright with a dot when
    /// on), for shapes that play notes.
    pub(super) fn steps_chip(&self) -> Option<Element<'_, Message>> {
        let shapes: Vec<&Shape> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).filter(|s| steppable(s)).collect();
        if shapes.is_empty() {
            return None;
        }
        let on = shapes.iter().all(|s| s.stairs.is_some());
        let ink = if on { theme::text() } else { theme::text_faint() };
        let mut body = row![text("steps").type_size(theme::CAPTION).color(ink)].spacing(3).align_y(Alignment::Center);
        if on {
            body = body.push(text("·").type_size(theme::CAPTION).color(theme::text()));
        }
        let b = button(body).padding([0, 2]).style(theme::icon_button(false)).on_press(Message::Tip(super::tips::TipMsg::Steps(!on)));
        Some(crate::ui::audio_header::tip(b.into(), TIP))
    }
}

/// Whether a shape can go into steps: one that plays notes, not a block chord.
pub fn steppable(s: &Shape) -> bool {
    s.block.is_none() && !s.mod_curve
}

#[cfg(test)]
mod tests;
