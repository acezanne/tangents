//! A right-click area: wraps content and, on a right press over it that nothing inside took
//! (a drum hit's variation menu, the canvas' own), publishes a message with the pointer's place
//! in the window. With `on_left`, a left press over it that nothing inside took also publishes
//! a message, and its release another (the margin marquee, see `ui::margin`). With `chord`, it
//! also hands on the tool switch's gesture (see `app::quick_tool`): a left press over it (before
//! anything inside sees it), a right press while that left press is held (taken: nothing inside
//! sees it), the pointer's moves while the switch is live, the switch's key over it; and while
//! told to swallow, what the content makes of the input is dropped (it still sees the input, so
//! its own state follows: a drag it held ends with the button). Everything else passes through
//! untouched.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard, mouse};

/// The tool switch's gesture, as the area sees it (window points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChordEvent {
    /// A left press over the area, before anything inside it sees the press.
    LeftDown,
    /// A right press while a left press begun over the area is held.
    RightDown(Point),
    /// The switch's key pressed (not a repeat) with the pointer over the area.
    KeyDown(Point),
    /// The pointer moved (only while the switch is live).
    Move(Point),
    RightUp,
    /// The left button came up while the content's input was swallowed.
    LeftUp,
}

/// What the area is told about the tool switch each time it is built.
pub struct Chord<'a, M> {
    pub on: Box<dyn Fn(ChordEvent) -> M + 'a>,
    /// Whether a right press during a left press here may begin the switch now.
    pub ready: bool,
    /// The switch is under way: moves are handed on.
    pub live: bool,
    /// What the content makes of the input is dropped (the left press after a chord).
    pub swallow: bool,
    /// Whether a key event is the switch's key.
    pub key: fn(&keyboard::Event) -> bool,
}

pub struct ContextArea<'a, M> {
    content: Element<'a, M>,
    on_right: Box<dyn Fn(Point, Point) -> M + 'a>,
    on_left: Option<(M, M)>,
    chord: Option<Chord<'a, M>>,
}

/// The area's own state: a left press it took is held (the margin marquee); a left press begun
/// over it is held; a right press it took for the switch is held; the pointer's last place.
#[derive(Default)]
struct AreaState {
    held: bool,
    left_in: bool,
    right_in: bool,
    last: Option<Point>,
}

/// `content`, with `on_right(window point)` on a right press over it that nothing took.
pub fn context_area<'a, M: 'a>(content: impl Into<Element<'a, M>>, on_right: impl Fn(Point) -> M + 'a) -> ContextArea<'a, M> {
    context_area_at(content, move |p, _| on_right(p))
}

/// [`context_area`], `on_right` told the pointer's place in the content too (window, content).
pub fn context_area_at<'a, M: 'a>(content: impl Into<Element<'a, M>>, on_right: impl Fn(Point, Point) -> M + 'a) -> ContextArea<'a, M> {
    ContextArea { content: content.into(), on_right: Box::new(on_right), on_left: None, chord: None }
}

impl<'a, M> ContextArea<'a, M> {
    /// `press` on a left press over it that nothing took, `release` when that button comes up.
    pub fn on_left(mut self, press: M, release: M) -> Self {
        self.on_left = Some((press, release));
        self
    }

    /// The tool switch's gesture (see [`Chord`]).
    pub fn chord(mut self, chord: Chord<'a, M>) -> Self {
        self.chord = Some(chord);
        self
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for ContextArea<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<AreaState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(AreaState::default())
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
        if self.chord_before(tree, event, layout, cursor, shell) {
            return;
        }
        if self.chord.as_ref().is_some_and(|c| c.swallow) {
            // The content sees the input (its own state follows), what it makes of it is dropped.
            let mut dropped = Vec::new();
            let mut inner = Shell::new(&mut dropped);
            self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, &mut inner, viewport);
            if inner.is_layout_invalid() {
                shell.invalidate_layout();
            }
            if inner.are_widgets_invalid() {
                shell.invalidate_widgets();
            }
            shell.request_redraw_at(inner.redraw_request());
            if inner.is_event_captured() {
                shell.capture_event();
            }
        } else {
            self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        }
        self.chord_after(tree, event, shell);
        if let (Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), Some((_, release))) = (event, &self.on_left) {
            let held = &mut tree.state.downcast_mut::<AreaState>().held;
            if std::mem::take(held) {
                shell.publish(release.clone());
            }
        }
        if shell.is_event_captured() {
            return;
        }
        if let (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Some((press, _))) = (event, &self.on_left)
            && cursor.position_over(layout.bounds()).is_some()
        {
            tree.state.downcast_mut::<AreaState>().held = true;
            shell.publish(press.clone());
            shell.capture_event();
            return;
        }
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(p) = cursor.position_over(layout.bounds())
        {
            let b = layout.bounds();
            shell.publish((self.on_right)(p, Point::new(p.x - b.x, p.y - b.y)));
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

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<M: Clone> ContextArea<'_, M> {
    /// The switch's part before the content sees `event`; true if the area took it.
    fn chord_before(&self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, shell: &mut Shell<'_, M>) -> bool {
        let Some(c) = &self.chord else { return false };
        let st = tree.state.downcast_mut::<AreaState>();
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                st.last = Some(*position);
                if c.live {
                    shell.publish((c.on)(ChordEvent::Move(*position)));
                }
                false
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                st.left_in = !shell.is_event_captured() && cursor.position_over(layout.bounds()).is_some();
                if st.left_in {
                    shell.publish((c.on)(ChordEvent::LeftDown));
                }
                false
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if st.left_in && c.ready && !shell.is_event_captured() => {
                let at = cursor.position().or(st.last).unwrap_or(Point::ORIGIN);
                st.right_in = true;
                shell.publish((c.on)(ChordEvent::RightDown(at)));
                shell.capture_event();
                true
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)) if st.right_in => {
                st.right_in = false;
                shell.publish((c.on)(ChordEvent::RightUp));
                shell.capture_event();
                true
            }
            Event::Keyboard(k @ keyboard::Event::KeyPressed { repeat: false, .. }) if (c.key)(k) && !st.left_in => {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    shell.publish((c.on)(ChordEvent::KeyDown(at)));
                }
                false
            }
            _ => false,
        }
    }

    /// The switch's part after the content saw `event`: the left button up ends a swallow.
    fn chord_after(&self, tree: &mut Tree, event: &Event, shell: &mut Shell<'_, M>) {
        let Some(c) = &self.chord else { return };
        if let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) = event {
            tree.state.downcast_mut::<AreaState>().left_in = false;
            if c.swallow {
                // After the content's (dropped) release: the swallow ends last.
                shell.publish((c.on)(ChordEvent::LeftUp));
            }
        }
    }
}

impl<'a, M: Clone + 'a> From<ContextArea<'a, M>> for Element<'a, M> {
    fn from(a: ContextArea<'a, M>) -> Self {
        Element::new(a)
    }
}
