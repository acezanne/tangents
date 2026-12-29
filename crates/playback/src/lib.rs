//! Realtime playback through the system audio device (cpal: CoreAudio, WASAPI, ALSA/Pulse/
//! PipeWire via ALSA, JACK, WebAudio).
//!
//! The UI thread owns a [`Player`]; the audio callback owns the [`MixEngine`] and a snapshot of
//! the session (`Arc<Session>`) that the UI swaps whenever the document changes. Commands go to
//! the callback through a channel; position and meters come back through atomics and a
//! `try_lock`ed snapshot, so the callback never blocks. When no device is available the player
//! falls back to a silent clock thread so the transport, meters and automation still run.
//!
//! Surround: the device is opened with as many output channels as it offers, up to the width of
//! the session's main format. Main channels (SMPTE/WAV order) go to device channels in order; when
//! the device has fewer channels than the main mix, surround is folded down to stereo (ITU-R
//! BS.775). A mono device receives the average of the stereo channels, before output clipping.
//!
//! Plugins and threads: hosted third-party plugins (CLAP/VST3) are created, given their stored
//! state and prepared on the thread that calls [`Player::update_session`] (the UI thread), and
//! travel to the audio thread together with the session snapshot that needs them; the mix
//! engine adopts them (see `soundcraft_mix`'s crate docs). Instances the engine retires, and the
//! session snapshots the callback replaces, come back on return channels and are dropped on the UI
//! thread ([`Player::idle`]). Plugin editors are driven, and plugin states for saving read
//! ([`Player::capture_states`]), on the UI thread
//! through handles taken from each instance before it leaves ([`Player::open_editor`]).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// Whether playback goes round `range` as a loop: a range of 64 frames or less is too short,
/// and is played once.
pub fn loops(range: Range) -> bool {
    range.len() > 64
}

/// tangents fork: where playback goes round, or ends (see [`Player::set_bounds`]): all of the
/// arrangement, or a region of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The arrangement, or its region.
    pub range: Range,
    /// Round `range` as a loop; else playback ends where it ends (a playhead already past a
    /// region plays on to `whole`).
    pub looped: bool,
    /// `range` is a region: each wrap plays the same stretch again, whatever counts passes of
    /// the arrangement (longer loops, patterns, variations) staying on its pass. Set behind the
    /// playhead, the playhead goes into it on the same beat.
    pub region: bool,
    /// Where the arrangement ends.
    pub whole: Samples,
}

/// tangents fork: when blocks are heard and takes captured, on one clock.
pub mod beats;
pub mod clock;
pub mod devices;
pub mod midi;
pub mod midi_out;
pub mod record;
pub mod repeat;
// tangents fork: the latest samples of the main output.
pub mod scope;
/// tangents fork: a capture played and rendered through its mastering.
pub mod mastered;
pub mod session_rec;

pub use devices::AudioConfig;

use soundcraft_dsp::{Plugin, PluginEditor, PluginStateReader};
use soundcraft_mix::{MAX_CHANNELS, MixEngine, PreparedInstance, StripMeter, itu_stereo_fold, main_channels};
use soundcraft_model::{Session, TrackId};
use soundcraft_time::{Range, Samples};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

const BLOCK: usize = 512;

/// Room for replaced snapshots on their way back; `update_session` empties it before each send.
const OLD_SESSIONS: usize = 16;

pub use callback::AudioHealth;
/// The realtime audio thread marker lives in the mix engine, which renders every strip on the
/// marked thread itself; the cpal callbacks here set it.
pub use soundcraft_mix::{mark_audio_thread, on_audio_thread};

mod callback;
mod stream;

use callback::{AudioState, Fault, Side, take_meter_snapshot};
#[cfg(test)]
use callback::{STALL, copy_meter_snapshot};
#[cfg(not(target_arch = "wasm32"))]
use callback::{guarded_block, stalled};
#[cfg(test)]
use stream::pick_output_config;
use stream::{Opened, build_output, first_started, open_device, running_buffer, start_stream};

/// Meter values for the UI: the highest peak (and gain reduction) of every block rendered since
/// the UI last took them with [`Player::take_meters`]. The audio thread renders blocks faster than
/// the UI draws (about 94 blocks a second at 512 frames and 48 kHz against 20-60 polls), so
/// keeping only the latest block would miss most transients.
#[derive(Debug, Clone, Default)]
pub struct MeterSnapshot {
    pub tracks: HashMap<TrackId, StripMeter>,
    pub main: StripMeter,
    /// Something was written since the UI last took the values.
    fresh: bool,
}

impl MeterSnapshot {
    /// Fold one rendered block's meters in (max). Allocation-free once the tracks are known.
    fn accumulate(&mut self, main: &StripMeter, tracks: &HashMap<TrackId, StripMeter>) {
        self.main.accumulate(main);
        for (k, v) in tracks {
            match self.tracks.get_mut(k) {
                Some(d) => d.accumulate(v),
                None => {
                    self.tracks.insert(*k, v.clone());
                }
            }
        }
        self.fresh = true;
    }

    /// Start a new accumulation period, keeping every entry and its storage.
    fn reset_levels(&mut self) {
        self.main.reset_levels();
        self.tracks.values_mut().for_each(StripMeter::reset_levels);
        self.fresh = false;
    }

    /// Nothing is playing or monitored: every meter reads silence. Levels are zeroed in place,
    /// so starting again does not allocate the tracks' entries anew.
    fn silence(&mut self) {
        self.reset_levels();
        self.fresh = true;
    }

    /// Zero every level, keeping the entries and their storage: for a reader whose readings went
    /// stale because no block has arrived for a while (the device stopped calling back).
    pub fn clear_levels(&mut self) {
        self.reset_levels();
    }

    /// Drop the entries of deleted tracks.
    fn forget(&mut self, gone: &[TrackId]) {
        for id in gone {
            self.tracks.remove(id);
        }
    }
}

/// Plugin states read from the live instances: `(track, slot or INSTRUMENT_SLOT, state)`.
pub type PluginStates = Vec<(TrackId, usize, Vec<u8>)>;

/// A parameter edit made in a plugin's own editor: `(track, slot, param id, value)`.
pub type EditorEdit = (TrackId, usize, String, f32);

enum Cmd {
    /// A new snapshot plus the third-party instances it needs (created on the UI thread).
    Session(Arc<Session>, Vec<PreparedInstance>),
    /// tangents fork: a session whose tracks' inserts were put in another order, with where each
    /// track's old slots went (see [`Player::move_inserts`]): the instances move before it plays.
    SessionMoved(Arc<Session>, Vec<PreparedInstance>, Vec<(TrackId, Vec<usize>)>),
    /// Where the callback sends the snapshots it replaces (freeing one takes thousands of frees).
    OldSessions(SyncSender<Arc<Session>>),
    Input(Arc<record::InputRing>),
    Midi(Arc<midi::MidiFeed>),
    /// Muted pitches per track (tangents fork, see `soundcraft_mix::NoteMutes`).
    NoteMutes(Arc<soundcraft_mix::NoteMutes>),
    /// Swing of clip notes (tangents fork, see `soundcraft_mix::Swing`).
    Swing(Arc<soundcraft_mix::Swing>),
    /// Which track each channel of the app's own MIDI port reaches (tangents fork, see
    /// `soundcraft_mix::LiveTargets`).
    LiveTargets(Arc<soundcraft_mix::LiveTargets>),
    /// The click on or off whatever the session says (tangents fork).
    Click(Option<bool>),
    /// Tracks sent to MIDI out and tracks kept silent (tangents fork).
    MidiOut(Arc<soundcraft_mix::MidiOut>),
    /// Audio tracks running free of loop wraps (tangents fork, see `soundcraft_mix::FreeRun`).
    FreeRun(Arc<soundcraft_mix::FreeRun>),
    /// Drum tracks playing a variation (tangents fork, see `soundcraft_mix::Variance`).
    Variance(Arc<soundcraft_mix::Variance>),
    /// Tracks stopped or armed to start on the bar (tangents fork, see `soundcraft_mix::Stops`).
    Stops(Arc<soundcraft_mix::Stops>),
    /// Time-stretched audio tracks (tangents fork, see `soundcraft_mix::Grains`).
    Grains(Arc<soundcraft_mix::Grains>),
    /// Instrument tracks re-pitched live (tangents fork, see `soundcraft_mix::PitchMaps`).
    PitchMaps(Arc<soundcraft_mix::PitchMaps>),
    /// Audio loops that keep their pitch (tangents fork, see `soundcraft_mix::Stretches`).
    Stretches(Arc<soundcraft_mix::Stretches>),
    /// The global modulation matrix (tangents fork, see `soundcraft_mix::Modulation`).
    Modulation(Arc<soundcraft_mix::Modulation>),
    /// The tracks' time warps (tangents fork, see `soundcraft_mix::Warps`).
    Warps(Arc<soundcraft_mix::Warps>),
    /// The main output, captured while a session record runs (tangents fork, see `session_rec`).
    SessionTap(Arc<session_rec::SessionTap>),
    /// A capture file played over the output (tangents fork, see `session_rec::Listen`).
    Listen(Arc<session_rec::Listen>),
    /// Recording on or off. Switching it off carries the number of the pass that ends
    /// (`MidiFeed::end_pass`; 0: nobody waits for it), which the callback acknowledges.
    Recording(bool, u64),
    Play {
        from: Samples,
        end: Option<Samples>,
        looped: Option<Range>,
    },
    Stop,
    /// tangents fork: [`Cmd::Play`] heard from the output time `at_ns` on ([`clock::now_ns`]).
    PlayAt {
        from: Samples,
        end: Option<Samples>,
        looped: Option<Range>,
        at_ns: u64,
    },
    /// tangents fork: [`Cmd::Stop`] at the output time `at_ns`.
    StopAt(u64),
    Locate(Samples),
    /// tangents fork: the same music now `by` samples earlier on the timeline (see
    /// [`Player::shift`]).
    Shift(Samples),
    /// tangents fork: every sound stops, effect tails too (see [`Player::silence`]).
    Silence,
    /// tangents fork: the click on the output clock (see `beats`), and one click now.
    Beats(Option<beats::Beats>),
    ClickShot(bool, f32),
    /// tangents fork: new loop bounds for a looping transport (the arrangement got longer or
    /// shorter while playing).
    Loop(Option<Range>),
    /// tangents fork: where playback goes round or ends (see [`Player::set_bounds`]).
    Bounds(Bounds),
    /// Tracks the latest session no longer has (worked out on the UI thread): their meters go.
    Forget(Vec<TrackId>),
    /// tangents fork: the next session is another document; its instances are made anew (see
    /// [`Player::anew`]).
    Anew,
    /// tangents fork: where a block's notes are in the dense clips of the session sent next
    /// (see `soundcraft_mix::NoteIndex`), none when it has no such clip.
    NoteIndex(Option<Arc<soundcraft_mix::NoteIndex>>),
    /// tangents fork: the overload watchdog (see [`Player::set_watchdog`]).
    Watchdog(Arc<soundcraft_mix::Watchdog>),
}

struct Shared {
    position: AtomicI64,
    /// tangents fork: how far a loop region's wraps sent the pass-counting clock back (see
    /// [`Player::lap_position`]).
    region_back: AtomicI64,
    /// tangents fork: the free-running tracks' clock (see `soundcraft_mix::FreeRun`).
    free_position: AtomicI64,
    /// tangents fork: when the free clock's latest block is heard (see `clock`).
    heard: clock::Heard,
    playing: AtomicBool,
    /// tangents fork: how often the instruments were silenced (a start, a stop, a locate), and
    /// the output-clock clicks begun (see `beats`).
    resets: AtomicU64,
    clicks: AtomicU64,
    /// Speed × 1000.
    speed: AtomicU32,
    meters: Mutex<MeterSnapshot>,
    /// The main output's latest samples (tangents fork, see `scope`).
    scope: Arc<scope::Scope>,
}

/// tangents fork: the audio thread of a [`Player::driven`] player, run by its owner.
#[cfg(not(target_arch = "wasm32"))]
pub struct Driver {
    state: AudioState,
}

#[cfg(not(target_arch = "wasm32"))]
impl Driver {
    /// Renders `frames` frames of stereo output, as one device callback at the session's rate,
    /// and returns them interleaved.
    pub fn render(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * 2];
        self.state.fill(&mut out, 2);
        out
    }

    /// [`Driver::render`] into `out` (interleaved stereo, its length two per frame): nothing is
    /// allocated here, so a stress run times the callback alone.
    pub fn render_into(&mut self, out: &mut [f32]) {
        self.state.fill(out, 2);
    }

    /// The next sound given to [`Driver::feed`] is at frame `from`, the effects starting afresh.
    pub fn feed_start(&mut self, from: u64) {
        self.state.feed_start(i64::try_from(from).unwrap_or(0));
    }

    /// The delay of main's effects, in frames.
    pub fn feed_delay(&self) -> usize {
        self.state.feed_delay()
    }

    /// `io` (stereo, interleaved, at the session's rate) through the session's main channel, in
    /// place, its transport left alone (a capture heard through a mastering section).
    pub fn feed(&mut self, io: &mut [f32]) {
        self.state.feed(io);
    }

    /// The buffer of `frames` just rendered took `took` seconds, as the device callback tells
    /// the overload watchdog (a stress run tells it what a slower machine would have taken).
    pub fn note_load(&self, took: f64, frames: usize) {
        self.state.note_load(took, frames);
    }

    /// [`Driver::render`] for a buffer whose first frame is heard at `heard_ns` (on
    /// [`clock::now_ns`] or any clock the caller keeps): noted as a device's output callback
    /// notes it, so [`Player::heard`] reports it.
    pub fn render_at(&mut self, frames: usize, heard_ns: u64) -> Vec<f32> {
        self.state.shared.heard.note(self.state.heard_from(), heard_ns);
        self.state.out_ns = Some(heard_ns);
        self.render(frames)
    }
}

/// What stopped the audio output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTrouble {
    /// A block panicked; the output stays silent.
    Bug,
    /// The device went away, or the stream was invalidated and must be rebuilt.
    Gone,
    /// The device stopped asking for audio while playing.
    Stalled,
}

/// The transport and audio device.
pub struct Player {
    shared: Arc<Shared>,
    fault: Arc<Fault>,
    /// The block count last seen while playing, and since when.
    #[cfg(not(target_arch = "wasm32"))]
    watch: Mutex<Option<(u64, std::time::Instant)>>,
    tx: Sender<Cmd>,
    side: Mutex<Side>,
    #[cfg(not(target_arch = "wasm32"))]
    _stream: Option<cpal::Stream>,
    #[cfg(target_arch = "wasm32")]
    _stream: Option<cpal::Stream>,
    pub device_name: String,
    pub device_rate: u32,
    /// Output channels the device was opened with (0 for the silent clock).
    pub device_channels: u16,
    /// The device buffer in frames when one was chosen (`None`: the device default).
    pub device_buffer: Option<u32>,
    /// The buffer range the output device's driver reports, when it reports one.
    pub device_buffer_range: Option<(u32, u32)>,
    /// The buffer the open output stream reports it runs at (`None` when it reports none).
    pub device_buffer_running: Option<u32>,
    /// True when no audio device could be opened (silent clock).
    pub silent: bool,
    /// tangents fork: what the app handed this player (see [`Handed`]).
    handed: Mutex<Handed>,
}

/// tangents fork: what the app handed a player: the live input and MIDI feeds, the shared
/// tables and the click. Kept on the UI side so a player opened in its place (another audio
/// device) gets the very same ones with [`Player::hand_over`].
#[derive(Clone, Default)]
pub struct Handed {
    pub input: Option<Arc<record::InputRing>>,
    pub midi: Option<Arc<midi::MidiFeed>>,
    pub note_mutes: Option<Arc<soundcraft_mix::NoteMutes>>,
    pub swing: Option<Arc<soundcraft_mix::Swing>>,
    pub live_targets: Option<Arc<soundcraft_mix::LiveTargets>>,
    /// The click as last set (`Some(None)`: as the session says).
    pub click: Option<Option<bool>>,
    /// The click on the output clock as last set (see [`Player::set_beats`]).
    pub beats: Option<Option<beats::Beats>>,
    pub midi_out: Option<Arc<soundcraft_mix::MidiOut>>,
    pub free_run: Option<Arc<soundcraft_mix::FreeRun>>,
    pub variance: Option<Arc<soundcraft_mix::Variance>>,
    pub stops: Option<Arc<soundcraft_mix::Stops>>,
    pub watchdog: Option<Arc<soundcraft_mix::Watchdog>>,
    pub grains: Option<Arc<soundcraft_mix::Grains>>,
    pub pitch_maps: Option<Arc<soundcraft_mix::PitchMaps>>,
    pub session_tap: Option<Arc<session_rec::SessionTap>>,
    pub listen: Option<Arc<session_rec::Listen>>,
    pub stretches: Option<Arc<soundcraft_mix::Stretches>>,
    /// Tables handed to the audio thread before, kept until it lets go of them, so their audio
    /// is never freed there (see [`Player::set_stretches`]). Not handed over.
    stretches_kept: Vec<Arc<soundcraft_mix::Stretches>>,
    pub modulation: Option<Arc<soundcraft_mix::Modulation>>,
    /// Like `stretches_kept`, for the matrices (their signals are freed off the audio thread).
    modulation_kept: Vec<Arc<soundcraft_mix::Modulation>>,
    pub warps: Option<Arc<soundcraft_mix::Warps>>,
    /// Like `stretches_kept`, for the time warps.
    warps_kept: Vec<Arc<soundcraft_mix::Warps>>,
}

impl Player {
    /// Open the default output device. Never fails: without a device it runs a silent clock.
    pub fn new(session: Arc<Session>) -> Player {
        Player::with_config(session, &AudioConfig::default())
    }

    /// Open the output device `cfg` chooses (system, device, rate, buffer size), falling back to the
    /// defaults for whatever is unavailable. Never fails: without a device it runs a silent clock.
    pub fn with_config(session: Arc<Session>, cfg: &AudioConfig) -> Player {
        let rule = devices::RateRule::Chosen(session.sample_rate.hz());
        Player::with_rule(session, cfg, rule)
    }

    /// tangents fork: [`Player::with_config`] at the rate `rule` picks (see
    /// [`devices::choose_rate`]); the mix resamples when the device runs at another rate than the
    /// session's.
    pub fn with_rule(session: Arc<Session>, cfg: &AudioConfig, rule: devices::RateRule) -> Player {
        let p = Player::open(Arc::clone(&session), cfg, rule);
        p.side().return_old_sessions(&p.tx);
        // Hand the initial session's third-party plugins over.
        p.update_session(session);
        p
    }

    /// tangents fork: a player that never opens an audio device: the silent clock at the
    /// session's rate (tests and `--smoke`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn detached(session: Arc<Session>) -> Player {
        clock::start();
        let shared = Arc::new(Shared {
            position: AtomicI64::new(0),
            free_position: AtomicI64::new(0),
            region_back: AtomicI64::new(0),
            heard: clock::Heard::default(),
            playing: AtomicBool::new(false),
            resets: AtomicU64::new(0),
            clicks: AtomicU64::new(0),
            speed: AtomicU32::new(1000),
            meters: Mutex::new(MeterSnapshot::default()),
            scope: Arc::new(scope::Scope::new()),
        });
        let (tx, rx) = channel();
        let (gtx, grx) = channel();
        let mut side = Side::new(session.sample_rate.as_f64() as f32, grx);
        side.gone_tracks(&session);
        let p = Player::silent_clock_with(shared, tx, rx, Arc::clone(&session), Mutex::new(side), gtx);
        p.side().return_old_sessions(&p.tx);
        p.update_session(session);
        p
    }

    /// tangents fork: a player whose audio thread is the caller's: the returned [`Driver`]
    /// renders device buffers when asked, so tests (and tools) can step playback block by
    /// block, exactly as a device callback would, with no clock running on its own.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn driven(session: Arc<Session>) -> (Player, Driver) {
        let rate = session.sample_rate.hz();
        Player::driven_at(session, rate)
    }

    /// tangents fork: [`Player::driven`] for a device at `device_rate` (the session is rendered
    /// at its own rate and resampled to the device's, as a real device at another rate gets).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn driven_at(session: Arc<Session>, device_rate: u32) -> (Player, Driver) {
        clock::start();
        let shared = Arc::new(Shared {
            position: AtomicI64::new(0),
            free_position: AtomicI64::new(0),
            region_back: AtomicI64::new(0),
            heard: clock::Heard::default(),
            playing: AtomicBool::new(false),
            resets: AtomicU64::new(0),
            clicks: AtomicU64::new(0),
            speed: AtomicU32::new(1000),
            meters: Mutex::new(MeterSnapshot::default()),
            scope: Arc::new(scope::Scope::new()),
        });
        let (tx, rx) = channel();
        let (gtx, grx) = channel();
        let mut side = Side::new(session.sample_rate.as_f64() as f32, grx);
        side.gone_tracks(&session);
        let rate = device_rate.max(1);
        let state = AudioState::new(rx, Arc::clone(&shared), Arc::clone(&session), f64::from(rate), gtx);
        let p = Player {
            shared,
            fault: Arc::new(Fault::default()),
            watch: Mutex::new(None),
            tx,
            side: Mutex::new(side),
            _stream: None,
            device_name: "No audio device (driven)".into(),
            device_rate: rate,
            device_channels: 2,
            device_buffer: None,
            device_buffer_range: None,
            device_buffer_running: None,
            silent: true,
            handed: Mutex::default(),
        };
        p.side().return_old_sessions(&p.tx);
        p.update_session(session);
        (p, Driver { state })
    }

    /// What stopped the audio output, once: a bug in the engine, or the device went away or
    /// stopped asking for audio while playing.
    pub fn trouble(&self) -> Option<OutputTrouble> {
        #[cfg(not(target_arch = "wasm32"))]
        let stalled = {
            let playing = self.shared.playing.load(Ordering::Relaxed) && !self.silent;
            stalled(&mut self.watch.lock().unwrap_or_else(PoisonError::into_inner), self.fault.beats.load(Ordering::Relaxed), playing)
        };
        #[cfg(target_arch = "wasm32")]
        let stalled = false;
        self.fault.trouble(stalled)
    }

    /// tangents fork: whether the output stream was invalidated since the last asking (Core
    /// Audio reports so when the device's rate changes under it): only a new player plays on.
    pub fn take_invalidated(&self) -> bool {
        self.fault.invalidated.swap(false, Ordering::Relaxed)
    }

    /// How the realtime path has kept up since the output opened or the last
    /// [`Player::take_health`]: callbacks, device-reported underruns, late callbacks and the
    /// worst callback load.
    pub fn health(&self) -> AudioHealth {
        self.fault.health()
    }

    /// [`Player::health`] so far, then count afresh (a stress run measures from a take). No
    /// event is lost between the reading and the restart.
    pub fn take_health(&self) -> AudioHealth {
        self.fault.take_health()
    }

    fn side(&self) -> std::sync::MutexGuard<'_, Side> {
        self.side.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the output device for `session`, trying the requested buffer size before the device default, then build
    /// the shared player state. If no configuration starts or the device cannot open, fall back to a silent clock at
    /// the session rate.
    fn open(session: Arc<Session>, cfg: &AudioConfig, rule: devices::RateRule) -> Player {
        clock::start();
        let shared = Arc::new(Shared {
            position: AtomicI64::new(0),
            free_position: AtomicI64::new(0),
            region_back: AtomicI64::new(0),
            heard: clock::Heard::default(),
            playing: AtomicBool::new(false),
            resets: AtomicU64::new(0),
            clicks: AtomicU64::new(0),
            speed: AtomicU32::new(1000),
            meters: Mutex::new(MeterSnapshot::default()),
            scope: Arc::new(scope::Scope::new()),
        });
        let want = session.sample_rate.hz();
        let want_ch = u16::try_from(main_channels(&session)).unwrap_or(2);
        let side_rate = session.sample_rate.as_f64() as f32;
        let new_side = |garbage: Receiver<Vec<Box<dyn Plugin>>>| {
            let mut side = Side::new(side_rate, garbage);
            side.gone_tracks(&session);
            Mutex::new(side)
        };
        match open_device(want, want_ch, cfg, rule) {
            Ok((device, name, attempts)) => {
                // Best first: the chosen buffer, then the device's default; then the same at the
                // device's current rate, should it refuse the rate asked for.
                let opened = first_started(
                    attempts,
                    |&(config, format, _): &stream::Attempt| -> Result<Opened, cpal::Error> {
                        let rate = config.sample_rate;
                        let channels = usize::from(config.channels);
                        let (tx, rx) = channel();
                        let (gtx, grx) = channel();
                        let state = AudioState::new(rx, Arc::clone(&shared), Arc::clone(&session), f64::from(rate), gtx);
                        let fault = Arc::new(Fault::default());
                        let stream = match format {
                            cpal::SampleFormat::I32 => build_output::<i32>(&device, config, state, channels, &fault, &shared),
                            cpal::SampleFormat::I16 => build_output::<i16>(&device, config, state, channels, &fault, &shared),
                            _ => build_output::<f32>(&device, config, state, channels, &fault, &shared),
                        }?;
                        Ok(Opened { stream, tx, grx, fault })
                    },
                    |opened| start_stream(&opened.stream),
                );
                match opened {
                    Some(((config, format, buffer_range), Opened { stream, tx, grx, fault })) => {
                        let rate = config.sample_rate;
                        let channels = usize::from(config.channels);
                        let buffer = match config.buffer_size {
                            cpal::BufferSize::Fixed(n) => Some(n),
                            cpal::BufferSize::Default => None,
                        };
                        let running = running_buffer(&stream);
                        log::info!(
                            "audio device: {name} @ {rate} Hz, {channels} ch, {format}, buffer {}{}",
                            buffer.map_or("default".to_string(), |n| n.to_string()),
                            running.map_or(String::new(), |n| format!(" (runs at {n})"))
                        );
                        Player {
                            shared,
                            fault,
                            #[cfg(not(target_arch = "wasm32"))]
                            watch: Mutex::new(None),
                            tx,
                            side: new_side(grx),
                            _stream: Some(stream),
                            device_name: name,
                            device_rate: rate,
                            device_channels: config.channels,
                            device_buffer: buffer,
                            device_buffer_range: buffer_range,
                            device_buffer_running: running,
                            silent: false,
                            handed: Mutex::default(),
                        }
                    }
                    None => {
                        log::warn!("no usable audio stream; using a silent clock");
                        let (tx, rx) = channel();
                        let (gtx, grx) = channel();
                        Player::silent_clock(shared, tx, rx, want, new_side(grx), gtx)
                    }
                }
            }
            Err(e) => {
                log::warn!("no audio output: {e}; using a silent clock");
                let (tx, rx) = channel();
                let (gtx, grx) = channel();
                Player::silent_clock_with(shared, tx, rx, Arc::clone(&session), new_side(grx), gtx)
            }
        }
    }

    fn silent_clock(
        shared: Arc<Shared>,
        tx: Sender<Cmd>,
        rx: Receiver<Cmd>,
        rate: u32,
        side: Mutex<Side>,
        gtx: Sender<Vec<Box<dyn Plugin>>>,
    ) -> Player {
        let s = Arc::new(Session::new("Untitled", soundcraft_time::SampleRate::new(rate).unwrap_or_default()));
        Player::silent_clock_with(shared, tx, rx, s, side, gtx)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn silent_clock_with(
        shared: Arc<Shared>,
        tx: Sender<Cmd>,
        rx: Receiver<Cmd>,
        session: Arc<Session>,
        side: Mutex<Side>,
        gtx: Sender<Vec<Box<dyn Plugin>>>,
    ) -> Player {
        let rate = session.sample_rate.hz();
        let mut state = AudioState::new(rx, Arc::clone(&shared), session, f64::from(rate), gtx);
        let fault = Arc::new(Fault::default());
        let failed = Arc::clone(&fault);
        let spawn = std::thread::Builder::new().name("soundcraft-clock".into()).spawn(move || {
            let mut buf = vec![0.0f32; 4096];
            let mut last = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(10));
                let now = std::time::Instant::now();
                let frames = ((now - last).as_secs_f64() * state.device_rate) as usize;
                last = now;
                let n = (frames * 2).min(buf.len());
                if let Some(b) = buf.get_mut(..n) {
                    let shared = Arc::clone(&state.shared);
                    guarded_block(&failed, &shared, b, |b| state.fill(b, 2));
                }
                if Arc::strong_count(&state.shared) <= 1 {
                    break;
                }
            }
        });
        if let Err(e) = spawn {
            log::warn!("clock thread failed: {e}");
        }
        Player {
            shared,
            fault,
            watch: Mutex::new(None),
            tx,
            side,
            _stream: None,
            device_name: "No audio device (silent)".into(),
            device_rate: rate,
            device_channels: 0,
            device_buffer: None,
            device_buffer_range: None,
            device_buffer_running: None,
            silent: true,
            handed: Mutex::default(),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn silent_clock_with(
        shared: Arc<Shared>,
        tx: Sender<Cmd>,
        _rx: Receiver<Cmd>,
        session: Arc<Session>,
        side: Mutex<Side>,
        _gtx: Sender<Vec<Box<dyn Plugin>>>,
    ) -> Player {
        Player {
            shared,
            fault: Arc::default(),
            tx,
            side,
            _stream: None,
            device_name: "No audio device".into(),
            device_rate: session.sample_rate.hz(),
            device_channels: 0,
            device_buffer: None,
            device_buffer_range: None,
            device_buffer_running: None,
            silent: true,
            handed: Mutex::default(),
        }
    }

    /// Sends a new session snapshot to the audio thread, with freshly created (state-restored,
    /// prepared) instances of any third-party plugin it newly needs. Call on the UI thread.
    pub fn update_session(&self, s: Arc<Session>) {
        let (instances, gone, moves, index) = {
            let mut side = self.side();
            let moves = std::mem::take(&mut side.moves);
            (side.prepare(&s), side.gone_tracks(&s), moves, side.note_index(&s))
        };
        // First, so the callback that takes the session has its index (one that took only the
        // index asks every note of the clips that changed, as without one).
        if let Some(index) = index {
            let _ = self.tx.send(Cmd::NoteIndex(index));
        }
        let _ = self.tx.send(if moves.is_empty() { Cmd::Session(s, instances) } else { Cmd::SessionMoved(s, instances, moves) });
        if !gone.is_empty() {
            let _ = self.tx.send(Cmd::Forget(gone));
        }
    }

    /// tangents fork: track `track`'s inserts are put in another order (`to[old slot]`: its new
    /// slot) in the session sent next. Each instance moves with its insert, so it keeps its
    /// state, and a hosted plugin keeps its instance and its window (open or not). Call on the
    /// UI thread, before [`Player::update_session`] with that session.
    pub fn move_inserts(&self, track: TrackId, to: &[usize]) {
        let mut side = self.side();
        side.move_slots(track, to);
        side.moves.push((track, to.to_vec()));
    }

    /// tangents fork: the next session sent is another document (a project opened in the
    /// running app). It gets instances of its own, made anew as when the player started, so
    /// nothing an instance held for the document before carries over: values it was sent that
    /// the new one does not store, automation and modulation last sent, its voices and inner
    /// state. Hosted plugins are created again from the new session's stored state. Call on the
    /// UI thread, before [`Player::update_session`].
    pub fn anew(&self) {
        self.side().forget_all();
        let _ = self.tx.send(Cmd::Anew);
    }

    /// Reads the state of every live third-party plugin, for saving the session.
    pub fn capture_states(&self) -> PluginStates {
        self.side().capture_states()
    }

    /// The plugins that said their state changed since the last call, so the session can keep
    /// changes made only in plugin editors.
    pub fn changed_states(&self) -> Vec<(TrackId, usize)> {
        self.side().changed_states()
    }

    /// Reads the state of the plugins in `slots`.
    pub fn capture_states_of(&self, slots: &[(TrackId, usize)]) -> PluginStates {
        self.side().capture_states_of(slots)
    }

    /// Per-UI-frame housekeeping: drops retired instances and services plugin editors. Returns
    /// the parameter edits made in open editors since the last call.
    pub fn idle(&self) -> Vec<EditorEdit> {
        let mut side = self.side();
        side.collect_garbage();
        let mut out = Vec::new();
        for (&(t, slot), e) in side.editors.iter_mut() {
            for (id, v) in e.idle() {
                out.push((t, slot, id, v));
            }
        }
        out
    }

    /// True when the plugin in this slot has its own editor.
    pub fn has_editor(&self, track: TrackId, slot: usize) -> bool {
        self.side().editors.contains_key(&(track, slot))
    }

    /// tangents fork: the plugin in this slot could not be made (it is not here): sound passes.
    pub fn absent(&self, track: TrackId, slot: usize) -> bool {
        self.side().shadow.get(&(track, slot)).is_some_and(|x| !x.2)
    }

    /// Opens the plugin's own editor window. Main thread only.
    pub fn open_editor(&self, track: TrackId, slot: usize) -> Result<(), String> {
        self.side().open_editor((track, slot))
    }

    pub fn close_editor(&self, track: TrackId, slot: usize) {
        if let Some(e) = self.side().editors.get_mut(&(track, slot)) {
            e.close();
        }
    }

    /// Closes every plugin editor window (main thread). Call before replacing the player: its
    /// instances may be dropped on the audio thread, where editor windows cannot be closed.
    pub fn close_editors(&self) {
        for e in self.side().editors.values_mut() {
            e.close();
        }
    }

    /// tangents fork: shows the plugin's editor inside a window of the app's own, in `room`
    /// (see `PluginEditor::embed`); again: moves it there. Main thread only.
    pub fn embed_editor(&self, track: TrackId, slot: usize, room: soundcraft_dsp::EditorRoom) -> Result<soundcraft_dsp::EditorFit, String> {
        let mut side = self.side();
        let e = side.editors.get_mut(&(track, slot)).ok_or_else(|| "this plugin has no editor (or it is not loaded)".to_string())?;
        let fit = e.embed(room)?;
        side.refused.remove(&(track, slot));
        Ok(fit)
    }

    /// tangents fork: whether the plugin's editor is inside the app's window, shown or hidden.
    pub fn editor_embedded(&self, track: TrackId, slot: usize) -> bool {
        self.side().editors.get(&(track, slot)).is_some_and(|e| e.embedded())
    }

    /// tangents fork: hides or shows an embedded editor without closing it.
    pub fn editor_embed_shown(&self, track: TrackId, slot: usize, shown: bool) {
        if let Some(e) = self.side().editors.get_mut(&(track, slot)) {
            e.embed_shown(shown);
        }
    }

    /// tangents fork: once after an embedded editor asked for a size of its own: that size.
    pub fn editor_embed_wish(&self, track: TrackId, slot: usize) -> Option<(f64, f64)> {
        self.side().editors.get_mut(&(track, slot))?.embed_wish()
    }

    pub fn editor_open(&self, track: TrackId, slot: usize) -> bool {
        self.side().editors.get(&(track, slot)).is_some_and(|e| e.is_open())
    }

    pub fn any_editor_open(&self) -> bool {
        self.side().editors.values().any(|e| e.is_open())
    }

    /// Shows a parameter change made elsewhere in the plugin's open editor.
    pub fn editor_set_param(&self, track: TrackId, slot: usize, id: &str, value: f32) {
        if let Some(e) = self.side().editors.get_mut(&(track, slot)) {
            e.set_param(id, value);
        }
    }

    /// The plugin's own text for a parameter value when SoundCraft's format would be wrong for it
    /// (see `PluginEditor::value_text`). Main thread only.
    pub fn editor_value_text(&self, track: TrackId, slot: usize, id: &str, value: f32) -> Option<String> {
        self.side().editors.get_mut(&(track, slot))?.value_text(id, value)
    }

    /// tangents fork: the value a parameter has in the plugin now (see `PluginEditor::value`).
    /// Main thread only.
    pub fn editor_value(&self, track: TrackId, slot: usize, id: &str) -> Option<f32> {
        self.side().editors.get_mut(&(track, slot))?.value(id)
    }

    /// Start playback at `from`, stopping at `end`, or looping `looped`.
    pub fn play(&self, from: Samples, end: Option<Samples>, looped: Option<Range>) {
        self.shared.position.store(from, Ordering::Relaxed);
        // tangents fork: the free clock restarts at `from`; until the audio thread has moved it,
        // that is where it is, and what was heard before is stale (see `clock::Heard::hold`).
        self.shared.heard.hold();
        self.shared.free_position.store(from, Ordering::Relaxed);
        self.shared.region_back.store(0, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Play { from, end, looped });
    }

    /// tangents fork: [`Player::play`], heard from the output time `at_ns` on ([`clock::now_ns`],
    /// as [`Player::heard`] reports it): silent until then, `from` the first frame heard at
    /// it, to the frame (at the session's rate). Asked for too late, it starts as far on as it
    /// would be by now (on its beat). A device callback's frames are placed by the time the
    /// device reports for its buffer; a driven player's by [`Driver::render_at`]'s.
    pub fn play_at(&self, from: Samples, end: Option<Samples>, looped: Option<Range>, at_ns: u64) {
        self.shared.position.store(from, Ordering::Relaxed);
        self.shared.heard.hold();
        self.shared.free_position.store(from, Ordering::Relaxed);
        self.shared.region_back.store(0, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::PlayAt { from, end, looped, at_ns });
    }

    /// tangents fork: [`Player::stop`] at the output time `at_ns` (to the frame; the effects'
    /// tails ring out after it). Nothing while stopped.
    pub fn stop_at(&self, at_ns: u64) {
        let _ = self.tx.send(Cmd::StopAt(at_ns));
    }

    /// tangents fork: while looping, loop `looped` from now on (where the playhead is: past the
    /// new end it wraps at once). Playback to an end, or none, is left alone.
    pub fn set_loop(&self, looped: Option<Range>) {
        let _ = self.tx.send(Cmd::Loop(looped));
    }

    /// tangents fork: while playing, go round or end as `b` says from now on, without a seek
    /// (see [`Bounds`]). Nothing while stopped.
    pub fn set_bounds(&self, b: Bounds) {
        let _ = self.tx.send(Cmd::Bounds(b));
    }

    /// Feed live input (from a `record::Recorder`) into the mix for input monitoring.
    pub fn set_input(&self, ring: Arc<record::InputRing>) {
        self.handed().input = Some(Arc::clone(&ring));
        let _ = self.tx.send(Cmd::Input(ring));
    }

    /// Play MIDI devices through record-enabled and input-monitored MIDI and instrument tracks.
    pub fn set_midi(&self, feed: Arc<midi::MidiFeed>) {
        self.handed().midi = Some(Arc::clone(&feed));
        let _ = self.tx.send(Cmd::Midi(feed));
    }

    /// tangents fork: clip notes on the pitches muted in `mutes` are not struck. The set is
    /// shared: change it in place (any thread) and the next block follows. Set it once; a
    /// replaced set is dropped on the audio thread.
    pub fn set_note_mutes(&self, mutes: Arc<soundcraft_mix::NoteMutes>) {
        self.handed().note_mutes = Some(Arc::clone(&mutes));
        let _ = self.tx.send(Cmd::NoteMutes(mutes));
    }

    /// tangents fork: clip notes swing by `swing` (see `soundcraft_mix::Swing`). Shared like
    /// [`Player::set_note_mutes`]: change it in place and the next block follows.
    pub fn set_swing(&self, swing: Arc<soundcraft_mix::Swing>) {
        self.handed().swing = Some(Arc::clone(&swing));
        let _ = self.tx.send(Cmd::Swing(swing));
    }

    /// tangents fork: the track each channel of the app's own MIDI port reaches (see
    /// `soundcraft_mix::LiveTargets`), whatever the tracks' input routes say. Shared like
    /// [`Player::set_note_mutes`].
    pub fn set_live_targets(&self, targets: Arc<soundcraft_mix::LiveTargets>) {
        self.handed().live_targets = Some(Arc::clone(&targets));
        let _ = self.tx.send(Cmd::LiveTargets(targets));
    }

    /// tangents fork: the click (metronome) on or off from the next block, whatever the
    /// session's own setting says (None: as it says). Only the speakers hear it: offline
    /// renders have no metronome.
    pub fn set_click(&self, on: Option<bool>) {
        self.handed().click = Some(on);
        let _ = self.tx.send(Cmd::Click(on));
    }

    /// tangents fork: a click on the output clock (see [`beats`]): the beats heard when `b`
    /// says, from the next device buffer on (None: none). Nothing of the transport or of what
    /// the instruments sound is touched: no start, no stop, no seek, no reset.
    pub fn set_beats(&self, b: Option<beats::Beats>) {
        self.handed().beats = Some(b);
        let _ = self.tx.send(Cmd::Beats(b));
    }

    /// tangents fork: one click now (the accent's or a beat's, at `gain` 0 … 1), whatever the
    /// beats set.
    pub fn click_shot(&self, accent: bool, gain: f32) {
        let _ = self.tx.send(Cmd::ClickShot(accent, gain));
    }

    /// tangents fork: the output-clock clicks begun so far ([`Player::set_beats`]'s and
    /// [`Player::click_shot`]'s).
    pub fn clicks(&self) -> u64 {
        self.shared.clicks.load(Ordering::Relaxed)
    }

    /// tangents fork: how often the instruments were silenced so far, every held note ended (a
    /// transport start or stop, a locate, [`Player::silence`], a stopped tail run out).
    pub fn resets(&self) -> u64 {
        self.shared.resets.load(Ordering::Relaxed)
    }

    /// tangents fork: tracks whose instrument's events go to MIDI out, and tracks kept silent
    /// (see `soundcraft_mix::MidiOut` and [`midi_out`]). Shared like
    /// [`Player::set_note_mutes`].
    pub fn set_midi_out(&self, out: Arc<soundcraft_mix::MidiOut>) {
        self.handed().midi_out = Some(Arc::clone(&out));
        let _ = self.tx.send(Cmd::MidiOut(out));
    }

    /// tangents fork: audio tracks whose clips play on through loop wraps (see
    /// `soundcraft_mix::FreeRun`), on a clock that starts with each play. Shared like
    /// [`Player::set_note_mutes`]: change it in place and the next block follows.
    pub fn set_free_run(&self, free: Arc<soundcraft_mix::FreeRun>) {
        self.handed().free_run = Some(Arc::clone(&free));
        let _ = self.tx.send(Cmd::FreeRun(free));
    }

    /// tangents fork: drum tracks playing a variation bar by bar (see
    /// `soundcraft_mix::Variance`). Shared like [`Player::set_note_mutes`]: the host writes the
    /// bars ahead and the next block follows.
    pub fn set_variance(&self, v: Arc<soundcraft_mix::Variance>) {
        self.handed().variance = Some(Arc::clone(&v));
        let _ = self.tx.send(Cmd::Variance(v));
    }

    /// tangents fork: tracks stopped, and started again on the next bar line (see
    /// `soundcraft_mix::Stops`). Shared like [`Player::set_note_mutes`]: change it in place and
    /// the next block follows.
    pub fn set_stops(&self, stops: Arc<soundcraft_mix::Stops>) {
        self.handed().stops = Some(Arc::clone(&stops));
        let _ = self.tx.send(Cmd::Stops(stops));
    }

    /// tangents fork: the overload watchdog (see `soundcraft_mix::Watchdog`): the callback tells
    /// it how long each device buffer took and what each track cost, and sheds the notes it
    /// says to. Shared like [`Player::set_note_mutes`]: the app reads its status and protects
    /// tracks in place.
    pub fn set_watchdog(&self, watchdog: Arc<soundcraft_mix::Watchdog>) {
        self.handed().watchdog = Some(Arc::clone(&watchdog));
        let _ = self.tx.send(Cmd::Watchdog(watchdog));
    }

    /// tangents fork: audio tracks time-stretched the 90s sampler way (see
    /// `soundcraft_mix::Grains`). Shared like [`Player::set_note_mutes`].
    /// tangents fork: the audio loops that keep their pitch (see `soundcraft_mix::Stretches`),
    /// a new table for each change. The audio thread swaps it in at its next block; the tables
    /// it held before are kept here until it has let go of them (only this side then holds
    /// them), so their audio is always freed off the audio thread.
    /// tangents fork: the global modulation matrix (see `soundcraft_mix::Modulation`), a new
    /// table for each change, kept like [`Player::set_stretches`]'s.
    pub fn set_modulation(&self, modulation: Arc<soundcraft_mix::Modulation>) {
        let mut h = self.handed();
        h.modulation_kept.retain(|k| Arc::strong_count(k) > 1);
        h.modulation_kept.push(Arc::clone(&modulation));
        h.modulation = Some(Arc::clone(&modulation));
        let _ = self.tx.send(Cmd::Modulation(modulation));
    }

    /// tangents fork: the tracks' time warps (see `soundcraft_mix::Warps`), a new table for each
    /// change, kept like [`Player::set_stretches`]'s.
    pub fn set_warps(&self, warps: Arc<soundcraft_mix::Warps>) {
        let mut h = self.handed();
        h.warps_kept.retain(|k| Arc::strong_count(k) > 1);
        h.warps_kept.push(Arc::clone(&warps));
        h.warps = Some(Arc::clone(&warps));
        let _ = self.tx.send(Cmd::Warps(warps));
    }

    pub fn set_stretches(&self, stretches: Arc<soundcraft_mix::Stretches>) {
        let mut h = self.handed();
        h.stretches_kept.retain(|k| Arc::strong_count(k) > 1);
        h.stretches_kept.push(Arc::clone(&stretches));
        h.stretches = Some(Arc::clone(&stretches));
        let _ = self.tx.send(Cmd::Stretches(stretches));
    }

    pub fn set_grains(&self, grains: Arc<soundcraft_mix::Grains>) {
        self.handed().grains = Some(Arc::clone(&grains));
        let _ = self.tx.send(Cmd::Grains(grains));
    }

    /// tangents fork: instrument tracks re-pitched live by these maps (see
    /// `soundcraft_mix::PitchMaps`). Shared like [`Player::set_note_mutes`].
    pub fn set_pitch_maps(&self, maps: Arc<soundcraft_mix::PitchMaps>) {
        self.handed().pitch_maps = Some(Arc::clone(&maps));
        let _ = self.tx.send(Cmd::PitchMaps(maps));
    }

    /// tangents fork: every rendered block of the main output goes to `tap` too (it takes them
    /// only while a capture runs, see `session_rec`).
    pub fn set_session_tap(&self, tap: Arc<session_rec::SessionTap>) {
        self.handed().session_tap = Some(Arc::clone(&tap));
        let _ = self.tx.send(Cmd::SessionTap(tap));
    }

    /// tangents fork: a capture file is played over the output through `listen` (see
    /// `session_rec::Listening`).
    pub fn set_listen(&self, listen: Arc<session_rec::Listen>) {
        self.handed().listen = Some(Arc::clone(&listen));
        let _ = self.tx.send(Cmd::Listen(listen));
    }

    /// tangents fork: the output latency the device reports (callback to playback), once it
    /// has asked for audio.
    pub fn reported_latency(&self) -> Option<std::time::Duration> {
        self.shared.heard.latency()
    }

    /// tangents fork: what the app has handed this player so far (see [`Handed`]).
    pub fn handed_over(&self) -> Handed {
        self.handed().clone()
    }

    /// tangents fork: hands `h` (another player's, see [`Player::handed_over`]) to this one,
    /// so the tables, feeds and click survive a reopened audio device.
    pub fn hand_over(&self, h: &Handed) {
        let Handed {
            input,
            midi,
            note_mutes,
            swing,
            live_targets,
            click,
            beats,
            midi_out,
            free_run,
            variance,
            grains,
            pitch_maps,
            session_tap,
            listen,
            stretches,
            stretches_kept: _,
            modulation,
            modulation_kept: _,
            warps,
            warps_kept: _,
            stops,
            watchdog,
        } = h.clone();
        if let Some(x) = watchdog {
            self.set_watchdog(x);
        }
        if let Some(x) = modulation {
            self.set_modulation(x);
        }
        if let Some(x) = warps {
            self.set_warps(x);
        }
        if let Some(x) = stops {
            self.set_stops(x);
        }
        if let Some(x) = stretches {
            self.set_stretches(x);
        }
        if let Some(x) = input {
            self.set_input(x);
        }
        if let Some(x) = midi {
            self.set_midi(x);
        }
        if let Some(x) = note_mutes {
            self.set_note_mutes(x);
        }
        if let Some(x) = swing {
            self.set_swing(x);
        }
        if let Some(x) = live_targets {
            self.set_live_targets(x);
        }
        if let Some(x) = click {
            self.set_click(x);
        }
        if let Some(x) = beats {
            self.set_beats(x);
        }
        if let Some(x) = midi_out {
            self.set_midi_out(x);
        }
        if let Some(x) = free_run {
            self.set_free_run(x);
        }
        if let Some(x) = variance {
            self.set_variance(x);
        }
        if let Some(x) = grains {
            self.set_grains(x);
        }
        if let Some(x) = pitch_maps {
            self.set_pitch_maps(x);
        }
        if let Some(x) = session_tap {
            self.set_session_tap(x);
        }
        if let Some(x) = listen {
            self.set_listen(x);
        }
    }

    fn handed(&self) -> std::sync::MutexGuard<'_, Handed> {
        self.handed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// tangents fork: the main output's latest samples (see [`scope::Scope`]), at the session's
    /// rate, written while anything sounds.
    pub fn scope(&self) -> Arc<scope::Scope> {
        Arc::clone(&self.shared.scope)
    }

    pub fn set_recording(&self, on: bool) {
        let _ = self.tx.send(Cmd::Recording(on, 0));
    }

    /// Switch recording off at the end of record pass `pass` ([`midi::MidiFeed::end_pass`]). The
    /// audio thread answers on the feed once the MIDI played up to here is written down
    /// ([`midi::MidiFeed::captured`]).
    pub fn end_recording(&self, pass: u64) {
        let _ = self.tx.send(Cmd::Recording(false, pass));
    }

    /// Stops the transport: what the tracks play fades out over a few milliseconds, so the
    /// stop does not click (tangents fork, see `soundcraft_mix::StopFade`); the effects' tails (reverbs and
    /// delays on the aux returns, the tracks and main) ring out (tangents fork, see
    /// `MixEngine::reset_dry`). A stop while stopped, [`Player::locate`] and
    /// [`Player::silence`] end them.
    pub fn stop(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Stop);
    }

    /// tangents fork: every sound stops, the effects' tails too: after a stop they fade out over a few
    /// milliseconds, else at once (as a locate does,
    /// without moving the playhead).
    pub fn silence(&self) {
        let _ = self.tx.send(Cmd::Silence);
    }

    pub fn locate(&self, at: Samples) {
        self.shared.position.store(at, Ordering::Relaxed);
        // tangents fork: the free clock moves too (as `play`).
        self.shared.heard.hold();
        self.shared.free_position.store(at, Ordering::Relaxed);
        self.shared.region_back.store(0, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Locate(at));
    }

    /// tangents fork: the document's music moved `by` samples earlier on the timeline (the
    /// arrangement turned round so a place in it is its start). Playing, the playhead and the
    /// free clock go back with it (the playhead wrapped into the loop), so what is heard goes on
    /// as it was: not a seek, held notes and ringing effects go on. Send it right after the
    /// session it belongs to. Stopped, the playhead is placed where the caller wants it instead.
    pub fn shift(&self, by: Samples) {
        let _ = self.tx.send(Cmd::Shift(by));
    }

    pub fn set_speed(&self, speed: f32) {
        let v = if speed.is_finite() { (speed.clamp(0.1, 4.0) * 1000.0) as u32 } else { 1000 };
        self.shared.speed.store(v, Ordering::Relaxed);
    }

    /// Playback rate last requested, 1.0 at full speed.
    pub fn speed(&self) -> f32 {
        self.shared.speed.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn position(&self) -> Samples {
        self.shared.position.load(Ordering::Relaxed)
    }

    /// tangents fork: the free-running tracks' clock (see [`Player::set_free_run`]): where
    /// playback started plus what has played since, straight through loop wraps.
    pub fn free_position(&self) -> Samples {
        self.shared.free_position.load(Ordering::Relaxed)
    }

    /// tangents fork: the clock passes of the arrangement are counted on: the free clock less what
    /// a loop region's wraps sent the timeline back ([`Player::region_back`]). Without a region,
    /// the free clock.
    pub fn lap_position(&self) -> Samples {
        self.free_position() - self.region_back()
    }

    /// tangents fork: how far the wraps of a loop region sent the timeline back since playback
    /// started (0 without one; see [`Bounds`]).
    pub fn region_back(&self) -> Samples {
        self.shared.region_back.load(Ordering::Relaxed)
    }

    /// tangents fork: (free-clock position, when it was heard on [`clock::now_ns`]) of the latest
    /// block the output played (none before a device played one: the silent clock reports none).
    /// None too while a play or a locate is on its way to the audio thread (the free clock is
    /// then [`Player::free_position`]).
    pub fn heard(&self) -> Option<(Samples, u64)> {
        self.shared.heard.current()
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// A copy of the meters accumulated since the last [`Player::take_meters`], leaving them in
    /// place (for inspection; the UI takes them instead).
    pub fn meters(&self) -> MeterSnapshot {
        self.shared.meters.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Take the meters accumulated since the last call into reusable UI storage and start a new
    /// period: `out` gets the highest peak of every block rendered in between. If no block was
    /// rendered since (a large device buffer renders several blocks per callback), `out` keeps
    /// the previous values rather than dropping to silence, and the call returns `false`: when
    /// that goes on for longer than any device buffer lasts, the device has stopped calling back
    /// and the reader should clear the readings ([`MeterSnapshot::clear_levels`]). Call it from
    /// one place only (two readers would split the peaks between them). Once track/channel
    /// counts are stable this performs no allocation. The audio thread only ever `try_lock`s, so
    /// holding the lock here never blocks it; blocks rendered meanwhile reach the next call.
    pub fn take_meters(&self, out: &mut MeterSnapshot) -> bool {
        let mut source = self.shared.meters.lock().unwrap_or_else(PoisonError::into_inner);
        take_meter_snapshot(&mut source, out)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod heard_tests;
#[cfg(test)]
mod at_tests;
#[cfg(test)]
mod stop_tests;
