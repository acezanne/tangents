//! tangents' look, drawn straight onto egui's painter: no stock widgets.

use egui::epaint::{Mesh, Shape};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};

pub const TOP: Color32 = Color32::from_rgb(0x15, 0x0a, 0x33);
pub const BOTTOM: Color32 = Color32::from_rgb(0x0d, 0x06, 0x20);
pub const NOTE: Color32 = Color32::from_rgb(0xcf, 0xbd, 0xff);
pub const ERROR: Color32 = Color32::from_rgb(0xff, 0xb4, 0xd2);

pub fn white(alpha: u8) -> Color32 {
    Color32::from_white_alpha(alpha)
}

fn glow(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The deep purple backdrop: a vertical gradient under a few large soft glows.
pub fn background(p: &Painter, r: Rect) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), TOP);
    m.colored_vertex(r.right_top(), TOP);
    m.colored_vertex(r.right_bottom(), BOTTOM);
    m.colored_vertex(r.left_bottom(), BOTTOM);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
    let s = r.width().max(r.height());
    blob(p, r.lerp_inside(vec2(0.18, 0.12)), s * 0.55, glow(124, 58, 237, 70));
    blob(p, r.lerp_inside(vec2(0.88, 0.78)), s * 0.50, glow(217, 70, 239, 46));
    blob(p, r.lerp_inside(vec2(0.55, 1.05)), s * 0.45, glow(79, 70, 229, 50));
    blob(p, r.lerp_inside(vec2(0.95, 0.0)), s * 0.30, glow(168, 85, 247, 36));
}

/// A radial glow fading from `color` at the centre to nothing at `radius`.
fn blob(p: &Painter, c: Pos2, radius: f32, color: Color32) {
    const RING: u32 = 64;
    let mut m = Mesh::default();
    m.colored_vertex(c, color);
    // A midway ring keeps the falloff soft rather than conical.
    let mid = color.gamma_multiply(0.35);
    for i in 0..RING {
        let a = i as f32 / RING as f32 * std::f32::consts::TAU;
        let d = vec2(a.cos(), a.sin());
        m.colored_vertex(c + d * radius * 0.45, mid);
        m.colored_vertex(c + d * radius, Color32::TRANSPARENT);
    }
    for i in 0..RING {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % RING));
        m.add_triangle(0, a, b);
        m.add_triangle(a, b, a + 1);
        m.add_triangle(b, b + 1, a + 1);
    }
    p.add(Shape::mesh(m));
}

pub fn text(p: &Painter, at: Pos2, anchor: Align2, s: &str, size: f32, color: Color32) -> Rect {
    p.text(at, anchor, s, FontId::proportional(size), color)
}

pub fn text_width(p: &Painter, s: &str, size: f32) -> f32 {
    p.layout_no_wrap(s.to_string(), FontId::proportional(size), Color32::WHITE).size().x
}

/// A frosted pill: translucent fill, hairline edge.
pub fn pill(p: &Painter, r: Rect, fill: u8, edge: u8) {
    let radius = r.height() / 2.0;
    p.rect_filled(r, radius, white(fill));
    p.rect_stroke(r, radius, Stroke::new(1.0, white(edge)), egui::StrokeKind::Inside);
}

/// The round play/pause button.
pub fn play_button(p: &Painter, c: Pos2, r: f32, playing: bool, hover: bool) {
    p.circle_filled(c, r + 6.0, glow(168, 85, 247, if hover { 60 } else { 32 }));
    p.circle_filled(c, r, white(if hover { 46 } else { 28 }));
    p.circle_stroke(c, r, Stroke::new(1.0, white(110)));
    if playing {
        for dx in [-4.5, 4.5] {
            p.rect_filled(Rect::from_center_size(c + vec2(dx, 0.0), vec2(4.0, 14.0)), 2.0, Color32::WHITE);
        }
    } else {
        let pts = vec![c + vec2(-4.5, -8.0), c + vec2(8.5, 0.0), c + vec2(-4.5, 8.0)];
        p.add(Shape::convex_polygon(pts, Color32::WHITE, Stroke::NONE));
    }
}

/// A small window glyph for the editor button.
pub fn window_icon(p: &Painter, c: Pos2, alpha: u8) {
    let r = Rect::from_center_size(c, vec2(12.0, 10.0));
    p.rect_stroke(r, 2.0, Stroke::new(1.2, white(alpha)), egui::StrokeKind::Inside);
    p.line_segment([pos2(r.left(), r.top() + 3.0), pos2(r.right(), r.top() + 3.0)], Stroke::new(1.2, white(alpha)));
}

/// A note: a soft violet pill with a faint glow.
pub fn note(p: &Painter, r: Rect) {
    p.rect_filled(r.expand(2.5), (r.height() + 5.0) / 2.0, glow(192, 132, 252, 46));
    p.rect_filled(r, r.height() / 2.0, NOTE);
    let shine = Rect::from_min_max(r.left_top() + vec2(r.height() * 0.4, 1.5), pos2(r.right() - r.height() * 0.4, r.top() + 3.0));
    if shine.width() > 0.0 {
        p.rect_filled(shine, 1.5, white(90));
    }
}
