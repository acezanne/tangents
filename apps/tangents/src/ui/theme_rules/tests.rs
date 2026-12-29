use super::*;
use crate::model::theme::Mode;
use crate::ui::theme::{AUDIO, DRUMS, INSTRUMENTS, contrast, install, track_ink};

fn defaults() -> [Palette; 2] {
    [Palette::DARK, Palette::LIGHT]
}

#[test]
fn the_defaults_keep_every_rule() {
    for p in defaults() {
        for r in Role::ALL {
            assert!(allows(&p, r), "{:?} {r:?}", p.mode);
        }
        assert_eq!(repaired(p), p, "nothing to repair in {:?}", p.mode);
    }
}

/// The light defaults are the ones the owner chose, each the first of its swatches.
#[test]
fn the_light_defaults_are_as_chosen_and_first_among_their_swatches() {
    let hex = |r: Role| crate::ui::palette::hex(r.get(&Palette::LIGHT));
    assert_eq!([Role::Background, Role::Panel, Role::Secondary, Role::Accent].map(hex), ["#ddd7cc", "#dad3c3", "#c7bead", "#02779f"]);
    for p in defaults() {
        for r in Role::ALL {
            assert_eq!(swatches(p.mode, r)[0], r.get(&p), "{:?} {r:?}", p.mode);
        }
    }
}

#[test]
fn every_colour_the_picker_can_give_keeps_the_rules() {
    for p in defaults() {
        for role in Role::ALL {
            let mut given = 0;
            for h in (0..360).step_by(30) {
                for i in 0..=8 {
                    for j in 0..=8 {
                        let (x, y) = (i as f32 / 8.0, j as f32 / 8.0);
                        let Some(c) = pick(&p, role, h as f32, x, y) else { continue };
                        given += 1;
                        let q = role.with(&p, c);
                        assert!(allows(&q, role), "{:?} {role:?} h{h} ({x},{y}): {c:?}", p.mode);
                        assert_eq!(quantize(c), c, "kept as bytes");
                        assert!(valid(&repaired(q)), "{:?} {role:?} h{h}: the rest follows", p.mode);
                    }
                }
                if let Some(c) = pick_hue(&p, role, h as f32) {
                    assert!(allows(&role.with(&p, c), role));
                }
            }
            assert!(given > 300, "{:?} {role:?}: the picker gives colours ({given})", p.mode);
        }
    }
}

#[test]
fn the_field_shows_forbidden_colours_as_blocked_and_every_open_cell_is_allowed() {
    for p in defaults() {
        for role in Role::ALL {
            for h in [20.0, 140.0, 260.0] {
                let cells = field(&p, role, h, 24, 40);
                let open: Vec<Color> = cells.iter().filter_map(|c| if let Cell::Open(c) = c { Some(*c) } else { None }).collect();
                assert!(!open.is_empty(), "{:?} {role:?} {h}: something to pick", p.mode);
                assert!(cells.iter().any(|c| matches!(c, Cell::Blocked(_))), "{:?} {role:?} {h}: a forbidden part shows", p.mode);
                assert!(open.iter().all(|c| allows(&role.with(&p, *c), role)));
            }
        }
    }
}

#[test]
fn dragging_into_the_forbidden_part_slides_along_its_edge() {
    let p = Palette::LIGHT;
    // Black is no background in light mode: the nearest allowed, at the bottom of what is.
    let c = pick(&p, Role::Background, 80.0, 0.0, 0.0).unwrap();
    let o = Oklch::of(c);
    assert!(o.l > 0.6 && allows(&Role::Background.with(&p, c), Role::Background), "{o:?}");
    // A little lighter is still allowed, a step darker is not: on the edge.
    let below = y_of(p.mode, Role::Background, o.l - 0.05);
    assert!(pick(&p, Role::Background, 80.0, 0.0, below).map(Oklch::of).is_some_and(|n| (n.l - o.l).abs() < 0.01));
    // In dark mode white is no background either.
    let c = pick(&Palette::DARK, Role::Background, 270.0, 0.3, 1.0).unwrap();
    assert!(Oklch::of(c).l < 0.45, "{c:?}");
}

#[test]
fn a_background_change_moves_an_accent_that_no_longer_reads() {
    // A pale accent on the darkest light background still allowed.
    let p = Role::Accent.with(&Palette::LIGHT, Color::from_rgb8(0xb0, 0xa0, 0xe0));
    assert!(!allows(&p, Role::Accent));
    let r = repaired(p);
    assert!(valid(&r));
    assert!((Oklch::of(r.accent).h - Oklch::of(p.accent).h).abs() < 3.0, "the hue kept");
}

/// The lightest and the darkest allowed backgrounds at a few hues.
fn extremes(p: &Palette) -> Vec<Color> {
    let mut out = vec![p.background];
    for h in [30.0, 90.0, 200.0, 300.0] {
        for y in [0.0, 1.0] {
            out.extend(pick(p, Role::Background, h, 1.0, y));
        }
    }
    out
}

#[test]
fn track_inks_read_on_the_default_and_on_extreme_backgrounds() {
    let all: Vec<Color> = INSTRUMENTS.iter().chain(&DRUMS).chain(&AUDIO).copied().collect();
    for p in defaults() {
        for bg in extremes(&p) {
            let q = repaired(Role::Background.with(&p, bg));
            install(q);
            for c in &all {
                let ink = track_ink(*c);
                let r = contrast(ink, bg);
                let want = if p.mode == Mode::Light { crate::ui::theme::LIGHT_TRACK_CONTRAST } else { contrast(*c, Palette::DARK.background).min(3.0) };
                assert!(r >= want - 0.02, "{:?} on {bg:?}: {c:?} → {ink:?} at {r}", p.mode);
            }
        }
    }
    install(Palette::DARK);
    for c in &all {
        assert_eq!(track_ink(*c), *c, "the dark default keeps every track colour");
    }
}

#[test]
fn over_a_gradient_text_accent_and_track_colours_read_at_both_its_ends() {
    let all: Vec<Color> = INSTRUMENTS.iter().chain(&DRUMS).chain(&AUDIO).copied().collect();
    for p in defaults() {
        for c in swatches(p.mode, Role::Background2) {
            assert!(allows(&Role::Background2.with(&p, c), Role::Background2), "{:?}: {c:?} may be picked", p.mode);
        }
        for y in [0.0, 1.0] {
            for h in [30.0, 140.0, 260.0] {
                let far = pick(&p, Role::Background2, h, 1.0, y).unwrap();
                let q = repaired(Palette { gradient: crate::ui::room3d::Gradient::Circular, background2: Some(far), ..p });
                install(q);
                for ground in [q.background, far] {
                    assert!(text_reads(ground), "{:?} {far:?}", p.mode);
                    assert!(contrast(theme::accent(), ground) >= ACCENT - 0.02, "{:?} {far:?}: accent", p.mode);
                    for c in &all {
                        let want = if p.mode == Mode::Light { crate::ui::theme::LIGHT_TRACK_CONTRAST } else { contrast(*c, Palette::DARK.background).min(3.0) };
                        assert!(contrast(track_ink(*c), ground) >= want - 0.02, "{:?} {far:?}: {c:?}", p.mode);
                    }
                }
            }
        }
    }
}
