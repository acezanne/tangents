//! The floating contraption and its controls: `view` over all there is, `bar` under the contraption
//! wherever that is seen just now, however it is turned, moved or scaled, `margin` under it and
//! inside the room given.

use super::{State, seen_box};
use crate::ui::contraption3d::scene::Layout as Shape;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, mouse};

/// Between the contraption and its controls.
const MARGIN: f32 = 26.0;

pub struct Float<'a, Message, Theme, Renderer> {
    /// The view (a [`super::View`]'s element) and the bar.
    parts: [Element<'a, Message, Theme, Renderer>; 2],
    shape: Shape,
    /// How far in from the edges the bar stays (left, top, right, bottom).
    room: [f32; 4],
}

/// `view` with `bar` under it (see the module text).
pub fn float<'a, Message, Theme, Renderer>(
    view: Element<'a, Message, Theme, Renderer>,
    bar: Element<'a, Message, Theme, Renderer>,
    shape: Shape,
    room: [f32; 4],
) -> Float<'a, Message, Theme, Renderer> {
    Float { parts: [view, bar], shape, room }
}

impl<Message, Theme, Renderer> Float<'_, Message, Theme, Renderer> {
    /// Where a bar `size` large lies in a window `all` large, as the view under `tree` stands.
    fn place(&self, tree: &Tree, all: Size, size: Size) -> Point {
        let cam = match &tree.children[0].state {
            widget::tree::State::Some(s) => s.downcast_ref::<State>().map(|s| s.view.camera),
            widget::tree::State::None => None,
        };
        let seen = seen_box(&self.shape, &cam.unwrap_or_else(super::first), Rectangle::with_size(all));
        let [left, top, right, bottom] = self.room;
        let held = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo).round();
        Point::new(
            held(seen.center_x() - 0.5 * size.width, left, all.width - right - size.width),
            held(seen.y + seen.height + MARGIN, top, all.height - bottom - size.height),
        )
    }
}

impl<Message, Theme, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer> for Float<'_, Message, Theme, Renderer> {
    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let all = limits.max();
        let view = self.parts[0].as_widget_mut().layout(&mut tree.children[0], renderer, &layout::Limits::new(all, all));
        let [left, top, right, bottom] = self.room;
        let room = Size::new((all.width - left - right).max(0.0), (all.height - top - bottom).max(0.0));
        let bar = self.parts[1].as_widget_mut().layout(&mut tree.children[1], renderer, &layout::Limits::new(Size::ZERO, room));
        let at = self.place(tree, all, bar.size());
        // The aura goes round it too.
        if let widget::tree::State::Some(s) = &mut tree.children[0].state
            && let Some(s) = s.downcast_mut::<State>()
        {
            s.bar = Rectangle::new(at, bar.size());
        }
        layout::Node::with_children(all, vec![view, bar.move_to(at)])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        operation.traverse(&mut |operation| {
            for ((part, tree), layout) in self.parts.iter_mut().zip(&mut tree.children).zip(layout.children()) {
                part.as_widget_mut().operate(tree, layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut layouts = layout.children();
        let (Some(view), Some(bar)) = (layouts.next(), layouts.next()) else { return };
        self.parts[1].as_widget_mut().update(&mut tree.children[1], event, bar, cursor, renderer, clipboard, shell, viewport);
        if shell.is_event_captured() {
            return;
        }
        let cursor = if cursor.is_over(bar.bounds()) { cursor.levitate() } else { cursor };
        self.parts[0].as_widget_mut().update(&mut tree.children[0], event, view, cursor, renderer, clipboard, shell, viewport);
        // Turned, moved or scaled: the bar goes along.
        let (all, at) = (layout.bounds(), bar.bounds());
        if self.place(tree, all.size(), at.size()) + Vector::new(all.x, all.y) != at.position() {
            shell.invalidate_layout();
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
        let mut layouts = layout.children();
        let (Some(view), Some(bar)) = (layouts.next(), layouts.next()) else { return mouse::Interaction::None };
        if cursor.is_over(bar.bounds()) {
            return self.parts[1].as_widget().mouse_interaction(&tree.children[1], bar, cursor, viewport, renderer).max(mouse::Interaction::Idle);
        }
        self.parts[0].as_widget().mouse_interaction(&tree.children[0], view, cursor, viewport, renderer)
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
        for ((part, tree), layout) in self.parts.iter().zip(&tree.children).zip(layout.children()) {
            renderer.with_layer(*viewport, |r| part.as_widget().draw(tree, r, theme, style, layout, cursor, viewport));
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.parts, tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: iced::advanced::Renderer + 'a> From<Float<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
{
    fn from(f: Float<'a, Message, Theme, Renderer>) -> Self {
        Element::new(f)
    }
}
