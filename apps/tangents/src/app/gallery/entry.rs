//! The welcome screen's first column: ways in that are not projects. The piano room (its door:
//! a press or enter opens it, see `app::piano_room`), then two that are not there yet, a
//! tutorial project and the manual (dimmed, "soon", inert).
//!
//! They are tiles of the projects' size, set apart as a group: on the secondary background,
//! slightly translucent (as the new project's), no shadow, a thinner, quieter edge, a line
//! drawing where a project has its picture, the name under it.
//! The column scrolls with the projects (at the least heights three tiles do not fit beside a
//! fixed grid), and the keyboard reaches the piano room's tile as a cell before the first:
//! left from the first cell, tab round, enter opens.

use super::{GalleryMsg, Message, Tangents};
use crate::ui::theme::{self, CAPTION, TEXT_SM, Typeset as _, fade, ink};
use crate::ui::tile;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::{Column, button, canvas as canvas_w, column, container, mouse_area, text, tooltip};
use iced::{Background, Border, Element, Length, Point, Rectangle, Renderer, Shadow, Theme, mouse};

/// The entries, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Room,
    Tutorial,
    Manual,
}

/// The column, top to bottom.
pub const ENTRIES: [Entry; 3] = [Entry::Room, Entry::Tutorial, Entry::Manual];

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
            Entry::Room => "play, loop bars, keep them",
            Entry::Tutorial | Entry::Manual => "soon",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Entry::Room => crate::app::nav::ROOM_TIP,
            Entry::Tutorial | Entry::Manual => "coming soon",
        }
    }

    /// What a press does (the placeholders: nothing).
    pub fn action(self) -> Option<Message> {
        match self {
            Entry::Room => Some(Message::Room(crate::app::piano_room::RoomMsg::Enter)),
            Entry::Tutorial | Entry::Manual => None,
        }
    }
}

/// An entry tile's frame: the secondary background, slightly translucent, as the new project's; a
/// thinner, quieter edge and no shadow; lit by hover and the keyboard's highlight as the project
/// tiles are.
fn skin(focused: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = tile::way_in(match status {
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
            background: Some(Background::Color(fill)),
            text_color: theme::text(),
            border: Border { color: edge, width: if focused { 1.25 } else { 0.75 }, radius: tile::RADIUS.into() },
            shadow: if focused { Shadow { color: fade(theme::accent(), 0.3), offset: iced::Vector::ZERO, blur_radius: 12.0 } } else { Shadow::default() },
            snap: true,
        }
    }
}

/// An entry's line drawing (static).
pub struct Glyph {
    pub entry: Entry,
    pub lit: bool,
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = match (self.entry.action().is_some(), self.lit) {
            (false, _) => theme::text_faint(),
            (true, true) => theme::text(),
            (true, false) => theme::text_dim(),
        };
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
            Entry::Room => {
                // An upright: the case and its lid, the music desk, the key bed standing out
                // with its keys, the lower panel, toe blocks and two pedals.
                f.stroke(&line(&[(12.0, 34.0), (12.0, 8.0), (52.0, 8.0), (52.0, 34.0)]), stroke);
                f.stroke(&line(&[(12.0, 13.0), (52.0, 13.0)]), stroke);
                f.stroke(&line(&[(20.0, 25.0), (44.0, 25.0), (42.0, 19.0), (22.0, 19.0), (20.0, 25.0)]), stroke);
                f.stroke(&line(&[(8.0, 34.0), (56.0, 34.0), (56.0, 40.0), (8.0, 40.0), (8.0, 34.0)]), stroke);
                let thin = Stroke { width: 0.8, ..stroke };
                for i in 1..16 {
                    let x = 8.0 + 3.0 * i as f32;
                    f.stroke(&line(&[(x, 34.0), (x, 40.0)]), thin);
                }
                for x in [12.5, 15.5, 21.5, 24.5, 27.5, 33.5, 36.5, 42.5, 45.5, 48.5] {
                    f.fill(&Path::rectangle(p(x - 0.7, 34.0), iced::Size::new(1.4 * k, 3.4 * k)), c);
                }
                f.stroke(&line(&[(12.0, 40.0), (12.0, 56.0)]), stroke);
                f.stroke(&line(&[(52.0, 40.0), (52.0, 56.0)]), stroke);
                f.stroke(&line(&[(16.0, 44.0), (48.0, 44.0), (48.0, 52.0), (16.0, 52.0), (16.0, 44.0)]), thin);
                f.stroke(&line(&[(8.0, 56.0), (14.0, 56.0)]), stroke);
                f.stroke(&line(&[(50.0, 56.0), (56.0, 56.0)]), stroke);
                f.stroke(&line(&[(29.0, 53.5), (29.0, 56.0)]), stroke);
                f.stroke(&line(&[(35.0, 53.5), (35.0, 56.0)]), stroke);
            }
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
        let pic = canvas_w(Glyph { entry: e, lit: focused }).width(Length::Fill).height(Length::Fill);
        let (name, sub) = if live { (theme::text(), theme::text_dim()) } else { (theme::text_faint(), theme::text_faint()) };
        let words = column![text(e.label()).type_size(TEXT_SM + 1.0).color(name), text(e.caption()).type_size(CAPTION).color(sub)].spacing(3);
        let b = button(tile::halves(pic, words, tile::HALF_H)).padding(0).width(tile::TILE_W).height(tile::GRID_H).style(skin(focused)).on_press_maybe(e.action());
        let b = container(b).id(tile::GRID_ID);
        let b: Element<'_, Message> = if live { mouse_area(b).on_enter(Message::Gallery(GalleryMsg::FocusRoom)).into() } else { b.into() };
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
