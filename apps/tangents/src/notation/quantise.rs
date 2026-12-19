//! The grid: per quarter note of the piece, the step onsets snap to (in [`DIV`] units):
//! sixteenths (12), eighth triplets (16) or thirty-seconds (6). The simplest that fits: each
//! candidate's misfit (how far the quarter's onsets are from its points, summed) plus a small
//! cost per onset for the finer or rarer grids, the least wins.

use super::{DIV, Input};

/// Sixteenths, eighth triplets, thirty-seconds: the step, and its cost per onset (DIV units).
const CANDIDATES: [(i64, f64); 3] = [(DIV / 4, 0.0), (DIV / 3, 0.6), (DIV / 8, 1.2)];

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Grid {
    ppq: i64,
    /// Per quarter note: its step.
    steps: Vec<i64>,
}

impl Grid {
    pub(super) fn of(input: &Input) -> Grid {
        let ppq = input.ppq.max(1);
        let last = input.notes.iter().map(|n| (n.start + n.len) / ppq + 1).max().unwrap_or(1).max(1);
        let mut fracs: Vec<Vec<f64>> = vec![Vec::new(); usize::try_from(last).unwrap_or(1)];
        for n in &input.notes {
            let q = n.start.div_euclid(ppq);
            if let Some(f) = usize::try_from(q).ok().and_then(|q| fracs.get_mut(q)) {
                f.push((n.start - q * ppq) as f64 * DIV as f64 / ppq as f64);
            }
        }
        let steps = fracs.iter().map(|f| choose(f)).collect();
        Grid { ppq, steps }
    }

    /// The step of the quarter `q` (from the piece's start).
    pub(super) fn step(&self, q: i64) -> i64 {
        usize::try_from(q).ok().and_then(|q| self.steps.get(q)).copied().unwrap_or(DIV / 4)
    }

    /// The step at `at` (DIV units).
    pub(super) fn step_at(&self, at: i64) -> i64 {
        self.step(at.div_euclid(DIV))
    }

    /// Whether quarter `q` is in eighth triplets.
    pub(super) fn triplet(&self, q: i64) -> bool {
        self.step(q) == DIV / 3
    }

    /// File ticks to DIV units, on the grid of the quarter they fall in.
    pub(super) fn snap(&self, tick: i64) -> i64 {
        let q = tick.div_euclid(self.ppq);
        let frac = (tick - q * self.ppq) as f64 * DIV as f64 / self.ppq as f64;
        let s = self.step(q);
        q * DIV + ((frac / s as f64).round() as i64) * s
    }
}

/// The grid for one quarter's onsets (fractions of the quarter in DIV units).
fn choose(fracs: &[f64]) -> i64 {
    let misfit = |s: i64| fracs.iter().map(|f| (f - (f / s as f64).round() * s as f64).abs()).sum::<f64>();
    CANDIDATES.iter().map(|&(s, cost)| (s, misfit(s) + cost * fracs.len() as f64)).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(DIV / 4, |c| c.0)
}
