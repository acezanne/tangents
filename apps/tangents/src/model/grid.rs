//! The snapping grid: the step new notes and drum hits get, and what moves and resizes snap to.

use soundcraft_time::TICKS_PER_QUARTER;

/// One grid value: a note length (`den` = 1 whole, 4 quarter, 16 sixteenth...), straight or
/// triplet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// The step in ticks.
    pub fn ticks(self) -> i64 {
        let straight = TICKS_PER_QUARTER * 4 / i64::from(self.den.max(1));
        if self.triplet { straight * 2 / 3 } else { straight }
    }

    /// "1/16", "1/8t".
    pub fn label(self) -> String {
        format!("1/{}{}", self.den, if self.triplet { "t" } else { "" })
    }

    /// Reads a [`Grid::label`] (case-insensitive).
    pub fn parse(text: &str) -> Option<Grid> {
        GRIDS.iter().copied().find(|g| g.label().eq_ignore_ascii_case(text.trim()))
    }
}

/// Snaps `t` to the nearest multiple of `step`.
pub fn snap_round(t: i64, step: i64) -> i64 {
    let step = step.max(1);
    (t as f64 / step as f64).round() as i64 * step
}

/// The index of the step containing `t`.
pub fn step_index(t: i64, step: i64) -> i64 {
    t.div_euclid(step.max(1))
}

/// Steps crossed going from step `from` to step `to`, without `from`, in travel order; a fast
/// drag paints every cell it passes.
pub fn steps_crossed(from: i64, to: i64) -> Vec<i64> {
    if from <= to { (from + 1..=to).collect() } else { (to..from).rev().collect() }
}

#[cfg(test)]
mod tests {
    use super::{GRIDS, Grid, snap_round, step_index, steps_crossed};

    #[test]
    fn labels_round_trip_and_triplets_are_shorter() {
        for g in GRIDS {
            assert_eq!(Grid::parse(&g.label()), Some(g));
        }
        let eighth = Grid { den: 8, triplet: false };
        let triplet = Grid { den: 8, triplet: true };
        assert!(triplet.ticks() < eighth.ticks());
        assert_eq!(triplet.ticks() * 3, eighth.ticks() * 2);
        assert!(Grid::default().ticks() < eighth.ticks());
    }

    #[test]
    fn snapping_and_crossing() {
        assert_eq!(snap_round(130, 240), 240);
        assert_eq!(snap_round(110, 240), 0);
        assert_eq!(step_index(-1, 240), -1);
        assert_eq!(steps_crossed(2, 5), vec![3, 4, 5]);
        assert_eq!(steps_crossed(5, 2), vec![4, 3, 2]);
        assert!(steps_crossed(3, 3).is_empty());
    }
}
