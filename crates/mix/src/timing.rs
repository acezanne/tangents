//! Micro-timing (tangents fork): where a written note sounds, and why.
//!
//! A note is written at a place (its start tick); it may sound a little away from it. The
//! sources, in the order they apply:
//!
//! - **automatic**: the swing (shuffle, see `swing`: a warp of time, global or the track's own)
//!   then the autotouch's onset lag (see `touch`: tg-piano only);
//! - **manual**: an offset in milliseconds given to that one note (a hand-drawn note, a drum hit,
//!   or the notes a canvas shape renders), kept in the session's edit values under
//!   [`note_key`] (so it saves, undoes and bounces with the notes; the session format does not
//!   change); or to an audio track, all its clips ([`track_key`]: the clips are laid out again
//!   as the arrangement changes, the track stays). A manual offset **overrides** every automatic one: the note sounds at its written
//!   place plus the offset, unswung and without the touch's lag (the touch's velocity and its
//!   length change still apply). An offset of 0 is no offset: the note is automatic again.
//!
//! A **time warp** (see `warp`) moves the whole of a track, so it is added to either: a nudged
//! note is its offset away from where the warp has its written place.
//!
//! [`place`] is the one function that says where a note sounds: the scheduling (live and
//! bounced alike) and the editors' timing marks both ask it, so what is drawn is what is heard.
//!
//! A manual offset is kept within bounds when it is played (not when it is written, so it stays
//! right when its neighbours move): at most [`MAX_MS`] either way; never more than just under
//! half the way to the previous or next onset of the same pitch (so two notes of a pitch never
//! swap or land on one another, even both nudged towards each other); never before the clip's
//! start or the start of what plays (a part window's), so never before the arrangement's start;
//! never at or past the clip's end or the end of what plays (a part window's, the clip's): a
//! note at a loop's end stays inside it, so each pass plays it once. The whole note moves (its
//! end with it), so its length is kept, but it ends before the earliest the next note of its
//! pitch can start.

use soundcraft_midi::Note;
use soundcraft_model::{Clip, ClipId, Session, TrackId};
use soundcraft_time::Samples;

/// The most a manual offset moves a note either way (ms).
pub const MAX_MS: f64 = 100.0;
/// The edit values' keys of manual offsets start with this.
pub const PREFIX: &str = "nudge.";
/// The share of the way to a neighbour of the same pitch a manual offset may use: just under
/// half, so two neighbours nudged towards each other never meet.
const SHARE: f64 = 0.49;
/// How far (s) the neighbours of a nudged note are looked for: past this they cannot bound it.
const NEIGHBOURS_S: f64 = 2.0 * MAX_MS / 1000.0 / SHARE;

/// The automatic sources (bits of [`Timing::sources`]).
pub const SWING: u8 = 1;
pub const TOUCH: u8 = 2;
/// A manual offset.
pub const MANUAL: u8 = 4;
/// The track's time warp (with a manual offset too).
pub const WARP: u8 = 8;

/// The edit value key of a note's manual offset: its clip, channel, start (ticks from the clip
/// start, as written) and pitch.
pub fn note_key(clip: ClipId, channel: u8, start: i64, pitch: u8) -> String {
    format!("{PREFIX}{}.{channel}.{start}.{pitch}", clip.0)
}

/// The edit value key of an audio track's manual offset (all its clips move).
pub fn track_key(track: TrackId) -> String {
    format!("{PREFIX}t{}", track.0)
}

/// An offset as kept: finite, within ±[`MAX_MS`], to a tenth of a ms; none at 0.
pub fn kept_ms(ms: f64) -> Option<f64> {
    if !ms.is_finite() {
        return None;
    }
    let ms = (ms.clamp(-MAX_MS, MAX_MS) * 10.0).round() / 10.0;
    (ms != 0.0).then_some(ms)
}

/// Whether any note of `clip` has a manual offset (one lookup; safe on the audio thread).
pub fn has_nudges(s: &Session, clip: ClipId) -> bool {
    let Some(k) = super::clips::Key::new(format_args!("{PREFIX}{}.", clip.0)) else { return false };
    let from = k.as_str();
    s.edit.values.range::<str, _>((std::ops::Bound::Included(from), std::ops::Bound::Unbounded)).next().is_some_and(|(key, _)| key.starts_with(from))
}

/// Note `n`'s manual offset in `clip` (ms), if it has one (safe on the audio thread).
pub fn manual_ms(s: &Session, clip: ClipId, n: &Note) -> Option<f64> {
    let k = super::clips::Key::new(format_args!("{PREFIX}{}.{}.{}.{}", clip.0, n.channel, n.start, n.pitch))?;
    s.edit.values.get(k.as_str()).copied().and_then(kept_ms)
}

/// An audio track's manual offset (ms), if it has one (safe on the audio thread).
pub fn track_ms(s: &Session, track: TrackId) -> Option<f64> {
    let k = super::clips::Key::new(format_args!("{PREFIX}t{}", track.0))?;
    s.edit.values.get(k.as_str()).copied().and_then(kept_ms)
}

/// An audio clip of `track` as it plays: its track's manual offset (samples), within
/// ±[`MAX_MS`], never before the timeline's start (safe on the audio thread).
pub fn clip_offset(s: &Session, track: TrackId, clip: &Clip) -> Samples {
    let Some(ms) = track_ms(s, track) else { return 0 };
    let sr = s.sample_rate.as_f64();
    let d = (ms / 1000.0 * sr).round() as Samples;
    d.max(-clip.start.max(0))
}

/// Where a nudged note may go (timeline samples): its written onset, the written onsets of the
/// previous and next notes of its pitch, the earliest it may sound and the end it must stay
/// before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub written: Samples,
    pub prev: Option<Samples>,
    pub next: Option<Samples>,
    pub floor: Samples,
    pub horizon: Samples,
}

/// `ms` within `room`, in samples at `sr`: the offset as it plays.
pub fn clamp(ms: f64, room: &Room, sr: f64) -> Samples {
    let max = MAX_MS / 1000.0 * sr;
    let w = room.written as f64;
    let mut lo = -max;
    let mut hi = max;
    lo = lo.max(room.floor as f64 - w);
    hi = hi.min(room.horizon as f64 - 1.0 - w);
    if let Some(p) = room.prev {
        lo = lo.max(-((w - p as f64) * SHARE).floor());
    }
    if let Some(x) = room.next {
        hi = hi.min(((x as f64 - w) * SHARE).floor());
    }
    let d = (ms / 1000.0 * sr).round();
    if !d.is_finite() || lo > hi {
        return 0;
    }
    d.clamp(lo.min(0.0), hi.max(0.0)) as Samples
}

/// How a note's onset is moved from its written place (samples), by source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// The swing's share (0 when not swung or overridden).
    pub swing: Samples,
    /// The autotouch's onset lag (0 when none or overridden).
    pub touch: Samples,
    /// The time warp's share (0 when none), under a manual offset too.
    pub warp: Samples,
    /// The manual offset as played (clamped), overriding the swing and the touch.
    pub manual: Option<Samples>,
}

impl Timing {
    /// The automatic offset.
    pub fn automatic(&self) -> Samples {
        self.swing.saturating_add(self.warp).saturating_add(self.touch)
    }

    /// The offset the note sounds with.
    pub fn offset(&self) -> Samples {
        self.manual.map_or_else(|| self.automatic(), |d| d.saturating_add(self.warp))
    }

    /// Which sources move it ([`SWING`], [`TOUCH`], [`MANUAL`], [`WARP`]): a manual one
    /// alone, but for the warp.
    pub fn sources(&self) -> u8 {
        let warp = if self.warp != 0 { WARP } else { 0 };
        if self.manual.is_some() {
            return MANUAL | warp;
        }
        warp | (if self.swing != 0 { SWING } else { 0 }) | (if self.touch != 0 { TOUCH } else { 0 })
    }
}

/// What placing a clip's notes needs: the session, the clip and its notes, the swing amount,
/// the touch (its amount and the track's seed) and what plays (from `floor` to `until`,
/// timeline samples; the clip's own start and end bound it too).
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub s: &'a Session,
    pub clip: &'a Clip,
    pub notes: &'a [Note],
    pub swing: f64,
    pub warp: Option<super::TrackWarp<'a>>,
    pub touch: Option<(f64, u64)>,
    pub floor: Samples,
    pub until: Samples,
    /// Whether the clip has manual offsets at all ([`has_nudges`]): none to look up if not.
    pub nudged: bool,
}

/// A note as it sounds: its on and off (timeline samples), velocity, written onset and how it
/// was moved from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub on: Samples,
    pub off: Samples,
    pub velocity: u8,
    pub written: Samples,
    pub timing: Timing,
}

/// The note `n` (note `idx` of the clip's notes as written, `n` as it plays: real-time
/// properties applied, a pattern's pass folded) as it sounds. The touch is read only where
/// `touch_here` says (given the on and off before it), as the scheduling asks it only for notes
/// near the block. Pure and deterministic.
pub fn place(c: &Ctx<'_>, idx: usize, n: &Note, touch_here: impl Fn(Samples, Samples) -> bool) -> Placed {
    let s = c.s;
    let sr = s.sample_rate;
    let base = s.tempo.samples_to_ticks(c.clip.start, sr);
    let on_tick = base.saturating_add(n.start);
    let off_tick = on_tick.saturating_add(n.length);
    let w_on = s.tempo.tick_to_samples(on_tick, sr);
    let w_off = s.tempo.tick_to_samples(off_tick, sr);
    let n0 = c.notes.get(idx).copied().unwrap_or(*n);
    let manual = if c.nudged { manual_ms(s, c.clip.id, &n0) } else { None };
    let end = c.clip.end().min(c.until);
    let (mut on, mut off, mut timing) = match manual {
        _ if c.warp.is_some() => warped(c, idx, n, base, manual, end),
        Some(ms) => {
            let room = Room { written: w_on, prev: None, next: None, floor: c.clip.start.max(c.floor), horizon: end };
            let room = neighbours(c, idx, n.start - n0.start, room, |_, at| at);
            let d = clamp(ms, &room, sr.as_f64());
            // Its end before the earliest the next note of its pitch can start, nudged or not.
            let last = room.next.map_or(Samples::MAX, |x| x - ((x - w_on) as f64 * SHARE).floor() as Samples - 1);
            (w_on.saturating_add(d), w_off.saturating_add(d).min(last), Timing { manual: Some(d), ..Timing::default() })
        }
        None if c.swing > 0.0 => {
            let on = super::midi::swung_samples(s, on_tick, c.swing);
            (on, super::midi::swung_samples(s, off_tick, c.swing), Timing { swing: on - w_on, ..Timing::default() })
        }
        None => (w_on, w_off, Timing::default()),
    };
    let mut velocity = n.velocity;
    if let Some((amount, seed)) = c.touch
        && touch_here(on, off)
    {
        let clock = ClipClock { s, base };
        let horizon = s.tempo.samples_to_ticks(end, sr).saturating_sub(base);
        let r = super::touch::read(c.notes, idx, &clock, seed, horizon);
        let p = super::touch::play(n.velocity, &r, amount);
        if timing.manual.is_none() {
            let lag = (p.lag_s * sr.as_f64()).round() as Samples;
            on = on.saturating_add(lag);
            timing.touch = lag;
        }
        off = off.saturating_add((p.hold_s * sr.as_f64()).round() as Samples);
        velocity = p.velocity;
    }
    Placed { on, off: off.max(on.saturating_add(1)), velocity, written: w_on, timing }
}

/// The ticks a warped note stays within: its clip's and those of what plays.
fn warp_bounds(c: &Ctx<'_>) -> (i64, i64) {
    let tick = |at: Samples| c.s.tempo.samples_to_ticks(at, c.s.sample_rate);
    (tick(c.clip.start.max(c.floor)), tick(c.clip.end().min(c.until)))
}

/// Where note `i`, `shift` ticks from its place in the clip, starts warped and unswung (samples).
fn warped_on(c: &Ctx<'_>, i: usize, shift: i64, base: i64) -> Samples {
    let Some(n) = c.notes.get(i) else { return 0 };
    let g = super::Groove { swing: 0.0, warp: c.warp };
    let n = Note { start: n.start.saturating_add(shift), ..*n };
    super::midi::samples_at(c.s, super::note_ticks(&g, (c.notes, i), &n, base, warp_bounds(c)).0)
}

/// [`place`] on a warped track (see `warp`), before the touch: on, off, and what moved it.
fn warped(c: &Ctx<'_>, idx: usize, n: &Note, base: i64, manual: Option<f64>, end: Samples) -> (Samples, Samples, Timing) {
    let s = c.s;
    let on_tick = base.saturating_add(n.start);
    let written = s.tempo.tick_to_samples(on_tick, s.sample_rate);
    let g = super::Groove { swing: if manual.is_some() { 0.0 } else { c.swing }, warp: c.warp };
    let (on, off) = super::note_ticks(&g, (c.notes, idx), n, base, warp_bounds(c));
    let (on, off) = (super::midi::samples_at(s, on), super::midi::samples_at(s, off));
    let swung = if g.swing > 0.0 { super::midi::swung_samples(s, on_tick, g.swing) } else { written };
    let timing = Timing { swing: swung - written, warp: on - swung, ..Timing::default() };
    let Some(ms) = manual else { return (on, off, timing) };
    let shift = n.start - c.notes.get(idx).map_or(n.start, |n| n.start);
    let room = Room { written: on, prev: None, next: None, floor: c.clip.start.max(c.floor), horizon: end };
    let room = neighbours(c, idx, shift, room, |i, _| warped_on(c, i, shift, base));
    let d = clamp(ms, &room, s.sample_rate.as_f64());
    let last = room.next.map_or(Samples::MAX, |x| x - ((x - on) as f64 * SHARE).floor() as Samples - 1);
    (on.saturating_add(d), off.saturating_add(d).min(last), Timing { manual: Some(d), ..timing })
}

/// The manual offset (samples, clamped) of the written note of `track` starting at timeline
/// tick `tick` at `pitch`, kept within `floor .. horizon` (timeline samples), if it has one: for
/// a drum variation's kept hits (see `variance`), which play from their bar.
pub(crate) fn manual_at(
    s: &Session,
    track: &soundcraft_model::Track,
    (tick, pitch): (i64, u8),
    (floor, horizon): (Samples, Samples),
    warp: Option<super::TrackWarp<'_>>,
) -> Option<Samples> {
    let sr = s.sample_rate;
    for clip in track.clips() {
        let soundcraft_model::ClipContent::Midi { sequence } = &clip.content else { continue };
        if clip.muted || !has_nudges(s, clip.id) {
            continue;
        }
        let local = tick - s.tempo.samples_to_ticks(clip.start, sr);
        let notes = &sequence.notes;
        let first = notes.partition_point(|n| n.start < local);
        let Some(idx) = (first..notes.len()).take_while(|i| notes[*i].start == local).find(|i| notes[*i].pitch == pitch) else { continue };
        let Some(ms) = manual_ms(s, clip.id, &notes[idx]) else { continue };
        let c = Ctx { s, clip, notes, swing: 0.0, warp, touch: None, floor, until: horizon, nudged: true };
        let base = tick - local;
        let on = |i: usize, at: Samples| if warp.is_some() { warped_on(&c, i, 0, base) } else { at };
        let w = on(idx, s.tempo.tick_to_samples(tick, sr));
        let room = Room { written: w, prev: None, next: None, floor: clip.start.max(floor), horizon: clip.end().min(horizon) };
        return Some(clamp(ms, &neighbours(&c, idx, 0, room, on), sr.as_f64()));
    }
    None
}

/// `room` with the written onsets of note `idx`'s neighbours of its pitch (the notes are sorted
/// by start; `shift` ticks, as the note plays them moved), each where `sounds` has it (its place,
/// its written onset).
fn neighbours(c: &Ctx<'_>, idx: usize, shift: i64, mut room: Room, sounds: impl Fn(usize, Samples) -> Samples) -> Room {
    let s = c.s;
    let sr = s.sample_rate;
    let Some(n0) = c.notes.get(idx) else { return room };
    let base = s.tempo.samples_to_ticks(c.clip.start, sr).saturating_add(shift);
    let reach = (NEIGHBOURS_S * sr.as_f64()) as Samples;
    let at = |n: &Note| s.tempo.tick_to_samples(base.saturating_add(n.start), sr);
    let written = at(n0);
    for (i, n) in c.notes[..idx].iter().enumerate().rev() {
        let t = at(n);
        if written - t > reach {
            break;
        }
        if n.pitch == n0.pitch && n.start < n0.start {
            room.prev = Some(sounds(i, t));
            break;
        }
    }
    for (i, n) in c.notes.iter().enumerate().skip(idx + 1) {
        let t = at(n);
        if t - written > reach {
            break;
        }
        if n.pitch == n0.pitch && n.start > n0.start {
            room.next = Some(sounds(i, t));
            break;
        }
    }
    room
}

/// A clip's notes' ticks on the session's timeline (for `touch`).
pub(crate) struct ClipClock<'a> {
    pub(crate) s: &'a Session,
    pub(crate) base: i64,
}

impl super::touch::Clock for ClipClock<'_> {
    fn seconds(&self, tick: i64) -> f64 {
        let sr = self.s.sample_rate;
        self.s.tempo.tick_to_samples(self.base.saturating_add(tick), sr) as f64 / sr.as_f64().max(1.0)
    }
    fn bar(&self, tick: i64) -> (i64, i64) {
        let abs = self.base.saturating_add(tick);
        let tempo = &self.s.tempo;
        let start = tempo.bar_start_tick(tempo.bar_beat_at_tick(abs).bar);
        (start.saturating_sub(self.base), tempo.meter_at_tick(abs).ticks_per_bar().max(1))
    }
}

#[cfg(test)]
mod tests;
