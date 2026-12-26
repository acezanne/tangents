//! tangents fork: the two effect chains of a drum track, **a** and **b** (not upstream).
//!
//! Each row of a drum track's kit (bd, sd ... cb: [`ROWS`]) goes through one of the two. All go
//! through a unless the track says otherwise, and then nothing here runs: no second instance, no
//! second buffer, the strip as it always was, bit for bit.
//!
//! **What is stored.** The rows on b are one of the session's edit values,
//! `drum.chain_b.<track>`, a bit a row ([`rows_key`]; none: no row), as a track's gain is: undone
//! and saved with the session, whose format does not change, and kept whatever the drum device
//! is. The two chains share the track's insert slots: an insert on b carries a mark among its own
//! parameters ([`MARK`], as main's mastering ones do, see [`super::mastering`]) and moves, is
//! undone and is saved with it. So an effect's slot names it whichever chain it is on, and all
//! that names effects by their slot (lanes, the matrix, meters, plugin windows) holds for both.
//!
//! **What sounds.** With a row on b the strip has a second instance of the drum device, with the
//! same parameters, lanes and modulation. Every event passes the [`Pair`], after everything that
//! decides what is played (the clips, a variation, row mutes, stops, live keys): a hit goes to the
//! instance of its row's chain, the other is told of it ([`Plugin::struck_elsewhere`]) so what it
//! cuts short is cut there too (a closed hat chokes the open hat across the chains), and what is
//! not a hit goes to both. Each instance runs through its own inserts; the shorter chain waits
//! for the longer ([`ChainB::join`]) and their sum is the track's sound, before its sends, fader,
//! pan and mute.
//!
//! Only the built-in drum devices can be split ([`splits`]): a hosted plug-in may be anything
//! inside, so all its rows go through a and the inserts on b rest.
//!
//! When the last row leaves b, what sounds there rings out as it would have, echoes and reverbs
//! included: new hits go to a, b runs on without any. Once it has been silent for [`QUIET_S`] (or
//! at a stop or seek that ends the effects' tails) its instance goes. An effect that never falls
//! silent keeps it.

use super::Plugin;
use super::strip::{Block, DelayLine, MAX_LATENCY, PluginSlot, SlotCtx, contain_failure};
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::drum_sampler::{DRUM_SAMPLER_INFO, PADS};
use soundcraft_dsp::plugins::drums::{DRUM_INFO, pad_of};
use soundcraft_model::{Insert, Session, Track, TrackId, TrackKind};

/// The rows of a kit, in the order of [`PADS`]; bit `n` of a set of rows is row `n`.
pub const ROWS: usize = PADS.len();
/// The slot the second instance of a drum device goes by ([`super::INSTRUMENT_SLOT`]: the first).
pub const INSTRUMENT_B_SLOT: usize = usize::MAX - 1;
/// The reserved parameter that marks an insert as on chain b (no plugin parameter starts so).
pub const MARK: &str = "@chain_b";
const PREFIX: &str = "drum.chain_b.";
const ALL: u16 = (1 << ROWS) - 1;

/// The edit value holding the rows of track `id` that are on chain b.
pub fn rows_key(id: TrackId) -> String {
    format!("{PREFIX}{}", id.0)
}

/// The rows of track `id` set to chain b, whether its device can be split or not. Read without
/// formatting a key (the audio thread asks).
pub fn rows_set(s: &Session, id: TrackId) -> u16 {
    super::slides::edit_value(s, PREFIX, id).map_or(0, |v| v.clamp(0.0, f32::from(ALL)) as u16)
}

/// Whether drum device `plugin` can be split over two chains.
pub fn splits(plugin: &str) -> bool {
    plugin == DRUM_SAMPLER_INFO.id || plugin == DRUM_INFO.id
}

/// The rows of `t` that sound through chain b (none: the track is not split).
pub fn rows_on_b(s: &Session, t: &Track) -> u16 {
    if t.kind == TrackKind::Instrument && t.instrument.as_ref().is_some_and(|i| splits(&i.plugin)) { rows_set(s, t.id) } else { 0 }
}

/// Whether `ins` is on chain b.
pub fn marked(ins: &Insert) -> bool {
    ins.params.contains_key(MARK)
}

/// Puts `ins` on chain b, or back on a.
pub fn mark(ins: &mut Insert, on: bool) {
    if on {
        ins.params.insert(MARK.into(), 1.0);
    } else {
        ins.params.remove(MARK);
    }
}

/// Whether track `t`'s insert `ins` belongs to chain b (only an instrument track has one).
pub fn on_b(t: &Track, ins: &Insert) -> bool {
    t.kind == TrackKind::Instrument && marked(ins)
}

/// Silent this long (longer than the gaps between any echoes), a chain b without rows goes.
const QUIET_S: f32 = 8.0;
/// Below this (about -100 dBFS) a sample counts as silent.
const FLOOR: f32 = 1.0e-5;

/// A strip's chain b while a row is on it, or rings out: the second instance and its sound.
pub(crate) struct ChainB {
    pub(crate) instrument: Option<PluginSlot>,
    pub(crate) buf: Vec<Vec<f32>>,
    /// The rows on it in the block being rendered (none: it rings out).
    pub(crate) rows: u16,
    /// The latency of its chain, and the first readings of its inserts.
    pub(crate) latency: usize,
    pub(crate) read: super::meter::Readings,
    /// What the shorter chain waits: a's, then b's.
    wait: [DelayLine; 2],
    stage: Stage,
    /// Ringing out: how many samples it has been silent, and after how many it goes.
    quiet: usize,
    enough: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Plays,
    /// No row is on it any more: what sounded there rings out.
    Rings,
    Gone,
}

impl ChainB {
    fn new() -> ChainB {
        ChainB {
            instrument: None,
            buf: Vec::new(),
            rows: 0,
            latency: 0,
            read: super::meter::Readings::default(),
            wait: Default::default(),
            stage: Stage::Plays,
            quiet: 0,
            enough: 0,
        }
    }

    /// Whether it sounds in the block being rendered.
    pub(crate) fn sounds(&self) -> bool {
        self.stage != Stage::Gone
    }

    /// Everything it holds of what sounded is dropped (a stop or seek). `effects`: its effects'
    /// tails end too, so nothing is left to ring out.
    pub(crate) fn clear(&mut self, effects: bool) {
        self.wait.iter_mut().for_each(DelayLine::clear);
        if effects && self.stage == Stage::Rings {
            self.stage = Stage::Gone;
        }
    }

    /// Its sound into a's, `io`: the one of the two chains with the smaller latency (`a`: chain
    /// a's) waits for the other. Returns the larger, the track's own.
    pub(crate) fn join(&mut self, io: &mut [Vec<f32>], a: usize, frames: usize) -> usize {
        self.latency = self.latency.min(MAX_LATENCY);
        let whole = a.max(self.latency);
        let [wait_a, wait_b] = &mut self.wait;
        for (line, latency, buf) in [(wait_a, a, &mut *io), (wait_b, self.latency, self.buf.as_mut_slice())] {
            // What the line held from an earlier wait is not this sound's.
            if line.len == 0 && whole > latency {
                line.clear();
            }
            line.set(whole - latency, buf.len());
            line.process(buf, frames);
        }
        if self.stage == Stage::Rings {
            self.ring(io, whole > a, frames);
        }
        for (d, b) in io.iter_mut().zip(&self.buf) {
            for (x, y) in d.iter_mut().zip(b).take(frames) {
                *x += *y;
            }
        }
        whole
    }

    /// Ringing out: gone once it has been silent long enough. When chain a waits for it (`late`),
    /// a comes forward in time then, so a has to be silent as well.
    fn ring(&mut self, a: &[Vec<f32>], late: bool, frames: usize) {
        let sounds = |x: &[Vec<f32>]| x.iter().any(|c| c.iter().take(frames).any(|v| v.abs() > FLOOR));
        self.quiet = if sounds(&self.buf) || (late && sounds(a)) { 0 } else { self.quiet + frames };
        if self.quiet >= self.enough {
            self.stage = Stage::Gone;
        }
    }
}

/// Brings `b`, track `t`'s chain b, in line with the session (see [`super::MixEngine::sync`]):
/// made when a row is on it, left to ring out when none is. `ch`: the instance's channels.
pub(crate) fn sync(b: &mut Option<Box<ChainB>>, s: &Session, t: &Track, (ch, mb): (usize, usize), cx: &mut SlotCtx<'_>) {
    let split = rows_on_b(s, t) != 0;
    if split && b.is_none() {
        *b = Some(Box::new(ChainB::new()));
    }
    let Some(b) = b else { return };
    if split {
        b.stage = Stage::Plays;
    } else if b.stage == Stage::Plays {
        b.stage = Stage::Rings;
        b.quiet = 0;
        b.enough = (QUIET_S * cx.sr) as usize;
    }
    if b.buf.len() != ch || b.buf.first().map_or(0, Vec::len) != mb {
        b.buf = vec![vec![0.0; mb]; ch];
    }
    // The kit changed: its hits on b end, as they do on a.
    let ins = t.instrument.as_ref();
    if b.instrument.as_ref().is_some_and(|p| p.ch != ch || ins.is_none_or(|i| i.plugin != p.id)) {
        let old = b.instrument.take();
        cx.retire(old);
    }
    if let Some(ins) = ins.filter(|_| split && b.instrument.is_none()) {
        b.instrument = cx.make(t.id, INSTRUMENT_B_SLOT, ins, ch);
    }
}

/// Before a block: the rows on chain b are read, and one that has rung out goes (its instance
/// to `retired`).
pub(crate) fn begin(b: &mut Option<Box<ChainB>>, rows: u16, retired: &mut Vec<Box<dyn Plugin>>) {
    if b.as_ref().is_some_and(|b| b.stage == Stage::Gone) {
        retired.extend(b.take().and_then(|b| b.instrument).map(|i| i.plugin));
    }
    if let Some(b) = b {
        b.rows = rows;
    }
}

/// The two instances of a split kit as the one the strip plays: each hit to its row's, the other
/// told of it, the rest to both. On the stack, for one block.
pub(crate) struct Pair<'a> {
    pub(crate) a: &'a mut dyn Plugin,
    pub(crate) b: &'a mut dyn Plugin,
    /// The rows `b` plays.
    pub(crate) rows: u16,
}

/// Whether drum device `plugin`'s note `note` is on a row of `rows`.
pub(crate) fn plays(plugin: &str, rows: u16, note: u8) -> bool {
    rows != 0 && pad_of(plugin, note).is_some_and(|row| rows & (1 << row) != 0)
}

impl Pair<'_> {
    /// The instance that plays `note`, then the other.
    fn of(&mut self, note: u8) -> (&mut dyn Plugin, &mut dyn Plugin) {
        if plays(self.a.info().id, self.rows, note) { (&mut *self.b, &mut *self.a) } else { (&mut *self.a, &mut *self.b) }
    }
}

impl Plugin for Pair<'_> {
    fn info(&self) -> &'static PluginInfo {
        self.a.info()
    }
    // The strip prepares, sets, resets and processes the two instances itself (the drum devices
    // follow no tempo).
    fn prepare(&mut self, _sample_rate: f32, _max_block: usize, _channels: usize) {}
    fn reset(&mut self) {}
    fn process(&mut self, _io: &mut [Vec<f32>], _frames: usize) {}
    fn set_param(&mut self, id: &str, value: f32) -> bool {
        self.b.set_param(id, value);
        self.a.set_param(id, value)
    }
    fn param(&self, id: &str) -> Option<f32> {
        self.a.param(id)
    }
    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        let (here, other) = self.of(note);
        here.note_on(offset, note, velocity);
        other.struck_elsewhere(offset, note, None);
    }
    fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, variant: u8) {
        let (here, other) = self.of(note);
        here.note_on_variant(offset, note, velocity, variant);
        other.struck_elsewhere(offset, note, Some(variant));
    }
    fn note_off(&mut self, offset: usize, note: u8) {
        self.a.note_off(offset, note);
        self.b.note_off(offset, note);
    }
    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        self.a.midi(offset, msg);
        self.b.midi(offset, msg);
    }
    fn slide(&mut self, offset: usize, semitones: f32) -> bool {
        let b = self.b.slide(offset, semitones);
        self.a.slide(offset, semitones) || b
    }
    fn all_notes_off(&mut self) {
        self.a.all_notes_off();
        self.b.all_notes_off();
    }
}

/// Plays chain b's instance for the block (its events are in it already) into its own buffer.
/// True when it failed (see [`contain_failure`]).
pub(crate) fn render(b: &mut ChainB, blk: Block) -> bool {
    let Some(i) = b.instrument.as_mut().filter(|i| !i.failed) else { return false };
    i.plugin.process(&mut b.buf, blk.frames);
    contain_failure(i, &mut b.buf, blk.frames)
}
