//! Drawing shared by the time-based editors (piano roll, automation lane, drum grid): the
//! graph-paper lines (grid steps, beats, bars), the shade after the arrangement's end, the
//! playhead and the gutter's background. All on the shared [`Viewport`], so the editors line up
//! to the pixel and read as one sheet.

use crate::model::viewport::{GUTTER, Viewport};
use crate::ui::theme;
use iced::widget::canvas::{Frame, Path};
use iced::{Color, Point, Rectangle, Size};
use std::hash::{Hash, Hasher};

/// The musical frame the lines are drawn for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    pub vp: Viewport,
    /// Grid step, beat and bar, in ticks.
    pub step: i64,
    pub beat: i64,
    pub bar: i64,
    pub total: i64,
}

impl Time {
    pub fn hash_into(&self, h: &mut impl Hasher) {
        self.vp.px_per_beat.to_bits().hash(h);
        self.vp.scroll_x.to_bits().hash(h);
        (self.step, self.beat, self.bar, self.total).hash(h);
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

/// The time lines of the graph paper, by rank: grid steps barely there, beats, bars brightest;
/// from the gutter to the end. Each line is drawn once, at its highest rank.
pub fn grid(f: &mut Frame, t: &Time, y0: f32, y1: f32, width: f32) {
    let vp = &t.vp;
    if vp.width_of(t.step) >= 6.0 {
        for i in vp.visible_lines(t.step, GUTTER, width, t.total) {
            let at = i * t.step;
            if at % t.beat != 0 {
                hair_v(f, vp.x_of(at), y0, y1, theme::GRID_STEP);
            }
        }
    }
    if vp.width_of(t.beat) >= 5.0 {
        for i in vp.visible_lines(t.beat, GUTTER, width, t.total) {
            let at = i * t.beat;
            if at % t.bar != 0 {
                hair_v(f, vp.x_of(at), y0, y1, theme::GRID_BEAT);
            }
        }
    }
    for i in vp.visible_lines(t.bar, GUTTER, width, t.total) {
        hair_v(f, vp.x_of(i * t.bar), y0, y1, theme::GRID_BAR);
    }
}

/// Dims everything after the arrangement's end.
pub fn tail(f: &mut Frame, t: &Time, y0: f32, y1: f32, width: f32) {
    let end = t.vp.x_of(t.total).max(GUTTER);
    if end < width {
        f.fill_rectangle(Point::new(end, y0), Size::new(width - end, y1 - y0), theme::TAIL_SHADE);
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

/// The playhead: brighter while playing.
pub fn playhead(f: &mut Frame, t: &Time, head: Head, (y0, y1): (f32, f32), width: f32) {
    let Head { ticks, playing, marker } = head;
    let x = t.vp.x_of(ticks);
    if x < GUTTER - 1.0 || x > width + 1.0 {
        return;
    }
    let c = theme::fade(Color::WHITE, if playing { 0.9 } else { 0.4 });
    vline(f, x, y0, y1, c);
    if marker {
        let x = x.round() + 0.5;
        let tri = Path::new(|b| {
            b.move_to(Point::new(x - 4.5, y0));
            b.line_to(Point::new(x + 4.5, y0));
            b.line_to(Point::new(x, y0 + 5.5));
            b.close();
        });
        f.fill(&tri, c);
    }
}

/// The gutter's background and its hairline edge.
pub fn gutter(f: &mut Frame, y0: f32, y1: f32) {
    f.fill_rectangle(Point::new(0.0, y0), Size::new(GUTTER, y1 - y0), theme::GUTTER_BG);
    hair_v(f, GUTTER - theme::HAIR, y0, y1, theme::GRID_BAR);
}

/// The area right of the gutter.
pub fn body(width: f32, y0: f32, y1: f32) -> Rectangle {
    Rectangle { x: GUTTER, y: y0, width: (width - GUTTER).max(0.0), height: (y1 - y0).max(0.0) }
}

/// A rounded rectangle.
pub fn rounded(f: &mut Frame, r: Rectangle, radius: f32, color: Color) {
    let radius = radius.min(r.height / 2.0).min(r.width / 2.0).max(0.0);
    f.fill(&Path::rounded_rectangle(r.position(), r.size(), radius.into()), color);
}
