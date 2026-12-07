//! A value field that is also a vertical drag handle (the tempo).
//!
//! `drag_value(content, on_drag, on_end)` wraps `content` (a text field and its caption). A press
//! on it is held back from the field until the pointer moves or the button goes up:
//! - moved more than a few points: a drag. Each move publishes `on_drag(dy, fine)` (points moved
//!   since the last one, down positive; `fine` while shift is held) and the release publishes
//!   `on_end`. The field never sees the press, so it neither takes focus nor selects text.
//! - released in place: a click. The field gets the press and the release then, so it takes the
//!   focus and puts the caret where it was clicked, as if nothing had been in between.
//!
//! Everything else (keys, the wheel, presses elsewhere) goes straight to the field.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::keyboard;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// Points the pointer moves before a press counts as a drag.
const SLOP: f32 = 3.0;

pub struct DragValue<'a, M> {
    content: Element<'a, M>,
    on_drag: Box<dyn Fn(f32, bool) -> M + 'a>,
    on_end: M,
}

pub fn drag_value<'a, M>(content: impl Into<Element<'a, M>>, on_drag: impl Fn(f32, bool) -> M + 'a, on_end: M) -> DragValue<'a, M> {
    DragValue { content: content.into(), on_drag: Box::new(on_drag), on_end }
}

/// A press held back: where it was, the last position seen, and whether it became a drag.
#[derive(Default)]
struct State {
    press: Option<(Point, f32, bool)>,
    shift: bool,
}

/// What a pointer event does to a held press (pure, so it can be tested).
#[derive(Debug, PartialEq)]
enum Step {
    /// Not ours: give it to the field.
    Pass,
    /// Ours, nothing to say.
    Swallow,
    Drag(f32),
    End,
    /// A click after all: replay the press at this point, then the release.
    Click(Point),
}

fn step(press: &mut Option<(Point, f32, bool)>, event: &mouse::Event, over: Option<Point>) -> Step {
    match event {
        mouse::Event::ButtonPressed(mouse::Button::Left) => match over {
            Some(p) => {
                *press = Some((p, p.y, false));
                Step::Swallow
            }
            None => Step::Pass,
        },
        mouse::Event::CursorMoved { position } => match press {
            Some((p0, last, dragging)) => {
                if !*dragging && (position.y - p0.y).abs() <= SLOP && (position.x - p0.x).abs() <= SLOP {
                    return Step::Swallow;
                }
                *dragging = true;
                let dy = position.y - *last;
                *last = position.y;
                Step::Drag(dy)
            }
            None => Step::Pass,
        },
        mouse::Event::ButtonReleased(mouse::Button::Left) => match press.take() {
            Some((_, _, true)) => Step::End,
            // The caret goes where the press was.
            Some((p0, _, false)) => Step::Click(p0),
            None => Step::Pass,
        },
        _ => Step::Pass,
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for DragValue<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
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
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(node.size(), vec![node])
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
        let child = layout.children().next().unwrap_or(layout);
        let state = tree.state.downcast_mut::<State>();
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(m)) = event {
            state.shift = m.shift();
        }
        let step = match event {
            Event::Mouse(e) => step(&mut state.press, e, cursor.position_over(layout.bounds())),
            _ => Step::Pass,
        };
        let content = &mut self.content;
        let mut pass = |e: &Event, c: mouse::Cursor, shell: &mut Shell<'_, M>, tree: &mut Tree| {
            content.as_widget_mut().update(&mut tree.children[0], e, child, c, renderer, clipboard, shell, viewport);
        };
        match step {
            Step::Pass => pass(event, cursor, shell, tree),
            Step::Swallow => shell.capture_event(),
            Step::Drag(dy) => {
                shell.publish((self.on_drag)(dy, state.shift));
                shell.capture_event();
            }
            Step::End => {
                shell.publish(self.on_end.clone());
                shell.capture_event();
            }
            Step::Click(p) => {
                let at = mouse::Cursor::Available(p);
                pass(&Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), at, shell, tree);
                pass(event, at, shell, tree);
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
        let state = tree.state.downcast_ref::<State>();
        if state.press.is_some_and(|p| p.2) || cursor.is_over(layout.bounds()) {
            return mouse::Interaction::ResizingVertically;
        }
        let child = layout.children().next().unwrap_or(layout);
        self.content.as_widget().mouse_interaction(&tree.children[0], child, cursor, viewport, renderer)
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
        let child = layout.children().next().unwrap_or(layout);
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child, cursor, viewport);
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        let child = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().operate(&mut tree.children[0], child, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let child = layout.children().next().unwrap_or(layout);
        self.content.as_widget_mut().overlay(&mut tree.children[0], child, renderer, viewport, translation)
    }
}

impl<'a, M: Clone + 'a> From<DragValue<'a, M>> for Element<'a, M> {
    fn from(d: DragValue<'a, M>) -> Self {
        Element::new(d)
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, step};
    use iced::{Point, mouse};

    const PRESS: mouse::Event = mouse::Event::ButtonPressed(mouse::Button::Left);
    const RELEASE: mouse::Event = mouse::Event::ButtonReleased(mouse::Button::Left);

    fn moved(x: f32, y: f32) -> mouse::Event {
        mouse::Event::CursorMoved { position: Point::new(x, y) }
    }

    #[test]
    fn a_press_released_in_place_is_a_click_for_the_field() {
        let mut press = None;
        let p = Point::new(10.0, 10.0);
        assert_eq!(step(&mut press, &PRESS, Some(p)), Step::Swallow);
        assert_eq!(step(&mut press, &moved(11.0, 12.0), None), Step::Swallow, "a tremble is not a drag");
        assert_eq!(step(&mut press, &RELEASE, Some(p)), Step::Click(p));
        assert!(press.is_none());
    }

    #[test]
    fn a_vertical_move_is_a_drag_in_steps_and_the_release_ends_it() {
        let mut press = None;
        let p = Point::new(10.0, 10.0);
        step(&mut press, &PRESS, Some(p));
        assert_eq!(step(&mut press, &moved(10.0, 4.0), None), Step::Drag(-6.0));
        assert_eq!(step(&mut press, &moved(10.0, 3.0), None), Step::Drag(-1.0));
        assert_eq!(step(&mut press, &RELEASE, None), Step::End);
        assert_eq!(step(&mut press, &moved(10.0, 0.0), None), Step::Pass, "over");
    }

    #[test]
    fn presses_elsewhere_go_to_the_field() {
        let mut press = None;
        assert_eq!(step(&mut press, &PRESS, None), Step::Pass);
        assert_eq!(step(&mut press, &RELEASE, None), Step::Pass);
    }
}
