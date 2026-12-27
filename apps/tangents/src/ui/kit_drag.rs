//! The kit editor's sounds, moved by dragging their chips (see `app::kits`): to another place
//! of their instrument, or to another instrument.
//!
//! Wraps the editor's list: a column whose first [`List::rows`] children are the instruments,
//! each its head line over its chips (which wrap). It is made as `fx_chain` is, in two
//! directions: the places are read from the layout as drawn, the drag is the widget's own, and
//! the app hears of it once, at the drop ([`List::on_move`]).
//!
//! - A press on a chip is a drag once the pointer has moved a few points, so a click still
//!   plays the sound, and ‹ and × do what they do. The pointer on a chip shows a grip in the
//!   gap left of it.
//! - While dragging, the chip follows the pointer, its place dims, the instrument under the
//!   pointer is faintly lit and a thin glowing line shows where the sound lands: between two
//!   chips, or, over another instrument's head line, after its last.
//! - Let go anywhere else, or escape: nothing changes.
//! - Held near the list's top or bottom edge, the list scrolls ([`List::on_scroll`]); the wheel
//!   scrolls too.

use crate::ui::fx_chain::THRESHOLD;
use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell};
use iced::keyboard::{self, key::Named};
use iced::time::Instant;
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector, mouse, window};

/// The gap between two chips, across and down (the editor lays them out with it).
pub const GAP: f32 = 6.0;
/// The gap between two instruments (as the editor's).
pub const ROW_GAP: f32 = 8.0;
/// How near the list's edge the pointer scrolls it, and how fast at the edge, in points a second.
const EDGE: f32 = 26.0;
const SPEED: f32 = 520.0;

/// A sound's place: its instrument, and which of its sounds.
pub type Place = (usize, usize);

pub struct List<'a, M> {
    content: Element<'a, M>,
    rows: usize,
    most: usize,
    on_move: Box<dyn Fn(Place, Place) -> M + 'a>,
    on_scroll: Box<dyn Fn(f32) -> M + 'a>,
}

/// `content` (the editor's column, its first `rows` children the instruments), its chips
/// draggable; an instrument takes `most` sounds. `on_move`: the sound's place, and the instrument
/// and the gap it goes to (gap `k`: before the sound now at `k`). `on_scroll`: points down.
pub fn list<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    rows: usize,
    most: usize,
    on_move: impl Fn(Place, Place) -> M + 'a,
    on_scroll: impl Fn(f32) -> M + 'a,
) -> List<'a, M> {
    List { content: content.into(), rows, most, on_move: Box::new(on_move), on_scroll: Box::new(on_scroll) }
}

/// An instrument as drawn: all of it, the foot of its head line, its chips and where they begin.
#[derive(Clone, Debug)]
struct Inst {
    row: Rectangle,
    head: f32,
    left: f32,
    chips: Vec<Rectangle>,
}

/// Where a dragged sound would land.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drop {
    to: Place,
    /// The line drawn there (none where nothing would change, or the instrument is full).
    line: Option<Rectangle>,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    from: Place,
    /// Where the chip was taken, from its corner.
    grab: Vector,
    /// The pointer, in the list's coordinates.
    at: Point,
    drop: Option<Drop>,
    /// The last frame of an edge scroll.
    scrolled: Option<Instant>,
}

#[derive(Default)]
struct State {
    press: Option<(Place, Point)>,
    drag: Option<Drag>,
    hover: Option<Place>,
}

fn insts(layout: Layout<'_>, n: usize) -> Vec<Inst> {
    let Some(col) = layout.children().next() else { return Vec::new() };
    col.children()
        .take(n)
        .map(|r| {
            let row = r.bounds();
            let mut parts = r.children();
            let head = parts.next().map_or(row.y, |h| h.bounds().y + h.bounds().height);
            let chips = parts.next().and_then(|c| c.children().next());
            Inst {
                row,
                head,
                left: chips.map_or(row.x, |c| c.bounds().x),
                chips: chips.map(|c| c.children().map(|x| x.bounds()).collect()).unwrap_or_default(),
            }
        })
        .collect()
}

/// The chip under `p`, the gap left of it (its grip) included, and whether it is the grip.
fn chip_at(insts: &[Inst], p: Point) -> Option<(Place, bool)> {
    insts.iter().enumerate().find_map(|(i, x)| {
        let j = x.chips.iter().position(|c| Rectangle { x: c.x - GAP, width: c.width + GAP, ..*c }.contains(p))?;
        Some(((i, j), x.chips.get(j).is_some_and(|c| p.x < c.x)))
    })
}

/// The upright line left (or right) of chip `c`, in the middle of the gap.
fn beside(c: &Rectangle, right: bool) -> Rectangle {
    let x = if right { c.x + c.width + GAP / 2.0 } else { c.x - GAP / 2.0 };
    Rectangle { x: x - 0.5, y: c.y - 3.0, width: 1.0, height: c.height + 6.0 }
}

/// The gap of `chips` nearest to `p` (reading order, over wrapped lines), and its line.
fn gap(chips: &[Rectangle], p: Point) -> Option<(usize, Rectangle)> {
    // The line of chips `p` is on: the last that begins above it, else the first.
    let top = chips.iter().map(|c| c.y).filter(|y| y - GAP / 2.0 <= p.y).fold(chips.first()?.y, f32::max);
    let on = |c: &Rectangle| (c.y - top).abs() < 1.0;
    // Before the first chip on it whose middle is right of `p`; else after its last.
    match chips.iter().position(|c| on(c) && p.x < c.x + c.width / 2.0) {
        Some(k) => Some((k, beside(chips.get(k)?, false))),
        None => {
            let k = chips.iter().rposition(on)?;
            Some((k + 1, beside(chips.get(k)?, true)))
        }
    }
}

/// Where the sound from `from` lands, let go at `p`; none outside every instrument.
fn landing(insts: &[Inst], from: Place, p: Point, most: usize) -> Option<Drop> {
    let i = insts.iter().position(|x| Rectangle { y: x.row.y - ROW_GAP / 2.0, height: x.row.height + ROW_GAP, ..x.row }.contains(p))?;
    let x = insts.get(i)?;
    let own = i == from.0;
    let (k, line) = match x.chips.last() {
        // Silent: a short line where its first chip will be.
        None => (0, Rectangle { x: x.left, y: x.head + GAP / 2.0, width: 64.0, height: 1.0 }),
        Some(last) if !own && p.y < x.head => (x.chips.len(), beside(last, true)),
        Some(_) => gap(&x.chips, p)?,
    };
    let stays = if own { k == from.1 || k == from.1 + 1 } else { x.chips.len() >= most };
    Some(Drop { to: (i, k), line: (!stays).then_some(line) })
}

/// How fast the list scrolls with the pointer at `y` over what shows of it (`view`), in points a
/// second, down positive; 0 where there is nothing more to show.
fn edge_speed(y: f32, view: Rectangle, all: Rectangle) -> f32 {
    let (above, below) = (view.y + EDGE - y, y - (view.y + view.height - EDGE));
    let at = |d: f32| SPEED * (d / EDGE).min(1.0);
    if above > 0.0 && view.y > all.y + 0.5 {
        -at(above)
    } else if below > 0.0 && view.y + view.height < all.y + all.height - 0.5 {
        at(below)
    } else {
        0.0
    }
}

impl<M: Clone> List<'_, M> {
    /// The drag's pointer and landing, read again (the list may have scrolled under it).
    fn follow(&self, d: &mut Drag, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        // Over what is not shown of the list there is nothing to drop on. The cursor is read
        // landed: over the scrollbar, or outside the list, it levitates.
        let p = cursor.land().position();
        d.at = p.unwrap_or(d.at);
        d.drop = p.filter(|p| viewport.contains(*p)).and_then(|p| landing(&insts(layout, self.rows), d.from, p, self.most));
    }

    /// A frame of a drag: near the list's edge it scrolls, and asks for the next one.
    fn edge_scroll(&self, d: &mut Drag, now: Instant, layout: Layout<'_>, viewport: &Rectangle, shell: &mut Shell<'_, M>) {
        let v = edge_speed(d.at.y, *viewport, layout.bounds());
        if v == 0.0 {
            d.scrolled = None;
            return;
        }
        let dt = d.scrolled.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.05));
        d.scrolled = Some(now);
        if dt > 0.0 {
            shell.publish((self.on_scroll)(v * dt));
        }
        shell.request_redraw();
    }

    /// While dragging, the events that are the drag's; true: taken.
    fn dragging(
        &self,
        state: &mut State,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) -> bool {
        let Some(d) = state.drag.as_mut() else { return false };
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => self.follow(d, layout, cursor, viewport),
            Event::Window(window::Event::RedrawRequested(now)) => {
                self.follow(d, layout, cursor, viewport);
                self.edge_scroll(d, *now, layout, viewport, shell);
                return false;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                self.follow(d, layout, cursor, viewport);
                // A full instrument is told to the app too, which says why nothing moved.
                if let Some(x) = d.drop.filter(|x| x.line.is_some() || x.to.0 != d.from.0) {
                    shell.publish((self.on_move)(d.from, x.to));
                }
                state.drag = None;
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(Named::Escape), .. })
            | Event::Window(window::Event::Unfocused) => state.drag = None,
            // Scrolling under the drag goes on.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) => return false,
            _ => return true,
        }
        shell.request_redraw();
        shell.capture_event();
        true
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for List<'_, M> {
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
        if self.dragging(state, event, layout, cursor, shell, viewport) {
            return;
        }
        if state.drag.is_some() {
            // Nothing hovers under a drag.
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                inner,
                mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            return;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.press = cursor.position().and_then(|p| Some((chip_at(&insts(layout, self.rows), p)?.0, p)));
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => state.press = None,
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let all = insts(layout, self.rows);
                let hover = cursor.position().and_then(|p| chip_at(&all, p)).map(|(at, _)| at);
                if hover != state.hover {
                    state.hover = hover;
                    shell.request_redraw();
                }
                if let Some((from, down)) = state.press
                    && let Some(p) = cursor.land().position()
                    && p.distance(down) >= THRESHOLD
                {
                    state.press = None;
                    state.hover = None;
                    if let Some(c) = all.get(from.0).and_then(|x| x.chips.get(from.1)) {
                        let mut d = Drag { from, grab: down - c.position(), at: p, drop: None, scrolled: None };
                        self.follow(&mut d, layout, cursor, viewport);
                        state.drag = Some(d);
                        // The button under the press lets it go, unclicked.
                        let off = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
                        self.content.as_widget_mut().update(
                            &mut tree.children[0],
                            &off,
                            inner,
                            mouse::Cursor::Unavailable,
                            renderer,
                            clipboard,
                            shell,
                            viewport,
                        );
                        shell.request_redraw();
                        shell.capture_event();
                        return;
                    }
                }
            }
            _ => {}
        }
        self.content.as_widget_mut().update(&mut tree.children[0], event, inner, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if state.drag.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if cursor.position().and_then(|p| chip_at(&insts(layout, self.rows), p)).is_some_and(|(_, grip)| grip) {
            return mouse::Interaction::Grab;
        }
        let Some(inner) = layout.children().next() else { return mouse::Interaction::None };
        self.content.as_widget().mouse_interaction(&tree.children[0], inner, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(inner) = layout.children().next() else { return };
        let state = tree.state.downcast_ref::<State>();
        let all = insts(layout, self.rows);
        let content = |r: &mut Renderer, cursor: mouse::Cursor, viewport: &Rectangle| {
            self.content.as_widget().draw(&tree.children[0], r, theme, style, inner, cursor, viewport)
        };
        let chip = |at: Place| all.get(at.0).and_then(|x| x.chips.get(at.1)).copied();
        let Some(d) = state.drag else {
            content(renderer, cursor, viewport);
            if let Some((at, grip)) = cursor.position().and_then(|p| chip_at(&all, p))
                && let Some(c) = chip(at)
            {
                draw_grip(renderer, c, grip);
            }
            return;
        };
        let line = d.drop.and_then(|x| x.line);
        // The instrument it goes to, faintly lit.
        if line.is_some()
            && let Some(x) = d.drop.and_then(|x| all.get(x.to.0))
        {
            let lit = Rectangle { y: x.row.y - 3.0, height: x.row.height + 6.0, ..x.row };
            if let Some(lit) = lit.intersection(&inner.bounds()) {
                quad(renderer, lit, theme::accent_wash(0.09), theme::RADIUS);
            }
        }
        content(renderer, mouse::Cursor::Unavailable, viewport);
        let Some(home) = chip(d.from) else { return };
        // Its place, dimmed.
        renderer.with_layer(*viewport, |r| quad(r, home, theme::fade(theme::popover_fill(), 0.65), theme::RADIUS));
        // The chip, following the pointer.
        let by = d.at - d.grab - home.position();
        let ghost = home + by;
        renderer.with_layer(ghost.expand(16.0), |r| {
            r.fill_quad(
                Quad {
                    bounds: ghost,
                    border: Border { color: theme::fade(theme::accent(), 0.45), width: 1.0, radius: theme::RADIUS.into() },
                    shadow: Shadow { color: theme::panel_shadow(), offset: Vector::new(0.0, 3.0), blur_radius: 8.0 },
                    snap: true,
                },
                theme::popover_fill(),
            );
        });
        // Its home may be scrolled out of what shows: drawn for its own bounds.
        renderer.with_layer(ghost, |r| r.with_translation(by, |r| content(r, mouse::Cursor::Unavailable, &home)));
        // Where it lands, over the chip, which would hide it.
        if let Some(l) = line {
            renderer.with_layer(*viewport, |r| {
                quad(r, l.expand(2.0), theme::fade(theme::accent(), 0.2 * theme::glow().max(0.5)), 2.5);
                quad(r, l, theme::accent(), 0.0);
            });
        }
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

fn quad(r: &mut Renderer, bounds: Rectangle, color: Color, radius: f32) {
    r.fill_quad(Quad { bounds, border: Border { radius: radius.into(), ..Border::default() }, shadow: Shadow::default(), snap: true }, color);
}

/// The grip in the gap left of chip `c`: two short thin lines, as an effect's (`fx_chain`).
fn draw_grip(r: &mut Renderer, c: Rectangle, lit: bool) {
    let ink = if lit { theme::text() } else { theme::text_faint() };
    let y = (c.y + c.height / 2.0).round();
    for y in [y - 2.0, y + 1.0] {
        quad(r, Rectangle { x: c.x - GAP + 1.0, y, width: GAP - 2.0, height: 1.0 }, ink, 0.0);
    }
}

impl<'a, M: Clone + 'a> From<List<'a, M>> for Element<'a, M> {
    fn from(l: List<'a, M>) -> Self {
        Element::new(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(x: f32, y: f32) -> Rectangle {
        Rectangle { x, y, width: 50.0, height: 20.0 }
    }

    /// A kick of three chips (the third wrapped to a second line), a silent snare, a full rim.
    fn kit() -> Vec<Inst> {
        let row = |y: f32, height: f32| Rectangle { x: 0.0, y, width: 300.0, height };
        vec![
            Inst { row: row(0.0, 72.0), head: 20.0, left: 100.0, chips: vec![chip(100.0, 26.0), chip(156.0, 26.0), chip(100.0, 52.0)] },
            Inst { row: row(80.0, 26.0), head: 100.0, left: 100.0, chips: Vec::new() },
            Inst { row: row(114.0, 46.0), head: 134.0, left: 100.0, chips: vec![chip(100.0, 140.0); 4] },
        ]
    }

    fn at(from: Place, x: f32, y: f32) -> Option<(Place, bool)> {
        landing(&kit(), from, Point::new(x, y), 4).map(|d| (d.to, d.line.is_some()))
    }

    #[test]
    fn a_sound_lands_in_the_gap_nearest_and_after_the_last_on_a_head() {
        // From the rim to the kick: by the gaps, over both lines of chips.
        assert_eq!(at((2, 0), 110.0, 36.0), Some(((0, 0), true)));
        assert_eq!(at((2, 0), 140.0, 36.0), Some(((0, 1), true)));
        assert_eq!(at((2, 0), 290.0, 36.0), Some(((0, 2), true)), "after the first line's last");
        assert_eq!(at((2, 0), 110.0, 60.0), Some(((0, 2), true)), "before the second line's first");
        assert_eq!(at((2, 0), 290.0, 60.0), Some(((0, 3), true)));
        // On its head line: after the last, wherever.
        assert_eq!(at((2, 0), 10.0, 5.0), Some(((0, 3), true)));
        // The silent one takes it; the full one does not (it is named, to say why).
        assert_eq!(at((0, 0), 10.0, 95.0), Some(((1, 0), true)));
        assert_eq!(at((0, 0), 120.0, 145.0).map(|x| (x.0.0, x.1)), Some((2, false)));
        // Outside every instrument: nowhere.
        assert_eq!(at((0, 0), 310.0, 36.0), None);
        assert_eq!(at((0, 0), 110.0, 400.0), None);
    }

    #[test]
    fn beside_itself_a_sound_stays() {
        assert_eq!(at((0, 1), 140.0, 36.0), Some(((0, 1), false)));
        assert_eq!(at((0, 1), 290.0, 36.0), Some(((0, 2), false)));
        assert_eq!(at((0, 1), 110.0, 36.0), Some(((0, 0), true)));
        assert_eq!(at((0, 0), 110.0, 5.0), Some(((0, 0), false)), "its own head line: the gap nearest, not the end");
    }

    #[test]
    fn a_chip_is_found_with_its_grip() {
        assert_eq!(chip_at(&kit(), Point::new(160.0, 30.0)), Some(((0, 1), false)));
        assert_eq!(chip_at(&kit(), Point::new(152.0, 30.0)), Some(((0, 1), true)));
        assert_eq!(chip_at(&kit(), Point::new(120.0, 10.0)), None, "the head line");
    }

    #[test]
    fn the_list_scrolls_at_its_edges_while_there_is_more() {
        let all = Rectangle { x: 0.0, y: 0.0, width: 300.0, height: 900.0 };
        let view = |y: f32| Rectangle { y, height: 300.0, ..all };
        assert_eq!(edge_speed(150.0, view(0.0), all), 0.0);
        assert_eq!(edge_speed(5.0, view(0.0), all), 0.0, "at its top already");
        assert!(edge_speed(290.0, view(0.0), all) > 0.0);
        assert!(edge_speed(205.0, view(200.0), all) < 0.0);
        assert_eq!(edge_speed(890.0, view(600.0), all), 0.0, "at its end");
    }
}
