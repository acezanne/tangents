//! The loop region: a stretch of the arrangement (ticks) that loops, or that playback ends
//! after, instead of the whole. Set, moved and resized by dragging in the timeline header (see
//! `app::loop_region`); everything outside it is drawn dimmed (see `ui::region`).

/// What a press in the timeline header takes hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// The playhead's handle: scrubs.
    Head,
    /// Nothing there: a click sets the playhead, a drag a new region.
    New,
    Start,
    End,
    /// The bar between the handles: a drag moves the region.
    Body,
}

/// How near a handle of the region is taken, points.
pub const HANDLE_HIT: f32 = 6.0;

/// Where straight-on position `p` is once playback goes round `region` (positions before its
/// end are played through first).
pub fn fold(p: f64, (a, b): (f64, f64)) -> f64 {
    if p < b || b <= a { p } else { a + (p - a).rem_euclid(b - a) }
}

/// `region` within an arrangement `total` long: cut at its end; none where nothing is left.
pub fn within((a, b): (i64, i64), total: i64) -> Option<(i64, i64)> {
    let r = (a.max(0), b.min(total));
    (r.0 < r.1).then_some(r)
}

/// What a press at `x` takes, `low` in the header's lower half (where the region's bar is: its
/// handles and bar come first there, the playhead's handle in the upper half). `region` and
/// `head` are where they are drawn.
pub fn grab(x: f32, low: bool, region: Option<(f32, f32)>, head: Option<f32>, head_hit: f32) -> Grab {
    let on_head = head.is_some_and(|h| (x - h).abs() <= head_hit);
    if on_head && !low {
        return Grab::Head;
    }
    if let Some((a, b)) = region {
        let (da, db) = ((x - a).abs(), (x - b).abs());
        if da.min(db) <= HANDLE_HIT {
            // Both in reach (a narrow region): the nearer, by which side it is on.
            return if da < db || (da <= db && x < a) { Grab::Start } else { Grab::End };
        }
        if low && x > a && x < b {
            return Grab::Body;
        }
    }
    if on_head { Grab::Head } else { Grab::New }
}

/// The region a drag from tick `from` to tick `to` makes of `was` (the region at the press).
/// `snap` puts a tick on the grid, `least` is the shortest a region may be.
pub fn dragged(grab: Grab, was: Option<(i64, i64)>, (from, to): (f64, f64), total: i64, least: i64, snap: impl Fn(f64) -> i64) -> Option<(i64, i64)> {
    let least = least.clamp(1, total.max(1));
    let at = |t: f64| snap(t.clamp(0.0, total as f64)).clamp(0, total);
    match (grab, was) {
        (Grab::Head, _) => was,
        (Grab::New, _) | (_, None) => {
            let (p, q) = (at(from), at(to));
            let (a, b) = (p.min(q), p.max(q));
            if b - a >= least {
                Some((a, b))
            } else if to >= from {
                let a = a.min(total - least);
                Some((a, a + least))
            } else {
                let b = b.max(least);
                Some((b - least, b))
            }
        }
        (Grab::Start, Some((_, b))) => Some((at(to).min(b - least).max(0), b)),
        (Grab::End, Some((a, _))) => Some((a, at(to).max(a + least).min(total))),
        (Grab::Body, Some((a, b))) => {
            let len = b - a;
            let a = snap(a as f64 + to - from).clamp(0, (total - len).max(0));
            Some((a, a + len))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(t: f64) -> i64 {
        (t / 100.0).round() as i64 * 100
    }

    #[test]
    fn drags_make_move_and_resize_on_the_grid_and_off_it() {
        let d = |g, was, ft| dragged(g, was, ft, 1000, 100, grid);
        assert_eq!(d(Grab::New, None, (120.0, 390.0)), Some((100, 400)));
        assert_eq!(d(Grab::New, Some((0, 100)), (390.0, 120.0)), Some((100, 400)), "backwards");
        assert_eq!(d(Grab::New, None, (210.0, 220.0)), Some((200, 300)), "a step at least");
        assert_eq!(d(Grab::New, None, (990.0, 1400.0)), Some((900, 1000)));
        assert_eq!(d(Grab::Start, Some((200, 500)), (200.0, 330.0)), Some((300, 500)));
        assert_eq!(d(Grab::Start, Some((200, 500)), (200.0, 900.0)), Some((400, 500)), "never past the end");
        assert_eq!(d(Grab::End, Some((200, 500)), (500.0, 5000.0)), Some((200, 1000)));
        assert_eq!(d(Grab::Body, Some((200, 500)), (300.0, 410.0)), Some((300, 600)));
        assert_eq!(d(Grab::Body, Some((200, 500)), (300.0, 4000.0)), Some((700, 1000)), "its length kept");
        assert_eq!(dragged(Grab::New, None, (123.0, 377.0), 1000, 10, |t| t.round() as i64), Some((123, 377)), "snap off");
    }

    #[test]
    fn what_a_press_takes() {
        let r = Some((100.0, 200.0));
        assert_eq!(grab(150.0, true, r, None, 7.0), Grab::Body);
        assert_eq!(grab(150.0, false, r, None, 7.0), Grab::New);
        assert_eq!((grab(97.0, true, r, None, 7.0), grab(203.0, false, r, None, 7.0)), (Grab::Start, Grab::End));
        assert_eq!((grab(100.0, false, r, Some(100.0), 7.0), grab(100.0, true, r, Some(100.0), 7.0)), (Grab::Head, Grab::Start));
        assert_eq!((grab(300.0, true, r, Some(300.0), 7.0), grab(300.0, true, None, None, 7.0)), (Grab::Head, Grab::New));
    }

    #[test]
    fn positions_fold_into_the_region_and_a_region_into_its_arrangement() {
        let r = (4.0, 8.0);
        assert_eq!([1.0, 7.0, 8.0, 13.0].map(|p| fold(p, r)), [1.0, 7.0, 4.0, 5.0]);
        assert_eq!((within((2, 9), 5), within((5, 9), 5), within((0, 3), 5)), (Some((2, 5)), None, Some((0, 3))));
    }
}
