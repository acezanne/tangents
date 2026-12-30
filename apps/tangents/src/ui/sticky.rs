//! A row in a scrolled column that stays: `above`, the row, `below`, one under the other. Once
//! the row would leave the scrolled view at its top it stands there, on an opaque ground, and
//! what is under it scrolls beneath it. Where it stands comes from the view the scrollable hands
//! down with every draw and event, so nothing is kept and nothing asks for a frame.
//!
//! What is beneath the standing row does not see the pointer there, but for a press begun
//! elsewhere (a slider dragged up across it goes on).
//!
//! **Two sections under it** ([`Two`]): one of them under the row (their tabs), as long as both
//! do not fit the scrolled view's height; where they do, one over the other, each under a head
//! of its own in place of the row. Both are laid out at every layout, so nothing about their
//! heights is kept; the view's height is known from the last event (a layout goes before it only
//! in the very first frame, which is then laid out again before it is drawn).

use crate::ui::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// The row's place among the children.
const ROW: usize = 1;

/// The first of [`Two`]'s sections, and the first of their heads.
const BODY: usize = 2;
const HEAD: usize = 4;

pub struct Sticky<'a, M> {
    /// `above`, the row, `below`; with [`Two`]: `above`, the row, the sections, their heads.
    children: Vec<Element<'a, M>>,
    gap: f32,
    lead: f32,
    two: Option<Sides<'a, M>>,
}

/// Two sections under the row: see the module's head.
pub struct Two<'a, M> {
    /// Each one's head, where they stand one over the other.
    pub heads: [Element<'a, M>; 2],
    pub bodies: [Element<'a, M>; 2],
    /// The one shown under the row.
    pub side: usize,
    /// Keeps them as they stand, whatever their heights.
    pub hold: bool,
    /// A press in the other section than `side` (or its head), while they stand one over the
    /// other. Sent before what the press does.
    pub pressed: Box<dyn Fn(usize) -> M + 'a>,
}

struct Sides<'a, M> {
    side: usize,
    hold: bool,
    pressed: Box<dyn Fn(usize) -> M + 'a>,
}

impl<'a, M> Two<'a, M> {
    /// [`sticky`], with these two for its `below`.
    pub fn under(self, above: Element<'a, M>, row: Element<'a, M>, gap: f32, lead: f32) -> Sticky<'a, M> {
        let ([a, b], [x, y]) = (self.bodies, self.heads);
        let two = Sides { side: self.side.min(1), hold: self.hold, pressed: self.pressed };
        Sticky { children: vec![above, row, a, b, x, y], gap, lead, two: Some(two) }
    }
}

/// `gap` between the three (none over the row where `above` is empty); the row's first `lead`
/// points are room, which may scroll away.
pub fn sticky<'a, M>(above: Element<'a, M>, row: Element<'a, M>, below: Element<'a, M>, gap: f32, lead: f32) -> Sticky<'a, M> {
    Sticky { children: vec![above, row, below], gap, lead, two: None }
}

/// How far down from its own place a row at `top` stands, the view beginning at `view`.
pub fn shift(top: f32, lead: f32, view: f32) -> f32 {
    (view - (top + lead)).max(0.0)
}

#[derive(Default)]
struct State {
    /// A press begun off the row is held.
    held: bool,
    /// Any press is held: [`Two`]'s sections stay as they stand under it.
    down: bool,
    /// They stand one over the other.
    stacked: bool,
    /// The scrolled view's height, as last seen.
    view: f32,
}

impl<M> Sticky<'_, M> {
    /// The children shown, from the top down (the others are laid out, no more).
    fn shown(&self, tree: &Tree) -> Vec<usize> {
        match &self.two {
            None => vec![0, ROW, 2],
            Some(_) if tree.state.downcast_ref::<State>().stacked => vec![0, HEAD, BODY, HEAD + 1, BODY + 1],
            Some(t) => vec![0, ROW, BODY + t.side],
        }
    }

    /// Where the shown ones of children `heights` high begin, and where they end.
    fn places(&self, shown: &[usize], heights: &[f32]) -> (Vec<f32>, f32) {
        let mut y = 0.0;
        let tops = shown
            .iter()
            .enumerate()
            .map(|(k, i)| {
                // (No gap over the row where nothing is above it.)
                if k > 1 || (k == 1 && y > 0.0) {
                    y += self.gap;
                }
                let top = y;
                y += heights.get(*i).copied().unwrap_or(0.0);
                top
            })
            .collect();
        (tops, y)
    }

    /// The row's shift, and where it stands, as wide as the view (none: in its own place, or no row).
    fn standing(&self, tree: &Tree, layout: Layout<'_>, view: &Rectangle) -> Option<(f32, Rectangle)> {
        if tree.state.downcast_ref::<State>().stacked {
            return None;
        }
        let row = layout.children().nth(ROW)?.bounds();
        let by = shift(row.y, self.lead, view.y);
        (by > 0.0 && row.height > self.lead).then_some((by, Rectangle { y: row.y + by + self.lead, height: row.height - self.lead, ..*view }))
    }

    /// The two sections stay as they stand now.
    fn held(&self, state: &State) -> bool {
        state.view > 0.0 && (state.down || self.two.as_ref().is_some_and(|t| t.hold))
    }

    /// Whether both sections, one over the other, fit a view `view` high.
    fn fits(&self, heights: &[f32], view: f32) -> bool {
        view > 0.0 && self.places(&[0, HEAD, BODY, HEAD + 1, BODY + 1], heights).1 <= view
    }

    /// The pointer as the row sees it, and as the others do.
    fn cursors(standing: Option<(f32, Rectangle)>, cursor: mouse::Cursor, held: bool) -> impl Fn(usize) -> mouse::Cursor {
        let (row, rest) = match standing {
            Some((by, at)) => (cursor + Vector::new(0.0, -by), if !held && cursor.is_over(at) { mouse::Cursor::Unavailable } else { cursor }),
            None => (cursor, cursor),
        };
        move |i| if i == ROW { row } else { rest }
    }

    fn views(standing: Option<(f32, Rectangle)>, view: &Rectangle) -> impl Fn(usize) -> Rectangle {
        let (view, by) = (*view, standing.map_or(0.0, |s| s.0));
        move |i| if i == ROW { Rectangle { y: view.y - by, ..view } } else { view }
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
        let mut nodes: Vec<layout::Node> =
            self.children.iter_mut().zip(&mut tree.children).map(|(e, t)| e.as_widget_mut().layout(t, renderer, &within)).collect();
        let heights: Vec<f32> = nodes.iter().map(|n| n.size().height).collect();
        let state = tree.state.downcast_mut::<State>();
        if self.two.is_none() {
            state.stacked = false;
        } else if !self.held(state) {
            state.stacked = self.fits(&heights, state.view);
        }
        let shown = self.shown(tree);
        let (tops, h) = self.places(&shown, &heights);
        for (i, y) in shown.into_iter().zip(tops) {
            nodes[i].move_to_mut(Point::new(0.0, y));
        }
        layout::Node::with_children(Size::new(w, h), nodes)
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
        let standing = self.standing(tree, layout, viewport);
        let shown = self.shown(tree);
        let state = tree.state.downcast_mut::<State>();
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) {
            state.held = !standing.is_some_and(|s| cursor.is_over(s.1));
            state.down = true;
            if let Some(two) = self.two.as_ref().filter(|_| state.stacked) {
                let other = 1 - two.side;
                if [HEAD, BODY].iter().filter_map(|i| layout.children().nth(i + other)).any(|l| cursor.is_over(l.bounds())) {
                    shell.publish((two.pressed)(other));
                }
            }
        }
        let cursors = Self::cursors(standing, cursor, state.held);
        let views = Self::views(standing, viewport);
        if matches!(event, Event::Mouse(mouse::Event::ButtonReleased(_))) {
            state.held = false;
            state.down = false;
        }
        // Another height of the view, or the press let go: the two sections may stand otherwise.
        if self.two.is_some() {
            state.view = viewport.height;
            if !self.held(state) {
                let heights: Vec<f32> = layout.children().map(|l| l.bounds().height).collect();
                if self.fits(&heights, state.view) != state.stacked {
                    shell.invalidate_layout();
                }
            }
        }
        // The row first: it lies over the others.
        for i in row_first(&shown) {
            let Some(l) = layout.children().nth(i) else { continue };
            self.children[i].as_widget_mut().update(&mut tree.children[i], event, l, cursors(i), renderer, clipboard, shell, &views(i));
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
        let standing = self.standing(tree, layout, viewport);
        let cursors = Self::cursors(standing, cursor, tree.state.downcast_ref::<State>().held);
        let views = Self::views(standing, viewport);
        let of = |i: usize| {
            layout.children().nth(i).map(|l| self.children[i].as_widget().mouse_interaction(&tree.children[i], l, cursors(i), &views(i), renderer))
        };
        self.shown(tree).into_iter().filter_map(of).max().unwrap_or_default()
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
        let standing = self.standing(tree, layout, viewport);
        let cursors = Self::cursors(standing, cursor, tree.state.downcast_ref::<State>().held);
        let views = Self::views(standing, viewport);
        let one = |i: usize, renderer: &mut Renderer| {
            if let Some(l) = layout.children().nth(i) {
                self.children[i].as_widget().draw(&tree.children[i], renderer, theme, style, l, cursors(i), &views(i));
            }
        };
        for i in self.shown(tree).into_iter().filter(|i| *i != ROW) {
            one(i, renderer);
        }
        if tree.state.downcast_ref::<State>().stacked {
            return;
        }
        let Some((by, at)) = standing else { return one(ROW, renderer) };
        renderer.with_layer(at, |r| {
            r.fill_quad(Quad { bounds: at, ..Quad::default() }, theme::panel_ground());
            r.with_translation(Vector::new(0.0, by), |r| one(ROW, r));
        });
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        operation.container(None, layout.bounds());
        let shown = self.shown(tree);
        operation.traverse(&mut |operation| {
            // What it covers of the list once it stands (see `ui::unfold`).
            if shown.contains(&ROW)
                && let Some(row) = layout.children().nth(ROW).map(|l| l.bounds())
            {
                let covers = Rectangle { height: (row.height - self.lead).max(0.0), ..row };
                operation.container(Some(&widget::Id::new(crate::ui::unfold::STANDING_ID)), covers);
            }
            for (_, ((e, t), l)) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()).enumerate().filter(|(i, _)| shown.contains(i)) {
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
        let standing = self.standing(tree, layout, viewport);
        let views = Self::views(standing, viewport);
        let by = standing.map_or(0.0, |s| s.0);
        let shown = self.shown(tree);
        let mut out = Vec::new();
        for (i, ((e, t), l)) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()).enumerate().filter(|(i, _)| shown.contains(i)) {
            let moved = if i == ROW { translation + Vector::new(0.0, by) } else { translation };
            out.extend(e.as_widget_mut().overlay(t, l, renderer, &views(i), moved));
        }
        (!out.is_empty()).then(|| overlay::Group::with_children(out).overlay())
    }
}

/// `shown`, the row before the others.
fn row_first(shown: &[usize]) -> impl Iterator<Item = usize> + '_ {
    shown.iter().copied().filter(|i| *i == ROW).chain(shown.iter().copied().filter(|i| *i != ROW))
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
        assert_eq!(of(false)(ROW).position(), Some(Point::new(20.0, 120.0)), "the row, where it was laid out");
        assert_eq!((of(false)(0).position(), of(false)(2).position()), (None, None));
        assert_eq!(of(true)(2).position(), p.position());
    }
}
