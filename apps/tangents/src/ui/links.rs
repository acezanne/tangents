//! Linked copies on the canvas (see `model::link`): from under each linked shape, where its
//! selection box would end, a faint dotted line goes down as far as the aux xy pad is tall and
//! meets the dotted line that connects the copies. On the way sits a pair of scissors: a click
//! cuts that shape out ("unlink"). The lines are only drawn; the scissors alone take the pointer.
//!
//! Copies on several instruments connect the same (the canvas shows every instrument). Where all
//! the others are hidden, the line down ends in a small open ring instead. Copies right on top of
//! each other (a duplicated track) have their lines a little apart, so each has its scissors.
//! Groups near each other run at slightly different heights, their dots out of step.

use crate::model::canvas::CanvasView;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::BOX_PAD;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{Frame, LineDash, Path, Stroke};
use iced::{Color, Point, Rectangle, Size};
use std::collections::BTreeMap;

/// How far under a shape's box its scissors sit: clear of the box's knob, were it below.
const SCISSORS_AT: f32 = 36.0;
/// The scissors' size, and how near the pointer takes them.
const SCISSORS: f32 = 13.0;
const HIT_R: f32 = 8.0;
/// Their stroke.
const THIN: f32 = 1.1;
/// The least between two lines down.
const APART: f32 = 18.0;
/// The groups' connecting lines are this much apart, over so many heights.
const STAGGER: (f32, usize) = (5.0, 4);
/// The open end's ring.
const OPEN_R: f32 = 2.6;

/// One shape's line down: its place in the list, where the line starts, and its scissors (none:
/// the shape is locked).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stem {
    pub shape: usize,
    pub from: Point,
    pub scissors: Option<Point>,
}

/// A group of linked copies as it shows: the shown ones' lines (left to right), the height of the
/// line that connects them, and its place among the groups.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub stems: Vec<Stem>,
    pub y: f32,
    pub nth: usize,
}

/// The groups of `shapes` (as they show) on `view`, a canvas of `size`; `hidden` shapes are left
/// out, those not `usable` have no scissors.
pub fn groups(shapes: &[Shape], view: CanvasView, size: Size, hidden: impl Fn(&Shape) -> bool, usable: impl Fn(&Shape) -> bool) -> Vec<Group> {
    let mut by: BTreeMap<u64, Vec<Stem>> = BTreeMap::new();
    for (i, s) in shapes.iter().enumerate().filter(|(_, s)| s.link != 0 && !hidden(s)) {
        let Some((t0, t1, d0, _)) = s.bounds() else { continue };
        // One that goes round the end: under its part before the end.
        let t1 = if s.wrap && view.wrap > t0 { t1.min(view.wrap) } else { t1 };
        let (x, y) = view.to_screen(Pt::new((t0 + t1) / 2.0, d0));
        let from = Point::new(x, y + BOX_PAD as f32);
        let scissors = usable(s).then_some(from);
        by.entry(s.link).or_default().push(Stem { shape: i, from, scissors });
    }
    laid(by.into_values().collect(), size)
}

/// The groups' lines laid out: those in sight apart from each other, each group's scissors and
/// the height of its connecting line.
fn laid(groups: Vec<Vec<Stem>>, size: Size) -> Vec<Group> {
    let mut seen: Vec<Point> = Vec::new();
    let mut out = Vec::with_capacity(groups.len());
    for (nth, mut stems) in groups.into_iter().enumerate() {
        for s in stems.iter_mut().filter(|s| (0.0..=size.width).contains(&s.from.x)) {
            apart(&mut s.from, &mut seen);
        }
        stems.sort_by(|a, b| a.from.x.total_cmp(&b.from.x));
        let low = stems.iter().map(|s| s.from.y).fold(f32::NEG_INFINITY, f32::max);
        let y = low + crate::ui::xy::HEIGHT + STAGGER.0 * (nth % STAGGER.1) as f32;
        // Kept in sight under shapes near the canvas' lower edge, while there is room for scissors.
        let y = y.min((size.height - 6.0).max(low + 2.0 * SCISSORS));
        for s in &mut stems {
            let room = y - s.from.y;
            let at = Point::new(s.from.x, s.from.y + SCISSORS_AT.min((room - SCISSORS * 0.8).max(room / 2.0)));
            s.scissors = s.scissors.map(|_| at);
        }
        out.push(Group { stems, y, nth });
    }
    out
}

/// A line down from `p` moved clear of those `seen` near it, and one of them from now on.
pub fn apart(p: &mut Point, seen: &mut Vec<Point>) {
    while let Some(o) = seen.iter().find(|o| (o.x - p.x).abs() < APART - 0.5 && (o.y - p.y).abs() < crate::ui::xy::HEIGHT) {
        p.x = o.x + APART;
    }
    seen.push(*p);
}

/// The shape whose scissors are under `p`.
pub fn scissors_at(groups: &[Group], p: Point) -> Option<usize> {
    groups
        .iter()
        .flat_map(|g| &g.stems)
        .filter_map(|s| Some((s.shape, s.scissors?.distance(p))))
        .filter(|(_, d)| *d <= HIT_R)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Where shape `i`'s scissors are.
pub fn scissors_rect(groups: &[Group], i: usize) -> Option<Rectangle> {
    let at = groups.iter().flat_map(|g| &g.stems).find(|s| s.shape == i)?.scissors?;
    Some(Rectangle { x: at.x - SCISSORS / 2.0, y: at.y - SCISSORS / 2.0, width: SCISSORS, height: SCISSORS })
}

/// A connector's colour: the accent for one to find at once (`accent`), else the ink, brighter
/// while `lit`.
pub fn line_ink(accent: bool, lit: bool) -> Color {
    if accent { theme::accent() } else { fade(theme::text(), if lit { 0.5 } else { 0.2 }) }
}

/// Draws `g`, its lines in `line`: its scissors brighter while it is `lit` (a member selected or
/// under the pointer); with scissors (`cut`: the select tool is on), those of shape `hot` under
/// the pointer.
pub fn draw(f: &mut Frame, g: &Group, line: Color, lit: bool, cut: bool, hot: Option<usize>) {
    let dots =
        |c: Color| Stroke { line_dash: LineDash { segments: &[1.0, 3.0], offset: g.nth % 4 }, ..Stroke::default().with_width(1.0).with_color(c) };
    let y = g.y.round() + 0.5;
    for s in &g.stems {
        let x = s.from.x.round() + 0.5;
        let end = if g.stems.len() == 1 { y - OPEN_R } else { y };
        match s.scissors.filter(|_| cut) {
            Some(at) => {
                let gap = SCISSORS / 2.0 + 1.0;
                f.stroke(&Path::line(Point::new(x, s.from.y), Point::new(x, at.y - gap)), dots(line));
                f.stroke(&Path::line(Point::new(x, at.y + gap), Point::new(x, end)), dots(line));
                let on = hot == Some(s.shape);
                let a = if on {
                    1.0
                } else if lit {
                    0.7
                } else {
                    0.24
                };
                icons::draw_weighted(f, Icon::Scissors, Point::new(x, at.y), SCISSORS, fade(theme::text(), a), THIN);
            }
            None => f.stroke(&Path::line(Point::new(x, s.from.y), Point::new(x, end)), dots(line)),
        }
    }
    match g.stems.as_slice() {
        [one] => f.stroke(&Path::circle(Point::new(one.from.x.round() + 0.5, y), OPEN_R), Stroke::default().with_width(1.0).with_color(line)),
        [first, .., last] => f.stroke(&Path::line(Point::new(first.from.x, y), Point::new(last.from.x, y)), dots(line)),
        [] => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stem(shape: usize, x: f32, y: f32) -> Stem {
        Stem { shape, from: Point::new(x, y), scissors: Some(Point::ORIGIN) }
    }

    #[test]
    fn stacked_copies_have_scissors_of_their_own_and_groups_lines_of_their_own() {
        let size = Size::new(800.0, 600.0);
        let g = laid(
            vec![vec![stem(0, 100.0, 200.0), stem(1, 100.0, 200.0), stem(2, 300.0, 180.0)], vec![stem(3, 100.0, 200.0), stem(4, 320.0, 200.0)]],
            size,
        );
        for i in 0..5 {
            let at = g.iter().flat_map(|g| &g.stems).find(|s| s.shape == i).unwrap().scissors.unwrap();
            assert_eq!(scissors_at(&g, at), Some(i));
        }
        assert!(g[0].y > 200.0 && g[0].y != g[1].y);
        // Not the lines: only the scissors.
        assert_eq!(scissors_at(&g, Point::new(200.0, g[0].y)), None);
        // Near the lower edge the lines stay in sight.
        assert!(laid(vec![vec![stem(0, 100.0, 550.0), stem(1, 200.0, 550.0)]], size)[0].y < 600.0);
    }

    #[test]
    fn a_connector_to_find_is_in_the_accent() {
        let same = |a: Color, b: Color| (a.r, a.g, a.b) == (b.r, b.g, b.b);
        for lit in [false, true] {
            assert!(same(line_ink(true, lit), theme::accent()) && same(line_ink(false, lit), theme::text()));
        }
    }
}
