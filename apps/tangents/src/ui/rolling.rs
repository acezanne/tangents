//! The one recording indicator: "ROLLING" (in capitals, the one deliberate exception to the
//! lowercase labels), small and letter-spaced in the recording colour, beside a tape reel (a
//! rim, a hub and three holes) turning at a calm steady pace, shown only while a take is being
//! captured. Drawn into an existing canvas (the scope lane: see `scope_lane`) or as its own
//! small canvas that is always in the widget tree, empty (and no width) when nothing records
//! (the movement recorder's helper: see `app::movement`).
//!
//! It never asks for frames itself: it turns only while capturing, when the recorder already
//! draws every frame; its angle is a function of the time since the take began ([`angle`]).

use crate::ui::piano_roll::label;
use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};
use std::f32::consts::TAU;
use std::time::Duration;

/// One turn of the reel takes this long.
pub const TURN: Duration = Duration::from_millis(1750);
/// The word.
pub const WORD: &str = "ROLLING";
/// The reel's radius, the word's size and its letter spacing (points).
const R: f32 = 4.6;
const SIZE: f32 = theme::CAPTION - 3.5;
const TRACK: f32 = 1.6;
/// The whole indicator's size: the reel, a gap, the word.
pub const W: f32 = 2.0 * R + 5.0 + 7.0 * (SIZE * 0.66 + TRACK);
pub const H: f32 = 2.0 * R + 3.0;

/// The reel's angle (radians, clockwise) `since` the take began: a steady turn every [`TURN`].
pub fn angle(since: Duration) -> f32 {
    let turns = since.as_secs_f64() / TURN.as_secs_f64();
    (turns.fract() as f32) * TAU
}

/// Draws the indicator with its vertical middle at `at.y`, beginning at `at.x`; `alpha` fades
/// it with its lane. Returns its width.
pub fn draw(f: &mut Frame, at: Point, angle: f32, alpha: f32) -> f32 {
    let ink = theme::fade(theme::rec(), alpha);
    let c = Point::new(at.x + R, at.y);
    let thin = |w: f32, col: Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(col) };
    // A soft bloom, the rim, the hub.
    f.fill(&Path::circle(c, R + 1.5), theme::fade(theme::rec(), 0.10 * alpha));
    f.stroke(&Path::circle(c, R), thin(1.0, ink));
    f.stroke(&Path::circle(c, 1.1), thin(1.0, ink));
    // Three holes between three spokes, turning.
    for k in 0..3 {
        let a = angle + k as f32 * TAU / 3.0;
        let (s, co) = a.sin_cos();
        let spoke = Path::line(Point::new(c.x + co * 1.6, c.y + s * 1.6), Point::new(c.x + co * (R - 0.6), c.y + s * (R - 0.6)));
        f.stroke(&spoke, thin(0.9, theme::fade(theme::rec(), 0.55 * alpha)));
        let h = a + TAU / 6.0;
        let (s, co) = h.sin_cos();
        f.fill(&Path::circle(Point::new(c.x + co * (R * 0.58), c.y + s * (R * 0.58)), 1.0), ink);
    }
    // The word, letter-spaced.
    let mut x = at.x + 2.0 * R + 5.0;
    for ch in WORD.chars() {
        let s = ch.to_string();
        label(f, &s, Point::new(x, at.y + 0.5), SIZE, ink, Alignment::Left);
        x += advance(ch) + TRACK;
    }
    x - at.x
}

/// A capital's advance at [`SIZE`] (the I narrow, the M and G wide: near enough for spacing).
fn advance(ch: char) -> f32 {
    let em = match ch {
        'I' => 0.30,
        'L' => 0.56,
        'M' | 'G' | 'O' => 0.74,
        _ => 0.68,
    };
    SIZE * em
}

/// The indicator as its own small canvas: `angle` while recording, else nothing (and no width,
/// the canvas still there).
pub fn view<'a, M: 'a>(angle: Option<f32>) -> Element<'a, M> {
    canvas::Canvas::new(Rolling { angle }).width(if angle.is_some() { Length::Fixed(W) } else { Length::Fixed(0.0) }).height(H).into()
}

struct Rolling {
    angle: Option<f32>,
}

impl<M> canvas::Program<M> for Rolling {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if let Some(a) = self.angle
            && bounds.width >= 1.0
        {
            draw(&mut f, Point::new(0.5, bounds.height / 2.0), a, 1.0);
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reel_turns_steadily_once_every_turn() {
        assert_eq!(angle(Duration::ZERO), 0.0);
        let q = angle(TURN / 4);
        assert!((q - TAU / 4.0).abs() < 1e-4, "a quarter turn: {q}");
        assert!(angle(TURN).abs() < 1e-4 || (angle(TURN) - TAU).abs() < 1e-4, "a whole turn back where it began");
        let later = angle(TURN * 3 + TURN / 2);
        assert!((later - TAU / 2.0).abs() < 1e-3, "and on, the same pace: {later}");
        assert!((1.5..=2.0).contains(&TURN.as_secs_f32()), "calm: one turn in 1.5 to 2 s");
        // Monotonic within a turn.
        let a = (0..10).map(|i| angle(TURN * i / 10)).collect::<Vec<_>>();
        assert!(a.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn the_word_is_rolling_in_capitals() {
        assert_eq!(WORD, "ROLLING");
        const { assert!(W > 40.0 && W < 90.0, "small") };
    }
}
