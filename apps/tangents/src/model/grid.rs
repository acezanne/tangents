//! The snapping grid: the step new notes and drum hits get, and what moves and resizes snap to.
//!
//! A grid is a number of equal steps per *cycle* (one bar of four beats, 3840 ticks, as in
//! Strudel): 1/16 is 16 steps, 1/8t is 12, and any count from 1 to 67 can be typed in ("1/7",
//! "1/13"...), for euclidean rhythms and other experiments. Most counts do not divide 3840, so
//! step `k` of a cycle is placed at `round(k · 3840 / n)` ticks from the cycle's start, never by
//! adding a step length up: there is no drift, every cycle starts exactly on its bar line, and the
//! cells of an odd grid differ by at most one tick. Everything that needs a step position, length
//! or index asks [`Steps`].
//!
//! New projects are always in 4/4, so a cycle is a bar. A project from before the metre control
//! went away keeps its metre (there is no control for it any more): its grid divides each of its
//! bars ([`Grid::steps_in`]), so steps still start on every bar line.

use soundcraft_time::TICKS_PER_QUARTER;

/// One cycle (a bar of four beats) in ticks.
pub const CYCLE: i64 = TICKS_PER_QUARTER * 4;
/// The most steps a typed-in grid may have.
pub const MAX_STEPS: u32 = 67;

/// One grid value: a note length (`den` = 1 whole, 4 quarter, 16 sixteenth... or any typed-in
/// step count), straight or triplet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Grid {
    pub den: u32,
    pub triplet: bool,
}

/// The values the grid menu offers, as the web prototype does.
pub const GRIDS: [Grid; 8] = [
    Grid { den: 1, triplet: false },
    Grid { den: 2, triplet: false },
    Grid { den: 4, triplet: false },
    Grid { den: 8, triplet: false },
    Grid { den: 16, triplet: false },
    Grid { den: 32, triplet: false },
    Grid { den: 8, triplet: true },
    Grid { den: 16, triplet: true },
];

impl Default for Grid {
    fn default() -> Self {
        Grid { den: 16, triplet: false }
    }
}

impl Grid {
    /// The steps of this grid in a 4/4 cycle.
    #[cfg(test)]
    pub fn steps(self) -> Steps {
        self.steps_in(CYCLE)
    }

    /// The steps of this grid in bars `bar` ticks long.
    pub fn steps_in(self, bar: i64) -> Steps {
        let n = i64::from(self.den.max(1));
        Steps { n: if self.triplet { n * 3 / 2 } else { n }, cycle: bar.max(1) }
    }

    /// The grid of `n` equal steps in `bars` bars: `like` if it has as many, else a listed one,
    /// else 1/n. None when a bar has no whole number of them, or more than a grid may.
    pub fn of_bars(n: u32, bars: u32, like: Grid) -> Option<Grid> {
        let den = n.checked_div(bars).filter(|d| d * bars == n && *d > 0)?;
        let same = |g: &Grid| g.steps_in(CYCLE).n == i64::from(den);
        std::iter::once(like).chain(GRIDS).find(same).or((den <= MAX_STEPS).then_some(Grid { den, triplet: false }))
    }

    /// "1/16", "1/8t", "1/7".
    pub fn label(self) -> String {
        format!("1/{}{}", self.den, if self.triplet { "t" } else { "" })
    }

    /// Reads a [`Grid::label`] (case-insensitive): a listed grid, or "1/n" for n in 1..=67.
    pub fn parse(text: &str) -> Option<Grid> {
        let text = text.trim();
        GRIDS.iter().copied().find(|g| g.label().eq_ignore_ascii_case(text)).or_else(|| typed(text.strip_prefix("1/")?))
    }
}

/// A grid of `text` equal steps per cycle, as typed in the grid menu ("7", " 13 "); none unless a
/// whole number from 1 to 67.
pub fn typed(text: &str) -> Option<Grid> {
    let n: u32 = text.trim().parse().ok()?;
    (1..=MAX_STEPS).contains(&n).then_some(Grid { den: n, triplet: false })
}

/// `n` equal steps per cycle of `cycle` ticks, placed exactly (see the module text).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Steps {
    pub n: i64,
    pub cycle: i64,
}

impl Steps {
    /// `n` steps in a 4/4 cycle.
    pub const fn per_cycle(n: i64) -> Steps {
        Steps { n, cycle: CYCLE }
    }

    fn n(self) -> i64 {
        self.n.max(1)
    }

    /// Where step `k` starts (steps count on across cycles; negative ones before 0).
    pub fn at(self, k: i64) -> i64 {
        let n = self.n();
        let (c, r) = (k.div_euclid(n), k.rem_euclid(n));
        c * self.cycle + (2 * r * self.cycle + n) / (2 * n)
    }

    /// The step containing `t`.
    pub fn index(self, t: i64) -> i64 {
        let n = self.n();
        let mut k = t.div_euclid(self.cycle) * n + (t.rem_euclid(self.cycle) * n) / self.cycle;
        while self.at(k + 1) <= t {
            k += 1;
        }
        while self.at(k) > t {
            k -= 1;
        }
        k
    }

    /// The step line nearest `t`.
    pub fn snap(self, t: i64) -> i64 {
        let k = self.index(t);
        let (a, b) = (self.at(k), self.at(k + 1));
        if t - a < b - t { a } else { b }
    }

    /// Step `k`'s length (it differs by a tick at most from step to step).
    pub fn len(self, k: i64) -> i64 {
        self.at(k + 1) - self.at(k)
    }

    /// A step's length in beats, exactly as a fraction would be (for the canvas, which works in
    /// beats).
    pub fn beats(self) -> f64 {
        self.cycle as f64 / TICKS_PER_QUARTER as f64 / self.n() as f64
    }

    /// About one step in ticks (the shortest of them), for widths and least lengths.
    pub fn nominal(self) -> i64 {
        (self.cycle / self.n()).max(1)
    }

    /// `t` moved by `k` steps: from a step line exactly onto another, otherwise by the distance
    /// between the lines around it (it keeps its place between them).
    pub fn shift(self, t: i64, k: i64) -> i64 {
        let i = self.index(t);
        t + self.at(i + k) - self.at(i)
    }
}

/// Steps crossed going from step `from` to step `to`, without `from`, in travel order; a fast
/// drag paints every cell it passes.
pub fn steps_crossed(from: i64, to: i64) -> Vec<i64> {
    if from <= to { (from + 1..=to).collect() } else { (to..from).rev().collect() }
}

#[cfg(test)]
mod tests {
    use super::{CYCLE, GRIDS, Grid, Steps, steps_crossed, typed};

    #[test]
    fn labels_round_trip_and_triplets_are_shorter() {
        for g in GRIDS {
            assert_eq!(Grid::parse(&g.label()), Some(g));
        }
        let eighth = Grid { den: 8, triplet: false }.steps();
        let triplet = Grid { den: 8, triplet: true }.steps();
        assert_eq!((eighth.len(0), triplet.len(0)), (480, 320));
        assert_eq!(Grid::default().steps().len(5), 240);
        assert_eq!(Grid::parse("1/7"), Some(Grid { den: 7, triplet: false }));
        assert_eq!(Grid { den: 13, triplet: false }.label(), "1/13");
    }

    #[test]
    fn a_count_of_steps_is_the_grid_that_has_them() {
        let g = |den, triplet| Grid { den, triplet };
        let like = g(24, false);
        assert_eq!(Grid::of_bars(64, 4, like), Some(g(16, false)));
        assert_eq!((Grid::of_bars(96, 4, like), Grid::of_bars(96, 4, g(16, true))), (Some(like), Some(g(16, true))));
        assert_eq!((Grid::of_bars(48, 4, like), Grid::of_bars(28, 4, like)), (Some(g(8, true)), Some(g(7, false))));
        assert_eq!((Grid::of_bars(14, 4, like), Grid::of_bars(402, 4, like), Grid::of_bars(0, 4, like)), (None, None, None));
        assert_eq!(Grid::of_bars(400, 4, like), None, "more than a grid may have");
    }

    #[test]
    fn typed_grids_take_whole_numbers_from_1_to_67() {
        assert_eq!(typed(" 7 "), Some(Grid { den: 7, triplet: false }));
        assert_eq!(typed("67").map(|g| g.den), Some(67));
        assert_eq!(typed("1").map(|g| g.den), Some(1));
        for bad in ["0", "68", "-3", "7.5", "", "seven", "1/7"] {
            assert_eq!(typed(bad), None, "{bad:?}");
        }
        assert_eq!(Grid::parse("1/68"), None);
    }

    #[test]
    fn odd_steps_sit_exactly_without_drift() {
        for n in [1, 7, 13, 67] {
            let s = Steps::per_cycle(n);
            assert_eq!(s.at(0), 0);
            assert_eq!(s.at(n), CYCLE, "{n}: the cycle ends on the bar line");
            assert_eq!(s.at(100 * n), 100 * CYCLE, "{n}: no drift after a hundred cycles");
            assert_eq!(s.at(-n), -CYCLE);
            for k in 0..3 * n {
                let want = (k / n) * CYCLE + ((k % n) as f64 * CYCLE as f64 / n as f64).round() as i64;
                assert_eq!(s.at(k), want, "{n} step {k}");
                assert!((s.len(k) - CYCLE / n).abs() <= 1, "steps differ by a tick at most");
                assert_eq!(s.index(s.at(k)), k);
                assert_eq!(s.index(s.at(k + 1) - 1), k);
                assert_eq!(s.snap(s.at(k) + 1), s.at(k));
            }
        }
        let seven = Steps::per_cycle(7);
        assert_eq!((seven.at(1), seven.at(6)), (549, 3291), "the first and last step of a 1/7 cycle");
        assert_eq!(seven.shift(seven.at(2), 3), seven.at(5));
        assert_eq!(seven.shift(seven.at(6), 1), CYCLE, "into the next cycle");
        assert_eq!(Steps::per_cycle(1).snap(1900), 0);
        assert_eq!(Steps::per_cycle(1).snap(1930), CYCLE);
        let waltz = Grid { den: 7, triplet: false }.steps_in(2880);
        assert_eq!((waltz.at(7), waltz.at(14)), (2880, 5760), "a 3/4 project's steps start on its bars");
    }

    #[test]
    fn crossing() {
        assert_eq!(Steps::per_cycle(16).index(-1), -1);
        assert_eq!(steps_crossed(2, 5), vec![3, 4, 5]);
        assert_eq!(steps_crossed(5, 2), vec![4, 3, 2]);
        assert!(steps_crossed(3, 3).is_empty());
    }
}
