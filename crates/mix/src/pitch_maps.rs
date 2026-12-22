//! tangents fork: instrument tracks re-pitched live (the app's chord field).
//!
//! Per track, two maps from written to sounding pitch: one for "weak" notes and one for
//! "strong" ones (starting on a beat or lasting a beat or more), consulted in `schedule_notes`
//! when a note starts. The clips are not touched. A note ends at the pitch it started with
//! ([`crate::midi::Sounding`]), whatever the maps say by then, so a change never leaves one
//! hanging.
//!
//! A change can wait for a moment on the free clock (the next beat or bar, as the app works it
//! out): each slot has two sets of maps, the one playing and the next, and a free-clock sample
//! from which the next one plays. Stopped (no free clock), the next plays at once. Offline
//! renders get a [`PitchMaps::snapshot`]: the latest maps, landed; or, for a progression that
//! changes as it plays (the app's parts), a plan of [`PitchChange`]s that the render tells the
//! table just before each one's block, as the app tells the live table ahead of each change
//! (see `RangeRender::set_pitch_plan`).
//!
//! **Lead-in.** A change that waits can come with a lead-in ([`Lead`]): from its `from` sample
//! until the change, notes starting there play passing tones on the way from the pitch the
//! playing maps give them to the one the next maps give ([`passing`]): the window is cut into
//! `steps` equal steps, and step `i` plays the tone `i + 1` of `steps + 1` along the path of the
//! incoming scale's notes between the two, so the change is approached and lands exactly on its
//! target. A pitch both maps agree on is left alone. With `held`, notes already sounding move
//! too, struck again at each step's start and at the change ([`PitchMaps::next_mark`], see
//! `midi::schedule_notes`). Without a lead-in nothing differs from before.
//!
//! **Single notes** ([`NoteSounds`]). A set can carry a table of notes that sound otherwise than
//! its maps say, each by its written place: its pitch and how loud (the app's transposition
//! depth moves some of a pitch's notes and not others). A set without one plays as before.
//!
//! Lock-free: the app writes the set that is not playing and then says when it plays; the audio
//! thread reads, and turns the next into the current once its moment has passed. (A set's note
//! table is swapped under a lock the audio thread only tries: it never waits for it.)

use soundcraft_model::TrackId;
use std::sync::{Arc, RwLock};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU16, AtomicU64, Ordering};

/// Tracks the table holds.
pub const PITCH_MAP_TRACKS: usize = 16;
/// One set: the weak map (pitches 0..128), then the strong one.
const SET: usize = 256;
const FREE: u64 = u64::MAX;
const NONE: i64 = i64::MAX;

/// A note's gain when it plays at its own velocity (per mille).
pub const FULL_GAIN: u16 = 1000;

/// One note of a [`NoteSounds`]: written at clip tick `start` and `pitch`, it sounds at `to`, its
/// velocity times `gain` per mille.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteSound {
    pub start: i64,
    pub pitch: u8,
    pub to: u8,
    pub gain: u16,
}

/// What single notes of a track sound at, over its maps (see the module notes).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct NoteSounds(Vec<NoteSound>);

impl NoteSounds {
    /// The table of `notes` (of two at one place, the first).
    pub fn new(mut notes: Vec<NoteSound>) -> NoteSounds {
        notes.sort_by_key(|n| (n.start, n.pitch));
        notes.dedup_by_key(|n| (n.start, n.pitch));
        NoteSounds(notes)
    }

    pub fn notes(&self) -> &[NoteSound] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The pitch and gain of the note written at `start` and `pitch`, if it is in the table.
    pub fn get(&self, start: i64, pitch: u8) -> Option<(u8, u16)> {
        let i = self.0.binary_search_by_key(&(start, pitch), |n| (n.start, n.pitch)).ok()?;
        self.0.get(i).map(|n| (n.to & 0x7F, n.gain))
    }
}

/// Velocity `vel` at `gain` per mille (at [`FULL_GAIN`] exactly `vel`; never silent).
pub fn gained(vel: u8, gain: u16) -> u8 {
    if gain == FULL_GAIN {
        return vel;
    }
    let v = (u32::from(vel) * u32::from(gain) + 500) / 1000;
    v.clamp(1, 127) as u8
}

struct Slot {
    track: AtomicU64,
    /// Live input plays through the maps too (the weak one), not only the clips.
    live: AtomicBool,
    /// Which of the two sets plays.
    cur: AtomicU8,
    /// From when (free clock) the other one plays; `NONE`: no change waits.
    next_at: AtomicI64,
    sets: [Vec<AtomicU8>; 2],
    /// Each set's single notes (see [`NoteSounds`]).
    notes: [RwLock<Option<Arc<NoteSounds>>>; 2],
    /// The waiting change's lead-in (see [`Lead`]): from when (`NONE`: none), its steps, the
    /// incoming scale's pitch classes, whether held notes move.
    lead_from: AtomicI64,
    lead_steps: AtomicU8,
    lead_scale: AtomicU16,
    lead_held: AtomicBool,
}

impl Default for Slot {
    fn default() -> Slot {
        let identity = || (0..SET).map(|i| AtomicU8::new((i % 128) as u8)).collect();
        Slot {
            track: AtomicU64::new(FREE),
            live: AtomicBool::new(false),
            cur: AtomicU8::new(0),
            next_at: AtomicI64::new(NONE),
            sets: [identity(), identity()],
            notes: [RwLock::new(None), RwLock::new(None)],
            lead_from: AtomicI64::new(NONE),
            lead_steps: AtomicU8::new(1),
            lead_scale: AtomicU16::new(0),
            lead_held: AtomicBool::new(false),
        }
    }
}

impl Slot {
    fn set_of(&self, i: u8) -> &[AtomicU8] {
        &self.sets[usize::from(i & 1)]
    }

    /// Set `i`'s single notes become `notes` (the old table is let go here, by the app).
    fn put_notes(&self, i: u8, notes: Option<Arc<NoteSounds>>) {
        let old = match self.notes[usize::from(i & 1)].write() {
            Ok(mut n) => std::mem::replace(&mut *n, notes),
            Err(e) => std::mem::replace(&mut *e.into_inner(), notes),
        };
        drop(old);
    }

    /// What set `i` says of the note written at `start` and `pitch` (never waits).
    fn note_of(&self, i: u8, start: i64, pitch: u8) -> Option<(u8, u16)> {
        self.notes[usize::from(i & 1)].try_read().ok()?.as_ref()?.get(start, pitch)
    }

    /// The waiting change's lead-in, if it has one: (its start, the change, its steps).
    fn lead(&self) -> Option<(i64, i64, u32)> {
        let next = self.next_at.load(Ordering::Acquire);
        let from = self.lead_from.load(Ordering::Acquire);
        (next != NONE && from != NONE && from < next).then(|| (from, next, u32::from(self.lead_steps.load(Ordering::Acquire).max(1))))
    }
}

/// A change's lead-in: from free-clock sample `from` until the change, in `steps` equal steps,
/// notes walk along `scale` (bit `pc` set for each pitch class of the incoming scale; none: every
/// semitone) toward their pitch under the incoming maps; with `held`, sounding notes too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lead {
    pub from: i64,
    pub steps: u8,
    pub scale: u16,
    pub held: bool,
}

/// The step of a lead-in from `from` to `next` in `steps` steps that sample `at` falls in.
fn step_of(at: i64, from: i64, next: i64, steps: u32) -> u32 {
    let len = i128::from((next - from).max(1));
    let k = (i128::from(at - from).max(0) * i128::from(steps)) / len;
    u32::try_from(k).unwrap_or(u32::MAX).min(steps.saturating_sub(1))
}

/// Where step `i` of a lead-in from `from` to `next` in `steps` steps starts (the first sample
/// [`step_of`] puts in it).
fn step_start(i: u32, from: i64, next: i64, steps: u32) -> i64 {
    let len = i128::from((next - from).max(1));
    let s = i128::from(steps.max(1));
    from + i64::try_from((i128::from(i) * len + s - 1) / s).unwrap_or(0)
}

/// The passing tone of step `step` (of `steps`) of a lead-in from pitch `from` to pitch `to`:
/// the path is `from`, the notes of `scale` strictly between them (bit per pitch class; none:
/// every semitone), then `to`. With fewer steps than the path has moves, step `i` plays the
/// tone `(i + 1) / (steps + 1)` of the way along (rounded); with as many or more, a tone a
/// step from the first, then the tone next to `to` until the change. Either way the walk is
/// monotonic and the change itself lands on `to`.
pub fn passing(from: u8, to: u8, scale: u16, step: u32, steps: u32) -> u8 {
    if from == to {
        return from;
    }
    let scale = if scale & 0x0FFF == 0 { 0x0FFF } else { scale };
    let up = to > from;
    let (lo, hi) = if up { (from, to) } else { (to, from) };
    let between = (lo + 1..hi).filter(|p| scale & (1 << (p % 12)) != 0).count() as u32;
    let moves = between + 1;
    let n = steps.max(1) + 1;
    let i = step.min(steps.max(1) - 1) + 1;
    // Fewer steps than tones: spread over them; more: a tone a step, then the one next to the
    // target until the change.
    let k = if n > moves { i.min(moves - 1) } else { (i * moves * 2 + n) / (2 * n) };
    if k == 0 {
        return from;
    }
    if k >= moves {
        return to;
    }
    let mut seen = 0;
    let path: Box<dyn Iterator<Item = u8>> = if up { Box::new(lo + 1..hi) } else { Box::new((lo + 1..hi).rev()) };
    for p in path {
        if scale & (1 << (p % 12)) != 0 {
            seen += 1;
            if seen == k {
                return p;
            }
        }
    }
    to
}

/// Two maps, written pitch to sounding pitch: for weak notes and for strong ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Maps {
    pub weak: [u8; 128],
    pub strong: [u8; 128],
}

impl Maps {
    /// Every pitch as written.
    pub fn identity() -> Maps {
        let id: [u8; 128] = std::array::from_fn(|i| i as u8);
        Maps { weak: id, strong: id }
    }
}

pub struct PitchMaps {
    slots: Vec<Slot>,
}

/// A change of a track's maps at render sample `at` (samples into an offline render: 0 is the
/// range's start on its first pass, counted straight on across the passes, as the free clock
/// runs): a note starting there or later plays `maps`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PitchChange {
    pub at: i64,
    pub track: TrackId,
    pub maps: Maps,
    /// Single notes over the maps (see [`NoteSounds`]).
    pub notes: Option<Arc<NoteSounds>>,
    /// Its lead-in, `from` on the same clock as `at` (none: it is jumped to).
    pub lead: Option<Lead>,
}

impl Default for PitchMaps {
    fn default() -> PitchMaps {
        PitchMaps { slots: (0..PITCH_MAP_TRACKS).map(|_| Slot::default()).collect() }
    }
}

impl std::fmt::Debug for PitchMaps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PitchMaps").finish_non_exhaustive()
    }
}

impl PitchMaps {
    pub fn new() -> PitchMaps {
        PitchMaps::default()
    }

    fn slot(&self, track: TrackId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0)
    }

    /// `track` plays `maps` from free-clock sample `at` on (None: at once). False when every
    /// slot is taken by other tracks.
    pub fn set(&self, track: TrackId, maps: &Maps, at: Option<i64>) -> bool {
        self.set_led(track, maps, at, None)
    }

    /// [`Self::set`] with a lead-in (see [`Lead`]; only a change that waits has one). A change
    /// still waiting that comes in by the lead-in's start plays first.
    pub fn set_led(&self, track: TrackId, maps: &Maps, at: Option<i64>, lead: Option<Lead>) -> bool {
        self.set_noted(track, (maps, None), at, lead)
    }

    /// [`Self::set_led`] with single notes over the maps (see [`NoteSounds`]).
    pub fn set_noted(&self, track: TrackId, (maps, notes): (&Maps, Option<Arc<NoteSounds>>), at: Option<i64>, lead: Option<Lead>) -> bool {
        let lead = lead.filter(|l| at.is_some_and(|a| l.from < a));
        let slot = match self.slot(track) {
            Some(s) => s,
            None => {
                // A new slot starts as written in both sets.
                let Some(s) = self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == FREE) else { return false };
                let id = Maps::identity();
                for set in &s.sets {
                    write(set, &id);
                }
                s.put_notes(0, None);
                s.put_notes(1, None);
                s.next_at.store(NONE, Ordering::Release);
                s.live.store(false, Ordering::Release);
                if s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_err() {
                    return false;
                }
                s
            }
        };
        // A change due by the lead-in's start has come in by then.
        if let Some(l) = lead {
            let next = slot.next_at.load(Ordering::Acquire);
            if next != NONE && next <= l.from && slot.next_at.compare_exchange(next, NONE, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                slot.cur.fetch_xor(1, Ordering::AcqRel);
            }
        }
        // No change waits while the other set is written.
        slot.next_at.store(NONE, Ordering::Release);
        slot.lead_from.store(NONE, Ordering::Release);
        let other = slot.cur.load(Ordering::Acquire) ^ 1;
        write(slot.set_of(other), maps);
        slot.put_notes(other, notes);
        if let Some(l) = lead {
            slot.lead_steps.store(l.steps.max(1), Ordering::Release);
            slot.lead_scale.store(l.scale, Ordering::Release);
            slot.lead_held.store(l.held, Ordering::Release);
            slot.lead_from.store(l.from, Ordering::Release);
        }
        slot.next_at.store(at.unwrap_or(i64::MIN), Ordering::Release);
        true
    }

    /// Live input on `track` plays through its maps (the weak one, the latest) too, or not
    /// (the default). False when the track has no maps.
    pub fn set_live(&self, track: TrackId, on: bool) -> bool {
        let Some(s) = self.slot(track) else { return false };
        s.live.store(on, Ordering::Release);
        true
    }

    /// The map live input on `track` plays through, when it does ([`Self::set_live`]). Each
    /// key keeps the pitch it was struck at (see `live_midi`).
    pub fn live_map(&self, track: TrackId) -> Option<[u8; 128]> {
        let s = self.slot(track)?;
        if !s.live.load(Ordering::Acquire) {
            return None;
        }
        Some(std::array::from_fn(|p| self.map(track, p as u8, false, None)))
    }

    /// Frees the slots of the tracks `keep` says no to.
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t != FREE && !keep(TrackId(t)) {
                s.track.store(FREE, Ordering::Release);
            }
        }
    }

    /// Whether a change for `track` still waits.
    pub fn pending(&self, track: TrackId) -> bool {
        self.slot(track).is_some_and(|s| s.next_at.load(Ordering::Acquire) != NONE)
    }

    /// The pitch `pitch` sounds at on `track`, for a note starting at free-clock `at` (None:
    /// stopped or offline: the latest maps).
    pub fn map(&self, track: TrackId, pitch: u8, strong: bool, at: Option<i64>) -> u8 {
        self.sound(track, (pitch, None), strong, at).0
    }

    /// The pitch and gain (per mille, see [`gained`]) of a note written at `pitch` and, for a
    /// clip's note, clip tick `start` (none: the maps alone), as [`Self::map`] otherwise.
    pub fn sound(&self, track: TrackId, (pitch, start): (u8, Option<i64>), strong: bool, at: Option<i64>) -> (u8, u16) {
        let Some(s) = self.slot(track) else { return (pitch, FULL_GAIN) };
        let next = s.next_at.load(Ordering::Acquire);
        let mut set = s.cur.load(Ordering::Acquire);
        let i = usize::from(pitch & 0x7F) + if strong { 128 } else { 0 };
        let read = |set: u8| {
            let noted = start.and_then(|start| s.note_of(set, start, pitch));
            noted.unwrap_or_else(|| (s.set_of(set).get(i).map_or(pitch, |v| v.load(Ordering::Relaxed) & 0x7F), FULL_GAIN))
        };
        if next != NONE && at.is_none_or(|a| a >= next) {
            set ^= 1;
        } else if let (Some(a), Some((from, next, steps))) = (at, s.lead()) {
            // In the lead-in: on the way.
            if a >= from && a < next {
                let ((was, gain), (will, _)) = (read(set), read(set ^ 1));
                return (passing(was, will, s.lead_scale.load(Ordering::Acquire), step_of(a, from, next, steps), steps), gain);
            }
        }
        read(set)
    }

    /// Whether `track` has a lead-in waiting that moves held notes too.
    pub fn held_lead(&self, track: TrackId) -> bool {
        self.slot(track).is_some_and(|s| s.lead().is_some() && s.lead_held.load(Ordering::Acquire))
    }

    /// The first moment in `at .. end` (free clock) where `track`'s held notes move: a step of
    /// a lead-in that moves them starts, or its change comes in. None without one.
    pub fn next_mark(&self, track: TrackId, at: i64, end: i64) -> Option<i64> {
        let s = self.slot(track)?;
        if !s.lead_held.load(Ordering::Acquire) {
            return None;
        }
        let (from, next, steps) = s.lead()?;
        if at <= from {
            return (from < end).then_some(from);
        }
        if at > next {
            return None;
        }
        let i = step_of(at, from, next, steps);
        let mark = if step_start(i, from, next, steps) >= at { step_start(i, from, next, steps) } else if i + 1 < steps { step_start(i + 1, from, next, steps) } else { next };
        (mark < end).then_some(mark)
    }

    /// The block that ends at free-clock `end` (None: stopped) was played: a change whose
    /// moment has come plays from now on.
    pub fn land(&self, track: TrackId, end: Option<i64>) {
        let Some(s) = self.slot(track) else { return };
        let next = s.next_at.load(Ordering::Acquire);
        if next != NONE && end.is_none_or(|e| e > next) && s.next_at.compare_exchange(next, NONE, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            s.cur.fetch_xor(1, Ordering::AcqRel);
            s.lead_from.store(NONE, Ordering::Release);
        }
    }

    /// A copy with every track's latest maps playing (for a bounce: the chord chosen now).
    pub fn snapshot(&self) -> PitchMaps {
        let out = PitchMaps::new();
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t == FREE {
                continue;
            }
            let mut set = s.cur.load(Ordering::Acquire);
            if s.next_at.load(Ordering::Acquire) != NONE {
                set ^= 1;
            }
            let read = |i: usize| s.set_of(set).get(i).map_or(i as u8 & 0x7F, |v| v.load(Ordering::Relaxed));
            let maps = Maps { weak: std::array::from_fn(read), strong: std::array::from_fn(|i| read(i + 128)) };
            let notes = s.notes[usize::from(set & 1)].read().ok().and_then(|n| n.clone());
            out.set_noted(TrackId(t), (&maps, notes), None, None);
            out.land(TrackId(t), None);
        }
        out
    }
}

fn write(set: &[AtomicU8], maps: &Maps) {
    for (i, v) in set.iter().enumerate() {
        let p = if i < 128 { maps.weak[i] } else { maps.strong[i - 128] };
        v.store(p & 0x7F, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(n: u8) -> Maps {
        let m: [u8; 128] = std::array::from_fn(|i| (i as u8).saturating_add(n).min(127));
        Maps { weak: m, strong: m }
    }

    #[test]
    fn a_change_waits_for_its_moment_then_plays() {
        let p = PitchMaps::new();
        let t = TrackId(4);
        assert_eq!(p.map(t, 60, false, Some(0)), 60, "not in the table: as written");
        assert!(p.set(t, &up(2), None));
        assert_eq!(p.map(t, 60, false, Some(0)), 62, "at once");
        p.land(t, Some(100));
        assert!(!p.pending(t));
        // The next waits for sample 1000.
        assert!(p.set(t, &up(5), Some(1000)));
        assert_eq!((p.map(t, 60, false, Some(999)), p.map(t, 60, false, Some(1000))), (62, 65));
        p.land(t, Some(1000));
        assert!(p.pending(t), "the block ending at 1000 did not reach it");
        p.land(t, Some(1001));
        assert!(!p.pending(t));
        assert_eq!(p.map(t, 60, false, Some(0)), 65);
        // Stopped: the latest at once.
        assert!(p.set(t, &up(7), Some(i64::MAX - 1)));
        assert_eq!(p.map(t, 60, false, None), 67);
        assert_eq!(p.snapshot().map(t, 60, false, Some(0)), 67, "a bounce plays the latest");
        // Weak and strong.
        let mut m = Maps::identity();
        m.strong[60] = 48;
        assert!(p.set(t, &m, None));
        assert_eq!((p.map(t, 60, false, Some(0)), p.map(t, 60, true, Some(0))), (60, 48));
        p.retain(|_| false);
        assert_eq!(p.map(t, 60, true, None), 60);
    }

    #[test]
    fn single_notes_sound_over_their_sets_maps() {
        let p = PitchMaps::new();
        let t = TrackId(5);
        let table = |to, gain| Some(Arc::new(NoteSounds::new(vec![NoteSound { start: 480, pitch: 60, to, gain }])));
        assert!(p.set_noted(t, (&up(2), table(60, 400)), None, None));
        p.land(t, None);
        let at = |start: Option<i64>, a: i64| p.sound(t, (60, start), false, Some(a));
        assert_eq!(at(Some(480), 0), (60, 400));
        assert_eq!((at(Some(0), 0), at(None, 0), p.map(t, 60, false, Some(0))), ((62, FULL_GAIN), (62, FULL_GAIN), 62), "others by the maps");
        // The next set's table waits with it, and goes when a set without one comes.
        assert!(p.set_noted(t, (&up(3), table(70, 900)), Some(1000), None));
        assert_eq!((at(Some(480), 999), at(Some(480), 1000)), ((60, 400), (70, 900)));
        assert_eq!(p.snapshot().sound(t, (60, Some(480)), false, None), (70, 900));
        assert!(p.set(t, &up(1), None));
        assert_eq!(at(Some(480), 0), (61, FULL_GAIN));
        assert_eq!((gained(97, FULL_GAIN), gained(100, 350), gained(1, 350)), (97, 35, 1));
    }

    #[test]
    fn passing_tones_walk_the_scale_and_land_on_the_target() {
        let c_major: u16 = [0, 2, 4, 5, 7, 9, 11].iter().map(|p| 1u16 << p).sum();
        // C up to G in two steps: by way of D and F (E, F, D being the tones between).
        assert_eq!((0..2).map(|i| passing(60, 67, c_major, i, 2)).collect::<Vec<_>>(), [62, 65]);
        assert_eq!((0..2).map(|i| passing(67, 60, c_major, i, 2)).collect::<Vec<_>>(), [65, 62]);
        // Four steps: every tone on the way, then the target at the change.
        assert_eq!((0..4).map(|i| passing(60, 67, c_major, i, 4)).collect::<Vec<_>>(), [62, 64, 65, 65]);
        // A neighbour: nothing between, so it stays until the change.
        assert_eq!((0..2).map(|i| passing(64, 65, c_major, i, 2)).collect::<Vec<_>>(), [64, 64]);
        // Agreed pitches stay; no scale: every semitone.
        assert_eq!(passing(60, 60, c_major, 0, 2), 60);
        assert_eq!(passing(60, 62, 0, 0, 1), 61);
        // Monotonic for any length.
        for steps in 1..9 {
            let w: Vec<u8> = (0..steps).map(|i| passing(55, 72, c_major, i, steps)).collect();
            assert!(w.windows(2).all(|p| p[0] <= p[1]) && w.iter().all(|p| (55..=72).contains(p)), "{w:?}");
        }
    }

    #[test]
    fn a_lead_in_plays_before_its_change_and_marks_the_held_notes_moments() {
        let p = PitchMaps::new();
        let t = TrackId(3);
        assert!(p.set(t, &up(0), None));
        let lead = Lead { from: 800, steps: 2, scale: 0, held: false };
        assert!(p.set_led(t, &up(2), Some(1000), Some(lead)));
        let at = |a: i64| p.map(t, 60, false, Some(a));
        assert_eq!((at(799), at(800), at(899), at(900), at(999), at(1000)), (60, 61, 61, 61, 61, 62));
        assert_eq!(p.map(t, 60, false, None), 62, "stopped: the latest");
        assert!(!p.held_lead(t) && p.next_mark(t, 0, 2000).is_none(), "held notes stay");
        // Held: they move at the lead-in's start, each step's and the change.
        assert!(p.set_led(t, &up(2), Some(1000), Some(Lead { held: true, ..lead })));
        assert!(p.held_lead(t));
        let mut marks = Vec::new();
        let mut x = 0;
        while let Some(m) = p.next_mark(t, x, 2000) {
            marks.push(m);
            x = m + 1;
        }
        assert_eq!(marks, [800, 900, 1000]);
        assert_eq!(p.next_mark(t, 0, 800), None, "none in a block before it");
        // Landed: no lead-in any more.
        p.land(t, Some(1001));
        assert!(!p.held_lead(t));
        assert_eq!(at(900), 62);
        // A change due by a new lead-in's start comes in first.
        assert!(p.set(t, &up(4), Some(1500)));
        assert!(p.set_led(t, &up(7), Some(2000), Some(Lead { from: 1500, steps: 1, scale: 0, held: false })));
        assert_eq!(p.map(t, 60, false, Some(1600)), passing(64, 67, 0, 0, 1));
        assert_eq!(at(2000), 67);
        // No lead-in: as before, at once from the change.
        p.land(t, Some(2001));
        assert!(p.set_led(t, &up(1), Some(3000), None));
        assert_eq!((at(2999), at(3000)), (67, 61));
    }
}
