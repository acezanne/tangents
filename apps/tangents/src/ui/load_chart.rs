//! The performance monitor's picture: what the audio callback spent lately, as stacked areas.
//!
//! One band per track (bottom up, in the order given), a dim band on top for what the engine
//! does besides the tracks, a line for each stretch's worst callback, and a line where a buffer
//! is used up: above it the sound breaks. Time runs left to right, the newest at the right edge.

use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, path::Builder};
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};

/// One band: its colour and its share of a buffer at each moment, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub color: Color,
    pub values: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct LoadChart {
    pub bands: Vec<Band>,
    /// The callback's whole share at each moment (the tracks and the rest).
    pub total: Vec<f32>,
    /// The worst callback of each moment.
    pub peak: Vec<f32>,
    /// How many moments the width holds (fewer drawn: the picture fills from the right).
    pub span: usize,
}

/// The share the picture's top stands for: a full buffer at least when the load nears it, else
/// a part of one, so a light project's bands are not a hairline.
pub fn ceiling(most: f32) -> f32 {
    [0.25, 0.5, 1.0, 1.5, 2.0, 4.0].into_iter().find(|c| most <= c * 0.9).unwrap_or(8.0)
}

impl LoadChart {
    fn most(&self) -> f32 {
        self.peak.iter().chain(&self.total).copied().fold(0.0, f32::max)
    }

    /// The bands' upper edges at moment `i`, bottom up, then the total's (never under the bands).
    pub fn edges(&self, i: usize) -> Vec<f32> {
        let mut sum = 0.0;
        let mut out: Vec<f32> = self
            .bands
            .iter()
            .map(|b| {
                sum += b.values.get(i).copied().unwrap_or(0.0).max(0.0);
                sum
            })
            .collect();
        out.push(self.total.get(i).copied().unwrap_or(0.0).max(sum));
        out
    }
}

pub fn view<'a, M: 'a>(chart: LoadChart, width: f32, height: f32) -> Element<'a, M> {
    canvas::Canvas::new(chart).width(width).height(height).into()
}

impl<M> canvas::Program<M> for LoadChart {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let n = self.total.len();
        let span = self.span.max(n).max(2);
        let top = ceiling(self.most());
        let x = |i: usize| w - (n - 1 - i) as f32 * w / (span - 1) as f32;
        let y = |v: f32| h - (v / top).clamp(0.0, 1.0) * h;
        let line = |f: &mut Frame, v: f32, c: Color| {
            f.stroke(&Path::line(Point::new(0.0, y(v)), Point::new(w, y(v))), Stroke::default().with_color(c).with_width(1.0));
        };
        // The ground lines: half the top, and a full buffer where it is in the picture.
        line(&mut f, top / 2.0, theme::fade(theme::text_faint(), 0.35));
        if n >= 2 {
            let edges: Vec<Vec<f32>> = (0..n).map(|i| self.edges(i)).collect();
            let colors = self.bands.iter().map(|b| b.color).chain([theme::fade(theme::text_dim(), 0.45)]);
            for (k, color) in colors.enumerate() {
                let mut b = Builder::new();
                b.move_to(Point::new(x(0), y(edges[0][k])));
                for (i, e) in edges.iter().enumerate().skip(1) {
                    b.line_to(Point::new(x(i), y(e[k])));
                }
                for (i, e) in edges.iter().enumerate().rev() {
                    b.line_to(Point::new(x(i), y(if k == 0 { 0.0 } else { e[k - 1] })));
                }
                b.close();
                f.fill(&b.build(), color);
            }
            let mut b = Builder::new();
            for (i, p) in self.peak.iter().enumerate().take(n) {
                let at = Point::new(x(i), y(*p));
                if i == 0 { b.move_to(at) } else { b.line_to(at) }
            }
            f.stroke(&b.build(), Stroke::default().with_color(theme::text()).with_width(1.0));
        }
        if top >= 1.0 {
            line(&mut f, 1.0, theme::error());
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_stack_and_the_total_is_never_under_them() {
        let band = |v: &[f32]| Band { color: Color::WHITE, values: v.to_vec() };
        let c = LoadChart { bands: vec![band(&[0.1, 0.2]), band(&[0.3, 0.1])], total: vec![0.5, 0.2], peak: vec![0.6, 0.4], span: 8 };
        let first = c.edges(0);
        assert!(first[0] < first[1] && first[1] < first[2], "each band above the one before: {first:?}");
        // The tracks' sum is over the measured total (they are smoothed apart): the top follows.
        let second = c.edges(1);
        assert!(second[2] >= second[1]);
    }

    #[test]
    fn the_picture_grows_with_the_load_and_shows_a_full_buffer_once_it_is_near() {
        assert!(ceiling(0.05) < 1.0, "a light project is not a hairline");
        assert!(ceiling(0.95) > 1.0 && ceiling(0.6) >= 1.0);
        assert!(ceiling(3.0) > ceiling(1.2));
    }
}
