//! Autorepeat's ghosts (see `app::autorepeat`): a thin dashed outline with a faint glow, in the
//! note's colour, static (drawn into the cached layer: nothing animates).

use crate::ui::theme::fade;
use iced::widget::canvas::{Frame, LineDash, Path, Stroke};
use iced::{Color, Rectangle};

/// A ghost note or hit in `r`, in `color`.
pub fn ghost_rect(f: &mut Frame, r: Rectangle, color: Color) {
    let r = Rectangle { x: r.x + 0.5, y: r.y + 0.5, width: (r.width - 1.0).max(2.0), height: (r.height - 1.0).max(2.0) };
    let path = Path::rounded_rectangle(r.position(), r.size(), 2.5.into());
    f.stroke(&path, Stroke::default().with_width(3.0).with_color(fade(color, 0.14)));
    let dash = LineDash { segments: &[3.0, 2.0], offset: 0 };
    f.stroke(&path, Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(fade(color, 0.8)) });
}

/// A ghost shape's path (its points on screen), in `color`.
pub fn ghost_path(f: &mut Frame, path: &Path, color: Color) {
    f.stroke(path, Stroke::default().with_width(4.0).with_color(fade(color, 0.12)));
    let dash = LineDash { segments: &[4.0, 3.0], offset: 0 };
    f.stroke(path, Stroke { line_dash: dash, ..Stroke::default().with_width(1.2).with_color(fade(color, 0.75)) });
}
