//! The loop region as drawn (see `model::region`): a thin bar with two end handles in the
//! timeline header, and everything outside it dimmed in every editor that shows time, all by
//! the one factor ([`DIM`]). Drawing only: what is dimmed is edited as ever.

use crate::model::notes::RULER_H;
use crate::model::viewport::GUTTER;
use crate::ui::theme::{self, fade};
use crate::ui::timeline::{self, Time, rounded};
use iced::widget::canvas::Frame;
use iced::{Point, Rectangle, Size};

/// How much is left of what lies outside the region (the background takes the rest).
pub const DIM: f32 = 0.35;

/// The bar's thickness, and a handle's height and width.
const BAR_H: f32 = 2.0;
const HANDLE: (f32, f32) = (3.0, 10.0);

/// The visible stretches outside `t`'s region, left and right of it (from, to; none without a
/// region).
pub fn outside(t: &Time, width: f32) -> Vec<(f32, f32)> {
    let Some((a, b)) = t.region else { return Vec::new() };
    let (left, right) = (GUTTER, timeline::right(width).min(t.vp.x_of(t.total)));
    [(left, t.vp.x_of(a).min(right)), (t.vp.x_of(b).max(left), right)].into_iter().filter(|(x0, x1)| x1 > x0).collect()
}

/// Dims what is drawn so far outside the region, from `y0` to `y1`.
pub fn dim(f: &mut Frame, t: &Time, (y0, y1): (f32, f32), width: f32) {
    for (x0, x1) in outside(t, width) {
        f.fill_rectangle(Point::new(x0, y0), Size::new(x1 - x0, (y1 - y0).max(0.0)), fade(theme::background(), 1.0 - DIM));
    }
}

/// The region's bar and handles in the timeline header (fainter while the loop is off).
pub fn bar(f: &mut Frame, t: &Time, width: f32) {
    let Some((a, b)) = t.region else { return };
    let (x0, x1) = (t.vp.x_of(a), t.vp.x_of(b));
    let (left, right) = (GUTTER, timeline::right(width));
    let k = if t.looping { 1.0 } else { 0.5 };
    let y = RULER_H - HANDLE.1 / 2.0 - 1.0;
    let (from, to) = (x0.max(left), x1.min(right));
    if to > from {
        for (grow, alpha) in [(2.0, 0.18), (0.0, 0.9)] {
            let r = Rectangle { x: from, y: y - BAR_H / 2.0 - grow, width: to - from, height: BAR_H + 2.0 * grow };
            f.fill_rectangle(r.position(), r.size(), fade(theme::accent(), alpha * k));
        }
    }
    for x in [x0, x1] {
        if x >= left - 0.5 && x <= right + 0.5 {
            let r = Rectangle { x: x - HANDLE.0 / 2.0, y: y - HANDLE.1 / 2.0, width: HANDLE.0, height: HANDLE.1 };
            rounded(f, r, HANDLE.0 / 2.0, fade(theme::text(), 0.55 + 0.4 * k));
        }
    }
}
