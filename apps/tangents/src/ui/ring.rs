//! Every slider's handle (but the main output's fader): a small ring, as tg-piano's autotouch
//! has it. A hollow circle with a thin light edge and a faint glass body, a halo of the ground
//! round it so the groove and the lit stretch stop short of it; hovered it brightens, held its
//! edge is full. One look, drawn here for the canvases (`fader`, `range`) and given to iced's own
//! sliders (`theme::thin_slider`, `theme::zoom_slider`) through [`style`].

use crate::ui::theme;
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::widget::slider;
use iced::{Background, Point};

/// The ring's radius; a mixer strip's (`sturdy`) a point larger.
pub const R: f32 = 5.5;
pub const R_STURDY: f32 = 6.5;
/// The halo of the ground round it.
pub const HALO: f32 = 2.0;

/// How it is drawn now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ring {
    pub hot: bool,
    pub held: bool,
    /// Receded (a muted channel or pad).
    pub dim: bool,
}

impl Ring {
    /// The glass body's strength.
    pub fn body(self) -> f32 {
        self.fade(if self.hot || self.held { 0.16 } else { 0.11 })
    }

    /// The edge's strength.
    pub fn edge(self) -> f32 {
        self.fade(if self.held {
            1.0
        } else if self.hot {
            0.8
        } else {
            0.58
        })
    }

    fn fade(self, a: f32) -> f32 {
        if self.dim { a * 0.5 } else { a }
    }
}

/// Draws the ring of radius `r` centred on `p`.
pub fn draw(f: &mut Frame, p: Point, r: f32, ring: Ring) {
    draw_w(f, p, r, 1.0, ring);
}

/// The same with its edge `w` wide (a canvas note handle's, see `note_mark::RING_W`).
pub fn draw_w(f: &mut Frame, p: Point, r: f32, w: f32, ring: Ring) {
    f.fill(&Path::circle(p, r + HALO), theme::fade(theme::background(), 0.75));
    let cap = Path::circle(p, r);
    f.fill(&cap, theme::fade(theme::text(), ring.body()));
    f.stroke(&cap, Stroke::default().with_width(w).with_color(theme::fade(theme::text(), ring.edge())));
}

/// The ring as an iced slider's handle (no halo there: an opaque body of the ground and the
/// glass mixed, so the rail stops at its edge).
pub fn handle(status: slider::Status) -> slider::Handle {
    let ring = Ring { hot: matches!(status, slider::Status::Hovered), held: matches!(status, slider::Status::Dragged), dim: false };
    slider::Handle {
        shape: slider::HandleShape::Circle { radius: R },
        background: Background::Color(theme::mix(theme::background(), theme::text(), ring.body())),
        border_width: 1.0,
        border_color: theme::fade(theme::text(), ring.edge()),
    }
}

/// The ring's edge colour as drawn.
#[cfg(test)]
pub fn edge_color(ring: Ring) -> iced::Color {
    theme::fade(theme::text(), ring.edge())
}

#[cfg(test)]
mod tests {
    use super::{Ring, handle};
    use iced::widget::slider;

    #[test]
    fn the_ring_brightens_hovered_and_is_full_held_and_recedes_dimmed() {
        let rest = Ring::default();
        let hot = Ring { hot: true, ..rest };
        let held = Ring { held: true, ..rest };
        assert!(rest.edge() < hot.edge() && hot.edge() < held.edge());
        assert_eq!(held.edge(), 1.0);
        assert!(Ring { dim: true, ..rest }.edge() < rest.edge());
        assert!(rest.body() < 0.2, "a hollow ring, not a solid cap");
    }

    #[test]
    fn iced_sliders_get_the_same_ring() {
        let h = handle(slider::Status::Active);
        assert_eq!(h.shape, slider::HandleShape::Circle { radius: super::R });
        assert_eq!(h.border_width, 1.0);
        assert_eq!(h.border_color, super::edge_color(Ring::default()));
    }

    /// Every source file under `src`, with its path.
    fn sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
        out
    }

    #[test]
    fn one_ring_for_every_slider_but_the_main_faders_cap() {
        // iced's sliders: every handle is the ring's.
        for (path, src) in sources() {
            if path.ends_with("ui/ring.rs") {
                continue;
            }
            assert!(!src.contains("slider::Handle {"), "{path}: a slider handle of its own (use `ring::handle`)");
            assert!(!src.contains("HandleShape::"), "{path}: a slider handle shape of its own");
        }
        // The canvases: the fader and the range draw the ring; the fader's only cap is the main's.
        let fader = include_str!("fader.rs");
        let range = include_str!("range.rs");
        assert_eq!(fader.matches("ring::draw(").count(), 2, "standing and lying");
        assert_eq!(range.matches("ring::draw(").count(), 1);
        let main = &fader[fader.find("fn draw_main").unwrap()..];
        let main = &main[..main.find("fn draw_segments").unwrap()];
        assert_eq!(fader.matches("rounded_rectangle").count(), 1, "one cap left");
        assert!(main.contains("rounded_rectangle"), "and it is the main output's");
    }
}
