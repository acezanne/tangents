//! The horizontal time axis shared by the piano roll and the drum grid (and any lane under them):
//! one zoom and one scroll, so their beats line up.
//!
//! `x = GUTTER + ticks / TICKS_PER_QUARTER * px_per_beat - scroll_x`, in the editor block's own
//! coordinates; the gutter (piano keys, drum names) is the same width in every editor.
//!
//! The editors do not stretch: together they form one block, as wide as the gutter plus the
//! arrangement, with [`TAIL`] room after it for the "+ / − bar" buttons, set in the width
//! available to it ([`Block`]). A short arrangement is centred with empty space around it; one
//! wider than the room stops growing at the full width and scrolls instead.

use soundcraft_time::TICKS_PER_QUARTER;

/// Width of the left gutter: piano keys, drum row names. Time 0 starts right after it.
pub const GUTTER: f32 = 64.0;
/// Room right of the grid, where the "+ bar" and "− bar" buttons live: after the last bar, or
/// pinned at the right edge while the arrangement scrolls.
pub const TAIL: f32 = 64.0;
/// The widest zoom out of an arrangement that fits there; a longer one zooms out until it all
/// shows (see [`floor`]).
pub const MIN_PX_PER_BEAT: f32 = 40.0;
/// Under any zoom out (a zoom read from a file is kept above it).
pub const LEAST_PX_PER_BEAT: f32 = 1e-5;
pub const MAX_PX_PER_BEAT: f32 = 640.0;
/// The opening zoom: a 4/4 bar is 512 points, comfortably wide without filling the window.
pub const DEFAULT_PX_PER_BEAT: f32 = 128.0;
/// A new project's opening zoom: its one 4/4 bar is 725 points, so the drum track's header shows
/// whole (less where that does not fit, see [`Viewport::fitting_to`]).
pub const NEW_PX_PER_BEAT: f32 = 181.25;
/// The scrollbar thumb's shortest length.
pub const MIN_THUMB: f32 = 28.0;

/// Where the editor block sits in the width available to it (between the tool rail and the
/// synth pane), in that space's coordinates. The block is the gutter and the visible grid
/// ([`Block::unit`]: ruler, headers and grids span exactly this), then [`TAIL`] for the bar
/// buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// The gutter's left edge.
    pub left: f32,
    /// The visible grid's width: the whole arrangement, or the room it has when it scrolls.
    pub grid_w: f32,
}

impl Block {
    /// Gutter plus visible grid.
    pub fn unit(&self) -> f32 {
        GUTTER + self.grid_w
    }

    /// The editors' canvases: the unit and the tail after it.
    pub fn width(&self) -> f32 {
        self.unit() + TAIL
    }

    /// A position in the available space, in the block's own coordinates (as the editors'
    /// canvases see it: iced hands them positions relative to their own bounds, which start at
    /// `left`).
    #[cfg(test)]
    pub fn local(&self, x: f32) -> f32 {
        x - self.left
    }
}

/// The widest the grid can be in `avail`: all of it but the gutter and the tail.
pub fn grid_room(avail: f32) -> f32 {
    (avail - GUTTER - TAIL).max(0.0)
}

/// Whether the room is known: before the first layout it is not (see `state::View::avail`).
fn known(avail: f32) -> bool {
    avail < 1e6 && grid_room(avail) > AIR
}

/// The air "fit" leaves right of the arrangement.
pub const AIR: f32 = 8.0;

/// The widest zoom out for an arrangement `beats` quarter notes long in `avail`: the zoom that
/// shows all of it, or [`MIN_PX_PER_BEAT`] when that shows it already.
pub fn floor(beats: f64, avail: f32) -> f32 {
    if !known(avail) || beats <= 0.0 {
        return MIN_PX_PER_BEAT;
    }
    ((f64::from(grid_room(avail) - AIR) / beats) as f32).clamp(LEAST_PX_PER_BEAT, MIN_PX_PER_BEAT)
}

/// [`floor`] of an arrangement in ticks.
pub fn floor_of(total_ticks: i64, avail: f32) -> f32 {
    floor(beats(total_ticks as f64), avail)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Pixels per quarter note.
    pub px_per_beat: f32,
    /// Horizontal scroll in pixels (0 = time 0 at the gutter's edge).
    pub scroll_x: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { px_per_beat: DEFAULT_PX_PER_BEAT, scroll_x: 0.0 }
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

    /// The editor block for an arrangement `total_ticks` long in `avail` points: centred while
    /// it fits with room for the tail on both sides (so the grid itself sits in the middle), then
    /// sliding left to keep its tail in view, then the full width (the grid scrolls).
    ///
    /// The middle of the drawing area (the grid, without the gutter) goes under the window's
    /// centre, where the play button is: `shift` is how far that centre is right of the middle of
    /// `avail` (the rail on the left and the panel on the right differ in width). Where that
    /// would run into the rail or the panel (the tail with the bar buttons included), the block
    /// moves just enough to fit; once it does not fit at all it fills the room and scrolls.
    pub fn block(&self, total_ticks: i64, avail: f32, shift: f32) -> Block {
        let grid_w = self.width_of(total_ticks).min(grid_room(avail));
        let unit = GUTTER + grid_w;
        let centred = avail / 2.0 + shift - GUTTER - grid_w / 2.0;
        let left = centred.min(avail - TAIL - unit).max(0.0);
        Block { left: left.floor(), grid_w }
    }

    /// Whether the arrangement is wider than the room it has in `avail` (and so scrolls).
    pub fn scrolls(&self, total_ticks: i64, avail: f32) -> bool {
        self.max_scroll(total_ticks, avail) > 0.5
    }

    /// The largest scroll for an editor block in `avail` points.
    pub fn max_scroll(&self, total_ticks: i64, avail: f32) -> f32 {
        (self.width_of(total_ticks) - grid_room(avail)).max(0.0)
    }

    /// Keeps the scroll inside the content, and the zoom from going out past the whole of it
    /// (bars removed, a wider window).
    pub fn clamped(mut self, total_ticks: i64, avail: f32) -> Viewport {
        if known(avail) {
            self.px_per_beat = self.px_per_beat.max(floor_of(total_ticks, avail));
        }
        Viewport { scroll_x: self.scroll_x.clamp(0.0, self.max_scroll(total_ticks, avail)), ..self }
    }

    /// The default zoom, less if needed for the whole arrangement to fit in `avail` (with a
    /// little air); scrolled to the start. Run when a project opens: it never zooms in past the
    /// default to fill the width.
    #[cfg(test)]
    pub fn fitting(self, total_ticks: i64, ticks_per_beat: i64, avail: f32) -> Viewport {
        self.fitting_to(total_ticks, ticks_per_beat, avail, DEFAULT_PX_PER_BEAT)
    }

    /// [`Viewport::fitting`] with `top` as the opening zoom.
    pub fn fitting_to(self, total_ticks: i64, ticks_per_beat: i64, avail: f32, top: f32) -> Viewport {
        let beats = total_ticks as f32 / ticks_per_beat.max(1) as f32;
        let room = grid_room(avail) - AIR;
        let ppb = if beats > 0.0 { (room / beats).min(top) } else { self.px_per_beat };
        Viewport { px_per_beat: ppb.clamp(floor_of(total_ticks, avail), MAX_PX_PER_BEAT), scroll_x: 0.0 }
    }

    /// Scrolls by `dx` pixels.
    pub fn scrolled(self, dx: f32, total_ticks: i64, avail: f32) -> Viewport {
        Viewport { scroll_x: self.scroll_x + dx, ..self }.clamped(total_ticks, avail)
    }

    /// Zooms by `factor`, keeping the time under `x` (block coordinates) where it is while the
    /// grid scrolls. While the block is centred there is nothing to scroll: it widens or narrows
    /// around its centre instead, and starts to scroll once it fills the width.
    pub fn zoomed_at(self, x: f32, factor: f32, total_ticks: i64, avail: f32) -> Viewport {
        let anchor = x.max(GUTTER);
        let beat = (anchor - GUTTER + self.scroll_x) / self.px_per_beat;
        let ppb = (self.px_per_beat * factor).clamp(floor_of(total_ticks, avail), MAX_PX_PER_BEAT);
        Viewport { px_per_beat: ppb, scroll_x: beat * ppb - (anchor - GUTTER) }.clamped(total_ticks, avail)
    }

    /// The scrollbar thumb: its offset from the grid's left edge and its length, both within the
    /// visible grid's width; `None` when there is nothing to scroll.
    pub fn thumb(&self, total_ticks: i64, avail: f32) -> Option<(f32, f32)> {
        if !self.scrolls(total_ticks, avail) {
            return None;
        }
        let max = self.max_scroll(total_ticks, avail);
        let track = grid_room(avail);
        let len = (track * track / self.width_of(total_ticks)).clamp(MIN_THUMB.min(track), track);
        Some(((track - len) * (self.scroll_x / max).clamp(0.0, 1.0), len))
    }

    /// The scroll that puts the thumb's left edge at `offset` from the grid's left edge.
    pub fn with_thumb_at(self, offset: f32, total_ticks: i64, avail: f32) -> Viewport {
        let Some((_, len)) = self.thumb(total_ticks, avail) else { return self };
        let travel = (grid_room(avail) - len).max(1.0);
        Viewport { scroll_x: offset / travel * self.max_scroll(total_ticks, avail), ..self }.clamped(total_ticks, avail)
    }

    /// Scrolls just enough that `ticks` is visible (page-wise to the right), as the playhead
    /// follows playback.
    pub fn following(self, ticks: i64, total_ticks: i64, avail: f32) -> Viewport {
        let vis = grid_room(avail);
        if vis <= 0.0 {
            return self;
        }
        let px = self.width_of(ticks) - self.scroll_x;
        if (0.0..=vis - 2.0).contains(&px) {
            return self;
        }
        Viewport { scroll_x: (px + self.scroll_x - 8.0).max(0.0), ..self }.clamped(total_ticks, avail)
    }

    /// How many `unit`s of ticks go by from one line drawn to the next, so that they stay `least`
    /// points apart: a power of two.
    pub fn stride(&self, unit: i64, least: f32) -> i64 {
        let px = self.width_of(unit.max(1));
        let mut every = 1;
        while px * (every as f32) < least && every < 1 << 20 {
            every *= 2;
        }
        every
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
    use super::{DEFAULT_PX_PER_BEAT, GUTTER, MAX_PX_PER_BEAT, MIN_THUMB, TAIL, Viewport, grid_room};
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

    const BAR: i64 = Q * 4;

    #[test]
    fn the_block_is_as_wide_as_the_arrangement_and_centred() {
        let v = Viewport::default();
        let b = v.block(BAR, 1000.0, 0.0);
        assert_eq!(b.grid_w, 4.0 * DEFAULT_PX_PER_BEAT);
        assert_eq!(b.unit(), GUTTER + 512.0);
        assert_eq!(b.width(), b.unit() + TAIL);
        // The grid sits in the middle; gutter and tail hang into the margins.
        assert_eq!(b.left, (500.0 - GUTTER - b.grid_w / 2.0).floor());
        assert!(!v.scrolls(BAR, 1000.0));
        assert!(v.thumb(BAR, 1000.0).is_none());
    }

    #[test]
    fn adding_a_bar_recentres_then_slides_then_scrolls() {
        let v = Viewport::default();
        let avail = 1400.0;
        let one = v.block(BAR, avail, 0.0);
        let two = v.block(2 * BAR, avail, 0.0);
        assert!(two.left < one.left, "wider, so further left");
        assert!((two.left + GUTTER + two.grid_w / 2.0 - avail / 2.0).abs() <= 1.0, "still centred: {two:?}");
        // Too wide to centre with the tail beside it: the tail stays in view.
        let near = v.block(BAR * 2, 1180.0, 0.0);
        assert!(near.left + near.width() <= 1180.0 + 0.01 && near.left > 0.0);
        // Wider than the room: full width, and it scrolls.
        let wide = v.block(BAR * 3, avail, 0.0);
        assert_eq!((wide.left, wide.grid_w), (0.0, grid_room(avail)));
        assert_eq!(wide.width(), avail);
        assert!(v.scrolls(BAR * 3, avail));
        assert_eq!(v.max_scroll(BAR * 3, avail), 3.0 * 512.0 - grid_room(avail));
        // Removing the bar again: back to centred, the scroll clamped away.
        let scrolled = v.scrolled(1e6, BAR * 3, avail);
        assert_eq!(scrolled.clamped(BAR * 2, avail).scroll_x, 0.0);
    }

    #[test]
    fn the_grid_centres_under_the_window_centre_unless_it_would_collide() {
        let v = Viewport::default();
        let avail = 1200.0;
        // The panel open (wider than the rail): the window's centre is right of the room's.
        for shift in [137.0, -11.0] {
            let b = v.block(BAR, avail, shift);
            let mid = b.left + GUTTER + b.grid_w / 2.0;
            assert!((mid - (avail / 2.0 + shift)).abs() <= 1.0, "{shift}: {b:?}");
        }
        // Too far right: it stops with its tail at the panel; too far left: at the rail.
        let right = v.block(BAR, avail, 500.0);
        assert_eq!(right.left + right.width(), avail);
        let left = v.block(BAR, avail, -500.0);
        assert_eq!(left.left, 0.0);
        // Wider than the room: it fills it and scrolls, whatever the shift.
        let wide = v.block(BAR * 4, avail, 137.0);
        assert_eq!((wide.left, wide.width()), (0.0, avail));
    }

    #[test]
    fn pointer_positions_map_to_time_through_the_offset() {
        // The editors' canvases start at the block's left edge: a point in the available space
        // is shifted by it before the viewport converts it to time.
        for (total, avail, scroll) in [(BAR, 1000.0, 0.0), (BAR * 2, 1300.0, 0.0), (BAR * 8, 900.0, 300.0)] {
            let v = Viewport { scroll_x: scroll, ..Viewport::default() }.clamped(total, avail);
            let b = v.block(total, avail, 0.0);
            for t in [0, Q / 2, Q * 3, BAR - 1] {
                let in_avail = b.left + v.x_of(t);
                assert!((v.ticks_at(b.local(in_avail)) - t as f64).abs() < 0.01, "{total} {avail} {t}");
            }
            // The grid's left edge is time 0 at no scroll.
            if v.scroll_x == 0.0 {
                assert!(v.ticks_at(b.local(b.left + GUTTER)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn the_thumb_reflects_and_sets_the_scroll() {
        let avail = 900.0;
        let total = BAR * 4;
        let v = Viewport::default();
        let track = grid_room(avail);
        let (x, len) = v.thumb(total, avail).expect("scrolls");
        assert_eq!(x, 0.0);
        assert!((len - track * track / 2048.0).abs() < 0.01 && len >= MIN_THUMB);
        let end = v.scrolled(1e6, total, avail);
        let (x, len2) = end.thumb(total, avail).expect("scrolls");
        assert!((x + len2 - track).abs() < 0.01, "at the end");
        // Dragging the thumb to the middle scrolls halfway; past the ends clamps.
        let mid = v.with_thumb_at((track - len) / 2.0, total, avail);
        assert!((mid.scroll_x - v.max_scroll(total, avail) / 2.0).abs() < 0.5);
        assert_eq!(v.with_thumb_at(-50.0, total, avail).scroll_x, 0.0);
        assert_eq!(v.with_thumb_at(1e5, total, avail).scroll_x, v.max_scroll(total, avail));
        // A tiny thumb keeps its minimum length.
        let (_, tiny) = Viewport { px_per_beat: MAX_PX_PER_BEAT, scroll_x: 0.0 }.thumb(BAR * 64, avail).expect("scrolls");
        assert_eq!(tiny, MIN_THUMB);
    }

    #[test]
    fn zoom_widens_the_centred_block_until_it_scrolls() {
        let avail = 1000.0;
        let v = Viewport::default();
        // Zooming in a little: still centred, wider, no scroll.
        let a = v.zoomed_at(300.0, 1.2, BAR, avail);
        assert_eq!(a.scroll_x, 0.0);
        assert!(a.block(BAR, avail, 0.0).unit() > v.block(BAR, avail, 0.0).unit());
        // Far in: full width, scrolling, and the time under the cursor stays put.
        let b = v.zoomed_at(300.0, 3.0, BAR, avail);
        assert!(b.scrolls(BAR, avail));
        assert_eq!(b.block(BAR, avail, 0.0).width(), avail);
        let c = b.zoomed_at(400.0, 1.3, BAR, avail);
        assert!((c.ticks_at(400.0) - b.ticks_at(400.0)).abs() < 1.0);
        // Out again: narrower, centred, nothing to scroll.
        let d = c.zoomed_at(400.0, 0.2, BAR, avail);
        assert_eq!(d.scroll_x, 0.0);
        let blk = d.block(BAR, avail, 0.0);
        assert!((blk.left + GUTTER + blk.grid_w / 2.0 - avail / 2.0).abs() <= 1.0);
    }

    #[test]
    fn fitting_never_zooms_in_past_the_default() {
        // One bar in a wide editor area: the default zoom, centred with room around it.
        let v = Viewport { px_per_beat: 300.0, scroll_x: 40.0 }.fitting(BAR, Q, 1200.0);
        assert_eq!(v, Viewport::default());
        // Four bars in the same width: zoomed out to fit, nothing to scroll.
        let f = Viewport::default().fitting(BAR * 4, Q, 1200.0);
        assert!(f.px_per_beat < DEFAULT_PX_PER_BEAT && !f.scrolls(BAR * 4, 1200.0));
        // However long: all of it, under the zoom out a short one stops at.
        let g = Viewport::default().fitting(BAR * 64, Q, 1200.0);
        assert!(g.px_per_beat < super::MIN_PX_PER_BEAT && !g.scrolls(BAR * 64, 1200.0));
    }

    #[test]
    fn zoomed_all_the_way_out_shows_the_whole_arrangement() {
        for avail in [300.0, 960.0, 1440.0] {
            for bars in [1, 16, 64, 999, 100_000] {
                let total = bars * BAR;
                let start = Viewport { scroll_x: 0.0, ..Viewport::default() }.clamped(total, avail);
                for v in [start.zoomed_at(400.0, 1e-9, total, avail), start.fitting(total, Q, avail)] {
                    assert!(v.scroll_x == 0.0 && !v.scrolls(total, avail), "{bars} bars in {avail}: {v:?}");
                    let b = v.block(total, avail, 0.0);
                    assert!(v.x_of(0) == GUTTER && v.x_of(total) <= GUTTER + b.grid_w + 0.5 && b.width() <= avail + 0.5);
                    // The lines thin out: never more than the points can hold.
                    let every = v.stride(BAR, 5.0);
                    assert!(bars / every <= (avail / 5.0) as i64 + 1);
                }
                // Bars added while all the way out: the whole of the longer one is in reach.
                let out = start.zoomed_at(400.0, 1e-9, total, avail).clamped(2 * total, avail).zoomed_at(400.0, 0.4, 2 * total, avail);
                assert!(!out.scrolls(2 * total, avail));
            }
        }
        // Bars removed: no further out than the shorter one needs. No room known yet: as it is.
        let tiny = Viewport { px_per_beat: 0.5, scroll_x: 0.0 };
        assert_eq!(tiny.clamped(BAR * 4, 1200.0).px_per_beat, super::MIN_PX_PER_BEAT);
        assert_eq!(tiny.clamped(BAR * 4, f32::MAX / 4.0).px_per_beat, 0.5);
    }
}
