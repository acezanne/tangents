//! The arrangement's edge handles (see `app::edge_handles`): a ‖ in the margin left of the grid
//! and one right of it. Dragging one moves that edge of the arrangement across the screen while
//! the other edge stays where it is: the grid's on-screen width changes, which is a zoom in time
//! anchored at the far edge (every lane follows: they share the zoom).
//!
//! In the coordinates of the editors' room (`View::avail`, as `Viewport::block` lays the block
//! out): a beat `b` is at `left + GUTTER + b * px_per_beat - scroll_x`. At the press, each edge's
//! place and the beat there are taken ([`grab`]); while dragging, the near edge's beat goes under
//! the pointer and the far edge's beat stays at its place ([`drag`]): two points fix the zoom and
//! the origin. The origin is then laid out as the block's left (`pin`: held there while the
//! arrangement fits, instead of centred) or as a scroll (when it is wider than its room).
//!
//! Where the layout cannot hold both (the block would leave its room: an arrangement that fits
//! cannot reach past the room's edge, nor start left of it), the near edge stops at the room's
//! edge (the pointer runs on), or (zooming out of an arrangement that was scrolled) the far edge
//! gives way. On release the block settles where it belongs (centred) with a short glide.

use crate::model::viewport::{Block, GUTTER, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT, TAIL, Viewport, grid_room};

/// The narrowest the grid is dragged to (points).
pub const MIN_SPAN: f32 = 24.0;

/// Which edge a handle moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// An edge taken: where the near (dragged) and far edges were and the beats there; whether the
/// arrangement scrolled (was wider than its room).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grab {
    pub side: Side,
    pub near_x: f32,
    pub near_beat: f64,
    pub far_x: f32,
    pub far_beat: f64,
    pub scrolled: bool,
}

/// What a drag lays out: the zoom and scroll, and the block's left edge to hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub vp: Viewport,
    pub left: f32,
}

/// The visible grid's edges (room coordinates) and the beats there, for `block` at `vp`.
pub fn edges(vp: Viewport, block: Block) -> ((f32, f64), (f32, f64)) {
    let lx = block.left + GUTTER;
    let lb = f64::from(vp.scroll_x / vp.px_per_beat);
    let rx = lx + block.grid_w;
    let rb = lb + f64::from(block.grid_w / vp.px_per_beat);
    ((lx, lb), (rx, rb))
}

/// The handle on `side` taken with the view at `vp`, laid out as `block`, in a room `avail`
/// wide for an arrangement `total_beats` long.
pub fn grab(side: Side, vp: Viewport, block: Block, total_beats: f64, avail: f32) -> Grab {
    let ((lx, lb), (rx, rb)) = edges(vp, block);
    let scrolled = total_beats * f64::from(vp.px_per_beat) > f64::from(grid_room(avail)) + 0.5;
    match side {
        Side::Right => Grab { side, near_x: rx, near_beat: rb, far_x: lx, far_beat: lb, scrolled },
        Side::Left => Grab { side, near_x: lx, near_beat: lb, far_x: rx, far_beat: rb, scrolled },
    }
}

/// The view with the pointer moved `dx` from where `g` was taken (see the module notes).
pub fn drag(g: &Grab, dx: f32, total_beats: f64, avail: f32) -> Placed {
    let mut x = g.near_x + dx;
    // An arrangement that fits stays in its room: its near edge stops at the room's edge.
    if !g.scrolled {
        x = match g.side {
            Side::Right => x.min(avail - TAIL),
            Side::Left => x.max(GUTTER),
        };
    }
    let span = match g.side {
        Side::Right => (x - g.far_x).max(MIN_SPAN),
        Side::Left => (g.far_x - x).max(MIN_SPAN),
    };
    let beats = (g.near_beat - g.far_beat).abs().max(1e-6);
    let ppb = (f64::from(span) / beats).clamp(f64::from(MIN_PX_PER_BEAT), f64::from(MAX_PX_PER_BEAT)) as f32;
    // The room x of beat 0 that keeps the far edge's beat at its place.
    let origin = g.far_x - (g.far_beat * f64::from(ppb)) as f32;
    let w = (total_beats * f64::from(ppb)) as f32;
    let room = grid_room(avail);
    if w <= room {
        let most = (avail - TAIL - GUTTER - w).max(0.0);
        Placed { vp: Viewport { px_per_beat: ppb, scroll_x: 0.0 }, left: (origin - GUTTER).clamp(0.0, most) }
    } else {
        Placed { vp: Viewport { px_per_beat: ppb, scroll_x: (GUTTER - origin).clamp(0.0, w - room) }, left: 0.0 }
    }
}

/// The block for `vp` with its left edge held at `left` (an arrangement that fits; one that
/// scrolls fills its room as always).
pub fn pinned(vp: Viewport, total_ticks: i64, avail: f32, shift: f32, left: f32) -> Block {
    let b = vp.block(total_ticks, avail, shift);
    if vp.scrolls(total_ticks, avail) {
        return b;
    }
    let most = (avail - TAIL - b.unit()).max(0.0);
    Block { left: left.clamp(0.0, most), ..b }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_time::TICKS_PER_QUARTER;

    const AVAIL: f32 = 1200.0;
    const BEATS: f64 = 8.0;

    fn ticks(beats: f64) -> i64 {
        (beats * TICKS_PER_QUARTER as f64) as i64
    }

    /// The room x of `beat` once placed.
    fn x_of(p: &Placed, beat: f64) -> f32 {
        p.left + GUTTER + (beat * f64::from(p.vp.px_per_beat)) as f32 - p.vp.scroll_x
    }

    fn centred(ppb: f32) -> (Viewport, Block) {
        let vp = Viewport { px_per_beat: ppb, scroll_x: 0.0 };
        (vp, vp.block(ticks(BEATS), AVAIL, 0.0))
    }

    #[test]
    fn the_right_handle_drags_the_right_edge_and_the_left_edge_stays_on_a_centred_block() {
        let (vp, b) = centred(60.0);
        let g = grab(Side::Right, vp, b, BEATS, AVAIL);
        let ((lx, _), (rx, _)) = edges(vp, b);
        for dx in [-150.0, -50.0, 0.0, 40.0, 120.0] {
            let p = drag(&g, dx, BEATS, AVAIL);
            assert!((x_of(&p, 0.0) - lx).abs() < 0.01, "the left edge stays at {dx}");
            assert!((x_of(&p, BEATS) - (rx + dx)).abs() < 0.01, "the right edge under the pointer at {dx}");
        }
        assert!(drag(&g, 100.0, BEATS, AVAIL).vp.px_per_beat > 60.0, "rightwards zooms in");
        assert!(drag(&g, -100.0, BEATS, AVAIL).vp.px_per_beat < 60.0, "leftwards zooms out");
        // Past the room's edge the grid stops there (the left edge still in place).
        let p = drag(&g, 2000.0, BEATS, AVAIL);
        assert!((x_of(&p, BEATS) - (AVAIL - TAIL)).abs() < 0.01 && (x_of(&p, 0.0) - lx).abs() < 0.01);
    }

    #[test]
    fn the_left_handle_mirrors_it() {
        let (vp, b) = centred(60.0);
        let g = grab(Side::Left, vp, b, BEATS, AVAIL);
        let ((lx, _), (rx, _)) = edges(vp, b);
        for dx in [-150.0, -20.0, 30.0, 100.0] {
            let p = drag(&g, dx, BEATS, AVAIL);
            assert!((x_of(&p, BEATS) - rx).abs() < 0.01, "the right edge stays at {dx}");
            assert!((x_of(&p, 0.0) - (lx + dx)).abs() < 0.01, "the left edge under the pointer at {dx}");
        }
        assert!(drag(&g, -100.0, BEATS, AVAIL).vp.px_per_beat > 60.0, "leftwards widens: zooms in");
        let p = drag(&g, -5000.0, BEATS, AVAIL);
        assert!((x_of(&p, 0.0) - GUTTER).abs() < 0.01, "not left of the room");
    }

    #[test]
    fn a_scrolled_arrangement_keeps_the_far_beat_while_its_scroll_follows() {
        // 8 beats at 300 points a beat: wider than the room, scrolled to beat 2.
        let vp = Viewport { px_per_beat: 300.0, scroll_x: 600.0 };
        let b = vp.block(ticks(BEATS), AVAIL, 0.0);
        assert_eq!(b.left, 0.0);
        let g = grab(Side::Right, vp, b, BEATS, AVAIL);
        assert!(g.scrolled && (g.far_beat - 2.0).abs() < 1e-6);
        for dx in [-300.0, -100.0, 200.0] {
            let p = drag(&g, dx, BEATS, AVAIL);
            assert!((x_of(&p, g.far_beat) - g.far_x).abs() < 0.05, "beat 2 stays at the left edge at {dx}");
            assert!((x_of(&p, g.near_beat) - (g.near_x + dx)).abs() < 0.05, "the right edge's beat under the pointer at {dx}");
        }
    }

    #[test]
    fn a_pinned_block_holds_its_left_edge_while_it_fits() {
        let vp = Viewport { px_per_beat: 50.0, scroll_x: 0.0 };
        let b = pinned(vp, ticks(BEATS), AVAIL, 0.0, 100.0);
        assert_eq!(b.left, 100.0);
        assert_eq!(b.grid_w, 400.0);
        let wide = Viewport { px_per_beat: 400.0, scroll_x: 0.0 };
        assert_eq!(pinned(wide, ticks(BEATS), AVAIL, 0.0, 100.0).left, 0.0, "scrolling: the room filled");
    }
}
