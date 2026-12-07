//! The latest samples of the main output, for displays (tangents fork: the spectrum behind the
//! UI). Upstream has peak meters only.
//!
//! A fixed ring of atomics the audio thread writes after each rendered block (the main mix
//! folded to mono, at the session rate) and any thread reads at its own pace: no locks, no
//! allocation on the audio thread. A reader may catch the ring mid-write and see a few samples
//! of the block before; for a display that does not matter.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Samples the ring keeps (enough for an 8192-point spectrum).
pub const SCOPE_LEN: usize = 8192;

pub struct Scope {
    ring: Box<[AtomicU32]>,
    /// Samples written since the start (the next one goes to `written % SCOPE_LEN`).
    written: AtomicU64,
}

impl Default for Scope {
    fn default() -> Self {
        Scope { ring: (0..SCOPE_LEN).map(|_| AtomicU32::new(0)).collect(), written: AtomicU64::new(0) }
    }
}

impl Scope {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends the mono fold of `n` frames of `channels` (the first two are averaged).
    pub fn write(&self, channels: &[Vec<f32>], n: usize) {
        let at = self.written.load(Ordering::Relaxed);
        let (l, r) = (channels.first(), channels.get(1));
        for i in 0..n {
            let a = l.and_then(|c| c.get(i)).copied().unwrap_or(0.0);
            let v = r.and_then(|c| c.get(i)).map_or(a, |b| 0.5 * (a + b));
            let v = if v.is_finite() { v } else { 0.0 };
            let k = ((at + i as u64) % SCOPE_LEN as u64) as usize;
            if let Some(slot) = self.ring.get(k) {
                slot.store(v.to_bits(), Ordering::Relaxed);
            }
        }
        self.written.store(at + n as u64, Ordering::Release);
    }

    /// Copies the latest `out.len()` samples (at most [`SCOPE_LEN`]), oldest first, into `out`.
    /// Returns how many samples had been written in all: when that has not changed since the last
    /// read, nothing new has sounded.
    pub fn read(&self, out: &mut [f32]) -> u64 {
        let written = self.written.load(Ordering::Acquire);
        let n = out.len().min(SCOPE_LEN);
        for (i, o) in out.iter_mut().take(n).enumerate() {
            let back = (n - i) as u64;
            *o = if back > written {
                0.0
            } else {
                let k = ((written - back) % SCOPE_LEN as u64) as usize;
                self.ring.get(k).map_or(0.0, |s| f32::from_bits(s.load(Ordering::Relaxed)))
            };
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::{SCOPE_LEN, Scope};

    #[test]
    fn the_latest_samples_come_back_in_order_folded_to_mono() {
        let s = Scope::new();
        let mut out = [9.0f32; 4];
        assert_eq!(s.read(&mut out), 0);
        assert_eq!(out, [0.0; 4], "nothing yet: silence");
        s.write(&[vec![1.0, 2.0, 3.0], vec![3.0, 4.0, 5.0]], 3);
        assert_eq!(s.read(&mut out), 3);
        assert_eq!(out, [0.0, 2.0, 3.0, 4.0]);
        // Round the ring: the newest stay.
        let block: Vec<f32> = (0..SCOPE_LEN + 10).map(|i| i as f32).collect();
        s.write(&[block], SCOPE_LEN + 10);
        let mut last = [0.0f32; 2];
        s.read(&mut last);
        assert_eq!(last, [(SCOPE_LEN + 8) as f32, (SCOPE_LEN + 9) as f32]);
    }
}
