//! A row in a scrolled column that stays: `above`, the row, `below`, one under the other. Once
//! the row would leave the scrolled view at its top it stands there, on an opaque ground, and
//! what is under it scrolls beneath it. Where it stands comes from the view the scrollable hands
//! down with every draw and event, so nothing is kept and nothing asks for a frame.
//!
//! What is beneath the standing row does not see the pointer there, but for a press begun
//! elsewhere (a slider dragged up across it goes on).

use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// The row's place among the children.
const ROW: usize = 1;

pub struct Sticky<'a, M> {
    children: [Element<'a, M>; 3],
    gap: f32,
    lead: f32,
}

/// `gap` between the three (none over the row where `above` is empty); the row's first `lead`
/// points are room, which may scroll away.
pub fn sticky<'a, M>(above: Element<'a, M>, row: Element<'a, M>, below: Element<'a, M>, gap: f32, lead: f32) -> Sticky<'a, M> {
    Sticky { children: [above, row, below], gap, lead }
}

/// How far down from its own place a row at `top` stands, the view beginning at `view`.
pub fn shift(top: f32, lead: f32, view: f32) -> f32 {
    (view - (top + lead)).max(0.0)
}

/// A press begun off the row is held.
#[derive(Default)]
struct State {
    held: bool,
}

impl<M> Sticky<'_, M> {
    /// The row's shift, and where it stands, as wide as the view (none: in its own place, or no row).
    fn standing(&self, layout: Layout<'_>, view: &Rectangle) -> Option<(f32, Rectangle)> {
        let row = layout.children().nth(ROW)?.bounds();
        let by = shift(row.y, self.lead, view.y);
        (by > 0.0 && row.height > self.lead).then_some((by, Rectangle { y: row.y + by + self.lead, height: row.height - self.lead, ..*view }))
    }

    /// The pointer as the row sees it, and as the others do.
    fn cursors(standing: Option<(f32, Rectangle)>, cursor: mouse::Cursor, held: bool) -> [mouse::Cursor; 3] {
        let Some((by, at)) = standing else { return [cursor; 3] };
        let rest = if !held && cursor.is_over(at) { mouse::Cursor::Unavailable } else { cursor };
        [rest, cursor + Vector::new(0.0, -by), rest]
    }

    fn views(standing: Option<(f32, Rectangle)>, view: &Rectangle) -> [Rectangle; 3] {
        let by = standing.map_or(0.0, |s| s.0);
        [*view, Rectangle { y: view.y - by, ..*view }, *view]
    }
}

impl<M> Widget<M, Theme, Renderer> for Sticky<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let w = limits.max().width;
        let within = layout::Limits::new(Size::ZERO, Size::new(w, f32::INFINITY));
        let mut y = 0.0;
        let mut nodes = Vec::with_capacity(3);
        for (i, (e, t)) in self.children.iter_mut().zip(&mut tree.children).enumerate() {
            if i > ROW || (i == ROW && y > 0.0) {
                y += self.gap;
            }
            let n = e.as_widget_mut().layout(t, renderer, &within).move_to(Point::new(0.0, y));
            y += n.size().height;
            nodes.push(n);
        }
        layout::Node::with_children(Size::new(w, y), nodes)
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
        let standing = self.standing(layout, viewport);
        let state = tree.state.downcast_mut::<State>();
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) {
            state.held = !standing.is_some_and(|s| cursor.is_over(s.1));
        }
        let cursors = Self::cursors(standing, cursor, state.held);
        let views = Self::views(standing, viewport);
        if matches!(event, Event::Mouse(mouse::Event::ButtonReleased(_))) {
            state.held = false;
        }
        for i in [ROW, 0, 2] {
            let Some(l) = layout.children().nth(i) else { continue };
            self.children[i].as_widget_mut().update(&mut tree.children[i], event, l, cursors[i], renderer, clipboard, shell, &views[i]);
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
        let standing = self.standing(layout, viewport);
        let cursors = Self::cursors(standing, cursor, tree.state.downcast_ref::<State>().held);
        let views = Self::views(standing, viewport);
        let of = |i: usize| {
            layout.children().nth(i).map(|l| self.children[i].as_widget().mouse_interaction(&tree.children[i], l, cursors[i], &views[i], renderer))
        };
        [ROW, 0, 2].into_iter().filter_map(of).max().unwrap_or_default()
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
        let standing = self.standing(layout, viewport);
        let cursors = Self::cursors(standing, cursor, tree.state.downcast_ref::<State>().held);
        let views = Self::views(standing, viewport);
        let one = |i: usize, renderer: &mut Renderer| {
            if let Some(l) = layout.children().nth(i) {
                self.children[i].as_widget().draw(&tree.children[i], renderer, theme, style, l, cursors[i], &views[i]);
            }
        };
        one(0, renderer);
        one(2, renderer);
        let Some((by, at)) = standing else { return one(ROW, renderer) };
        renderer.with_layer(at, |r| {
            r.fill_quad(Quad { bounds: at, ..Quad::default() }, theme::panel_ground());
            r.with_translation(Vector::new(0.0, by), |r| one(ROW, r));
        });
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            // What it covers of the list once it stands (see `ui::unfold`).
            if let Some(row) = layout.children().nth(ROW).map(|l| l.bounds()) {
                let covers = Rectangle { height: (row.height - self.lead).max(0.0), ..row };
                operation.container(Some(&widget::Id::new(crate::ui::unfold::STANDING_ID)), covers);
            }
            for ((e, t), l) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
                e.as_widget_mut().operate(t, l, renderer, operation);
            }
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
        let standing = self.standing(layout, viewport);
        let views = Self::views(standing, viewport);
        let by = standing.map_or(0.0, |s| s.0);
        let mut out = Vec::new();
        for (i, ((e, t), l)) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()).enumerate() {
            let moved = if i == ROW { translation + Vector::new(0.0, by) } else { translation };
            out.extend(e.as_widget_mut().overlay(t, l, renderer, &views[i], moved));
        }
        (!out.is_empty()).then(|| overlay::Group::with_children(out).overlay())
    }
}

impl<'a, M: 'a> From<Sticky<'a, M>> for Element<'a, M> {
    fn from(s: Sticky<'a, M>) -> Self {
        Element::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_stands_from_when_its_lines_reach_the_views_top() {
        // At 100 with 6 points of room over it: its own place until 106 scrolled away.
        assert_eq!((shift(100.0, 6.0, 0.0), shift(100.0, 6.0, 106.0)), (0.0, 0.0));
        // Then at the view's top, however far.
        for view in [107.0, 400.0] {
            assert_eq!(100.0 + 6.0 + shift(100.0, 6.0, view), view);
        }
    }

    #[test]
    fn beneath_the_standing_row_only_a_held_press_sees_the_pointer() {
        let at = Rectangle::new(Point::new(0.0, 200.0), Size::new(300.0, 28.0));
        let p = mouse::Cursor::Available(Point::new(20.0, 210.0));
        let of = |held| Sticky::<()>::cursors(Some((90.0, at)), p, held);
        assert_eq!(of(false)[ROW].position(), Some(Point::new(20.0, 120.0)), "the row, where it was laid out");
        assert_eq!((of(false)[0].position(), of(false)[2].position()), (None, None));
        assert_eq!(of(true)[2].position(), p.position());
    }
}
