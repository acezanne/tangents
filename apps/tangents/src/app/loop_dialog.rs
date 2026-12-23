//! The audio loop dialog: a loop picked from a long file.
//!
//! **When.** A dropped (or chosen) audio file longer than [`lp::DIALOG_OVER_BARS`] bars at the
//! project's tempo opens it instead of becoming a track at once (shorter ones are placed as
//! before); an audio track's header button opens it on the track's file, its current loop
//! window marked.
//!
//! **What.** The whole file's waveform (wheel: scroll; ⌘ / ctrl + wheel: zoom), its transients
//! as faint ticks, the tempo the engine's beat detective estimates (÷2, ×2, or typed), the loop
//! lengths it suggests (1, 2, 4, 8 bars from the first strong transient), and the chosen range,
//! its two handles snapping to transients (alt: not), its length in bars at that tempo. The
//! play button loops the range through the app's player (a session apart, see `loop_audio`).
//!
//! **Result.** "use loop": the track loops the range, fitted to the project's tempo as a dropped
//! loop is (the range taken for whole bars, the file stretched to match); "use whole file": as
//! before the dialog; cancel (or escape) leaves everything as it was (a copy made for it is
//! removed again). On an existing track, applying is one undo step.
//!
//! **Where.** A panel floating in the main window, moved by its header, resized by its right and
//! bottom edges and its corner, kept inside the window; its place and size kept in the prefs.
//! The file is read and analysed on workers (a plain progress line meanwhile); closing the
//! dialog cancels them. Nothing in it moves by itself: at rest it asks for no frames.

use super::audio::Arrival;
use super::{Message, Tangents};
use crate::loop_audio::{self, Found, Heard, Job, Like, Shared};
use crate::model::audio::Mode;
use crate::model::loop_pick::{self as lp, Onset};
use crate::model::project::WindowPlace;
use crate::ui::icons::{Icon, icon};
use crate::ui::loop_wave::{LoopWave, WaveInput};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Column, Row, button, canvas, container, mouse_area, opaque, pin, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, Point, Size, Task};
use soundcraft_engine::model::{SourceAudio, TrackId};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The panel's size at first, its least and its most.
pub const DEFAULT: Size = Size::new(640.0, 360.0);
pub const MIN: Size = Size::new(440.0, 300.0);
pub const MAX: Size = Size::new(1600.0, 1000.0);
const HEADER_H: f32 = 30.0;
/// The resizing edges' thickness.
const EDGE: f32 = 5.0;

/// What the pointer holds: the header (moving), an edge or the corner (resizing).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grab {
    Move,
    Right,
    Bottom,
    Corner,
}

#[derive(Debug, Clone)]
pub enum LoopMsg {
    /// An audio track's header button: the dialog on its file.
    Open(u64),
    /// The file read into a session apart (dialog `.0`), then its transients and tempo found.
    Read(u64, Result<Shared<Heard>, String>),
    Found(u64, Result<(Shared<Heard>, Found), String>),
    Wave(WaveInput),
    /// Suggestion `i` chosen.
    Suggest(usize),
    Half,
    Double,
    BpmText(String),
    Play,
    UseLoop,
    UseWhole,
    Cancel,
    /// The pointer over the header (where in it).
    Hover(Point),
    Grab(Grab),
    /// The pointer while the panel is held (in the window).
    Drag(Point),
    Release,
}

/// Where the file comes from.
pub enum Origin {
    /// Dropped or chosen (`original`), ready to be placed (on track `into` if still empty).
    File { original: PathBuf, arrival: Arrival, into: Option<u64> },
    /// An audio track's file.
    Track(TrackId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Reading,
    Finding,
    Ready,
    Failed(String),
}

pub struct LoopDialog {
    pub id: u64,
    pub origin: Origin,
    pub name: String,
    pub stage: Stage,
    job: Job,
    cancel: Arc<AtomicBool>,
    /// Read, waiting for its analysis (taken by the worker).
    waiting: Option<Shared<Heard>>,
    /// Read and analysed: its session apart plays the audition.
    heard: Option<Heard>,
    pub audio: Option<Arc<SourceAudio>>,
    pub frames: i64,
    pub onsets: Vec<Onset>,
    /// The beat detective's tempo (none: none found).
    pub estimate: Option<f64>,
    pub bpm: f64,
    pub bpm_text: String,
    pub range: (i64, i64),
    /// The range marked when it opened (a track's loop window).
    marked: Option<(i64, i64)>,
    /// The frames in view: the first, how many.
    pub view: (i64, i64),
    pub playing: bool,
}

impl LoopDialog {
    /// A bar's frames at the tempo shown, for the project's meter at `rate`.
    pub fn bar(&self, meter: (u32, u32), rate: u32) -> f64 {
        lp::bar_frames(self.bpm, lp::quarters(meter.0, meter.1), rate)
    }
}

pub struct LoopUi {
    pub dialog: Option<LoopDialog>,
    next: u64,
    hover: Point,
    grab: Option<(Grab, Point)>,
    /// Its place and size as kept (none: centred, the default size).
    pub place: Option<WindowPlace>,
    /// The main window's area, as last laid out.
    pub area: Cell<Size>,
}

impl LoopUi {
    pub fn new(place: Option<WindowPlace>) -> LoopUi {
        LoopUi { dialog: None, next: 1, hover: Point::ORIGIN, grab: None, place, area: Cell::new(Size::ZERO) }
    }
}

/// Place `at`, size `size` kept inside `area` (an unknown area keeps them): the size within
/// [`MIN`] … [`MAX`] and the area, then the place so the whole panel is in.
pub fn inside(at: (f32, f32), size: (f32, f32), area: Size) -> ((f32, f32), (f32, f32)) {
    let w = size.0.clamp(MIN.width, MAX.width);
    let h = size.1.clamp(MIN.height, MAX.height);
    if area.width <= 0.0 || area.height <= 0.0 {
        return (at, (w, h));
    }
    let (w, h) = (w.min(area.width).max(1.0), h.min(area.height).max(1.0));
    ((at.0.clamp(0.0, (area.width - w).max(0.0)), at.1.clamp(0.0, (area.height - h).max(0.0))), (w, h))
}

fn msg(m: LoopMsg) -> Message {
    Message::Loop(m)
}

impl Tangents {
    /// The panel's place and size now (inside the window).
    pub fn loop_place(&self) -> ((f32, f32), (f32, f32)) {
        let area = self.loops.area.get();
        let p = self.loops.place;
        let size = p.map_or((DEFAULT.width, DEFAULT.height), |p| (p.w, p.h));
        let at = p.and_then(|p| p.at).unwrap_or(((area.width - size.0).max(0.0) / 2.0, (area.height - size.1).max(0.0) / 3.0));
        inside(at, size, area)
    }

    pub(super) fn loop_msg(&mut self, m: LoopMsg) -> Task<Message> {
        match m {
            LoopMsg::Open(t) => return self.open_loop_for_track(TrackId(t)),
            LoopMsg::Read(id, r) => return self.loop_read(id, r),
            LoopMsg::Found(id, r) => self.loop_found(id, r),
            LoopMsg::Wave(w) => self.loop_wave(w),
            LoopMsg::Suggest(i) => {
                let Some(s) = self.loop_suggestions().get(i).copied() else { return Task::none() };
                self.loop_range((s.start, s.end));
            }
            LoopMsg::Half | LoopMsg::Double => {
                if let Some(d) = self.loops.dialog.as_mut() {
                    d.bpm = if matches!(m, LoopMsg::Half) { lp::halve(d.bpm) } else { lp::double(d.bpm) };
                    d.bpm_text = lp::bpm_text(d.bpm);
                }
            }
            LoopMsg::BpmText(s) => {
                if let Some(d) = self.loops.dialog.as_mut() {
                    if let Some(v) = lp::parse_bpm(&s) {
                        d.bpm = v;
                    }
                    d.bpm_text = s;
                }
            }
            LoopMsg::Play => {
                if self.loops.dialog.as_ref().is_some_and(|d| d.playing) {
                    self.loop_stop();
                } else {
                    self.loop_audition();
                }
            }
            LoopMsg::UseLoop => self.loop_use(true),
            LoopMsg::UseWhole => self.loop_use(false),
            LoopMsg::Cancel => self.close_loop(true),
            LoopMsg::Hover(p) => self.loops.hover = p,
            LoopMsg::Grab(g) => self.loops.grab = Some((g, self.loops.hover)),
            LoopMsg::Drag(p) => {
                let Some((g, off)) = self.loops.grab else { return Task::none() };
                let ((x, y), (w, h)) = self.loop_place();
                let (at, size) = match g {
                    Grab::Move => ((p.x - off.x, p.y - off.y), (w, h)),
                    Grab::Right => ((x, y), (p.x - x, h)),
                    Grab::Bottom => ((x, y), (w, p.y - y)),
                    Grab::Corner => ((x, y), (p.x - x, p.y - y)),
                };
                let (at, (w, h)) = inside(at, size, self.loops.area.get());
                self.loops.place = Some(WindowPlace { at: Some(at), w, h });
            }
            LoopMsg::Release => {
                if self.loops.grab.take().is_some()
                    && let Some(store) = &self.projects.store
                {
                    let mut prefs = store.prefs();
                    prefs.loop_dialog = self.loops.place;
                    let r = store.write_prefs(&prefs);
                    self.report(r);
                }
            }
        }
        Task::none()
    }

    /// The dialog on a file that just arrived (`original`, as dropped or chosen).
    pub(super) fn open_loop_for_file(&mut self, original: PathBuf, arrival: Arrival, into: Option<u64>) -> Task<Message> {
        let job = Job::File(arrival.path.clone());
        let name = loop_audio::name_of(&original);
        self.open_loop(Origin::File { original, arrival, into }, name, job, None)
    }

    /// The dialog on audio track `t`'s file, its loop window marked.
    fn open_loop_for_track(&mut self, t: TrackId) -> Task<Message> {
        let Some(a) = self.audio_of(t).cloned() else { return Task::none() };
        let Some(audio) = a.source.and_then(|id| self.studio.engine.session().pool.get(id)).cloned() else {
            self.report(Err("its file is missing: locate it first".into()));
            return Task::none();
        };
        let marked = if a.layout.mode == Mode::Loop { lp::window_range(a.layout.window, a.layout.bars, a.frames) } else { (0, a.frames) };
        let name = self.studio.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase());
        self.open_loop(Origin::Track(t), name.clone(), Job::Audio(audio, name), Some(marked))
    }

    fn open_loop(&mut self, origin: Origin, name: String, job: Job, marked: Option<(i64, i64)>) -> Task<Message> {
        self.close_loop(true);
        let id = self.loops.next;
        self.loops.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let bpm = self.studio.bpm();
        self.loops.dialog = Some(LoopDialog {
            id,
            origin,
            name,
            stage: Stage::Reading,
            job: job.clone(),
            cancel: Arc::clone(&cancel),
            waiting: None,
            heard: None,
            audio: None,
            frames: 0,
            onsets: Vec::new(),
            estimate: None,
            bpm,
            bpm_text: lp::bpm_text(bpm),
            range: (0, 0),
            marked,
            view: (0, 0),
            playing: false,
        });
        let like = Like::of(self.studio.engine.session());
        Task::perform(async move { loop_audio::read(&job, like, &cancel).map(Shared::new) }, move |r| msg(LoopMsg::Read(id, r)))
    }

    /// The file read: shown, and analysed on a worker.
    fn loop_read(&mut self, id: u64, r: Result<Shared<Heard>, String>) -> Task<Message> {
        let Some(d) = self.loops.dialog.as_mut().filter(|d| d.id == id && d.stage == Stage::Reading) else { return Task::none() };
        let Some(h) = r.and_then(|s| s.take().ok_or_else(|| "taken".to_string())).map_err(|e| d.stage = Stage::Failed(e)).ok() else {
            return Task::none();
        };
        d.audio = Some(Arc::clone(&h.audio));
        d.frames = h.frames;
        d.view = (0, h.frames.max(1));
        d.range = d.marked.unwrap_or((0, h.frames));
        d.stage = Stage::Finding;
        let w = Shared::new(h);
        d.waiting = Some(w.clone());
        let cancel = Arc::clone(&d.cancel);
        Task::perform(
            async move {
                let mut h = w.take().ok_or("taken")?;
                let f = loop_audio::find(&mut h, &cancel)?;
                Ok((Shared::new(h), f))
            },
            move |r| msg(LoopMsg::Found(id, r)),
        )
    }

    fn loop_found(&mut self, id: u64, r: Result<(Shared<Heard>, Found), String>) {
        let Some(d) = self.loops.dialog.as_mut().filter(|d| d.id == id && d.stage == Stage::Finding) else { return };
        match r.and_then(|(h, f)| h.take().map(|h| (h, f)).ok_or_else(|| "taken".to_string())) {
            Ok((h, f)) => {
                d.waiting = None;
                d.heard = Some(h);
                d.onsets = f.onsets;
                d.estimate = f.bpm;
                if let Some(b) = f.bpm {
                    d.bpm = b;
                    d.bpm_text = lp::bpm_text(b);
                }
                d.stage = Stage::Ready;
            }
            Err(e) => d.stage = Stage::Failed(e),
        }
        // A file: the four-bar suggestion (or the longest there is) to start from.
        if self.loops.dialog.as_ref().is_some_and(|d| d.marked.is_none() && d.stage == Stage::Ready) {
            let s = self.loop_suggestions();
            if let Some(s) = s.iter().find(|s| s.bars == 4.0).or(s.last()).copied() {
                self.loop_range((s.start, s.end));
            }
        }
    }

    /// Runs what the workers would, here and now (the tests, the look-only instance).
    pub(crate) fn loop_settle(&mut self) {
        let like = Like::of(self.studio.engine.session());
        for _ in 0..2 {
            let Some(d) = self.loops.dialog.as_ref() else { return };
            let (id, cancel) = (d.id, Arc::clone(&d.cancel));
            match d.stage {
                Stage::Reading => {
                    let r = loop_audio::read(&d.job, like, &cancel).map(Shared::new);
                    let _ = self.loop_read(id, r);
                }
                Stage::Finding => {
                    let Some(mut h) = d.waiting.as_ref().and_then(Shared::take) else { return };
                    let r = loop_audio::find(&mut h, &cancel).map(|f| (Shared::new(h), f));
                    self.loop_found(id, r);
                }
                _ => return,
            }
        }
    }

    /// The look-only instance's `msg=loop-drop` (`loop-track`: from the track it makes).
    pub(crate) fn look_loop(&mut self, from_track: bool) -> bool {
        let dir = std::env::temp_dir().join(format!("tangents-look-loop-{}", std::process::id()));
        let p = dir.join("night drive.wav");
        let rate = self.studio.engine.session().sample_rate.hz();
        let made = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|()| crate::audio_tracks::fixtures::write_wav(&p, &crate::audio_tracks::fixtures::beat(24.0, rate, 124.0), rate));
        if made.is_err() {
            return false;
        }
        let got = super::audio::arrive(&p, self.copy_target().as_deref(), rate);
        let _ = self.update(Message::Audio(super::audio::AudioMsg::Decoded(p.clone(), None, got)));
        if from_track {
            self.loop_settle();
            let _ = self.update(msg(LoopMsg::UseLoop));
            if let Some(t) = self.studio.audio_tracks().first().map(|a| a.track) {
                let _ = self.update(msg(LoopMsg::Open(t.0)));
            }
        }
        self.loop_settle();
        let _ = std::fs::remove_dir_all(&dir);
        self.loops.dialog.is_some()
    }

    /// The loops suggested at the tempo shown.
    pub(crate) fn loop_suggestions(&self) -> Vec<lp::Suggestion> {
        let Some(d) = &self.loops.dialog else { return Vec::new() };
        let bar = d.bar(self.studio.meter(), self.studio.engine.session().sample_rate.hz());
        lp::suggestions(&d.onsets, d.frames, bar)
    }

    /// The range chosen now (heard at once while the audition plays).
    fn loop_range(&mut self, range: (i64, i64)) {
        let Some(d) = self.loops.dialog.as_mut() else { return };
        d.range = range;
        if d.playing {
            self.loop_audition();
        }
    }

    fn loop_wave(&mut self, w: WaveInput) {
        let meter = self.studio.meter();
        let rate = self.studio.engine.session().sample_rate.hz();
        let Some(d) = self.loops.dialog.as_mut() else { return };
        let least = (d.bar(meter, rate) / 16.0).round() as i64;
        match w {
            WaveInput::Move { start, frame, fpp, free } => {
                let within = (f64::from(lp::SNAP_PX) * fpp).round() as i64;
                let to = if free { frame } else { lp::snap(frame, &d.onsets, within) };
                let r = lp::moved(d.range, start, to, d.frames, least);
                self.loop_range(r);
            }
            WaveInput::Release => {}
            WaveInput::Wheel { frame, dy, zoom } => d.view = lp::wheel(d.view, frame, dy, zoom, d.frames, least.max(64)),
        }
    }

    /// Plays the range looped, from the session apart (the project's own goes back on stop).
    fn loop_audition(&mut self) {
        let Some(d) = self.loops.dialog.as_mut() else { return };
        let Some(h) = d.heard.as_mut() else { return };
        match h.audition(d.range) {
            Ok(len) => {
                self.player.update_session(h.engine.session_arc());
                let r = soundcraft_time::Range::new(0, len);
                if d.playing && self.player.is_playing() {
                    self.player.set_loop(Some(r));
                } else {
                    self.player.play(0, None, Some(r));
                }
                d.playing = true;
            }
            Err(e) => self.report(Err(format!("audition: {e}"))),
        }
    }

    pub(super) fn loop_stop(&mut self) {
        if let Some(d) = self.loops.dialog.as_mut()
            && d.playing
        {
            d.playing = false;
            self.player.stop();
            self.player.update_session(self.studio.engine.session_arc());
        }
    }

    /// Closes the dialog: the audition stops, the workers are told; `discard`: a copy made for
    /// it nobody took is removed.
    fn close_loop(&mut self, discard: bool) {
        self.loop_stop();
        self.loops.grab = None;
        let Some(d) = self.loops.dialog.take() else { return };
        d.cancel.store(true, Ordering::Relaxed);
        if discard && let Origin::File { arrival, .. } = &d.origin {
            arrival.discard();
        }
    }

    /// "use loop" (`picked`) or "use whole file".
    fn loop_use(&mut self, picked: bool) {
        let rate = self.studio.engine.session().sample_rate.hz();
        let meter = self.studio.meter();
        let Some(d) = self.loops.dialog.as_ref() else { return };
        let fit = if picked {
            if d.stage != Stage::Ready {
                return;
            }
            lp::fit(d.range, d.frames, d.bar(meter, rate))
        } else {
            None
        };
        self.loop_stop();
        let Some(d) = self.loops.dialog.take() else { return };
        d.cancel.store(true, Ordering::Relaxed);
        match d.origin {
            Origin::File { original, arrival, into } => self.place(&arrival, Some(&original), into.map(TrackId), fit),
            Origin::Track(t) => self.loop_apply(t, fit),
        }
    }

    /// Track `t` loops `fit` (none: its whole file), one undo step.
    fn loop_apply(&mut self, t: TrackId, fit: Option<lp::Fit>) {
        let key = self.studio.gesture("loop-pick");
        let r = match fit {
            Some(f) => self.studio.change_audio(&key, t, |l| {
                l.mode = Mode::Loop;
                l.bars = f.whole;
            }),
            None => Ok(()),
        };
        let r = r.and_then(|()| {
            let mark = self.new_mark();
            self.set_audio_settings(&key, mark, t, |s| s.window = fit.map(|f| crate::model::settings::Window { from: f.from, bars: f.bars }))
        });
        self.studio.end_gesture();
        self.report(r);
        self.sync();
    }

    /// The panel as a layer over the main window (and, while it is held, a layer to follow the
    /// pointer anywhere in the window).
    pub(super) fn loop_layer(&self) -> Option<Element<'_, Message>> {
        self.loops.dialog.as_ref()?;
        let layer = iced::widget::responsive(move |size| {
            self.loops.area.set(size);
            let ((x, y), (w, h)) = self.loop_place();
            let mut layers = iced::widget::Stack::new().width(Length::Fill).height(Length::Fill);
            layers = layers.push(pin(opaque(self.loop_panel(w, h))).x(x).y(y));
            if let Some((g, _)) = self.loops.grab {
                let look = match g {
                    Grab::Move => iced::mouse::Interaction::Grabbing,
                    Grab::Right => iced::mouse::Interaction::ResizingHorizontally,
                    Grab::Bottom => iced::mouse::Interaction::ResizingVertically,
                    Grab::Corner => iced::mouse::Interaction::ResizingDiagonallyDown,
                };
                let follow = mouse_area(space().width(Length::Fill).height(Length::Fill))
                    .on_move(|p| msg(LoopMsg::Drag(p)))
                    .on_release(msg(LoopMsg::Release))
                    .interaction(look);
                layers = layers.push(follow);
            }
            layers.into()
        });
        Some(layer.into())
    }

    fn loop_panel(&self, w: f32, h: f32) -> Element<'_, Message> {
        let Some(d) = &self.loops.dialog else { return space().into() };
        let small = |s: String| text(s).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let title = mouse_area(
            container(text(format!("loop · {}", d.name)).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None))
                .padding(Padding { left: 12.0, ..Padding::ZERO })
                .width(Length::Fill)
                .height(HEADER_H)
                .center_y(HEADER_H),
        )
        .on_move(|p| msg(LoopMsg::Hover(p)))
        .on_press(msg(LoopMsg::Grab(Grab::Move)))
        .interaction(iced::mouse::Interaction::Grab);
        let close = crate::ui::menu::icon_button(Icon::Reset, 12.0, Some(msg(LoopMsg::Cancel)), false);
        let header = row![title, close].padding(Padding { right: 6.0, ..Padding::ZERO }).align_y(Alignment::Center).height(HEADER_H);
        let ready = d.stage == Stage::Ready;
        let status = match &d.stage {
            Stage::Reading => "reading the file…".to_string(),
            Stage::Finding => "finding the beats…".to_string(),
            Stage::Failed(e) if e == "cancelled" => String::new(),
            Stage::Failed(e) => format!("couldn't analyse it: {}", e.to_lowercase()),
            Stage::Ready => "drag the handles (alt: no snapping) · wheel scrolls, ⌘ zooms".into(),
        };
        let status =
            container(text(status).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)).height(16).clip(true);
        let wave = canvas(LoopWave { audio: d.audio.as_deref(), frames: d.frames, view: d.view, range: d.range, onsets: &d.onsets })
            .width(Length::Fill)
            .height(Length::Fill);
        let wave = Element::from(wave).map(|w| msg(LoopMsg::Wave(w)));
        let rate = self.studio.engine.session().sample_rate.hz();
        let bar = d.bar(self.studio.meter(), rate);
        let estimate = d.estimate.map_or_else(|| "no tempo found".into(), |b| format!("found {}", lp::bpm_text(b)));
        let field =
            text_input("bpm", &d.bpm_text).on_input(|s| msg(LoopMsg::BpmText(s))).size(theme::TEXT_SM).width(56).padding([2, 6]).style(theme::field(theme::field_h(theme::TEXT_SM, 2.0)));
        let act = |l: &'static str, m: LoopMsg, on: bool| crate::ui::controls::action(l, on.then_some(msg(m)));
        let tempo = row![
            small("tempo".into()),
            field,
            small("bpm".into()),
            act("÷2", LoopMsg::Half, ready),
            act("×2", LoopMsg::Double, ready),
            text(estimate).type_size(theme::CAPTION).color(theme::text_faint()),
            space().width(Length::Fill),
            small(format!("loop {}", lp::length_text(lp::length_bars(d.range, bar)))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut picks = Row::new().spacing(6).align_y(Alignment::Center).push(small("suggested".into()));
        let suggestions = if ready { self.loop_suggestions() } else { Vec::new() };
        if suggestions.is_empty() {
            picks = picks.push(text("none yet").type_size(theme::CAPTION).color(theme::text_faint()));
        }
        for (i, s) in suggestions.iter().enumerate() {
            let on = (s.start, s.end) == d.range;
            let b = button(text(crate::model::audio::bars_text(s.bars)).type_size(theme::CAPTION))
                .padding([2, 10])
                .style(crate::ui::controls::action_style(on))
                .on_press(msg(LoopMsg::Suggest(i)));
            picks = picks.push(b);
        }
        let play =
            crate::ui::menu::icon_button(if d.playing { Icon::Stop } else { Icon::Play }, 12.0, ready.then_some(msg(LoopMsg::Play)), d.playing);
        let use_loop = button(text("use loop").type_size(theme::CAPTION))
            .padding([2, 12])
            .style(crate::ui::controls::action_style(true))
            .on_press_maybe(ready.then_some(msg(LoopMsg::UseLoop)));
        let foot = row![
            play,
            small(if d.playing { "playing the loop".into() } else { "play the loop".into() }),
            space().width(Length::Fill),
            act("cancel", LoopMsg::Cancel, true),
            act("use whole file", LoopMsg::UseWhole, true),
            use_loop,
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let body = Column::new()
            .push(status)
            .push(container(wave).height(Length::Fill).width(Length::Fill).style(theme::card))
            .push(tempo)
            .push(picks)
            .push(foot)
            .spacing(8)
            .padding(Padding { left: 12.0, right: 12.0, bottom: 12.0, top: 0.0 })
            .height(Length::Fill);
        let panel = container(Column::new().push(header).push(body)).width(w).height(h).style(theme::popover);
        let right = mouse_area(space().width(EDGE).height(Length::Fill))
            .on_press(msg(LoopMsg::Grab(Grab::Right)))
            .interaction(iced::mouse::Interaction::ResizingHorizontally);
        let bottom = mouse_area(space().width(Length::Fill).height(EDGE))
            .on_press(msg(LoopMsg::Grab(Grab::Bottom)))
            .interaction(iced::mouse::Interaction::ResizingVertically);
        let corner = mouse_area(container(icon(Icon::Expand, 10.0, theme::text_faint())).padding(3))
            .on_press(msg(LoopMsg::Grab(Grab::Corner)))
            .interaction(iced::mouse::Interaction::ResizingDiagonallyDown);
        stack![panel, pin(right).x(w - EDGE).y(HEADER_H), pin(bottom).x(0.0).y(h - EDGE), pin(corner).x(w - 18.0).y(h - 18.0)]
            .width(w)
            .height(h)
            .into()
    }
}

#[cfg(test)]
mod tests;
