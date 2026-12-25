//! The arrangement of a session: unrolling from the session's page (off the UI thread, with
//! progress, cancellable), and the arrangement view, where it is edited (see `arrange_doc` for
//! the document behind it).
//!
//! **Unrolling** runs in a child process of this same program (`tangents session unroll
//! --progress`): it opens the project headless and isolated (no devices), so nothing of the
//! running app is touched; its progress lines are read as they come, and a cancel ends it (its
//! half-made files go: see `arrangement`). Exports run the same way. Tests and screenshots (no
//! devices anyway) run the work on a thread instead.
//!
//! **The view**, daw-traditional: the tracks at left (name, colour, whether muted at the
//! playhead), a bar ruler, the clips as blocks (MIDI with its folded note lines, audio as
//! blocks), one track's automation lane open with a parameter picker (the chevron at the
//! track's name opens it, the lane's name steps to the next parameter), a playhead that does
//! not wrap, and at the right the panel: the mixer and the inspector of the track picked. The
//! ruler scrubs; the wheel scrolls. Play is A/B: the recorded master (its file, through its
//! mastering) or the arrangement as it is now, from the same place.
//!
//! **Editing.** A block is dragged by its middle, lengthened and shortened by its edges, cut
//! in two with cmd or ctrl and a click (or "split": at the playhead), removed with delete. A
//! lane's points are dragged, a press on the curve adds one, alt and a click (or a right
//! click) removes one; the pencil draws the curve freehand. Times snap to the grid shown (bars,
//! beats or finer, by the zoom); shift lets go of it. The arrow keys move the block picked by a
//! grid step (none picked: the playhead), up and down pick the track. Undo and redo are the
//! arrangement's own while the view is open.

use crate::ui::theme::Typeset as _;
use super::arrange_doc::{Edit, Live};
use super::scoped::{Scope, Scoped};
use super::session_loop::{Loop, Ruled, Ruler};
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::note_colour::ColourBy;
use crate::model::sessions::{self as ss, SessionMeta};
use crate::model::unroll::{self as un, ArrangeMeta};
use crate::ui::theme::{self, CAPTION, TEXT_SM, fade, ink};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Task, Theme, keyboard, mouse};
use soundcraft_engine::model::{AutoParam, ClipContent, Session, TrackKind};
use soundcraft_playback::session_rec::{Lap, Listening};
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const HEAD_W: f32 = 150.0;
const RULER_H: f32 = 22.0;
const ROW_H: f32 = 40.0;
const LANE_H: f32 = 76.0;
/// The chevron's place at the right of a track's head (it opens the lane).
const CHEVRON_W: f32 = 26.0;
/// How near the pointer takes a block's edge or a lane's point (pixels).
const NEAR: f32 = 6.0;

#[derive(Debug, Clone)]
pub enum ArrMsg {
    /// Unroll (again: the first press asks).
    Unroll,
    Cancel,
    /// The arrangement of the open page's session, or of session `.0`.
    Open,
    OpenOf(String),
    Close,
    Play,
    /// Listen to the master or the arrangement (from where the playhead is).
    Ab,
    Seek(f64),
    SeekEnd,
    /// A click in the ruler: the playhead put at a time (playback goes on from there).
    Place(f64),
    /// The loop area as a drag in the ruler has it (frames; none: cleared), and the drag let
    /// go (see `session_loop`).
    Loop(Option<(u64, u64)>),
    LoopEnd,
    /// Zoom by a factor (around the playhead, or around a time: the wheel's), back to all of
    /// it, scroll by seconds.
    Zoom(f32),
    ZoomAt(f32, f64),
    Fit,
    Scroll(f64),
    /// A track's lane opened or closed; its next parameter.
    Lane(u64),
    Param(u64),
    /// "create mixdown…" (false) or "export zip…" (true), and where to.
    Export(bool),
    ExportTo(Option<PathBuf>),
    /// A block picked (none: let go), a track picked (its channel inspected).
    Select(Option<u64>),
    Row(u64),
    /// An edit (see `arrange_doc::Edit`); true: it is a whole step, not part of a drag.
    Edit(Edit, bool),
    /// A drag ended: its edits are one undo step.
    EditEnd,
    /// The block picked (else the track's) cut at the playhead; the block picked removed.
    Split,
    Delete,
    /// The lanes' tool: the pencil, else the pointer.
    Pencil(bool),
    /// One of the panel's controls (the mixer's, the inspector's).
    Inner(Box<Message>),
}

/// What a background job does.
#[derive(Clone, Debug)]
enum Work {
    Unroll { project: String, id: String },
    Export { dir: PathBuf, out: PathBuf },
}

/// Unrolling or exporting, off the UI thread.
pub struct Job {
    work: Work,
    progress: Arc<Mutex<(f32, String)>>,
    done: Arc<Mutex<Option<Result<(), String>>>>,
    child: Option<Arc<Mutex<std::process::Child>>>,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    pub fn progress(&self) -> (f32, String) {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// What it is doing, as its progress line says it.
    fn verb(&self) -> &'static str {
        match &self.work {
            Work::Unroll { .. } => "unrolling",
            Work::Export { out, .. } if is_mixdown(out) => "creating mixdown",
            Work::Export { .. } => "exporting",
        }
    }
}

/// Whether an export to `out` is a mixdown (a WAV of the arrangement), not a zip.
fn is_mixdown(out: &std::path::Path) -> bool {
    out.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

/// A clip drawn: start and length (frames), MIDI notes folded (start, length as fractions of
/// the clip; pitch), or audio.
struct Block {
    id: u64,
    start: i64,
    len: i64,
    notes: Vec<(f32, f32, u8)>,
    midi: bool,
}

/// A track as the view draws it.
struct Row {
    id: u64,
    name: String,
    color: Color,
    /// An instrument with pitches (not drums): its notes can be coloured by note.
    pitched: bool,
    blocks: Vec<Block>,
    pitches: (u8, u8),
    /// Its lanes: volume, pan and mute always (written or not), then the others written.
    lanes: Vec<Lane>,
}

/// A lane as the view draws and edits it.
struct Lane {
    param: AutoParam,
    name: String,
    pts: Vec<(i64, f32)>,
    /// The range the curve is drawn in, the value where nothing is written, and whether it
    /// steps (a mute) instead of ramping.
    range: (f32, f32),
    rest: f32,
    step: bool,
}

/// The view's state.
pub struct ArrView {
    pub dir: PathBuf,
    pub session: SessionMeta,
    pub meta: ArrangeMeta,
    rows: Vec<Row>,
    bar_frames: f64,
    /// Seconds shown, and from where.
    pub span: f64,
    pub left: f64,
    pub open: Option<u64>,
    pub param: std::collections::HashMap<u64, usize>,
    pub at: u64,
    pub listening: Option<Listening>,
    /// Listening to the arrangement (else the master).
    pub arranged: bool,
    resume: bool,
    /// The arrangement as a document (none: it could only be read; its bounce plays).
    pub live: Option<Live>,
    /// What a listening of the live arrangement began at: the frame, the arrangement's
    /// frames in one of the output's, and the lap it goes round or ends after.
    pub(super) playing: Option<(u64, f64, Option<Lap>)>,
    /// The block picked, the track picked, the lanes' tool.
    pub selected: Option<u64>,
    pub row: Option<u64>,
    pub pencil: bool,
    /// Its loop: the toolbar's switch and the area dragged in the ruler (see `session_loop`).
    pub lap: Loop,
    /// The recording's length and tempo, and the arrangement's frames in one of the
    /// recording's (another than 1 once the arrangement has a tempo of its own: `session`
    /// then has the arrangement's length and tempo, see [`ArrView::retime`]).
    pub(super) recorded: (u64, f64),
    pub(super) scale: f64,
    /// The tracks' colours: their channels' in the project (a track it no longer has: the
    /// arrangement's own).
    pub(super) inks: std::collections::HashMap<u64, Color>,
}

impl ArrView {
    pub fn head(&self) -> u64 {
        self.listening.as_ref().map_or(self.at, |l| self.frame_of(l))
    }

    /// The arrangement's frame `l` is at.
    pub(super) fn frame_of(&self, l: &Listening) -> u64 {
        let at = match self.playing {
            Some((from, k, lap)) => {
                let moved = (l.position() as f64 * k).round() as u64;
                lap.map_or(from.saturating_add(moved), |lap| lap.at(from, moved))
            }
            // The recording (or a bounce): where its file is, on the arrangement's timeline.
            None => (l.position() as f64 * self.scale).round() as u64,
        };
        at.min(self.session.frames)
    }

    /// The arrangement's tempo is `bpm`: its length follows (as many bars as the recording),
    /// and with it the playhead, the loop area and what is in view.
    pub(super) fn retime(&mut self, bpm: f64) {
        let scale = if bpm > 0.0 && self.recorded.1 > 0.0 { self.recorded.1 / bpm } else { 1.0 };
        if (scale - self.scale).abs() < 1e-12 {
            return;
        }
        let k = scale / self.scale;
        self.scale = scale;
        self.session.bpm = bpm;
        self.session.frames = (self.recorded.0 as f64 * scale).round() as u64;
        self.session.seconds = self.session.frames as f64 / f64::from(self.session.rate.max(1));
        self.bar_frames = self.session.bar_frames();
        self.at = ((self.at as f64 * k).round() as u64).min(self.session.frames);
        (self.left, self.span) = (self.left * k, self.span * k);
        self.lap = self.lap.scaled(k);
    }

    /// The rows read again from the arrangement as it is now (every track shown stays shown).
    pub(super) fn read(&mut self, s: &Session) {
        self.retime(s.tempo.tempo_at_tick(0));
        let shown: Vec<u64> = self.rows.iter().map(|r| r.id).collect();
        self.rows = rows_of(s, &shown);
        self.paint();
        if self.selected.is_some_and(|c| !self.rows.iter().any(|r| r.blocks.iter().any(|b| b.id == c))) {
            self.selected = None;
        }
    }

    /// The rows in their channels' colours.
    fn paint(&mut self) {
        for r in &mut self.rows {
            if let Some(c) = self.inks.get(&r.id) {
                r.color = *c;
            }
        }
    }

    pub(super) fn has_row(&self, track: u64) -> bool {
        self.rows.iter().any(|r| r.id == track)
    }

    /// The row and the block of clip `clip`.
    fn block(&self, clip: u64) -> Option<(&Row, &Block)> {
        self.rows.iter().find_map(|r| r.blocks.iter().find(|b| b.id == clip).map(|b| (r, b)))
    }

    /// Frames in one step of the grid shown when a second is `px_per_sec` pixels wide: bars,
    /// beats or finer, the finest still far enough apart to aim at.
    fn grid(&self, px_per_sec: f64) -> i64 {
        let beat = self.bar_frames / f64::from(self.session.beats_per_bar.max(1));
        let px = |frames: f64| frames / f64::from(self.session.rate.max(1)) * px_per_sec;
        let unit = [beat / 4.0, beat / 2.0, beat, self.bar_frames].into_iter().find(|u| px(*u) >= 10.0).unwrap_or(self.bar_frames);
        (unit.round() as i64).max(1)
    }

    fn total(&self) -> f64 {
        self.session.seconds.max(0.001)
    }

    fn muted_at(&self, r: &Row, frame: u64) -> bool {
        r.lanes.iter().find(|l| l.param == AutoParam::Mute).is_some_and(|l| {
            let i = l.pts.partition_point(|p| p.0 <= i64::try_from(frame).unwrap_or(i64::MAX));
            i.checked_sub(1).and_then(|j| l.pts.get(j)).is_some_and(|p| p.1 >= 0.5)
        })
    }
}

/// The rows of `s`: every track with clips or lanes, and those of `shown` (an edit that empties
/// a track leaves its row).
fn rows_of(s: &Session, shown: &[u64]) -> Vec<Row> {
    // A multitrack group is one row, its clips its first channel's (they all play alike); its
    // channels have none of their own (see `crate::multitrack`).
    let clips_of = |t: &soundcraft_engine::model::Track| -> Vec<soundcraft_engine::model::Clip> {
        if crate::multitrack::is_group(t) {
            crate::multitrack::members_in(s, t.id).first().and_then(|m| s.track(*m)).map(|m| m.clips().to_vec()).unwrap_or_default()
        } else {
            t.clips().to_vec()
        }
    };
    s.tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Master && !crate::multitrack::is_member(t))
        .filter(|t| !clips_of(t).is_empty() || !t.automation.is_empty() || shown.contains(&t.id.0))
        .map(|t| {
            let mut lo = 127u8;
            let mut hi = 0u8;
            let blocks: Vec<Block> = clips_of(t)
                .iter()
                .map(|c| {
                    let (notes, midi) = match &c.content {
                        ClipContent::Midi { sequence } => {
                            let ticks = s.tempo.samples_to_ticks_f(c.end(), s.sample_rate) - s.tempo.samples_to_ticks_f(c.start, s.sample_rate);
                            let n = sequence
                                .notes
                                .iter()
                                .map(|n| {
                                    lo = lo.min(n.pitch);
                                    hi = hi.max(n.pitch);
                                    ((n.start as f64 / ticks.max(1.0)) as f32, (n.length as f64 / ticks.max(1.0)) as f32, n.pitch)
                                })
                                .collect();
                            (n, true)
                        }
                        _ => (Vec::new(), false),
                    };
                    Block { id: c.id.0, start: c.start, len: c.length, notes, midi }
                })
                .collect();
            let lane = |param: &AutoParam| {
                let pts: Vec<(i64, f32)> = t.lane(param).map(|l| l.points.iter().map(|p| (p.at, p.value)).collect()).unwrap_or_default();
                Lane {
                    name: lane_name(param),
                    range: ArrView::range_of(t, param, &pts),
                    rest: ArrView::rest_of(t, param),
                    step: matches!(param, AutoParam::Mute | AutoParam::SendMute(_)),
                    param: param.clone(),
                    pts,
                }
            };
            let always = [AutoParam::Volume, AutoParam::Pan(0), AutoParam::Mute];
            let written = t.automation.iter().filter(|l| !l.points.is_empty() && !always.contains(&l.param)).map(|l| &l.param);
            let lanes: Vec<Lane> = always.iter().chain(written).map(lane).collect();
            Row {
                id: t.id.0,
                name: t.name.clone(),
                color: theme::track_ink(Color::from_rgb8(t.color[0], t.color[1], t.color[2])),
                pitched: t.name != crate::studio::DRUM_TRACK && t.comments != crate::drum_tracks::MAIN_MARK && !crate::drum_tracks::is_extra(t),
                blocks,
                pitches: (lo.min(hi), hi),
                lanes,
            }
        })
        .collect()
}

/// A lane's name, as the app names parameters.
fn lane_name(p: &AutoParam) -> String {
    if let Some(id) = soundcraft_mix::instrument_lane_param(p) {
        return id.replace('_', " ");
    }
    match p {
        AutoParam::Plugin { slot, param } if *slot == soundcraft_mix::VARIANCE_LANE_SLOT => format!("variance {param}"),
        AutoParam::Plugin { slot: soundcraft_mix::GAIN_LANE_SLOT, .. } => "gain".into(),
        AutoParam::Plugin { slot, param } => format!("insert {} {}", slot + 1, param.replace(['_', '.'], " ")),
        AutoParam::SendLevel(i) => format!("send {}", i + 1),
        other => other.label(),
    }
}

impl Tangents {
    /// Starts `work` off the UI thread (a child process of this program, or a thread when there
    /// are no devices to keep away from).
    fn start_job(&mut self, work: Work) {
        let Some(store) = self.projects.store.clone() else { return };
        let progress = Arc::new(Mutex::new((0.0f32, "starting".to_string())));
        let done = Arc::new(Mutex::new(None));
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut child = None;
        if crate::isolation::offline() {
            let (p, d, c, w) = (Arc::clone(&progress), Arc::clone(&done), Arc::clone(&cancelled), work.clone());
            let _ = std::thread::Builder::new().name("arrangement".into()).spawn(move || {
                let mut tell = |f: f32, what: &str| {
                    if let Ok(mut x) = p.lock() {
                        *x = (f, what.to_string());
                    }
                    !c.load(Ordering::Relaxed)
                };
                let r = match &w {
                    Work::Unroll { project, id } => super::arrangement::make(&store, project, id, &mut tell).map(drop),
                    Work::Export { dir, out } => super::arrangement::export(dir, out, &mut tell).map(drop),
                };
                if let Ok(mut x) = d.lock() {
                    *x = Some(r);
                }
            });
        } else {
            match spawn_cli(&store, &work, &progress, &done) {
                Ok(c) => child = Some(c),
                Err(e) => {
                    self.report(Err(e));
                    return;
                }
            }
        }
        self.sess.job = Some(Job { work, progress, done, child, cancelled });
    }

    fn cancel_job(&mut self) {
        let Some(job) = self.sess.job.take() else { return };
        job.cancelled.store(true, Ordering::Relaxed);
        if let Some(c) = &job.child
            && let Ok(mut c) = c.lock()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Work::Unroll { project, id } = &job.work
            && let Some(store) = &self.projects.store
        {
            let _ = std::fs::remove_dir_all(super::arrangement::session_dir(store, project, id).join("arrangement.part"));
        }
        self.status = Some(("cancelled".into(), Instant::now()));
    }

    /// Upkeep: a job that ended is taken in.
    pub(super) fn job_tick(&mut self) {
        let finished = self.sess.job.as_ref().and_then(|j| j.done.lock().ok().and_then(|mut d| d.take()));
        let Some(r) = finished else { return };
        let Some(job) = self.sess.job.take() else { return };
        match (r, &job.work) {
            (Ok(()), Work::Unroll { .. }) => {
                self.refresh_page_arrangement();
                self.status = Some(("unrolled into an arrangement".into(), Instant::now()));
            }
            (Ok(()), Work::Export { out, .. }) => {
                let name = out.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let words = if is_mixdown(out) { format!("mixdown created: {name}") } else { format!("exported {name}") };
                if is_mixdown(out) {
                    let out = out.clone();
                    self.record_mixdown(&out, None, None);
                }
                self.status = Some((words, Instant::now()));
            }
            (Err(e), _) if job.cancelled.load(Ordering::Relaxed) => drop(e),
            (Err(e), _) => self.report(Err(e)),
        }
    }

    fn refresh_page_arrangement(&mut self) {
        if let Some(p) = &mut self.sess.page {
            p.arrangement = ArrangeMeta::read(&p.dir).ok();
            p.unroll_armed = false;
        }
        // (Unrolled again under an open view: the view shows the new one, the old one's edits go.)
        if let Some(dir) = self.sess.arr.as_ref().map(|v| v.dir.clone())
            && ArrangeMeta::read(&dir).is_ok()
        {
            if let Some(l) = self.sess.arr.as_mut().and_then(|v| v.live.as_mut()) {
                l.forget();
            }
            self.arr_close();
            self.open_arrangement(&dir);
        }
    }

    /// The arrangement view of the session in `dir`.
    fn open_arrangement(&mut self, dir: &std::path::Path) {
        let (s, meta) = match super::arrangement::load(dir) {
            Ok(x) => x,
            Err(e) => {
                self.report(Err(e));
                return;
            }
        };
        let session = match ss::read(dir) {
            Ok(m) => m,
            Err(e) => {
                self.report(Err(e));
                return;
            }
        };
        self.arr_close();
        self.player.stop();
        if let Some(p) = &mut self.sess.page {
            p.listening = None;
        }
        let bar_frames = session.bar_frames();
        let span = session.seconds.max(0.001);
        let rows = rows_of(&s, &[]);
        let row = rows.first().map(|r| r.id);
        // Each track in its channel's colour in the project (one the project still has).
        let colours: Vec<(u64, Color)> = {
            let project = self.studio.engine.session_arc();
            s.tracks.iter().filter(|t| project.track(t.id).is_some()).map(|t| (t.id.0, self.track_color(t.id))).collect()
        };
        let inks = colours.iter().map(|(t, c)| (*t, theme::track_ink(*c))).collect();
        let bpm = s.tempo.tempo_at_tick(0);
        let recorded = (session.frames, session.bpm);
        let live = Some(self.arr_doc_open(s, &meta, &colours));
        self.sess.arr = Some(ArrView {
            dir: dir.to_path_buf(),
            rows,
            session,
            meta,
            bar_frames,
            span,
            left: 0.0,
            open: None,
            param: std::collections::HashMap::new(),
            at: 0,
            listening: None,
            arranged: true,
            resume: false,
            live,
            playing: None,
            selected: None,
            row: None,
            pencil: false,
            lap: Loop::default(),
            recorded,
            scale: 1.0,
            inks,
        });
        if let Some(v) = &mut self.sess.arr {
            // (One kept with a tempo of its own.)
            v.retime(bpm);
            v.paint();
        }
        self.tempo_text = super::fmt_bpm(bpm);
        if let Some(t) = row {
            self.arr_row(t);
        }
    }

    /// Track `t`'s row picked: its channel is the one the panel inspects.
    fn arr_row(&mut self, t: u64) {
        let ch = {
            let _g = Scope::enter(&self.scope_on);
            if self.arr_scoped() { self.channel_of_track(soundcraft_engine::model::TrackId(t)) } else { None }
        };
        if let Some(ch) = ch {
            let _g = Scope::enter(&self.scope_on);
            self.arr_set_tab(ch);
        }
        if let Some(v) = &mut self.sess.arr {
            v.row = Some(t);
        }
    }

    pub(super) fn arr_msg(&mut self, m: ArrMsg) -> Task<Message> {
        match m {
            ArrMsg::Unroll => self.unroll_pressed(),
            ArrMsg::Cancel => self.cancel_job(),
            ArrMsg::Open => {
                if let Some(dir) = self.sess.page.as_ref().map(|p| p.dir.clone()) {
                    self.open_arrangement(&dir);
                }
            }
            ArrMsg::OpenOf(id) => {
                self.open_session_page(&id);
                if let Some(dir) = self.sess.page.as_ref().map(|p| p.dir.clone()) {
                    self.open_arrangement(&dir);
                }
            }
            ArrMsg::Close => self.arr_close(),
            ArrMsg::Play => self.arr_listen(),
            ArrMsg::Ab => {
                let playing = self.arr_stop();
                if let Some(v) = &mut self.sess.arr {
                    v.arranged = !v.arranged;
                }
                if playing {
                    self.arr_listen();
                }
            }
            ArrMsg::Seek(secs) => {
                let playing = self.arr_stop();
                if let Some(v) = &mut self.sess.arr {
                    v.resume |= playing;
                    v.at = ((secs.clamp(0.0, v.total()) * f64::from(v.session.rate)) as u64).min(v.session.frames);
                }
            }
            ArrMsg::SeekEnd => {
                if self.sess.arr.as_mut().is_some_and(|v| std::mem::take(&mut v.resume)) {
                    self.arr_listen();
                }
            }
            ArrMsg::Place(secs) => {
                let _ = self.arr_msg(ArrMsg::Seek(secs));
                return self.arr_msg(ArrMsg::SeekEnd);
            }
            ArrMsg::Loop(area) => {
                if let Some(v) = &mut self.sess.arr {
                    v.lap.set(area);
                }
                // (A cleared area has no drag to end.)
                if area.is_none() {
                    self.arr_replay();
                }
            }
            // The area let go: what plays goes on round it (or to its end).
            ArrMsg::LoopEnd => self.arr_replay(),
            ArrMsg::Zoom(k) => self.arr_zoom(k, None),
            ArrMsg::ZoomAt(k, secs) => self.arr_zoom(k, Some(secs)),
            ArrMsg::Fit => {
                if let Some(v) = &mut self.sess.arr {
                    v.span = v.total();
                    v.left = 0.0;
                }
            }
            ArrMsg::Scroll(d) => {
                if let Some(v) = &mut self.sess.arr {
                    v.left = (v.left + d).clamp(0.0, (v.total() - v.span).max(0.0));
                }
            }
            ArrMsg::Lane(t) => {
                if let Some(v) = &mut self.sess.arr {
                    v.open = if v.open == Some(t) { None } else { Some(t) };
                }
            }
            ArrMsg::Param(t) => {
                if let Some(v) = &mut self.sess.arr {
                    let n = v.rows.iter().find(|r| r.id == t).map_or(1, |r| r.lanes.len().max(1));
                    let e = v.param.entry(t).or_default();
                    *e = (*e + 1) % n;
                }
            }
            ArrMsg::Export(zip) => return self.export_dialog(zip),
            ArrMsg::ExportTo(Some(out)) => {
                // (The export reads the arrangement's file: as it is now.)
                self.arr_save_now();
                if let Some(dir) = self.sess.arr.as_ref().map(|v| v.dir.clone()).or_else(|| self.sess.page.as_ref().map(|p| p.dir.clone())) {
                    self.remember_dir(&out);
                    self.start_job(Work::Export { dir, out });
                }
            }
            ArrMsg::ExportTo(None) => {}
            ArrMsg::Select(clip) => {
                let row = clip.and_then(|c| self.sess.arr.as_ref()?.block(c).map(|(r, _)| r.id));
                if let Some(v) = &mut self.sess.arr {
                    v.selected = clip;
                }
                if let Some(t) = row {
                    self.arr_row(t);
                }
            }
            ArrMsg::Row(t) => {
                if let Some(v) = &mut self.sess.arr {
                    v.selected = None;
                }
                self.arr_row(t);
            }
            ArrMsg::Edit(e, whole) => self.arr_edit(&e, whole),
            ArrMsg::EditEnd => self.arr_edit_end(),
            ArrMsg::Split => {
                let cut = self.sess.arr.as_ref().and_then(|v| {
                    let at = i64::try_from(v.head()).ok()?;
                    let row = v.selected.and_then(|c| v.block(c)).map(|(r, _)| r.id).or(v.row)?;
                    let inside = v.rows.iter().find(|r| r.id == row)?.blocks.iter().any(|b| b.start < at && at < b.start + b.len);
                    inside.then_some(Edit::Split { track: row, at })
                });
                match cut {
                    Some(e) => self.arr_edit(&e, true),
                    None => self.status = Some(("nothing to split at the playhead: put it inside a block of the track picked".into(), Instant::now())),
                }
            }
            ArrMsg::Delete => {
                if let Some(clip) = self.sess.arr.as_mut().and_then(|v| v.selected.take()) {
                    self.arr_edit(&Edit::Delete { clip }, true);
                }
            }
            ArrMsg::Pencil(on) => {
                if let Some(v) = &mut self.sess.arr {
                    v.pencil = on;
                }
            }
            ArrMsg::Inner(m) => return self.arr_inner(*m),
        }
        Task::none()
    }

    /// The arrow keys in the view: the block picked moved by `steps` of the grid (none picked:
    /// the playhead), the track picked `rows` further down.
    pub(super) fn arr_nudge(&mut self, steps: i64, rows: i64) {
        let Some(v) = &self.sess.arr else { return };
        if rows != 0 && !v.rows.is_empty() {
            let i = v.row.and_then(|t| v.rows.iter().position(|r| r.id == t)).map_or(0, |i| (i64::try_from(i).unwrap_or(0) + rows).clamp(0, v.rows.len() as i64 - 1));
            if let Some(t) = v.rows.get(usize::try_from(i).unwrap_or(0)).map(|r| r.id) {
                let _ = self.arr_msg(ArrMsg::Row(t));
            }
            return;
        }
        if steps == 0 {
            return;
        }
        // (The grid as an open window shows it: about 1100 pixels of timeline.)
        let unit = v.grid(1100.0 / v.span.max(0.001));
        match v.selected.and_then(|c| v.block(c)).map(|(_, b)| (b.id, b.start)) {
            Some((clip, start)) => self.arr_edit(&Edit::Move { clip, to: (start + steps * unit).max(0) }, true),
            None => {
                let at = (i64::try_from(v.head()).unwrap_or(0) + steps * unit).max(0);
                let secs = at as f64 / f64::from(v.session.rate.max(1));
                let _ = self.arr_msg(ArrMsg::Seek(secs));
                let _ = self.arr_msg(ArrMsg::SeekEnd);
            }
        }
    }

    fn unroll_pressed(&mut self) {
        // (Never under an open view: its edits would be written over the new arrangement.)
        if self.sess.arr.is_some() {
            return;
        }
        let Some(p) = &mut self.sess.page else { return };
        if self.sess.job.is_some() {
            return;
        }
        if p.arrangement.is_some() && !p.unroll_armed {
            p.unroll_armed = true;
            return;
        }
        p.unroll_armed = false;
        let work = Work::Unroll { project: self.projects.meta.id.clone(), id: p.meta.id.clone() };
        self.start_job(work);
    }

    /// Playback goes on from where it is, as the loop is now.
    fn arr_replay(&mut self) {
        if self.arr_stop() {
            self.arr_listen();
        }
    }

    /// The toolbar's loop switch, the view's while it shows.
    pub(super) fn arr_loop_toggle(&mut self) {
        let playing = self.arr_stop();
        if let Some(v) = &mut self.sess.arr {
            v.lap.on = !v.lap.on;
        }
        if playing {
            self.arr_listen();
        }
    }

    /// The toolbar's "to the start": the loop area's, else the arrangement's.
    pub(super) fn arr_to_start(&mut self) {
        let playing = self.arr_stop();
        if let Some(v) = &mut self.sess.arr {
            v.at = v.lap.start(v.session.frames);
            // (Into view.)
            let secs = v.at as f64 / f64::from(v.session.rate.max(1));
            if secs < v.left || secs > v.left + v.span {
                v.left = secs.clamp(0.0, (v.total() - v.span).max(0.0));
            }
        }
        if playing {
            self.arr_listen();
        }
    }

    /// Zoomed by `k` around the time `about` (none: the playhead), which stays where it is.
    fn arr_zoom(&mut self, k: f32, about: Option<f64>) {
        let Some(v) = &mut self.sess.arr else { return };
        let head = about.unwrap_or_else(|| v.head() as f64 / f64::from(v.session.rate.max(1)));
        let span = (v.span / f64::from(k)).clamp((v.total() / 256.0).max(0.05).min(v.total()), v.total());
        let rel = ((head - v.left) / v.span).clamp(0.0, 1.0);
        v.left = (head - rel * span).clamp(0.0, (v.total() - span).max(0.0));
        v.span = span;
    }

    /// Listening stopped where it is (true: it was on).
    pub(super) fn arr_stop(&mut self) -> bool {
        let Some(v) = &mut self.sess.arr else { return false };
        let Some(l) = v.listening.take() else { return false };
        v.at = v.frame_of(&l);
        drop(l);
        if v.playing.take().is_some()
            && let Some(p) = Scoped::alt(&self.player)
        {
            p.stop();
        }
        true
    }

    fn arr_listen(&mut self) {
        if self.arr_stop() {
            return;
        }
        let listen = Arc::clone(&self.sess.listen);
        Scoped::main(&self.player).stop();
        let Some(v) = &mut self.sess.arr else { return };
        // Round its loop area, or to that area's end (see `session_loop`).
        let frames = v.session.frames;
        v.at = v.lap.begin(v.at, frames);
        let lap = v.lap.lap(frames);
        // A file's frames: the recording's, whatever the arrangement's tempo.
        let scale = v.scale.max(1e-9);
        let of_file = |x: u64| (x as f64 / scale).round() as u64;
        let file_lap = lap.map(|l| Lap { from: of_file(l.from), to: of_file(l.to), round: l.round });
        let started = match (&v.live, v.arranged, &v.session.mastering) {
            // The arrangement as it is now, rendered as it plays.
            (Some(live), true, _) => {
                let k = f64::from(v.session.rate.max(1)) / f64::from(live.out_rate);
                let frame = |x: u64| i64::try_from(x).unwrap_or(i64::MAX);
                let (end, round, total) = match lap {
                    Some(l) if l.round => (None, Some(soundcraft_time::Range::new(frame(l.from), frame(l.to))), u64::MAX),
                    Some(l) => (Some(frame(l.to)), None, ((l.to - v.at) as f64 / k).ceil() as u64),
                    None => (None, None, ((frames - v.at) as f64 / k).ceil() as u64),
                };
                if let Some(p) = Scoped::alt(&self.player) {
                    p.play(frame(v.at), end, round);
                }
                v.playing = Some((v.at, k, lap));
                Listening::start_driven(&listen, Arc::clone(&live.driver), total, live.out_rate)
            }
            (None, true, _) => Listening::start_lap(&listen, &v.dir.join(un::BOUNCE_FILE), of_file(v.at), file_lap),
            // The recording as its page plays it: through its mastering.
            (_, false, Some(m)) => {
                let chain = soundcraft_mix::mastering::Chain::new(v.session.rate, v.recorded.1, &m.chain);
                Listening::start_through_lap(&listen, &v.dir.join(ss::MASTER), of_file(v.at), &m.through(Arc::new(Mutex::new(chain))), file_lap)
            }
            (_, false, None) => Listening::start_lap(&listen, &v.dir.join(ss::MASTER), of_file(v.at), file_lap),
        };
        match started {
            Ok(l) => v.listening = Some(l),
            Err(e) => {
                v.playing = None;
                self.report(Err(e));
            }
        }
    }

    /// Upkeep: listening stops at the end; the arrangement's document.
    pub(super) fn arr_tick(&mut self) {
        self.job_tick();
        self.arr_doc_tick(Instant::now());
        if self.sess.arr.as_ref().is_some_and(|v| v.listening.as_ref().is_some_and(Listening::finished)) {
            self.arr_stop();
            if let Some(v) = &mut self.sess.arr {
                v.at = v.lap.start(v.session.frames);
            }
        }
    }

    fn export_dialog(&mut self, zip: bool) -> Task<Message> {
        let name = self.sess.page.as_ref().map(|p| p.meta.name.clone()).unwrap_or_default();
        let base = format!("{} {}", self.projects.meta.name.trim(), name.trim()).replace(['/', '\\', ':'], " ");
        if !self.dialogs {
            return Task::none();
        }
        let (title, file, ext) =
            if zip { ("export zip", format!("{base}.zip"), "zip") } else { ("create mixdown", format!("{base} arrangement.wav"), "wav") };
        let mut dialog = rfd::AsyncFileDialog::new().set_title(title).set_file_name(file).add_filter(ext, &[ext]);
        if let Some(dir) = self.prefs_dir() {
            dialog = dialog.set_directory(dir);
        }
        Task::perform(dialog.save_file(), |f| Message::Sess(SessMsg::Arr(ArrMsg::ExportTo(f.map(|f| f.path().to_path_buf())))))
    }

    // ---- the page's part --------------------------------------------------------------------

    /// The page's arrangement block: unroll (or again, asking first), open, the progress with a
    /// cancel, the comparison, what is not carried over and the caveats.
    pub(super) fn page_arrangement<'a>(&'a self, p: &'a super::session_page::Page) -> Element<'a, Message> {
        let a = |m: ArrMsg| Some(Message::Sess(SessMsg::Arr(m)));
        let mut col = Column::new().spacing(10);
        if let Some(job) = &self.sess.job {
            let (f, what) = job.progress();
            let verb = job.verb();
            col = col.push(
                row![
                    text(format!("{verb}… {:.0}% · {what}", f * 100.0)).type_size(super::session_page::SMALL).color(theme::text_dim()),
                    crate::ui::controls::action_lg("cancel", a(ArrMsg::Cancel), false),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            );
            return col.into();
        }
        let mut actions = row![].spacing(14).align_y(Alignment::Center);
        if p.arrangement.is_some() {
            actions = actions.push(crate::ui::controls::action_lg("open arrangement", a(ArrMsg::Open), false));
            let edited = p.arrangement.as_ref().is_some_and(|m| m.edited.is_some());
            let again = match (p.unroll_armed, edited) {
                (true, true) => "unroll again: replaces it and your edits — sure?",
                (true, false) => "unroll again: replaces it — sure?",
                _ => "unroll again",
            };
            actions = actions.push(crate::ui::controls::action_lg(again, a(ArrMsg::Unroll), false));
            actions = actions.push(crate::ui::controls::action_lg("export zip…", a(ArrMsg::Export(true)), false));
        } else {
            actions = actions.push(crate::ui::controls::action_lg("unroll into an arrangement", a(ArrMsg::Unroll), false));
            if p.meta.edited {
                actions = actions
                    .push(text("it was edited while recording: the arrangement follows the project as it began").type_size(super::session_page::SMALL).color(theme::error()));
            }
        }
        col = col.push(actions);
        if let Some(m) = &p.arrangement {
            col = col.push(notes_of(m, super::session_page::SMALL));
        }
        col.into()
    }

    // ---- the view ---------------------------------------------------------------------------

    pub(super) fn arrange_view<'a>(&'a self, v: &'a ArrView) -> Element<'a, Message> {
        let a = |m: ArrMsg| Message::Sess(SessMsg::Arr(m));
        let back = crate::ui::controls::action(format!("back to {}", crate::ui::tile::short(&v.session.name, 30)), Some(a(ArrMsg::Close)));
        // (The toolbar's play button plays it: what the switch here says, the recording or
        // the arrangement.)
        let ab = |on: bool, label: &'static str| {
            button(text(label).type_size(CAPTION)).padding([2, 8]).style(move |t, st| crate::ui::controls::action_style(on)(t, st)).on_press(a(ArrMsg::Ab))
        };
        let head = v.head();
        let rate = f64::from(v.session.rate.max(1));
        let time = text(format!("{} / {}  ·  bar {}", ss::clock(head as f64 / rate), ss::clock(v.session.seconds), ss::bar_beat(head, &v.session)))
            .type_size(TEXT_SM)
            .color(theme::text_dim());
        let zoom = row![
            crate::ui::controls::action("−", Some(a(ArrMsg::Zoom(0.5)))),
            crate::ui::controls::action("+", Some(a(ArrMsg::Zoom(2.0)))),
            crate::ui::controls::action("all", Some(a(ArrMsg::Fit))),
        ]
        .spacing(4);
        // The edits (a live arrangement's only).
        let live = v.live.is_some();
        let at = i64::try_from(head).unwrap_or(0);
        let cut_row = v.selected.and_then(|c| v.block(c)).map(|(r, _)| r.id).or(v.row);
        let can_split = live && cut_row.and_then(|t| v.rows.iter().find(|r| r.id == t)).is_some_and(|r| r.blocks.iter().any(|b| b.start < at && at < b.start + b.len));
        let tools = crate::ui::controls::group(vec![
            ("pointer".to_string(), !v.pencil, live.then(|| a(ArrMsg::Pencil(false)))),
            ("pencil".to_string(), v.pencil, live.then(|| a(ArrMsg::Pencil(true)))),
        ]);
        let edits = row![
            tools,
            crate::ui::controls::action("split", can_split.then(|| a(ArrMsg::Split))),
            crate::ui::controls::action("delete", (live && v.selected.is_some()).then(|| a(ArrMsg::Delete))),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        // Two lines: where it is and what plays, then the tools.
        let top = row![
            back,
            text(format!("{} · arrangement", crate::ui::tile::short(&v.session.name, 24))).type_size(TEXT_SM).color(theme::text()),
            space().width(Length::Fill),
            ab(!v.arranged, "master"),
            ab(v.arranged, "arrangement"),
            time,
            space().width(Length::Fill),
            crate::ui::controls::action("create mixdown…", Some(a(ArrMsg::Export(false)))),
            crate::ui::controls::action("export zip…", Some(a(ArrMsg::Export(true)))),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let by = self.look.prefs.note_colours.by;
        let colours = crate::ui::controls::group(
            [ColourBy::Track, ColourBy::Note]
                .into_iter()
                .map(|b| (b.label().to_string(), by == b, Some(Message::Look(super::look_feel::LookMsg::By(b)))))
                .collect(),
        );
        let tools = row![edits, space().width(Length::Fill), zoom, colours].spacing(10).align_y(Alignment::Center);
        let top = column![top, tools].spacing(8);
        let body = canvas::Canvas::new(Lanes { v, head, by_note: by == ColourBy::Note }).width(Length::Fill).height(Length::Fill);
        let body = container(body).style(|_: &Theme| container::Style {
            background: Some(iced::Background::Color(theme::grid_field())),
            border: iced::Border { color: ink(14), width: 1.0, radius: 6.0.into() },
            ..container::Style::default()
        });
        let mut foot = Column::new().spacing(3);
        if let Some(job) = &self.sess.job {
            let (f, what) = job.progress();
            foot = foot.push(
                row![
                    text(format!("{}… {:.0}% · {what}", job.verb(), f * 100.0)).type_size(CAPTION).color(theme::text_dim()),
                    crate::ui::controls::action("cancel", Some(a(ArrMsg::Cancel)))
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        foot = foot.push(notes_of(&v.meta, CAPTION));
        let left = container(column![top, body, foot].spacing(10))
            .padding(Padding { top: 14.0, bottom: theme::OUTER + 48.0, left: theme::OUTER + 6.0, right: theme::OUTER + 6.0 })
            .width(Length::Fill)
            .height(Length::Fill);
        if !live {
            return left.into();
        }
        // The panel: the arrangement's mixer and the inspector of the track picked, the
        // project's own code on the arrangement's document (see `arrange_doc`).
        let pane = {
            let _g = Scope::enter(&self.scope_on);
            self.pane_with_edge().map(|m| Message::Sess(SessMsg::Arr(ArrMsg::Inner(Box::new(m)))))
        };
        row![left, container(pane).padding(Padding { bottom: theme::OUTER, ..Padding::ZERO }).height(Length::Fill)].height(Length::Fill).into()
    }
}

impl Tangents {
    /// Screenshots: a session of 12 passes on the open project (the drums muted for two passes,
    /// the first instrument's fader pulled down and back), unrolled, its master the arrangement
    /// itself (so it matches); then its page.
    pub(super) fn look_session_unrolled(&mut self) -> bool {
        self.projects.placeholder = false;
        let _ = self.projects.save(&mut self.studio);
        self.history_sync();
        if let Some(h) = &self.projects.history {
            h.flush();
        }
        let (Some(project), Some(store)) = (self.project_dir(), self.projects.store.clone()) else { return false };
        let (start, end) = self.studio.loop_range();
        let len = end - start;
        let rate = self.studio.engine.session().sample_rate.hz();
        let frames = len * 12;
        let id = crate::model::project::new_id();
        let dir = ss::dir_of(&project).join(&id);
        let number = ss::next_number(&project);
        let mut meta = SessionMeta {
            format: ss::FORMAT,
            id: id.clone(),
            project: self.projects.meta.id.clone(),
            name: format!("session {number}"),
            number,
            created: crate::model::project::now() - 600,
            start_step: self.hist.head.clone(),
            rate,
            frames: u64::try_from(frames).unwrap_or(0),
            seconds: frames as f64 / f64::from(rate),
            bars: 0.0,
            bpm: self.studio.bpm(),
            beats_per_bar: self.studio.meter().0,
            loop_bars: self.studio.bars(),
            passes: 12,
            edited: false,
            complete: true,
            recovered: false,
            dropped: 0,
            latency_ms: None,
            mastering: None,
            summary: ss::Summary { moves: 24, controls: 1, controller_moves: 0, controllers: 0, mutes: 2, transport: 0, steps: 0 },
        };
        meta.bars = meta.bars_in(meta.frames);
        let (drums, synth) = (self.studio.base_drums.0, self.studio.synth.0);
        let mut log = vec![
            serde_json::json!({"kind": "tangents-session-log", "format": 1, "rate": rate}),
            serde_json::json!({"f": 0, "ms": 0, "k": "start", "pos": start, "playing": true}),
            serde_json::json!({"f": 0, "ms": 0, "k": "mute", "track": drums, "on": false, "init": true}),
            serde_json::json!({"f": len * 4, "k": "mute", "track": drums, "on": true}),
            serde_json::json!({"f": len * 6, "k": "mute", "track": drums, "on": false}),
        ];
        let target = crate::model::matrix::Target { track: synth, what: crate::model::matrix::What::Volume };
        for i in 0..24 {
            let x = f64::from(i) / 23.0;
            let v = 0.75 - 0.5 * (x * std::f64::consts::PI).sin();
            log.push(serde_json::json!({"f": len * 7 + (x * (len * 3) as f64) as i64, "k": "move", "target": target, "v": v}));
        }
        // Chords and parts, as a recording logs them.
        for (at, root, tones, words) in [(0, 9, [9, 0, 4], "i"), (4, 5, [5, 9, 0], "VI"), (6, 0, [0, 4, 7], "III"), (8, 7, [7, 11, 2], "VII"), (10, 9, [9, 0, 4], "i")] {
            log.push(serde_json::json!({"f": len * at, "k": "chord", "root": root, "tones": tones, "words": words}));
        }
        for (at, name) in [(0, "intro"), (4, "break"), (6, "chorus"), (10, "outro")] {
            log.push(serde_json::json!({"f": len * at, "k": "part", "name": name}));
        }
        log[1..].sort_by_key(|e| e["f"].as_i64());
        let r = (|| {
            ss::write(&dir, &meta)?;
            let text: String = log.iter().map(|v| format!("{v}\n")).collect();
            std::fs::write(dir.join(ss::LOG), text).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(ss::MASTER), wav_header(rate, 0)).map_err(|e| e.to_string())?;
            super::arrangement::make(&store, &self.projects.meta.id, &id, &mut |_, _| true)?;
            // Its master: the arrangement as bounced, so it matches; its peaks.
            let (_, sound) = un::read_wav(&dir.join(un::BOUNCE_FILE))?;
            let mut wav = wav_header(rate, sound.len() / 2);
            let mut peaks = Vec::new();
            for (i, f) in sound.chunks(2).enumerate() {
                for x in f {
                    wav.extend_from_slice(&x.to_le_bytes());
                }
                if i % 1024 == 0 {
                    let p = sound[i * 2..((i + 1024) * 2).min(sound.len())].iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    peaks.push((p.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8);
                }
            }
            std::fs::write(dir.join(ss::MASTER), wav).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(ss::PEAKS), peaks).map_err(|e| e.to_string())?;
            let mut am = ArrangeMeta::read(&dir)?;
            am.comparison = Some(super::arrangement::compare(&dir, &meta, &dir.join(un::BOUNCE_FILE))?);
            am.write(&dir)
        })();
        if let Err(e) = &r {
            crate::applog::line(&format!("look: {e}"));
        }
        self.refresh_sessions();
        self.open_session_page(&id);
        r.is_ok()
    }

    /// Screenshots: the open page's arrangement, a lane open, zoomed.
    pub(super) fn look_arrangement(&mut self, step: &str) -> bool {
        match step {
            "arrangement" => {
                let _ = self.arr_msg(ArrMsg::Open);
            }
            "arr-lane" => {
                let Some(id) =
                    self.sess.arr.as_ref().and_then(|v| v.rows.iter().find(|r| r.lanes.iter().any(|l| l.param == AutoParam::Volume && !l.pts.is_empty())).map(|r| r.id))
                else {
                    return false;
                };
                let _ = self.arr_msg(ArrMsg::Lane(id));
                let _ = self.arr_msg(ArrMsg::Row(id));
                if let Some(v) = &mut self.sess.arr {
                    v.param.insert(id, 0);
                    v.at = v.session.frames * 8 / 12;
                    v.selected = v.rows.iter().find(|r| r.id == id).and_then(|r| r.blocks.get(8)).map(|b| b.id);
                }
            }
            "arr-zoom-in" => {
                let _ = self.arr_msg(ArrMsg::Zoom(4.0));
            }
            // A loop area over bars 5 to 8.
            "arr-loop" => {
                let Some(bar) = self.sess.arr.as_ref().map(|v| v.bar_frames) else { return false };
                let _ = self.arr_msg(ArrMsg::Loop(Some(((bar * 4.0).round() as u64, (bar * 8.0).round() as u64))));
                let _ = self.arr_msg(ArrMsg::LoopEnd);
            }
            _ => return false,
        }
        self.sess.arr.is_some()
    }
}

/// A 32-bit float stereo WAV header for `frames` frames.
fn wav_header(rate: u32, frames: usize) -> Vec<u8> {
    let data = u32::try_from(frames * 8).unwrap_or(u32::MAX - 36);
    let mut b = Vec::with_capacity(44 + frames * 8);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(data + 36).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    for x in [3u16, 2] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    for x in [rate, rate * 8] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    for x in [8u16, 32] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b
}

/// The comparison, then what is not carried over and the caveats, quietly.
fn notes_of(m: &ArrangeMeta, size: f32) -> Element<'_, Message> {
    let mut col = Column::new().spacing(3);
    if let Some(c) = m.comparison_text() {
        let ok = m.edited.is_some() || m.comparison.as_ref().is_some_and(|c| c.matches);
        col = col.push(text(c).type_size(size).color(if ok { theme::text_dim() } else { theme::error() }));
    }
    if !m.not_carried.is_empty() {
        col = col.push(text(format!("not carried over: {}", m.not_carried.join(" · "))).type_size(size).color(theme::text_faint()));
    }
    for c in &m.caveats {
        col = col.push(text(c.clone()).type_size(size).color(theme::error()));
    }
    col.into()
}

/// Runs `tangents session unroll|export … --progress` as a child process; a thread reads its
/// progress lines and, when it ends, its result.
fn spawn_cli(
    store: &crate::model::project::Store,
    work: &Work,
    progress: &Arc<Mutex<(f32, String)>>,
    done: &Arc<Mutex<Option<Result<(), String>>>>,
) -> Result<Arc<Mutex<std::process::Child>>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = store.data().to_path_buf();
    let real = crate::model::project::owner_root().is_some_and(|r| crate::isolation::touches(&root, &r));
    let mut args: Vec<String> = if real { vec!["--real".into()] } else { vec!["--data-dir".into(), root.to_string_lossy().into_owned()] };
    match work {
        Work::Unroll { project, id } => args.extend(["session", "unroll", project, id, "--progress"].map(String::from)),
        Work::Export { dir, out } => {
            let project = dir
                .parent()
                .and_then(std::path::Path::parent)
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            args.extend(["session".into(), "export".into(), project, id, "--progress".into(), "--out".into(), out.to_string_lossy().into_owned()]);
        }
    }
    let mut child = std::process::Command::new(exe)
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let out = child.stdout.take();
    let err = child.stderr.take();
    let child = Arc::new(Mutex::new(child));
    let (c, p, d) = (Arc::clone(&child), Arc::clone(progress), Arc::clone(done));
    std::thread::Builder::new()
        .name("arrangement job".into())
        .spawn(move || {
            if let Some(out) = out {
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    let mut w = line.splitn(3, ' ');
                    if w.next() == Some("progress")
                        && let Some(f) = w.next().and_then(|f| f.parse::<f32>().ok())
                        && let Ok(mut x) = p.lock()
                    {
                        *x = (f, w.next().unwrap_or_default().to_string());
                    }
                }
            }
            let mut msg = String::new();
            if let Some(mut e) = err {
                let _ = std::io::Read::read_to_string(&mut e, &mut msg);
            }
            let status = loop {
                match c.lock().map(|mut c| c.try_wait()) {
                    Ok(Ok(Some(s))) => break Some(s),
                    Ok(Ok(None)) => std::thread::sleep(std::time::Duration::from_millis(20)),
                    _ => break None,
                }
            };
            let r = match status {
                Some(s) if s.success() => Ok(()),
                _ => Err(msg.trim().trim_start_matches("error: ").to_string()),
            };
            if let Ok(mut x) = d.lock() {
                *x = Some(r);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(child)
}

/// The tracks, the ruler, the clips, the open lane and the playhead.
struct Lanes<'a> {
    v: &'a ArrView,
    head: u64,
    /// The notes of pitched tracks in their note colours (the blocks keep the track's).
    by_note: bool,
}

/// What the pointer holds.
#[derive(Debug, Clone, PartialEq)]
enum Drag {
    /// A block by its middle: the frames from its start to where it was taken.
    Move { clip: u64, grab: i64 },
    /// A block by its left edge, by its right.
    Start { clip: u64 },
    End { clip: u64 },
    /// A lane's point: where it is now, and the frames it may move between (its neighbours').
    Point { track: u64, param: AutoParam, at: i64, lo: i64, hi: i64 },
    /// The pencil: the frame drawn last.
    Pencil { track: u64, param: AutoParam, last: i64 },
}

#[derive(Default)]
struct Press {
    /// The ruler held: a loop area being dragged, or a click on its way (see `session_loop`).
    ruler: Ruler,
    drag: Option<Drag>,
    mods: keyboard::Modifiers,
}

/// What is under the pointer.
enum Under<'a> {
    Ruler,
    /// A track's head: its name, or its chevron (`true`).
    Head(&'a Row, bool),
    /// The head of a track's open lane.
    LaneHead(&'a Row),
    /// A block, and whether the pointer is at its left edge (`Some(false)`), its right
    /// (`Some(true)`) or its middle.
    Block(&'a Row, &'a Block, Option<bool>),
    /// A track's row where no block is.
    Row(&'a Row),
    /// A track's open lane: its top.
    Lane(&'a Row, &'a Lane, f32),
    Nothing,
}

impl Lanes<'_> {
    fn x_of(&self, frame: f64, w: f32) -> f32 {
        let secs = frame / f64::from(self.v.session.rate.max(1));
        HEAD_W + ((secs - self.v.left) / self.v.span * f64::from(w - HEAD_W)) as f32
    }

    fn secs_at(&self, x: f32, w: f32) -> f64 {
        self.v.left + f64::from((x - HEAD_W) / (w - HEAD_W).max(1.0)) * self.v.span
    }

    /// The frame at `x`, on the grid shown unless `free`.
    fn frame_at(&self, x: f32, w: f32, free: bool) -> i64 {
        let f = (self.secs_at(x, w) * f64::from(self.v.session.rate.max(1))).round() as i64;
        if free {
            return f;
        }
        let unit = self.v.grid(f64::from((w - HEAD_W).max(1.0)) / self.v.span.max(0.001));
        (f as f64 / unit as f64).round() as i64 * unit
    }

    /// The loop area and where its ends are drawn.
    fn area_px(&self, w: f32) -> Option<((u64, u64), (f32, f32))> {
        self.v.lap.shown(self.v.session.frames).map(|(a, b)| ((a, b), (self.x_of(a as f64, w), self.x_of(b as f64, w))))
    }

    /// What a press in the ruler came to, as the view's message.
    fn ruled(&self, r: Ruled, w: f32) -> Option<ArrMsg> {
        Some(match r {
            Ruled::Area(a) => ArrMsg::Loop(a),
            Ruled::Kept => ArrMsg::LoopEnd,
            Ruled::Click(x) => ArrMsg::Place(self.secs_at(x.max(HEAD_W), w)),
        })
    }

    /// The loop area: a bar at the ruler's foot, and its stretch through the rows.
    fn area(&self, f: &mut Frame, w: f32, h: f32) {
        let Some((_, (a, b))) = self.area_px(w) else { return };
        let (x0, x1) = (a.max(HEAD_W), b.min(w));
        if x1 <= x0 {
            return;
        }
        let colour = if self.v.lap.on { theme::accent() } else { theme::text_faint() };
        f.fill_rectangle(Point::new(x0, RULER_H - 5.0), Size::new(x1 - x0, 4.0), fade(colour, 0.85));
        f.fill_rectangle(Point::new(x0, RULER_H), Size::new(x1 - x0, h - RULER_H), fade(colour, 0.06));
        for x in [a, b].into_iter().filter(|x| (HEAD_W..=w).contains(x)) {
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(fade(colour, 0.5)));
        }
    }

    /// Each row's top and height (and whether its lane is open).
    fn layout(&self) -> Vec<(f32, bool)> {
        let mut y = RULER_H;
        self.v
            .rows
            .iter()
            .map(|r| {
                let open = self.v.open == Some(r.id) && !r.lanes.is_empty();
                let top = y;
                y += ROW_H + if open { LANE_H } else { 0.0 };
                (top, open)
            })
            .collect()
    }

    /// The lane shown of `r`.
    fn lane_of<'a>(&self, r: &'a Row) -> Option<&'a Lane> {
        let i = self.v.param.get(&r.id).copied().unwrap_or(0).min(r.lanes.len().saturating_sub(1));
        r.lanes.get(i)
    }

    fn under(&self, p: Point, w: f32) -> Under<'_> {
        if p.y < RULER_H {
            return if p.x > HEAD_W { Under::Ruler } else { Under::Nothing };
        }
        for (r, (top, open)) in self.v.rows.iter().zip(self.layout()) {
            if (top..top + ROW_H).contains(&p.y) {
                if p.x < HEAD_W {
                    return Under::Head(r, p.x >= HEAD_W - CHEVRON_W);
                }
                for b in &r.blocks {
                    let (x0, x1) = (self.x_of(b.start as f64, w), self.x_of((b.start + b.len) as f64, w));
                    if (x0..x1).contains(&p.x) {
                        // A narrow block is only moved: its edges would leave no middle.
                        let edge = if x1 - x0 < NEAR * 3.0 {
                            None
                        } else if p.x - x0 < NEAR {
                            Some(false)
                        } else if x1 - p.x < NEAR {
                            Some(true)
                        } else {
                            None
                        };
                        return Under::Block(r, b, edge);
                    }
                }
                return Under::Row(r);
            }
            if open && (top + ROW_H..top + ROW_H + LANE_H).contains(&p.y) {
                if p.x < HEAD_W {
                    return Under::LaneHead(r);
                }
                return self.lane_of(r).map_or(Under::Nothing, |l| Under::Lane(r, l, top + ROW_H));
            }
        }
        Under::Nothing
    }

    /// Where value `v` of lane `l` is drawn in a lane whose top is `y0`, and the value at `y`.
    fn lane_y(l: &Lane, y0: f32, v: f32) -> f32 {
        let (lo, hi) = l.range;
        y0 + LANE_H - 8.0 - ((v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0) * (LANE_H - 16.0)
    }

    fn lane_value(l: &Lane, y0: f32, y: f32) -> f32 {
        let (lo, hi) = l.range;
        let v = lo + ((y0 + LANE_H - 8.0 - y) / (LANE_H - 16.0)).clamp(0.0, 1.0) * (hi - lo);
        if l.step { if v >= (lo + hi) / 2.0 { hi } else { lo } } else { v }
    }

    /// A press in a lane: a point taken (or removed with `gone`), a new one made, or the
    /// pencil put down.
    fn lane_press(&self, state: &mut Press, (r, l, y0): (&Row, &Lane, f32), p: Point, w: f32, gone: bool) -> Option<Message> {
        let a = |m: ArrMsg| Message::Sess(SessMsg::Arr(m));
        self.v.live.as_ref()?;
        let near = l.pts.iter().position(|(at, v)| (self.x_of(*at as f64, w) - p.x).abs() <= NEAR && (Self::lane_y(l, y0, *v) - p.y).abs() <= NEAR);
        let (track, param) = (r.id, l.param.clone());
        if gone {
            let at = near.and_then(|i| l.pts.get(i))?.0;
            return Some(a(ArrMsg::Edit(Edit::PointGone { track, param, at }, true)));
        }
        let value = Self::lane_value(l, y0, p.y);
        if self.v.pencil {
            let at = self.frame_at(p.x, w, true).max(0);
            state.drag = Some(Drag::Pencil { track, param: param.clone(), last: at });
            return Some(a(ArrMsg::Edit(Edit::Draw { track, param, from: None, at, value }, false)));
        }
        let end = i64::try_from(self.v.session.frames).unwrap_or(i64::MAX);
        match near {
            Some(i) => {
                let at = l.pts.get(i)?.0;
                let lo = i.checked_sub(1).and_then(|j| l.pts.get(j)).map_or(0, |q| q.0 + 1);
                let hi = l.pts.get(i + 1).map_or(end, |q| q.0 - 1);
                state.drag = Some(Drag::Point { track, param, at, lo, hi: hi.max(lo) });
                None
            }
            None => {
                let at = self.frame_at(p.x, w, state.mods.shift()).clamp(0, end);
                // Between the points around it (one already there is the one taken).
                let i = l.pts.partition_point(|q| q.0 < at);
                let lo = i.checked_sub(1).and_then(|j| l.pts.get(j)).map_or(0, |q| q.0 + 1);
                let hi = l.pts.get(i).filter(|q| q.0 != at).or_else(|| l.pts.get(i + 1)).map_or(end, |q| q.0 - 1);
                state.drag = Some(Drag::Point { track, param: param.clone(), at, lo, hi: hi.max(lo) });
                Some(a(ArrMsg::Edit(Edit::Point { track, param, at, value, was: None }, false)))
            }
        }
    }

    /// The pointer moved with something held: the edit it makes.
    fn dragged(&self, state: &mut Press, p: Point, w: f32) -> Option<Edit> {
        let free = state.mods.shift();
        match state.drag.as_mut()? {
            Drag::Move { clip, grab } => {
                let start = self.frame_at(p.x, w, true) - *grab;
                let unit = self.v.grid(f64::from((w - HEAD_W).max(1.0)) / self.v.span.max(0.001));
                let to = if free { start } else { (start as f64 / unit as f64).round() as i64 * unit };
                Some(Edit::Move { clip: *clip, to: to.max(0) })
            }
            Drag::Start { clip } => Some(Edit::Trim { clip: *clip, start: Some(self.frame_at(p.x, w, free).max(0)), end: None }),
            Drag::End { clip } => Some(Edit::Trim { clip: *clip, start: None, end: Some(self.frame_at(p.x, w, free)) }),
            Drag::Point { track, param, at, lo, hi } => {
                let (r, y0) = self.v.rows.iter().zip(self.layout()).find(|(r, _)| r.id == *track).map(|(r, (top, _))| (r, top + ROW_H))?;
                let l = r.lanes.iter().find(|l| l.param == *param)?;
                let to = self.frame_at(p.x, w, free).clamp(*lo, *hi);
                let was = std::mem::replace(at, to);
                Some(Edit::Point { track: *track, param: param.clone(), at: to, value: Self::lane_value(l, y0, p.y), was: Some(was) })
            }
            Drag::Pencil { track, param, last } => {
                let (r, y0) = self.v.rows.iter().zip(self.layout()).find(|(r, _)| r.id == *track).map(|(r, (top, _))| (r, top + ROW_H))?;
                let l = r.lanes.iter().find(|l| l.param == *param)?;
                let to = self.frame_at(p.x, w, true).clamp(0, i64::try_from(self.v.session.frames).unwrap_or(i64::MAX));
                // A point every two pixels at most.
                if (self.x_of(to as f64, w) - self.x_of(*last as f64, w)).abs() < 2.0 {
                    return None;
                }
                let from = std::mem::replace(last, to);
                Some(Edit::Draw { track: *track, param: param.clone(), from: Some(from), at: to, value: Self::lane_value(l, y0, p.y) })
            }
        }
    }

    fn ruler(&self, f: &mut Frame, w: f32, h: f32) {
        let bars = (self.v.session.frames as f64 / self.v.bar_frames.max(1.0)).ceil() as i64;
        let px_bar = (self.v.bar_frames / f64::from(self.v.session.rate.max(1)) / self.v.span * f64::from(w - HEAD_W)) as f32;
        let mut every = 1;
        while px_bar * (every as f32) < 34.0 {
            every *= 2;
        }
        for b in (0..=bars).step_by(every) {
            let x = self.x_of(b as f64 * self.v.bar_frames, w);
            if x < HEAD_W || x > w {
                continue;
            }
            f.stroke(
                &Path::line(Point::new(x.round() + 0.5, RULER_H - 6.0), Point::new(x.round() + 0.5, h)),
                Stroke::default().with_width(1.0).with_color(ink(12)),
            );
            crate::ui::piano_roll::label(
                f,
                &format!("{}", b + 1),
                Point::new(x + 3.0, RULER_H / 2.0),
                CAPTION,
                theme::text_faint(),
                iced::widget::text::Alignment::Left,
            );
        }
        f.stroke(&Path::line(Point::new(0.0, RULER_H), Point::new(w, RULER_H)), Stroke::default().with_width(1.0).with_color(ink(20)));
    }

    fn row(&self, f: &mut Frame, r: &Row, top: f32, open: bool, w: f32) {
        let muted = self.v.muted_at(r, self.head);
        // The track picked (its channel is in the panel): its head lifted.
        if self.v.row == Some(r.id) {
            f.fill_rectangle(Point::new(0.0, top), Size::new(HEAD_W, ROW_H), ink(7));
        }
        f.fill_rectangle(Point::new(10.0, top + 12.0), Size::new(4.0, ROW_H - 24.0), r.color);
        crate::ui::piano_roll::label(
            f,
            &crate::ui::tile::short(&r.name, 13),
            Point::new(22.0, top + ROW_H / 2.0),
            TEXT_SM,
            if muted { theme::text_faint() } else { theme::text() },
            iced::widget::text::Alignment::Left,
        );
        if muted {
            crate::ui::piano_roll::label(
                f,
                "m",
                Point::new(HEAD_W - CHEVRON_W - 8.0, top + ROW_H / 2.0),
                CAPTION,
                theme::accent(),
                iced::widget::text::Alignment::Center,
            );
        }
        // The lane's chevron: down while it is open.
        let (cx, cy) = (HEAD_W - CHEVRON_W / 2.0, top + ROW_H / 2.0);
        let chevron = Path::new(|b| {
            if open {
                b.move_to(Point::new(cx - 4.0, cy - 2.0));
                b.line_to(Point::new(cx, cy + 2.0));
                b.line_to(Point::new(cx + 4.0, cy - 2.0));
            } else {
                b.move_to(Point::new(cx - 2.0, cy - 4.0));
                b.line_to(Point::new(cx + 2.0, cy));
                b.line_to(Point::new(cx - 2.0, cy + 4.0));
            }
        });
        f.stroke(&chevron, Stroke::default().with_width(1.5).with_color(theme::text_dim()));
        let (lo, hi) = r.pitches;
        let span_p = f32::from(hi.saturating_sub(lo)).max(1.0);
        for b in &r.blocks {
            let (x0, x1) = (self.x_of(b.start as f64, w).max(HEAD_W), self.x_of((b.start + b.len) as f64, w).min(w));
            if x1 <= x0 {
                continue;
            }
            let picked = self.v.selected == Some(b.id);
            let rect = Path::rounded_rectangle(Point::new(x0 + 0.5, top + 5.0), Size::new((x1 - x0 - 1.0).max(1.0), ROW_H - 10.0), 3.0.into());
            f.fill(&rect, fade(r.color, if picked { 0.34 } else if muted { 0.08 } else { 0.16 }));
            // The block picked: its outline in the text's colour, heavier (not by colour alone).
            let outline = if picked { Stroke::default().with_width(2.0).with_color(theme::text()) } else { Stroke::default().with_width(1.0).with_color(fade(r.color, 0.55)) };
            f.stroke(&rect, outline);
            let bw = self.x_of((b.start + b.len) as f64, w) - self.x_of(b.start as f64, w);
            let bx = self.x_of(b.start as f64, w);
            if b.midi {
                let by_note = self.by_note && r.pitched;
                for (s, l, p) in &b.notes {
                    // (A block shortened keeps its notes: those past its end are not heard.)
                    if *s >= 1.0 {
                        continue;
                    }
                    let y = top + ROW_H - 9.0 - (f32::from(p.saturating_sub(lo)) / span_p) * (ROW_H - 18.0);
                    let (a, z) = ((bx + s * bw).max(x0), (bx + (s + l).min(1.0) * bw).min(x1));
                    if z > a {
                        let (c, w) = if by_note {
                            (fade(crate::ui::note_colour::of(i32::from(*p)), if muted { 0.5 } else { 1.0 }), 2.0)
                        } else {
                            (fade(theme::text(), 0.8), 1.5)
                        };
                        f.stroke(&Path::line(Point::new(a, y), Point::new(z.max(a + 1.0), y)), Stroke::default().with_width(w).with_color(c));
                    }
                }
            } else {
                f.stroke(
                    &Path::line(Point::new(x0 + 2.0, top + ROW_H / 2.0), Point::new(x1 - 2.0, top + ROW_H / 2.0)),
                    Stroke::default().with_width(1.0).with_color(fade(theme::spectrum(), 0.6)),
                );
            }
        }
        f.stroke(&Path::line(Point::new(0.0, top + ROW_H), Point::new(w, top + ROW_H)), Stroke::default().with_width(1.0).with_color(ink(8)));
    }

    fn lane(&self, f: &mut Frame, r: &Row, top: f32, w: f32) {
        let i = self.v.param.get(&r.id).copied().unwrap_or(0).min(r.lanes.len().saturating_sub(1));
        let Some(l) = r.lanes.get(i) else { return };
        let y0 = top + ROW_H;
        f.fill_rectangle(Point::new(0.0, y0), Size::new(w, LANE_H), ink(4));
        crate::ui::piano_roll::label(
            f,
            &format!("{}  ›", l.name),
            Point::new(22.0, y0 + 14.0),
            CAPTION,
            theme::text_dim(),
            iced::widget::text::Alignment::Left,
        );
        crate::ui::piano_roll::label(
            f,
            &format!("{} of {}", i + 1, r.lanes.len()),
            Point::new(22.0, y0 + 30.0),
            CAPTION,
            theme::text_faint(),
            iced::widget::text::Alignment::Left,
        );
        let end = self.x_of(self.v.session.frames as f64, w).clamp(HEAD_W, w);
        // Nothing written: the parameter's own value, a fainter line.
        if l.pts.is_empty() {
            let y = Self::lane_y(l, y0, l.rest);
            f.stroke(&Path::line(Point::new(HEAD_W, y), Point::new(end, y)), Stroke::default().with_width(1.0).with_color(fade(r.color, 0.45)));
            crate::ui::piano_roll::label(f, "not written", Point::new(22.0, y0 + 46.0), CAPTION, theme::text_faint(), iced::widget::text::Alignment::Left);
            return;
        }
        let curve = Path::new(|b| {
            let mut last: Option<f32> = None;
            for (at, v) in &l.pts {
                let x = self.x_of(*at as f64, w).clamp(HEAD_W, w);
                let y = Self::lane_y(l, y0, *v);
                match last {
                    None => b.move_to(Point::new(HEAD_W, y)),
                    // A mute holds until the next point.
                    Some(before) if l.step => b.line_to(Point::new(x, before)),
                    Some(_) => {}
                }
                b.line_to(Point::new(x, y));
                last = Some(y);
            }
            if let Some(y) = last {
                b.line_to(Point::new(end, y));
            }
        });
        f.stroke(&curve, Stroke::default().with_width(1.5).with_color(fade(r.color, 0.9)));
        // The points, where they are far enough apart to be taken one by one.
        let shown: Vec<(f32, f32)> =
            l.pts.iter().map(|(at, v)| (self.x_of(*at as f64, w), Self::lane_y(l, y0, *v))).filter(|(x, _)| (HEAD_W..=w).contains(x)).collect();
        if shown.len() as f32 * 7.0 <= w - HEAD_W {
            for (x, y) in shown {
                f.fill(&Path::circle(Point::new(x, y), 3.0), theme::text());
            }
        }
    }
}

impl canvas::Program<Message> for Lanes<'_> {
    type State = Press;

    fn update(&self, state: &mut Press, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        let w = bounds.width;
        let a = |m: ArrMsg| Message::Sess(SessMsg::Arr(m));
        let take = |m: ArrMsg| Some(Action::publish(a(m)).and_capture());
        let live = self.v.live.is_some();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.mods = *m;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                match self.under(p, w) {
                    Under::Ruler => match state.ruler.press(p.x, self.area_px(w)) {
                        Some(r) => self.ruled(r, w).map(|m| Action::publish(a(m)).and_capture()),
                        None => Some(Action::capture()),
                    },
                    Under::Head(r, true) => take(ArrMsg::Lane(r.id)),
                    Under::Head(r, false) | Under::Row(r) => take(ArrMsg::Row(r.id)),
                    Under::LaneHead(r) => take(ArrMsg::Param(r.id)),
                    Under::Block(r, _, _) if live && state.mods.command() => {
                        take(ArrMsg::Edit(Edit::Split { track: r.id, at: self.frame_at(p.x, w, state.mods.shift()) }, true))
                    }
                    Under::Block(_, b, edge) => {
                        if live {
                            state.drag = Some(match edge {
                                Some(false) => Drag::Start { clip: b.id },
                                Some(true) => Drag::End { clip: b.id },
                                None => Drag::Move { clip: b.id, grab: self.frame_at(p.x, w, true) - b.start },
                            });
                        }
                        take(ArrMsg::Select(Some(b.id)))
                    }
                    Under::Lane(r, l, y0) => self.lane_press(state, (r, l, y0), p, w, state.mods.alt()).map(|m| Action::publish(m).and_capture()),
                    Under::Nothing => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let p = cursor.position_in(bounds)?;
                match self.under(p, w) {
                    Under::Lane(r, l, y0) => self.lane_press(state, (r, l, y0), p, w, true).map(|m| Action::publish(m).and_capture()),
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.ruler.held() => {
                let x = cursor.position()?.x - bounds.x;
                let free = state.mods.shift() || state.mods.alt();
                let rate = f64::from(self.v.session.rate.max(1));
                let unit = self.v.grid(f64::from((w - HEAD_W).max(1.0)) / self.v.span.max(0.001));
                let frame = |x: f32| self.secs_at(x.max(HEAD_W), w) * rate;
                let snap = |f: f64| if free { f.round() as i64 } else { (f / unit as f64).round() as i64 * unit };
                let least = if free { (unit / 16).max(1) } else { unit };
                let r = state.ruler.drag(x, self.v.session.frames, least.unsigned_abs(), frame, snap)?;
                self.ruled(r, w).and_then(take)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.drag.is_some() => {
                let at = cursor.position()?;
                let p = Point::new(at.x - bounds.x, at.y - bounds.y);
                let e = self.dragged(state, p, w)?;
                take(ArrMsg::Edit(e, false))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.ruler.held() => {
                let r = state.ruler.release()?;
                self.ruled(r, w).and_then(take)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.drag.is_some() => {
                state.drag = None;
                take(ArrMsg::EditEnd)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let (dx, dy) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 40.0, y * 40.0),
                    mouse::ScrollDelta::Pixels { x, y } => (*x, *y),
                };
                // With cmd or ctrl the wheel zooms, about the pointer (as on the page's strips).
                if state.mods.command() || state.mods.control() {
                    let at = cursor.position_in(bounds)?;
                    let lines = matches!(delta, mouse::ScrollDelta::Lines { .. });
                    let line = crate::model::zoom_glide::LINE_PX;
                    let turned = if lines { -dy / 40.0 * line } else { -dy };
                    let k = (crate::model::zoom_glide::wheel_ln(turned, lines) * if lines { 5.0 } else { 2.0 }).exp();
                    return take(ArrMsg::ZoomAt(k as f32, self.secs_at(at.x.max(HEAD_W), w)));
                }
                let secs_px = self.v.span / f64::from((w - HEAD_W).max(1.0));
                take(ArrMsg::Scroll(-f64::from(if dx.abs() > dy.abs() { dx } else { dy }) * secs_px))
            }
            _ => None,
        }
    }

    fn draw(&self, _: &Press, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let (w, h) = (bounds.width, bounds.height);
        let mut f = Frame::new(renderer, Size::new(w, h));
        self.ruler(&mut f, w, h);
        for (r, (top, open)) in self.v.rows.iter().zip(self.layout()) {
            if top > h {
                break;
            }
            self.row(&mut f, r, top, open, w);
            if open {
                self.lane(&mut f, r, top, w);
            }
        }
        self.area(&mut f, w, h);
        f.stroke(&Path::line(Point::new(HEAD_W, 0.0), Point::new(HEAD_W, h)), Stroke::default().with_width(1.0).with_color(ink(16)));
        let x = self.x_of(self.head as f64, w);
        if (HEAD_W..=w).contains(&x) {
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.5).with_color(theme::accent()));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Press, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let live = self.v.live.is_some();
        match &state.drag {
            Some(Drag::Move { .. }) => return mouse::Interaction::Grabbing,
            Some(Drag::Start { .. } | Drag::End { .. }) => return mouse::Interaction::ResizingHorizontally,
            Some(Drag::Point { .. } | Drag::Pencil { .. }) => return mouse::Interaction::Crosshair,
            None => {}
        }
        let Some(p) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        let at_end = |x: f32| self.area_px(bounds.width).is_some_and(|(_, (a, b))| (a - x).abs().min((b - x).abs()) <= crate::model::region::HANDLE_HIT);
        match self.under(p, bounds.width) {
            _ if state.ruler.held() => mouse::Interaction::ResizingHorizontally,
            Under::Ruler if at_end(p.x) => mouse::Interaction::ResizingHorizontally,
            Under::Ruler | Under::Head(..) | Under::LaneHead(_) => mouse::Interaction::Pointer,
            Under::Block(_, _, Some(_)) if live => mouse::Interaction::ResizingHorizontally,
            Under::Block(..) if live => mouse::Interaction::Grab,
            Under::Lane(..) if live => mouse::Interaction::Crosshair,
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
#[path = "arrange_edit_tests.rs"]
mod edit_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrolling_from_the_page_runs_off_the_ui_thread_and_opens_the_view() {
        let (mut a, _d) = super::super::sessions::tests::stored_app();
        a.studio.action("bars", |s, k| s.set_bars(k, 1)).unwrap();
        let _ = a.update(Message::Sess(SessMsg::Toggle));
        let _ = a.update(Message::ToggleRowMute(0));
        let until = Instant::now() + std::time::Duration::from_millis(300);
        while Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(15));
            let _ = a.update(Message::Tick(Instant::now()));
        }
        let _ = a.update(Message::Sess(SessMsg::Toggle));
        assert!(a.sess.page.as_ref().is_some_and(|p| p.arrangement.is_none()));
        let _ = a.update(Message::Sess(SessMsg::Arr(ArrMsg::Unroll)));
        assert!(a.sess.job.is_some(), "working in the background");
        let until = Instant::now() + std::time::Duration::from_secs(60);
        while a.sess.job.is_some() && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _ = a.update(Message::Tick(Instant::now()));
        }
        let p = a.sess.page.as_ref().unwrap();
        assert!(p.arrangement.as_ref().is_some_and(|m| m.comparison.is_some()), "made and compared");
        // Again: the first press asks.
        let _ = a.update(Message::Sess(SessMsg::Arr(ArrMsg::Unroll)));
        assert!(a.sess.page.as_ref().unwrap().unroll_armed && a.sess.job.is_none());
        let _ = a.update(Message::Sess(SessMsg::Arr(ArrMsg::Open)));
        let v = a.sess.arr.as_ref().unwrap();
        assert!(v.rows.len() >= 2 && v.rows.iter().all(|r| !r.blocks.is_empty()));
        let _ = a.update(Message::Sess(SessMsg::Arr(ArrMsg::Zoom(2.0))));
        let v = a.sess.arr.as_ref().unwrap();
        assert!((v.span - v.total() / 2.0).abs() < 1e-6);
        let _ = a.update(Message::Sess(SessMsg::Arr(ArrMsg::Play)));
        assert!(a.sess.arr.as_ref().unwrap().listening.is_some());
        let _ = a.update(Message::Sess(SessMsg::Arr(ArrMsg::Ab)));
        let v = a.sess.arr.as_ref().unwrap();
        assert!(!v.arranged && v.listening.is_some(), "the master, from where it was");
        let _ = a.update(Message::Escape);
        assert!(a.sess.arr.is_none() && a.sess.page.is_some(), "escape: back to the page");
    }
}
