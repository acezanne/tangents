//! The deep purple backdrop: a vertical gradient under a few large soft glows.
//!
//! iced's canvas has no radial gradient, and stacking many faint discs to fake one loses the faint
//! channels to 8-bit rounding (the glow turns blue). So this is a small custom widget that draws
//! one triangle mesh with per-vertex colours, as the egui version did: the GPU interpolates the
//! colours, each pixel is blended once. The mesh is built in `layout` only when the size changes
//! and handed to the renderer as a `mesh::Cache`, so it is uploaded once, not every frame.

use crate::ui::theme::{self, rgba};
use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{self, Indexed, Mesh, Renderer as _, SolidVertex2D};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Widget, tree};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Transformation, Vector, mouse};
use std::sync::Arc;

/// Segments around each glow.
const SEGMENTS: u32 = 96;

pub struct Backdrop;

#[derive(Default)]
struct State {
    size: Size,
    cache: Option<mesh::Cache>,
}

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

    fn layout(&mut self, tree: &mut tree::Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = layout::atomic(limits, Length::Fill, Length::Fill);
        let size = node.size();
        let state = tree.state.downcast_mut::<State>();
        if state.cache.is_none() || state.size != size {
            state.size = size;
            let meshes: Arc<[Mesh]> = Arc::from(vec![backdrop(size)]);
            match &mut state.cache {
                Some(cache) => cache.update(meshes),
                None => state.cache = Some(mesh::Cache::new(meshes)),
            }
        }
        node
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
        let state = tree.state.downcast_ref::<State>();
        if let Some(cache) = &state.cache {
            let b = layout.bounds();
            renderer.with_translation(Vector::new(b.x, b.y), |r| r.draw_mesh_cache(cache.clone()));
        }
    }
}

impl<'a, Message: 'a, Theme: 'a> From<Backdrop> for Element<'a, Message, Theme, Renderer> {
    fn from(b: Backdrop) -> Self {
        Element::new(b)
    }
}

/// Collects vertices and triangles.
#[derive(Default)]
struct Builder {
    vertices: Vec<SolidVertex2D>,
    indices: Vec<u32>,
}

impl Builder {
    fn vertex(&mut self, p: Point, c: Color) -> u32 {
        let i = u32::try_from(self.vertices.len()).unwrap_or(u32::MAX);
        self.vertices.push(SolidVertex2D { position: [p.x, p.y], color: color::pack(c) });
        i
    }

    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }

    /// A radial glow fading from `color` at the centre, through 35 % at 0.45 of the radius (keeping
    /// the falloff soft rather than conical), to nothing at `radius`.
    fn glow(&mut self, c: Point, radius: f32, color: Color) {
        let center = self.vertex(c, color);
        let mid = Color { a: color.a * 0.35, ..color };
        let edge = Color { a: 0.0, ..color };
        let first = center + 1;
        for i in 0..SEGMENTS {
            let a = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
            let d = Vector::new(a.cos(), a.sin());
            self.vertex(c + d * (radius * 0.45), mid);
            self.vertex(c + d * radius, edge);
        }
        for i in 0..SEGMENTS {
            let (a, b) = (first + 2 * i, first + 2 * ((i + 1) % SEGMENTS));
            self.triangle(center, a, b);
            self.triangle(a, b, a + 1);
            self.triangle(b, b + 1, a + 1);
        }
    }
}

/// The whole backdrop for a window of `size`.
fn backdrop(size: Size) -> Mesh {
    let mut m = Builder::default();
    let corners = [
        (0.0, 0.0, theme::BG_TOP),
        (size.width, 0.0, theme::BG_TOP),
        (size.width, size.height, theme::BG_BOTTOM),
        (0.0, size.height, theme::BG_BOTTOM),
    ];
    let ids: Vec<u32> = corners.iter().map(|&(x, y, c)| m.vertex(Point::new(x, y), c)).collect();
    if let [a, b, c, d] = ids[..] {
        m.triangle(a, b, c);
        m.triangle(a, c, d);
    }
    let s = size.width.max(size.height);
    let at = |x: f32, y: f32| Point::new(size.width * x, size.height * y);
    m.glow(at(0.18, 0.12), s * 0.55, rgba(124, 58, 237, 70));
    m.glow(at(0.88, 0.78), s * 0.50, rgba(217, 70, 239, 46));
    m.glow(at(0.55, 1.05), s * 0.45, rgba(79, 70, 229, 50));
    m.glow(at(0.95, 0.0), s * 0.30, rgba(168, 85, 247, 36));
    Mesh::Solid {
        buffers: Indexed { vertices: m.vertices, indices: m.indices },
        transformation: Transformation::IDENTITY,
        clip_bounds: Rectangle::with_size(size),
    }
}

#[cfg(test)]
mod tests {
    use super::{SEGMENTS, backdrop};
    use iced::Size;
    use iced::advanced::graphics::mesh::Mesh;

    #[test]
    fn the_backdrop_is_whole_triangles_over_its_own_vertices() {
        let Mesh::Solid { buffers, .. } = backdrop(Size::new(800.0, 600.0)) else { panic!("a solid mesh") };
        assert!(buffers.indices.iter().all(|&i| (i as usize) < buffers.vertices.len()));
        // The gradient quad plus four glows of three triangles per segment.
        assert_eq!(buffers.indices.len(), 6 + 4 * 3 * 3 * SEGMENTS as usize);
    }
}
