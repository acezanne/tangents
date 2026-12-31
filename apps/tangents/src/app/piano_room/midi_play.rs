//! A MIDI file dropped on the room plays on its piano: every track and channel merged onto the
//! piano (but channel 10, the drums), the tempo map followed, the sustain pedal (controller 64)
//! too. The file is read by the app's reader (`soundcraft_midi::read_smf_lenient`, as
//! `midi_file`), turned into a list of messages in seconds ([`Schedule`]), and sent by a thread
//! of its own to the room's port as they fall due, as a keyboard would play them: so the keys,
//! the pedal and the floating roll follow by the same path as any key played. Silence before the
//! first note is cut to [`LEAD_IN`]. Another file replaces it; escape or space stops it (space
//! again plays it from the start, see `piano_room`), pausing lets go of the notes sounding.

use super::sound::{RoomLink, SUSTAIN};
use crate::app::audition::Held;
use soundcraft_midi::{CtrlKind, MidiError, PPQ};
use soundcraft_playback::midi::MidiFeed;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The General MIDI drum channel (0-based), not played on the piano.
const DRUMS: u8 = 9;
/// Silence kept before the first note (seconds).
pub const LEAD_IN: f64 = 0.25;
/// How often the player thread looks at the time.
const STEP: Duration = Duration::from_millis(1);
/// Notes moved onto one pitch this close (seconds) are struck once.
const TOGETHER: f64 = 0.03;

/// A message to send: (seconds from the start, status kind 0x80/0x90/0xB0, data 1, data 2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub at: f64,
    pub kind: u8,
    pub d1: u8,
    pub d2: u8,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Schedule {
    pub events: Vec<Event>,
    /// Its beats (seconds, as the events), each marked if a bar begins there.
    pub beats: Vec<(f64, bool)>,
    /// What it was read from, to time it again (see [`Schedule::timed`]); none for one made by
    /// hand.
    pub source: Option<Arc<Source>>,
}

/// A file's times in ticks: each event's (in the events' order), each beat's, the tempo map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    pub ticks: Vec<i64>,
    pub beats: Vec<(i64, bool)>,
    pub tempos: Vec<(i64, f64)>,
}

/// The midi speed (a share: 1 as written) at slider position `v` (0 … 1): logarithmic, 10 % at
/// 0, 100 % in the middle, 800 % at 1.
pub fn speed_at(v: f32) -> f64 {
    let v = f64::from(v.clamp(0.0, 1.0));
    if v < 0.5 { 0.1f64.powf((0.5 - v) / 0.5) } else { 8.0f64.powf((v - 0.5) / 0.5) }
}

/// The slider's place for the midi speed `s` (the inverse of [`speed_at`]).
#[cfg(test)]
pub fn speed_pos(s: f64) -> f32 {
    let s = s.clamp(0.1, 8.0);
    (if s < 1.0 { 0.5 - 0.5 * s.log10() / 0.1f64.log10() } else { 0.5 + 0.5 * s.ln() / 8.0f64.ln() }) as f32
}

/// The file's clock: how far into the file (seconds as timed) real time `dt` takes it at `speed`.
pub fn advance(played: f64, dt: f64, speed: f64) -> f64 {
    played + dt.max(0.0) * speed.clamp(0.1, 8.0)
}

/// The most beats a file's grid keeps.
const MAX_BEATS: usize = 100_000;

/// The beats up to `last` (ticks) under the time signatures `meters` ((tick, numerator,
/// denominator), 4/4 before the first): each beat's tick, and whether a bar begins there. A new
/// signature begins a bar.
pub fn beat_grid(meters: &[(i64, u8, u8)], last: i64) -> Vec<(i64, bool)> {
    let mut m: Vec<(i64, u8, u8)> = meters.iter().copied().filter(|m| m.1 > 0 && m.2 > 0 && m.0 >= 0).collect();
    m.sort_by_key(|m| m.0);
    let (mut num, mut den) = (4u8, 4u8);
    let (mut tick, mut n, mut next) = (0i64, 0u32, 0usize);
    let mut out = Vec::new();
    while tick <= last && out.len() < MAX_BEATS {
        while let Some(&(_, a, b)) = m.get(next).filter(|x| x.0 <= tick) {
            (num, den, n) = (a, b, 0);
            next += 1;
        }
        out.push((tick, n == 0));
        n = (n + 1) % u32::from(num);
        let step = (i64::from(PPQ) * 4 / i64::from(den.min(64))).max(1);
        tick += step;
        if let Some(&(at, _, _)) = m.get(next).filter(|x| x.0 < tick) {
            tick = at;
        }
    }
    out
}

/// Seconds at `tick` under the tempo map `tempos` ((tick, bpm), sorted; 120 before the first).
pub fn seconds_at(tempos: &[(i64, f64)], tick: i64) -> f64 {
    let (mut secs, mut from, mut bpm) = (0.0, 0i64, 120.0);
    for &(t, b) in tempos {
        if t >= tick {
            break;
        }
        secs += (t - from) as f64 / f64::from(PPQ) * 60.0 / bpm;
        (from, bpm) = (t, b);
    }
    secs + (tick - from) as f64 / f64::from(PPQ) * 60.0 / bpm
}

impl Schedule {
    /// The file's bytes as messages in time order.
    pub fn read(bytes: &[u8]) -> Result<Schedule, String> {
        let read = soundcraft_midi::read_smf_lenient(bytes).map_err(|e| match e {
            MidiError::NotSmf => "not a midi file".to_string(),
            e => format!("could not read this midi file: {e}"),
        })?;
        let smf = &read.smf;
        let mut tempos: Vec<(i64, f64)> = smf.tempos.iter().copied().filter(|(_, b)| b.is_finite() && *b > 0.0).collect();
        tempos.sort_by_key(|t| t.0);
        let mut ticked: Vec<(i64, Event)> = Vec::new();
        for tr in &smf.tracks {
            for n in tr.sequence.notes.iter().filter(|n| n.channel & 0x0f != DRUMS) {
                let p = n.pitch.min(127);
                ticked.push((n.start.max(0), Event { at: 0.0, kind: 0x90, d1: p, d2: n.velocity.clamp(1, 127) }));
                ticked.push(((n.start + n.length.max(1)).max(0), Event { at: 0.0, kind: 0x80, d1: p, d2: 0 }));
            }
            for c in tr.sequence.ctrls.iter().filter(|c| c.channel & 0x0f != DRUMS && c.kind == CtrlKind::Cc(SUSTAIN)) {
                ticked.push((c.tick.max(0), Event { at: 0.0, kind: 0xB0, d1: SUSTAIN, d2: u8::try_from(c.value.clamp(0, 127)).unwrap_or(0) }));
            }
        }
        // In time; at one moment a note ends before one starts (a repeated note restrikes).
        let order = |k: u8| match k {
            0x80 => 0,
            0xB0 => 1,
            _ => 2,
        };
        ticked.sort_by(|a, b| a.0.cmp(&b.0).then(order(a.1.kind).cmp(&order(b.1.kind))));
        if !ticked.iter().any(|e| e.1.kind == 0x90) {
            return Err("this midi file has no notes for the piano".into());
        }
        let last = ticked.last().map_or(0, |e| e.0);
        let source = Source { ticks: ticked.iter().map(|e| e.0).collect(), beats: beat_grid(&smf.meters, last), tempos };
        let shell = Schedule { events: ticked.into_iter().map(|e| e.1).collect(), beats: Vec::new(), source: Some(Arc::new(source)) };
        Ok(shell.timed(None))
    }

    /// Timed as written (None: the tempo map followed) or fixed at one tempo (the room's, bpm),
    /// silence before the first note cut to [`LEAD_IN`]. One made by hand stays as it is.
    pub fn timed(&self, fixed: Option<f64>) -> Schedule {
        let Some(src) = &self.source else { return self.clone() };
        let secs = |tick: i64| match fixed {
            Some(bpm) => tick as f64 / f64::from(PPQ) * 60.0 / bpm.max(1.0),
            None => seconds_at(&src.tempos, tick),
        };
        let first = self.events.iter().zip(&src.ticks).find(|(e, _)| e.kind == 0x90).map_or(0.0, |(_, t)| secs(*t));
        let cut = (first - LEAD_IN).max(0.0);
        let events = self.events.iter().zip(&src.ticks).map(|(e, t)| Event { at: (secs(*t) - cut).max(0.0), ..*e }).collect();
        let beats = src.beats.iter().map(|&(t, bar)| (secs(t) - cut, bar)).collect();
        Schedule { events, beats, source: self.source.clone() }
    }

    /// The time in `other` (the same file timed otherwise) at the same place as `t` in this one:
    /// between its events, in proportion.
    pub fn map_time(&self, t: f64, other: &Schedule) -> f64 {
        let n = self.events.len().min(other.events.len());
        let i = self.events[..n].partition_point(|e| e.at <= t);
        match (i.checked_sub(1).map(|k| (self.events[k].at, other.events[k].at)), self.events[..n].get(i).map(|e| e.at).zip(other.events.get(i).map(|e| e.at))) {
            (Some((a0, b0)), Some((a1, b1))) if a1 > a0 => b0 + (t - a0) / (a1 - a0) * (b1 - b0),
            (Some((a0, b0)), _) => b0 + (t - a0),
            (None, Some((a1, b1))) => b1 - (a1 - t),
            (None, None) => t,
        }
    }

    /// Its notes (through `snap`, a file's snap map, if any) and its sustain pedal's spans, each
    /// with its start and end, in time order (for the roll mod to show them coming).
    pub fn ahead(&self, snap: Option<&[u8; 128]>) -> Vec<super::roll::Ahead> {
        use super::roll::Ahead;
        use crate::ui::room3d::mechanism::PEDAL;
        let mut out = Vec::new();
        // Notes sounding (pitch, on, velocity); notes let go under the pedal (their indices).
        let mut open: Vec<(u8, f64, u8)> = Vec::new();
        let mut held_on: Vec<usize> = Vec::new();
        let mut pedal: Option<f64> = None;
        let end = self.events.last().map_or(0.0, |e| e.at);
        let close = |out: &mut Vec<Ahead>, held_on: &mut Vec<usize>, (p, on, vel): (u8, f64, u8), at: f64, pedal: bool| {
            if pedal {
                held_on.push(out.len());
            }
            out.push(Ahead { pitch: f32::from(p), on, off: at, vel, sound: at });
        };
        for e in &self.events {
            match e.kind {
                0x90 | 0x80 => {
                    if let Some(i) = open.iter().position(|o| o.0 == e.d1) {
                        let o = open.swap_remove(i);
                        close(&mut out, &mut held_on, o, e.at, pedal.is_some());
                    }
                    if e.kind == 0x90 {
                        open.push((e.d1, e.at, e.d2));
                    }
                }
                0xB0 if e.d1 == SUSTAIN => match (pedal, e.d2 >= 64) {
                    (None, true) => pedal = Some(e.at),
                    (Some(on), false) => {
                        out.push(Ahead { pitch: PEDAL, on, off: e.at, vel: 0, sound: e.at });
                        for i in held_on.drain(..) {
                            out[i].sound = e.at;
                        }
                        pedal = None;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        for o in std::mem::take(&mut open) {
            close(&mut out, &mut held_on, o, end, false);
        }
        for i in held_on.drain(..) {
            out[i].sound = end;
        }
        if let Some(on) = pedal {
            out.push(Ahead { pitch: PEDAL, on, off: end, vel: 0, sound: end });
        }
        if let Some(map) = snap {
            for a in out.iter_mut().filter(|a| a.pitch >= 0.0) {
                a.pitch = f32::from(map[a.pitch as usize & 127]);
            }
        }
        out.sort_by(|a, b| a.on.total_cmp(&b.on));
        out
    }

    /// Where each event's note ends (its own time for all but a note on).
    fn ends(&self) -> Vec<f64> {
        let mut out: Vec<f64> = self.events.iter().map(|e| e.at).collect();
        let mut open: [Option<usize>; 128] = [None; 128];
        for (i, e) in self.events.iter().enumerate().filter(|(_, e)| matches!(e.kind, 0x80 | 0x90)) {
            let slot = &mut open[usize::from(e.d1 & 0x7f)];
            if let Some(on) = slot.take() {
                out[on] = e.at;
            }
            if e.kind == 0x90 {
                *slot = Some(i);
            }
        }
        out
    }

    /// How long it plays (seconds).
    pub fn length(&self) -> f64 {
        self.events.last().map_or(0.0, |e| e.at)
    }
}

/// Where a playing file's (or the code pattern's) messages go, and from which source they come
/// for the snap to scale (`sound::FROM_FILE`, `sound::FROM_CODE`).
pub struct Out {
    pub feed: Arc<MidiFeed>,
    pub port: u8,
    /// 1-based.
    pub channel: u8,
    pub held: Arc<Held>,
    pub link: Arc<RoomLink>,
    pub from: u8,
}

impl Out {
    pub(super) fn send(&self, kind: u8, d1: u8, d2: u8) {
        // Through the room's snap to scale (a note-off lets go of what its note struck).
        let d1 = match kind {
            0x90 if d2 > 0 => self.link.snap.on(self.from, d1),
            0x80 | 0x90 => self.link.snap.off(self.from, d1),
            _ => Some(d1),
        };
        if let Some(d1) = d1 {
            self.pass(kind, d1, d2);
        }
    }

    /// Event `e` of a schedule, a note on that lasts to `end`: moved as the loop's chords have it
    /// (see `moves`), the loop gone round `wraps` times. A note moved onto a pitch that sounds
    /// for one struck before it strikes it again.
    fn play(&self, e: &Event, end: f64, wraps: u64, last: &mut [f64; 128]) {
        let moves = if e.kind == 0x90 && e.d2 > 0 { self.link.moves() } else { None };
        let Some(moves) = moves else { return self.send(e.kind, e.d1, e.d2) };
        let s = self.link.snap.on_through(self.from, e.d1, |p| moves.heard(p, e.at, end, wraps));
        let last = &mut last[usize::from(s.pitch)];
        if s.sounds {
            if !s.moved || (e.at - *last).abs() < TOGETHER {
                return;
            }
            self.pass(0x80, s.pitch, 0);
        }
        *last = e.at;
        self.pass(0x90, s.pitch, e.d2);
    }

    /// A message as it is to the instrument, the keys and the capture.
    fn pass(&self, kind: u8, d1: u8, d2: u8) {
        self.link.tap(self.from, kind, d1, d2);
        let b = [kind | (self.channel.clamp(1, 16) - 1), d1 & 0x7f, d2 & 0x7f];
        self.feed.receive(self.port, &b);
        self.held.hear(self.port, &b);
        if kind == 0xB0 && d1 == SUSTAIN {
            self.link.set_pedal(d2);
        }
    }

    /// Every note let go and the pedal up (chords have no pedal: the player's own stays).
    fn quiet(&self, sounding: &mut Vec<u8>) {
        for p in sounding.drain(..) {
            self.send(0x80, p, 0);
        }
        if self.from != super::sound::FROM_CHORDS {
            self.send(0xB0, SUSTAIN, 0);
        }
    }
}

#[derive(Default)]
struct Flags {
    stop: AtomicBool,
    paused: AtomicBool,
    done: AtomicBool,
    /// Where it has played to (seconds, an `f64`'s bits).
    played: AtomicU64,
    /// A place to go to (seconds, an `f64`'s bits; NaN none): silently, the notes let go.
    seek: AtomicU64,
    /// The midi speed (a share, an `f64`'s bits).
    speed: AtomicU64,
    /// A span played round and round (its start and end, seconds; NaN: none).
    loop_from: AtomicU64,
    loop_to: AtomicU64,
    /// The loop's ends gone round so far, and the one at which it stops (`u64::MAX`: none).
    wraps: AtomicU64,
    last_wrap: AtomicU64,
    /// Where it had played to and when (`soundcraft_playback::clock::now_ns`), at its last step.
    seen: std::sync::Mutex<(f64, u64)>,
}

/// A file playing on its thread.
pub struct FilePlay {
    flags: Arc<Flags>,
    thread: Option<JoinHandle<()>>,
}

impl FilePlay {
    pub fn start(schedule: Schedule, out: Out) -> FilePlay {
        let flags = Arc::new(Flags::default());
        flags.seek.store(f64::NAN.to_bits(), Ordering::Relaxed);
        flags.speed.store(1.0f64.to_bits(), Ordering::Relaxed);
        flags.loop_from.store(f64::NAN.to_bits(), Ordering::Relaxed);
        flags.loop_to.store(f64::NAN.to_bits(), Ordering::Relaxed);
        flags.last_wrap.store(u64::MAX, Ordering::Relaxed);
        let f = Arc::clone(&flags);
        let thread = std::thread::Builder::new().name("tangents piano room file".into()).spawn(move || run(&schedule, &out, &f)).ok();
        FilePlay { flags, thread }
    }

    /// Plays on at `speed` (a share: 1 as timed) from where it is.
    pub fn set_speed(&self, speed: f64) {
        self.flags.speed.store(speed.clamp(0.1, 8.0).to_bits(), Ordering::Relaxed);
    }

    /// Paused or playing on.
    pub fn set_paused(&self, on: bool) {
        self.flags.paused.store(on, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.flags.paused.load(Ordering::Relaxed)
    }

    /// Plays `span` (from, to: seconds on its own clock) round and round from now on (None:
    /// straight on). Reaching its end it goes back to its start silently, as a seek.
    pub fn set_loop(&self, span: Option<(f64, f64)>) {
        let (a, b) = span.filter(|s| s.1 - s.0 > 1e-3).unwrap_or((f64::NAN, f64::NAN));
        self.flags.loop_from.store(a.to_bits(), Ordering::Relaxed);
        self.flags.loop_to.store(b.to_bits(), Ordering::Relaxed);
    }

    /// Goes to `t` (seconds on its own clock) silently: what sounds is let go, nothing between
    /// is played; it plays on from there (or stays paused). Seen at once in [`Self::position`].
    pub fn seek(&self, t: f64) {
        let t = t.max(0.0);
        self.flags.played.store(t.to_bits(), Ordering::Relaxed);
        self.flags.seek.store(t.to_bits(), Ordering::Relaxed);
    }

    /// Where it has played to (seconds on its own clock).
    pub fn position(&self) -> f64 {
        f64::from_bits(self.flags.played.load(Ordering::Relaxed))
    }

    /// Its speed (a share: 1 as timed).
    pub fn speed(&self) -> f64 {
        f64::from_bits(self.flags.speed.load(Ordering::Relaxed))
    }

    /// The loop's ends gone round so far.
    pub fn wraps(&self) -> u64 {
        self.flags.wraps.load(Ordering::Relaxed)
    }

    /// The loop's end number `wrap` (counted as [`Self::wraps`] counts) is its last: there what
    /// is due before it is sent, every note is let go and it stops, played to its end (None:
    /// round and round).
    pub fn end_at_wrap(&self, wrap: Option<u64>) {
        self.flags.last_wrap.store(wrap.unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Where it had played to (seconds on its own clock) and when (on
    /// `soundcraft_playback::clock::now_ns`), at its last step.
    pub fn seen(&self) -> (f64, u64) {
        self.flags.seen.lock().map_or((self.position(), soundcraft_playback::clock::now_ns()), |s| *s)
    }

    /// Played to its end.
    pub fn done(&self) -> bool {
        self.flags.done.load(Ordering::Relaxed)
    }

    /// Stops and lets go of every note (waits for the thread, a millisecond or so).
    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.flags.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for FilePlay {
    fn drop(&mut self) {
        self.halt();
    }
}

fn run(s: &Schedule, out: &Out, flags: &Flags) {
    let mut sounding: Vec<u8> = Vec::new();
    let ends = s.ends();
    let end_of = |i: usize| ends.get(i).copied().unwrap_or(0.0);
    let mut struck = [f64::NEG_INFINITY; 128];
    let (mut played, mut last, mut i) = (0.0f64, Instant::now(), 0usize);
    let mut was_paused = false;
    while !flags.stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let paused = flags.paused.load(Ordering::Relaxed);
        if paused && !was_paused {
            out.quiet(&mut sounding);
        }
        was_paused = paused;
        let seek = f64::from_bits(flags.seek.swap(f64::NAN.to_bits(), Ordering::Relaxed));
        if seek.is_finite() {
            out.quiet(&mut sounding);
            played = seek;
            i = s.events.partition_point(|e| e.at < seek);
        }
        if !paused {
            played = advance(played, now.duration_since(last).as_secs_f64(), f64::from_bits(flags.speed.load(Ordering::Relaxed)));
            let (a, b) = (f64::from_bits(flags.loop_from.load(Ordering::Relaxed)), f64::from_bits(flags.loop_to.load(Ordering::Relaxed)));
            if a.is_finite() && b > a && played >= b {
                // Round again: what is due before the end first, then back to the start.
                while let Some(e) = s.events.get(i).filter(|e| e.at < b) {
                    if e.kind == 0x90 && !sounding.contains(&e.d1) {
                        sounding.push(e.d1);
                    } else if e.kind == 0x80 {
                        sounding.retain(|p| *p != e.d1);
                    }
                    out.play(e, end_of(i), flags.wraps.load(Ordering::Relaxed), &mut struck);
                    i += 1;
                }
                out.quiet(&mut sounding);
                // Its last time round: nothing of the next is sent.
                if flags.wraps.fetch_add(1, Ordering::Relaxed) + 1 >= flags.last_wrap.load(Ordering::Relaxed) {
                    flags.played.store(b.to_bits(), Ordering::Relaxed);
                    flags.done.store(true, Ordering::Relaxed);
                    return;
                }
                played = a + (played - b) % (b - a);
                i = s.events.partition_point(|e| e.at < a);
            }
        }
        flags.played.store(played.to_bits(), Ordering::Relaxed);
        if let Ok(mut seen) = flags.seen.lock() {
            *seen = (played, soundcraft_playback::clock::now_ns().saturating_sub(u64::try_from(now.elapsed().as_nanos()).unwrap_or(0)));
        }
        last = now;
        // (Paused, nothing is sent: a place sought on an onset sounds it once played on.)
        while let Some(e) = s.events.get(i).filter(|e| !paused && e.at <= played) {
            match e.kind {
                0x90 => {
                    if !sounding.contains(&e.d1) {
                        sounding.push(e.d1);
                    }
                }
                0x80 => sounding.retain(|p| *p != e.d1),
                _ => {}
            }
            out.play(e, end_of(i), flags.wraps.load(Ordering::Relaxed), &mut struck);
            i += 1;
        }
        let looping = f64::from_bits(flags.loop_to.load(Ordering::Relaxed)).is_finite();
        if i >= s.events.len() && !looping {
            flags.done.store(true, Ordering::Relaxed);
            break;
        }
        std::thread::sleep(STEP);
    }
    out.quiet(&mut sounding);
}

#[cfg(test)]
pub use tests::file as test_file;

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_midi::{CtrlEvent, Note, Sequence, Smf, SmfTrack};

    pub fn note(pitch: u8, start: i64, length: i64, channel: u8) -> Note {
        Note { pitch, velocity: 90, release_velocity: 64, channel, start, length }
    }

    /// Two tracks (one with the pedal, one on the drum channel too), 120 then 60 bpm from beat 2.
    pub fn file() -> Vec<u8> {
        let q = i64::from(PPQ);
        let a = Sequence {
            notes: vec![note(60, 4 * q, q, 0), note(64, 2 * q, q, 0)],
            ctrls: vec![CtrlEvent { tick: 2 * q, channel: 0, kind: CtrlKind::Cc(SUSTAIN), value: 127 }],
            sysex: Vec::new(),
        };
        let b = Sequence { notes: vec![note(67, 3 * q, q / 2, 1), note(36, 3 * q, q, DRUMS)], ctrls: Vec::new(), sysex: Vec::new() };
        let smf = Smf {
            tracks: vec![SmfTrack { name: "a".into(), sequence: a }, SmfTrack { name: "b".into(), sequence: b }],
            tempos: vec![(0, 120.0), (3 * q, 60.0)],
            ..Smf::default()
        };
        soundcraft_midi::write_smf(&smf).unwrap()
    }

    #[test]
    fn the_tempo_map_turns_ticks_into_seconds() {
        let q = i64::from(PPQ);
        let t = [(0, 120.0), (2 * q, 60.0)];
        assert!((seconds_at(&t, 2 * q) - 1.0).abs() < 1e-9);
        assert!((seconds_at(&t, 3 * q) - 2.0).abs() < 1e-9);
        assert!((seconds_at(&[], q) - 0.5).abs() < 1e-9, "120 without a tempo");
    }

    #[test]
    fn a_file_plays_its_tracks_merged_in_tempo_order_without_the_drums() {
        let s = Schedule::read(&file()).unwrap();
        let ons: Vec<(u8, f64)> = s.events.iter().filter(|e| e.kind == 0x90).map(|e| (e.d1, e.at)).collect();
        // 64 at beat 2 (1 s), 67 at beat 3 (1.5 s), 60 at beat 4 (1.5 s + 1 s at 60 bpm);
        // the lead-in cut to LEAD_IN before the first.
        let cut = 1.0 - LEAD_IN;
        let want = [(64, 1.0 - cut), (67, 1.5 - cut), (60, 2.5 - cut)];
        assert_eq!(ons.len(), 3, "the drum note left out: {ons:?}");
        for ((p, at), (wp, wat)) in ons.iter().zip(want) {
            assert_eq!(*p, wp);
            assert!((at - wat).abs() < 1e-6, "{p} at {at}, wanted {wat}");
        }
        assert!(s.events.iter().any(|e| e.kind == 0xB0 && e.d1 == SUSTAIN && e.d2 == 127), "the pedal");
        assert!(s.events.windows(2).all(|w| w[0].at <= w[1].at));
        assert!((s.length() - (3.5 - cut)).abs() < 1e-6, "to the last note's end");
        // Its notes, paired, and the pedal held to the end, for the roll mod.
        let ahead = s.ahead(None);
        let notes: Vec<(f32, f64, f64)> = ahead.iter().map(|a| (a.pitch, a.on, a.off)).collect();
        assert!(notes.contains(&(64.0, 1.0 - cut, 1.5 - cut)) && notes.contains(&(60.0, 2.5 - cut, 3.5 - cut)), "{notes:?}");
        assert!(ahead.iter().any(|a| a.pitch == crate::ui::room3d::mechanism::PEDAL && a.off == s.length()));
    }

    #[test]
    fn a_file_without_piano_notes_or_not_midi_is_refused() {
        assert!(Schedule::read(b"hello").is_err());
        let smf = Smf {
            tracks: vec![SmfTrack {
                name: String::new(),
                sequence: Sequence { notes: vec![note(36, 0, 100, DRUMS)], ctrls: Vec::new(), sysex: Vec::new() },
            }],
            ..Smf::default()
        };
        assert!(Schedule::read(&soundcraft_midi::write_smf(&smf).unwrap()).is_err());
    }

    #[test]
    fn the_speed_slider_is_logarithmic_with_written_speed_in_the_middle() {
        assert!((speed_at(0.0) - 0.1).abs() < 1e-9 && (speed_at(0.5) - 1.0).abs() < 1e-9 && (speed_at(1.0) - 8.0).abs() < 1e-9);
        let mut last = 0.0;
        for i in 0..=100 {
            let v = i as f32 / 100.0;
            let s = speed_at(v);
            assert!(s > last, "monotone");
            assert!((speed_pos(s) - v).abs() < 1e-4, "inverse at {v}");
            last = s;
        }
        assert!((speed_at(0.75) - 8f64.sqrt()).abs() < 1e-9, "a log scale");
    }

    #[test]
    fn at_double_speed_every_onset_comes_in_half_the_time_and_a_change_keeps_the_place() {
        let s = Schedule::read(&file()).unwrap();
        for (speed, k) in [(2.0, 0.5), (0.5, 2.0), (8.0, 0.125), (0.1, 10.0)] {
            for e in &s.events {
                // The real time it takes the file's clock to reach the event.
                let real = e.at * k;
                assert!((advance(0.0, real, speed) - e.at).abs() < 1e-9);
            }
        }
        // A second at written speed, then a second at double: three seconds in, no jump.
        let p = advance(advance(0.0, 1.0, 1.0), 1.0, 2.0);
        assert!((p - 3.0).abs() < 1e-9);
        assert_eq!(advance(1.0, 1.0, 100.0), 9.0, "clamped to 800 %");
    }

    #[test]
    fn as_written_keeps_the_tempo_change_and_fixed_runs_at_the_first_tempo() {
        let q = i64::from(PPQ);
        let written = Schedule::read(&file()).unwrap();
        let fixed = written.timed(Some(120.0));
        let gaps = |s: &Schedule| s.beats.windows(2).map(|w| w[1].0 - w[0].0).collect::<Vec<f64>>();
        let (gw, gf) = (gaps(&written), gaps(&fixed));
        // Beats 0..3 at 120 bpm, from beat 3 at 60: twice as long, as written.
        assert!((gw[0] - 0.5).abs() < 1e-9 && (gw[3] - 1.0).abs() < 1e-9, "{gw:?}");
        assert!(gf.iter().all(|g| (g - 0.5).abs() < 1e-9), "fixed: every beat alike: {gf:?}");
        assert!(written.beats.iter().step_by(4).all(|b| b.1), "bars every four beats");
        // The same notes in the same order, only timed otherwise; a place maps to the same place.
        assert_eq!(written.events.len(), fixed.events.len());
        assert!(written.events.iter().zip(&fixed.events).all(|(a, b)| a.kind == b.kind && a.d1 == b.d1));
        for (i, e) in written.events.iter().enumerate() {
            assert!((written.map_time(e.at, &fixed) - fixed.events[i].at).abs() < 1e-9);
        }
        let mid = 0.5 * (written.events[1].at + written.events[2].at);
        let m = written.map_time(mid, &fixed);
        assert!(m > fixed.events[1].at && m < fixed.events[2].at, "between the same events");
        let _ = q;
    }

    #[test]
    fn a_beat_grid_follows_time_signatures() {
        let q = i64::from(PPQ);
        let g = beat_grid(&[(0, 3, 4), (6 * q, 6, 8)], 10 * q);
        assert!(g[0].1 && !g[1].1 && !g[2].1 && g[3].1, "3/4: a bar every three beats");
        let at6 = g.iter().position(|b| b.0 == 6 * q).unwrap();
        assert!(g[at6].1 && g[at6 + 1].0 - g[at6].0 == q / 2, "6/8 from beat 6: eighths, a new bar");
        assert!(g[at6 + 6].1 && !g[at6 + 5].1);
        assert_eq!(beat_grid(&[], 4 * q).len(), 5, "4/4 without a signature");
    }
}
