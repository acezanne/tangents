//! Deep space behind the panels: a near-black vertical gradient, a few very soft, sparse nebulae
//! of indigo, violet and cold blue, and a faint static star field.
//!
//! The stars are placed by a fixed pseudo-random sequence over the window's own proportions, so
//! the same size always gives the same sky (screenshots are stable) and nothing moves.
//!
//! iced's canvas has no radial gradient, and stacking many faint discs to fake one loses the faint
//! channels to 8-bit rounding (the glow turns blue). So this is a small custom widget that draws
//! one triangle mesh with per-vertex colours, as the egui version did: the GPU interpolates the
//! colours, each pixel is blended once. The mesh is built in `layout` only when the size changes
//! and handed to the renderer as a `mesh::Cache`, so it is uploaded once, not every frame.

use crate::ui::theme;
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

    /// A star: a tiny square of `size` points.
    fn star(&mut self, c: Point, size: f32, color: Color) {
        let h = size / 2.0;
        let [a, b, cc, d] = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(dx, dy)| self.vertex(Point::new(c.x + dx, c.y + dy), color));
        self.triangle(a, b, cc);
        self.triangle(a, cc, d);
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
    m.glow(at(0.16, 0.10), s * 0.60, theme::NEBULA_INDIGO);
    m.glow(at(0.86, 0.82), s * 0.50, theme::NEBULA_VIOLET);
    m.glow(at(0.52, 1.08), s * 0.42, theme::NEBULA_BLUE);
    m.glow(at(0.97, 0.02), s * 0.26, theme::NEBULA_VIOLET);
    for (p, size, color) in stars(size) {
        m.star(p, size, color);
    }
    Mesh::Solid {
        buffers: Indexed { vertices: m.vertices, indices: m.indices },
        transformation: Transformation::IDENTITY,
        clip_bounds: Rectangle::with_size(size),
    }
}

/// The star field for a window of `size`: position, size and colour of each star. Most are tiny
/// and very faint; one in twelve is a little brighter.
fn stars(size: Size) -> Vec<(Point, f32, Color)> {
    let n = (size.width * size.height / 1_000_000.0 * theme::STAR_DENSITY) as usize;
    // A small linear congruential sequence: the same sky for the same size, nothing to seed.
    let mut state: u32 = 0x9e37_79b9;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / (1u32 << 24) as f32
    };
    (0..n)
        .map(|_| {
            let p = Point::new(next() * size.width, next() * size.height);
            let bright = next() < 1.0 / 12.0;
            let r = next();
            let (dot, alpha) = if bright { (1.3 + 0.4 * r, 0.7 + 0.3 * r) } else { (0.7 + 0.5 * r, 0.18 + 0.32 * r) };
            (p, dot, Color { a: theme::STAR.a * alpha, ..theme::STAR })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{SEGMENTS, backdrop, stars};
    use iced::Size;
    use iced::advanced::graphics::mesh::Mesh;

    #[test]
    fn the_backdrop_is_whole_triangles_over_its_own_vertices() {
        let size = Size::new(800.0, 600.0);
        let Mesh::Solid { buffers, .. } = backdrop(size) else { panic!("a solid mesh") };
        assert!(buffers.indices.iter().all(|&i| (i as usize) < buffers.vertices.len()));
        // The gradient quad, four glows of three triangles per segment, two per star.
        assert_eq!(buffers.indices.len(), 6 + 4 * 3 * 3 * SEGMENTS as usize + 6 * stars(size).len());
    }

    #[test]
    fn the_sky_is_sparse_quiet_and_the_same_every_time() {
        let size = Size::new(1280.0, 800.0);
        let a = stars(size);
        assert_eq!(a, stars(size), "deterministic");
        assert!((100..300).contains(&a.len()), "sparse: {}", a.len());
        assert!(a.iter().all(|(p, s, c)| p.x <= size.width && p.y <= size.height && *s < 2.0 && c.a <= crate::ui::theme::STAR.a));
    }
}
