//! Linked copies of notes and drum hits: what `link` is for the canvas' shapes, for the drum and
//! piano roll tracks. A [`Group`] is a pattern (its [`Bit`]s) and the [`Copy`]s it is laid down
//! in: each copy is the pattern where that copy is, plus the copy's own changes ([`Copy::over`]:
//! a bit changed or taken away there). A copy's notes are ordinary notes of its track, so
//! playing, mixing down and exporting know nothing of links.
//!
//! Two kinds of region: **whole bars** (over every lane; the bars laid down again) and a
//! **selection** (its notes; as wide and high as they are). A note belongs to one copy at most
//! ([`claims`]); a note that belongs to none is the track's own, and inside whole bars that are
//! linked it shows as added there.
//!
//! **Edits** ([`follow`], run on every edit's result, whatever made it). With the group's pen off
//! an edit of a bit is that copy's own change, a new note is the track's own. With the pen on
//! the pattern changes, in every copy but where that bit has a change of its own.
//!
//! **The arrangement laid out anew** does not go through `follow`: [`lay`] (bars grown, a track
//! duplicated), [`shrink`], [`turn`], then [`rebind`], which takes the notes as they are.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A note on a track: its lane (a drum row, a pitch), start and length (ticks), velocity, and its
/// release velocity (a hit's variation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Note {
    pub lane: u8,
    pub start: i64,
    pub len: i64,
    pub vel: u8,
    pub var: u8,
}

/// The notes of one track, and its highest lane.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub top: u8,
    pub notes: Vec<Note>,
}

/// The tracks that can have linked notes, the arrangement's length and its bar's (ticks).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    pub total: i64,
    pub bar: i64,
    pub tracks: BTreeMap<u64, Track>,
}

impl Score {
    fn notes(&self, t: u64) -> &[Note] {
        self.tracks.get(&t).map_or(&[], |t| &t.notes)
    }
}

/// One note of a pattern: from its region's start, on its lane (a copy may be laid higher or
/// lower, see [`Copy::up`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bit {
    pub at: i64,
    pub lane: i32,
    pub len: i64,
    pub vel: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub var: u8,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &u8) -> bool {
    *v == 0
}

/// One place a pattern is laid down.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    pub track: u64,
    pub start: i64,
    #[serde(default)]
    pub up: i32,
    /// Its own changes, by the bit's id: what is there instead, or nothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub over: BTreeMap<u32, Option<Bit>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: u64,
    /// Whole bars, this many ticks (none: a selection of notes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<i64>,
    /// Edits of one copy are edits of all.
    #[serde(default)]
    pub pen: bool,
    pub bits: BTreeMap<u32, Bit>,
    pub copies: Vec<Copy>,
}

/// Which copy's bit a note is: the places of its group and copy, the bit's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Own {
    pub g: usize,
    pub c: usize,
    pub bit: u32,
}

/// What an edit of one copy changes elsewhere: a note of `track` changed, gone or new.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub track: u64,
    pub from: Option<Note>,
    pub to: Option<Note>,
}

impl Copy {
    /// Bit `b` as this copy has it on the track; none where that is outside the arrangement.
    fn put(&self, b: &Bit, s: &Score) -> Option<Note> {
        let top = i32::from(s.tracks.get(&self.track)?.top);
        let (start, lane) = (self.start + b.at, b.lane + self.up);
        if !(0..s.total).contains(&start) || !(0..=top).contains(&lane) {
            return None;
        }
        Some(Note { lane: u8::try_from(lane).ok()?, start, len: b.len.min(s.total - start).max(1), vel: b.vel, var: b.var })
    }

    fn bit_of(&self, n: &Note) -> Bit {
        Bit { at: n.start - self.start, lane: i32::from(n.lane) - self.up, len: n.len, vel: n.vel, var: n.var }
    }

    /// What this copy has of bit `id`: its own change or the pattern's.
    fn has(&self, id: u32, b: &Bit) -> Option<Bit> {
        self.over.get(&id).map_or(Some(*b), |o| *o)
    }

    /// Sets this copy's own `b` for bit `id`, or none where it is the pattern's `is` again.
    fn differ(&mut self, id: u32, is: &Bit, b: Bit) {
        if b == *is {
            self.over.remove(&id);
        } else {
            self.over.insert(id, Some(b));
        }
    }
}

impl Group {
    fn next(&self) -> u32 {
        self.bits.keys().next_back().map_or(0, |k| k + 1)
    }

    /// The note copy `c` has for bit `id` in `s`.
    fn expected(&self, c: usize, id: u32, s: &Score) -> Option<Note> {
        let (copy, b) = (self.copies.get(c)?, self.bits.get(&id)?);
        copy.put(&copy.has(id, b)?, s)
    }

    /// Copy `c`'s place: from, to (ticks), and a selection's lowest and highest lane.
    pub fn place(&self, c: usize, s: &Score) -> Option<(i64, i64, Option<(u8, u8)>)> {
        let copy = self.copies.get(c)?;
        if let Some(len) = self.whole {
            let end = (copy.start + len).min(s.total);
            return (copy.start < s.total && end > copy.start.max(0)).then_some((copy.start.max(0), end, None));
        }
        let put = self.bits.iter().filter_map(|(id, b)| copy.put(&copy.has(*id, b).unwrap_or(*b), s));
        put.fold(None, |a: Option<(i64, i64, Option<(u8, u8)>)>, n| {
            let end = n.start + n.len;
            Some(match a {
                Some((t0, t1, Some((lo, hi)))) => (t0.min(n.start), t1.max(end), Some((lo.min(n.lane), hi.max(n.lane)))),
                _ => (n.start, end, Some((n.lane, n.lane))),
            })
        })
    }

    fn holds(&self, c: usize, n: &Note, s: &Score) -> bool {
        self.place(c, s).is_some_and(|(t0, t1, lanes)| n.start >= t0 && n.start < t1 && lanes.is_none_or(|(lo, hi)| (lo..=hi).contains(&n.lane)))
    }
}

/// Whose each note of `s` is (by track, in the tracks' order), and the bits that should be there
/// but are not.
pub struct Claims {
    pub own: BTreeMap<u64, Vec<Option<Own>>>,
    pub missing: Vec<Own>,
}

pub fn claims(links: &[Group], s: &Score) -> Claims {
    let mut own: BTreeMap<u64, Vec<Option<Own>>> = s.tracks.iter().map(|(t, x)| (*t, vec![None; x.notes.len()])).collect();
    let mut at: HashMap<(u64, Note), Vec<usize>> = HashMap::new();
    for (t, x) in &s.tracks {
        x.notes.iter().enumerate().rev().for_each(|(i, n)| at.entry((*t, *n)).or_default().push(i));
    }
    let mut missing = Vec::new();
    for (g, group) in links.iter().enumerate() {
        for (c, copy) in group.copies.iter().enumerate() {
            for id in group.bits.keys() {
                let Some(n) = group.expected(c, *id, s) else { continue };
                let o = Own { g, c, bit: *id };
                match at.get_mut(&(copy.track, n)).and_then(Vec::pop) {
                    Some(i) => own.entry(copy.track).or_default()[i] = Some(o),
                    None => missing.push(o),
                }
            }
        }
    }
    Claims { own, missing }
}

/// Copies of tracks that are gone, and groups with fewer than two copies, are none.
fn tidy(links: &mut Vec<Group>, s: &Score) {
    for g in links.iter_mut() {
        g.copies.retain(|c| s.tracks.contains_key(&c.track));
    }
    links.retain(|g| g.copies.len() > 1 && (g.whole.is_some() || !g.bits.is_empty()));
}

/// Takes the notes as they are: what a copy lacks is taken away there, what is different on the
/// same lane and start is its own change. A selection's copy with nothing left is none.
pub fn rebind(links: &mut Vec<Group>, s: &Score) {
    links.iter_mut().for_each(|g| g.copies.retain(|c| s.tracks.contains_key(&c.track)));
    let mut cl = claims(links, s);
    for o in std::mem::take(&mut cl.missing) {
        let Some(want) = links[o.g].expected(o.c, o.bit, s) else { continue };
        let t = links[o.g].copies[o.c].track;
        let there = s.notes(t).iter().zip(cl.own.entry(t).or_default()).find(|(n, w)| w.is_none() && (n.lane, n.start) == (want.lane, want.start));
        let is = links[o.g].bits[&o.bit];
        let copy = &mut links[o.g].copies[o.c];
        match there {
            Some((n, w)) => {
                *w = Some(o);
                let b = copy.bit_of(n);
                copy.differ(o.bit, &is, b);
            }
            None => {
                copy.over.insert(o.bit, None);
            }
        }
    }
    for g in links.iter_mut().filter(|g| g.whole.is_none()) {
        let ids: Vec<u32> = g.bits.keys().copied().collect();
        g.copies.retain(|c| ids.iter().any(|id| c.over.get(id) != Some(&None)));
    }
    tidy(links, s);
}

// ---- edits ---------------------------------------------------------------------------------

/// What became of a track's notes: (was, now) places of those kept or changed; gone; new.
struct Diff {
    pairs: Vec<(usize, usize)>,
    gone: Vec<usize>,
    new: Vec<usize>,
}

/// Takes the pairs `f` makes of `gone` and `new` out of both.
fn pair(d: &mut Diff, mut f: impl FnMut(usize, &[usize]) -> Option<usize>) {
    let mut left = Vec::new();
    for g in std::mem::take(&mut d.gone) {
        match f(g, &d.new) {
            Some(n) => {
                d.new.retain(|x| *x != n);
                d.pairs.push((g, n));
            }
            None => left.push(g),
        }
    }
    d.gone = left;
}

fn diff(was: &[Note], now: &[Note]) -> Diff {
    let mut at: HashMap<Note, Vec<usize>> = HashMap::new();
    now.iter().enumerate().rev().for_each(|(i, n)| at.entry(*n).or_default().push(i));
    let mut d = Diff { pairs: Vec::new(), gone: Vec::new(), new: Vec::new() };
    for (i, n) in was.iter().enumerate() {
        match at.get_mut(n).and_then(Vec::pop) {
            Some(k) => d.pairs.push((i, k)),
            None => d.gone.push(i),
        }
    }
    d.new = at.into_values().flatten().collect();
    d.new.sort_unstable();
    // Where they were, another length or velocity.
    pair(&mut d, |g, new| new.iter().copied().find(|n| (now[*n].lane, now[*n].start) == (was[g].lane, was[g].start)));
    // All moved by the same.
    let alike = |a: &Note, b: &Note| (a.len, a.vel, a.var) == (b.len, b.vel, b.var);
    let by = |a: &Note, b: &Note| (b.start - a.start, i32::from(b.lane) - i32::from(a.lane));
    if let Some(first) = d.gone.first().map(|g| was[*g]) {
        let there: HashSet<Note> = d.new.iter().map(|n| now[*n]).collect();
        let all = |m: (i64, i32)| {
            d.gone.iter().all(|g| {
                let n = was[*g];
                u8::try_from(i32::from(n.lane) + m.1).is_ok_and(|lane| there.contains(&Note { lane, start: n.start + m.0, ..n }))
            })
        };
        let shift = d.new.iter().filter(|n| alike(&first, &now[**n])).map(|n| by(&first, &now[*n])).find(|m| all(*m));
        if let Some(m) = shift {
            pair(&mut d, |g, new| new.iter().copied().find(|n| alike(&was[g], &now[*n]) && by(&was[g], &now[*n]) == m));
        }
    }
    // As many, each its own way (quantized, say): the nearest one like it.
    if d.gone.len() == d.new.len() {
        let far = |g: usize, n: usize| (now[n].start - was[g].start).abs() + 240 * i64::from(now[n].lane.abs_diff(was[g].lane));
        pair(&mut d, |g, new| new.iter().copied().filter(|n| alike(&was[g], &now[*n])).min_by_key(|n| far(g, *n)));
    }
    d
}

/// An edit being followed.
struct Work<'a> {
    links: &'a mut Vec<Group>,
    now: &'a Score,
    /// Whose each note now is.
    own: BTreeMap<u64, Vec<Option<Own>>>,
    /// Copies deleted (group, copy).
    gone: HashSet<(usize, usize)>,
    /// Bits changed or new in this edit, as they were before it.
    fresh: HashMap<(usize, u32), Bit>,
}

impl Work<'_> {
    fn set(&mut self, t: u64, n: usize, o: Option<Own>) {
        if let Some(x) = self.own.get_mut(&t).and_then(|v| v.get_mut(n)) {
            *x = o;
        }
    }

    /// Note `was`, bit `o`, is `n` now. False: it left its bars, so it is gone there and new
    /// where it is.
    fn edit(&mut self, o: Own, was: &Note, n: &Note) -> bool {
        let group = &mut self.links[o.g];
        let Some(is) = group.bits.get(&o.bit).copied() else { return false };
        let copy = &mut group.copies[o.c];
        // (Edited in another copy too, the bit has changed already.)
        let Some(had) = copy.has(o.bit, self.fresh.get(&(o.g, o.bit)).unwrap_or(&is)) else { return false };
        // By field, so what the arrangement's end cuts short stays as long elsewhere.
        let b = Bit {
            at: had.at + n.start - was.start,
            lane: had.lane + i32::from(n.lane) - i32::from(was.lane),
            len: if n.len == was.len { had.len } else { n.len },
            vel: n.vel,
            var: n.var,
        };
        if group.whole.is_some_and(|len| !(0..len).contains(&b.at)) {
            self.remove(o);
            return false;
        }
        if group.pen && !copy.over.contains_key(&o.bit) && !self.fresh.contains_key(&(o.g, o.bit)) {
            self.fresh.insert((o.g, o.bit), is);
            group.bits.insert(o.bit, b);
        } else {
            copy.differ(o.bit, &is, b);
        }
        true
    }

    /// Bit `o`'s note was deleted.
    fn remove(&mut self, o: Own) {
        let group = &mut self.links[o.g];
        if group.pen && !group.copies[o.c].over.contains_key(&o.bit) {
            // (A copy with a change of its own keeps that note: see `settle`.)
            group.bits.remove(&o.bit);
        } else if group.bits.contains_key(&o.bit) {
            group.copies[o.c].over.insert(o.bit, None);
        }
    }

    /// New note `n` (place `i`) on track `t`: a bit brought back, a new one, or the track's own.
    fn add(&mut self, t: u64, i: usize, n: &Note) {
        let spot = |x: Note| (x.lane, x.start) == (n.lane, n.start);
        let mut inside: Option<(i64, usize, usize)> = None;
        for (g, group) in self.links.iter().enumerate() {
            for (c, copy) in group.copies.iter().enumerate().filter(|(c, x)| x.track == t && !self.gone.contains(&(g, *c))) {
                // Where a bit is that has no note here (taken away here, or this very edit's).
                let bit = group.bits.iter().find(|(id, b)| {
                    let o = Some(Own { g, c, bit: **id });
                    copy.put(&copy.has(**id, b).unwrap_or(**b), self.now).is_some_and(spot) && !self.own.get(&t).is_some_and(|v| v.contains(&o))
                });
                if let Some((id, b)) = bit.map(|(id, b)| (*id, *b)) {
                    let copy = &mut self.links[g].copies[c];
                    let put = copy.bit_of(n);
                    // (Cut short by the arrangement's end it is the pattern's all the same.)
                    let b2 = if copy.put(&b, self.now) == Some(*n) { b } else { put };
                    copy.differ(id, &b, b2);
                    return self.set(t, i, Some(Own { g, c, bit: id }));
                }
                if group.pen && group.holds(c, n, self.now) {
                    let wide = group.place(c, self.now).map_or(i64::MAX, |p| p.1 - p.0 + i64::from(p.2.is_none()));
                    if inside.is_none_or(|x| wide < x.0) {
                        inside = Some((wide, g, c));
                    }
                }
            }
        }
        if let Some((_, g, c)) = inside {
            let group = &mut self.links[g];
            let (id, b) = (group.next(), group.copies[c].bit_of(n));
            group.bits.insert(id, b);
            self.fresh.insert((g, id), b);
            self.set(t, i, Some(Own { g, c, bit: id }));
        }
    }

    /// A selection's copies deleted or (its pen off) moved whole: `edits` and `cuts` that are
    /// those are done with and taken out.
    fn whole_copies(&mut self, edits: &mut Vec<(Own, Note, Note)>, cuts: &mut Vec<Own>) {
        for g in 0..self.links.len() {
            if self.links[g].whole.is_some() {
                continue;
            }
            for c in 0..self.links[g].copies.len() {
                let mine = |o: &Own| (o.g, o.c) == (g, c);
                let kept = self.own.values().flatten().flatten().filter(|o| mine(o)).count();
                let moved: Vec<(i64, i32)> =
                    edits.iter().filter(|e| mine(&e.0)).map(|(_, a, b)| (b.start - a.start, i32::from(b.lane) - i32::from(a.lane))).collect();
                let cut = cuts.iter().any(mine);
                if cut && kept == 0 {
                    self.gone.insert((g, c));
                    cuts.retain(|o| !mine(o));
                    continue;
                }
                let same = edits.iter().filter(|e| mine(&e.0)).all(|(_, a, b)| (a.len, a.vel, a.var) == (b.len, b.vel, b.var));
                let Some(by) = moved.first().copied().filter(|m| *m != (0, 0) && moved.iter().all(|x| x == m)) else { continue };
                if !self.links[g].pen && !cut && same && moved.len() == kept {
                    let copy = &mut self.links[g].copies[c];
                    copy.start += by.0;
                    copy.up += by.1;
                    edits.retain(|e| !mine(&e.0));
                }
            }
        }
    }

    /// Everything but the notes edited put where the patterns now have it.
    fn settle(&mut self) -> Vec<Change> {
        // A note on a changed bit's new place in another copy becomes that copy's own.
        let fresh: Vec<(usize, u32)> = self.fresh.keys().copied().collect();
        for (g, bit) in fresh {
            for c in 0..self.links[g].copies.len() {
                if self.links[g].copies[c].over.contains_key(&bit) || self.gone.contains(&(g, c)) {
                    continue;
                }
                let Some(want) = self.links[g].expected(c, bit, self.now) else { continue };
                let t = self.links[g].copies[c].track;
                let there = self
                    .now
                    .notes(t)
                    .iter()
                    .enumerate()
                    .find(|(i, n)| (n.lane, n.start) == (want.lane, want.start) && self.own.get(&t).is_some_and(|v| v[*i].is_none()));
                let Some((i, n)) = there.map(|(i, n)| (i, *n)) else { continue };
                // The copy's note for the bit so far goes.
                let o = Own { g, c, bit };
                let is = self.links[g].bits[&bit];
                let copy = &mut self.links[g].copies[c];
                let b = copy.bit_of(&n);
                copy.differ(bit, &is, b);
                self.set(t, i, Some(o));
            }
        }
        let mut out = Vec::new();
        let mut seen: HashSet<Own> = HashSet::new();
        // Each lane's starts as they will be, so nothing is laid on another note.
        let mut taken: HashSet<(u64, u8, i64)> = HashSet::new();
        for (t, own) in &mut self.own {
            for (n, o) in self.now.notes(*t).iter().zip(own.iter_mut()) {
                let to = match *o {
                    None => Some(*n),
                    Some(x) if !self.links[x.g].bits.contains_key(&x.bit) => {
                        let copy = &self.links[x.g].copies[x.c];
                        *o = None;
                        // Its own change of a bit the pattern no longer has: the track's own note.
                        matches!(copy.over.get(&x.bit), Some(Some(_))).then_some(*n)
                    }
                    // (Two notes for one bit: the one where the bit is.)
                    Some(x) => {
                        let want = self.links[x.g].expected(x.c, x.bit, self.now);
                        want.filter(|_| seen.insert(x))
                    }
                };
                if let Some(x) = to {
                    taken.insert((*t, x.lane, x.start));
                }
                if to != Some(*n) {
                    out.push(Change { track: *t, from: Some(*n), to });
                }
            }
        }
        for (g, group) in self.links.iter().enumerate() {
            for (c, copy) in group.copies.iter().enumerate().filter(|(c, _)| !self.gone.contains(&(g, *c))) {
                for bit in group.bits.keys().filter(|id| !seen.contains(&Own { g, c, bit: **id })) {
                    if let Some(n) = group.expected(c, *bit, self.now)
                        && taken.insert((copy.track, n.lane, n.start))
                    {
                        out.push(Change { track: copy.track, from: None, to: Some(n) });
                    }
                }
            }
        }
        for (g, group) in self.links.iter_mut().enumerate() {
            let mut c = 0;
            group.copies.retain(|_| {
                c += 1;
                !self.gone.contains(&(g, c - 1))
            });
            let bits = &group.bits;
            group.copies.iter_mut().for_each(|c| c.over.retain(|id, _| bits.contains_key(id)));
        }
        out
    }
}

/// `score` with `changes` made.
pub fn changed(score: &Score, changes: &[Change]) -> Score {
    let mut s = score.clone();
    for c in changes {
        let Some(t) = s.tracks.get_mut(&c.track) else { continue };
        let at = c.from.and_then(|f| t.notes.iter().position(|n| *n == f));
        match (at, c.to) {
            (Some(i), Some(n)) => t.notes[i] = n,
            (Some(i), None) => {
                t.notes.remove(i);
            }
            (None, Some(n)) => t.notes.push(n),
            (None, None) => {}
        }
    }
    s
}

/// The tracks' notes were `was` and an edit made them `now`: the links after it, and what else
/// changes for it (see the module notes).
pub fn follow(links: &mut Vec<Group>, was: &Score, now: &Score) -> Vec<Change> {
    if (was.total, was.bar) != (now.total, now.bar) {
        shrink(links, now);
        rebind(links, now);
        return Vec::new();
    }
    links.iter_mut().for_each(|g| g.copies.retain(|c| now.tracks.contains_key(&c.track)));
    let before = claims(links, was).own;
    let own = now.tracks.iter().map(|(t, x)| (*t, vec![None; x.notes.len()])).collect();
    let mut w = Work { links, now, own, gone: HashSet::new(), fresh: HashMap::new() };
    let (mut edits, mut cuts, mut adds) = (Vec::new(), Vec::new(), Vec::new());
    for (t, x) in &now.tracks {
        let had = was.notes(*t);
        let d = diff(had, &x.notes);
        let whose = |i: usize| before.get(t).and_then(|v| v.get(i).copied().flatten());
        for (i, k) in d.pairs {
            // (The track's own note, edited or not, is still its own.)
            let Some(o) = whose(i) else { continue };
            w.set(*t, k, Some(o));
            if had[i] != x.notes[k] {
                edits.push((o, had[i], x.notes[k]));
            }
        }
        cuts.extend(d.gone.into_iter().filter_map(whose));
        adds.extend(d.new.into_iter().map(|k| (*t, k)));
    }
    w.whole_copies(&mut edits, &mut cuts);
    for (o, a, b) in edits {
        if !w.edit(o, &a, &b) {
            let t = w.links[o.g].copies[o.c].track;
            let at = w.own.get(&t).and_then(|v| v.iter().zip(now.notes(t)).position(|(x, n)| *x == Some(o) && *n == b));
            if let Some(i) = at {
                w.set(t, i, None);
                adds.push((t, i));
            }
        }
    }
    cuts.into_iter().for_each(|o| w.remove(o));
    for (t, i) in adds {
        let n = now.tracks[&t].notes[i];
        w.add(t, i, &n);
    }
    let out = w.settle();
    let after = changed(now, &out);
    rebind(links, &after);
    out
}

// ---- made ----------------------------------------------------------------------------------

fn next_id(links: &[Group]) -> u64 {
    links.iter().map(|g| g.id).max().unwrap_or(0) + 1
}

/// Group `g`'s whole bars become two groups, the second from `at` ticks in.
fn split(links: &mut Vec<Group>, g: usize, at: i64) {
    let id = next_id(links);
    let Some(group) = links.get_mut(g) else { return };
    let Some(len) = group.whole.filter(|len| (1..*len).contains(&at)) else { return };
    let late = group.bits.iter().filter(|(_, b)| b.at >= at).map(|(id, b)| (*id, Bit { at: b.at - at, ..*b })).collect::<BTreeMap<_, _>>();
    group.bits.retain(|_, b| b.at < at);
    group.whole = Some(at);
    let copies = group
        .copies
        .iter_mut()
        .map(|c| {
            let (a, b): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut c.over).into_iter().partition(|(id, _)| !late.contains_key(id));
            c.over = a;
            let over = b.into_iter().map(|(id, o)| (id, o.map(|b| Bit { at: b.at - at, ..b }))).collect();
            Copy { start: c.start + at, over, ..*c }
        })
        .collect();
    let new = Group { id, whole: Some(len - at), pen: group.pen, bits: late, copies };
    links.push(new);
}

/// No whole bars of track `t` (none: any) go across `at`.
fn split_at(links: &mut Vec<Group>, t: Option<u64>, at: i64) {
    let mut g = 0;
    while g < links.len() {
        let len = links[g].whole.unwrap_or(0);
        let inside = links[g].copies.iter().find(|c| t.is_none_or(|t| t == c.track) && c.start < at && at < c.start + len).map(|c| at - c.start);
        match inside {
            // (Another copy may be cut elsewhere: this group is looked at again.)
            Some(d) => split(links, g, d),
            None => g += 1,
        }
    }
}

fn covered(links: &[Group], t: u64, from: i64, to: i64) -> bool {
    links.iter().any(|g| g.whole.is_some_and(|len| g.copies.iter().any(|c| c.track == t && c.start < to && c.start + len > from)))
}

/// What of track `src` starts in `from..to` was laid down again `by` later on track `dst`: the
/// copies there get copies, every run of bars not linked yet is linked as one region (where it
/// has notes). Several times over: once for each. [`rebind`] when done.
pub fn lay(links: &mut Vec<Group>, s: &Score, src: u64, dst: u64, (from, to): (i64, i64), by: i64) {
    if !s.tracks.contains_key(&src) || !s.tracks.contains_key(&dst) {
        return;
    }
    split_at(links, Some(src), from);
    split_at(links, Some(src), to);
    let own = claims(links, s).own;
    let free: Vec<Note> = s.notes(src).iter().zip(&own[&src]).filter(|(_, o)| o.is_none()).map(|(n, _)| *n).collect();
    let mut runs: Vec<(i64, i64)> = Vec::new();
    let mut b = from;
    while b < to {
        let e = (b + s.bar.max(1)).min(to);
        if !covered(links, src, b, e) {
            match runs.last_mut().filter(|r| r.1 == b) {
                Some(r) => r.1 = e,
                None => runs.push((b, e)),
            }
        }
        b = e;
    }
    for g in links.iter_mut() {
        let put: Vec<Copy> = (0..g.copies.len())
            .filter(|c| g.copies[*c].track == src)
            .filter(|c| match g.whole {
                Some(len) => g.copies[*c].start >= from && g.copies[*c].start + len <= to,
                None => {
                    let mut at = g.bits.keys().filter_map(|id| g.expected(*c, *id, s)).map(|n| n.start).peekable();
                    at.peek().is_some() && at.all(|t| (from..to).contains(&t))
                }
            })
            .map(|c| Copy { track: dst, start: g.copies[c].start + by, ..g.copies[c].clone() })
            .collect();
        g.copies.extend(put);
    }
    for (a, z) in runs {
        let notes: Vec<Note> = free.iter().filter(|n| (a..z).contains(&n.start)).copied().collect();
        if !notes.is_empty() {
            let group = grouped(next_id(links), Some(z - a), &notes, a, (src, dst), by, 0);
            links.push(group);
        }
    }
}

/// A new group: `notes` as its pattern from `start` on track `src`, and its copy `by` later and
/// `up` lanes up on `dst`.
fn grouped(id: u64, whole: Option<i64>, notes: &[Note], start: i64, (src, dst): (u64, u64), by: i64, up: i32) -> Group {
    let one = Copy { track: src, start, up: 0, over: BTreeMap::new() };
    let bits = (0..).zip(notes.iter().map(|n| one.bit_of(n))).collect();
    let two = Copy { track: dst, start: start + by, up, over: BTreeMap::new() };
    Group { id, whole, pen: false, bits, copies: vec![one, two] }
}

/// The copies on track `t` (group, copy) all of whose notes are among `picked`.
pub fn whole_in(links: &[Group], s: &Score, t: u64, picked: &[Note]) -> Vec<(usize, usize)> {
    let own = claims(links, s).own;
    let Some(own) = own.get(&t) else { return Vec::new() };
    let of = |inside: bool| -> HashSet<(usize, usize)> {
        s.notes(t).iter().zip(own).filter(|(n, _)| picked.contains(n) == inside).filter_map(|(_, o)| o.map(|o| (o.g, o.c))).collect()
    };
    let part = of(false);
    let mut out: Vec<(usize, usize)> = of(true).into_iter().filter(|x| !part.contains(x)).collect();
    out.sort_unstable();
    out
}

/// Another copy of group `g` than `c`: its track, its notes, and how much later `c` is.
pub fn kin(links: &[Group], s: &Score, g: usize, c: usize) -> Option<(u64, Vec<Note>, i64)> {
    let (at, one) = links[g].copies.iter().enumerate().find(|(i, x)| *i != c && x.up == links[g].copies[c].up)?;
    let notes = links[g].bits.keys().filter_map(|id| links[g].expected(at, *id, s)).collect();
    Some((one.track, notes, links[g].copies[c].start - one.start))
}

/// A copy cut out of group `id` is laid down again as `c` (its notes are there already).
pub fn rejoin(links: &mut [Group], s: &Score, id: u64, c: &Copy) {
    let len = links.iter().find(|g| g.id == id).and_then(|g| g.whole);
    if len.is_some_and(|len| c.start % s.bar.max(1) != 0 || covered(links, c.track, c.start, c.start + len)) {
        return;
    }
    if let Some(g) = links.iter_mut().find(|g| g.id == id) {
        g.copies.push(c.clone());
    }
}

/// `links` with the pens as they are in `now`.
pub fn with_pens(mut links: Vec<Group>, now: &[Group]) -> Vec<Group> {
    for g in &mut links {
        g.pen = now.iter().find(|x| x.id == g.id).map_or(g.pen, |x| x.pen);
    }
    links
}

/// Notes `src` of track `t` were copied `by` later and `up` lanes up onto track `dst` (they are
/// there already): a copy that is among them whole gets one more, the notes that belong to no
/// copy are linked as a selection. Notes picked out of a copy stay as they are: a note is linked
/// once. Whether anything was linked ([`rebind`] then).
pub fn copied(links: &mut Vec<Group>, s: &Score, (t, src): (u64, &[Note]), dst: u64, by: i64, up: i32) -> bool {
    if (t, by, up) == (dst, 0, 0) || !s.tracks.contains_key(&dst) {
        return false;
    }
    let own = claims(links, s).own;
    let Some(own) = own.get(&t) else { return false };
    let mut free: Vec<Note> = s.notes(t).iter().zip(own).filter(|(n, o)| o.is_none() && src.contains(n)).map(|(n, _)| *n).collect();
    let mut any = false;
    for (g, c) in whole_in(links, s, t, src) {
        let one = links[g].copies[c].clone();
        if let Some(len) = links[g].whole {
            let to = one.start + by;
            if up != 0 || by % s.bar.max(1) != 0 || to < 0 || to >= s.total || covered(links, dst, to, to + len) {
                continue;
            }
            // What was added to these bars goes with them.
            free.retain(|n| !links[g].holds(c, n, s));
        }
        links[g].copies.push(Copy { track: dst, start: one.start + by, up: one.up + up, ..one });
        any = true;
    }
    if let Some(start) = free.iter().map(|n| n.start).min() {
        links.push(grouped(next_id(links), None, &free, start, (t, dst), by, up));
        any = true;
    }
    any
}

/// Notes `src` of track `t` were repeated each of `shifts` later (autorepeat's fill). Bar for
/// bar: those bars are linked whole (or their link takes the notes in). Whether they were.
pub fn filled(links: &mut Vec<Group>, s: &Score, (t, src): (u64, &[Note]), shifts: &[i64]) -> bool {
    let bar = s.bar.max(1);
    let (Some(a), Some(z)) = (src.iter().map(|n| n.start).min(), src.iter().map(|n| n.start).max()) else { return false };
    let from = a - a.rem_euclid(bar);
    let len = z - z.rem_euclid(bar) + bar - from;
    if shifts.is_empty() || shifts.iter().any(|d| d % bar != 0 || d.abs() < len) {
        return false;
    }
    let own = claims(links, s).own;
    let Some(own) = own.get(&t) else { return false };
    let free: Vec<Note> = s.notes(t).iter().zip(own).filter(|(n, o)| o.is_none() && src.contains(n)).map(|(n, _)| *n).collect();
    if free.is_empty() {
        return false;
    }
    let mine = |g: &Group| g.whole == Some(len) && g.copies.iter().any(|c| c.track == t && c.start == from);
    let g = match links.iter().position(mine) {
        Some(g) => g,
        None if covered(links, t, from, from + len) => return false,
        None => {
            links.push(Group {
                id: next_id(links),
                whole: Some(len),
                pen: false,
                bits: BTreeMap::new(),
                copies: vec![Copy { track: t, start: from, up: 0, over: BTreeMap::new() }],
            });
            links.len() - 1
        }
    };
    for n in &free {
        let id = links[g].next();
        let b = Bit { at: n.start - from, lane: i32::from(n.lane), len: n.len, vel: n.vel, var: n.var };
        links[g].bits.insert(id, b);
    }
    for d in shifts {
        let to = from + d;
        if (0..s.total).contains(&to) && !covered(links, t, to, to + len) {
            links[g].copies.push(Copy { track: t, start: to, up: 0, over: BTreeMap::new() });
        }
    }
    true
}

/// The arrangement is as long as `s` says: copies past its end are none.
fn shrink(links: &mut Vec<Group>, s: &Score) {
    split_at(links, None, s.total);
    for g in links.iter_mut() {
        let first = g.bits.values().map(|b| b.at).min().unwrap_or(0);
        let first = if g.whole.is_some() { 0 } else { first };
        g.copies.retain(|c| c.start + first < s.total);
    }
}

/// The arrangement begins at what was `off` before, what was before that at its end. A selection
/// taken apart by it is linked no more there. [`rebind`] when done.
pub fn turn(links: &mut Vec<Group>, off: i64, total: i64) {
    split_at(links, None, off);
    for g in links.iter_mut() {
        let ends = (g.bits.values().map(|b| b.at).min().unwrap_or(0), g.bits.values().map(|b| b.at).max().unwrap_or(0));
        let (a, z) = if g.whole.is_some() { (0, 0) } else { ends };
        g.copies.retain(|c| (c.start + a < off) == (c.start + z < off));
        for c in &mut g.copies {
            c.start += if c.start + a < off { total - off } else { -off };
        }
    }
}

/// Copy `c` of group `id` is linked no more: its notes stay as they are, the track's own.
pub fn unlink(links: &mut Vec<Group>, id: u64, c: usize) {
    if let Some(g) = links.iter_mut().find(|g| g.id == id)
        && c < g.copies.len()
    {
        g.copies.remove(c);
    }
    links.retain(|g| g.copies.len() > 1);
}

// ---- shown ---------------------------------------------------------------------------------

/// One copy as it shows on its track.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub group: u64,
    pub copy: usize,
    pub from: i64,
    pub to: i64,
    /// A selection's lowest and highest lane (none: whole bars).
    pub lanes: Option<(u8, u8)>,
    pub pen: bool,
    /// Notes with a change of its own; bits taken away here (as the pattern has them); notes
    /// added in these bars.
    pub differs: Vec<Note>,
    pub gone: Vec<Note>,
    pub added: Vec<Note>,
}

/// The copies on track `t`.
pub fn shown(links: &[Group], s: &Score, t: u64) -> Vec<Shown> {
    let own = claims(links, s).own;
    let Some(own) = own.get(&t) else { return Vec::new() };
    let notes = s.notes(t);
    let mut out = Vec::new();
    for (g, group) in links.iter().enumerate() {
        for (c, copy) in group.copies.iter().enumerate().filter(|(_, c)| c.track == t) {
            let Some((from, to, lanes)) = group.place(c, s) else { continue };
            let mine = |o: &Option<Own>| o.is_some_and(|o| (o.g, o.c) == (g, c) && copy.over.contains_key(&o.bit));
            let free = |n: &Note| !notes.iter().any(|x| (x.lane, x.start) == (n.lane, n.start));
            out.push(Shown {
                group: group.id,
                copy: c,
                from,
                to,
                lanes,
                pen: group.pen,
                differs: notes.iter().zip(own).filter(|(_, o)| mine(o)).map(|(n, _)| *n).collect(),
                gone: copy.over.iter().filter(|(_, o)| o.is_none()).filter_map(|(id, _)| copy.put(group.bits.get(id)?, s)).filter(free).collect(),
                added: if group.whole.is_some() {
                    notes.iter().zip(own).filter(|(n, o)| o.is_none() && (from..to).contains(&n.start)).map(|(n, _)| *n).collect()
                } else {
                    Vec::new()
                },
            });
        }
    }
    out
}

impl Shown {
    /// Whether `o` lies inside this copy, which is more than it: whole bars round a selection,
    /// or a larger region of its kind.
    fn round(&self, o: &Shown) -> bool {
        let lanes = match (self.lanes, o.lanes) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(a), Some(b)) => a.0 <= b.0 && b.1 <= a.1,
        };
        let more = self.lanes.is_none() && o.lanes.is_some() || (self.from, self.to, self.lanes) != (o.from, o.to, o.lanes);
        self.group != o.group && more && lanes && self.from <= o.from && o.to <= self.to
    }

    fn holds(&self, lane: u8, start: i64) -> bool {
        (self.from..self.to).contains(&start) && self.lanes.is_none_or(|(lo, hi)| (lo..=hi).contains(&lane))
    }
}

/// The groups of `shown` to find at once: the topmost (no copy of theirs lies inside another
/// group's: a selection linked inside linked bars is a level down), and those with a copy that
/// holds one of the notes `picked` (lane, start).
pub fn found(shown: &[Shown], picked: &[(u8, i64)]) -> Vec<u64> {
    let mut out: Vec<u64> = shown.iter().map(|s| s.group).collect();
    out.sort_unstable();
    out.dedup();
    out.retain(|g| {
        let mut mine = shown.iter().filter(|s| s.group == *g);
        mine.clone().all(|s| !shown.iter().any(|o| o.round(s))) || mine.any(|s| picked.iter().any(|(l, t)| s.holds(*l, *t)))
    });
    out
}

#[cfg(test)]
mod tests;
