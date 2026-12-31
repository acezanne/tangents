use super::{
    Arc, AtomicBool, AtomicU32, BLOCK, BTreeMap, Cmd, HashMap, HashSet, MAX_CHANNELS, MeterSnapshot, MixEngine, OLD_SESSIONS, Ordering,
    OutputTrouble, Plugin, PluginEditor, PluginStateReader, PluginStates, PreparedInstance, Range, Receiver, Samples, Sender, Session, Shared,
    SyncSender, TrackId, devices, itu_stereo_fold, main_channels, midi, record, sync_channel,
};
use soundcraft_mix::{LiveMidi, StopFade, fade_stop, midi_port_bit, midi_thru, stop_fade_frames};
use soundcraft_model::TrackKind;

/// How the audio output is doing, for the UI.
#[derive(Default)]
pub(crate) struct Fault {
    /// A block panicked: output stays silent from then on.
    failed: AtomicBool,
    /// The device went away or the stream was invalidated: only a reconnect can restore audio.
    pub(crate) gone: AtomicBool,
    /// tangents fork: the stream was invalidated (Core Audio: the device's rate was changed
    /// under it); the UI reopens the output (see `Player::take_invalidated`).
    pub(crate) invalidated: AtomicBool,
    /// Blocks so far, to tell a device that stopped asking for audio.
    pub(crate) beats: std::sync::atomic::AtomicU64,
    /// The UI has been told.
    reported: AtomicBool,
    /// Underruns the device reported, callbacks that overran their buffer period, and the worst
    /// callback's share of its buffer time (‰), since the stream opened or the last
    /// [`Player::take_health`], and the device callbacks in that time.
    xruns: std::sync::atomic::AtomicU64,
    late_callbacks: std::sync::atomic::AtomicU64,
    worst_load: AtomicU32,
    callbacks: std::sync::atomic::AtomicU64,
}

/// How the realtime audio path keeps up, for the UI and for stress tests: since the output
/// opened, or since the last [`Player::take_health`].
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize)]
pub struct AudioHealth {
    /// Device callbacks (none for the silent clock).
    pub callbacks: u64,
    /// Underruns (dropouts) the device reported.
    pub xruns: u64,
    /// Callbacks that overran their buffer period. Not every one is an audible gap, and the
    /// device may report the same overrun as an xrun too (CoreAudio does).
    pub late_callbacks: u64,
    /// The slowest callback's render time as a share of its buffer period, to 0.001 (1.0 = it
    /// overran).
    pub worst_load: f64,
}

impl Fault {
    /// What stopped the output, once.
    pub(crate) fn trouble(&self, stalled: bool) -> Option<OutputTrouble> {
        let trouble = if self.failed.load(Ordering::Relaxed) {
            OutputTrouble::Bug
        } else if self.gone.load(Ordering::Relaxed) {
            OutputTrouble::Gone
        } else if stalled {
            OutputTrouble::Stalled
        } else {
            return None;
        };
        (!self.reported.swap(true, Ordering::Relaxed)).then_some(trouble)
    }

    /// A device callback rendered `frames` at `rate` in `took`. Lock-free and allocation-free.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn note_callback(&self, took: std::time::Duration, frames: usize, rate: f64) {
        self.callbacks.fetch_add(1, Ordering::Relaxed);
        if frames == 0 || rate <= 0.0 {
            return;
        }
        let load = took.as_secs_f64() * rate / frames as f64;
        if load > 1.0 {
            self.late_callbacks.fetch_add(1, Ordering::Relaxed);
        }
        self.worst_load.fetch_max((load * 1000.0).min(f64::from(u32::MAX)) as u32, Ordering::Relaxed);
    }

    /// The stream reported an error (on the audio thread or another). A lost stream is recorded
    /// as gone; a transient xrun is counted and the stream keeps playing.
    pub(crate) fn note_stream_error(&self, e: &cpal::Error) {
        if devices::stream_lost(e) {
            if e.kind() == cpal::ErrorKind::StreamInvalidated {
                self.invalidated.store(true, Ordering::Relaxed);
            }
            self.gone.store(true, Ordering::Relaxed);
        } else if e.kind() == cpal::ErrorKind::Xrun {
            self.xruns.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn health(&self) -> AudioHealth {
        AudioHealth {
            callbacks: self.callbacks.load(Ordering::Relaxed),
            xruns: self.xruns.load(Ordering::Relaxed),
            late_callbacks: self.late_callbacks.load(Ordering::Relaxed),
            worst_load: f64::from(self.worst_load.load(Ordering::Relaxed)) / 1000.0,
        }
    }

    /// The health so far, counting afresh from here: each counter is swapped for zero, so an
    /// event the callback records meanwhile lands in this reading or the next, never in neither.
    pub(crate) fn take_health(&self) -> AudioHealth {
        AudioHealth {
            callbacks: self.callbacks.swap(0, Ordering::Relaxed),
            xruns: self.xruns.swap(0, Ordering::Relaxed),
            late_callbacks: self.late_callbacks.swap(0, Ordering::Relaxed),
            worst_load: f64::from(self.worst_load.swap(0, Ordering::Relaxed)) / 1000.0,
        }
    }
}

/// How long a playing output may go without a block before it counts as stalled.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const STALL: std::time::Duration = std::time::Duration::from_secs(2);

/// True once the block count `beats` has stood still for `STALL` while playing; `seen` is the
/// count last seen and since when.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn stalled(seen: &mut Option<(u64, std::time::Instant)>, beats: u64, playing: bool) -> bool {
    match *seen {
        Some((b, since)) if playing && b == beats => since.elapsed() >= STALL,
        _ => {
            *seen = Some((beats, std::time::Instant::now()));
            false
        }
    }
}

/// Fill one block with `fill`. If it panics, the block and every later one are silent and the
/// transport stops, rather than the panic taking the app down.
pub(crate) fn guarded_block(fault: &Fault, shared: &Shared, out: &mut [f32], fill: impl FnOnce(&mut [f32])) {
    fault.beats.fetch_add(1, Ordering::Relaxed);
    if fault.failed.load(Ordering::Relaxed) || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fill(out))).is_err() {
        fault.failed.store(true, Ordering::Relaxed);
        shared.playing.store(false, Ordering::Relaxed);
        out.fill(0.0);
    }
}

/// tangents fork: what played when the transport stopped, going on from there for as long as it
/// takes to fade out (see `soundcraft_mix::StopFade`). It has a playhead of its own: the
/// transport's stands where it stopped.
#[derive(Clone, Copy)]
struct Ending {
    pos: Samples,
    free: Samples,
    region_back: Samples,
    looped: Option<Range>,
    region: bool,
    recording: bool,
    /// The instruments fade and are silenced then; false when playback ran to its end by itself
    /// (their notes ring out).
    instruments: bool,
    done: usize,
}

/// State owned by the audio callback.
pub(crate) struct AudioState {
    rx: Receiver<Cmd>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) session: Arc<Session>,
    pub(crate) mix: MixEngine,
    pos: Samples,
    playing: bool,
    end: Option<Samples>,
    looped: Option<Range>,
    /// tangents fork: the loop is a region of the arrangement; how far its wraps sent the
    /// pass-counting clock back (see `MixEngine::region_back`); playing to an end, the region's
    /// and the whole arrangement's (see [`super::Bounds`]).
    region: bool,
    region_back: Samples,
    ends: Option<(Samples, Samples)>,
    /// Rendered frames waiting to be consumed (planar, main channels) and the fractional read index.
    pending: Vec<Vec<f32>>,
    /// Stereo fold-down gains per main channel (used when the device has fewer channels).
    fold: [(f32, f32); MAX_CHANNELS],
    pub(crate) pending_len: usize,
    /// tangents fork: per main channel, the last [`HISTORY`] frames before `pending`'s, so the
    /// resampler reads across a block's edge as within a block (see `fill_mix`).
    hist: Vec<[f32; HISTORY]>,
    /// tangents fork: the session record's tap (see `session_rec`).
    session_tap: Option<Arc<crate::session_rec::SessionTap>>,
    /// tangents fork: a capture file played back over the output (see `session_rec::Listen`).
    listen: Option<Arc<crate::session_rec::Listen>>,
    read: f64,
    pub(crate) device_rate: f64,
    input: Option<Arc<record::InputRing>>,
    recording: bool,
    midi: Option<Arc<midi::MidiFeed>>,
    /// Live MIDI events of this callback not played yet: frames (session rate) until each is due.
    midi_pending: Vec<(i64, LiveMidi)>,
    /// The delay every live event gets so that all keep their spacing: one callback (frames).
    midi_delay: i64,
    /// Ports ([`midi_port_bit`]) that lost events and still have to let go of their notes in
    /// the engine: it is told with the next block it renders.
    midi_lost: u64,
    /// For each port (by the place of its bit in `midi_lost`), the time up to which its losses
    /// were dealt with at their mark in the queue: the port's flag for the same loss, seen a
    /// callback later, is not a second loss.
    midi_loss_seen: [i64; 64],
    /// For each port, the time of the last loss that was dealt with from the port's flag (and
    /// written to the take from it): the mark of that same loss, which gets into the queue only
    /// with the next event, is not a second loss.
    midi_flag_seen: [i64; 64],
    /// The transport speed of the last callback: the playhead moved at it while the events the
    /// next callback takes were arriving.
    midi_speed: f64,
    /// Times loop recording went back to the start of the loop since the take was last written
    /// to. A short loop goes round several times in one callback.
    midi_wraps: u8,
    /// tangents fork: held keys struck on a grid (see `repeat`).
    repeater: super::repeat::Repeater,
    /// tangents fork: the free-running tracks' clock (see `soundcraft_mix::FreeRun`): where
    /// playback started plus what has played since, straight through loop wraps.
    free_pos: Samples,
    /// The record pass a command of this callback ended, to be confirmed once the MIDI that
    /// arrived up to that command is written down.
    midi_ended: Option<u64>,
    /// The transport stopped while a record pass ran. The pass goes on until the command that
    /// ends it (the UI sends the two one after the other, and they may reach two callbacks):
    /// what arrived before the stop is still written down. The value is the time up to which
    /// that holds, which is when the transport stopped (after playback ran to its end by itself
    /// the UI ends the pass only when it notices; for a Stop it gives the time itself, a little
    /// earlier). The ages of the pass's last events are counted up to then.
    midi_stopped: Option<i64>,
    /// A command of this callback started a pass that the UI had begun while the transport was
    /// running: should the pass also end in this callback, its last read of the queue still
    /// counts from when it began.
    midi_started: bool,
    /// Called between taking the MIDI in and reading the commands, for tests of what arrives
    /// right there.
    #[cfg(test)]
    pub(crate) before_commands: Option<Box<dyn FnMut() + Send>>,
    /// Called after the callback has looked at the state of the pass and before it takes the
    /// MIDI in, for tests of what happens right there.
    #[cfg(test)]
    pub(crate) before_capture: Option<Box<dyn FnMut() + Send>>,
    /// Retired plugin instances go back to the UI thread to be dropped there.
    garbage: Sender<Vec<Box<dyn Plugin>>>,
    old_sessions: Option<SyncSender<Arc<Session>>>,
    /// Meters of blocks rendered while the UI held the shared snapshot (`try_lock` failed), so
    /// their peaks reach it with the next block instead of being lost.
    pub(crate) unsent: MeterSnapshot,
    /// tangents fork: blocks of a stop's tail still to render with nothing monitored, and how
    /// many in a row were quiet (see [`AudioState::tail_block`]).
    pub(crate) tail: usize,
    quiet: usize,
    /// tangents fork: what played at the stop, fading out; and how far everything still
    /// sounding has faded when the tails are to end too (see [`AudioState::hush`]).
    ending: Option<Ending>,
    hush: Option<usize>,
    /// tangents fork: frames of silence before a play asked for at an output time starts
    /// (`Cmd::PlayAt`), and frames until a stop asked for at one (`Cmd::StopAt`).
    wait: i64,
    stop_in: Option<i64>,
    /// Deleted tracks still to drop from the shared snapshot (it was locked when they went).
    forget_shared: Vec<TrackId>,
    /// tangents fork: the next session is another document: the instances go when it arrives
    /// (see `Player::anew`).
    anew: bool,
    /// tangents fork: the click on the output clock (see `beats`), and when the buffer about to
    /// be filled is heard (set by the device callback, taken by `fill`).
    clicks: super::beats::Clicks,
    pub(crate) out_ns: Option<u64>,
}

/// tangents fork: a stopped transport's tail. Blocks go on being rendered after a stop until the
/// output stays under [`TAIL_SILENT`] (about -100 dBFS) for [`TAIL_QUIET_S`], at most for
/// [`TAIL_MOST_S`].
pub(crate) const TAIL_SILENT: f32 = 1e-5;
pub(crate) const TAIL_QUIET_S: f64 = 0.5;
pub(crate) const TAIL_MOST_S: f64 = 30.0;

/// Live MIDI events the engine is handed in one block, within what every instrument's own event
/// queue holds. More than that due in one block wait for the next one ([`AudioState::due_midi`]).
pub(crate) const MIDI_EVENTS: usize = 256;

/// Live MIDI events waiting to be played: all that one callback can find in the queue from the
/// devices, on top of as many still waiting from the callbacks before. More than that counts as
/// lost input for the ports concerned (see `capture_midi`).
pub(crate) const MIDI_WAITING: usize = 2 * midi::INCOMING;

fn new_engine(sr: f32) -> MixEngine {
    let mut m = MixEngine::new(sr, BLOCK);
    m.midi = Vec::with_capacity(MIDI_EVENTS);
    m.set_external_instances(true);
    m.metronome = true;
    m
}

impl AudioState {
    pub(crate) fn new(
        rx: Receiver<Cmd>,
        shared: Arc<Shared>,
        session: Arc<Session>,
        device_rate: f64,
        garbage: Sender<Vec<Box<dyn Plugin>>>,
    ) -> Self {
        let sr = session.sample_rate.as_f64() as f32;
        let nch = main_channels(&session);
        AudioState {
            garbage,
            old_sessions: None,
            fold: fold_gains(&session),
            rx,
            shared,
            mix: new_engine(sr),
            session,
            pos: 0,
            playing: false,
            end: None,
            looped: None,
            region: false,
            region_back: 0,
            ends: None,
            pending: vec![vec![0.0; BLOCK]; nch],
            hist: vec![[0.0; HISTORY]; nch],
            pending_len: 0,
            session_tap: None,
            listen: None,
            read: 0.0,
            device_rate,
            input: None,
            recording: false,
            midi: None,
            midi_pending: Vec::with_capacity(MIDI_WAITING),
            midi_delay: 0,
            midi_lost: 0,
            midi_loss_seen: [i64::MIN; 64],
            midi_flag_seen: [i64::MIN; 64],
            midi_speed: 1.0,
            midi_wraps: 0,
            repeater: super::repeat::Repeater::default(),
            free_pos: 0,
            midi_ended: None,
            midi_stopped: None,
            midi_started: false,
            #[cfg(test)]
            before_commands: None,
            #[cfg(test)]
            before_capture: None,
            unsent: MeterSnapshot::default(),
            forget_shared: Vec::new(),
            anew: false,
            tail: 0,
            quiet: 0,
            ending: None,
            hush: None,
            wait: 0,
            stop_in: None,
            clicks: super::beats::Clicks::default(),
            out_ns: None,
        }
    }

    /// tangents fork: device frames from the first frame of this callback's buffer (its pair is
    /// noted before the callback fills it, see `stream`) to `at_ns`, at the session's rate.
    fn frames_until(&self, at_ns: u64) -> i64 {
        let Some((_, ns)) = self.shared.heard.get() else { return 0 };
        ((at_ns as f64 - ns as f64) * self.session.sample_rate.as_f64() / 1e9).round() as i64
    }

    fn drain(&mut self) {
        let mut changed = false;
        while let Ok(c) = self.rx.try_recv() {
            // tangents fork: inserts put in another order move their instances first.
            let c = match c {
                Cmd::SessionMoved(s, instances, moves) => {
                    for (t, to) in &moves {
                        self.mix.move_inserts(*t, to);
                    }
                    Cmd::Session(s, instances)
                }
                c => c,
            };
            match c {
                Cmd::Input(r) => self.input = Some(r),
                Cmd::NoteMutes(m) => self.mix.note_mutes = Some(m),
                Cmd::Swing(s) => self.mix.swing = Some(s),
                // The index before is still held by the player (`Side::note_index`): not freed here.
                Cmd::NoteIndex(i) => self.mix.note_index = i,
                // Held by the player as well (`Handed`): the one before is not freed here.
                Cmd::Watchdog(w) => self.mix.watchdog = Some(w),
                Cmd::LiveTargets(t) => self.mix.live_targets = Some(t),
                Cmd::Click(on) => self.mix.click = on,
                Cmd::MidiOut(o) => self.mix.midi_out = Some(o),
                Cmd::FreeRun(f) => self.mix.free_run = Some(f),
                Cmd::Variance(v) => self.mix.variance = Some(v),
                Cmd::Stops(x) => self.mix.stops = Some(x),
                Cmd::Grains(g) => self.mix.grains = Some(g),
                Cmd::PitchMaps(m) => self.mix.pitch_maps = Some(m),
                // The table before is still held by the player (`set_stretches`): not freed here.
                Cmd::Stretches(k) => self.mix.stretches = Some(k),
                // Likewise held by the player (`set_warps`).
                Cmd::Warps(w) => self.mix.warps = Some(w),
                // Likewise held by the player (`set_modulation`).
                Cmd::Modulation(m) => self.mix.modulation = Some(m),
                Cmd::SessionTap(t) => self.session_tap = Some(t),
                Cmd::Listen(l) => self.listen = Some(l),
                Cmd::Midi(f) => {
                    self.mix.midi_ports = Some(Arc::clone(f.ports()));
                    self.midi = Some(f);
                    // Another feed: releases of what is held now would never come.
                    self.midi_pending.clear();
                    self.midi_lost = u64::MAX;
                    // Its times are on its own clock.
                    self.midi_loss_seen = [i64::MIN; 64];
                    self.midi_flag_seen = [i64::MIN; 64];
                }
                Cmd::Anew => self.anew = true,
                // Made a plain session above.
                Cmd::SessionMoved(..) => {}
                Cmd::Forget(gone) => {
                    self.unsent.forget(&gone);
                    if self.forget_shared.is_empty() {
                        self.forget_shared = gone;
                    } else {
                        self.forget_shared.extend_from_slice(&gone);
                    }
                    self.forget_meters();
                }
                Cmd::Recording(r, pass) => {
                    self.recording = r;
                    self.midi_wraps = 0;
                    self.midi_stopped = None;
                    // The pass has begun here: its start is no longer waited for.
                    if r && let Some(feed) = &self.midi {
                        self.midi_started = self.playing && feed.begin_pending();
                        feed.pass_begun();
                    }
                    // The UI thread waits for this pass before it builds the clips. It is told
                    // once the callback has also taken what arrived since it last looked at the
                    // MIDI queue (see `fill`).
                    if !r && pass != 0 {
                        self.midi_ended = Some(self.midi_ended.map_or(pass, |p| p.max(pass)));
                    }
                }
                Cmd::Session(s, instances) => {
                    changed = true;
                    if (s.sample_rate.as_f64() - self.session.sample_rate.as_f64()).abs() > 0.5 {
                        let mut old = std::mem::replace(&mut self.mix, new_engine(s.sample_rate.as_f64() as f32));
                        let _ = self.garbage.send(old.drain_plugins());
                        (self.ending, self.hush) = (None, None);
                        self.mix.note_mutes = old.note_mutes.take();
                        self.mix.swing = old.swing.take();
                        self.mix.warps = old.warps.take();
                        self.mix.note_index = old.note_index.take();
                        self.mix.watchdog = old.watchdog.take();
                        self.mix.live_targets = old.live_targets.take();
                        self.mix.click = old.click;
                        self.mix.midi_out = old.midi_out.take();
                        self.mix.free_run = old.free_run.take();
                        self.mix.variance = old.variance.take();
                        self.mix.stops = old.stops.take();
                        self.mix.grains = old.grains.take();
                        self.mix.pitch_maps = old.pitch_maps.take();
                        self.mix.stretches = old.stretches.take();
                        self.mix.modulation = old.modulation.take();
                        self.mix.midi_ports = self.midi.as_ref().map(|f| Arc::clone(f.ports()));
                    }
                    if std::mem::take(&mut self.anew) {
                        // Another document: every instance is made anew for it (the next
                        // render's sync), the hosted ones are among `instances`.
                        (self.ending, self.hush) = (None, None);
                        let _ = self.garbage.send(self.mix.drain_plugins());
                    }
                    self.mix.adopt(instances);
                    // The main format changed (a document edit, not steady state): resize.
                    let nch = main_channels(&s);
                    if self.pending.len() != nch {
                        self.pending = vec![vec![0.0; BLOCK]; nch];
                        self.hist = vec![[0.0; HISTORY]; nch];
                        self.pending_len = 0;
                        self.read = 0.0;
                    }
                    self.fold = fold_gains(&s);
                    // tangents fork: another tempo (or rate): the transport stays on its beat.
                    if s.tempo != self.session.tempo || s.sample_rate != self.session.sample_rate {
                        self.retime(&s);
                    }
                    let old = std::mem::replace(&mut self.session, s);
                    if let Some(tx) = &self.old_sessions {
                        let _ = tx.try_send(old);
                    }
                }
                Cmd::OldSessions(tx) => self.old_sessions = Some(tx),
                Cmd::PlayAt { from, end, looped, at_ns } => {
                    self.start(from, end, looped);
                    // Silent until `at_ns`; past it already, as far on as it would be by now.
                    let frames = self.frames_until(at_ns);
                    self.wait = frames.max(0);
                    if frames < 0 {
                        let mut pos = from - frames;
                        if let Some(l) = self.looped.filter(|l| l.end > l.start && pos >= l.end) {
                            pos = l.start + (pos - l.start).rem_euclid(l.end - l.start);
                        }
                        (self.pos, self.free_pos) = (pos, pos);
                    }
                }
                Cmd::StopAt(at_ns) => {
                    // What is left of the last block plays first in this buffer.
                    let unread = (self.pending_len as f64 - self.read).round() as i64;
                    self.stop_in = self.playing.then(|| (self.wait + self.frames_until(at_ns) - unread).max(0));
                }
                Cmd::Play { from, end, looped } => self.start(from, end, looped),
                Cmd::Loop(looped) => {
                    // Only a looping transport takes new bounds (a pass to an end stays one).
                    if self.looped.is_some() {
                        self.looped = looped.filter(|r| super::loops(*r));
                    }
                }
                Cmd::Bounds(b) => self.set_bounds(&b),
                Cmd::Stop => self.stop_now(),
                Cmd::Silence => self.hush(),
                Cmd::Beats(b) => self.clicks.set(b),
                Cmd::ClickShot(accent, gain) => {
                    if self.clicks.shot(accent, gain, self.device_rate) {
                        self.shared.clicks.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Cmd::Shift(by) => self.shift(by),
                Cmd::Locate(at) => {
                    // What still rings after a stop fades (tangents fork); playing, it is cut.
                    let fades = self.hush_fades();
                    self.hush();
                    self.midi_stopped = None;
                    self.pos = at;
                    self.free_pos = at;
                    self.set_region_back(0);
                    if let Some((end, whole)) = self.ends {
                        self.end = Some(if at >= end { whole } else { end });
                    }
                    self.shared.free_position.store(at, Ordering::Relaxed);
                    self.shared.heard.landed();
                    self.mix.free_shift = 0;
                    if !fades {
                        self.pending_len = 0;
                        self.read = 0.0;
                        self.hist.iter_mut().for_each(|h| *h = [0.0; HISTORY]);
                    }
                }
            }
        }
        if changed {
            // Place adopted instances now (not only once playback starts), so editors see them;
            // `sync` creates no third-party plugins here.
            self.mix.ensure_synced(&self.session);
        }
        self.send_garbage();
        self.shared.playing.store(self.playing, Ordering::Relaxed);
    }

    /// Playback stops (`Cmd::Stop`, or a stop asked for at an output time reached).
    fn stop_now(&mut self) {
        self.midi_stopped = (self.playing && self.recording).then(|| self.midi.as_ref().map_or(i64::MAX, |f| f.clock()));
        // The effects' tails ring out (tangents fork): blocks go on being rendered
        // until they are quiet, even with nothing monitored.
        // A stop while stopped ends them, as a locate does.
        let tails = self.playing;
        // What plays fades out first (tangents fork); nothing did yet while a start waits.
        if self.playing && self.wait == 0 {
            self.end_softly(true);
        } else if self.playing {
            self.reset_mix(false);
        }
        (self.wait, self.stop_in) = (0, None);
        self.shared.playing.store(false, Ordering::Relaxed);
        self.quiet = 0;
        self.playing = false;
        self.end = None;
        self.ends = None;
        self.looped = None;
        if tails {
            self.tail = self.tail_blocks(TAIL_MOST_S);
        } else {
            self.hush();
        }
        // The meters read the stop at once (what the tail renders comes after).
        self.unsent.silence();
        if let Ok(mut m) = self.shared.meters.try_lock() {
            m.silence();
        }
    }

    /// tangents fork: what plays now fades out from here (see [`Ending`]).
    fn end_softly(&mut self, instruments: bool) {
        self.ending = Some(Ending {
            pos: self.pos,
            free: self.free_pos,
            region_back: self.region_back,
            looped: self.looped,
            region: self.region,
            recording: self.recording,
            instruments,
            done: 0,
        });
    }

    /// tangents fork: whether [`AudioState::hush`] fades: something may still sound after a stop,
    /// and no live input goes on that the fade would interrupt.
    fn hush_fades(&self) -> bool {
        !self.playing && self.ringing() && !self.monitoring()
    }

    /// tangents fork: every sound ends, the effects' tails too: faded out after a stop, else at
    /// once.
    fn hush(&mut self) {
        let fades = self.hush_fades();
        self.tail = 0;
        if fades {
            self.hush.get_or_insert(0);
        } else {
            self.ending = None;
            self.reset_mix(true);
        }
    }

    /// tangents fork: blocks are still to be rendered after a stop: a fade or the effects' tails.
    fn ringing(&self) -> bool {
        self.tail > 0 || self.ending.is_some() || self.hush.is_some()
    }

    /// A keyboard plays through record-enabled and input-monitored MIDI and instrument tracks.
    fn midi_live(&self) -> bool {
        self.midi.as_ref().is_some_and(|f| f.connected() > 0)
            && self.session.tracks.iter().any(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Midi) && midi_thru(t))
    }

    /// Live input is heard, the transport running or not.
    fn monitoring(&self) -> bool {
        self.midi_live() || (self.input.is_some() && self.session.tracks.iter().any(|t| t.mixer.input_monitor || t.mixer.record_arm))
    }

    /// Playback starts at `from` (`Cmd::Play`).
    fn start(&mut self, from: Samples, end: Option<Samples>, looped: Option<Range>) {
        // A cued session capture begins with playback (tangents fork).
        if let Some(tap) = &self.session_tap {
            tap.cue(false);
        }
        self.pos = from;
        self.free_pos = from;
        self.shared.heard.landed();
        self.mix.free_shift = 0;
        self.end = end;
        self.ends = None;
        self.looped = looped.filter(|r| super::loops(*r));
        self.region = false;
        self.set_region_back(0);
        self.midi_wraps = 0;
        self.midi_stopped = None;
        self.playing = true;
        self.pending_len = 0;
        self.read = 0.0;
        // Tails still ringing from the last stop run on into the start, uncut
        // (tangents fork).
        self.tail = 0;
        self.ending = None;
        let hushed = self.hush.take().is_some();
        self.reset_mix(hushed);
        (self.wait, self.stop_in) = (0, None);
    }

    fn set_region_back(&mut self, back: Samples) {
        self.region_back = back;
        self.shared.region_back.store(back, Ordering::Relaxed);
    }

    /// Where playback goes round or ends from now on (`Cmd::Bounds`; see [`super::Bounds`]). Not
    /// a seek: nothing sounding is cut.
    fn set_bounds(&mut self, b: &super::Bounds) {
        if !self.playing {
            return;
        }
        let r = b.range;
        self.looped = Some(r).filter(|r| b.looped && super::loops(*r));
        self.region = b.region && self.looped.is_some();
        self.ends = (!b.looped).then_some((r.end, b.whole));
        self.end = self.ends.map(|(end, whole)| if self.pos > end { whole } else { end });
        // Past a region set behind the playhead: into it, on the same beat.
        if self.region && self.pos > r.end {
            self.go_round(r.start + (self.pos - r.start).rem_euclid(r.end - r.start));
        }
    }

    /// Round the loop to `to`: seamless, not a seek (nothing sounding is cut). A region's wrap
    /// takes the pass-counting clock back too.
    fn go_round(&mut self, to: Samples) {
        self.mix.loop_wrap(self.pos, to);
        if self.region {
            self.set_region_back(self.region_back + self.pos - to);
        }
        self.pos = to;
    }

    /// The instruments silenced (every note ends), the effects too when `effects`; counted (see
    /// `Player::resets`).
    fn reset_mix(&mut self, effects: bool) {
        if effects {
            self.mix.reset();
        } else {
            self.mix.reset_dry();
        }
        self.shared.resets.fetch_add(1, Ordering::Relaxed);
    }

    /// tangents fork: the tempo (or the rate) changes to `new`'s. Everything the transport
    /// keeps in samples moves to the same musical place on the new grid: the playhead, the loop
    /// and the end (so the loop wraps on the new bar line), the free clock with the landed
    /// origins of started tracks (bar-locked loops and pattern passes stay on their bar and
    /// pass) and the clock MIDI out is timed by. Keep-playing one-shots play at their own speed
    /// whatever the tempo: their clock runs straight on (`MixEngine::free_shift`). Not a seek:
    /// held notes and ringing effects go on.
    fn retime(&mut self, new: &Session) {
        let old = Arc::clone(&self.session);
        let map = |at: Samples| retimed(&old, new, at);
        let pos = map(self.pos);
        self.mix.moved(self.pos, pos);
        self.pos = pos;
        self.looped = self.looped.map(|l| Range { start: map(l.start), end: map(l.end) }).filter(|r| super::loops(*r));
        self.end = self.end.map(map);
        let free = map(self.free_pos);
        self.set_region_back(free - map(self.free_pos - self.region_back));
        self.ends = self.ends.map(|(a, b)| (map(a), map(b)));
        self.mix.free_shift = self.mix.free_shift.saturating_add(self.free_pos.saturating_sub(free));
        self.free_pos = free;
        if let Some((at, ns)) = self.shared.heard.get() {
            self.shared.heard.note(map(at), ns);
        }
        if let Some(stops) = &self.mix.stops {
            let free_run = self.mix.free_run.as_deref();
            stops.retime(map, |t| free_run.is_some_and(|f| f.locked(t).is_none() && f.mode(t).is_some()));
        }
        self.repeater.retime(map);
        self.shared.position.store(self.pos, Ordering::Relaxed);
        self.shared.free_position.store(self.free_pos, Ordering::Relaxed);
    }

    /// tangents fork: the music moved `by` samples earlier on the timeline (see
    /// [`super::Player::shift`]): the playhead (wrapped into the loop) and the free clock go
    /// back with it, the landed origins of started tracks too; keep-playing one-shots run on on
    /// their own clock. Not a seek: held notes and ringing effects go on.
    fn shift(&mut self, by: Samples) {
        if !self.playing || by == 0 {
            return;
        }
        let pos = match self.looped {
            Some(r) if r.end > r.start => r.start + (self.pos - by - r.start).rem_euclid(r.end - r.start),
            _ => self.pos - by,
        };
        if self.region {
            self.set_region_back(self.region_back + self.pos - by - pos);
        }
        self.mix.moved(self.pos, pos);
        self.pos = pos;
        let map = |at: Samples| at - by;
        self.mix.free_shift = self.mix.free_shift.saturating_add(by);
        self.free_pos = map(self.free_pos);
        if let Some((at, ns)) = self.shared.heard.get() {
            self.shared.heard.note(map(at), ns);
        }
        if let Some(stops) = &self.mix.stops {
            let free_run = self.mix.free_run.as_deref();
            stops.retime(map, |t| free_run.is_some_and(|f| f.locked(t).is_none() && f.mode(t).is_some()));
        }
        self.shared.position.store(self.pos, Ordering::Relaxed);
        self.shared.free_position.store(self.free_pos, Ordering::Relaxed);
    }

    fn send_garbage(&mut self) {
        let g = self.mix.take_retired();
        if !g.is_empty() {
            let _ = self.garbage.send(g);
        }
    }

    /// Events of the ports in `lost` ([`midi_port_bit`]) will not be played, and any of them may
    /// have been a note-off or a pedal release. What is still queued from those ports goes too,
    /// so that no note-on from before the loss is played after the release, and the engine lets
    /// go of what the ports hold at its next block.
    fn midi_lost(&mut self, lost: u64) {
        if lost == 0 {
            return;
        }
        self.midi_pending.retain(|(_, e)| lost & midi_port_bit(e.port) == 0);
        self.midi_lost |= lost;
    }

    /// The transport speed now, as a factor.
    fn speed(&self) -> f64 {
        (f64::from(self.shared.speed.load(Ordering::Relaxed)) / 1000.0).clamp(0.1, 4.0)
    }

    /// Session frames to a device frame at the transport speed `speed`.
    /// tangents fork: blocks of [`BLOCK`] frames in `secs` seconds.
    fn tail_blocks(&self, secs: f64) -> usize {
        ((secs * self.session.sample_rate.as_f64()) / BLOCK as f64).ceil() as usize
    }

    /// tangents fork: a block of a stopped transport's tail was rendered. Once the output has
    /// been quiet for [`TAIL_QUIET_S`] (or the tail ran [`TAIL_MOST_S`]: a delay feeding back for
    /// good), the tail is over. With nothing `monitoring` the effects are reset then and nothing
    /// more is rendered, as before the stop: no idle cost, and no stale tail waiting in them for
    /// the next start. Monitored, blocks go on anyway and live notes may sound: nothing is reset.
    fn tail_block(&mut self, monitoring: bool) {
        let n = self.pending_len.min(BLOCK);
        let loud = self.pending.iter().any(|c| c.iter().take(n).any(|x| x.abs() > TAIL_SILENT));
        self.quiet = if loud { 0 } else { self.quiet + 1 };
        self.tail = self.tail.saturating_sub(1);
        if self.quiet >= self.tail_blocks(TAIL_QUIET_S) {
            self.tail = 0;
        }
        if self.tail == 0 && !monitoring {
            self.reset_mix(true);
        }
    }

    fn step(&self, speed: f64) -> f64 {
        self.session.sample_rate.as_f64() / self.device_rate.max(1.0) * speed
    }

    /// Take the MIDI events that arrived since the callback last looked. `fill` does that before
    /// this callback's commands are read, with the state of the pass as it was then (`pass`), so
    /// that what was played up to a Stop still belongs to the pass; and once more after a command
    /// that ended a pass, for what arrived in between. `callback` is the length of the callback
    /// in session frames, `speed` the transport speed the events' ages are counted at.
    ///
    /// Of a pass that was ended, only what arrived up to the Stop is written down
    /// ([`midi::MidiFeed::record_until`], asked for every entry); the rest is played like any
    /// live input. Of a pass the UI has begun during playback whose command has not been read
    /// yet, what arrived since it began is written down already
    /// ([`midi::MidiFeed::record_from`]).
    ///
    /// Recording and playing are separate from here on. While a pass runs, each event is written
    /// to the take now, at the position it arrived at (the position of this callback less the
    /// event's age). To be heard, each is due `callback` session frames after it arrived, so that
    /// events keep their spacing instead of bunching up at the start of a block; that countdown
    /// is only for playing and never moves the recorded position.
    ///
    /// An age is real time; the playhead covered it at the transport speed of the callback
    /// before this one (half speed: half as many session frames). That speed is kept from then:
    /// by now the UI may have set another (it puts the speed back before a Stop). A callback
    /// reads the speed once, and renders at the very speed it keeps for the next one.
    ///
    /// To be played, events stay in the order they arrived in: one is never due before an
    /// earlier one that is still waiting (a callback shorter than the one before would
    /// otherwise put a release ahead of its note-on).
    ///
    /// Lost input has its place in that order. The events of a lost port that arrived before
    /// the loss are written to the take but not played (their releases may be missing); the mark
    /// follows them in the take; what arrived after the loss comes after the mark and is played,
    /// after the engine let go of the port's notes at the start of its next block. Every port
    /// has its own time of loss, so one port's loss does not take along what another sent.
    ///
    /// A loss from a full queue also has a mark in the queue itself, ahead of the first event
    /// that fitted again. That is its exact place even when the port's flag was raised after
    /// this callback read the flags (the queue was drained meanwhile and a new note got in): the
    /// mark is dealt with where it stands, and the flag, seen by the next callback, is known to
    /// be the same loss (`midi_loss_seen`) instead of ending the new note. The other way round,
    /// a loss told by the flag whose mark gets into the queue later is in the take once
    /// (`midi_flag_seen`). A mark is stamped with the time of its loss: when the port's last loss
    /// is later than that (the port overflowed, played on and was then closed), that later loss
    /// keeps its own mark.
    fn capture_midi(&mut self, callback: i64, speed: f64, pass: Pass) {
        let Some(feed) = &self.midi else { return };
        // The loss flags first, then the time they stand for: see `MidiFeed::take_lost`.
        let mut input_lost = feed.take_lost();
        let now = feed.clock();
        // A flag for a loss that was already met at its mark in the queue is not a new loss.
        // Losses are followed whenever a pass runs or may begin while the queue is read (the
        // transport is running): whether one is written to the take is decided for each, like
        // for an event, by when it happened (`TakeWriter::within`).
        let record = pass.record || pass.playing;
        // When each flagged port lost its input, by the place of its bit.
        let mut lost_time = [i64::MIN; 64];
        let flagged = input_lost;
        for bit in (0..64u8).filter(|b| flagged & (1u64 << b) != 0) {
            let seen = self.midi_loss_seen.get(usize::from(bit)).copied().unwrap_or(i64::MIN);
            let at = feed.lost_at(bit_port(bit));
            // Nor is one for a loss that was dealt with from an earlier flag: a port closed
            // while the callback was reading the queue is met there through the mark of its
            // overflow, and its own flag comes a callback later.
            let told = seen.max(self.midi_flag_seen.get(usize::from(bit)).copied().unwrap_or(i64::MIN));
            if at <= told {
                input_lost &= !(1u64 << bit);
                continue;
            }
            // The flag may stand for two losses: the queue overflowed, and the port was closed
            // later. The overflow comes first when nothing has told of it yet (not its mark in
            // the queue, not an earlier flag): it has its own time, and nothing of the port got
            // into the queue between the two.
            let overflow = feed.overflow_at(bit_port(bit));
            let at = if overflow > told { overflow.min(at) } else { at };
            if let Some(t) = lost_time.get_mut(usize::from(bit)) {
                *t = at;
            }
        }
        let per_us = self.session.sample_rate.as_f64() / 1e6 * speed;
        let frames = |since: i64| (now.saturating_sub(since).max(0) as f64 * per_us) as i64;
        // For the take, ages are counted up to when the transport stopped, if it has: the
        // playhead stands still since then, and the time gone by since is not part of an age.
        let take_now = now.min(pass.until);
        let take_frames = |since: i64| (take_now.saturating_sub(since).max(0) as f64 * per_us) as i64;
        self.midi_delay = callback;
        if input_lost != 0 {
            // What is already waiting from those ports came before the loss.
            self.midi_pending.retain(|(_, e)| input_lost & midi_port_bit(e.port) == 0);
            self.midi_lost |= input_lost;
        }
        let mut take = TakeWriter {
            feed,
            pos: pass.pos,
            looped: pass.looped,
            wraps: std::mem::take(&mut self.midi_wraps),
            running: pass.running,
            playing: pass.playing,
            begun: pass.begun,
            until: pass.until,
            stopped: pass.stopped,
        };
        // The lost ports whose mark is not in the take yet. Each goes in where its loss was.
        let mut marks = if record { input_lost } else { 0 };
        let mut unplayed = 0u64;
        while let Some((stamp, e)) = feed.next() {
            let age = frames(stamp);
            let take_age = take_frames(stamp);
            if e.status == midi::RecordedMidi::LOST {
                // The queue dropped events of this port here. What it sent before is above and
                // may lack its releases: it is not played, and the engine lets go of the port's
                // notes at its next block. What follows was sent after the loss and plays.
                let bit = midi_port_bit(e.port);
                let place = usize::from(e.port).min(63);
                // The port's flag told of this very loss before the mark got into the queue.
                let told = stamp <= self.midi_flag_seen.get(place).copied().unwrap_or(i64::MIN);
                // The port lost its input again later (it was closed after it played on): the
                // flag stands for that loss too, whose mark stays owed and goes in at its own
                // time.
                let again = feed.lost_at(e.port);
                if again <= stamp {
                    marks &= !bit;
                } else if input_lost & bit != 0
                    && let Some(t) = lost_time.get_mut(place)
                    && *t <= stamp
                {
                    // Dealt with in this callback (what the port sent up to it is not played,
                    // see below), at its own mark in the queue if it has one, else at the end.
                    // A loss the flag told of that is later than this mark keeps its own time:
                    // an overflow whose mark never got into the queue comes before the close.
                    *t = again;
                }
                if record && !told {
                    while let Some((other, at)) = next_mark(&lost_time, marks, stamp) {
                        take.lost(at, take_frames(at).min(callback).max(take_age), other);
                        flag_seen(&mut self.midi_flag_seen, other, at);
                        marks &= !other;
                    }
                    take.lost(stamp, take_age, bit);
                }
                self.midi_pending.retain(|(_, p)| bit & midi_port_bit(p.port) == 0);
                self.midi_lost |= bit;
                if let Some(seen) = self.midi_loss_seen.get_mut(place) {
                    *seen = (*seen).max(stamp);
                }
                continue;
            }
            if record {
                while let Some((bit, at)) = next_mark(&lost_time, marks, stamp) {
                    // Not older than this callback's own events, nor newer than this one.
                    take.lost(at, take_frames(at).min(callback).max(take_age), bit);
                    flag_seen(&mut self.midi_flag_seen, bit, at);
                    marks &= !bit;
                }
            }
            // What the repeated keys played before it (tangents fork, see `repeat`).
            take.repeated(&mut self.repeater, take_age, take_now, per_us);
            // Asked for every event: a pass may begin while the queue is being read.
            take.event(stamp, take_age, &e);
            // From before its port's loss: its release may be among what was lost.
            if input_lost & midi_port_bit(e.port) != 0 && stamp <= feed.lost_at(e.port) {
                continue;
            }
            if self.midi_pending.len() < self.midi_pending.capacity() {
                // Due a callback after it arrived, and not before what arrived ahead of it: the
                // list is in order of arrival, so its last entry is the latest due.
                let due = callback.saturating_sub(age).max(0);
                let due = self.midi_pending.last().map_or(due, |(last, _)| due.max(*last));
                self.midi_pending.push((due, e));
            } else {
                // More than can wait: this event is not played (it is recorded), and its port
                // lets go of its notes.
                unplayed |= midi_port_bit(e.port);
            }
        }
        take.repeated(&mut self.repeater, i64::MIN, take_now, per_us);
        self.repeater.forget_logged();
        if record {
            // Nothing arrived after these losses: their marks close the callback's events.
            while let Some((bit, at)) = next_mark(&lost_time, marks, i64::MAX) {
                take.lost(at, take_frames(at).min(callback), bit);
                flag_seen(&mut self.midi_flag_seen, bit, at);
                marks &= !bit;
            }
            take.flush();
        }
        // Every loss a flag told of was dealt with here, up to its time: the same loss told
        // again (by its mark in the queue, or by a flag raised while the queue was read) is
        // not news.
        for bit in (0..64u8).filter(|b| input_lost & (1u64 << b) != 0) {
            flag_seen(&mut self.midi_flag_seen, 1u64 << bit, lost_time.get(usize::from(bit)).copied().unwrap_or(i64::MIN));
        }
        self.midi_lost(unplayed);
    }

    /// Nothing plays live MIDI: let the queued events go, so that they do not sound late. Their
    /// releases go with them, so every port lets go of its notes when the engine runs again.
    /// (A take already has them: `capture_midi` wrote them down.)
    fn drop_midi(&mut self) {
        self.midi_pending.clear();
        self.midi_lost = u64::MAX;
    }

    /// Hand the engine the live MIDI events due in the next `n` frames, at most [`MIDI_EVENTS`]:
    /// the rest of a dense burst follows at the start of the next block, in order.
    fn due_midi(&mut self, n: usize) {
        self.mix.midi.clear();
        // Ports that lost events let go of their notes at the start of this block.
        self.mix.midi_lost = std::mem::take(&mut self.midi_lost);
        let frames = i64::try_from(n).unwrap_or(i64::MAX);
        let out = &mut self.mix.midi;
        self.midi_pending.retain_mut(|(due, e)| {
            // The list is in order of due time, so once the block is full all that follows waits.
            if *due >= frames || out.len() >= MIDI_EVENTS {
                *due = due.saturating_sub(frames).max(0);
                return true;
            }
            out.push(LiveMidi { offset: u32::try_from(*due).unwrap_or(0), ..*e });
            false
        });
    }

    /// Render the next block at the session rate into `pending`.
    fn render_next(&mut self, quantum: usize) {
        let mut n = quantum.clamp(1, BLOCK);
        // tangents fork: a play asked for at an output time is silent until then.
        if self.playing && self.wait > 0 {
            let n = n.min(usize::try_from(self.wait).unwrap_or(BLOCK));
            for c in &mut self.pending {
                c[..n].iter_mut().for_each(|x| *x = 0.0);
            }
            self.pending_len = n;
            self.wait -= n as i64;
            return;
        }
        // tangents fork: a stop asked for at an output time, reached.
        if self.playing && self.stop_in.is_some_and(|s| s <= 0) {
            self.stop_in = None;
            self.stop_now();
        }
        if self.playing && let Some(s) = self.stop_in {
            n = n.min(usize::try_from(s).unwrap_or(BLOCK).max(1));
        }
        if let Some(l) = self.looped
            && self.pos >= l.end
        {
            self.go_round(l.start);
            // A cued session capture begins here; a running one counts the pass (tangents fork).
            if let Some(tap) = &self.session_tap {
                tap.cue(true);
            }
            if self.playing && self.recording {
                self.midi_wraps = self.midi_wraps.saturating_add(1);
            }
        }
        if let Some(l) = self.looped {
            n = n.min(usize::try_from((l.end - self.pos).max(1)).unwrap_or(BLOCK));
        } else if let Some(e) = self.end {
            if self.pos >= e {
                // A record pass is not over yet: the UI ends it. What was played up to here
                // still belongs to it.
                if self.playing && self.recording {
                    self.midi_stopped = Some(self.midi.as_ref().map_or(i64::MAX, |f| f.clock()));
                }
                self.playing = false;
                self.end = None;
                self.ends = None;
                self.shared.playing.store(false, Ordering::Relaxed);
                // Its effects' tails ring out as after a stop (tangents fork).
                self.tail = self.tail_blocks(TAIL_MOST_S);
                self.quiet = 0;
                self.end_softly(false);
            } else {
                n = n.min(usize::try_from(e - self.pos).unwrap_or(BLOCK));
            }
        }
        // tangents fork: after a stop, what played goes on from its own playhead while it fades.
        let fade = stop_fade_frames(self.session.sample_rate.as_f64() as f32);
        let ending = self.ending.take().map(|mut e| {
            if let Some(l) = e.looped {
                if e.pos >= l.end {
                    self.mix.loop_wrap(e.pos, l.start);
                    if e.region {
                        e.region_back += e.pos - l.start;
                    }
                    e.pos = l.start;
                }
                n = n.min(usize::try_from((l.end - e.pos).max(1)).unwrap_or(BLOCK));
            }
            e
        });
        if let Some(ring) = &self.input {
            let ch = ring.channels.load(Ordering::Relaxed).max(1);
            if self.mix.input.len() != ch {
                self.mix.input = vec![vec![0.0; BLOCK]; ch];
            }
            ring.pop_into(&mut self.mix.input, n, self.session.sample_rate.hz());
        }
        self.due_midi(n);
        if let Some(feed) = &self.midi {
            let block = super::repeat::Block {
                pos: self.pos,
                free: self.free_pos,
                clock: if self.playing { 0 } else { feed.clock() },
                frames: n as i64,
                playing: self.playing,
            };
            self.repeater.block(feed.repeat(), &self.session, block, &mut self.mix.midi);
        }
        let (pos, free_pos) = ending.map_or((self.pos, self.free_pos), |e| (e.pos, e.free));
        let (region, region_back) = ending.map_or((self.region, self.region_back), |e| (e.region, e.region_back));
        let sounding = self.playing || ending.is_some();
        self.mix.stopping = ending.map(|e| StopFade { done: e.done, instruments: e.instruments });
        self.mix.monitor_only = !sounding;
        self.mix.recording = self.recording || ending.is_some_and(|e| e.recording);
        self.mix.free_clock = sounding.then_some(free_pos - region_back);
        self.mix.region_back = region_back;
        self.mix.region = region;
        self.mix.looped = ending.map_or(self.looped, |e| e.looped).filter(|_| sounding);
        // When this block is heard (tangents fork, for MIDI out): the free clock heard at the
        // device's last callback, moved on to where this block starts.
        self.mix.out_ns = if self.mix.midi_out.is_some() {
            let rate = self.session.sample_rate.as_f64().max(1.0);
            self.shared.heard.get().map(|(at, ns)| ns as f64 + (free_pos - at) as f64 * 1e9 / rate)
        } else {
            None
        };
        // A capture takes the mix before main's mastering preview (tangents fork).
        self.mix.capturing = self.session_tap.as_ref().is_some_and(|t| t.armed());
        self.mix.render(&self.session, pos, n, &mut self.pending);
        if let Some(done) = self.hush {
            fade_stop(&mut self.pending, n, done, self.session.sample_rate.as_f64() as f32);
        }
        self.shared.scope.write(&self.pending, n);
        if let Some(tap) = self.session_tap.as_ref().filter(|_| self.mix.capturing) {
            tap.write(self.mix.captured(), n, None, self.session.sample_rate.hz());
        }
        self.send_garbage();
        self.pending_len = n;
        // (The meters read the stop at once: not what fades.)
        if ending.is_none() {
            self.publish_meters();
        }
        if let Some(mut e) = ending {
            e.pos += n as i64;
            e.free += n as i64;
            e.done += n;
            // Until the fade has come through the delay compensation too.
            let most = fade + self.mix.delay().min(self.session.sample_rate.hz() as usize);
            if e.done < most {
                self.ending = Some(e);
            } else if e.instruments {
                self.mix.reset_faded();
                self.shared.resets.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(done) = self.hush {
            self.hush = Some(done + n).filter(|d| *d < fade);
            if self.hush.is_none() {
                self.ending = None;
                self.reset_mix(true);
            }
        }
        if self.playing {
            if let Some(s) = &mut self.stop_in {
                *s -= n as i64;
            }
            self.pos += n as i64;
            self.free_pos += n as i64;
            self.shared.free_position.store(self.free_pos, Ordering::Relaxed);
            self.shared.position.store(self.pos, Ordering::Relaxed);
        }
    }

    /// See `Driver::feed_start`.
    pub(crate) fn feed_start(&mut self, from: Samples) {
        self.drain();
        self.mix.sync(&self.session);
        // A block at the settings before the effects start afresh, so none glides to them.
        self.mix.feed = Some(vec![vec![0.0; BLOCK]; 2]);
        self.feed(&mut [0.0; 2]);
        self.mix.reset();
        self.pos = from;
    }

    pub(crate) fn feed_delay(&self) -> usize {
        self.mix.main_latency(&self.session)
    }

    /// See `Driver::feed`.
    pub(crate) fn feed(&mut self, io: &mut [f32]) {
        self.drain();
        // What the hand did to its effects meanwhile (a contraption knocked), at the next block.
        if let Some(midi) = &self.midi {
            while let Some((_, e)) = midi.next() {
                if e.status != midi::RecordedMidi::LOST && self.midi_pending.len() < self.midi_pending.capacity() {
                    self.midi_pending.push((0, e));
                }
            }
        }
        for part in io.chunks_mut(BLOCK * 2) {
            let n = part.len() / 2;
            self.due_midi(n);
            if let Some([l, r]) = self.mix.feed.as_deref_mut() {
                for (f, (l, r)) in part.as_chunks::<2>().0.iter().zip(l.iter_mut().zip(r)) {
                    (*l, *r) = (f[0], f[1]);
                }
            }
            self.mix.monitor_only = false;
            self.mix.render(&self.session, self.pos, n, &mut self.pending);
            self.send_garbage();
            self.publish_meters();
            self.pos += n as i64;
            for (i, f) in part.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                for (x, c) in f.iter_mut().zip(&self.pending) {
                    *x = c.get(i).copied().unwrap_or(0.0);
                }
            }
        }
    }

    /// Drop deleted tracks' meters from the shared snapshot, unless the UI holds it right now.
    fn forget_meters(&mut self) {
        if !self.forget_shared.is_empty()
            && let Ok(mut m) = self.shared.meters.try_lock()
        {
            m.forget(&self.forget_shared);
            self.forget_shared.clear();
        }
    }

    /// Hand this block's meters to the UI without blocking: they are folded (max) into what the
    /// UI has not taken yet. If the UI holds the snapshot right now, they wait in `unsent`.
    fn publish_meters(&mut self) {
        self.unsent.accumulate(&self.mix.main_meter, &self.mix.meters);
        self.forget_meters();
        if let Ok(mut m) = self.shared.meters.try_lock() {
            m.accumulate(&self.unsent.main, &self.unsent.tracks);
            self.unsent.reset_levels();
        }
    }

    /// tangents fork: the free-clock position of the next frame the device buffer gets, the one
    /// a callback is about to fill (see `clock::Heard`). The free clock counts what was rendered
    /// at the session's rate; what is still waiting in `pending` from the last block (a device
    /// buffer is rarely a whole number of blocks when resampling) and the resampler's [`LAG`]
    /// are not out yet. Taking the free clock itself put the heard playhead up to a block (512
    /// frames, 11 ms) ahead of the sound whenever the device's rate is not the session's.
    pub(crate) fn heard_from(&self) -> Samples {
        if !self.playing {
            return self.free_pos;
        }
        let lag = if self.step(self.speed()) != 1.0 { LAG } else { 0.0 };
        let unread = self.pending_len as f64 - self.read + lag;
        // (A play asked for at an output time is that much further off: tangents fork.)
        self.free_pos - unread.round() as Samples - self.wait
    }

    /// Fill an interleaved device buffer: the mix, then (tangents fork) a capture file being
    /// listened to, over it.
    /// tangents fork: the device buffer of `frames` just filled took `took` seconds: the
    /// overload watchdog is told (see `soundcraft_mix::Watchdog`).
    pub(crate) fn note_load(&self, took: f64, frames: usize) {
        if let Some(w) = &self.mix.watchdog {
            w.observe(took, frames, self.device_rate);
        }
    }

    pub(crate) fn fill(&mut self, out: &mut [f32], channels: usize) {
        self.fill_mix(out, channels);
        if let Some(l) = &self.listen {
            l.mix_into(out, channels);
        }
        // The click on the output clock, over it all (see `beats`).
        let heard = self.out_ns.take();
        let begun = self.clicks.fill(out, channels, self.device_rate, heard);
        if begun > 0 {
            self.shared.clicks.fetch_add(begun, Ordering::Relaxed);
        }
    }

    /// The mix into an interleaved device buffer.
    fn fill_mix(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let callback_frames = out.len() / channels;
        // The speed is read once: the callback renders at the speed it keeps for the ages of
        // the events the next one takes.
        let speed = self.speed();
        let step = self.step(speed);
        let callback = ((callback_frames as f64 * step).ceil() as i64).max(0);
        let age_speed = std::mem::replace(&mut self.midi_speed, speed);
        // A pass runs while playing and recording, and on through a transport stop until the
        // command that ends it. One the UI has begun during playback counts from when it began,
        // though the command that starts it is only read below.
        let running = self.recording && (self.playing || self.midi_stopped.is_some());
        let begun = self.midi.as_ref().is_some_and(|f| f.begin_pending());
        let pass = Pass {
            record: running || (self.playing && begun),
            running,
            playing: self.playing,
            begun,
            until: self.midi_stopped.unwrap_or(i64::MAX),
            stopped: self.midi_stopped.is_some(),
            pos: self.pos,
            looped: self.looped,
        };
        #[cfg(test)]
        if let Some(hook) = &mut self.before_capture {
            hook();
        }
        self.capture_midi(callback, age_speed, pass);
        #[cfg(test)]
        if let Some(hook) = &mut self.before_commands {
            hook();
        }
        self.drain();
        if let Some(ended) = self.midi_ended.take() {
            // A command ended the pass. What arrived after the queue was read above and before
            // that command belongs to the pass too: take it in as well, with the pass as it was,
            // and only then say that everything up to the stop is written down.
            // The device threads are kept out of the queue meanwhile, so that a message one
            // of them stamped before the Stop is in the queue by now and not put in after the
            // answer. (When one is in there this very moment and does not come out at once,
            // the answer is given without that: the audio thread does not wait.)
            let feed = self.midi.clone();
            let quiet = feed.as_ref().and_then(|f| f.hold_writers());
            // A pass that was started by a command of this same callback (while the transport
            // was running) is still that pass here, though it no longer waits to be started.
            let pass = Pass { begun: pass.begun || std::mem::take(&mut self.midi_started), ..pass };
            self.capture_midi(callback, age_speed, pass);
            if let Some(feed) = &feed {
                feed.capture_done(ended, pass.pos);
            }
            drop(quiet);
        }
        self.midi_started = false;
        // A command may have installed a session at another sample rate: the audio is rendered
        // at the rate that is there now, at the same speed.
        let step = self.step(speed);
        let (midi_live, monitoring) = (self.midi_live(), self.monitoring());
        // (A fade's last block may reach into this buffer: tangents fork.)
        let unread = self.read < self.pending_len as f64;
        if !self.playing && !monitoring && !self.ringing() && !unread {
            self.drop_midi();
            self.hist.iter_mut().for_each(|h| *h = [0.0; HISTORY]);
            out.iter_mut().for_each(|x| *x = 0.0);
            self.unsent.silence();
            self.forget_meters();
            if let Ok(mut m) = self.shared.meters.try_lock() {
                m.silence();
            }
            return;
        }
        let quantum = ((callback_frames as f64 * step).ceil() as usize).clamp(1, BLOCK);
        // At the session's own rate every read lands on a frame: no interpolation at all.
        let resampling = step != 1.0;
        if !midi_live {
            self.drop_midi();
        }
        let mut sounding = true;
        for frame in out.chunks_mut(channels) {
            while self.read >= self.pending_len as f64 {
                self.read -= self.pending_len as f64;
                if !self.playing && !monitoring && !self.ringing() {
                    (self.pending_len, self.read) = (0, 0.0);
                    sounding = false;
                    break;
                }
                self.keep_history();
                self.render_next(quantum);
                if !self.playing && self.tail > 0 && self.ending.is_none() && self.hush.is_none() {
                    self.tail_block(monitoring);
                }
                if self.pending_len == 0 {
                    break;
                }
            }
            let i0 = self.read.floor() as usize;
            let fr = (self.read - i0 as f64) as f32;
            let nch = self.pending.len();
            let (pending, hist, len, read) = (&self.pending, &self.hist, self.pending_len, self.read);
            let sample = |c: usize| {
                let ch = pending.get(c);
                if resampling {
                    // tangents fork: [`LAG`] frames behind the read index, so the four frames
                    // round it are always there: the block's own, or the last block's kept in
                    // `hist`. (Holding the last frame at a block's edge, as before, put a click
                    // on every block: a buzz at the block rate whenever the device's rate is not
                    // the session's.)
                    let h = hist.get(c).copied().unwrap_or([0.0; HISTORY]);
                    let p = ch.map_or(&[][..], |v| &v[..len.min(v.len())]);
                    return resampled(&h, p, read - LAG);
                }
                let a = ch.and_then(|v| v.get(i0)).copied().unwrap_or(0.0);
                // `pending` is BLOCK long; only `pending_len` frames are valid. Hold the last one at the edge.
                let b = if i0 + 1 < self.pending_len { ch.and_then(|v| v.get(i0 + 1)).copied().unwrap_or(a) } else { a };
                a * (1.0 - fr) + b * fr
            };
            write_frame(frame, channels, nch, sounding, &self.fold, sample);
            self.read += step;
        }
    }
}

/// tangents fork: frames kept from the block before (see `AudioState::hist`), and how far the
/// resampler reads behind (two frames: 4-point interpolation needs one before and two after).
const HISTORY: usize = 3;
const LAG: f64 = 2.0;

/// tangents fork: frame `j` of a block `p` whose [`HISTORY`] frames before it are `h` (j < 0
/// reaches into those).
fn frame_at(h: &[f32; HISTORY], p: &[f32], j: i64) -> f32 {
    if j < 0 {
        let k = HISTORY as i64 + j;
        return usize::try_from(k).ok().and_then(|k| h.get(k)).copied().unwrap_or(0.0);
    }
    usize::try_from(j).ok().and_then(|j| p.get(j)).copied().unwrap_or(0.0)
}

/// tangents fork: the signal at `pos` (block frames, may reach back into `h`), 4-point Hermite.
fn resampled(h: &[f32; HISTORY], p: &[f32], pos: f64) -> f32 {
    let i = pos.floor();
    let f = (pos - i) as f32;
    let i = i as i64;
    let (xm1, x0, x1, x2) = (frame_at(h, p, i - 1), frame_at(h, p, i), frame_at(h, p, i + 1), frame_at(h, p, i + 2));
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

impl AudioState {
    /// tangents fork: before the next block replaces `pending`, its last frames are kept (the
    /// resampler reads them across the edge).
    fn keep_history(&mut self) {
        let n = i64::try_from(self.pending_len).unwrap_or(0);
        for (h, p) in self.hist.iter_mut().zip(&self.pending) {
            let old = *h;
            for (k, slot) in h.iter_mut().enumerate() {
                *slot = frame_at(&old, p, n - HISTORY as i64 + k as i64);
            }
        }
    }
}

/// A port that the bit at place `bit` of a lost-ports mask ([`midi_port_bit`]) stands for. The
/// last bit stands for the ports without an index, which share one time of loss.
fn bit_port(bit: u8) -> u8 {
    if bit >= 63 { u8::MAX } else { bit }
}

/// Of the lost ports in `marks` ([`midi_port_bit`]), the one that lost its input first
/// (`lost_time`, by the place of each port's bit), if that was before `before` (or at any time,
/// for `i64::MAX`): its bit and the time.
fn next_mark(lost_time: &[i64; 64], marks: u64, before: i64) -> Option<(u64, i64)> {
    (0..64u8)
        .filter(|b| marks & (1u64 << b) != 0)
        .map(|b| (1u64 << b, lost_time.get(usize::from(b)).copied().unwrap_or(i64::MIN)))
        .filter(|(_, at)| *at < before || before == i64::MAX)
        .min_by_key(|(_, at)| *at)
}

/// Note in `seen` (by the place of each port's bit) that the loss at `at` of the ports in `bits`
/// was dealt with from the ports' flags.
fn flag_seen(seen: &mut [i64; 64], bits: u64, at: i64) {
    for (bit, seen) in seen.iter_mut().enumerate() {
        if bits & (1u64 << bit) != 0 {
            *seen = (*seen).max(at);
        }
    }
}

/// The record pass as a callback finds it, before it reads its commands: what the MIDI that
/// arrived until then is written down with.
#[derive(Clone, Copy)]
struct Pass {
    /// A pass is running, or one was begun that the transport is running for.
    record: bool,
    /// A pass is running: recording, and playing or stopped with the pass still open.
    running: bool,
    /// The transport is running: a pass that is begun now (also while the queue is being read)
    /// records from when it began.
    playing: bool,
    /// A pass was begun for the running transport when the callback started, or by one of its
    /// commands.
    begun: bool,
    /// Entries stamped later than this are from after the transport stopped by itself.
    until: i64,
    /// The transport has stopped: the playhead stands where the pass ends.
    stopped: bool,
    /// The playhead at the start of the callback.
    pos: Samples,
    looped: Option<Range>,
}

/// Writes one callback's MIDI into the take: gives each entry its timeline position and says
/// where loop recording went round.
struct TakeWriter<'a> {
    feed: &'a midi::MidiFeed,
    /// The playhead at the start of this callback.
    pos: Samples,
    looped: Option<Range>,
    /// Times the loop went round since the last callback, not yet written to the take.
    wraps: u8,
    /// A pass is running.
    running: bool,
    /// The transport is running: a pass begun meanwhile records from when it began.
    playing: bool,
    /// A pass was begun for the running transport, as far as the callback saw.
    begun: bool,
    /// Entries stamped later than this are not part of it either (the transport stopped then).
    until: i64,
    /// The playhead stands where the pass ends.
    stopped: bool,
}

impl TakeWriter<'_> {
    /// Whether an entry stamped `stamp` is part of the take: not from before the pass began, nor
    /// from after it was ended. The end is asked for every entry: a Stop may come while the
    /// queue is being read.
    fn within(&self, stamp: i64) -> bool {
        // Whether a pass was begun first, then when: the time is stored before the pass counts
        // as begun, so a pass seen as begun here has its own start time.
        let on = self.running || (self.playing && (self.begun || self.feed.begin_pending()));
        on && stamp >= self.feed.record_from() && stamp <= self.until.min(self.feed.record_until())
    }

    /// Write down the event `e`, stamped `stamp`, that arrived `age` session frames ago.
    fn event(&mut self, stamp: i64, age: i64, e: &LiveMidi) {
        if self.within(stamp) {
            let at = self.at(age);
            self.feed.record(at, e);
        }
    }

    /// tangents fork: write down what the repeated keys (see `repeat`) played at least `age`
    /// session frames ago. They were played at a place of the timeline, so their age is exact;
    /// the time they are part of the pass by is that age before `now`, at `per_us` frames a
    /// microsecond.
    fn repeated(&mut self, r: &mut super::repeat::Repeater, age: i64, now: i64, per_us: f64) {
        while let Some((old, e)) = r.next_logged(age) {
            let ago = if per_us > 0.0 { (old.max(0) as f64 / per_us) as i64 } else { 0 };
            self.event(now.saturating_sub(ago), old, &e);
        }
    }

    /// Write down that the ports in `bits` lost input at the time `stamp`, `age` session frames
    /// ago.
    fn lost(&mut self, stamp: i64, age: i64, bits: u64) {
        if self.within(stamp) {
            let at = self.at(age);
            self.feed.record_lost(at, bits);
        }
    }

    /// The timeline position of what happened `age` session frames ago. Ages only get smaller
    /// from one call to the next.
    ///
    /// When the loop went round since the last callback (a short loop: perhaps several times),
    /// the entry belongs to the round it arrived in: as many rounds back as its age reaches
    /// behind the start of the loop. The rounds before that one are said to the take ahead of
    /// the entry, the rest after it, so that two entries a round apart have one mark between
    /// them however often the loop went round in this callback.
    fn at(&mut self, age: i64) -> Samples {
        let at = self.pos.saturating_sub(age.max(0));
        let Some(l) = self.looped else {
            // A pass that is being ended stops at the playhead, and its range ends there: what
            // was played just before the Stop is the last thing inside it, not the first thing
            // outside.
            let ending = self.stopped || self.feed.record_until() != i64::MAX;
            return if ending { at.min(self.pos.saturating_sub(1)) } else { at };
        };
        let len = l.len().max(1);
        let back = if self.wraps == 0 || at >= l.start {
            0
        } else {
            // Rounds between this entry and now. One from before every round counted here
            // stays at the start of the oldest of them.
            let rounds = l.start.saturating_sub(at).saturating_add(len - 1) / len;
            u8::try_from(rounds).unwrap_or(u8::MAX).min(self.wraps)
        };
        self.wrapped(self.wraps - back);
        self.wraps = back;
        let at = if back > 0 { at.saturating_add(i64::from(back).saturating_mul(len)).max(l.start) } else { at };
        // The playhead stands at the end of the loop until the next block takes it round (and
        // stays there if the pass is stopped first): what is played now is the last thing of
        // this round, not the first of a round that may never start.
        if at >= l.end { l.end.saturating_sub(1).max(l.start) } else { at }
    }

    /// Say that the loop went round `rounds` times. Two marks stand for any more: a note held
    /// that long covers the whole loop either way.
    fn wrapped(&mut self, rounds: u8) {
        for _ in 0..rounds.min(2) {
            self.feed.record_wrap(self.looped.map_or(self.pos, |l| l.end));
        }
    }

    /// Say that the loop went round, for the rounds no entry was written in.
    fn flush(&mut self) {
        let rounds = std::mem::take(&mut self.wraps);
        self.wrapped(rounds);
    }
}

/// Write one device frame from `nch` rendered channels: fold surround to stereo (a mono device
/// averages the two sides), or copy the channels straight through. `sample(c)` is channel `c`.
fn write_frame(frame: &mut [f32], channels: usize, nch: usize, sounding: bool, fold: &[(f32, f32)], sample: impl Fn(usize) -> f32) {
    if channels < nch {
        // Fold surround to stereo first; a mono device averages the two sides.
        let (mut l, mut r) = (0.0f32, 0.0f32);
        if sounding {
            if nch == 2 {
                (l, r) = (sample(0), sample(1));
            } else {
                for (c, (gl, gr)) in fold.iter().enumerate().take(nch) {
                    let v = sample(c);
                    l += v * gl;
                    r += v * gr;
                }
            }
        }
        for (c, o) in frame.iter_mut().enumerate() {
            *o = match c {
                0 if channels == 1 => out_sample(0.5 * l + 0.5 * r),
                0 => out_sample(l),
                1 => out_sample(r),
                _ => 0.0,
            };
        }
    } else {
        for (c, o) in frame.iter_mut().enumerate() {
            *o = if c < nch.max(1) && sounding { out_sample(sample(c)) } else { 0.0 };
        }
    }
}

/// Clamp to the device range, mapping NaN and infinities to silence.
fn out_sample(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }
}

/// UI-thread bookkeeping of the third-party instances the audio thread holds.
pub(crate) struct Side {
    /// What was last created for each slot: (plugin id, channels, created ok).
    pub(crate) shadow: HashMap<(TrackId, usize), (String, usize, bool)>,
    /// Session sample rate the instances were prepared for.
    rate: f32,
    /// Editor handles of the live instances.
    pub(crate) editors: HashMap<(TrackId, usize), Box<dyn PluginEditor>>,
    /// State readers of the live instances.
    pub(crate) states: BTreeMap<(TrackId, usize), Box<dyn PluginStateReader>>,
    /// Instances that refused their stored state: saves keep that state until the plugin's editor
    /// is opened.
    pub(crate) refused: HashSet<(TrackId, usize)>,
    /// A digest of the state each live instance was last known to hold (created with, reported,
    /// or loaded): a session whose stored state differs (an undo, a restored history step) has
    /// that state pushed into the instance that stays.
    pub(crate) known: HashMap<(TrackId, usize), u64>,
    garbage: Receiver<Vec<Box<dyn Plugin>>>,
    old_sessions: Option<Receiver<Arc<Session>>>,
    /// The tracks of the session last sent, to tell the audio thread which ones went.
    tracks: HashSet<TrackId>,
    /// Insert moves for the session sent next (tangents fork, see `Player::move_inserts`).
    pub(crate) moves: Vec<(TrackId, Vec<usize>)>,
    /// tangents fork: the note indexes handed to the audio thread, kept until it lets go of
    /// them, so none (nor the session it holds) is freed there.
    indexes: Vec<Arc<soundcraft_mix::NoteIndex>>,
    /// The audio thread was last sent an index (not told there is none).
    indexed: bool,
}

impl Side {
    pub(crate) fn new(rate: f32, garbage: Receiver<Vec<Box<dyn Plugin>>>) -> Side {
        Side {
            shadow: HashMap::new(),
            rate,
            editors: HashMap::new(),
            states: BTreeMap::new(),
            refused: HashSet::new(),
            known: HashMap::new(),
            garbage,
            old_sessions: None,
            tracks: HashSet::new(),
            moves: Vec::new(),
            indexes: Vec::new(),
            indexed: false,
        }
    }

    /// tangents fork: what to tell the audio thread before it gets `s`: the index of its dense
    /// clips, that it has none (once), or nothing (it had none before either).
    pub(crate) fn note_index(&mut self, s: &Arc<Session>) -> Option<Option<Arc<soundcraft_mix::NoteIndex>>> {
        self.indexes.retain(|k| Arc::strong_count(k) > 1);
        let index = soundcraft_mix::NoteIndex::of(s).map(Arc::new);
        if let Some(i) = &index {
            self.indexes.push(Arc::clone(i));
        }
        let tell = index.is_some() || self.indexed;
        self.indexed = index.is_some();
        tell.then_some(index)
    }

    /// Track `t`'s slots moved (`to[old]`: new): what is kept per live instance follows it.
    pub(crate) fn move_slots(&mut self, t: TrackId, to: &[usize]) {
        let at = |k: &(TrackId, usize)| if k.0 == t { to.get(k.1).map_or(*k, |n| (t, *n)) } else { *k };
        self.shadow = std::mem::take(&mut self.shadow).into_iter().map(|(k, v)| (at(&k), v)).collect();
        self.editors = std::mem::take(&mut self.editors).into_iter().map(|(k, v)| (at(&k), v)).collect();
        self.states = std::mem::take(&mut self.states).into_iter().map(|(k, v)| (at(&k), v)).collect();
        self.refused = std::mem::take(&mut self.refused).into_iter().map(|k| at(&k)).collect();
        self.known = std::mem::take(&mut self.known).into_iter().map(|(k, v)| (at(&k), v)).collect();
    }

    /// Note `s`'s tracks; the ones the previous session had and `s` doesn't.
    pub(crate) fn gone_tracks(&mut self, s: &Session) -> Vec<TrackId> {
        let now: HashSet<TrackId> = s.tracks.iter().map(|t| t.id).collect();
        let gone = self.tracks.difference(&now).copied().collect();
        self.tracks = now;
        gone
    }

    /// Drops retired instances (closing their editors first, inside the plugin's drop) and
    /// replaced session snapshots.
    pub(crate) fn collect_garbage(&mut self) {
        while let Ok(g) = self.garbage.try_recv() {
            for p in g {
                log::debug!("plugin instance released: {}", p.info().name);
                drop(p);
            }
        }
        if let Some(rx) = &self.old_sessions {
            rx.try_iter().for_each(drop);
        }
    }

    pub(crate) fn return_old_sessions(&mut self, tx: &Sender<Cmd>) {
        let (otx, orx) = sync_channel(OLD_SESSIONS);
        self.old_sessions = Some(orx);
        let _ = tx.send(Cmd::OldSessions(otx));
    }

    /// Every instance is made anew with the next session (another engine, another document).
    pub(crate) fn forget_all(&mut self) {
        let keys: Vec<(TrackId, usize)> = self.shadow.keys().copied().collect();
        for k in keys {
            self.forget(k);
        }
    }

    pub(crate) fn forget(&mut self, key: (TrackId, usize)) {
        self.shadow.remove(&key);
        self.states.remove(&key);
        self.refused.remove(&key);
        self.known.remove(&key);
        if let Some(mut e) = self.editors.remove(&key) {
            e.close();
        }
    }
}

/// `false` when no block was rendered since the last take (`out` keeps its readings).
pub(crate) fn take_meter_snapshot(source: &mut MeterSnapshot, out: &mut MeterSnapshot) -> bool {
    if !source.fresh {
        // No block since the last take: keep the readings, but not those of deleted tracks.
        out.tracks.retain(|id, _| source.tracks.contains_key(id));
        return false;
    }
    copy_meter_snapshot(source, out);
    source.reset_levels();
    true
}

pub(crate) fn copy_meter_snapshot(source: &MeterSnapshot, out: &mut MeterSnapshot) {
    out.tracks.retain(|id, _| source.tracks.contains_key(id));
    for (id, meter) in &source.tracks {
        out.tracks.entry(*id).or_default().copy_from(meter);
    }
    out.main.copy_from(&source.main);
}

impl Side {
    pub(crate) fn capture_states(&mut self) -> PluginStates {
        let out: PluginStates = self
            .states
            .iter_mut()
            .filter(|(k, _)| !self.refused.contains(*k))
            .filter_map(|(&(t, slot), r)| Some((t, slot, r.save_state()?)))
            .collect();
        self.note_known(&out);
        out
    }

    fn note_known(&mut self, states: &PluginStates) {
        for (t, slot, s) in states {
            self.known.insert((*t, *slot), digest(s));
        }
    }

    /// A stored state `stored` for the live instance at `key`: loaded into it when it differs
    /// from what the instance was last known to hold (on this thread, as creating one is).
    pub(crate) fn push_state(&mut self, key: (TrackId, usize), stored: Option<&[u8]>) {
        let Some(stored) = stored else { return };
        let d = digest(stored);
        if self.known.get(&key) == Some(&d) {
            return;
        }
        let Some(r) = self.states.get_mut(&key) else { return };
        let loaded = r.load_state(stored);
        log::debug!("plugin state pushed into {:?} slot {}: {}", key.0, key.1, if loaded { "loaded" } else { "refused" });
        // Refused, the stored state stays the one saved (as at creation) until the editor opens.
        if loaded {
            self.refused.remove(&key);
        } else {
            self.refused.insert(key);
        }
        self.known.insert(key, d);
    }

    pub(crate) fn changed_states(&mut self) -> Vec<(TrackId, usize)> {
        self.editors.iter_mut().filter_map(|(k, e)| e.state_changed().then_some(*k)).collect()
    }

    pub(crate) fn capture_states_of(&mut self, slots: &[(TrackId, usize)]) -> PluginStates {
        let out: PluginStates = self
            .states
            .iter_mut()
            .filter(|(k, _)| !self.refused.contains(*k) && slots.contains(k))
            .filter_map(|(&(t, slot), r)| Some((t, slot, r.save_state()?)))
            .collect();
        self.note_known(&out);
        out
    }

    /// A plugin that marks its state changed while it loads or restores it hasn't changed.
    pub(crate) fn add_editor(&mut self, key: (TrackId, usize), mut e: Box<dyn PluginEditor>) {
        let _ = e.state_changed();
        self.editors.insert(key, e);
    }

    pub(crate) fn open_editor(&mut self, key: (TrackId, usize)) -> Result<(), String> {
        let e = self.editors.get_mut(&key).ok_or_else(|| "this plugin has no editor (or it is not loaded)".to_string())?;
        e.open()?;
        self.refused.remove(&key);
        Ok(())
    }

    /// Creates the third-party instances `s` needs that the audio thread does not have yet.
    pub(crate) fn prepare(&mut self, s: &Session) -> Vec<PreparedInstance> {
        self.collect_garbage();
        let sr = s.sample_rate.as_f64() as f32;
        if (sr - self.rate).abs() > 0.5 {
            // The audio thread rebuilds its engine: everything is created anew.
            self.forget_all();
            self.rate = sr;
        }
        // tangents fork: the built-in devices too, so none is made in the callback.
        let specs = soundcraft_mix::slot_specs(s);
        let stale: Vec<(TrackId, usize)> = self.shadow.keys().filter(|k| !specs.iter().any(|x| (x.track, x.slot) == **k)).copied().collect();
        for k in stale {
            self.forget(k);
        }
        let mut out = Vec::new();
        for spec in specs {
            let key = (spec.track, spec.slot);
            if self.shadow.get(&key).is_some_and(|(id, ch, _)| *id == spec.id && *ch == spec.ch) {
                self.push_state(key, spec.state.as_deref());
                continue;
            }
            self.forget(key);
            let made = soundcraft_mix::create_instance(&spec.id, spec.state.as_deref(), sr, BLOCK, spec.ch);
            log::debug!("plugin instance for {:?} slot {}: {} ({} ch, created: {})", spec.track, spec.slot, spec.id, spec.ch, made.is_some());
            self.shadow.insert(key, (spec.id.clone(), spec.ch, made.is_some()));
            if let Some(soundcraft_mix::NewInstance { mut plugin, refused_state }) = made {
                if let Some(e) = plugin.editor() {
                    self.add_editor(key, e);
                }
                if let Some(r) = plugin.state_reader() {
                    self.states.insert(key, r);
                }
                if refused_state {
                    self.refused.insert(key);
                }
                if let Some(s) = &spec.state {
                    self.known.insert(key, digest(s));
                }
                out.push(PreparedInstance { track: spec.track, slot: spec.slot, id: spec.id, ch: spec.ch, plugin });
            }
        }
        out
    }
}

/// A state's digest (to tell whether a stored state is the one an instance holds).
pub(crate) fn digest(s: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// ITU stereo fold-down gains for each main channel of a session.
fn fold_gains(s: &Session) -> [(f32, f32); MAX_CHANNELS] {
    let mut g = [(0.0, 0.0); MAX_CHANNELS];
    let f = s.main_format();
    let sp = f.speakers();
    if sp.len() == f.channels() {
        for (o, x) in g.iter_mut().zip(sp.iter()) {
            *o = itu_stereo_fold(*x);
        }
    } else {
        // Ambisonics: W only, at -3 dB per side.
        g[0] = (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2);
    }
    g
}

/// tangents fork: where sample `at` of session `old` is in session `new`: the same tick (to a
/// fraction of one) on `new`'s tempo map and rate.
pub(crate) fn retimed(old: &Session, new: &Session, at: Samples) -> Samples {
    let t = old.tempo.samples_to_ticks_f(at, old.sample_rate);
    let whole = t.floor();
    let tick = whole as i64;
    let a = new.tempo.tick_to_samples(tick, new.sample_rate);
    let b = new.tempo.tick_to_samples(tick.saturating_add(1), new.sample_rate);
    a.saturating_add(((b - a) as f64 * (t - whole)).round() as i64)
}
