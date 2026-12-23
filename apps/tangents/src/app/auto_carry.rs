//! Curves carried along: whatever duplicates notes, hits or shapes in time copies the track's
//! automation of that time with them (every tab, the ones turned off too, and the old timeline
//! lanes): cmd d, copy and paste, autorepeat's fill, a dragged copy. A plain copy at that moment,
//! part of the same undo step, not linked afterwards. (The bars' buttons and "duplicate track"
//! carry them where they are: see `bars`, `duplicate`.)
//!
//! What a copy lays down replaces what was under it. A curve that loops on a cycle of its own, or
//! runs at another speed, plays on as it is: its time is not the arrangement's.

use super::Tangents;
use crate::model::auto_tabs;
use crate::model::bars::scaled_strokes;
use crate::model::curve_span;
use crate::model::matrix::What;
use crate::model::shapes::Shape;
use crate::studio::LaneSpan;
use soundcraft_engine::model::TrackId;

/// A track's automation over a span of time.
#[derive(Clone, Debug, Default)]
pub struct Lifted {
    /// Per tab: what it moves, which of the tabs on that it is, and its strokes.
    curves: Vec<(What, usize, Vec<Shape>)>,
    lanes: Vec<LaneSpan>,
    /// How long (ticks), and in what total its strokes are measured.
    len: i64,
    total: i64,
    /// From the bar line before it (ticks).
    pub off: i64,
}

impl Tangents {
    /// Track `t`'s automation from tick `a` to `b`.
    pub(super) fn autos_lift(&self, t: TrackId, a: i64, b: i64) -> Lifted {
        let total = self.studio.total_ticks().max(1);
        let (a, b) = (a.clamp(0, total), b.clamp(0, total));
        let at = |x: i64| x as f64 / total as f64;
        let mut m = self.projects.meta.matrix.clone();
        let own = auto_tabs::own_curves(&mut m, t.0);
        let mut curves: Vec<(What, usize, Vec<Shape>)> = Vec::new();
        for tab in auto_tabs::tabs_of(&m, t.0) {
            let nth = curves.iter().filter(|c| c.0 == tab.target.what).count();
            let curve = tab.row.and_then(|r| auto_tabs::curve_of(&m, r)).filter(|c| own.contains(c)).and_then(|c| m.curve(c));
            if let Some(c) = curve.filter(|c| !c.strokes.is_empty()) {
                curves.push((tab.target.what, nth, curve_span::copy(&c.strokes, at(a), at(b))));
            }
        }
        let bar = self.studio.ticks_per_bar();
        Lifted { curves, lanes: self.studio.lane_spans(t, a, b), len: b - a, total, off: a - super::note_clip::bar_line(a, bar) }
    }

    /// `x` laid down on track `t` from tick `to` on (on the tabs there that move the same), as
    /// part of the last undo step.
    pub(super) fn autos_lay(&mut self, t: TrackId, to: i64, x: &Lifted) {
        let total = self.studio.total_ticks().max(1);
        if x.len <= 0 || to >= total || to < 0 {
            return;
        }
        self.studio.lay_lanes_quietly(t, to, x.len, &x.lanes);
        let mut m = self.projects.meta.matrix.clone();
        let own = auto_tabs::own_curves(&mut m, t.0);
        let tabs = auto_tabs::tabs_of(&m, t.0);
        let (at, len) = (to as f64 / total as f64, x.len as f64 / total as f64);
        let k = x.total as f64 / total as f64;
        let mut done = Vec::new();
        let mut changed = false;
        for (what, nth, strokes) in &x.curves {
            let Some(curve) = tabs.iter().filter(|y| y.target.what == *what).nth(*nth).and_then(|y| auto_tabs::curve_of(&m, y.row?)) else {
                continue;
            };
            if !own.contains(&curve) || done.contains(&curve) {
                continue;
            }
            done.push(curve);
            if let Some(c) = m.curve_mut(curve)
                && let Some(new) = curve_span::laid(&c.strokes, &scaled_strokes(strokes, k), at, len)
            {
                c.strokes = new;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        self.projects.set_matrix(m);
        let mark = self.new_mark();
        if self.studio.mark_quietly(mark) {
            let r = self.mark_settings("autos", mark);
            self.report(r);
        }
        self.apply_matrix();
    }

    /// Track `t`'s automation of `a..b` (ticks) once more `by` later, as part of the last undo
    /// step; where the copy would reach into `a..b` that stays as it is.
    pub(super) fn autos_carry(&mut self, t: TrackId, a: i64, b: i64, by: i64) {
        let (a, b) = curve_span::outside(a as f64, b as f64, by as f64);
        let (a, b) = (a.round() as i64, b.round() as i64);
        if by == 0 || b <= a {
            return;
        }
        let x = self.autos_lift(t, a, b);
        self.autos_lay(t, a + by, &x);
    }

    /// Autorepeat filled a pattern (from `from` on) `shifts` ticks later each: whole bars, their
    /// automation goes along (a pattern repeated within the bar leaves the curves alone).
    pub(super) fn autos_filled(&mut self, t: TrackId, from: i64, shifts: &[i64]) {
        let mut shifts: Vec<i64> = shifts.iter().copied().filter(|d| *d > 0).collect();
        shifts.sort_unstable();
        shifts.dedup();
        let Some(&len) = shifts.first() else { return };
        let bar = self.studio.ticks_per_bar();
        if len % bar != 0 {
            return;
        }
        let a = super::note_clip::bar_line(from, bar);
        let x = self.autos_lift(t, a, a + len);
        for by in shifts {
            self.autos_lay(t, a + by, &x);
        }
    }

    /// The selected shapes' spans (ticks), by their instruments' tracks.
    pub(super) fn shape_spans(&self, sel: &[usize]) -> Vec<(TrackId, i64, i64)> {
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let insts = self.studio.instruments();
        let mut out: Vec<(TrackId, i64, i64)> = Vec::new();
        for s in sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).filter(|s| !s.mod_curve) {
            let (Some(t), Some((a, b, ..))) = (insts.get(s.inst).map(|i| i.track), s.bounds()) else { continue };
            let (a, b) = ((a * q).round() as i64, (b * q).round() as i64);
            match out.iter_mut().find(|x| x.0 == t) {
                Some(x) => *x = (t, x.1.min(a), x.2.max(b)),
                None => out.push((t, a, b)),
            }
        }
        out
    }

    /// Notes, hits or shapes were copied: the automation of their time with them.
    pub(super) fn autos_copied(&mut self) {
        use crate::state::{Editor, Focus};
        let span = match self.view.focus {
            Focus::Drums => {
                let t = self.studio.drums;
                let hits = self.studio.drum_hits_full(t);
                let sel: Vec<_> = hits.iter().filter(|h| self.view.drum_sel.contains(&(h.0, h.1))).collect();
                sel.iter().map(|h| h.1).min().zip(sel.iter().map(|h| h.1 + h.2).max()).map(|(a, b)| (t, a, b))
            }
            Focus::Notes if self.view.editor == Editor::Canvas => self.shape_spans(&self.view.shape_sel.clone()).first().copied(),
            Focus::Notes | Focus::Roll => {
                let sel = crate::model::notes::resolve(&self.view.selection, &self.notes);
                sel.iter().map(|n| n.start).min().zip(sel.iter().map(|n| n.start + n.length).max()).map(|(a, b)| (self.studio.synth, a, b))
            }
            Focus::Lane | Focus::Autos => None,
        };
        self.autos.notes = span.map(|(t, a, b)| self.autos_lift(t, a, b));
    }

    /// They were pasted on track `t`, the bar line they were counted from at `base`.
    pub(super) fn autos_pasted(&mut self, t: TrackId, base: i64) {
        if let Some(x) = self.autos.notes.take() {
            self.autos_lay(t, base + x.off, &x);
            self.autos.notes = Some(x);
        }
    }
}

#[cfg(test)]
mod tests;
