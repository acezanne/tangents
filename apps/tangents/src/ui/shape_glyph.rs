//! The canvas selection's panel's small drawings (see `app::shape_panel`): the selected shapes as
//! they stand to each other, in thin glowing lines, and a euclidean pulse's steps over a bar.

use crate::model::shapes::Pt;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// Room round the drawing, for its glow.
const PAD: f32 = 4.0;

/// Shapes' paths, each in its colour, fitted to the box together.
pub struct Glyph {
    pub lines: Vec<(Vec<Pt>, Color)>,
}

impl Glyph {
    pub fn view<'a, M: 'a>(self, h: f32) -> Element<'a, M> {
        canvas::Canvas::new(self).width(Length::Fill).height(h).into()
    }

    /// The paths in a box `size` big: across from the earliest to the latest, up from the lowest
    /// to the highest (a level one in the middle).
    fn fitted(&self, size: Size) -> Vec<(Vec<Point>, Color)> {
        let all = || self.lines.iter().flat_map(|l| &l.0);
        let span = |of: fn(&Pt) -> f64| all().map(of).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
        let ((t0, t1), (d0, d1)) = (span(|p| p.t), span(|p| p.d));
        let share = |v: f64, (a, b): (f64, f64)| if b - a > 1e-9 { ((v - a) / (b - a)) as f32 } else { 0.5 };
        let (w, h) = (size.width - 2.0 * PAD, size.height - 2.0 * PAD);
        let at = |p: &Pt| Point::new(PAD + share(p.t, (t0, t1)) * w, PAD + (1.0 - share(p.d, (d0, d1))) * h);
        self.lines.iter().map(|(pts, c)| (pts.iter().map(at).collect(), *c)).collect()
    }
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        for (pts, c) in self.fitted(bounds.size()) {
            if let [p] = pts.as_slice() {
                f.fill(&Path::circle(*p, 2.0), c);
                continue;
            }
            let path = Path::new(|b| {
                for (i, p) in pts.iter().enumerate() {
                    if i == 0 { b.move_to(*p) } else { b.line_to(*p) }
                }
            });
            let line =
                |w: f32, c: Color| Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }.with_color(c);
            for (w, a) in [(6.0, 0.10), (3.0, 0.22)] {
                f.stroke(&path, line(w, fade(c, a * theme::glow().max(0.4))));
            }
            f.stroke(&path, line(1.25, c));
        }
        vec![f.into_geometry()]
    }
}

/// A bar's steps: a stroke for a note, a tick for a rest.
pub struct Steps {
    pub on: Vec<bool>,
    pub color: Color,
}

impl Steps {
    pub fn view<'a, M: 'a>(self, h: f32) -> Element<'a, M> {
        canvas::Canvas::new(self).width(Length::Fill).height(h).into()
    }
}

impl<M> canvas::Program<M> for Steps {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width / self.on.len().max(1) as f32, bounds.height);
        for (k, on) in self.on.iter().enumerate() {
            let x = k as f32 * w;
            let (tall, wide, c) = if *on { (h, (w - 1.5).max(1.5), self.color) } else { (2.0, (w - 1.5).max(1.0), theme::line_strong()) };
            f.fill(&Path::rounded_rectangle(Point::new(x, h - tall), Size::new(wide, tall), 1.0.into()), c);
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_fitted_together_and_a_level_one_lies_in_the_middle() {
        let size = Size::new(108.0, 38.0);
        let two = Glyph {
            lines: vec![(vec![Pt::new(4.0, 0.0), Pt::new(6.0, 5.0)], Color::WHITE), (vec![Pt::new(6.0, 5.0), Pt::new(8.0, 10.0)], Color::WHITE)],
        };
        let at = two.fitted(size);
        assert_eq!((at[0].0[0], at[1].0[1]), (Point::new(PAD, 34.0), Point::new(104.0, PAD)));
        assert_eq!(at[0].0[1], Point::new(54.0, 19.0));
        let level = Glyph { lines: vec![(vec![Pt::new(0.0, 3.0), Pt::new(1.0, 3.0)], Color::WHITE)] };
        assert!(level.fitted(size)[0].0.iter().all(|p| p.y == 19.0));
    }
}
