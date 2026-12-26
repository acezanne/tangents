//! The events lane's ear on what is played live: each message of a connected device (on the
//! device's thread) and each note of the computer keyboard comes in here (see `live_keys::Ear`);
//! the app's upkeep tick drains it (see `Tangents::events_tick`). Auditions on the app's own
//! port are not kept, and what the tracks hear does not change.
//!
//! The log is bounded and preallocated: at most [`LOG_CAP`] messages wait (the oldest give way),
//! and nothing is allocated on the device's thread. A category switched off is not kept at all.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

/// Most messages waiting for the tick.
pub const LOG_CAP: usize = 1024;

/// A message heard: the port it came on, its bytes (channel messages, at most three), when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw {
    pub port: u8,
    pub bytes: [u8; 3],
    pub when: Instant,
}

impl Raw {
    pub fn kind(&self) -> u8 {
        self.bytes[0] & 0xF0
    }

    pub fn channel(&self) -> u8 {
        self.bytes[0] & 0x0F
    }
}

/// Whether a message is a note (on, off) or the sustain pedal: the notes category.
pub fn is_note(kind: u8, d1: u8) -> bool {
    matches!(kind, 0x80 | 0x90) || (kind == 0xB0 && d1 == 64)
}

/// Whether a message is controller data: control change (not the pedal), pitch bend,
/// aftertouch.
pub fn is_controller(kind: u8, d1: u8) -> bool {
    matches!(kind, 0xA0 | 0xD0 | 0xE0) || (kind == 0xB0 && d1 != 64)
}

pub struct InLog {
    q: Mutex<VecDeque<Raw>>,
    /// Something waits (the tick need not lock otherwise).
    fresh: AtomicBool,
    /// The categories kept: notes, controller data.
    notes: AtomicBool,
    controllers: AtomicBool,
    /// Messages that gave way to newer ones (the tick was late).
    lost: AtomicU32,
}

impl Default for InLog {
    fn default() -> Self {
        InLog {
            q: Mutex::new(VecDeque::with_capacity(LOG_CAP)),
            fresh: AtomicBool::new(false),
            notes: AtomicBool::new(true),
            controllers: AtomicBool::new(true),
            lost: AtomicU32::new(0),
        }
    }
}

impl InLog {
    /// The categories kept.
    pub fn set_kept(&self, notes: bool, controllers: bool) {
        self.notes.store(notes, Ordering::Relaxed);
        self.controllers.store(controllers, Ordering::Relaxed);
    }

    /// A device's message (on its thread).
    pub fn hear(&self, port: u8, bytes: &[u8]) {
        self.hear_at(port, bytes, Instant::now());
    }

    pub fn hear_at(&self, port: u8, bytes: &[u8], when: Instant) {
        let Some(&status) = bytes.first().filter(|s| (0x80..0xF0).contains(*s)) else { return };
        let (kind, d1) = (status & 0xF0, bytes.get(1).copied().unwrap_or(0) & 0x7F);
        let keep = (is_note(kind, d1) && self.notes.load(Ordering::Relaxed)) || (is_controller(kind, d1) && self.controllers.load(Ordering::Relaxed));
        if !keep {
            return;
        }
        let d2 = bytes.get(2).copied().unwrap_or(0) & 0x7F;
        let raw = Raw { port, bytes: [status, d1, d2], when };
        let mut q = self.q.lock().unwrap_or_else(PoisonError::into_inner);
        if q.len() >= LOG_CAP {
            q.pop_front();
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
        q.push_back(raw);
        self.fresh.store(true, Ordering::Release);
    }

    /// What waits, into `out` (nothing locked while nothing came).
    pub fn drain(&self, out: &mut Vec<Raw>) {
        if !self.fresh.swap(false, Ordering::Acquire) {
            return;
        }
        let mut q = self.q.lock().unwrap_or_else(PoisonError::into_inner);
        out.extend(q.drain(..));
    }

    /// Messages that gave way so far.
    #[cfg(test)]
    pub fn lost(&self) -> u32 {
        self.lost.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_what_is_on_holds_its_cap_and_allocates_nothing_more() {
        let log = InLog::default();
        let cap = log.q.lock().unwrap().capacity();
        for i in 0..(LOG_CAP as u32 + 10) {
            log.hear(1, &[0x90, (i % 128) as u8, 100]);
        }
        assert_eq!(log.lost(), 10);
        assert_eq!(log.q.lock().unwrap().capacity(), cap, "no allocation past the first");
        let mut out = Vec::new();
        log.drain(&mut out);
        assert_eq!(out.len(), LOG_CAP);
        out.clear();
        log.drain(&mut out);
        assert!(out.is_empty());
        log.set_kept(false, true);
        log.hear(1, &[0x90, 60, 100]);
        log.hear(1, &[0xB0, 64, 127]);
        log.hear(1, &[0xB0, 74, 3]);
        log.hear(1, &[0xF8]);
        log.drain(&mut out);
        assert_eq!(out.iter().map(|r| r.bytes).collect::<Vec<_>>(), vec![[0xB0, 74, 3]], "notes off: only the controller");
    }
}
