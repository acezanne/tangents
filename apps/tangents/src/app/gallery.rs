//! The projects as tiles: in the projects dropdown (a list of rows, the newest first, filtered
//! as you type) and on the welcome screen at start (a grid of the recent ones, the newest
//! highlighted; arrows move, enter opens). Each tile is drawn from the project's preview (see
//! `model::preview`): the saved one, else one computed from its files off the UI thread and
//! kept for the run.
//!
//! Versions of a project (see `model::family`) are grouped: the family's most recently changed
//! version stands for it, drawn as a stack; "e" (the welcome screen), → and ← (the dropdown, its
//! filter empty) or its "versions" chip show the others after it in tree order, each tile with
//! the family's tree drawn small and its own place in it lit.

use crate::ui::theme::{Ruled as _, Typeset as _};
use super::{Message, Tangents};
use crate::model::family::{self, Family};
use crate::model::preview::{self, Preview};
use crate::model::project::{self, Listed};
use crate::ui::backdrop::Backdrop;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use crate::ui::tile::{self, Face, Thumb};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Column, Row, button, canvas, column, container, mouse_area, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length, Padding, Task};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub mod entry;
pub mod fixtures;
pub mod mark;
pub mod sway;

/// The rename field on a tile.
pub const RENAME_ID: &str = "project-rename";
/// The welcome screen shows this many recent projects ("all projects…" shows the rest).
pub const RECENT: usize = 12;
const GAP: f32 = 18.0;
/// A grid tile's height, about (for placing the grid).
const TILE_H: f32 = tile::GRID_H;

/// The ground an unfolded family's cells share: a faint fill, rounded only where the family's
/// run of cells starts and ends in the row.
fn family_ground(left: bool, right: bool) -> container::Style {
    let r = 14.0;
    container::Style {
        background: Some(iced::Background::Color(theme::ink(7))),
        border: iced::Border {
            radius: iced::border::Radius {
                top_left: if left { 0.0 } else { r },
                bottom_left: if left { 0.0 } else { r },
                top_right: if right { 0.0 } else { r },
                bottom_right: if right { 0.0 } else { r },
            },
            ..iced::Border::default()
        },
        ..container::Style::default()
    }
}

/// The welcome page's texts, against the rest of the app's: what 115 % was where 105 % was the
/// base.
pub const WELCOME_TEXT: f32 = 115.0 / 105.0;

/// The new project's tile: its plus, and how far under the middle its name is centred.
const PLUS: f32 = 40.0;
const PLUS_ID: &str = "welcome.plus";
const NEW_NAME_AT: f32 = 25.0;

/// The welcome grid's page padding at each side.
const PAGE_X: f32 = 40.0;

/// How many tiles the welcome grid has across in `w` points, the entries' column included (each
/// has half the gap at either side).
fn grid_cols(w: f32) -> usize {
    ((w / (tile::TILE_W + GAP)).floor() as usize).clamp(2, 5)
}

/// The right edge of the welcome grid's tiles, from the window's left, in a window `w` wide (the
/// grid is centred in it).
pub(super) fn grid_right(w: f32) -> f32 {
    let cols = grid_cols(w - 2.0 * PAGE_X) as f32;
    (w + cols * (tile::TILE_W + GAP) - GAP) / 2.0
}

/// The height of the line of keys at the foot (its padding under it included).
const FOOT_H: f32 = 46.0;

/// The project standing for family `fam` in `listed` (newest first): its newest version.
fn cells_first_of(listed: &[Listed], fam: &str) -> Option<String> {
    listed.iter().find_map(|l| match l {
        Listed::Project(m) if m.family() == fam => Some(m.id.clone()),
        _ => None,
    })
}

/// A tile's menu button: three dots (a chevron this small reads as something else).
fn more_button<'a>(on: Option<Message>) -> Element<'a, Message> {
    iced::widget::button(container(text("•••").type_size(7).color(theme::text_dim())).center(Length::Fill))
        .width(24)
        .height(18)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press_maybe(on)
        .into()
}

/// The welcome screen's line above the tiles (on the first run, its welcome).
fn heading<'a>(first_run: bool, all: bool, total: usize) -> Element<'a, Message> {
    if first_run {
        column![
            text("welcome. tangents keeps your projects here.").type_size(TEXT_SM + 2.0).font(theme::heading()).color(theme::text()),
            text("press enter to start the first one.").type_size(TEXT_SM).color(theme::text_dim())
        ]
        .spacing(6)
        .into()
    } else {
        row![
            text(if all { "all projects" } else { "recent projects" }).type_size(TEXT_SM).font(theme::heading()).color(theme::text_dim()),
            text(total.to_string()).type_size(TEXT_SM).color(theme::text_faint())
        ]
        .spacing(8)
        .into()
    }
}

#[derive(Debug, Clone)]
pub enum GalleryMsg {
    /// Open the project (from a tile or the keyboard).
    Open(String),
    /// The new-project cell.
    New,
    /// The keyboard's highlight, by cell.
    Focus(usize),
    /// The keyboard's highlight on the piano room's tile (the first column's, see `entry`).
    FocusRoom,
    Filter(String),
    /// A tile's menu (right click or its "…"), or none.
    Menu(Option<String>),
    Rename(String),
    RenameInput(String),
    RenameDone,
    /// The welcome screen with every project (from the dropdown).
    All,
    /// Back to the open project (esc, when one was open in this run).
    Close,
    /// Show or fold the versions of a family (by family id).
    Versions(String),
    /// A wordmark handle dragged (see `mark`).
    Bend(crate::ui::wordmark::Moved),
    /// The wordmark's shape back to rest (a double click on it).
    Unbend,
    /// The toolbar's way-back dot (see `lead`): back to the welcome screen, the project kept open behind it
    /// ("back" returns to it), as the projects' "all projects" did.
    Home,
    /// The wordmark's gradient moves on (a tick while the welcome screen shows).
    Glow(std::time::Instant),
    /// The wave behind the wordmark sways on (see `sway`).
    Sway(std::time::Instant),
}

/// A cell of the gallery: the new project, or a listed project.
#[derive(Debug, Clone, PartialEq)]
pub enum Slot {
    New,
    Project(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Welcome {
    /// Every project, not only the recent ones.
    pub all: bool,
    /// A project was open in this run: esc goes back to it.
    pub back: bool,
}

type Done = Arc<Mutex<Vec<(String, Result<Preview, String>, u64)>>>;

#[derive(Default)]
pub struct Gallery {
    pub listed: Vec<Listed>,
    previews: HashMap<String, Arc<Preview>>,
    sizes: HashMap<String, u64>,
    /// Previews being made off the UI thread, and the ones that could not be.
    asked: HashSet<String>,
    failed: HashMap<String, String>,
    done: Done,
    /// The keyboard's highlight: a cell index (unless on the piano room's tile).
    pub focus: usize,
    /// The highlight is on the piano room's tile, before the cells (see `entry`).
    pub entry: bool,
    pub filter: String,
    pub welcome: Option<Welcome>,
    pub menu: Option<String>,
    pub renaming: Option<(String, String)>,
    /// The welcome grid's columns, as last laid out.
    cols: Cell<usize>,
    /// The families of the listed projects, by family id, and the ones whose versions show.
    pub families: HashMap<String, Family>,
    pub expanded: HashSet<String>,
    /// The wordmark as bent by its handles, and its gradient's phase (see `mark`).
    pub mark: mark::Mark,
    /// The made-up wave behind the wordmark (see `sway`).
    pub sway: sway::Sway,
    /// Each listed project's sessions (see `model::sessions`), oldest first.
    pub sessions: HashMap<String, Vec<crate::model::sessions::SessionMeta>>,
}

impl Gallery {
    pub fn preview(&self, id: &str) -> Option<&Preview> {
        self.previews.get(id).map(Arc::as_ref)
    }
}

/// Lowercase containment of every word of `filter` in `name`.
pub fn matches(name: &str, filter: &str) -> bool {
    let name = name.to_lowercase();
    filter.split_whitespace().all(|w| name.contains(&w.to_lowercase()))
}

/// The highlight after `key` in a grid of `n` cells, `cols` across: across rows by left and
/// right, by a row by up and down (to the last cell from a short last row), home and end, tab
/// and shift tab round. None: not a moving key.
pub fn moved(at: usize, n: usize, cols: usize, key: &Key, shift: bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let cols = cols.max(1);
    let last = n - 1;
    let at = at.min(last);
    Some(match key {
        Key::Named(Named::ArrowRight) => (at + 1).min(last),
        Key::Named(Named::ArrowLeft) => at.saturating_sub(1),
        Key::Named(Named::ArrowDown) if at + cols <= last => at + cols,
        // Down from the row above a short last row: its last cell.
        Key::Named(Named::ArrowDown) if at / cols < last / cols => last,
        Key::Named(Named::ArrowDown) => at,
        Key::Named(Named::ArrowUp) => at.checked_sub(cols).unwrap_or(at),
        Key::Named(Named::Home) => 0,
        Key::Named(Named::End) => last,
        Key::Named(Named::Tab) if shift => (at + last) % n,
        Key::Named(Named::Tab) => (at + 1) % n,
        _ => return None,
    })
}

/// "124 bpm".
fn bpm_text(bpm: f64) -> String {
    if bpm.fract().abs() < 1e-6 { format!("{bpm:.0} bpm") } else { format!("{bpm:.1} bpm") }
}

/// "a minor · 8 bars".
fn facts(m: &project::ProjectFile, p: Option<&Preview>) -> String {
    let bars = format!("{} {}", m.bars, if m.bars == 1 { "bar" } else { "bars" });
    match p {
        Some(p) => format!("{} · {bars}", p.key),
        None => bars,
    }
}

/// The exact time of unix second `ts`, in the machine's time zone.
fn exact(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map_or_else(String::new, |d| d.with_timezone(&chrono::Local).format("%-d %b %Y, %H:%M").to_string().to_lowercase())
}

fn size_text(bytes: u64) -> String {
    crate::history::size_text(bytes)
}

impl Tangents {
    /// Lists the projects again (on opening the dropdown or the welcome screen, and after a
    /// change to the list), and asks for the previews that are not there yet.
    pub(super) fn gallery_refresh(&mut self) {
        let Some(store) = self.projects.store.clone() else {
            self.gallery.listed.clear();
            return;
        };
        self.gallery.listed = store.entries();
        self.gallery.families = family::families(self.gallery.listed.iter().filter_map(|l| match l {
            Listed::Project(m) => Some(m.as_ref()),
            Listed::Damaged { .. } => None,
        }));
        let ids: Vec<String> = self.gallery.listed.iter().filter(|l| matches!(l, Listed::Project(_))).map(|l| l.id().to_string()).collect();
        let live = self.sess.live.as_ref().map(|l| (l.meta.project.clone(), l.meta.id.clone()));
        self.gallery.sessions = ids
            .iter()
            .map(|id| {
                let skip = live.as_ref().filter(|l| &l.0 == id).map(|l| l.1.as_str());
                (id.clone(), crate::model::sessions::list(&store.dir(id), skip))
            })
            .filter(|(_, l)| !l.is_empty())
            .collect();
        let mut wanted = Vec::new();
        for id in ids {
            // The open project's saved picture may be older than what is on the screen: it is
            // made again on each save, so read it fresh.
            if (!self.gallery.previews.contains_key(&id) || id == self.projects.meta.id)
                && let Some(p) = preview::read(&store, &id)
            {
                self.gallery.previews.insert(id.clone(), Arc::new(p));
            }
            if (!self.gallery.previews.contains_key(&id) || !self.gallery.sizes.contains_key(&id)) && !self.gallery.asked.contains(&id) {
                wanted.push(id);
            }
        }
        if wanted.is_empty() {
            return;
        }
        self.gallery.asked.extend(wanted.iter().cloned());
        let done = Arc::clone(&self.gallery.done);
        let have: HashSet<String> = wanted.iter().filter(|id| self.gallery.previews.contains_key(*id)).cloned().collect();
        let job = move || {
            for id in wanted {
                let p = if have.contains(&id) { Err(String::new()) } else { preview::compute(&store, &id) };
                let size = preview::disk_size(&store, &id);
                if let Ok(mut d) = done.lock() {
                    d.push((id, p, size));
                }
            }
        };
        if cfg!(test) || crate::isolation::on() {
            // Tests and the look-only instance want a settled picture at once.
            job();
            self.gallery_poll();
        } else if let Err(e) = std::thread::Builder::new().name("tangents-previews".into()).spawn(job) {
            crate::applog::line(&format!("previews: {e}"));
        }
    }

    /// Takes the previews made off the UI thread.
    pub(super) fn gallery_poll(&mut self) {
        let Ok(mut d) = self.gallery.done.try_lock() else { return };
        for (id, p, size) in d.drain(..) {
            match p {
                Ok(p) => {
                    self.gallery.previews.insert(id.clone(), Arc::new(p));
                }
                Err(e) if !e.is_empty() => {
                    self.gallery.failed.insert(id.clone(), e);
                }
                Err(_) => {}
            }
            self.gallery.sizes.insert(id, size);
        }
    }

    /// The cells shown now: the new project first, then the projects (filtered in the
    /// dropdown; the recent ones on the welcome screen unless all are asked for).
    pub(super) fn gallery_cells(&self) -> Vec<Slot> {
        let mut out = vec![Slot::New];
        let welcome = self.gallery.welcome;
        let max = if welcome.is_some_and(|w| !w.all) { RECENT } else { usize::MAX };
        let filter = if welcome.is_some() { "" } else { self.gallery.filter.as_str() };
        if !filter.trim().is_empty() {
            // Filtered: every match, versions or not.
            out.extend(self.gallery.listed.iter().filter(|l| matches(l.name(), filter)).take(max).map(|l| Slot::Project(l.id().to_string())));
            return out;
        }
        // A family once, where its newest version is (the list is newest first); its other
        // versions after it when shown.
        let mut seen = HashSet::new();
        let mut shown = 0;
        for l in &self.gallery.listed {
            if shown >= max {
                break;
            }
            let fam = match l {
                Listed::Project(m) => m.family(),
                Listed::Damaged { id, .. } => id.as_str(),
            };
            if !seen.insert(fam) {
                continue;
            }
            shown += 1;
            out.push(Slot::Project(l.id().to_string()));
            if let Some(f) = self.gallery.families.get(fam).filter(|f| f.len() > 1 && self.gallery.expanded.contains(fam)) {
                out.extend(f.nodes.iter().filter(|n| n.id != l.id()).map(|n| Slot::Project(n.id.clone())));
            }
        }
        out
    }

    /// For each cell, the family it belongs to when that family is unfolded.
    fn unfolded_families(&self, cells: &[Slot]) -> Vec<Option<String>> {
        cells
            .iter()
            .map(|c| match c {
                Slot::Project(id) => self.family_of(id).filter(|f| self.gallery.expanded.contains(&f.id)).map(|f| f.id.clone()),
                Slot::New => None,
            })
            .collect()
    }

    /// The family of listed project `id`, when it has other versions.
    fn family_of(&self, id: &str) -> Option<&Family> {
        let fam = self.gallery.listed.iter().find_map(|l| match l {
            Listed::Project(m) if m.id == id => Some(m.family()),
            _ => None,
        })?;
        self.gallery.families.get(fam).filter(|f| f.len() > 1)
    }

    /// Shows or folds the versions of family `fam`, the highlight staying on its project.
    fn toggle_versions(&mut self, fam: &str) {
        let at = self.gallery_cells().get(self.gallery.focus).cloned();
        if !self.gallery.expanded.remove(fam) {
            self.gallery.expanded.insert(fam.to_string());
        }
        let cells = self.gallery_cells();
        // Folded away: the highlight goes to the family's project still shown.
        let leader = self.gallery.families.get(fam).and_then(|f| cells.iter().position(|c| matches!(c, Slot::Project(id) if f.index(id).is_some())));
        self.gallery.focus = at.and_then(|a| cells.iter().position(|c| *c == a)).or(leader).unwrap_or(0);
    }

    /// The family of the highlighted cell's project.
    fn focused_family(&self) -> Option<String> {
        match self.gallery_cells().get(self.gallery.focus)? {
            Slot::Project(id) => self.family_of(id).map(|f| f.id.clone()),
            Slot::New => None,
        }
    }

    /// The welcome screen at start: nothing is open (a placeholder project that is not saved);
    /// the newest project is highlighted.
    pub(super) fn show_welcome(&mut self, back: bool) {
        self.view.popup = None;
        self.gallery.welcome = Some(Welcome { all: false, back });
        self.gallery.entry = false;
        self.gallery.menu = None;
        self.gallery.renaming = None;
        self.gallery_refresh();
        self.gallery.focus = usize::from(self.gallery.listed.iter().any(|l| matches!(l, Listed::Project(_))));
        if self.gallery.focus == 1 {
            // The newest that can be opened.
            let cells = self.gallery_cells();
            if let Some(i) = cells
                .iter()
                .position(|c| matches!(c, Slot::Project(id) if self.gallery.listed.iter().any(|l| l.id() == id && matches!(l, Listed::Project(_)))))
            {
                self.gallery.focus = i;
            }
        }
    }

    /// The welcome screen as at start: the open project saved and left for a stand-in.
    pub(super) fn welcome_as_at_start(&mut self) {
        let r = self.projects.autosave(&mut self.studio, std::time::Instant::now(), true);
        self.report(r.map(|_| ()));
        let (studio, projects, _) = super::projects::Projects::placeholder(self.projects.store.take());
        self.install(studio, projects);
        self.show_welcome(false);
    }

    pub(super) fn gallery_msg(&mut self, m: GalleryMsg) -> Task<Message> {
        match m {
            GalleryMsg::Open(id) => return self.gallery_open(&id),
            GalleryMsg::New => self.gallery_new(),
            GalleryMsg::Focus(i) => {
                self.gallery.focus = i;
                self.gallery.entry = false;
            }
            GalleryMsg::FocusRoom => self.gallery.entry = true,
            GalleryMsg::Filter(f) => {
                self.gallery.filter = f;
                // The best match: the first project.
                self.gallery.focus = usize::from(self.gallery_cells().len() > 1);
            }
            GalleryMsg::Menu(id) => {
                self.delete_armed = None;
                self.gallery.menu = id;
            }
            GalleryMsg::Rename(id) => {
                self.gallery.menu = None;
                let name = self.gallery.listed.iter().find(|l| l.id() == id).map(|l| l.name().to_string()).unwrap_or_default();
                self.gallery.renaming = Some((id, name));
                return super::keys::focus_in(super::keys::MAIN_ROOT, RENAME_ID);
            }
            GalleryMsg::RenameInput(s) => {
                if let Some((_, name)) = &mut self.gallery.renaming {
                    *name = s;
                }
            }
            GalleryMsg::RenameDone => self.rename_done(),
            GalleryMsg::All => self.show_welcome_all(),
            GalleryMsg::Close => {
                if self.gallery.welcome.is_some_and(|w| w.back) {
                    self.gallery.welcome = None;
                }
            }
            GalleryMsg::Versions(fam) => {
                self.gallery.menu = None;
                self.toggle_versions(&fam);
            }
            GalleryMsg::Bend(m) => self.gallery.mark.bend(m),
            GalleryMsg::Unbend => self.gallery.mark.reset(),
            GalleryMsg::Home => {
                let back = !self.projects.placeholder;
                self.show_welcome(back);
            }
            GalleryMsg::Glow(now) => self.gallery.mark.glow(now),
            GalleryMsg::Sway(now) => self.gallery.sway.tick(now),
        }
        Task::none()
    }

    fn show_welcome_all(&mut self) {
        let back = !self.projects.placeholder;
        self.show_welcome(back);
        self.gallery.welcome = Some(Welcome { all: true, back });
    }

    fn rename_done(&mut self) {
        let Some((id, name)) = self.gallery.renaming.take() else { return };
        let name = name.trim();
        let name = if name.is_empty() { "untitled" } else { name };
        if id == self.projects.meta.id {
            self.name_text = name.to_string();
            self.projects.rename(name);
        } else if let Some(store) = &self.projects.store {
            let r = store.read(&id).and_then(|mut m| {
                m.name = name.to_string();
                store.write(&m)
            });
            self.report(r);
        }
        self.gallery_refresh();
    }

    fn gallery_open(&mut self, id: &str) -> Task<Message> {
        if let Some(Listed::Damaged { reason, .. }) = self.gallery.listed.iter().find(|l| l.id() == id) {
            self.report(Err(format!("that project cannot be opened: {reason}")));
            return Task::none();
        }
        self.gallery.menu = None;
        // The welcome screen's stand-in is never saved: leaving it costs nothing.
        let _ = self.edit(Message::OpenProject(id.to_string()));
        if self.projects.meta.id == id {
            self.gallery.welcome = None;
        }
        Task::none()
    }

    /// The new-project cell (on the welcome screen at start the stand-in, never saved, makes way
    /// for it as any project would).
    pub(super) fn gallery_new(&mut self) {
        self.gallery.menu = None;
        let _ = self.edit(Message::NewProject);
        self.gallery.welcome = None;
    }

    /// A key on the welcome screen. Every key stops here: nothing else acts behind it.
    pub(super) fn welcome_key(&mut self, e: &keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = e else { return Task::none() };
        // Settings open over it: esc closes them, back to the welcome screen.
        if self.view.popup.is_some() && key == &Key::Named(Named::Escape) {
            self.view.popup = None;
            return Task::none();
        }
        if self.gallery.renaming.is_some() {
            if key == &Key::Named(Named::Escape) {
                self.gallery.renaming = None;
            }
            return Task::none();
        }
        let cells = self.gallery_cells();
        if let Some(task) = self.entry_key(key, modifiers.shift(), cells.len()) {
            return task;
        }
        if let Some(to) = moved(self.gallery.focus, cells.len(), self.gallery.cols.get(), key, modifiers.shift()) {
            self.gallery.focus = to;
            self.gallery.menu = None;
            self.delete_armed = None;
            return Task::none();
        }
        let focused = cells.get(self.gallery.focus).cloned();
        let latin = key.to_latin(keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified)).map(|c| c.to_ascii_lowercase());
        match (key, latin, focused) {
            (Key::Named(Named::Enter | Named::Space), _, Some(Slot::New)) => self.gallery_new(),
            (Key::Named(Named::Enter | Named::Space), _, Some(Slot::Project(id))) => {
                if self.delete_armed.as_deref() == Some(id.as_str()) {
                    let _ = self.edit(Message::DeleteProject(id));
                    self.after_delete();
                } else {
                    return self.gallery_open(&id);
                }
            }
            (Key::Named(Named::Escape), ..) => {
                if self.gallery.menu.take().is_none() && self.delete_armed.take().is_none() {
                    return self.gallery_msg(GalleryMsg::Close);
                }
            }
            (_, Some('n'), _) => self.gallery_new(),
            (Key::Named(Named::Delete | Named::Backspace), _, Some(Slot::Project(id))) => {
                let _ = self.edit(Message::DeleteProject(id));
                self.after_delete();
            }
            (_, Some('d'), Some(Slot::Project(id))) if modifiers.command() => return self.edit(Message::CopyProject(id)),
            (_, Some('r'), Some(Slot::Project(id))) => return self.gallery_msg(GalleryMsg::Rename(id)),
            (_, Some('e'), Some(Slot::Project(_))) => {
                if let Some(fam) = self.focused_family() {
                    self.toggle_versions(&fam);
                }
            }
            _ => {}
        }
        Task::none()
    }

    /// The keys that reach or leave the piano room's tile (before the cells): left from the
    /// first cell, tab round past it; on it, right and tab go to the first cell, shift tab to
    /// the last, enter or space opens the room. None: a key for the cells.
    fn entry_key(&mut self, key: &Key, shift: bool, n: usize) -> Option<Task<Message>> {
        let last = n.saturating_sub(1);
        let to_cell = |a: &mut Self, i: usize| {
            a.gallery.entry = false;
            a.gallery.focus = i;
            Some(Task::none())
        };
        if self.gallery.entry {
            return match key {
                Key::Named(Named::Enter | Named::Space) => Some(self.room_msg(super::piano_room::RoomMsg::Enter)),
                Key::Named(Named::ArrowRight) => to_cell(self, 0),
                Key::Named(Named::Tab) if shift => to_cell(self, last),
                Key::Named(Named::Tab) => to_cell(self, 0),
                Key::Named(Named::End) => to_cell(self, last),
                Key::Named(Named::ArrowLeft | Named::ArrowUp | Named::ArrowDown | Named::Home) => Some(Task::none()),
                _ => None,
            };
        }
        let at = self.gallery.focus.min(last);
        let into = match key {
            Key::Named(Named::ArrowLeft) => at == 0,
            Key::Named(Named::Tab) if shift => at == 0,
            Key::Named(Named::Tab) => at == last,
            _ => false,
        };
        into.then(|| {
            self.gallery.entry = true;
            self.gallery.menu = None;
            self.delete_armed = None;
            Task::none()
        })
    }

    /// After a delete key: a second press deleted it (the list shrinks), the first armed it.
    fn after_delete(&mut self) {
        if self.delete_armed.is_none() {
            self.gallery_refresh();
            let n = self.gallery_cells().len();
            self.gallery.focus = self.gallery.focus.min(n.saturating_sub(1));
        }
    }

    /// A tile's face.
    fn face(&self, l: &Listed) -> Face {
        let now = project::now();
        match l {
            Listed::Project(m) => {
                let p = self.gallery.preview(&m.id);
                let missing = p.map_or(0, |p| p.missing);
                Face {
                    name: m.name.clone(),
                    bpm: Some(bpm_text(m.bpm)),
                    facts: facts(m, p),
                    when: project::relative_time(m.updated, now),
                    counts: p.map_or([0; 4], |p| p.counts),
                    artifacts: u16::try_from(m.artifacts.len()).unwrap_or(u16::MAX),
                    warning: (missing > 0)
                        .then(|| if missing == 1 { "1 audio file missing".to_string() } else { format!("{missing} audio files missing") }),
                    damaged: false,
                    current: m.id == self.projects.meta.id && !self.projects.placeholder,
                }
            }
            Listed::Damaged { reason, updated, .. } => Face {
                name: "unreadable project".into(),
                bpm: None,
                facts: "cannot be opened".into(),
                when: project::relative_time(*updated, now),
                counts: [0; 4],
                artifacts: 0,
                warning: Some(reason.clone()),
                damaged: true,
                current: false,
            },
        }
    }

    /// The tooltip of a tile: the exact time, the length in time, the size on disk, history, the
    /// files made from it ("2 mixdowns").
    fn tile_tip(&self, l: &Listed) -> String {
        match l {
            Listed::Project(m) => {
                let mut lines = vec![format!("edited {}", exact(m.updated))];
                if let Some(p) = self.gallery.preview(&m.id) {
                    let secs = f64::from(p.bars) * f64::from(p.beats_per_bar) * 60.0 / m.bpm.max(1.0);
                    lines.push(format!("{}:{:02} long", (secs / 60.0) as u64, (secs % 60.0).round() as u64));
                }
                if let Some(b) = self.gallery.sizes.get(&m.id) {
                    lines.push(format!("{} on disk", size_text(*b)));
                }
                if m.history_bytes > 0 {
                    lines.push(format!("history {}", size_text(m.history_bytes)));
                }
                if !m.artifacts.is_empty() {
                    lines.push(crate::model::artifacts::summary(&m.artifacts));
                }
                if let Some(l) = &m.lineage {
                    lines.push(format!("version of {}, made {}", self.parent_name(l), exact(l.forked)));
                }
                if let Some(f) = self.family_of(&m.id) {
                    lines.push(format!("{} versions in its family", f.len()));
                }
                if let Some(e) = self.gallery.failed.get(&m.id) {
                    lines.push(format!("no picture: {e}"));
                }
                lines.join("\n")
            }
            Listed::Damaged { id, reason, .. } => format!("cannot be opened: {reason}\nfolder {id}"),
        }
    }

    /// The name of `l`'s parent as it is now (renamed: the new name), or as it was when the
    /// version was made, "(deleted)", when it is gone.
    fn parent_name(&self, l: &project::Lineage) -> String {
        match self.gallery.listed.iter().find(|x| x.id() == l.parent) {
            Some(Listed::Project(m)) => m.name.clone(),
            Some(Listed::Damaged { .. }) => l.parent_name.clone(),
            None => format!("{} (deleted)", l.parent_name),
        }
    }

    /// Whether `l`'s tile stands for its family (the versions folded under it).
    fn stands_for_family(&self, l: &Listed) -> bool {
        let Listed::Project(m) = l else { return false };
        self.family_of(&m.id).is_some_and(|f| cells_first_of(&self.gallery.listed, &f.id).as_deref() == Some(m.id.as_str()))
    }

    /// A tile's line of lineage: the family's tree drawn small with this version lit, where it
    /// came from, and (on the tile standing for the family) its versions to show or fold. On a
    /// grid tile an empty line when there is none, so the tiles line up.
    fn lineage_line(&self, l: &Listed, grid: bool) -> Option<Element<'_, Message>> {
        let Listed::Project(m) = l else { return None };
        let fam = self.family_of(&m.id);
        if fam.is_none() && m.lineage.is_none() {
            return None;
        }
        let mut r = Row::new().spacing(6).align_y(Alignment::Center).height(tile::GLYPH_H);
        if let Some(f) = fam {
            let nodes = f.nodes.iter().map(|n| (n.depth, n.parent)).collect();
            r = r.push(tile::FamilyGlyph { nodes, lit: f.index(&m.id).unwrap_or(0) }.view());
        }
        let stands = self.stands_for_family(l);
        let words = match (&m.lineage, fam) {
            // Beside the family's chip, the time is left to the tooltip.
            (Some(l), _) if stands => format!("from {}", self.parent_name(l)),
            (Some(l), _) => format!("from {} · {}", self.parent_name(l), project::relative_time(l.forked, project::now())),
            (None, Some(f)) => format!("first of {} versions", f.len()),
            (None, None) => String::new(),
        };
        let max = match (grid, stands) {
            (true, true) => 22,
            (true, false) => 36,
            (false, _) => 40,
        };
        r = r.push(text(tile::short(&words, max)).type_size(CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None));
        // The family's chip, on the tile standing for it.
        if let (Some(f), true) = (fam, stands) {
            let open = self.gallery.expanded.contains(&f.id);
            let label = if open { "fold".to_string() } else { format!("{} versions", f.len()) };
            let chip =
                button(text(label).type_size(CAPTION)).padding([0, 6]).style(theme::pill).on_press(Message::Gallery(GalleryMsg::Versions(f.id.clone())));
            r = r.push(space().width(Length::Fill)).push(chip);
        }
        Some(r.into())
    }

    /// A project's size on disk, as last measured (see `gallery_refresh`).
    pub(super) fn disk_size(&self, id: &str) -> Option<u64> {
        self.gallery.sizes.get(id).copied()
    }

    /// A project as a tile in the project panel's column, `w` wide (see `project_panel`): the
    /// welcome screen's tile (its picture, its words) with one line saying why it is there; a
    /// press opens it. None when it is not listed.
    pub(super) fn panel_tile(&self, id: &str, why: &str, w: f32) -> Option<Element<'_, Message>> {
        let l = self.gallery.listed.iter().find(|l| l.id() == id)?;
        let face = self.face(l);
        let thumb_w = (w - 18.0).max(40.0);
        let thumb_h = (thumb_w * tile::CARD_THUMB.height / tile::CARD_THUMB.width).round().min(tile::CARD_THUMB.height);
        let pic = container(canvas(Thumb { preview: self.gallery.preview(id), dim: face.damaged, by_note: self.look.prefs.note_colours.by_note(), ..Thumb::default() }).width(thumb_w).height(thumb_h))
            .style(|_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(theme::grid_field())),
                border: iced::Border { color: theme::ink(14), width: 1.0, radius: 6.0.into() },
                ..container::Style::default()
            })
            .clip(true);
        let why = text(tile::short(why, 40)).type_size(CAPTION).color(theme::accent()).wrapping(text::Wrapping::None);
        let words = tile::words(&face, 30, Some(why.into()));
        let open = (!face.damaged).then(|| Message::Gallery(GalleryMsg::Open(id.to_string())));
        Some(button(column![pic, words].spacing(8)).padding(9).width(w).style(tile::frame(false, face.current)).on_press_maybe(open).into())
    }

    /// A tile's menu: open, new version, versions, rename, delete (each also by the keyboard).
    fn tile_menu(&self, id: &str, damaged: bool) -> Element<'_, Message> {
        let g = |m: GalleryMsg| Message::Gallery(m);
        let current = id == self.projects.meta.id && !self.projects.placeholder;
        let armed = self.delete_armed.as_deref() == Some(id);
        let mut items = Vec::new();
        if !damaged {
            items.push(menu::item("open  ⏎", g(GalleryMsg::Open(id.to_string())), false));
            items.push(menu::item("new version  ⌘d", Message::CopyProject(id.to_string()), false));
            if let Some(f) = self.family_of(id) {
                let open = self.gallery.expanded.contains(&f.id);
                items.push(menu::item(if open { "fold versions  e" } else { "show versions  e" }, g(GalleryMsg::Versions(f.id.clone())), false));
            }
            // A version of the open project: its tracks can come over.
            let open = &self.projects.meta;
            if !current && !self.projects.placeholder && self.family_of(id).is_some_and(|f| f.id == open.family()) {
                items.push(menu::item("bring tracks into the open project…", Message::Bring(super::bring::BringMsg::From(id.to_string())), false));
            }
            items.push(menu::item("rename  r", g(GalleryMsg::Rename(id.to_string())), false));
        }
        if !current {
            items.push(menu::item(if armed { "delete: sure?" } else { "delete  ⌫" }, Message::DeleteProject(id.to_string()), armed));
        }
        menu::panel(menu::list(items, None, 180.0, 200.0))
    }

    /// Whether project `id`'s tile stands for its family, the other versions folded under it.
    fn folded(&self, id: &str) -> bool {
        self.family_of(id)
            .is_some_and(|f| !self.gallery.expanded.contains(&f.id) && cells_first_of(&self.gallery.listed, &f.id).as_deref() == Some(id))
    }

    /// One cell as a grid tile (welcome) or a row (dropdown).
    fn cell_view(&self, i: usize, c: &Slot, grid: bool) -> Element<'_, Message> {
        let g = |m: GalleryMsg| Message::Gallery(m);
        let focused = self.gallery.focus == i;
        let Slot::Project(id) = c else { return self.new_cell(focused, grid) };
        let Some(l) = self.gallery.listed.iter().find(|l| l.id() == id) else { return space().into() };
        let face = self.face(l);
        let (damaged, current) = (face.damaged, face.current);
        let preview = self.gallery.preview(id);
        // The ground behind the picture, faintly in the root key's colour.
        let tint = preview.and_then(|p| tile::root_colour(&p.key));
        let pic = canvas(Thumb { preview, dim: damaged, by_note: self.look.prefs.note_colours.by_note(), flush: grid, ..Thumb::default() });
        let pic: Element<'_, Message> = if grid {
            // The tile's top half to its sides, under the badges (see `tile::halves`).
            tile::thumb(pic.width(Length::Fill).height(Length::Fill), &face)
        } else {
            container(pic.width(tile::ROW_THUMB.width).height(tile::ROW_THUMB.height))
                .style(|_: &iced::Theme| container::Style {
                    background: Some(iced::Background::Color(theme::grid_field())),
                    border: iced::Border { color: theme::ink(14), width: 1.0, radius: 6.0.into() },
                    ..container::Style::default()
                })
                .clip(true)
                .into()
        };
        let renaming = self.gallery.renaming.as_ref().filter(|(r, _)| r == id);
        let words: Element<'_, Message> = match renaming {
            Some((_, name)) => text_input("name", name)
                .id(RENAME_ID)
                .on_input(|s| Message::Gallery(GalleryMsg::RenameInput(s)))
                .on_submit(Message::Gallery(GalleryMsg::RenameDone))
                .ruled(TEXT_SM, [3.0, 6.0])
                .into(),
            None => {
                let lineage = self.lineage_line(l, grid);
                // A family's line (its glyph, its chip) is a row of counters: with the tracks'
                // the two there are at most, the sessions then a chip among the tracks.
                let family = grid && self.stands_for_family(l);
                let sessions = self.tile_sessions(id, grid, family);
                if grid {
                    tile::grid_words(&face, 30, lineage, family, sessions)
                } else {
                    let extra = match (lineage, sessions) {
                        (Some(a), Some(b)) => Some(column![a, b].spacing(3).into()),
                        (a, b) => a.or(b),
                    };
                    tile::words(&face, 34, extra)
                }
            }
        };
        let more = more_button(Some(g(GalleryMsg::Menu(if self.gallery.menu.as_deref() == Some(id) { None } else { Some(id.clone()) }))));
        let version = (!damaged).then(|| {
            let b = iced::widget::button(container(icon(Icon::Version, 15.0, theme::text_dim())).center(Length::Fill))
                .width(22)
                .height(18)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press(Message::CopyProject(id.clone()));
            iced::widget::tooltip(
                b,
                container(text("new version: a copy that remembers where it came from").type_size(CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Top,
            )
            .gap(4)
        });
        let body: Element<'_, Message> =
            if grid { tile::halves(pic, words, tile::HALF_H) } else { row![pic, words].spacing(10).align_y(Alignment::Center).into() };
        let open = button(body)
            .padding(if grid { Padding::ZERO } else { Padding::new(6.0) })
            .width(if grid { Length::Fixed(tile::TILE_W) } else { Length::Fill })
            .height(if grid { Length::Fixed(tile::GRID_H) } else { Length::Shrink })
            .style(move |t: &iced::Theme, s| if grid { tile::project_skin(focused, current, true, tint)(t, s) } else { tile::frame(focused, current)(t, s) })
            .on_press(g(GalleryMsg::Open(id.clone())));
        let open: Element<'_, Message> = if grid { container(open).id(tile::GRID_ID).into() } else { open.into() };
        let open = mouse_area(open).on_right_press(g(GalleryMsg::Menu(Some(id.clone())))).on_enter(g(GalleryMsg::Focus(i)));
        let tip = self.tile_tip(l);
        let open = iced::widget::tooltip(
            open,
            container(text(tip).type_size(CAPTION)).padding([5, 9]).style(theme::popover),
            if grid { iced::widget::tooltip::Position::Bottom } else { iced::widget::tooltip::Position::Right },
        )
        .gap(6)
        .delay(std::time::Duration::from_millis(600));
        let menu_open = self.gallery.menu.as_deref() == Some(id.as_str());
        let more = crate::ui::popover::anchored(
            more,
            menu_open.then(|| self.tile_menu(id, damaged)),
            crate::ui::popover::Align::End,
            g(GalleryMsg::Menu(None)),
        );
        // The "…" in the picture's lower corner (the date's badge has the upper one), on a ground
        // of its own over the picture; in a row at its upper one. Quiet, there for the pointer;
        // the keyboard and the right click reach the same menu.
        let mut buttons = Row::new().spacing(2).align_y(Alignment::Center);
        if let Some(v) = version {
            buttons = buttons.push(v);
        }
        let buttons = buttons.push(more);
        let corner = if grid {
            let on = container(buttons).style(tile::badge_ground);
            container(on).padding(Padding { top: tile::HALF_H - tile::BADGE_H - tile::BADGE_IN, right: tile::BADGE_IN, ..Padding::ZERO })
        } else {
            container(buttons).padding(Padding { top: 6.0, right: 6.0, ..Padding::ZERO })
        };
        // The family's versions folded under the tile standing for it: a tile's edge behind it.
        let folded = self.folded(id);
        let open: Element<'_, Message> = if folded {
            let pad = Padding { right: tile::STACK, bottom: tile::STACK, ..Padding::ZERO };
            stack![container(open).padding(pad), canvas(tile::StackEdge).width(Length::Fill).height(Length::Fill)].into()
        } else {
            open.into()
        };
        if !focused && !menu_open {
            return open;
        }
        let corner = if folded { container(corner).padding(Padding { right: tile::STACK, ..Padding::ZERO }) } else { container(corner) };
        stack![open, corner.align_right(Length::Fill).align_top(Length::Shrink)].into()
    }

    /// The new project's cell. On the welcome screen a tile in halves as the others: a large plus
    /// in the accent in the middle of the upper, its name in the lower; in the dropdown, a row.
    fn new_cell(&self, focused: bool, grid: bool) -> Element<'_, Message> {
        let g = |m: GalleryMsg| Message::Gallery(m);
        let b = if grid {
            let plus = container(container(icon(Icon::Plus, PLUS, theme::accent())).id(PLUS_ID)).center(Length::Fill);
            let name = container(text("new project").type_size(TEXT_SM + 1.0).color(theme::text()));
            let name = name.center_x(Length::Fill).height(2.0 * (NEW_NAME_AT - tile::WORDS_PAD)).align_y(Alignment::Center);
            button(tile::halves(plus, name, tile::HALF_H)).padding(0).width(tile::TILE_W).height(tile::GRID_H)
        } else {
            let plus = container(icon(Icon::Plus, 14.0, if focused { theme::text() } else { theme::text_dim() })).center(Length::Fill);
            let words = column![
                text("new project").type_size(TEXT_SM + 1.0).color(theme::text()),
                text("an empty one").type_size(CAPTION).color(theme::text_dim())
            ]
            .spacing(3);
            let body = row![container(plus).width(tile::ROW_THUMB.width).height(tile::ROW_THUMB.height), words].spacing(10).align_y(Alignment::Center);
            button(body).padding(6).width(Length::Fill)
        };
        let skin = move |t: &iced::Theme, s| if grid { tile::halves_skin(focused, false, false)(t, s) } else { tile::frame(focused, false)(t, s) };
        let b = b.style(skin).on_press(g(GalleryMsg::New));
        let b: Element<'_, Message> = if grid { container(b).id(tile::GRID_ID).into() } else { b.into() };
        mouse_area(b).on_enter(g(GalleryMsg::Focus(0))).into()
    }

    /// The welcome screen: the wordmark and the quote of the day, the tiles, a line of keys.
    /// Its texts are [`WELCOME_TEXT`] as large as elsewhere (but the window's corner's, the
    /// settings opened from it).
    pub(super) fn welcome_view(&self) -> Element<'_, Message> {
        let corner = self.window_corner(false);
        let page = theme::page_text(WELCOME_TEXT, || self.welcome_page());
        stack![page, corner].width(Length::Fill).height(Length::Fill).into()
    }

    fn welcome_page(&self) -> Element<'_, Message> {
        let g = |m: GalleryMsg| Message::Gallery(m);
        let cells = self.gallery_cells();
        let first_run = cells.len() == 1;
        let w = self.gallery.welcome.unwrap_or(Welcome { all: false, back: false });
        let total = self.gallery.listed.len();
        let cols_cell = &self.gallery.cols;
        let all = w.all;
        // (Built when it is laid out: the page's texts' size again.)
        let grid = iced::widget::responsive(move |size| theme::page_text(WELCOME_TEXT, || {
            // The first column is the entries' (see `entry`); the projects fill the rest.
            let cols = grid_cols(size.width) - 1;
            cols_cell.set(cols);
            // Each cell in half the gap all round, so an unfolded family's cells can share a
            // quiet ground that runs through the gaps between them.
            let fams = self.unfolded_families(&cells);
            let mut rows = Column::new();
            for (r, chunk) in cells.chunks(cols).enumerate() {
                let mut line = Row::new().align_y(Alignment::Start);
                for (j, c) in chunk.iter().enumerate() {
                    let i = r * cols + j;
                    // Each tile is slightly translucent (see `tile::halves_skin`): the wordmark
                    // and its glow show through it, dimmed. Folded versions peek out into the
                    // gap, so every tile keeps its column (and the glow pad its edge).
                    let peek = if matches!(c, Slot::Project(id) if self.folded(id)) { tile::STACK } else { 0.0 };
                    let half = GAP / 2.0;
                    let cell = container(self.cell_view(i, c, true)).padding(Padding { top: half, left: half, right: half - peek, bottom: half - peek });
                    let line_cell: Element<'_, Message> = match &fams[i] {
                        Some(f) => {
                            let joined =
                                |k: Option<usize>| k.filter(|k| k / cols == r).and_then(|k| fams.get(k)).is_some_and(|x| x.as_ref() == Some(f));
                            let (left, right) = (joined(i.checked_sub(1)), joined(Some(i + 1)));
                            cell.style(move |_: &iced::Theme| family_ground(left, right)).into()
                        }
                        None => cell.into(),
                    };
                    line = line.push(line_cell);
                }
                rows = rows.push(line);
            }
            let unit = tile::TILE_W + GAP;
            let width = (cols + 1) as f32 * unit;
            // Short of the height: a little above the middle, as a page sits.
            let n_rows = cells.len().div_ceil(cols).max(entry::ENTRIES.len()) as f32;
            let content = n_rows * (TILE_H + GAP) + 40.0;
            let top = ((size.height - content) * 0.4).max(4.0);
            let head = row![space().width(unit), heading(first_run, all, total)];
            let body = row![self.entry_column(GAP), rows].align_y(Alignment::Start);
            let inner = container(column![head, body].spacing(16)).width(width);
            theme::scroll(container(inner).center_x(Length::Fill).padding(Padding { top, bottom: 24.0, ..Padding::ZERO }))
                .height(Length::Fill)
                .into()
        }));
        let mut foot = row![].spacing(18).align_y(Alignment::Center);
        if !w.all && total > RECENT {
            foot = foot.push(crate::ui::controls::action(format!("all projects… {total}"), Some(g(GalleryMsg::All))));
        }
        let keys = if first_run {
            "enter: start"
        } else {
            "arrows: move · enter: open · n: new · r: rename · ⌫: delete · ⌘d: new version · e: versions"
        };
        foot = foot.push(text(keys).type_size(CAPTION).color(theme::text_faint()));
        if w.back {
            let back = crate::ui::controls::action("back  esc", Some(g(GalleryMsg::Close)));
            foot = foot.push(crate::ui::audio_header::tip(back, super::nav::MAIN_TIP));
        }
        // The wordmark and the quote in the upper third, the tiles under them. Two layers with
        // the same bands: the wordmark (and its glow) behind, the tiles, the heading and the
        // keys over it on their own grounds, so a handle dragged among the tiles goes behind
        // them, and a press on a tile is the tile's (the wordmark takes what is left: see
        // `ui::wordmark`).
        let foot = container(foot)
            .center_x(Length::Fill)
            .height(FOOT_H)
            .padding(Padding { bottom: 22.0, ..Padding::ZERO });
        // The background's spectrum line behind the wordmark (a made-up wave in silence: see
        // `sway`).
        let mark = stack![self.welcome_spectrum(), self.gallery.mark.view(self.look.prefs.glow, self.view.window_size(), self.lead_away())];
        let logo = column![
            container(mark).height(Length::FillPortion(1)).padding(Padding { top: theme::TITLEBAR_CLEAR, ..Padding::ZERO }),
            space().height(Length::FillPortion(2)),
            space().height(FOOT_H),
        ];
        let page = column![
            space().height(Length::FillPortion(1)),
            container(grid).center_x(Length::Fill).height(Length::FillPortion(2)).padding([8.0, PAGE_X]),
            foot,
        ];
        // No title bar: a press on the background (the wordmark's band but for its handles,
        // around and between the tiles) moves the window, as the toolbar's band does in the
        // editor.
        // The version, quiet in the bottom right corner (faint, at the settings' floor size).
        let version = container(text(crate::version::version_string()).type_size(TEXT_SM).color(theme::text_faint()))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(Padding { right: 16.0, bottom: 12.0, ..Padding::ZERO });
        // The piano room's first entrance fades the background to the room's (see `entrance`).
        stack![Backdrop, self.entrance_veil(), super::view::window_drag(Length::Fill, Length::Fill), logo, page, version]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

#[cfg(test)]
mod tests;
