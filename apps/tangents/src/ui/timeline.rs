//! Drawing shared by the time-based editors (piano roll, automation lane, drum grid): the
//! graph-paper lines (grid steps, beats, bars), the playhead and the gutter's edge. All on the
//! shared [`Viewport`], so the editors line up to the pixel and read as one sheet.
//!
//! Each editor's canvas is the editor block's width: the gutter, the visible grid, then the
//! [`TAIL`] (bar buttons, else empty). Nothing is drawn for time outside the arrangement: the
//! grid stops at its last bar, and outside it there is only the background.

use crate::model::grid::Steps;
use crate::model::viewport::{GUTTER, TAIL, Viewport};
use crate::ui::theme;
use iced::widget::canvas::{Frame, Path};
use iced::{Color, Point, Rectangle, Size};
use std::hash::{Hash, Hasher};

/// The musical frame the lines are drawn for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    pub vp: Viewport,
    /// The grid's steps (see `model::grid`); beat and bar in ticks.
    pub steps: Steps,
    pub beat: i64,
    pub bar: i64,
    pub total: i64,
    /// The loop region (ticks), and whether the loop is on (see `ui::region`: drawn live, not in
    /// the cached layers).
    pub region: Option<(i64, i64)>,
    pub looping: bool,
}

impl Time {
    pub fn hash_into(&self, h: &mut impl Hasher) {
        self.vp.px_per_beat.to_bits().hash(h);
        self.vp.scroll_x.to_bits().hash(h);
        (self.steps, self.beat, self.bar, self.total).hash(h);
    }
}

/// A vertical hairline snapped to whole pixels.
pub fn vline(f: &mut Frame, x: f32, y0: f32, y1: f32, color: Color) {
    f.fill_rectangle(Point::new(x.round(), y0), Size::new(1.0, y1 - y0), color);
}

pub fn hline(f: &mut Frame, y: f32, x0: f32, x1: f32, color: Color) {
    f.fill_rectangle(Point::new(x0, y.round()), Size::new(x1 - x0, 1.0), color);
}

/// `v` on the half-point grid, where a [`theme::HAIR`] line covers exactly one pixel of a 2×
/// screen.
fn half(v: f32) -> f32 {
    (v * 2.0).round() / 2.0
}

/// A graph-paper line: vertical, [`theme::HAIR`] wide.
pub fn hair_v(f: &mut Frame, x: f32, y0: f32, y1: f32, color: Color) {
    f.fill_rectangle(Point::new(half(x), y0), Size::new(theme::HAIR, y1 - y0), color);
}

/// A graph-paper line: horizontal, [`theme::HAIR`] wide.
pub fn hair_h(f: &mut Frame, y: f32, x0: f32, x1: f32, color: Color) {
    f.fill_rectangle(Point::new(x0, half(y)), Size::new(x1 - x0, theme::HAIR), color);
}

/// The visible grid's right edge in a canvas `width` wide: the tail after it stays empty.
pub fn right(width: f32) -> f32 {
    (width - TAIL).max(GUTTER)
}

/// The time lines of the graph paper over its faint field, by rank: grid steps barely there,
/// beats, bars brightest; from the gutter to the arrangement's end (or the visible grid's right
/// edge, with a bar-rank edge there while it scrolls). Each line is drawn once, at its highest
/// rank.
pub fn grid(f: &mut Frame, t: &Time, y0: f32, y1: f32, width: f32) {
    let vp = &t.vp;
    let width = right(width);
    f.fill_rectangle(Point::new(GUTTER, y0), Size::new(width - GUTTER, y1 - y0), theme::grid_field());
    // Step lines only while they are a few points apart (too dense, they would be a grey wash;
    // snapping stays exact either way). Each is placed exactly, never by adding steps up.
    if vp.width_of(t.steps.nominal()) >= 6.0 {
        let a = t.steps.index(vp.ticks_at(GUTTER).max(0.0) as i64);
        let b = t.steps.index((vp.ticks_at(width).min(t.total as f64)) as i64) + 1;
        for k in a..=b {
            let at = t.steps.at(k);
            if at > t.total {
                break;
            }
            if at % t.beat != 0 {
                hair_v(f, vp.x_of(at), y0, y1, theme::grid_step());
            }
        }
    }
    if vp.width_of(t.beat) >= 5.0 {
        for i in vp.visible_lines(t.beat, GUTTER, width, t.total) {
            let at = i * t.beat;
            if at % t.bar != 0 {
                hair_v(f, vp.x_of(at), y0, y1, theme::grid_beat());
            }
        }
    }
    // Bars too thin to tell apart: every second, fourth … one.
    let bars = t.bar.max(1) * vp.stride(t.bar, 5.0);
    for i in vp.visible_lines(bars, GUTTER, width, t.total) {
        hair_v(f, vp.x_of(i * bars), y0, y1, theme::grid_bar());
    }
    // The end line, or the edge where the scrolled grid is cut off: kept inside the grid.
    let end = vp.x_of(t.total);
    if end > width - 1.0 {
        hair_v(f, width - theme::HAIR, y0, y1, if end > width + 0.5 { theme::grid_beat() } else { theme::grid_bar() });
    }
}

/// Where the playhead is and how it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub ticks: i64,
    pub playing: bool,
    /// A small marker at the top.
    pub marker: bool,
}

/// The playhead's line: faint (the notes lighting up show where it is), a little fainter while
/// playing than parked. Every editor's, the canvas' too. As strong as the look & feel settings say.
pub fn head_line(playing: bool) -> Color {
    head_ink(if playing { 40 } else { 56 })
}

/// The ink of a part of the playhead drawn with `alpha` at the default opacity: fainter below
/// it down to nothing at 0 %, stronger above it up to solid at 100 %.
fn head_ink(alpha: u8) -> Color {
    let (a, d) = (f32::from(alpha) / 255.0, f32::from(crate::model::theme::HEAD_DEFAULT) / 100.0);
    let o = theme::playhead_opacity();
    let a = if o <= d { a * o / d } else { a + (1.0 - a) * (o - d) / (1.0 - d) };
    theme::ink((a * 255.0).round() as u8)
}

/// The playhead's small marker at the top of an editor (in its ruler).
pub fn head_mark() -> Color {
    head_ink(150)
}

/// The playhead (see [`head_line`]), its marker at `y0` if it has one.
/// Drawn only over the visible grid.
pub fn playhead(f: &mut Frame, t: &Time, head: Head, (y0, y1): (f32, f32), width: f32) {
    let Head { ticks, playing, marker } = head;
    let x = t.vp.x_of(ticks);
    if x < GUTTER - 0.5 || x > right(width) + 0.5 || ticks > t.total {
        return;
    }
    vline(f, x, y0, y1, head_line(playing));
    if marker {
        head_marker(f, x, y0);
    }
}

/// Where a loop begins anew (`ticks`, on the arrangement), when it does not begin at the top:
/// a thin line in the track's `color` from `y0` to `y1`, a small flag at its top pointing on
/// (as the start's flag in the part editor, see `ui::part_editor`).
pub fn loop_flag(f: &mut Frame, t: &Time, ticks: i64, (y0, y1): (f32, f32), width: f32, color: Color) {
    let x = t.vp.x_of(ticks);
    if x < GUTTER - 0.5 || x > right(width) + 0.5 || ticks >= t.total {
        return;
    }
    vline(f, x, y0, y1, super::theme::fade(color, 0.55));
    let x = x.round();
    let flag = Path::new(|b| {
        b.move_to(Point::new(x, y0));
        b.line_to(Point::new(x + 6.0, y0 + 4.0));
        b.line_to(Point::new(x, y0 + 8.0));
        b.close();
    });
    f.fill(&flag, color);
}

/// The playhead's marker: a small triangle hanging from `y` at `x`.
pub fn head_marker(f: &mut Frame, x: f32, y: f32) {
    let x = x.round() + 0.5;
    let tri = Path::new(|b| {
        b.move_to(Point::new(x - 4.0, y));
        b.line_to(Point::new(x + 4.0, y));
        b.line_to(Point::new(x, y + 5.0));
        b.close();
    });
    f.fill(&tri, head_mark());
}

/// A note lit as it is heard (`level` 1 at its onset, fading to 0; see `model::playing`): a soft
/// halo in its colour around it, its body brighter, a light edge. Drawn over the note, in an
/// uncached layer. The same on the drum grid and the piano roll.
pub fn lit_note(f: &mut Frame, r: Rectangle, radius: f32, color: Color, level: f32) {
    if level <= 0.0 {
        return;
    }
    lit_pill(f, r, radius, color, level);
    let edge = Path::rounded_rectangle(
        Point::new(r.x + 0.5, r.y + 0.5),
        Size::new((r.width - 1.0).max(0.0), (r.height - 1.0).max(0.0)),
        (radius.min(r.height / 2.0).min(r.width / 2.0) - 0.5).max(0.0).into(),
    );
    f.stroke(&edge, iced::widget::canvas::Stroke::default().with_width(1.0).with_color(theme::fade(theme::text(), 0.55 * level.min(1.0))));
}

/// [`lit_note`] without its edge (the canvas' notes have no outlines).
pub fn lit_pill(f: &mut Frame, r: Rectangle, radius: f32, color: Color, level: f32) {
    if level <= 0.0 {
        return;
    }
    let l = level.min(1.0);
    for (grow, a) in [(3.0, 0.10), (1.5, 0.18)] {
        let halo = Rectangle { x: r.x - grow, y: r.y - grow, width: r.width + 2.0 * grow, height: r.height + 2.0 * grow };
        rounded(f, halo, radius + grow, theme::fade(color, a * l));
    }
    rounded(f, r, radius, theme::fade(theme::flash(color, 0.35), 0.85 * l));
}

/// The gutter's hairline edge (the gutter itself is the background).
pub fn gutter(f: &mut Frame, y0: f32, y1: f32) {
    hair_v(f, GUTTER - theme::HAIR, y0, y1, theme::grid_bar());
}

/// The visible grid: right of the gutter, left of the tail.
pub fn body(width: f32, y0: f32, y1: f32) -> Rectangle {
    Rectangle { x: GUTTER, y: y0, width: right(width) - GUTTER, height: (y1 - y0).max(0.0) }
}

/// A rounded rectangle.
pub fn rounded(f: &mut Frame, r: Rectangle, radius: f32, color: Color) {
    let radius = radius.min(r.height / 2.0).min(r.width / 2.0).max(0.0);
    f.fill(&Path::rounded_rectangle(r.position(), r.size(), radius.into()), color);
}
