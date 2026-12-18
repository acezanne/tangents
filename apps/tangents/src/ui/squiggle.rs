//! A small neon squiggle, a miniature of the welcome screen's wordmark (its tube: soft halos
//! under a bright core, the gradient cyan → periwinkle → violet, the ends a little brighter):
//! the settings' header beside its word. Drawn in code; nothing animates.

use crate::ui::theme::{self, fade};
use crate::ui::wordmark::ink;
use iced::widget::canvas::{Frame, LineCap, LineJoin, Path, Stroke};
use iced::{Color, Point};
use std::f32::consts::TAU;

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

/// The neon tube along `pts`: soft halos under a bright core, cyan into violet along it, its
/// ends a little brighter; `glow` scales the halos (1: at rest). The settings' header beside its
/// word.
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
