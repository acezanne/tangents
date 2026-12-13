//! Timing marks: a small "T" lying on its side that shows how far an item sounds from where it
//! is written. The item stays drawn where it is written; from its start edge, at its middle, a
//! thin stem runs to where it sounds, closed by a short upright tick: pointing left for early,
//! right for late. One glyph in every editor (drum grid, piano roll, canvas, audio lanes):
//!
//! - **manual** (an offset given by hand, which overrides the automatic ones): a solid stem and
//!   tick at full strength, in the item's ink;
//! - **automatic** (the shuffle, autotouch): the same glyph, quieter: dimmer, its stem dotted,
//!   its tick shorter. Where a manual offset overrides them only the manual mark shows.
//!
//! Tiny offsets are drawn larger than they are so they still read as an offset: the length
//! grows with the square root of the milliseconds from a few pixels up, and is capped so a mark
//! never reaches the next item. The exact value shows on hover. Zoomed out until items are
//! close together, automatic marks go first, manual ones last ([`visible`]), so an overview
//! stays quiet.

use crate::model::timing::Marks;
use crate::ui::theme;
use iced::widget::canvas::{Frame, LineDash, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Point};

/// The shortest a mark is drawn (px), however small its offset.
pub const MIN_PX: f32 = 4.0;
/// Pixels per square-root millisecond past [`MIN_PX`].
pub const PER_SQRT_MS: f32 = 2.2;
/// The longest a mark is drawn (px), however large its offset.
pub const MAX_PX: f32 = 26.0;
/// Under this spacing between items (px) automatic marks are not drawn; under
/// [`MANUAL_SPACING`] manual ones neither.
pub const AUTO_SPACING: f32 = 8.0;
pub const MANUAL_SPACING: f32 = 3.0;
/// Offsets smaller than this (ms) are no offset to draw.
pub const NONE_MS: f32 = 0.05;

/// A mark: where the item is written (its start edge, its middle), its offset (ms; positive:
/// late) and whether it is a manual one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub ms: f32,
    pub manual: bool,
}

/// The drawn length of an offset (px, signed: negative is early), at most `cap` px long.
pub fn length(ms: f32, cap: f32) -> f32 {
    if !ms.is_finite() || ms.abs() < NONE_MS {
        return 0.0;
    }
    let len = (MIN_PX + PER_SQRT_MS * ms.abs().sqrt()).min(MAX_PX).min(cap.max(MIN_PX * 0.5));
    len * ms.signum()
}

/// Whether a mark is drawn: as the look & feel asks, and only while items are `spacing` px
/// apart or more (automatic ones need more room than manual ones).
pub fn visible(manual: bool, marks: Marks, spacing: f32) -> bool {
    marks.shows(manual) && spacing >= if manual { MANUAL_SPACING } else { AUTO_SPACING }
}

/// The cap for items `spacing` px apart: a little under half of it, so two marks facing each
/// other never meet.
pub fn cap_for(spacing: f32) -> f32 {
    (spacing * 0.45).max(0.0)
}

/// Draws `m` in `ink`, no longer than `cap`.
pub fn draw(f: &mut Frame, m: &Mark, cap: f32, ink: Color) {
    let len = length(m.ms, cap);
    if len == 0.0 {
        return;
    }
    let end = m.x + len;
    let glow = theme::glow();
    // A rim of the background under it, so it reads over a filled hit or note as on the grid.
    let rim = |f: &mut Frame, w: f32, tick: f32, a: f32| {
        let s = Stroke::default().with_width(w).with_color(theme::fade(theme::background(), a));
        f.stroke(&Path::line(Point::new(m.x, m.y), Point::new(end, m.y)), s);
        f.stroke(&Path::line(Point::new(end, m.y - tick), Point::new(end, m.y + tick)), s);
    };
    if m.manual {
        rim(f, 3.75, 4.5, 0.85);
        let stem = Path::line(Point::new(m.x, m.y), Point::new(end, m.y));
        if glow > 0.0 {
            f.stroke(&stem, Stroke::default().with_width(3.0).with_color(theme::fade(ink, 0.18 * glow)));
        }
        f.stroke(&stem, Stroke::default().with_width(1.25).with_color(ink));
        f.stroke(&Path::line(Point::new(end, m.y - 3.5), Point::new(end, m.y + 3.5)), Stroke::default().with_width(1.5).with_color(ink));
        // The written edge it starts from: a dot, so the T reads from where it hangs.
        f.fill(&Path::circle(Point::new(m.x, m.y), 1.25), ink);
    } else {
        rim(f, 3.0, 3.25, 0.5);
        let quiet = theme::fade(ink, 0.55);
        let stem = Stroke { line_dash: LineDash { segments: &[1.5, 1.5], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(quiet) };
        f.stroke(&Path::line(Point::new(m.x, m.y), Point::new(end, m.y)), stem);
        f.stroke(&Path::line(Point::new(end, m.y - 2.5), Point::new(end, m.y + 2.5)), Stroke::default().with_width(1.0).with_color(quiet));
    }
}

/// The exact value beside a hovered mark (small, in the item's ink), on the side it points to.
pub fn draw_caption(f: &mut Frame, m: &Mark, cap: f32, ink: Color) {
    let len = length(m.ms, cap);
    let words = crate::model::timing::caption(f64::from(m.ms));
    let words = if m.manual { words } else { format!("{words} auto") };
    let (x, align) = if len >= 0.0 { (m.x + len + 4.0, Alignment::Left) } else { (m.x + len - 4.0, Alignment::Right) };
    crate::ui::piano_roll::label(f, &words, Point::new(x, m.y - 7.0), theme::CAPTION, ink, align);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_points_left_late_right_and_tiny_offsets_still_show() {
        assert!(length(-4.0, 100.0) < 0.0);
        assert!(length(7.0, 100.0) > 0.0);
        assert!(length(0.3, 100.0) >= MIN_PX, "a third of a ms still reads");
        assert_eq!(length(0.0, 100.0), 0.0);
        assert_eq!(length(0.01, 100.0), 0.0);
        // Longer for larger offsets, but not in proportion: 1 ms is not a hundredth of 100 ms.
        let (a, b) = (length(1.0, 100.0), length(100.0, 100.0));
        assert!(b > a && b / a < 10.0);
    }

    #[test]
    fn capped_at_its_room_and_at_most() {
        assert!(length(100.0, 1000.0) <= MAX_PX);
        assert_eq!(length(50.0, 10.0), 10.0);
        assert_eq!(length(-50.0, 10.0), -10.0);
        assert!(cap_for(20.0) < 10.0, "two marks facing each other in a 20 px gap never meet");
    }

    #[test]
    fn automatic_marks_go_first_when_items_crowd() {
        assert!(visible(true, Marks::All, 20.0) && visible(false, Marks::All, 20.0));
        assert!(visible(true, Marks::All, 5.0) && !visible(false, Marks::All, 5.0));
        assert!(!visible(true, Marks::All, 2.0));
        assert!(!visible(false, Marks::Manual, 20.0) && visible(true, Marks::Manual, 20.0));
        assert!(!visible(true, Marks::Off, 20.0));
    }
}
