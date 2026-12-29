//! An effect chain's rows, reorderable by dragging their headers (see `app::fx_order`).
//!
//! Wraps the column of the chain's rows (each a header over its controls while open). Its own
//! layout is the column's, so every row's place and height is known as drawn, folded or open:
//! the drag's arithmetic is `model::fx_order`.
//!
//! - Resting on a header shows a grip in the margin left of it: two thin lines, like the
//!   arrangement's edge handles. A press on the grip drags at once; a press elsewhere on the
//!   header (its name, its line) drags once the pointer has moved a few points, so a click
//!   still does what it does there (the header is told the press is over, and folds nothing). Its buttons
//!   ([`HEAD_WORDS`]) and the controls under it never drag the row.
//! - While dragging, the row's header lifts and follows the pointer, its place dims, and a
//!   thin glowing line shows where it lands; release drops it ([`Chain::on_move`]: from, to),
//!   escape cancels. Nothing is asked of the app until the drop.
//! - Alt ↑ / alt ↓ with the pointer on a header moves that row one place.
//! - Main's chain has two sections: one child of the column, the divider, is not an effect
//!   ([`Chain::divider`]). A row let go above it goes to the first section, below it to the
//!   second, also when its place in the chain stays the same.
//! - A right press on a header asks for its menu ([`Chain::on_menu`], the place in the window).

use crate::model::fx_order;
use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell};
use iced::keyboard::{self, key::Named};
use iced::{Border, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, mouse};

/// The grip's width, in the margin left of a header.
pub const GRIP_W: f32 = 10.0;
/// How far a press on the header moves before it is a drag (a click short of it).
pub const THRESHOLD: f32 = 4.0;
/// A header's parts (`app::panel::rows::row_head`) before its buttons: its name and its line.
const HEAD_WORDS: usize = 2;
/// How far the dragged header lifts off the line it follows.
const LIFT: f32 = 2.0;

pub struct Chain<'a, M> {
    content: Element<'a, M>,
    divider: Option<usize>,
    on_move: Box<dyn Fn(usize, usize, bool) -> M + 'a>,
    on_menu: Box<dyn Fn(usize, Point) -> M + 'a>,
}

/// `rows` (the chain's column: each child a row whose first child is its header), reorderable;
/// `divider`: how many effects are before the child between the two sections. `on_move`: from,
/// to, and whether past the divider.
pub fn chain<'a, M: 'a>(
    rows: impl Into<Element<'a, M>>,
    divider: Option<usize>,
    on_move: impl Fn(usize, usize, bool) -> M + 'a,
    on_menu: impl Fn(usize, Point) -> M + 'a,
) -> Chain<'a, M> {
    Chain { content: rows.into(), divider, on_move: Box::new(on_move), on_menu: Box::new(on_menu) }
}

/// A press on a header, not a drag yet.
#[derive(Clone, Copy, Debug)]
struct Press {
    row: usize,
    at: Point,
}

/// A drag: the row, where it was taken (y), where the pointer is, and where it would land.
#[derive(Clone, Copy, Debug)]
struct Drag {
    row: usize,
    grab: f32,
    y: f32,
    ins: usize,
    /// Past the divider.
    second: bool,
}

#[derive(Default)]
struct State {
    press: Option<Press>,
    drag: Option<Drag>,
    /// The pointer in the window (as the events have it: inside a scrollable the cursor the
    /// widget is given is in the content's coordinates), for the menu's place.
    window_at: Option<Point>,
}

/// The divider's bounds.
fn divider_at(layout: Layout<'_>, divider: Option<usize>) -> Option<Rectangle> {
    Some(layout.children().next()?.children().nth(divider?)?.bounds())
}

/// Each row's bounds and its header's (not the divider's).
fn rows(layout: Layout<'_>, divider: Option<usize>) -> Vec<(Rectangle, Rectangle)> {
    let Some(col) = layout.children().next() else { return Vec::new() };
    col.children()
        .enumerate()
        .filter_map(|(k, r)| (Some(k) != divider).then_some(r))
        .map(|r| {
            let b = r.bounds();
            (b, r.children().next().map_or(b, |h| h.bounds()))
        })
        .collect()
}

/// A header with its grip (the margin left of it).
fn with_grip(h: Rectangle) -> Rectangle {
    Rectangle { x: h.x - GRIP_W, width: h.width + GRIP_W, ..h }
}

/// The row whose header (or grip) is under `p`, and whether it is the grip.
fn header_at(rows: &[(Rectangle, Rectangle)], p: Point) -> Option<(usize, bool)> {
    rows.iter().position(|(_, h)| with_grip(*h).contains(p)).map(|k| (k, rows.get(k).is_some_and(|(_, h)| p.x < h.x)))
}

/// The parts of a row's header (`app::panel::rows::row_head`: hung out, a button, its column,
/// the line of parts first).
fn parts(row: Layout<'_>) -> Option<Layout<'_>> {
    let hung = row.children().next()?;
    hung.children().next()?.children().next()?.children().next()
}

/// Whether `p` is on one of the headers' buttons (all of a header's parts after its words).
fn on_button(layout: Layout<'_>, p: Point) -> bool {
    let Some(col) = layout.children().next() else { return false };
    let mut heads = col.children().filter_map(parts);
    heads.any(|head| head.bounds().contains(p) && head.children().skip(HEAD_WORDS).any(|b| b.bounds().contains(p)))
}

fn spans(rows: &[(Rectangle, Rectangle)]) -> Vec<(f32, f32)> {
    rows.iter().map(|(b, _)| (b.y, b.height)).collect()
}

/// Whether the pointer at `y` is past the divider `line`.
fn past(line: Option<Rectangle>, y: f32) -> bool {
    line.is_some_and(|l| y > l.y + l.height / 2.0)
}

impl<M: Clone> Chain<'_, M> {
    fn begin(&self, state: &mut State, row: usize, y: f32, shell: &mut Shell<'_, M>) {
        state.press = None;
        state.drag = Some(Drag { row, grab: y, y, ins: row, second: self.second(row) });
        shell.request_redraw();
    }

    /// Whether effect `row` is past the divider.
    fn second(&self, row: usize) -> bool {
        self.divider.is_some_and(|d| row >= d)
    }

    /// Whether the drag would change something, let go now.
    fn moves(&self, d: &Drag) -> bool {
        fx_order::place_after(d.row, d.ins) != d.row || d.second != self.second(d.row)
    }

    /// Where the line of a drag is drawn: between two rows, at a section's own end by the divider.
    fn line_y(&self, d: &Drag, layout: Layout<'_>) -> Option<f32> {
        let all = spans(&rows(layout, self.divider));
        match (self.divider, divider_at(layout, self.divider)) {
            (Some(at), Some(line)) if at == d.ins => Some(if d.second {
                line.y + line.height + 2.0
            } else {
                at.checked_sub(1).and_then(|k| all.get(k)).map_or(line.y - 2.0, |(top, h)| (top + h + line.y) / 2.0)
            }),
            _ => fx_order::line_y(&all, d.ins),
        }
    }

    /// While dragging: everything goes here (the rows underneath see none of it).
    ///
    /// The pointer is read from `cursor`, not the event: inside a scrolled panel only the cursor
    /// is in the rows' coordinates (and outside it, it is still there, levitating).
    fn dragging(&self, state: &mut State, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, shell: &mut Shell<'_, M>) -> bool {
        let Some(d) = state.drag.as_mut() else { return false };
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(p) = cursor.land().position() {
                    d.y = p.y;
                    d.ins = fx_order::insertion(&spans(&rows(layout, self.divider)), p.y);
                    d.second = past(divider_at(layout, self.divider), p.y);
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if self.moves(d) {
                    shell.publish((self.on_move)(d.row, fx_order::place_after(d.row, d.ins), d.second));
                }
                state.drag = None;
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(Named::Escape), .. }) => {
                state.drag = None;
                shell.request_redraw();
            }
            // Scrolling under the drag goes on.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => return false,
            _ => return true,
        }
        shell.capture_event();
        true
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Chain<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        let size = node.size();
        layout::Node::with_children(size, vec![node])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let Some(inner) = layout.children().next() else { return };
        let state = tree.state.downcast_mut::<State>();
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            state.window_at = Some(*position);
        }
        if self.dragging(state, event, layout, cursor, shell) {
            return;
        }
        let all = rows(layout, self.divider);
        let over = cursor.position().and_then(|p| header_at(&all, p));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => match (over, cursor.position()) {
                (Some((k, true)), Some(p)) => {
                    self.begin(state, k, p.y, shell);
                    shell.capture_event();
                    return;
                }
                (Some((k, false)), Some(at)) if !on_button(layout, at) => state.press = Some(Press { row: k, at }),
                _ => state.press = None,
            },
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(p) = state.press
                    && let Some(position) = cursor.land().position()
                    && (position.y - p.at.y).abs() >= THRESHOLD
                {
                    // The buttons under the press let it go, unclicked.
                    let off = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
                    self.content.as_widget_mut().update(&mut tree.children[0], &off, inner, mouse::Cursor::Unavailable, renderer, clipboard, shell, viewport);
                    let state = tree.state.downcast_mut::<State>();
                    self.begin(state, p.row, p.at.y, shell);
                    if let Some(d) = state.drag.as_mut() {
                        d.y = position.y;
                        d.ins = fx_order::insertion(&spans(&all), position.y);
                        d.second = past(divider_at(layout, self.divider), position.y);
                    }
                    shell.capture_event();
                    return;
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => state.press = None,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let (Some((k, _)), Some(p)) = (over, state.window_at.or_else(|| cursor.land().position())) {
                    shell.publish((self.on_menu)(k, p));
                    shell.capture_event();
                    return;
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(n @ (Named::ArrowUp | Named::ArrowDown)), modifiers, .. })
                if modifiers.alt() && !modifiers.command() =>
            {
                if let Some((k, _)) = over {
                    let up = *n == Named::ArrowUp;
                    // Next to the divider: over it, its place in the chain the same.
                    let over = self.divider.is_some_and(|d| if up { k == d } else { k + 1 == d });
                    let to = if over {
                        Some(k)
                    } else if up {
                        k.checked_sub(1)
                    } else {
                        Some(k + 1).filter(|t| *t < all.len())
                    };
                    if let Some(to) = to {
                        shell.publish((self.on_move)(k, to, self.second(k) != over));
                    }
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
        }
        self.content.as_widget_mut().update(&mut tree.children[0], event, inner, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if state.drag.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if cursor.position().and_then(|p| header_at(&rows(layout, self.divider), p)).is_some_and(|(_, grip)| grip) {
            return mouse::Interaction::Grab;
        }
        let Some(inner) = layout.children().next() else { return mouse::Interaction::None };
        self.content.as_widget().mouse_interaction(&tree.children[0], inner, cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let Some(inner) = layout.children().next() else { return };
        let state = tree.state.downcast_ref::<State>();
        let all = rows(layout, self.divider);
        let Some(d) = state.drag else {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, inner, cursor, viewport);
            if let Some((k, grip)) = cursor.position().and_then(|p| header_at(&all, p))
                && let Some((_, h)) = all.get(k)
            {
                draw_grip(renderer, *h, grip);
            }
            return;
        };
        // Nothing hovers under a drag.
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, inner, mouse::Cursor::Unavailable, viewport);
        let Some((_, head)) = all.get(d.row).copied() else { return };
        // Its place, dimmed.
        quad(renderer, head, theme::fade(theme::background(), 0.6), 4.0);
        // Where it lands: a line past both ends of the rows, so the lifted header over it
        // leaves its ends showing (and it glows through).
        if self.moves(&d)
            && let Some(y) = self.line_y(&d, layout)
        {
            let b = inner.bounds();
            renderer.with_layer(Rectangle { x: b.x - GRIP_W - 8.0, y: y - 4.0, width: b.width + GRIP_W + 16.0, height: 8.0 }, |r| {
                quad(r, Rectangle { x: b.x - GRIP_W - 6.0, y: y - 2.5, width: b.width + GRIP_W + 12.0, height: 5.0 }, theme::fade(theme::accent(), 0.14 * theme::glow().max(0.5)), 2.5);
                quad(r, Rectangle { x: b.x - GRIP_W - 4.0, y: y - 0.5, width: b.width + GRIP_W + 8.0, height: 1.0 }, theme::accent(), 0.0);
            });
        }
        // The header, lifted, following the pointer.
        let dy = d.y - d.grab - LIFT;
        let lifted = Rectangle { y: head.y + dy, ..head };
        let ground = Rectangle { x: lifted.x - GRIP_W, width: lifted.width + GRIP_W + 2.0, y: lifted.y - 1.0, height: lifted.height + 2.0 };
        renderer.with_layer(Rectangle { x: ground.x - 8.0, y: ground.y - 8.0, width: ground.width + 16.0, height: ground.height + 16.0 }, |r| {
            quad(r, ground, theme::fade(theme::background(), 0.8), 4.0);
            r.fill_quad(
                Quad {
                    bounds: ground,
                    border: Border { color: theme::fade(theme::accent(), 0.45), width: 1.0, radius: 4.0.into() },
                    shadow: Shadow { color: theme::panel_shadow(), offset: Vector::new(0.0, 3.0), blur_radius: 8.0 },
                    snap: true,
                },
                theme::popover_fill(),
            );
        });
        renderer.with_layer(ground, |r| {
            r.with_translation(Vector::new(0.0, dy), |r| {
                self.content.as_widget().draw(&tree.children[0], r, theme, style, inner, mouse::Cursor::Unavailable, viewport);
            });
            draw_grip(r, lifted, true);
        });
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        if let Some(inner) = layout.children().next() {
            self.content.as_widget_mut().operate(&mut tree.children[0], inner, renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let inner = layout.children().next()?;
        self.content.as_widget_mut().overlay(&mut tree.children[0], inner, renderer, viewport, translation)
    }
}

fn quad(r: &mut Renderer, bounds: Rectangle, color: iced::Color, radius: f32) {
    r.fill_quad(Quad { bounds, border: Border { radius: radius.into(), ..Border::default() }, shadow: Shadow::default(), snap: true }, color);
}

/// The grip left of header `h`: two thin lines (lit: brighter, with a faint glow).
fn draw_grip(r: &mut Renderer, h: Rectangle, lit: bool) {
    let ink = if lit { theme::text() } else { theme::text_faint() };
    let (cx, cy) = (h.x - GRIP_W / 2.0, (h.y + h.height / 2.0).round());
    for y in [cy - 2.0, cy + 1.0] {
        let line = Rectangle { x: (cx - 3.0).round(), y, width: 6.0, height: 1.0 };
        if lit {
            quad(r, Rectangle { x: line.x - 1.5, y: y - 1.5, width: 9.0, height: 4.0 }, theme::fade(ink, 0.12 * theme::glow().max(0.6)), 2.0);
        }
        quad(r, line, ink, 0.5);
    }
}

impl<'a, M: Clone + 'a> From<Chain<'a, M>> for Element<'a, M> {
    fn from(c: Chain<'a, M>) -> Self {
        Element::new(c)
    }
}

#[cfg(test)]
mod tests {
    use super::{header_at, with_grip};
    use iced::{Point, Rectangle};

    #[test]
    fn a_header_is_found_with_its_grip_and_a_body_is_not_a_header() {
        let row = |y: f32, h: f32| (Rectangle { x: 20.0, y, width: 200.0, height: h }, Rectangle { x: 20.0, y, width: 200.0, height: 20.0 });
        let rows = [row(0.0, 20.0), row(26.0, 120.0)];
        assert_eq!(header_at(&rows, Point::new(15.0, 30.0)), Some((1, true)), "the grip");
        assert_eq!(header_at(&rows, Point::new(60.0, 30.0)), Some((1, false)), "the header");
        assert_eq!(header_at(&rows, Point::new(60.0, 80.0)), None, "the open row's controls");
        assert_eq!(header_at(&rows, Point::new(5.0, 5.0)), None, "left of the grip");
        assert!(with_grip(rows[0].1).contains(Point::new(10.5, 1.0)));
    }
}
