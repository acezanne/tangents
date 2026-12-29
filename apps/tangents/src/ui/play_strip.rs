//! The play strip: the right half of the canvas' left margin, next to the grid, is a keyboard
//! along the canvas' pitch lines (see `app::margin_play`). The margin's left half stays free
//! for its icons and the rail's submenu; the pitch labels stay where they are, the strip drawn
//! around them.
//!
//! At rest it shows only a faint tick at each line where it meets the grid (where the lines are
//! far enough apart). Under the pointer the line lights faintly in its note's colour, its name
//! bright in place of the label, and the cursor is a pointing hand; held, the line it plays
//! stays lit. The widget reports the degree under the pointer (fractional: between the lines)
//! and the app picks the note.

use crate::model::canvas::CanvasView;
use crate::model::notes::RULER_H;
use crate::model::render::ScaleMap;
use crate::model::viewport::GUTTER;
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{Frame, Path};
use iced::widget::text::Alignment;
use iced::{Point, Rectangle, Size};

/// The strip's width: the margin's right half.
pub const W: f32 = GUTTER / 2.0;
/// Lines closer than this (points) get no ticks at rest.
const TICK_SPACING: f32 = 6.0;

/// What the pointer did on the strip: `d` the degree under it (fractional), `free` shift held
/// (the nearest semitone, not the nearest line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StripInput {
    Press {
        d: f64,
        free: bool,
    },
    /// The pointer moved while the press is held.
    Move {
        d: f64,
        free: bool,
    },
    Release,
    /// The pointer came onto the strip or left it.
    Hover(bool),
}

/// The strip in a canvas `size` big.
pub fn rect(size: Size) -> Rectangle {
    Rectangle { x: GUTTER - W, y: RULER_H, width: W, height: (size.height - RULER_H).max(0.0) }
}

/// Whether `p` is on the strip.
pub fn on(p: Point, size: Size) -> bool {
    rect(size).contains(p) && p.x < GUTTER
}

/// The degree at height `y` (held: kept within the canvas' lines).
pub fn degree_at(view: &CanvasView, y: f32, size: Size) -> f64 {
    let y = y.clamp(RULER_H, size.height.max(RULER_H));
    view.d_at(y).clamp(view.bottom() as f64 - 0.49, view.top() as f64 + 0.49)
}

/// The faint ticks at rest, one per line `degrees`, where the strip meets the grid (a root's a
/// little longer).
pub fn draw_rest(f: &mut Frame, view: &CanvasView, scale: &ScaleMap, degrees: impl Iterator<Item = i64>) {
    let spacing = (view.y_of(0.0) - view.y_of(1.0)).abs();
    if spacing < TICK_SPACING {
        return;
    }
    for d in degrees {
        let y = view.y_of(d as f64).round() + 0.5;
        let (root, _) = scale.rank(d);
        let len = if root { 5.0 } else { 3.0 };
        let c = fade(theme::text_faint(), if root { 0.55 } else { 0.35 });
        f.fill_rectangle(Point::new(GUTTER - 1.0 - len, y - 0.5), Size::new(len, 1.0), c);
    }
}

/// The line under the pointer lit: a faint band across the strip in its note's colour, a
/// brighter tick at the grid, its name over the label. `held`: being played (brighter).
/// `origin`: the canvas' corner in the window (what the label is cleared with is the backdrop there).
pub fn draw_lit(f: &mut Frame, view: &CanvasView, scale: &ScaleMap, d: f64, free: bool, held: bool, origin: Point) {
    let Some(pitch) = crate::model::margin_play::pitch_at(scale, d, free) else { return };
    let at = crate::model::margin_play::degree_for(scale, pitch);
    let y = view.y_of(at);
    let spacing = (view.y_of(0.0) - view.y_of(1.0)).abs();
    let h = (spacing * if free { 0.5 } else { 0.9 }).clamp(3.0, 14.0);
    let c = crate::ui::note_colour::of(i32::from(pitch));
    let band = fade(c, if held { 0.45 } else { 0.26 });
    // Over the root's own label and the ticks: cleared first.
    f.fill_rectangle(Point::new(GUTTER - 40.0, y - 7.0), Size::new(38.0, 14.0), crate::ui::backdrop::colour_at(origin + iced::Vector::new(GUTTER - 21.0, y)));
    let r = Rectangle { x: GUTTER - W + 2.0, y: y - h / 2.0, width: W - 3.0, height: h };
    f.fill(&Path::rounded_rectangle(r.position(), r.size(), (h / 2.0).min(4.0).into()), band);
    f.fill_rectangle(Point::new(GUTTER - 8.0, y - 0.75), Size::new(7.0, 1.5), fade(c, if held { 1.0 } else { 0.85 }));
    let name = crate::model::scales::pitch_name(pitch);
    label(f, &name, Point::new(GUTTER - 10.0, y), 9.5, theme::text(), Alignment::Right);
}
