//! The drum grid's select tool, its geometry: which hit is under the pointer, which hits a
//! marquee takes, and where a move puts the selection (by whole grid steps in time, keeping any
//! hit's place between the lines, and by shown rows; all of it kept inside the arrangement and
//! the rows). A hit is (row, start tick); it is drawn as wide as the grid step it starts in.

use crate::model::drums::{row_at_in, row_top_in};
use crate::model::grid::Steps;
use crate::model::viewport::Viewport;

/// What the drum grid shows, to find hits by points.
#[derive(Clone, Copy, Debug)]
pub struct Layout<'a> {
    pub rows: &'a [usize],
    pub row_h: f32,
    pub vp: Viewport,
    pub steps: Steps,
}

impl Layout<'_> {
    /// Hit `(row, start)`'s extent across: from its start, as wide as its step.
    fn span(&self, start: i64) -> (f32, f32) {
        let w = self.vp.width_of(self.steps.len(self.steps.index(start))).max(3.0);
        let x = self.vp.x_of(start);
        (x, x + w)
    }

    /// The hit under `(x, y)`, if any (the last one drawn there).
    pub fn hit_at(&self, hits: &[(usize, i64)], x: f32, y: f32) -> Option<(usize, i64)> {
        let row = row_at_in(self.rows, y, self.row_h)?;
        hits.iter().rev().copied().find(|&(r, s)| {
            let (x0, x1) = self.span(s);
            r == row && x >= x0 && x < x1
        })
    }

    /// The hits the box with corners `a` and `b` touches.
    pub fn in_box(&self, hits: &[(usize, i64)], a: (f32, f32), b: (f32, f32)) -> Vec<(usize, i64)> {
        let (bx0, bx1, by0, by1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
        hits.iter()
            .copied()
            .filter(|&(r, s)| {
                let Some(top) = row_top_in(self.rows, r, self.row_h) else { return false };
                let (x0, x1) = self.span(s);
                x0 < bx1 && x1 > bx0 && top < by1 && top + self.row_h > by0
            })
            .collect()
    }
}

/// `hits` moved by `dk` grid steps of `steps` and `drow` shown rows (of `rows`, bottom to top),
/// as far as they can go: the whole selection stops at the arrangement's ends (`total` ticks) and
/// at the lowest and highest shown row. Returns the moved hits, in the same order.
pub fn moved(hits: &[(usize, i64)], dk: i64, drow: i64, rows: &[usize], steps: Steps, total: i64) -> Vec<(usize, i64)> {
    let place = |r: usize| rows.iter().position(|x| *x == r).map(|i| i as i64);
    let places: Vec<i64> = hits.iter().filter_map(|h| place(h.0)).collect();
    let (lo, hi) = (places.iter().min().copied().unwrap_or(0), places.iter().max().copied().unwrap_or(0));
    let drow = drow.clamp(-lo, rows.len() as i64 - 1 - hi);
    // The farthest the steps allow: try fewer until every hit stays inside.
    let fits = |k: i64| hits.iter().all(|h| (0..total).contains(&steps.shift(h.1, k)));
    let mut dk = dk;
    while dk != 0 && !fits(dk) {
        dk -= dk.signum();
    }
    hits.iter()
        .map(|&(r, s)| {
            let row = place(r).and_then(|i| usize::try_from(i + drow).ok()).and_then(|i| rows.get(i).copied()).unwrap_or(r);
            (row, steps.shift(s, dk))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Layout, moved};
    use crate::model::grid::Steps;
    use crate::model::viewport::{GUTTER, Viewport};

    fn layout(rows: &[usize]) -> Layout<'_> {
        // 40 points a beat: a sixteenth (240 ticks) is 10 points.
        Layout { rows, row_h: 16.0, vp: Viewport { px_per_beat: 40.0, scroll_x: 0.0 }, steps: Steps::per_cycle(16) }
    }

    #[test]
    fn a_hit_is_found_across_its_step_and_a_box_takes_what_it_touches() {
        let rows: Vec<usize> = (0..14).collect();
        let l = layout(&rows);
        let hits = [(0, 0), (0, 480), (1, 240), (7, 960)];
        // Row 0 is the bottom row: y from 13 * 16.
        let y0 = 13.0 * 16.0 + 4.0;
        assert_eq!(l.hit_at(&hits, GUTTER + 1.0, y0), Some((0, 0)));
        assert_eq!(l.hit_at(&hits, GUTTER + 9.5, y0), Some((0, 0)), "as wide as its step");
        assert_eq!(l.hit_at(&hits, GUTTER + 11.0, y0), None);
        assert_eq!(l.hit_at(&hits, GUTTER + 21.0, y0), Some((0, 480)));
        assert_eq!(l.hit_at(&hits, GUTTER + 1.0, y0 - 16.0), None, "another row");
        // A box over the two lowest rows' first half beat.
        let got = l.in_box(&hits, (GUTTER, 12.0 * 16.0 + 2.0), (GUTTER + 15.0, 14.0 * 16.0));
        assert_eq!(got, vec![(0, 0), (1, 240)]);
        // Hidden rows: the shown ones close up.
        let shown = [0, 7];
        let l = layout(&shown);
        assert_eq!(l.hit_at(&hits, GUTTER + 41.0, 4.0), Some((7, 960)), "the hi-hat is the top shown row");
    }

    #[test]
    fn a_move_goes_by_steps_and_rows_and_stops_at_the_edges() {
        let rows: Vec<usize> = (0..14).collect();
        let s = Steps::per_cycle(16);
        let total = 3840;
        assert_eq!(moved(&[(0, 0), (1, 250)], 2, 1, &rows, s, total), vec![(1, 480), (2, 730)], "off-grid hits keep their place");
        assert_eq!(moved(&[(0, 0), (1, 240)], -1, 0, &rows, s, total), vec![(0, 0), (1, 240)], "no room before the start");
        assert_eq!(moved(&[(12, 3600)], 3, 5, &rows, s, total), vec![(13, 3600)], "to the last row; no room after the end");
        assert_eq!(moved(&[(0, 0), (13, 0)], 0, 1, &rows, s, total), vec![(0, 0), (13, 0)], "the selection moves together");
        // By shown rows when some are hidden.
        assert_eq!(moved(&[(0, 0)], 0, 1, &[0, 7, 9], s, total), vec![(7, 0)]);
    }
}
