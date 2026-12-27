//! The floating contraption and its controls: `view` over all there is, `bar` under the contraption
//! wherever that is seen just now, however it is turned, moved or scaled, `margin` under it and
//! inside the room given.
//!
//! **Pushed, it stays.** While the view stands as it does (the same camera in the same window), a
//! contraption that grows pushes the bar down and one that shrinks again leaves it there: the bar
//! does not swing with a plate that is made larger and smaller as it is played. Turning, moving
//! or scaling the view, or another size of window, puts it back under the contraption.
//!
//! **Under the pointer it does not move at all**, whatever the contraption does and however the
//! view is turned: what the hand is about to press stays under it. It finds its place again when
//! the pointer has left it.

use super::{State, seen, seen_box};
use crate::ui::contraption3d::scene::Layout as Shape;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, mouse};

/// Between the contraption and its controls.
const MARGIN: f32 = 26.0;

/// How far down the bar was pushed, and for which standing of the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pushed {
    /// Where two fixed points of the contraption's space are seen: the same while neither the
    /// camera nor the window changes, whatever the contraption's size.
    stood: Option<[f32; 4]>,
    /// The lowest the bar's top was asked to be since.
    top: f32,
    /// Where the bar lies while the pointer is over it: kept there.
    held: Option<Point>,
}

impl Pushed {
    /// The bar's top for a contraption that asks for `top`, the view standing at `stood`: the
    /// lowest asked for while it stood so.
    fn top(self, stood: [f32; 4], top: f32) -> f32 {
        if self.stood == Some(stood) { top.max(self.top) } else { top }
    }
}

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
    /// Under the contraption as the view under `tree` shows it in a window `all` large: the
    /// middle of it, the bar's top there, and how the view stands.
    fn under(&self, tree: &Tree, all: Size) -> (f32, f32, [f32; 4]) {
        let cam = match &tree.children[0].state {
            widget::tree::State::Some(s) => s.downcast_ref::<State>().map(|s| s.view.camera),
            widget::tree::State::None => None,
        };
        let cam = cam.unwrap_or_else(super::first);
        let bounds = Rectangle::with_size(all);
        let seen_box = seen_box(&self.shape, &cam, bounds);
        let (a, b) = (seen(&cam, bounds, [0.0; 3]), seen(&cam, bounds, [1.0; 3]));
        (seen_box.center_x(), seen_box.y + seen_box.height + MARGIN, [a.x, a.y, b.x, b.y])
    }

    /// How far it was pushed, as `tree` remembers.
    fn pushed(tree: &Tree) -> Pushed {
        match &tree.state {
            widget::tree::State::Some(s) => s.downcast_ref::<Pushed>().copied().unwrap_or_default(),
            widget::tree::State::None => Pushed::default(),
        }
    }

    /// Where a bar `size` large lies in a window `all` large, as the view under `tree` stands
    /// and as far as it was pushed.
    fn place(&self, tree: &Tree, all: Size, size: Size) -> Point {
        if let Some(at) = Self::pushed(tree).held {
            return at;
        }
        let (middle, top, stood) = self.under(tree, all);
        let [left, top_room, right, bottom] = self.room;
        let held = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo).round();
        Point::new(
            held(middle - 0.5 * size.width, left, all.width - right - size.width),
            held(Self::pushed(tree).top(stood, top), top_room, all.height - bottom - size.height),
        )
    }
}

impl<Message, Theme, Renderer: iced::advanced::Renderer> Widget<Message, Theme, Renderer> for Float<'_, Message, Theme, Renderer> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Pushed>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(Pushed::default())
    }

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
        // (Remembered here, where it is laid out: the lowest asked for while the view stands so.)
        let (_, top, stood) = self.under(tree, all);
        let was = Self::pushed(tree);
        let pushed = Pushed { stood: Some(stood), top: was.top(stood, top), held: was.held };
        if let widget::tree::State::Some(s) = &mut tree.state
            && let Some(s) = s.downcast_mut::<Pushed>()
        {
            *s = pushed;
        }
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
        // Under the pointer the bar is held where it lies; let go when the pointer has left it.
        // (First of all: the bar may take the event for itself.)
        let (all, at) = (layout.bounds(), bar.bounds());
        let held = cursor.is_over(at).then(|| at.position() - Vector::new(all.x, all.y));
        if let widget::tree::State::Some(s) = &mut tree.state
            && let Some(s) = s.downcast_mut::<Pushed>()
        {
            s.held = held;
        }
        self.parts[1].as_widget_mut().update(&mut tree.children[1], event, bar, cursor, renderer, clipboard, shell, viewport);
        if shell.is_event_captured() {
            return;
        }
        let cursor = if cursor.is_over(bar.bounds()) { cursor.levitate() } else { cursor };
        self.parts[0].as_widget_mut().update(&mut tree.children[0], event, view, cursor, renderer, clipboard, shell, viewport);
        // Turned, moved or scaled: the bar goes along.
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
