//! tangents fork: instrument tracks sent to MIDI devices, and instrument tracks kept silent.
//!
//! Per track, the app says whether what its instrument is told (clip notes, live input, the
//! controllers chased at a start) also goes out to a device, and whether the instrument itself
//! is heard ("internal"). The two are independent: a track can sound inside, outside, or both.
//!
//! The audio thread copies every event the instrument gets into the track's ring here, stamped
//! with when the block is heard ([`crate::MixEngine::out_ns`], output latency included), as it
//! is told. A sender off the audio thread (`soundcraft_playback::midi_out`) takes them out, puts
//! them in time order, gives them the track's port and channel and sends each when it is due, so
//! a device sounds with the instrument. The events carry no channel here.
//!
//! A silent track still plays its instrument (it keeps its state: held notes, controllers), and
//! its output is cleared before the inserts. Offline renders get the same table: a silent track
//! is silent in a bounce, and nothing is sent from one (they have no `out_ns`).
//!
//! Lock-free: the app claims and frees slots and sets flags; one ring per slot, written by the
//! audio thread and read by the sender. A full ring drops what does not fit and counts it.

use soundcraft_dsp::{Plugin, PluginInfo, Transport};
use soundcraft_model::TrackId;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Tracks the table holds.
pub const MIDI_OUT_TRACKS: usize = 16;
/// Events a track's ring holds between two visits of the sender.
pub const MIDI_OUT_EVENTS: usize = 2048;

const FREE: u64 = u64::MAX;

/// A track's slot: whether it sends, whether its instrument is silent, its events.
struct Slot {
    track: AtomicU64,
    send: AtomicBool,
    silent: AtomicBool,
    /// Written by the audio thread (next to write), read by the sender (next to read).
    head: AtomicUsize,
    tail: AtomicUsize,
    when: Box<[AtomicU64]>,
    bytes: Box<[AtomicU32]>,
    dropped: AtomicUsize,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot {
            track: AtomicU64::new(FREE),
            send: AtomicBool::new(false),
            silent: AtomicBool::new(false),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            when: (0..MIDI_OUT_EVENTS).map(|_| AtomicU64::new(0)).collect(),
            bytes: (0..MIDI_OUT_EVENTS).map(|_| AtomicU32::new(0)).collect(),
            dropped: AtomicUsize::new(0),
        }
    }
}

impl Slot {
    /// Audio thread: one event, heard at `ns`.
    fn push(&self, ns: u64, msg: [u8; 3]) {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) >= MIDI_OUT_EVENTS {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let i = head % MIDI_OUT_EVENTS;
        if let (Some(w), Some(b)) = (self.when.get(i), self.bytes.get(i)) {
            w.store(ns, Ordering::Relaxed);
            b.store(u32::from_le_bytes([msg[0], msg[1], msg[2], 0]), Ordering::Relaxed);
        }
        self.head.store(head.wrapping_add(1), Ordering::Release);
    }

    /// Sender: every event in the ring, oldest first.
    fn drain(&self, mut f: impl FnMut(u64, [u8; 3])) {
        let head = self.head.load(Ordering::Acquire);
        let mut tail = self.tail.load(Ordering::Relaxed);
        while tail != head {
            let i = tail % MIDI_OUT_EVENTS;
            if let (Some(w), Some(b)) = (self.when.get(i), self.bytes.get(i)) {
                let [a, b1, c, _] = b.load(Ordering::Relaxed).to_le_bytes();
                f(w.load(Ordering::Relaxed), [a, b1, c]);
            }
            tail = tail.wrapping_add(1);
        }
        self.tail.store(tail, Ordering::Release);
    }
}

/// What the app tells a track: (send to a device, its instrument heard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutFlags {
    pub send: bool,
    pub internal: bool,
}

pub struct MidiOut {
    slots: Vec<Slot>,
}

impl Default for MidiOut {
    fn default() -> MidiOut {
        MidiOut { slots: (0..MIDI_OUT_TRACKS).map(|_| Slot::default()).collect() }
    }
}

impl std::fmt::Debug for MidiOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MidiOut").finish_non_exhaustive()
    }
}

impl MidiOut {
    pub fn new() -> MidiOut {
        MidiOut::default()
    }

    fn slot(&self, track: TrackId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == track.0)
    }

    /// Track `track` sends and sounds as `flags` say; None (or both as by default: internal
    /// on, not sent) frees its slot. False when every slot is taken by other tracks.
    pub fn set(&self, track: TrackId, flags: Option<OutFlags>) -> bool {
        let flags = flags.filter(|f| f.send || !f.internal);
        let slot = match (self.slot(track), flags) {
            (Some(s), None) => {
                s.send.store(false, Ordering::Release);
                s.silent.store(false, Ordering::Release);
                s.track.store(FREE, Ordering::Release);
                return true;
            }
            (None, None) => return true,
            (Some(s), Some(_)) => s,
            (None, Some(_)) => match self.slots.iter().find(|s| s.track.load(Ordering::Acquire) == FREE) {
                Some(s) => {
                    // Flags first, then the claim: the audio thread never sees a stale flag.
                    s.send.store(false, Ordering::Release);
                    s.silent.store(false, Ordering::Release);
                    if s.track.compare_exchange(FREE, track.0, Ordering::AcqRel, Ordering::Acquire).is_err() {
                        return false;
                    }
                    s
                }
                None => return false,
            },
        };
        if let Some(f) = flags {
            slot.send.store(f.send, Ordering::Release);
            slot.silent.store(!f.internal, Ordering::Release);
        }
        true
    }

    /// Frees the slots of the tracks `keep` says no to.
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            if t != FREE && !keep(TrackId(t)) {
                s.send.store(false, Ordering::Release);
                s.silent.store(false, Ordering::Release);
                s.track.store(FREE, Ordering::Release);
            }
        }
    }

    pub fn flags(&self, track: TrackId) -> OutFlags {
        self.slot(track).map_or(OutFlags { send: false, internal: true }, |s| OutFlags {
            send: s.send.load(Ordering::Acquire),
            internal: !s.silent.load(Ordering::Acquire),
        })
    }

    /// Whether `track`'s instrument is kept silent.
    pub fn silent(&self, track: TrackId) -> bool {
        self.slot(track).is_some_and(|s| s.silent.load(Ordering::Acquire))
    }

    /// Sender: every track's events since the last call, (track, heard at ns, message).
    pub fn drain(&self, mut f: impl FnMut(TrackId, u64, [u8; 3])) {
        for s in &self.slots {
            let t = s.track.load(Ordering::Acquire);
            s.drain(|ns, m| {
                if t != FREE {
                    f(TrackId(t), ns, m);
                }
            });
        }
    }

    /// Puts an event in `track`'s ring if it sends, heard at `ns`: for a host that makes events
    /// of its own (the renderer fills the rings itself). One thread at a time.
    pub fn push(&self, track: TrackId, ns: u64, msg: [u8; 3]) {
        if let Some(s) = self.sending(track) {
            s.push(ns, msg);
        }
    }

    /// Events dropped (full rings) since the last call.
    pub fn take_dropped(&self) -> usize {
        self.slots.iter().map(|s| s.dropped.swap(0, Ordering::Relaxed)).sum()
    }

    /// Audio thread: `track`'s ring if it sends.
    fn sending(&self, track: TrackId) -> Option<&Slot> {
        self.slot(track).filter(|s| s.send.load(Ordering::Acquire))
    }
}

/// The block's sending: the ring, and when its first frame is heard (ns) and a frame's length.
#[derive(Clone, Copy)]
pub(crate) struct OutBlock<'a> {
    slot: &'a Slot,
    ns: f64,
    frame_ns: f64,
}

impl<'a> OutBlock<'a> {
    /// `track`'s sending in a block heard from `out_ns` on, if it sends.
    pub(crate) fn of(out: Option<&'a MidiOut>, track: TrackId, out_ns: Option<f64>, sample_rate: f32) -> Option<OutBlock<'a>> {
        let slot = out?.sending(track)?;
        Some(OutBlock { slot, ns: out_ns?, frame_ns: 1e9 / f64::from(sample_rate.max(1.0)) })
    }

    /// A message of the track's own (a device parameter, see `device_out`), `offset` frames in.
    pub(crate) fn push_msg(&self, offset: usize, msg: [u8; 3]) {
        self.push(offset, msg);
    }

    fn push(&self, offset: usize, msg: [u8; 3]) {
        let at = self.ns + offset as f64 * self.frame_ns;
        self.slot.push(if at.is_finite() && at > 0.0 { at as u64 } else { 0 }, msg);
    }
}

/// The instrument as the block's events reach it: each event goes on to it, and to the track's
/// ring when the track sends. On the stack, for one block.
pub(crate) struct Tap<'a> {
    pub(crate) inner: &'a mut dyn Plugin,
    pub(crate) out: Option<OutBlock<'a>>,
    /// The track's bend range (semitones): a canvas slide goes out as a pitch bend in it
    /// (tangents fork, see `slides`).
    pub(crate) range: f32,
    /// Note-ons still let through (tangents fork, see `watchdog`): the clip notes of a track
    /// being shed stop at the tap once it is used up. `u32::MAX`: all pass.
    pub(crate) budget: u32,
    /// Note-ons stopped so far.
    pub(crate) shed: u32,
    /// Where the notes are written down for the strip's contraptions (tangents fork, see `strikes`).
    pub(crate) strikes: Option<&'a mut super::strikes::Strikes>,
}

impl Tap<'_> {
    /// True when a note-on may pass; one that may not is counted.
    fn admit(&mut self) -> bool {
        match self.budget {
            u32::MAX => true,
            0 => {
                self.shed = self.shed.saturating_add(1);
                false
            }
            n => {
                self.budget = n - 1;
                true
            }
        }
    }

    /// From here on every note-on passes (the keys played live come after the clips' notes);
    /// the note-ons stopped until now are counted for `track` in the watchdog.
    pub(crate) fn lift(&mut self, watchdog: Option<&super::Watchdog>, track: soundcraft_model::TrackId) {
        self.budget = u32::MAX;
        let shed = std::mem::take(&mut self.shed);
        if let Some(w) = watchdog {
            w.shed(track, shed);
        }
    }
}

impl Plugin for Tap<'_> {
    fn info(&self) -> &'static PluginInfo {
        self.inner.info()
    }
    fn prepare(&mut self, sample_rate: f32, max_block: usize, channels: usize) {
        self.inner.prepare(sample_rate, max_block, channels);
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn set_param(&mut self, id: &str, value: f32) -> bool {
        self.inner.set_param(id, value)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.inner.param(id)
    }
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }
    fn set_transport(&mut self, transport: &Transport) {
        self.inner.set_transport(transport);
    }
    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        if !self.admit() {
            return;
        }
        if let Some(o) = &self.out {
            o.push(offset, [0x90, note & 0x7F, velocity.clamp(1, 127)]);
        }
        if let Some(s) = &mut self.strikes {
            s.hear(offset, note, velocity);
        }
        self.inner.note_on(offset, note, velocity);
    }
    fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, variant: u8) {
        if !self.admit() {
            return;
        }
        if let Some(o) = &self.out {
            o.push(offset, [0x90, note & 0x7F, velocity.clamp(1, 127)]);
        }
        if let Some(s) = &mut self.strikes {
            s.hear(offset, note, velocity);
        }
        self.inner.note_on_variant(offset, note, velocity, variant);
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        if let Some(o) = &self.out {
            o.push(offset, [0x80, note & 0x7F, 0]);
        }
        self.inner.note_off(offset, note);
    }
    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        if let Some(o) = &self.out {
            o.push(offset, [msg[0] & 0xF0, msg[1] & 0x7F, msg[2] & 0x7F]);
        }
        self.inner.midi(offset, msg);
    }
    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let bend = super::slides::bend_message(semitones, self.range);
        if let Some(o) = &self.out {
            o.push(offset, bend);
        }
        if !self.inner.slide(offset, semitones) {
            self.inner.midi(offset, bend);
        }
        true
    }
    fn all_notes_off(&mut self) {
        if let Some(o) = &self.out {
            o.push(0, [0xB0, 123, 0]);
        }
        self.inner.all_notes_off();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_flags_and_rings() {
        let out = MidiOut::new();
        let t = TrackId(7);
        assert_eq!(out.flags(t), OutFlags { send: false, internal: true });
        assert!(out.set(t, Some(OutFlags { send: true, internal: false })));
        assert!(out.silent(t));
        let b = OutBlock::of(Some(&out), t, Some(1000.0), 1000.0).unwrap();
        b.push(0, [0x90, 60, 100]);
        b.push(3, [0x80, 60, 0]);
        let mut got = Vec::new();
        out.drain(|tr, ns, m| got.push((tr, ns, m)));
        assert_eq!(got, vec![(t, 1000, [0x90, 60, 100]), (t, 1000 + 3_000_000, [0x80, 60, 0])]);
        out.drain(|_, _, _| panic!("drained already"));
        // Not sending: nothing goes in, the instrument is still silent.
        assert!(out.set(t, Some(OutFlags { send: false, internal: false })));
        assert!(OutBlock::of(Some(&out), t, Some(0.0), 1000.0).is_none() && out.silent(t));
        // As by default: the slot is free again.
        assert!(out.set(t, Some(OutFlags { send: false, internal: true })));
        assert!(!out.silent(t) && out.slot(t).is_none());
        // A full ring drops and counts.
        assert!(out.set(t, Some(OutFlags { send: true, internal: true })));
        let b = OutBlock::of(Some(&out), t, Some(0.0), 48_000.0).unwrap();
        for _ in 0..MIDI_OUT_EVENTS + 5 {
            b.push(0, [0x90, 1, 1]);
        }
        assert_eq!(out.take_dropped(), 5);
    }
}
