//! The typography trial in the drawn window: its default (and what a reset
//! reset), the size reaching widget and canvas text, every setting drawing every screen without
//! a panic, the settings dialog still closing and resetting at the largest size.

use crate::app::Tangents;
use crate::look::Look;
use crate::model::theme::ThemePrefs;
use crate::model::typography::{Face, Typography, Weight};
use crate::shot::Scene;
use crate::ui::fonts::{self, Installed};
use crate::ui::theme::{self, Type};

/// The app drawn offscreen at 1440×900 (scale 1: quicker) on `scene`; none without a GPU.
fn window(scene: Scene) -> Option<Look> {
    let mut app = Tangents::boot(None);
    crate::app::stage_scene(&mut app, scene);
    let mut look = Look::new(app).ok()?;
    look.step("scale=1").ok()?;
    look.settle(&[]);
    Some(look)
}

fn step(look: &mut Look, s: &str) {
    look.step(s).unwrap_or_else(|e| panic!("step {s}: {e}"));
}

/// How many pixels in the rectangle `(x0, y0, x1, y1)` stand out from the background.
fn ink(p: &(u32, u32, Vec<u8>), (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let (w, _, rgba) = p;
    let bg = theme::background();
    let bg = [bg.r, bg.g, bg.b].map(|v| (v * 255.0) as i32);
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            let d: i32 = (0..3).map(|c| (i32::from(rgba[i + c]) - bg[c]).abs()).sum();
            if d > 90 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn old_prefs_load_with_todays_typography_and_new_ones_round_trip() {
    let old: ThemePrefs = serde_json::from_str(r#"{"mode":"dark","backdrop":"plain"}"#).unwrap();
    assert!(old.typography.is_default());
    assert!(!serde_json::to_string(&old).unwrap().contains("typography"), "the default is not written");
    let p = ThemePrefs {
        typography: Typography { face: Face::Clash, size: 85, weight: Weight::Semibold, spacing: -3, kerning: true },
        ..ThemePrefs::default()
    };
    let back: ThemePrefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back, p);
}

#[test]
fn without_the_fonts_every_face_draws_in_the_system_font() {
    for face in Face::ALL {
        let t = Typography { face, ..Typography::default() }.stepped(true);
        let ty = Type::of(t, Installed::default());
        assert_eq!(ty.face, Face::System, "{face:?}");
        assert_eq!(ty.scale, t.scale());
    }
    // The default: satoshi, without its files the system's at the same size.
    let d = Typography::default();
    assert_eq!(Type::of(d, Installed::default()), Type::PLAIN);
    assert_eq!(Type::of(d, Installed::of(|_| true)), Type { face: Face::Satoshi, ..Type::PLAIN });
}

#[test]
fn the_size_goes_through_one_function_the_pages_factor_too() {
    let base = crate::model::typography::BASE;
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
    near(theme::sz(10.0), 10.0 * base);
    theme::install_type(Typography { size: 120, ..Typography::default() });
    near(theme::sz(10.0), 12.0 * base);
    near(theme::page_text(1.5, || theme::sz(10.0)), 18.0 * base);
    near(theme::sz(10.0), 12.0 * base);
    let g = theme::generation();
    assert!(theme::install_type(Typography::default()), "a change moves the generation on");
    assert_eq!(theme::generation(), g + 1);
    assert!(!theme::install_type(Typography::default()), "the same: nothing redrawn");
    near(theme::sz(10.0), 10.0 * base);
}

#[test]
fn by_default_and_after_a_reset_the_window_is_exactly_todays() {
    let Some(mut look) = window(Scene::Populated) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    let today = look.pixels();
    step(&mut look, "msg=type:font=quicksand,size=120,weight=medium,kerning=on");
    let other = look.pixels();
    assert_ne!(other.2, today.2, "the trial's settings change the picture");
    step(&mut look, "msg=type:reset");
    assert!(look.app.look.prefs.typography.is_default());
    let back = look.pixels();
    assert!(back.2 == today.2, "reset: every pixel as before");
}

#[test]
fn the_size_reaches_widget_text_and_canvas_text() {
    let Some(mut look) = window(Scene::Populated) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    // The project's name in the toolbar (a text widget) and the piano roll's pitch labels
    // (drawn on its canvas), at 75 % and at 135 %.
    let name = (80, 30, 160, 62);
    // (Right of the room kept for the canvas' panel.)
    let ox = look.app.canvas_origin().0 as u32;
    let g = crate::model::viewport::GUTTER as u32;
    // (Down to the automation strip's header.)
    let foot = (look.app.canvas_origin().1 + look.app.view.roll_size.height) as u32;
    let pitches = (ox + g - 26, 130, ox + g - 2, foot.min(580));
    step(&mut look, "msg=type:size=75");
    let small = look.pixels();
    step(&mut look, "msg=type:size=135");
    let large = look.pixels();
    let (a, b) = (ink(&small, name), ink(&large, name));
    assert!(b as f32 > a as f32 * 1.5, "widget text grows: {a} → {b}");
    let (a, b) = (ink(&small, pitches), ink(&large, pitches));
    assert!(b as f32 > a as f32 * 1.5, "canvas text grows: {a} → {b}");
}

/// Each extreme on each screen: the main screen, the welcome page, the settings (look & feel),
/// the project panel and a context menu. Drawn, not judged: the layouts may break, nothing may
/// panic.
#[test]
fn extreme_settings_draw_every_screen() {
    let settings = [
        "type:size=75",
        "type:font=quicksand,size=135,weight=semibold,kerning=on",
        "type:font=clash-quicksand,size=135,weight=light,spacing=15",
        "type:font=clash,size=75,weight=medium,spacing=-5",
        "type:font=satoshi,size=100",
        "type:font=karma,size=135",
        "type:font=roundo,size=100,weight=semibold",
        "type:font=sora,size=135,weight=light,kerning=on",
        "type:font=synonym,size=75",
    ];
    for scene in [Scene::Populated, Scene::Menu] {
        let Some(mut look) = window(scene) else {
            eprintln!("no graphics adapter: skipped");
            return;
        };
        for s in settings {
            step(&mut look, &format!("msg={s}"));
            let _ = look.pixels();
            if scene == Scene::Populated {
                for screen in ["msg=projects", "msg=projects", "msg=settings", "msg=settings-tab:look"] {
                    step(&mut look, screen);
                    let _ = look.pixels();
                }
                step(&mut look, "key=escape");
                step(&mut look, "msg=welcome");
                let _ = look.pixels();
                step(&mut look, "msg=welcome-back");
            }
        }
    }
}

#[test]
fn at_the_largest_size_the_settings_still_close_and_reset() {
    let Some(mut look) = window(Scene::Populated) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    step(&mut look, "msg=type:size=135");
    step(&mut look, "msg=settings");
    step(&mut look, "msg=settings-tab:look");
    assert_eq!(look.app.view.popup, Some(crate::state::Popup::Settings));
    let _ = look.pixels();
    // The reset, as its button sends it.
    let _ = look.app.update(crate::app::Message::Look(crate::app::look_feel::LookMsg::Type(super::TypeMsg::Reset)));
    look.settle(&[]);
    assert!(look.app.look.prefs.typography.is_default());
    assert_eq!(theme::typography(), Type::of(Typography::default(), fonts::installed()));
    step(&mut look, "key=escape");
    assert_eq!(look.app.view.popup, None, "esc closes the settings");
}

#[test]
fn the_specimen_and_the_font_choices_follow_what_is_installed() {
    let installed = fonts::installed();
    let Some(mut look) = window(Scene::Populated) else {
        eprintln!("no graphics adapter: skipped");
        return;
    };
    step(&mut look, "msg=type:font=clash");
    let want = if installed.has(Face::Clash) { Face::Clash } else { Face::System };
    assert_eq!(theme::typography().face, want, "a face not installed draws as the system's");
    assert_eq!(look.app.look.prefs.typography.face, Face::Clash, "the choice is kept");
}
