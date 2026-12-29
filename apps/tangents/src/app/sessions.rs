//! Session recording, stage 1: the toolbar's record button records a performance on the open
//! project as a session (see `model::sessions` for what is kept and how).
//!
//! **Start.** The button arms. Playing, the recording begins exactly where the loop next starts
//! over; stopped, it begins with playback at the first move (a control touched, a mute, a
//! controller moved, or play pressed; a move starts playback). The audio thread begins the
//! master capture on that very block (`SessionTap::cue`), so the file starts on the loop's start.
//! While armed or recording the toolbar shows the time, the bar and beat, the pass, and a cancel
//! (recording: press twice) that leaves nothing on disk. The button again ends it (the last
//! pass partial) and opens the session's page.
//!
//! **What is captured.** The master mix (after the main fader, without the click), and an event
//! log on the master file's own clock: each event carries the frame the capture had reached
//! when it happened, which is where it lands in the audio (one audio block, at most 512 frames,
//! about 11 ms at 48 kHz, is the resolution). Pointer moves of every control the matrix can
//! reach (faders, pans, sends, instrument and effect parameters, pads, device bars) are logged
//! from the update that handled them, by target and travel; track mutes and solos and drum row
//! mutes, the transport and the history's current step are compared after every update.
//! Controllers (MIDI, gamepads with their motion, the performance panel and the phone, device
//! panels' gamepad layouts) are sampled on the UI tick (a frame while playing, at most 33 ms
//! apart): the hub's raw values and every live connection's value, logged when they change.
//!
//! **Structure** is not captured in this stage: editing the arrangement while recording is
//! allowed, and marks the session "edited while recording" (only its audio is exact then).
//! Recording makes no undo steps; autosave goes on; leaving the project or quitting ends and
//! keeps the session.

use super::{Message, Tangents};
use crate::model::chords;
use crate::model::structures::{Line, PartRef};
use crate::controls::Control;
use crate::model::matrix::{Target, What};
use crate::model::sessions::{self as ss, Log, SessionMeta, Summary};
use crate::model::strips::{Across, Strip, VZoom};
use crate::model::unroll::Sounded;
use serde_json::json;
use soundcraft_playback::session_rec::{Listen, SessionCapture, SessionTap};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often the log is flushed while recording.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// Smaller changes of a value are not logged.
const EPS: f32 = 1e-4;
/// A controller moved this far from where it was when armed starts the recording.
const FIRST_MOVE: f32 = 0.02;

#[derive(Debug, Clone)]
pub enum SessMsg {
    /// The toolbar's button: arm, or end (armed only: disarm).
    Toggle,
    /// Cancel: armed, at once; recording, the first press asks, the second discards.
    Cancel,
    /// A session of the open project, by id: its page.
    Open(String),
    /// A session of project `.0` (opened first), from its tile.
    OpenIn(String, String),
    /// Back to the project.
    Close,
    NameInput(String),
    NameDone,
    /// Play or stop the master on the page.
    Listen,
    /// A strip of the page pressed or dragged at a fraction of the length, and let go.
    Seek(f32),
    SeekEnd,
    /// The page's loop area as a drag in its ruler has it (frames; none: cleared), and the
    /// drag let go (see `session_loop`).
    Loop(Option<(u64, u64)>),
    LoopEnd,
    /// A click in the page's ruler: the playhead put at a fraction of the length (playback
    /// goes on from there).
    Place(f32),
    /// How the second strip shows the sound.
    Style(crate::model::sound_view::Style),
    /// A strip's vertical zoom: its slider moved (0 … 1) and let go, or the wheel over it.
    VZoom(Strip, f32),
    VZoomEnd(Strip),
    VZoomTo(Strip, VZoom),
    /// The part of the recording the strips show (the wheel).
    Across(Across),
    /// The to-do line under the strips: typed, its "at time", entered; and a to-do of the
    /// project shown where it points (its session's page, the playhead there).
    TodoInput(String),
    TodoTimed,
    TodoAdd,
    TodoGo(u64),
    /// "export audio…": its formats shown or put away, one chosen, the save dialog, where to,
    /// and a cancel (see `session_export`).
    ExportOpen,
    ExportFormat(crate::encode::Format),
    Export,
    ExportTo(Option<PathBuf>),
    ExportCancel,
    /// First press arms, second deletes.
    Delete,
    /// The mastering panel (see `mastering_panel`).
    Master(super::mastering_panel::MasterMsg),
    /// The session's arrangement (see `arrange_view`).
    Arr(super::arrange_view::ArrMsg),
}

/// When an armed session begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// At the loop's next start (it was playing).
    Wrap,
    /// With playback, at the first move (it was stopped).
    FirstMove,
}

/// What the log said last, to log only changes.
#[derive(Default)]
struct Last {
    targets: HashMap<Target, f32>,
    ctl: HashMap<Control, f32>,
    hub_count: u64,
    cells: HashMap<u64, f32>,
    mutes: Vec<(u64, bool, bool)>,
    rows: Vec<(u64, Vec<bool>)>,
    playing: bool,
    wraps: u64,
    head: Option<String>,
    rev: u64,
    shape: u64,
    harmony: Option<Harmony>,
}

/// The chord sounding and the name of the part playing, as the log keeps them.
type Harmony = (Sounded, Option<String>);

/// A session being armed or recorded.
pub struct Live {
    pub meta: SessionMeta,
    pub dir: PathBuf,
    cap: SessionCapture,
    log: Log,
    pub wait: Wait,
    /// The start is logged (the recording has begun, or begins with the playback just started).
    started: bool,
    last: Last,
    /// The controllers' values when armed (a move from there starts a stopped one).
    armed_ctl: HashMap<Control, f32>,
    controls: HashSet<Target>,
    controllers: HashSet<String>,
    flushed: Instant,
    /// Screenshots only: frames as if recorded.
    pub fake_frames: Option<u64>,
}

impl Live {
    /// Frames recorded so far.
    pub fn frames(&self) -> u64 {
        self.fake_frames.unwrap_or_else(|| self.cap.frames())
    }

    /// Recording (not only armed).
    pub fn recording(&self) -> bool {
        self.started || self.fake_frames.is_some()
    }

    /// The pass now (1 from the start).
    pub fn pass(&self) -> u64 {
        if self.fake_frames.is_some() {
            return self.meta.passes.max(1);
        }
        self.cap.wraps().0 + 1
    }

    fn event(&mut self, k: &str, fields: serde_json::Value) {
        let f = self.cap.frames();
        if let Err(e) = self.log.event(f, k, fields) {
            crate::applog::line(&format!("session log: {e}"));
        }
    }
}

/// The sessions side of the app.
pub struct SessState {
    /// The tap the player hands the main output to, and the file player of the page.
    pub tap: Arc<SessionTap>,
    pub listen: Arc<Listen>,
    pub live: Option<Live>,
    /// Cancel was pressed once while recording.
    pub cancel_armed: bool,
    /// The open project's sessions.
    pub listed: Vec<SessionMeta>,
    pub page: Option<super::session_page::Page>,
    /// Unrolling or exporting in the background, and the arrangement view.
    pub job: Option<super::arrange_view::Job>,
    pub arr: Option<super::arrange_view::ArrView>,
    /// A session's audio being exported, and the pictures of the last sessions opened (by their
    /// ids and lengths).
    pub export: Option<super::session_export::Job>,
    pub pictures: Vec<((String, u64), super::session_strips::Pictures)>,
}

impl SessState {
    pub fn new(rate: u32) -> SessState {
        SessState {
            tap: Arc::new(SessionTap::new(rate)),
            listen: Arc::new(Listen::new(rate)),
            live: None,
            cancel_armed: false,
            listed: Vec::new(),
            page: None,
            job: None,
            arr: None,
            export: None,
            pictures: Vec::new(),
        }
    }

    /// Wants quick ticks: armed, recording, listening, or working on something it shows.
    pub fn busy(&self) -> bool {
        self.live.is_some() || self.export.is_some() || self.page.as_ref().is_some_and(|p| p.listening.is_some() || p.loading.is_some()) || self.job.is_some() || self.arr.as_ref().is_some_and(|v| v.listening.is_some())
    }
}

/// The toolbar's readout while armed or recording.
pub struct Readout {
    pub recording: bool,
    /// "1:23", and "33.2  ×5" (bar.beat since the start, the pass); armed: "armed", "next loop".
    pub top: String,
    pub bottom: String,
    pub cancel_armed: bool,
    /// The button's glow, 0 to 1.
    pub pulse: f32,
}

impl Tangents {
    /// The open project's folder, when it has one on disk.
    pub(super) fn project_dir(&self) -> Option<PathBuf> {
        let store = self.projects.store.as_ref()?;
        (!self.projects.placeholder).then(|| store.dir(&self.projects.meta.id))
    }

    /// Lists the open project's sessions again.
    pub(super) fn refresh_sessions(&mut self) {
        let live = self.sess.live.as_ref().map(|l| l.meta.id.clone());
        self.sess.listed = self.project_dir().map(|d| ss::list(&d, live.as_deref())).unwrap_or_default();
    }

    pub(super) fn sess_msg(&mut self, m: SessMsg) -> iced::Task<Message> {
        match m {
            SessMsg::Toggle => {
                if self.sess.live.as_ref().is_some_and(Live::recording) {
                    self.end_session(None, true);
                } else if self.sess.live.is_some() {
                    self.discard_session("disarmed");
                } else {
                    let r = self.arm_session();
                    self.report(r);
                }
            }
            SessMsg::Cancel => {
                if self.sess.live.as_ref().is_some_and(Live::recording) && !self.sess.cancel_armed {
                    self.sess.cancel_armed = true;
                } else if self.sess.live.is_some() {
                    self.discard_session("session discarded");
                }
            }
            other => return self.page_msg(other),
        }
        iced::Task::none()
    }

    /// Arms a session: its folder, log and cued capture are made now.
    pub(super) fn arm_session(&mut self) -> Result<(), String> {
        if self.sess.live.is_some() {
            return Ok(());
        }
        if self.projects.store.is_none() || self.projects.placeholder {
            return Err("sessions are kept in a project: open or make one first".into());
        }
        self.close_session_page();
        // (The tap is this capture's own: tg-match stops listening.)
        self.match_listen_end();
        // The project on disk first, so its tile lists the session.
        self.projects.save(&mut self.studio)?;
        let project = self.project_dir().ok_or("no project folder")?;
        let id = crate::model::project::new_id();
        let dir = ss::dir_of(&project).join(&id);
        let number = ss::next_number(&project);
        let rate = self.studio.engine.session().sample_rate.hz();
        let (beats, _) = self.studio.meter();
        let meta = SessionMeta {
            format: ss::FORMAT,
            id,
            project: self.projects.meta.id.clone(),
            name: format!("session {number}"),
            number,
            created: crate::model::project::now(),
            start_step: None,
            rate,
            frames: 0,
            seconds: 0.0,
            bars: 0.0,
            bpm: self.studio.bpm(),
            beats_per_bar: beats.max(1),
            loop_bars: self.studio.bars(),
            passes: 0,
            edited: false,
            complete: false,
            recovered: false,
            dropped: 0,
            latency_ms: None,
            summary: Summary::default(),
            // (Should it be interrupted, the mastering as it was when it began.)
            mastering: Some(super::mastering_panel::kept(self.studio.volume(crate::model::mix::Channel::Main), self.project_mastering())),
        };
        let made = (|| {
            ss::write(&dir, &meta)?;
            let log = Log::create(&dir, rate)?;
            let gain = meta.mastering.as_ref().map(ss::Mastering::capture_gain);
            let cap = SessionCapture::start_cued(Arc::clone(&self.sess.tap), &dir.join(ss::MASTER), rate, Some(&dir.join(ss::PEAKS)), gain)?;
            Ok::<_, String>((log, cap))
        })();
        let (log, cap) = match made {
            Ok(x) => x,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(e);
            }
        };
        let wait = if self.player.is_playing() { Wait::Wrap } else { Wait::FirstMove };
        let armed_ctl = self.ctl.controls.hub.with_raw(|r| r.values.iter().map(|(c, v)| (c.clone(), v.0)).collect());
        let last = Last { mutes: self.mute_state(), rows: self.row_state(), ..Last::default() };
        self.sess.cancel_armed = false;
        self.sess.live = Some(Live {
            meta,
            dir,
            cap,
            log,
            wait,
            started: false,
            last,
            armed_ctl,
            controls: HashSet::new(),
            controllers: HashSet::new(),
            flushed: Instant::now(),
            fake_frames: None,
        });
        Ok(())
    }

    /// Every track's mute and solo.
    pub(super) fn mute_state(&self) -> Vec<(u64, bool, bool)> {
        self.studio
            .engine
            .session()
            .tracks
            .iter()
            .filter(|t| t.kind != soundcraft_engine::model::TrackKind::Master)
            // A group's channel is soloed with its group (see `crate::multitrack`): its mute is
            // what it is heard as within the group.
            .map(|t| (t.id.0, t.mixer.mute, t.mixer.solo || t.folder.and_then(|f| self.studio.engine.session().track(f)).is_some_and(|f| f.mixer.solo)))
            .collect()
    }

    /// Every drum track's row mutes.
    fn row_state(&self) -> Vec<(u64, Vec<bool>)> {
        self.studio.drum_tracks().iter().map(|d| (d.track.0, self.studio.row_mutes_of(d.track).to_vec())).collect()
    }

    /// A number that changes when the arrangement's structure does: tracks, their clips and
    /// notes, tempo and metre, canvas shapes (not parameters, mixer settings or automation).
    fn structure(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        let s = self.studio.engine.session();
        for t in &s.tracks {
            t.id.0.hash(&mut h);
            t.instrument.as_ref().map(|i| i.plugin.as_str()).hash(&mut h);
            for c in t.clips() {
                serde_json::to_vec(c).unwrap_or_default().hash(&mut h);
            }
        }
        self.studio.bpm().to_bits().hash(&mut h);
        self.studio.meter().hash(&mut h);
        serde_json::to_vec(&self.projects.meta.shapes).unwrap_or_default().hash(&mut h);
        h.finish()
    }

    /// The recording begins (logged): where the transport was, the history step, the state of
    /// the mutes.
    fn begin_log(&mut self, pos: i64) {
        let head = self.hist.head.clone();
        let (mutes, rows, rev, shape) = (self.mute_state(), self.row_state(), self.studio.engine.revision, self.structure());
        let latency = self.player.reported_latency().map(|d| d.as_secs_f64() * 1000.0);
        let playing = self.player.is_playing();
        let Some(live) = self.sess.live.as_mut() else { return };
        // Started by a first move: the state before it is the start, the move its first event.
        let (mutes, rows) = if live.wait == Wait::FirstMove { (live.last.mutes.clone(), live.last.rows.clone()) } else { (mutes, rows) };
        live.started = true;
        live.log.begin();
        live.meta.start_step.clone_from(&head);
        live.meta.created = crate::model::project::now();
        live.meta.latency_ms = latency;
        live.meta.passes = 1;
        live.event("start", json!({"pos": pos, "step": head, "playing": true}));
        for (t, m, s) in &mutes {
            live.event("mute", json!({"track": t, "on": m, "init": true}));
            if *s {
                live.event("solo", json!({"track": t, "on": true, "init": true}));
            }
        }
        for (t, r) in &rows {
            if r.iter().any(|x| *x) {
                live.event("rows", json!({"track": t, "muted": r}));
            }
        }
        live.last = Last { mutes, rows, rev, shape, head, playing, ..std::mem::take(&mut live.last) };
        if let Err(e) = ss::write(&live.dir, &live.meta) {
            crate::applog::line(&format!("session: {e}"));
        }
        self.log_harmony();
    }

    /// What sounds now: the chord (the part's over the hand's), and the part, progression row or
    /// structure (with its part) playing.
    fn harmony_now(&self) -> Harmony {
        let s = self.sections.sounding.clone().unwrap_or_else(|| self.hand_sounding());
        let voicing = self.chord_set().voicing;
        let (root, words) = super::sections::sounding_words(&s, voicing);
        let tones = s.pick.as_ref().and_then(|p| chords::realise(p, s.root, &s.mode, voicing)).map(|(_, c)| c.tones).unwrap_or_default();
        let chord = if root.is_some() { Sounded { root, tones, words } } else { Sounded::default() };
        (chord, self.part_name_now())
    }

    fn part_name_now(&self) -> Option<String> {
        let play = self.sections.play.as_ref().filter(|p| !p.preview)?;
        let named = |id: u64| self.super_meta().sections.iter().find(|s| s.id == id).map(|s| s.name.clone());
        if let Some(id) = play.now.id {
            return named(id);
        }
        play.row_now()?;
        Some(match self.super_playing()? {
            (Line::Row(id), _) => self.super_row(id)?.name.clone(),
            (Line::Part(id), _) => named(id)?,
            (Line::Structure(id), beat) => {
                let s = self.super_structure(id)?;
                let part = s.at(beat, |p| self.part_beats(p)).and_then(|t| s.items.get(t.item)).and_then(|it| match it.part {
                    PartRef::Row(id) => self.super_row(id).map(|r| r.name.clone()),
                    PartRef::Part(id) => named(id),
                });
                [Some(s.name.clone()), part].into_iter().flatten().filter(|n| !n.trim().is_empty()).collect::<Vec<_>>().join(" · ")
            }
        })
    }

    /// The chord or the part changed (one waiting for its bar or beat is logged when it comes
    /// in), or the recording begins: logged.
    fn log_harmony(&mut self) {
        let first = self.sess.live.as_ref().is_some_and(|l| l.started && l.last.harmony.is_none());
        if !first && (self.chords_pending() || !self.player.is_playing()) {
            return;
        }
        let now = self.harmony_now();
        let Some(live) = self.sess.live.as_mut().filter(|l| l.started) else { return };
        let was = live.last.harmony.replace(now.clone());
        let (chord, part) = now;
        if was.as_ref().is_none_or(|w| w.0 != chord) {
            live.event("chord", json!({"root": chord.root, "tones": chord.tones, "words": chord.words}));
        }
        if was.as_ref().is_none_or(|w| w.1 != part) {
            live.event("part", json!({"name": part}));
        }
    }

    /// A cued capture that began on the audio thread (the loop started over) is logged.
    fn notice_begin(&mut self) {
        let Some(live) = &self.sess.live else { return };
        if live.started || !live.cap.begun() {
            return;
        }
        // Where the loop started: the playhead now less what was recorded since.
        let (start, end) = self.studio.lap_range();
        let len = (end - start).max(1);
        let pos = start + (self.player.position() - i64::try_from(live.cap.frames()).unwrap_or(0) - start).rem_euclid(len);
        self.begin_log(pos);
    }

    /// After every update while a session is armed or recording: a first move starts a stopped
    /// one; moves, mutes, the transport, the history's step and structure changes are logged.
    pub(super) fn session_after(&mut self, control: Option<&Message>) {
        let Some(live) = &self.sess.live else { return };
        if live.wait == Wait::FirstMove && !live.started {
            let moved = control.is_some() || self.mute_state() != live.last.mutes || self.row_state() != live.last.rows;
            self.first_move(moved);
        }
        self.notice_begin();
        if !self.sess.live.as_ref().is_some_and(|l| l.started) {
            return;
        }
        if let Some(m) = control {
            self.log_moves(m);
        }
        self.log_mutes();
        self.log_harmony();
        self.log_step_and_structure();
    }

    /// Armed while stopped: a move (or play pressed) starts playback, and the recording with it.
    fn first_move(&mut self, moved: bool) {
        let playing = self.player.is_playing();
        if !moved && !playing {
            return;
        }
        let from = self.start_at(self.player.position());
        if !playing {
            self.toggle_play();
        }
        self.begin_log(from);
    }

    /// (A drum row's mute is logged as one: see [`Self::log_mutes`].)
    fn log_moves(&mut self, m: &Message) {
        let values: Vec<(Target, f32)> = self.touched_targets(m).into_iter().filter(|t| !matches!(t.what, What::RowMute { .. })).filter_map(|t| Some((t.clone(), self.target_travel(&t)?))).collect();
        let Some(live) = self.sess.live.as_mut() else { return };
        for (t, v) in values {
            if live.last.targets.get(&t).is_some_and(|x| (x - v).abs() < EPS) {
                continue;
            }
            live.last.targets.insert(t.clone(), v);
            live.meta.summary.moves += 1;
            live.controls.insert(t.clone());
            live.event("move", json!({"target": t, "v": v}));
        }
        live.meta.summary.controls = live.controls.len() as u64;
    }

    fn log_mutes(&mut self) {
        let (mutes, rows) = (self.mute_state(), self.row_state());
        let Some(live) = self.sess.live.as_mut() else { return };
        if mutes != live.last.mutes {
            for (t, m, s) in &mutes {
                let before = live.last.mutes.iter().find(|x| x.0 == *t).map_or((false, false), |x| (x.1, x.2));
                if before.0 != *m {
                    live.meta.summary.mutes += 1;
                    live.event("mute", json!({"track": t, "on": m}));
                }
                if before.1 != *s {
                    live.meta.summary.mutes += 1;
                    live.event("solo", json!({"track": t, "on": s}));
                }
            }
            live.last.mutes = mutes;
        }
        if rows != live.last.rows {
            for (t, r) in &rows {
                let before = live.last.rows.iter().find(|x| x.0 == *t).map(|x| x.1.clone()).unwrap_or_default();
                for (i, on) in r.iter().enumerate() {
                    if before.get(i).copied().unwrap_or(false) != *on {
                        live.meta.summary.mutes += 1;
                        live.event("row", json!({"track": t, "row": i, "on": on}));
                    }
                }
            }
            live.last.rows = rows;
        }
    }

    fn log_step_and_structure(&mut self) {
        let head = self.hist.head.clone();
        let label = head
            .as_ref()
            .and_then(|id| self.projects.history.as_ref().and_then(|h| h.read(|t| t.step(id).map(|s| s.label.clone()))))
            .unwrap_or_default();
        let rev = self.studio.engine.revision;
        let shape = self.sess.live.as_ref().filter(|l| l.last.rev != rev).map(|_| self.structure());
        let Some(live) = self.sess.live.as_mut() else { return };
        if head != live.last.head {
            live.meta.summary.steps += 1;
            live.event("step", json!({"id": head, "label": label}));
            live.last.head = head;
        }
        if let Some(shape) = shape {
            live.last.rev = rev;
            if shape != live.last.shape {
                live.last.shape = shape;
                if !live.meta.edited {
                    live.meta.edited = true;
                    live.event("edit", json!({}));
                }
            }
        }
    }

    /// Upkeep while a session is armed or recording: the begin noticed, controllers sampled,
    /// the transport and passes logged, the log flushed; a change of rate ends it.
    pub(super) fn session_tick(&mut self, now: Instant) {
        self.page_tick();
        self.arr_tick();
        self.pictures_tick();
        self.session_export_tick();
        let Some(live) = &self.sess.live else { return };
        if live.cap.ended() {
            self.end_session(Some("the sample rate changed"), true);
            return;
        }
        if live.wait == Wait::FirstMove && !live.started {
            let moved = self.controller_moved();
            self.first_move(moved);
        }
        self.notice_begin();
        if !self.sess.live.as_ref().is_some_and(|l| l.started) {
            return;
        }
        self.sample_controllers();
        self.log_harmony();
        let playing = self.player.is_playing();
        let pos = self.player.position();
        let Some(live) = self.sess.live.as_mut() else { return };
        if playing != live.last.playing {
            live.last.playing = playing;
            live.meta.summary.transport += 1;
            live.event("transport", json!({"play": playing, "pos": pos}));
        }
        let (wraps, at) = live.cap.wraps();
        if wraps != live.last.wraps {
            live.last.wraps = wraps;
            live.meta.passes = wraps + 1;
            if let Err(e) = live.log.event(at, "pass", json!({"n": wraps + 1})) {
                crate::applog::line(&format!("session log: {e}"));
            }
        }
        if now.saturating_duration_since(live.flushed) >= FLUSH_EVERY && live.log.dirty() {
            live.flushed = now;
            if let Err(e) = live.log.flush() {
                crate::applog::line(&format!("session log: {e}"));
            }
        }
    }

    /// A controller moved since the session was armed.
    fn controller_moved(&self) -> bool {
        let Some(live) = &self.sess.live else { return false };
        self.ctl.controls.hub.with_raw(|r| r.values.iter().any(|(c, v)| live.armed_ctl.get(c).is_none_or(|a| (a - v.0).abs() >= FIRST_MOVE)))
    }

    /// The controllers' raw values and the live connections' values, where they changed.
    fn sample_controllers(&mut self) {
        let cells: Vec<(u64, f32)> = self.ctl.cells.iter().map(|(id, c)| (*id, soundcraft_mix::live_value(c))).collect();
        let Some(live) = self.sess.live.as_ref() else { return };
        let changed_cells: Vec<(u64, f32)> =
            cells.into_iter().filter(|(id, v)| live.last.cells.get(id).is_none_or(|x| (x - v).abs() >= EPS)).collect();
        let devices: HashMap<u64, (Target, (f32, f32))> = if changed_cells.is_empty() {
            HashMap::new()
        } else {
            self.device_rows().into_iter().map(|r| (r.id, (r.target, r.range))).chain(self.crank_rows().into_iter().map(|r| (r.0, (r.1, (0.0, 1.0))))).collect()
        };
        let hub = Arc::clone(&self.ctl.controls.hub);
        let Some(live) = self.sess.live.as_mut() else { return };
        hub.with_raw(|r| {
            if r.count == live.last.hub_count {
                return;
            }
            live.last.hub_count = r.count;
            for (c, (v, _)) in &r.values {
                if live.last.ctl.get(c).is_some_and(|x| (x - v).abs() < EPS) {
                    continue;
                }
                live.last.ctl.insert(c.clone(), *v);
                live.meta.summary.controller_moves += 1;
                live.controllers.insert(c.label());
                live.event("ctl", json!({"control": c, "v": v}));
            }
        });
        for (id, v) in changed_cells {
            live.last.cells.insert(id, v);
            live.meta.summary.controller_moves += 1;
            match devices.get(&id) {
                // (The target's own travel: a control panel's wire goes over its range.)
                Some((t, (a, b))) => live.event("cell", json!({"row": id, "v": a + (b - a) * v, "target": t})),
                None => live.event("cell", json!({"row": id, "v": v})),
            }
        }
        live.meta.summary.controllers = live.controllers.len() as u64;
    }

    /// Ends the session: its files completed, kept; then (`page`) its page. One that never began
    /// is discarded. `why`: it ended by itself.
    pub(super) fn end_session(&mut self, why: Option<&str>, page: bool) {
        let Some(mut live) = self.sess.live.take() else { return };
        self.sess.cancel_armed = false;
        if !live.started {
            drop(live.cap);
            drop(live.log);
            let _ = std::fs::remove_dir_all(&live.dir);
            if let Some(w) = why {
                self.status = Some((format!("{w}: the armed session was called off"), Instant::now()));
            }
            return;
        }
        let master = live.dir.join(ss::MASTER);
        let (frames, dropped, limited) = match live.cap.finish() {
            Ok(c) => (c.frames, c.dropped, c.limited),
            Err(e) => {
                self.report(Err(e));
                (soundcraft_playback::session_rec::frames_in(&master), 0, false)
            }
        };
        if let Err(e) = live.log.event(frames, "end", json!({"frames": frames})).and_then(|()| live.log.flush()) {
            crate::applog::line(&format!("session log: {e}"));
        }
        // Main's mastering preview as it is now goes with it.
        let chain = self.project_mastering();
        let m = &mut live.meta;
        if let Some(k) = &mut m.mastering {
            (k.chain, k.limited) = (chain, limited);
        }
        m.frames = frames;
        m.seconds = frames as f64 / f64::from(m.rate.max(1));
        m.bars = m.bars_in(frames);
        m.dropped = dropped;
        m.complete = true;
        let r = ss::write(&live.dir, m);
        self.report(r);
        if self.player.is_playing() && page {
            self.player.stop();
        }
        let id = live.meta.id.clone();
        let lost =
            if dropped > 0 { format!(" ({} ms lost to a busy disk)", dropped * 1000 / u64::from(live.meta.rate.max(1))) } else { String::new() };
        let said = match why {
            Some(w) => format!("{w}: {} kept{lost}", live.meta.name),
            None => format!("{} kept{lost}", live.meta.name),
        };
        if why.is_some() || !lost.is_empty() || !page {
            self.status = Some((said, Instant::now()));
        }
        self.refresh_sessions();
        if page {
            self.open_session_page(&id);
        }
    }

    /// Calls the session off: nothing of it stays on disk.
    pub(super) fn discard_session(&mut self, said: &str) {
        let Some(live) = self.sess.live.take() else { return };
        self.sess.cancel_armed = false;
        let dir = live.dir.clone();
        drop(live);
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            self.report(Err(format!("{}: {e}", dir.display())));
        }
        self.status = Some((said.to_string(), Instant::now()));
    }

    /// The toolbar's readout, while armed or recording.
    pub(super) fn session_readout(&self) -> Option<Readout> {
        let live = self.sess.live.as_ref()?;
        if !live.recording() {
            // Armed: the lamp blinks slowly.
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let pulse = if ms % 1200 < 600 { 1.0 } else { 0.0 };
            return Some(Readout {
                recording: false,
                top: "armed".into(),
                bottom: if live.wait == Wait::Wrap { "next loop".into() } else { "first move".into() },
                cancel_armed: false,
                pulse,
            });
        }
        let frames = live.frames();
        let secs = frames as f64 / f64::from(live.meta.rate.max(1));
        let pulse = (0.5 + 0.5 * (secs * std::f64::consts::TAU / 1.6).sin()) as f32;
        Some(Readout {
            recording: true,
            top: ss::clock(secs),
            bottom: format!("{}  ×{}", ss::bar_beat(frames, &live.meta), live.pass()),
            cancel_armed: self.sess.cancel_armed,
            pulse,
        })
    }

    /// Screenshots: a session armed, or recording for `secs` (made up) on its `pass`.
    pub(super) fn look_session(&mut self, secs: Option<(f64, u64)>) -> bool {
        // The look's scene is a stand-in project; a session needs it kept (in the look's data).
        self.projects.placeholder = false;
        if self.arm_session().is_err() {
            return false;
        }
        let Some((secs, pass)) = secs else { return true };
        let Some(live) = self.sess.live.as_mut() else { return false };
        live.fake_frames = Some((secs * f64::from(live.meta.rate)) as u64);
        live.meta.passes = pass;
        true
    }

    /// Screenshots: a made-up finished session on the open project (a 2:14 master at a low
    /// rate, its peaks and log), listed; `mastered`: kept before the mastering preview, with the
    /// project's (else recorded before there was one), its peaks `limited`.
    pub(super) fn look_session_made(&mut self, mastered: bool, limited: bool) -> bool {
        self.projects.placeholder = false;
        let Some(project) = self.project_dir() else { return false };
        let _ = self.projects.save(&mut self.studio);
        let rate = 8_000u32;
        let number = ss::next_number(&project);
        let id = crate::model::project::new_id();
        let dir = ss::dir_of(&project).join(&id);
        let secs = 134.0;
        let frames = (secs * f64::from(rate)) as u64;
        let bpm = self.studio.bpm();
        let mut meta = SessionMeta {
            format: ss::FORMAT,
            id,
            project: self.projects.meta.id.clone(),
            name: format!("session {number}"),
            number,
            // A fixed moment (11 dec 2026, about 17:00 UTC), so its page's date line is the
            // same in every picture.
            created: 1_796_662_800,
            start_step: self.hist.head.clone(),
            rate,
            frames,
            seconds: secs,
            bars: 0.0,
            bpm,
            beats_per_bar: 4,
            loop_bars: self.studio.bars(),
            passes: 0,
            edited: false,
            complete: true,
            recovered: false,
            dropped: 0,
            latency_ms: None,
            mastering: mastered.then(|| ss::Mastering { limited, ..super::mastering_panel::kept(0.0, self.project_mastering()) }),
            summary: Summary { moves: 214, controls: 6, controller_moves: 1380, controllers: 3, mutes: 9, transport: 0, steps: 0 },
        };
        meta.bars = meta.bars_in(frames);
        meta.passes = (meta.bars / meta.loop_bars.max(1) as f64).ceil() as u64;
        let r = (|| {
            ss::write(&dir, &meta)?;
            let gain = meta.mastering.as_ref().map(ss::Mastering::capture_gain);
            let frame: u16 = if gain.is_some() { 6 } else { 8 };
            let mut wav = Vec::with_capacity(44 + frames as usize * usize::from(frame));
            let data = u32::try_from(frames * u64::from(frame)).unwrap_or(u32::MAX);
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(data + 36).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            for v in [if gain.is_some() { 1u16 } else { 3 }, 2] {
                wav.extend_from_slice(&v.to_le_bytes());
            }
            for v in [rate, rate * u32::from(frame)] {
                wav.extend_from_slice(&v.to_le_bytes());
            }
            for v in [frame, frame * 4] {
                wav.extend_from_slice(&v.to_le_bytes());
            }
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&data.to_le_bytes());
            let beat = f64::from(rate) * 60.0 / bpm.max(1.0);
            let mut peaks = Vec::new();
            let mut peak = 0.0f32;
            for i in 0..frames {
                let t = i as f64;
                let env = (-(t % beat) / (beat * 0.25)).exp();
                let swell = 0.35 + 0.3 * (t / (f64::from(rate) * 20.0)).sin().abs();
                let v = (((t * 0.07).sin() * env * swell) as f32).clamp(-1.0, 1.0);
                for x in [v, v * 0.9] {
                    match gain {
                        Some(g) => wav.extend_from_slice(&((x * g * 8_388_607.0) as i32).to_le_bytes()[..3]),
                        None => wav.extend_from_slice(&x.to_le_bytes()),
                    }
                }
                peak = peak.max(v.abs());
                if (i + 1) % soundcraft_playback::session_rec::PEAK_FRAMES == 0 {
                    peaks.push((peak.sqrt() * 255.0).round() as u8);
                    peak = 0.0;
                }
            }
            std::fs::write(dir.join(ss::MASTER), wav).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(ss::PEAKS), peaks).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(ss::LOG), "{\"kind\":\"tangents-session-log\",\"format\":1}\n").map_err(|e| e.to_string())
        })();
        self.refresh_sessions();
        r.is_ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::controls::MidiWhat;
    use crate::model::mix::Channel;
    use crate::model::project::Store;
    use crate::ui::knob::KnobInput;

    /// An app on a project in a temp store (no devices: the player runs its silent clock).
    pub(crate) fn stored_app() -> (Tangents, crate::tempdir::TempDir) {
        let dir = crate::tempdir::TempDir::new("tangents-sessions");
        let store = Store::new(dir.to_path_buf());
        let (studio, projects, _) = super::super::projects::Projects::boot(Some(store));
        let mut a = Tangents::with(studio, projects);
        a.dialogs = false;
        a.projects.placeholder = false;
        (a, dir)
    }

    fn sessions_dir(a: &Tangents) -> PathBuf {
        ss::dir_of(&a.project_dir().unwrap())
    }

    fn events(dir: &std::path::Path) -> Vec<serde_json::Value> {
        std::fs::read_to_string(dir.join(ss::LOG)).unwrap().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    fn kinds(ev: &[serde_json::Value]) -> Vec<String> {
        ev.iter().filter_map(|e| e.get("k").and_then(|k| k.as_str()).map(str::to_string)).collect()
    }

    fn sess(m: SessMsg) -> Message {
        Message::Sess(m)
    }

    /// Lets the silent clock play a little and the app tick.
    fn run_for(a: &mut Tangents, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(15));
            let _ = a.update(Message::Tick(Instant::now()));
        }
    }

    #[test]
    fn stopped_it_waits_for_the_first_move_and_starts_playback_with_it() {
        let (mut a, _d) = stored_app();
        assert!(!a.player.is_playing());
        let _ = a.update(sess(SessMsg::Toggle));
        let live = a.sess.live.as_ref().unwrap();
        assert_eq!(live.wait, Wait::FirstMove);
        assert!(!live.recording());
        assert_eq!(a.session_readout().unwrap().bottom, "first move");
        run_for(&mut a, 60);
        assert!(!a.sess.live.as_ref().unwrap().recording() && !a.player.is_playing(), "nothing starts by itself");
        // A drum row muted: the first move.
        let _ = a.update(Message::ToggleRowMute(0));
        assert!(a.sess.live.as_ref().unwrap().recording());
        run_for(&mut a, 150);
        assert!(a.player.is_playing(), "playback started with it");
        assert!(a.sess.live.as_ref().unwrap().cap.begun(), "the master begins with playback");
        let dir = a.sess.live.as_ref().unwrap().dir.clone();
        let _ = a.update(sess(SessMsg::Toggle));
        let ev = events(&dir);
        let k = kinds(&ev);
        assert_eq!(k[0], "start");
        assert!(k.contains(&"row".to_string()), "{k:?}");
    }

    #[test]
    fn playing_it_begins_exactly_at_the_loops_next_start() {
        let (mut a, _d) = stored_app();
        a.toggle_play();
        // Armed once the audio thread has taken the play: its own cue (playback began, which
        // begins a capture armed while stopped) would otherwise land on this capture.
        let until = Instant::now() + Duration::from_secs(5);
        while a.player.position() == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(a.player.position() > 0, "the audio thread plays");
        let _ = a.update(sess(SessMsg::Toggle));
        let live = a.sess.live.as_ref().unwrap();
        assert_eq!(live.wait, Wait::Wrap);
        assert_eq!(a.session_readout().unwrap().bottom, "next loop");
        // Moves before the wrap are not recorded, nor is any audio.
        let _ = a.update(Message::ToggleRowMute(1));
        run_for(&mut a, 40);
        assert!(!a.sess.live.as_ref().unwrap().recording() && a.sess.live.as_ref().unwrap().cap.frames() == 0);
        // The audio thread's loop starts over.
        a.sess.tap.cue(true);
        let _ = a.update(Message::Tick(Instant::now()));
        assert!(a.sess.live.as_ref().unwrap().recording());
        let dir = a.sess.live.as_ref().unwrap().dir.clone();
        a.player.stop();
        let _ = a.update(sess(SessMsg::Toggle));
        let k = kinds(&events(&dir));
        assert_eq!(k[0], "start");
        assert!(!k.contains(&"row".to_string()), "the mute before the wrap is only in the starting state: {k:?}");
        assert!(events(&dir).iter().any(|e| e.get("k").and_then(|k| k.as_str()) == Some("rows")), "the starting state");
    }

    #[test]
    fn cancel_leaves_nothing_on_disk() {
        let (mut a, _d) = stored_app();
        let _ = a.update(sess(SessMsg::Toggle));
        let _ = a.update(Message::ToggleRowMute(0));
        run_for(&mut a, 80);
        let dir = a.sess.live.as_ref().unwrap().dir.clone();
        assert!(dir.join(ss::MASTER).is_file());
        let _ = a.update(sess(SessMsg::Cancel));
        assert!(a.sess.live.is_some() && a.session_readout().unwrap().cancel_armed, "recording: asks first");
        let _ = a.update(sess(SessMsg::Cancel));
        assert!(a.sess.live.is_none() && !dir.exists());
        assert_eq!(std::fs::read_dir(sessions_dir(&a)).unwrap().count(), 0);
        // Armed only: one press, and the button again disarms too.
        let _ = a.update(sess(SessMsg::Toggle));
        let dir = a.sess.live.as_ref().unwrap().dir.clone();
        let _ = a.update(sess(SessMsg::Cancel));
        assert!(a.sess.live.is_none() && !dir.exists());
        let _ = a.update(sess(SessMsg::Toggle));
        let _ = a.update(sess(SessMsg::Toggle));
        assert!(a.sess.live.is_none() && a.sess.listed.is_empty());
        assert_eq!(std::fs::read_dir(sessions_dir(&a)).unwrap().count(), 0);
    }

    #[test]
    fn the_log_holds_moves_mutes_and_controllers_on_the_master_clock() {
        let (mut a, _d) = stored_app();
        let serials = a.studio.engine.stack_serials();
        let _ = a.update(sess(SessMsg::Toggle));
        // A controller moved: the first move.
        let cc = Control::Midi { port: None, channel: Some(0), what: MidiWhat::Cc { n: 74 } };
        a.ctl.controls.hub.set(cc.clone(), 0.7);
        let _ = a.update(Message::Tick(Instant::now()));
        assert!(a.sess.live.as_ref().unwrap().recording(), "a controller is a first move");
        run_for(&mut a, 120);
        let _ = a.update(Message::ToggleRowMute(2));
        run_for(&mut a, 60);
        a.ctl.controls.hub.set(cc, 0.2);
        run_for(&mut a, 60);
        let vol = |a: &crate::app::Tangents, i| crate::app::bind::strip_volume(a, Channel::Drums, i);
        let _ = a.update(vol(&a, KnobInput::Begin));
        for _ in 0..3 {
            let _ = a.update(vol(&a, KnobInput::Drag { dy: -8.0, fine: false }));
            run_for(&mut a, 30);
        }
        let _ = a.update(vol(&a, KnobInput::End));
        run_for(&mut a, 60);
        let dir = a.sess.live.as_ref().unwrap().dir.clone();
        let _ = a.update(sess(SessMsg::Toggle));
        let ev = events(&dir);
        let k = kinds(&ev);
        for want in ["start", "row", "ctl", "move", "end"] {
            assert!(k.iter().any(|x| x == want), "{want} in {k:?}");
        }
        let ctl: Vec<_> = ev.iter().filter(|e| e.get("k").and_then(|k| k.as_str()) == Some("ctl")).collect();
        assert_eq!(ctl.len(), 2, "{ctl:?}");
        // The touch (where the fader was) and three moves.
        assert_eq!(ev.iter().filter(|e| e.get("k").and_then(|k| k.as_str()) == Some("move")).count(), 4);
        // Times only go forward, on the master's clock, and end where the master ends.
        let f: Vec<u64> = ev.iter().filter_map(|e| e.get("f").and_then(serde_json::Value::as_u64)).collect();
        assert!(f.windows(2).all(|w| w[0] <= w[1]), "{f:?}");
        let m = ss::read(&dir).unwrap();
        assert!(m.complete && m.frames > 0);
        assert_eq!(*f.last().unwrap(), m.frames);
        assert_eq!(soundcraft_playback::session_rec::frames_in(&dir.join(ss::MASTER)), m.frames, "the master is the session's length");
        assert!((m.seconds - m.frames as f64 / f64::from(m.rate)).abs() < 1e-9);
        assert!(f[f.len() - 2] > 0, "later moves land later on the clock");
        assert_eq!((m.summary.moves, m.summary.controls, m.summary.mutes), (4, 1, 1));
        assert!(!m.edited);
        // The volume moves are the project's own undo step; recording made none.
        let after = a.studio.engine.stack_serials();
        assert_eq!(after.0.len(), serials.0.len() + 1, "one step: the fader's");
    }

    #[test]
    fn recording_makes_no_undo_steps_and_marks_structural_edits() {
        let (mut a, _d) = stored_app();
        let serials = a.studio.engine.stack_serials();
        let head = a.hist.head.clone();
        let _ = a.update(sess(SessMsg::Toggle));
        let _ = a.update(Message::TogglePlay);
        run_for(&mut a, 100);
        let _ = a.update(Message::ToggleRowMute(0));
        assert_eq!(a.studio.engine.stack_serials(), serials, "no undo steps from recording");
        assert_eq!(a.hist.head, head);
        let dir = a.sess.live.as_ref().unwrap().dir.clone();
        assert_eq!(ss::read(&dir).unwrap().start_step, head, "the step it began on");
        a.studio.action("note", |s, k| s.add_note(k, &crate::model::notes::NoteKey { pitch: 60, start: 0, length: 240 })).unwrap();
        let _ = a.update(Message::Tick(Instant::now()));
        let _ = a.update(sess(SessMsg::Toggle));
        let m = ss::read(&dir).unwrap();
        assert!(m.edited, "edited while recording");
        let k = kinds(&events(&dir));
        assert!(k.contains(&"edit".to_string()) && k.contains(&"step".to_string()), "{k:?}");
        // Undo still undoes the note, as it would have.
        let _ = a.update(Message::Undo);
        assert!(a.studio.notes().is_empty());
    }

    #[test]
    fn an_interrupted_session_is_recovered_with_what_was_written() {
        let (mut a, _d) = stored_app();
        let _ = a.update(sess(SessMsg::Toggle));
        let _ = a.update(Message::ToggleRowMute(0));
        run_for(&mut a, 1200);
        let live = a.sess.live.take().unwrap();
        let dir = live.dir.clone();
        // As if the app died: nothing ends it, session.json still says incomplete.
        drop(live);
        assert!(!ss::read(&dir).unwrap().complete);
        a.refresh_sessions();
        let m = &a.sess.listed[0];
        assert!(m.complete && m.recovered && m.frames > 0);
        assert_eq!(m.frames, soundcraft_playback::session_rec::frames_in(&dir.join(ss::MASTER)));
        assert_eq!(m.summary.mutes, 1);
    }

    #[test]
    fn sessions_are_listed_opened_renamed_and_deleted() {
        let (mut a, _d) = stored_app();
        for _ in 0..2 {
            let _ = a.update(sess(SessMsg::Toggle));
            let _ = a.update(Message::ToggleRowMute(0));
            run_for(&mut a, 60);
            let _ = a.update(sess(SessMsg::Toggle));
        }
        assert_eq!(a.sess.listed.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["session 1", "session 2"]);
        // After stop: the newest one's page.
        let page = a.sess.page.as_ref().unwrap();
        assert_eq!(page.meta.name, "session 2");
        assert!(!a.player.is_playing());
        // The tile and the toolbar's counter.
        a.gallery_refresh();
        let pid = a.projects.meta.id.clone();
        assert_eq!(a.gallery.sessions.get(&pid).map(Vec::len), Some(2));
        assert_eq!(a.toolbar_at(1440.0).sessions, 2);
        // Opened from the list: listened to, scrubbed, renamed.
        let id = a.sess.listed[0].id.clone();
        let _ = a.update(sess(SessMsg::Close));
        assert!(a.sess.page.is_none());
        let _ = a.update(sess(SessMsg::OpenIn(pid, id.clone())));
        assert_eq!(a.sess.page.as_ref().unwrap().meta.id, id);
        let _ = a.update(Message::TogglePlay);
        assert!(a.sess.page.as_ref().unwrap().listening.is_some() && !a.player.is_playing(), "play is the master's on the page");
        let _ = a.update(sess(SessMsg::Seek(0.5)));
        let _ = a.update(sess(SessMsg::SeekEnd));
        let p = a.sess.page.as_ref().unwrap();
        assert!(p.listening.is_some() && p.head() >= p.meta.frames / 2 - 1);
        let _ = a.update(sess(SessMsg::NameInput("night take".into())));
        let _ = a.update(sess(SessMsg::NameDone));
        assert_eq!(a.sess.listed[0].name, "night take");
        // Exported where asked.
        let to = a.project_dir().unwrap().join("bounce.wav");
        let _ = a.update(sess(SessMsg::ExportFormat(crate::encode::Format::Wav)));
        let _ = a.update(sess(SessMsg::ExportTo(Some(to.clone()))));
        while a.sess.export.is_some() {
            run_for(&mut a, 15);
        }
        // (Through its mastering: see `mastering_panel`'s tests.)
        assert_eq!(soundcraft_playback::session_rec::frames_in(&to), soundcraft_playback::session_rec::frames_in(&sessions_dir(&a).join(&id).join(ss::MASTER)));
        // Deleted: twice.
        let _ = a.update(sess(SessMsg::Delete));
        assert!(a.sess.page.is_some());
        let _ = a.update(sess(SessMsg::Delete));
        assert!(a.sess.page.is_none() && a.sess.listed.len() == 1 && !sessions_dir(&a).join(&id).exists());
        // Escape leaves a page.
        let other = a.sess.listed[0].id.clone();
        let _ = a.update(sess(SessMsg::Open(other)));
        let _ = a.update(Message::Escape);
        assert!(a.sess.page.is_none());
    }

    #[test]
    fn a_new_version_takes_no_sessions_and_leaving_the_project_keeps_one() {
        let (mut a, _d) = stored_app();
        let _ = a.update(sess(SessMsg::Toggle));
        let _ = a.update(Message::ToggleRowMute(0));
        run_for(&mut a, 60);
        let from = a.projects.meta.id.clone();
        // Leaving the project ends and keeps it.
        let _ = a.update(Message::NewProject);
        assert!(a.sess.live.is_none());
        let store = a.projects.store.clone().unwrap();
        let kept = ss::list(&store.dir(&from), None);
        assert!(kept.len() == 1 && kept[0].complete && !kept[0].recovered);
        let v = store.new_version(&from, "versionx", "v2").unwrap();
        assert!(!ss::dir_of(&store.dir(&v.id)).exists());
        assert!(ss::list(&store.dir(&v.id), None).is_empty());
    }
}
