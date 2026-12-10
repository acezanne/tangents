//! An envelope's shape, small, over its four faders (the shape is their label): a rise as long as
//! the attack, a fall to the sustain as long as the decay, a held stretch, the release.

use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};

pub const HEIGHT: f32 = 20.0;

/// Travel 0..1 of attack, decay, sustain and release.
pub struct Shape {
    pub adsr: [f32; 4],
    pub ink: Color,
}

pub fn view<'a, M: 'a>(s: Shape) -> Element<'a, M> {
    canvas::Canvas::new(s).width(Length::Fill).height(HEIGHT).into()
}

/// The shape's corners in a box `w` × `h`: start, peak, sustain begins, sustain ends, end.
pub fn corners([a, d, s, r]: [f32; 4], w: f32, h: f32) -> [Point; 5] {
    // Each stage takes up to a quarter of the width; the held stretch what is left.
    let q = w / 4.0;
    let (a, d, r) = (q * (0.08 + 0.92 * a.clamp(0.0, 1.0)), q * (0.08 + 0.92 * d.clamp(0.0, 1.0)), q * (0.08 + 0.92 * r.clamp(0.0, 1.0)));
    let top = 1.5;
    let bottom = h - 1.5;
    let level = bottom - (bottom - top) * s.clamp(0.0, 1.0);
    [Point::new(0.5, bottom), Point::new(0.5 + a, top), Point::new(0.5 + a + d, level), Point::new(w - 0.5 - r, level), Point::new(w - 0.5, bottom)]
}

impl<M> canvas::Program<M> for Shape {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = corners(self.adsr, bounds.width, bounds.height);
        let path = Path::new(|b| {
            b.move_to(c[0]);
            c[1..].iter().for_each(|p| b.line_to(*p));
        });
        f.stroke(&path, Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.7)));
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::corners;

    #[test]
    fn the_shape_rises_falls_to_the_sustain_and_ends_at_the_bottom() {
        let c = corners([0.0, 0.5, 0.5, 1.0], 100.0, 20.0);
        assert!(c[1].y < c[2].y && c[2].y == c[3].y && c[4].y == c[0].y);
        assert!(c.windows(2).all(|w| w[0].x <= w[1].x));
        let slow = corners([1.0, 0.5, 0.5, 1.0], 100.0, 20.0);
        assert!(slow[1].x > c[1].x);
    }
}
