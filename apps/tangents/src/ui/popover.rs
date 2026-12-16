//! A popover: a trigger widget with a panel that opens under it, over everything else.
//!
//! `anchored(trigger, panel, align, on_dismiss)` shows `trigger` in place and, while `panel` is
//! `Some`, the panel as an overlay just below the trigger (left edges aligned, or right edges with
//! [`Align::End`]), kept inside the window. A press outside the panel and the trigger publishes
//! `on_dismiss` (and still reaches what is under it); events over the panel stop there.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::widget::space;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// Which edges of trigger and panel line up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    End,
    /// To the right of the trigger, bottom edges level (a menu from a corner button).
    Beside,
}

/// Gap between trigger and panel, and the margin kept from the window's edges.
const GAP: f32 = 6.0;
const MARGIN: f32 = 8.0;

pub struct Anchored<'a, M> {
    trigger: Element<'a, M>,
    panel: Element<'a, M>,
    open: bool,
    align: Align,
    on_dismiss: M,
}

pub fn anchored<'a, M: Clone + 'a>(
    trigger: impl Into<Element<'a, M>>,
    panel: Option<Element<'a, M>>,
    align: Align,
    on_dismiss: M,
) -> Anchored<'a, M> {
    let open = panel.is_some();
    Anchored { trigger: trigger.into(), panel: panel.unwrap_or_else(|| space().into()), open, align, on_dismiss }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Anchored<'_, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.trigger), Tree::new(&self.panel)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.trigger.as_widget(), self.panel.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.trigger.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.trigger.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.trigger.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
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
        self.trigger.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.trigger.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.trigger.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        self.trigger.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let [trigger_tree, panel_tree] = &mut tree.children[..] else { return None };
        if !self.open {
            return self.trigger.as_widget_mut().overlay(trigger_tree, layout, renderer, viewport, translation);
        }
        let anchor = layout.bounds() + translation;
        Some(overlay::Element::new(Box::new(Panel {
            panel: &mut self.panel,
            tree: panel_tree,
            anchor,
            align: self.align,
            on_dismiss: self.on_dismiss.clone(),
        })))
    }
}

impl<'a, M: Clone + 'a> From<Anchored<'a, M>> for Element<'a, M> {
    fn from(a: Anchored<'a, M>) -> Self {
        Element::new(a)
    }
}

struct Panel<'a, 'b, M> {
    panel: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    anchor: Rectangle,
    align: Align,
    on_dismiss: M,
}

/// Where a panel of `size` goes for a trigger at `anchor` in a window of `window` size.
pub fn place(anchor: Rectangle, size: Size, window: Size, align: Align) -> Point {
    let x = match align {
        Align::Start => anchor.x,
        Align::End => anchor.x + anchor.width - size.width,
        Align::Beside => {
            let x = anchor.x + anchor.width + GAP;
            let y = (anchor.y + anchor.height - size.height).min(window.height - size.height - MARGIN);
            return Point::new(x.clamp(MARGIN, (window.width - size.width - MARGIN).max(MARGIN)), y.max(MARGIN));
        }
    };
    let below = anchor.y + anchor.height + GAP;
    let y = if below + size.height > window.height - MARGIN && anchor.y - GAP - size.height >= MARGIN { anchor.y - GAP - size.height } else { below };
    // Fitting neither under nor over the trigger: as low as it can be and still end in the window.
    let y = y.min(window.height - size.height - MARGIN);
    Point::new(x.clamp(MARGIN, (window.width - size.width - MARGIN).max(MARGIN)), y.max(MARGIN))
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for Panel<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let below = if self.align == Align::Beside {
            bounds.height - 2.0 * MARGIN
        } else {
            (bounds.height - (self.anchor.y + self.anchor.height + GAP) - MARGIN).max(self.anchor.y - GAP - MARGIN).max(80.0)
        };
        let limits = layout::Limits::new(Size::ZERO, Size::new(bounds.width - 2.0 * MARGIN, below));
        let node = self.panel.as_widget_mut().layout(self.tree, renderer, &limits);
        let at = place(self.anchor, node.size(), bounds, self.align);
        node.move_to(at)
    }

    fn draw(&self, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor) {
        let bounds = layout.bounds();
        self.panel.as_widget().draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        self.panel.as_widget_mut().operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        self.panel.as_widget_mut().update(self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds);
        if let Event::Mouse(m) = event {
            let over = cursor.is_over(bounds);
            if matches!(m, mouse::Event::ButtonPressed(_)) && !over && !cursor.is_over(self.anchor) {
                shell.publish(self.on_dismiss.clone());
            }
            if over && !shell.is_event_captured() {
                shell.capture_event();
            }
        }
    }

    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        let bounds = layout.bounds();
        self.panel.as_widget().mouse_interaction(self.tree, layout, cursor, &bounds, renderer)
    }

    fn overlay<'c>(&'c mut self, layout: Layout<'c>, renderer: &Renderer) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        self.panel.as_widget_mut().overlay(self.tree, layout, renderer, &layout.bounds(), Vector::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::{Align, place};
    use iced::{Rectangle, Size};

    #[test]
    fn panels_open_below_and_stay_in_the_window() {
        let window = Size::new(1000.0, 700.0);
        let trigger = Rectangle { x: 100.0, y: 10.0, width: 40.0, height: 30.0 };
        let at = place(trigger, Size::new(200.0, 300.0), window, Align::Start);
        assert_eq!(at.x, 100.0);
        assert!(at.y > trigger.y + trigger.height);
        let end = place(trigger, Size::new(200.0, 300.0), window, Align::End);
        assert!(end.x < at.x, "end-aligned panels grow to the left");
        let right = Rectangle { x: 980.0, ..trigger };
        let p = place(right, Size::new(200.0, 300.0), window, Align::Start);
        assert!(p.x + 200.0 <= window.width, "pushed back inside");
        let low = Rectangle { y: 600.0, ..trigger };
        let up = place(low, Size::new(200.0, 300.0), window, Align::Start);
        assert!(up.y + 300.0 <= low.y, "opens upward when there is no room below");
    }
}
