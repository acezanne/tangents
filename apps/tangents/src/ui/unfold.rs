//! A folding section of a panel: its head, and (open) its content under it. As it unfolds, the
//! list it is in scrolls just far enough to show it: all of it, or, taller than the list, from its
//! top. Folding it scrolls nothing.
//!
//! [`unfold`] wraps the whole section. It notices itself that it has opened (by its state in the
//! widget tree, at the redraw after), whatever opened it, and sends the message it was given; the
//! app answers with [`reveal`]. A section that comes already open (another track inspected, a tab
//! changed) sends nothing: its key is new there.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{Outcome, Scrollable, scrollable::AbsoluteOffset};
use iced::advanced::widget::{self, Id, Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

/// Room left over and under a section scrolled into view.
const MARGIN: f32 = 8.0;
/// The id of a row that stays at its list's top (see `ui::sticky`): it covers what is under it.
pub const STANDING_ID: &str = "unfold.standing";

pub struct Unfold<'a, M> {
    key: String,
    open: bool,
    opened: M,
    content: Element<'a, M>,
}

/// `content`, a folding section named `key` (among all that may show in its place), now `open`;
/// `opened` is sent once it has unfolded.
pub fn unfold<'a, M: Clone + 'a>(key: String, open: bool, opened: M, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Unfold { key, open, opened, content: content.into() })
}

/// The section's id for [`reveal`].
pub fn id(key: &str) -> Id {
    Id::from(format!("unfold.{key}"))
}

/// What the section showed at the last redraw.
struct State {
    key: String,
    open: bool,
}

impl<M: Clone> Widget<M, Theme, Renderer> for Unfold<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State { key: self.key.clone(), open: self.open })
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

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        operation.container(Some(&id(&self.key)), layout.bounds());
        operation.traverse(&mut |operation| {
            if let Some(l) = layout.children().next() {
                self.content.as_widget_mut().operate(&mut tree.children[0], l, renderer, operation);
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
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let was = tree.state.downcast_mut::<State>();
            let same = was.key == self.key;
            if same && self.open && !was.open {
                shell.publish(self.opened.clone());
            }
            was.open = self.open;
            if !same {
                was.key.clone_from(&self.key);
            }
        }
        if let Some(l) = layout.children().next() {
            self.content.as_widget_mut().update(&mut tree.children[0], event, l, cursor, renderer, clipboard, shell, viewport);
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
        let inner = layout.children().next();
        inner.map_or_else(mouse::Interaction::default, |l| {
            self.content.as_widget().mouse_interaction(&tree.children[0], l, cursor, viewport, renderer)
        })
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
        if let Some(l) = layout.children().next() {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, l, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.children().next()?, renderer, viewport, translation)
    }
}

/// How far down a list `view` high, scrolled to `offset`, its first `covered` points under a
/// standing row, scrolls to show a section `h` high, `top` down its content. None: it shows.
pub fn offset_for(view: f32, covered: f32, offset: f32, top: f32, h: f32) -> Option<f32> {
    let from_top = (top - MARGIN - covered).max(0.0);
    let to = if h + 2.0 * MARGIN > view - covered || top < offset + covered {
        from_top
    } else if top + h > offset + view {
        top + h + MARGIN - view
    } else {
        return None;
    };
    ((to - offset).abs() > 0.5).then_some(to)
}

/// Scrolls the list the section `key` is in so that it shows (see [`offset_for`]); nothing where
/// it is in none.
pub fn reveal<T: Send + 'static>(key: &str) -> iced::Task<T> {
    iced::advanced::widget::operate(Find { id: id(key), lists: Vec::new(), next: None, within: None, found: None }).discard()
}

/// A scrolled list, as laid out.
struct List {
    bounds: Rectangle,
    content: Rectangle,
    offset: f32,
    /// The standing row above the section, its height.
    covered: f32,
}

/// Finds the section and the innermost list around it.
struct Find {
    id: Id,
    /// Every list met, in the widgets' order (the scrolling finds its own by that).
    lists: Vec<List>,
    /// The list about to be entered, and the one inside.
    next: Option<usize>,
    within: Option<usize>,
    /// The list, and the section in it.
    found: Option<(usize, Rectangle)>,
}

impl Operation for Find {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let was = self.within;
        if let Some(n) = self.next.take() {
            self.within = Some(n);
        }
        operate(self);
        self.within = was;
    }

    fn scrollable(&mut self, _: Option<&Id>, bounds: Rectangle, content: Rectangle, by: Vector, _: &mut dyn Scrollable) {
        self.lists.push(List { bounds, content, offset: by.y, covered: 0.0 });
        self.next = Some(self.lists.len() - 1);
    }

    fn container(&mut self, i: Option<&Id>, bounds: Rectangle) {
        let Some((i, at)) = i.zip(self.within) else { return };
        if self.found.is_none() && *i == Id::new(STANDING_ID) {
            self.lists[at].covered = bounds.height;
        } else if self.found.is_none() && *i == self.id {
            self.found = Some((at, bounds));
        }
    }

    fn finish(&self) -> Outcome<()> {
        let Some((at, section)) = self.found else { return Outcome::None };
        let l = &self.lists[at];
        match offset_for(l.bounds.height, l.covered, l.offset, section.y - l.content.y, section.height) {
            Some(to) => Outcome::Chain(Box::new(Scroll { list: at, met: 0, to: to.min((l.content.height - l.bounds.height).max(0.0)) })),
            None => Outcome::None,
        }
    }
}

/// Scrolls the list met `list`-th.
struct Scroll {
    list: usize,
    met: usize,
    to: f32,
}

impl Operation for Scroll {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(&mut self, _: Option<&Id>, _: Rectangle, _: Rectangle, _: Vector, state: &mut dyn widget::operation::Scrollable) {
        if self.met == self.list {
            state.scroll_to(AbsoluteOffset { x: None, y: Some(self.to) });
        }
        self.met += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::offset_for;

    #[test]
    fn a_section_scrolls_only_as_far_as_it_must() {
        assert_eq!(offset_for(400.0, 0.0, 100.0, 150.0, 200.0), None, "in view: still");
        assert_eq!(offset_for(400.0, 0.0, 100.0, 400.0, 200.0), Some(208.0), "low: its end, the margin under it");
        assert_eq!(offset_for(400.0, 0.0, 300.0, 200.0, 100.0), Some(192.0), "above: its top");
        assert_eq!(offset_for(400.0, 0.0, 0.0, 100.0, 900.0), Some(92.0), "taller than the list: its top");
        assert_eq!(offset_for(400.0, 30.0, 200.0, 210.0, 100.0), Some(172.0), "from under the standing row");
        assert_eq!(offset_for(400.0, 30.0, 0.0, 300.0, 900.0), Some(262.0), "its top, clear of the standing row");
        assert_eq!(offset_for(400.0, 0.0, 0.0, 4.0, 900.0), None, "already at its top");
    }
}
