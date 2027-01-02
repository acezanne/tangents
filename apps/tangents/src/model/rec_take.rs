//! Recording a take the auto-automate way, the arithmetic (pure, unit tested; the app side is
//! `app::rec_lane`, `app::record` and `app::roll_record`, the lane's drawing `ui::scope_lane`).
//!
//! **A take** runs linearly from the moment rec is clicked while the arrangement loops under
//! it: its beats are counted on as `model::autoauto`'s captures are (a [`Capture`] gives the
//! raster and the picks). A piano roll take's events are stamped with the timeline's position
//! and a mark each time the loop went round; [`played`] reads them into notes on a straight
//! count of samples.
//!
//! **The default pick** ([`default_pick`]): the whole bars played. Notes: from the bar of the
//! first to the end of the bar of the last (a note struck a hair before a bar line belongs to
//! that bar). Audio: from the first bar line of the take to its last; under a bar, the whole
//! beats; under a beat, nothing.
//!
//! **The arrangement's cycle** ([`Lap`]): in an arrangement (or loop region) longer than a bar, a
//! take that ran through a whole round of it offers the last complete one instead ([`last_cycle`];
//! of notes: the last with any in it).
//!
//! **Kept as a part** ([`replaced`]): the selection, `l` ticks long, starting on song tick `s0`
//! (counted straight on from the arrangement's start), becomes a part that long: a note played
//! on song tick `x` lands at `(x - s0) mod l`. A note struck a hair before the selection's start
//! belongs to it (it sounds at the end of the loop before the next round, as it was heard).
//!
//! **Where its start sounds** (its anchor, see [`kept_anchor`]): a part as long as the
//! arrangement or shorter repeats on the arrangement's own bars, so it keeps its place: its
//! start sounds on `s0` and every `l` from there, as it was played. A part longer than the
//! arrangement plays through the loop wraps on the free clock, which counts from where playback
//! starts: its start sounds at the arrangement's start (anchor 0), so played from the top it
//! begins at its beginning, whatever bar of the arrangement the take began on. (Anchoring it
//! on `s0` there made the top play the part's last bars first: `(0 - s0) mod l` is its tail.)
//! The track's "start" (`app::parts`) moves that later by hand.
//!
//! **Added to the part** ([`overdub`]): the track's part (or its arrangement-long notes) plays
//! `p` ticks round, its window's start on song tick `anchor` and every `p`.
//! - Longer than it (`l > p`): the part is repeated to the new length (on its own phase, so it
//!   keeps sounding where it did against the take) and the take merged into that; longer than
//!   the arrangement too, the new part begins at the top (see [`kept_anchor`]), the old notes
//!   moving with the take.
//! - As long or shorter: the take is merged into the part where it was played; with `repeat`,
//!   once per `l` across the whole part (from the selection's place: tiles that do not fit at
//!   the part's ends are cut there). Repeat is the default where `l` divides `p`
//!   ([`repeats_by_default`]); the choice shows only where it applies ([`repeat_applies`]).
//!
//! Notes reaching past the end are cut there; two on one tick and pitch are one (the louder).

use crate::model::autoauto::{Capture, Region};
use crate::model::notes::NoteKey;
use soundcraft_engine::io::MidiTakeEvent;

/// How early (a fraction of a bar) a note may be struck and still belong to the bar after it.
pub const EARLY: f64 = 1.0 / 16.0;

/// A played note, on a straight count of samples: where it began and ended, its pitch and
/// velocity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Played {
    pub start: i64,
    pub end: i64,
    pub pitch: u8,
    pub velocity: u8,
}

/// The notes of a take's events (picked and sustained, see `crate::midi_rec`): positions as
/// stamped, plus `wrap` samples for each time the loop went round before them; a key still down
/// lasts until `now` (on the same count), a lost device's notes end where it was lost.
pub fn played(events: &[MidiTakeEvent], wrap: i64, now: i64) -> Vec<Played> {
    let mut out = Vec::new();
    // Down: (device, channel, key) → (start, velocity).
    let mut down: Vec<((u8, u8, u8), i64, u8)> = Vec::new();
    let mut wraps = 0i64;
    for e in events {
        if e.status == MidiTakeEvent::WRAP {
            wraps += wrap.max(0);
            continue;
        }
        let at = e.at + wraps;
        if e.status == MidiTakeEvent::LOST {
            down.retain(|(k, start, velocity)| {
                let gone = e.device == u8::MAX || k.0 == e.device;
                if gone {
                    out.push(Played { start: *start, end: at.max(start + 1), pitch: k.2, velocity: *velocity });
                }
                !gone
            });
            continue;
        }
        let (kind, key) = (e.status & 0xF0, e.data1 & 0x7F);
        let id = (e.device, e.status & 0x0F, key);
        let ended = |down: &mut Vec<((u8, u8, u8), i64, u8)>, out: &mut Vec<Played>| {
            if let Some(i) = down.iter().position(|d| d.0 == id) {
                let (_, start, velocity) = down.remove(i);
                out.push(Played { start, end: at.max(start + 1), pitch: key, velocity });
            }
        };
        if kind == 0x90 && e.data2 > 0 {
            // Struck again while down: the first ends here.
            ended(&mut down, &mut out);
            down.push((id, at, e.data2.clamp(1, 127)));
        } else if matches!(kind, 0x80 | 0x90) {
            ended(&mut down, &mut out);
        }
    }
    for (k, start, velocity) in down {
        out.push(Played { start, end: now.max(start + 1), pitch: k.2, velocity });
    }
    out.sort_by_key(|p| (p.start, p.pitch));
    out
}

/// The pick made when a take stops (see the module notes): `notes` are the played notes' (start,
/// end) in capture beats (none: an audio take).
pub fn default_pick(c: &Capture, notes: Option<&[(f64, f64)]>) -> Option<Region> {
    let bar = c.bar;
    let room_end = c.ceil_to(c.end(), bar);
    if let Some(notes) = notes.filter(|n| !n.is_empty()) {
        let first = notes.iter().map(|n| n.0).fold(f64::INFINITY, f64::min);
        let last = notes.iter().map(|n| n.0).fold(f64::NEG_INFINITY, f64::max);
        let from = c.floor_to(first + EARLY * bar, bar);
        let to = (c.floor_to(last + EARLY * bar, bar) + bar).min(room_end.max(from + bar));
        return Some(Region { from, to: to.max(from + bar), unit: bar });
    }
    for unit in [bar, c.beat] {
        let from = c.ceil_to(-EARLY * unit, unit);
        let to = c.floor_to(c.end(), unit);
        if to - from >= unit - 1e-9 {
            return Some(Region { from, to, unit });
        }
    }
    None
}

/// The round the transport goes while a take records: where on the song it begins, how long it
/// is (beats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lap {
    pub from: f64,
    pub len: f64,
}

impl Lap {
    /// The first of its boundaries at or after capture beat 0 of `c`, less a hair (`early`).
    fn first(&self, c: &Capture, early: f64) -> f64 {
        let at = self.from - c.origin;
        at + ((-early - at) / self.len).ceil().max(0.0) * self.len
    }

    /// Where it went round in take `c` (capture beats; none: it is no longer than a bar).
    pub fn lines(&self, c: &Capture) -> Vec<f64> {
        if self.len <= c.bar + 1e-6 {
            return Vec::new();
        }
        let first = self.first(c, 0.0);
        (0..).map(|k| first + f64::from(k) * self.len).skip_while(|l| *l < 1e-6).take_while(|l| *l <= c.end() + 1e-9).collect()
    }
}

/// The last complete cycle of `lap` in take `c` (`notes`: with a note struck in it, as
/// [`default_pick`]'s). None: the take holds none, or the arrangement is a bar or less.
pub fn last_cycle(c: &Capture, lap: Lap, notes: Option<&[(f64, f64)]>) -> Option<Region> {
    if lap.len <= c.bar + 1e-6 {
        return None;
    }
    // (Notes a hair before it are in it; audio has to be there.)
    let early = EARLY * c.bar;
    let first = lap.first(c, if notes.is_some() { early } else { 0.02 });
    let done = ((c.end() - first) / lap.len + 1e-6).floor() as i64;
    let cycles = (0..done).rev().map(|k| first + k as f64 * lap.len);
    let mut held = cycles.filter(|a| notes.is_none_or(|n| n.iter().any(|n| n.0 >= a - early && n.0 < a + lap.len - early)));
    held.next().map(|from| Region { from, to: from + lap.len, unit: c.bar })
}

/// A part made of notes: its notes (ticks from its start), its length and where its start
/// sounds on the song (0 ≤ anchor < len).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaped {
    pub notes: Vec<(NoteKey, u8)>,
    pub len: i64,
    pub anchor: i64,
}

/// The notes of `notes` (song ticks) that belong to a selection of `l` ticks from `s0`: those
/// struck from a hair (`early` ticks) before its start to as long before its end.
pub fn in_selection(notes: &[(NoteKey, u8)], s0: i64, l: i64, early: i64) -> Vec<(NoteKey, u8)> {
    notes.iter().copied().filter(|(n, _)| n.start >= s0 - early && n.start < s0 + l - early).collect()
}

/// Notes `new` (song ticks) snapped to `steps`: starts and ends on its lines, a step long at
/// least, one struck again not under the one before on its pitch.
pub fn quantized(new: &[(NoteKey, u8)], steps: crate::model::grid::Steps) -> Vec<(NoteKey, u8)> {
    let mut out: Vec<(NoteKey, u8)> = new
        .iter()
        .map(|(n, v)| {
            let start = steps.snap(n.start);
            let end = steps.snap(n.end()).max(steps.at(steps.index(start) + 1));
            (NoteKey { start, length: end - start, ..*n }, *v)
        })
        .collect();
    out.sort_by_key(|(n, v)| (n.pitch, n.start, std::cmp::Reverse(*v)));
    out.dedup_by_key(|(n, _)| (n.pitch, n.start));
    for i in 1..out.len() {
        let next = out[i].0;
        let n = &mut out[i - 1].0;
        if n.pitch == next.pitch && n.end() > next.start {
            n.length = next.start - n.start;
        }
    }
    out.sort_by_key(|(n, _)| (n.start, n.pitch));
    out
}

/// The anchor a part `len` long kept with its start on song tick `s0` gets over an arrangement
/// `total` ticks long (see the module notes): `s0` modulo its length where it repeats on the
/// arrangement's bars, the arrangement's start where it plays through the loop wraps.
pub fn kept_anchor(s0: i64, len: i64, total: i64) -> i64 {
    if len > total { 0 } else { s0.rem_euclid(len.max(1)) }
}

/// The selection's notes (song ticks, see [`in_selection`]) as a part of its own over an
/// arrangement `total` ticks long (see the module notes).
pub fn replaced(new: &[(NoteKey, u8)], s0: i64, l: i64, total: i64) -> Shaped {
    let l = l.max(1);
    let notes = new.iter().map(|(n, v)| (NoteKey { start: (n.start - s0).rem_euclid(l), ..*n }, *v)).collect();
    Shaped { notes: tidy(notes, l), len: l, anchor: kept_anchor(s0, l, total) }
}

/// Whether the repeat choice applies: an added selection `l` long shorter than the part `p`.
pub fn repeat_applies(l: i64, p: i64) -> bool {
    l > 0 && l < p
}

/// Whether an added selection repeats across the part unless told otherwise: it divides it.
pub fn repeats_by_default(l: i64, p: i64) -> bool {
    repeat_applies(l, p) && p % l == 0
}

/// The selection's notes (song ticks) added to `old` (window positions, `p` round, its start
/// sounding on song tick `anchor`) over an arrangement `total` ticks long; see the module notes.
pub fn overdub(old: &[(NoteKey, u8)], p: i64, anchor: i64, new: &[(NoteKey, u8)], (s0, l): (i64, i64), total: i64, repeat: bool) -> Shaped {
    let (p, l) = (p.max(1), l.max(1));
    if l > p {
        // The part repeated to the new length, on its own phase against the take's (which
        // starts the new part); where the new part's start sounds, as a kept part's does.
        let a = s0.rem_euclid(l);
        let mut notes: Vec<(NoteKey, u8)> = Vec::new();
        for (n, v) in old {
            let mut at = (anchor + n.start - a).rem_euclid(p);
            while at < l {
                notes.push((NoteKey { start: at, ..*n }, *v));
                at += p;
            }
        }
        notes.extend(new.iter().map(|(n, v)| (NoteKey { start: (n.start - s0).rem_euclid(l), ..*n }, *v)));
        return Shaped { notes: tidy(notes, l), len: l, anchor: kept_anchor(s0, l, total) };
    }
    let mut notes = old.to_vec();
    let q0 = (s0 - anchor).rem_euclid(p);
    for (n, v) in new {
        let d = (n.start - s0).rem_euclid(l);
        if repeat {
            let mut at = (q0 + d).rem_euclid(l);
            while at < p {
                notes.push((NoteKey { start: at, ..*n }, *v));
                at += l;
            }
        } else {
            notes.push((NoteKey { start: (q0 + d).rem_euclid(p), ..*n }, *v));
        }
    }
    Shaped { notes: tidy(notes, p), len: p, anchor: anchor.rem_euclid(p) }
}

/// Notes inside `len`: cut there, at least a tick, one per tick and pitch (the louder), in order.
fn tidy(notes: Vec<(NoteKey, u8)>, len: i64) -> Vec<(NoteKey, u8)> {
    let mut out: Vec<(NoteKey, u8)> = notes
        .into_iter()
        .filter(|(n, _)| n.start >= 0 && n.start < len)
        .map(|(n, v)| (NoteKey { length: n.length.min(len - n.start).max(1), ..n }, v))
        .collect();
    out.sort_by_key(|(n, v)| (n.start, n.pitch, std::cmp::Reverse(*v)));
    out.dedup_by_key(|(n, _)| (n.start, n.pitch));
    out
}

/// Where an audio loop `bars` long, its first bar on song bar `at` (counted straight on), sits on
/// an arrangement `arrangement` bars long: its phase in bars (see `recording::placement`). As a
/// piano roll part's (see [`kept_anchor`]): on the bars it was played on where it repeats on
/// the arrangement's, from the arrangement's start (0) where it is longer and plays through.
pub fn audio_phase(at: f64, bars: f64, arrangement: f64) -> f64 {
    let (l, a) = (bars.max(1e-9), arrangement.max(1e-9));
    let p = if l > a + 1e-9 { 0.0 } else { at.rem_euclid(a).rem_euclid(l) };
    // A hair under a whole length is the start again.
    if (p - l).abs() < 1e-9 { 0.0 } else { p }
}

/// How many times a selection `bars` long is written one after the other so the loop is at
/// least half a bar (an audio loop's shortest).
pub fn audio_repeats(bars: f64) -> u32 {
    if bars >= 0.5 - 1e-9 { 1 } else { (0.5 / bars.max(1e-6)).ceil().clamp(1.0, 64.0) as u32 }
}

/// A peak envelope of `channels` (the loudest of them), `per_beat` frames a beat, its first
/// frame on capture beat `at0`: one point (beat, peak 0…1) per `1/bins` of a beat.
pub fn envelope(channels: &[Vec<f32>], at0: f64, per_beat: f64, bins: usize) -> Vec<(f64, f32)> {
    let frames = channels.iter().map(Vec::len).max().unwrap_or(0);
    let step = (per_beat / bins.max(1) as f64).max(1.0);
    let mut out = Vec::new();
    let mut i = 0.0f64;
    while (i as usize) < frames {
        let (a, b) = (i as usize, ((i + step) as usize).min(frames));
        let peak = channels.iter().filter_map(|c| c.get(a..b.min(c.len()))).flatten().fold(0.0f32, |m, x| m.max(x.abs()));
        out.push((at0 + i / per_beat.max(1e-9), peak.min(1.0)));
        i += step;
    }
    out
}

#[cfg(test)]
mod tests;
