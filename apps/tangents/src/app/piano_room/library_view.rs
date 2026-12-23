//! The room's library search: ⌘U (Ctrl+U elsewhere) or the "library" button in input › file
//! opens one large, quiet text field over the room (a glass panel, its top on the room panel's
//! header line, centred in the room left of the panel), the room dimmed a little behind it.
//!
//! - **Words** search as typed (composer, title, catalogue number, movement, key, kind; see
//!   `library::text`), the best 24 as tiles under the field.
//! - **Enter** with nothing typed and no notes: eight pieces at random, others at each enter.
//!   Enter with a tile highlighted opens it, else the first.
//! - **Notes**: while it is open, the notes played (a device, a key clicked on the piano, the
//!   computer keys while the field does not have the focus: a click on the piano or anywhere
//!   outside the field takes the focus from it, a click in it gives it back) are a phrase to search
//!   by (urtext's matcher, `library::melody`); they still sound. They show as chips under the
//!   field; backspace in an empty field takes the last away, "clear notes" all. Words and notes
//!   both filter. A tile then marks where its match is, and opening it starts the piece there.
//! - **Tiles**: the welcome screen's project tiles (`ui::tile`): the piece's notes over the top
//!   half (read from its file off the UI thread, kept while the search is open), title,
//!   composer, catalogue number and movement, length and key, its licence's mark (its credit in
//!   the tip) and how long ago it was composed, where the library has the year. The arrows move the highlight (left and right only once a tile is
//!   highlighted: before that they are the field's), tab cycles, enter opens; a click opens.
//! - **Opening** a piece is a file drop: it loads on the piano and plays; input › file shows its
//!   title and composer; the capture refers to it by its library id beside the path and hash.
//! - Escape, the ✕, ⌘U again or a press on the room outside the field (not on a key) close it.
//!
//! Nothing runs while it is closed; open and idle, nothing animates. Without a library (a build
//! without `assets/library`) the button is inert and its tip says why; ⌘U does nothing.

use super::{RoomMsg, Tangents, midi_play};
use crate::app::Message;
use crate::library::{self, Library, melody};
use crate::model::preview::Preview;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, Typeset as _};
use crate::ui::tile;
use iced::widget::{Column, Row, button, container, opaque, row, scrollable, space, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Length, Padding, Rectangle, Task, Theme};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The field's and the results' ids.
pub const FIELD_ID: &str = "room-library-field";
const RESULTS_ID: &str = "room-library-results";
/// The most tiles shown; a random selection's size.
pub const MAX_TILES: usize = 24;
pub const RANDOM: usize = 8;
/// The widest the field gets, and the gap around it and between tiles.
const MAX_W: f32 = 640.0;
const MARGIN: f32 = 24.0;
const GAP: f32 = 10.0;
/// Each half of a tile (its picture, its four lines of words with their padding), and the tile's
/// whole height (for scrolling to one).
const HALF_H: f32 = 94.0;
pub const TILE_H: f32 = 2.0 * HALF_H;
/// The words' placeholder.
pub const PLACEHOLDER: &str = "search the library — or press enter for a surprise";

#[derive(Debug, Clone)]
pub enum FindMsg {
    Open,
    Close,
    Query(String),
    Submit,
    /// A tile (by its place among the tiles) opened.
    Pick(usize),
    /// The highlight moved (columns, rows).
    Move(i32, i32),
    /// Tab (true: backwards).
    Tab(bool),
    RemoveNote,
    ClearNotes,
    /// Pictures of pieces, made off the UI thread, are there to take.
    Pictures,
    /// The notes to search, built off the UI thread.
    Ready(Option<Arc<melody::Corpus>>),
    /// The room panel's height (where its header is).
    PanelH(f32),
}

/// How the tiles came.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum How {
    #[default]
    None,
    Words,
    Random,
    Notes,
}

/// A result: the piece, and where the notes matched (its place on the picture, its tick).
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub piece: usize,
    pub at: Option<(f32, i64)>,
}

/// Pictures made (none: the file could not be read).
type Made = Arc<Mutex<Vec<(usize, Option<Preview>)>>>;

#[derive(Debug, Default)]
pub struct Find {
    pub open: bool,
    pub query: String,
    /// The notes played while open: pitch, when.
    pub notes: Vec<(u8, Instant)>,
    pub tiles: Vec<Tile>,
    pub how: How,
    pub highlight: Option<usize>,
    /// Random selections made (each another).
    pub rolls: u64,
    seed: u64,
    /// The notes to search are being read.
    pub building: bool,
    /// The library piece loaded on the piano (its id), if the file playing is one.
    pub piece: Option<String>,
    /// The room panel's height, as last measured.
    pub panel_h: f32,
    /// The pieces' pictures by piece, the ones asked for, and the ones made off the UI thread
    /// (see `find_pictures`).
    pub pictures: HashMap<usize, Preview>,
    asked: HashSet<usize>,
    made: Made,
}

/// Where the overlay goes: its left and top, its width, the tiles' columns, the results' most
/// height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geo {
    pub left: f32,
    pub top: f32,
    pub w: f32,
    pub cols: usize,
    pub results_h: f32,
}

impl Tangents {
    /// Whether the library is there to search.
    pub(super) fn library(&self) -> Option<Arc<Library>> {
        if cfg!(test) {
            return self.room.library_override.clone();
        }
        library::shared()
    }

    /// Where the overlay goes in the window as it is now.
    pub(super) fn find_geo(&self) -> Geo {
        let (ww, wh) = (self.view.window_w, self.view.window_h);
        // Beside the panel, on its wider side; its top level with the panel's.
        let p = self.room_panel_rect();
        let (from, to) = if p.x >= ww - p.x - p.width { (0.0, p.x) } else { (p.x + p.width, ww) };
        let free = (to - from - 16.0).max(240.0);
        let w = (free - 2.0 * MARGIN).clamp(200.0, MAX_W);
        let left = from + ((free - w) / 2.0).max(MARGIN.min(free / 8.0));
        let bottom = wh - self.room.roll_h - 12.0;
        let floor = theme::TOOLBAR_TOP + theme::TOOLBAR_H;
        let top = p.y.clamp(floor, (bottom - 200.0).max(floor));
        let cols = if w >= 560.0 { 3 } else { 2 };
        // The field's panel (and its notes' row) above the tiles; the roll stays clear below.
        let field_h = if self.room.find.notes.is_empty() { 78.0 } else { 104.0 };
        Geo { left, top, w, cols, results_h: (bottom - top - field_h - GAP).max(TILE_H + 4.0) }
    }

    pub(super) fn find_msg(&mut self, m: FindMsg) -> Task<Message> {
        let task = self.find_do(m);
        Task::batch([task, self.find_pictures()])
    }

    /// The tiles' pictures not made yet, made off the UI thread from the pieces' files: the task
    /// says when they are there (`FindMsg::Pictures`), as does the room's tick.
    pub(super) fn find_pictures(&mut self) -> Task<Message> {
        let Some(lib) = self.library() else { return Task::none() };
        let f = &mut self.room.find;
        let want: Vec<(usize, std::path::PathBuf)> =
            f.tiles.iter().filter(|t| !f.asked.contains(&t.piece)).filter_map(|t| Some((t.piece, lib.path(t.piece)?))).collect();
        if want.is_empty() {
            return Task::none();
        }
        f.asked.extend(want.iter().map(|w| w.0));
        let made = Arc::clone(&f.made);
        let job = move || {
            for (k, path) in want {
                let p = std::fs::read(path).ok().and_then(|b| library::notes::read(&b).ok()).map(|r| r.preview());
                if let Ok(mut m) = made.lock() {
                    m.push((k, p));
                }
            }
        };
        if cfg!(test) || crate::isolation::on() {
            // Tests and the look-only instance want a settled picture at once.
            job();
            self.find_pictures_take();
            return Task::none();
        }
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        let spawned = std::thread::Builder::new().name("tangents library pictures".into()).spawn(move || {
            job();
            let _ = tx.send(());
        });
        if let Err(e) = spawned {
            crate::applog::line(&format!("library pictures: {e}"));
            return Task::none();
        }
        Task::perform(rx, |_| Message::Room(RoomMsg::Find(FindMsg::Pictures)))
    }

    /// Takes the pictures made off the UI thread.
    pub(super) fn find_pictures_take(&mut self) {
        let f = &mut self.room.find;
        if f.asked.len() == f.pictures.len() {
            return;
        }
        // (`try_lock`: held only while a picture is put in; the next tick or message takes it.)
        let Ok(mut m) = f.made.try_lock() else { return };
        f.pictures.extend(m.drain(..).map(|(k, p)| (k, p.unwrap_or_default())));
    }

    fn find_do(&mut self, m: FindMsg) -> Task<Message> {
        match m {
            FindMsg::Open => return self.find_open(),
            FindMsg::Close => self.find_close(),
            FindMsg::Query(q) => {
                self.room.find.query = q;
                self.find_refresh();
            }
            FindMsg::Submit => self.find_submit(),
            FindMsg::Pick(i) => self.find_pick(i),
            FindMsg::Move(dx, dy) => return self.find_move(dx, dy),
            FindMsg::Tab(back) => {
                let n = self.room.find.tiles.len();
                if n > 0 {
                    let h = self.room.find.highlight;
                    self.room.find.highlight = Some(match (h, back) {
                        (None, false) => 0,
                        (None, true) => n - 1,
                        (Some(i), false) => (i + 1) % n,
                        (Some(i), true) => (i + n - 1) % n,
                    });
                    return self.find_scroll();
                }
            }
            FindMsg::RemoveNote => {
                self.room.find.notes.pop();
                self.find_refresh();
            }
            FindMsg::ClearNotes => {
                self.room.find.notes.clear();
                self.find_refresh();
            }
            FindMsg::Pictures => self.find_pictures_take(),
            FindMsg::Ready(c) => {
                self.room.find.building = false;
                if c.is_some() && self.room.find.open {
                    self.find_refresh();
                }
            }
            FindMsg::PanelH(h) => self.room.find.panel_h = h,
        }
        Task::none()
    }

    fn find_open(&mut self) -> Task<Message> {
        let Some(lib) = self.library() else { return Task::none() };
        let f = &mut self.room.find;
        if f.open {
            return Task::none();
        }
        f.open = true;
        f.highlight = None;
        if f.seed == 0 {
            let mut b = [0u8; 8];
            f.seed = if cfg!(test) || getrandom::fill(&mut b).is_err() { 0x9e37_79b9_7f4a_7c15 } else { u64::from_le_bytes(b) | 1 };
        }
        // (The room is not under the main screen's root: the field's id is the app's only one.)
        let focus = iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::focus(FIELD_ID.into()));
        // The notes to search: read once, off this thread, while the words are typed.
        if lib.melodic().is_some() || f.building || cfg!(test) {
            return focus;
        }
        f.building = true;
        let build = Task::perform(
            async move {
                let (tx, rx) = iced::futures::channel::oneshot::channel();
                let _ = std::thread::Builder::new().name("tangents library notes".into()).spawn(move || {
                    let _ = tx.send(lib.build_melodic());
                });
                rx.await.ok()
            },
            |c| Message::Room(RoomMsg::Find(FindMsg::Ready(c))),
        );
        Task::batch([focus, build])
    }

    pub(super) fn find_close(&mut self) {
        let f = &mut self.room.find;
        f.open = false;
        f.query.clear();
        f.notes.clear();
        f.tiles.clear();
        f.how = How::None;
        f.highlight = None;
        // (A new list for any still being made: they go nowhere.)
        f.pictures = HashMap::new();
        f.asked = HashSet::new();
        f.made = Made::default();
    }

    /// The tiles for the words and notes as they are now.
    pub(super) fn find_refresh(&mut self) {
        let Some(lib) = self.library() else { return };
        let f = &mut self.room.find;
        f.highlight = None;
        let words = (!f.query.trim().is_empty()).then(|| lib.text.search(&f.query, usize::MAX));
        if f.notes.len() >= 3 {
            let Some(c) = lib.melodic() else {
                f.tiles.clear();
                f.how = How::Notes;
                return;
            };
            let t0 = f.notes[0].1;
            let q: Vec<melody::QueryNote> =
                f.notes.iter().map(|(p, at)| melody::QueryNote { p: *p, t: at.saturating_duration_since(t0).as_secs_f64() }).collect();
            let o = melody::Options { chord: melody::CHORD, results: if words.is_some() { 200 } else { MAX_TILES }, ..melody::Options::default() };
            let hits = melody::search(&c, &q, &o);
            f.tiles = hits
                .iter()
                .filter(|h| words.as_ref().is_none_or(|w| w.contains(&h.work)))
                .take(MAX_TILES)
                .map(|h| {
                    let tick = c.tick_of(h.first);
                    Tile { piece: h.work, at: lib.infos.get(h.work).map(|i| (i.place(tick), tick)) }
                })
                .collect();
            f.how = How::Notes;
        } else if let Some(w) = words {
            f.tiles = w.into_iter().take(MAX_TILES).map(|piece| Tile { piece, at: None }).collect();
            f.how = How::Words;
        } else if f.how != How::Random {
            f.tiles.clear();
            f.how = How::None;
        }
    }

    fn find_submit(&mut self) {
        let f = &self.room.find;
        if let Some(i) = f.highlight {
            return self.find_pick(i);
        }
        if f.query.trim().is_empty() && f.notes.is_empty() {
            let Some(lib) = self.library() else { return };
            let f = &mut self.room.find;
            f.rolls += 1;
            let seed = f.seed ^ f.rolls.wrapping_mul(0x2545_f491_4f6c_dd1d);
            f.tiles = library::text::random(lib.pieces.len(), RANDOM, seed).into_iter().map(|piece| Tile { piece, at: None }).collect();
            f.how = How::Random;
            f.highlight = None;
            return;
        }
        if !f.tiles.is_empty() {
            self.find_pick(0);
        }
    }

    /// Tile `i` opened: loaded as a dropped file, the overlay closed.
    fn find_pick(&mut self, i: usize) {
        let Some(lib) = self.library() else { return };
        let Some(tile) = self.room.find.tiles.get(i).cloned() else { return };
        let (Some(p), Some(path)) = (lib.pieces.get(tile.piece), lib.path(tile.piece)) else { return };
        self.room_drop(&path);
        if self.room.file_path.as_deref() != Some(path.as_path()) {
            return;
        }
        self.room.file_name = Some(piece_name(p));
        self.room.find.piece = Some(p.id.clone());
        if let Some((_, tick)) = tile.at {
            self.find_seek(tick);
        }
        self.find_close();
    }

    /// The file playing goes to the first note at or after `tick` (a little before it).
    fn find_seek(&mut self, tick: i64) {
        let r = &self.room;
        let (Some(timed), Some(f)) = (&r.timed, &r.file) else { return };
        let Some(src) = &timed.source else { return };
        let at = timed.events.iter().zip(&src.ticks).find(|(e, t)| e.kind == 0x90 && **t >= tick).map(|(e, _)| e.at);
        if let Some(at) = at {
            f.seek((at - midi_play::LEAD_IN).max(0.0));
        }
    }

    fn find_move(&mut self, dx: i32, dy: i32) -> Task<Message> {
        let n = self.room.find.tiles.len() as i32;
        if n == 0 {
            return Task::none();
        }
        let cols = self.find_geo().cols as i32;
        let f = &mut self.room.find;
        f.highlight = Some(match f.highlight {
            None => 0,
            Some(i) => (i as i32 + dx + dy * cols).clamp(0, n - 1) as usize,
        });
        self.find_scroll()
    }

    /// The results scrolled to show the tile highlighted.
    fn find_scroll(&self) -> Task<Message> {
        let Some(i) = self.room.find.highlight else { return Task::none() };
        let g = self.find_geo();
        let row = (i / g.cols) as f32;
        let y = (row * (TILE_H + GAP) - (g.results_h - TILE_H) / 2.0).max(0.0);
        iced::widget::operation::scroll_to(RESULTS_ID, iced::widget::operation::AbsoluteOffset { x: None, y: Some(y) })
    }

    /// The look's notes: the Pathétique's slow theme (its top voice's first ten notes, as if
    /// played), the library's notes read first (here, not off the thread: the look waits for
    /// nothing).
    pub(super) fn look_library_notes(&mut self) -> bool {
        let Some(lib) = self.library() else { return false };
        let c = lib.build_melodic();
        let Some(k) = lib.find("mutopia-295") else { return false };
        let Some(s) = (0..c.starts.len()).find(|s| c.streams[*s].work as usize == k && c.streams[*s].kind == melody::VOICE) else { return false };
        let t0 = Instant::now();
        let from = c.starts[s] as usize;
        for j in from..from + 10 {
            let at = t0 + std::time::Duration::from_secs_f64(f64::from(c.t[j]) / melody::TICK as f64 * 0.5);
            self.find_heard(c.p[j], at);
        }
        self.find_refresh();
        true
    }

    /// A note reached the piano by hand or from a device while the overlay is open.
    pub(super) fn find_heard(&mut self, pitch: u8, at: Instant) {
        self.room.find.notes.push((pitch, at));
    }

    /// The keys the overlay takes first, while open.
    pub(super) fn find_keys(&self) -> Option<crate::ui::catch::KeyMap<'static, Message>> {
        use iced::keyboard::{Key, key::Named};
        let f = &self.room.find;
        if !f.open {
            return None;
        }
        let (lit, typed, notes) = (f.highlight.is_some(), !f.query.is_empty(), !f.notes.is_empty());
        let m = |x: FindMsg| Some(Message::Room(RoomMsg::Find(x)));
        Some(Box::new(move |key: &Key, mods: iced::keyboard::Modifiers| match key.as_ref() {
            Key::Named(Named::Escape) => m(FindMsg::Close),
            Key::Character("u") if mods.command() => m(FindMsg::Close),
            Key::Named(Named::Enter) => m(FindMsg::Submit),
            Key::Named(Named::ArrowDown) => m(FindMsg::Move(0, 1)),
            Key::Named(Named::ArrowUp) => m(FindMsg::Move(0, -1)),
            Key::Named(Named::ArrowRight) if lit => m(FindMsg::Move(1, 0)),
            Key::Named(Named::ArrowLeft) if lit => m(FindMsg::Move(-1, 0)),
            Key::Named(Named::Tab) => m(FindMsg::Tab(mods.shift())),
            Key::Named(Named::Backspace) if !typed && notes => m(FindMsg::RemoveNote),
            _ => None,
        }))
    }

    /// Where a press does not close the overlay: the overlay, the panel, the roll, the corner.
    pub(super) fn find_zones(&self) -> Vec<Rectangle> {
        let g = self.find_geo();
        let (ww, wh) = (self.view.window_w, self.view.window_h);
        let tiles = self.room.find.tiles.len().div_ceil(g.cols) as f32;
        let h = 140.0 + (tiles * (TILE_H + GAP)).min(g.results_h);
        let bottom = wh - self.room.roll_h - 12.0;
        vec![
            Rectangle { x: g.left - 8.0, y: g.top - 8.0, width: g.w + 16.0, height: h + 16.0 },
            self.room_panel_rect(),
            Rectangle { x: 0.0, y: bottom, width: ww, height: wh - bottom },
            Rectangle { x: 0.0, y: 0.0, width: ww, height: theme::TOOLBAR_TOP + theme::TOOLBAR_H },
        ]
    }

    /// The overlay (a still, empty layer while closed: the room's tree keeps its shape).
    pub(super) fn find_view(&self) -> Element<'_, Message> {
        let f = &self.room.find;
        if !f.open {
            return space().into();
        }
        let Some(lib) = self.library() else { return space().into() };
        let g = self.find_geo();
        let msg = |m: FindMsg| Message::Room(RoomMsg::Find(m));
        let glass = theme::over(theme::popover_fill(), theme::background());
        let glass = Color { a: if theme::is_dark() { 0.94 } else { 0.96 }, ..glass };
        let field = text_input(PLACEHOLDER, &f.query)
            .id(FIELD_ID)
            .on_input(move |q| msg(FindMsg::Query(q)))
            .size(19.0)
            .padding([8, 4])
            .style(theme::field(theme::field_h(19.0, 8.0)))
            .width(Length::Fill);
        let close = crate::ui::menu::icon_button(Icon::Close, 14.0, Some(msg(FindMsg::Close)), false);
        let close =
            tooltip(close, container(text("close  esc").type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4);
        let head = row![icon(Icon::Search, 20.0, theme::text_dim()), field, close].spacing(10).align_y(Alignment::Center);
        let mut panel = Column::new().spacing(6).push(head);
        if !f.notes.is_empty() {
            panel = panel.push(self.find_chips());
        }
        panel = panel.push(
            container(text(self.find_status(&lib)).type_size(CAPTION).color(theme::text_faint())).padding(Padding { left: 30.0, ..Padding::ZERO }),
        );
        let panel = container(panel)
            .padding([10, 14])
            .width(Length::Fill)
            .style(move |t: &Theme| container::Style { background: Some(iced::Background::Color(glass)), ..theme::panel(t) });
        let mut col = Column::new().spacing(GAP).width(g.w).push(panel);
        if !f.tiles.is_empty() {
            col = col.push(self.find_tiles(&lib, &g));
        }
        let dim = container(space()).width(Length::Fill).height(Length::Fill).style(|_: &Theme| container::Style {
            background: Some(iced::Background::Color(theme::fade(theme::background(), 0.28))),
            ..container::Style::default()
        });
        let at = container(opaque(col)).padding(Padding { left: g.left, top: g.top, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill);
        iced::widget::stack![dim, at].width(Length::Fill).height(Length::Fill).into()
    }

    fn find_status(&self, lib: &Library) -> String {
        let f = &self.room.find;
        let n = f.tiles.len();
        let found = |k: usize, what: &str| if k == 0 { format!("nothing found {what}") } else { format!("{k} found {what}") };
        match f.how {
            How::Notes if lib.melodic().is_none() => "reading the library's notes…".into(),
            How::Notes if f.query.trim().is_empty() => found(n, "by these notes"),
            How::Notes => found(n, "by these notes and words"),
            How::Words => found(n, "· enter opens the first"),
            How::Random => format!("{n} at random · enter for others"),
            How::None if f.notes.is_empty() => format!("{} pieces · words, a catalogue number, or notes played on the piano", lib.pieces.len()),
            How::None => format!("notes: {} more to search", 3usize.saturating_sub(f.notes.len())),
        }
    }

    /// The notes played, as small chips, and "clear notes".
    fn find_chips(&self) -> Element<'_, Message> {
        let f = &self.room.find;
        let mut r = Row::new().spacing(4).align_y(Alignment::Center);
        let shown = f.notes.len().saturating_sub(16);
        if shown > 0 {
            r = r.push(text("…").type_size(CAPTION).color(theme::text_faint()));
        }
        for (p, _) in &f.notes[shown..] {
            let chip = container(text(soundcraft_midi::note_name(*p).to_lowercase()).type_size(CAPTION).color(theme::text_dim()))
                .padding([1, 6])
                .style(|_: &Theme| container::Style {
                    border: iced::Border { color: theme::line_strong(), width: 1.0, radius: 8.0.into() },
                    ..container::Style::default()
                });
            r = r.push(chip);
        }
        let clear = crate::ui::controls::action_sm("clear notes", Some(Message::Room(RoomMsg::Find(FindMsg::ClearNotes))), CAPTION);
        let clear = tooltip(
            clear,
            container(text("the notes go (backspace takes the last)").type_size(CAPTION)).padding([4, 8]).style(theme::popover),
            tooltip::Position::Bottom,
        )
        .gap(4);
        container(row![r, space().width(Length::Fill), clear].align_y(Alignment::Center)).padding(Padding { left: 30.0, ..Padding::ZERO }).into()
    }

    fn find_tiles(&self, lib: &Library, g: &Geo) -> Element<'_, Message> {
        let f = &self.room.find;
        let tile_w = (g.w - GAP * (g.cols as f32 - 1.0)) / g.cols as f32;
        let (by_note, now) = (self.look.prefs.note_colours.by_note(), crate::model::project::now());
        let mut grid = Column::new().spacing(GAP);
        for (r, chunk) in f.tiles.chunks(g.cols).enumerate() {
            let mut line = Row::new().spacing(GAP);
            for (c, t) in chunk.iter().enumerate() {
                let i = r * g.cols + c;
                let shown = Shown { i, tile: t, picture: f.pictures.get(&t.piece), lit: f.highlight == Some(i), w: tile_w, by_note, now };
                line = line.push(tile(lib, &shown));
            }
            grid = grid.push(line);
        }
        let bar = scrollable::Scrollbar::new().width(3).scroller_width(3).spacing(4);
        let list = scrollable(grid).id(RESULTS_ID).direction(scrollable::Direction::Vertical(bar)).height(Length::Shrink);
        container(list).max_height(g.results_h).into()
    }
}

/// A piece as input › file names it: title (movement) · composer.
pub fn piece_name(p: &library::Piece) -> String {
    let mv = p.movement.as_deref().map(|m| format!(" ({m})")).unwrap_or_default();
    format!("{}{} · {}", p.title, mv, p.composer_short()).to_lowercase()
}

/// mm:ss.
fn clock(secs: f32) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A piece's place, tile and picture in the grid.
struct Shown<'a> {
    i: usize,
    tile: &'a Tile,
    picture: Option<&'a Preview>,
    lit: bool,
    w: f32,
    by_note: bool,
    now: i64,
}

/// A tile's last line: its length and key, and how long ago it was composed (where the library
/// has the year: else nothing).
pub(super) fn foot_words(p: &library::Piece, info: &library::Info, now: i64) -> (String, Option<String>) {
    let key = p.key.as_deref().map(|k| format!(" · {}", k.to_lowercase())).unwrap_or_default();
    (format!("{}{key}", clock(info.seconds)), p.composed.and_then(|y| crate::model::project::relative_years(y, now)))
}

/// A piece as the welcome screen's project tiles are (see `ui::tile`): its notes over the top
/// half, its words in the bottom one.
fn tile<'a>(lib: &Library, s: &Shown<'a>) -> Element<'a, Message> {
    let Some((p, info)) = lib.pieces.get(s.tile.piece).zip(lib.infos.get(s.tile.piece)) else { return space().into() };
    let pick = Message::Room(RoomMsg::Find(FindMsg::Pick(s.i)));
    let picture = iced::widget::canvas(tile::Thumb {
        preview: s.picture,
        by_note: s.by_note,
        corner: tile::CORNER,
        ink: Some(theme::accent()),
        mark: s.tile.at.map(|a| a.0),
        ..tile::Thumb::default()
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let clipped = |e: Element<'a, Message>| container(e).clip(true).width(Length::Fill).into();
    let detail = [p.catalogue.clone(), p.movement.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ").to_lowercase();
    let mark = text(library::licence_mark(&p.licence)).type_size(CAPTION).color(theme::text_faint());
    let credit = format!("{} · {}\n{}", p.licence_name.to_lowercase(), p.source.to_lowercase(), p.credit.to_lowercase());
    let mark =
        tooltip(mark, container(text(credit).type_size(CAPTION)).padding([4, 8]).max_width(320).style(theme::popover), tooltip::Position::Top).gap(4);
    let (length, when) = foot_words(p, info, s.now);
    let mut foot = row![tile::facts_line(length), mark].spacing(6).align_y(Alignment::Center);
    if let Some(w) = when {
        foot = foot.push(space().width(Length::Fill)).push(tile::when_text(w));
    }
    // As many characters as the tile is wide for, about (past it: clipped).
    let max = ((s.w - 2.0 * tile::WORDS_PAD) / 6.4) as usize;
    let words = tile::lines([
        clipped(tile::name_line(&p.title.to_lowercase(), max, theme::text())),
        clipped(tile::facts_line(p.composer.to_lowercase())),
        clipped(tile::facts_line(if detail.is_empty() { " ".into() } else { tile::short(&detail, max + max / 5) })),
        foot.into(),
    ]);
    button(tile::halves(picture, words, HALF_H)).padding(0).width(s.w).height(TILE_H).on_press(pick).style(tile::halves_skin(s.lit, false, false)).into()
}
