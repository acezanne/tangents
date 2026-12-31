//! The window's guard: wraps the whole window (see `app::todo_pick`) and owns its top layer,
//! drawn over everything, open popovers included.
//!
//! - **At rest** the window is as it was: events reach the content, the top layer is not drawn
//!   (unless it has something to show: ripples, an outline; it never takes input then). A right
//!   press nothing took, on the window or on an open panel, publishes `on_right` (the small
//!   "create to-do" menu).
//! - **Pick mode**: the pointer is a crosshair over the whole window and nothing underneath gets
//!   any input (no press, no key, no wheel); a drag publishes the rectangle (drawn as a thin
//!   glowing outline while dragging), a click its point, a right click or escape cancels.
//! - The **fore** (the bug: see `ui::bug3d`), while there is one, is drawn over the open panels
//!   too, under the top layer. It gets the pointer first, and keeps only what it captures; where
//!   it shows no pointer of its own the window under it is as without it.
//! - **Modal**: only the top layer's own controls get input (the to-do's text field); escape
//!   cancels; nothing underneath is pressed and no shortcut acts.

use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{self, Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, key};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// What the guard does with input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Off,
    Pick,
    Modal,
}

/// What pick mode reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PickEvent {
    /// A drag over this rectangle (window points).
    Area(Rectangle),
    /// A click (no drag) at this point.
    Click(Point),
    Cancel,
}

/// A drag shorter than this (points) is a click.
pub const DRAG_MIN: f32 = 4.0;

/// Marks, in an operation, where the window's open panels begin (what follows is drawn over
/// the window's content) and where the top layer begins (see [`Finder`]).
pub struct PanelsMark;
pub struct TopMark;

pub struct Guard<'a, M> {
    content: Element<'a, M>,
    top: Element<'a, M>,
    fore: Option<Element<'a, M>>,
    mode: Mode,
    top_live: bool,
    on_right: Option<Box<dyn Fn(Point) -> M + 'a>>,
    on_pick: Box<dyn Fn(PickEvent) -> M + 'a>,
    root: Option<widget::Id>,
}

/// `content` under `top` (drawn only while `top_live` or in pick or modal mode); `on_pick`
/// makes pick mode's messages.
pub fn guard<'a, M: 'a>(content: impl Into<Element<'a, M>>, top: impl Into<Element<'a, M>>, on_pick: impl Fn(PickEvent) -> M + 'a) -> Guard<'a, M> {
    Guard { content: content.into(), top: top.into(), fore: None, mode: Mode::Off, top_live: false, on_right: None, on_pick: Box::new(on_pick), root: None }
}

impl<'a, M> Guard<'a, M> {
    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// What is drawn over the content and its open panels, taking the pointer where it wants it.
    pub fn fore(mut self, fore: Option<Element<'a, M>>) -> Self {
        self.fore = fore;
        self
    }

    /// The top layer has something to draw.
    pub fn live(mut self, live: bool) -> Self {
        self.top_live = live;
        self
    }

    /// A right press nothing took (none: nothing happens).
    pub fn on_right(mut self, f: Option<impl Fn(Point) -> M + 'a>) -> Self {
        self.on_right = f.map(|f| Box::new(f) as Box<dyn Fn(Point) -> M + 'a>);
        self
    }

    /// In modal mode the top layer counts as inside the container with this id (so operations
    /// scoped to it, such as focusing a field, reach the top layer's fields).
    pub fn root(mut self, id: &'static str) -> Self {
        self.root = Some(widget::Id::new(id));
        self
    }
}

/// The guard's own state: a press in pick mode and where the pointer is.
#[derive(Default)]
struct State {
    press: Option<Point>,
    at: Point,
}

impl<M: Clone> Widget<M, Theme, Renderer> for Guard<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        [&self.content, &self.top].into_iter().chain(&self.fore).map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let kids: Vec<_> = [&self.content, &self.top].into_iter().chain(&self.fore).collect();
        tree.diff_children(&kids);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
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
        // Pick and modal mode: the top layer (an overlay) takes everything first.
        if self.mode != Mode::Off {
            return;
        }
        let Some(inner) = layout.children().next() else { return };
        self.content.as_widget_mut().update(&mut tree.children[0], event, inner, cursor, renderer, clipboard, shell, viewport);
        if shell.is_event_captured() {
            return;
        }
        if let (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)), Some(on_right)) = (event, &self.on_right)
            && let Some(p) = cursor.position_over(layout.bounds())
        {
            shell.publish(on_right(p));
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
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
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, inner, cursor, viewport);
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        let Some(inner) = layout.children().next() else { return };
        self.content.as_widget_mut().operate(&mut tree.children[0], inner, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let Guard { content, top, fore, mode, top_live, on_right, on_pick, root } = self;
        let (on_right, on_pick, root): (&'b Option<_>, &'b Box<_>, &'b Option<widget::Id>) = (on_right, on_pick, root);
        let state = tree.state.downcast_mut::<State>();
        let [content_tree, top_tree, fore_tree @ ..] = &mut tree.children[..] else { return None };
        let fore = fore.as_mut().zip(fore_tree.first_mut());
        let inner_layout = layout.children().next()?;
        let inner = content.as_widget_mut().overlay(content_tree, inner_layout, renderer, viewport, translation);
        if inner.is_none() && *mode == Mode::Off && !*top_live && fore.is_none() {
            return None;
        }
        Some(overlay::Element::new(Box::new(Top {
            inner,
            top,
            tree: top_tree,
            fore,
            state,
            mode: *mode,
            live: *top_live,
            on_right: on_right.as_deref(),
            on_pick: &**on_pick,
            root: root.as_ref(),
        })))
    }
}

impl<'a, M: Clone + 'a> From<Guard<'a, M>> for Element<'a, M> {
    fn from(g: Guard<'a, M>) -> Self {
        Element::new(g)
    }
}

/// The top layer over the window's open panels.
struct Top<'a, 'b, M> {
    inner: Option<overlay::Element<'b, M, Theme, Renderer>>,
    top: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    /// The fore and its tree.
    fore: Option<(&'b mut Element<'a, M>, &'b mut Tree)>,
    state: &'b mut State,
    mode: Mode,
    live: bool,
    on_right: Option<&'b (dyn Fn(Point) -> M + 'a)>,
    on_pick: &'b (dyn Fn(PickEvent) -> M + 'a),
    root: Option<&'b widget::Id>,
}

/// Whether `p` is over an open panel laid out as `l` (one overlay's bounds, or a group's
/// children's: a group is as large as the window, and one may hold others, as a tooltip's does).
fn over_panel(l: Layout<'_>, p: Point, window: Size) -> bool {
    if l.bounds().size() == window { l.children().any(|c| over_panel(c, p, window)) } else { l.bounds().contains(p) }
}

/// The rectangle of a drag from `a` to `b`.
pub fn drag_rect(a: Point, b: Point) -> Rectangle {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rectangle::new(Point::new(x, y), Size::new((a.x - b.x).abs(), (a.y - b.y).abs()))
}

impl<M: Clone> Top<'_, '_, M> {
    fn pick_update(&mut self, event: &Event, cursor: mouse::Cursor, shell: &mut Shell<'_, M>) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position() {
                    self.state.press = Some(p);
                    self.state.at = p;
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                self.state.at = *position;
                if self.state.press.is_some() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(a) = self.state.press.take() {
                    let b = cursor.position().unwrap_or(self.state.at);
                    let r = drag_rect(a, b);
                    let m = if r.width.max(r.height) >= DRAG_MIN { PickEvent::Area(r) } else { PickEvent::Click(b) };
                    shell.publish((self.on_pick)(m));
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
            | Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key::Named::Escape), .. }) => {
                self.state.press = None;
                shell.publish((self.on_pick)(PickEvent::Cancel));
            }
            _ => {}
        }
        if !matches!(event, Event::Keyboard(keyboard::Event::KeyReleased { .. }) | Event::Window(_)) {
            shell.capture_event();
        }
    }
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for Top<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let inner = self.inner.as_mut().map_or_else(|| layout::Node::new(Size::ZERO), |o| o.as_overlay_mut().layout(renderer, bounds));
        let top = self.top.as_widget_mut().layout(self.tree, renderer, &layout::Limits::new(Size::ZERO, bounds));
        let mut kids = vec![inner, top];
        if let Some((fore, tree)) = &mut self.fore {
            kids.push(fore.as_widget_mut().layout(tree, renderer, &layout::Limits::new(Size::ZERO, bounds)));
        }
        layout::Node::with_children(bounds, kids)
    }

    fn draw(&self, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor) {
        let bounds = layout.bounds();
        let mut kids = layout.children();
        let (Some(il), Some(tl)) = (kids.next(), kids.next()) else { return };
        let under = if self.mode == Mode::Off { cursor } else { mouse::Cursor::Unavailable };
        if let Some(inner) = &self.inner {
            inner.as_overlay().draw(renderer, theme, style, il, under);
        }
        if let Some(((fore, tree), fl)) = self.fore.as_ref().zip(kids.next()) {
            renderer.with_layer(bounds, |r| fore.as_widget().draw(tree, r, theme, style, fl, under, &bounds));
        }
        if self.mode == Mode::Off && !self.live {
            return;
        }
        renderer.with_layer(bounds, |r| {
            self.top.as_widget().draw(self.tree, r, theme, style, tl, cursor, &bounds);
            // A drag in pick mode: its rectangle, a thin glowing outline.
            if self.mode == Mode::Pick
                && let Some(a) = self.state.press
            {
                let rect = drag_rect(a, self.state.at);
                if rect.width.max(rect.height) >= DRAG_MIN {
                    let c = theme::accent();
                    for (grow, w, alpha) in [(3.0, 5.0, 0.10), (1.0, 2.0, 0.25), (0.0, 1.0, 0.95)] {
                        let b =
                            Rectangle::new(Point::new(rect.x - grow, rect.y - grow), Size::new(rect.width + 2.0 * grow, rect.height + 2.0 * grow));
                        let border = Border { color: theme::fade(c, alpha), width: w, radius: (3.0 + grow).into() };
                        r.fill_quad(renderer::Quad { bounds: b, border, ..renderer::Quad::default() }, Color::TRANSPARENT);
                    }
                    r.fill_quad(renderer::Quad { bounds: rect, ..renderer::Quad::default() }, theme::fade(c, 0.05));
                }
            }
        });
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        let bounds = layout.bounds();
        let mut kids = layout.children();
        let (Some(il), Some(tl)) = (kids.next(), kids.next()) else { return };
        let mut go = |op: &mut dyn Operation| {
            op.custom(None, bounds, &mut PanelsMark);
            if let Some(inner) = self.inner.as_mut() {
                inner.as_overlay_mut().operate(il, renderer, op);
            }
            if self.mode != Mode::Off {
                op.custom(None, bounds, &mut TopMark);
                self.top.as_widget_mut().operate(self.tree, tl, renderer, op);
            }
        };
        if self.mode == Mode::Modal {
            operation.container(self.root, bounds);
            operation.traverse(&mut go);
        } else {
            go(operation);
        }
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let window = layout.bounds();
        let mut kids = layout.children();
        let (Some(il), Some(tl)) = (kids.next(), kids.next()) else { return };
        match self.mode {
            Mode::Pick => self.pick_update(event, cursor, shell),
            Mode::Modal => {
                self.top.as_widget_mut().update(self.tree, event, tl, cursor, renderer, clipboard, shell, &window);
                if let Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key::Named::Escape), .. }) = event {
                    shell.publish((self.on_pick)(PickEvent::Cancel));
                }
                if !matches!(event, Event::Keyboard(keyboard::Event::KeyReleased { .. }) | Event::Window(_)) {
                    shell.capture_event();
                }
            }
            Mode::Off => {
                let mut cursor = cursor;
                if let Some(((fore, tree), fl)) = self.fore.as_mut().zip(kids.next()) {
                    fore.as_widget_mut().update(tree, event, fl, cursor, renderer, clipboard, shell, &window);
                    if shell.is_event_captured() {
                        return;
                    }
                    if self.inner.is_some() && fore.as_widget().mouse_interaction(tree, fl, cursor, &window, renderer) != mouse::Interaction::None {
                        cursor = mouse::Cursor::Unavailable;
                    }
                }
                let Some(inner) = self.inner.as_mut() else { return };
                let mut local = Vec::new();
                let mut sh = Shell::new(&mut local);
                inner.as_overlay_mut().update(event, il, cursor, renderer, clipboard, &mut sh);
                let quiet = sh.is_empty();
                shell.merge(sh, |m| m);
                // A right press on an open panel that did nothing there: the small menu.
                if let (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)), Some(on_right), Some(p)) =
                    (event, self.on_right, cursor.position())
                    && quiet
                    && over_panel(il, p, window.size())
                {
                    shell.publish(on_right(p));
                    shell.capture_event();
                }
            }
        }
    }

    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        let mut kids = layout.children();
        let (Some(il), Some(tl)) = (kids.next(), kids.next()) else { return mouse::Interaction::None };
        match self.mode {
            Mode::Pick => mouse::Interaction::Crosshair,
            Mode::Modal => match self.top.as_widget().mouse_interaction(self.tree, tl, cursor, &layout.bounds(), renderer) {
                mouse::Interaction::None => mouse::Interaction::Idle,
                i => i,
            },
            Mode::Off => {
                let fore = self.fore.as_ref().zip(kids.next());
                match fore.map(|((f, tree), fl)| f.as_widget().mouse_interaction(tree, fl, cursor, &layout.bounds(), renderer)) {
                    None | Some(mouse::Interaction::None) => {
                        self.inner.as_ref().map_or(mouse::Interaction::None, |o| o.as_overlay().mouse_interaction(il, cursor, renderer))
                    }
                    Some(i) => i,
                }
            }
        }
    }

    fn overlay<'c>(&'c mut self, layout: Layout<'c>, renderer: &Renderer) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        // In pick and modal mode nothing opens over the top layer (a tooltip, say).
        if self.mode != Mode::Off {
            return None;
        }
        let il = layout.children().next()?;
        self.inner.as_mut()?.as_overlay_mut().overlay(il, renderer)
    }

    fn index(&self) -> f32 {
        self.inner.as_ref().map_or(1.0, |o| o.as_overlay().index())
    }
}

/// `content`, publishing `on_press(the centre of it, in the window)` on a left press over it,
/// before `content` sees the press (a to-do's checkbox: where its ripples start).
pub fn spot<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, on_press: impl Fn(Point) -> M + 'a) -> Element<'a, M> {
    Element::new(Spot { content: content.into(), on_press: Box::new(on_press) })
}

struct Spot<'a, M> {
    content: Element<'a, M>,
    on_press: Box<dyn Fn(Point) -> M + 'a>,
}

impl<M: Clone> Widget<M, Theme, Renderer> for Spot<'_, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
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
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && cursor.is_over(layout.bounds())
        {
            shell.publish((self.on_press)(layout.bounds().center()));
        }
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }
}

/// The element under a point: the smallest container (a panel, a row, a button) holding it, of
/// a sensible size, open panels first (they are over the window's content). Run over the
/// window's widgets (see `app::todo_pick`); its outcome is the rectangle, if any.
pub struct Finder {
    pub at: Point,
    pub window: Size,
    /// The least size of an element (smaller ones are words and icons, not things).
    pub min: Size,
    best: Option<Rectangle>,
    best_panel: Option<Rectangle>,
    in_panels: bool,
    in_top: bool,
    /// The scroll offset of the content being walked, and one waiting for its traverse.
    offset: Vector,
    pending: Option<(Vector, Rectangle)>,
    clip: Option<Rectangle>,
}

impl Finder {
    pub fn new(at: Point, window: Size) -> Finder {
        Finder {
            at,
            window,
            min: Size::new(28.0, 18.0),
            best: None,
            best_panel: None,
            in_panels: false,
            in_top: false,
            offset: Vector::ZERO,
            pending: None,
            clip: None,
        }
    }

    /// The element found.
    pub fn found(&self) -> Option<Rectangle> {
        self.best_panel.or(self.best)
    }

    fn consider(&mut self, bounds: Rectangle) {
        if self.in_top {
            return;
        }
        let mut b = Rectangle::new(Point::new(bounds.x - self.offset.x, bounds.y - self.offset.y), bounds.size());
        if let Some(c) = self.clip {
            match b.intersection(&c) {
                Some(i) => b = i,
                None => return,
            }
        }
        let area = b.width * b.height;
        let window = self.window.width * self.window.height;
        if !b.contains(self.at) || b.width < self.min.width || b.height < self.min.height || area > 0.6 * window {
            return;
        }
        let slot = if self.in_panels { &mut self.best_panel } else { &mut self.best };
        if slot.is_none_or(|s| area < s.width * s.height) {
            *slot = Some(b);
        }
    }
}

impl Operation<Option<Rectangle>> for Finder {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<Rectangle>>)) {
        let (offset, clip) = (self.offset, self.clip);
        if let Some((t, view)) = self.pending.take() {
            let shown = Rectangle::new(Point::new(view.x - self.offset.x, view.y - self.offset.y), view.size());
            self.clip = Some(self.clip.and_then(|c| c.intersection(&shown)).unwrap_or(shown));
            self.offset += t;
        }
        operate(self);
        self.offset = offset;
        self.clip = clip;
    }

    fn container(&mut self, _id: Option<&widget::Id>, bounds: Rectangle) {
        self.pending = None;
        self.consider(bounds);
    }

    fn scrollable(
        &mut self,
        _id: Option<&widget::Id>,
        bounds: Rectangle,
        _content: Rectangle,
        translation: Vector,
        _state: &mut dyn widget::operation::Scrollable,
    ) {
        self.consider(bounds);
        self.pending = Some((translation, bounds));
    }

    fn text_input(&mut self, _id: Option<&widget::Id>, bounds: Rectangle, _state: &mut dyn widget::operation::TextInput) {
        self.consider(bounds);
    }

    fn custom(&mut self, _id: Option<&widget::Id>, _bounds: Rectangle, state: &mut dyn std::any::Any) {
        if state.is::<PanelsMark>() {
            self.in_panels = true;
            self.offset = Vector::ZERO;
            self.clip = None;
        } else if state.is::<TopMark>() {
            self.in_top = true;
        }
    }

    fn finish(&self) -> widget::operation::Outcome<Option<Rectangle>> {
        widget::operation::Outcome::Some(self.found())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(w, h))
    }

    #[test]
    fn the_finder_takes_the_smallest_sensible_container_open_panels_first() {
        let mut f = Finder::new(Point::new(100.0, 100.0), Size::new(1000.0, 800.0));
        // The window, too large; a panel; a row in it; a tiny icon: the row.
        f.container(None, r(0.0, 0.0, 1000.0, 800.0));
        f.container(None, r(50.0, 50.0, 300.0, 400.0));
        f.container(None, r(60.0, 90.0, 200.0, 24.0));
        f.container(None, r(95.0, 95.0, 10.0, 10.0));
        f.container(None, r(400.0, 400.0, 100.0, 100.0));
        assert_eq!(f.found(), Some(r(60.0, 90.0, 200.0, 24.0)));
        // An open panel over it: what is in the panel wins, even if larger.
        f.custom(None, r(0.0, 0.0, 1000.0, 800.0), &mut PanelsMark);
        f.container(None, r(80.0, 80.0, 400.0, 300.0));
        assert_eq!(f.found(), Some(r(80.0, 80.0, 400.0, 300.0)));
        // The top layer (the hint) never counts.
        f.custom(None, r(0.0, 0.0, 1000.0, 800.0), &mut TopMark);
        f.container(None, r(90.0, 90.0, 40.0, 40.0));
        assert_eq!(f.found(), Some(r(80.0, 80.0, 400.0, 300.0)));
    }

    #[test]
    fn the_finder_sees_scrolled_content_where_it_shows() {
        struct S;
        impl widget::operation::Scrollable for S {
            fn snap_to(&mut self, _: widget::operation::scrollable::RelativeOffset<Option<f32>>) {}
            fn scroll_to(&mut self, _: widget::operation::scrollable::AbsoluteOffset<Option<f32>>) {}
            fn scroll_by(&mut self, _: widget::operation::scrollable::AbsoluteOffset, _: Rectangle, _: Rectangle) {}
        }
        let mut f = Finder::new(Point::new(100.0, 100.0), Size::new(1000.0, 800.0));
        // A list scrolled 200 down: the row laid out at y 290 shows at 90.
        f.scrollable(None, r(0.0, 0.0, 500.0, 500.0), r(0.0, 0.0, 500.0, 2000.0), Vector::new(0.0, 200.0), &mut S);
        f.traverse(&mut |op| {
            op.container(None, r(60.0, 290.0, 200.0, 24.0));
            op.container(None, r(60.0, 90.0, 200.0, 24.0));
        });
        assert_eq!(f.found(), Some(r(60.0, 90.0, 200.0, 24.0)));
    }
}
