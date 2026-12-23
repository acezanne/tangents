//! The tiles' geometry (two equal halves, the picture to the edges, the words' padding), their
//! grounds and what of the picture the round corners leave.

use super::*;
use iced::widget::button::Status;

#[test]
fn a_grid_tile_is_two_equal_halves_and_its_words_fit_the_lower_one() {
    assert_eq!(GRID_H, 2.0 * HALF_H);
    // Five lines at most: the name, the facts, the counts, the lineage, the sessions.
    let px = |p: f32| theme::page_text(crate::app::gallery::WELCOME_TEXT, || theme::sz(p));
    let lines = 1.3 * px(TEXT_SM + 1.0) + 2.0 * 1.3 * px(CAPTION) + 2.0 * GLYPH_H + 4.0 * 3.0;
    assert!(lines + 2.0 * WORDS_PAD <= HALF_H, "{lines} and the padding in {HALF_H}");
    assert_eq!(CORNER, RADIUS - EDGE, "the picture's corners follow the tile's, inside its edge");
}

/// Every box laid out, in order.
#[derive(Default)]
struct Boxes(Vec<Rectangle>);

impl iced::advanced::widget::Operation for Boxes {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn container(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: Rectangle) {
        self.0.push(bounds);
    }
}

#[test]
fn the_picture_fills_the_top_half_to_the_edges_and_the_words_keep_their_padding() {
    let Ok(mut l) = crate::look::Look::new(crate::app::Tangents::boot_welcome(None)) else { return };
    let full = || container(space().width(Length::Fill).height(Length::Fill));
    let e: Element<'_, ()> = halves(full(), full(), HALF_H);
    let mut b = Boxes::default();
    l.operate_on(e, Size::new(TILE_W, GRID_H), &mut b);
    let is = |x, y, width, height| Rectangle { x, y, width, height };
    assert!(b.0.contains(&is(EDGE, EDGE, TILE_W - 2.0 * EDGE, HALF_H - EDGE)), "the picture: {:?}", b.0);
    assert!(b.0.contains(&is(WORDS_PAD, HALF_H + WORDS_PAD, TILE_W - 2.0 * WORDS_PAD, HALF_H - 2.0 * WORDS_PAD)), "the words: {:?}", b.0);
}

#[test]
fn the_grounds_are_the_secondary_and_the_panels_at_one_alpha_and_text_reads_on_them() {
    for dark in [true, false] {
        theme::install(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT });
        let (top, bottom) = grounds(0.0);
        let near = |a: Color, b: Color| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() + (a.a - b.a).abs() < 1e-3;
        assert!(near(top, Color { a: theme::TILE_ALPHA, ..theme::secondary_ground() }));
        assert!(near(bottom, Color { a: theme::TILE_ALPHA, ..theme::panel_ground() }));
        assert_eq!(way_in(0.0), top, "the ways in are on the pictures' ground");
        // The worst a tile can sit over: a stroke of the wordmark as light (dark) as the text.
        let behind = if dark { Color::WHITE } else { Color::BLACK };
        for l in [0.0, 0.05, 0.12] {
            let (top, bottom) = grounds(l);
            for g in [top, bottom] {
                let seen = theme::mix(behind, Color { a: 1.0, ..g }, g.a);
                let c = theme::contrast(theme::text(), seen);
                assert!(c >= 4.5, "text on a tile (dark {dark}, lit {l}): {c:.2}");
            }
        }
        // The two colours meet at the middle, in a hard step.
        let Some(Background::Gradient(iced::Gradient::Linear(g))) = halves_skin(false, false, true)(&Theme::Dark, Status::Active).background else {
            panic!("a step of two colours");
        };
        let stops: Vec<_> = g.stops.iter().flatten().collect();
        assert_eq!(stops.len(), 4);
        assert!(near(stops[1].color, top) && near(stops[2].color, bottom));
        assert!((stops[1].offset + stops[2].offset - 1.0).abs() < 1e-6 && stops[2].offset - stops[1].offset < 0.005);
    }
    theme::install(theme::Palette::DARK);
}

#[test]
fn nothing_of_the_picture_is_drawn_outside_the_round_corners() {
    assert_eq!(corner_inset(9.0, 9.0), 0.0);
    assert_eq!(corner_inset(9.0, 0.0), 9.0);
    assert_eq!(corner_inset(0.0, 0.0), 0.0);
    let l = Look { size: Size::new(200.0, 100.0), strength: 1.0, by_note: false, zoom: VZoom::default(), corner: 9.0, ink: None };
    for y in [0.0, 2.0, 4.0, 8.0] {
        let i = corner_inset(9.0, y);
        let (x, w) = l.bar(0.0, 1.0, y);
        assert!(x >= i && x + w <= 200.0 - i + 1e-3, "at {y}: {x} + {w}");
    }
    assert_eq!(l.bar(0.0, 1.0, 50.0), (1.0, 198.0), "below them: the whole width");
}
