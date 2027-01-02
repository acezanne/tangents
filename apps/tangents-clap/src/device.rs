//! A plugin without CLAP: what both of a host's threads share, and the device itself.
//!
//! A host talks to a plugin from two threads at once: its main thread asks for parameter values,
//! keeps and brings back settings; its audio thread plays. So a plugin is in two parts.
//! - [`Shared`]: every parameter's value, readable and writable from either thread without
//!   waiting. A value written here by the main thread is marked, and the audio thread hands the
//!   marked ones to the device at the start of its next block ([`Engine::catch_up`]).
//! - [`Engine`]: the device and its buffers, the audio thread's alone (and the main thread's
//!   only while the host says nothing plays: when it activates the plugin).
//!
//! The plugin's window is a third party (see `crate::window`): it sets values as the main thread
//! does, and what else it does (takes hold of a parameter, lets it go, strikes the plate) it
//! queues in [`Shared`] as [`Did`], for the audio thread to act on and to tell the host.
//!
//! Nothing here allocates or waits once [`Engine::activate`] has run.

use crate::kinds::Kind;
use crate::{params, state};
use soundcraft_dsp::{ContraptionReading, ParamInfo, Plugin, PluginInfo, Transport};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// The channels a device is run with: stereo.
pub const CHANNELS: usize = 2;

/// A parameter the host is shown.
#[derive(Debug)]
pub struct Shown {
    pub info: &'static ParamInfo,
    /// Its place in the device's table.
    at: usize,
    /// Its number to the host.
    pub id: u32,
}

/// Something the plugin's window did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    /// Took hold of the parameter the host knows by `id` (`true`) or let it go: what it sets
    /// in between is one gesture.
    Hold { id: u32, held: bool },
    /// Set that parameter to this (as the host counts it). The device is told another way (as
    /// by [`Shared::set`]); this is for the host to hear of.
    Value { id: u32, value: f64 },
    /// A controller message for the device.
    Control { controller: u8, value: u8 },
}

/// How many of the window's doings wait at most for the audio thread; more are dropped.
const WAITING: usize = 1024;

/// The window's doings on their way to the audio thread: one thread puts in, one takes out,
/// neither ever waits.
struct Queue {
    /// Each as [`Queue::pack`] writes it.
    slots: Box<[AtomicU64]>,
    /// How many were ever put in and taken out.
    put: AtomicUsize,
    taken: AtomicUsize,
    /// Held by whoever is taking out or putting in, so that a second one at the same end leaves
    /// it instead of racing the first.
    taking: AtomicBool,
    putting: AtomicBool,
}

impl Queue {
    fn new() -> Queue {
        Queue {
            slots: (0..WAITING).map(|_| AtomicU64::new(0)).collect(),
            put: AtomicUsize::new(0),
            taken: AtomicUsize::new(0),
            taking: AtomicBool::new(false),
            putting: AtomicBool::new(false),
        }
    }

    /// What it is (8 bits), its parameter's place in the device's table or its controller (24)
    /// and its value's bits (32).
    fn pack(what: u64, which: usize, bits: u32) -> u64 {
        what << 56 | (which as u64 & 0xFF_FFFF) << 32 | u64::from(bits)
    }

    /// `false`: full (or another thread is putting in), and `packed` was dropped.
    fn put(&self, packed: u64) -> bool {
        if self.putting.swap(true, Ordering::Acquire) {
            return false;
        }
        let put = self.put.load(Ordering::Relaxed);
        let room = put.wrapping_sub(self.taken.load(Ordering::Acquire)) < self.slots.len();
        if room && let Some(slot) = self.slots.get(put % self.slots.len()) {
            slot.store(packed, Ordering::Relaxed);
            self.put.store(put.wrapping_add(1), Ordering::Release);
        }
        self.putting.store(false, Ordering::Release);
        room
    }

    /// Takes out all that waits, in order (nothing if another thread is at it).
    fn take(&self, mut each: impl FnMut(u64)) {
        if self.taking.swap(true, Ordering::Acquire) {
            return;
        }
        let put = self.put.load(Ordering::Acquire);
        let mut taken = self.taken.load(Ordering::Relaxed);
        while taken != put {
            if let Some(slot) = self.slots.get(taken % self.slots.len()) {
                each(slot.load(Ordering::Relaxed));
            }
            taken = taken.wrapping_add(1);
        }
        self.taken.store(taken, Ordering::Release);
        self.taking.store(false, Ordering::Release);
    }
}

/// What both threads see of a plugin.
pub struct Shared {
    pub kind: &'static Kind,
    info: &'static PluginInfo,
    shown: Vec<Shown>,
    /// Every parameter of the device (shown or not) by its place in the table: the bits of its value.
    values: Box<[AtomicU32]>,
    /// Which of them the device has not been told yet, and whether any.
    fresh: Box<[AtomicBool]>,
    any_fresh: AtomicBool,
    /// How long the device rings on, in samples, as of its last block.
    tail: AtomicU32,
    /// What the window did that the audio thread has not acted on yet.
    did: Queue,
    /// What the device was last seen to do, for the window's picture (the audio thread writes
    /// it only when nobody is reading: it never waits).
    seen: Mutex<Option<ContraptionReading>>,
    /// The last of what it played, thinned out ([`WAVE_EVERY`]), for the window's line: the
    /// bits of each value, and how many have been written in all.
    wave: Box<[AtomicU32]>,
    waved: AtomicUsize,
}

/// How many values of its sound the window is given, and every which frame is one of them
/// (a thirtieth of a second or so in all: a look, not a measurement).
pub const WAVE: usize = 256;
const WAVE_EVERY: usize = 6;

impl Shared {
    /// A plugin of `kind` at its defaults (`None` if there is no such device).
    pub fn new(kind: &'static Kind) -> Option<Shared> {
        let info = soundcraft_dsp::plugin_info(kind.device)?;
        let shown = info
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| !kind.left_out.contains(&p.id))
            .map(|(at, info)| Shown { info, at, id: params::host_id(info.id) })
            .collect();
        Some(Shared {
            kind,
            info,
            shown,
            values: info.params.iter().map(|p| AtomicU32::new(p.default.to_bits())).collect(),
            fresh: info.params.iter().map(|_| AtomicBool::new(false)).collect(),
            any_fresh: AtomicBool::new(false),
            tail: AtomicU32::new(0),
            did: Queue::new(),
            seen: Mutex::new(None),
            wave: (0..WAVE).map(|_| AtomicU32::new(0)).collect(),
            waved: AtomicUsize::new(0),
        })
    }

    /// The parameters the host is shown, in the device's order.
    pub fn shown(&self) -> &[Shown] {
        &self.shown
    }

    /// The shown parameter the host knows by `id`.
    pub fn find(&self, id: u32) -> Option<&Shown> {
        self.shown.iter().find(|s| s.id == id)
    }

    fn at(&self, at: usize) -> f32 {
        self.values.get(at).map_or(0.0, |v| f32::from_bits(v.load(Ordering::Relaxed)))
    }

    /// Keeps `value` (the device's own) for the parameter at `at`, for the device to be told.
    fn keep(&self, at: usize, value: f32) {
        if let (Some(v), Some(f)) = (self.values.get(at), self.fresh.get(at)) {
            v.store(value.to_bits(), Ordering::Relaxed);
            f.store(true, Ordering::Release);
            self.any_fresh.store(true, Ordering::Release);
        }
    }

    /// The parameter's value, as the host counts it.
    pub fn value(&self, shown: &Shown) -> f64 {
        params::to_host(shown.info, self.at(shown.at))
    }

    /// Sets the parameter to the host's `value` from any thread; the device hears of it at its
    /// next block.
    pub fn set(&self, shown: &Shown, value: f64) {
        self.keep(shown.at, params::from_host(shown.info, value));
    }

    /// The plugin's settings, for the host to keep.
    pub fn save(&self) -> Vec<u8> {
        state::write(self.info.id, self.info.params.iter().enumerate().map(|(at, p)| (p.id, self.at(at))))
    }

    /// Brings back settings from [`Shared::save`]: every parameter they name, the others at their
    /// defaults. `false` (and nothing changed) if `data` is not this device's settings.
    pub fn load(&self, data: &[u8]) -> bool {
        let Some(said) = state::read(self.info.id, data) else {
            return false;
        };
        for (at, p) in self.info.params.iter().enumerate() {
            let value = said.iter().rev().find(|(id, _)| *id == p.id).map_or(p.default, |(_, v)| *v);
            self.keep(at, p.clamp(value));
        }
        true
    }

    /// How long the device rings on after its input stops, in samples.
    pub fn tail(&self) -> u32 {
        self.tail.load(Ordering::Relaxed)
    }

    // ---- the window's side ----

    /// Where the device's parameter `id` is in its table.
    fn place(&self, id: &str) -> Option<usize> {
        self.info.params.iter().position(|p| p.id == id)
    }

    /// The device's parameter `id` as it is now, in the device's own units (shown to the host or
    /// not; 0 if there is none such).
    pub fn hand_value(&self, id: &str) -> f32 {
        self.place(id).map_or(0.0, |at| self.at(at))
    }

    /// The window sets the device's parameter `id` (in the device's own units): the device hears
    /// of it at its next block, and so does the host if it is shown the parameter.
    pub fn hand_set(&self, id: &str, value: f32) {
        let Some((at, p)) = self.place(id).and_then(|at| Some((at, self.info.params.get(at)?))) else {
            return;
        };
        let value = p.clamp(value);
        self.keep(at, value);
        if self.shown.iter().any(|s| s.at == at) {
            self.did.put(Queue::pack(VALUE, at, value.to_bits()));
        }
    }

    /// The window takes hold of the device's parameter `id`, or lets it go.
    pub fn hand_hold(&self, id: &str, held: bool) {
        if let Some(at) = self.place(id).filter(|at| self.shown.iter().any(|s| s.at == *at)) {
            self.did.put(Queue::pack(HOLD, at, u32::from(held)));
        }
    }

    /// The window sends the device a controller message.
    pub fn hand_control(&self, controller: u8, value: u8) {
        self.did.put(Queue::pack(CONTROL, usize::from(controller & 0x7F), u32::from(value & 0x7F)));
    }

    /// What the device was last seen to do (none: it has not played yet).
    /// The last [`WAVE`] values of what it played, oldest first.
    pub fn wave(&self, into: &mut Vec<f32>) {
        let at = self.waved.load(Ordering::Relaxed);
        into.clear();
        into.extend((0..WAVE).map(|i| f32::from_bits(self.wave[(at + i) % WAVE].load(Ordering::Relaxed))));
    }

    /// What the device was last seen to do (none: it has not played yet).
    pub fn seen(&self) -> Option<ContraptionReading> {
        self.seen.lock().ok().and_then(|seen| *seen)
    }

    /// Takes all the window did since the last call, in order. For one thread at a time: the
    /// audio thread as it plays, or whichever thread the host flushes parameters on while
    /// nothing plays.
    pub fn did(&self, mut each: impl FnMut(Did)) {
        self.did.take(|packed| {
            let which = (packed >> 32 & 0xFF_FFFF) as usize;
            let bits = packed as u32;
            let shown = || self.shown.iter().find(|s| s.at == which);
            let did = match packed >> 56 {
                HOLD => shown().map(|s| Did::Hold { id: s.id, held: bits != 0 }),
                VALUE => shown().map(|s| Did::Value { id: s.id, value: params::to_host(s.info, f32::from_bits(bits)) }),
                _ => Some(Did::Control { controller: which as u8 & 0x7F, value: bits as u8 & 0x7F }),
            };
            if let Some(did) = did {
                each(did);
            }
        });
    }
}

/// What a queued doing is (see [`Queue::pack`]).
const HOLD: u64 = 1;
const VALUE: u64 = 2;
const CONTROL: u64 = 3;

/// The device itself, and the buffers it plays in.
pub struct Engine {
    device: Box<dyn Plugin>,
    io: Vec<Vec<f32>>,
    /// How many frames of the next block go by before one is taken for the window's line.
    wave_skip: usize,
    sample_rate: f64,
}

impl Engine {
    /// The device of `shared`'s kind (`None` if there is none), not yet ready to play.
    pub fn new(shared: &Shared) -> Option<Engine> {
        Some(Engine { device: soundcraft_dsp::create(shared.kind.device)?, io: vec![Vec::new(); CHANNELS], wave_skip: 0, sample_rate: 0.0 })
    }

    /// Makes it ready to play at `sample_rate`, blocks of up to `most` frames at a time, with
    /// every parameter as `shared` has it. May allocate: only while nothing plays.
    pub fn activate(&mut self, shared: &Shared, sample_rate: f64, most: usize) {
        shared.any_fresh.store(false, Ordering::Release);
        for ((at, p), fresh) in shared.info.params.iter().enumerate().zip(shared.fresh.iter()) {
            fresh.store(false, Ordering::Release);
            self.device.set_param(p.id, shared.at(at));
        }
        for channel in &mut self.io {
            channel.clear();
            channel.resize(most.max(1), 0.0);
        }
        self.sample_rate = sample_rate;
        self.device.prepare(sample_rate as f32, most.max(1), CHANNELS);
        self.device.reset();
        shared.tail.store(tail_of(self.device.as_ref()), Ordering::Relaxed);
    }

    /// Silences what rings and forgets what is held.
    pub fn reset(&mut self) {
        self.device.all_notes_off();
        self.device.reset();
    }

    /// Tells the device the values another thread has set since the last block.
    pub fn catch_up(&mut self, shared: &Shared) {
        if !shared.any_fresh.swap(false, Ordering::AcqRel) {
            return;
        }
        for ((at, p), fresh) in shared.info.params.iter().enumerate().zip(shared.fresh.iter()) {
            if fresh.swap(false, Ordering::AcqRel) {
                self.device.set_param(p.id, shared.at(at));
            }
        }
    }

    /// Sets a parameter to the host's `value`, here and now (the audio thread's own way).
    pub fn set(&mut self, shared: &Shared, shown: &Shown, value: f64) {
        let value = params::from_host(shown.info, value);
        if let Some(v) = shared.values.get(shown.at) {
            v.store(value.to_bits(), Ordering::Relaxed);
        }
        self.device.set_param(shown.info.id, value);
    }

    /// A note struck `offset` frames into the next block (`velocity` 0 lets it go).
    pub fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.device.note_on(offset, note.min(127), velocity.min(127));
    }

    pub fn note_off(&mut self, offset: usize, note: u8) {
        self.device.note_off(offset, note.min(127));
    }

    /// A MIDI channel message `offset` frames into the next block: notes as notes, the rest (a
    /// controller, the pitch wheel) as it is.
    pub fn midi(&mut self, offset: usize, message: [u8; 3]) {
        let [status, note, velocity] = message;
        match status & 0xF0 {
            0x90 if velocity > 0 => self.note_on(offset, note, velocity),
            0x80 | 0x90 => self.note_off(offset, note),
            0xA0..=0xE0 => self.device.midi(offset, message),
            _ => {}
        }
    }

    /// The most frames one [`Engine::render`] takes.
    pub fn most(&self) -> usize {
        self.io.first().map_or(0, Vec::len)
    }

    /// The buffers of the next block, a channel each: the sound coming in is put here (silence
    /// for an instrument), and what the device made of it is here after [`Engine::render`].
    pub fn io(&mut self) -> &mut [Vec<f32>] {
        &mut self.io
    }

    /// The next block begins `after` frames after where the host says its `song` is.
    pub fn transport(&mut self, song: &Transport, after: usize) {
        let on = if song.playing && self.sample_rate > 0.0 { after as f64 / self.sample_rate * song.tempo / 60.0 } else { 0.0 };
        self.device.set_transport(&Transport { quarters: song.quarters + on, ..*song });
    }

    /// Plays `frames` frames (at most [`Engine::most`]) of [`Engine::io`] in place.
    pub fn render(&mut self, shared: &Shared, frames: usize) {
        let frames = frames.min(self.most());
        self.device.process(&mut self.io, frames);
        shared.tail.store(tail_of(self.device.as_ref()), Ordering::Relaxed);
        if let Ok(mut seen) = shared.seen.try_lock() {
            *seen = self.device.contraption_reading();
        }
        let mut at = shared.waved.load(Ordering::Relaxed);
        let channels = self.io.len().max(1) as f32;
        for frame in (0..frames).skip(self.wave_skip).step_by(WAVE_EVERY) {
            let sum: f32 = self.io.iter().filter_map(|c| c.get(frame)).sum();
            shared.wave[at % WAVE].store((sum / channels).to_bits(), Ordering::Relaxed);
            at = at.wrapping_add(1);
        }
        shared.waved.store(at, Ordering::Relaxed);
        // (The next block goes on where this one's every-so-many left off.)
        self.wave_skip = (self.wave_skip + WAVE_EVERY - frames % WAVE_EVERY) % WAVE_EVERY;
    }
}

fn tail_of(device: &dyn Plugin) -> u32 {
    u32::try_from(device.tail_samples()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::KINDS;

    const FX: &Kind = &KINDS[0];
    const INSTRUMENT: &Kind = &KINDS[1];
    const BLOCK: usize = 256;

    fn ready(kind: &'static Kind) -> (Shared, Engine) {
        let shared = Shared::new(kind).unwrap();
        let mut engine = Engine::new(&shared).unwrap();
        engine.activate(&shared, 48_000.0, BLOCK);
        (shared, engine)
    }

    /// Plays `blocks` blocks with `input` in every frame coming in, and says how loud it got.
    fn play(shared: &Shared, engine: &mut Engine, blocks: usize, input: f32) -> f32 {
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            engine.catch_up(shared);
            for channel in engine.io() {
                channel.fill(input);
            }
            engine.render(shared, BLOCK);
            peak = engine.io().iter().flatten().fold(peak, |p, x| p.max(x.abs()));
        }
        peak
    }

    fn shown<'a>(shared: &'a Shared, id: &str) -> &'a Shown {
        shared.find(params::host_id(id)).unwrap_or_else(|| panic!("{id} is not shown"))
    }

    #[test]
    fn the_instrument_is_silent_until_a_note_strikes_it() {
        let (shared, mut engine) = ready(INSTRUMENT);
        assert_eq!(play(&shared, &mut engine, 4, 0.0), 0.0);
        engine.note_on(10, 60, 100);
        assert!(play(&shared, &mut engine, 8, 0.0) > 1e-4);
        assert!(shared.tail() > 0);
    }

    #[test]
    fn the_effect_rings_on_after_its_input_and_is_struck_by_notes_too() {
        let (shared, mut engine) = ready(FX);
        // All plate, none of the sound itself.
        shared.set(shown(&shared, "mix"), 100.0);
        assert!(play(&shared, &mut engine, 8, 0.25) > 1e-4);
        assert!(play(&shared, &mut engine, 2, 0.0) > 1e-6, "the plate rings on");
        engine.reset();
        assert_eq!(play(&shared, &mut engine, 2, 0.0), 0.0, "a reset silences it");
        engine.midi(0, [0x90, 64, 100]);
        assert!(play(&shared, &mut engine, 8, 0.0) > 1e-4);
    }

    #[test]
    fn a_value_set_from_the_other_thread_reaches_the_device_at_the_next_block() {
        let (shared, mut engine) = ready(FX);
        let level = shown(&shared, "level");
        // All plate: its level is all that changes how loud it is, once it has settled.
        shared.set(shown(&shared, "mix"), 100.0);
        play(&shared, &mut engine, 60, 0.25);
        let before = play(&shared, &mut engine, 20, 0.25);
        shared.set(level, -24.0);
        assert_eq!(shared.value(level), -24.0, "the host reads it back at once");
        play(&shared, &mut engine, 60, 0.25);
        let after = play(&shared, &mut engine, 20, 0.25);
        assert!(before > 1e-4 && after < before * 0.5, "{after} after, {before} before");
    }

    #[test]
    fn the_instrument_shows_no_tracks_and_nothing_of_a_sound_coming_in() {
        let instrument = Shared::new(INSTRUMENT).unwrap();
        let fx = Shared::new(FX).unwrap();
        let ids = |s: &Shared| s.shown().iter().map(|p| p.info.id).collect::<Vec<_>>();
        for gone in ["source", "note", "knocks1", "mix", "drive", "shake_x"] {
            assert!(!ids(&instrument).contains(&gone), "{gone}");
        }
        assert!(ids(&fx).contains(&"mix") && ids(&fx).contains(&"drive") && !ids(&fx).contains(&"source"));
        assert!(ids(&instrument).contains(&"material") && ids(&instrument).len() < ids(&fx).len());
    }

    #[test]
    fn settings_kept_are_the_settings_brought_back() {
        let (a, _) = ready(FX);
        a.set(shown(&a, "material"), 3.0);
        a.set(shown(&a, "springs"), 0.9);
        a.set(shown(&a, "width"), 0.25);
        let kept = a.save();
        let (b, _) = ready(FX);
        // Something the settings must put back to its default.
        b.set(shown(&b, "damping"), 0.9);
        assert!(b.load(&kept));
        for (pa, pb) in a.shown().iter().zip(b.shown()) {
            assert_eq!(a.value(pa), b.value(pb), "{}", pa.info.id);
        }
        // The instrument is the same device: the effect's settings are its own.
        let (c, _) = ready(INSTRUMENT);
        assert!(c.load(&kept));
        assert_eq!(c.value(shown(&c, "material")), 3.0);
    }

    #[test]
    fn settings_that_are_not_its_own_change_nothing() {
        let (shared, _) = ready(FX);
        shared.set(shown(&shared, "width"), 0.25);
        for junk in [&b""[..], b"tangents-clap 1\ntg-other\nwidth 1\n", b"\x00\x01\x02"] {
            assert!(!shared.load(junk));
        }
        assert_eq!(shared.value(shown(&shared, "width")), 0.25);
        // A value out of range, or not a number, is brought into range.
        assert!(shared.load(b"tangents-clap 1\ntg-plate\nwidth 99\nlevel NaN\nmaterial 1e9\n"));
        assert_eq!(shared.value(shown(&shared, "width")), 1.0);
        assert_eq!(shared.value(shown(&shared, "level")), 0.0);
        let material = shown(&shared, "material");
        assert_eq!(shared.value(material) as usize, material.info.choices.len() - 1);
    }

    #[test]
    fn what_the_window_does_reaches_the_device_and_is_told_in_order() {
        let (shared, mut engine) = ready(FX);
        shared.hand_hold("size", true);
        shared.hand_set("size", 1e9);
        shared.hand_hold("size", false);
        // (Not shown to the host: set, and nothing to tell.)
        shared.hand_set("note", 3.0);
        shared.hand_hold("note", true);
        let size = shown(&shared, "size");
        let most = params::range(size.info).1;
        let mut told = Vec::new();
        shared.did(|did| told.push(did));
        assert_eq!(told, [Did::Hold { id: size.id, held: true }, Did::Value { id: size.id, value: most }, Did::Hold { id: size.id, held: false }]);
        assert_eq!(shared.value(size), most, "kept within its range");
        assert_eq!(shared.hand_value("note"), 3.0);
        shared.did(|did| panic!("taken once only: {did:?}"));
        play(&shared, &mut engine, 1, 0.0);
        assert_eq!(shared.seen().map(|seen| seen.exciters[0].0), Some(0), "the window sees what the device does");
    }

    #[test]
    fn more_than_the_queue_holds_is_dropped_and_what_follows_still_arrives() {
        let (shared, _engine) = ready(FX);
        for n in 0..WAITING + 10 {
            shared.hand_control(7, (n % 128) as u8);
        }
        let mut count = 0;
        shared.did(|_| count += 1);
        assert_eq!(count, WAITING);
        shared.hand_control(9, 1);
        let mut told = Vec::new();
        shared.did(|did| told.push(did));
        assert_eq!(told, [Did::Control { controller: 9, value: 1 }]);
    }
}
