//! tg-piano's sample bank: the zones a host decodes once (off the audio thread) and hands to
//! every tg-piano in the process ([`publish`]).
//!
//! The same scheme as tg-chop's samples (`chop/samples.rs`): the bank is kept twice, each copy
//! behind its own read-write lock, and a publish rewrites one copy at a time, so the audio
//! thread's [`lookup`] never waits. A bank replaced or withdrawn is kept here until nothing else
//! holds it, and freed only from [`publish`], never on the audio thread.

use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};

/// No zone (in [`PianoBank`]'s key map).
const NONE: u16 = u16::MAX;

/// One sample: the keys it covers, the key it was recorded at, its layer and its audio (mono).
#[derive(Debug, Default, Clone)]
pub struct Zone {
    /// The hard (loud) layer; else the soft one.
    pub hard: bool,
    pub lo: u8,
    pub hi: u8,
    /// The key it sounds at when played at its own rate.
    pub key: u8,
    /// Its sample rate, Hz.
    pub rate: f32,
    pub data: Vec<f32>,
    /// A loop that plays on while the note sounds (start, end: frames; the end is where it
    /// jumps back), the high-resolution bank's bass. None: it plays once and ends.
    pub sustain_loop: Option<(usize, usize)>,
}

/// The whole bank: its zones in two layers, the velocity where the hard layer takes over and
/// the bank's gain.
#[derive(Debug)]
pub struct PianoBank {
    zones: Vec<Zone>,
    /// The velocity (0..127) the hard layer takes over at (the layers are crossfaded around it).
    pub split: f32,
    /// Linear gain of the whole bank.
    pub gain: f32,
    /// Per layer (soft, hard), per key: the zone that plays it.
    map: [[u16; 128]; 2],
}

impl PianoBank {
    /// A bank of `zones` (zones without audio or with a bad rate are left out; non-finite
    /// samples become 0). None when no zone is left.
    pub fn new(zones: Vec<Zone>, split: u8, gain_db: f32) -> Option<PianoBank> {
        let mut zones: Vec<Zone> = zones.into_iter().filter(|z| !z.data.is_empty() && z.rate.is_finite() && z.rate > 0.0).collect();
        if zones.is_empty() || zones.len() >= usize::from(NONE) {
            return None;
        }
        for z in &mut zones {
            for x in &mut z.data {
                if !x.is_finite() {
                    *x = 0.0;
                }
            }
            if z.lo > z.hi {
                std::mem::swap(&mut z.lo, &mut z.hi);
            }
            // A loop must lie in the audio and be long enough to play (else none).
            z.sustain_loop = z.sustain_loop.filter(|&(a, b)| a + 2 <= b && b + 2 < z.data.len());
        }
        let mut map = [[NONE; 128]; 2];
        for (layer, keys) in map.iter_mut().enumerate() {
            let hard = layer == 1;
            let any_own = zones.iter().any(|z| z.hard == hard);
            for (note, slot) in keys.iter_mut().enumerate() {
                let n = note as i32;
                // Its own layer's zone covering the key, else its nearest (by range); the other
                // layer when its own has none at all.
                let pick = zones
                    .iter()
                    .enumerate()
                    .filter(|(_, z)| z.hard == hard || !any_own)
                    .min_by_key(|(_, z)| {
                        let below = i32::from(z.lo) - n;
                        let above = n - i32::from(z.hi);
                        (below.max(above).max(0), (i32::from(z.key) - n).abs())
                    })
                    .map(|(i, _)| i);
                if let Some(i) = pick {
                    *slot = u16::try_from(i).unwrap_or(NONE);
                }
            }
        }
        let gain = crate::db_to_gain(if gain_db.is_finite() { gain_db.clamp(-48.0, 24.0) } else { 0.0 });
        Some(PianoBank { zones, split: f32::from(split.min(127)), gain, map })
    }

    /// The zone that plays `note` in the hard layer or the soft one, and its index.
    pub fn zone_for(&self, note: u8, hard: bool) -> Option<(usize, &Zone)> {
        let i = *self.map.get(usize::from(hard))?.get(usize::from(note.min(127)))?;
        let i = usize::from(i);
        self.zones.get(i).map(|z| (i, z))
    }

    /// Zone `i`.
    pub fn zone(&self, i: usize) -> Option<&Zone> {
        self.zones.get(i)
    }

    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }
}

struct Registry {
    bank: Option<Arc<PianoBank>>,
    retired: Vec<Arc<PianoBank>>,
}

/// The banks there are: the standard one, and the high-resolution one (played when a piano's
/// `hd` is on and it is published).
pub const STANDARD: usize = 0;
pub const HD: usize = 1;

static REGISTRY: [Mutex<Registry>; 2] =
    [Mutex::new(Registry { bank: None, retired: Vec::new() }), Mutex::new(Registry { bank: None, retired: Vec::new() })];
static COPIES: [[RwLock<Option<Arc<PianoBank>>>; 2]; 2] = [[RwLock::new(None), RwLock::new(None)], [RwLock::new(None), RwLock::new(None)]];

/// Makes `bank` the bank every tg-piano plays (none: withdraws it, they fall silent). Not for
/// the audio thread.
pub fn publish(bank: Option<Arc<PianoBank>>) {
    publish_set(STANDARD, bank);
}

/// [`publish`] for set `set` ([`STANDARD`] or [`HD`]).
pub fn publish_set(set: usize, bank: Option<Arc<PianoBank>>) {
    let (Some(reg), Some(copies)) = (REGISTRY.get(set), COPIES.get(set)) else { return };
    let mut r = reg.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(old) = std::mem::replace(&mut r.bank, bank) {
        r.retired.push(old);
    }
    for copy in copies {
        let fresh = r.bank.clone();
        let old = std::mem::replace(&mut *copy.write().unwrap_or_else(PoisonError::into_inner), fresh);
        drop(old);
    }
    r.retired.retain(|k| Arc::strong_count(k) > 1);
}

/// Whether a bank is published.
pub fn is_published() -> bool {
    is_set_published(STANDARD)
}

/// Whether set `set`'s bank is published.
pub fn is_set_published(set: usize) -> bool {
    REGISTRY.get(set).is_some_and(|r| r.lock().unwrap_or_else(PoisonError::into_inner).bank.is_some())
}

/// Set `set`'s bank as published now (`Some(None)`: none is), `None` should neither copy be
/// readable at once. Never blocks or allocates.
pub(crate) fn lookup_set(set: usize) -> Option<Option<Arc<PianoBank>>> {
    for copy in COPIES.get(set)? {
        let t = match copy.try_read() {
            Ok(t) => t,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => continue,
        };
        return Some(t.clone());
    }
    None
}
