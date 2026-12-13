//! The hotspots' flame, drawn in code on the icons' 24-unit grid (see `icons`): a flame with a
//! lick at its left and its tip leaning right.
//!
//! - [`Flame::Fire`]: the hotspots tab, filled in two warm inks (an outer flame in the red-orange
//!   of the track palette, an amber core), so it reads as fire in dark and light mode;
//! - [`Flame::Off`]: a row's toggle while the row is no hotspot, a thin outline;
//! - [`Flame::On`]: the same toggle lit (filled, as the tab's fire) while it is one.

use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, Vector, mouse};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flame {
    Fire,
    Off(Color),
    On,
}

/// The fire's outer ink (the palette's warm red-orange) and its core (the palette's amber), as
/// the track inks draw them in the current mode.
pub fn outer() -> Color {
    theme::track_ink(theme::INSTRUMENTS[13])
}

pub fn core() -> Color {
    theme::track_ink(theme::INSTRUMENTS[2])
}

/// A flame `size` points square.
pub fn flame<'a, M: 'a>(kind: Flame, size: f32) -> Element<'a, M> {
    canvas::Canvas::new(Glyph(kind)).width(size).height(size).into()
}

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

/// The flame's outline: a round body, a lick at the left, the tip leaning right.
fn body() -> Path {
    Path::new(|b| {
        b.move_to(p(12.0, 22.5));
        b.bezier_curve_to(p(7.4, 22.5), p(4.5, 19.3), p(4.5, 15.3));
        b.bezier_curve_to(p(4.5, 12.0), p(6.0, 9.8), p(7.0, 7.4));
        b.bezier_curve_to(p(7.6, 9.6), p(8.5, 11.0), p(9.7, 11.8));
        b.bezier_curve_to(p(9.4, 7.6), p(11.3, 4.2), p(14.6, 1.6));
        b.bezier_curve_to(p(14.3, 5.4), p(16.4, 7.6), p(18.0, 10.0));
        b.bezier_curve_to(p(18.9, 11.5), p(19.5, 13.2), p(19.5, 15.3));
        b.bezier_curve_to(p(19.5, 19.3), p(16.6, 22.5), p(12.0, 22.5));
        b.close();
    })
}

/// The fire's core: a small flame inside the body, low.
fn heart() -> Path {
    Path::new(|b| {
        b.move_to(p(12.0, 21.0));
        b.bezier_curve_to(p(9.8, 21.0), p(8.5, 19.5), p(8.5, 17.6));
        b.bezier_curve_to(p(8.5, 15.7), p(10.0, 14.6), p(10.6, 12.8));
        b.bezier_curve_to(p(11.1, 14.0), p(11.8, 14.7), p(12.7, 15.0));
        b.bezier_curve_to(p(12.6, 13.2), p(13.3, 11.8), p(14.4, 10.8));
        b.bezier_curve_to(p(14.6, 12.9), p(15.5, 14.5), p(15.5, 17.4));
        b.bezier_curve_to(p(15.5, 19.4), p(14.1, 21.0), p(12.0, 21.0));
        b.close();
    })
}

#[derive(Clone, Copy)]
struct Glyph(Flame);

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let size = bounds.width.min(bounds.height);
        let scale = size / 24.0;
        f.translate(Vector::new((bounds.width - size) / 2.0, (bounds.height - size) / 2.0));
        f.scale(scale);
        let line = |c: Color| {
            Stroke { width: 1.5 / scale.max(0.1), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }.with_color(c)
        };
        match self.0 {
            // Lit, the toggle is the tab's fire.
            Flame::Fire | Flame::On => {
                f.fill(&body(), outer());
                f.fill(&heart(), core());
            }
            Flame::Off(c) => f.stroke(&body(), line(c)),
        }
        vec![f.into_geometry()]
    }
}
