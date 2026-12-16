//! The toolbar's home button: a small neon squiggle, a miniature of the welcome screen's
//! wordmark (its tube: soft halos under a bright core, the gradient cyan → periwinkle → violet,
//! the ends a little brighter), on the round ground the other round buttons get under the
//! pointer. Drawn in code, cached until its look changes; nothing animates.

use crate::ui::theme::{self, fade};
use crate::ui::wordmark::ink;
use iced::widget::canvas::{self, Cache, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::button;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::cell::Cell;
use std::f32::consts::TAU;

/// The home button, `d` round.
pub fn home<'a, M: Clone + 'a>(d: f32, press: M) -> Element<'a, M> {
    button(canvas::Canvas::new(Squiggle).width(d).height(d)).width(d).height(d).padding(0).style(|_: &Theme, _| button::Style::default()).on_press(press).into()
}

/// The squiggle's points in a box `d` across: a wave of a turn and a half, its swing easing off
/// to the right, centred.
pub fn points(d: f32) -> Vec<Point> {
    const N: usize = 40;
    let (w, h) = (d * 0.62, d * 0.15);
    (0..=N)
        .map(|i| {
            let t = i as f32 / N as f32;
            let swing = h * (1.0 - 0.35 * t);
            Point::new(d / 2.0 - w / 2.0 + w * t, d / 2.0 - swing * (TAU * 1.5 * t).sin())
        })
        .collect()
}

/// Its ink along the line, `t` 0 … 1: cyan into violet (the wordmark's first inks).
pub fn ink_at(t: f32) -> Color {
    ink(0.42 * t.clamp(0.0, 1.0))
}

struct Squiggle;

#[derive(Default)]
struct State {
    pressed: bool,
    cache: Cache,
    key: Cell<Option<u64>>,
}

impl<M> canvas::Program<M> for Squiggle {
    type State = State;

    fn update(&self, state: &mut State, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<M>> {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(bounds) => {
                state.pressed = true;
                Some(canvas::Action::request_redraw())
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                Some(canvas::Action::request_redraw())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let hot = cursor.is_over(bounds);
        let key = u64::from(hot) | u64::from(state.pressed) << 1 | theme::generation() << 8;
        if state.key.get() != Some(key) {
            state.cache.clear();
            state.key.set(Some(key));
        }
        vec![state.cache.draw(renderer, bounds.size(), |f| draw(f, bounds.size(), hot, state.pressed))]
    }
}

fn draw(f: &mut Frame, size: Size, hot: bool, pressed: bool) {
    let d = size.width.min(size.height);
    let c = Point::new(size.width / 2.0, size.height / 2.0);
    if hot {
        f.fill(&Path::circle(c, d / 2.0 - 0.5), if pressed { theme::surface_2() } else { theme::surface() });
    }
    tube(f, &points(d), if hot { 1.4 } else { 1.0 });
}

/// The neon tube along `pts`: soft halos under a bright core, cyan into violet along it, its
/// ends a little brighter; `glow` scales the halos (1: at rest). The home button's squiggle, and
/// the settings' header beside its word.
pub fn tube(f: &mut Frame, pts: &[Point], glow: f32) {
    if pts.len() < 2 {
        return;
    }
    let dark = theme::is_dark();
    let style = |w: f32, col: Color| Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_color(col) };
    // In short runs, each its own ink: the halos first, then the core over them all.
    let runs: Vec<(Path, Color)> = pts
        .windows(2)
        .enumerate()
        .step_by(2)
        .map(|(i, _)| {
            let j = (i + 2).min(pts.len() - 1);
            let col = ink_at((i + j) as f32 / 2.0 / (pts.len() - 1) as f32);
            let col = if dark { col } else { theme::deepen(col) };
            (
                Path::new(|b| {
                    b.move_to(pts[i]);
                    for p in &pts[i + 1..=j] {
                        b.line_to(*p);
                    }
                }),
                col,
            )
        })
        .collect();
    let halos: &[(f32, f32)] = if dark { &[(7.0, 0.06), (4.0, 0.12), (2.4, 0.26)] } else { &[(5.0, 0.07), (3.0, 0.14)] };
    for (w, a) in halos {
        for (p, col) in &runs {
            f.stroke(p, style(*w, fade(*col, (a * glow).min(1.0))));
        }
    }
    for (p, col) in &runs {
        let core = if dark { theme::mix(*col, Color::WHITE, 0.35) } else { *col };
        f.stroke(p, style(if dark { 1.2 } else { 1.5 }, core));
    }
    // The tube's ends a little brighter.
    for (t, p) in [(0.0, pts[0]), (1.0, pts[pts.len() - 1])] {
        let col = if dark { ink_at(t) } else { theme::deepen(ink_at(t)) };
        f.fill(&Path::circle(p, 2.6), fade(col, 0.16));
        f.fill(&Path::circle(p, 1.0), if dark { theme::mix(col, Color::WHITE, 0.6) } else { col });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_squiggle_sits_inside_its_round_and_runs_cyan_into_violet() {
        for d in [24.0, 30.0] {
            let pts = points(d);
            let c = Point::new(d / 2.0, d / 2.0);
            assert!(pts.iter().all(|p| p.distance(c) < d / 2.0 - 2.0), "inside the round with room for its glow");
            // A wave: it crosses its middle line more than twice.
            let crossings = pts.windows(2).filter(|w| (w[0].y - c.y).signum() != (w[1].y - c.y).signum()).count();
            assert!(crossings >= 2, "{crossings}");
        }
        let (a, b) = (ink_at(0.0), ink_at(1.0));
        assert!(a.g > b.g && b.r > a.r, "from cyan to violet: {a:?} {b:?}");
    }
}
