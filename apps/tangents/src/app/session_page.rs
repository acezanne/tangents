//! A session's page (stage 1), where a recording lands when it ends and where the project's
//! tiles and the toolbar's session counter open one: its name (renamable), when, how long in
//! time and bars, the master's waveform to play, stop and scrub, a line of what was captured,
//! "create mixdown…" (the master to a file), delete, and a way back. The editable arrangement
//! comes in the next stage; the page says so, quietly.
//!
//! Also here: the toolbar's list of the open project's sessions, and the sessions line of a
//! project's tile.

use crate::ui::theme::Typeset as _;
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::sessions::{self as ss, SessionMeta};
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding, Point, Rectangle, Renderer, Size, Task, Theme, mouse};
use soundcraft_playback::session_rec::{Listening, PEAK_FRAMES, peak_of, read_peaks};
use std::path::PathBuf;
use std::time::Instant;

/// The id of the page's name field.
pub const NAME_ID: &str = "session-name";
/// The page's column at most, and the waveform's height.
const PAGE_W: f32 = 880.0;
const WAVE_H: f32 = 150.0;
/// The tile's sessions line: this many named, the rest counted.
const TILE_NAMED: usize = 2;

/// A session's page.
pub struct Page {
    pub dir: PathBuf,
    pub meta: SessionMeta,
    peaks: Vec<u8>,
    pub name: String,
    pub delete_armed: bool,
    pub listening: Option<Listening>,
    /// Where the playhead rests (frames) while not playing.
    pub at: u64,
    /// A scrub paused playback: it goes on where the scrub ends.
    resume: bool,
    /// Its arrangement's description, when it has one; "unroll again" pressed once.
    pub arrangement: Option<crate::model::unroll::ArrangeMeta>,
    pub unroll_armed: bool,
}

impl Page {
    /// The playhead (frames).
    pub fn head(&self) -> u64 {
        self.listening.as_ref().map_or(self.at, Listening::position)
    }
}

/// "214 moves on 6 controls · 9 mutes · 40 controller values from 3 controllers".
pub fn summary_text(m: &SessionMeta) -> String {
    let s = &m.summary;
    let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut parts = Vec::new();
    if s.moves > 0 {
        parts.push(format!("{} on {}", plural(s.moves, "move", "moves"), plural(s.controls, "control", "controls")));
    }
    if s.mutes > 0 {
        parts.push(plural(s.mutes, "mute", "mutes"));
    }
    if s.controller_moves > 0 {
        let from = if s.controllers > 0 { format!(" from {}", plural(s.controllers, "controller", "controllers")) } else { String::new() };
        parts.push(format!("{}{from}", plural(s.controller_moves, "controller value", "controller values")));
    }
    if s.transport > 0 {
        parts.push(plural(s.transport, "transport change", "transport changes"));
    }
    if parts.is_empty() { "nothing moved: the music as it played".into() } else { parts.join(" · ") }
}

/// "2:14 · 33.5 bars".
pub fn length_text(m: &SessionMeta) -> String {
    format!("{} · {:.1} bars", ss::clock(m.seconds), m.bars)
}

/// The exact time of unix second `ts`, in the machine's time zone.
fn exact(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map_or_else(String::new, |d| d.with_timezone(&chrono::Local).format("%-d %b %Y, %H:%M").to_string().to_lowercase())
}

impl Tangents {
    /// The page of session `id` of the open project.
    pub(super) fn open_session_page(&mut self, id: &str) {
        let Some(store) = self.projects.store.as_ref() else { return };
        let dir = ss::dir_of(&store.dir(&self.projects.meta.id)).join(id);
        let live = self.sess.live.as_ref().is_some_and(|l| l.meta.id == id);
        if live {
            self.report(Err("that session is still recording".into()));
            return;
        }
        let meta = match ss::read(&dir) {
            Ok(m) if m.complete => m,
            Ok(m) => ss::recover(&dir, m),
            Err(e) => {
                self.report(Err(e));
                return;
            }
        };
        self.view.popup = None;
        self.player.stop();
        let peaks = read_peaks(&dir.join(ss::PEAKS));
        let arrangement = crate::model::unroll::ArrangeMeta::read(&dir).ok();
        self.sess.arr = None;
        self.sess.page = Some(Page {
            dir,
            name: meta.name.clone(),
            meta,
            peaks,
            delete_armed: false,
            listening: None,
            at: 0,
            resume: false,
            arrangement,
            unroll_armed: false,
        });
    }

    pub(super) fn close_session_page(&mut self) {
        self.sess.arr = None;
        self.sess.page = None;
    }

    /// Escape and play on the page: back to the project, the master played or stopped (true:
    /// taken).
    pub(super) fn page_takes(&mut self, m: &Message) -> bool {
        if self.sess.page.is_none() || self.view.popup.is_some() {
            return false;
        }
        let arr = self.sess.arr.is_some();
        match m {
            Message::Escape if arr => self.sess.arr = None,
            Message::TogglePlay if arr => {
                let _ = self.arr_msg(super::arrange_view::ArrMsg::Play);
            }
            Message::Escape => self.close_session_page(),
            Message::TogglePlay => {
                let _ = self.page_msg(SessMsg::Listen);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn page_msg(&mut self, m: SessMsg) -> Task<Message> {
        match m {
            SessMsg::Open(id) => self.open_session_page(&id),
            SessMsg::OpenIn(project, id) => {
                if self.projects.meta.id != project || self.projects.placeholder {
                    let _ = self.gallery_msg(super::gallery::GalleryMsg::Open(project.clone()));
                }
                if self.projects.meta.id == project {
                    self.gallery.welcome = None;
                    self.open_session_page(&id);
                }
            }
            SessMsg::Close => self.close_session_page(),
            SessMsg::NameInput(s) => {
                if let Some(p) = &mut self.sess.page {
                    p.name = s;
                }
            }
            SessMsg::NameDone => {
                let Some(p) = &mut self.sess.page else { return Task::none() };
                match ss::rename(&p.dir, &p.name) {
                    Ok(m) => {
                        p.name.clone_from(&m.name);
                        p.meta = m;
                    }
                    Err(e) => self.report(Err(e)),
                }
                self.refresh_sessions();
            }
            SessMsg::Listen => self.listen_toggle(),
            SessMsg::Seek(x) => self.page_seek(x),
            SessMsg::SeekEnd => {
                let resume = self.sess.page.as_mut().is_some_and(|p| std::mem::take(&mut p.resume));
                if resume {
                    self.listen_toggle();
                }
            }
            SessMsg::Bounce => return self.bounce_dialog(),
            SessMsg::BounceTo(to) => {
                let r = self.bounce_to(to);
                self.report(r);
            }
            SessMsg::Delete => self.delete_session(),
            SessMsg::Arr(m) => return self.arr_msg(m),
            SessMsg::Toggle | SessMsg::Cancel => {}
        }
        Task::none()
    }

    fn listen_toggle(&mut self) {
        let listen = std::sync::Arc::clone(&self.sess.listen);
        let Some(p) = &mut self.sess.page else { return };
        if let Some(l) = p.listening.take() {
            p.at = l.position();
            return;
        }
        if p.at >= p.meta.frames {
            p.at = 0;
        }
        self.player.stop();
        match Listening::start(&listen, &p.dir.join(ss::MASTER), p.at) {
            Ok(l) => p.listening = Some(l),
            Err(e) => self.report(Err(e)),
        }
    }

    /// The playhead to a fraction of the length; playing, it pauses while scrubbed.
    fn page_seek(&mut self, x: f32) {
        let Some(p) = &mut self.sess.page else { return };
        if let Some(l) = p.listening.take() {
            drop(l);
            p.resume = true;
        }
        p.at = ((f64::from(x.clamp(0.0, 1.0)) * p.meta.frames as f64) as u64).min(p.meta.frames);
    }

    /// Upkeep: listening ends at the end of the file (the playhead back to the start).
    pub(super) fn page_tick(&mut self) {
        let Some(p) = &mut self.sess.page else { return };
        if p.listening.as_ref().is_some_and(Listening::finished) {
            p.listening = None;
            p.at = 0;
        }
    }

    fn bounce_dialog(&mut self) -> Task<Message> {
        let Some(p) = &self.sess.page else { return Task::none() };
        if !self.dialogs {
            return Task::none();
        }
        let name = format!("{} {}.wav", self.projects.meta.name.trim(), p.meta.name.trim()).replace(['/', '\\', ':'], " ");
        let mut dialog = rfd::AsyncFileDialog::new().set_title("create mixdown").set_file_name(name).add_filter("wav", &["wav"]);
        if let Some(dir) = self.prefs_dir() {
            dialog = dialog.set_directory(dir);
        }
        Task::perform(dialog.save_file(), |f| Message::Sess(SessMsg::BounceTo(f.map(|f| f.path().to_path_buf()))))
    }

    /// The master, copied to `to` (as the export does, a WAV where asked).
    fn bounce_to(&mut self, to: Option<PathBuf>) -> Result<(), String> {
        let (Some(p), Some(to)) = (&self.sess.page, to) else { return Ok(()) };
        let from = p.dir.join(ss::MASTER);
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        self.remember_dir(&to);
        self.record_mixdown(&to, None);
        let name = to.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.status = Some((format!("mixdown created: {name}"), Instant::now()));
        Ok(())
    }

    fn delete_session(&mut self) {
        let Some(p) = &mut self.sess.page else { return };
        if !p.delete_armed {
            p.delete_armed = true;
            return;
        }
        p.listening = None;
        let r = ss::delete(&p.dir);
        let name = p.meta.name.clone();
        match r {
            Ok(()) => {
                self.sess.page = None;
                self.status = Some((format!("{name} deleted"), Instant::now()));
            }
            Err(e) => self.report(Err(e)),
        }
        self.refresh_sessions();
    }

    // ---- view -------------------------------------------------------------------------------

    /// The page, in place of the editors.
    pub(super) fn session_page<'a>(&'a self, p: &'a Page) -> Element<'a, Message> {
        let s = |m: SessMsg| Message::Sess(m);
        let back = crate::ui::controls::action(format!("back to {}", crate::ui::tile::short(&self.projects.meta.name, 40)), Some(s(SessMsg::Close)));
        let name = text_input("name", &p.name)
            .id(NAME_ID)
            .on_input(|t| Message::Sess(SessMsg::NameInput(t)))
            .on_submit(s(SessMsg::NameDone))
            .type_size(theme::TEXT_MD + 7.0)
            .padding([4, 6])
            .width(Length::Fixed(360.0))
            .style(theme::field);
        let m = &p.meta;
        let facts = format!(
            "{} · {} at {} bpm · {} {}",
            exact(m.created),
            length_text(m),
            crate::app::fmt_bpm(m.bpm),
            m.passes.max(1),
            if m.passes.max(1) == 1 { "pass" } else { "passes" }
        );
        let head = p.head();
        let playing = p.listening.is_some();
        let play = button(container(icon(if playing { Icon::Stop } else { Icon::Play }, 15.0, theme::text())).center(Length::Fill))
            .width(32)
            .height(32)
            .padding(0)
            .style(theme::play_button(playing))
            .on_press(s(SessMsg::Listen));
        let rate = f64::from(m.rate.max(1));
        let time = text(format!("{} / {}", ss::clock(head as f64 / rate), ss::clock(m.seconds))).type_size(TEXT_SM).color(theme::text_dim());
        let bar = text(format!("bar {}", ss::bar_beat(head, m))).type_size(TEXT_SM).color(theme::text_faint());
        let transport = row![play, time, bar].spacing(12).align_y(Alignment::Center);
        let wave =
            canvas::Canvas::new(Wave { peaks: &p.peaks, frames: m.frames, head, bar_frames: m.bar_frames() }).width(Length::Fill).height(WAVE_H);
        let wave = container(wave).style(|_: &Theme| container::Style {
            background: Some(iced::Background::Color(theme::grid_field())),
            border: iced::Border { color: theme::ink(14), width: 1.0, radius: 6.0.into() },
            ..container::Style::default()
        });
        let mut notes = Column::new().spacing(4);
        notes = notes.push(text(format!("captured: {}", summary_text(m))).type_size(CAPTION).color(theme::text_dim()));
        if m.edited {
            notes = notes.push(text("edited while recording: only the audio is exact").type_size(CAPTION).color(theme::error()));
        }
        if m.recovered {
            notes = notes.push(text("recovered after an interruption").type_size(CAPTION).color(theme::text_dim()));
        }
        if m.dropped > 0 {
            notes = notes
                .push(text(format!("{} ms lost to a busy disk", m.dropped * 1000 / u64::from(m.rate.max(1)))).type_size(CAPTION).color(theme::error()));
        }
        let delete = if p.delete_armed { "delete: sure?" } else { "delete" };
        let actions = row![
            crate::ui::controls::action("create mixdown…", Some(s(SessMsg::Bounce))),
            crate::ui::controls::action(delete, Some(s(SessMsg::Delete))),
            space().width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let page = column![
            back,
            column![name, text(facts).type_size(TEXT_SM).color(theme::text_dim())].spacing(6),
            column![wave, transport].spacing(10),
            notes,
            actions,
            self.page_arrangement(p),
            space().height(Length::Fill),
        ]
        .spacing(22)
        .max_width(PAGE_W);
        container(page)
            .center_x(Length::Fill)
            .height(Length::Fill)
            .padding(Padding { top: 18.0, bottom: theme::OUTER + 6.0, left: theme::OUTER + 24.0, right: theme::OUTER + 24.0 })
            .into()
    }

    /// The toolbar's list of the open project's sessions.
    pub(super) fn sessions_panel(&self) -> Element<'_, Message> {
        let mut list = Column::new().spacing(2).width(260);
        list = list.push(container(menu::caption("sessions")).padding([2, 8]));
        let now = crate::model::project::now();
        for m in self.sess.listed.iter().rev() {
            let line = row![
                text(crate::ui::tile::short(&m.name, 22)).type_size(TEXT_SM).color(theme::text()),
                space().width(Length::Fill),
                text(length_text(m)).type_size(CAPTION).color(theme::text_dim()),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            let unrolled = self.project_dir().is_some_and(|d: PathBuf| super::arrangement::exists(&ss::dir_of(&d).join(&m.id)));
            let when = text(format!("{}{}", crate::model::project::relative_time(m.created, now), if unrolled { " · unrolled" } else { "" }))
                .type_size(CAPTION)
                .color(theme::text_faint());
            let b = button(column![line, when].spacing(1))
                .padding([5, 8])
                .width(Length::Fill)
                .style(theme::menu_item(false))
                .on_press(Message::Sess(SessMsg::Open(m.id.clone())));
            if unrolled {
                let arr = button(text("arrangement").type_size(CAPTION))
                    .padding([0, 6])
                    .style(theme::pill)
                    .on_press(Message::Sess(SessMsg::Arr(super::arrange_view::ArrMsg::OpenOf(m.id.clone()))));
                list = list.push(row![b, arr].spacing(4).align_y(Alignment::Center));
            } else {
                list = list.push(b);
            }
        }
        menu::panel(theme::scroll(list).height(Length::Shrink))
    }

    /// A tile's sessions line: the count, the newest few by name (each opens its page).
    pub(super) fn tile_sessions(&self, project: &str, grid: bool) -> Option<Element<'_, Message>> {
        let list = self.gallery.sessions.get(project).filter(|l| !l.is_empty());
        let Some(list) = list else {
            return grid.then(|| space().height(16).into());
        };
        let n = list.len();
        let mut r = row![
            icon(Icon::Record, 11.0, theme::rec()),
            text(format!("{n} {}", if n == 1 { "session" } else { "sessions" })).type_size(CAPTION).color(theme::text_dim())
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .height(16);
        for m in list.iter().rev().take(TILE_NAMED) {
            let chip = button(text(crate::ui::tile::short(&m.name, if grid { 11 } else { 16 })).type_size(CAPTION))
                .padding([0, 6])
                .style(theme::pill)
                .on_press(Message::Sess(SessMsg::OpenIn(project.to_string(), m.id.clone())));
            r = r.push(chip);
        }
        if n > TILE_NAMED {
            r = r.push(text(format!("+{}", n - TILE_NAMED)).type_size(CAPTION).color(theme::text_faint()));
        }
        Some(r.into())
    }
}

/// The master's waveform with bar lines and the playhead; a press or drag scrubs.
struct Wave<'a> {
    peaks: &'a [u8],
    frames: u64,
    head: u64,
    bar_frames: f64,
}

#[derive(Default)]
struct WaveState {
    pressed: bool,
}

impl canvas::Program<Message> for Wave<'_> {
    type State = WaveState;

    fn update(&self, state: &mut WaveState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        let at = |p: Point| Message::Sess(SessMsg::Seek(((p.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0)));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position_in(bounds)?;
                state.pressed = true;
                Some(Action::publish(at(cursor.position()?)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => Some(Action::publish(at(cursor.position()?)).and_capture()),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                Some(Action::publish(Message::Sess(SessMsg::SeekEnd)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &WaveState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let _ = state;
        let (w, h) = (bounds.width, bounds.height);
        let total = self.frames.max(1) as f64;
        let mut f = Frame::new(renderer, Size::new(w, h));
        {
            // Bar lines, thinned to every 2^n when they crowd.
            let bars = (total / self.bar_frames.max(1.0)).ceil() as u64;
            let mut every = 1u64;
            while bars > 0 && w / (bars as f32 / every as f32) < 8.0 {
                every *= 2;
            }
            for b in (0..=bars).step_by(every as usize) {
                let x = (b as f64 * self.bar_frames / total * f64::from(w)) as f32;
                if x > w {
                    break;
                }
                f.stroke(
                    &Path::line(Point::new(x.round() + 0.5, 0.0), Point::new(x.round() + 0.5, h)),
                    Stroke::default().with_width(1.0).with_color(theme::ink(14)),
                );
            }
            let n = self.peaks.len();
            let mid = h / 2.0;
            let cols = w.max(1.0) as usize;
            // Each column the loudest of its peaks; the file's last peaks span the frames.
            let per = (total / PEAK_FRAMES as f64) / cols as f64;
            let path = Path::new(|b| {
                for c in 0..cols {
                    let a = (c as f64 * per) as usize;
                    let z = (((c + 1) as f64 * per) as usize).max(a + 1).min(n);
                    let p = self.peaks.get(a.min(n.saturating_sub(1))..z).map_or(0.0, |s| s.iter().copied().map(peak_of).fold(0.0, f32::max));
                    let y = (p.sqrt() * (mid - 2.0)).max(0.5);
                    b.move_to(Point::new(c as f32 + 0.5, mid - y));
                    b.line_to(Point::new(c as f32 + 0.5, mid + y));
                }
            });
            if n > 0 {
                f.stroke(&path, Stroke::default().with_width(1.0).with_color(theme::fade(theme::spectrum(), 0.75)));
            }
        }
        let x = (self.head as f64 / total * f64::from(w)) as f32;
        f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.5).with_color(theme::accent()));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &WaveState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed || cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}
