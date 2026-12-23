//! A grid of colours stretched over a widget's bounds, blended by the GPU (vertex colours, as
//! `ui::shot_view`'s pictures): the session page's spectrum and note pictures. The mesh is made
//! again only when its key changes; it takes no events.

use crate::ui::shot_view::MAX_VERTICES;
use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{self, Mesh, SolidVertex2D};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Widget, tree};
use iced::{Color, Element, Length, Rectangle, Renderer, Size, Theme, Transformation, Vector, mouse};
use std::cell::RefCell;

/// A strip of cells from left to right between two heights (0 the top, 1 the bottom), with a
/// colour above and below at each of its columns; `None`: nothing there.
pub struct Band {
    pub top: f32,
    pub bottom: f32,
    pub cells: Vec<Option<[Color; 2]>>,
}

/// The picture: what makes it for a size (its bands), and a key that says when to make it again.
pub struct Heat<F> {
    key: u64,
    make: F,
}

pub fn heat<'a, M: 'a>(key: u64, make: impl Fn(Size) -> Vec<Band> + 'a) -> Element<'a, M> {
    Element::new(Heat { key, make })
}

/// The bands as meshes over `size`, each of at most [`MAX_VERTICES`] (or one band's).
pub fn meshes(bands: &[Band], size: Size) -> Vec<Mesh> {
    let mut out = Vec::new();
    let mut vertices: Vec<SolidVertex2D> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let clip = Rectangle::with_size(size);
    let mut close = |vertices: &mut Vec<SolidVertex2D>, indices: &mut Vec<u32>| {
        if !indices.is_empty() {
            let buffers = mesh::Indexed { vertices: std::mem::take(vertices), indices: std::mem::take(indices) };
            out.push(Mesh::Solid { buffers, transformation: Transformation::IDENTITY, clip_bounds: clip });
        }
        vertices.clear();
        indices.clear();
    };
    for b in bands {
        if vertices.len() + b.cells.len() * 2 > MAX_VERTICES {
            close(&mut vertices, &mut indices);
        }
        let last = b.cells.len().saturating_sub(1).max(1) as f32;
        let (top, bottom) = (b.top * size.height, b.bottom * size.height);
        let mut before = false;
        for (i, c) in b.cells.iter().enumerate() {
            let Some([above, below]) = c else {
                before = false;
                continue;
            };
            let x = i as f32 / last * size.width;
            let n = vertices.len() as u32;
            vertices.push(SolidVertex2D { position: [x, top], color: color::pack(*above) });
            vertices.push(SolidVertex2D { position: [x, bottom], color: color::pack(*below) });
            if before {
                indices.extend_from_slice(&[n - 2, n - 1, n, n, n - 1, n + 1]);
            }
            before = true;
        }
    }
    close(&mut vertices, &mut indices);
    out
}

#[derive(Default)]
struct State(RefCell<Option<(u64, Size, mesh::Cache)>>);

impl<M, F: Fn(Size) -> Vec<Band>> Widget<M, Theme, Renderer> for Heat<F> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut tree::Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(&self, tree: &tree::Tree, renderer: &mut Renderer, _: &Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, _: &Rectangle) {
        use iced::advanced::graphics::mesh::Renderer as _;
        let b = layout.bounds();
        let mut kept = tree.state.downcast_ref::<State>().0.borrow_mut();
        if kept.as_ref().is_none_or(|k| k.0 != self.key || k.1 != b.size()) {
            *kept = Some((self.key, b.size(), mesh::Cache::new(meshes(&(self.make)(b.size()), b.size()).into())));
        }
        if let Some((_, _, cache)) = kept.as_ref().filter(|k| !k.2.is_empty()) {
            renderer.with_translation(Vector::new(b.x, b.y), |r| r.draw_mesh_cache(cache.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_become_quads_between_the_cells_there_and_no_mesh_is_too_large() {
        let c = Some([Color::WHITE, Color::BLACK]);
        let size = Size::new(100.0, 50.0);
        let one = meshes(&[Band { top: 0.0, bottom: 0.5, cells: vec![c, c, None, c, c, c] }], size);
        let [Mesh::Solid { buffers, .. }] = one.as_slice() else { panic!() };
        assert_eq!((buffers.vertices.len(), buffers.indices.len()), (10, 3 * 6), "a gap where nothing is");
        assert_eq!((buffers.vertices[0].position, buffers.vertices[9].position), ([0.0, 0.0], [100.0, 25.0]));
        let many: Vec<Band> = (0..60).map(|_| Band { top: 0.0, bottom: 1.0, cells: vec![c; 1000] }).collect();
        let all = meshes(&many, size);
        assert!(all.len() == 3 && all.iter().all(|m| matches!(m, Mesh::Solid { buffers, .. } if buffers.vertices.len() <= MAX_VERTICES)));
        assert!(meshes(&[], size).is_empty());
    }
}
