//! Live values on canvas shapes: a controller's row on a shape's field (a gamepad's axis, a MIDI
//! CC, a performance pad, the phone…), and the hand on the slider of a shape field the matrix
//! drives (the hand wins while it holds it, as on every other control).
//!
//! **Never the document.** A controller's position is live state: it moves no shape, writes no
//! undo step and leaves the redo steps alone. Its values are laid over what the document plays
//! and rendered as a dry run (the auto-automate preview's path, `shape_targets::preview_render`):
//! the session that makes goes to the player alone.
//!
//! **What shows.** The canvas (and the bound slider's readout, with its driven mark) shows every
//! live shape at the values now, at once, at the UI's tick ([`LiveState::shown`]).
//!
//! **What plays: render-ahead.** The notes follow by a rule that never touches what may already
//! sound. Per live shape the values are kept as steps over base time (the shape's time as drawn,
//! [`Segs`]; each note takes the values at its base start, as under every row). Stopped, a shape
//! rests at the values now (one step from 0). Playing, a new value takes effect only outside the
//! shape's *protected window*: from the playhead (or the start of the earliest note of its
//! instrument sounding there) to the playhead plus [`LOOKAHEAD`], rounded up to the next grid line
//! and pushed on past the end of every note of its instrument starting before it (and, near the
//! arrangement's end, its wrap at the start). Notes starting in the window keep the values they
//! were rendered with; notes after it take the new value; notes already past are rewritten for
//! the next pass. So a note sounding (or about to be handed to the player) is never bent, cut or
//! sent again by a controller.
//!
//! **When it renders.** At most every [`PREVIEW_EVERY`] while a value moves: when a controller has
//! moved by more than [`MOVE_MIN`] of its travel (a stepped field such as steps: when its zone
//! changes, with the matrix's hysteresis, so a count resting on an edge does not flutter), and
//! once more when it settles (its exact value), and when the window has passed an older value
//! entirely. At rest nothing renders and nothing ticks (see `idle_tests`).
//!
//! **The hand.** While a bound slider of a driven shape field is held, the hand's value is the
//! field's, over its rows and controllers, by the same render-ahead. Let go, the rows and
//! controllers drive it again; the slider's drag stays what it was (an undo step setting the
//! shape's own value), as on an engine parameter.
//!
//! **Mixdown.** As for the engine's parameters (a bounce holds a controller's value where it is),
//! a mixdown renders the shapes with each controller at its value now, all along.

use super::Tangents;
use super::shape_targets::PREVIEW_EVERY;
use crate::model::matrix::{self as mx, Link, Standard, What};
use crate::model::shape_xf::{self, Automation, Field};
use std::collections::HashMap;
use std::time::Instant;

/// How far ahead of the playhead (beats) a new live value begins, before the window is rounded
/// up to the grid and past the notes that start in it.
pub const LOOKAHEAD: f64 = 0.25;

/// How far (share of its travel) a controller moves before the notes are rendered again.
pub const MOVE_MIN: f32 = 1.0 / 128.0;

/// The live values on one shape: each controller row's value (its cell, 0 … 1, by row id) and
/// the hand's on its fields (their units).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vals {
    pub rows: Vec<(u64, f32)>,
    pub hand: Vec<(Field, f64)>,
}

impl Vals {
    /// Nothing live: the document's values.
    pub fn is_plain(&self) -> bool {
        self.rows.is_empty() && self.hand.is_empty()
    }
}

/// A shape's live values as steps over base time: from each beat (ascending, the first at 0),
/// until the next.
pub type Segs = Vec<(f64, Vals)>;

#[derive(Debug, Default)]
pub struct LiveState {
    /// Per shape id: the steps what plays was rendered with.
    pub segs: HashMap<u64, Segs>,
    /// Each controller row's value as taken (see [`MOVE_MIN`]).
    cur: HashMap<u64, f32>,
    /// Each controller row's value as read at the last tick.
    seen: HashMap<u64, f32>,
    /// What the canvas shows: every live shape at its values now (None: none is live).
    pub shown: Option<Automation>,
    /// The values `shown` was made from, per shape.
    shown_of: HashMap<u64, Vals>,
    /// When what plays was last rendered.
    pub rendered_at: Option<Instant>,
    /// A render is due, or a controller is moving: the app ticks quickly.
    pending: bool,
}

impl LiveState {
    /// Whether it wants quick ticks.
    pub fn pending(&self) -> bool {
        self.pending
    }
}

/// A controller row on shapes: its id, transformer and links (shape, field, range).
struct LiveRow {
    id: u64,
    st: Standard,
    links: Vec<(u64, Field, Link)>,
}

/// A stepped field's options (its whole values).
fn options(f: Field) -> usize {
    let (lo, hi, _) = f.range();
    (hi - lo + 1.0).max(1.0) as usize
}

/// Whether row `r` going from `old` to `new` is taken: a stepped field's zone changed (with
/// hysteresis), or a smooth field's value moved by more than [`MOVE_MIN`], or it settled.
fn accepts(r: &LiveRow, old: f32, new: f32, settled: bool) -> bool {
    if old == new {
        return false;
    }
    let zone_moved = r.links.iter().filter(|(_, f, _)| f.stepped()).any(|(_, f, l)| {
        let n = options(*f);
        let was = mx::zone(l.map(r.st.apply(old)), n, None);
        mx::zone(l.map(r.st.apply(new)), n, Some(was)) != was
    });
    let smooth = r.links.iter().any(|(_, f, _)| !f.stepped());
    zone_moved || (smooth && ((new - old).abs() > MOVE_MIN || settled))
}

/// The values of `segs` at base beat `t`.
fn value_at(segs: &Segs, t: f64) -> Vals {
    segs.iter().rev().find(|(from, _)| t >= *from).or(segs.first()).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// `segs` with equal neighbours merged and the first from 0.
fn normalized(segs: Segs) -> Segs {
    let mut out: Segs = Vec::new();
    for (from, v) in segs {
        match out.last() {
            Some((_, last)) if *last == v => {}
            _ => out.push((if out.is_empty() { 0.0 } else { from }, v)),
        }
    }
    out
}

/// `stored` rewritten for values `now`: inside `windows` (base beats) as stored, elsewhere `now`.
pub fn rewrite(stored: &Segs, now: &Vals, windows: &[(f64, f64)]) -> Segs {
    let mut cuts: Vec<f64> = std::iter::once(0.0)
        .chain(stored.iter().map(|s| s.0))
        .chain(windows.iter().flat_map(|w| [w.0, w.1]))
        .filter(|t| t.is_finite())
        .map(|t| t.max(0.0))
        .collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let mut out = Vec::with_capacity(cuts.len());
    for (i, a) in cuts.iter().enumerate() {
        let mid = cuts.get(i + 1).map_or(a + 1.0, |b| (a + b) / 2.0);
        let inside = windows.iter().any(|(x, y)| mid >= *x && mid < *y);
        out.push((*a, if inside { value_at(stored, *a) } else { now.clone() }));
    }
    normalized(out)
}

/// Whether `stored` must be rendered again for values `now` while playing: a step not `now`
/// reaching past the main window (the first of `windows`), or wholly outside every window.
pub fn due_playing(stored: &Segs, now: &Vals, windows: &[(f64, f64)]) -> bool {
    let end = windows.first().map_or(0.0, |w| w.1);
    stored.iter().enumerate().any(|(i, (a, v))| {
        let b = stored.get(i + 1).map_or(f64::INFINITY, |s| s.0);
        v != now && (b > end || !windows.iter().any(|(x, y)| *a < *y && b > *x))
    })
}

impl Tangents {
    /// The enabled controller rows with links on shapes that drive them.
    fn live_rows(&self) -> Vec<LiveRow> {
        let mut out = Vec::new();
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && r.source.control().is_some()) {
            let links: Vec<(u64, Field, Link)> = r
                .targets
                .iter()
                .filter_map(|l| match l.target.what {
                    What::ShapeXf { shape, field } if self.link_status(r, &l.target).is_none() => Some((shape, field, l.clone())),
                    _ => None,
                })
                .collect();
            if !links.is_empty() && self.source_status(&r.source).is_none() {
                out.push(LiveRow { id: r.id, st: r.standard(), links });
            }
        }
        out
    }

    /// The hand on shapes' fields: (shape, field, its value as the slider sets it).
    fn live_hand(&self) -> Vec<(u64, Field, f64)> {
        self.matrix
            .hand
            .iter()
            .filter_map(|(t, _)| match t.what {
                What::ShapeXf { shape, field } => Some((shape, field, self.read_base(t)?)),
                _ => None,
            })
            .collect()
    }

    /// The controllers read: each row's value taken when it moved enough (see [`accepts`]).
    /// Whether any moved since the last tick.
    fn live_intake(&mut self, rows: &[LiveRow]) -> bool {
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        self.canvas.live.cur.retain(|k, _| ids.contains(k));
        self.canvas.live.seen.retain(|k, _| ids.contains(k));
        let mut moving = false;
        for r in rows {
            let Some(raw) = self.live_value(r.id) else { continue };
            let seen = self.canvas.live.seen.insert(r.id, raw);
            moving |= seen.is_some_and(|s| s != raw);
            let take = self.canvas.live.cur.get(&r.id).is_none_or(|old| accepts(r, *old, raw, seen == Some(raw)));
            if take {
                self.canvas.live.cur.insert(r.id, raw);
            }
        }
        moving
    }

    /// Per shape, its live values now.
    fn live_now(&self, rows: &[LiveRow], hand: &[(u64, Field, f64)]) -> HashMap<u64, Vals> {
        let mut out: HashMap<u64, Vals> = HashMap::new();
        for r in rows {
            let Some(v) = self.canvas.live.cur.get(&r.id).copied().or_else(|| self.live_value(r.id)) else { continue };
            for (shape, _, _) in &r.links {
                let e = out.entry(*shape).or_default();
                if !e.rows.iter().any(|(id, _)| *id == r.id) {
                    e.rows.push((r.id, v));
                }
            }
        }
        for (shape, field, v) in hand {
            out.entry(*shape).or_default().hand.push((*field, *v));
        }
        for v in out.values_mut() {
            v.rows.sort_by_key(|r| r.0);
            v.hand.sort_by_key(|h| h.0);
        }
        out
    }

    /// The automation the shown notes were rendered with.
    fn rendered_auto(&self) -> &Automation {
        self.canvas.preview.as_ref().map_or(&self.canvas.auto, |p| &p.auto)
    }

    /// Shape `id`'s protected windows now (base beats, see the module notes): the main one,
    /// then its wrap at the arrangement's start, if it reaches past the end.
    pub(super) fn live_windows(&self, id: u64) -> Vec<(f64, f64)> {
        let Some(shape) = self.canvas.shapes.iter().find(|s| s.id == id) else { return Vec::new() };
        let head = self.head_beats();
        let total = self.arrangement_beats();
        let step = self.steps_of(self.view.grid).beats().max(1e-6);
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let notes: Vec<(f64, f64)> = self
            .canvas
            .rendered
            .iter()
            .filter(|r| r.inst == shape.inst)
            .map(|r| (r.key.start as f64 / q, (r.key.start + r.key.length) as f64 / q))
            .collect();
        let mut w0 = head;
        for (s, e) in &notes {
            if *s <= head && *e > head {
                w0 = w0.min(*s);
            }
        }
        let mut w1 = ((head + LOOKAHEAD) / step - 1e-9).ceil() * step;
        loop {
            let past = notes.iter().filter(|(s, e)| *s < w1 && *e > w1).map(|n| n.1).fold(w1, f64::max);
            if past <= w1 {
                break;
            }
            w1 = past;
        }
        let m = self.rendered_auto().get(&id);
        let base = |t: f64| shape_xf::base_time(shape, m, t);
        let (b0, b1) = (base(w0), base(w1));
        let mut out = vec![(b0.min(b1), b0.max(b1))];
        if w1 > total {
            out.push((0.0, base(w1 - total).max(0.0)));
        }
        out
    }

    /// Each tick: the controllers on shapes read, the canvas shows them at once, what plays is
    /// rendered again when due (see the module notes).
    pub(super) fn live_tick(&mut self) {
        let rows = self.live_rows();
        let hand = self.live_hand();
        let l = &self.canvas.live;
        if rows.is_empty() && hand.is_empty() && l.segs.is_empty() && l.shown.is_none() && l.cur.is_empty() {
            self.canvas.live.pending = false;
            return;
        }
        let moving = self.live_intake(&rows);
        let now = self.live_now(&rows, &hand);
        if now != self.canvas.live.shown_of {
            self.canvas.live.shown_of = now.clone();
            self.live_show();
        }
        let due = self.live_due(&now);
        let soon = self.canvas.live.rendered_at.is_none_or(|t| t.elapsed() >= PREVIEW_EVERY);
        if due && soon {
            self.live_render(&now);
        }
        self.canvas.live.pending = moving || (due && !soon);
    }

    /// The shapes with live values now or steps rendered.
    fn live_shapes(&self, now: &HashMap<u64, Vals>) -> Vec<u64> {
        let mut out: Vec<u64> = now.iter().filter(|(_, v)| !v.is_plain()).map(|(k, _)| *k).chain(self.canvas.live.segs.keys().copied()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether what plays must be rendered again for values `now`.
    fn live_due(&self, now: &HashMap<u64, Vals>) -> bool {
        let playing = self.playing();
        let plain: Segs = vec![(0.0, Vals::default())];
        self.live_shapes(now).into_iter().any(|s| {
            let v = now.get(&s).cloned().unwrap_or_default();
            let stored = self.canvas.live.segs.get(&s).unwrap_or(&plain);
            if !self.canvas.shapes.iter().any(|x| x.id == s) {
                return self.canvas.live.segs.contains_key(&s);
            }
            if playing { due_playing(stored, &v, &self.live_windows(s)) } else { *stored != vec![(0.0, v)] }
        })
    }

    /// What plays rendered again for values `now`, by render-ahead (see the module notes).
    pub(super) fn live_render(&mut self, now: &HashMap<u64, Vals>) {
        let playing = self.playing();
        let plain: Segs = vec![(0.0, Vals::default())];
        let mut segs: HashMap<u64, Segs> = HashMap::new();
        for s in self.live_shapes(now) {
            if !self.canvas.shapes.iter().any(|x| x.id == s) {
                continue;
            }
            let v = now.get(&s).cloned().unwrap_or_default();
            let stored = self.canvas.live.segs.get(&s).unwrap_or(&plain);
            let new = if playing { rewrite(stored, &v, &self.live_windows(s)) } else { vec![(0.0, v)] };
            if !(new.len() == 1 && new[0].1.is_plain()) {
                segs.insert(s, new);
            }
        }
        self.canvas.live.segs = segs;
        self.canvas.live.rendered_at = Some(Instant::now());
        self.preview_render();
    }

    /// What the canvas shows made again from the values now (and the rows, and a loop tried).
    pub(super) fn live_show(&mut self) {
        let rest: HashMap<u64, Segs> =
            self.canvas.live.shown_of.iter().filter(|(_, v)| !v.is_plain()).map(|(k, v)| (*k, vec![(0.0, v.clone())])).collect();
        self.canvas.live.shown = if rest.is_empty() {
            None
        } else {
            let overlay = self.matrix.overlay.clone();
            Some(self.shape_automation(&overlay, Some(&rest)))
        };
    }

    /// For a mixdown: the shapes' values with every controller where it is now, all along (None:
    /// no controller on a shape).
    pub(super) fn live_mixdown_auto(&self) -> Option<Automation> {
        let rows = self.live_rows();
        let now = self.live_now(&rows, &[]);
        let rest: HashMap<u64, Segs> = now.into_iter().filter(|(_, v)| !v.is_plain()).map(|(k, v)| (k, vec![(0.0, v)])).collect();
        (!rest.is_empty()).then(|| self.shape_automation(&[], Some(&rest)))
    }
}

#[cfg(test)]
mod tests;
