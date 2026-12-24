//! Drum variance (tangents fork; upstream has no such thing): a drum track playing a variation
//! of its written hits, decided step by step as it plays.
//!
//! **Per step, as it plays.** Nothing is made ahead. As the audio thread schedules a grid step
//! of a drum track with variance on, it reads the step's two controls, **intensity** and
//! **predictability**, at that step's time: from the track's variance lane when it has one
//! ([`VARIANCE_LANE_SLOT`], see [`controls_at`]), else the live value the host keeps in the
//! track's slot (the pad's puck, [`Variance::set_controls`]). Then [`step`] says what sounds on
//! that step, from the bar's written hits (read from the track's clip as they would play: hand-
//! placed and a code pattern's pass), the controls, the seed and where the bar is. It allocates
//! nothing and takes no lock: the track's kit (rows, grid, seed) sits in atomics, like the
//! other shared tables. So a puck move or an automation curve is heard from the next step not
//! yet scheduled: within a processing block (plus the output buffer).
//!
//! **Bars.** Bar `abs` is bar `abs % bars` of the timeline in the `abs / bars`th pass since
//! playback started, counted on the free clock straight on through loop wraps
//! ([`crate::pass_at`]; a plain bounce, with no clock, is the first pass). The *phrase* bar is
//! `abs` less the bar a stopped track came in on (see `stops`), else `abs`: fills keep to 4 and 8
//! bar phrases from there.
//!
//! **Thresholds.** Every change the variation can make on a step (a written hit dropped or
//! covered, a hat opened, a ratchet, a ghost snare, an extra hat or kick, a fill's hit, the crash
//! after a fill, a drop-out) has a fixed threshold, drawn from the seed and its place; it happens
//! while the intensity is at or above it. Raising intensity only ever adds changes, in a fixed
//! order; lowering it takes them back in reverse; a wiggle only toggles the changes whose
//! thresholds it crosses. Velocities move continuously with intensity.
//!
//! **Predictability** picks where each threshold is drawn from: the *rule* (the phrase bar's
//! place in 8 bars, and fills at phrase ends) or *chance* (the bar itself, never repeating).
//! Each change has its own point on the predictability axis where it turns from rule to chance,
//! so a sweep moves the changes over one by one. At 0 everything is rule: the playing repeats
//! every 8 bars (or the written pattern's own period, whichever is longer). At 1 everything is
//! chance: no two bars alike, fills anywhere, still the same for the same seed (an export).
//!
//! Not part of the session: the host keeps an `Arc` and changes it from any thread; the audio
//! thread only loads atomics.

use super::midi::Sounding;
use super::strip::{LiveInput, Notes};
use super::{AutoParam, ClipContent, Samples, Session, TICKS_PER_QUARTER, Track};
use soundcraft_dsp::Plugin;
use soundcraft_model::TrackId;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// How many drum tracks can have variance on at once.
pub const VARIANCE_TRACKS: usize = 16;
/// Drum rows (the app's kit rows, in its order).
pub const VARIANCE_ROWS: usize = 14;
/// Written hits a bar can have (more are not read).
pub const BAR_HITS: usize = 256;
/// The `AutoParam::Plugin` slot of a track's variance lanes (insert slots are 0..10, the
/// instrument's lanes 254, the trim lane 255).
pub const VARIANCE_LANE_SLOT: u8 = 253;
/// The variance lanes' parameters.
pub const INTENSITY: &str = "intensity";
pub const PREDICT: &str = "predict";
/// A written hit on no row of the kit: it plays as written.
pub const OTHER: u8 = u8::MAX;
/// A threshold never reached.
const NEVER: f32 = 2.0;
/// Pending note-offs a track keeps (a hit's off comes after its on, maybe blocks later).
pub(crate) const OFFS: usize = 256;

const KICK: u8 = 0;
const SNARE: u8 = 1;
const RIM: u8 = 2;
const CLAP: u8 = 3;
const LOW_TOM: u8 = 4;
const MID_TOM: u8 = 5;
const HIGH_TOM: u8 = 6;
const HAT: u8 = 7;
const OPEN_HAT: u8 = 8;
const RIDE: u8 = 9;
const CRASH: u8 = 10;

/// The parts a row plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Kick,
    Snare,
    Tom,
    Hat,
    OpenHat,
    Cymbal,
    Perc,
    Other,
}

pub fn role(row: u8) -> Role {
    match row {
        KICK => Role::Kick,
        SNARE | RIM | CLAP => Role::Snare,
        LOW_TOM | MID_TOM | HIGH_TOM => Role::Tom,
        HAT => Role::Hat,
        OPEN_HAT => Role::OpenHat,
        RIDE | CRASH => Role::Cymbal,
        r if usize::from(r) < VARIANCE_ROWS => Role::Perc,
        _ => Role::Other,
    }
}

/// A written hit of a bar: start (ticks from the bar's start), row (or [`OTHER`]), pitch,
/// length, velocity, and the sound variation it names (see [`crate::variation_of`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SrcHit {
    pub tick: i64,
    pub row: u8,
    pub pitch: u8,
    pub length: i64,
    pub velocity: u8,
    pub var: u8,
}

/// A hit of the variation; `kept`: a written hit where it was written (its velocity may move).
/// `var`: the sound variation it plays: a written hit's own (and its ratchet's), else the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Out {
    pub tick: i64,
    pub row: u8,
    pub pitch: u8,
    pub length: i64,
    pub velocity: u8,
    pub kept: bool,
    pub var: u8,
}

/// The two controls, each 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub intensity: f32,
    pub predict: f32,
}

/// What a track's variation is made on: its bar (ticks, the steps of its grid in it, beats),
/// the bars of a pass, each row's note, the rows a change may add hits on (bit per row:
/// sounding, not muted), and the seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kit {
    pub bar_ticks: i64,
    pub bars: i64,
    pub steps: i64,
    pub beats: i64,
    pub notes: [u8; VARIANCE_ROWS],
    pub usable: u16,
    pub seed: u64,
}

impl Kit {
    fn n(&self) -> i64 {
        self.steps.max(1)
    }

    /// Where step `k` of the bar starts (as the app's grid places it).
    pub fn at(&self, k: i64) -> i64 {
        let n = self.n();
        let bar = self.bar_ticks.max(1);
        let (c, r) = (k.div_euclid(n), k.rem_euclid(n));
        c * bar + (2 * r * bar + n) / (2 * n)
    }

    /// The step tick `t` of the bar is in.
    pub fn index(&self, t: i64) -> i64 {
        let n = self.n();
        let bar = self.bar_ticks.max(1);
        let mut k = t.div_euclid(bar) * n + (t.rem_euclid(bar) * n) / bar;
        while self.at(k + 1) <= t {
            k += 1;
        }
        while self.at(k) > t {
            k -= 1;
        }
        k
    }

    fn beat(&self, k: i64) -> bool {
        (k * self.beats.max(1)) % self.n() == 0
    }

    fn eighth(&self, k: i64) -> bool {
        (k * 2 * self.beats.max(1)) % self.n() == 0
    }

    /// On every other beat from the second (2 and 4 in 4/4).
    fn backbeat(&self, k: i64) -> bool {
        self.beat(k) && (k * self.beats.max(1) / self.n()) % 2 == 1
    }

    /// The row written pitch `p` is on.
    pub fn row_of(&self, p: u8) -> u8 {
        self.notes.iter().position(|n| *n == p).and_then(|r| u8::try_from(r).ok()).unwrap_or(OTHER)
    }

    fn usable(&self, row: u8) -> bool {
        row < 16 && self.usable & (1 << row) != 0
    }

    fn first_usable(&self, rows: &[u8]) -> Option<u8> {
        rows.iter().copied().find(|r| self.usable(*r))
    }

    fn note(&self, row: u8) -> u8 {
        self.notes.get(usize::from(row)).copied().unwrap_or(36)
    }
}

/// One bar to vary: the kit, its written hits (sorted), its bar and phrase bar.
#[derive(Clone, Copy, Debug)]
pub struct Bar<'a> {
    pub kit: &'a Kit,
    pub src: &'a [SrcHit],
    pub abs: i64,
    pub phrase: i64,
}

/// Which decision a draw is for.
#[derive(Clone, Copy)]
enum What {
    Velocity = 1,
    Drop,
    Ghost,
    HatExtra,
    HatLine,
    OpenSwap,
    KickExtra,
    KickMore,
    Ratchet,
    RatchetKind,
    Structure,
    FillHere,
    FillSize,
    DropOut,
    DropOutHere,
    Rework,
}

const RULE: u64 = 0x5255_4c45_0000_0000;
const CHANCE: u64 = 0x4348_414e_0000_0000;
const CHOOSE: u64 = 0x4348_4f4f_0000_0000;

fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A draw in [0, 1).
fn draw(seed: u64, key: u64, what: What, a: i64) -> f32 {
    let h = mix64(seed ^ mix64(key ^ ((what as u64) << 48) ^ mix64(a as u64).rotate_left(17)));
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// The threshold of a change with chance `p` at full ramp, ramping in from `from` to `to`: with
/// draw `u`, the change happens at intensity `y` exactly when `u < p * ramp(y)`.
fn thr(u: f32, p: f32, from: f32, to: f32) -> f32 {
    if u < p { from + (to - from) * u / p } else { NEVER }
}

impl Bar<'_> {
    fn key(&self, chance: bool) -> u64 {
        if chance { CHANCE ^ (self.abs as u64).wrapping_mul(0x2545_f491_4f6c_dd1d) } else { RULE ^ self.phrase.rem_euclid(8) as u64 }
    }

    /// Whether change `what` about `a` is drawn by chance (else by rule) at predictability `x`.
    fn chance(&self, what: What, a: i64, x: f32) -> bool {
        draw(self.kit.seed, CHOOSE ^ (self.abs as u64).wrapping_mul(0x9e37_79b9), what, a) < x
    }

    /// The draw for change `what` about `a`.
    fn u(&self, what: What, a: i64, x: f32) -> f32 {
        draw(self.kit.seed, self.key(self.chance(what, a, x)), what, a)
    }

    /// The bar before.
    fn before(&self) -> Bar<'_> {
        Bar { abs: self.abs - 1, phrase: self.phrase - 1, ..*self }
    }

    fn in_step(&self, k: i64) -> impl Iterator<Item = &SrcHit> {
        let (lo, hi) = (self.kit.at(k), self.kit.at(k + 1));
        self.src.iter().filter(move |h| h.tick >= lo && h.tick < hi)
    }

    fn has(&self, k: i64, row: u8) -> bool {
        (0..self.kit.n()).contains(&k) && self.in_step(k).any(|h| h.row == row)
    }
}

/// A bar's fill: how deep (beats from the bar's end) it can reach, and its thresholds' start
/// and rise a beat deeper.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fill {
    beats: f32,
    base: f32,
    per: f32,
}

/// The fill bar `b` can have (by the phrase, or by chance), at predictability `x`.
fn fill_of(b: &Bar<'_>, x: f32) -> Option<Fill> {
    let big = if b.chance(What::Structure, 0, x) {
        let key = b.key(true);
        if draw(b.kit.seed, key, What::FillHere, 0) >= 0.25 {
            return None;
        }
        draw(b.kit.seed, key, What::FillSize, 0) < 0.4
    } else if b.phrase.rem_euclid(8) == 7 {
        true
    } else if b.phrase.rem_euclid(4) == 3 {
        false
    } else {
        return None;
    };
    let beats = b.kit.beats.max(1) as f32;
    Some(if big { Fill { beats, base: 0.28, per: 0.13 } } else { Fill { beats: beats.min(2.0), base: 0.32, per: 0.14 } })
}

/// The threshold of step `k` of fill `f`: deeper steps (further from the bar's end) later, and
/// every other step from 0.55 only.
fn fill_threshold(kit: &Kit, f: Fill, k: i64) -> f32 {
    let n = kit.n();
    if !(0..n).contains(&k) {
        return NEVER;
    }
    let depth = (n - k) as f32 * kit.beats.max(1) as f32 / n as f32;
    if depth > f.beats + 1e-4 {
        return NEVER;
    }
    let t = f.base + f.per * depth;
    if (n - 1 - k) % 2 == 1 { t.max(0.55) } else { t }
}

/// The first step fill `f` can reach.
fn fill_from(kit: &Kit, f: Fill) -> i64 {
    (0..kit.n()).find(|k| fill_threshold(kit, f, *k) < NEVER).unwrap_or(kit.n())
}

/// The intensity from which bar `b` drops out (no kick, no hats), NEVER where it does not.
fn drop_out(b: &Bar<'_>, x: f32) -> f32 {
    let here =
        if b.chance(What::DropOutHere, 0, x) { draw(b.kit.seed, b.key(true), What::DropOutHere, 0) < 0.1 } else { b.phrase.rem_euclid(8) == 6 };
    if here { 0.85 + 0.12 * b.u(What::DropOut, 0, x) } else { NEVER }
}

/// The intensity from which step `k` of bar `b` is a fill's (NEVER where none reaches).
fn step_fill(b: &Bar<'_>, k: i64, x: f32) -> f32 {
    fill_of(b, x).map_or(NEVER, |f| fill_threshold(b.kit, f, k))
}

fn vel(v: f32) -> u8 {
    v.round().clamp(1.0, 127.0) as u8
}

/// The hits of a step, gathered before they go out: one a row and tick (the first).
struct StepHits {
    hits: [Out; 48],
    len: usize,
}

impl StepHits {
    fn push(&mut self, o: Out) {
        if self.hits[..self.len].iter().any(|h| h.row == o.row && h.tick == o.tick) {
            return;
        }
        if let Some(h) = self.hits.get_mut(self.len) {
            *h = o;
            self.len += 1;
        }
    }
}

/// A step being decided: its bar, place, controls, and where fills and drop-outs stand.
struct Step<'a> {
    b: &'a Bar<'a>,
    kit: &'a Kit,
    k: i64,
    n: i64,
    x: f32,
    y: f32,
    at: i64,
    end: i64,
    span: i64,
    t_fill: f32,
    filling: bool,
    dropping: bool,
}

impl Step<'_> {
    /// Room from `tick` to the bar's end.
    fn room(&self, tick: i64) -> i64 {
        (self.kit.bar_ticks - 1 - tick).max(1)
    }

    /// A hit on `row` at the step's start.
    fn add(&self, hits: &mut StepHits, row: u8, velocity: f32) {
        hits.push(Out {
            tick: self.at,
            row,
            pitch: self.kit.note(row),
            length: self.span.min(self.room(self.at)),
            velocity: vel(velocity),
            kept: false,
            var: 0,
        });
    }

    /// The step's written hits, as they play (dropped, covered, opened, ratcheted).
    fn written(&self, hits: &mut StepHits) {
        let (b, kit, k, x, y) = (self.b, self.kit, self.k, self.x, self.y);
        for h in b.in_step(k) {
            let r = role(h.row);
            let kept = Out { tick: h.tick, row: h.row, pitch: h.pitch, length: h.length, velocity: h.velocity, kept: true, var: h.var };
            if r == Role::Other {
                hits.push(kept);
                continue;
            }
            let a = h.tick * 32 + i64::from(h.row);
            let on_grid = h.tick == self.at;
            let anchor = (r == Role::Kick && h.tick == 0) || (r == Role::Snare && on_grid && kit.backbeat(k));
            if self.dropping && matches!(r, Role::Kick | Role::Hat | Role::OpenHat) {
                continue;
            }
            if self.filling && !(r == Role::Kick && kit.beat(k)) && (!anchor || y >= self.t_fill.max(0.85)) {
                continue;
            }
            // A written hit is dropped, or opened (a closed hat on an offbeat eighth) or
            // ratcheted, whichever comes first, for good: raising intensity never takes back what
            // it added.
            let t_drop = if anchor { NEVER } else { thr(b.u(What::Drop, a, x), 0.12, 0.05, 1.0) };
            let t_ratchet = if matches!(r, Role::Hat | Role::Snare) { thr(b.u(What::Ratchet, a, x), 0.22, 0.6, 1.0) } else { NEVER };
            let open = kit.first_usable(&[OPEN_HAT]).filter(|_| r == Role::Hat && on_grid && kit.eighth(k) && !kit.beat(k));
            let t_open = if open.is_some() { thr(b.u(What::OpenSwap, a, x), 0.3, 0.3, 0.9) } else { NEVER };
            if y >= t_drop && t_drop < t_ratchet.min(t_open) {
                continue;
            }
            let accent = match (on_grid && kit.beat(k), on_grid && kit.eighth(k)) {
                (true, _) => 6.0,
                (false, true) => 0.0,
                _ => -9.0,
            };
            let drift = (b.u(What::Velocity, a, x) - 0.5) * 24.0;
            let mut o = Out { velocity: vel(f32::from(h.velocity) + y * (accent + drift)), ..kept };
            if let Some(open) = open.filter(|_| y >= t_open) {
                o = Out { row: open, pitch: kit.note(open), kept: false, var: 0, ..o };
            }
            hits.push(o);
            if y >= t_ratchet {
                self.ratchet(hits, h, o.velocity, b.u(What::RatchetKind, a, x));
            }
        }
    }

    /// A ratchet: written hit `h` split in two or three (the tail on its written row).
    fn ratchet(&self, hits: &mut StepHits, h: &SrcHit, velocity: u8, u: f32) {
        let parts = if u < 0.7 { 2 } else { 3 };
        for p in 1..parts {
            let tick = h.tick + self.span * p / parts;
            if tick < self.end && tick < self.kit.bar_ticks - 1 {
                let velocity = vel(f32::from(velocity) * (1.0 - 0.18 * p as f32));
                hits.push(Out { tick, row: h.row, pitch: h.pitch, length: (self.span / parts).clamp(1, self.room(tick)), velocity, kept: false, var: h.var });
            }
        }
    }

    /// The crash on the bar after a fill (with a kick under it): from the intensity at which
    /// that fill began.
    fn crash(&self, hits: &mut StepHits) {
        if self.k != 0 {
            return;
        }
        let Some(f) = fill_of(&self.b.before(), self.x) else { return };
        if self.y < fill_threshold(self.kit, f, self.n - 1) {
            return;
        }
        if let Some(crash) = self.kit.first_usable(&[CRASH, RIDE, OPEN_HAT]) {
            self.add(hits, crash, 112.0);
        }
        if !self.dropping && self.kit.usable(KICK) {
            self.add(hits, KICK, 110.0);
        }
    }

    /// The fill's hit on this step: from the snare down the toms, rising; at the top a roll.
    fn fill(&self, hits: &mut StepHits) {
        let (kit, k, n) = (self.kit, self.k, self.n);
        let Some(f) = fill_of(self.b, self.x) else { return };
        let from = fill_from(kit, f);
        let len = (n - from).max(1);
        let mut voices = [0u8; 4];
        let mut nv = 0;
        let snare = kit.first_usable(&[SNARE, RIM, CLAP]);
        for r in snare.into_iter().chain([HIGH_TOM, MID_TOM, LOW_TOM].into_iter().filter(|r| kit.usable(*r))) {
            if let Some(v) = voices.get_mut(nv) {
                *v = r;
                nv += 1;
            }
        }
        if nv == 0 {
            return;
        }
        let part = usize::try_from((k - from) * nv as i64 / len).unwrap_or(0).min(nv - 1);
        let rise = (k - from) as f32 / len as f32;
        self.add(hits, voices.get(part).copied().unwrap_or(SNARE), 72.0 + 40.0 * rise);
        // The snare's last step in halves.
        if let Some(s) = snare.filter(|_| k == n - 1 && self.y >= self.t_fill.max(0.75)) {
            let tick = self.at + self.span / 2;
            if tick < kit.bar_ticks - 1 {
                hits.push(Out { tick, row: s, pitch: kit.note(s), length: (self.span / 2).clamp(1, self.room(tick)), velocity: 118, kept: false, var: 0 });
            }
        }
    }

    /// Ghost snares, closed hats and kick pickups added on this step.
    fn extras(&self, hits: &mut StepHits) {
        let (b, kit, k, n, x, y) = (self.b, self.kit, self.k, self.n, self.x, self.y);
        // Ghost snares, more of them next to the backbeats.
        if let Some(s) = kit.first_usable(&[SNARE, RIM, CLAP]).filter(|s| !kit.beat(k) && !b.has(k, *s)) {
            let near = kit.backbeat((k + 1).rem_euclid(n)) || (k > 0 && kit.backbeat(k - 1));
            let p = if near { 0.45 } else { 0.18 };
            if y >= thr(b.u(What::Ghost, k, x), p, 0.05, 0.7) {
                self.add(hits, s, 28.0 + 14.0 * b.u(What::Velocity, 1000 + k, x));
            }
        }
        if self.dropping {
            return;
        }
        // Closed hats between the written ones; a hat line of its own near the top.
        if let Some(hat) = kit.first_usable(&[HAT]).filter(|_| !b.has(k, OPEN_HAT)) {
            let written = b.src.iter().any(|h| role(h.row) == Role::Hat);
            let extra = written && y >= thr(b.u(What::HatExtra, k, x), 0.3, 0.1, 0.8);
            let line = b.u(What::Rework, 0, x) < 0.7 && y >= thr(b.u(What::HatLine, k, x), 0.8, 0.85, 1.0);
            if extra || line {
                self.add(hits, hat, if kit.eighth(k) { 72.0 } else { 52.0 } + 10.0 * b.u(What::Velocity, 2000 + k, x));
            }
        }
        // Kick pickups and doubles next to written kicks.
        if kit.usable(KICK) && !kit.beat(k) && [k - 1, k + 1, k - 2].into_iter().any(|j| b.has(j, KICK)) {
            let more = y >= thr(b.u(What::KickExtra, k, x), 0.25, 0.3, 0.9) || y >= thr(b.u(What::KickMore, k, x), 0.15, 0.85, 1.0);
            if more {
                self.add(hits, KICK, 84.0 + 16.0 * b.u(What::Velocity, 3000 + k, x));
            }
        }
    }
}

/// What sounds on step `k` of bar `b` at controls `c` (see the module text): each hit to `out`.
/// Allocates nothing.
pub fn step(b: &Bar<'_>, k: i64, c: Controls, out: &mut impl FnMut(Out)) {
    let kit = b.kit;
    let n = kit.n();
    if !(0..n).contains(&k) {
        return;
    }
    let y = if c.intensity.is_finite() { c.intensity.clamp(0.0, 1.0) } else { 0.0 };
    let x = if c.predict.is_finite() { c.predict.clamp(0.0, 1.0) } else { 0.0 };
    let at = kit.at(k);
    let end = kit.at(k + 1).min(kit.bar_ticks);
    let t_fill = step_fill(b, k, x);
    let s = Step { b, kit, k, n, x, y, at, end, span: (end - at).max(1), t_fill, filling: y >= t_fill, dropping: y >= drop_out(b, x) };
    let mut hits = StepHits { hits: [Out::default(); 48], len: 0 };
    s.written(&mut hits);
    s.crash(&mut hits);
    if s.filling {
        s.fill(&mut hits);
    } else {
        s.extras(&mut hits);
    }
    for o in &hits.hits[..hits.len] {
        out(*o);
    }
}

/// Every step of bar `b`, step `k` at controls `controls(k)`.
pub fn bar(b: &Bar<'_>, controls: impl Fn(i64) -> Controls, out: &mut impl FnMut(Out)) {
    for k in 0..b.kit.n() {
        step(b, k, controls(k), out);
    }
}

/// The track's lane on variance parameter `which` that plays (it has points and the track's
/// automation reads).
pub fn variance_lane<'a>(t: &'a Track, which: &str) -> Option<&'a soundcraft_model::AutomationLane> {
    if !t.mixer.automation_mode.reads() {
        return None;
    }
    t.automation
        .iter()
        .find(|l| matches!(&l.param, AutoParam::Plugin { slot: VARIANCE_LANE_SLOT, param } if param == which))
        .filter(|l| !l.points.is_empty())
}

/// The lane parameter of variance parameter `which` ([`INTENSITY`] or [`PREDICT`]).
pub fn variance_param(which: &str) -> AutoParam {
    AutoParam::Plugin { slot: VARIANCE_LANE_SLOT, param: which.to_string() }
}

/// The variance parameter a lane controls, if it is a variance lane.
pub fn variance_lane_param(p: &AutoParam) -> Option<&str> {
    match p {
        AutoParam::Plugin { slot: VARIANCE_LANE_SLOT, param } => Some(param.as_str()),
        _ => None,
    }
}

/// Track `t`'s controls at timeline position `at`: each its lane's value there, else `live`'s.
pub fn controls_at(t: &Track, at: Samples, live: Controls) -> Controls {
    let read = |which: &str, v: f32| variance_lane(t, which).map_or(v, |l| l.value_at(at, v).clamp(0.0, 1.0));
    Controls { intensity: read(INTENSITY, live.intensity), predict: read(PREDICT, live.predict) }
}

// ---- the shared table ------------------------------------------------------------------------

const FREE: u64 = u64::MAX;

struct Slot {
    track: AtomicU64,
    on: AtomicBool,
    /// bar ticks (32 bits) | steps (12) | beats (8) | bars (12).
    layout: AtomicU64,
    notes: [AtomicU64; 2],
    usable: AtomicU32,
    seed: AtomicU64,
    intensity: AtomicU32,
    predict: AtomicU32,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot {
            track: AtomicU64::new(FREE),
            on: AtomicBool::new(false),
            layout: AtomicU64::new(0),
            notes: [AtomicU64::new(0), AtomicU64::new(0)],
            usable: AtomicU32::new(0),
            seed: AtomicU64::new(0),
            intensity: AtomicU32::new(0),
            predict: AtomicU32::new(0),
        }
    }
}

/// The drum tracks with variance: each one's kit, whether it is on, and its live controls.
/// Written by the host from any thread, read by the audio thread (atomics only; a kit changed
/// while a block reads it may mix old and new for that block).
pub struct Variance {
    slots: [Slot; VARIANCE_TRACKS],
}

impl Default for Variance {
    fn default() -> Self {
        Variance { slots: std::array::from_fn(|_| Slot::default()) }
    }
}

impl std::fmt::Debug for Variance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Variance").finish_non_exhaustive()
    }
}

impl Variance {
    fn slot(&self, track: TrackId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0)
    }

    /// Gives `track` kit `kit`, or (`None`) frees its slot. False when every slot is taken by
    /// other tracks (nothing changes then). A new slot starts off.
    pub fn set(&self, track: TrackId, kit: Option<&Kit>) -> bool {
        let Some(kit) = kit else {
            if let Some(s) = self.slot(track) {
                s.on.store(false, Ordering::Release);
                s.track.store(FREE, Ordering::Release);
            }
            return true;
        };
        let store = |s: &Slot| {
            let layout = (kit.bar_ticks.clamp(0, u32::MAX.into()) as u64)
                | ((kit.steps.clamp(1, 4095) as u64) << 32)
                | ((kit.beats.clamp(1, 255) as u64) << 44)
                | ((kit.bars.clamp(1, 4095) as u64) << 52);
            s.layout.store(layout, Ordering::Release);
            for (i, w) in s.notes.iter().enumerate() {
                let word = (0..8).fold(0u64, |acc, j| acc | (u64::from(kit.notes.get(i * 8 + j).copied().unwrap_or(0)) << (8 * j)));
                w.store(word, Ordering::Release);
            }
            s.usable.store(u32::from(kit.usable), Ordering::Release);
            s.seed.store(kit.seed, Ordering::Release);
        };
        if let Some(s) = self.slot(track) {
            store(s);
            return true;
        }
        for s in &self.slots {
            if s.track.load(Ordering::Acquire) == FREE {
                s.on.store(false, Ordering::Release);
                store(s);
                if s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    return true;
                }
            }
        }
        false
    }

    /// Turns `track`'s variation on or off (it needs a slot, see [`Variance::set`]).
    pub fn set_on(&self, track: TrackId, on: bool) {
        if let Some(s) = self.slot(track) {
            s.on.store(on, Ordering::Release);
        }
    }

    /// `track`'s live controls (the pad's puck): what plays where it has no lane.
    pub fn set_controls(&self, track: TrackId, c: Controls) {
        if let Some(s) = self.slot(track) {
            s.intensity.store(c.intensity.clamp(0.0, 1.0).to_bits(), Ordering::Release);
            s.predict.store(c.predict.clamp(0.0, 1.0).to_bits(), Ordering::Release);
        }
    }

    /// `track`'s kit and live controls, while its variation is on.
    pub fn get(&self, track: TrackId) -> Option<(Kit, Controls)> {
        let s = self.slot(track)?;
        if !s.on.load(Ordering::Acquire) {
            return None;
        }
        let layout = s.layout.load(Ordering::Acquire);
        let words = [s.notes[0].load(Ordering::Acquire), s.notes[1].load(Ordering::Acquire)];
        let notes = std::array::from_fn(|r| ((words[r / 8] >> (8 * (r % 8))) & 0x7f) as u8);
        let kit = Kit {
            bar_ticks: (layout & 0xffff_ffff) as i64,
            steps: ((layout >> 32) & 0xfff) as i64,
            beats: ((layout >> 44) & 0xff) as i64,
            bars: ((layout >> 52) & 0xfff) as i64,
            notes,
            usable: (s.usable.load(Ordering::Acquire) & 0xffff) as u16,
            seed: s.seed.load(Ordering::Acquire),
        };
        let c =
            Controls { intensity: f32::from_bits(s.intensity.load(Ordering::Acquire)), predict: f32::from_bits(s.predict.load(Ordering::Acquire)) };
        (kit.bar_ticks > 0).then_some((kit, c))
    }

    /// Whether `track` has a slot.
    pub fn holds(&self, track: TrackId) -> bool {
        self.slot(track).is_some()
    }
}

// ---- playing ---------------------------------------------------------------------------------

/// A strip's state for its variation: its notes held and sounding (shared with the written
/// notes' scheduling), its note-offs to come (free-clock time, pitch), and room for a bar's
/// written hits.
pub(crate) struct State<'a> {
    pub(crate) held: &'a mut Vec<u8>,
    pub(crate) sounding: &'a mut Sounding,
    pub(crate) offs: &'a mut Vec<(Samples, u8)>,
    pub(crate) src: &'a mut Vec<SrcHit>,
}

/// The written hits of track `t` in the bar starting at tick `first`, as they would play (a code
/// pattern's from `passes`), into `src` (at most [`BAR_HITS`], within its capacity: nothing is
/// allocated), sorted.
fn gather(s: &Session, t: &Track, kit: &Kit, first: i64, passes: Option<(i64, i64)>, src: &mut Vec<SrcHit>) {
    src.clear();
    let sr = s.sample_rate;
    let room = BAR_HITS.min(src.capacity());
    'clips: for clip in t.clips() {
        if clip.muted {
            continue;
        }
        let ClipContent::Midi { sequence } = &clip.content else { continue };
        let base = s.tempo.samples_to_ticks(clip.start, sr);
        let clip_end = s.tempo.samples_to_ticks(clip.end(), sr);
        for n in &sequence.notes {
            let mut start = n.start;
            if let Some((k, ticks)) = passes.filter(|(_, t)| *t > 0)
                && super::PATTERN_CHANNELS.contains(&n.channel)
            {
                let q = start.div_euclid(ticks);
                if q != k {
                    continue;
                }
                start -= q * ticks;
            }
            let on = base.saturating_add(start);
            if on < first || on >= first.saturating_add(kit.bar_ticks) || on >= clip_end {
                continue;
            }
            if src.len() >= room {
                break 'clips;
            }
            src.push(SrcHit {
                tick: on - first,
                row: kit.row_of(n.pitch),
                pitch: n.pitch,
                length: n.length.max(1),
                velocity: n.velocity.max(1),
                var: crate::variation_of(n.release_velocity),
            });
        }
    }
    src.sort_unstable();
}

/// The bar a track's phrase counts from: where it came in on the bar (`origin`: the free clock
/// then, and how far it was ahead of the timeline), else 0.
fn phrase_origin(s: &Session, kit: &Kit, origin: Option<(Samples, Samples)>, len: Samples) -> i64 {
    let Some((o, ahead)) = origin else { return 0 };
    let tick = s.tempo.samples_to_ticks(o.saturating_sub(ahead), s.sample_rate);
    crate::pass_at(ahead, 0, len) * kit.bars.max(1) + tick.rem_euclid(kit.bar_ticks.max(1) * kit.bars.max(1)) / kit.bar_ticks.max(1)
}

/// Plays the block `[pos, pos + frames)` of track `t`'s variation (kit and live controls): split
/// at bar lines; in each bar the steps the block reaches, each decided at its own controls; the
/// hits starting in the block struck, their note-offs kept until they come.
#[allow(clippy::too_many_arguments)]
pub(crate) fn schedule(
    s: &Session,
    t: &Track,
    (pos, frames): (Samples, usize),
    inst: &mut dyn Plugin,
    st: State<'_>,
    live: &LiveInput<'_>,
    (kit, live_c): (Kit, Controls),
    (notes, origin): (Notes, Option<(Samples, Samples)>),
) {
    let sr = s.sample_rate;
    let bar_ticks = kit.bar_ticks.max(1);
    let pass_ticks = bar_ticks * kit.bars.max(1);
    let len = s.tempo.tick_to_samples(pass_ticks, sr);
    let clock0 = live.free_clock.unwrap_or(pos);
    let a0 = phrase_origin(s, &kit, origin, len);
    let early = if notes.groove.swing > 0.0 { TICKS_PER_QUARTER / 8 } else { 0 };
    // The time warp (see `warp`) moves hits either way, over bar lines too.
    let warp = notes.groove.warp;
    let reach = warp.map_or(0, |w| w.reach());
    let nudged = t.clips().iter().any(|c| super::timing::has_nudges(s, c.id));
    let mut at = 0usize;
    while at < frames {
        let p = pos.saturating_add(at as i64);
        let tick = s.tempo.samples_to_ticks(p, sr);
        // The tick a sample is in can round up to the next bar's first tick one sample early.
        let tick = if s.tempo.tick_to_samples(tick, sr) > p { tick - 1 } else { tick };
        let pass = live.free_clock.map_or(0, |c| crate::pass_at(c.saturating_add(at as i64), p, len));
        let first = tick - tick.rem_euclid(bar_ticks);
        let abs = pass * kit.bars.max(1) + tick.rem_euclid(pass_ticks) / bar_ticks;
        let bar_end = s.tempo.tick_to_samples(first.saturating_add(bar_ticks), sr);
        let n = usize::try_from(bar_end.saturating_sub(p)).unwrap_or(1).clamp(1, frames - at);
        let start = p.saturating_add(notes.from.saturating_sub(at) as i64);
        let end = p.saturating_add(n as i64);
        // Manual offsets (tangents fork, see `timing`): as far either way as one moves a hit.
        let nudge = if nudged { (super::timing::MAX_MS / 1000.0 * sr.as_f64()).ceil() as i64 } else { 0 };
        let lo = s.tempo.samples_to_ticks(start.saturating_sub(nudge), sr) - first - 1 - early - reach;
        let hi = s.tempo.samples_to_ticks(end.saturating_add(nudge), sr) - first + 1 + reach;
        // Warped, the bars beside it (of the same pass) can reach into this one.
        let (back, on) = (i64::from(warp.is_some() && lo < 0), i64::from(warp.is_some() && hi >= bar_ticks));
        for d in -back..=on {
            let (first, abs, lo, hi) = (first + d * bar_ticks, abs + d, lo - d * bar_ticks, hi - d * bar_ticks);
            if d != 0 && abs.div_euclid(kit.bars.max(1)) != pass {
                continue;
            }
            gather(s, t, &kit, first, notes.passes, st.src);
            let b = Bar { kit: &kit, src: st.src, abs, phrase: abs - a0 };
            let bar_start = s.tempo.tick_to_samples(first, sr);
            // A nudged hit stays in its bar; a warped one's bar moves with it.
            let bar = if warp.is_some() { (Samples::MIN, Samples::MAX) } else { (bar_start, bar_end) };
            let (k_lo, k_hi) = (kit.index(lo.clamp(0, bar_ticks - 1)), kit.index(hi.clamp(0, bar_ticks - 1)));
            for k in k_lo..=k_hi {
                let c = controls_at(t, s.tempo.tick_to_samples(first + kit.at(k), sr), live_c);
                // The modulation matrix wins over the lanes and the controls (tangents fork).
                let mods = live.mods.track(t.id);
                let c = Controls {
                    intensity: mods.value(&crate::ModParam::Variance(0)).map_or(c.intensity, |v| v.clamp(0.0, 1.0)),
                    predict: mods.value(&crate::ModParam::Variance(1)).map_or(c.predict, |v| v.clamp(0.0, 1.0)),
                };
                step(&b, k, c, &mut |o: Out| {
                    let on_tick = first.saturating_add(o.tick);
                    // A kept hit with a manual offset: written + offset, unswung, within its bar.
                    let manual = if nudged && o.kept { super::timing::manual_at(s, t, (on_tick, o.pitch), bar, warp) } else { None };
                    let before = b.src.iter().filter(|h| h.pitch == o.pitch).map(|h| first + h.tick);
                    let (on_at, off_at) = hit_at(s, notes.groove, (on_tick, o.length.max(1), o.pitch), manual, before);
                    // Struck only with room to keep its note-off, so nothing is left hanging.
                    if on_at < start || on_at >= end || super::NoteMutes::muted(notes.muted, o.pitch) || st.offs.len() >= OFFS.min(st.offs.capacity()) {
                        return;
                    }
                    let f = usize::try_from(on_at - pos).unwrap_or(0);
                    st.sounding.on(o.pitch, o.pitch);
                    inst.note_on_variant(f, o.pitch, mods.velocity(o.pitch, o.velocity.max(1)), o.var);
                    if !st.held.contains(&o.pitch) && st.held.len() < 128 {
                        st.held.push(o.pitch);
                    }
                    st.offs.push((clock0.saturating_add(off_at.max(on_at + 1) - pos), o.pitch));
                });
            }
        }
        at += n;
    }
    end_offs(inst, st.held, st.sounding, st.offs, clock0, frames);
}

/// Where a variation's hit (its tick, length and pitch) sounds and ends (samples): a manual offset
/// from its unswung place, else as the groove has it; `before`: the ticks of its pitch's hits.
fn hit_at(s: &Session, groove: super::Groove<'_>, (tick, len, pitch): (i64, i64, u8), manual: Option<Samples>, before: impl Iterator<Item = i64>) -> (Samples, Samples) {
    let sr = s.sample_rate;
    let off = tick.saturating_add(len);
    let g = super::Groove { swing: if manual.is_some() { 0.0 } else { groove.swing }, ..groove };
    let (a, b) = if g.warp.is_some() {
        let (a, b) = super::warp::hit_ticks(&g, pitch, tick, len, before);
        (super::midi::samples_at(s, a), super::midi::samples_at(s, b))
    } else if g.swing > 0.0 {
        (super::midi::swung_samples(s, tick, g.swing), super::midi::swung_samples(s, off, g.swing))
    } else {
        (s.tempo.tick_to_samples(tick, sr), s.tempo.tick_to_samples(off, sr))
    };
    let d = manual.unwrap_or(0);
    (a + d, b + d)
}

/// Before a block of a track that plays (`chase`: from a start or a seek): its note-offs to
/// come are dropped on a chase, and where its variation comes or goes (`was` to `on`) what
/// sounds is ended (but a pitch a live key holds), so nothing hangs or doubles.
pub(crate) fn switch(st: &mut State<'_>, (was, on): (&mut bool, bool), chase: bool, live: &super::live_midi::LiveNotes, inst: &mut dyn Plugin) {
    if chase {
        st.offs.clear();
    }
    if *was == on {
        return;
    }
    *was = on;
    st.sounding.clear();
    st.offs.clear();
    for note in st.held.drain(..) {
        if !live.holds(note) {
            inst.note_off(0, note);
        }
    }
}

/// Sends the note-offs due in the block of `frames` starting at free-clock time `clock0`.
pub(crate) fn end_offs(
    inst: &mut dyn Plugin,
    held: &mut Vec<u8>,
    sounding: &mut Sounding,
    offs: &mut Vec<(Samples, u8)>,
    clock0: Samples,
    frames: usize,
) {
    let horizon = clock0.saturating_add(frames as i64);
    let last = frames.saturating_sub(1) as i64;
    let mut i = 0;
    while let Some(&(when, pitch)) = offs.get(i) {
        if when < horizon {
            if let Some(q) = sounding.off(pitch) {
                inst.note_off(usize::try_from((when - clock0).clamp(0, last)).unwrap_or(0), q);
                held.retain(|h| *h != q);
            }
            offs.swap_remove(i);
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const BAR: i64 = 3840;

    fn kit() -> Kit {
        Kit {
            bar_ticks: BAR,
            bars: 4,
            steps: 16,
            beats: 4,
            notes: [36, 38, 37, 39, 41, 45, 48, 42, 46, 51, 49, 54, 70, 56],
            usable: (1 << 14) - 1,
            seed: 7,
        }
    }

    fn h(k: &Kit, row: u8, step: i64) -> SrcHit {
        SrcHit { tick: k.at(step), row, pitch: k.note(row), length: 240, velocity: 100, var: 0 }
    }

    /// Kick on 1 and 3, snare on 2 and 4, closed hats on the eighths.
    fn groove(k: &Kit) -> Vec<SrcHit> {
        let mut v = vec![h(k, KICK, 0), h(k, KICK, 8), h(k, SNARE, 4), h(k, SNARE, 12)];
        v.extend((0..8).map(|i| h(k, HAT, i * 2)));
        v.sort();
        v
    }

    fn c(intensity: f32, predict: f32) -> Controls {
        Controls { intensity, predict }
    }

    fn vary(k: &Kit, src: &[SrcHit], c: Controls, abs: i64) -> Vec<Out> {
        let mut out = Vec::new();
        bar(&Bar { kit: k, src, abs, phrase: abs }, |_| c, &mut |o| out.push(o));
        out
    }

    fn cells(v: &[Out]) -> BTreeSet<(u8, i64)> {
        v.iter().map(|o| (o.row, o.tick)).collect()
    }

    fn similarity(src: &[SrcHit], v: &[Out]) -> f32 {
        let a: BTreeSet<(u8, i64)> = src.iter().map(|h| (h.row, h.tick)).collect();
        let b = cells(v);
        a.intersection(&b).count() as f32 / a.union(&b).count().max(1) as f32
    }

    #[test]
    fn at_intensity_zero_it_is_the_source() {
        let k = kit();
        let src: Vec<Out> =
            groove(&k).iter().map(|h| Out { tick: h.tick, row: h.row, pitch: h.pitch, length: h.length, velocity: h.velocity, kept: true, var: 0 }).collect();
        for abs in 0..16 {
            for x in [0.0, 0.5, 1.0] {
                assert_eq!(vary(&k, &groove(&k), c(0.0, x), abs), src);
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_bars_and_another_seed_others() {
        let k = kit();
        let a: Vec<_> = (0..32).map(|b| vary(&k, &groove(&k), c(0.6, 1.0), b)).collect();
        assert_eq!(a, (0..32).map(|b| vary(&k, &groove(&k), c(0.6, 1.0), b)).collect::<Vec<_>>());
        let other = Kit { seed: 8, ..k };
        assert_ne!(a, (0..32).map(|b| vary(&other, &groove(&other), c(0.6, 1.0), b)).collect::<Vec<_>>());
    }

    #[test]
    fn far_left_repeats_every_eight_bars_with_fills_at_phrase_ends() {
        let k = kit();
        let bars: Vec<_> = (0..64).map(|b| vary(&k, &groove(&k), c(0.6, 0.0), b)).collect();
        for b in 8..64 {
            assert_eq!(bars[b], bars[b - 8], "bar {b}");
        }
        let toms = |v: &[Out]| v.iter().any(|o| role(o.row) == Role::Tom);
        for (b, v) in bars.iter().enumerate() {
            assert_eq!(toms(v), b % 4 == 3, "a fill at bar {b}?");
        }
        let fill = |v: &[Out]| v.iter().filter(|o| role(o.row) == Role::Tom).count();
        assert!(fill(&bars[7]) > fill(&bars[3]), "the 8th bar's fill is the bigger one");
        assert!(bars[4].iter().any(|o| o.row == CRASH && o.tick == 0), "a crash after a fill");
        assert!(!bars[2].iter().any(|o| o.row == CRASH));
    }

    #[test]
    fn far_right_never_comes_round() {
        let k = kit();
        let bars: Vec<_> = (0..256).map(|b| vary(&k, &groove(&k), c(0.5, 1.0), b)).collect();
        for period in 1..=128usize {
            assert!((period..256).any(|b| bars[b] != bars[b - period]), "repeats every {period} bars");
        }
        let toms = |v: &[Out]| v.iter().any(|o| role(o.row) == Role::Tom);
        assert!((0..256).any(|b| b % 4 != 3 && toms(&bars[b])), "fills off the phrase ends too");
    }

    #[test]
    fn similarity_falls_and_density_rises_with_intensity() {
        let k = kit();
        let mut last = (1.0f32, 0.0f32);
        for i in 1..=10 {
            let y = i as f32 / 10.0;
            let (mut sim, mut hits) = (0.0, 0.0);
            for x in [0.0, 0.5, 1.0] {
                for b in 0..64 {
                    let v = vary(&k, &groove(&k), c(y, x), b);
                    sim += similarity(&groove(&k), &v);
                    hits += v.len() as f32;
                }
            }
            let (sim, hits) = (sim / 192.0, hits / 192.0);
            eprintln!("intensity {y:.1}: similarity {sim:.2}, {hits:.1} hits a bar (source 12)");
            assert!(sim <= last.0 + 1e-6, "similarity at {y}: {sim} after {}", last.0);
            assert!(hits >= last.1 - 0.3, "density at {y}: {hits} after {}", last.1);
            last = (sim, hits);
        }
        assert!(last.1 > 18.0, "busy at the top");
    }

    /// Where no fill reaches (and below the drop-outs), raising intensity only adds hits and
    /// only takes written ones away: never the other way round.
    #[test]
    fn raising_intensity_only_adds_changes() {
        let k = kit();
        let src = groove(&k);
        for x in [0.0, 0.3, 0.7, 1.0] {
            for abs in 0..48 {
                let b = Bar { kit: &k, src: &src, abs, phrase: abs };
                for sk in 0..16 {
                    let mut prev: Option<(BTreeSet<(u8, i64)>, BTreeSet<(u8, i64)>)> = None;
                    for i in 0..=84 {
                        let y = i as f32 / 100.0;
                        if y >= step_fill(&b, sk, x) {
                            break;
                        }
                        let mut v = Vec::new();
                        step(&b, sk, c(y, x), &mut |o| v.push(o));
                        let added: BTreeSet<_> = v.iter().filter(|o| !o.kept).map(|o| (o.row, o.tick)).collect();
                        let kept: BTreeSet<_> = v.iter().filter(|o| o.kept).map(|o| (o.row, o.tick)).collect();
                        if let Some((pa, pk)) = &prev {
                            assert!(pa.is_subset(&added), "x {x} bar {abs} step {sk} at {y}: an addition went: {pa:?} then {added:?}, kept {kept:?}");
                            assert!(kept.is_subset(pk), "x {x} bar {abs} step {sk} at {y}: a written hit came back");
                        }
                        prev = Some((added, kept));
                    }
                }
            }
        }
    }

    #[test]
    fn a_fill_comes_in_from_the_bar_end_as_intensity_rises() {
        let k = kit();
        let src = groove(&k);
        let b = Bar { kit: &k, src: &src, abs: 7, phrase: 7 };
        let mut last = 0;
        for i in 0..=20 {
            let y = i as f32 / 20.0;
            let reached = (0..16).filter(|s| y >= step_fill(&b, *s, 0.0)).count();
            assert!(reached >= last);
            if reached > 0 {
                assert!(y >= step_fill(&b, 15, 0.0), "the last step first");
            }
            last = reached;
        }
        assert_eq!(last, 16, "the 8th bar's fill takes the whole bar at the top");
    }

    #[test]
    fn a_small_wiggle_changes_little() {
        let k = kit();
        let src = groove(&k);
        let (mut changed, mut bars) = (0usize, 0usize);
        for x in [0.0, 0.5, 1.0] {
            for v in [0.2f32, 0.45, 0.7] {
                for abs in 0..32 {
                    let a = cells(&vary(&k, &src, c(v - 0.01, x), abs));
                    let b = cells(&vary(&k, &src, c(v + 0.01, x), abs));
                    changed += a.symmetric_difference(&b).count();
                    bars += 1;
                }
            }
        }
        let per_bar = changed as f32 / bars as f32;
        eprintln!("a ±0.01 wiggle changes {per_bar:.2} hits a bar");
        assert!(per_bar < 0.6, "{per_bar}");
    }

    #[test]
    fn anchors_stay_below_point_eight_five() {
        let k = kit();
        let anchors = [(KICK, 0), (SNARE, 960), (SNARE, 2880)];
        for i in 1..=8 {
            let y = i as f32 / 10.0 + 0.04;
            for x in [0.0, 0.4, 1.0] {
                for b in 0..64 {
                    let v = vary(&k, &groove(&k), c(y, x), b);
                    for a in anchors {
                        assert!(v.iter().any(|o| (o.row, o.tick) == a), "{a:?} gone at {y}, bar {b}");
                    }
                }
            }
        }
    }

    #[test]
    fn changes_use_only_usable_rows_and_the_grid() {
        let usable = (1u16 << KICK) | (1 << SNARE) | (1 << HAT);
        let k = Kit { usable, ..kit() };
        let src = groove(&k);
        let written: BTreeSet<(u8, i64)> = src.iter().map(|h| (h.row, h.tick)).collect();
        for b in 0..64 {
            for o in vary(&k, &src, c(0.7, 0.7), b) {
                assert!(k.usable(o.row) || written.contains(&(o.row, o.tick)), "row {} added at bar {b}", o.row);
                assert!(o.tick + o.length < BAR);
            }
        }
        // An eighth grid and a triplet one: added hits start on a step, or (ratchets, rolls)
        // divide one.
        for steps in [8, 12] {
            let k = Kit { steps, ..kit() };
            let src = vec![h(&k, KICK, 0), h(&k, SNARE, steps / 4), h(&k, KICK, steps / 2), h(&k, SNARE, 3 * steps / 4)];
            for b in 0..32 {
                for o in vary(&k, &src, c(0.55, 0.5), b) {
                    let s = k.index(o.tick);
                    let span = k.at(s + 1) - k.at(s);
                    let on = (o.tick - k.at(s)) * 6 % span == 0;
                    assert!(on, "{steps} steps: {o:?} off the grid");
                }
            }
        }
    }

    #[test]
    fn a_drop_out_before_the_big_fill_at_the_top() {
        let k = kit();
        let v = vary(&k, &groove(&k), c(1.0, 0.0), 6);
        assert!(!v.iter().any(|o| matches!(role(o.row), Role::Kick | Role::Hat)), "{v:?}");
        assert!(vary(&k, &groove(&k), c(0.84, 0.0), 6).iter().any(|o| role(o.row) == Role::Kick), "only from 0.85");
    }

    #[test]
    fn the_table_keeps_kits_and_controls() {
        let v = Variance::default();
        let t = TrackId(9);
        assert!(v.get(t).is_none());
        assert!(v.set(t, Some(&kit())));
        assert!(v.get(t).is_none(), "off until turned on");
        v.set_on(t, true);
        v.set_controls(t, c(0.3, 0.8));
        let (k, ctl) = v.get(t).unwrap();
        assert_eq!(k, kit());
        assert_eq!(ctl, c(0.3, 0.8));
        assert!(v.set(t, None));
        assert!(v.get(t).is_none() && !v.holds(t));
        for i in 0..VARIANCE_TRACKS as u64 {
            assert!(v.set(TrackId(100 + i), Some(&kit())));
        }
        assert!(!v.set(TrackId(1), Some(&kit())), "full");
    }
}
