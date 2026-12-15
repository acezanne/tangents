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
