//! A to-do's capture, drawn (see `model::capture`): the build has no raster image pipeline
//! (iced's `image` feature would bring a crate the lockfile does not have), so the picture is
//! drawn as a mesh, one vertex per pixel of a small copy of it, each with that pixel's colour,
//! the GPU blending between them. Under a hairline frame.

use crate::model::capture::Pixels;
use crate::ui::theme;
use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{self, Mesh, SolidVertex2D};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{Widget, tree};
use iced::{Border, Color, Element, Length, Rectangle, Renderer, Size, Theme, Transformation, mouse};

/// The most vertices a picture's mesh has (a larger picture is sampled more coarsely).
pub const MAX_VERTICES: usize = 40_000;

pub struct ShotView {
    img: Pixels,
    w: f32,
    h: f32,
}

/// `img` drawn `w` × `h` points.
pub fn shot_view<'a, M: 'a>(img: Pixels, w: f32, h: f32) -> Element<'a, M> {
    Element::new(ShotView { img, w, h })
}

/// How many vertices across and down a picture `img_w` × `img_h` gets drawn `w` × `h` points:
/// about one a point, never more than it has pixels, at most [`MAX_VERTICES`] in all.
pub fn grid(img_w: u32, img_h: u32, w: f32, h: f32) -> (usize, usize) {
    let mut gx = (w.ceil() as usize).min(img_w as usize).max(2);
    let mut gy = (h.ceil() as usize).min(img_h as usize).max(2);
    while gx * gy > MAX_VERTICES {
        gx = (gx * 3 / 4).max(2);
        gy = (gy * 3 / 4).max(2);
    }
    (gx, gy)
}

/// The mesh of `img` over `bounds`.
pub fn mesh_of(img: &Pixels, bounds: Rectangle) -> Option<Mesh> {
    if img.w == 0 || img.h == 0 || img.rgba.len() < (img.w * img.h * 4) as usize {
        return None;
    }
    let (gx, gy) = grid(img.w, img.h, bounds.width, bounds.height);
    let mut vertices = Vec::with_capacity(gx * gy);
    for j in 0..gy {
        let v = j as f32 / (gy - 1) as f32;
        let py = ((v * (img.h - 1) as f32).round() as u32).min(img.h - 1);
        for i in 0..gx {
            let u = i as f32 / (gx - 1) as f32;
            let px = ((u * (img.w - 1) as f32).round() as u32).min(img.w - 1);
            let at = ((py * img.w + px) * 4) as usize;
            let c = Color::from_rgba8(img.rgba[at], img.rgba[at + 1], img.rgba[at + 2], 1.0);
            vertices.push(SolidVertex2D { position: [bounds.x + u * bounds.width, bounds.y + v * bounds.height], color: color::pack(c) });
        }
    }
    let mut indices = Vec::with_capacity((gx - 1) * (gy - 1) * 6);
    for j in 0..gy - 1 {
        for i in 0..gx - 1 {
            let a = (j * gx + i) as u32;
            let b = a + 1;
            let c = a + gx as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    Some(Mesh::Solid { buffers: mesh::Indexed { vertices, indices }, transformation: Transformation::IDENTITY, clip_bounds: Rectangle::INFINITE })
}

impl<M> Widget<M, Theme, Renderer> for ShotView {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.w), Length::Fixed(self.h))
    }

    fn layout(&mut self, _tree: &mut tree::Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fixed(self.w), Length::Fixed(self.h))
    }

    fn draw(
        &self,
        _tree: &tree::Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::graphics::mesh::Renderer as _;
        let b = layout.bounds();
        if let Some(m) = mesh_of(&self.img, b) {
            renderer.draw_mesh(m);
        }
        let frame = Border { color: theme::ink(40), width: 1.0, radius: 3.0.into() };
        renderer.fill_quad(renderer::Quad { bounds: b, border: frame, ..renderer::Quad::default() }, Color::TRANSPARENT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_picture_is_a_grid_of_its_pixels_about_one_a_point() {
        assert_eq!(grid(300, 200, 140.0, 90.0), (140, 90));
        let (gx, gy) = grid(560, 360, 280.0, 180.0);
        assert!(gx * gy <= MAX_VERTICES && gx * 2 >= 280, "a large one, sampled more coarsely");
        assert_eq!(grid(40, 20, 280.0, 180.0), (40, 20), "never more than its pixels");
        let (gx, gy) = grid(4000, 4000, 4000.0, 4000.0);
        assert!(gx * gy <= MAX_VERTICES && gx > 100);
        let img = Pixels { w: 2, h: 2, rgba: Arc::new(vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]) };
        let Some(Mesh::Solid { buffers, .. }) = mesh_of(&img, Rectangle::new(iced::Point::new(10.0, 20.0), Size::new(100.0, 50.0))) else { panic!() };
        assert_eq!(buffers.vertices.len(), 4);
        assert_eq!(buffers.indices.len(), 6);
        assert_eq!(buffers.vertices[3].position, [110.0, 70.0]);
        assert_eq!(buffers.vertices[1].color.components(), color::pack(Color::from_rgb8(0, 255, 0)).components());
    }
}
