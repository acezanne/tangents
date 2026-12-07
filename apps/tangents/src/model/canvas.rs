//! Canvas geometry: where beats and scale degrees are on screen, and back.
//!
//! Time runs on the shared [`Viewport`] (so the canvas lines up with the drums and the lane);
//! pitch is one evenly spaced horizontal line per scale degree, higher degrees higher up. The
//! canvas spans [`OCTAVES_BELOW`] octaves under degree 0 (the root in octave 3) to
//! [`OCTAVES_ABOVE`] over it and scrolls vertically; the bar ruler sits on top as in the piano roll.

use crate::model::notes::RULER_H;
use crate::model::shapes::Pt;
use crate::model::viewport::{GUTTER, Viewport};

pub const OCTAVES_BELOW: i64 = 3;
pub const OCTAVES_ABOVE: i64 = 4;
/// Room above the top line and below the bottom one.
pub const PAD: f32 = 10.0;
/// How near (points) the pointer must be to a shape's path to pick it.
pub const HIT_TOL: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasView {
    pub vp: Viewport,
    pub scroll_y: f32,
    /// Distance between pitch lines.
    pub row_h: f32,
    /// Degrees per octave of the current scale.
    pub degrees: i64,
}

impl CanvasView {
    pub fn top(&self) -> i64 {
        OCTAVES_ABOVE * self.degrees.max(1)
    }

    pub fn bottom(&self) -> i64 {
        -OCTAVES_BELOW * self.degrees.max(1)
    }

    pub fn y_of(&self, d: f64) -> f32 {
        RULER_H + PAD + (self.top() as f64 - d) as f32 * self.row_h - self.scroll_y
    }

    pub fn d_at(&self, y: f32) -> f64 {
        self.top() as f64 - f64::from((y - RULER_H - PAD + self.scroll_y) / self.row_h)
    }

    pub fn x_of(&self, t: f64) -> f32 {
        GUTTER + t as f32 * self.vp.px_per_beat - self.vp.scroll_x
    }

    pub fn t_at(&self, x: f32) -> f64 {
        f64::from((x - GUTTER + self.vp.scroll_x) / self.vp.px_per_beat)
    }

    pub fn to_screen(self, p: Pt) -> (f32, f32) {
        (self.x_of(p.t), self.y_of(p.d))
    }

    pub fn to_pt(self, x: f32, y: f32) -> Pt {
        Pt::new(self.t_at(x), self.d_at(y))
    }

    fn content_h(&self) -> f32 {
        (self.top() - self.bottom()) as f32 * self.row_h + 2.0 * PAD
    }

    pub fn max_scroll_y(&self, view_h: f32) -> f32 {
        (self.content_h() - (view_h - RULER_H).max(0.0)).max(0.0)
    }

    /// The scroll that centres degrees `lo..=hi` in a canvas `view_h` tall.
    pub fn centred_on(&self, lo: f64, hi: f64, view_h: f32) -> f32 {
        let vis = (view_h - RULER_H).max(0.0);
        let mid = (self.top() as f64 - (lo + hi) / 2.0) as f32 * self.row_h + PAD;
        (mid - vis / 2.0).clamp(0.0, self.max_scroll_y(view_h))
    }
}

/// The line spacing: about three octaves of the scale in the visible height (only roots, fifths
/// and fourths are drawn, so lines can sit close), within comfortable limits.
pub fn row_h_for(view_h: f32, degrees: i64) -> f32 {
    let rows = 3.0 * degrees.max(1) as f32;
    ((view_h - RULER_H - 2.0 * PAD).max(1.0) / rows).clamp(6.0, 24.0)
}

/// `p` on the nearest grid line (`step` beats) and pitch line.
pub fn snapped(p: Pt, step: f64) -> Pt {
    let step = if step > 0.0 { step } else { 1.0 };
    Pt::new((p.t / step).round() * step, p.d.round())
}

#[cfg(test)]
mod tests {
    use super::{CanvasView, row_h_for, snapped};
    use crate::model::shapes::Pt;
    use crate::model::viewport::Viewport;

    fn view() -> CanvasView {
        CanvasView { vp: Viewport { px_per_beat: 128.0, scroll_x: 10.0 }, scroll_y: 40.0, row_h: 12.0, degrees: 7 }
    }

    #[test]
    fn screen_and_canvas_space_are_inverse() {
        let v = view();
        for p in [Pt::new(0.0, 0.0), Pt::new(1.5, -3.25), Pt::new(7.0, 20.0)] {
            let (x, y) = v.to_screen(p);
            let q = v.to_pt(x, y);
            assert!((q.t - p.t).abs() < 1e-4 && (q.d - p.d).abs() < 1e-4);
        }
        assert!(v.y_of(1.0) < v.y_of(0.0), "higher degrees are higher up");
    }

    #[test]
    fn scrolling_and_centring_stay_inside() {
        let v = view();
        let max = v.max_scroll_y(200.0);
        assert!(max > 0.0);
        let c = v.centred_on(0.0, 7.0, 200.0);
        assert!((0.0..=max).contains(&c));
        let centred = CanvasView { scroll_y: c, ..v };
        assert!((centred.y_of(3.5) - (22.0 + (200.0 - 22.0) / 2.0)).abs() < 1.0);
        assert!(row_h_for(200.0, 7) >= 6.0 && row_h_for(2000.0, 5) <= 24.0);
    }

    #[test]
    fn snapping_goes_to_the_nearest_grid_and_pitch_line() {
        assert_eq!(snapped(Pt::new(0.37, 2.6), 0.25), Pt::new(0.25, 3.0));
        assert_eq!(snapped(Pt::new(-0.1, -0.4), 0.25), Pt::new(-0.0, -0.0));
    }
}
