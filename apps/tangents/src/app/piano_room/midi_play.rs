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
        let secs = |tick: i64| seconds_at(&tempos, tick.max(0));
        let mut events = Vec::new();
        for tr in &smf.tracks {
            for n in tr.sequence.notes.iter().filter(|n| n.channel & 0x0f != DRUMS) {
                let p = n.pitch.min(127);
                events.push(Event { at: secs(n.start), kind: 0x90, d1: p, d2: n.velocity.clamp(1, 127) });
                events.push(Event { at: secs(n.start + n.length.max(1)), kind: 0x80, d1: p, d2: 0 });
            }
            for c in tr.sequence.ctrls.iter().filter(|c| c.channel & 0x0f != DRUMS && c.kind == CtrlKind::Cc(SUSTAIN)) {
                events.push(Event { at: secs(c.tick), kind: 0xB0, d1: SUSTAIN, d2: u8::try_from(c.value.clamp(0, 127)).unwrap_or(0) });
            }
        }
        // In time; at one moment a note ends before one starts (a repeated note restrikes).
        let order = |k: u8| match k {
            0x80 => 0,
            0xB0 => 1,
            _ => 2,
        };
        events.sort_by(|a, b| a.at.total_cmp(&b.at).then(order(a.kind).cmp(&order(b.kind))));
        if let Some(first) = events.iter().find(|e| e.kind == 0x90).map(|e| e.at) {
            let cut = (first - LEAD_IN).max(0.0);
            for e in &mut events {
                e.at = (e.at - cut).max(0.0);
            }
        } else {
            return Err("this midi file has no notes for the piano".into());
        }
        Ok(Schedule { events })
    }

    /// Its notes (through `snap`, a file's snap map, if any) and its sustain pedal's spans, each
    /// with its start and end, in time order (for the roll mod to show them coming).
    pub fn ahead(&self, snap: Option<&[u8; 128]>) -> Vec<super::roll::Ahead> {
        use super::roll::Ahead;
        use crate::ui::room3d::mechanism::PEDAL;
        let mut out = Vec::new();
        let mut open: Vec<(u8, f64)> = Vec::new();
        let mut pedal: Option<f64> = None;
        let end = self.events.last().map_or(0.0, |e| e.at);
        for e in &self.events {
            match e.kind {
                0x90 => {
                    if let Some(i) = open.iter().position(|o| o.0 == e.d1) {
                        let (p, on) = open.swap_remove(i);
                        out.push(Ahead { pitch: f32::from(p), on, off: e.at });
                    }
                    open.push((e.d1, e.at));
                }
                0x80 => {
                    if let Some(i) = open.iter().position(|o| o.0 == e.d1) {
                        let (p, on) = open.swap_remove(i);
                        out.push(Ahead { pitch: f32::from(p), on, off: e.at });
                    }
                }
                0xB0 if e.d1 == SUSTAIN => match (pedal, e.d2 >= 64) {
                    (None, true) => pedal = Some(e.at),
                    (Some(on), false) => {
                        out.push(Ahead { pitch: PEDAL, on, off: e.at });
                        pedal = None;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        out.extend(open.into_iter().map(|(p, on)| Ahead { pitch: f32::from(p), on, off: end }));
        if let Some(on) = pedal {
            out.push(Ahead { pitch: PEDAL, on, off: end });
        }
        if let Some(map) = snap {
            for a in out.iter_mut().filter(|a| a.pitch >= 0.0) {
                a.pitch = f32::from(map[a.pitch as usize & 127]);
            }
        }
        out.sort_by(|a, b| a.on.total_cmp(&b.on));
        out
    }

    /// How long it plays (seconds).
    #[cfg(test)]
    pub fn length(&self) -> f64 {
        self.events.last().map_or(0.0, |e| e.at)
    }
}

/// Where a playing file's messages go.
pub struct Out {
    pub feed: Arc<MidiFeed>,
    pub port: u8,
    /// 1-based.
    pub channel: u8,
    pub held: Arc<Held>,
    pub link: Arc<RoomLink>,
}

impl Out {
    fn send(&self, kind: u8, d1: u8, d2: u8) {
        use super::sound::FROM_FILE;
        // Through the room's snap to scale (a note-off lets go of what its note struck).
        let d1 = match kind {
            0x90 if d2 > 0 => self.link.snap.on(FROM_FILE, d1),
            0x80 | 0x90 => self.link.snap.off(FROM_FILE, d1),
            _ => Some(d1),
        };
        let Some(d1) = d1 else { return };
        let b = [kind | (self.channel.clamp(1, 16) - 1), d1 & 0x7f, d2 & 0x7f];
        self.feed.receive(self.port, &b);
        self.held.hear(self.port, &b);
        if kind == 0xB0 && d1 == SUSTAIN {
            self.link.set_pedal(d2);
        }
    }

    /// Every note let go and the pedal up.
    fn quiet(&self, sounding: &mut Vec<u8>) {
        for p in sounding.drain(..) {
            self.send(0x80, p, 0);
        }
        self.send(0xB0, SUSTAIN, 0);
    }
}

#[derive(Default)]
struct Flags {
    stop: AtomicBool,
    paused: AtomicBool,
    done: AtomicBool,
    /// Where it has played to (seconds, an `f64`'s bits).
    played: AtomicU64,
}

/// A file playing on its thread.
pub struct FilePlay {
    flags: Arc<Flags>,
    thread: Option<JoinHandle<()>>,
}

impl FilePlay {
    pub fn start(schedule: Schedule, out: Out) -> FilePlay {
        let flags = Arc::new(Flags::default());
        let f = Arc::clone(&flags);
        let thread = std::thread::Builder::new().name("tangents piano room file".into()).spawn(move || run(&schedule, &out, &f)).ok();
        FilePlay { flags, thread }
    }

    /// Paused or playing on.
    pub fn set_paused(&self, on: bool) {
        self.flags.paused.store(on, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.flags.paused.load(Ordering::Relaxed)
    }

    /// Where it has played to (seconds on its own clock).
    pub fn position(&self) -> f64 {
        f64::from_bits(self.flags.played.load(Ordering::Relaxed))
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
    let (mut played, mut last, mut i) = (0.0f64, Instant::now(), 0usize);
    let mut was_paused = false;
    while !flags.stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let paused = flags.paused.load(Ordering::Relaxed);
        if paused && !was_paused {
            out.quiet(&mut sounding);
        }
        was_paused = paused;
        if !paused {
            played += now.duration_since(last).as_secs_f64();
        }
        flags.played.store(played.to_bits(), Ordering::Relaxed);
        last = now;
        while let Some(e) = s.events.get(i).filter(|e| e.at <= played) {
            match e.kind {
                0x90 => {
                    if !sounding.contains(&e.d1) {
                        sounding.push(e.d1);
                    }
                }
                0x80 => sounding.retain(|p| *p != e.d1),
                _ => {}
            }
            out.send(e.kind, e.d1, e.d2);
            i += 1;
        }
        if i >= s.events.len() {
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
}
