//! tg-chop's sample slots: one-shot samples a host decodes and hands to every tg-chop in the
//! process, by number (a slot's `left_sample` / `right_sample` parameter names one).
//!
//! The same scheme as the Drum Sampler's custom kits (`drum_sampler/custom.rs`): [`publish`]
//! runs off the audio thread; the table is kept twice, each copy behind its own read-write lock,
//! and a publish rewrites one copy at a time, so the audio thread's [`lookup`] never waits.
//! Samples replaced or withdrawn are kept here until nothing else holds them, and freed only
//! from [`publish`], never on the audio thread.

use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};

/// A decoded sample: its rate and its channels (one or two; a mono one plays on both sides).
#[derive(Debug, Default)]
pub struct ChopSample {
    pub rate: f32,
    pub channels: Vec<Vec<f32>>,
}

impl ChopSample {
    /// A sample from `channels` (at least one, equally long; the first two are kept) at `rate`.
    /// None when there is nothing to play.
    pub fn new(rate: f32, mut channels: Vec<Vec<f32>>) -> Option<ChopSample> {
        channels.truncate(2);
        let len = channels.iter().map(Vec::len).min()?;
        if len == 0 || !rate.is_finite() || rate <= 0.0 {
            return None;
        }
        for c in &mut channels {
            c.truncate(len);
            for x in c.iter_mut() {
                if !x.is_finite() {
                    *x = 0.0;
                }
            }
        }
        Some(ChopSample { rate, channels })
    }

    /// Frames.
    pub fn len(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Channel `c`'s frame `i` (a mono sample's one channel for both), 0 past the end.
    #[inline]
    pub(crate) fn at(&self, c: usize, i: usize) -> f32 {
        let ch = self.channels.get(c.min(self.channels.len().saturating_sub(1)));
        ch.and_then(|x| x.get(i)).copied().unwrap_or(0.0)
    }
}

type Table = Vec<(u32, Arc<ChopSample>)>;

struct Registry {
    samples: Table,
    retired: Vec<Arc<ChopSample>>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { samples: Vec::new(), retired: Vec::new() });
static COPIES: [RwLock<Table>; 2] = [RwLock::new(Vec::new()), RwLock::new(Vec::new())];

/// Makes `sample` number `number` (none: withdraws it). Not for the audio thread.
pub fn publish(number: u32, sample: Option<Arc<ChopSample>>) {
    let mut r = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = r.samples.iter().position(|(n, _)| *n == number) {
        let (_, old) = r.samples.swap_remove(i);
        r.retired.push(old);
    }
    if let Some(s) = sample {
        r.samples.push((number, s));
    }
    for copy in &COPIES {
        let fresh = r.samples.clone();
        let old = std::mem::replace(&mut *copy.write().unwrap_or_else(PoisonError::into_inner), fresh);
        drop(old);
    }
    r.retired.retain(|k| Arc::strong_count(k) > 1);
}

/// Whether sample `number` is published.
pub fn is_published(number: u32) -> bool {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner).samples.iter().any(|(n, _)| *n == number)
}

/// Sample `number` as published now (`Some(None)`: none is), `None` should neither copy be
/// readable at once. Never blocks or allocates.
pub(crate) fn lookup(number: u32) -> Option<Option<Arc<ChopSample>>> {
    for copy in &COPIES {
        let t = match copy.try_read() {
            Ok(t) => t,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => continue,
        };
        return Some(t.iter().find(|(n, _)| *n == number).map(|(_, k)| Arc::clone(k)));
    }
    None
}
