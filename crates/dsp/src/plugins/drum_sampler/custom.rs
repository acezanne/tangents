//! Custom kits: sample sets a host builds from the user's own files and hands to every Drum
//! Sampler in the process, by number.
//!
//! A [`CustomKit`] holds, for each of the fourteen pads, its variations (decoded mono hits, any
//! number, possibly none). A Drum Sampler whose `kit` is "custom" plays the kit published under
//! its `custom` parameter's number; a note plays the variation it names (wrapping, as Strudel's
//! `bd:n` does), the first when it names none.
//!
//! **Threads.** [`publish`] runs off the audio thread (it decodes nothing; the host decodes
//! first). The audio thread reads the table without ever waiting and without ever missing: the
//! table is kept twice, each copy behind its own read-write lock, and a publish rewrites one copy
//! at a time (publishers take turns), so at any moment at least one copy can be read at once
//! ([`lookup`] tries the first, then the second; readers never keep each other out). Between the
//! two rewrites a reader may still get the previous kit; the registry's generation moves only
//! after both, so a sampler that got the previous kit looks again at its next hit. A sampler
//! keeps the kit it resolved last (an `Arc`), so a hit never depends on the lookup's timing.
//! Kits are shared by `Arc`; the registry keeps every kit it has handed out until no sampler or
//! voice holds it any more, and drops it only then, from [`publish`], so the audio thread never
//! frees a kit's memory.

use super::kits::{Hit, PAD_COUNT};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};

/// One custom kit: each pad's variations, in order (the first is the default).
#[derive(Debug, Default)]
pub struct CustomKit {
    pads: [Vec<Hit>; PAD_COUNT],
}

impl CustomKit {
    /// A kit from each pad's variations, each `(rate, mono frames)`. Pads past the fourteenth
    /// are ignored; missing ones are empty (silent).
    pub fn new(pads: Vec<Vec<(f32, Vec<f32>)>>) -> CustomKit {
        let mut out = CustomKit::default();
        for (slot, vars) in out.pads.iter_mut().zip(pads) {
            *slot = vars.into_iter().filter(|(rate, data)| rate.is_finite() && *rate > 0.0 && !data.is_empty()).map(|(rate, data)| Hit { rate, data }).collect();
        }
        out
    }

    /// How many variations pad `pad` has.
    pub fn variations(&self, pad: usize) -> usize {
        self.pads.get(pad).map_or(0, Vec::len)
    }

    /// The hit variation `var` of `pad` plays: `var` modulo the pad's count.
    pub(crate) fn hit(&self, pad: usize, var: usize) -> Option<&Hit> {
        let vars = self.pads.get(pad)?;
        if vars.is_empty() { None } else { vars.get(var % vars.len()) }
    }

    /// Every hit, with its pad.
    pub(crate) fn hits(&self) -> impl Iterator<Item = (usize, &Hit)> {
        self.pads.iter().enumerate().flat_map(|(p, v)| v.iter().map(move |h| (p, h)))
    }
}

type Table = Vec<(u32, Arc<CustomKit>)>;

/// The publishers' side: the kits as published, and those replaced or withdrawn, kept until
/// nothing else holds them.
struct Registry {
    kits: Table,
    retired: Vec<Arc<CustomKit>>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { kits: Vec::new(), retired: Vec::new() });
/// The readers' side: the same table, twice (see the module text).
static COPIES: [RwLock<Table>; 2] = [RwLock::new(Vec::new()), RwLock::new(Vec::new())];
/// Bumped by every [`publish`], after both copies: a sampler looks its kit up again when it
/// changes.
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Makes `kit` the custom kit number `number` (none: withdraws it; samplers playing it fall
/// silent from their next hit). Not for the audio thread.
pub fn publish(number: u32, kit: Option<Arc<CustomKit>>) {
    // Holding the registry makes publishers take turns: only one copy is ever being rewritten.
    let mut r = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = r.kits.iter().position(|(n, _)| *n == number) {
        let (_, old) = r.kits.swap_remove(i);
        r.retired.push(old);
    }
    if let Some(k) = kit {
        r.kits.push((number, k));
    }
    for copy in &COPIES {
        let fresh = r.kits.clone();
        let old = std::mem::replace(&mut *copy.write().unwrap_or_else(PoisonError::into_inner), fresh);
        // The old table's memory goes here, off the audio thread (its kits are still held).
        drop(old);
    }
    GENERATION.fetch_add(1, Ordering::AcqRel);
    // Free what no sampler, voice or copy holds any more (here, never on the audio thread).
    r.retired.retain(|k| Arc::strong_count(k) > 1);
}

/// Whether custom kit `number` is published.
pub fn is_published(number: u32) -> bool {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner).kits.iter().any(|(n, _)| *n == number)
}

pub(crate) fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Kit `number` as published now (`Some(None)`: none is), or `None` should neither copy be
/// readable at once (not while publishers take turns; kept for safety). Never blocks or
/// allocates.
pub(crate) fn lookup(number: u32) -> Option<Option<Arc<CustomKit>>> {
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
