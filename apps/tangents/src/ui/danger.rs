//! The danger zones' look: thin diagonal red lines. A panel that can get loud says so in a
//! banner of them (its words, in the primary text ink, in a clearing cut out of the lines), and the stretches of its
//! controls where it does are hatched the same way: a fader's track (see `fader::Fader::danger`),
//! a region of a pad (see [`hatch`]).

use crate::ui::piano_roll::label;
use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};

/// Between two lines (across), a line's width, and how finely a region's edge is followed.
const PITCH: f32 = 5.0;
const LINE_W: f32 = 1.0;
const STEP: f32 = 1.0;
/// The banner: its height, its words' size, a capital's width as a share of that (the canvas
/// cannot measure its text: the clearing is this estimate and its margin), and the clearing's
/// height.
pub const BANNER_H: f32 = 26.0;
const FINE_PRINT: f32 = 8.5;
const GLYPH: f32 = 0.56;
const MARGIN: f32 = 5.0;
const CLEARING_H: f32 = 13.0;

/// The lines' red: the record lamp's (the one signal red there is).
pub fn red() -> Color {
    theme::rec_lamp()
}

/// The banner's words: the primary text ink (white in dark mode, the warm black in light mode:
/// they stand in the clearing, on the panel itself).
pub fn words() -> Color {
    theme::text()
}

/// The lines' red as a zone's ground (quieter than the banner's, under a control's own marks).
pub fn zone() -> Color {
    theme::fade(red(), 0.6)
}

/// Diagonal lines over `area` wherever `inside` holds, in `color`.
pub fn hatch(f: &mut Frame, area: Rectangle, color: Color, inside: impl Fn(Point) -> bool) {
    if area.width <= 0.0 || area.height <= 0.0 {
        return;
    }
    let stroke = Stroke::default().with_width(LINE_W).with_color(color);
    let lines = Path::new(|b| {
        // Each line rises to the right from the bottom edge (or its run-in left of the area).
        let mut c = -area.height;
        while c < area.width {
            let mut pen = false;
            let mut t = (-c).max(0.0);
            let end = area.height.min(area.width - c);
            while t <= end {
                let p = Point::new(area.x + c + t, area.y + area.height - t);
                if inside(p) {
                    if pen {
                        b.line_to(p);
                    } else {
                        b.move_to(p);
                        pen = true;
                    }
                } else {
                    pen = false;
                }
                t += STEP;
            }
            c += PITCH;
        }
    });
    f.stroke(&lines, stroke);
}

/// How wide the banner's clearing is for `words`.
pub fn clearing(words: &str) -> f32 {
    words.chars().count() as f32 * theme::sz(FINE_PRINT) * GLYPH + 2.0 * MARGIN
}

/// A warning in fine print across what it is given: the lines from edge to edge and top to
/// bottom, the words in a clearing cut out of their middle.
struct Banner {
    words: &'static str,
}

impl<M> canvas::Program<M> for Banner {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let half = (clearing(self.words) / 2.0).min(w / 2.0);
        let mid = w / 2.0;
        hatch(&mut f, Rectangle::new(Point::ORIGIN, bounds.size()), red(), |p| (p.x - mid).abs() > half || (p.y - h / 2.0).abs() > CLEARING_H / 2.0);
        label(&mut f, self.words, Point::new(mid, h / 2.0), FINE_PRINT, words(), Alignment::Center);
        vec![f.into_geometry()]
    }
}

/// The banner, across what it is given.
pub fn banner<'a, M: 'a>(words: &'static str) -> Element<'a, M> {
    canvas::Canvas::new(Banner { words }).width(Length::Fill).height(BANNER_H).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::theme::Mode;
    use crate::ui::theme::Palette;

    /// The words are the primary text ink, readable on the panel in both modes; the lines are red.
    #[test]
    fn the_warnings_words_are_text_and_its_lines_red() {
        for mode in [Mode::Dark, Mode::Light] {
            theme::scoped(Palette::defaults(mode), || {
                assert_eq!(words(), theme::text());
                assert!(theme::contrast(words(), theme::panel_ground()) >= 7.0, "{mode:?}");
                assert_eq!(red(), theme::rec_lamp());
                assert_ne!(words(), red());
            });
        }
    }
}
