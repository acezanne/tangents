//! A screen that hears some things before its content and some after (the piano room's library
//! search, see `app::piano_room::library_view`): keys it maps to a message are taken first
//! (published, and nothing inside sees them: escape closes even while a text field has the
//! focus, which would otherwise only let the focus go), and a left press outside some zones that
//! made nothing inside say anything (a press on the room's floor, say, not on a key) publishes
//! `outside` (a click beside an open overlay). With neither it is its content. Its tree is its
//! content's own, so wrapping keeps every widget's state.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::keyboard::{self, Key, Modifiers};
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse};

pub type KeyMap<'a, Message> = Box<dyn Fn(&Key, Modifiers) -> Option<Message> + 'a>;

pub struct Catch<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    keys: Option<KeyMap<'a, Message>>,
    outside: Option<(Message, Vec<Rectangle>)>,
}

/// `content`, keys `keys` maps taken before it; a left press outside the zones given that
/// publishes nothing inside publishes the message given.
pub fn catch<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
    keys: Option<KeyMap<'a, Message>>,
    outside: Option<(Message, Vec<Rectangle>)>,
) -> Catch<'a, Message, Theme, Renderer> {
    Catch { content: content.into(), keys, outside }
}

impl<Message: Clone, Theme, Renderer> Widget<Message, Theme, Renderer> for Catch<'_, Message, Theme, Renderer>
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
        if let (Some(keys), Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })) = (&self.keys, event)
            && let Some(m) = keys(key, *modifiers)
        {
            shell.publish(m);
            shell.capture_event();
            return;
        }
        let press = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
        let Some((m, zones)) = self.outside.as_ref().filter(|_| press) else {
            self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
            return;
        };
        let mut said = Vec::new();
        let mut inner = Shell::new(&mut said);
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, &mut inner, viewport);
        let quiet = inner.is_empty();
        shell.merge(inner, std::convert::identity);
        let out = cursor.position_over(layout.bounds()).is_some_and(|p| !zones.iter().any(|z| z.contains(p)));
        if quiet && out {
            shell.publish(m.clone());
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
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
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: Clone + 'a, Theme: 'a, Renderer: iced::advanced::Renderer + 'a> From<Catch<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
{
    fn from(c: Catch<'a, Message, Theme, Renderer>) -> Self {
        Element::new(c)
    }
}
