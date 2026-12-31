//! A session's page (stage 1), where a recording lands when it ends and where the project's
//! tiles and the toolbar's session counter open one: its name (renamable), when, how long in
//! time and bars, three pictures of it over one time scale to play, stop and scrub (see
//! `session_strips`) with the transport and what was captured over them at the right and a line
//! to add a to-do under them (the project's own, pointing into the recording), "export audio…" (the master to a file, see
//! `session_export`), delete, and a way back. The session unrolls into an
//! arrangement from here, edited in its own view (see `arrange_view`).
//!
//! Also here: the toolbar's list of the open project's sessions, and the sessions line of a
//! project's tile.

use crate::ui::theme::{Ruled as _, Typeset as _};
use super::sessions::SessMsg;
use super::{Message, Tangents};
use super::session_strips::{Loading, Pictures};
use crate::model::project::SessionPagePrefs;
use crate::model::sessions::{self as ss, SessionMeta};
use crate::model::jottings;
use crate::model::strips::{Across, Strip, VZoom, Z_MAX};
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use iced::widget::{Column, button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding, Task};
use soundcraft_playback::session_rec::Listening;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The id of the page's name field.
pub const NAME_ID: &str = "session-name";
/// The page's column at most.
const PAGE_W: f32 = 1240.0;
/// The page's text: its lines, its smaller ones (the notes, the export's), its title. (Larger
/// than the panels': here is room.)
const BODY: f32 = theme::TEXT_MD + 3.0;
pub const SMALL: f32 = theme::TEXT_MD + 1.0;
const TITLE: f32 = theme::TEXT_MD + 15.0;
/// The zoom slider let go twice within this resets it.
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// The tile's sessions line: this many named, the rest counted.
const TILE_NAMED: usize = 2;

/// A session's page.
pub struct Page {
    pub dir: PathBuf,
    pub meta: SessionMeta,
    pub name: String,
    pub delete_armed: bool,
    pub listening: Option<Listening>,
    /// Where the playhead rests (frames) while not playing.
    pub at: u64,
    /// A scrub paused playback: it goes on where the scrub ends.
    resume: bool,
    /// Its loop: the toolbar's switch and the area dragged in the ruler (see `session_loop`).
    pub lap: super::session_loop::Loop,
    /// Its arrangement's description, when it has one; "unroll again" pressed once.
    pub arrangement: Option<crate::model::unroll::ArrangeMeta>,
    pub unroll_armed: bool,
    /// The sound's and the session's pictures, or their making (see `session_strips`); the
    /// project's own drawn as it is now (what it was then is not kept any more).
    pub pictures: Option<Pictures>,
    pub loading: Option<Loading>,
    pub as_it_is: bool,
    /// Each strip's vertical zoom (while the page is open), and the slider last let go.
    pub zoom: [VZoom; 3],
    let_go: Option<(Strip, f32, Instant)>,
    /// The part of the recording the strips show.
    pub across: Across,
    /// Where the playhead was last put by hand (frames).
    placed: Option<u64>,
    /// The to-do being typed, whether it carries a time, and where the playhead was when the
    /// typing began.
    todo: String,
    todo_timed: bool,
    todo_from: Option<u64>,
    pub prefs: SessionPagePrefs,
    /// "export audio…" is open; what went wrong with the last one.
    pub exporting: bool,
    pub export_error: Option<String>,
    /// Its mastering chain, and whether the panel is folded (see `mastering_panel`; none: its
    /// mastering is recorded in).
    pub doc: Option<super::mastering_panel::Doc>,
    pub folded: bool,
}

impl Page {
    /// The playhead (frames).
    pub fn head(&self) -> u64 {
        self.listening.as_ref().map_or(self.at, Listening::position)
    }

    /// The time a to-do made now points at, seconds.
    fn todo_at(&self) -> f64 {
        self.placed.or(self.todo_from).unwrap_or_else(|| self.head()) as f64 / f64::from(self.meta.rate.max(1))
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
        self.close_session_page();
        self.player.stop();
        let arrangement = crate::model::unroll::ArrangeMeta::read(&dir).ok();
        self.sess.arr = None;
        self.sess.page = Some(Page {
            dir,
            name: meta.name.clone(),
            meta,
            delete_armed: false,
            listening: None,
            at: 0,
            resume: false,
            lap: super::session_loop::Loop::default(),
            arrangement,
            unroll_armed: false,
            pictures: None,
            loading: None,
            as_it_is: false,
            zoom: [VZoom::default(); 3],
            let_go: None,
            across: Across::default(),
            placed: None,
            todo: String::new(),
            todo_timed: false,
            todo_from: None,
            prefs: self.projects.store.as_ref().map(|s| s.prefs().session_page).unwrap_or_default(),
            exporting: false,
            export_error: None,
            doc: None,
            folded: false,
        });
        self.master_open();
        self.page_pictures();
    }

    pub(super) fn close_session_page(&mut self) {
        self.arr_close();
        self.master_close(true);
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
            // The arrangement view: a block picked is let go first; its own undo, its own keys.
            Message::Escape if self.sess.arr.as_ref().is_some_and(|v| v.selected.is_some()) => {
                let _ = self.arr_msg(super::arrange_view::ArrMsg::Select(None));
            }
            Message::Escape if arr => self.arr_close(),
            Message::TogglePlay if arr => {
                let _ = self.arr_msg(super::arrange_view::ArrMsg::Play);
            }
            Message::Undo if arr => self.arr_undo(true),
            Message::Redo if arr => self.arr_undo(false),
            Message::DeleteSelection if arr => {
                let _ = self.arr_msg(super::arrange_view::ArrMsg::Delete);
            }
            Message::Nudge(n) if arr => self.arr_nudge(n.steps + n.beats * 4, -i64::from(n.semitones.signum())),
            // The toolbar's loop switch and "to the start" are the view's (see `session_loop`).
            Message::ToggleLoop if arr => self.arr_loop_toggle(),
            Message::ToStart if arr => self.arr_to_start(),
            // The arrangement's own tempo (see `arrange_doc`).
            Message::TempoInput(s) if arr => self.arr_tempo_input(s),
            Message::TempoStep(d) if arr => self.arr_tempo_step(*d),
            Message::TempoDrag(dy, fine) if arr => self.arr_tempo_drag(*dy, *fine),
            Message::TempoDone | Message::TempoDragEnd if arr => self.arr_tempo_done(),
            Message::Escape if self.con_leave(super::contraption::Whose::Page) => {}
            Message::Escape => self.close_session_page(),
            Message::TogglePlay => {
                let _ = self.page_msg(SessMsg::Listen);
            }
            Message::ToggleLoop => {
                let playing = self.page_pause();
                if let Some(p) = &mut self.sess.page {
                    p.lap.on = !p.lap.on;
                }
                if playing {
                    self.listen_toggle();
                }
            }
            Message::ToStart => {
                let playing = self.page_pause();
                if let Some(p) = &mut self.sess.page {
                    p.at = p.lap.start(p.meta.frames);
                    p.placed = Some(p.at);
                }
                if playing {
                    self.listen_toggle();
                }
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
                self.master_save();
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
            SessMsg::Loop(area) => {
                if let Some(p) = &mut self.sess.page {
                    p.lap.set(area);
                }
                // (A cleared area has no drag to end.)
                if area.is_none() && self.page_pause() {
                    self.listen_toggle();
                }
            }
            SessMsg::Place(x) => {
                self.page_seek(x);
                return self.page_msg(SessMsg::SeekEnd);
            }
            // The area let go: what plays goes on round it (or to its end).
            SessMsg::LoopEnd => {
                if self.page_pause() {
                    self.listen_toggle();
                }
            }
            SessMsg::Seek(x) => self.page_seek(x),
            SessMsg::SeekEnd => {
                let resume = self.sess.page.as_mut().is_some_and(|p| std::mem::take(&mut p.resume));
                if resume {
                    self.listen_toggle();
                }
            }
            SessMsg::Style(style) => self.page_prefs(|p| {
                if p.prefs.style != style {
                    p.zoom[Strip::Sound.index()] = VZoom::default();
                }
                p.prefs.style = style;
            }),
            SessMsg::VZoom(..) | SessMsg::VZoomTo(..) | SessMsg::VZoomEnd(_) => self.page_zoom(&m),
            SessMsg::Across(to) => {
                if let Some(p) = &mut self.sess.page {
                    p.across = to;
                }
            }
            SessMsg::TodoInput(_) | SessMsg::TodoTimed | SessMsg::TodoAdd | SessMsg::TodoGo(_) => self.page_todo(m),
            SessMsg::ExportOpen => {
                if let Some(p) = &mut self.sess.page {
                    p.exporting = !p.exporting;
                    p.export_error = None;
                }
            }
            SessMsg::ExportFormat(f) => self.page_prefs(|p| {
                p.prefs.format = f;
                p.export_error = None;
            }),
            SessMsg::Export => return self.session_export_dialog(),
            SessMsg::ExportTo(to) => {
                let r = self.session_export_start(to);
                self.report(r);
            }
            SessMsg::ExportCancel => self.session_export_cancel(),
            SessMsg::Delete => self.delete_session(),
            SessMsg::Arr(m) => return self.arr_msg(m),
            SessMsg::Master(m) => return self.master_msg(m),
            SessMsg::Toggle | SessMsg::Cancel => {}
        }
        Task::none()
    }

    /// Listening stopped where it is (true: it was on).
    fn page_pause(&mut self) -> bool {
        let Some(p) = &mut self.sess.page else { return false };
        let Some(l) = p.listening.take() else { return false };
        p.at = l.position();
        true
    }

    pub(super) fn listen_toggle(&mut self) {
        let through = self.page_through();
        let listen = std::sync::Arc::clone(&self.sess.listen);
        if self.page_pause() {
            return;
        }
        let Some(p) = &mut self.sess.page else { return };
        // Round its loop area, or to that area's end (see `session_loop`).
        p.at = p.lap.begin(p.at, p.meta.frames);
        let lap = p.lap.lap(p.meta.frames);
        self.player.stop();
        let file = p.dir.join(ss::MASTER);
        let started = match &through {
            Some(t) => Listening::start_through_lap(&listen, &file, p.at, t, lap),
            None => Listening::start_lap(&listen, &file, p.at, lap),
        };
        match started {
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
        p.placed = Some(p.at);
    }

    /// The line under the strips; a to-do shown where it points.
    fn page_todo(&mut self, m: SessMsg) {
        if let SessMsg::TodoGo(id) = m {
            let Some((session, at)) = self.projects.meta.todos.iter().find(|t| t.id == id).and_then(|t| t.mixdown.clone().zip(t.at)) else { return };
            self.open_session_page(&session);
            if let Some(secs) = self.sess.page.as_ref().map(|p| p.meta.seconds.max(1e-3)) {
                self.page_seek((at / secs) as f32);
            }
            return;
        }
        let Some(p) = &mut self.sess.page else { return };
        match m {
            SessMsg::TodoInput(s) => {
                p.todo_from = if s.is_empty() { None } else { p.todo_from.or_else(|| Some(p.head())) };
                p.todo = s;
            }
            SessMsg::TodoTimed => p.todo_timed = !p.todo_timed,
            _ => {
                let (session, at) = (p.meta.id.clone(), p.todo_timed.then(|| p.todo_at()));
                let words = std::mem::take(&mut p.todo);
                p.todo_from = None;
                let mut id = None;
                self.projects.edit_jottings(|m| {
                    id = jottings::add_todo(&mut m.todos, &words, crate::model::project::now());
                    if let Some(t) = m.todos.iter_mut().find(|t| Some(t.id) == id) {
                        (t.mixdown, t.at) = (Some(session), at);
                    }
                });
                if id.is_some() {
                    self.status = Some(("to-do added".into(), Instant::now()));
                }
            }
        }
    }

    /// Upkeep: listening ends at the end of the file or of its loop area (the playhead back to
    /// the start, or the area's).
    pub(super) fn page_tick(&mut self) {
        let Some(p) = &mut self.sess.page else { return };
        if p.listening.as_ref().is_some_and(Listening::finished) {
            p.listening = None;
            p.at = p.lap.start(p.meta.frames);
        }
    }

    /// The page's kept choices changed, and written.
    fn page_prefs(&mut self, change: impl FnOnce(&mut Page)) {
        let Some(p) = &mut self.sess.page else { return };
        let was = p.prefs;
        change(p);
        let now = p.prefs;
        if now == was {
            return;
        }
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.session_page = now;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// A strip's vertical zoom: by its slider (about its middle; clicked twice, it is whole
    /// again) or the wheel over it.
    fn page_zoom(&mut self, m: &SessMsg) {
        let Some(p) = &mut self.sess.page else { return };
        match m {
            SessMsg::VZoom(s, t) => {
                let z = &mut p.zoom[s.index()];
                *z = z.zoomed(Z_MAX.powf(t.clamp(0.0, 1.0)), 0.5);
            }
            SessMsg::VZoomTo(s, z) => p.zoom[s.index()] = *z,
            SessMsg::VZoomEnd(s) => {
                let (now, z) = (Instant::now(), p.zoom[s.index()].z);
                let twice = p.let_go.is_some_and(|(l, was, at)| l == *s && (was / z - 1.0).abs() < 0.05 && now.saturating_duration_since(at) < DOUBLE_CLICK);
                if twice {
                    p.zoom[s.index()] = VZoom::default();
                }
                p.let_go = (!twice).then_some((*s, z, now));
            }
            _ => {}
        }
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
        if r.is_ok() {
            self.master_close(false);
        }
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
        let s = |m: SessMsg| Some(Message::Sess(m));
        let back = controls::action_lg(format!("back to {}", crate::ui::tile::short(&self.projects.meta.name, 40)), s(SessMsg::Close), false);
        let name = text_input("name", &p.name)
            .id(NAME_ID)
            .on_input(|t| Message::Sess(SessMsg::NameInput(t)))
            .on_submit(Message::Sess(SessMsg::NameDone))
            .ruled(TITLE, [5.0, 8.0])
            .width(Length::Fill);
        let m = &p.meta;
        let facts = format!(
            "{} · {} at {} bpm · {} {}",
            exact(m.created),
            length_text(m),
            crate::app::fmt_bpm(m.bpm),
            m.passes.max(1),
            if m.passes.max(1) == 1 { "pass" } else { "passes" }
        );
        let export = if p.exporting { "export audio" } else { "export audio…" };
        let delete = if p.delete_armed { "delete: sure?" } else { "delete" };
        let actions = row![controls::action_lg(export, s(SessMsg::ExportOpen), p.exporting), controls::action_lg(delete, s(SessMsg::Delete), false)]
            .spacing(14)
            .align_y(Alignment::Center);
        let mut actions = column![actions].spacing(14);
        if p.exporting || self.sess.export.is_some() {
            actions = actions.push(self.session_export_panel(p));
        }
        let page = column![
            back,
            column![
                row![
                    column![name, text(facts).type_size(BODY).color(theme::text_dim())].spacing(8).width(Length::FillPortion(1)),
                    column![page_transport(p), page_notes(p)].spacing(8).align_x(Alignment::End).width(Length::FillPortion(1)),
                ]
                .spacing(24)
                .align_y(Alignment::End),
                column![self.session_strips(p), page_todo_line(p)].spacing(6),
            ]
            .spacing(14),
            actions,
            self.page_arrangement(p),
        ]
        .spacing(24)
        .max_width(PAGE_W);
        let side = theme::OUTER + 24.0;
        let page = container(page).center_x(Length::Fill).padding(Padding { top: 14.0, bottom: theme::OUTER + 12.0, left: side, right: side });
        let page = theme::scroll(page).width(Length::Fill).height(Length::Fill);
        row![page, self.master_panel(p)].height(Length::Fill).into()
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
    pub(super) fn tile_sessions(&self, project: &str, grid: bool, brief: bool) -> Option<Element<'_, Message>> {
        let list = self.gallery.sessions.get(project).filter(|l| !l.is_empty())?;
        let n = list.len();
        if brief {
            let last = list.last()?;
            let chip = row![icon(Icon::Record, 11.0, theme::rec()), text(n.to_string()).type_size(CAPTION)].spacing(4).align_y(Alignment::Center);
            return Some(button(chip).padding([0, 6]).style(theme::pill).on_press(Message::Sess(SessMsg::OpenIn(project.to_string(), last.id.clone()))).into());
        }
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

/// The time and the bar (the toolbar's play button plays the master).
fn page_transport(p: &Page) -> Element<'_, Message> {
    let (m, head) = (&p.meta, p.head());
    let rate = f64::from(m.rate.max(1));
    let time = text(format!("{} / {}", ss::clock(head as f64 / rate), ss::clock(m.seconds))).type_size(theme::TEXT_MD + 7.0).color(theme::text());
    let bar = text(format!("bar {}", ss::bar_beat(head, m))).type_size(BODY).color(theme::text_dim());
    row![time, bar].spacing(16).align_y(Alignment::Center).into()
}

/// "Add a to-do": a line that shows no field until it is used, and whether it carries a time
/// (and which).
fn page_todo_line(p: &Page) -> Element<'_, Message> {
    let field = text_input("add a to-do", &p.todo)
        .on_input(|t| Message::Sess(SessMsg::TodoInput(t)))
        .on_submit(Message::Sess(SessMsg::TodoAdd))
        .ruled(theme::TEXT_MD, [4.0, 2.0])
        .width(Length::Fill);
    let line = theme::field(theme::field_h(theme::sz(theme::TEXT_MD), 4.0));
    let field = field.style(move |t, status| {
        let at_rest = matches!(status, text_input::Status::Active | text_input::Status::Hovered);
        let style = line(t, status);
        if at_rest { text_input::Style { background: iced::Color::TRANSPARENT.into(), ..style } } else { style }
    });
    let ink = if p.todo_timed { theme::text_dim() } else { theme::text_faint() };
    let on: Element<'_, Message> = if p.todo_timed { icon(Icon::Check, 9.0, ink) } else { space().width(9).height(9).into() };
    let tick = container(on).center(14).style(move |_: &iced::Theme| container::Style {
        border: iced::Border { color: theme::fade(ink, 0.6), width: 1.0, radius: 4.0.into() },
        ..container::Style::default()
    });
    let words = text(format!("at {}", ss::clock(p.todo_at()))).type_size(theme::TEXT_MD).color(ink);
    let timed = button(row![tick, words].spacing(7).align_y(Alignment::Center)).padding([2, 4]).style(theme::icon_button(false)).on_press(Message::Sess(SessMsg::TodoTimed));
    row![field, timed].spacing(16).align_y(Alignment::Center).padding(Padding { right: 22.0, ..Padding::ZERO }).into()
}

/// What was captured, and what to know about it.
fn page_notes(p: &Page) -> Element<'_, Message> {
    let m = &p.meta;
    let line = |t: String, c| text(t).type_size(SMALL).color(c).align_x(Alignment::End);
    let mut notes = Column::new().spacing(5).align_x(Alignment::End).push(line(format!("captured: {}", summary_text(m)), theme::text_dim()));
    if m.edited {
        notes = notes.push(line("edited while recording: only the audio is exact".into(), theme::error()));
    }
    match &m.mastering {
        Some(k) if k.limited => notes = notes.push(line("peaks were limited: louder than a recording holds".into(), theme::error())),
        Some(_) => {}
        None => notes = notes.push(line("its mastering is recorded in".into(), theme::text_faint())),
    }
    if m.recovered {
        notes = notes.push(line("recovered after an interruption".into(), theme::text_dim()));
    }
    if m.dropped > 0 {
        notes = notes.push(line(format!("{} ms lost to a busy disk", m.dropped * 1000 / u64::from(m.rate.max(1))), theme::error()));
    }
    if p.as_it_is {
        notes = notes.push(line("the third picture shows the project as it is now: what it was then is no longer in its history".into(), theme::text_faint()));
    }
    notes.into()
}
