//! A few small tabs over a device's controls, in the manner of `ui::section_tabs`: words in
//! capitals, and one thin line that runs under the tabs not chosen, sweeps up at the chosen one's
//! sides and goes over it. So the chosen tab is open to what is under it, the others lie on the
//! secondary background, closed over by a fainter line.

use crate::ui::theme::{self, Typeset as _};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Row, button, container, stack, text};
use iced::{Element, Length, Point, Rectangle, Renderer, Theme, mouse};

const HEIGHT: f32 = 22.0;
const WORDS: f32 = theme::CAPTION - 1.5;
/// Half the width in which the line goes from one level to the other.
const REACH: f32 = 9.0;
/// A word's room beside its letters, counted in letters.
const BESIDE: usize = 4;

/// The tabs `names`, `chosen` open; a press on `i` is `on(i)`.
pub fn view<'a, M: Clone + 'a>(names: &[&str], chosen: usize, on: impl Fn(usize) -> M) -> Element<'a, M> {
    let shares: Vec<u16> = names.iter().map(|n| u16::try_from(n.chars().count() + BESIDE).unwrap_or(u16::MAX)).collect();
    let mut words = Row::new();
    for (i, (name, share)) in names.iter().zip(&shares).enumerate() {
        let ink = if i == chosen { theme::text() } else { theme::text_dim() };
        let word = text(name.to_uppercase()).type_size(WORDS).color(ink).wrapping(text::Wrapping::None);
        let tab = button(container(word).center(Length::Fill)).padding(0).width(Length::FillPortion(*share)).height(HEIGHT);
        words = words.push(tab.style(|_, _| button::Style::default()).on_press(on(i)));
    }
    let lines = canvas::Canvas::new(Lines { shares, chosen }).width(Length::Fill).height(HEIGHT);
    stack![lines, words].width(Length::Fill).height(HEIGHT).into()
}

struct Lines {
    shares: Vec<u16>,
    chosen: usize,
}

/// On `p`, from where it is, level, to `to`: an S.
fn sweep(p: &mut canvas::path::Builder, from: Point, to: Point) {
    let mid = 0.5 * (from.x + to.x);
    p.bezier_curve_to(Point::new(mid, from.y), Point::new(mid, to.y), to);
}

impl<M> canvas::Program<M> for Lines {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        // The level lines on whole points of the window: crisp.
        let off = bounds.y.round() - bounds.y;
        let (top, foot, wide) = (off + 0.5, off + bounds.height.round() - 0.5, bounds.width);
        let all: f32 = self.shares.iter().map(|s| f32::from(*s)).sum();
        let edge = |i: usize| self.shares[..i].iter().map(|s| f32::from(*s)).sum::<f32>() / all.max(1.0) * wide;
        let (left, right) = (edge(self.chosen), edge(self.chosen + 1));
        // The tabs left of the chosen one, and right of it: the way over them and down (or up) to it.
        let sides = [(0.0, left, self.chosen > 0), (wide, right, self.chosen + 1 < self.shares.len())];
        let faint = Stroke::default().with_width(1.0).with_color(theme::fade(theme::line_tabs(), 0.35));
        for (end, at, _) in sides.iter().filter(|s| s.2) {
            let away = if *end < *at { -REACH } else { REACH };
            let ground = Path::new(|p| {
                p.move_to(Point::new(*end, foot));
                p.line_to(Point::new(*end, top));
                p.line_to(Point::new(at + away, top));
                p.line_to(Point::new(at - away, top));
                sweep(p, Point::new(at - away, top), Point::new(at + away, foot));
                p.close();
            });
            f.fill(&ground, theme::secondary_bg());
            f.stroke(&Path::line(Point::new(*end, top), Point::new(at - away, top)), faint);
        }
        let line = Path::new(|p| {
            let from = if sides[0].2 { Point::new(0.0, foot) } else { Point::new(0.0, top) };
            p.move_to(from);
            if sides[0].2 {
                p.line_to(Point::new(left - REACH, foot));
                sweep(p, Point::new(left - REACH, foot), Point::new(left + REACH, top));
            }
            if sides[1].2 {
                p.line_to(Point::new(right - REACH, top));
                sweep(p, Point::new(right - REACH, top), Point::new(right + REACH, foot));
                p.line_to(Point::new(wide, foot));
            } else {
                p.line_to(Point::new(wide, top));
            }
        });
        f.stroke(&line, Stroke::default().with_width(1.0).with_color(theme::line_tabs()));
        vec![f.into_geometry()]
    }
}
