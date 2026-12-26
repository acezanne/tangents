//! tangents fork: note repeat. Held keys struck again and again on the lines of a grid, by the
//! audio thread itself: each strike and each release falls on its very sample, whatever the UI
//! or the callback size does.
//!
//! [`RepeatKeys`] (in the [`MidiFeed`](crate::midi::MidiFeed)) is what the UI sets: the grid and
//! the keys held. `Repeater` is the audio thread's side: with the transport running the lines
//! are the timeline's; stopped, they run at the session's tempo from the moment the first key is
//! held. A strike lasts half a step. The strikes are live MIDI of the feed's port they are held
//! on, played in the block they fall in and, while recording, written to the take at the place
//! they are heard at.
//!
//! Every strike and release is told to the UI too, recording or not ([`Strike`]): through a queue
//! of fixed size that nobody waits for. When it is full a strike is left out, with its release.
//!
//! A key let go ends its note at the next block. A key held as the transport stops is silent
//! from there until it is held anew.

use crate::midi::Ring;
use soundcraft_mix::LiveMidi;
use soundcraft_model::Session;
use soundcraft_time::Samples;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Keys repeating at once; more are not repeated.
pub const KEYS: usize = 16;
/// Most strikes and releases written down in one callback.
const LOG: usize = 256;
/// Most lines one block meets (a guard: the finest grid has far fewer).
const LINES: usize = 64;

/// In a key's word: it is held, and its note sounds already (struck as live MIDI before).
const HELD: u32 = 1 << 31;
const SOUNDS: u32 = 1 << 30;
/// The word's velocity, which may change while the key is held.
const VELOCITY: u32 = 0x7F << 8;

/// A grid: `n` equal steps every `cycle` ticks from the start of the timeline, each line on its
/// nearest tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepeatGrid {
    pub n: u32,
    pub cycle: u32,
}

impl RepeatGrid {
    /// Where line `k` is (ticks).
    pub fn at(self, k: i64) -> i64 {
        let (n, cycle) = (i64::from(self.n.max(1)), i64::from(self.cycle));
        k.div_euclid(n) * cycle + (2 * k.rem_euclid(n) * cycle + n) / (2 * n)
    }
}

/// Strikes and releases waiting for the UI, which collects them every tick.
const TOLD: usize = 1024;

/// When a strike fell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// With the transport running: on the free clock ([`crate::Player::free_position`]), to the
    /// sample.
    Playing(Samples),
    /// Stopped: by the machine's clock. The strikes from one key's press on are as far apart as
    /// they sound; it may lie a buffer ahead.
    Stopped(std::time::Instant),
}

/// A note the audio thread struck for a held key, or its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strike {
    pub when: When,
    pub on: bool,
    /// 0..16.
    pub channel: u8,
    pub pitch: u8,
    pub velocity: u8,
    /// The steps ([`RepeatGrid::n`]) of the grid it was struck on (0: more than fit).
    pub n: u32,
}

/// The audio thread's strikes on their way to the UI.
struct Told(Ring);

impl Default for Told {
    fn default() -> Self {
        Told(Ring::new(TOLD))
    }
}

/// In a told word: a strike (else a release), with the transport running; then the channel (4
/// bits at 26), the pitch (at 19), the velocity (at 12) and the grid's steps.
const ON: u32 = 1 << 31;
const RUNNING: u32 = 1 << 30;
const STEPS: u32 = 0xFFF;

/// What the UI holds down: the grid (none: nothing repeats) and the keys.
#[derive(Default)]
pub struct RepeatKeys {
    /// `n` and `cycle`; 0: off.
    grid: AtomicU64,
    /// Per key: HELD, SOUNDS, channel (4 bits at 24), pitch (at 16), velocity (at 8), serial.
    keys: [AtomicU32; KEYS],
    /// Goes up with every change: the audio thread reads the rest when it did.
    changes: AtomicU32,
    port: AtomicU32,
    /// What the audio thread played, for the UI.
    told: Told,
}

fn word(channel: u8, pitch: u8, velocity: u8) -> u32 {
    HELD | u32::from(channel & 0x0F) << 24 | u32::from(pitch & 0x7F) << 16 | u32::from(velocity.clamp(1, 127)) << 8
}

/// The channel (0..16) and pitch of a key's word.
fn key_of(w: u32) -> (u8, u8) {
    let [a, pitch, ..] = w.to_be_bytes();
    (a & 0x0F, pitch)
}

impl RepeatKeys {
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::Release);
    }

    /// UI thread: the keys repeat on `grid` from its next line on (None: they stop).
    pub fn set_grid(&self, grid: Option<RepeatGrid>) {
        let g = grid.filter(|g| g.n > 0 && g.cycle >= g.n).map_or(0, |g| u64::from(g.n) << 32 | u64::from(g.cycle));
        if self.grid.swap(g, Ordering::Relaxed) != g {
            self.changed();
        }
    }

    pub fn grid(&self) -> Option<RepeatGrid> {
        let g = self.grid.load(Ordering::Relaxed);
        let part = |v: u64| u32::try_from(v & 0xFFFF_FFFF).unwrap_or(0);
        (g != 0).then(|| RepeatGrid { n: part(g >> 32), cycle: part(g) })
    }

    fn slot(&self, channel: u8, pitch: u8) -> Option<&AtomicU32> {
        self.keys.iter().find(|k| {
            let w = k.load(Ordering::Relaxed);
            w & HELD != 0 && key_of(w) == (channel & 0x0F, pitch & 0x7F)
        })
    }

    /// UI thread: the key of `pitch` on `channel` (0..16) is held on feed port `port`;
    /// `sounds`: its note was struck already and ends at the first strike. A key already held
    /// only takes the velocity.
    pub fn hold(&self, port: u8, channel: u8, pitch: u8, velocity: u8, sounds: bool) {
        self.port.store(u32::from(port), Ordering::Relaxed);
        let new = word(channel, pitch, velocity);
        if let Some(k) = self.slot(channel, pitch) {
            k.store(k.load(Ordering::Relaxed) & !VELOCITY | new & VELOCITY, Ordering::Relaxed);
        } else if let Some(k) = self.keys.iter().find(|k| k.load(Ordering::Relaxed) & HELD == 0) {
            // The serial tells a key pressed again from the same one held on.
            let serial = self.changes.load(Ordering::Relaxed) & 0xFF;
            k.store(new | if sounds { SOUNDS } else { 0 } | serial, Ordering::Relaxed);
        }
        self.changed();
    }

    /// UI thread: the key is let go. Send its note-off through the feed after this (not before):
    /// by the time the audio thread plays it, the key strikes no more.
    pub fn let_go(&self, channel: u8, pitch: u8) {
        if let Some(k) = self.slot(channel, pitch) {
            k.store(0, Ordering::Relaxed);
            self.changed();
        }
    }

    /// UI thread: what was played since the last call, to the end of `out`; `epoch`: where the
    /// machine clock's stamps count from.
    pub(crate) fn take_strikes(&self, epoch: std::time::Instant, out: &mut Vec<Strike>) {
        let part = |w: u32, at: u32| ((w >> at) & 0x7F) as u8;
        while let Some((at, w)) = self.told.0.pop() {
            let when = if w & RUNNING != 0 {
                When::Playing(at)
            } else {
                When::Stopped(epoch + std::time::Duration::from_micros(u64::try_from(at).unwrap_or(0)))
            };
            out.push(Strike { when, on: w & ON != 0, channel: part(w, 26) & 0x0F, pitch: part(w, 19), velocity: part(w, 12), n: w & STEPS });
        }
    }

    /// The keys held: (channel 0..16, pitch, velocity).
    pub fn held(&self) -> Vec<(u8, u8, u8)> {
        let words = self.keys.iter().map(|k| k.load(Ordering::Relaxed)).filter(|w| w & HELD != 0);
        words.map(|w| (key_of(w).0, key_of(w).1, w.to_be_bytes()[2])).collect()
    }
}

/// A key as the audio thread has it.
#[derive(Clone, Copy, Default)]
struct Voice {
    word: u32,
    /// Its note sounds, for this many more frames (`i64::MAX`: until the next strike).
    sounds: bool,
    left: i64,
    /// The transport stopped under it.
    dead: bool,
}

/// A block's place: the playhead at its start, its length, and whether the transport runs.
#[derive(Clone, Copy)]
pub(crate) struct Block {
    pub pos: Samples,
    /// The free clock there, and (stopped) the machine's, microseconds on the feed's.
    pub free: Samples,
    pub clock: i64,
    pub frames: i64,
    pub playing: bool,
}

/// The audio thread's side.
pub(crate) struct Repeater {
    voices: [Voice; KEYS],
    grid: Option<RepeatGrid>,
    port: u8,
    seen: u32,
    was_playing: bool,
    /// With the transport stopped: frames since the first key was held.
    free: Option<Samples>,
    /// Frames rendered with the transport running, and what was played at which of them, until
    /// the take has it ([`Self::next_logged`]).
    frames: i64,
    log: Vec<(i64, LiveMidi)>,
    logged: usize,
    /// What this block played, for the UI: frames into it, a strike or a release, whose.
    told: Vec<(i64, bool, u32)>,
    /// The notes the UI was told of that have not ended, a bit per pitch of each channel.
    open: [u128; 16],
    /// Stopped with keys held: the machine's clock as the first came, and the frames since.
    wall: Option<(i64, i64)>,
}

impl Default for Repeater {
    fn default() -> Self {
        Repeater {
            voices: [Voice::default(); KEYS],
            grid: None,
            port: 0,
            seen: 0,
            was_playing: false,
            free: None,
            frames: 0,
            log: Vec::with_capacity(LOG),
            logged: 0,
            told: Vec::with_capacity(LOG),
            open: [0; 16],
            wall: None,
        }
    }
}

/// Puts `e` among `out` by its offset, after those at the same one; false when it is full.
fn place(out: &mut Vec<LiveMidi>, e: LiveMidi) -> bool {
    if out.len() >= out.capacity() {
        return false;
    }
    let i = out.partition_point(|x| x.offset <= e.offset);
    out.insert(i, e);
    true
}

impl Repeater {
    /// The next block: what falls into it goes into `out` (which does not grow).
    pub fn block(&mut self, keys: &RepeatKeys, session: &Session, b: Block, out: &mut Vec<LiveMidi>) {
        let changes = keys.changes.load(Ordering::Acquire);
        if changes != self.seen {
            self.seen = changes;
            self.take_keys(keys, b.playing, out);
        }
        if self.was_playing && !b.playing {
            for i in 0..KEYS {
                self.release(i, 0, b.playing, out);
                if let Some(v) = self.voices.get_mut(i) {
                    v.dead = true;
                }
            }
        }
        self.was_playing = b.playing;
        if self.voices.iter().any(|v| v.word != 0) {
            self.strike_lines(session, b, out);
        } else {
            self.free = None;
        }
        self.tell(&keys.told.0, session.sample_rate.as_f64(), b);
        if b.playing {
            self.frames += b.frames;
        }
    }

    /// What the block played goes to the UI. Only as many strikes as leave room for the ends of
    /// all that sound: a note told of always ends.
    fn tell(&mut self, to: &Ring, rate: f64, b: Block) {
        let held = self.voices.iter().any(|v| v.word != 0);
        let (since, ran) = if b.playing { (0, 0) } else { self.wall.unwrap_or((b.clock, 0)) };
        self.wall = (!b.playing && held).then_some((since, ran + b.frames));
        let steps = self.grid.map_or(0, |g| g.n).min(STEPS + 1) & STEPS;
        for (at, on, word) in self.told.drain(..) {
            let (channel, pitch) = key_of(word);
            let bit = 1u128 << (pitch & 0x7F);
            let Some(open) = self.open.get_mut(usize::from(channel)) else { continue };
            if if on { to.room() <= KEYS } else { *open & bit == 0 } {
                continue;
            }
            let stamp = if b.playing { b.free + at } else { since + ((ran + at) as f64 * 1e6 / rate.max(1.0)) as i64 };
            let velocity = if on { u32::from(word.to_be_bytes()[2]) } else { 0 };
            let w = if on { ON } else { 0 } | if b.playing { RUNNING } else { 0 };
            to.push(stamp, w | u32::from(channel) << 26 | u32::from(pitch) << 19 | velocity << 12 | steps);
            *open = if on { *open | bit } else { *open & !bit };
        }
    }

    /// What the UI changed. A key gone ends its note here, a key back again too.
    fn take_keys(&mut self, keys: &RepeatKeys, playing: bool, out: &mut Vec<LiveMidi>) {
        self.grid = keys.grid();
        for (i, k) in keys.keys.iter().enumerate() {
            let w = k.load(Ordering::Relaxed);
            let was = self.voices.get(i).map_or(0, |v| v.word);
            if (was ^ w) & !VELOCITY != 0 {
                self.release(i, 0, playing, out);
                if let Some(v) = self.voices.get_mut(i) {
                    if v.sounds {
                        // No room for its release: silent, and looked at again next block.
                        v.dead = true;
                        self.seen = self.seen.wrapping_sub(1);
                        continue;
                    }
                    *v = Voice { word: w, sounds: w & SOUNDS != 0, left: i64::MAX, dead: false };
                    // The UI struck that one, and hears of its end.
                    let (channel, pitch) = key_of(w);
                    if let Some(open) = self.open.get_mut(usize::from(channel)).filter(|_| v.sounds) {
                        *open |= 1u128 << (pitch & 0x7F);
                    }
                }
            } else if let Some(v) = self.voices.get_mut(i) {
                v.word = w;
            }
        }
        self.port = u8::try_from(keys.port.load(Ordering::Relaxed)).unwrap_or(u8::MAX);
    }

    fn strike_lines(&mut self, session: &Session, b: Block, out: &mut Vec<LiveMidi>) {
        let live = self.voices.iter().any(|v| v.word != 0 && !v.dead);
        let base = if b.playing {
            self.free = None;
            b.pos
        } else if live && self.grid.is_some() {
            *self.free.get_or_insert(0)
        } else {
            self.free = None;
            0
        };
        if let Some(g) = self.grid.filter(|_| live) {
            let (tempo, rate) = (&session.tempo, session.sample_rate);
            let line = |k: i64| tempo.tick_to_samples(g.at(k), rate);
            let tick = tempo.samples_to_ticks_f(base, rate).floor() as i64;
            // A line or two early: rounding may put the first one either side.
            let first = tick * i64::from(g.n) / i64::from(g.cycle.max(1)) - 2;
            for k in (first..).skip_while(|k| line(*k) < base).take(LINES) {
                let at = line(k) - base;
                if at >= b.frames {
                    break;
                }
                let half = ((line(k + 1) - line(k)) / 2).max(1);
                for i in 0..KEYS {
                    self.strike(i, at, half, b.playing, out);
                }
            }
        }
        for i in 0..KEYS {
            self.run_out(i, b.frames, b.playing, out);
        }
        if let Some(f) = &mut self.free {
            *f += b.frames;
        }
    }

    /// Key `i` struck at `at` (frames into the block) for `half` frames.
    fn strike(&mut self, i: usize, at: i64, half: i64, playing: bool, out: &mut Vec<LiveMidi>) {
        let Some(v) = self.voices.get(i).copied().filter(|v| v.word != 0 && !v.dead) else { return };
        // The strike before ends in its own time, or here.
        self.release(i, v.left.min(at), playing, out);
        let struck = self.send(v.word, 0x90, at, playing, out);
        if let Some(v) = self.voices.get_mut(i) {
            (v.sounds, v.left) = (struck, at + half);
        }
    }

    /// Key `i`'s note ends in this block of `frames` if its time is up, else later.
    fn run_out(&mut self, i: usize, frames: i64, playing: bool, out: &mut Vec<LiveMidi>) {
        let Some(v) = self.voices.get(i).copied().filter(|v| v.sounds && v.left != i64::MAX) else { return };
        if v.left < frames {
            self.release(i, v.left, playing, out);
        } else if let Some(v) = self.voices.get_mut(i) {
            v.left -= frames;
        }
    }

    /// Key `i`'s note, if it sounds, ends `at` frames into the block.
    fn release(&mut self, i: usize, at: i64, playing: bool, out: &mut Vec<LiveMidi>) {
        let Some(v) = self.voices.get(i).copied().filter(|v| v.sounds) else { return };
        let ended = self.send(v.word, 0x80, at.max(0), playing, out);
        if let Some(v) = self.voices.get_mut(i) {
            // (No room left in the block: at the start of the next.)
            (v.sounds, v.left) = (!ended, 0);
        }
    }

    fn send(&mut self, word: u32, kind: u8, at: i64, playing: bool, out: &mut Vec<LiveMidi>) -> bool {
        let (channel, pitch) = key_of(word);
        let velocity = if kind == 0x90 { word.to_be_bytes()[2] } else { 0 };
        let e = LiveMidi { offset: u32::try_from(at).unwrap_or(0), port: self.port, status: kind | channel, data1: pitch, data2: velocity };
        let sent = place(out, e);
        if sent && playing && self.log.len() < self.log.capacity() {
            // In time: the keys' strikes and releases of one block come key by key.
            let when = self.frames + at;
            let i = self.log.partition_point(|x| x.0 <= when);
            self.log.insert(i, (when, e));
        }
        if sent && self.told.len() < self.told.capacity() {
            self.told.push((at, kind == 0x90, word));
        }
        sent
    }

    /// For the take: the next thing played since it was last asked, if that is at least `age`
    /// frames ago, and its age.
    pub fn next_logged(&mut self, age: i64) -> Option<(i64, LiveMidi)> {
        let (at, e) = *self.log.get(self.logged)?;
        let old = self.frames - at;
        (old >= age).then(|| {
            self.logged += 1;
            (old, e)
        })
    }

    /// The take has all of it.
    pub fn forget_logged(&mut self) {
        self.log.clear();
        self.logged = 0;
    }

    /// The tempo or the rate changed: `map` takes a place on the old timeline to the new one.
    pub fn retime(&mut self, map: impl Fn(Samples) -> Samples) {
        self.free = self.free.map(map);
    }
}

#[cfg(test)]
mod tests;
