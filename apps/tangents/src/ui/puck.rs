//! Every xy pad's puck, one routine for all of them (the sends pad's, the tg- pads', the
//! performance pads', the matrix's): a glowing dot in its track's colour (the accent where the
//! pad has no track). At rest only the dot; with the pointer on it (within the pad's hit radius,
//! where a press picks it up) a ring around it and the hand cursor; the ring stays while it is
//! dragged. No lines run from it to the pad's sides (tg-brick alone keeps a level line, see
//! `brick`).

use crate::ui::theme;
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{Color, Point, Rectangle, mouse};

/// The dot's radius (the sends pad's puck).
pub const DOT_R: f32 = 4.0;
/// Its glow's radius.
pub const GLOW_R: f32 = 7.0;
/// The ring's radius (where the tg- pads' cap ring was) and its weight.
pub const RING_R: f32 = 7.0;
const RING_W: f32 = 1.0;

/// The ring around the dot: none at rest, under the pointer, or held (dragged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    None,
    Hover,
    Held,
}

impl Ring {
    /// The ring for a puck `held` (pressed) or `over` (the pointer on it).
    pub fn of(held: bool, over: bool) -> Ring {
        if held {
            Ring::Held
        } else if over {
            Ring::Hover
        } else {
            Ring::None
        }
    }
}

/// Whether the pointer is on the puck at `puck` (in the pad's own coordinates) of a pad at
/// `bounds`: within `hit` of its centre.
pub fn over(cursor: mouse::Cursor, bounds: Rectangle, puck: Point, hit: f32) -> bool {
    cursor.position_in(bounds).is_some_and(|p| p.distance(puck) <= hit)
}

/// The pads' cursor: the drag's while held, the hand on the puck, `elsewhere` over the rest of
/// the pad.
pub fn interaction(held: bool, on_puck: bool, on_pad: bool, elsewhere: mouse::Interaction) -> mouse::Interaction {
    if held {
        mouse::Interaction::Grabbing
    } else if on_puck {
        mouse::Interaction::Pointer
    } else if on_pad {
        elsewhere
    } else {
        mouse::Interaction::default()
    }
}

/// The puck at `at` in `color`, `strength` 0..1 (a quiet track's, an automated ghost's: fainter),
/// with its `ring`.
pub fn draw(f: &mut Frame, at: Point, color: Color, strength: f32, ring: Ring) {
    let a = strength.clamp(0.0, 1.0);
    f.fill(&Path::circle(at, GLOW_R), theme::fade(color, 0.18 * a));
    let r = if ring == Ring::Held { DOT_R + 0.75 } else { DOT_R };
    f.fill(&Path::circle(at, r), theme::fade(color, a));
    let ink = match ring {
        Ring::None => return,
        Ring::Hover => theme::fade(theme::text(), 0.8),
        Ring::Held => theme::text(),
    };
    f.stroke(&Path::circle(at, RING_R), Stroke::default().with_width(RING_W).with_color(ink));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_shows_on_hover_and_while_held_and_the_hand_only_on_the_puck() {
        assert_eq!(Ring::of(false, false), Ring::None);
        assert_eq!(Ring::of(false, true), Ring::Hover);
        assert_eq!(Ring::of(true, false), Ring::Held);
        let cross = mouse::Interaction::Crosshair;
        assert_eq!(interaction(false, true, true, cross), mouse::Interaction::Pointer);
        assert_eq!(interaction(false, false, true, cross), cross);
        assert_eq!(interaction(true, true, true, cross), mouse::Interaction::Grabbing, "dragging: the drag's cursor");
        assert_eq!(interaction(false, false, false, cross), mouse::Interaction::default());
        let b = Rectangle::new(Point::new(100.0, 100.0), iced::Size::new(50.0, 50.0));
        let at = |x, y| mouse::Cursor::Available(Point::new(x, y));
        assert!(over(at(110.0, 110.0), b, Point::new(10.0, 10.0), 8.0));
        assert!(!over(at(120.0, 110.0), b, Point::new(10.0, 10.0), 8.0));
        assert!(!over(mouse::Cursor::Unavailable, b, Point::new(10.0, 10.0), 8.0));
    }
}
