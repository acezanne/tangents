//! The events lane's time axis beyond its clock (pure, unit tested; the app side is
//! `app::events::span`): where the arrangement went round ([`Laps`]) and what of the time
//! nothing happened in is left out of the lane ([`Folds`]).
//!
//! **Laps.** While the song plays, each stretch played straight on remembers where on the
//! capture beats the arrangement began and how long it is: its boundaries are the lines the lane
//! shows, and two of them in a row a complete cycle ([`Laps::last_cycle`]).
//!
//! **Folds.** Idle time is what lies between two passages kept (or after the last one). The rest
//! of the bar a passage ends in and one whole bar after it always stay; what is over, up to the
//! bar the next passage begins in, is a [`Gap`]: hidden unless opened. A gap is always whole
//! bars, so the bars of what is shown stay the bars things were captured in. Only the drawing
//! leaves it out: everything kept has its real capture beat.

use std::collections::VecDeque;

/// Stretches played, remembered.
const RUNS: usize = 128;
/// How far off the boundaries counted before a stretch may be and still be the same (beats), and
/// how late a stretch's first look may come for the cycle it began on to count as complete.
const SAME: f64 = 0.05;
const LATE: f64 = 0.25;

/// A stretch played straight on: capture beats `from` … `to`, the arrangement beginning at
/// `line` and every `len` from there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    from: f64,
    to: f64,
    line: f64,
    len: f64,
}

/// Where the arrangement went round (see the module notes).
#[derive(Clone, Debug, Default)]
pub struct Laps {
    runs: VecDeque<Run>,
    open: bool,
}

impl Laps {
    /// Playing at capture beat `at`, `into` beats into an arrangement (or loop region) of `len`.
    pub fn played(&mut self, at: f64, into: f64, len: f64) {
        let len = len.max(1e-3);
        let line = at - into;
        if let Some(r) = self.runs.back_mut().filter(|_| self.open) {
            let off = (line - r.line) / len;
            if (r.len - len).abs() < 1e-6 && (off - off.round()).abs() * len < SAME {
                r.to = r.to.max(at);
                return;
            }
        }
        self.open = true;
        self.runs.push_back(Run { from: at, to: at, line, len });
        while self.runs.len() > RUNS {
            self.runs.pop_front();
        }
    }

    /// The song stopped: what plays next is another stretch.
    pub fn stopped(&mut self) {
        self.open = false;
    }

    /// Which stretch is the last, and how many cycles it has completed (it changes when one ends).
    pub fn count(&self) -> (u64, i64) {
        self.runs.back().map_or((0, 0), |r| (r.from.to_bits(), ((r.to - r.line) / r.len + 1e-6).floor() as i64))
    }

    /// The longest cycle remembered (beats).
    pub fn longest(&self) -> f64 {
        self.runs.iter().map(|r| r.len).fold(0.0, f64::max)
    }

    /// The boundaries in capture beats `a` … `b` of arrangements longer than `bar`, but those a
    /// stretch began on.
    pub fn lines(&self, a: f64, b: f64, bar: f64) -> Vec<f64> {
        let mut out = Vec::new();
        for r in self.runs.iter().filter(|r| r.len > bar + 1e-6) {
            let (lo, hi) = (a.max(r.from + LATE), b.min(r.to));
            let mut k = ((lo - r.line) / r.len - 1e-9).ceil();
            while r.line + k * r.len <= hi + 1e-9 {
                out.push(r.line + k * r.len);
                k += 1.0;
            }
        }
        out
    }

    /// The last complete cycle beginning at `since` or later that `holds` says yes to.
    pub fn last_cycle(&self, since: f64, holds: impl Fn(f64, f64) -> bool) -> Option<(f64, f64)> {
        for r in self.runs.iter().rev() {
            let mut k = ((r.to - r.line) / r.len + 1e-6).floor();
            loop {
                let (a, b) = (r.line + (k - 1.0) * r.len, r.line + k * r.len);
                if a < r.from - LATE || a < since - 1e-6 {
                    break;
                }
                if holds(a, b) {
                    return Some((a, b));
                }
                k -= 1.0;
            }
        }
        None
    }
}

/// Idle time that may be hidden: capture beats `from` … `to` (endless after the last passage).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub from: f64,
    pub to: f64,
    /// Opened by hand: shown.
    pub open: bool,
}

/// What the lane leaves out (see the module notes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folds {
    pub gaps: Vec<Gap>,
}

impl Folds {
    /// The gaps between the passages `spans` (oldest first) and after the last; those beginning
    /// at one of `open` are shown.
    pub fn of(spans: &[(f64, f64)], bar: f64, open: &[f64]) -> Folds {
        let bar = bar.max(1e-6);
        // The bar line after a passage, and one whole bar.
        let rest = |s: &(f64, f64)| ((s.1 / bar - 1e-9).ceil()).max((s.0 / bar + 1e-9).floor() + 1.0) * bar + bar;
        let next = spans.iter().skip(1).map(|n| (n.0 / bar + 1e-9).floor() * bar).chain(std::iter::once(f64::INFINITY));
        let gaps = spans
            .iter()
            .zip(next)
            .map(|(s, to)| (rest(s), to))
            .filter(|(from, to)| to - from >= bar - 1e-6)
            .map(|(from, to)| Gap { from, to, open: open.iter().any(|o| (o - from).abs() < 1e-6) })
            .collect();
        Folds { gaps }
    }

    fn hidden(&self) -> impl Iterator<Item = &Gap> {
        self.gaps.iter().filter(|g| !g.open)
    }

    /// Where capture beat `at` is shown (inside a hidden gap: where it is folded).
    pub fn shown(&self, at: f64) -> f64 {
        at - self.hidden().take_while(|g| g.from < at).map(|g| at.min(g.to) - g.from).sum::<f64>()
    }

    /// The capture beat shown at `d`; where a gap is folded, its end (`late`) or its beginning.
    pub fn real(&self, d: f64, late: bool) -> f64 {
        let mut at = d;
        for g in self.hidden() {
            if at < g.from - 1e-9 || (!late && at <= g.from + 1e-9) {
                break;
            }
            if g.to.is_infinite() {
                return g.from;
            }
            at += g.to - g.from;
        }
        at
    }

    /// Whether capture beat `at` lies inside a hidden gap.
    pub fn hides(&self, at: f64) -> bool {
        self.hidden().any(|g| at > g.from + 1e-6 && at < g.to - 1e-6)
    }
}

/// Passage `s` joined to the passages `spans` it reaches (less than `gap` of nothing between
/// them), at their end. False: it is older than the last two, all have to be found again.
pub fn join(spans: &mut Vec<(f64, f64)>, s: (f64, f64), gap: f64) -> bool {
    let mut s = s;
    if spans.len() > 1 && s.0 < spans[spans.len() - 1].0 - gap {
        return false;
    }
    while let Some(l) = spans.last().copied() {
        if s.0 - l.1 >= gap {
            break;
        }
        if l.0 - s.1 >= gap {
            return false;
        }
        s = (s.0.min(l.0), s.1.max(l.1));
        spans.pop();
    }
    spans.push(s);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stretch_played_counts_its_boundaries_and_its_last_complete_cycle() {
        let mut l = Laps::default();
        // An arrangement of 8 beats, begun 2 beats in at capture beat 10.
        for i in 0..=200 {
            let at = 10.0 + f64::from(i) * 0.1;
            l.played(at, (at - 8.0).rem_euclid(8.0), 8.0);
        }
        let near = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(near(&l.lines(0.0, 100.0, 4.0), &[16.0, 24.0]), "{:?}", l.lines(0.0, 100.0, 4.0));
        assert!(l.lines(0.0, 100.0, 8.0).is_empty(), "one bar long: no lines");
        let c = l.last_cycle(0.0, |_, _| true).unwrap();
        assert!((c.0 - 16.0).abs() < 1e-6 && (c.1 - 24.0).abs() < 1e-6, "the one begun at 24 is not complete: {c:?}");
        assert!(l.last_cycle(0.0, |a, _| a < 10.0).is_none(), "nor the one it began in the middle of");
        assert!(l.last_cycle(20.0, |_, _| true).is_none());
        // Stopped and played again at the same place in the bar: another stretch.
        l.stopped();
        l.played(32.0, 0.0, 8.0);
        l.played(39.0, 7.0, 8.0);
        assert!((l.last_cycle(0.0, |_, _| true).unwrap().0 - 16.0).abs() < 1e-6);
        l.played(40.0, 0.0, 8.0);
        assert!((l.last_cycle(0.0, |_, _| true).unwrap().0 - 32.0).abs() < 1e-6);
    }

    #[test]
    fn idle_time_folds_to_a_whole_bar_and_what_is_shown_maps_back() {
        let spans = [(0.0, 5.0), (12.0, 12.0), (50.0, 51.0)];
        let f = Folds::of(&spans, 4.0, &[]);
        // After 5: the bar to 8, a whole bar to 12, where the next begins: nothing to hide.
        // After 12: its bar to 16, a whole one to 20; the next begins in the bar from 48.
        assert_eq!(f.gaps, [Gap { from: 20.0, to: 48.0, open: false }, Gap { from: 56.0, to: f64::INFINITY, open: false }]);
        assert_eq!((f.shown(19.0), f.shown(30.0), f.shown(50.0)), (19.0, 20.0, 22.0));
        assert_eq!(f.shown(500.0), 28.0, "nothing new: it stands still");
        assert_eq!((f.real(20.0, false), f.real(20.0, true), f.real(22.0, true)), (20.0, 48.0, 50.0));
        assert_eq!(f.real(40.0, true), 56.0);
        assert!(f.hides(30.0) && !f.hides(48.0) && !f.hides(20.0));
        // Opened: shown, the others as they were.
        let f = Folds::of(&spans, 4.0, &[20.0]);
        assert_eq!((f.shown(30.0), f.shown(50.0), f.shown(500.0)), (30.0, 50.0, 56.0));
    }

    #[test]
    fn passages_grow_at_their_end() {
        let mut s = vec![(0.0, 2.0), (10.0, 11.0)];
        assert!(join(&mut s, (12.0, 13.0), 4.0));
        assert_eq!(s, [(0.0, 2.0), (10.0, 13.0)]);
        assert!(join(&mut s, (30.0, 30.0), 4.0));
        assert_eq!(s.len(), 3);
        assert!(!join(&mut s, (5.0, 5.0), 4.0), "older than the last");
    }
}
