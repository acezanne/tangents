//! A horizontal slider with one or two heads on one groove (tg-piano's dynamic range: its
//! lowest and highest velocity; its autotouch: one head). Thin vector lines in the pads'
//! family: the groove faint, the stretch between the heads (or from the left up to the one
//! head) lit in the track's ink, each head a small glass cap like the pads' puck.
//!
//! A press picks the nearest head and drags it (shift: finer); the heads may meet, the host
//! keeps them from crossing. A double click puts the nearest head back to its default; a right
//! click opens its automation menu. The value text is the host's (beside the slider).

use crate::ui::knob::Spot;
use crate::ui::theme::{self, ink};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};
use std::time::{Duration, Instant};

/// The slider's height.
pub const HEIGHT: f32 = 22.0;
/// A head's cap.
const CAP_R: f32 = 5.5;
/// The groove's inset at either end (a cap's room).
const INSET: f32 = CAP_R + 2.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// Shift drags this much finer.
const FINE: f32 = 0.1;

/// What a head did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RangeInput {
    Begin(usize),
    /// Moved by `dn` of the travel (−1 … 1).
    Drag(usize, f32),
    End(usize),
    Reset(usize),
    Context(usize, Spot),
}

pub struct Range {
    /// The heads' travel (0 … 1): one or two.
    pub heads: Vec<f32>,
    pub ink: Color,
    pub automated: bool,
}

#[derive(Default)]
pub struct State {
    held: Option<usize>,
    last_x: f32,
    last_press: Option<Instant>,
    hovered: bool,
    shift: bool,
}

pub fn view<'a, M: 'a>(r: Range, on: impl Fn(RangeInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, RangeInput> = canvas::Canvas::new(r).width(Length::Fill).height(HEIGHT).into();
    e.map(on)
}

impl Range {
    fn x_of(&self, w: f32, t: f32) -> f32 {
        INSET + (w - 2.0 * INSET).max(1.0) * t.clamp(0.0, 1.0)
    }

    /// The head nearest `x` (the upper one when they meet and `x` is right of them).
    fn nearest(&self, w: f32, x: f32) -> usize {
        let mut best = (0, f32::MAX);
        for (i, t) in self.heads.iter().enumerate() {
            let d = (self.x_of(w, *t) - x).abs();
            if d < best.1 || (d == best.1 && x > self.x_of(w, *t)) {
                best = (i, d);
            }
        }
        best.0
    }
}

impl canvas::Program<RangeInput> for Range {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RangeInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        let w = bounds.width;
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let at = cursor.position()?;
                let head = self.nearest(w, at.x - bounds.x);
                publish(RangeInput::Context(head, Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let head = self.nearest(w, p.x);
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    return publish(RangeInput::Reset(head));
                }
                state.last_press = Some(now);
                state.held = Some(head);
                state.last_x = p.x;
                publish(RangeInput::Begin(head))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.held.is_some() => {
                let head = state.held?;
                let p = cursor.position_from(bounds.position())?;
                let dx = p.x - state.last_x;
                state.last_x = p.x;
                if dx == 0.0 {
                    return None;
                }
                let dn = dx / (w - 2.0 * INSET).max(1.0) * if state.shift { FINE } else { 1.0 };
                publish(RangeInput::Drag(head, dn))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let head = state.held.take()?;
                publish(RangeInput::End(head))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hovered = cursor.is_over(bounds);
                (hovered != state.hovered).then(|| {
                    state.hovered = hovered;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, y) = (bounds.width, bounds.height / 2.0);
        let hot = state.hovered || state.held.is_some();
        // The groove, then the lit stretch.
        f.stroke(
            &Path::line(Point::new(INSET, y), Point::new(w - INSET, y)),
            Stroke::default().with_width(1.0).with_color(ink(if hot { 60 } else { 38 })),
        );
        let (a, b) = match self.heads.as_slice() {
            [one] => (0.0, *one),
            [lo, hi, ..] => (lo.min(*hi), lo.max(*hi)),
            [] => (0.0, 0.0),
        };
        let lit = Path::line(Point::new(self.x_of(w, a), y), Point::new(self.x_of(w, b), y));
        f.stroke(&lit, Stroke::default().with_width(4.0).with_color(theme::fade(self.ink, 0.18 * theme::glow())));
        f.stroke(&lit, Stroke::default().with_width(1.5).with_color(theme::fade(self.ink, 0.9)));
        // The heads.
        for (i, t) in self.heads.iter().enumerate() {
            let p = Point::new(self.x_of(w, *t), y);
            let held = state.held == Some(i);
            f.fill(&Path::circle(p, CAP_R + 2.0), theme::fade(theme::background(), 0.75));
            let cap = Path::circle(p, CAP_R);
            f.fill(&cap, theme::fade(theme::text(), if hot { 0.16 } else { 0.11 }));
            f.stroke(
                &cap,
                Stroke::default().with_width(1.0).with_color(theme::fade(
                    theme::text(),
                    if held {
                        1.0
                    } else if hot {
                        0.8
                    } else {
                        0.58
                    },
                )),
            );
            if self.automated {
                f.fill(&Path::circle(p, 1.5), theme::accent());
            }
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.held.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_takes_the_nearest_head_and_the_upper_one_where_they_meet() {
        let r = Range { heads: vec![0.2, 0.8], ink: Color::WHITE, automated: false };
        let w = 200.0;
        assert_eq!(r.nearest(w, r.x_of(w, 0.1)), 0);
        assert_eq!(r.nearest(w, r.x_of(w, 0.7)), 1);
        let met = Range { heads: vec![0.5, 0.5], ink: Color::WHITE, automated: false };
        assert_eq!(met.nearest(w, met.x_of(w, 0.6)), 1, "right of them: the upper one");
        assert_eq!(met.nearest(w, met.x_of(w, 0.4)), 0, "left of them: the lower one");
    }
}
