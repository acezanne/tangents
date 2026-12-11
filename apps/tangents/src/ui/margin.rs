//! Marquees that start in the margins: a press with the select tool in the space around the
//! editors (left of bar 1, right of the end, above or below a grid, the empty space around them:
//! nothing that is a control) starts a marquee on the nearest editor, as a press on its empty
//! grid would.
//!
//! Every editor canvas hears every press. One it does not take itself, with the select tool on,
//! it reports as a candidate (`Outside`): the press in its own coordinates clamped to its grid,
//! and how far the press was from the grid. The editors' area (`context_area`) then reports the
//! press if nothing in it took it; the app starts the marquee on the nearest candidate (see
//! `app::margin`) and marks that editor the owner: it reports the pointer's moves and the
//! release, clamped to its grid, until the button comes up.

use iced::{Point, Rectangle};

/// An editor's part in a margin marquee: `armed`, a press it does not take is a candidate (the
/// select tool is on); `owner`, a margin marquee is its own and it follows the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Margin {
    pub armed: bool,
    pub owner: bool,
    /// Notes or hits are being dragged in another editor: this one reports the pointer over it
    /// and a release on it (a drop, see `app::carry`).
    pub carry: bool,
}

/// `p` moved into `r` (onto its nearest edge from outside).
pub fn clamp(p: Point, r: Rectangle) -> Point {
    Point::new(p.x.clamp(r.x, r.x + r.width.max(0.0)), p.y.clamp(r.y, r.y + r.height.max(0.0)))
}

/// How far `p` is from `r` (0 inside).
pub fn distance(p: Point, r: Rectangle) -> f32 {
    clamp(p, r).distance(p)
}

/// Whether an editor may spend `event` on reporting its new size (its first event after its
/// size changed, or its state started over): never a button's, so no press or release is lost;
/// the next event reports the size.
pub fn reports_size(event: &iced::Event) -> bool {
    use iced::mouse::Event as M;
    !matches!(event, iced::Event::Mouse(M::ButtonPressed(_) | M::ButtonReleased(_)))
}

/// The pointer in a canvas' own coordinates (it may be outside the canvas).
pub fn local(cursor: iced::mouse::Cursor, bounds: Rectangle) -> Option<Point> {
    cursor.position().map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Size;

    #[test]
    fn a_point_outside_clamps_to_the_nearest_edge() {
        let r = Rectangle::new(Point::new(10.0, 20.0), Size::new(100.0, 50.0));
        assert_eq!(clamp(Point::new(0.0, 30.0), r), Point::new(10.0, 30.0));
        assert_eq!(clamp(Point::new(200.0, 100.0), r), Point::new(110.0, 70.0));
        assert_eq!(distance(Point::new(0.0, 30.0), r), 10.0);
        assert_eq!(distance(Point::new(50.0, 30.0), r), 0.0);
    }
}
