//! The welcome screen's first column: ways in that are not projects. The piano room (its door:
//! a press or enter opens it, see `app::piano_room`), the manual (a press opens it in the browser,
//! see [`MANUAL_URL`]), then one that is not there yet, a tutorial project (dimmed, "soon", inert).
//!
//! They are tiles of the projects' size and build (see `ui::tile`), set apart as a group: no
//! shadow, a thinner, quieter edge. Where a project has its picture the piano room has its own:
//! the room at its defaults, drawn by its own renderer and standing still (`room3d::still`), over
//! the whole tile, its words on the fading floor; the other two a line drawing.
//! The column scrolls with the projects (at the least heights three tiles do not fit beside a
//! fixed grid), and the keyboard reaches the piano room's tile as a cell before the first:
//! left from the first cell, tab round, enter opens.

use super::{GalleryMsg, Message, Tangents};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _, fade, ink};
use crate::ui::tile;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::{Column, button, canvas as canvas_w, column, container, mouse_area, space, stack, text, tooltip};
use iced::{Background, Border, Element, Length, Point, Rectangle, Renderer, Shadow, Theme, mouse};

/// Where the manual is, opened in the system's browser.
pub const MANUAL_URL: &str = "https://tangents-beta.netlify.app/manual/";

/// The piano room's words on its picture.
pub const WORDS_ID: &str = "welcome.room.words";

/// The entries, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Room,
    Manual,
    Tutorial,
}

/// The column, top to bottom.
pub const ENTRIES: [Entry; 3] = [Entry::Room, Entry::Manual, Entry::Tutorial];

impl Entry {
    pub fn label(self) -> &'static str {
        match self {
            Entry::Room => "piano room",
            Entry::Tutorial => "tutorial",
            Entry::Manual => "manual",
        }
    }

    /// The line under the name.
    pub fn caption(self) -> &'static str {
        match self {
            Entry::Room => "zone out or lock in",
            Entry::Manual => "how it all works",
            Entry::Tutorial => "soon",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Entry::Room => crate::app::nav::ROOM_TIP,
            Entry::Manual => "the manual, in your browser",
            Entry::Tutorial => "coming soon",
        }
    }

    /// What a press does (the placeholder: nothing).
    pub fn action(self) -> Option<Message> {
        match self {
            Entry::Room => Some(Message::Room(crate::app::piano_room::RoomMsg::Enter)),
            Entry::Manual => Some(Message::Credits(crate::app::credits::CreditsMsg::Link(MANUAL_URL))),
            Entry::Tutorial => None,
        }
    }
}

/// An entry tile's frame: the halves' two grounds, a thinner, quieter edge and no shadow; lit by
/// hover and the keyboard's highlight as the project tiles are.
fn skin(focused: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (top, bottom) = tile::grounds(match status {
            button::Status::Pressed => 0.12,
            _ if hot || focused => 0.05,
            _ => 0.0,
        });
        let edge = match (focused, hot, status) {
            (true, ..) => theme::accent(),
            (_, true, _) => ink(48),
            (_, _, button::Status::Disabled) => ink(9),
            _ => ink(14),
        };
        button::Style {
            background: Some(Background::Gradient(iced::Gradient::Linear(theme::step_down(0.5, top, bottom)))),
            text_color: theme::text(),
            border: Border { color: edge, width: if focused { 1.25 } else { 0.75 }, radius: tile::RADIUS.into() },
            shadow: if focused { Shadow { color: fade(theme::accent(), 0.3), offset: iced::Vector::ZERO, blur_radius: 12.0 } } else { Shadow::default() },
            snap: true,
        }
    }
}

/// A line drawing for an entry without a picture (static), fainter while it is not there yet.
pub struct Glyph {
    pub entry: Entry,
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = if self.entry == Entry::Manual { theme::text_dim() } else { theme::text_faint() };
        let stroke = Stroke { width: 1.1, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_color(c) };
        // A 64 × 64 box of design units, centred.
        let k = (bounds.height / 64.0).min(bounds.width / 64.0) * 0.86;
        let o = Point::new(bounds.width / 2.0 - 32.0 * k, bounds.height / 2.0 - 32.0 * k);
        let p = |x: f32, y: f32| Point::new(o.x + x * k, o.y + y * k);
        let line = |pts: &[(f32, f32)]| {
            Path::new(|b| {
                for (i, (x, y)) in pts.iter().enumerate() {
                    if i == 0 { b.move_to(p(*x, *y)) } else { b.line_to(p(*x, *y)) }
                }
            })
        };
        match self.entry {
            // Its tile has the room itself (see `entry_tile`).
            Entry::Room => {}
            Entry::Tutorial => {
                // A path through three steps, the last a flag.
                let path = Path::new(|b| {
                    b.move_to(p(10.0, 50.0));
                    b.bezier_curve_to(p(24.0, 50.0), p(20.0, 32.0), p(32.0, 32.0));
                    b.bezier_curve_to(p(44.0, 32.0), p(40.0, 16.0), p(52.0, 16.0));
                });
                f.stroke(&path, stroke);
                for (x, y) in [(10.0, 50.0), (32.0, 32.0)] {
                    f.stroke(&Path::circle(p(x, y), 2.6 * k), stroke);
                }
                f.stroke(&line(&[(52.0, 16.0), (52.0, 4.0), (60.0, 7.0), (52.0, 10.0)]), stroke);
            }
            Entry::Manual => {
                // An open book, a few lines on each page.
                f.stroke(&line(&[(32.0, 16.0), (32.0, 52.0)]), stroke);
                let page = |s: f32| {
                    Path::new(|b| {
                        b.move_to(p(32.0, 16.0));
                        b.quadratic_curve_to(p(32.0 + s * 12.0, 10.0), p(32.0 + s * 24.0, 14.0));
                        b.line_to(p(32.0 + s * 24.0, 48.0));
                        b.quadratic_curve_to(p(32.0 + s * 12.0, 45.0), p(32.0, 52.0));
                    })
                };
                f.stroke(&page(-1.0), stroke);
                f.stroke(&page(1.0), stroke);
                let thin = Stroke { width: 0.8, ..stroke };
                for y in [22.0, 28.0, 34.0, 40.0] {
                    f.stroke(&line(&[(13.0, y + 1.0), (28.0, y)]), thin);
                    f.stroke(&line(&[(36.0, y), (51.0, y + 1.0)]), thin);
                }
            }
        }
        vec![f.into_geometry()]
    }
}

impl Tangents {
    /// One entry's tile.
    fn entry_tile(&self, e: Entry) -> Element<'_, Message> {
        let focused = e == Entry::Room && self.gallery.entry;
        let live = e.action().is_some();
        let (name, sub) = if live { (theme::text(), theme::text_dim()) } else { (theme::text_faint(), theme::text_faint()) };
        let line = |s: &'static str, px: f32, ink| tile::centred(text(s).type_size(px).color(ink));
        let words = tile::lines([line(e.label(), TEXT_SM + 1.0, name), line(e.caption(), CAPTION, sub)]);
        let inside: Element<'_, Message> = if e == Entry::Room {
            // The room fills the tile, its words on it, in the middle of the lower half.
            let room = container(crate::ui::room3d::still(Tangents::room_default_scene(), tile::CORNER)).padding(tile::EDGE);
            let words = container(container(words).id(WORDS_ID)).center_y(tile::HALF_H);
            stack![room, column![space().height(tile::HALF_H), words]].into()
        } else {
            tile::halves(canvas_w(Glyph { entry: e }).width(Length::Fill).height(Length::Fill), words, tile::HALF_H)
        };
        let b = button(inside).padding(0).width(tile::TILE_W).height(tile::GRID_H).style(skin(focused)).on_press_maybe(e.action());
        let b = container(b).id(tile::GRID_ID);
        let b: Element<'_, Message> = if e == Entry::Room { mouse_area(b).on_enter(Message::Gallery(GalleryMsg::FocusRoom)).into() } else { b.into() };
        tooltip(b, container(text(e.tip()).type_size(CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(6).into()
    }

    /// The column of entries, each in half the grid's gap all round (as the project cells).
    pub(super) fn entry_column(&self, gap: f32) -> Element<'_, Message> {
        let mut c = Column::new();
        for e in ENTRIES {
            c = c.push(container(self.entry_tile(e)).padding(gap / 2.0));
        }
        c.into()
    }
}
