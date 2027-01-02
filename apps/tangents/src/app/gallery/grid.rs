//! The welcome screen's grid: the entries' column, then every project under a header of its own
//! ("your projects", their number, a thin line, a glass). All of it scrolls under the header.
//!
//! **Many projects.** Only the rows in sight (and one more each way) are built: the others are
//! room of the same height, one for each row, so the list is as long as it would be and every
//! row keeps its place in the tree. The highlight moved by a key is scrolled into sight.
//!
//! **The filter.** The glass, "/" or cmd f opens a field where the line is; what is typed is
//! looked for in the projects' names, keys and tags (every word, in any case). Up, down and tab
//! move the highlight over what is found (left and right too, once one of them has; till then
//! they are the field's), enter opens it, escape or the cross puts the filter away with the
//! highlight still on its project. Emptied, the whole list is back and the field stays: closed
//! then, a backspace held a moment too long would be the welcome screen's "delete".

use super::{ENTRY_GAP, GAP, Gallery, GalleryMsg, Message, Slot, Tangents, cells_first_of, entry, family_ground, first_heading, grid_cols, moved};
use crate::app::project_bundle::BundleMsg;
use crate::model::project::Listed;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, Ruled as _, TEXT_SM, Typeset as _};
use crate::ui::tile;
use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::{Column, Row, button, column, container, row, space, text, text_input, tooltip};
use iced::{Alignment, Element, Length, Padding, Size, Task};

/// The filter's field; the grid's scrollable; the header.
pub const FIND_ID: &str = "welcome.find";
const SCROLL_ID: &str = "welcome.scroll";
pub const HEAD_ID: &str = "welcome.head";
/// A row's height, its gap included; the header's.
const ROW_H: f32 = tile::GRID_H + GAP;
const HEAD_H: f32 = 28.0;
/// The room under the last row.
const TAIL: f32 = 24.0;

/// What the pointer rests on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Under {
    Cell(usize),
    Room,
}

/// The tiles moved under a resting pointer (a key scrolled them, the filter changed them): the
/// highlight is the keyboard's until the pointer really moves, and then goes to what came under
/// it meanwhile, if anything did.
#[derive(Debug, Clone, Copy, Default)]
pub struct Keyed(Option<Under>);

/// What a key does while the filter is open (`picked`: left and right move the highlight).
pub fn find_msg(key: &Key, mods: Modifiers, picked: bool) -> Option<GalleryMsg> {
    match key {
        Key::Named(Named::Escape) => Some(GalleryMsg::Find(false)),
        Key::Named(Named::ArrowLeft | Named::ArrowRight) if !picked || mods.command() || mods.alt() || mods.shift() => None,
        Key::Named(Named::Enter | Named::Tab | Named::ArrowUp | Named::ArrowDown | Named::ArrowLeft | Named::ArrowRight) => {
            Some(GalleryMsg::FindKey(key.clone(), mods.shift()))
        }
        Key::Character(c) if c == "f" && mods.command() => Some(GalleryMsg::Find(true)),
        _ => None,
    }
}

/// A button of the header with what it does (and its key) in a tooltip.
fn tipped<'a>(b: button::Button<'a, Message>, tip: &'static str) -> Element<'a, Message> {
    tooltip(b, container(text(tip).type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
}

/// How far down to scroll so that `row` is in sight, now `at` with `h` showing: the least that
/// does it (None: it is).
fn into_sight(row: usize, at: f32, h: f32) -> Option<f32> {
    let (top, end) = (row as f32 * ROW_H, (row + 1) as f32 * ROW_H);
    if top < at || h < ROW_H { ((top - at).abs() > 0.5).then_some(top) } else { (end > at + h + 0.5).then_some(end - h) }
}

impl Gallery {
    /// Whether the filter holds words.
    pub fn filtering(&self) -> bool {
        self.finding && !self.filter.trim().is_empty()
    }
}

impl Tangents {
    /// What the filter looks in: the name, the key, the tags.
    pub(super) fn filter_text(&self, l: &Listed) -> String {
        let key = self.gallery.preview(l.id()).map_or("", |p| p.key.as_str());
        let tags = match l {
            Listed::Project(m) => m.tags.join(" "),
            Listed::Damaged { .. } => String::new(),
        };
        format!("{} {key} {tags}", l.name())
    }

    pub(super) fn filter_typed(&mut self, words: String) -> Task<Message> {
        self.gallery.finding = true;
        self.gallery.picked = false;
        self.gallery.entry = false;
        self.gallery.menu = None;
        self.delete_armed = None;
        self.gallery.filter = words;
        // The first found; with no words, the newest project.
        self.gallery.focus = usize::from(!self.gallery.filtering());
        self.gallery.keyed = Some(Keyed::default());
        self.scroll_grid(0.0)
    }

    /// Opens the filter, its field focused; closes it, the highlight kept on its project.
    pub(super) fn grid_find(&mut self, open: bool) -> Task<Message> {
        self.gallery.menu = None;
        self.delete_armed = None;
        if open {
            self.gallery.finding = true;
            self.gallery.picked = false;
            return super::super::keys::focus_in(super::super::keys::SCREENS_ROOT, FIND_ID);
        }
        let at = self.gallery_cells().get(self.gallery.focus).cloned();
        self.gallery.finding = false;
        self.gallery.filter.clear();
        self.gallery.keyed = Some(Keyed::default());
        let cells = self.gallery_cells();
        // (A version found that is folded away again: the project standing for its family.)
        let stands = |id: &str| self.family_of(id).and_then(|f| cells_first_of(&self.gallery.listed, &f.id));
        let place = |c: &Slot| cells.iter().position(|x| x == c);
        let to = at.and_then(|a| match &a {
            Slot::Project(id) => place(&a).or_else(|| stands(id).and_then(|s| place(&Slot::Project(s)))),
            Slot::New => place(&a),
        });
        self.gallery.focus = to.unwrap_or(1).min(cells.len().saturating_sub(1));
        self.scroll_to_highlight()
    }

    /// A key while the filter is open: over the cells found, or enter on one.
    pub(super) fn find_key(&mut self, key: &Key, shift: bool) -> Task<Message> {
        let cells = self.gallery_cells();
        if key == &Key::Named(Named::Enter) {
            return match cells.get(self.gallery.focus) {
                Some(Slot::Project(id)) => self.gallery_open(&id.clone()),
                Some(Slot::New) => {
                    self.gallery_new();
                    Task::none()
                }
                None => Task::none(),
            };
        }
        let Some(to) = moved(self.gallery.focus, cells.len(), self.gallery.cols.get(), key, shift) else { return Task::none() };
        self.gallery.focus = to;
        self.gallery.entry = false;
        self.gallery.picked = true;
        self.gallery.menu = None;
        self.scroll_to_highlight()
    }

    /// The filter's keys, taken before its field has them.
    pub(super) fn find_field_keys(&self) -> Option<crate::ui::catch::KeyMap<'static, Message>> {
        let g = &self.gallery;
        if !g.finding || g.renaming.is_some() || g.menu.is_some() || self.view.popup.is_some() {
            return None;
        }
        let picked = g.picked;
        Some(Box::new(move |key: &Key, mods: Modifiers| find_msg(key, mods, picked).map(Message::Gallery)))
    }

    /// The pointer came onto a tile (or a tile under the pointer).
    pub(super) fn pointer_on(&mut self, u: Under) {
        if let Some(k) = &mut self.gallery.keyed {
            k.0 = Some(u);
            return;
        }
        match u {
            Under::Cell(i) => {
                self.gallery.focus = i;
                self.gallery.entry = false;
            }
            Under::Room => self.gallery.entry = true,
        }
    }

    pub(super) fn pointer_moved(&mut self) {
        if let Some(Keyed(Some(u))) = self.gallery.keyed.take() {
            self.pointer_on(u);
        }
    }

    fn scroll_grid(&mut self, y: f32) -> Task<Message> {
        self.gallery.scroll = y;
        iced::widget::operation::scroll_to(SCROLL_ID, iced::widget::operation::AbsoluteOffset { x: None, y: Some(y) })
    }

    /// Scrolls the highlight into sight, if it is not.
    pub(super) fn scroll_to_highlight(&mut self) -> Task<Message> {
        let g = &self.gallery;
        let row = if g.entry { 0 } else { g.focus / g.cols.get().max(1) };
        let Some(y) = into_sight(row, g.scroll, g.shown_h.get()) else { return Task::none() };
        self.gallery.keyed = Some(Keyed::default());
        self.scroll_grid(y)
    }

    /// The header over the projects: their name and number, a thin line to the glass at its end;
    /// the filter open, its field in the line's place and a cross in the glass'.
    fn grid_head(&self, n: usize) -> Element<'_, Message> {
        let g = |m: GalleryMsg| Message::Gallery(m);
        let open = self.gallery.finding;
        let line: Element<'_, Message> = if open {
            text_input("name, key or tag", &self.gallery.filter)
                .id(FIND_ID)
                .on_input(move |s| g(GalleryMsg::Filter(s)))
                .ruled(TEXT_SM, [3.0, 4.0])
                .width(Length::Fill)
                .into()
        } else {
            container(space()).width(Length::Fill).height(1).style(|_: &iced::Theme| container::Style::from(theme::line())).into()
        };
        let (glyph, tip) = if open { (Icon::Close, "close  esc") } else { (Icon::Search, "search  /") };
        let glass = button(container(icon(glyph, 15.0, theme::text_dim())).center(Length::Fill)).width(22).height(22).padding(0);
        let glass = glass.style(theme::icon_button(false)).on_press(g(GalleryMsg::Find(!open)));
        let glass = tipped(glass, tip);
        let import = button(container(icon(Icon::Import, 15.0, theme::text_dim())).center(Length::Fill)).width(22).height(22).padding(0);
        let import = tipped(import.style(theme::icon_button(false)).on_press(Message::Bundle(BundleMsg::Import)), "import a project  .tgp");
        let name = row![
            text("your projects").type_size(TEXT_SM).font(theme::heading()).color(theme::text_dim()),
            text(n.to_string()).type_size(TEXT_SM).color(theme::text_faint())
        ]
        .spacing(8);
        row![name, line, row![import, glass].spacing(6)].spacing(12).height(HEAD_H).align_y(Alignment::Center).into()
    }

    /// Row `r` of the projects' cells.
    fn grid_row<'a>(&'a self, r: usize, cols: usize, cells: &[Slot], fams: &[Option<String>]) -> Element<'a, Message> {
        let mut line = Row::new().align_y(Alignment::Start);
        for (i, c) in cells.iter().enumerate().skip(r * cols).take(cols) {
            // Each tile is slightly translucent (see `tile::halves_skin`): the wordmark and its
            // glow show through it, dimmed. Folded versions peek out into the gap, so every tile
            // keeps its column (and the glow pad its edge).
            let peek = if matches!(c, Slot::Project(id) if self.folded(id)) { tile::STACK } else { 0.0 };
            let half = GAP / 2.0;
            let cell = container(self.cell_view(i, c, true)).padding(Padding { top: half, left: half, right: half - peek, bottom: half - peek });
            line = line.push(match &fams[i] {
                Some(f) => {
                    let joined = |k: Option<usize>| k.filter(|k| k / cols == r).and_then(|k| fams.get(k)).is_some_and(|x| x.as_ref() == Some(f));
                    let (left, right) = (joined(i.checked_sub(1)), joined(Some(i + 1)));
                    cell.style(move |_: &iced::Theme| family_ground(left, right))
                }
                None => cell,
            });
        }
        line.into()
    }

    /// The header and the tiles, in `size`.
    pub(super) fn welcome_grid(&self, size: Size) -> Element<'_, Message> {
        let cells = self.gallery_cells();
        // The first column is the entries' (see `entry`); the projects fill the rest.
        let cols = grid_cols(size.width) - 1;
        self.gallery.cols.set(cols);
        // Each cell in half the gap all round, so an unfolded family's cells can share a quiet
        // ground that runs through the gaps between them.
        let fams = self.unfolded_families(&cells);
        let n_rows = cells.len().div_ceil(cols);
        // Short of the height: a little above the middle, as a page sits.
        let content = HEAD_H + n_rows.max(entry::ENTRIES.len()) as f32 * ROW_H + TAIL;
        let first_run = self.gallery.listed.is_empty();
        let top = ((size.height - content) * 0.4).max(4.0);
        let shown = (size.height - top - HEAD_H).max(0.0);
        self.gallery.shown_h.set(shown);
        let seen = (self.gallery.scroll - ROW_H)..(self.gallery.scroll + shown + ROW_H);
        let mut rows = Column::new();
        for r in 0..n_rows {
            let y = r as f32 * ROW_H;
            let in_sight = y + ROW_H > seen.start && y < seen.end;
            rows = rows.push(if in_sight { self.grid_row(r, cols, &cells, &fams) } else { space().width(1).height(ROW_H).into() });
        }
        if cells.is_empty() {
            rows = rows.push(container(text("no matches").type_size(TEXT_SM).color(theme::text_faint())).padding(GAP / 2.0));
        }
        let unit = tile::TILE_W + GAP;
        let width = (cols + 1) as f32 * unit + ENTRY_GAP;
        let n = cells.iter().filter(|c| matches!(c, Slot::Project(_))).count();
        let head = if first_run { first_heading() } else { self.grid_head(n) };
        let head = container(head).id(HEAD_ID).width(cols as f32 * unit - GAP);
        let head = container(head).width(width).padding(Padding { left: unit + ENTRY_GAP + GAP / 2.0, ..Padding::ZERO });
        let body = container(row![self.entry_column(GAP), space().width(ENTRY_GAP), rows].align_y(Alignment::Start)).width(width);
        let list = theme::scroll(container(body).center_x(Length::Fill).padding(Padding { bottom: TAIL, ..Padding::ZERO }))
            .id(SCROLL_ID)
            .on_scroll(|v| Message::Gallery(GalleryMsg::Scrolled(v.absolute_offset().y)))
            .height(Length::Fill);
        column![container(head).center_x(Length::Fill).padding(Padding { top, ..Padding::ZERO }), list].into()
    }
}

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;
