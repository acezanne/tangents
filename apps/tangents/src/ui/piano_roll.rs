//! The note grid: C2–C5 against the clip's sixteenths, drawn on an iced canvas in three layers.
//! The static grid (lanes, lines, labels) is cached and only redrawn when the size changes; the
//! notes are cached and cleared by the app when the engine's revision moves; the playhead and the
//! hovered cell are drawn fresh every frame.
//!
//! The canvas turns the mouse into [`GridInput`] messages; what they do to the session is decided by
//! the app's `update`, so the reducer can be tested without a window.

use crate::studio::{HIGH_PITCH, LOW_PITCH, Note, STEP_TICKS};
use crate::ui::theme::{self, rgba, white};
use iced::alignment::Vertical;
use iced::widget::canvas::{self, Action, Cache, Event, Frame, Geometry, Path, Stroke, Text};
use iced::widget::text;
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};

/// Room for the C labels left of the panel.
pub const LABELS_W: f32 = 40.0;
/// Inset of the grid inside its frosted panel.
pub const PAD: f32 = 12.0;

/// A grid cell: (pitch, step).
pub type Cell = (u8, i64);

/// What the pointer did on the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridInput {
    /// The button went down on a cell: a gesture starts there.
    Press(Cell),
    /// With the button held, the pointer reached another cell.
    Drag(Cell),
    /// The button came up: the gesture ends.
    Release,
}

/// The cached layers; they live in the app state so they survive `view`.
#[derive(Default)]
pub struct Caches {
    pub grid: Cache,
    pub notes: Cache,
}

pub struct PianoRoll<'a> {
    pub notes: Vec<Note>,
    /// Sixteenths in the clip.
    pub steps: i64,
    /// Where the playhead is, 0..=1 across the clip.
    pub playhead: f32,
    pub caches: &'a Caches,
}

/// Pointer state the canvas keeps between events.
#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    last: Option<Cell>,
    hover: Option<Cell>,
}

/// Where the grid sits in a canvas of `size` (canvas-local coordinates).
pub fn grid_rect(size: Size) -> Rectangle {
    let x = LABELS_W + PAD;
    Rectangle { x, y: PAD, width: (size.width - x - PAD).max(1.0), height: (size.height - 2.0 * PAD).max(1.0) }
}

fn rows() -> f32 {
    f32::from(HIGH_PITCH - LOW_PITCH + 1)
}

/// The cell under `pos` (canvas-local), if it is on the grid.
pub fn cell_at(grid: Rectangle, steps: i64, pos: Point) -> Option<Cell> {
    if !grid.contains(pos) || steps < 1 {
        return None;
    }
    let rows = rows();
    let row = ((pos.y - grid.y) / grid.height * rows).floor().clamp(0.0, rows - 1.0) as u8;
    let step = ((pos.x - grid.x) / grid.width * steps as f32).floor().clamp(0.0, steps as f32 - 1.0) as i64;
    Some((HIGH_PITCH - row, step))
}

/// The rectangle of a cell.
pub fn cell_rect(grid: Rectangle, steps: i64, (pitch, step): Cell) -> Rectangle {
    let (row_h, col_w) = (grid.height / rows(), grid.width / steps.max(1) as f32);
    Rectangle { x: grid.x + step as f32 * col_w, y: grid.y + f32::from(HIGH_PITCH - pitch) * row_h, width: col_w, height: row_h }
}

/// A note's pill, inset from its lane.
fn note_rect(grid: Rectangle, steps: i64, n: &Note) -> Rectangle {
    let row_h = grid.height / rows();
    let tick_w = grid.width / (steps.max(1) * STEP_TICKS) as f32;
    let y = grid.y + f32::from(HIGH_PITCH - n.pitch) * row_h;
    let x0 = grid.x + n.start as f32 * tick_w;
    let x1 = (grid.x + (n.start + n.length) as f32 * tick_w).min(grid.x + grid.width);
    Rectangle { x: x0 + 2.0, y: y + 1.5, width: (x1 - x0 - 4.0).max(1.0), height: (row_h - 3.0).max(1.0) }
}

fn rounded(frame: &mut Frame, r: Rectangle, radius: f32, color: Color) {
    frame.fill(&Path::rounded_rectangle(r.position(), r.size(), radius.min(r.height / 2.0).min(r.width / 2.0).into()), color);
}

fn hline(frame: &mut Frame, x0: f32, x1: f32, y: f32, color: Color) {
    frame.stroke(&Path::line(Point::new(x0, y), Point::new(x1, y)), Stroke::default().with_width(1.0).with_color(color));
}

fn vline(frame: &mut Frame, x: f32, y0: f32, y1: f32, width: f32, color: Color) {
    frame.stroke(&Path::line(Point::new(x, y0), Point::new(x, y1)), Stroke::default().with_width(width).with_color(color));
}

/// Panel, lanes, lines and C labels.
fn draw_grid(frame: &mut Frame, grid: Rectangle, steps: i64) {
    let panel = grid.expand(PAD);
    rounded(frame, panel, 20.0, white(7));
    frame.stroke(&Path::rounded_rectangle(panel.position(), panel.size(), 20.0.into()), Stroke::default().with_width(1.0).with_color(white(22)));
    let row_h = grid.height / rows();
    let right = grid.x + grid.width;
    for (row, pitch) in (LOW_PITCH..=HIGH_PITCH).rev().enumerate() {
        let y = grid.y + row as f32 * row_h;
        if pitch % 12 == 0 {
            frame.fill_rectangle(Point::new(grid.x, y), Size::new(grid.width, row_h), white(12));
            frame.fill_text(Text {
                content: format!("C{}", i32::from(pitch / 12) - 1),
                position: Point::new(grid.x - PAD - 16.0, y + row_h / 2.0),
                color: white(150),
                size: Pixels(11.0),
                align_x: text::Alignment::Right,
                align_y: Vertical::Center,
                ..Text::default()
            });
        } else if matches!(pitch % 12, 1 | 3 | 6 | 8 | 10) {
            frame.fill_rectangle(Point::new(grid.x, y), Size::new(grid.width, row_h), Color { a: 28.0 / 255.0, ..Color::BLACK });
        }
        if row > 0 {
            // B/C boundaries are the octave lines.
            hline(frame, grid.x, right, y, white(if pitch % 12 == 11 { 22 } else { 7 }));
        }
    }
    let col_w = grid.width / steps as f32;
    for s in 1..steps {
        let beat = s * STEP_TICKS % soundcraft_time::TICKS_PER_QUARTER == 0;
        vline(frame, grid.x + s as f32 * col_w, grid.y, grid.y + grid.height, 1.0, white(if beat { 30 } else { 9 }));
    }
}

/// A note: a soft violet pill with a faint glow and a highlight along its top.
fn draw_note(frame: &mut Frame, r: Rectangle) {
    rounded(frame, r.expand(2.5), (r.height + 5.0) / 2.0, rgba(192, 132, 252, 46));
    rounded(frame, r, r.height / 2.0, theme::NOTE);
    let inset = r.height * 0.4;
    let shine = Rectangle { x: r.x + inset, y: r.y + 1.5, width: r.width - 2.0 * inset, height: 1.5 };
    if shine.width > 0.0 {
        rounded(frame, shine, 0.75, white(90));
    }
}

impl PianoRoll<'_> {
    fn grid(&self, bounds: Rectangle) -> Rectangle {
        grid_rect(bounds.size())
    }
}

impl canvas::Program<GridInput> for PianoRoll<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<GridInput>> {
        let grid = self.grid(bounds);
        let cell = cursor.position_in(bounds).and_then(|p| cell_at(grid, self.steps, p));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let cell = cell?;
                state.pressed = true;
                state.last = Some(cell);
                Some(Action::publish(GridInput::Press(cell)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                state.last = None;
                Some(Action::publish(GridInput::Release).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hover_changed = state.hover != cell;
                state.hover = cell;
                match cell {
                    Some(c) if state.pressed && state.last != Some(c) => {
                        state.last = Some(c);
                        Some(Action::publish(GridInput::Drag(c)).and_capture())
                    }
                    _ if hover_changed => Some(Action::request_redraw()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let grid = self.grid(bounds);
        let steps = self.steps.max(1);
        let lines = self.caches.grid.draw(renderer, size, |f| draw_grid(f, grid, steps));
        let notes = self.caches.notes.draw(renderer, size, |f| {
            for n in self.notes.iter().filter(|n| (LOW_PITCH..=HIGH_PITCH).contains(&n.pitch)) {
                draw_note(f, note_rect(grid, steps, n));
            }
        });
        // The live layers are cheap: one pill, one line, one dot. The hover pill goes under the notes.
        let mut hover = Frame::new(renderer, size);
        if let Some(c) = state.hover {
            let r = cell_rect(grid, steps, c);
            let r = Rectangle { x: r.x + 1.5, y: r.y + 1.0, width: r.width - 3.0, height: r.height - 2.0 };
            rounded(&mut hover, r, r.height / 2.0, white(22));
        }
        let mut head = Frame::new(renderer, size);
        let x = grid.x + self.playhead.clamp(0.0, 1.0) * grid.width;
        vline(&mut head, x, grid.y, grid.y + grid.height, 1.5, Color::WHITE);
        head.fill(&Path::circle(Point::new(x, grid.y - 4.0), 4.0), Color::WHITE);
        vec![lines, hover.into_geometry(), notes, head.into_geometry()]
    }

    fn mouse_interaction(&self, _state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        match cursor.position_in(bounds) {
            Some(p) if self.grid(bounds).contains(p) => mouse::Interaction::Pointer,
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Caches, GridInput, PianoRoll, cell_at, cell_rect, grid_rect};
    use crate::studio::{HIGH_PITCH, LOW_PITCH};
    use iced::widget::canvas::{Event, Program};
    use iced::{Point, Rectangle, Size, mouse};

    const SIZE: Size = Size::new(1000.0, 500.0);

    #[test]
    fn cells_map_both_ways_and_the_edges_clamp() {
        let g = grid_rect(SIZE);
        assert_eq!(cell_at(g, 16, Point::new(g.x + 0.5, g.y + 0.5)), Some((HIGH_PITCH, 0)));
        assert_eq!(cell_at(g, 16, Point::new(g.x + g.width - 0.01, g.y + g.height - 0.01)), Some((LOW_PITCH, 15)));
        assert_eq!(cell_at(g, 16, Point::new(g.x - 1.0, g.y + 5.0)), None, "the label column is not the grid");
        assert_eq!(cell_at(g, 16, Point::new(g.x + 5.0, g.y + g.height + 1.0)), None);
        for cell in [(60, 0), (48, 7), (LOW_PITCH, 15), (HIGH_PITCH, 3)] {
            assert_eq!(cell_at(g, 16, cell_rect(g, 16, cell).center()), Some(cell), "{cell:?}");
        }
    }

    #[test]
    fn the_canvas_turns_press_drag_release_into_grid_input() {
        let caches = Caches::default();
        let roll = PianoRoll { notes: Vec::new(), steps: 16, playhead: 0.0, caches: &caches };
        let bounds = Rectangle { x: 30.0, y: 100.0, width: SIZE.width, height: SIZE.height };
        let g = grid_rect(SIZE);
        let at = |cell| {
            let c = cell_rect(g, 16, cell).center();
            mouse::Cursor::Available(Point::new(c.x + bounds.x, c.y + bounds.y))
        };
        let mut state = super::Pointer::default();
        let mut send = |event: mouse::Event, cursor| roll.update(&mut state, &Event::Mouse(event), bounds, cursor).and_then(|a| a.into_inner().0);
        let moved = |c: mouse::Cursor| mouse::Event::CursorMoved { position: c.position().unwrap_or(Point::ORIGIN) };
        assert_eq!(send(moved(at((50, 2))), at((50, 2))), None);
        assert_eq!(send(mouse::Event::ButtonPressed(mouse::Button::Left), at((50, 2))), Some(GridInput::Press((50, 2))));
        assert_eq!(send(moved(at((50, 2))), at((50, 2))), None, "no repeat on the same cell");
        assert_eq!(send(moved(at((50, 3))), at((50, 3))), Some(GridInput::Drag((50, 3))));
        assert_eq!(send(mouse::Event::ButtonReleased(mouse::Button::Left), at((50, 3))), Some(GridInput::Release));
        assert_eq!(send(moved(at((50, 4))), at((50, 4))), None, "no drag after release");
    }
}
