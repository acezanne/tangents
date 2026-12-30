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
//! **Depth** ([`NoteSounds`]). A set can carry a table of thresholds: at a depth ([`PitchDepth`])
//! under 100 % a note moves to the set's maps only once the depth has reached its threshold, and
//! else plays as without the chord. It is decided when the note starts, from the depth then (the
//! table's own, [`PitchMaps::set_depth`], or the modulation matrix's, `ModParam::ChordDepth`).
//! A set without a table plays its maps whatever the depth.
//!
//! Lock-free: the app writes the set that is not playing and then says when it plays; the audio
//! thread reads, and turns the next into the current once its moment has passed. (A set's note
//! table is swapped under a lock the audio thread only tries: it never waits for it.)

use soundcraft_model::TrackId;
use std::sync::{Arc, RwLock};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};

/// Tracks the table holds.
pub const PITCH_MAP_TRACKS: usize = 16;
/// One set: the weak map (pitches 0..128), then the strong one.
const SET: usize = 256;
const FREE: u64 = u64::MAX;
const NONE: i64 = i64::MAX;

/// A note's gain when it plays at its own velocity (per mille).
pub const FULL_GAIN: u16 = 1000;

/// Every note moves (percent).
pub const FULL_DEPTH: f32 = 100.0;
/// How quiet dimming makes a note at its threshold (of its own velocity).
pub const DIM_FLOOR: f32 = 0.35;
/// How far from its threshold (points of depth, either side) dimming reaches.
pub const DIM_REACH: f32 = 20.0;

/// Whether a note with `threshold` has moved at `depth`.
pub fn moved(depth: f32, threshold: f32) -> bool {
    depth >= threshold
}

/// Dimming's part of a note's velocity at `depth`, for its `threshold`: 1 far from it, falling to
/// [`DIM_FLOOR`] as the depth comes up to it, and rising back to 1 past it, over [`DIM_REACH`]
/// either side, or less where the range ends sooner: exactly 1 at 0 and at 100.
pub fn dimming(depth: f32, threshold: f32) -> f32 {
    if depth <= 0.0 || depth >= FULL_DEPTH {
        return 1.0;
    }
    let room = if moved(depth, threshold) { FULL_DEPTH - threshold } else { threshold };
    let reach = room.min(DIM_REACH);
    let far = (depth - threshold).abs();
    if far >= reach { 1.0 } else { DIM_FLOOR + (1.0 - DIM_FLOOR) * far / reach }
}

/// How far the maps apply now: percent, and whether a note near its threshold plays quieter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchDepth {
    pub percent: f32,
    pub dim: bool,
}

impl Default for PitchDepth {
    fn default() -> PitchDepth {
        PitchDepth { percent: FULL_DEPTH, dim: false }
    }
}

/// One note of a [`NoteSounds`]: written at clip tick `start` and `pitch`, it sounds at `was`
/// until the depth reaches `limit` (percent), then at `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteSound {
    pub start: i64,
    pub pitch: u8,
    pub was: u8,
    pub to: u8,
    pub limit: f32,
}

/// What a track's notes sound at under its maps' full depth (see the module notes).
#[derive(Clone, Debug, PartialEq)]
pub struct NoteSounds {
    /// The maps at no depth at all.
    base: Maps,
    /// The thresholds of what is not in the table (keys played live), by written pitch: weak, strong.
    limits: Maps,
    notes: Vec<NoteSound>,
    /// The depth it plays at whatever the table's is (none: that; see [`Self::at_depth`]).
    own: Option<PitchDepth>,
}

impl NoteSounds {
    /// The table of `notes` (of two at one place, the first) over `base` and `limits`.
    pub fn new(base: Maps, limits: Maps, mut notes: Vec<NoteSound>) -> NoteSounds {
        notes.sort_by_key(|n| (n.start, n.pitch));
        notes.dedup_by_key(|n| (n.start, n.pitch));
        NoteSounds { base, limits, notes, own: None }
    }

    /// The same playing at a depth of its own, not the table's (a chord with its own).
    pub fn at_depth(self, own: PitchDepth) -> NoteSounds {
        NoteSounds { own: Some(own), ..self }
    }

    pub fn own_depth(&self) -> Option<PitchDepth> {
        self.own
    }

    pub fn notes(&self) -> &[NoteSound] {
        &self.notes
    }

    pub fn base(&self) -> &Maps {
        &self.base
    }

    pub fn limits(&self) -> &Maps {
        &self.limits
    }

    pub fn get(&self, start: i64, pitch: u8) -> Option<&NoteSound> {
        let i = self.notes.binary_search_by_key(&(start, pitch), |n| (n.start, n.pitch)).ok()?;
        self.notes.get(i)
    }

    /// The pitch and gain (per mille) at depth `d` of the note written at `pitch` (and clip tick
    /// `start`), which the full maps put at `full`.
    pub fn sound(&self, (pitch, start): (u8, Option<i64>), strong: bool, full: u8, d: PitchDepth) -> (u8, u16) {
        let i = usize::from(pitch & 0x7F);
        let of = |m: &Maps| if strong { m.strong[i] } else { m.weak[i] } & 0x7F;
        let d = self.own.unwrap_or(d);
        // NaN: as at none.
        if d.percent >= FULL_DEPTH {
            return (full, FULL_GAIN);
        }
        if d.percent.is_nan() || d.percent <= 0.0 {
            return (of(&self.base), FULL_GAIN);
        }
        match start.and_then(|s| self.get(s, pitch)) {
            Some(n) => {
                let gain = if d.dim { (dimming(d.percent, n.limit) * f32::from(FULL_GAIN)).round() as u16 } else { FULL_GAIN };
                (if moved(d.percent, n.limit) { n.to } else { n.was } & 0x7F, gain)
            }
            None => (if moved(d.percent, f32::from(of(&self.limits))) { full } else { of(&self.base) }, FULL_GAIN),
        }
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
    /// Beside each set, what live input plays through (its own map, not the clips' maps), and
    /// whether it does: it comes in when the set does.
    live: [AtomicBool; 2],
    live_maps: [Vec<AtomicU8>; 2],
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
            live: [AtomicBool::new(false), AtomicBool::new(false)],
            live_maps: std::array::from_fn(|_| (0..128u8).map(AtomicU8::new).collect()),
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

    /// What live input plays through beside set `i` becomes `map` (none: keys as struck).
    fn put_live(&self, i: u8, map: Option<&[u8; 128]>) {
        let i = usize::from(i & 1);
        if let Some(m) = map {
            for (to, p) in self.live_maps[i].iter().zip(m) {
                to.store(*p & 0x7F, Ordering::Relaxed);
            }
        }
        self.live[i].store(map.is_some(), Ordering::Release);
    }

    /// Set `i`'s single notes become `notes` (the old table is let go here, by the app).
    fn put_notes(&self, i: u8, notes: Option<Arc<NoteSounds>>) {
        let old = match self.notes[usize::from(i & 1)].write() {
            Ok(mut n) => std::mem::replace(&mut *n, notes),
            Err(e) => std::mem::replace(&mut *e.into_inner(), notes),
        };
        drop(old);
    }

    /// What set `i` makes of `note` (written pitch and clip tick) at depth `d` (never waits).
    fn note_of(&self, i: u8, note: (u8, Option<i64>), strong: bool, d: PitchDepth) -> (u8, u16) {
        let k = usize::from(note.0 & 0x7F) + if strong { 128 } else { 0 };
        let full = self.set_of(i).get(k).map_or(note.0, |v| v.load(Ordering::Relaxed) & 0x7F);
        match self.notes[usize::from(i & 1)].try_read().ok().as_ref().and_then(|t| t.as_ref()) {
            Some(t) => t.sound(note, strong, full, d),
            None => (full, FULL_GAIN),
        }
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
    /// The depth where the modulation matrix does not set it ([`PitchDepth`]; `f32` bits).
    depth: AtomicU32,
    dim: AtomicBool,
}

/// A change of a track's maps at render sample `at` (samples into an offline render: 0 is the
/// range's start on its first pass, counted straight on across the passes, as the free clock
/// runs): a note starting there or later plays `maps`.
#[derive(Clone, Debug, PartialEq)]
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
        PitchMaps {
            slots: (0..PITCH_MAP_TRACKS).map(|_| Slot::default()).collect(),
            depth: AtomicU32::new(FULL_DEPTH.to_bits()),
            dim: AtomicBool::new(false),
        }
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

    /// The depth the notes starting from now on play at (where the matrix does not set it).
    pub fn set_depth(&self, d: PitchDepth) {
        self.depth.store(d.percent.to_bits(), Ordering::Release);
        self.dim.store(d.dim, Ordering::Release);
    }

    pub fn depth(&self) -> PitchDepth {
        PitchDepth { percent: f32::from_bits(self.depth.load(Ordering::Acquire)), dim: self.dim.load(Ordering::Acquire) }
    }

    /// The table read at depth `depth`.
    pub fn at(&self, depth: PitchDepth) -> PitchesAt<'_> {
        PitchesAt { maps: self, depth }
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
    pub fn set_noted(&self, track: TrackId, clips: (&Maps, Option<Arc<NoteSounds>>), at: Option<i64>, lead: Option<Lead>) -> bool {
        self.set_played(track, clips, None, at, lead)
    }

    /// [`Self::set_noted`] with what live input on the track plays through (the app's snap; none:
    /// keys as struck). The clips' maps never move a live key; its own map comes in with them.
    pub fn set_played(&self, track: TrackId, (maps, notes): (&Maps, Option<Arc<NoteSounds>>), live: Option<&[u8; 128]>, at: Option<i64>, lead: Option<Lead>) -> bool {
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
                s.put_live(0, None);
                s.put_live(1, None);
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
        slot.put_live(other, live);
        if let Some(l) = lead {
            slot.lead_steps.store(l.steps.max(1), Ordering::Release);
            slot.lead_scale.store(l.scale, Ordering::Release);
            slot.lead_held.store(l.held, Ordering::Release);
            slot.lead_from.store(l.from, Ordering::Release);
        }
        slot.next_at.store(at.unwrap_or(i64::MIN), Ordering::Release);
        true
    }

    /// The map live input on `track` plays through now, when it does ([`Self::set_played`]): a
    /// change that waits for its moment is not in it yet. Each key keeps the pitch it was struck
    /// at (see `live_midi`).
    pub fn live_map(&self, track: TrackId) -> Option<[u8; 128]> {
        let s = self.slot(track)?;
        let mut set = s.cur.load(Ordering::Acquire);
        // Told to come in at once, and no block has played since.
        if s.next_at.load(Ordering::Acquire) == i64::MIN {
            set ^= 1;
        }
        let i = usize::from(set & 1);
        s.live[i].load(Ordering::Acquire).then(|| std::array::from_fn(|p| s.live_maps[i].get(p).map_or(p as u8, |v| v.load(Ordering::Relaxed))))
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
    pub fn sound(&self, track: TrackId, note: (u8, Option<i64>), strong: bool, at: Option<i64>) -> (u8, u16) {
        self.sound_at(track, note, strong, at, self.depth())
    }

    fn sound_at(&self, track: TrackId, note: (u8, Option<i64>), strong: bool, at: Option<i64>, d: PitchDepth) -> (u8, u16) {
        let Some(s) = self.slot(track) else { return (note.0, FULL_GAIN) };
        let next = s.next_at.load(Ordering::Acquire);
        let mut set = s.cur.load(Ordering::Acquire);
        let read = |set: u8| s.note_of(set, note, strong, d);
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
        out.set_depth(self.depth());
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

/// A [`PitchMaps`] read at one depth, as the scheduler reads it (see `midi::schedule_notes`).
#[derive(Clone, Copy)]
pub struct PitchesAt<'a> {
    maps: &'a PitchMaps,
    depth: PitchDepth,
}

impl PitchesAt<'_> {
    /// See [`PitchMaps::sound`].
    pub fn sound(&self, track: TrackId, note: (u8, Option<i64>), strong: bool, at: Option<i64>) -> (u8, u16) {
        self.maps.sound_at(track, note, strong, at, self.depth)
    }

    /// See [`PitchMaps::live_map`].
    pub fn live_map(&self, track: TrackId) -> Option<[u8; 128]> {
        self.maps.live_map(track)
    }

    pub(crate) fn held_lead(&self, track: TrackId) -> bool {
        self.maps.held_lead(track)
    }

    pub(crate) fn next_mark(&self, track: TrackId, at: i64, end: i64) -> Option<i64> {
        self.maps.next_mark(track, at, end)
    }

    pub(crate) fn land(&self, track: TrackId, end: Option<i64>) {
        self.maps.land(track, end);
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
        let limits = |l: u8| Maps { weak: [l; 128], strong: [l; 128] };
        let table = |to, limit| Some(Arc::new(NoteSounds::new(Maps::identity(), limits(25), vec![NoteSound { start: 480, pitch: 60, was: 60, to, limit }])));
        assert!(p.set_noted(t, (&up(2), table(62, 50.0)), None, None));
        p.land(t, None);
        p.set_depth(PitchDepth { percent: 40.0, dim: true });
        let at = |start: Option<i64>, a: i64| p.sound(t, (60, start), false, Some(a));
        assert_eq!(at(Some(480), 0), (60, 675));
        assert_eq!((at(Some(0), 0), at(None, 0), p.map(t, 60, false, Some(0))), ((62, FULL_GAIN), (62, FULL_GAIN), 62), "others by the maps");
        // The next set's table waits with it, and goes when a set without one comes.
        assert!(p.set_noted(t, (&up(3), table(70, 30.0)), Some(1000), None));
        assert_eq!((at(Some(480), 999), at(Some(480), 1000)), ((60, 675), (70, 675)));
        assert_eq!(p.snapshot().sound(t, (60, Some(480)), false, None), (70, 675));
        // The depth is read as a note starts; its ends are the maps and none of them.
        let deep = |percent| p.at(PitchDepth { percent, dim: true }).sound(t, (60, Some(480)), false, Some(1000));
        assert_eq!([0.0, 1.0, 30.0, 100.0].map(|d| deep(d).0), [60, 60, 70, 63]);
        assert_eq!((deep(0.0).1, deep(100.0).1, deep(30.0).1), (FULL_GAIN, FULL_GAIN, 350));
        // One with a depth of its own (its chord's) is read at that, whatever the table's.
        let own = |percent| table(62, 50.0).map(|n| Arc::new((*n).clone().at_depth(PitchDepth { percent, dim: false })));
        assert!(p.set_noted(t, (&up(2), own(100.0)), None, None));
        assert_eq!(p.at(PitchDepth { percent: 0.0, dim: true }).sound(t, (60, Some(480)), false, Some(0)), (62, FULL_GAIN));
        assert!(p.set_noted(t, (&up(2), own(0.0)), None, None));
        assert_eq!(p.at(PitchDepth { percent: 100.0, dim: true }).sound(t, (60, Some(480)), false, Some(0)).0, 60);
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
