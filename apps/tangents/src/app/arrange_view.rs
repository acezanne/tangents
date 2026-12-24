//! The arrangement of a session (stage 2, read-mostly): unrolling from the session's page (off
//! the UI thread, with progress, cancellable), and the arrangement view.
//!
//! **Unrolling** runs in a child process of this same program (`tangents session unroll
//! --progress`): it opens the project headless and isolated (no devices), so nothing of the
//! running app is touched; its progress lines are read as they come, and a cancel ends it (its
//! half-made files go: see `arrangement`). Exports run the same way. Tests and screenshots (no
//! devices anyway) run the work on a thread instead.
//!
//! **The view**, daw-traditional: the tracks at left (name, colour, whether muted or soloed at
//! the playhead), a bar ruler, the clips as blocks (MIDI with its folded note lines, audio as
//! blocks), one track's automation lane open with a parameter picker (the track's name opens
//! it, the lane's name steps to the next parameter), a playhead that does not wrap. The ruler
//! scrubs; the wheel scrolls, with cmd or ctrl it zooms. Play is A/B: the recorded master or the
//! arrangement (as bounced for the comparison), from the same place.

use crate::ui::theme::Typeset as _;
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::note_colour::ColourBy;
use crate::model::sessions::{self as ss, SessionMeta};
use crate::model::unroll::{self as un, ArrangeMeta};
use crate::ui::theme::{self, CAPTION, TEXT_SM, fade, ink};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Color, Element, Length, Padding, Point, Rectangle, Renderer, Size, Task, Theme, mouse};
use soundcraft_engine::model::{AutoParam, ClipContent, Session, TrackKind};
use soundcraft_playback::session_rec::Listening;
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The notice beside the held-back unroll buttons.
const SOON: &str = "coming in v0.9";
const HEAD_W: f32 = 150.0;
const RULER_H: f32 = 22.0;
const ROW_H: f32 = 40.0;
const LANE_H: f32 = 76.0;

#[derive(Debug, Clone)]
pub enum ArrMsg {
    /// Unroll (again: the first press asks). Held back until v0.9: no button sends it yet.
    #[allow(dead_code)]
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
    /// Zoom by a factor (around the playhead), back to all of it, scroll by seconds.
    Zoom(f32),
    Fit,
    Scroll(f64),
    /// A track's lane opened or closed; its next parameter.
    Lane(u64),
    Param(u64),
    /// "create mixdown…" (false) or "export zip…" (true), and where to.
    Export(bool),
    ExportTo(Option<PathBuf>),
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
    /// Its lanes: label, points, and the range the curve is drawn in.
    lanes: Vec<(String, Vec<(i64, f32)>, (f32, f32))>,
    mute: Option<usize>,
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
}

impl ArrView {
    pub fn head(&self) -> u64 {
        self.listening.as_ref().map_or(self.at, Listening::position)
    }

    fn total(&self) -> f64 {
        self.session.seconds.max(0.001)
    }

    fn muted_at(&self, r: &Row, frame: u64) -> bool {
        r.mute.and_then(|i| r.lanes.get(i)).is_some_and(|(_, pts, _)| {
            let i = pts.partition_point(|p| p.0 <= i64::try_from(frame).unwrap_or(i64::MAX));
            i.checked_sub(1).and_then(|j| pts.get(j)).is_some_and(|p| p.1 >= 0.5)
        })
    }
}

fn rows_of(s: &Session) -> Vec<Row> {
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
        .filter(|t| t.kind != TrackKind::Master && !crate::multitrack::is_member(t) && (!clips_of(t).is_empty() || !t.automation.is_empty()))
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
                    Block { start: c.start, len: c.length, notes, midi }
                })
                .collect();
            let lanes: Vec<(String, Vec<(i64, f32)>, (f32, f32))> = t
                .automation
                .iter()
                .filter(|l| !l.points.is_empty())
                .map(|l| {
                    let pts: Vec<(i64, f32)> = l.points.iter().map(|p| (p.at, p.value)).collect();
                    let range = match l.param {
                        AutoParam::Volume | AutoParam::SendLevel(_) => (-60.0, 12.0),
                        AutoParam::Pan(_) | AutoParam::SendPan(_) => (-1.0, 1.0),
                        AutoParam::Mute | AutoParam::SendMute(_) => (0.0, 1.0),
                        AutoParam::Plugin { .. } => {
                            let (a, b) = pts.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
                            if (b - a).abs() < 1e-6 { (a - 1.0, b + 1.0) } else { (a, b) }
                        }
                    };
                    (lane_name(&l.param), pts, range)
                })
                .collect();
            let mute = t.automation.iter().filter(|l| !l.points.is_empty()).position(|l| l.param == AutoParam::Mute);
            Row {
                id: t.id.0,
                name: t.name.clone(),
                color: theme::track_ink(Color::from_rgb8(t.color[0], t.color[1], t.color[2])),
                pitched: t.name != crate::studio::DRUM_TRACK && !crate::drum_tracks::is_extra_name(&t.name),
                blocks,
                pitches: (lo.min(hi), hi),
                lanes,
                mute,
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
        if let Some(v) = &self.sess.arr
            && let Ok(m) = ArrangeMeta::read(&v.dir)
        {
            let dir = v.dir.clone();
            let _ = m;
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
        self.player.stop();
        if let Some(p) = &mut self.sess.page {
            p.listening = None;
        }
        let bar_frames = session.bar_frames();
        let span = session.seconds.max(0.001);
        self.sess.arr = Some(ArrView {
            dir: dir.to_path_buf(),
            rows: rows_of(&s),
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
        });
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
            ArrMsg::Close => self.sess.arr = None,
            ArrMsg::Play => self.arr_listen(),
            ArrMsg::Ab => {
                let playing = self.sess.arr.as_ref().is_some_and(|v| v.listening.is_some());
                if let Some(v) = &mut self.sess.arr {
                    v.at = v.head();
                    v.listening = None;
                    v.arranged = !v.arranged;
                }
                if playing {
                    self.arr_listen();
                }
            }
            ArrMsg::Seek(secs) => {
                if let Some(v) = &mut self.sess.arr {
                    if v.listening.take().is_some() {
                        v.resume = true;
                    }
                    v.at = ((secs.clamp(0.0, v.total()) * f64::from(v.session.rate)) as u64).min(v.session.frames);
                }
            }
            ArrMsg::SeekEnd => {
                if self.sess.arr.as_mut().is_some_and(|v| std::mem::take(&mut v.resume)) {
                    self.arr_listen();
                }
            }
            ArrMsg::Zoom(k) => self.arr_zoom(k),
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
                if let Some(dir) = self.sess.arr.as_ref().map(|v| v.dir.clone()).or_else(|| self.sess.page.as_ref().map(|p| p.dir.clone())) {
                    self.remember_dir(&out);
                    self.start_job(Work::Export { dir, out });
                }
            }
            ArrMsg::ExportTo(None) => {}
        }
        Task::none()
    }

    fn unroll_pressed(&mut self) {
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

    fn arr_zoom(&mut self, k: f32) {
        let Some(v) = &mut self.sess.arr else { return };
        let head = v.head() as f64 / f64::from(v.session.rate.max(1));
        let span = (v.span / f64::from(k)).clamp((v.total() / 256.0).max(0.05).min(v.total()), v.total());
        let rel = ((head - v.left) / v.span).clamp(0.0, 1.0);
        v.left = (head - rel * span).clamp(0.0, (v.total() - span).max(0.0));
        v.span = span;
    }

    fn arr_listen(&mut self) {
        let through = self.page_through();
        let listen = Arc::clone(&self.sess.listen);
        let Some(v) = &mut self.sess.arr else { return };
        if let Some(l) = v.listening.take() {
            v.at = l.position();
            return;
        }
        if v.at >= v.session.frames {
            v.at = 0;
        }
        self.player.stop();
        let file = v.dir.join(if v.arranged { un::BOUNCE_FILE } else { ss::MASTER });
        // The recording as its page plays it.
        let started = match through.filter(|_| !v.arranged) {
            Some(t) => Listening::start_through(&listen, &file, v.at, &t),
            None => Listening::start(&listen, &file, v.at),
        };
        match started {
            Ok(l) => v.listening = Some(l),
            Err(e) => self.report(Err(e)),
        }
    }

    /// Upkeep: listening stops at the end.
    pub(super) fn arr_tick(&mut self) {
        self.job_tick();
        let Some(v) = &mut self.sess.arr else { return };
        if v.listening.as_ref().is_some_and(Listening::finished) {
            v.listening = None;
            v.at = 0;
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
            // Unrolling is held back until v0.9: the button shows, disabled, with a notice.
            actions = actions.push(crate::ui::controls::action_lg("unroll again", None, false));
            actions = actions.push(text(SOON).type_size(super::session_page::SMALL).color(theme::text_faint()));
            actions = actions.push(crate::ui::controls::action_lg("export zip…", a(ArrMsg::Export(true)), false));
        } else {
            actions = actions.push(crate::ui::controls::action_lg("unroll into an arrangement", None, false));
            actions = actions.push(text(SOON).type_size(super::session_page::SMALL).color(theme::text_faint()));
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
        let playing = v.listening.is_some();
        let play = button(
            container(crate::ui::icons::icon(if playing { crate::ui::icons::Icon::Stop } else { crate::ui::icons::Icon::Play }, 14.0, theme::text()))
                .center(Length::Fill),
        )
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::play_button(playing))
        .on_press(a(ArrMsg::Play));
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
        let top = row![
            back,
            text(format!("{} · arrangement", v.session.name)).type_size(TEXT_SM).color(theme::text()),
            space().width(Length::Fill),
            play,
            ab(!v.arranged, "master"),
            ab(v.arranged, "arrangement"),
            time,
            space().width(Length::Fill),
            zoom,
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
        let top = row![top, colours].spacing(10).align_y(Alignment::Center);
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
        container(column![top, body, foot].spacing(10))
            .padding(Padding { top: 14.0, bottom: theme::OUTER + 48.0, left: theme::OUTER + 6.0, right: theme::OUTER + 6.0 })
            .height(Length::Fill)
            .into()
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
                let Some(id) = self.sess.arr.as_ref().and_then(|v| v.rows.iter().find(|r| r.lanes.iter().any(|l| l.0 == "volume")).map(|r| r.id))
                else {
                    return false;
                };
                let _ = self.arr_msg(ArrMsg::Lane(id));
                if let Some(v) = &mut self.sess.arr {
                    let i = v.rows.iter().find(|r| r.id == id).and_then(|r| r.lanes.iter().position(|l| l.0 == "volume")).unwrap_or(0);
                    v.param.insert(id, i);
                    v.at = v.session.frames * 8 / 12;
                }
            }
            "arr-zoom-in" => {
                let _ = self.arr_msg(ArrMsg::Zoom(4.0));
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
        let ok = m.comparison.as_ref().is_some_and(|c| c.matches);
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

#[derive(Default)]
struct Press {
    ruler: bool,
}

impl Lanes<'_> {
    fn x_of(&self, frame: f64, w: f32) -> f32 {
        let secs = frame / f64::from(self.v.session.rate.max(1));
        HEAD_W + ((secs - self.v.left) / self.v.span * f64::from(w - HEAD_W)) as f32
    }

    fn secs_at(&self, x: f32, w: f32) -> f64 {
        self.v.left + f64::from((x - HEAD_W) / (w - HEAD_W).max(1.0)) * self.v.span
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

    fn row(&self, f: &mut Frame, r: &Row, top: f32, w: f32) {
        let muted = self.v.muted_at(r, self.head);
        f.fill_rectangle(Point::new(10.0, top + 12.0), Size::new(4.0, ROW_H - 24.0), r.color);
        crate::ui::piano_roll::label(
            f,
            &crate::ui::tile::short(&r.name, 16),
            Point::new(22.0, top + ROW_H / 2.0),
            TEXT_SM,
            if muted { theme::text_faint() } else { theme::text() },
            iced::widget::text::Alignment::Left,
        );
        if muted {
            crate::ui::piano_roll::label(
                f,
                "m",
                Point::new(HEAD_W - 14.0, top + ROW_H / 2.0),
                CAPTION,
                theme::accent(),
                iced::widget::text::Alignment::Center,
            );
        }
        let (lo, hi) = r.pitches;
        let span_p = f32::from(hi.saturating_sub(lo)).max(1.0);
        for b in &r.blocks {
            let (x0, x1) = (self.x_of(b.start as f64, w).max(HEAD_W), self.x_of((b.start + b.len) as f64, w).min(w));
            if x1 <= x0 {
                continue;
            }
            let rect = Path::rounded_rectangle(Point::new(x0 + 0.5, top + 5.0), Size::new((x1 - x0 - 1.0).max(1.0), ROW_H - 10.0), 3.0.into());
            f.fill(&rect, fade(r.color, if muted { 0.08 } else { 0.16 }));
            f.stroke(&rect, Stroke::default().with_width(1.0).with_color(fade(r.color, 0.55)));
            let bw = self.x_of((b.start + b.len) as f64, w) - self.x_of(b.start as f64, w);
            let bx = self.x_of(b.start as f64, w);
            if b.midi {
                let by_note = self.by_note && r.pitched;
                for (s, l, p) in &b.notes {
                    let y = top + ROW_H - 9.0 - (f32::from(p.saturating_sub(lo)) / span_p) * (ROW_H - 18.0);
                    let (a, z) = ((bx + s * bw).max(x0), (bx + (s + l) * bw).min(x1));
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
        let Some((name, pts, (lo, hi))) = r.lanes.get(i) else { return };
        let y0 = top + ROW_H;
        f.fill_rectangle(Point::new(0.0, y0), Size::new(w, LANE_H), ink(4));
        crate::ui::piano_roll::label(
            f,
            &format!("{name}  ›"),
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
        let y_of = |v: f32| y0 + LANE_H - 8.0 - ((v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0) * (LANE_H - 16.0);
        let curve = Path::new(|b| {
            let mut first = true;
            let end = self.v.session.frames as f64;
            let mut last = None;
            for (at, v) in pts {
                let x = self.x_of(*at as f64, w).clamp(HEAD_W, w);
                let y = y_of(*v);
                if first {
                    b.move_to(Point::new(HEAD_W, y));
                    first = false;
                }
                b.line_to(Point::new(x, y));
                last = Some(y);
            }
            if let Some(y) = last {
                b.line_to(Point::new(self.x_of(end, w).clamp(HEAD_W, w), y));
            }
        });
        f.stroke(&curve, Stroke::default().with_width(1.5).with_color(fade(r.color, 0.9)));
    }
}

impl canvas::Program<Message> for Lanes<'_> {
    type State = Press;

    fn update(&self, state: &mut Press, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        let w = bounds.width;
        let a = |m: ArrMsg| Message::Sess(SessMsg::Arr(m));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                if p.y < RULER_H && p.x > HEAD_W {
                    state.ruler = true;
                    return Some(Action::publish(a(ArrMsg::Seek(self.secs_at(p.x, w)))).and_capture());
                }
                if p.x < HEAD_W {
                    for (r, (top, open)) in self.v.rows.iter().zip(self.layout()) {
                        if (top..top + ROW_H).contains(&p.y) {
                            return Some(Action::publish(a(ArrMsg::Lane(r.id))).and_capture());
                        }
                        if open && (top + ROW_H..top + ROW_H + LANE_H).contains(&p.y) {
                            return Some(Action::publish(a(ArrMsg::Param(r.id))).and_capture());
                        }
                    }
                }
                None
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.ruler => {
                let p = cursor.position_in(bounds).unwrap_or(Point::new(cursor.position()?.x - bounds.x, 0.0));
                Some(Action::publish(a(ArrMsg::Seek(self.secs_at(p.x, w)))).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.ruler => {
                state.ruler = false;
                Some(Action::publish(a(ArrMsg::SeekEnd)).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_in(bounds)?;
                let (dx, dy) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 40.0, y * 40.0),
                    mouse::ScrollDelta::Pixels { x, y } => (*x, *y),
                };
                let secs_px = self.v.span / f64::from((w - HEAD_W).max(1.0));
                Some(Action::publish(a(ArrMsg::Scroll(-f64::from(if dx.abs() > dy.abs() { dx } else { dy }) * secs_px))).and_capture())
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
            self.row(&mut f, r, top, w);
            if open {
                self.lane(&mut f, r, top, w);
            }
        }
        f.stroke(&Path::line(Point::new(HEAD_W, 0.0), Point::new(HEAD_W, h)), Stroke::default().with_width(1.0).with_color(ink(16)));
        let x = self.x_of(self.head as f64, w);
        if (HEAD_W..=w).contains(&x) {
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.5).with_color(theme::accent()));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Press, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let over = cursor.position_in(bounds).is_some_and(|p| p.y < RULER_H || p.x < HEAD_W);
        if state.ruler || over { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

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
