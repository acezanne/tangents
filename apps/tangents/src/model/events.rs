//! The event memory, the arithmetic (pure, unit tested; the app side is `app::events`, the
//! lane's drawing `ui::scope_lane`).
//!
//! **What it keeps.** Everything played or changed while the app is open, in five categories
//! ([`Cat`]): chord, key and scale changes; bound control changes; controller data; MIDI notes
//! in; audio in. Each category is a bounded ring ([`Ring`]): at most its cap of entries, and
//! none older than [`MEMORY_SECS`] of wall time (the oldest fall off as new ones come in, and
//! on [`EventMemory::expire`]). Nothing grows without bound.
//!
//! **The time axis** ([`Clock`]): capture beats, a count of quarter notes that only goes
//! forward while the app is open. While the transport plays it follows the song (its wraps at
//! the arrangement loop counted straight on, see `autoauto::Unwrap`); while it rests it runs on
//! the wall clock at the tempo. Every stretch begins so that the song's bar lines fall on whole
//! bars of capture beats (a stopped stretch begins on the next bar line; a played one on the
//! next capture beat that is where the song is within its bar), so one grid of bars (capture
//! beat 0 on a bar line) holds over all of it and a loop picked anywhere has a musical length.
//!
//! **The window** ([`window`]): the lane shows the last [`VIEW_BARS`] bars up to the bar line
//! after the newest thing.

use crate::model::autoauto::{Region, Unwrap};
use crate::model::sections::{Sounding, Step, from_take};
use std::collections::VecDeque;

/// How long the memory keeps anything (wall seconds).
pub const MEMORY_SECS: f64 = 600.0;
/// The caps, per category (entries).
pub const CHORDS_CAP: usize = 4096;
/// The lane's window, bars.
pub const VIEW_BARS: f64 = 16.0;

/// The five categories, in the lane's order (top to bottom when it is open).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cat {
    Chords,
    Controls,
    Controllers,
    Notes,
    Audio,
}

impl Cat {
    pub const ALL: [Cat; 5] = [Cat::Chords, Cat::Controls, Cat::Controllers, Cat::Notes, Cat::Audio];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Its lowercase name.
    pub fn word(self) -> &'static str {
        match self {
            Cat::Chords => "chords",
            Cat::Controls => "controls",
            Cat::Controllers => "controllers",
            Cat::Notes => "notes in",
            Cat::Audio => "audio in",
        }
    }

    /// What it keeps, as a tip.
    pub fn tip(self) -> &'static str {
        match self {
            Cat::Chords => "chord, key and scale changes",
            Cat::Controls => "changes of the controls on screen",
            Cat::Controllers => "controller data: midi cc, pitch bend, aftertouch, gamepads",
            Cat::Notes => "midi notes played in",
            Cat::Audio => "audio in, above the threshold",
        }
    }
}

/// Something kept: its capture beat, the wall second it came in (for the expiry), what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamped<T> {
    pub at: f64,
    pub secs: f64,
    pub v: T,
}

/// A bounded ring of what came in, ordered by capture beat.
#[derive(Clone, Debug)]
pub struct Ring<T> {
    items: VecDeque<Stamped<T>>,
    cap: usize,
}

impl<T> Ring<T> {
    pub fn new(cap: usize) -> Ring<T> {
        Ring { items: VecDeque::new(), cap: cap.max(1) }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[cfg(test)]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Stamped<T>> {
        self.items.iter()
    }

    pub fn last(&self) -> Option<&Stamped<T>> {
        self.items.back()
    }

    /// `v` at capture beat `at` (kept in order: one earlier than the newest goes in its place),
    /// the oldest dropped at the cap.
    pub fn push(&mut self, at: f64, secs: f64, v: T) {
        let i = self.items.partition_point(|s| s.at <= at);
        self.items.insert(i, Stamped { at, secs, v });
        while self.items.len() > self.cap {
            self.items.pop_front();
        }
    }

    /// Everything that came in before wall second `now - MEMORY_SECS` falls off. Whether any did.
    pub fn expire(&mut self, now: f64) -> bool {
        let n = self.items.len();
        self.items.retain(|s| s.secs >= now - MEMORY_SECS);
        self.items.len() != n
    }

    /// What lies in capture beats `a` … `b` (from inclusive, to exclusive).
    pub fn range(&self, a: f64, b: f64) -> impl Iterator<Item = &Stamped<T>> {
        let i = self.items.partition_point(|s| s.at < a - 1e-9);
        self.items.range(i..).take_while(move |s| s.at < b - 1e-9)
    }

    /// The last thing at or before capture beat `a`.
    pub fn at_or_before(&self, a: f64) -> Option<&Stamped<T>> {
        let i = self.items.partition_point(|s| s.at <= a + 1e-9);
        i.checked_sub(1).and_then(|j| self.items.get(j))
    }

    /// Drops everything from capture beat `b` on (a newer choice replaces what was waiting).
    pub fn cut_from(&mut self, b: f64) {
        while self.items.back().is_some_and(|s| s.at >= b - 1e-9) {
            self.items.pop_back();
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Where the app is now, for the [`Clock`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    /// Wall seconds (any fixed origin).
    pub secs: f64,
    pub bpm: f64,
    /// A bar, quarter notes.
    pub bar: f64,
    /// Playing: the song's position (beats within its loop) and the loop's length.
    pub song: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    Idle { secs: f64, bpm: f64 },
    Playing { song: Unwrap, from: f64 },
}

/// The capture beat now (see the module notes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clock {
    base: f64,
    anchor: Option<Anchor>,
    last: f64,
}

impl Clock {
    /// The capture beat at `n` (never less than one asked before).
    pub fn beat(&mut self, n: Now) -> f64 {
        let b = match (&mut self.anchor, n.song) {
            (Some(Anchor::Idle { secs, bpm }), None) if (*bpm - n.bpm).abs() < 1e-9 => Some(self.base + (n.secs - *secs).max(0.0) * *bpm / 60.0),
            (Some(Anchor::Playing { song, from }), Some((pos, len))) if (song.len - len.max(1e-9)).abs() < 1e-9 => {
                let u = song.beats(pos);
                let b = self.base + (u - *from);
                // A jump back (not a wrap): a new stretch.
                (u >= *from - 1e-9 && b >= self.last - 1e-9).then_some(b)
            }
            _ => None,
        };
        let b = b.unwrap_or_else(|| self.anchor_at(n));
        self.last = self.last.max(b);
        self.last
    }

    /// The beat now by the old anchor, then a new stretch from there.
    fn anchor_at(&mut self, n: Now) -> f64 {
        let bar = n.bar.max(1e-6);
        let current = match self.anchor {
            Some(Anchor::Idle { secs, bpm }) => self.base + (n.secs - secs).max(0.0) * bpm / 60.0,
            Some(Anchor::Playing { .. }) | None => self.last,
        };
        let was_idle = matches!(self.anchor, Some(Anchor::Idle { .. }));
        match n.song {
            None => {
                // A tempo change while stopped goes straight on; a stop begins on a bar line.
                self.base = if was_idle || self.anchor.is_none() { current } else { (current / bar - 1e-9).ceil() * bar };
                self.anchor = Some(Anchor::Idle { secs: n.secs, bpm: n.bpm });
            }
            Some((pos, len)) => {
                let mut song = Unwrap::new(len);
                let u = song.beats(pos);
                self.base = current + (u - current).rem_euclid(bar);
                self.anchor = Some(Anchor::Playing { song, from: u });
            }
        }
        self.base
    }

    /// The last beat asked.
    pub fn last(&self) -> f64 {
        self.last
    }
}

/// The lane's window: the last [`VIEW_BARS`] bars up to the bar line after `end`.
pub fn window(end: f64, bar: f64) -> (f64, f64) {
    let bar = bar.max(1e-6);
    let to = ((end / bar - 1e-9).ceil() * bar).max(bar);
    (to - VIEW_BARS * bar, to)
}

/// The chord category: what sounded from when.
#[derive(Clone, Debug)]
pub struct Chords {
    pub ring: Ring<Sounding>,
}

impl Default for Chords {
    fn default() -> Self {
        Chords { ring: Ring::new(CHORDS_CAP) }
    }
}

impl Chords {
    /// A chord `now` chosen at capture beat `at`, coming in at `b` (`before` sounded until then,
    /// kept from `at` when nothing is): a chord waiting later never comes; the same as the last
    /// is no change.
    pub fn chord(&mut self, at: f64, b: f64, secs: f64, now: Sounding, before: Sounding) {
        if self.ring.is_empty() {
            self.ring.push(at.min(b), secs, before);
        }
        self.ring.cut_from(b);
        if self.ring.last().is_some_and(|l| l.v == now) {
            return;
        }
        self.ring.push(b, secs, now);
    }

    /// The key and scale from capture beat `b` on: the chord in force goes on in it, one waiting
    /// comes in in it.
    pub fn key(&mut self, b: f64, secs: f64, root: u8, mode: &str) {
        let Some(prev) = self.ring.at_or_before(b).cloned() else { return };
        for s in self.ring.items.iter_mut().filter(|s| s.at > b + 1e-9) {
            s.v.root = root;
            s.v.mode = mode.to_string();
        }
        let sound = Sounding { root, mode: mode.to_string(), ..prev.v.clone() };
        if sound == prev.v {
            return;
        }
        if (prev.at - b).abs() < 1e-9 {
            if let Some(s) = self.ring.items.iter_mut().rev().find(|s| (s.at - b).abs() < 1e-9) {
                s.v = sound;
            }
        } else {
            self.ring.push(b, secs, sound);
        }
    }

    /// The steps from the first in force at or before `a` through `b` (capture beats).
    pub fn steps(&self, a: f64, b: f64) -> Vec<Step> {
        let first = self.ring.at_or_before(a);
        first.into_iter().chain(self.ring.range(a + 1e-6, b)).map(|s| Step { at: s.at, sound: s.v.clone() }).collect()
    }

    /// A part's steps from the loop `r` (beats into it), as a take's pick makes them.
    pub fn part(&self, r: Region) -> Vec<Step> {
        let steps = self.steps(r.from, r.to);
        if steps.is_empty() {
            return steps;
        }
        from_take(&steps, r)
    }
}

/// The events lane's settings, app-wide (in the prefs).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EventPrefs {
    /// The lane hidden (it shows unless hidden).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Open: a lane per category.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// The categories switched off, by name (all are on unless switched off).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
}

impl EventPrefs {
    pub fn is_on(&self, c: Cat) -> bool {
        !self.off.iter().any(|w| w == c.word())
    }

    pub fn set_on(&mut self, c: Cat, on: bool) {
        self.off.retain(|w| w != c.word());
        if !on {
            self.off.push(c.word().to_string());
        }
    }
}

/// What the app keeps (see the module notes).
#[derive(Clone, Debug)]
pub struct EventMemory {
    pub clock: Clock,
    /// Per category: kept (all on unless switched off).
    pub on: [bool; 5],
    pub chords: Chords,
    /// Bumped on every change (what the lane shows is made again then).
    pub serial: u64,
}

impl Default for EventMemory {
    fn default() -> Self {
        EventMemory { clock: Clock::default(), on: [true; 5], chords: Chords::default(), serial: 0 }
    }
}

impl EventMemory {
    pub fn is_on(&self, c: Cat) -> bool {
        self.on[c.index()]
    }

    /// Category `c` on or off; off forgets what it kept.
    pub fn set_on(&mut self, c: Cat, on: bool) {
        self.on[c.index()] = on;
        if !on && c == Cat::Chords {
            self.chords.ring.clear();
        }
        self.serial += 1;
    }

    /// Whether anything is kept.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.chords.ring.is_empty()
    }

    /// The newest capture beat anything reaches.
    pub fn newest(&self) -> Option<f64> {
        self.chords.ring.last().map(|s| s.at)
    }

    /// What is older than the memory's reach falls off. Whether anything did.
    pub fn expire(&mut self, secs: f64) -> bool {
        let gone = self.chords.ring.expire(secs);
        if gone {
            self.serial += 1;
        }
        gone
    }
}

#[cfg(test)]
mod tests;
