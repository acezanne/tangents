//! The global modulation matrix's realtime side (tangents fork; not upstream).
//!
//! The host builds a [`Modulation`] table from its matrix and hands it over whole (like the
//! other tangents tables): an immutable list of connections, each a source signal sampled over
//! one cycle, a speed ratio, an inversion depth and one or more [`ModTarget`]s. The audio thread
//! never edits a table; a change is a new one, swapped in at the next block.
//!
//! **Time.** A signal's cycle is the arrangement (`start` + `len` ticks): at ratio 1 it plays once
//! per pass of the arrangement loop, at ratio 2 twice, at ratio 1/3 over three passes. Passes
//! are counted on the free clock (where playback started plus what has played since, straight
//! through loop wraps; see `free_run::pass_at`), so a slow curve goes on across wraps and an
//! export with repeats (which runs the free clock) renders it the same. With no free clock
//! (stopped, a plain bounce) it is the first pass.
//!
//! **Values.** In this order: the source (its tangent already applied by the host), the speed
//! (where in the signal the clock is), the depth and the gain with hard clipping:
//! `out = clamp(0.5 + gain · depth · (signal - 0.5), 0, 1)` (depth 1 as drawn, -1 upside down;
//! a gain below 0 turns it over too, past 1 either way it squares a curve off at the rails). Each of a connection's targets then maps `out`
//! into its own window of the parameter's travel: `v = min + out · (max - min)` (min above max
//! maps upside down). On a parameter, the first connection sets it and each further one adds
//! how far it is from the middle of its own window: `clamp(v₁ + Σᵢ₌₂ (vᵢ - midᵢ), 0, 1)` (with
//! full windows: `0.5 + Σ (out - 0.5)`). That travel is mapped into the parameter's units by
//! its [`ModRange`].
//!
//! **Grid.** While a table has connections the engine renders in pieces on a fixed grid of
//! [`MOD_STEP`] samples of the free clock (see `MixEngine::render`) and evaluates the table at
//! each piece, so playback (callback-sized blocks) and a bounce (1024-frame blocks) set every
//! parameter at the same samples and render the same. Faders ramp across a piece; everything
//! else steps once per piece (2.7 ms at 48 kHz) between values read off a linearly
//! interpolated signal.
//!
//! **Live sources** (controllers: MIDI, a gamepad, the performance panel). A connection may read
//! a live value instead of its signal ([`ModConnection::live`]): an `f32` (0..1, as bits) that
//! another thread keeps up to date and the audio thread loads at each grid cell, lock-free. The
//! speed does not apply to it; the depth, gain and targets do. An offline render plays a table
//! frozen at the values the live sources hold when it starts ([`Modulation::frozen`]).
//!
//! **Driven live values** (the performance panel's controls as targets). A table may hold
//! [`ModDriver`]s: connections whose output goes to a *slot* (one axis of a performance
//! control) instead of a parameter. They are evaluated first, at each grid cell (several on
//! one slot combine as targets do); a live connection marked [`ModConnection::driven`] by that
//! slot then reads the slot's value instead of its live cell, unless the slot is *held* (the
//! hand on the control: the hand wins). So the order is fixed: curves → performance values →
//! the rows they feed. Each slot's value is also echoed to a cell the host reads to show the
//! control moving ([`PerfSlot::shown`]). Everything here is atomics and fixed arrays: no lock,
//! no allocation. An offline render keeps the drivers (a frozen table plays the automation).
//!
//! **Sensors** (a contraption's, see `soundcraft_dsp::plugins::contraption::sway`). A table may
//! name [`ModSensor`]s: readings of a sensor on a track's contraption, each with a live cell.
//! The engine itself writes those cells, at the first sample of each grid cell, with what the
//! device read by the end of the cell before (so a reading moves its targets one cell late); a
//! connection follows a sensor by having that cell as its live value. Unlike the controllers'
//! cells these are not frozen for an offline render: a render's table has cells of its own
//! ([`Modulation::frozen`]), which its engine fills from the devices it renders, so a bounce
//! plays the sensors as they move in it. A physics transformer on a sensor's row is run here
//! too ([`ModSensor::physics`]): no controls thread stands between the device and the cell.
//!
//! **Parts** (the app's song parts). A connection or driver may be tied to one or more parts
//! ([`ModScope`]): it counts only while one of them is the part playing, and while any tied one
//! counts on a target the untied ones there wait. Which part plays, and from when on the
//! straight-on free clock the next one does, is in a [`PartCell`] the host keeps up to date, so a
//! handover falls on the grid cell the part's chords come in at. A tied connection marked
//! [`ModScope::from_start`] counts its cycles from where its part started. A target with nothing
//! driving it now follows its stored value ([`ModTarget::rest`] where the document has none).
//!
//! **Precedence.** A modulated parameter follows the matrix: its stored value (the knob) and an
//! automation lane on it are ignored while it is connected, and come back when the last
//! connection goes.

use super::physics::{Ball, MARGIN, Physics};
use super::{Samples, Session};
use soundcraft_model::TrackId;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU8, AtomicU32, AtomicU64, Ordering};

/// The grid (free-clock samples) the matrix is evaluated on.
pub const MOD_STEP: Samples = 128;
/// Connections in a matrix, and targets per connection.
pub const MAX_CONNECTIONS: usize = 64;
pub const MAX_TARGETS: usize = 8;

/// What a target modulates on its track. Ordered so a track's targets sit together and a
/// plugin slot's parameters together, by name (the order of an insert's parameter map).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModParam {
    /// The fader (dB).
    Volume,
    /// The pan (-1 left … 1 right).
    Pan,
    /// Send `i`'s level (dB).
    Send(u8),
    /// A parameter of insert slot `slot` (`INSTRUMENT_SLOT`: the instrument).
    Plugin { slot: usize, param: String },
    /// The velocity of the hits on a pitch (a drum row), scaled at the strike: 1 as written,
    /// 0 the softest.
    Velocity(u8),
    /// A drum track's variance: 0 intensity, 1 predictability.
    Variance(u8),
    /// On main's track: the aux returns alone (0 off, 1 on; on from a half): the tracks' dry
    /// signal leaves main, their sends still feed the returns (see `MixEngine` and
    /// [`AUX_SOLO_RAMP_S`]).
    AuxSolo,
    /// A track's bend range (semitones): the pitch bend a canvas slide is sent as to a plug-in
    /// or a MIDI device (tangents fork, see `slides`).
    BendRange,
    /// On main's track: the chord field's transposition depth (percent) and its velocity dimming
    /// (on from a half), read as each note starts (see `pitch_maps`).
    ChordDepth,
    ChordDim,
    /// An audio track's gain, linear (0 silence, 1 as it is, 2 twice; see `gain`).
    Gain,
    /// The mute of a pitch (a drum row): on from a half, its clip notes are not struck, whatever
    /// the host's own mute of it says (see [`Mods::muted`] and `NoteMutes`).
    RowMute(u8),
}

/// The parts a connection or driver is tied to (none: any part or none, always).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModScope {
    pub parts: Option<Arc<[u64]>>,
    /// Its cycles are counted from where its part started, not from the arrangement's start.
    pub from_start: bool,
}

impl ModScope {
    /// The passes to read a signal at now (none: another part plays, or none).
    fn passes(&self, t: ModTime, part: Option<PartNow>) -> Option<f64> {
        let Some(parts) = &self.parts else { return Some(t.passes) };
        let p = part.filter(|p| parts.contains(&p.id))?;
        Some(if self.from_start { t.clock.map_or(0.0, |c| c.saturating_sub(p.from) as f64 / p.pass) } else { t.passes })
    }
}

/// A moment a table is read at: arrangement passes, and the free clock running straight on
/// through a loop region's wraps too (none: stopped, or a plain bounce).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModTime {
    pub passes: f64,
    pub clock: Option<Samples>,
}

impl From<f64> for ModTime {
    fn from(passes: f64) -> ModTime {
        ModTime { passes, clock: None }
    }
}

/// The part playing: its id, the free-clock sample its first cycle started at, and the samples
/// of one arrangement pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartNow {
    pub id: u64,
    pub from: Samples,
    pub pass: f64,
}

#[derive(Debug, Default)]
struct PartSlot {
    /// Ids plus one (0: none).
    now: AtomicU64,
    from: AtomicI64,
    next: AtomicU64,
    next_from: AtomicI64,
    /// When the next plays.
    at: AtomicI64,
    pass: AtomicU64,
}

/// Which part plays, shared by the host with the tables: the host writes the slot not in use,
/// then turns to it, so a reader never waits and never sees half a change.
#[derive(Debug, Default)]
pub struct PartCell {
    slots: [PartSlot; 2],
    cur: AtomicU8,
    /// A render's parts, each from its sample on, ascending (empty: the slots say).
    plan: Vec<(Samples, Option<PartNow>)>,
}

impl PartCell {
    /// A cell where the parts of `plan` play one after the other, each from its free-clock sample
    /// on (a render of a structure; past its end the last one still does).
    pub fn planned(plan: Vec<(Samples, Option<PartNow>)>) -> PartCell {
        PartCell { plan, ..PartCell::default() }
    }

    /// `now` plays, and from `next.0` on `next.1` (each none: no part).
    pub fn set(&self, now: Option<PartNow>, next: Option<(Samples, Option<PartNow>)>) {
        let other = self.cur.load(Ordering::Acquire) ^ 1;
        let s = &self.slots[usize::from(other & 1)];
        let id = |p: Option<PartNow>| p.map_or(0, |p| p.id.saturating_add(1));
        s.now.store(id(now), Ordering::Relaxed);
        s.from.store(now.map_or(0, |p| p.from), Ordering::Relaxed);
        s.next.store(id(next.and_then(|n| n.1)), Ordering::Relaxed);
        s.next_from.store(next.and_then(|n| n.1).map_or(0, |p| p.from), Ordering::Relaxed);
        s.at.store(next.map_or(Samples::MAX, |n| n.0), Ordering::Relaxed);
        let pass = now.or(next.and_then(|n| n.1)).map_or(1.0, |p| p.pass.max(1.0));
        s.pass.store(pass.to_bits(), Ordering::Relaxed);
        self.cur.store(other, Ordering::Release);
    }

    /// The part playing at `clock` (none: the one playing now).
    pub fn at(&self, clock: Option<Samples>) -> Option<PartNow> {
        if let Some(last) = self.plan.last() {
            let on = clock.map_or(Some(last), |c| self.plan[..self.plan.partition_point(|p| p.0 <= c)].last());
            return on.and_then(|p| p.1);
        }
        let s = &self.slots[usize::from(self.cur.load(Ordering::Acquire) & 1)];
        let over = clock.is_some_and(|c| c >= s.at.load(Ordering::Relaxed));
        let (id, from) = if over { (&s.next, &s.next_from) } else { (&s.now, &s.from) };
        let id = id.load(Ordering::Relaxed).checked_sub(1)?;
        Some(PartNow { id, from: from.load(Ordering::Relaxed), pass: f64::from_bits(s.pass.load(Ordering::Relaxed)) })
    }
}

/// How long the aux solo takes to take the dry signal out of main or bring it back (a short
/// crossfade, so switching it on the beat does not click).
pub const AUX_SOLO_RAMP_S: f32 = 0.005;

/// How a target's normalised 0..1 maps to its units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModRange {
    Linear {
        min: f32,
        max: f32,
    },
    /// Geometric from `min` to `max` (both above 0).
    Log {
        min: f32,
        max: f32,
    },
    /// Whole numbers from `min` to `max` (choices, toggles, steps).
    Steps {
        min: f32,
        max: f32,
    },
    /// A fader's travel: `low` dB just above 0, linear in dB to `high` at 1, off at 0.
    Fader {
        low: f32,
        high: f32,
    },
}

impl ModRange {
    /// Where value `v` (in units) sits in the travel, 0…1: the inverse of [`ModRange::value`]
    /// (a fader's off is 0).
    pub fn travel(&self, v: f32) -> f32 {
        if !v.is_finite() {
            return if v > 0.0 { 1.0 } else { 0.0 };
        }
        let n = match *self {
            ModRange::Linear { min, max } | ModRange::Steps { min, max } => {
                if (max - min).abs() < f32::EPSILON {
                    0.0
                } else {
                    (v - min) / (max - min)
                }
            }
            ModRange::Log { min, max } if min > 0.0 && max > 0.0 && v > 0.0 => (v / min).ln() / (max / min).ln(),
            ModRange::Log { min, max } => (v - min) / (max - min),
            ModRange::Fader { low, high } => {
                if v < low {
                    0.0
                } else {
                    (v - low) / (high - low)
                }
            }
        };
        if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.0 }
    }

    pub fn value(&self, n: f32) -> f32 {
        let n = if n.is_nan() { 0.0 } else { n.clamp(0.0, 1.0) };
        match *self {
            ModRange::Linear { min, max } => min + (max - min) * n,
            ModRange::Log { min, max } if min > 0.0 && max > 0.0 => min * (max / min).powf(n),
            ModRange::Log { min, max } => min + (max - min) * n,
            ModRange::Steps { min, max } => (min + (max - min) * n).round().clamp(min.min(max), max.max(min)),
            ModRange::Fader { low, high } => {
                if n <= 0.0 {
                    soundcraft_dsp::MIN_DB
                } else {
                    low + (high - low) * n
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModTarget {
    pub track: TrackId,
    pub param: ModParam,
    pub range: ModRange,
    /// Its value (in its units) while only connections tied to other parts are on it, where the
    /// document stores none to follow (none: it follows the document).
    pub rest: Option<f32>,
}

/// One connection as the host gives it.
#[derive(Clone, Debug)]
pub struct ModConnection {
    /// The source over one cycle, 0..1, evenly spaced (the transformer's tangent already applied).
    pub signal: Arc<[f32]>,
    /// Cycles per arrangement pass (2: twice as fast; 0.5: over two passes).
    pub ratio: f64,
    /// -1 (upside down) … 1 (as drawn).
    pub depth: f32,
    /// Applied with the depth, then clipped to 0…1 (1: as is).
    pub gain: f32,
    pub targets: Vec<ModLink>,
    /// A live value (0..1 as `f32` bits) read instead of the signal (see the module notes).
    pub live: Option<Arc<AtomicU32>>,
    /// A live connection fed by a driven slot: that slot's value while it has one and is not
    /// held (see the module notes).
    pub driven: Option<u8>,
    pub scope: ModScope,
}

/// Performance slots (axes of performance controls) a table can drive.
pub const MAX_SLOTS: usize = 32;

/// A connection that drives a slot (see the module notes): a signal through the speed, depth
/// and gain, into the window `min … max` of the slot's 0…1.
#[derive(Clone, Debug)]
pub struct ModDriver {
    pub signal: Arc<[f32]>,
    pub ratio: f64,
    pub depth: f32,
    pub gain: f32,
    pub slot: u8,
    pub min: f32,
    pub max: f32,
    pub scope: ModScope,
}

/// One slot's cells, shared with the host: the hand on it, and its value as driven (NaN: not
/// driven now).
#[derive(Clone, Debug)]
pub struct PerfSlot {
    pub held: Arc<std::sync::atomic::AtomicBool>,
    pub shown: Arc<AtomicU32>,
}

impl Default for PerfSlot {
    fn default() -> PerfSlot {
        PerfSlot { held: Arc::new(std::sync::atomic::AtomicBool::new(false)), shown: Arc::new(AtomicU32::new(f32::NAN.to_bits())) }
    }
}

impl PerfSlot {
    /// The value the table drives the slot to now, if it does.
    pub fn shown(&self) -> Option<f32> {
        let v = f32::from_bits(self.shown.load(Ordering::Relaxed));
        v.is_finite().then_some(v)
    }

    pub fn hold(&self, on: bool) {
        self.held.store(on, Ordering::Relaxed);
    }
}

/// One reading of a sensor on a contraption (see the module notes): the device in `slot` of
/// `track` ([`crate::INSTRUMENT_SLOT`]: its instrument), which of its sensors, which of that
/// sensor's readings, and the cell the engine writes it to.
#[derive(Clone, Debug)]
pub struct ModSensor {
    pub track: TrackId,
    pub slot: usize,
    pub sensor: u8,
    pub read: u8,
    pub cell: Arc<AtomicU32>,
    /// A physics transformer on its row: the settings and the tempo (beats a second). The ball
    /// follows the reading and the cell gets the ball, as a controller's row has it (see
    /// [`crate::physics`]); the engine runs it, so a render does too.
    pub physics: Option<(Physics, f32)>,
    /// That ball between two readings (where it is, its speed, the reading then, as bits; no
    /// number: it has not started).
    ball: Arc<[AtomicU64; 3]>,
}

fn no_ball() -> Arc<[AtomicU64; 3]> {
    Arc::new([f64::NAN, 0.0, 0.0].map(|v| AtomicU64::new(v.to_bits())))
}

impl ModSensor {
    pub fn new(track: TrackId, slot: usize, sensor: u8, read: u8, cell: Arc<AtomicU32>) -> ModSensor {
        ModSensor { track, slot, sensor, read, cell, physics: None, ball: no_ball() }
    }

    /// This sensor with its row's physics transformer (none: the reading as it is).
    pub fn with_physics(mut self, physics: Option<(Physics, f32)>) -> ModSensor {
        self.physics = physics;
        self
    }

    /// This sensor with a cell and a ball of its own, at rest (a render's, see
    /// [`Modulation::frozen`]).
    fn afresh(&self) -> ModSensor {
        ModSensor { cell: live_cell(0.5), ball: no_ball(), ..self.clone() }
    }

    /// Takes its reading out of what the device in its slot read (none: no such device now, so
    /// it is at rest), `seconds` after the last one taken.
    pub fn take(&self, read: Option<&soundcraft_dsp::ContraptionReading>, seconds: f32) {
        let v = unit(read.and_then(|r| r.sensors.get(usize::from(self.sensor))?.get(usize::from(self.read)).copied()).unwrap_or(0.5), 0.5);
        let out = match self.physics.filter(|(p, _)| !p.is_default()) {
            Some((p, bps)) => {
                let [y, speed, c] = [0, 1, 2].map(|i| f64::from_bits(self.ball[i].load(Ordering::Relaxed)));
                let mut ball = if y.is_nan() { Ball::riding(f64::from(v), 0.0) } else { Ball { y, v: speed, c } };
                let out = ball.advance(f64::from(v), f64::from(seconds.max(0.0) * bps.max(0.01)), &p, -MARGIN, 1.0 + MARGIN);
                for (cell, x) in self.ball.iter().zip([ball.y, ball.v, ball.c]) {
                    cell.store(x.to_bits(), Ordering::Relaxed);
                }
                out as f32
            }
            None => {
                self.ball[0].store(f64::NAN.to_bits(), Ordering::Relaxed);
                v
            }
        };
        self.cell.store(unit(out, 0.5).to_bits(), Ordering::Relaxed);
    }
}

/// A live value's cell, at `v`.
pub fn live_cell(v: f32) -> Arc<AtomicU32> {
    Arc::new(AtomicU32::new(v.to_bits()))
}

/// What a live cell holds now (0.5 if it holds no number).
pub fn live_value(cell: &AtomicU32) -> f32 {
    unit(f32::from_bits(cell.load(Ordering::Relaxed)), 0.5)
}

/// A connection's target and its window of the target's travel (0…1; `min` above `max` maps
/// upside down).
#[derive(Clone, Debug, PartialEq)]
pub struct ModLink {
    pub target: ModTarget,
    pub min: f32,
    pub max: f32,
}

impl ModLink {
    /// The whole travel.
    pub fn full(target: ModTarget) -> ModLink {
        ModLink { target, min: 0.0, max: 1.0 }
    }
}

struct Conn {
    signal: Arc<[f32]>,
    live: Option<Arc<AtomicU32>>,
    driven: Option<u8>,
    ratio: f64,
    depth: f32,
    gain: f32,
    scope: ModScope,
    /// Target index, window.
    targets: Vec<(usize, f32, f32)>,
}

fn unit(x: f32, default: f32) -> f32 {
    if x.is_finite() { x.clamp(0.0, 1.0) } else { default }
}

/// The matrix the audio thread plays (see the module notes).
#[derive(Default)]
pub struct Modulation {
    start: i64,
    len: i64,
    conns: Vec<Conn>,
    /// Every target once, sorted by (track, param).
    targets: Vec<ModTarget>,
    drivers: Vec<ModDriver>,
    /// By slot number (at most [`MAX_SLOTS`]).
    slots: Vec<PerfSlot>,
    /// The sensors whose cells the engine keeps (see the module notes).
    sensors: Vec<ModSensor>,
    /// The part playing (see the module notes).
    part: Arc<PartCell>,
    /// Main's aux solo where nothing else decides it (no connection on it, no lane): the host's
    /// setting of it (see `ModParam::AuxSolo`). Carried by the table so playback and every
    /// render have it from the same place.
    pub aux_solo: bool,
}

impl std::fmt::Debug for Modulation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Modulation").field("connections", &self.conns.len()).field("targets", &self.targets).finish()
    }
}

/// A stereo track's two panners for its one pan `p` (-1 … 1): centred they are hard left and
/// right; panned right, the left channel moves across (at 1 both are right), and the other way.
pub fn pans_for(p: f32) -> [f32; 2] {
    let p = if p.is_nan() { 0.0 } else { p.clamp(-1.0, 1.0) };
    if p >= 0.0 { [(-1.0 + 2.0 * p).min(1.0), 1.0] } else { [-1.0, (1.0 + 2.0 * p).max(-1.0)] }
}

/// A connection's gain within its limits (below 0: upside down); a broken one is ×1.
fn clean_gain(g: f32) -> f32 {
    if g.is_finite() { g.clamp(-64.0, 64.0) } else { 1.0 }
}

/// The depth and gain on one signal value, clipped: `clamp(0.5 + gain · depth · (v - 0.5), 0, 1)`.
pub fn shape(v: f32, depth: f32, gain: f32) -> f32 {
    (0.5 + gain * depth * (v - 0.5)).clamp(0.0, 1.0)
}

/// A signal's value at `phase` (0..1, wrapping): point `k` sits at `k / n`, values between
/// points are linear, and the last point holds to the cycle's end (a curve ending high and
/// starting low jumps at the wrap rather than gliding down early).
pub fn sample_signal(sig: &[f32], phase: f64) -> f32 {
    let n = sig.len();
    if n == 0 {
        return 0.5;
    }
    let x = phase.rem_euclid(1.0) * n as f64;
    let i = (x.floor() as usize).min(n - 1);
    let u = (x - i as f64) as f32;
    let a = sig[i];
    let b = sig[(i + 1).min(n - 1)];
    a + (b - a) * u
}

impl Modulation {
    /// The table for `connections` (at most [`MAX_CONNECTIONS`], [`MAX_TARGETS`] each; more are
    /// left out) over an arrangement of `len` ticks from `start`.
    pub fn new(start: i64, len: i64, connections: Vec<ModConnection>) -> Modulation {
        let connections: Vec<ModConnection> = connections.into_iter().take(MAX_CONNECTIONS).filter(|c| !c.signal.is_empty() || c.live.is_some()).collect();
        let mut targets: Vec<ModTarget> = connections.iter().flat_map(|c| c.targets.iter().take(MAX_TARGETS).map(|l| l.target.clone())).collect();
        targets.sort_by(|a, b| (a.track, &a.param).cmp(&(b.track, &b.param)));
        targets.dedup_by(|a, b| a.track == b.track && a.param == b.param);
        let index = |t: &ModTarget| targets.binary_search_by(|x| (x.track, &x.param).cmp(&(t.track, &t.param))).ok();
        let conns = connections
            .into_iter()
            .map(|c| Conn {
                targets: c.targets.iter().take(MAX_TARGETS).filter_map(|l| Some((index(&l.target)?, unit(l.min, 0.0), unit(l.max, 1.0)))).collect(),
                signal: c.signal,
                live: c.live,
                driven: c.driven,
                ratio: if c.ratio.is_finite() && c.ratio > 0.0 { c.ratio } else { 1.0 },
                depth: if c.depth.is_finite() { c.depth.clamp(-1.0, 1.0) } else { 1.0 },
                gain: clean_gain(c.gain),
                scope: c.scope,
            })
            .collect();
        Modulation { start, len: len.max(1), conns, targets, drivers: Vec::new(), slots: Vec::new(), sensors: Vec::new(), part: Arc::default(), aux_solo: false }
    }

    /// This table with `sensors` kept by the engine (see the module notes; at most
    /// [`MAX_CONNECTIONS`]).
    pub fn with_sensors(mut self, mut sensors: Vec<ModSensor>) -> Modulation {
        sensors.truncate(MAX_CONNECTIONS);
        self.sensors = sensors;
        self
    }

    pub fn sensors(&self) -> &[ModSensor] {
        &self.sensors
    }

    /// This table with `drivers` on `slots` (see the module notes; slots past [`MAX_SLOTS`]
    /// and drivers on them are left out).
    pub fn with_drivers(mut self, drivers: Vec<ModDriver>, mut slots: Vec<PerfSlot>) -> Modulation {
        slots.truncate(MAX_SLOTS);
        let n = slots.len();
        self.drivers = drivers
            .into_iter()
            .filter(|d| usize::from(d.slot) < n && !d.signal.is_empty())
            .map(|d| ModDriver {
                ratio: if d.ratio.is_finite() && d.ratio > 0.0 { d.ratio } else { 1.0 },
                depth: if d.depth.is_finite() { d.depth.clamp(-1.0, 1.0) } else { 1.0 },
                gain: clean_gain(d.gain),
                min: unit(d.min, 0.0),
                max: unit(d.max, 1.0),
                ..d
            })
            .collect();
        self.slots = slots;
        self
    }

    /// The slots' values at `passes` (NaN: not driven, or held), each echoed to its cell when
    /// `echo`.
    fn driven(&self, t: ModTime, echo: bool) -> [f32; MAX_SLOTS] {
        let mut v = [f32::NAN; MAX_SLOTS];
        let part = self.part.at(t.clock);
        let mut tied = 0u32;
        for d in self.drivers.iter().filter(|d| d.scope.parts.is_some()) {
            tied |= u32::from(d.scope.passes(t, part).is_some()) << (d.slot & 31);
        }
        for d in &self.drivers {
            let Some(passes) = d.scope.passes(t, part) else { continue };
            if d.scope.parts.is_none() && tied & (1 << (d.slot & 31)) != 0 {
                continue;
            }
            let o = shape(sample_signal(&d.signal, passes * d.ratio), d.depth, d.gain);
            let x = d.min + o * (d.max - d.min);
            let s = &mut v[usize::from(d.slot)];
            *s = if s.is_nan() { x } else { *s + x - (d.min + d.max) / 2.0 };
        }
        for (i, slot) in self.slots.iter().enumerate() {
            let x = if v[i].is_nan() { f32::NAN } else { v[i].clamp(0.0, 1.0) };
            if echo {
                slot.shown.store(x.to_bits(), Ordering::Relaxed);
            }
            v[i] = if slot.held.load(Ordering::Relaxed) { f32::NAN } else { x };
        }
        v
    }

    /// This table with main's aux solo set to `on` where nothing else decides it.
    pub fn with_aux_solo(mut self, on: bool) -> Modulation {
        self.aux_solo = on;
        self
    }

    /// This table reading the part playing from `part` (see the module notes).
    pub fn with_part(mut self, part: Arc<PartCell>) -> Modulation {
        self.part = part;
        self
    }

    /// Whether anything in it is tied to a part.
    pub fn is_tied(&self) -> bool {
        self.conns.iter().map(|c| &c.scope).chain(self.drivers.iter().map(|d| &d.scope)).any(|s| s.parts.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.conns.is_empty() || self.targets.is_empty()
    }

    pub fn targets(&self) -> &[ModTarget] {
        &self.targets
    }

    /// The pitches of track `track` whose mute the table drives (bit `n`: pitch `n`).
    pub fn mutes_on(&self, track: TrackId) -> u128 {
        let on = self.targets.iter().filter(|t| t.track == track);
        on.fold(0, |set, t| if let ModParam::RowMute(pitch @ 0..128) = t.param { set | 1u128 << pitch } else { set })
    }

    /// Whether a connection reads a live value.
    pub fn is_live(&self) -> bool {
        self.conns.iter().any(|c| c.live.is_some()) || !self.sensors.is_empty()
    }

    /// This table with every live value held where it is now (for an offline render). The
    /// sensors are not held: they have cells of their own here, at rest, for the render's engine
    /// to fill.
    pub fn frozen(&self) -> Modulation {
        let sensors: Vec<ModSensor> = self.sensors.iter().map(ModSensor::afresh).collect();
        let sensed = |cell: &Arc<AtomicU32>| self.sensors.iter().position(|s| Arc::ptr_eq(&s.cell, cell)).map(|i| Arc::clone(&sensors[i].cell));
        let conns = self
            .conns
            .iter()
            .map(|c| match &c.live {
                Some(cell) => match sensed(cell) {
                    Some(own) => Conn { signal: Arc::clone(&c.signal), live: Some(own), scope: c.scope.clone(), targets: c.targets.clone(), ..*c },
                    None => {
                        Conn { signal: Arc::from([live_value(cell)].as_slice()), live: None, ratio: 1.0, scope: c.scope.clone(), targets: c.targets.clone(), ..*c }
                    }
                },
                None => Conn { signal: Arc::clone(&c.signal), live: None, scope: c.scope.clone(), targets: c.targets.clone(), ..*c },
            })
            .collect();
        // The drivers stay (the automation renders); nothing is held, and nothing echoes.
        let slots = self.slots.iter().map(|_| PerfSlot::default()).collect();
        Modulation {
            start: self.start,
            len: self.len,
            conns,
            targets: self.targets.clone(),
            drivers: self.drivers.clone(),
            slots,
            sensors,
            part: Arc::clone(&self.part),
            aux_solo: self.aux_solo,
        }
    }

    /// Arrangement passes (as a real number) from the arrangement's start to timeline `pos`, with
    /// the free clock at `clock` (None: the first pass).
    pub fn passes_at(&self, s: &Session, pos: Samples, clock: Option<Samples>) -> f64 {
        let sr = s.sample_rate;
        let a = s.tempo.tick_to_samples(self.start, sr);
        let b = s.tempo.tick_to_samples(self.start.saturating_add(self.len), sr);
        let pass = clock.map_or(0, |c| super::pass_at(c, pos, b.saturating_sub(a)));
        let ticks = s.tempo.samples_to_ticks_f(pos, sr);
        let ticks = if ticks.is_finite() { ticks } else { 0.0 };
        pass as f64 + (ticks - self.start as f64) / self.len as f64
    }

    /// [`Self::passes_at`] as the moment to read the table at, the straight-on clock at `straight`.
    pub fn time_at(&self, s: &Session, pos: Samples, clock: Option<Samples>, straight: Option<Samples>) -> ModTime {
        ModTime { passes: self.passes_at(s, pos, clock), clock: straight }
    }

    /// Connection `i`'s output (0..1) after `passes` arrangement passes.
    pub fn output(&self, i: usize, passes: f64) -> Option<f32> {
        let slots = self.driven(passes.into(), true);
        self.output_with(i, passes, &slots)
    }

    fn output_with(&self, i: usize, passes: f64, slots: &[f32; MAX_SLOTS]) -> Option<f32> {
        let c = self.conns.get(i)?;
        let fed = c.driven.map(|s| slots[usize::from(s).min(MAX_SLOTS - 1)]).filter(|v| !v.is_nan());
        let v = match (&c.live, fed) {
            (Some(_), Some(v)) => v,
            // Frozen: the signal holds the live value, and a driven slot still feeds it.
            (None, Some(v)) if c.driven.is_some() => v,
            (Some(cell), None) => live_value(cell),
            (None, _) => sample_signal(&c.signal, passes * c.ratio),
        };
        Some(shape(v, c.depth, c.gain))
    }

    /// Each target's value (in its units) at `at`, into `out` (resized to the targets; keep
    /// its capacity at [`MAX_CONNECTIONS`] × [`MAX_TARGETS`] and this never allocates). NaN: nothing
    /// drives it now (see [`ModScope`]), it follows the document.
    pub fn evaluate(&self, at: impl Into<ModTime>, out: &mut Vec<f32>) {
        self.values(at.into(), out, true);
    }

    /// [`Self::evaluate`] for a display (the controls following their rows): the same values,
    /// without echoing the driven slots.
    pub fn look(&self, at: impl Into<ModTime>, out: &mut Vec<f32>) {
        self.values(at.into(), out, false);
    }

    fn values(&self, t: ModTime, out: &mut Vec<f32>, echo: bool) {
        out.clear();
        // NaN: no connection has set the target yet.
        out.resize(self.targets.len(), f32::NAN);
        let slots = self.driven(t, echo);
        let part = self.part.at(t.clock);
        // The targets a tied connection drives now, a bit each: the untied ones there wait.
        let mut tied = [0u64; (MAX_CONNECTIONS * MAX_TARGETS).div_ceil(64)];
        for c in self.conns.iter().filter(|c| c.scope.parts.is_some() && c.scope.passes(t, part).is_some()) {
            for (k, ..) in &c.targets {
                tied[k / 64] |= 1 << (k % 64);
            }
        }
        for (i, c) in self.conns.iter().enumerate() {
            let Some(passes) = c.scope.passes(t, part) else { continue };
            let Some(o) = self.output_with(i, passes, &slots) else { continue };
            for &(k, lo, hi) in &c.targets {
                if c.scope.parts.is_none() && tied[k / 64] & (1 << (k % 64)) != 0 {
                    continue;
                }
                if let Some(v) = out.get_mut(k) {
                    let x = lo + if o.is_nan() { 0.5 } else { o } * (hi - lo);
                    *v = if v.is_nan() { x } else { *v + x - (lo + hi) / 2.0 };
                }
            }
        }
        for (v, t) in out.iter_mut().zip(&self.targets) {
            *v = if v.is_nan() { t.rest.unwrap_or(f32::NAN) } else { t.range.value(v.clamp(0.0, 1.0)) };
        }
    }
}

/// The evaluated table for one piece of a block, as the strips read it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Mods<'a> {
    targets: &'a [ModTarget],
    /// Values at the first and the last sample of the grid cell the piece is in.
    at: &'a [f32],
    end: &'a [f32],
    /// The cell's first sample (timeline).
    cell: Samples,
}

fn kind(p: &ModParam) -> u8 {
    match p {
        ModParam::Volume => 0,
        ModParam::Pan => 1,
        ModParam::Send(_) => 2,
        ModParam::Plugin { .. } => 3,
        ModParam::Velocity(_) => 4,
        ModParam::Variance(_) => 5,
        ModParam::AuxSolo => 6,
        ModParam::BendRange => 7,
        ModParam::ChordDepth => 8,
        ModParam::ChordDim => 9,
        ModParam::Gain => 10,
        ModParam::RowMute(_) => 11,
    }
}

impl<'a> Mods<'a> {
    pub(crate) fn new(table: &'a Modulation, at: &'a [f32], end: &'a [f32], cell: Samples) -> Mods<'a> {
        let n = table.targets.len().min(at.len()).min(end.len());
        Mods { targets: &table.targets[..n], at: &at[..n], end: &end[..n], cell }
    }

    fn slice(&self, lo: usize, hi: usize) -> Mods<'a> {
        Mods { targets: &self.targets[lo..hi], at: &self.at[lo..hi], end: &self.end[lo..hi], cell: self.cell }
    }

    /// Track `id`'s targets only.
    pub(crate) fn track(&self, id: TrackId) -> Mods<'a> {
        let lo = self.targets.partition_point(|t| t.track < id);
        let hi = self.targets.partition_point(|t| t.track <= id);
        self.slice(lo, hi)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    fn find(&self, p: &ModParam) -> Option<usize> {
        self.targets.iter().position(|t| &t.param == p)
    }

    /// The fader over the grid cell: its first sample, and the dB there and at its last.
    pub(crate) fn volume(&self) -> Option<(Samples, f32, f32)> {
        self.over_cell(&ModParam::Volume)
    }

    /// The track's gain over the grid cell, as [`Self::volume`].
    pub(crate) fn gain(&self) -> Option<(Samples, f32, f32)> {
        self.over_cell(&ModParam::Gain)
    }

    fn over_cell(&self, p: &ModParam) -> Option<(Samples, f32, f32)> {
        let i = self.find(p)?;
        let at = self.driven(i)?;
        // A handover inside the cell: at its end.
        Some((self.cell, at, if self.end[i].is_nan() { at } else { self.end[i] }))
    }

    pub(crate) fn value(&self, p: &ModParam) -> Option<f32> {
        self.driven(self.find(p)?)
    }

    /// Target `i`'s value now (none: nothing drives it).
    fn driven(&self, i: usize) -> Option<f32> {
        Some(self.at[i]).filter(|v| !v.is_nan())
    }

    /// The modulated parameters of plugin slot `slot`, by name.
    pub(crate) fn slot(&self, slot: usize) -> Mods<'a> {
        let key = |t: &ModTarget| match &t.param {
            ModParam::Plugin { slot: s, .. } => (3u8, *s),
            p => (kind(p), 0),
        };
        let lo = self.targets.partition_point(|t| key(t) < (3, slot));
        let hi = self.targets.partition_point(|t| key(t) <= (3, slot));
        self.slice(lo, hi)
    }

    /// (parameter, value) of a slot's targets driven now (see [`Mods::slot`]), in name order.
    pub(crate) fn params(&self) -> impl Iterator<Item = (&'a str, f32)> + 'a {
        self.all_params().filter(|p| !p.1.is_nan())
    }

    /// [`Self::params`] with those nothing drives now, at NaN.
    pub(crate) fn all_params(&self) -> impl Iterator<Item = (&'a str, f32)> + 'a {
        let at = self.at;
        self.targets.iter().enumerate().filter_map(move |(i, t)| match &t.param {
            ModParam::Plugin { param, .. } => Some((param.as_str(), at[i])),
            _ => None,
        })
    }

    /// The track's muted pitches: the host's own (`own`), but where the matrix drives a pitch's
    /// mute, as it says at the cell's end, so a hit right where a mute steps (inside a cell) is
    /// played as from that step on.
    pub(crate) fn muted(&self, own: u128) -> u128 {
        self.targets.iter().zip(self.at.iter().zip(self.end)).fold(own, |set, (t, (at, end))| {
            let ModParam::RowMute(pitch @ 0..128) = t.param else { return set };
            let bit = 1u128 << pitch;
            match if end.is_nan() { *at } else { *end } {
                v if v.is_nan() => set,
                v if v >= 0.5 => set | bit,
                _ => set & !bit,
            }
        })
    }

    /// The velocity factor of hits on `pitch` (1: as written).
    pub(crate) fn velocity(&self, pitch: u8, v: u8) -> u8 {
        match self.value(&ModParam::Velocity(pitch)) {
            Some(f) => ((f32::from(v) * f.clamp(0.0, 1.0)).round() as i32).clamp(1, 127) as u8,
            None => v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(signal: &[f32], ratio: f64, depth: f32, targets: &[ModTarget]) -> ModConnection {
        ModConnection {
            signal: signal.into(),
            ratio,
            depth,
            gain: 1.0,
            targets: targets.iter().cloned().map(ModLink::full).collect(),
            live: None,
            driven: None,
            scope: ModScope::default(),
        }
    }

    #[test]
    fn gain_clips_and_windows_map_and_the_first_sets() {
        assert_eq!(shape(0.6, 1.0, 1.0), 0.6);
        assert!((shape(0.6, 1.0, 3.0) - 0.8).abs() < 1e-6, "gain spreads it");
        assert_eq!(shape(0.9, 1.0, 8.0), 1.0, "clipped at the top rail");
        assert_eq!(shape(0.9, -1.0, 8.0), 0.0, "upside down: the bottom rail");
        assert_eq!(shape(0.9, 1.0, 0.0), 0.5, "no gain: the middle");
        assert!((shape(0.6, 1.0, -3.0) - 0.2).abs() < 1e-6, "below zero: upside down, as much");
        assert!((shape(0.7, -1.0, -1.0) - 0.7).abs() < 1e-6, "turned over twice: as drawn");
        let a = target(1, ModParam::Volume);
        let link = |min, max| ModLink { target: a.clone(), min, max };
        let one = |sig: f32, gain: f32, l: ModLink| ModConnection {
            signal: Arc::from([sig].as_slice()),
            ratio: 1.0,
            depth: 1.0,
            gain,
            targets: vec![l],
            live: None,
            driven: None,
            scope: ModScope::default(),
        };
        let mut out = Vec::new();
        // A window: 0.25 … 0.75 of the travel.
        Modulation::new(0, 960, vec![one(0.5, 1.0, link(0.25, 0.75))]).evaluate(0.0, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-6);
        Modulation::new(0, 960, vec![one(1.0, 1.0, link(0.25, 0.75))]).evaluate(0.0, &mut out);
        assert!((out[0] - 0.75).abs() < 1e-6, "the top of the window");
        // Upside down window.
        Modulation::new(0, 960, vec![one(1.0, 1.0, link(0.75, 0.25))]).evaluate(0.0, &mut out);
        assert!((out[0] - 0.25).abs() < 1e-6);
        // Gain then window: clipped at the window's edge.
        Modulation::new(0, 960, vec![one(0.9, 8.0, link(0.2, 0.4))]).evaluate(0.0, &mut out);
        assert!((out[0] - 0.4).abs() < 1e-6);
        // The first sets (0.2 … 0.4 at its top: 0.4); the second adds its distance from its
        // window's middle (0.6 … 1.0 at 0.25: 0.7, 0.1 below its middle 0.8).
        Modulation::new(0, 960, vec![one(1.0, 1.0, link(0.2, 0.4)), one(0.25, 1.0, link(0.6, 1.0))]).evaluate(0.0, &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6, "{out:?}");
        // An empty signal's connection adds no target.
        let none = ModConnection {
            signal: Arc::from(Vec::<f32>::new()),
            ratio: 1.0,
            depth: 1.0,
            gain: 1.0,
            targets: vec![ModLink::full(target(2, ModParam::Pan))],
            live: None,
            driven: None,
            scope: ModScope::default(),
        };
        assert!(Modulation::new(0, 960, vec![none.clone()]).targets().is_empty());
        // A live value: read as it is now, whatever the time; frozen for an offline render.
        let cell = live_cell(0.2);
        let live = ModConnection { live: Some(Arc::clone(&cell)), ratio: 4.0, ..none };
        let table = Modulation::new(0, 960, vec![live]);
        assert!(table.is_live());
        assert!((table.output(0, 0.3).unwrap() - 0.2).abs() < 1e-6);
        let frozen = table.frozen();
        cell.store(0.9f32.to_bits(), std::sync::atomic::Ordering::Relaxed);
        assert!((table.output(0, 0.7).unwrap() - 0.9).abs() < 1e-6, "follows the cell");
        assert!(!frozen.is_live());
        assert!((frozen.output(0, 0.7).unwrap() - 0.2).abs() < 1e-6, "frozen where it was");
        frozen.evaluate(0.0, &mut out);
        assert!((out[0] - 0.2).abs() < 1e-6, "{out:?}");
        cell.store(f32::NAN.to_bits(), std::sync::atomic::Ordering::Relaxed);
        assert_eq!(table.output(0, 0.0), Some(0.5), "no number: the middle");
    }

    fn target(track: u64, param: ModParam) -> ModTarget {
        ModTarget { track: TrackId(track), param, range: ModRange::Linear { min: 0.0, max: 1.0 }, rest: None }
    }

    #[test]
    fn signals_interpolate_and_wrap() {
        let s = [0.0, 1.0];
        assert_eq!(sample_signal(&s, 0.0), 0.0);
        assert_eq!(sample_signal(&s, 0.25), 0.5);
        assert_eq!(sample_signal(&s, 0.5), 1.0);
        assert_eq!(sample_signal(&s, 0.75), 1.0, "the last point holds to the wrap");
        assert_eq!(sample_signal(&s, 1.25), 0.5);
        assert_eq!(sample_signal(&s, -0.75), 0.5);
        assert_eq!(sample_signal(&[], 0.3), 0.5);
    }

    #[test]
    fn depth_inverts_and_targets_sum_and_clamp() {
        let a = target(1, ModParam::Volume);
        let b = target(1, ModParam::Pan);
        let high = [0.9f32; 4];
        let m = Modulation::new(0, 960, vec![conn(&high, 1.0, 1.0, std::slice::from_ref(&a))]);
        let mut out = Vec::new();
        m.evaluate(0.0, &mut out);
        assert!((out[0] - 0.9).abs() < 1e-6, "one connection is the signal itself");
        let m = Modulation::new(0, 960, vec![conn(&high, 1.0, -1.0, std::slice::from_ref(&a))]);
        m.evaluate(0.0, &mut out);
        assert!((out[0] - 0.1).abs() < 1e-6, "upside down");
        let m = Modulation::new(0, 960, vec![conn(&high, 1.0, 0.0, std::slice::from_ref(&a))]);
        m.evaluate(0.0, &mut out);
        assert!((out[0] - 0.5).abs() < 1e-6, "depth 0 is the middle");
        // Two connections on one target add their deviations (0.4 + 0.4 past the middle: clamped),
        // one of them also on another target.
        let m = Modulation::new(0, 960, vec![conn(&high, 1.0, 1.0, &[a.clone(), b.clone()]), conn(&high, 1.0, 1.0, std::slice::from_ref(&a))]);
        assert_eq!(m.targets().len(), 2);
        m.evaluate(0.0, &mut out);
        assert_eq!(out[0], 1.0);
        assert!((out[1] - 0.9).abs() < 1e-6);
        let low = [0.3f32; 4];
        let m = Modulation::new(0, 960, vec![conn(&high, 1.0, 1.0, std::slice::from_ref(&a)), conn(&low, 1.0, 1.0, std::slice::from_ref(&a))]);
        m.evaluate(0.0, &mut out);
        assert!((out[0] - 0.7).abs() < 1e-6, "0.5 + 0.4 - 0.2");
    }

    #[test]
    fn ratios_speed_up_and_slow_down() {
        // A ramp over the cycle.
        let ramp: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let a = target(1, ModParam::Volume);
        let out_at = |ratio: f64, passes: f64| {
            let m = Modulation::new(0, 960, vec![conn(&ramp, ratio, 1.0, std::slice::from_ref(&a))]);
            m.output(0, passes).unwrap()
        };
        assert!((out_at(1.0, 0.5) - 0.5).abs() < 1e-3);
        assert!((out_at(1.0, 1.5) - 0.5).abs() < 1e-3, "again every pass");
        assert!((out_at(2.0, 0.25) - 0.5).abs() < 1e-3, "twice per pass");
        assert!((out_at(0.5, 0.5) - 0.25).abs() < 1e-3, "over two passes");
        assert!((out_at(0.5, 1.5) - 0.75).abs() < 1e-3, "the second pass goes on");
        assert!((out_at(1.0 / 3.0, 2.4) - 0.8).abs() < 1e-3);
    }

    #[test]
    fn ranges_map_into_units() {
        assert_eq!(ModRange::Linear { min: -1.0, max: 1.0 }.value(0.75), 0.5);
        assert!((ModRange::Log { min: 20.0, max: 20_000.0 }.value(0.5) - 632.455_5).abs() < 0.01);
        assert_eq!(ModRange::Steps { min: 0.0, max: 4.0 }.value(0.4), 2.0);
        let f = ModRange::Fader { low: -60.0, high: 12.0 };
        assert_eq!(f.value(1.0), 12.0);
        assert_eq!(f.value(0.5), -24.0);
        assert_eq!(f.value(0.0), soundcraft_dsp::MIN_DB);
        assert_eq!(ModRange::Linear { min: 0.0, max: 1.0 }.value(f32::NAN), 0.0);
    }

    #[test]
    fn strips_find_their_targets() {
        let p = |slot, param: &str| ModParam::Plugin { slot, param: param.into() };
        let targets = [
            target(2, p(0, "mix")),
            target(1, ModParam::Volume),
            target(2, p(crate::INSTRUMENT_SLOT, "cutoff")),
            target(2, p(0, "decay")),
            target(2, ModParam::Velocity(42)),
            target(2, p(1, "x")),
        ];
        let sig = [0.75f32];
        let m = Modulation::new(0, 960, targets.iter().map(|t| conn(&sig, 1.0, 1.0, std::slice::from_ref(t))).collect());
        let mut v = Vec::new();
        m.evaluate(0.0, &mut v);
        let mods = Mods::new(&m, &v, &v, 0);
        assert!(mods.track(TrackId(1)).volume().is_some());
        assert!(mods.track(TrackId(2)).volume().is_none());
        assert!(mods.track(TrackId(3)).is_empty());
        let names: Vec<&str> = mods.track(TrackId(2)).slot(0).params().map(|(n, _)| n).collect();
        assert_eq!(names, ["decay", "mix"]);
        let names: Vec<&str> = mods.track(TrackId(2)).slot(crate::INSTRUMENT_SLOT).params().map(|(n, _)| n).collect();
        assert_eq!(names, ["cutoff"]);
        assert_eq!(mods.track(TrackId(2)).velocity(42, 100), 75);
        assert_eq!(mods.track(TrackId(2)).velocity(43, 100), 100);
    }

    #[test]
    fn a_driven_slot_feeds_its_live_rows_unless_held_and_renders_frozen() {
        let a = target(1, ModParam::Pan);
        // A curve rising over the pass drives slot 0 in the window 0 … 0.5.
        let driver = ModDriver { signal: Arc::from([0.0f32, 1.0].as_slice()), ratio: 1.0, depth: 1.0, gain: 1.0, slot: 0, min: 0.0, max: 0.5, scope: ModScope::default() };
        let cell = live_cell(0.9);
        let row = ModConnection {
            signal: Arc::from(Vec::<f32>::new()),
            ratio: 1.0,
            depth: 1.0,
            gain: 1.0,
            targets: vec![ModLink::full(a)],
            live: Some(Arc::clone(&cell)),
            driven: Some(0),
            scope: ModScope::default(),
        };
        let slot = PerfSlot::default();
        let table = Modulation::new(0, 960, vec![row]).with_drivers(vec![driver], vec![slot.clone()]);
        let mut out = Vec::new();
        table.evaluate(0.25, &mut out);
        // A quarter in: the signal at 0.5, into the window: 0.25 of the slot, so of the target.
        assert!((out[0] - 0.25).abs() < 1e-5, "{out:?}");
        assert!((slot.shown().unwrap() - 0.25).abs() < 1e-5, "echoed for the panel");
        // The hand on the control: its live value wins.
        slot.hold(true);
        table.evaluate(0.25, &mut out);
        assert!((out[0] - 0.9).abs() < 1e-5, "{out:?}");
        // Frozen (an export): the automation still plays, nothing held.
        let frozen = table.frozen();
        frozen.evaluate(0.25, &mut out);
        assert!((out[0] - 0.25).abs() < 1e-5, "{out:?}");
    }

    #[test]
    fn travel_is_the_inverse_of_value() {
        for r in [ModRange::Linear { min: -1.0, max: 1.0 }, ModRange::Log { min: 20.0, max: 20_000.0 }, ModRange::Fader { low: -60.0, high: 6.0 }] {
            for n in [0.1f32, 0.5, 0.9] {
                assert!((r.travel(r.value(n)) - n).abs() < 1e-4, "{r:?} {n}");
            }
        }
        assert_eq!(ModRange::Fader { low: -60.0, high: 6.0 }.travel(-200.0), 0.0);
    }
}
