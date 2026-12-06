//! What pointer input on the drum grid does: a press on a cell toggles its hit, and dragging
//! along the row does the same to every cell crossed (all on, or all off, as the first). A press
//! on a row's name plays it. The grid is the piano roll's grid step. One drag, one undo step.

use super::{Part, Tangents};
use crate::model::drums::row_at;
use crate::model::grid::{step_index, steps_crossed};
use crate::model::viewport::GUTTER;
use crate::ui::drums::DrumInput;
use iced::Point;

#[derive(Debug, Clone)]
pub struct Paint {
    row: usize,
    step: i64,
    on: bool,
    key: String,
}

impl Tangents {
    pub(super) fn drum_input(&mut self, input: DrumInput) {
        match input {
            DrumInput::Press { at } => self.drum_press(at),
            DrumInput::Drag { at } => self.drum_drag(at),
            DrumInput::Release => {
                if self.paint.take().is_some() {
                    self.studio.end_gesture();
                }
                self.held_row = None;
            }
            DrumInput::Wheel { at, dx, dy, zoom } => {
                // Vertical wheel scrolls time here: the drum rows do not scroll.
                let (dx, dy) = if zoom { (0.0, dy) } else { (if dx.abs() > dy.abs() { dx } else { dy }, 0.0) };
                self.wheel(at, dx, dy, zoom);
            }
            DrumInput::Resized(_) => {}
        }
    }

    fn drum_step(&self) -> i64 {
        self.view.grid.ticks().max(1)
    }

    fn drum_press(&mut self, at: Point) {
        self.view.popup = None;
        let Some(row) = row_at(at.y) else { return };
        let note = self.studio.drum_map().note(row);
        if at.x < GUTTER {
            self.held_row = Some(row);
            self.audition(Part::Drums, note);
            return;
        }
        let total = self.studio.total_ticks();
        let t = self.view.vp.ticks_at(at.x);
        if t < 0.0 || t >= total as f64 {
            return;
        }
        let step = step_index(t as i64, self.drum_step());
        let on = self.studio.drum_hit_in(row, step * self.drum_step(), self.drum_step()).is_none();
        let key = self.studio.gesture("drums");
        self.paint = Some(Paint { row, step, on, key });
        self.drum_cell(step);
        if on {
            self.audition(Part::Drums, note);
        }
    }

    fn drum_drag(&mut self, at: Point) {
        let Some(p) = &self.paint else { return };
        let total = self.studio.total_ticks();
        let t = self.view.vp.ticks_at(at.x).clamp(0.0, (total - 1).max(0) as f64);
        let s = step_index(t as i64, self.drum_step());
        let from = p.step;
        if s == from {
            return;
        }
        if let Some(p) = &mut self.paint {
            p.step = s;
        }
        for c in steps_crossed(from, s) {
            self.drum_cell(c);
        }
    }

    /// Applies the paint to the cell at step `s` of its row.
    fn drum_cell(&mut self, s: i64) {
        let Some(Paint { row, on, key, .. }) = self.paint.clone() else { return };
        let step = self.drum_step();
        if s < 0 || s * step >= self.studio.total_ticks() {
            return;
        }
        let r = self.studio.set_drum_hit(&key, row, s * step, step, on).map(drop);
        self.report(r);
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Message;
    use crate::model::drums::row_top;
    use crate::ui::drums::DrumInput;
    use iced::Point;

    #[test]
    fn clicks_toggle_hits_and_a_drag_paints_the_row() {
        let mut a = crate::app::roll::tests_support::app();
        let q = 960;
        let x = |a: &super::Tangents, t: i64| a.view.vp.x_of(t) + 2.0;
        let snare = Point::new(x(&a, 0), row_top(1) + 4.0);
        let _ = a.update(Message::Drums(DrumInput::Press { at: snare }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(a.studio.drum_hits().contains(&(1, 0)));
        // A drag along the hi-hat row paints four sixteenths.
        let y = row_top(7) + 4.0;
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(x(&a, 0), y) }));
        let _ = a.update(Message::Drums(DrumInput::Drag { at: Point::new(x(&a, 3 * 240), y) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert_eq!(a.studio.drum_hits().iter().filter(|h| h.0 == 7).count(), 4);
        // A click on a kick takes it away.
        let _ = a.update(Message::Drums(DrumInput::Press { at: Point::new(x(&a, q), row_top(0) + 4.0) }));
        let _ = a.update(Message::Drums(DrumInput::Release));
        assert!(!a.studio.drum_hits().contains(&(0, q)));
        let _ = a.update(Message::Undo);
        assert!(a.studio.drum_hits().contains(&(0, q)));
        let _ = a.update(Message::Undo);
        assert!(a.studio.drum_hits().iter().all(|h| h.0 != 7), "the painted row is one undo step");
        assert!(a.status.is_none());
    }
}
