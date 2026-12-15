//! Autorepeat: after a note (a drum hit, a piano roll note) or a canvas shape is drawn, ghosts
//! suggest its repeats; tab fills them in. Pure: given what was drawn, what is there, the bar
//! and where the part ends, where the repeats go.
//!
//! **Two stages.** Stage 1: the source repeated to the end of its bar. Stage 2: the bar's
//! pattern (the source and what stage 1 filled) repeated in every following bar to the part's
//! end. When stage 1 has nothing to suggest (the interval is a bar or more), stage 2 comes first.
//!
//! **A note in the second half of its bar** (its start at least half the bar's length into it,
//! whatever the metre): no stage 1; the suggestion is at once the same note at the same place in
//! every OTHER bar of the arrangement, bars before it as well as after it ([`every_bar`]); one
//! tab fills them all. A second note drawn in its lane before tab still sets the interval (the
//! pair rule below wins, whichever half). Notes in the first half keep the rules below, and their
//! stage 2 still goes on from their own bar only.
//!
//! **The interval, from the musical context** (notes, in ticks):
//! - by default one beat (a quarter note), the note's offset in its beat kept: a hi-hat on the
//!   first off-beat suggests the other three off-beats, a kick on beat 1 beats 2, 3 and 4 (a
//!   triplet grid's offsets too: the interval is still the beat);
//! - a note longer than a beat: the next power-of-two number of beats at least its length (so
//!   repeats never overlap); a bar or more: stage 2 at once;
//! - the lane (a drum row, a pitch) already holds notes in the bar that, with the new one, are
//!   evenly spaced: that spacing, continued from the last of them;
//! - a second note drawn in the same lane while a suggestion shows: the distance between the two,
//!   continued from the later;
//! - several notes drawn in one gesture (cells painted in a drag): a pattern, stage 2 at once.
//!
//! **Shapes** (beats): a shape longer than half a bar repeats every whole number of bars that
//! holds it (its length rounded up to bars; stage 2 at once); a shorter one as a note does (a
//! power-of-two number of beats at least its length, at least a beat), then by bars.
//!
//! **Occupied places**: no repeat where an equal note already is (same lane, start within the
//! tolerance), so a fill never doubles a note.

/// A note as autorepeat reads it: its lane (a drum row, a pitch), start and length (ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Note {
    pub lane: i64,
    pub start: i64,
    pub len: i64,
}

impl Note {
    pub fn shifted(self, by: i64) -> Note {
        Note { start: self.start + by, ..self }
    }
}

/// The musical context (ticks): a beat (a quarter note), a bar, where the part ends, and how near
/// two starts are to count as one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ctx {
    pub beat: i64,
    pub bar: i64,
    pub end: i64,
    pub tol: i64,
}

impl Ctx {
    /// The start of the bar `t` is in.
    pub fn bar_start(&self, t: i64) -> i64 {
        t.div_euclid(self.bar.max(1)) * self.bar.max(1)
    }
}

/// The smallest power-of-two multiple of `unit` (… ½, 1, 2, 4 … of it, at least 1) that is at
/// least `len`.
fn pow2_at_least(len: f64, unit: f64) -> f64 {
    let mut k = unit;
    while k + 1e-9 < len {
        k *= 2.0;
    }
    k
}

/// Whether an equal note is in `notes` (same lane, start within the tolerance).
pub fn occupied(notes: &[Note], n: &Note, tol: i64) -> bool {
    notes.iter().any(|x| x.lane == n.lane && (x.start - n.start).abs() <= tol)
}

/// What stage 1 repeats from: the note the series goes on from, and the interval. None: no
/// stage 1 (stage 2 at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Series {
    pub from: Note,
    pub every: i64,
}

/// Stage 1's series for the notes `src` just drawn (one gesture), given the notes already there
/// (`existing`, without `src`) and the previous new note in this suggestion (`prev`, rule b).
pub fn series(src: &[Note], existing: &[Note], prev: Option<&Note>, ctx: &Ctx) -> Option<Series> {
    let [n] = src else { return None };
    let n = *n;
    // A second note in the same lane: the distance between the two.
    if let Some(p) = prev.filter(|p| p.lane == n.lane && p.start != n.start) {
        let every = (n.start - p.start).abs();
        let from = if n.start > p.start { n } else { *p };
        return (every < ctx.bar).then_some(Series { from, every });
    }
    // The lane's notes in the bar, evenly spaced with the new one.
    let b0 = ctx.bar_start(n.start);
    let mut lane: Vec<Note> =
        existing.iter().filter(|x| x.lane == n.lane && x.start >= b0 && x.start < b0 + ctx.bar && x.start != n.start).copied().collect();
    if !lane.is_empty() {
        lane.push(n);
        lane.sort();
        let d = lane[1].start - lane[0].start;
        if d > 0 && lane.windows(2).all(|w| w[1].start - w[0].start == d) {
            let from = *lane.last().unwrap_or(&n);
            return (d < ctx.bar).then_some(Series { from, every: d });
        }
    }
    // A beat, or the power-of-two beats that hold a longer note.
    let every = if n.len > ctx.beat { pow2_at_least(n.len as f64, ctx.beat as f64).round() as i64 } else { ctx.beat };
    (every < ctx.bar).then_some(Series { from: n, every })
}

/// Whether a note starting at `start` is in the second half of its bar (exactly half way counts).
pub fn second_half(start: i64, ctx: &Ctx) -> bool {
    2 * (start - ctx.bar_start(start)) >= ctx.bar.max(1)
}

/// Whether a single new note `n` takes the second-half rule (see the module notes): it is in
/// the second half and no earlier new note in its lane (`prev`) sets an interval.
pub fn takes_every_bar(n: &Note, prev: Option<&Note>, ctx: &Ctx) -> bool {
    let pair = prev.is_some_and(|p| p.lane == n.lane && p.start != n.start);
    !pair && second_half(n.start, ctx)
}

/// The second-half rule: `n` at the same place in every other bar of the arrangement, before
/// and after its own, none where a note is (nothing in a one-bar arrangement).
pub fn every_bar(n: &Note, existing: &[Note], ctx: &Ctx) -> Vec<Note> {
    let bar = ctx.bar.max(1);
    let own = ctx.bar_start(n.start);
    let bars = (ctx.end + bar - 1).div_euclid(bar);
    (0..bars)
        .map(|b| b * bar - own)
        .filter(|d| *d != 0)
        .map(|d| n.shifted(d))
        .filter(|c| c.start >= 0 && c.start < ctx.end && !occupied(existing, c, ctx.tol))
        .collect()
}

/// Stage 1: the series' repeats to the end of its bar (and the part), none where a note is.
pub fn stage1(s: &Series, existing: &[Note], ctx: &Ctx) -> Vec<Note> {
    let end = (ctx.bar_start(s.from.start) + ctx.bar).min(ctx.end);
    let mut out = Vec::new();
    if s.every <= 0 {
        return out;
    }
    let mut k = 1;
    loop {
        let n = s.from.shifted(k * s.every);
        if n.start >= end {
            break;
        }
        if !occupied(existing, &n, ctx.tol) {
            out.push(n);
        }
        k += 1;
    }
    out
}

/// Stage 2: the bar's `pattern` repeated every `period` ticks (a bar, or the bars a long shape
/// takes) from its bar on to the part's end, none where a note is.
pub fn stage2(pattern: &[Note], period: i64, existing: &[Note], ctx: &Ctx) -> Vec<Note> {
    let Some(first) = pattern.iter().map(|n| n.start).min() else { return Vec::new() };
    let mut out = Vec::new();
    for shift in stage2_shifts(ctx.bar_start(first) as f64, period as f64, ctx.end as f64) {
        for n in pattern {
            let c = n.shifted(shift.round() as i64);
            if c.start < ctx.end && !occupied(existing, &c, ctx.tol) && !occupied(&out, &c, ctx.tol) {
                out.push(c);
            }
        }
    }
    out
}

/// The shifts that repeat a pattern starting at `from` every `period` up to `end` (exclusive).
pub fn stage2_shifts(from: f64, period: f64, end: f64) -> Vec<f64> {
    if period <= 0.0 {
        return Vec::new();
    }
    (1..).map(|m| f64::from(m) * period).take_while(|s| from + s < end - 1e-9).collect()
}

/// A canvas shape's plan (beats): its stage 1 shifts (empty: none) and stage 2's period.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapePlan {
    pub stage1: Vec<f64>,
    pub period: f64,
    /// The second-half rule (a short shape starting in the second half of its bar): `stage1`
    /// holds its shifts to every other bar, before and after, and nothing follows a fill.
    pub every_bar: bool,
}

/// The plan for a shape from `t0` to `t1` (beats) in bars of `bar` beats, a canvas `end` beats
/// long.
pub fn shape_plan(t0: f64, t1: f64, bar: f64, end: f64) -> ShapePlan {
    let len = (t1 - t0).max(0.0);
    if len <= bar / 2.0 + 1e-9 {
        let own = (t0 / bar + 1e-9).floor() * bar;
        if t0 - own >= bar / 2.0 - 1e-9 {
            let bars = (end / bar - 1e-9).ceil().max(0.0) as i64;
            let stage1 = (0..bars).map(|b| b as f64 * bar - own).filter(|d| d.abs() > 1e-9 && t0 + d < end - 1e-9 && t0 + d >= -1e-9).collect();
            return ShapePlan { stage1, period: bar, every_bar: true };
        }
        let every = pow2_at_least(len, 1.0).max(1.0);
        let bar_end = ((t0 / bar + 1e-9).floor() + 1.0) * bar;
        let stage1 = (1..).map(|k| f64::from(k) * every).take_while(|s| t0 + s < bar_end.min(end) - 1e-9).collect();
        return ShapePlan { stage1, period: bar, every_bar: false };
    }
    let bars = (len / bar - 1e-9).ceil().max(1.0);
    ShapePlan { stage1: Vec::new(), period: bars * bar, every_bar: false }
}

#[cfg(test)]
mod tests;
