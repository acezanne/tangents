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
//! Nothing here allocates or waits once [`Engine::activate`] has run.

use crate::kinds::Kind;
use crate::{params, state};
use soundcraft_dsp::{ParamInfo, Plugin, PluginInfo};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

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
}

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
}

/// The device itself, and the buffers it plays in.
pub struct Engine {
    device: Box<dyn Plugin>,
    io: Vec<Vec<f32>>,
}

impl Engine {
    /// The device of `shared`'s kind (`None` if there is none), not yet ready to play.
    pub fn new(shared: &Shared) -> Option<Engine> {
        Some(Engine { device: soundcraft_dsp::create(shared.kind.device)?, io: vec![Vec::new(); CHANNELS] })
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

    /// Plays `frames` frames (at most [`Engine::most`]) of [`Engine::io`] in place.
    pub fn render(&mut self, shared: &Shared, frames: usize) {
        let frames = frames.min(self.most());
        self.device.process(&mut self.io, frames);
        shared.tail.store(tail_of(self.device.as_ref()), Ordering::Relaxed);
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
}
