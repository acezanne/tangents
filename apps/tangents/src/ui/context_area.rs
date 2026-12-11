//! A right-click area: wraps content and, on a right press over it that nothing inside took
//! (a drum hit's variation menu, the canvas' own), publishes a message with the pointer's place
//! in the window. With `on_left`, a left press over it that nothing inside took also publishes
//! a message, and its release another (the margin marquee, see `ui::margin`). Everything else
//! passes through untouched.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

pub struct ContextArea<'a, M> {
    content: Element<'a, M>,
    on_right: Box<dyn Fn(Point) -> M + 'a>,
    on_left: Option<(M, M)>,
}

/// `content`, with `on_right(window point)` on a right press over it that nothing took.
pub fn context_area<'a, M: 'a>(content: impl Into<Element<'a, M>>, on_right: impl Fn(Point) -> M + 'a) -> ContextArea<'a, M> {
    ContextArea { content: content.into(), on_right: Box::new(on_right), on_left: None }
}

impl<M> ContextArea<'_, M> {
    /// `press` on a left press over it that nothing took, `release` when that button comes up.
    pub fn on_left(mut self, press: M, release: M) -> Self {
        self.on_left = Some((press, release));
        self
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for ContextArea<'_, M> {
    /// Whether a left press it took is held.
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<bool>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(false)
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
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        if let (Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), Some((_, release))) = (event, &self.on_left) {
            let held = tree.state.downcast_mut::<bool>();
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
            *tree.state.downcast_mut::<bool>() = true;
            shell.publish(press.clone());
            shell.capture_event();
            return;
        }
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(p) = cursor.position_over(layout.bounds())
        {
            shell.publish((self.on_right)(p));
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

impl<'a, M: Clone + 'a> From<ContextArea<'a, M>> for Element<'a, M> {
    fn from(a: ContextArea<'a, M>) -> Self {
        Element::new(a)
    }
}
