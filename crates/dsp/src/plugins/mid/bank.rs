//! tg-mid's bank: a SoundFont 2 file read once (off the audio thread) with rustysynth's
//! parser, its General MIDI sounds flattened into plain [`Region`]s (the preset's generators
//! added to the instrument's, as the SoundFont 2 format sums them), and handed to every tg-mid
//! in the process ([`publish`]). One copy of the samples, however many tg-mids play.
//!
//! The same publishing scheme as tg-piano's bank (`piano/bank.rs`): two copies of the handle,
//! each behind its own read-write lock, rewritten one at a time, so the audio thread's
//! [`lookup`] never waits; a bank replaced is kept until nothing else holds it and freed only
//! in [`publish`], never on the audio thread.

use super::names::{KIT_PROGRAMS, KITS, PROGRAMS, SOUND_COUNT};
use rustysynth::{InstrumentRegion, LoopMode, PresetRegion, SoundFont};
use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};

/// How a region's sample loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looping {
    /// Plays once, to its end.
    No,
    /// Loops for as long as it sounds.
    Always,
    /// Loops while the key is held, then plays on to its end.
    UntilRelease,
}

/// A DAHDSR envelope, in seconds (`sustain`: the level held, 0 … 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dahdsr {
    pub delay: f32,
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Key scaling of hold and decay (timecents per key away from 60).
    pub key_hold: f32,
    pub key_decay: f32,
}

impl Dahdsr {
    /// Hold and decay at `key`, as the key scaling stretches or shortens them.
    pub fn at_key(&self, key: u8) -> (f32, f32) {
        let k = |cents: f32| 2f32.powf(cents * (60.0 - f32::from(key)) / 1200.0);
        (self.hold * k(self.key_hold), self.decay * k(self.key_decay))
    }
}

/// One sample as one sound plays it over a span of keys and velocities, everything resolved.
#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub keys: (u8, u8),
    pub vels: (u8, u8),
    /// Where its sample sits in the bank's sample data: its start, its end (exclusive), its
    /// loop (start inclusive, end exclusive).
    pub start: u32,
    pub end: u32,
    pub loop_start: u32,
    pub loop_end: u32,
    pub looping: Looping,
    /// The sample's own rate (Hz), the key it sounds at unshifted, its tuning (semitones) and
    /// how far a key moves it (1: a semitone a key; 0: every key the same).
    pub rate: f32,
    pub root: f32,
    pub tune: f32,
    pub scale: f32,
    /// Its level before velocity (attenuation, the filter's resonance compensation).
    pub gain: f32,
    /// Its place in the stereo field, -50 … 50 (SoundFont units: tenths of half the field).
    pub pan: f32,
    /// Its own low-pass: the cutoff (Hz) and the Q (linear).
    pub cutoff: f32,
    pub q: f32,
    pub vol: Dahdsr,
    pub modenv: Dahdsr,
    /// The modulation envelope's reach: pitch (semitones), cutoff (cents).
    pub modenv_pitch: f32,
    pub modenv_cutoff: f32,
    /// The modulation LFO: delay (s), rate (Hz), its reach on pitch (semitones), cutoff (cents)
    /// and level (dB).
    pub modlfo: (f32, f32),
    pub modlfo_pitch: f32,
    pub modlfo_cutoff: f32,
    pub modlfo_volume: f32,
    /// The vibrato LFO: delay (s), rate (Hz), reach on pitch (semitones).
    pub viblfo: (f32, f32),
    pub viblfo_pitch: f32,
    /// Sounds of one exclusive class cut each other (0: none), as an open and a closed hi-hat.
    pub exclusive: u16,
}

impl Region {
    pub fn covers(&self, key: u8, vel: u8) -> bool {
        (self.keys.0..=self.keys.1).contains(&key) && (self.vels.0..=self.vels.1).contains(&vel)
    }
}

/// The bank: its samples (16 bit, as stored) and every sound's regions.
pub struct GmBank {
    font: SoundFont,
    regions: Vec<Region>,
    /// Per sound (see `names`): its regions' span in `regions`.
    slots: Vec<(u32, u32)>,
}

#[cfg(test)]
impl GmBank {
    /// The bank with every region changed by `f` (a broken bank, for the tests).
    pub(super) fn bent(mut self, f: impl Fn(&mut Region)) -> GmBank {
        self.regions.iter_mut().for_each(f);
        self
    }
}

impl std::fmt::Debug for GmBank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GmBank").field("regions", &self.regions.len()).field("bytes", &self.bytes()).finish()
    }
}

fn intersect(a: (i32, i32), b: (i32, i32)) -> Option<(u8, u8)> {
    let lo = a.0.max(b.0).clamp(0, 127);
    let hi = a.1.min(b.1).clamp(0, 127);
    (lo <= hi).then(|| (u8::try_from(lo).unwrap_or(0), u8::try_from(hi).unwrap_or(127)))
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A finite value, else `or`.
fn sane(v: f32, or: f32) -> f32 {
    if v.is_finite() { v } else { or }
}

/// A time (s), finite and in 0 … 100.
fn secs(v: f32) -> f32 {
    sane(v, 0.0).clamp(0.0, 100.0)
}

/// The region one preset zone and one of its instrument's zones make, or none (no keys or
/// velocities in common, or a sample that is not in the data).
fn region(font: &SoundFont, p: &PresetRegion, i: &InstrumentRegion) -> Option<Region> {
    let keys = intersect((p.get_key_range_start(), p.get_key_range_end()), (i.get_key_range_start(), i.get_key_range_end()))?;
    let vels = intersect((p.get_velocity_range_start(), p.get_velocity_range_end()), (i.get_velocity_range_start(), i.get_velocity_range_end()))?;
    let len = i64::try_from(font.get_wave_data().len()).ok()?;
    let (start, end) = (i64::from(i.get_sample_start()), i64::from(i.get_sample_end()));
    if start < 0 || end <= start || end >= len {
        return None;
    }
    let header = font.get_sample_headers().get(i.get_sample_id())?;
    let rate = header.get_sample_rate() as f32;
    if !(rate.is_finite() && rate >= 100.0) {
        return None;
    }
    let (ls, le) = (i64::from(i.get_sample_start_loop()), i64::from(i.get_sample_end_loop()));
    let loop_ok = ls >= start && le <= end && ls + 1 < le;
    let looping = match i.get_sample_modes() {
        LoopMode::Continuous if loop_ok => Looping::Always,
        LoopMode::LoopUntilNoteOff if loop_ok => Looping::UntilRelease,
        _ => Looping::No,
    };
    let u = |v: i64| u32::try_from(v).unwrap_or(0);
    let attenuation = i.get_initial_attenuation() + p.get_initial_attenuation();
    let q_db = (i.get_initial_filter_q() + p.get_initial_filter_q()).clamp(0.0, 96.0);
    // The filter's resonance as a linear peak, its Q a little under it (as rustysynth sets it,
    // so the peak sits where the SoundFont asks).
    let res = db_to_gain(q_db);
    let q = (res - (1.0 - std::f32::consts::FRAC_1_SQRT_2) / (1.0 + 6.0 * (res - 1.0))).max(0.5);
    let vol = Dahdsr {
        delay: secs(i.get_delay_volume_envelope() * p.get_delay_volume_envelope()),
        attack: secs(i.get_attack_volume_envelope() * p.get_attack_volume_envelope()),
        hold: secs(i.get_hold_volume_envelope() * p.get_hold_volume_envelope()),
        decay: secs(i.get_decay_volume_envelope() * p.get_decay_volume_envelope()),
        sustain: db_to_gain(-sane(i.get_sustain_volume_envelope() + p.get_sustain_volume_envelope(), 0.0).clamp(0.0, 144.0)),
        release: secs(i.get_release_volume_envelope() * p.get_release_volume_envelope()),
        key_hold: (i.get_key_number_to_volume_envelope_hold() + p.get_key_number_to_volume_envelope_hold()) as f32,
        key_decay: (i.get_key_number_to_volume_envelope_decay() + p.get_key_number_to_volume_envelope_decay()) as f32,
    };
    let modenv = Dahdsr {
        delay: secs(i.get_delay_modulation_envelope() * p.get_delay_modulation_envelope()),
        attack: secs(i.get_attack_modulation_envelope() * p.get_attack_modulation_envelope()),
        hold: secs(i.get_hold_modulation_envelope() * p.get_hold_modulation_envelope()),
        decay: secs(i.get_decay_modulation_envelope() * p.get_decay_modulation_envelope()),
        sustain: (1.0 - sane(i.get_sustain_modulation_envelope() + p.get_sustain_modulation_envelope(), 0.0) / 100.0).clamp(0.0, 1.0),
        release: secs(i.get_release_modulation_envelope() * p.get_release_modulation_envelope()),
        key_hold: (i.get_key_number_to_modulation_envelope_hold() + p.get_key_number_to_modulation_envelope_hold()) as f32,
        key_decay: (i.get_key_number_to_modulation_envelope_decay() + p.get_key_number_to_modulation_envelope_decay()) as f32,
    };
    let cents = |a: i32, b: i32| (a + b) as f32;
    Some(Region {
        keys,
        vels,
        start: u(start),
        end: u(end),
        loop_start: u(ls.max(start)),
        loop_end: u(le.min(end)),
        looping,
        rate,
        root: i.get_root_key().clamp(0, 127) as f32,
        tune: (i.get_coarse_tune() + p.get_coarse_tune()) as f32 + (i.get_fine_tune() + p.get_fine_tune()) as f32 / 100.0,
        scale: (i.get_scale_tuning() + p.get_scale_tuning()) as f32 / 100.0,
        gain: db_to_gain((-0.4 * sane(attenuation, 0.0).clamp(0.0, 144.0) - 0.5 * q_db).min(0.0)),
        pan: sane(i.get_pan() + p.get_pan(), 0.0).clamp(-50.0, 50.0),
        cutoff: sane(i.get_initial_filter_cutoff_frequency() * p.get_initial_filter_cutoff_frequency(), 20_000.0).clamp(20.0, 100_000.0),
        q,
        vol,
        modenv,
        modenv_pitch: cents(i.get_modulation_envelope_to_pitch(), p.get_modulation_envelope_to_pitch()) / 100.0,
        modenv_cutoff: cents(i.get_modulation_envelope_to_filter_cutoff_frequency(), p.get_modulation_envelope_to_filter_cutoff_frequency()),
        modlfo: (
            secs(i.get_delay_modulation_lfo() * p.get_delay_modulation_lfo()),
            sane(i.get_frequency_modulation_lfo() * p.get_frequency_modulation_lfo(), 0.0),
        ),
        modlfo_pitch: cents(i.get_modulation_lfo_to_pitch(), p.get_modulation_lfo_to_pitch()) / 100.0,
        modlfo_cutoff: cents(i.get_modulation_lfo_to_filter_cutoff_frequency(), p.get_modulation_lfo_to_filter_cutoff_frequency()),
        modlfo_volume: sane(i.get_modulation_lfo_to_volume() + p.get_modulation_lfo_to_volume(), 0.0),
        viblfo: (
            secs(i.get_delay_vibrato_lfo() * p.get_delay_vibrato_lfo()),
            sane(i.get_frequency_vibrato_lfo() * p.get_frequency_vibrato_lfo(), 0.0),
        ),
        viblfo_pitch: cents(i.get_vibrato_lfo_to_pitch(), p.get_vibrato_lfo_to_pitch()) / 100.0,
        exclusive: u16::try_from(i.get_exclusive_class().clamp(0, i32::from(u16::MAX))).unwrap_or(0),
    })
}

impl GmBank {
    /// The bank in a parsed SoundFont: every General MIDI program of bank 0 and the kits of
    /// bank 128 (a kit it lacks: its first kit). None when it has no sound at all.
    pub fn new(font: SoundFont) -> Option<GmBank> {
        let find = |bank: i32, program: i32| font.get_presets().iter().find(|p| p.get_bank_number() == bank && p.get_patch_number() == program);
        let mut regions = Vec::new();
        let mut slots = Vec::with_capacity(SOUND_COUNT);
        for s in 0..SOUND_COUNT {
            let preset = if s < PROGRAMS {
                find(0, i32::try_from(s).unwrap_or(0))
            } else {
                let k = KIT_PROGRAMS.get(s - PROGRAMS).copied().unwrap_or(0);
                find(128, i32::from(k)).or_else(|| find(128, 0))
            };
            let from = regions.len();
            if let Some(p) = preset {
                for pr in p.get_regions() {
                    let Some(inst) = font.get_instruments().get(pr.get_instrument_id()) else { continue };
                    regions.extend(inst.get_regions().iter().filter_map(|ir| region(&font, pr, ir)));
                }
            }
            let at = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            slots.push((at(from), at(regions.len() - from)));
        }
        if regions.is_empty() {
            return None;
        }
        Some(GmBank { font, regions, slots })
    }

    /// A bank from a SoundFont file's bytes. A file that is not one, or one so broken that the
    /// parser gives up (even by panicking), is an error, never a crash.
    pub fn read(bytes: &[u8]) -> Result<GmBank, String> {
        let parsed = std::panic::catch_unwind(|| SoundFont::new(&mut &bytes[..])).map_err(|_| "the soundfont could not be read".to_string())?;
        let font = parsed.map_err(|e| format!("not a soundfont: {e}"))?;
        GmBank::new(font).ok_or_else(|| "the soundfont has no general midi sounds".into())
    }

    /// The samples, 16 bit.
    pub fn data(&self) -> &[i16] {
        self.font.get_wave_data()
    }

    /// Sound `sound`'s regions (none past the list).
    pub fn regions_of(&self, sound: usize) -> &[Region] {
        let Some(&(from, n)) = self.slots.get(sound) else { return &[] };
        let (from, n) = (from as usize, n as usize);
        self.regions.get(from..from + n).unwrap_or(&[])
    }

    /// Whether sound `sound` has anything to play.
    pub fn has(&self, sound: usize) -> bool {
        !self.regions_of(sound).is_empty()
    }

    /// How many of the [`SOUND_COUNT`] sounds have something to play, and how many kits.
    pub fn sounds(&self) -> (usize, usize) {
        let all = (0..SOUND_COUNT).filter(|s| self.has(*s)).count();
        (all, (PROGRAMS..PROGRAMS + KITS).filter(|s| self.has(*s)).count())
    }

    /// The bank's volume envelope for sound `sound` at `key` (velocity 100): the first region
    /// that plays it, its hold and decay as the key scales them. What the panel draws.
    pub fn envelope(&self, sound: usize, key: u8) -> Option<Dahdsr> {
        let r = self.regions_of(sound).iter().find(|r| r.covers(key, 100)).or_else(|| self.regions_of(sound).first())?;
        let (hold, decay) = r.vol.at_key(key);
        Some(Dahdsr { hold, decay, ..r.vol })
    }

    /// The memory it holds: the samples and the regions, bytes.
    pub fn bytes(&self) -> usize {
        std::mem::size_of_val(self.data()) + std::mem::size_of_val(self.regions.as_slice())
    }

    /// Every region (all sounds).
    pub fn region_count(&self) -> usize {
        self.regions.len()
    }
}

struct Registry {
    bank: Option<Arc<GmBank>>,
    retired: Vec<Arc<GmBank>>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { bank: None, retired: Vec::new() });
static COPIES: [RwLock<Option<Arc<GmBank>>>; 2] = [RwLock::new(None), RwLock::new(None)];

/// Makes `bank` the bank every tg-mid plays (none: withdraws it, they fall silent). Not for the
/// audio thread.
pub fn publish(bank: Option<Arc<GmBank>>) {
    let mut r = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(old) = std::mem::replace(&mut r.bank, bank) {
        r.retired.push(old);
    }
    for copy in &COPIES {
        let fresh = r.bank.clone();
        let old = std::mem::replace(&mut *copy.write().unwrap_or_else(PoisonError::into_inner), fresh);
        drop(old);
    }
    r.retired.retain(|k| Arc::strong_count(k) > 1);
}

/// The bank as published (none: none is). Not for the audio thread.
pub fn published() -> Option<Arc<GmBank>> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner).bank.clone()
}

/// The bank as published now (`Some(None)`: none is), `None` should neither copy be readable at
/// once. Never blocks or allocates.
pub(crate) fn lookup() -> Option<Option<Arc<GmBank>>> {
    for copy in &COPIES {
        let t = match copy.try_read() {
            Ok(t) => t,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => continue,
        };
        return Some(t.clone());
    }
    None
}
