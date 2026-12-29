//! What is drawn behind the panels: the theme's main background, flat, or a gradient from it to
//! its second colour (see `theme::Palette::gradient`): top to bottom, or from the middle out to
//! the corners, as the piano room's. (The starfield and nebulae of deep space are gone, in both
//! modes.)
//!
//! A gradient is one mesh the GPU blends (vertex colours, mixed as the eye sees them): top to
//! bottom a quad, from the middle out a fan to points along the edges, along whose rays
//! `Gradient::at` is a straight line.

use crate::ui::room3d::Gradient;
use crate::ui::theme;
use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{self, Mesh, SolidVertex2D};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Widget, tree};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Transformation, Vector, mouse};
use std::cell::{Cell, RefCell};

pub struct Backdrop;

/// The fan's points along each edge.
const EDGE: usize = 32;

thread_local! {
    /// Where the backdrop was last drawn (it is drawn before what lies on it).
    static DRAWN: Cell<Rectangle> = const { Cell::new(Rectangle { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }) };
}

/// The backdrop's colour at `p` in the window: for what clears a small patch of itself to it.
pub fn colour_at(p: Point) -> Color {
    let b = DRAWN.with(Cell::get);
    colour(theme::current().gradient, Point::new(p.x - b.x, p.y - b.y), b.size())
}

fn colour(g: Gradient, p: Point, size: Size) -> Color {
    theme::mix(theme::background(), theme::second_background(), g.at([p.x, p.y], [size.width, size.height]))
}

/// The gradient's mesh over `size`; none while plain.
fn gradient_mesh(g: Gradient, size: Size) -> Option<Mesh> {
    let (w, h) = (size.width, size.height);
    let at = |x: f32, y: f32| SolidVertex2D { position: [x, y], color: color::pack(colour(g, Point::new(x, y), size)) };
    let (vertices, indices) = match g {
        Gradient::Plain => return None,
        Gradient::Horizontal => (vec![at(0.0, 0.0), at(w, 0.0), at(w, h), at(0.0, h)], vec![0, 1, 2, 0, 2, 3]),
        Gradient::Circular => {
            let share = |i: usize| i as f32 / EDGE as f32;
            let mut v = vec![at(w / 2.0, h / 2.0)];
            v.extend((0..EDGE).map(|i| at(w * share(i), 0.0)));
            v.extend((0..EDGE).map(|i| at(w, h * share(i))));
            v.extend((0..EDGE).map(|i| at(w * (1.0 - share(i)), h)));
            v.extend((0..EDGE).map(|i| at(0.0, h * (1.0 - share(i)))));
            let round = 4 * EDGE as u32;
            (v, (0..round).flat_map(|i| [0, 1 + i, 1 + (i + 1) % round]).collect())
        }
    };
    let buffers = mesh::Indexed { vertices, indices };
    Some(Mesh::Solid { buffers, transformation: Transformation::IDENTITY, clip_bounds: Rectangle::with_size(size) })
}

/// The mesh as last made, and for which palette and size.
#[derive(Default)]
struct State(RefCell<Option<(u64, Size, mesh::Cache)>>);

impl<Message, Theme> Widget<Message, Theme, Renderer> for Backdrop {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut tree::Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::graphics::mesh::Renderer as _;
        let b = layout.bounds();
        DRAWN.with(|d| d.set(b));
        renderer.fill_quad(renderer::Quad { bounds: b, ..renderer::Quad::default() }, theme::background());
        let mut kept = tree.state.downcast_ref::<State>().0.borrow_mut();
        let now = theme::generation();
        if kept.as_ref().is_none_or(|k| k.0 != now || k.1 != b.size()) {
            let mesh = gradient_mesh(theme::current().gradient, b.size());
            *kept = Some((now, b.size(), mesh::Cache::new(mesh.into_iter().collect())));
        }
        if let Some((_, _, cache)) = kept.as_ref().filter(|k| !k.2.is_empty()) {
            renderer.with_translation(Vector::new(b.x, b.y), |r| r.draw_mesh_cache(cache.clone()));
        }
    }
}

impl<'a, Message: 'a, Theme: 'a> From<Backdrop> for Element<'a, Message, Theme, Renderer> {
    fn from(b: Backdrop) -> Self {
        Element::new(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gradient_covers_the_window_from_the_first_colour_to_the_second() {
        let size = Size::new(300.0, 200.0);
        assert!(gradient_mesh(Gradient::Plain, size).is_none());
        for (g, first) in [(Gradient::Horizontal, Point::ORIGIN), (Gradient::Circular, Point::new(150.0, 100.0))] {
            assert_eq!(colour(g, first, size), theme::background());
            assert_eq!(colour(g, Point::new(300.0, 200.0), size), theme::second_background());
            let Some(Mesh::Solid { buffers, .. }) = gradient_mesh(g, size) else { panic!() };
            let area: f32 = buffers
                .indices
                .chunks(3)
                .map(|t| {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| buffers.vertices[i as usize].position);
                    ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
                })
                .sum();
            assert!((area - 300.0 * 200.0).abs() < 1.0, "{g:?}: no gap, no overlap ({area})");
        }
    }
}
