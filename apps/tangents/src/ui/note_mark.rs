//! What sits in a canvas note handle's ring (see `model::note_grips`, `ui::canvas`): a dot, or
//! for a note with an accidental a tiny triangle pointing the way it was moved (up: raised),
//! and round the white ring a second ring in colour while the note sounds a pitch off the scale.
//!
//! The note's own manual timing shows as the dot (or triangle) pushed off the ring's centre:
//! early to the left, late to the right, by [`PX_PER_MS`] a millisecond, never less than
//! [`LEAST`] (so the smallest offset shows) nor more than [`MOST`] (where it has left both
//! rings and stands clear beside them). On its way out it crosses the rings: a ring it touches
//! is dimmed behind it (a patch of the ground under the mark, see [`Mark::dims`]), so the mark
//! stays legible.
//!
//! The geometry is plain numbers (tested); [`draw`] paints it.

use crate::ui::ring;
use crate::ui::theme::{self, fade};
use iced::Point;
use iced::widget::canvas::{Frame, Path, Stroke};

/// A note handle's white ring: its radius (a slider's ring, `ring::R`, about 18 % larger) and
/// its line's width. Before: 5.5 and 1.
pub const RING_R: f32 = 6.5;
pub const RING_W: f32 = 1.5;
/// How much larger than before the handle is: the mark, the colour ring and the timing offset
/// grow with it.
const K: f32 = RING_R / ring::R;
/// The dot's radius.
pub const DOT: f32 = 1.5 * K;
/// The triangle's reach from its centre (its tip, and its base's corners).
pub const TRI: f32 = 3.0 * K;
/// The colour ring's radius and its line's width.
pub const COLOUR_R: f32 = RING_R + 2.5 * K;
pub const COLOUR_W: f32 = 1.5 * K;
/// Points a millisecond of offset moves the mark, and the least and most it moves.
pub const PX_PER_MS: f32 = 0.4 * K;
pub const LEAST: f32 = 1.2 * K;
pub const MOST: f32 = 12.0 * K;
/// The ground kept clear round a mark where it crosses a ring.
const CLEAR: f32 = 1.5 * K;

/// What is drawn in the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Dot,
    /// Raised.
    Up,
    /// Lowered.
    Down,
}

/// A handle's mark: what it is, how far right of the ring's centre it sits (left: negative),
/// and whether the colour ring shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub glyph: Glyph,
    pub dx: f32,
    pub colour: bool,
}

/// How far right of the centre a manual offset of `ms` puts the mark (see the module notes).
pub fn offset(ms: Option<f32>) -> f32 {
    match ms {
        Some(ms) if ms.is_finite() && ms != 0.0 => (ms.abs() * PX_PER_MS).clamp(LEAST, MOST) * ms.signum(),
        _ => 0.0,
    }
}

/// The mark of a note with accidental `acc` (semitones), sounding off the scale or not (`off`),
/// with manual offset `ms`.
pub fn mark(acc: i8, off: bool, ms: Option<f32>) -> Mark {
    let glyph = match acc {
        0 => Glyph::Dot,
        a if a > 0 => Glyph::Up,
        _ => Glyph::Down,
    };
    Mark { glyph, dx: offset(ms), colour: off }
}

impl Mark {
    /// How far the glyph reaches from its centre.
    pub fn reach(self) -> f32 {
        if self.glyph == Glyph::Dot { DOT } else { TRI }
    }

    /// Whether the glyph touches a ring of radius `r` drawn `w` wide.
    fn touches(self, r: f32, w: f32) -> bool {
        let (d, m) = (self.dx.abs(), self.reach());
        d + m > r - w / 2.0 && d - m < r + w / 2.0
    }

    /// The rings dimmed behind the mark: (the white ring, the colour ring). A ring is dimmed
    /// exactly while the glyph touches it; the colour ring only while it shows.
    pub fn dims(self) -> (bool, bool) {
        (self.touches(RING_R, RING_W), self.colour && self.touches(COLOUR_R, COLOUR_W))
    }

    /// The glyph's centre for a ring centred on `p`.
    pub fn centre(self, p: Point) -> Point {
        Point::new(p.x + self.dx, p.y)
    }
}

/// A triangle's corners round `c`: its tip first (above `c` when `up`).
pub fn triangle(c: Point, up: bool) -> [Point; 3] {
    let s = if up { -1.0 } else { 1.0 };
    let half = TRI * 0.9;
    [Point::new(c.x, c.y + s * TRI), Point::new(c.x - half, c.y - s * TRI * 0.6), Point::new(c.x + half, c.y - s * TRI * 0.6)]
}

/// The glyph alone, centred on `c`, in `ink`.
pub fn glyph(f: &mut Frame, g: Glyph, c: Point, ink: iced::Color) {
    match g {
        Glyph::Dot => f.fill(&Path::circle(c, DOT), ink),
        Glyph::Up | Glyph::Down => {
            let [a, b, d] = triangle(c, g == Glyph::Up);
            let path = Path::new(|p| {
                p.move_to(a);
                p.line_to(b);
                p.line_to(d);
                p.close();
            });
            f.fill(&path, ink);
        }
    }
}

/// Over a handle's white ring centred on `p` (drawn already): the colour ring, the rings dimmed
/// behind the mark where it touches them, and the mark. `hot`: under the pointer.
pub fn draw(f: &mut Frame, p: Point, m: Mark, hot: bool) {
    if m.colour {
        f.stroke(
            &Path::circle(p, COLOUR_R),
            Stroke::default().with_width(COLOUR_W).with_color(fade(theme::accidental(), if hot { 1.0 } else { 0.9 })),
        );
    }
    let c = m.centre(p);
    let (white, colour) = m.dims();
    if white || colour {
        f.fill(&Path::circle(c, m.reach() + CLEAR), fade(theme::background(), 0.86));
    }
    glyph(f, m.glyph, c, fade(theme::text(), if hot { 1.0 } else { 0.8 }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_a_dot_or_a_triangle_the_way_the_note_was_moved() {
        assert_eq!(mark(0, false, None), Mark { glyph: Glyph::Dot, dx: 0.0, colour: false });
        assert_eq!(mark(1, true, None).glyph, Glyph::Up);
        assert_eq!(mark(-3, true, None).glyph, Glyph::Down);
        // Raised onto a pitch of the scale (after a key change): still a triangle, no colour.
        assert!(!mark(2, false, None).colour && mark(2, true, None).colour);
        // The tip is above the centre when up, below when down; the base on the other side.
        let c = Point::new(10.0, 20.0);
        let [tip, a, b] = triangle(c, true);
        assert!(tip.y < c.y && a.y > c.y && b.y > c.y && (tip.x - c.x).abs() < 1e-6 && a.x < c.x && b.x > c.x);
        let [tip, a, b] = triangle(c, false);
        assert!(tip.y > c.y && a.y < c.y && b.y < c.y);
        // It fits in the white ring at rest.
        for p in triangle(Point::ORIGIN, true) {
            assert!(p.x.hypot(p.y) < RING_R - RING_W / 2.0 - 0.5, "{p:?}");
        }
    }

    #[test]
    fn the_handle_is_about_a_sixth_larger_with_a_thicker_ring_and_all_in_proportion() {
        let k = RING_R / ring::R;
        assert!((1.15..=1.2).contains(&k), "{k}");
        assert!((RING_W - 1.5).abs() < 1e-6, "half a point thicker than a slider's ring");
        for (now, was) in [(DOT, 1.5), (TRI, 3.0), (COLOUR_R - RING_R, 2.5), (COLOUR_W, 1.5), (PX_PER_MS, 0.4), (LEAST, 1.2), (MOST, 12.0)] {
            assert!((now / was - k).abs() < 1e-5, "{now} / {was}");
        }
    }

    #[test]
    fn timing_pushes_the_mark_early_left_late_right_in_proportion_and_clamped() {
        assert_eq!(offset(None), 0.0);
        assert_eq!(offset(Some(0.0)), 0.0);
        assert!(offset(Some(10.0)) > 0.0 && offset(Some(-10.0)) < 0.0);
        assert_eq!(offset(Some(-10.0)), -offset(Some(10.0)));
        assert!((offset(Some(10.0)) - 4.0 * K).abs() < 1e-5 && (offset(Some(20.0)) - 8.0 * K).abs() < 1e-5, "in proportion");
        // The smallest offset shows; the largest stops clear of both rings.
        assert_eq!(offset(Some(0.1)), LEAST);
        assert_eq!(offset(Some(100.0)), MOST);
        assert_eq!(offset(Some(-100.0)), -MOST);
        const { assert!(MOST - TRI > COLOUR_R + COLOUR_W / 2.0) };
        assert_eq!(mark(1, true, Some(100.0)).dims(), (false, false));
        let c = mark(-1, true, Some(-25.0)).centre(Point::new(50.0, 7.0));
        assert!((c.x - (50.0 - 10.0 * K)).abs() < 1e-4 && c.y == 7.0, "{c:?}");
    }

    #[test]
    fn a_ring_is_dimmed_exactly_while_the_mark_touches_it() {
        // At rest nothing is touched.
        assert_eq!(mark(0, false, None).dims(), (false, false));
        assert_eq!(mark(1, true, None).dims(), (false, false));
        // A dot: inside the ring (5 ms), on it (12 ms), outside it (25 ms).
        assert_eq!(mark(0, false, Some(5.0)).dims(), (false, false));
        assert_eq!(mark(0, false, Some(12.0)).dims(), (true, false));
        assert_eq!(mark(0, false, Some(-12.0)).dims(), (true, false), "either side");
        assert_eq!(mark(0, false, Some(25.0)).dims(), (false, false));
        // The colour ring only where it shows: a triangle 16 ms late is on both.
        assert_eq!(mark(2, true, Some(16.0)).dims(), (true, true));
        assert_eq!(mark(2, false, Some(16.0)).dims(), (true, false));
        // Further out (24 ms) it has left the white ring and is on the colour ring alone.
        assert_eq!(mark(-1, true, Some(24.0)).dims(), (false, true));
        // The rule, swept: dimmed just where the glyph's extent meets the ring's line.
        for g in [0i8, 1] {
            for k in 0..=1000 {
                let ms = k as f32 * 0.1;
                let m = mark(g, true, Some(ms));
                let (lo, hi) = (m.dx - m.reach(), m.dx + m.reach());
                let meets = |r: f32, w: f32| hi > r - w / 2.0 && lo < r + w / 2.0;
                assert_eq!(m.dims(), (meets(RING_R, RING_W), meets(COLOUR_R, COLOUR_W)), "{ms} ms");
            }
        }
    }
}
