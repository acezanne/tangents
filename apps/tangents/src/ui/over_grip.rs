//! A small handle lying over an editor (a folded automation strip's, see `app::auto_strip`). It
//! says when the pointer comes over it and goes, and steps aside for a press begun elsewhere: a
//! note dragged across it goes on, and is let go there, as if the handle were not there.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};

pub struct OverGrip<'a, M> {
    content: Element<'a, M>,
    over: bool,
    on_over: Box<dyn Fn(bool) -> M + 'a>,
}

/// `content`, told whether the pointer is `over` it as last said; `on_over` when that changes.
pub fn over_grip<'a, M>(content: impl Into<Element<'a, M>>, over: bool, on_over: impl Fn(bool) -> M + 'a) -> OverGrip<'a, M> {
    OverGrip { content: content.into(), over, on_over: Box::new(on_over) }
}

/// A press begun elsewhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Held {
    #[default]
    No,
    Yes,
    /// Let go with this event: what is under still has it.
    Ending,
}

impl Held {
    fn follow(self, event: &mouse::Event, over: bool) -> Held {
        match (self, event) {
            (Held::No | Held::Ending, mouse::Event::ButtonPressed(_)) if !over => Held::Yes,
            (Held::Yes, mouse::Event::ButtonReleased(_)) => Held::Ending,
            (Held::Yes, _) => Held::Yes,
            _ => Held::No,
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for OverGrip<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Held>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Held::default())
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
        let held = tree.state.downcast_mut::<Held>();
        if let Event::Mouse(e) = event {
            *held = held.follow(e, cursor.is_over(layout.bounds()));
        }
        let cursor = if *held == Held::No { cursor } else { mouse::Cursor::Unavailable };
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)) {
            let over = cursor.is_over(layout.bounds());
            if over != self.over {
                shell.publish((self.on_over)(over));
            }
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
        if *tree.state.downcast_ref::<Held>() != Held::No {
            return mouse::Interaction::None;
        }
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

impl<'a, M: 'a> From<OverGrip<'a, M>> for Element<'a, M> {
    fn from(g: OverGrip<'a, M>) -> Self {
        Element::new(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_begun_elsewhere_passes_over_and_ends_under_it() {
        let (down, up) = (mouse::Event::ButtonPressed(mouse::Button::Left), mouse::Event::ButtonReleased(mouse::Button::Left));
        let go = mouse::Event::CursorMoved { position: iced::Point::ORIGIN };
        assert_eq!(Held::No.follow(&down, true), Held::No, "its own");
        let h = Held::No.follow(&down, false);
        assert_eq!((h, h.follow(&go, true)), (Held::Yes, Held::Yes));
        let h = h.follow(&up, true);
        assert_eq!((h, h.follow(&go, true)), (Held::Ending, Held::No));
        assert_eq!(h.follow(&down, true), Held::No, "the next press is its own");
    }
}
