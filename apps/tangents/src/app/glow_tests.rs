//! The welcome screen's glow (see `ui::glow`) in the drawn window: none at the pad's centre (the
//! screens exactly as they are without it), on the main screen only behind the toolbar.

use crate::app::Tangents;
use crate::look::Look;
use crate::model::theme::GlowPos;

/// The app drawn offscreen (scale 1: quicker), the populated scene, on the welcome screen or not.
fn window(welcome: bool) -> Option<Look> {
    let mut app = Tangents::boot(None);
    crate::app::stage_scene(&mut app, crate::shot::Scene::Populated);
    let mut look = Look::new(app).ok()?;
    look.step("scale=1").ok()?;
    look.settle(&[]);
    if welcome {
        look.step("msg=welcome").ok()?;
        look.step("msg=glow:0").ok()?;
    }
    Some(look)
}

fn set(look: &mut Look, at: GlowPos) -> (u32, u32, Vec<u8>) {
    look.app.look.prefs.glow = at;
    look.settle(&[]);
    look.pixels()
}

/// The rows (pixels) where two pictures differ.
fn rows_differing(a: &[u8], b: &[u8], w: u32) -> Vec<u32> {
    let row = (w * 4) as usize;
    a.chunks(row).zip(b.chunks(row)).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| i as u32).collect()
}

#[test]
fn the_welcome_screen_glows_off_centre_and_at_the_centre_is_exactly_as_without() {
    let Some(mut look) = window(true) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    let home = set(&mut look, GlowPos::default());
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (0.5, 0.3)] {
        let lit = set(&mut look, GlowPos::of(x, y));
        assert_ne!(lit.2, home.2, "({x}, {y}): a glow");
    }
    let back = set(&mut look, GlowPos::default());
    assert!(back.2 == home.2, "back at the centre: every pixel as before");
}

#[test]
fn on_the_main_screen_the_glow_lies_behind_the_toolbar_only_and_the_centre_is_none() {
    let Some(mut look) = window(false) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    let (w, _, home) = set(&mut look, GlowPos::default());
    for (x, y) in [(1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (_, _, lit) = set(&mut look, GlowPos::of(x, y));
        let rows = rows_differing(&home, &lit, w);
        assert!(!rows.is_empty(), "({x}, {y}): a glow");
        let below = rows.iter().copied().filter(|r| *r as f32 >= crate::ui::glow::MAIN_BAND).max();
        assert_eq!(below, None, "({x}, {y}): the panels and the editors keep their grounds (only the band above the panels changes)");
    }
    let (_, _, back) = set(&mut look, GlowPos::default());
    assert!(back == home, "back at the centre: every pixel as before");
}

/// A point inside a tile below the wordmark (`mark`, its canvas): the pointer there and a little
/// way round it shows the hand a tile shows.
fn tile_point(look: &mut Look, mark: iced::Rectangle, w: f32, h: f32) -> Option<iced::Point> {
    use iced::Point;
    let on = |look: &mut Look, p: Point| {
        look.step(&format!("move={},{}", p.x, p.y)).ok()?;
        Some(look.interaction() == Some(iced::mouse::Interaction::Pointer))
    };
    let mut y = mark.y + mark.height + 40.0;
    while y < h - 80.0 {
        let mut x = w * 0.2;
        while x < w * 0.8 {
            let p = Point::new(x, y);
            if on(look, p)? && [(-12.0, 0.0), (12.0, 0.0), (0.0, -12.0), (0.0, 12.0)].into_iter().all(|(dx, dy)| on(look, Point::new(x + dx, y + dy)) == Some(true)) {
                return Some(p);
            }
            x += 16.0;
        }
        y += 16.0;
    }
    None
}

#[test]
fn a_wordmark_handle_among_the_tiles_lies_behind_them_and_a_click_there_is_the_tiles() {
    use crate::ui::wordmark::{handle_at, handle_in_window};
    let Some(mut look) = window(true) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    let (w, h, _) = look.pixels();
    let mark = look.app.gallery.mark.drawn.get();
    assert!(mark.width > 0.0, "the wordmark was drawn");
    let p = tile_point(&mut look, mark, w as f32, h as f32).expect("a tile under the wordmark");
    // The pointer away (no tile lit), the picture as it is.
    let away = format!("move=6,{}", h as f32 / 2.0);
    look.step(&away).unwrap();
    let (_, _, before) = look.pixels();
    // A handle dragged onto the tile: the drag goes on over it (behind it) to its end.
    let from = handle_in_window(&look.app.gallery.mark.bend, 1, mark);
    look.step(&format!("drag={},{},{},{},{},{}", from.x, from.y, from.x, (from.y + p.y) / 2.0, p.x, p.y)).unwrap();
    let at = handle_in_window(&look.app.gallery.mark.bend, 1, look.app.gallery.mark.drawn.get());
    assert!(at.distance(p) < 2.0, "the handle followed the pointer onto the tile: {at:?} for {p:?}");
    look.step(&away).unwrap();
    let (_, _, after) = look.pixels();
    assert_ne!(before, after, "the wordmark moved");
    // Inside the tile, every pixel as without the wordmark there.
    let row = (w * 4) as usize;
    for y in (p.y as usize - 8)..=(p.y as usize + 8) {
        let (a, b) = ((y * row) + (p.x as usize - 8) * 4, (y * row) + (p.x as usize + 8) * 4);
        assert_eq!(before[a..b], after[a..b], "row {y}: the tile over the wordmark");
    }
    // A click there is the tile's: the project opens, the wordmark is as it was.
    let bend = look.app.gallery.mark.bend;
    look.step(&format!("click={},{}", p.x, p.y)).unwrap();
    assert!(look.app.gallery.welcome.is_none(), "the tile opened its project");
    assert_eq!(look.app.gallery.mark.bend, bend);
    assert!((handle_at(&bend, 1).1 - handle_at(&Default::default(), 1).1).abs() > 1.0);
}
