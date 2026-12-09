//! The pattern engine: a pattern is a function from a span of time (in cycles) to the events
//! ("haps") that fall in it. Every operator builds a new such function from others, so a
//! pattern is only ever asked about the time it is played or drawn in, and patterns that never
//! repeat cost no more than ones that do.
//!
//! A hap has a *whole* (the event's own span, its onset to its end) and a *part* (the piece of
//! it inside the span asked about): an event cut by a query or a cycle boundary comes back in
//! pieces, and only the piece that starts at the whole's start is an onset (what plays a note).
//!
//! Written from the documented behaviour of Strudel's and Tidal's mini-notation and functions
//! (their documentation and examples); no code of either was read or used.

use super::time::Rat;
use std::rc::Rc;

/// What an event carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// A plain number: a scale degree (from 0) as a note, else a number (a speed, an amount).
    Degree(f64),
    /// A named note's MIDI pitch, played as written.
    Pitch(f64),
    /// The drawn shape's pitch where the event starts, this many degrees up (`x`).
    Curve(f64),
    /// A drum row (0: the kick).
    Row(f64),
    /// True or false (`struct`, `mask`).
    Bool(bool),
}

/// An event's value: its tone, how loud (1: as drawn notes), how long against its span
/// (1: all of it), and (a drum's) sound variation (`bd:2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Val {
    pub tone: Tone,
    pub gain: f64,
    pub legato: f64,
    pub var: u8,
}

impl Val {
    pub fn of(tone: Tone) -> Val {
        Val { tone, gain: 1.0, legato: 1.0, var: 0 }
    }

    /// The value as a number, if it is one.
    pub fn num(&self) -> Option<f64> {
        match self.tone {
            Tone::Degree(x) | Tone::Row(x) | Tone::Pitch(x) => Some(x),
            Tone::Bool(b) => Some(if b { 1.0 } else { 0.0 }),
            Tone::Curve(_) => None,
        }
    }

    /// Whether it counts as true (`struct`, `mask`): any value but false and 0.
    pub fn truthy(&self) -> bool {
        match self.tone {
            Tone::Bool(b) => b,
            Tone::Degree(x) | Tone::Row(x) => x != 0.0,
            Tone::Pitch(_) | Tone::Curve(_) => true,
        }
    }
}

/// `a` plus (or, `sign` -1, minus) `b`: degrees add to degrees and to `x`'s offset, semitones
/// to a named note, rows to a row. None where it means nothing (`x` plus `x`, a number minus a
/// note): that event is left out.
pub fn add(a: &Val, b: &Val, sign: f64) -> Option<Val> {
    use Tone::{Bool, Curve, Degree, Pitch, Row};
    let tone = match (a.tone, b.tone) {
        (Degree(x), Degree(y)) => Degree(x + sign * y),
        (Curve(o), Degree(y)) => Curve(o + sign * y),
        (Degree(x), Curve(o)) if sign > 0.0 => Curve(o + x),
        (Pitch(m), Degree(y)) => Pitch(m + sign * y),
        (Degree(x), Pitch(m)) if sign > 0.0 => Pitch(m + x),
        (Row(r), Degree(y) | Row(y)) => Row(r + sign * y),
        (Degree(x), Row(r)) if sign > 0.0 => Row(r + x),
        (Bool(_), _) | (_, Bool(_)) | (Curve(_), _) | (_, Curve(_)) | (Pitch(_), _) | (_, Pitch(_)) | (Degree(_), Row(_)) => return None,
    };
    Some(Val { tone, ..*a })
}

pub type Span = (Rat, Rat);

#[derive(Clone, Debug, PartialEq)]
pub struct Hap {
    pub whole: Span,
    pub part: Span,
    pub val: Val,
}

impl Hap {
    /// Whether this piece starts the event (only onsets play).
    pub fn onset(&self) -> bool {
        self.part.0 == self.whole.0
    }

    fn mapped(&self, f: &impl Fn(Rat) -> Rat) -> Hap {
        Hap { whole: (f(self.whole.0), f(self.whole.1)), part: (f(self.part.0), f(self.part.1)), val: self.val }
    }
}

/// The overlap of two spans, if they overlap.
fn overlap(a: Span, b: Span) -> Option<Span> {
    let s = (a.0.max(b.0), a.1.min(b.1));
    (s.0 < s.1).then_some(s)
}

/// `[b, e)` cut at cycle boundaries.
pub fn cycles(b: Rat, e: Rat) -> Vec<Span> {
    let mut out = Vec::new();
    let mut s = b;
    while s < e && out.len() < 1 << 16 {
        let next = s.sam() + Rat::ONE;
        out.push((s, next.min(e)));
        s = next;
    }
    out
}

/// The longest repeat tracked, in cycles; longer counts as never repeating.
const MAX_PERIOD: i64 = 1 << 12;

/// The least common multiple of periods (None: one of them never repeats).
pub fn lcm_of(ps: impl IntoIterator<Item = Option<Rat>>) -> Option<Rat> {
    let mut acc: Option<Rat> = None;
    for p in ps {
        let p = p?;
        acc = Some(match acc {
            Some(a) => a.lcm(p),
            None => p,
        });
        if acc.is_some_and(|a| a > Rat::int(MAX_PERIOD)) {
            return None;
        }
    }
    Some(acc.unwrap_or(Rat::ONE))
}

/// A period made whole (a pattern that works cycle by cycle repeats in whole cycles).
fn whole(p: Option<Rat>) -> Option<Rat> {
    lcm_of([p, Some(Rat::ONE)])
}

type Query = Rc<dyn Fn(Rat, Rat) -> Vec<Hap>>;

/// A pattern, and how many cycles it takes to repeat (None: it never does, or not soon).
#[derive(Clone)]
pub struct Pattern {
    q: Query,
    period: Option<Rat>,
}

impl std::fmt::Debug for Pattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pattern").field("period", &self.period).finish_non_exhaustive()
    }
}

impl Pattern {
    pub fn new(period: Option<Rat>, q: impl Fn(Rat, Rat) -> Vec<Hap> + 'static) -> Pattern {
        Pattern { q: Rc::new(q), period }
    }

    /// The events in `[b, e)`.
    pub fn query(&self, b: Rat, e: Rat) -> Vec<Hap> {
        if b >= e {
            return Vec::new();
        }
        (self.q)(b, e)
    }

    /// The events starting in `[b, e)` (the onsets), in time order.
    pub fn onsets(&self, b: Rat, e: Rat) -> Vec<Hap> {
        let mut out: Vec<Hap> = cycles(b, e).into_iter().flat_map(|(s, t)| self.query(s, t)).filter(Hap::onset).collect();
        out.sort_by_key(|h| h.whole.0);
        out
    }

    pub fn period(&self) -> Option<Rat> {
        self.period
    }

    pub fn silence() -> Pattern {
        Pattern::new(Some(Rat::ONE), |_, _| Vec::new())
    }

    /// `v` once a cycle, every cycle.
    pub fn pure(v: Val) -> Pattern {
        Pattern::new(Some(Rat::ONE), move |b, e| {
            cycles(b, e)
                .into_iter()
                .map(|(s, t)| {
                    let c = s.sam();
                    Hap { whole: (c, c + Rat::ONE), part: (s, t), val: v }
                })
                .collect()
        })
    }

    /// `f` times as fast (0 or less: silence).
    pub fn fast(&self, f: Rat) -> Pattern {
        if !f.positive() {
            return Pattern::silence();
        }
        let p = self.clone();
        Pattern::new(self.period.map(|x| x / f), move |b, e| p.query(b * f, e * f).iter().map(|h| h.mapped(&|t| t / f)).collect())
    }

    pub fn slow(&self, f: Rat) -> Pattern {
        if !f.positive() {
            return Pattern::silence();
        }
        self.fast(Rat::ONE / f)
    }

    /// Later by `t` cycles (earlier when negative).
    pub fn late(&self, t: Rat) -> Pattern {
        let p = self.clone();
        Pattern::new(self.period, move |b, e| p.query(b - t, e - t).iter().map(|h| h.mapped(&|x| x + t)).collect())
    }

    /// Every cycle backwards.
    pub fn rev(&self) -> Pattern {
        let p = self.clone();
        Pattern::new(whole(self.period), move |b, e| {
            let mut out = Vec::new();
            for (s, t) in cycles(b, e) {
                let c = s.sam();
                let flip = |x: Rat| c + c + Rat::ONE - x;
                for h in p.query(flip(t), flip(s)) {
                    out.push(Hap { whole: (flip(h.whole.1), flip(h.whole.0)), part: (flip(h.part.1), flip(h.part.0)), val: h.val });
                }
            }
            out
        })
    }

    /// Only the events `keep` says yes to; `period` is the result's.
    pub fn filter(&self, period: Option<Rat>, keep: impl Fn(&Hap) -> bool + 'static) -> Pattern {
        let p = self.clone();
        Pattern::new(period, move |b, e| p.query(b, e).into_iter().filter(|h| keep(h)).collect())
    }

    /// This pattern's events, with values combined with `other`'s where they overlap: the
    /// structure (wholes) comes from this one, cut where `other`'s events change.
    pub fn app_left(&self, other: &Pattern, f: impl Fn(&Val, &Val) -> Option<Val> + 'static) -> Pattern {
        let (p, o) = (self.clone(), other.clone());
        Pattern::new(lcm_of([self.period, other.period]), move |b, e| {
            let mut out = Vec::new();
            for h in p.query(b, e) {
                for g in o.query(h.whole.0, h.whole.1) {
                    if let Some(part) = overlap(h.part, g.part)
                        && let Some(val) = f(&h.val, &g.val)
                    {
                        out.push(Hap { whole: h.whole, part, val });
                    }
                }
            }
            out
        })
    }

    /// Each event played `n` times in its own span.
    pub fn ply(&self, n: u32) -> Pattern {
        let n = n.max(1);
        let p = self.clone();
        Pattern::new(self.period, move |b, e| {
            let mut out = Vec::new();
            for h in p.query(b, e) {
                let len = (h.whole.1 - h.whole.0) / Rat::int(i64::from(n));
                for i in 0..n {
                    let s = h.whole.0 + len * Rat::int(i64::from(i));
                    let sub = (s, s + len);
                    if let Some(part) = overlap(sub, h.part) {
                        out.push(Hap { whole: sub, part, val: h.val });
                    }
                }
            }
            out
        })
    }
}

/// Several patterns at once.
pub fn stack(pats: Vec<Pattern>) -> Pattern {
    let period = lcm_of(pats.iter().map(Pattern::period));
    Pattern::new(period, move |b, e| pats.iter().flat_map(|p| p.query(b, e)).collect())
}

/// Patterns one after another in each cycle, each taking its weight's share of it (a
/// sequence; `[a b@2]`). Each sees the same cycle number as the whole.
pub fn timecat(steps: Vec<(Rat, Pattern)>) -> Pattern {
    let total = steps.iter().fold(Rat::ZERO, |a, (w, _)| a + *w);
    if !total.positive() {
        return Pattern::silence();
    }
    let mut at = Rat::ZERO;
    let mut slots = Vec::new();
    for (w, p) in steps {
        if !w.positive() {
            continue;
        }
        let a = at / total;
        at = at + w;
        slots.push((a, at / total, p));
    }
    let period = whole(lcm_of(slots.iter().map(|s| s.2.period())));
    Pattern::new(period, move |b, e| {
        let mut out = Vec::new();
        for (s, t) in cycles(b, e) {
            let c = s.sam();
            for (a, z, p) in &slots {
                let (lo, hi) = (s.max(c + *a), t.min(c + *z));
                if lo >= hi {
                    continue;
                }
                let w = *z - *a;
                let into = |x: Rat| c + (x - c - *a) / w;
                let back = |y: Rat| c + *a + (y - c) * w;
                out.extend(p.query(into(lo), into(hi)).iter().map(|h| h.mapped(&back)));
            }
        }
        out
    })
}

/// One step a cycle, in turn (`<a b c>`), each step as long as its weight in cycles.
pub fn slowcat(steps: Vec<(Rat, Pattern)>) -> Pattern {
    let total = steps.iter().fold(Rat::ZERO, |a, (w, _)| a + *w);
    timecat(steps).slow(total)
}

/// Cycle by cycle, the pattern `pick` names (by its index in `pats`); `period` is the result's.
pub fn switch(pats: Vec<Pattern>, period: Option<Rat>, pick: impl Fn(i64) -> usize + 'static) -> Pattern {
    if pats.is_empty() {
        return Pattern::silence();
    }
    Pattern::new(period, move |b, e| {
        let mut out = Vec::new();
        for (s, t) in cycles(b, e) {
            let i = pick(s.floor()).min(pats.len() - 1);
            out.extend(pats[i].query(s, t));
        }
        out
    })
}

/// An operation with a patterned argument: for each event of `arg`, the pattern `f` makes of
/// its number, played during that event.
pub fn patterned(arg: &Pattern, f: impl Fn(f64) -> Pattern + 'static) -> Pattern {
    // The period: the argument's and that of each pattern it can make.
    let period = arg.period().filter(|p| *p <= Rat::int(64)).and_then(|p| {
        let mut values: Vec<f64> = arg.query(Rat::ZERO, p).iter().filter_map(|h| h.val.num()).collect();
        values.sort_by(f64::total_cmp);
        values.dedup();
        lcm_of(std::iter::once(Some(p)).chain(values.iter().map(|v| f(*v).period())))
    });
    let a = arg.clone();
    Pattern::new(period, move |b, e| {
        let mut out = Vec::new();
        for h in a.query(b, e) {
            if let Some(x) = h.val.num() {
                out.extend(f(x).query(h.part.0, h.part.1));
            }
        }
        out
    })
}

/// A number from 0 to 1 that depends only on the time and the seed: the same every time it is
/// asked, different from moment to moment.
pub fn rand(t: Rat, seed: u64) -> f64 {
    let mut x = (t.numer() as u64) ^ (t.denom() as u64).rotate_left(29) ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Each event kept with chance `1 - amount`, decided by [`rand`] at its onset.
pub fn degrade(p: &Pattern, amount: f64, seed: u64) -> Pattern {
    if amount <= 0.0 {
        return p.clone();
    }
    if amount >= 1.0 {
        return Pattern::silence();
    }
    p.filter(None, move |h| rand(h.whole.0, seed) >= amount)
}

/// The events [`degrade`] would leave out, and only those.
pub fn undegrade(p: &Pattern, amount: f64, seed: u64) -> Pattern {
    if amount <= 0.0 {
        return Pattern::silence();
    }
    if amount >= 1.0 {
        return p.clone();
    }
    p.filter(None, move |h| rand(h.whole.0, seed) < amount)
}

/// Euclid's rhythm: `k` onsets spread as evenly as can be over `n` steps (Bjorklund's
/// algorithm, as in Toussaint's "The Euclidean algorithm generates traditional musical rhythms").
pub fn bjorklund(k: i64, n: i64) -> Vec<bool> {
    let n = n.clamp(0, 1 << 12) as usize;
    let k = (k.max(0) as usize).min(n);
    if n == 0 {
        return Vec::new();
    }
    let mut a: Vec<Vec<bool>> = vec![vec![true]; k];
    let mut b: Vec<Vec<bool>> = vec![vec![false]; n - k];
    while !a.is_empty() && !b.is_empty() {
        let m = a.len().min(b.len());
        let rest = if a.len() > m { a.split_off(m) } else { b.split_off(m) };
        for (x, y) in a.iter_mut().zip(b.drain(..)) {
            x.extend(y);
        }
        b = rest;
        if b.len() <= 1 {
            break;
        }
    }
    a.into_iter().chain(b).flatten().collect()
}

/// The boolean steps of `(k, n, rotation)`, rotated left by `rotation` steps.
pub fn euclid(k: i64, n: i64, rotation: i64) -> Pattern {
    let bits = bjorklund(k, n);
    if bits.is_empty() {
        return Pattern::silence();
    }
    let len = bits.len() as i64;
    let steps = (0..len)
        .map(|i| {
            let on = bits[(i + rotation).rem_euclid(len) as usize];
            (Rat::ONE, if on { Pattern::pure(Val::of(Tone::Bool(true))) } else { Pattern::silence() })
        })
        .collect();
    timecat(steps)
}

/// `src`'s values on `bools`' structure: an event of `src` sounds for each true event of
/// `bools` (taking that event's span).
pub fn structure(bools: &Pattern, src: &Pattern) -> Pattern {
    bools.app_left(src, |b, s| b.truthy().then_some(*s))
}

/// `src` where `bools` is true.
pub fn mask(src: &Pattern, bools: &Pattern) -> Pattern {
    src.app_left(bools, |s, b| b.truthy().then_some(*s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deg(x: f64) -> Pattern {
        Pattern::pure(Val::of(Tone::Degree(x)))
    }

    fn seq(xs: &[f64]) -> Pattern {
        timecat(xs.iter().map(|x| (Rat::ONE, deg(*x))).collect())
    }

    /// (onset, end, value) of the onsets in cycles `b..e`.
    fn events(p: &Pattern, b: i64, e: i64) -> Vec<(f64, f64, f64)> {
        p.onsets(Rat::int(b), Rat::int(e)).iter().map(|h| (h.whole.0.to_f64(), h.whole.1.to_f64(), h.val.num().unwrap_or(f64::NAN))).collect()
    }

    fn onsets(p: &Pattern, b: i64, e: i64) -> Vec<f64> {
        events(p, b, e).iter().map(|x| x.0).collect()
    }

    #[test]
    fn sequences_speeds_and_shifts_place_events_exactly() {
        let p = seq(&[0.0, 1.0, 2.0]);
        assert_eq!(events(&p, 0, 1), vec![(0.0, 1.0 / 3.0, 0.0), (1.0 / 3.0, 2.0 / 3.0, 1.0), (2.0 / 3.0, 1.0, 2.0)]);
        assert_eq!(onsets(&seq(&[0.0, 1.0]).fast(Rat::int(2)), 0, 1), vec![0.0, 0.25, 0.5, 0.75]);
        // Slowed: one event over two cycles, an onset only in the first.
        assert_eq!(events(&deg(5.0).slow(Rat::int(2)), 0, 2), vec![(0.0, 2.0, 5.0)]);
        assert_eq!(onsets(&seq(&[0.0, 1.0]).late(Rat::new(1, 4)), 0, 1), vec![0.25, 0.75]);
        assert_eq!(onsets(&seq(&[0.0, 1.0]).late(Rat::new(-1, 4)), 0, 1), vec![0.25, 0.75], "early: the second from the next cycle");
        let r: Vec<f64> = events(&seq(&[0.0, 1.0, 2.0]).rev(), 0, 1).iter().map(|e| e.2).collect();
        assert_eq!(r, vec![2.0, 1.0, 0.0]);
        assert_eq!(onsets(&seq(&[0.0, 1.0]).ply(3), 0, 1), vec![0.0, 1.0 / 6.0, 2.0 / 6.0, 0.5, 4.0 / 6.0, 5.0 / 6.0]);
        // Weights: a@3 b takes three quarters for a.
        let w = timecat(vec![(Rat::int(3), deg(0.0)), (Rat::ONE, deg(1.0))]);
        assert_eq!(events(&w, 0, 1), vec![(0.0, 0.75, 0.0), (0.75, 1.0, 1.0)]);
    }

    #[test]
    fn alternation_takes_one_step_a_cycle_and_nested_ones_advance_in_turn() {
        // <0 <1 2>>: 0 1 0 2 0 1 ...
        let inner = slowcat(vec![(Rat::ONE, deg(1.0)), (Rat::ONE, deg(2.0))]);
        let outer = slowcat(vec![(Rat::ONE, deg(0.0)), (Rat::ONE, inner)]);
        let vals: Vec<f64> = events(&outer, 0, 6).iter().map(|e| e.2).collect();
        assert_eq!(vals, vec![0.0, 1.0, 0.0, 2.0, 0.0, 1.0]);
        assert_eq!(outer.period(), Some(Rat::int(4)));
        // In a sequence: 0 <1 2> → [0 1] [0 2].
        let s = timecat(vec![(Rat::ONE, deg(0.0)), (Rat::ONE, slowcat(vec![(Rat::ONE, deg(1.0)), (Rat::ONE, deg(2.0))]))]);
        let vals: Vec<f64> = events(&s, 0, 2).iter().map(|e| e.2).collect();
        assert_eq!(vals, vec![0.0, 1.0, 0.0, 2.0]);
        assert_eq!(s.period(), Some(Rat::int(2)));
    }

    #[test]
    fn euclid_follows_the_published_table() {
        let show = |k, n| bjorklund(k, n).iter().map(|b| if *b { 'x' } else { '.' }).collect::<String>();
        // Toussaint's table.
        assert_eq!(show(2, 5), "x.x..");
        assert_eq!(show(3, 4), "x.xx");
        assert_eq!(show(3, 5), "x.x.x");
        assert_eq!(show(3, 7), "x.x.x..");
        assert_eq!(show(3, 8), "x..x..x.");
        assert_eq!(show(4, 7), "x.x.x.x");
        assert_eq!(show(4, 9), "x.x.x.x..");
        assert_eq!(show(4, 11), "x..x..x..x.");
        assert_eq!(show(5, 6), "x.xxxx");
        assert_eq!(show(5, 7), "x.xx.xx");
        assert_eq!(show(5, 8), "x.xx.xx.");
        assert_eq!(show(5, 9), "x.x.x.x.x");
        assert_eq!(show(5, 11), "x.x.x.x.x..");
        assert_eq!(show(5, 12), "x..x.x..x.x.");
        assert_eq!(show(5, 16), "x..x..x..x..x...");
        assert_eq!(show(7, 8), "x.xxxxxx");
        assert_eq!(show(7, 12), "x.xx.x.xx.x.");
        assert_eq!(show(7, 16), "x..x.x.x..x.x.x.");
        assert_eq!(show(9, 16), "x.xx.x.x.xx.x.x.");
        assert_eq!((show(0, 4), show(4, 4), show(6, 4)), ("....".into(), "xxxx".into(), "xxxx".into()));
        // Rotated left by 2: x..x..x. → .x..x.x.
        assert_eq!(onsets(&structure(&euclid(3, 8, 2), &deg(0.0)), 0, 1), vec![0.125, 0.5, 0.75]);
    }

    #[test]
    fn structure_mask_and_arithmetic_combine_patterns() {
        let s = structure(&euclid(3, 8, 0), &seq(&[1.0, 2.0]));
        assert_eq!(events(&s, 0, 1), vec![(0.0, 0.125, 1.0), (0.375, 0.5, 1.0), (0.75, 0.875, 2.0)]);
        let bools = timecat(vec![(Rat::ONE, Pattern::pure(Val::of(Tone::Bool(true)))), (Rat::ONE, Pattern::pure(Val::of(Tone::Bool(false))))]);
        assert_eq!(onsets(&mask(&seq(&[0.0, 1.0, 2.0, 3.0]), &bools), 0, 1), vec![0.0, 0.25]);
        let sum = seq(&[0.0, 1.0]).app_left(&slowcat(vec![(Rat::ONE, deg(10.0)), (Rat::ONE, deg(20.0))]), |a, b| add(a, b, 1.0));
        let vals: Vec<f64> = events(&sum, 0, 2).iter().map(|e| e.2).collect();
        assert_eq!(vals, vec![10.0, 11.0, 20.0, 21.0]);
        let curve = add(&Val::of(Tone::Curve(0.0)), &Val::of(Tone::Degree(7.0)), 1.0).map(|v| v.tone);
        assert_eq!(curve, Some(Tone::Curve(7.0)));
        assert_eq!(add(&Val::of(Tone::Pitch(60.0)), &Val::of(Tone::Degree(7.0)), 1.0).map(|v| v.tone), Some(Tone::Pitch(67.0)));
        assert!(add(&Val::of(Tone::Curve(0.0)), &Val::of(Tone::Curve(1.0)), 1.0).is_none());
    }

    #[test]
    fn randomness_is_the_same_every_time_and_varies_by_cycle() {
        let p = degrade(&seq(&[0.0; 8]).fast(Rat::ONE), 0.5, 7);
        let a: Vec<Vec<f64>> = (0..8).map(|c| onsets(&p, c, c + 1)).collect();
        let b: Vec<Vec<f64>> = (0..8).map(|c| onsets(&p, c, c + 1)).collect();
        assert_eq!(a, b, "deterministic");
        let kept: usize = a.iter().map(Vec::len).sum();
        assert!((16..48).contains(&kept), "about half of 64: {kept}");
        let shapes: Vec<Vec<f64>> = a.iter().map(|c| c.iter().map(|x| x.fract()).collect()).collect();
        assert!(shapes.windows(2).any(|w| w[0] != w[1]), "cycles differ");
        assert_eq!(p.period(), None);
        // Kept and left out split the events between them.
        let q = undegrade(&seq(&[0.0; 8]), 0.5, 7);
        assert_eq!(onsets(&p, 0, 1).len() + onsets(&q, 0, 1).len(), 8);
        assert_ne!(rand(Rat::ZERO, 1), rand(Rat::ZERO, 2));
    }

    #[test]
    fn patterned_arguments_change_per_event() {
        // fast "<1 2>": one event, then two.
        let arg = slowcat(vec![(Rat::ONE, deg(1.0)), (Rat::ONE, deg(2.0))]);
        let src = deg(0.0);
        let p = patterned(&arg, move |f| src.fast(Rat::from_f64(f)));
        assert_eq!(onsets(&p, 0, 2), vec![0.0, 1.0, 1.5]);
        assert_eq!(p.period(), Some(Rat::int(2)));
        let every = switch(vec![seq(&[0.0, 1.0]), seq(&[0.0, 1.0]).fast(Rat::int(2))], Some(Rat::int(3)), |c| usize::from(c.rem_euclid(3) == 0));
        assert_eq!(onsets(&every, 0, 2).len(), 4 + 2);
    }
}
