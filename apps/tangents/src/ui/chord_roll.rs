//! A chord as a tiny piano roll: a short line a note, the lowest at the bottom, as far apart as
//! the notes are; about the size of a capital letter (the chord sheet's bright cells).

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Widget, tree};
use iced::{Border, Color, Element, Length, Rectangle, Renderer, Size, mouse};

/// A capital's height, and about its advance, as a share of the font's size.
const CAP: f32 = 0.72;
/// Chords narrower than this (semitones) do not fill the height.
const LEAST_SPAN: u32 = 7;
/// A line's height: at most this share of the glyph's, and of the space between the two closest.
const LINE: f32 = 0.17;
const CLOSE: f32 = 0.72;

/// The glyph's side at a font size of `px`.
pub fn side(px: f32) -> f32 {
    px * CAP
}

/// Each of `tones` (pitch classes, the root first, in the chord's stacking order) in semitones
/// over the root: every one above the one before it.
pub fn stacked(tones: &[u8]) -> Vec<u32> {
    let mut at = 0;
    tones
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if i > 0 {
                at += match (u32::from(t % 12) + 12 - u32::from(tones[i - 1] % 12)) % 12 {
                    0 => 12,
                    up => up,
                };
            }
            at
        })
        .collect()
}

/// Where the lines of notes `pitches` semitones up lie in a glyph `h` high: each one's top, and
/// their height. The chord is centred.
pub fn lines(pitches: &[u32], h: f32) -> (Vec<f32>, f32) {
    let mut sorted = pitches.to_vec();
    sorted.sort_unstable();
    let (low, high) = (sorted.first().copied().unwrap_or(0), sorted.last().copied().unwrap_or(0));
    let span = high - low;
    let closest = sorted.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0).min().unwrap_or(LEAST_SPAN);
    // (The line's height and the step between semitones hang together: thin enough for the
    // closest two at the step that is left.)
    let whole = span.max(LEAST_SPAN) as f32;
    let share = CLOSE * closest as f32;
    let line = (h * share / (whole + share)).min(h * LINE);
    let step = (h - line) / whole;
    let bottom = h - line - (h - line - span as f32 * step) / 2.0;
    (pitches.iter().map(|p| bottom - (p - low) as f32 * step).collect(), line)
}

/// The glyph: its lines' places and colours.
pub struct ChordRoll {
    side: f32,
    tops: Vec<f32>,
    line: f32,
    colours: Vec<Color>,
}

/// `tones` as in [`stacked`], a colour each, for words of `px`.
pub fn chord_roll(tones: &[u8], colours: Vec<Color>, px: f32) -> ChordRoll {
    let side = side(px);
    let (tops, line) = lines(&stacked(tones), side);
    ChordRoll { side, tops, line, colours }
}

impl<Message, Theme> Widget<Message, Theme, Renderer> for ChordRoll {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.side), Length::Fixed(self.side))
    }

    fn layout(&mut self, _tree: &mut tree::Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, self.side, self.side)
    }

    fn draw(
        &self,
        _tree: &tree::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        for (top, c) in self.tops.iter().zip(&self.colours) {
            let bounds = Rectangle { x: b.x, y: b.y + top, width: b.width, height: self.line };
            // (Not on whole pixels: the lines would be of two thicknesses, unevenly apart.)
            renderer.fill_quad(renderer::Quad { bounds, border: Border { radius: (self.line / 2.0).into(), ..Border::default() }, snap: false, ..renderer::Quad::default() }, *c);
        }
    }
}

impl<'a, Message: 'a, Theme: 'a> From<ChordRoll> for Element<'a, Message, Theme, Renderer> {
    fn from(r: ChordRoll) -> Self {
        Element::new(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::super_chords::QUALITIES;

    #[test]
    fn the_notes_stack_up_from_the_root() {
        assert_eq!(stacked(&[9, 0, 4]), [0, 3, 7]);
        assert_eq!(stacked(&[0, 4, 7, 10, 2, 5, 9]), [0, 4, 7, 10, 14, 17, 21]);
        assert_eq!(stacked(&[7]), [0]);
        assert!(stacked(&[]).is_empty());
    }

    #[test]
    fn every_chord_fits_a_capital_lowest_note_at_the_bottom() {
        let h = side(12.0);
        assert!((8.0..9.5).contains(&h));
        assert!((side(24.0) - 2.0 * h).abs() < 1e-4, "it grows with the words");
        for q in QUALITIES {
            let up = stacked(q.stack);
            let (tops, line) = lines(&up, h);
            assert_eq!(tops.len(), q.stack.len(), "{}: the root too", q.label);
            assert!(tops.iter().all(|t| *t >= -1e-3 && t + line <= h + 1e-3), "{}: {tops:?}", q.label);
            assert!(tops.windows(2).all(|w| w[0] - w[1] > line), "{}: rising, apart: {tops:?} {line}", q.label);
            // As far apart as the notes are; in the middle.
            let step = (tops[0] - tops[1]) / up[1] as f32;
            assert!(tops.iter().zip(&up).all(|(t, u)| (tops[0] - t - step * *u as f32).abs() < 1e-3), "{}", q.label);
            assert!((tops[0] + line + tops[tops.len() - 1] - h).abs() < 1e-3, "{}", q.label);
        }
        let (tops, line) = lines(&[0, 4, 7], h);
        assert!(tops[2].abs() < 1e-3 && (tops[0] + line - h).abs() < 1e-3, "a triad is a capital high");
    }
}
