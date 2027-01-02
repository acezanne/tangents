//! The project panel: what the toolbar's project name opens (it was the projects dropdown). A
//! large, calm panel about the open project in three columns:
//!
//! - **project**: its name (typed in place: the rename), its tags (type and enter adds one,
//!   × or backspace in an empty field takes the last off), its notes (a text box, written a
//!   moment after the typing stops) and a short to-do list (a box and a line each: enter adds,
//!   a click on the text edits it, enter keeps, esc leaves it as it was, an emptied one goes,
//!   × deletes; a done one dims under a hairline and sinks below the open ones). Under them its
//!   facts in a quiet line or two, its history (steps, size, trimming) and the actions.
//! - **mixdowns** and **recorded sessions**, newest first.
//! - **search** over all projects and, until something is typed, the projects related to this
//!   one (see `project_index`), as tiles; a tile opens its project.
//!
//! Tags, notes and to-dos are the project's own (see `model::jottings`): not sound, not undo
//! steps. Every other project's actions are a click away on the welcome screen.

use crate::ui::theme::{Ruled as _, Typeset as _};
use super::project_index::{self, Entry, Group, Hit, Related};
use super::{Message, Tangents};
use crate::model::jottings;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, TEXT_MD, TEXT_SM};
use iced::widget::{Column, Row, button, column, container, mouse_area, row, space, text, text_editor, text_input};
use iced::{Alignment, Element, Length, Padding};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// The notes are written this long after the typing stops.
pub const NOTES_SETTLE: Duration = Duration::from_millis(1200);
/// The panel's largest size; in a small window it takes most of it.
pub const MAX_W: f32 = 1180.0;
pub const MAX_H: f32 = 760.0;
/// Below this width the mixdowns and the search share one scrolling column.
pub const THREE_COLUMNS_W: f32 = 900.0;
/// The search's most results.
const HITS_MAX: usize = 24;

/// The search field's and the tag field's ids (focus).
pub const SEARCH_ID: &str = "project-search";
pub const TAG_ID: &str = "project-tag";
pub const TODO_ID: &str = "project-todo";
pub const TODO_EDIT_ID: &str = "project-todo-edit";

#[derive(Debug, Clone)]
pub enum PanelMsg {
    TagInput(String),
    TagAdd,
    TagRemove(String),
    Notes(text_editor::Action),
    TodoNewInput(String),
    TodoAdd,
    TodoToggle(u64),
    TodoEdit(u64),
    TodoEditInput(String),
    TodoEditDone,
    TodoDelete(u64),
    Search(String),
    /// A mixdown's file shown in the file browser (by artifact id).
    RevealMixdown(String),
    /// The project's folder shown in the file browser.
    RevealProject,
    /// Esc taken by a field (a to-do being edited goes back as it was).
    Escape,
}

/// The panel's own state (not the project's: that is in its tangents file).
#[derive(Default)]
pub struct ProjectPanel {
    pub tag_text: String,
    pub todo_text: String,
    /// The to-do being edited, and its text so far.
    pub editing: Option<(u64, String)>,
    /// The notes' text box, and the project it holds the notes of.
    pub notes: text_editor::Content,
    pub notes_of: String,
    /// Notes typed and not written yet, since.
    pub notes_typed: Option<Instant>,
    pub search: String,
    /// The projects' index, as last built, and one being built.
    pub index: Option<Arc<Vec<Entry>>>,
    building: Option<Receiver<Vec<Entry>>>,
    /// The open project's facts, read when the panel opens.
    pub facts: Option<Facts>,
}

impl std::fmt::Debug for ProjectPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectPanel").field("search", &self.search).field("editing", &self.editing).finish_non_exhaustive()
    }
}

/// The open project's facts (read-only).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub bpm: f64,
    pub key: String,
    /// "4/4".
    pub meter: String,
    pub bars: i64,
    /// Instruments (canvas and piano roll), drum tracks, audio tracks.
    pub tracks: (u16, u16, u16),
    /// The audio files it names, and how many are missing.
    pub files: usize,
    pub missing: u16,
}

impl Facts {
    /// "124 bpm · a minor · 4/4 · 8 bars".
    pub fn music(&self) -> String {
        let bpm = if self.bpm.fract().abs() < 1e-6 { format!("{:.0}", self.bpm) } else { format!("{:.1}", self.bpm) };
        let bars = if self.bars == 1 { "1 bar".to_string() } else { format!("{} bars", self.bars) };
        format!("{bpm} bpm · {} · {} · {bars}", self.key, self.meter)
    }

    /// "2 instruments · 1 drum track · 3 audio files, 1 missing".
    pub fn tracks(&self) -> String {
        let n = |k: u16, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
        let mut parts = vec![n(self.tracks.0, "instrument", "instruments"), n(self.tracks.1, "drum track", "drum tracks")];
        if self.tracks.2 > 0 {
            parts.push(n(self.tracks.2, "audio track", "audio tracks"));
        }
        if self.files > 0 {
            let files = if self.files == 1 { "1 audio file".to_string() } else { format!("{} audio files", self.files) };
            parts.push(if self.missing > 0 { format!("{files}, {} missing", self.missing) } else { files });
        }
        parts.join(" · ")
    }
}

/// The search's results, or the related projects: (project, why).
pub fn column_items(index: Option<&[Entry]>, me: &str, search: &str) -> Vec<(String, String)> {
    let Some(index) = index else { return Vec::new() };
    if search.trim().is_empty() {
        project_index::related(index, me).into_iter().map(|Related { id, why, .. }| (id, why)).collect()
    } else {
        project_index::search(index, search, HITS_MAX)
            .into_iter()
            .map(|Hit { id, group, what }| {
                let why = if group == Group::Name { "name matches".to_string() } else { what };
                (id, why)
            })
            .collect()
    }
}

impl Tangents {
    /// The panel opened: its notes the open project's, its facts read, the index (re)built off
    /// the UI thread.
    pub(super) fn project_panel_opened(&mut self) {
        let id = self.projects.meta.id.clone();
        if self.pp.notes_of != id {
            self.pp.notes = text_editor::Content::with_text(&self.projects.meta.notes);
            self.pp.notes_of = id;
            self.pp.editing = None;
        }
        self.pp.facts = Some(self.read_facts());
        self.index_build();
        // The to-dos' captures, to show as chips (see `todo_pick`).
        self.todo_load_thumbs();
    }

    fn read_facts(&self) -> Facts {
        let s = self.studio.engine.session();
        let dir = self.projects.store.as_ref().map(|st| st.dir(&self.projects.meta.id));
        let p = crate::model::preview::build(s, &self.projects.meta, dir.as_deref());
        let meter = s.tempo.meter_at_tick(0);
        Facts {
            bpm: self.studio.bpm(),
            key: p.key,
            meter: format!("{}/{}", meter.numerator, meter.denominator),
            bars: self.studio.bars(),
            tracks: (p.counts[0] + p.counts[1], p.counts[2], p.counts[3]),
            files: s.sources.len(),
            missing: p.missing,
        }
    }

    /// Builds the projects' index on a thread of its own (read only; the app is woken when it
    /// is done).
    fn index_build(&mut self) {
        let Some(store) = self.projects.store.clone() else { return };
        // A build still going is outrun (what it finds may be stale): its answer goes nowhere.
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.waker();
        let spawned = std::thread::Builder::new().name("tangents index".into()).spawn(move || {
            let _ = tx.send(project_index::build(&store));
            waker.ping();
        });
        if spawned.is_ok() {
            self.pp.building = Some(rx);
        }
    }

    /// Upkeep: the index once built; the notes written once the typing has settled.
    pub(super) fn project_panel_tick(&mut self, now: Instant) {
        if let Some(rx) = &self.pp.building {
            match rx.try_recv() {
                Ok(index) => {
                    self.pp.index = Some(Arc::new(index));
                    self.pp.building = None;
                }
                Err(TryRecvError::Disconnected) => self.pp.building = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.pp.notes_typed.is_some_and(|t| now.saturating_duration_since(t) >= NOTES_SETTLE) {
            self.pp.notes_typed = None;
            self.projects.notes_settled();
        }
    }

    /// Whether the panel still waits on something (the quick tick runs meanwhile).
    pub(crate) fn project_panel_busy(&self) -> bool {
        self.pp.building.is_some() || self.pp.notes_typed.is_some()
    }

    /// Typed notes written now (before the project is left or copied).
    pub(super) fn notes_flush(&mut self) {
        if self.pp.notes_typed.take().is_some() {
            self.projects.notes_settled();
        }
    }

    pub(super) fn project_panel_msg(&mut self, m: PanelMsg) -> iced::Task<Message> {
        let now = crate::model::project::now();
        match m {
            PanelMsg::TagInput(s) => self.pp.tag_text = s,
            PanelMsg::TagAdd => {
                let t = std::mem::take(&mut self.pp.tag_text);
                self.projects.edit_jottings(|m| {
                    jottings::add_tag(&mut m.tags, &t);
                });
            }
            PanelMsg::TagRemove(t) => self.projects.edit_jottings(|m| m.tags.retain(|x| *x != t)),
            PanelMsg::Notes(a) => {
                let edit = a.is_edit();
                self.pp.notes.perform(a);
                if edit {
                    self.projects.type_notes(self.pp.notes.text().trim_end_matches('\n').to_string());
                    self.pp.notes_typed = Some(self.last_tick.unwrap_or_else(Instant::now).max(Instant::now()));
                }
            }
            PanelMsg::TodoNewInput(s) => self.pp.todo_text = s,
            PanelMsg::TodoAdd => {
                let t = std::mem::take(&mut self.pp.todo_text);
                self.projects.edit_jottings(|m| {
                    jottings::add_todo(&mut m.todos, &t, now);
                });
            }
            PanelMsg::TodoToggle(id) => {
                let done = self.projects.meta.todos.iter().find(|t| t.id == id).is_some_and(|t| !t.done);
                self.projects.edit_jottings(|m| jottings::set_done(&mut m.todos, id, done));
                // Done (not undone): ripples (see `todo_pick`).
                if done {
                    self.todo_done_ripples();
                }
                self.todo.spot = None;
            }
            PanelMsg::TodoEdit(id) => {
                self.todo_commit();
                let text = self.projects.meta.todos.iter().find(|t| t.id == id).map(|t| t.text.clone());
                if let Some(text) = text {
                    self.pp.editing = Some((id, text));
                    return super::keys::focus_in(super::keys::MAIN_ROOT, TODO_EDIT_ID);
                }
            }
            PanelMsg::TodoEditInput(s) => {
                if let Some((_, t)) = &mut self.pp.editing {
                    *t = s;
                }
            }
            PanelMsg::TodoEditDone => self.todo_commit(),
            PanelMsg::TodoDelete(id) => {
                if self.pp.editing.as_ref().is_some_and(|(e, _)| *e == id) {
                    self.pp.editing = None;
                }
                let before = self.projects.meta.todos.clone();
                self.projects.edit_jottings(|m| m.todos.retain(|t| t.id != id));
                self.todo_files_gone(&before);
            }
            PanelMsg::Search(s) => self.pp.search = s,
            PanelMsg::RevealMixdown(id) => self.rewind_reveal(&id),
            PanelMsg::RevealProject => {
                if let Some(store) = &self.projects.store {
                    let dir = store.dir(&self.projects.meta.id);
                    let r = self.export.opener.reveal(&dir);
                    self.report(r);
                }
            }
            PanelMsg::Escape => {
                self.pp.editing = None;
                self.super_ui.renaming = None;
                self.head_name_escape();
            }
        }
        iced::Task::none()
    }

    /// The to-do being edited kept as typed (emptied: deleted).
    fn todo_commit(&mut self) {
        if let Some((id, text)) = self.pp.editing.take() {
            let before = self.projects.meta.todos.clone();
            self.projects.edit_jottings(|m| jottings::edit_todo(&mut m.todos, id, &text));
            // Emptied, it went: its capture goes too.
            self.todo_files_gone(&before);
        }
    }

    /// Whether the projects' index is still being read (the look waits for it).
    pub(crate) fn index_building(&self) -> bool {
        self.pp.building.is_some()
    }

    /// `msg=project-panel` (the look): the made-up projects (see `gallery::fixtures`), "glass
    /// arpeggios" open with tags (one shared with "harbour at dusk"), notes, three to-dos (one
    /// done), its two mixdowns and a made-up recorded session; the panel open.
    pub(super) fn look_project_panel(&mut self) -> bool {
        if super::gallery::fixtures::make(self).is_err() {
            return false;
        }
        let Some(store) = self.projects.store.clone() else { return false };
        let list = store.list();
        let find = |n: &str| list.iter().find(|m| m.name == n).cloned();
        let (Some(mut glass), Some(mut harbour)) = (find("glass arpeggios"), find("harbour at dusk")) else { return false };
        harbour.tags = vec!["bright".into(), "dub".into()];
        glass.tags = vec!["arp".into(), "bright".into(), "live set".into()];
        glass.notes = "the arp wants a sidechain from the kick.\nmaybe drop the pad in bar 5 and let the bass carry it.".into();
        let now = crate::model::project::now();
        for t in ["sidechain the arp", "bass line for the b part", "check the mixdown on the phone"] {
            jottings::add_todo(&mut glass.todos, t, now);
        }
        let first = glass.todos[0].id;
        jottings::set_done(&mut glass.todos, first, true);
        if store.write(&harbour).is_err() || store.write(&glass).is_err() {
            return false;
        }
        self.open_project(&glass.id);
        self.name_text = self.projects.meta.name.clone();
        self.gallery.welcome = None;
        let _ = self.look_session_made(true, false);
        let _ = self.update(Message::Toggle(crate::state::Popup::Projects));
        true
    }

    // ---- the view ---------------------------------------------------------------------------

    /// The panel, sized to the window (most of a small one; at most [`MAX_W`] × [`MAX_H`]).
    pub(super) fn project_panel(&self) -> Element<'_, Message> {
        let w = (self.view.window_w - 2.0 * theme::OUTER).clamp(320.0, MAX_W);
        let h = (if self.view.window_h > 0.0 { self.view.window_h } else { 800.0 } - 90.0).clamp(300.0, MAX_H);
        let inner = w - 2.0 * PAD - 2.0 * COL_GAP;
        let body: Element<'_, Message> = if w >= THREE_COLUMNS_W {
            let (lw, mw) = ((inner * 0.40).floor(), (inner * 0.30).floor());
            let rw = inner - lw - mw;
            row![
                container(self.pp_left(lw)).width(lw).height(Length::Fill),
                vrule(),
                container(self.pp_middle(mw)).width(mw).height(Length::Fill),
                vrule(),
                container(self.pp_right(rw)).width(rw).height(Length::Fill),
            ]
            .spacing(COL_GAP / 2.0)
            .into()
        } else {
            let lw = (inner * 0.5).floor();
            let rw = inner - lw;
            // Narrow: the mixdowns and the search share one scrolling column.
            row![
                container(self.pp_left(lw)).width(lw).height(Length::Fill),
                vrule(),
                container(column![self.pp_middle(rw), self.pp_right(rw)].spacing(18)).width(rw).height(Length::Fill),
            ]
            .spacing(COL_GAP / 2.0)
            .into()
        };
        crate::ui::menu::panel(container(body).padding(PAD).width(w).height(h))
    }

    /// The left column: name, tags, notes, to-dos; then the facts, the history and the actions.
    fn pp_left(&self, w: f32) -> Element<'_, Message> {
        let name = text_input("untitled", &self.name_text)
            .id(super::view::NAME_ID)
            .on_input(Message::NameInput)
            .on_submit(Message::NameDone)
            .ruled(TEXT_MD + 3.0, [6.0, 10.0]);
        // Tags: chips, then the field.
        let mut tags = Row::new().spacing(6).align_y(Alignment::Center);
        for t in &self.projects.meta.tags {
            let x = button(text("×").type_size(CAPTION).color(theme::text_faint())).padding([0, 2]).style(theme::icon_button(false)).on_press(p(PanelMsg::TagRemove(t.clone())));
            let chip = container(row![text(t.clone()).type_size(CAPTION).color(theme::text_dim()), x].spacing(3).align_y(Alignment::Center))
                .padding(Padding { top: 1.0, bottom: 1.0, left: 8.0, right: 3.0 })
                .style(chip_style);
            tags = tags.push(chip);
        }
        let tag_field = text_input(if self.projects.meta.tags.is_empty() { "add a tag" } else { "another" }, &self.pp.tag_text)
            .id(TAG_ID)
            .on_input(|s| p(PanelMsg::TagInput(s)))
            .on_submit(p(PanelMsg::TagAdd))
            .ruled(CAPTION, [3.0, 8.0])
            .width(110);
        let tags = tags.push(tag_field).wrap().vertical_spacing(6);
        let notes = text_editor(&self.pp.notes)
            .placeholder("notes: what this is, what is next…")
            .on_action(|a| p(PanelMsg::Notes(a)))
            .type_size(TEXT_SM)
            .font(theme::body())
            .padding([8, 10])
            .height(Length::Fixed(if self.view.window_h > 0.0 && self.view.window_h < 720.0 { 92.0 } else { 120.0 }))
            .style(theme::editor);
        let col = column![
            section("project"),
            name,
            tags,
            notes,
            section("to do"),
            self.pp_todos(),
            section("facts"),
            self.pp_facts(w),
            self.pp_actions(),
        ]
        .spacing(10)
        .width(w);
        theme::scroll(container(col).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(Length::Fill).into()
    }

    fn pp_todos(&self) -> Element<'_, Message> {
        let mut list = Column::new().spacing(2);
        for t in &self.projects.meta.todos {
            let check = button(container(if t.done { icon(Icon::Check, 10.0, theme::text_dim()) } else { space().width(10).height(10).into() }).center(Length::Fill))
                .width(16)
                .height(16)
                .padding(0)
                .style(check_style(t.done))
                .on_press(p(PanelMsg::TodoToggle(t.id)));
            // Where it is pressed: the ripples start there (see `todo_pick`).
            let check = crate::ui::guard::spot(check, |at| Message::Todo(super::todo_pick::TodoMsg::Spot(at)));
            let words: Element<'_, Message> = match &self.pp.editing {
                Some((id, s)) if *id == t.id => text_input("", s)
                    .id(TODO_EDIT_ID)
                    .on_input(|s| p(PanelMsg::TodoEditInput(s)))
                    .on_submit(p(PanelMsg::TodoEditDone))
                    .ruled(TEXT_SM, [2.0, 6.0])
                    .into(),
                _ => {
                    let ink = if t.done { theme::text_faint() } else { theme::text() };
                    let line = text(t.text.clone()).type_size(TEXT_SM).color(ink).wrapping(text::Wrapping::None);
                    // Done: a hairline through it.
                    let words: Element<'_, Message> = if t.done {
                        iced::widget::stack![line, container(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::text_faint()))).center_y(Length::Fill)]
                            .into()
                    } else {
                        line.into()
                    };
                    mouse_area(container(words).width(Length::Fill).clip(true)).on_press(p(PanelMsg::TodoEdit(t.id))).interaction(iced::mouse::Interaction::Text).into()
                }
            };
            let x = button(text("×").type_size(TEXT_SM).color(theme::text_faint())).padding([0, 4]).style(theme::icon_button(false)).on_press(p(PanelMsg::TodoDelete(t.id)));
            let chip = self.todo_chip(t);
            // Its time in a recorded session (one still there): a press goes there.
            let there = t.at.filter(|_| self.sess.listed.iter().any(|m| t.mixdown.as_ref() == Some(&m.id)));
            let time: Element<'_, Message> = match there {
                Some(at) => button(text(crate::model::sessions::clock(at)).type_size(CAPTION).color(theme::text_dim()))
                    .padding([0, 6])
                    .style(theme::pill)
                    .on_press(Message::Sess(super::sessions::SessMsg::TodoGo(t.id)))
                    .into(),
                None => space().width(0).into(),
            };
            list = list.push(row![check, words, time, chip, x].spacing(8).align_y(Alignment::Center).height(24));
        }
        let add = text_input("add a to-do", &self.pp.todo_text)
            .id(TODO_ID)
            .on_input(|s| p(PanelMsg::TodoNewInput(s)))
            .on_submit(p(PanelMsg::TodoAdd))
            .ruled(TEXT_SM, [3.0, 6.0]);
        list.push(row![container(text("+").type_size(TEXT_SM).color(theme::text_faint())).width(16).center_x(16), add].spacing(8).align_y(Alignment::Center)).into()
    }

    fn pp_facts(&self, w: f32) -> Element<'_, Message> {
        let m = &self.projects.meta;
        let quiet = |s: String| -> Element<'_, Message> { text(s).type_size(CAPTION).color(theme::text_dim()).width(w).into() };
        let mut col = Column::new().spacing(3);
        if let Some(f) = &self.pp.facts {
            col = col.push(quiet(f.music())).push(quiet(f.tracks()));
        }
        let now = crate::model::project::now();
        let mut when = format!(
            "made {} · changed {}",
            crate::model::project::relative_time(m.created, now),
            crate::model::project::relative_time(m.updated, now)
        );
        if let Some(b) = self.disk_size(&m.id) {
            when = format!("{when} · {}", crate::history::size_text(b));
        }
        col = col.push(quiet(when));
        if let Some(l) = &m.lineage {
            col = col.push(quiet(format!("a version of {}", l.parent_name)));
        }
        col.push(self.history_section()).into()
    }

    /// New, new version, show in finder, all projects.
    fn pp_actions(&self) -> Element<'_, Message> {
        let store = self.projects.store.is_some();
        let a = |l: &'static str, m: Message| crate::ui::controls::action(l, store.then_some(m));
        row![
            a("new project", Message::NewProject),
            a("new version", Message::CopyProject(self.projects.meta.id.clone())),
            a("export…", Message::Bundle(super::project_bundle::BundleMsg::Ask(self.projects.meta.id.clone()))),
            a("show in finder", p(PanelMsg::RevealProject)),
            a("all projects…", Message::Gallery(super::gallery::GalleryMsg::Home)),
        ]
        .spacing(6)
        .wrap()
        .vertical_spacing(6)
        .into()
    }

    /// The middle column: mixdowns, then recorded sessions, newest first.
    fn pp_middle(&self, w: f32) -> Element<'_, Message> {
        let now = crate::model::project::now();
        let mut col = Column::new().spacing(6).width(w);
        let mixdowns: Vec<_> = self.projects.meta.artifacts.iter().rev().filter(|a| a.kind == crate::model::artifacts::ArtifactKind::Mixdown).collect();
        let sessions: Vec<_> = self.sess.listed.iter().rev().collect();
        if mixdowns.is_empty() && sessions.is_empty() {
            col = col.push(section("mixdowns")).push(text("no mixdowns yet").type_size(TEXT_SM).color(theme::text_faint()));
        }
        if !mixdowns.is_empty() {
            col = col.push(section("mixdowns"));
            for a in mixdowns {
                let present = a.present();
                let mut detail = crate::model::project::relative_time(a.created, now);
                if a.seconds > 0.0 {
                    detail = format!("{detail} · {}", crate::model::sessions::clock(a.seconds));
                }
                if let Some(part) = &a.part {
                    detail = format!("{detail} · part {part}");
                }
                if !present {
                    detail = format!("{detail} · file missing");
                }
                let words = column![
                    text(crate::ui::tile::short(&a.file_name(), 34)).type_size(TEXT_SM).color(if present { theme::text() } else { theme::text_faint() }),
                    text(detail).type_size(CAPTION).color(theme::text_dim()),
                ]
                .spacing(2);
                let reveal = present.then(|| p(PanelMsg::RevealMixdown(a.id.clone())));
                let b = button(row![icon(Icon::Export, 14.0, theme::text_dim()), words].spacing(10).align_y(Alignment::Center))
                    .padding([6, 8])
                    .width(Length::Fill)
                    .style(theme::menu_item(false))
                    .on_press_maybe(reveal);
                col = col.push(b);
            }
        }
        if !sessions.is_empty() {
            col = col.push(section("recorded sessions"));
            for m in sessions {
                let detail = format!("{} · {}", crate::model::project::relative_time(m.created, now), super::session_page::length_text(m));
                let words = column![
                    text(crate::ui::tile::short(&m.name, 34)).type_size(TEXT_SM).color(theme::text()),
                    text(detail).type_size(CAPTION).color(theme::text_dim())
                ]
                .spacing(2);
                let b = button(row![icon(Icon::Record, 12.0, theme::fade(theme::rec(), 0.8)), words].spacing(10).align_y(Alignment::Center))
                    .padding([6, 8])
                    .width(Length::Fill)
                    .style(theme::menu_item(false))
                    .on_press(Message::Sess(super::sessions::SessMsg::Open(m.id.clone())));
                col = col.push(b);
            }
        }
        theme::scroll(container(col).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(Length::Fill).into()
    }

    /// The right column: the search, then related projects (or what it found) as tiles.
    fn pp_right(&self, w: f32) -> Element<'_, Message> {
        let search = text_input("search all projects", &self.pp.search)
            .id(SEARCH_ID)
            .on_input(|s| p(PanelMsg::Search(s)))
            .ruled(TEXT_SM, [6.0, 10.0]);
        let searching = !self.pp.search.trim().is_empty();
        let mut col = Column::new().spacing(10).width(w);
        let tile_w = (w - theme::SCROLL_GUTTER).max(120.0);
        let items = column_items(self.pp.index.as_deref().map(Vec::as_slice), &self.projects.meta.id, &self.pp.search);
        let quiet = |s: &'static str| text(s).type_size(TEXT_SM).color(theme::text_faint());
        if self.pp.index.is_none() {
            col = col.push(quiet(if self.projects.store.is_some() { "reading the projects…" } else { "projects are not saved in this mode" }));
        } else if items.is_empty() {
            col = col.push(quiet(if searching { "nothing found" } else { "no related projects yet" }));
        } else {
            col = col.push(section(if searching { "found" } else { "related" }));
            for (id, why) in &items {
                if let Some(t) = self.panel_tile(id, why, tile_w) {
                    col = col.push(t);
                }
            }
        }
        column![search, theme::scroll(container(col).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(Length::Fill)].spacing(12).into()
    }
}

/// A panel message as the app's.
fn p(m: PanelMsg) -> Message {
    Message::Project(m)
}

/// The panel's padding and the room between its columns.
const PAD: f32 = 18.0;
const COL_GAP: f32 = 28.0;

/// A section's label over a hairline.
fn section<'a>(s: &'a str) -> Element<'a, Message> {
    row![
        text(s).type_size(CAPTION).color(theme::text_faint()),
        container(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()))).center_y(14).width(Length::Fill)
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// A hairline between the columns.
fn vrule<'a>() -> Element<'a, Message> {
    container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line())).into()
}

fn chip_style(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(iced::Background::Color(theme::ink(10))),
        border: iced::Border { color: theme::ink(26), width: 1.0, radius: 9.0.into() },
        ..container::Style::default()
    }
}

fn check_style(done: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(iced::Background::Color(if done { theme::ink(14) } else { iced::Color::TRANSPARENT })),
            border: iced::Border { color: if hot { theme::accent() } else { theme::ink(70) }, width: 1.0, radius: 4.0.into() },
            ..button::Style::default()
        }
    }
}

#[cfg(test)]
mod tests;
