//! The note colours' switch as it draws itself: by track now, level lines in the note colours
//! (what a press gives); by note now, upright lines, a little thicker, in the project's tracks'.

use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};

/// The level lines' pitch classes, top down: far enough apart to tell in any system.
const PITCHES: [usize; 5] = [9, 7, 4, 2, 0];
/// How many upright lines.
pub const TRACKS: usize = 4;
const LEVEL_W: f32 = 1.25;
const UPRIGHT_W: f32 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    pub upright: bool,
    /// Left to right, or top down.
    pub inks: Vec<Color>,
}

impl Lines {
    /// The switch while notes are coloured by note (`by_note`) or by track: `notes` the twelve
    /// pitch classes' colours, `tracks` the project's in their order (more than show are left
    /// out, fewer are filled up from `spare`, those not there already).
    pub fn of(by_note: bool, notes: &[Color; 12], tracks: &[Color], spare: impl Iterator<Item = Color>) -> Lines {
        if !by_note {
            return Lines { upright: false, inks: PITCHES.iter().map(|p| notes[*p]).collect() };
        }
        let more = spare.filter(|c| !tracks.contains(c));
        Lines { upright: true, inks: tracks.iter().copied().chain(more).take(TRACKS).collect() }
    }

    pub fn view<'a, M: 'a>(self, size: f32) -> Element<'a, M> {
        iced::widget::canvas(self).width(size).height(size).into()
    }
}

impl<M> canvas::Program<M> for Lines {
    type State = ();

    fn draw(&self, (): &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let w = if self.upright { UPRIGHT_W } else { LEVEL_W };
        let (long, across) = if self.upright { (bounds.height, bounds.width) } else { (bounds.width, bounds.height) };
        let step = (across - w) / (self.inks.len().max(2) - 1) as f32;
        for (i, ink) in self.inks.iter().enumerate() {
            let at = w / 2.0 + i as f32 * step;
            let point = |along: f32| if self.upright { Point::new(at, along) } else { Point::new(along, at) };
            let stroke = Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(*ink) };
            f.stroke(&Path::line(point(w / 2.0), point(long - w / 2.0)), stroke);
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::{Lines, PITCHES, TRACKS};
    use iced::Color;

    fn grey(v: usize) -> Color {
        Color::from_rgb8(v as u8, v as u8, v as u8)
    }

    #[test]
    fn the_lines_are_the_other_colourings_the_tracks_filled_up_with_defaults() {
        let notes: [Color; 12] = std::array::from_fn(grey);
        let spare = || (100..116).map(grey);
        let level = Lines::of(false, &notes, &[grey(50)], spare());
        assert_eq!(level, Lines { upright: false, inks: PITCHES.iter().map(|p| notes[*p]).collect() });
        let few = Lines::of(true, &notes, &[grey(50), grey(100)], spare());
        assert_eq!(few, Lines { upright: true, inks: vec![grey(50), grey(100), grey(101), grey(102)] }, "none twice");
        let many: Vec<Color> = (50..60).map(grey).collect();
        assert_eq!(Lines::of(true, &notes, &many, spare()).inks, many[..TRACKS]);
    }
}
