//! Where the plugin wall's tiles go: all of them in the room there is, none scrolled.
//!
//! Each tile wants a size (its editor's own, times what the user made of it). They are packed
//! like masonry, in their order, each as high up as it fits and there as far left as it can; one
//! scale for all of them is taken as large as still lets every tile in, and never above 1: a
//! wall with room to spare shows every editor at the size it wants. A tile's head keeps its
//! height and a tile its least width whatever the scale, so the head's buttons stay usable.

use iced::{Point, Rectangle, Size};

/// The smallest scale tried: under it nothing is readable, and the tiles overflow instead.
pub const LEAST_SCALE: f32 = 0.05;

/// The wall laid out.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// What every tile's wanted size is multiplied by.
    pub scale: f32,
    /// Each tile, head included, in the order given.
    pub tiles: Vec<Rectangle>,
    /// Not every tile is inside the area (too many for it even at the least scale).
    pub over: bool,
}

/// A tile's size at `scale`: the editor under a head of `head`, at least `least_w` wide.
fn tile(want: Size, scale: f32, head: f32, least_w: f32) -> Size {
    Size::new((want.width * scale).max(least_w), want.height * scale + head)
}

/// Where the editor sits in its tile: under the head, centred.
pub fn content(tile: Rectangle, want: Size, scale: f32, head: f32) -> Rectangle {
    let (w, h) = (want.width * scale, want.height * scale);
    Rectangle::new(Point::new((tile.x + (tile.width - w) / 2.0).round(), (tile.y + head).round()), Size::new(w.round(), h.round()))
}

/// Tiles of `sizes` packed into `width`, `gap` between them: each at the lowest skyline it fits
/// on, the leftmost of those. Their places, and how wide and high the whole is; none when a
/// tile is wider than `width`.
fn pack(sizes: &[Size], width: f32, gap: f32) -> Option<(Vec<Point>, Size)> {
    const EPS: f32 = 0.01;
    // The skyline: (from, to, height), left to right. Every tile brings its gap along, and the
    // room is a gap wider, so the last one in a row needs none after it.
    let room = width + gap;
    let mut sky: Vec<(f32, f32, f32)> = vec![(0.0, room, 0.0)];
    let mut at = Vec::with_capacity(sizes.len());
    let mut used = Size::ZERO;
    for s in sizes {
        let (w, h) = (s.width + gap, s.height + gap);
        let mut best: Option<(f32, f32)> = None;
        for &(x, ..) in &sky {
            if x + w > room + EPS {
                break;
            }
            let y = sky.iter().filter(|(a, b, _)| *a < x + w - EPS && *b > x + EPS).map(|s| s.2).fold(0.0, f32::max);
            if best.is_none_or(|(by, _)| y < by - EPS) {
                best = Some((y, x));
            }
        }
        let (y, x) = best?;
        let mut next: Vec<(f32, f32, f32)> = Vec::with_capacity(sky.len() + 2);
        for (a, b, top) in sky {
            if b <= x + EPS || a >= x + w - EPS {
                next.push((a, b, top));
                continue;
            }
            if a < x - EPS {
                next.push((a, x, top));
            }
            if b > x + w + EPS {
                next.push((x + w, b, top));
            }
        }
        next.push((x, x + w, y + h));
        next.sort_by(|p, q| p.0.total_cmp(&q.0));
        sky = next;
        at.push(Point::new(x, y));
        used = Size::new(used.width.max(x + s.width), used.height.max(y + s.height));
    }
    Some((at, used))
}

/// The tiles for editors wanting `wants`, in `area`: `head` over each editor, `gap` between
/// tiles, none narrower than `least_w`. The whole is centred in the area.
pub fn plan(area: Size, wants: &[Size], head: f32, gap: f32, least_w: f32) -> Plan {
    if wants.is_empty() {
        return Plan { scale: 1.0, tiles: Vec::new(), over: false };
    }
    let at = |scale: f32| {
        let sizes: Vec<Size> = wants.iter().map(|w| tile(*w, scale, head, least_w)).collect();
        pack(&sizes, area.width, gap).map(|(at, used)| (sizes, at, used))
    };
    let fits = |scale: f32| at(scale).filter(|(.., used)| used.height <= area.height + 0.5);
    let (scale, found) = match fits(1.0) {
        Some(f) => (1.0, Some(f)),
        None => {
            // The packing's height does not fall evenly with the scale (a tile can drop to
            // another shelf), so halving alone can settle under a scale that fits: the scales
            // are stepped down first, and the search runs between the first that fits and the
            // step above it.
            const STEPS: i32 = 48;
            let step = |i: i32| LEAST_SCALE.powf(i as f32 / STEPS as f32);
            let first = (1..=STEPS).find_map(|i| fits(step(i)).map(|f| (i, f)));
            let (mut lo, mut hi, mut found) = match first {
                Some((i, f)) => (step(i), step(i - 1), Some(f)),
                None => (LEAST_SCALE, LEAST_SCALE, None),
            };
            for _ in 0..12 {
                let mid = (lo + hi) / 2.0;
                match fits(mid) {
                    Some(f) => {
                        (lo, found) = (mid, Some(f));
                    }
                    None => hi = mid,
                }
            }
            (lo, found.or_else(|| fits(LEAST_SCALE)))
        }
    };
    let over = found.is_none();
    // Too many even at the least scale: laid out anyway, from the top, what is over cut off.
    let Some((sizes, at, used)) = found.or_else(|| at(scale)).or_else(|| {
        let sizes: Vec<Size> = wants.iter().map(|w| tile(*w, scale, head, least_w)).collect();
        let at = sizes.iter().scan(0.0, |y, s| Some(Point::new(0.0, std::mem::replace(y, *y + s.height + gap)))).collect();
        Some((sizes, at, area))
    }) else {
        return Plan { scale, tiles: Vec::new(), over: true };
    };
    let shift = (((area.width - used.width) / 2.0).max(0.0).round(), ((area.height - used.height) / 2.0).max(0.0).round());
    let tiles = sizes.iter().zip(&at).map(|(s, p)| Rectangle::new(Point::new(p.x + shift.0, p.y + shift.1), *s)).collect();
    Plan { scale, tiles, over }
}

/// The row of small tiles at the foot (the minimized): `n` of `size`, wrapped into `width`.
/// How high the row is in all, and each tile's place from its top left.
pub fn foot(n: usize, width: f32, size: Size, gap: f32) -> (f32, Vec<Point>) {
    if n == 0 {
        return (0.0, Vec::new());
    }
    let per_row = (((width + gap) / (size.width + gap)).floor() as usize).max(1);
    let rows = n.div_ceil(per_row);
    let at = (0..n).map(|i| Point::new((i % per_row) as f32 * (size.width + gap), (i / per_row) as f32 * (size.height + gap))).collect();
    (rows as f32 * size.height + (rows - 1) as f32 * gap, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: f32 = 24.0;
    const GAP: f32 = 10.0;
    const LEAST: f32 = 150.0;

    fn inside(area: Size, p: &Plan) -> bool {
        p.tiles.iter().all(|t| t.x >= -0.5 && t.y >= -0.5 && t.x + t.width <= area.width + 0.5 && t.y + t.height <= area.height + 0.5)
    }

    fn apart(p: &Plan) -> bool {
        p.tiles.iter().enumerate().all(|(i, a)| p.tiles[i + 1..].iter().all(|b| a.intersection(b).is_none_or(|x| x.width < 0.5 || x.height < 0.5)))
    }

    /// Editors of very different sizes, as a project has them.
    fn mixed(n: usize) -> Vec<Size> {
        let kinds = [(900.0, 600.0), (420.0, 300.0), (640.0, 480.0), (300.0, 520.0), (1100.0, 380.0), (500.0, 500.0)];
        (0..n).map(|i| kinds[i % kinds.len()]).map(|(w, h)| Size::new(w, h)).collect()
    }

    #[test]
    fn every_tile_is_inside_the_area_and_none_overlap() {
        for area in [Size::new(1440.0, 780.0), Size::new(960.0, 480.0), Size::new(2560.0, 1300.0)] {
            for n in 1..=16 {
                let p = plan(area, &mixed(n), HEAD, GAP, LEAST);
                assert_eq!(p.tiles.len(), n);
                assert!(!p.over && inside(area, &p), "{n} in {area:?}: {p:?}");
                assert!(apart(&p), "{n} in {area:?}: {p:?}");
            }
        }
    }

    #[test]
    fn with_room_to_spare_editors_keep_the_size_they_want() {
        let p = plan(Size::new(1440.0, 780.0), &[Size::new(420.0, 300.0), Size::new(500.0, 400.0)], HEAD, GAP, LEAST);
        assert_eq!(p.scale, 1.0);
        assert_eq!(p.tiles[0].size(), Size::new(420.0, 300.0 + HEAD));
    }

    #[test]
    fn a_tile_made_larger_makes_the_others_smaller() {
        let area = Size::new(1440.0, 780.0);
        let mut wants = mixed(6);
        let before = plan(area, &wants, HEAD, GAP, LEAST);
        // (Much larger: packed in their order, a tile a little larger can by luck fit a wall
        // as well as before.)
        wants[1] = Size::new(wants[1].width * 3.0, wants[1].height * 3.0);
        let after = plan(area, &wants, HEAD, GAP, LEAST);
        assert!(after.scale < before.scale);
        assert!(after.tiles[1].width > before.tiles[1].width, "the one grown is larger than it was");
        assert!(after.tiles[0].width < before.tiles[0].width && after.tiles[4].height < before.tiles[4].height);
        assert!(inside(area, &after) && apart(&after));
    }

    #[test]
    fn more_tiles_than_fit_are_said_to_be_over() {
        let p = plan(Size::new(960.0, 300.0), &mixed(60), HEAD, GAP, LEAST);
        assert!(p.over);
        assert_eq!(p.tiles.len(), 60);
    }

    #[test]
    fn the_editor_sits_centred_under_its_tiles_head() {
        let want = Size::new(100.0, 80.0);
        let p = plan(Size::new(800.0, 600.0), &[want], HEAD, GAP, LEAST);
        let c = content(p.tiles[0], want, p.scale, HEAD);
        assert_eq!(c.size(), want);
        assert_eq!(c.y, p.tiles[0].y + HEAD);
        assert_eq!(c.x - p.tiles[0].x, p.tiles[0].x + p.tiles[0].width - c.x - c.width, "a narrow editor under a head of the least width");
    }

    #[test]
    fn the_foot_wraps_its_small_tiles() {
        let (h, at) = foot(7, 500.0, Size::new(160.0, 26.0), 6.0);
        assert_eq!(at.len(), 7);
        assert!(at.iter().all(|p| p.x + 160.0 <= 500.0));
        assert_eq!(h, 3.0 * 26.0 + 2.0 * 6.0);
        assert_eq!(foot(0, 500.0, Size::new(160.0, 26.0), 6.0).0, 0.0);
    }
}
