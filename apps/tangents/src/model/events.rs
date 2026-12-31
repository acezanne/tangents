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
//!
//! **Beyond the clock** ([`axis`]): where the arrangement went round, and the idle time the lane
//! leaves out.
//!
//! **Chords by hand only.** The chord category keeps what was chosen by hand. While a part, a row
//! or a structure plays ([`Led`]) the chords are its own: they are not kept, and the hand's chord
//! does not sound on through it.

use crate::model::autoauto::{Region, Unwrap};
use crate::model::sections::{Sounding, Step, from_take};
use std::collections::VecDeque;

pub mod audio;
pub mod axis;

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

    pub fn first(&self) -> Option<&Stamped<T>> {
        self.items.front()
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

/// Passages: the (from, to) capture beat stretches of `spans` (anything kept: a point or a
/// stretch), joined where less than `gap` beats of nothing lie between them, oldest first.
pub fn passages(mut spans: Vec<(f64, f64)>, gap: f64) -> Vec<(f64, f64)> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(last) if a - last.1 < gap => last.1 = last.1.max(b),
            _ => out.push((a, b.max(a))),
        }
    }
    out
}

/// The lane's window while the song plays: the last [`VIEW_BARS`] bars up to half a bar after
/// `end`, moving with it (the bar lines pass by as on tape).
pub fn rolling_window(end: f64, bar: f64) -> (f64, f64) {
    let bar = bar.max(1e-6);
    let to = end + bar / 2.0;
    (to - VIEW_BARS * bar, to)
}

/// The lane's window: the last [`VIEW_BARS`] bars up to the bar line after `end`.
pub fn window(end: f64, bar: f64) -> (f64, f64) {
    let bar = bar.max(1e-6);
    let to = ((end / bar - 1e-9).ceil() * bar).max(bar);
    (to - VIEW_BARS * bar, to)
}

/// A stretch a part, a row or a structure had the chords (no end: it still has them); `resumes`:
/// the chord chosen by hand before it sounded on after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Led {
    pub from: f64,
    pub to: Option<f64>,
    pub resumes: bool,
}

/// How many of them are remembered.
const LED_CAP: usize = 512;

/// The chord category: what the hand chose, from when.
#[derive(Clone, Debug)]
pub struct Chords {
    pub ring: Ring<Sounding>,
    led: VecDeque<Led>,
}

impl Default for Chords {
    fn default() -> Self {
        Chords { ring: Ring::new(CHORDS_CAP), led: VecDeque::new() }
    }
}

impl Chords {
    /// Whether a part has the chords now, by what was told last.
    pub fn is_led(&self) -> bool {
        self.led.back().is_some_and(|l| l.to.is_none())
    }

    /// A part has the chords from capture beat `at` on.
    pub fn led_from(&mut self, at: f64) {
        if !self.is_led() {
            self.led.push_back(Led { from: at, to: None, resumes: false });
            while self.led.len() > LED_CAP {
                self.led.pop_front();
            }
        }
    }

    /// It let go of them at capture beat `at`; `now`: the hand's choice that sounds
    /// on since (none: a new one stopped it).
    pub fn led_to(&mut self, at: f64, now: Option<&Sounding>) {
        // Called off before it came in: it never had them.
        if self.led.back().is_some_and(|l| l.to.is_none() && l.from >= at - 1e-9) {
            self.led.pop_back();
            return;
        }
        let resumes = now.is_some_and(|now| now.pick.is_some() && self.ring.last().is_some_and(|l| l.v == *now));
        if let Some(l) = self.led.back_mut().filter(|l| l.to.is_none()) {
            (l.to, l.resumes) = (Some(at.max(l.from)), resumes);
        }
    }

    /// Whether at capture beat `a` a part had the chords, or one had them since the choice made
    /// at `chosen` and it did not sound on.
    fn led_at(&self, chosen: f64, a: f64) -> bool {
        let since = self.led.iter().rev().take_while(|l| l.to.is_none_or(|t| t > chosen + 1e-9));
        let mut since = since.filter(|l| l.from >= chosen - 1e-9 && l.from <= a + 1e-9);
        since.any(|l| !l.resumes || l.to.is_none_or(|t| a < t - 1e-9))
    }

    /// Whether the hand chose anything in loop `r`.
    pub fn chosen_in(&self, r: Region) -> bool {
        self.ring.range(r.from, r.to).next().is_some()
    }

    /// A chord `now` chosen at capture beat `at`, coming in at `b` (`before` sounded until then,
    /// kept from `at` when nothing is): a chord waiting later never comes; the same as the last
    /// is no change.
    pub fn chord(&mut self, at: f64, b: f64, secs: f64, now: Sounding, before: Sounding) {
        if self.ring.is_empty() {
            self.ring.push(at.min(b), secs, before);
        }
        self.ring.cut_from(b);
        // (The same one again after a part is a choice.)
        if self.ring.last().is_some_and(|l| l.v == now && !self.led_at(l.at, b)) {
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

    /// The steps from the first in force at or before `a` through `b` (capture beats): off
    /// where a part had the chords.
    pub fn steps(&self, a: f64, b: f64) -> Vec<Step> {
        self.stretches(a, b).into_iter().map(|(s, _)| s).collect()
    }

    /// [`Self::steps`], each with whether it is a stretch a part had (nothing of the hand's).
    pub fn stretches(&self, a: f64, b: f64) -> Vec<(Step, bool)> {
        let first = self.ring.at_or_before(a);
        let own: Vec<&Stamped<Sounding>> = first.into_iter().chain(self.ring.range(a + 1e-6, b)).collect();
        let mut out = Vec::new();
        for (i, s) in own.iter().enumerate() {
            let end = own.get(i + 1).map_or(b, |n| n.at);
            let step = |at: f64, led: bool| {
                let pick = if led { None } else { s.v.pick.clone() };
                (Step { at, sound: Sounding { pick, ..s.v.clone() } }, led)
            };
            out.push(step(s.at, self.led_at(s.at, s.at.max(a))));
            // Where a part came in over it, and let go.
            let from = s.at.max(a);
            for l in self.led.iter().filter(|l| l.from >= s.at - 1e-9 && l.from < end) {
                for at in std::iter::once(l.from).chain(l.to).filter(|t| *t > from + 1e-9 && *t < end - 1e-9) {
                    let led = self.led_at(s.at, at);
                    if out.last().is_some_and(|o| o.1 != led) {
                        out.push(step(at, led));
                    }
                }
            }
        }
        out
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

/// The notes category's cap (entries).
pub const NOTES_CAP: usize = 16384;
/// How many of the newest notes a note-off looks through for its key (one held past that many
/// others lasts on to now).
const OFF_REACH: usize = 1024;

/// A note played in: its pitch, velocity, MIDI channel (0 … 15) and port, its length in capture
/// beats (none while the key is still down), and where the song was when it was struck (song
/// beats within its loop; none while stopped).
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub pitch: u8,
    pub vel: u8,
    pub ch: u8,
    pub port: u8,
    pub len: Option<f64>,
    pub song: Option<f64>,
    /// A knock by the mouse on a floating contraption, kept as the note its place has (see
    /// `soundcraft_dsp::plugins::contraption::note_at`): the track and the slot it stands in
    /// (none: the track's instrument).
    pub knock: Option<(u64, Option<usize>)>,
}

/// The notes category: each note-on opens a note, its note-off closes the last one open on the
/// same key.
#[derive(Clone, Debug)]
pub struct Notes {
    pub ring: Ring<Note>,
}

impl Default for Notes {
    fn default() -> Self {
        Notes { ring: Ring::new(NOTES_CAP) }
    }
}

/// A note of a loop: start and length (beats from the loop's start), pitch, velocity.
pub type LoopNote = (f64, f64, u8, u8);

impl Notes {
    /// Note `n` struck at capture beat `at` (one still held on its key ends there).
    pub fn on(&mut self, at: f64, secs: f64, n: Note) {
        self.off(at, n.port, n.ch, n.pitch);
        self.ring.push(at, secs, n);
    }

    /// The key let go at capture beat `at`: the last note open on it ends. Whether one did.
    pub fn off(&mut self, at: f64, port: u8, ch: u8, pitch: u8) -> bool {
        let open = self.ring.items.iter_mut().rev().take(OFF_REACH).find(|s| s.v.len.is_none() && (s.v.port, s.v.ch, s.v.pitch) == (port, ch, pitch));
        match open {
            Some(s) => {
                s.v.len = Some((at - s.at).max(1e-3));
                true
            }
            None => false,
        }
    }

    /// Where the oldest of the last notes still held began (one held longer than `most` beats, at
    /// capture beat `now`, is taken for lost).
    pub fn held(&self, now: f64, most: f64) -> Option<f64> {
        self.ring.items.iter().rev().take(64).filter(|s| s.v.len.is_none() && now - s.at < most).map(|s| s.at).reduce(f64::min)
    }

    /// The newest capture beat a note reaches (one held: where it began).
    pub fn newest(&self) -> Option<f64> {
        self.ring.items.iter().rev().take(64).map(|s| s.at + s.v.len.unwrap_or(0.0)).reduce(f64::max)
    }

    /// The notes struck in loop `r` (capture beats; `early` beats before its start and its
    /// end count as in, as a take's pick does), from its start; one still held lasts to `now`.
    /// `which`: the notes meant.
    pub fn in_loop(&self, r: Region, early: f64, now: f64, which: impl Fn(&Note) -> bool) -> Vec<LoopNote> {
        self.ring
            .range(r.from - early, r.to - early)
            .filter(|s| which(&s.v))
            .map(|s| (s.at - r.from, s.v.len.unwrap_or((now - s.at).max(1e-3)), s.v.pitch, s.v.vel))
            .collect()
    }

    /// Where the song was at the loop's start (song beats within its loop), by the first note
    /// in it struck while the song played.
    pub fn song_at(&self, r: Region, early: f64) -> Option<f64> {
        self.ring.range(r.from - early, r.to - early).find_map(|s| s.v.song.map(|g| g - (s.at - r.from)))
    }
}

/// A curve's cap (points), the curves a category keeps, and its points in all.
pub const CURVE_CAP: usize = 4096;
pub const MAX_CURVES: usize = 64;
pub const CURVES_TOTAL: usize = 32768;
/// Thinning: a point closer than this to the last (beats) takes its place; values closer than
/// this (travel) are one flat stretch (two points).
pub const BEAT_EPS: f64 = 1.0 / 64.0;
pub const VALUE_EPS: f32 = 0.002;

/// A point of a curve: the value (travel 0 … 1) and where the song was (as a note's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePoint {
    pub v: f32,
    pub song: Option<f64>,
}

/// What one control or controller did, by its key.
#[derive(Clone, Debug)]
pub struct Curve<K> {
    pub key: K,
    pub ring: Ring<CurvePoint>,
}

impl<K> Curve<K> {
    /// The value at capture beat `a`: linear between points, the first before them, the last
    /// after.
    pub fn value_at(&self, a: f64) -> Option<f32> {
        let i = self.ring.items.partition_point(|s| s.at <= a);
        match (i.checked_sub(1).and_then(|j| self.ring.items.get(j)), self.ring.items.get(i)) {
            (None, b) => b.map(|b| b.v.v),
            (Some(p), None) => Some(p.v.v),
            (Some(p), Some(q)) => {
                let f = if q.at - p.at <= 1e-12 { 1.0 } else { ((a - p.at) / (q.at - p.at)) as f32 };
                Some(p.v.v + (q.v.v - p.v.v) * f)
            }
        }
    }

    /// Whether it changed within capture beats `a` … `b`.
    pub fn moved_in(&self, a: f64, b: f64) -> bool {
        let pts: Vec<f32> = self.ring.range(a, b).map(|s| s.v.v).collect();
        let before = self.value_at(a);
        pts.iter().any(|v| before.is_none_or(|w| (v - w).abs() > VALUE_EPS))
    }
}

/// A category of curves (bound controls by their targets, controllers by their source).
#[derive(Clone, Debug)]
pub struct Curves<K> {
    pub curves: Vec<Curve<K>>,
}

impl<K> Default for Curves<K> {
    fn default() -> Self {
        Curves { curves: Vec::new() }
    }
}

impl<K: PartialEq + Clone> Curves<K> {
    /// Value `v` of `key` at capture beat `at`, thinned (see [`BEAT_EPS`]), within the caps.
    pub fn push(&mut self, key: &K, at: f64, secs: f64, p: CurvePoint) {
        let i = match self.curves.iter().position(|c| c.key == *key) {
            Some(i) => i,
            None => {
                if self.curves.len() >= MAX_CURVES {
                    // The curve that changed longest ago gives way.
                    let newest = |c: &Curve<K>| c.ring.last().map_or(0.0, |s| s.at);
                    let old = self.curves.iter().enumerate().min_by(|a, b| newest(a.1).total_cmp(&newest(b.1))).map(|(i, _)| i);
                    if let Some(o) = old {
                        self.curves.remove(o);
                    }
                }
                self.curves.push(Curve { key: key.clone(), ring: Ring::new(CURVE_CAP) });
                self.curves.len() - 1
            }
        };
        let items = &mut self.curves[i].ring.items;
        let n = items.len();
        let last = items.back().map(|l| (l.at, l.v.v)).filter(|l| at >= l.0 - 1e-9);
        if let Some((la, lv)) = last {
            let close = at - la < BEAT_EPS;
            let flat = (p.v - lv).abs() < VALUE_EPS && n >= 2 && items.get(n - 2).is_some_and(|q| (q.v.v - p.v).abs() < VALUE_EPS);
            if let Some(l) = items.back_mut().filter(|_| close || flat) {
                if close {
                    l.v = p;
                } else {
                    (l.at, l.secs) = (at, secs);
                }
                return;
            }
        }
        self.curves[i].ring.push(at, secs, p);
        while self.total() > CURVES_TOTAL {
            let oldest = self.curves.iter_mut().filter(|c| !c.ring.is_empty()).min_by(|a, b| a.ring.items[0].at.total_cmp(&b.ring.items[0].at));
            if let Some(c) = oldest {
                c.ring.items.pop_front();
            }
        }
    }

    /// Points kept in all.
    pub fn total(&self) -> usize {
        self.curves.iter().map(|c| c.ring.items.len()).sum()
    }

    pub fn newest(&self) -> Option<f64> {
        self.curves.iter().filter_map(|c| c.ring.last().map(|s| s.at)).reduce(f64::max)
    }

    pub fn oldest(&self) -> Option<f64> {
        self.curves.iter().filter_map(|c| c.ring.items.front().map(|s| s.at)).reduce(f64::min)
    }

    /// What is too old falls off (a curve left empty goes). Whether anything did.
    pub fn expire(&mut self, now: f64) -> bool {
        let mut gone = false;
        for c in &mut self.curves {
            gone |= c.ring.expire(now);
        }
        let n = self.curves.len();
        self.curves.retain(|c| !c.ring.is_empty());
        gone || n != self.curves.len()
    }

    pub fn clear(&mut self) {
        self.curves.clear();
    }

    /// Where the song was at capture beat `a`, by the first point in `a` … `b` with a song beat.
    pub fn song_at(&self, a: f64, b: f64) -> Option<f64> {
        self.curves.iter().flat_map(|c| c.ring.range(a, b)).find_map(|s| s.v.song.map(|g| g - (s.at - a)))
    }

    /// The last beat `key` changed.
    pub fn last_at(&self, key: &K) -> Option<f64> {
        self.curves.iter().find(|c| c.key == *key).and_then(|c| c.ring.last()).map(|s| s.at)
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
    /// The categories switched off, by name (all are on unless switched off; audio in is off
    /// unless switched on, see `audio`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    /// Audio in switched on (it taps the input: off unless asked for).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audio: bool,
    /// Audio in: the threshold (dB), the hold (ms) and the channels kept (none: the defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chans: Option<audio::Chans>,
    /// Idle time shown (hidden unless switched on, see `axis`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub idle: bool,
}

impl EventPrefs {
    pub fn is_on(&self, c: Cat) -> bool {
        if c == Cat::Audio {
            return self.audio;
        }
        !self.off.iter().any(|w| w == c.word())
    }

    pub fn set_on(&mut self, c: Cat, on: bool) {
        if c == Cat::Audio {
            self.audio = on;
            return;
        }
        self.off.retain(|w| w != c.word());
        if !on {
            self.off.push(c.word().to_string());
        }
    }

    pub fn threshold_db(&self) -> i32 {
        self.threshold.unwrap_or(audio::THRESHOLD_DB).clamp(audio::THRESHOLD_RANGE.0, audio::THRESHOLD_RANGE.1)
    }

    pub fn hold_ms(&self) -> u32 {
        self.hold.unwrap_or(audio::HOLD_MS).clamp(audio::HOLD_RANGE.0, audio::HOLD_RANGE.1)
    }

    pub fn chans(&self) -> audio::Chans {
        self.chans.unwrap_or_default()
    }
}

/// What the app keeps (see the module notes).
#[derive(Clone, Debug)]
pub struct EventMemory {
    pub clock: Clock,
    /// Per category: kept (all on unless switched off).
    pub on: [bool; 5],
    pub chords: Chords,
    pub notes: Notes,
    /// Bound controls' changes, by their targets (per axis: all it moves).
    pub controls: Curves<Vec<crate::model::matrix::Target>>,
    /// Controller data, by source.
    pub controllers: Curves<crate::controls::Control>,
    /// Audio in (its files are removed by the app as it lets them go).
    pub audio: audio::AudioMem,
    /// Where the arrangement went round.
    pub laps: axis::Laps,
    /// Bumped on every change (what the lane shows is made again then).
    pub serial: u64,
}

impl Default for EventMemory {
    fn default() -> Self {
        EventMemory {
            clock: Clock::default(),
            on: [true, true, true, true, false],
            chords: Chords::default(),
            notes: Notes::default(),
            controls: Curves::default(),
            controllers: Curves::default(),
            audio: audio::AudioMem::default(),
            laps: axis::Laps::default(),
            serial: 0,
        }
    }
}

impl EventMemory {
    pub fn is_on(&self, c: Cat) -> bool {
        self.on[c.index()]
    }

    /// Category `c` on or off; off forgets what it kept.
    pub fn set_on(&mut self, c: Cat, on: bool) {
        self.on[c.index()] = on;
        if !on {
            match c {
                Cat::Chords => self.chords.ring.clear(),
                Cat::Notes => self.notes.ring.clear(),
                Cat::Controls => self.controls.clear(),
                Cat::Controllers => self.controllers.clear(),
                Cat::Audio => {
                    // The caller removes the files first (see `app::events::audio`).
                    self.audio.segs.clear();
                }
            }
        }
        self.serial += 1;
    }

    /// Whether anything is kept.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.chords.ring.is_empty() && self.notes.ring.is_empty() && self.controls.curves.is_empty() && self.controllers.curves.is_empty()
    }

    /// The newest capture beat anything reaches.
    pub fn newest(&self) -> Option<f64> {
        let all = [self.chords.ring.last().map(|s| s.at), self.notes.newest(), self.controls.newest(), self.controllers.newest(), self.audio.newest()];
        all.into_iter().flatten().reduce(f64::max)
    }

    /// The oldest capture beat anything kept begins at.
    pub fn oldest(&self) -> Option<f64> {
        let all = [
            self.chords.ring.items.front().map(|s| s.at),
            self.notes.ring.items.front().map(|s| s.at),
            self.controls.oldest(),
            self.controllers.oldest(),
            self.audio.oldest(),
        ];
        all.into_iter().flatten().reduce(f64::min)
    }

    /// The newest thing of each category: from … to (capture beats).
    pub fn newest_spans(&self) -> impl Iterator<Item = (f64, f64)> {
        let point = |at: Option<f64>| at.map(|a| (a, a));
        let all = [
            point(self.chords.ring.last().map(|s| s.at)),
            self.notes.ring.last().map(|s| (s.at, s.at + s.v.len.unwrap_or(0.0))),
            point(self.controls.newest()),
            point(self.controllers.newest()),
            self.audio.segs.back().map(|k| (k.at, k.at + k.beats)),
        ];
        all.into_iter().flatten()
    }

    /// The passages kept (see [`passages`]): what is kept, in stretches apart by `bar` beats or
    /// more of nothing.
    pub fn passages(&self, bar: f64) -> Vec<(f64, f64)> {
        let mut spans: Vec<(f64, f64)> = Vec::new();
        spans.extend(self.chords.ring.items.iter().map(|s| (s.at, s.at)));
        spans.extend(self.notes.ring.items.iter().map(|s| (s.at, s.at + s.v.len.unwrap_or(0.0))));
        for c in self.controls.curves.iter().map(|c| &c.ring).chain(self.controllers.curves.iter().map(|c| &c.ring)) {
            spans.extend(c.items.iter().map(|s| (s.at, s.at)));
        }
        spans.extend(self.audio.segs.iter().map(|k| (k.at, k.at + k.beats)));
        passages(spans, bar)
    }

    /// What is older than the memory's reach falls off. Whether anything did.
    pub fn expire(&mut self, secs: f64) -> bool {
        let gone = self.chords.ring.expire(secs) | self.notes.ring.expire(secs) | self.controls.expire(secs) | self.controllers.expire(secs);
        if gone {
            self.serial += 1;
        }
        gone
    }
}

#[cfg(test)]
mod tests;
