//! Controls something was just applied to, lit for a moment: a thin off-white outline with a soft
//! glow round each, and where a message about them goes. Drawn over the window; it takes no
//! pointer (see `app::lit`).

use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};

/// How long the outline shows (seconds), and its coming and going in that.
pub const FOR: f32 = 3.0;
const RISE: f32 = 0.15;
const FALL: f32 = 0.9;
/// The outline stands this far off its control.
const OFF: f32 = 2.0;
/// The room between a control and its message, and between that and the window's edge.
const GAP: f32 = 8.0;

/// How much the outline shows `age` seconds on (0: not at all, or no more).
pub fn alpha(age: f32) -> f32 {
    if !(0.0..FOR).contains(&age) {
        return 0.0;
    }
    (age / RISE).min((FOR - age) / FALL).clamp(0.0, 1.0)
}

/// Where a message of `size` goes by the first of the controls at `rects` in a window of `win`:
/// right of it, else left, under or over it, where it covers none of them.
pub fn beside(rects: &[Rectangle], size: Size, win: Size) -> Point {
    let Some(r) = rects.first() else { return Point::ORIGIN };
    let mid = r.y + (r.height - size.height) / 2.0;
    let spots = [
        Point::new(r.x + r.width + GAP, mid),
        Point::new(r.x - GAP - size.width, mid),
        Point::new(r.x, r.y + r.height + GAP),
        Point::new(r.x, r.y - GAP - size.height),
    ];
    let inside = |p: &Point| p.x >= GAP && p.y >= GAP && p.x + size.width <= win.width - GAP && p.y + size.height <= win.height - GAP;
    let clear = |p: &Point| rects.iter().all(|o| o.intersection(&Rectangle::new(*p, size)).is_none());
    let kept = |p: Point| Point::new(p.x.min(win.width - GAP - size.width).max(GAP), p.y.min(win.height - GAP - size.height).max(GAP));
    let under = [kept(spots[2]), kept(spots[3])];
    spots.into_iter().chain(under).find(|p| inside(p) && clear(p)).unwrap_or(under[0])
}

/// The outlines round `rects`, `alpha` strong.
pub struct Outlines {
    pub rects: Vec<Rectangle>,
    pub alpha: f32,
}

impl<M> canvas::Program<M> for Outlines {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        if self.rects.is_empty() || self.alpha <= 0.0 {
            return Vec::new();
        }
        let mut f = Frame::new(renderer, bounds.size());
        for r in &self.rects {
            let at = Point::new(r.x - OFF, r.y - OFF);
            let path = Path::rounded_rectangle(at, Size::new(r.width + 2.0 * OFF, r.height + 2.0 * OFF), 5.0.into());
            for (w, a) in [(9.0, 0.07), (5.0, 0.14), (1.25, 0.92)] {
                f.stroke(&path, Stroke::default().with_width(w).with_color(fade(theme::text(), a * self.alpha)));
            }
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_stays_and_goes() {
        assert_eq!(alpha(0.0), 0.0);
        assert_eq!(alpha(1.0), 1.0);
        assert!(alpha(FOR - 0.3) > 0.0 && alpha(FOR - 0.3) < 0.5);
        assert_eq!((alpha(FOR), alpha(FOR + 5.0), alpha(-1.0)), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_message_goes_beside_its_control_in_the_window_and_off_the_others() {
        let r = |x: f32, y: f32, w: f32, h: f32| Rectangle { x, y, width: w, height: h };
        let (win, size) = (Size::new(960.0, 640.0), Size::new(120.0, 24.0));
        let chip = r(400.0, 60.0, 40.0, 24.0);
        assert_eq!(beside(&[chip], size, win), Point::new(448.0, 60.0));
        // At the right edge: on its left. As wide as the window: under it.
        assert_eq!(beside(&[r(900.0, 60.0, 40.0, 24.0)], size, win).x, 900.0 - GAP - 120.0);
        assert_eq!(beside(&[r(0.0, 300.0, 960.0, 24.0)], size, win), Point::new(8.0, 332.0));
        // Another lit one on its right.
        let p = beside(&[chip, r(450.0, 60.0, 200.0, 24.0)], size, win);
        assert!(p.x < 400.0);
        for c in [r(0.0, 0.0, 960.0, 640.0), chip, r(950.0, 630.0, 10.0, 10.0)] {
            let p = beside(&[c], size, win);
            assert!(p.x >= GAP && p.y >= GAP && p.x + 120.0 <= 960.0 && p.y + 24.0 <= 640.0, "{c:?}: {p:?}");
        }
    }
}
