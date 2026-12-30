//! Which track the pointer is over, told by the column of the tracks' headers and lanes: each of
//! its children is one track's (a header, a recording helper, a lane), so a track is all of its
//! children, and moving from its header to its lane does not leave it.
//!
//! Under something else on top (a popup, an edge handle: the cursor is lifted off this layer) no
//! track is entered, and the one the pointer is over is kept while it stays there.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

struct TrackHover<'a, M> {
    /// The track each of the column's children belongs to.
    tracks: Vec<u64>,
    /// The track the app has the pointer over.
    now: Option<u64>,
    on: Box<dyn Fn(Option<u64>) -> M + 'a>,
    content: Element<'a, M>,
}

/// The column `content`, whose children belong to `tracks`; `on` is sent when the pointer comes
/// over another track than `now`, or over none.
pub fn track_hover<'a, M: 'a>(
    tracks: Vec<u64>,
    now: Option<u64>,
    on: impl Fn(Option<u64>) -> M + 'a,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    Element::new(TrackHover { tracks, now, on: Box::new(on), content: content.into() })
}

/// What was last sent (none yet: `None`), so that several events before the app's next view send
/// it once.
#[derive(Default)]
struct State(Option<Option<u64>>);

/// The track at `cursor` among `rows` (each a track's box), `now` the one it was over.
fn under(rows: impl Iterator<Item = (u64, Rectangle)>, cursor: mouse::Cursor, viewport: &Rectangle, now: Option<u64>) -> Option<u64> {
    let (p, lifted): (Point, bool) = match cursor {
        mouse::Cursor::Available(p) => (p, false),
        mouse::Cursor::Levitating(p) => (p, true),
        mouse::Cursor::Unavailable => return None,
    };
    if !viewport.contains(p) {
        return None;
    }
    let mut rows = rows;
    rows.find(|(t, b)| b.contains(p) && (!lifted || now == Some(*t))).map(|(t, _)| t)
}

impl<M> Widget<M, Theme, Renderer> for TrackHover<'_, M> {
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
        let over = under(self.tracks.iter().copied().zip(layout.children().map(|c| c.bounds())), cursor, viewport, self.now);
        let sent = tree.state.downcast_mut::<State>();
        if over == self.now {
            sent.0 = Some(over);
        } else if sent.0 != Some(over) {
            sent.0 = Some(over);
            shell.publish((self.on)(over));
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
