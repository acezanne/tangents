//! tg-space's pad, in tg-brick's family (the same plate, puck and mouse): across
//! `size` (left "small", right "large"), up `decay` (bottom "shorter", top "longer").
//!
//! Behind the puck, the space itself: its response's level over time (a 60 dB range, the
//! loudest at the top), as the reshaping makes it: stretched by the size, tilted by the decay,
//! cut at the length. The time axis spans twice the response as loaded (its largest size), so
//! the shape grows to the right as the puck does. In the pads' helper ink.

use crate::ui::brick::{State, draw_axes, draw_plate, field, finish, interact, pointer, puck_at};
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::plugins::space::ir::Shape;

/// The level range drawn (dB under the loudest).
const RANGE_DB: f32 = 60.0;

pub struct Pad {
    pub size: f32,
    pub decay: f32,
    /// The length parameter (s).
    pub length: f32,
    /// The response as loaded: its level per bin (dB, the loudest 0) and its length (s).
    pub envelope: Option<(Vec<f32>, f32)>,
    pub ink: Color,
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: crate::ui::xy_path::Glide,
}

pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

impl Pad {
    /// What it reads (see `pads::cell`): across the size, up the decay's tilt.
    pub fn values(&self) -> (String, String) {
        let shape = self.shape();
        let db_s = -shape.slope() * 20.0 * std::f32::consts::LOG10_E;
        (format!("size ×{:.2}", shape.stretch()), format!("{db_s:+.0} db/s"))
    }

    fn shape(&self) -> Shape {
        Shape { size: self.size, decay: self.decay, length: self.length }
    }
}

/// The reshaped level (dB) at time `t` (s) of a response with levels `env` over `seconds`.
pub fn level_at(env: &[f32], seconds: f32, shape: Shape, t: f32) -> Option<f32> {
    let stretch = shape.stretch();
    if t > shape.length || env.is_empty() {
        return None;
    }
    let src = t / stretch;
    if src >= seconds {
        return None;
    }
    let bin = ((src / seconds) * env.len() as f32) as usize;
    let base = env.get(bin.min(env.len() - 1)).copied()?;
    // The decay's slope in dB (an amplitude slope of k per second), at most +12 dB.
    let tilt = (-shape.slope() * t * 20.0 * std::f32::consts::LOG10_E).min(12.0);
    Some(base + tilt)
}

/// The time the pad's width spans: twice the response (its largest size), at most 24 s.
pub fn span(seconds: f32) -> f32 {
    (2.0 * seconds).clamp(0.1, 24.0)
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.size, self.decay)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let hot = state.hot();
        let fl = field(size);
        draw_plate(&mut f, size, hot);
        // Faint 10 dB lines.
        for k in 1..6 {
            let y = (fl.y + fl.height * k as f32 / 6.0).round() + 0.5;
            f.stroke(&Path::line(Point::new(fl.x, y), Point::new(fl.x + fl.width, y)), Stroke::default().with_width(1.0).with_color(ink(9)));
        }
        let shape = self.shape();
        if let Some((env, seconds)) = &self.envelope {
            let span = span(*seconds);
            let cols = fl.width.max(1.0) as usize;
            let y_of = |db: f32| fl.y + fl.height * (-db.min(0.0) / RANGE_DB).min(1.0);
            let pts: Vec<Point> = (0..cols)
                .map_while(|i| {
                    let t = span * i as f32 / cols as f32;
                    level_at(env, *seconds, shape, t).map(|db| Point::new(fl.x + i as f32, y_of(db)))
                })
                .collect();
            if let (Some(first), Some(last)) = (pts.first(), pts.last()) {
                let bottom = fl.y + fl.height;
                let area = Path::new(|b| {
                    b.move_to(Point::new(first.x, bottom));
                    pts.iter().for_each(|p| b.line_to(*p));
                    b.line_to(Point::new(last.x, bottom));
                    b.close();
                });
                f.fill(&area, theme::pad_helper_at(0.3));
                let line = Path::new(|b| {
                    b.move_to(*first);
                    pts.iter().skip(1).for_each(|p| b.line_to(*p));
                });
                f.stroke(&line, Stroke::default().with_width(1.0).with_color(theme::pad_helper()));
            }
        }
        draw_axes(&mut f, size, ["longer", "shorter", "small", "large"]);
        finish(f, renderer, cursor.position_in(bounds), fl, puck_at(size, (self.size, self.decay)), state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, puck_at(bounds.size(), (self.size, self.decay)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shape_stretches_tilts_and_stops_at_the_length() {
        let env = vec![0.0, -10.0, -20.0, -30.0];
        let mid = Shape { size: 0.5, decay: 0.5, length: 12.0 };
        assert_eq!(level_at(&env, 2.0, mid, 0.6), Some(-10.0));
        assert_eq!(level_at(&env, 2.0, mid, 2.1), None, "past its end");
        let big = Shape { size: 1.0, ..mid };
        assert_eq!(level_at(&env, 2.0, big, 1.2), Some(-10.0), "twice as long");
        assert!(level_at(&env, 2.0, big, 3.9).is_some());
        let short = Shape { decay: 0.0, ..mid };
        assert!(level_at(&env, 2.0, short, 1.0).unwrap() < -20.0 - 40.0, "tilted down");
        let long = Shape { decay: 1.0, ..mid };
        assert_eq!(level_at(&env, 2.0, long, 1.9), Some(-30.0 + 12.0), "at most +12 dB");
        assert_eq!(level_at(&env, 2.0, Shape { length: 0.5, ..mid }, 0.6), None, "cut");
        assert_eq!(span(3.0), 6.0);
    }
}
