//! The tiles' geometry (two equal halves, the picture to the edges, the words' padding), their
//! grounds and what of the picture the round corners leave.

use super::*;
use iced::widget::button::Status;

#[test]
fn a_grid_tile_is_two_equal_halves_and_its_words_fit_the_lower_one() {
    assert_eq!(GRID_H, 2.0 * HALF_H);
    // Five lines at most: the name, the facts, the lineage, the sessions, the counts.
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

/// The texts laid out, and where.
#[derive(Default)]
struct Texts(Vec<(String, Rectangle)>);

impl iced::advanced::widget::Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }
    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: Rectangle, s: &str) {
        self.0.push((s.to_string(), bounds));
    }
}

fn face() -> Face {
    Face {
        name: "night drive".into(),
        facts: "124 bpm · a minor · 8 bars".into(),
        when: "2 h ago".into(),
        counts: [3, 0, 1, 0],
        artifacts: 2,
        warning: None,
        damaged: false,
        current: true,
    }
}

#[test]
fn the_date_is_over_the_picture_the_words_centred_and_the_corner_left_to_the_buttons() {
    let Ok(mut l) = crate::look::Look::new(crate::app::Tangents::boot_welcome(None)) else { return };
    let (tile, mut face) = (Size::new(TILE_W, GRID_H), face());
    // Every kind of counter there is.
    face.counts = [3, 4, 5, 6];
    for family in [false, true] {
        let pic = || container(space().width(Length::Fill).height(Length::Fill));
        let line = |s: &'static str| text(s).type_size(CAPTION);
        let sessions = if family { "7" } else { "7 sessions" };
        let make = || -> Element<'_, ()> { halves(thumb(pic(), &face), grid_words(&face, 30, Some(line("first of 3 versions").into()), family, Some(line(sessions).into())), HALF_H) };
        let (mut t, mut b) = (Texts::default(), Boxes::default());
        l.operate_on(make(), tile, &mut t);
        l.operate_on(make(), tile, &mut b);
        let at = |s: &str| t.0.iter().find(|x| x.0 == s).unwrap_or_else(|| panic!("no `{s}` in {:?}", t.0)).1;
        // The date: over the picture's top, at the right; the picture begins under it.
        let when = at("2 h ago");
        assert!(when.y >= DATE_IN - 0.01 && when.y + when.height <= THUMB_TOP, "{when:?}");
        assert!((when.x + when.width - (TILE_W - WORDS_PAD)).abs() < 0.51, "{when:?}");
        let picture = Rectangle { x: EDGE, y: THUMB_TOP, width: TILE_W - 2.0 * EDGE, height: HALF_H - THUMB_TOP };
        assert!(b.0.contains(&picture), "the picture under it, to the sides and the half's foot: {:?}", b.0);
        // The text in the middle, the tempo with the key and the bars.
        let middle = |s: &str| (at(s).center_x() - TILE_W / 2.0).abs() < 0.51;
        assert!(middle("124 bpm · a minor · 8 bars"));
        // (The open project's dot is beside its name: the two are centred together.)
        assert!((at("night drive").center_x() + 5.5 - TILE_W / 2.0).abs() < 0.51, "{:?}", at("night drive"));
        assert_eq!(middle("first of 3 versions"), !family, "a family's line is a row");
        // The counters from the left, at the foot, clear of the buttons' corner; what is over
        // that row ends above it.
        assert!(at("3").x < 40.0 && at("3").y > at("first of 3 versions").y);
        let corner = Rectangle { x: TILE_W - WORDS_PAD - BUTTONS_W, y: GRID_H - WORDS_PAD - BUTTONS_H + 1.0, width: BUTTONS_W, height: BUTTONS_H };
        // Two rows of counters at most: a family's sessions stand after the tracks'.
        assert_eq!((at(sessions).y - at("3").y).abs() < 3.0, family);
        for (s, r) in &t.0 {
            assert!(!r.intersects(&corner), "`{s}` clear of the buttons: {r:?} {corner:?}");
            assert!(r.x >= 0.0 && r.x + r.width <= TILE_W && r.y + r.height <= GRID_H - WORDS_PAD + 0.51, "`{s}` inside the tile: {r:?}");
        }
    }
}

#[test]
fn a_warning_stands_under_the_facts_whole_and_clear_of_the_corner() {
    let Ok(mut l) = crate::look::Look::new(crate::app::Tangents::boot_welcome(None)) else { return };
    let face = Face { warning: Some("12 audio files missing".into()), ..face() };
    let mut t = Texts::default();
    let e: Element<'_, ()> = halves(space(), grid_words(&face, 30, Some(text("from one").into()), false, None), HALF_H);
    l.operate_on(e, Size::new(TILE_W, GRID_H), &mut t);
    let r = t.0.iter().find(|x| x.0.contains("12 audio")).expect("the warning").1;
    assert!((r.center_x() - TILE_W / 2.0).abs() < 0.51 && r.y + r.height < GRID_H - WORDS_PAD - BUTTONS_H, "{r:?}");
    assert!(!t.0.iter().any(|x| x.0 == "from one"), "in the lineage's place");
}

#[test]
fn a_projects_ground_is_faintly_in_its_root_keys_note_colour() {
    use crate::model::note_colour::{NoteLook, System};
    use crate::ui::note_colour;
    for dark in [true, false] {
        theme::install(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT });
        assert_eq!(root_colour("a minor"), Some(note_colour::of(9)));
        assert_eq!(root_colour("d dorian"), Some(note_colour::of(62)));
        assert_eq!(root_colour(""), None);
        let before = root_colour("e major");
        note_colour::install(NoteLook { system: System::Scriabin, ..NoteLook::default() });
        assert_ne!(root_colour("e major"), before, "the note colours chosen");
        note_colour::install(NoteLook::default());
        let (top, _) = grounds(0.0);
        assert_eq!(tinted(top, None), top);
        for pc in 0..12 {
            let c = tinted(top, Some(note_colour::of(pc)));
            assert_eq!(c.a, top.a);
            assert_ne!(c, top);
            assert!(theme::contrast(theme::over(c, theme::background()), theme::over(top, theme::background())) < 1.5, "a tint, not a fill");
            // The date is on it, with no ground of its own.
            let k = theme::contrast(theme::over(theme::text_dim(), theme::over(c, theme::background())), theme::over(c, theme::background()));
            assert!(k >= 4.5, "the date on {pc}'s ground (dark {dark}): {k:.2}");
        }
    }
    theme::install(theme::Palette::DARK);
}

#[test]
fn the_grounds_are_the_secondary_and_the_panels_at_one_alpha_and_text_reads_on_them() {
    for dark in [true, false] {
        theme::install(if dark { theme::Palette::DARK } else { theme::Palette::LIGHT });
        let (top, bottom) = grounds(0.0);
        let near = |a: Color, b: Color| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() + (a.a - b.a).abs() < 1e-3;
        assert!(near(top, Color { a: theme::TILE_ALPHA, ..theme::secondary_ground() }));
        assert!(near(bottom, Color { a: theme::TILE_ALPHA, ..theme::panel_ground() }));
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
    let l = Look { size: Size::new(200.0, 100.0), strength: 1.0, by_note: false, zoom: VZoom::default(), across: crate::model::strips::Across::default(), corner: 9.0, ink: None };
    for y in [0.0, 2.0, 4.0, 8.0] {
        let i = corner_inset(9.0, y);
        let (x, w) = l.bar(0.0, 1.0, y);
        assert!(x >= i && x + w <= 200.0 - i + 1e-3, "at {y}: {x} + {w}");
    }
    assert_eq!(l.bar(0.0, 1.0, 50.0), (1.0, 198.0), "below them: the whole width");
}
