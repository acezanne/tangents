//! A screen moved sideways as it is drawn (the welcome ↔ main slide, see `app::slide`): laid
//! out where it is, drawn `dx` to the right (canvases and all: the renderer's translation), and,
//! while `inert`, deaf to input (no events, no pointer, no popups). Its tree is its content's own
//! (tag, state and children passed through), so wrapping a screen in it keeps every widget's
//! state.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse};

pub struct Shift<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    dx: f32,
    inert: bool,
}

/// `content` drawn `dx` to the right; `inert`: takes no input.
pub fn shift<'a, Message, Theme, Renderer>(content: impl Into<Element<'a, Message, Theme, Renderer>>, dx: f32, inert: bool) -> Shift<'a, Message, Theme, Renderer> {
    Shift { content: content.into(), dx, inert }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Shift<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut widget::Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if self.inert {
            return;
        }
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &widget::Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        if self.inert {
            return mouse::Interaction::default();
        }
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if self.dx == 0.0 {
            self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        // What shows of it: the window less the shift, in its own coordinates.
        let seen = Rectangle { x: viewport.x - self.dx, ..*viewport };
        // No hover while it moves.
        let cursor = if self.inert { mouse::Cursor::Unavailable } else { cursor };
        renderer.with_translation(Vector::new(self.dx, 0.0), |r| {
            self.content.as_widget().draw(tree, r, theme, style, layout, cursor, &seen);
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        if self.inert {
            return None;
        }
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation + Vector::new(self.dx, 0.0))
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: iced::advanced::Renderer + 'a> From<Shift<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer> {
    fn from(s: Shift<'a, Message, Theme, Renderer>) -> Self {
        Element::new(s)
    }
}
