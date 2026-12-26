//! Progression rows: chords put one after the other in the super matrix window (the app side is
//! `app::super_matrix`), each held for its own length. Rows are alternatives: one plays at a
//! time, looped on its own length. Saved with what they belong to, a project or the piano room.
//!
//! Lengths are in quarter-note beats. A block's right edge dragged goes to a beat of the row
//! ([`resized`]; to a bar line with [`Snap::Bar`], anywhere with [`Snap::Free`]).

use super::chord_params::Own;
use super::chords::{Abs, Pick};
use super::sections::{Sounding, Step};
use serde::{Deserialize, Serialize};

/// A row's name is at most this many characters.
pub const NAME_CHARS: usize = 24;
/// A block's least length, resized freely (beats).
pub const LEAST: f64 = 0.25;
/// The longest a block gets (beats).
pub const MOST: f64 = 256.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub chord: Abs,
    pub beats: f64,
    /// How it comes in, where it does so in its own way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<Own>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Progression {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub blocks: Vec<Block>,
}

/// What a block's edge goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    Beat,
    Bar,
    Free,
}

impl Progression {
    pub fn beats(&self) -> f64 {
        self.blocks.iter().map(|b| b.beats).sum()
    }

    /// Where block `i` begins (beats into the row).
    pub fn start(&self, i: usize) -> f64 {
        self.blocks.iter().take(i).map(|b| b.beats).sum()
    }

    /// The block at `beat` into the row (counted round its loop).
    pub fn block_at(&self, beat: f64) -> Option<usize> {
        let total = self.beats();
        if total <= 0.0 {
            return None;
        }
        let p = beat.rem_euclid(total);
        (0..self.blocks.len()).rev().find(|i| self.start(*i) <= p + 1e-9)
    }

    /// A chord put before place `at`, `beats` long.
    pub fn insert(&mut self, at: usize, chord: Abs, beats: f64) {
        self.blocks.insert(at.min(self.blocks.len()), Block { chord, beats, own: None });
    }

    /// Block `from` to land before place `to` (in the row as it is).
    pub fn shift(&mut self, from: usize, to: usize) {
        if from >= self.blocks.len() {
            return;
        }
        let b = self.blocks.remove(from);
        let to = if to > from { to - 1 } else { to };
        self.blocks.insert(to.min(self.blocks.len()), b);
    }

    /// The row as chord changes in the key of `root` `mode` (a part's steps, a run's).
    pub fn steps(&self, root: u8, mode: &str) -> Vec<Step> {
        let mut at = 0.0;
        let mut out = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            out.push(Step { at, sound: Sounding { pick: Some(Pick::of_abs(b.chord.clone())), root, mode: mode.into(), own: b.own } });
            at += b.beats;
        }
        out
    }
}

/// A block's length when its right edge, `start` + `len` beats into the row, is dragged to `to`:
/// the nearest beat (or bar line) of the row after its start, or just there.
pub fn resized(start: f64, to: f64, beat: f64, bar: f64, snap: Snap) -> f64 {
    let unit = match snap {
        Snap::Free => return (to - start).clamp(LEAST, MOST),
        Snap::Beat => beat.max(LEAST),
        Snap::Bar => bar.max(LEAST),
    };
    let mut end = (to / unit).round() * unit;
    if end <= start + 1e-6 {
        end = ((start + 1e-6) / unit).floor() * unit + unit;
    }
    (end - start).min(MOST)
}

/// The next row's name: "row 1", "row 2" …, the first not taken.
pub fn next_name(rows: &[Progression]) -> String {
    (1..).map(|n| format!("row {n}")).find(|n| !rows.iter().any(|r| r.name == *n)).unwrap_or_default()
}

/// A new, empty row after `rows`.
pub fn new_row(rows: &[Progression]) -> Progression {
    Progression { id: rows.iter().map(|r| r.id).max().unwrap_or(0) + 1, name: next_name(rows), blocks: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::super::chords::Kind;
    use super::*;

    fn c(root: u8) -> Abs {
        Abs { root, kind: Kind::Triad, stack: vec![0, 4, 7], implied: None }
    }

    #[test]
    fn a_row_is_built_reordered_and_read_as_changes() {
        let mut p = new_row(&[]);
        for (i, r) in [0, 5, 7].into_iter().enumerate() {
            p.insert(i, c(r), 4.0);
        }
        p.insert(1, c(9), 2.0);
        let roots = |p: &Progression| p.blocks.iter().map(|b| b.chord.root).collect::<Vec<_>>();
        assert_eq!((roots(&p), p.beats(), p.start(2)), (vec![0, 9, 5, 7], 14.0, 6.0));
        p.shift(0, 4);
        assert_eq!(roots(&p), [9, 5, 7, 0]);
        p.shift(3, 0);
        assert_eq!(roots(&p), [0, 9, 5, 7]);
        p.shift(1, 1);
        p.shift(1, 2);
        assert_eq!(roots(&p), [0, 9, 5, 7], "where it is");
        assert_eq!(p.steps(0, "major").iter().map(|s| s.at).collect::<Vec<_>>(), [0.0, 4.0, 6.0, 10.0]);
        assert_eq!([0.0, 3.9, 4.0, 13.9, 14.0, 19.0].map(|b| p.block_at(b)), [0, 0, 1, 3, 0, 1].map(Some));
        let back: Progression = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        let q = new_row(std::slice::from_ref(&p));
        assert_eq!((q.id, q.name.as_str(), q.block_at(1.0)), (2, "row 2", None));
    }

    #[test]
    fn an_edge_goes_to_the_rows_beats_or_bars_or_anywhere() {
        // From beat 2, 4/4.
        assert_eq!(resized(2.0, 5.3, 1.0, 4.0, Snap::Beat), 3.0);
        assert_eq!(resized(2.0, 5.3, 1.0, 4.0, Snap::Bar), 2.0, "the bar line at 4");
        assert_eq!(resized(2.0, 6.7, 1.0, 4.0, Snap::Bar), 6.0, "at 8");
        assert!((resized(2.0, 5.3, 1.0, 4.0, Snap::Free) - 3.3).abs() < 1e-9);
        // Never to nothing, nor back past its start.
        assert_eq!(resized(2.0, 1.0, 1.0, 4.0, Snap::Beat), 1.0);
        assert_eq!(resized(2.0, 1.0, 1.0, 4.0, Snap::Bar), 2.0);
        assert_eq!(resized(2.0, 1.0, 1.0, 4.0, Snap::Free), LEAST);
        // A block that began off the beat: its end comes back onto it.
        assert_eq!(resized(2.5, 4.2, 1.0, 4.0, Snap::Beat), 1.5);
        // 6/8: eighths, three quarters a bar.
        assert_eq!(resized(0.0, 1.6, 0.5, 3.0, Snap::Beat), 1.5);
    }
}
