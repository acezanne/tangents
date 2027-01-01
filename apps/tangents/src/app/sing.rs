//! "audio to notes": a voice or an instrument on the audio input plays tangents' instruments,
//! one note at a time (the hearing itself is `crate::extract::live`).
//!
//! **On the canvas** it is played as the margin is (see `margin_play`): the rec button over the
//! list's mute and solo opens a small panel and listens, playback starting if it was stopped.
//! What is heard sounds at once on the instrument in front, snapped to its scale (in doubt the
//! scale's root near middle c: early before right), and while the arrangement plays it is drawn
//! as the round's ghost. A moment later the second reading, the extraction's own, slides those
//! notes to where they were sung and to the pitches they had; tab keeps them, escape lets them
//! go. The button again stops listening; the ghost stays.
//!
//! **On a piano roll instrument** it is an input of its recording helper (see `roll_record`): the
//! take is the notes heard instead of the MIDI devices', its controls on a row of their own while
//! it is chosen. They sound as they come; kept is the second reading of the whole take, at the
//! pitches the track's snap makes of them, unquantised.
//!
//! **How it goes.** The recorder's input callback copies one channel into a tap of its own
//! (`InputTap`). A worker ([`Work`], every [`STEP_MS`] ms while listening) hears it and plays
//! straight into the live MIDI path from its thread, so a note waits neither for the window nor
//! for a tick. It tells the app the notes so far by when they were captured, and the app puts
//! them where the arrangement was heard to be then ([`Clock`]): a note is written where the
//! singer heard the beat, however long it took to find its pitch. What the input hears of the
//! speakers it takes for notes too: the panel says so.

use super::{Message, Tangents};
use crate::extract::live::{self, Act, Heard, Listener, Set};
use crate::model::margin_play::Played;
use crate::model::mix::{DB_LOW, Meter};
use crate::model::rec_take;
use crate::model::settings;
use crate::ui::controls;
use crate::ui::fader::{self, Fader};
use crate::ui::knob::KnobInput;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{column, container, opaque, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_engine::model::TrackId;
use soundcraft_playback::clock;
use soundcraft_playback::record::InputTap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the worker takes in the tap (milliseconds).
const STEP_MS: u64 = 2;
/// How often what came in is read a second time (seconds of it).
const READ_EVERY: f64 = 0.25;
/// The gate's range (dBFS).
const GATE: (i32, i32) = (-60, -6);
/// How long the clock remembers (nanoseconds).
const REMEMBERS: i64 = 300_000_000_000;
/// The octaves to choose (none: auto).
const OCTAVES: [Option<i8>; 6] = [None, Some(-2), Some(-1), Some(0), Some(1), Some(2)];

#[derive(Debug, Clone, Copy)]
pub enum SingMsg {
    /// The canvas' rec button: listens, or stops.
    Canvas,
    /// Track's input channel, one up or down.
    Channel(u64, bool),
    /// A bass line (true) or a lead.
    Bass(u64, bool),
    Octave(u64, Option<i8>),
    Gate(u64, KnobInput),
    /// A piano roll instrument records the audio input (true) or its MIDI input.
    Input(u64, bool),
}

/// Who listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Canvas,
    Roll(TrackId),
}

/// What the worker tells the app.
#[derive(Default)]
struct Out {
    notes: Vec<Heard>,
    /// When the listener's first frame was captured (ns), and the input's rate.
    begun: i64,
    rate: u32,
    level_db: f32,
}

/// The worker's side.
struct Work {
    tap: Arc<InputTap>,
    /// The tap's count where the listener began.
    base: u64,
    hears: Listener,
    plays: Box<dyn Fn(&[u8]) + Send>,
    /// 1-based.
    channel: u8,
    read_at: u64,
    out: Arc<Mutex<Out>>,
    wakes: Option<super::wake::Waker>,
}

impl Work {
    /// What the tap holds heard and played.
    fn step(&mut self) {
        let mut came = Vec::new();
        self.tap.pop_with(usize::MAX, |_, x| came.push(x));
        if came.is_empty() {
            return;
        }
        let mut acts = Vec::new();
        self.hears.push(&came, &mut acts);
        self.play(&acts);
        let every = (READ_EVERY * f64::from(self.tap.rate)) as u64;
        let read = self.hears.now() >= self.read_at + every && self.hears.unread();
        if read {
            self.hears.read();
            self.read_at = self.hears.now();
        }
        self.tell();
        if let Some(w) = self.wakes.as_ref().filter(|_| read || !acts.is_empty()) {
            w.ping();
        }
    }

    fn play(&self, acts: &[Act]) {
        let status = |kind: u8| kind | (self.channel.clamp(1, 16) - 1);
        for a in acts {
            match *a {
                Act::On { pitch, velocity } => (self.plays)(&[status(0x90), pitch & 0x7f, velocity.clamp(1, 127)]),
                Act::Off { pitch } => (self.plays)(&[status(0x80), pitch & 0x7f, 0]),
            }
        }
    }

    /// What sounds ends.
    fn hush(&mut self) {
        let mut acts = Vec::new();
        self.hears.hush(&mut acts);
        self.play(&acts);
    }

    fn tell(&self) {
        let rate = self.tap.rate.max(1);
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        *out = Out {
            notes: self.hears.notes(),
            begun: self.tap.begun() + (self.base as f64 * 1e9 / f64::from(rate)) as i64,
            rate,
            level_db: self.hears.level_db(),
        };
    }

    /// All that came in read to its end now.
    fn settle(&mut self) {
        self.step();
        self.hears.read();
        self.tell();
    }
}

/// Listening: the worker, and its thread (none in tests: the app's ticks step it).
struct On {
    who: For,
    track: TrackId,
    work: Arc<Mutex<Work>>,
    out: Arc<Mutex<Out>>,
    tap: Arc<InputTap>,
    quit: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// What the worker was told last.
    told: (Set, u8),
}

impl On {
    fn work(&self) -> std::sync::MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&mut self) {
        self.quit.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.tap.set_on(false);
        self.work().hush();
    }
}

impl Drop for On {
    fn drop(&mut self) {
        self.end();
    }
}

/// Where the arrangement was heard to be at the moments the app looked: (when, in ns; which round
/// or pass; where in it).
#[derive(Default)]
struct Clock(Vec<(i64, u64, f64)>);

impl Clock {
    fn note(&mut self, ns: i64, of: u64, at: f64) {
        if self.0.last().is_some_and(|l| l.0 >= ns) {
            return;
        }
        self.0.push((ns, of, at));
        // (A little at a time: most ticks forget nothing.)
        if self.0.first().is_some_and(|f| f.0 < ns - REMEMBERS - REMEMBERS / 10) {
            self.0.retain(|e| e.0 >= ns - REMEMBERS);
        }
    }

    /// Where it was at `ns`, going `per_ns`: from the last look before (none: before the first).
    fn at(&self, ns: i64, per_ns: f64) -> Option<(u64, f64)> {
        let i = self.0.partition_point(|e| e.0 <= ns).checked_sub(1)?;
        let (when, of, at) = self.0[i];
        Some((of, at + (ns - when) as f64 * per_ns))
    }

    /// Where round `of` was first seen.
    fn first(&self, of: u64) -> Option<f64> {
        self.0.iter().find(|e| e.1 == of).map(|e| e.2)
    }
}

/// The app's side (see the module notes).
#[derive(Default)]
pub struct Sing {
    on: Option<On>,
    clock: Clock,
    /// Notes begun before this are in no round any more (one was kept or let go).
    cut: i64,
    /// The round and how many of its notes had ended (see `sing_in_view`).
    seen: (u64, usize),
    /// The gate's fader being dragged: its travel.
    drag: Option<f32>,
    /// Why there is no input.
    note: Option<String>,
    meter: Meter,
    metered: Option<Instant>,
    /// Tests and looks: no thread, the ticks step the worker.
    pub inline: bool,
}

impl Sing {
    pub fn listening(&self) -> bool {
        self.on.is_some()
    }

    /// Whether the canvas' panel is open.
    pub fn on_canvas(&self) -> bool {
        self.who() == Some(For::Canvas)
    }

    fn who(&self) -> Option<For> {
        self.on.as_ref().map(|o| o.who)
    }
}

fn gate_travel(db: i32) -> f32 {
    ((db - GATE.0) as f32 / (GATE.1 - GATE.0) as f32).clamp(0.0, 1.0)
}

fn gate_at(n: f32) -> i32 {
    GATE.0 + (n.clamp(0.0, 1.0) * (GATE.1 - GATE.0) as f32).round() as i32
}

/// A note in a round: its start and end there, going round or stopped at `end`.
fn in_round(n: &Heard, clock: &Clock, ns: impl Fn(u64) -> i64, per_ns: f64, (now, end): (Option<u64>, i64)) -> Option<(u64, Played)> {
    let (of, at) = clock.at(ns(n.from), per_ns)?;
    let from = (at.round() as i64).clamp(0, end);
    let to = match n.to.and_then(|t| clock.at(ns(t), per_ns)) {
        Some((o, at)) if o == of => Some((at.round() as i64).clamp(from, end)),
        Some(_) => Some(end),
        None if now == Some(of) => None,
        None => Some(end),
    };
    Some((of, Played { pitch: n.pitch, from, to }))
}

impl Tangents {
    fn sing_of(&self, t: TrackId) -> settings::Sing {
        self.midi_rec_of(t).sing
    }

    pub(super) fn sing_msg(&mut self, m: SingMsg) {
        match m {
            SingMsg::Canvas => {
                if self.sing.who() == Some(For::Canvas) {
                    self.sing_stop();
                    return;
                }
                self.sing.note = None;
                let Some(t) = self.studio.instruments().get(self.studio.active).map(|i| i.track) else { return };
                if let Err(e) = self.sing_start(For::Canvas, t) {
                    self.status = Some((e, Instant::now()));
                } else if !self.playing() && self.rec.fake_clock.is_none() {
                    self.toggle_play();
                }
            }
            SingMsg::Channel(t, up) => {
                let n = self.input_channels();
                self.set_midi_rec(TrackId(t), |r| {
                    r.sing.channel = if up { (r.sing.channel + 1).min(n.saturating_sub(1)) } else { r.sing.channel.saturating_sub(1) }
                });
            }
            SingMsg::Bass(t, bass) => self.set_midi_rec(TrackId(t), |r| r.sing.bass = bass),
            SingMsg::Octave(t, o) => self.set_midi_rec(TrackId(t), |r| r.sing.octave = o),
            SingMsg::Gate(t, input) => self.sing_gate(TrackId(t), input),
            SingMsg::Input(t, audio) => self.roll_hears_audio(TrackId(t), audio),
        }
    }

    fn sing_gate(&mut self, t: TrackId, input: KnobInput) {
        let now = gate_travel(self.sing_of(t).gate_db);
        let n = match input {
            KnobInput::Context(_) => return,
            KnobInput::Begin => {
                self.sing.drag = Some(now);
                return;
            }
            KnobInput::Drag { dy, fine } => {
                let Some(n) = &mut self.sing.drag else { return };
                *n = fader::dragged(*n, dy, fine);
                *n
            }
            KnobInput::End | KnobInput::Lane => {
                self.sing.drag = None;
                return;
            }
            KnobInput::Reset => gate_travel(settings::Sing::default().gate_db),
            KnobInput::Step { dir, .. } => now + f32::from(dir) / (GATE.1 - GATE.0) as f32,
        };
        self.set_midi_rec(t, |r| r.sing.gate_db = gate_at(n));
    }

    /// How the input is heard for track `t`, and the channel its notes go out on.
    fn sing_set(&self, who: For, t: TrackId) -> (Set, u8) {
        let s = self.sing_of(t);
        // The canvas' scale; a piano roll's own snap is made on the way to its instrument.
        let scale = match who {
            For::Canvas => Some(self.inst_scale(self.studio.active)),
            For::Roll(_) => None,
        };
        let root = scale.as_ref().map_or_else(|| self.heard_key(t).0, |s| s.root);
        let set = Set { bass: s.bass, octave: s.octave, gate_db: s.gate_db as f32, scale, root: live::root_near_middle_c(root) };
        (set, self.studio.audition_channel(t))
    }

    /// Listens for `who`, playing track `t`'s instrument.
    fn sing_start(&mut self, who: For, t: TrackId) -> Result<(), String> {
        self.sing_stop();
        self.rec.note = None;
        self.open_input();
        let Some(r) = self.rec.recorder.as_ref() else {
            return Err(self.rec.note.take().unwrap_or_else(|| "no audio input".into()));
        };
        let tap = r.listen();
        let told = self.sing_set(who, t);
        tap.set_first(self.sing_of(t).channel);
        // (Off until now, so nothing is copied between the two.)
        let base = tap.copied();
        tap.set_on(true);
        let out = Arc::new(Mutex::new(Out { level_db: DB_LOW, ..Out::default() }));
        let work = Arc::new(Mutex::new(Work {
            base,
            hears: Listener::new(tap.rate, told.0.clone()),
            plays: Box::new(self.audition.sender()),
            channel: told.1,
            read_at: 0,
            out: Arc::clone(&out),
            wakes: (!self.sing.inline).then(|| self.wake.waker()),
            tap: Arc::clone(&tap),
        }));
        let quit = Arc::new(AtomicBool::new(false));
        let mut on = On { who, track: t, work: Arc::clone(&work), out, tap, quit: Arc::clone(&quit), thread: None, told };
        if !self.sing.inline {
            let spawned = std::thread::Builder::new().name("audio to notes".into()).spawn(move || {
                while !quit.load(Ordering::Acquire) {
                    work.lock().unwrap_or_else(PoisonError::into_inner).step();
                    std::thread::sleep(Duration::from_millis(STEP_MS));
                }
            });
            on.thread = Some(spawned.map_err(|e| e.to_string())?);
        }
        self.sing.on = Some(on);
        self.sing.clock = Clock::default();
        self.sing.cut = i64::MIN;
        (self.sing.meter, self.sing.metered) = (Meter::default(), None);
        Ok(())
    }

    /// The listening stops, what it heard read to its end; the canvas' ghost stays.
    pub(super) fn sing_stop(&mut self) {
        if self.sing.who() == Some(For::Canvas) {
            self.sing_settle();
        }
        if let Some(mut on) = self.sing.on.take() {
            on.end();
            if on.who == For::Canvas {
                // A note it still held ends with it.
                let now = self.head_ticks();
                self.strip_sung(|_, had| {
                    had.iter().any(|n| n.to.is_none()).then(|| had.iter().map(|n| Played { to: n.to.or(Some(now.max(n.from))), ..*n }).collect())
                });
            }
        }
    }

    /// After every message: what the worker hears by follows the choices, the scale and the
    /// instrument in front; an input that went or changed is taken up again.
    pub(super) fn sing_follow(&mut self) {
        let Some(on) = &self.sing.on else { return };
        let (who, was) = (on.who, on.track);
        let track = match who {
            For::Canvas if self.view.editor != crate::state::Editor::Canvas => None,
            For::Canvas => self.studio.instruments().get(self.studio.active).map(|i| i.track),
            For::Roll(t) => self.roll_rec.take.as_ref().filter(|k| k.track == t).map(|_| t),
        };
        let Some(t) = track else {
            self.sing_stop();
            return;
        };
        let same = self.rec.recorder.as_ref().is_some_and(|r| Arc::ptr_eq(&r.listen(), &on.tap));
        let told = self.sing_set(who, t);
        // (Another device, or a bass line for a lead: a new listener; what was drawn stays.)
        if !same || told.0.bass != on.told.0.bass {
            if let Err(e) = self.sing_start(who, t) {
                self.status = Some((e, Instant::now()));
            }
            return;
        }
        on.tap.set_first(self.sing_of(t).channel);
        if told != on.told || t != was {
            {
                let mut w = on.work();
                if w.channel != told.1 {
                    w.hush();
                    w.channel = told.1;
                }
                w.hears.change(told.0.clone());
            }
            if let Some(on) = &mut self.sing.on {
                (on.told, on.track) = (told, t);
            }
        }
        if self.sing.inline
            && let Some(on) = &self.sing.on
        {
            on.work().step();
        }
        self.sing_level();
    }

    fn sing_level(&mut self) {
        let Some(on) = &self.sing.on else { return };
        let level = on.out.lock().unwrap_or_else(PoisonError::into_inner).level_db;
        let now = Instant::now();
        let dt = self.sing.metered.map_or(0.0, |l| now.duration_since(l).as_secs_f32()).min(0.25);
        self.sing.metered = Some(now);
        // (On the gate's travel: where it reaches the thumb a note is struck.)
        self.sing.meter.step(Some(level).filter(|l| *l > DB_LOW), dt);
    }

    fn sing_ns(&self) -> i64 {
        self.rec.fake_clock.map_or_else(clock::now_ns, |c| c.1).cast_signed()
    }

    /// After every message, the rounds followed (`now`: the tick heard, while it plays): the
    /// notes heard put in the rounds they were sung in.
    pub(super) fn sing_rounds(&mut self, now: Option<i64>) {
        if self.sing.who() != Some(For::Canvas) {
            return;
        }
        let ns = self.sing_ns();
        let current = now.map(|_| self.strip_round_here());
        // (Stopped: in no round, 0.)
        self.sing.clock.note(ns, current.unwrap_or(0), now.unwrap_or(0) as f64);
        let Some(on) = &self.sing.on else { return };
        let per_ns = self.studio.bpm() / 60.0 * soundcraft_time::TICKS_PER_QUARTER as f64 / 1e9;
        let total = self.studio.total_ticks();
        let placed: Vec<(u64, Played)> = {
            let out = on.out.lock().unwrap_or_else(PoisonError::into_inner);
            let ns = |f: u64| out.begun + (f as f64 * 1e9 / f64::from(out.rate.max(1))) as i64;
            let fresh = out.notes.iter().filter(|n| ns(n.from) >= self.sing.cut);
            fresh.filter_map(|n| in_round(n, &self.sing.clock, ns, per_ns, (current, total))).filter(|p| p.0 != 0).collect()
        };
        let clock = std::mem::take(&mut self.sing.clock);
        let cut = self.sing.cut;
        self.strip_sung(|id, had| {
            // What an earlier listener heard of the round stays.
            let first = clock.first(id).filter(|_| id != 0)?;
            let first = clock.at(cut, per_ns).filter(|c| c.0 == id).map_or(first, |c| c.1);
            let mut all: Vec<Played> = had.iter().filter(|n| (n.from as f64) < first).copied().collect();
            all.extend(placed.iter().filter(|p| p.0 == id).map(|p| p.1));
            one_at_a_time(&mut all);
            Some(all)
        });
        self.sing.clock = clock;
        self.sing_in_view();
    }

    /// A note sung and ended out of the canvas' view: scrolled to (once: where it is scrolled
    /// from there is the player's).
    fn sing_in_view(&mut self) {
        let m = &self.mplay.round;
        let ended = || m.sung.iter().filter(|n| n.to.is_some());
        let now = (m.id, ended().count());
        let last = ended().next_back().map(|n| n.pitch);
        if std::mem::replace(&mut self.sing.seen, now) == now {
            return;
        }
        let Some(pitch) = last else { return };
        let d = crate::extract::degree_of(&self.inst_scale(self.studio.active), pitch);
        let h = self.view.roll_size.height;
        if let Some(y) = self.canvas_view().showing(d - 1.0, d + 1.0, h) {
            self.view.canvas_scroll_y = y;
        }
    }

    /// What came in is read to its end now, and put in its rounds (tab is about to keep them).
    pub(super) fn sing_settle(&mut self) {
        let Some(on) = self.sing.on.as_ref().filter(|o| o.who == For::Canvas) else { return };
        on.work().settle();
        let now = self.playing().then(|| self.head_ticks());
        self.sing_rounds(now);
    }

    /// The round was kept or let go: what was heard until now is in it no more.
    pub(super) fn sing_cut(&mut self) {
        self.sing.cut = self.sing_ns();
    }

    // ---- a piano roll's take ----------------------------------------------------------------

    /// Whether a take on `t` is of the audio input's notes.
    pub(super) fn roll_sings(&self, t: TrackId) -> bool {
        !self.is_drum_track(t) && self.midi_rec_of(t).audio
    }

    fn roll_hears_audio(&mut self, t: TrackId, audio: bool) {
        self.view.popup = None;
        if self.midi_rec_of(t).audio == audio {
            return;
        }
        self.set_midi_rec(t, |r| r.audio = audio);
        if self.roll_rec.open != Some(t) {
            return;
        }
        // A take recording starts again from the other input (a helper waiting for one starts).
        let recording = self.rec.lane.as_ref().is_some_and(|l| l.track == t && l.capturing());
        if recording {
            self.cancel_roll_take();
            self.rec_lane_mute(false);
            self.rec.lane = None;
        }
        if recording || self.rec.lane.is_none() {
            self.roll_rec.note = None;
            let wait = if self.rec.fake_clock.is_some() { Duration::ZERO } else { super::roll_record::CAPTURE_WAIT };
            self.roll_rec.again = Some((t, Instant::now() + wait));
            self.roll_take_again();
        }
    }

    /// A take on `t` begins to listen.
    pub(super) fn sing_take(&mut self, t: TrackId) -> Result<(), String> {
        self.sing_start(For::Roll(t), t)
    }

    /// The take on `t` is at capture beat `beat`, as the transport has it; heard a little later.
    pub(super) fn sing_take_at(&mut self, beat: f64) {
        let late = (self.player.free_position() - self.heard_now().0).max(0);
        let late = if self.rec.fake_clock.is_some() { 0.0 } else { late as f64 / self.samples_per_beat().max(1.0) };
        let ns = self.sing_ns();
        self.sing.clock.note(ns, 1, beat - late);
    }

    /// The take's listening is over: all of it read.
    pub(super) fn sing_take_ends(&mut self) {
        if let Some(on) = self.sing.on.as_ref().filter(|o| o.who != For::Canvas) {
            on.work().settle();
        }
    }

    /// The take is over, or called off.
    pub(super) fn sing_take_off(&mut self) {
        if matches!(self.sing.who(), Some(For::Roll(_))) {
            self.sing_stop();
        }
    }

    /// The notes heard of the take begun at sample `start` of the straight count, up to `now`.
    pub(super) fn sing_played(&self, start: i64, now: i64) -> Vec<rec_take::Played> {
        let Some(on) = &self.sing.on else { return Vec::new() };
        let spb = self.samples_per_beat().max(1.0);
        let per_ns = self.studio.bpm() / 60.0 / 1e9;
        let out = on.out.lock().unwrap_or_else(PoisonError::into_inner);
        let at = |f: u64| {
            let ns = out.begun + (f as f64 * 1e9 / f64::from(out.rate.max(1))) as i64;
            self.sing.clock.at(ns, per_ns).map(|c| start + (c.1 * spb).round() as i64)
        };
        let mut got: Vec<rec_take::Played> = Vec::new();
        for n in &out.notes {
            let Some(from) = at(n.from).filter(|f| *f < now) else { continue };
            let from = from.max(start);
            if n.to.and_then(at).is_some_and(|e| e <= start) {
                continue;
            }
            let end = n.to.and_then(at).unwrap_or(now).clamp(from + 1, now.max(from + 1));
            if let Some(l) = got.last_mut() {
                l.end = l.end.min(from).max(l.start + 1);
            }
            got.push(rec_take::Played { start: from, end, pitch: n.pitch, velocity: n.velocity });
        }
        got
    }
}

/// Each note ends where the next begins at the latest.
fn one_at_a_time(notes: &mut [Played]) {
    notes.sort_by_key(|n| n.from);
    for i in 1..notes.len() {
        let next = notes[i].from;
        let n = &mut notes[i - 1];
        n.to = Some(n.to.map_or(next, |t| t.min(next)).max(n.from));
    }
}

// ---- what it looks like -------------------------------------------------------------------------

/// The panel's width, and its labels'.
const PANEL_W: f32 = 268.0;
const LABEL_W: f32 = 44.0;
/// The gate's fader's length.
const GATE_W: f32 = 112.0;

/// Track `t`'s controls.
struct Controls<'a> {
    kind: Element<'a, Message>,
    input: Element<'a, Message>,
    octave: Element<'a, Message>,
    gate: Element<'a, Message>,
}

impl Tangents {
    fn sing_controls(&self, t: TrackId, color: iced::Color) -> Controls<'_> {
        let (id, s) = (t.0, self.sing_of(t));
        let m = |m: SingMsg| Some(Message::Sing(m));
        let kind = controls::group(vec![("lead".into(), !s.bass, m(SingMsg::Bass(id, false))), ("bass".into(), s.bass, m(SingMsg::Bass(id, true)))]);
        let kind = crate::ui::audio_header::tip(kind, "what is sung or played: a lead is heard sooner, bass reaches lower");
        let n = self.input_channels().max(1);
        let channel = s.channel.min(n - 1);
        let input = controls::stepper(
            format!("in {}", channel + 1),
            46.0,
            m(SingMsg::Channel(id, false)).filter(|_| channel > 0),
            m(SingMsg::Channel(id, true)).filter(|_| channel + 1 < n),
        );
        let octaves = OCTAVES.into_iter().map(|o| {
            (o.map_or_else(|| "auto".into(), |o| if o > 0 { format!("+{o}") } else { o.to_string() }), s.octave == o, m(SingMsg::Octave(id, o)))
        });
        let octave = controls::group_padded(octaves.collect(), [2.0, 6.0]);
        let octave = crate::ui::audio_header::tip(octave, "octaves up or down; auto puts a bass line in c2-b2 and leaves a lead as it is");
        let words = format!("{} db", s.gate_db);
        let mut gate = Fader::new(gate_travel(s.gate_db), words.clone());
        (gate.color, gate.width, gate.height, gate.horizontal) = (color, GATE_W, super::audio_view::HELPER_ROW_H, true);
        gate.meter = Some(self.sing.meter);
        let gate = row![
            fader::view(gate, move |i| Message::Sing(SingMsg::Gate(id, i))),
            container(text(words).type_size(theme::CAPTION).color(theme::text_dim())).width(38)
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        let gate = crate::ui::audio_header::tip(gate.into(), "a note is struck where the input comes over this level");
        Controls { kind, input, octave, gate }
    }

    /// The canvas' rec button, for the margin over the list's mute and solo.
    pub(super) fn sing_button(&self) -> Element<'_, Message> {
        use crate::ui::toolbar::{Lamp, rec_button};
        let on = self.sing.who() == Some(For::Canvas);
        let lamp = if on { Lamp::Recording } else { Lamp::Off };
        let b = rec_button(lamp, 0.0, Message::Sing(SingMsg::Canvas), 14.0);
        crate::ui::audio_header::tip(b, if on { "stop listening" } else { "audio to notes: sing or play the instrument in front" })
    }

    /// The canvas' small panel while it listens.
    pub(super) fn sing_panel(&self) -> Option<Element<'_, Message>> {
        let t = self.sing.on.as_ref().filter(|o| o.who == For::Canvas)?.track;
        let color = self.inst_inks().get(self.studio.active).copied().unwrap_or_else(theme::text);
        let c = self.sing_controls(t, color);
        let label = |name: &'static str| container(text(name).type_size(theme::CAPTION).color(theme::text_dim())).width(LABEL_W);
        let body = column![
            row![label("input"), c.input, space().width(Length::Fill), c.kind].spacing(6).align_y(Alignment::Center),
            row![label("octave"), c.octave].spacing(6).align_y(Alignment::Center),
            row![label("gate"), c.gate].spacing(6).align_y(Alignment::Center),
            text("use headphones: it hears the speakers too").type_size(theme::CAPTION).color(theme::text_faint()),
        ]
        .spacing(6);
        Some(opaque(container(body).padding([8, 10]).width(PANEL_W).style(theme::popover)))
    }

    /// The row a piano roll's recording helper has for the audio input.
    pub(super) fn sing_row(&self, t: TrackId, color: iced::Color) -> Element<'_, Message> {
        let c = self.sing_controls(t, color);
        let name = |s: &'static str| text(s).type_size(theme::CAPTION).color(theme::text_dim());
        container(row![c.input, c.kind, name("octave"), c.octave, name("gate"), c.gate].spacing(8).align_y(Alignment::Center))
            .padding(Padding { left: 76.0, ..Padding::ZERO })
            .height(super::audio_view::HELPER_ROW_H)
            .align_y(Alignment::Center)
            .clip(true)
            .into()
    }
}

impl Tangents {
    /// A screenshot of it (`msg=sing:<what>`): `canvas` (a line sung over the arrangement's first
    /// bars, its ghost and the panel) or `roll` (a piano roll's helper recording it), made up on
    /// a detached input; `-bass` after either: a bass line.
    pub(super) fn look_sing(&mut self, what: &str) -> bool {
        let (what, bass) = what.strip_suffix("-bass").map_or((what, false), |w| (w, true));
        let roll = match what {
            "canvas" => false,
            "roll" => true,
            _ => return false,
        };
        let t = if roll {
            let _ = self.update(Message::AddRollTrack);
            self.studio.roll_tracks().last().map(|r| r.track)
        } else {
            self.studio.instruments().get(self.studio.active).map(|i| i.track)
        };
        let Some(t) = t else { return false };
        if self.studio.action("bars", |s, k| s.set_bars(k, 2)).is_err() {
            return false;
        }
        self.sync();
        self.sing.inline = true;
        self.set_midi_rec(t, |r| (r.audio, r.sing.bass) = (roll, bass));
        let rate = 48_000;
        self.use_recorder(soundcraft_playback::record::Recorder::detached(rate, 2));
        let beat_ns = 60e9 / self.studio.bpm();
        let q = soundcraft_time::TICKS_PER_QUARTER;
        self.rec.fake_clock = Some((0, 0));
        self.roll_rec.test_position = Some(0);
        if roll {
            self.sing_press_roll(t);
        } else {
            self.shot_play = Some(0);
            self.strip_follow();
            self.sing_msg(SingMsg::Canvas);
        }
        // Six beats in steps of 20 ms: a line a little off the grid and the semitones.
        let line: [(f64, f64, f64); 7] =
            [(0.05, 0.8, 60.2), (1.02, 0.45, 63.1), (1.52, 0.4, 65.0), (2.03, 0.9, 67.15), (3.04, 0.45, 65.1), (3.55, 0.4, 63.0), (4.02, 1.8, 60.1)];
        let down = if bass { 24.0 } else { 0.0 };
        let step = rate as usize / 50;
        let (mut phase, mut at) = (0.0f64, 0usize);
        while (at as f64) * 1e9 / f64::from(rate) < 5.3 * beat_ns {
            let data: Vec<f32> = (at..at + step)
                .flat_map(|i| {
                    let b = i as f64 * 1e9 / f64::from(rate) / beat_ns;
                    let x = line.iter().find(|n| b >= n.0 && b < n.0 + n.1).map_or(0.0, |n| {
                        phase += crate::extract::pitch::hz_of(n.2 - down) / f64::from(rate);
                        let edge = ((b - n.0).min(n.0 + n.1 - b) * 40.0).min(1.0);
                        (1..5).map(|h| (phase * f64::from(h) * std::f64::consts::TAU).sin() / f64::from(h)).sum::<f64>() * edge * 0.25
                    });
                    [x as f32; 2]
                })
                .collect();
            if let Some(r) = &self.rec.recorder {
                r.feed(&data, (at as f64 * 1e9 / f64::from(rate)) as u64);
            }
            at += step;
            let ns = at as f64 * 1e9 / f64::from(rate);
            self.rec.fake_clock = Some((0, ns as u64));
            let tick = (ns / beat_ns * q as f64) as i64;
            self.sing_follow();
            if roll {
                self.roll_rec.test_position = Some(self.studio.samples_at(tick));
                self.roll_rec_tick();
            } else {
                self.shot_play = Some(tick);
                self.strip_follow();
            }
        }
        self.sync();
        self.sing.listening()
    }

    fn sing_press_roll(&mut self, t: TrackId) {
        self.roll_record(super::roll_record::RollRecMsg::Toggle(t.0));
    }
}

#[cfg(test)]
mod tests;
