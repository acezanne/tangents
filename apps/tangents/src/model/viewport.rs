//! The horizontal time axis shared by the piano roll and the drum grid (and any lane under them):
//! one zoom and one scroll, so their beats line up.
//!
//! `x = GUTTER + ticks / TICKS_PER_QUARTER * px_per_beat - scroll_x`, in the editor's own
//! coordinates; the gutter (piano keys, drum names) is the same width in every editor.

use soundcraft_time::TICKS_PER_QUARTER;

/// Width of the left gutter: piano keys, drum row names. Time 0 starts right after it.
pub const GUTTER: f32 = 64.0;
/// Room after the last bar, where the "+ bar" button lives.
pub const TAIL: f32 = 96.0;
pub const MIN_PX_PER_BEAT: f32 = 40.0;
pub const MAX_PX_PER_BEAT: f32 = 640.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Pixels per quarter note.
    pub px_per_beat: f32,
    /// Horizontal scroll in pixels (0 = time 0 at the gutter's edge).
    pub scroll_x: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { px_per_beat: 160.0, scroll_x: 0.0 }
    }
}

fn beats(ticks: f64) -> f64 {
    ticks / TICKS_PER_QUARTER as f64
}

impl Viewport {
    pub fn x_of(&self, ticks: i64) -> f32 {
        GUTTER + beats(ticks as f64) as f32 * self.px_per_beat - self.scroll_x
    }

    /// The tick under `x`, unrounded.
    pub fn ticks_at(&self, x: f32) -> f64 {
        f64::from((x - GUTTER + self.scroll_x) / self.px_per_beat) * TICKS_PER_QUARTER as f64
    }

    /// Width in pixels of `ticks`.
    pub fn width_of(&self, ticks: i64) -> f32 {
        beats(ticks as f64) as f32 * self.px_per_beat
    }

    /// Width of the scrollable content: the arrangement plus the tail.
    pub fn content_width(&self, total_ticks: i64) -> f32 {
        self.width_of(total_ticks) + TAIL
    }

    /// The largest scroll for an editor `view_w` wide (gutter included).
    pub fn max_scroll(&self, total_ticks: i64, view_w: f32) -> f32 {
        (self.content_width(total_ticks) - (view_w - GUTTER).max(0.0)).max(0.0)
    }

    /// Keeps the scroll inside the content.
    pub fn clamped(self, total_ticks: i64, view_w: f32) -> Viewport {
        Viewport { scroll_x: self.scroll_x.clamp(0.0, self.max_scroll(total_ticks, view_w)), ..self }
    }

    /// At most the default zoom, less if needed for the whole arrangement and the tail after it
    /// (the "+ bar" control) to fit in `view_w`; scrolled to the start.
    pub fn fitting(self, total_ticks: i64, ticks_per_beat: i64, view_w: f32) -> Viewport {
        let beats = total_ticks as f32 / ticks_per_beat.max(1) as f32;
        let room = view_w - GUTTER - TAIL - 8.0;
        let ppb = if beats > 0.0 { (room / beats).min(Viewport::default().px_per_beat) } else { self.px_per_beat };
        Viewport { px_per_beat: ppb.clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT), scroll_x: 0.0 }
    }

    /// Scrolls by `dx` pixels.
    pub fn scrolled(self, dx: f32, total_ticks: i64, view_w: f32) -> Viewport {
        Viewport { scroll_x: self.scroll_x + dx, ..self }.clamped(total_ticks, view_w)
    }

    /// Zooms by `factor`, keeping the time under `x` where it is.
    pub fn zoomed_at(self, x: f32, factor: f32, total_ticks: i64, view_w: f32) -> Viewport {
        let anchor = x.max(GUTTER);
        let beat = (anchor - GUTTER + self.scroll_x) / self.px_per_beat;
        let ppb = (self.px_per_beat * factor).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
        Viewport { px_per_beat: ppb, scroll_x: beat * ppb - (anchor - GUTTER) }.clamped(total_ticks, view_w)
    }

    /// Scrolls just enough that `ticks` is visible (page-wise to the right), as the playhead
    /// follows playback.
    pub fn following(self, ticks: i64, total_ticks: i64, view_w: f32) -> Viewport {
        let vis = view_w - GUTTER;
        if vis <= 0.0 {
            return self;
        }
        let px = self.width_of(ticks) - self.scroll_x;
        if (0.0..=vis - 2.0).contains(&px) {
            return self;
        }
        Viewport { scroll_x: (px + self.scroll_x - 8.0).max(0.0), ..self }.clamped(total_ticks, view_w)
    }

    /// First and last multiple of `unit` ticks visible between `x0` and `x1`, within the
    /// arrangement.
    pub fn visible_lines(&self, unit: i64, x0: f32, x1: f32, total_ticks: i64) -> std::ops::RangeInclusive<i64> {
        let unit = unit.max(1);
        let a = self.ticks_at(x0).max(0.0);
        let b = self.ticks_at(x1).min(total_ticks as f64);
        let first = (a / unit as f64 - 1e-6).ceil().max(0.0) as i64;
        let last = (b / unit as f64 + 1e-6).floor() as i64;
        first..=last
    }
}

#[cfg(test)]
mod tests {
    use super::{GUTTER, MAX_PX_PER_BEAT, Viewport};
    use soundcraft_time::TICKS_PER_QUARTER as Q;

    #[test]
    fn fitting_shows_the_whole_arrangement_and_its_tail() {
        // Two 4/4 bars at 960 ticks a beat in an 840-point sheet.
        let v = Viewport::default().fitting(8 * 960, 960, 840.0);
        assert!(v.x_of(8 * 960) + super::TAIL <= 840.0);
        assert!(v.px_per_beat > 80.0);
        // A wide window keeps the default zoom.
        assert_eq!(Viewport::default().fitting(8 * 960, 960, 4000.0).px_per_beat, Viewport::default().px_per_beat);
    }

    #[test]
    fn x_and_ticks_are_inverse() {
        let v = Viewport { px_per_beat: 120.0, scroll_x: 37.0 };
        for t in [0, 240, Q * 5 + 17] {
            assert!((v.ticks_at(v.x_of(t)) - t as f64).abs() < 0.01);
        }
        assert_eq!(Viewport::default().x_of(0), GUTTER);
    }

    #[test]
    fn zoom_keeps_the_time_under_the_cursor() {
        let v = Viewport { px_per_beat: 100.0, scroll_x: 50.0 };
        let total = Q * 64;
        let x = 400.0;
        let before = v.ticks_at(x);
        let z = v.zoomed_at(x, 1.7, total, 1000.0);
        assert!(z.px_per_beat > v.px_per_beat);
        assert!((z.ticks_at(x) - before).abs() < 1.0);
        let max = v.zoomed_at(x, 1000.0, total, 1000.0);
        assert!(max.px_per_beat <= MAX_PX_PER_BEAT);
    }

    #[test]
    fn scroll_stays_inside_the_content() {
        let v = Viewport::default();
        let total = Q * 4;
        assert_eq!(v.scrolled(-100.0, total, 800.0).scroll_x, 0.0);
        let far = v.scrolled(1e6, total, 500.0);
        assert!(far.scroll_x > 0.0);
        // The end of the content lines up with the right edge.
        assert!((far.x_of(total) + super::TAIL - 500.0).abs() < 0.5);
        // A short arrangement in a wide view cannot scroll.
        assert_eq!(v.scrolled(500.0, total, 5000.0).scroll_x, 0.0);
    }

    #[test]
    fn following_pages_when_the_playhead_leaves_the_view() {
        let v = Viewport::default();
        let total = Q * 64;
        assert_eq!(v.following(Q, total, 800.0), v, "in view: no scroll");
        let f = v.following(Q * 20, total, 800.0);
        assert!(f.x_of(Q * 20) >= GUTTER && f.x_of(Q * 20) < 800.0);
    }

    #[test]
    fn visible_lines_cover_the_view() {
        let v = Viewport { px_per_beat: 100.0, scroll_x: 150.0 };
        let r = v.visible_lines(Q, GUTTER, GUTTER + 300.0, Q * 16);
        assert_eq!(*r.start(), 2);
        assert_eq!(*r.end(), 4);
    }
}
