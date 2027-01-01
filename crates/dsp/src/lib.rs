#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
//! SoundCraft DSP.
//!
//! Realtime plugins (EQ, dynamics, reverb, delay, modulation, harmonic, pitch, utilities and three
//! instruments), metering (peak, RMS, ITU-R BS.1770 loudness), spectrum analysis and offline
//! AudioSuite-style whole-buffer processing.
//!
//! Every algorithm here is an original implementation of textbook DSP (RBJ cookbook biquads,
//! feed-forward log-domain dynamics, feedback-delay-network reverbs, WSOLA, windowed-sinc
//! resampling). Plugins never panic on any parameter value: NaN falls back to the default and
//! infinities clamp to the range. `Plugin::process` never allocates; buffers are sized in
//! `Plugin::prepare`.
//!
//! Audio is planar `f32`: `io[channel][frame]`.

pub mod biquad;
pub mod meter;
pub mod offline;
mod osc;
pub mod pan;
mod params;
pub mod pitch_detect;
pub mod plugins;
pub mod scales;
pub mod spectrum;
mod util;

pub use offline::FadeShape;
pub use osc::Waveform;
pub use plugins::basics::{BasicsReading, SendPath};
pub use plugins::brick::BrickReading;
pub use plugins::chop::ChopReading;
pub use plugins::contraption::ContraptionReading;
pub use plugins::dub::DubReading;
pub use plugins::duck::DuckReading;
pub use plugins::eq::{eq1_response, eq7_response};
pub use plugins::stack::AmpReading;
pub use plugins::tune::TuneReading;

use std::sync::Arc;

/// Plugin category, used to group the insert menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Category {
    Eq,
    Dynamics,
    PitchShift,
    Reverb,
    Delay,
    Modulation,
    Harmonic,
    Dither,
    Instrument,
    Other,
}

/// Display unit of a parameter.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub enum Unit {
    None,
    Db,
    Hz,
    Ms,
    Percent,
    Ratio,
    Semitones,
    Cents,
    Seconds,
    Toggle,
    Choice,
}

/// How a control maps its 0..1 travel onto the parameter range.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub enum Taper {
    Linear,
    Log,
}

/// Static description of one plugin parameter.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ParamInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: Unit,
    pub taper: Taper,
    /// Labels for `Unit::Choice` parameters (value is the index).
    pub choices: &'static [&'static str],
}

impl ParamInfo {
    /// Clamps any value (including NaN/inf) into this parameter's legal range.
    /// NaN becomes the default; toggles and choices round to whole numbers.
    pub fn clamp(&self, value: f32) -> f32 {
        let v = if value.is_nan() { self.default } else { value };
        let v = v.clamp(self.min, self.max);
        match self.unit {
            Unit::Toggle | Unit::Choice => v.round().clamp(self.min, self.max),
            _ => v,
        }
    }

    /// Maps a value to 0..1 control travel honoring the taper.
    pub fn to_normalized(&self, value: f32) -> f32 {
        let v = self.clamp(value);
        let span = self.max - self.min;
        if span <= 0.0 {
            return 0.0;
        }
        match self.taper {
            Taper::Log if self.min > 0.0 => ((v / self.min).ln() / (self.max / self.min).ln()).clamp(0.0, 1.0),
            _ => ((v - self.min) / span).clamp(0.0, 1.0),
        }
    }

    /// Maps 0..1 control travel back to a value honoring the taper.
    pub fn from_normalized(&self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let v = match self.taper {
            Taper::Log if self.min > 0.0 => self.min * (self.max / self.min).powf(t),
            _ => self.min + (self.max - self.min) * t,
        };
        self.clamp(v)
    }

    /// Human-readable label for a value (choice label, On/Off, or number with unit).
    pub fn format(&self, value: f32) -> String {
        let v = self.clamp(value);
        match self.unit {
            Unit::Choice => self.choices.get(v as usize).map(|s| (*s).to_string()).unwrap_or_else(|| format!("{v}")),
            Unit::Toggle => if v >= 0.5 { "On" } else { "Off" }.to_string(),
            Unit::Db => {
                if v <= -95.9 {
                    "-inf dB".to_string()
                } else {
                    format!("{v:.1} dB")
                }
            }
            Unit::Hz => {
                if v >= 1000.0 {
                    format!("{:.2} kHz", v / 1000.0)
                } else {
                    format!("{v:.1} Hz")
                }
            }
            Unit::Ms => format!("{v:.1} ms"),
            // (A range of a few percent is no use in whole ones.)
            Unit::Percent if self.max - self.min <= 10.0 => format!("{v:.2}%"),
            Unit::Percent => format!("{v:.0}%"),
            Unit::Ratio => format!("{v:.1}:1"),
            Unit::Semitones => format!("{v:.0} st"),
            Unit::Cents => format!("{v:.0} ct"),
            Unit::Seconds => format!("{v:.2} s"),
            Unit::None => format!("{v:.2}"),
        }
    }
}

/// Static description of a plugin.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PluginInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// At most 8 characters, for insert slots.
    pub short_name: &'static str,
    pub category: Category,
    pub params: &'static [ParamInfo],
    pub is_instrument: bool,
    /// Usable as an offline (AudioSuite-style) process.
    pub audiosuite: bool,
}

impl PluginInfo {
    /// Looks up a parameter description by id.
    pub fn param(&self, id: &str) -> Option<&'static ParamInfo> {
        self.params.iter().find(|p| p.id == id)
    }
}

/// The host's transport at the start of a block, for tempo-synced plugins.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Transport {
    pub playing: bool,
    pub recording: bool,
    /// Quarter notes per minute.
    pub tempo: f64,
    pub numerator: u32,
    pub denominator: u32,
    /// Timeline position.
    pub samples: i64,
    pub seconds: f64,
    pub quarters: f64,
    /// Start of the current bar, in quarter notes, and its number (0 for the first bar).
    pub bar_start: f64,
    pub bar: i64,
    /// The project's key here (tangents fork): root pitch class and scale bits (bit `i`: `i`
    /// semitones above the root, see [`scales`]). None when the session has no key signature.
    pub key: Option<(u8, u16)>,
}

/// A realtime audio processor or instrument.
///
/// Contract: `process` never allocates or panics. It processes `min(frames, io[c].len())` frames
/// of at most the channel count given to `prepare`; extra channels are left untouched.
/// Instruments replace the buffer contents with their output.
pub trait Plugin: Send {
    fn info(&self) -> &'static PluginInfo;
    fn prepare(&mut self, sample_rate: f32, max_block: usize, channels: usize);
    /// The plugin renders offline (a bounce: faster or slower than realtime, no deadline) rather
    /// than in realtime. Hosted plugins pass it on (VST3 `processMode`, CLAP `clap.render`): some
    /// use better algorithms then, or wait for what they load instead of playing on without it.
    /// Called before `prepare`; plugins are realtime until told otherwise.
    fn set_offline(&mut self, _offline: bool) {}
    fn reset(&mut self);
    /// Sets a parameter (clamped into range; NaN becomes the default). `false` if `id` is unknown.
    fn set_param(&mut self, id: &str, value: f32) -> bool;
    fn param(&self, id: &str) -> Option<f32>;
    /// In-place processing of `channels` planar buffers each `frames` long.
    fn process(&mut self, io: &mut [Vec<f32>], frames: usize);
    /// Processing latency in samples (for delay compensation).
    fn latency(&self) -> usize {
        0
    }
    /// Main-thread time between blocks, for hosted plugins: runs the callbacks the plugin asked
    /// for, restarts it when it asked to, and reads its latency again (some plugins only know it
    /// once they have processed). Offline renders call it after every block; the realtime audio
    /// thread never does.
    ///
    /// For implementors: it runs between two `process` calls, on the thread that owns the instance,
    /// so it may allocate, block and re-activate the plugin, and it may change what `latency()`
    /// reports; callers read `latency()` again afterwards.
    fn idle(&mut self) {}
    /// How long the output keeps ringing after the input stops, in samples.
    fn tail_samples(&self) -> usize {
        0
    }
    /// tg-brick's meters (none for every other plugin). Read on the audio thread after
    /// `process`; copying it never allocates.
    fn brick_reading(&self) -> Option<BrickReading> {
        None
    }
    /// tg-tune's pitches (none for every other plugin), read like [`Plugin::brick_reading`].
    fn tune_reading(&self) -> Option<TuneReading> {
        None
    }
    /// tg-dub's tape (none for every other plugin), read like [`Plugin::brick_reading`].
    fn dub_reading(&self) -> Option<DubReading> {
        None
    }
    /// tg-duck's envelope (none for every other plugin), read like [`Plugin::brick_reading`].
    fn duck_reading(&self) -> Option<DuckReading> {
        None
    }
    /// tg-chop's state (none for every other plugin), read like [`Plugin::brick_reading`].
    fn chop_reading(&self) -> Option<ChopReading> {
        None
    }
    /// tg-basics' compressor (none for every other plugin), read like [`Plugin::brick_reading`].
    fn basics_reading(&self) -> Option<BasicsReading> {
        None
    }
    /// tg-basics' send path (tangents fork; none for every other plugin): its tap, level and
    /// whether its send instance has anything to do. Read by the mixer each block, after the
    /// insert's parameters were applied.
    fn send_path(&self) -> Option<SendPath> {
        None
    }
    /// tg-basics' send instance on a copy of the channel's signal that feeds its sends (tangents
    /// fork; nothing for every other plugin). Zero latency, as the channel instance.
    fn process_send(&mut self, _io: &mut [Vec<f32>], _frames: usize) {}
    /// tg-stack's tuner (none for every other plugin, and none while it does not track),
    /// read like [`Plugin::brick_reading`].
    fn amp_reading(&self) -> Option<AmpReading> {
        None
    }
    /// Gain reduction in dB for metering (a non-negative amount); 0 for non-dynamics plugins.
    fn gain_reduction_db(&self) -> f32 {
        0.0
    }
    /// The transport for the next block, given before `process`.
    fn set_transport(&mut self, _transport: &Transport) {}
    /// Instruments: note events at sample offsets within the next block.
    fn note_on(&mut self, _offset: usize, _note: u8, _velocity: u8) {}
    /// A note-on that names a sound variation (0: the default). Only the Drum Sampler's custom
    /// kits have variations; every other instrument plays it as [`Plugin::note_on`].
    fn note_on_variant(&mut self, offset: usize, note: u8, velocity: u8, _variant: u8) {
        self.note_on(offset, note, velocity);
    }
    /// tangents fork: a drum hit at sample `offset` of the next block is played by another instance
    /// of this same kit (a drum track split over two effect chains, see
    /// `soundcraft_mix::drum_chains`). Nothing is struck here, but what the hit cuts short sounds
    /// on here no more than on one instance: the pad's last hit, and by a closed hat the open one.
    /// `variant`: the variation the hit names, if it does. Only the drum devices listen.
    fn struck_elsewhere(&mut self, _offset: usize, _note: u8, _variant: Option<u8>) {}
    /// A hit of the instrument's *key* track at a sample offset within the next block (some
    /// arrive early, up to tg-duck's lookahead): what tg-noise ducks on. Never one of the
    /// instrument's own notes (those are [`Plugin::note_on`]); every other plugin ignores it.
    fn key_on(&mut self, _offset: usize, _note: u8, _velocity: u8) {}
    /// Whether the instrument wants a key feed (its `source` and `note` parameters name the
    /// track and pitch, as tg-duck's do): the host then hands it that track's hits as
    /// [`Plugin::key_on`].
    fn wants_key(&self) -> bool {
        false
    }
    /// The key's schedule jumped or its source changed: the hits told and not yet struck are void.
    fn key_reset(&mut self) {}
    /// A knock kept as a note (tangents fork, see `plugins::contraption`), at a sample offset within the
    /// next block or a little after it: `from` is which of the device's knocks tracks has it
    /// ([`plugins::contraption::KNOCKS`]). Only contraptions listen.
    fn knock_on(&mut self, _offset: usize, _from: usize, _note: u8, _velocity: u8) {}
    /// As [`Plugin::key_reset`], for the knocks of track `from`.
    fn knock_reset(&mut self, _from: usize) {}
    /// What notes have struck of a contraption and how loud its transducer is (tangents fork; none for
    /// every other plugin), read like [`Plugin::brick_reading`].
    fn contraption_reading(&self) -> Option<ContraptionReading> {
        None
    }
    fn note_off(&mut self, _offset: usize, _note: u8) {}
    /// Instruments: any other MIDI 1.0 channel message (control change, pitch bend, pressure,
    /// program change) at a sample offset within the next block.
    fn midi(&mut self, _offset: usize, _msg: [u8; 3]) {}
    /// tangents fork: a canvas slide's pitch offset (semitones, at most [`SLIDE_SEMIS`] either
    /// way) from sample `offset` of the next block on, on top of the pitch wheel and apart from
    /// it (the wheel keeps its own range). `true` where the instrument takes it (the built-in
    /// tg-synth, tg-mid, tg-piano and tg-noise); every other plugin answers `false` and the host
    /// sends it as a pitch bend in the track's bend range instead. A note-on at the very offset
    /// of a slide plays without the instrument's glide (the slide wins).
    fn slide(&mut self, _offset: usize, _semitones: f32) -> bool {
        false
    }
    fn all_notes_off(&mut self) {}
    /// Sample-playing instruments (the Sampler): the recorded audio to play, `None` to clear it.
    /// `false` when the plugin does not play samples. Does not allocate; sounding voices stop.
    /// The previous sample is dropped here, so hosts keep their own reference to it (the
    /// session's source pool does) to keep deallocation off the audio thread.
    fn set_sample(&mut self, _sample: Option<Arc<dyn SampleSource>>) -> bool {
        false
    }
    /// The plugin's complete internal state as an opaque blob (third-party plugins), as its
    /// [`Plugin::state_reader`] reads it. `None` when the plugin has no state beyond its
    /// parameters (built-ins) or the plugin refused. May allocate: never call it in steady-state
    /// audio processing.
    fn save_state(&mut self) -> Option<Vec<u8>> {
        self.state_reader()?.save_state()
    }
    /// Restores a blob from [`Plugin::save_state`]. `false` if unsupported or the plugin rejected
    /// it (the plugin keeps working with its previous state). The data is hostile input.
    fn load_state(&mut self, _data: &[u8]) -> bool {
        false
    }
    /// Opens the plugin's own editor window (GUI). Main (UI) thread only.
    fn open_editor(&mut self) -> Result<(), String> {
        Err("no editor".into())
    }
    /// Closes the editor opened with [`Plugin::open_editor`] (no-op when none is open).
    fn close_editor(&mut self) {}
    /// A handle to this instance's editor that can be used on the UI thread while the instance
    /// itself is processing on the audio thread (`None` when the plugin has no editor). The
    /// handle stays valid after the instance is dropped (its calls then do nothing).
    fn editor(&mut self) -> Option<Box<dyn PluginEditor>> {
        None
    }
    /// Reads this instance's state from the UI thread (`None` when it has no state of its own).
    fn state_reader(&mut self) -> Option<Box<dyn PluginStateReader>> {
        None
    }
}

/// A plugin's editor (GUI), driven from the main (UI) thread. Obtained from
/// [`Plugin::editor`]; the plugin instance may meanwhile run on the audio thread (plugin formats
/// allow GUI calls on the main thread concurrently with processing on the audio thread).
pub trait PluginEditor: Send {
    /// Opens (or raises) the editor window. Main thread only; an error says why it can't.
    fn open(&mut self) -> Result<(), String>;
    /// Closes the editor window.
    fn close(&mut self);
    fn is_open(&self) -> bool;
    /// Call every UI frame while open: services the plugin's GUI requests, notices a window the
    /// user closed, and returns parameter edits made in the editor as `(param id, value)` in
    /// SoundCraft units (ids and ranges of [`PluginInfo::params`]).
    fn idle(&mut self) -> Vec<(String, f32)>;
    /// True once after the plugin said its state changed in a way its parameters don't show
    /// (CLAP `state.mark_dirty`), so the session stores the new state.
    fn state_changed(&mut self) -> bool {
        false
    }
    /// Tells the editor that a parameter changed elsewhere (generic editor, automation), so the
    /// GUI shows it. Values are in SoundCraft units.
    fn set_param(&mut self, _id: &str, _value: f32) {}
    /// The plugin's own text for a parameter value (SoundCraft units) when SoundCraft's
    /// [`ParamInfo::format`] would be wrong for it. Main thread only; `None` means "format it
    /// yourself".
    fn value_text(&mut self, _id: &str, _value: f32) -> Option<String> {
        None
    }
    /// tangents fork: the value a parameter has in the plugin now (SoundCraft units), as its
    /// window would show it. Main thread only; `None` when the plugin does not say.
    fn value(&mut self, _id: &str) -> Option<f32> {
        None
    }
    /// tangents fork: shows the editor inside a window of the host's own, in `room`, instead of
    /// in a window of its own (an open one closes first). Called again, it moves it there.
    /// Main thread only; an error says why it can't.
    fn embed(&mut self, _room: EditorRoom) -> Result<EditorFit, String> {
        Err("this plugin's editor cannot be shown inside the window".into())
    }
    /// tangents fork: whether the editor is embedded ([`PluginEditor::embed`]), shown or hidden.
    fn embedded(&self) -> bool {
        false
    }
    /// tangents fork: hides or shows an embedded editor without closing it.
    fn embed_shown(&mut self, _shown: bool) {}
    /// tangents fork: once after an embedded editor asked for a size of its own: that size.
    fn embed_wish(&mut self) -> Option<(f64, f64)> {
        None
    }
}

/// tangents fork: a place for a plugin's editor inside a window of the host's own (see
/// [`PluginEditor::embed`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorRoom {
    /// The window's view the editor becomes a child of: an `NSView*` on macOS, the window's id
    /// on X11.
    pub parent: usize,
    /// The room in that view, from its top left corner, in the view's own units (points on
    /// macOS, pixels on X11).
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// The size the editor is asked to take if it can take sizes (`None`: the one it has).
    pub want: Option<(f64, f64)>,
}

/// tangents fork: how an embedded editor sits in its [`EditorRoom`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorFit {
    /// The editor's own size now.
    pub size: (f64, f64),
    /// How much its picture is scaled to fit the room (1: not at all).
    pub scale: f64,
    /// It takes other sizes when asked.
    pub resizable: bool,
    /// It is larger than the room and could neither be resized nor scaled: its edges are cut.
    pub cut: bool,
}

/// Reads a plugin's state on the main (UI) thread while the instance processes on the audio
/// thread, as plugin formats allow. Obtained from [`Plugin::state_reader`]; closures are readers.
pub trait PluginStateReader: Send {
    /// What [`Plugin::save_state`] would return; `None` once the instance is gone.
    fn save_state(&mut self) -> Option<Vec<u8>>;
    /// Restores a state into the live instance (as [`Plugin::load_state`], from the UI thread);
    /// `false` when refused or not supported.
    fn load_state(&mut self, _data: &[u8]) -> bool {
        false
    }
}

impl<F: FnMut() -> Option<Vec<u8>> + Send> PluginStateReader for F {
    fn save_state(&mut self) -> Option<Vec<u8>> {
        self()
    }
}

/// Recorded audio a sample-playing instrument reads: planar `f32` at its own sample rate (the
/// instrument converts rates as it plays). Implementations must be cheap to read from the audio
/// thread: no locks, no I/O.
pub trait SampleSource: Send + Sync {
    /// Sample rate of the audio in Hz.
    fn sample_rate(&self) -> f32;
    fn num_channels(&self) -> usize;
    /// One channel's frames (`None` past the last channel).
    fn channel(&self, ch: usize) -> Option<&[f32]>;
    /// Frames per channel (the shortest channel, so every index below it is readable).
    fn frames(&self) -> usize {
        (0..self.num_channels()).filter_map(|c| self.channel(c)).map(<[f32]>::len).min().unwrap_or(0)
    }
}

/// A sample held in memory (tests, generated audio).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleBuffer {
    pub sample_rate: f32,
    pub channels: Vec<Vec<f32>>,
}

impl SampleSource for SampleBuffer {
    fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
    fn num_channels(&self) -> usize {
        self.channels.len()
    }
    fn channel(&self, ch: usize) -> Option<&[f32]> {
        self.channels.get(ch).map(Vec::as_slice)
    }
}

/// The plugin registry.
pub fn plugins() -> &'static [&'static PluginInfo] {
    plugins::REGISTRY
}

/// Creates a plugin by id, prepared for 48 kHz stereo with 1024-frame blocks.
/// Hosts should call `prepare` again with their real settings.
pub fn create(id: &str) -> Option<Box<dyn Plugin>> {
    let mut p = plugins::instantiate(id)?;
    p.prepare(48_000.0, 1024, 2);
    Some(p)
}

/// Looks up a plugin description by id.
pub fn plugin_info(id: &str) -> Option<&'static PluginInfo> {
    plugins::REGISTRY.iter().copied().find(|i| i.id == id)
}

/// Whether a plugin makes sound instead of processing its input (it ignores the input).
pub fn is_generator(id: &str) -> bool {
    id == "signal_generator"
}

/// Silence floor used by the dB helpers.
pub const MIN_DB: f32 = -144.0;

/// tangents fork: the controller that holds the built-in instruments' filter at a travel of its
/// cutoff while it is played live (the phone's mobile canvas): 1 to 127, dark to open; 0, or Reset
/// All Controllers, gives the filter back to the `cutoff` parameter. MIDI leaves the number free.
pub const LIVE_FILTER_CC: u8 = 102;

/// The travel (0 … 1) a [`LIVE_FILTER_CC`] value holds the cutoff at; none: the parameter's own.
pub(crate) fn live_filter(value: u8) -> Option<f32> {
    let v = value & 0x7F;
    (v > 0).then(|| f32::from(v - 1) / 126.0)
}

/// tangents fork: how far (semitones, either way) a built-in instrument follows a canvas slide
/// (see [`Plugin::slide`]); the pitch wheel keeps its own ±2.
pub const SLIDE_SEMIS: f32 = 12.0;

/// Converts decibels to linear gain. Anything at or below -144 dB (or NaN) is silence.
pub fn db_to_gain(db: f32) -> f32 {
    if db.is_nan() || db <= MIN_DB { 0.0 } else { 10f32.powf(db.min(200.0) / 20.0) }
}

/// Converts linear gain (sign ignored) to decibels, floored at -144 dB.
pub fn gain_to_db(g: f32) -> f32 {
    let a = g.abs();
    if a.is_nan() {
        return MIN_DB;
    }
    if a.is_infinite() {
        return f32::MAX;
    }
    (20.0 * a.log10()).max(MIN_DB)
}

/// MIDI note number to frequency in Hz (equal temperament, A4 = note 69 = 440 Hz).
pub fn midi_to_hz(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 69.0) / 12.0)
}

#[cfg(test)]
mod trait_default_tests {
    use super::*;

    #[test]
    fn built_ins_have_no_state_or_editor() {
        for info in plugins() {
            let mut p = create(info.id).unwrap();
            assert!(p.save_state().is_none(), "{}", info.id);
            assert!(!p.load_state(b"anything"), "{}", info.id);
            assert!(p.open_editor().is_err(), "{}", info.id);
            p.close_editor();
            assert!(p.editor().is_none(), "{}", info.id);
        }
    }

    #[test]
    fn only_the_sampler_takes_samples() {
        for info in plugins() {
            let mut p = create(info.id).unwrap();
            let s: Arc<dyn SampleSource> = Arc::new(SampleBuffer { sample_rate: 48_000.0, channels: vec![vec![0.0; 16]] });
            assert_eq!(p.set_sample(Some(s)), info.id == "sampler", "{}", info.id);
            assert_eq!(p.set_sample(None), info.id == "sampler", "{}", info.id);
        }
    }

    #[test]
    fn sample_buffer_frames_is_the_shortest_channel() {
        let s = SampleBuffer { sample_rate: 44_100.0, channels: vec![vec![0.0; 10], vec![0.0; 7]] };
        assert_eq!(s.frames(), 7);
        assert_eq!(SampleBuffer::default().frames(), 0);
    }
}
