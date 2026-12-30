//! Part of a row at less than its full strength, for what fades in and out over the window's own
//! background (the track headers' buttons, see `app::track_heads`): iced has no opacity for a
//! widget, and a cover in the background's colour would show on a gradient.
//!
//! [`veil`] builds its content with the theme's inks at `strength` ([`theme::veiled`]: what is
//! coloured as it is built) and draws it so too (what is styled as it is drawn). At no strength
//! nothing is drawn, but the content keeps its room, its state and its presses: nothing moves
//! as it comes, and a press just as it does is not lost. Colours that are not the theme's (a
//! track's) are not dimmed.

use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};

struct Veil<'a, M> {
    strength: f32,
    content: Element<'a, M>,
}

/// What `content` builds, at `strength` (0: not drawn, 1: as it is).
pub fn veil<'a, M: 'a>(strength: f32, content: impl FnOnce() -> Element<'a, M>) -> Element<'a, M> {
    Element::new(Veil { strength, content: theme::veiled(strength, content) })
}

impl<M> Widget<M, Theme, Renderer> for Veil<'_, M> {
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

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        if self.strength <= 0.0 {
            return;
        }
        let style = renderer::Style { text_color: theme::fade(style.text_color, self.strength) };
        theme::veiled(self.strength, || {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, &style, layout, cursor, viewport);
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_veil_dims_the_inks_and_leaves_them_as_they_were() {
        let whole = (theme::text(), theme::accent(), theme::rec_lamp());
        theme::veiled(0.5, || {
            assert!((theme::text().a - whole.0.a * 0.5).abs() < 1e-6);
            assert!((theme::accent().a - whole.1.a * 0.5).abs() < 1e-6);
            assert!((theme::rec_lamp().a - whole.2.a * 0.5).abs() < 1e-6);
            // One in another dims by both.
            theme::veiled(0.5, || assert!((theme::text().a - whole.0.a * 0.25).abs() < 1e-6));
        });
        assert_eq!((theme::text(), theme::accent(), theme::rec_lamp()), whole);
    }
}
