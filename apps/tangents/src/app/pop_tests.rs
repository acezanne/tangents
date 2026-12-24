//! tg-pop in the app: chosen on the instrument switch with its four rows, every parameter a
//! lane's, the matrix's and a bound control's, saved with the project; the materials and the
//! stored bend as undo steps; its contraption floating over the arrangement, drawn in both
//! themes, plucked and knocked by the pointer (heard through a driven player), and the window at
//! rest once it is still.

use crate::app::hotspots::RowKind;
use crate::app::inst_switch::{InstMsg, Pos};
use crate::app::pop::{Part, PopMsg, float_bounds};
use crate::app::{Message, Tangents, devices};
use crate::look::Look;
use crate::model::mix::Channel;
use crate::ui::pop3d::{self, Hand};
use crate::ui::theme::{self, Palette};
use iced::{Point, Size};
use soundcraft_dsp::plugins::pop::{MATERIALS, POP_ID, POP_INFO};
use soundcraft_playback::Driver;
use std::time::{Duration, Instant};

const CH: Channel = Channel::Inst(0);
const SIZE: Size = Size::new(1280.0, 800.0);

fn pick(a: &mut Tangents) {
    let _ = a.update(Message::Mix(crate::app::mixer::MixMsg::Tab(CH)));
    let t = a.studio.synth;
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Pop)));
}

fn app() -> Tangents {
    let mut a = crate::app::roll::tests_support::app();
    pick(&mut a);
    a
}

/// The app offscreen with the contraption out (none without a GPU: the test is skipped), and
/// the player's driver.
fn look() -> Option<(Look, Driver)> {
    let (app, driver) = devices::driven(|| Tangents::boot(None));
    let mut l = Look::new(app).ok()?;
    l.step("scale=1").ok()?;
    l.step("size=1280x800").ok()?;
    l.step("msg=pop-open").ok()?;
    l.settle(&[]);
    Some((l, driver))
}

/// The loudest sample of the next `secs` seconds the device plays.
fn peak(l: &Look, d: &mut Driver, secs: f32) -> f32 {
    let rate = l.app.studio.engine.session().sample_rate.hz() as f32;
    let mut peak = 0.0f32;
    for _ in 0..(secs * rate / 512.0).ceil() as usize {
        peak = d.render(512).iter().fold(peak, |m, x| m.max(x.abs()));
    }
    peak
}

/// Where a point of the floating contraption is in the window (the view at home).
fn at(l: &Look, p: impl FnOnce(&pop3d::scene::Look) -> [f32; 3]) -> Point {
    let (shape, _, _) = l.app.pop_shape(l.app.studio.synth);
    pop3d::seen_from_home(&shape, float_bounds(SIZE), p(&shape))
}

/// Half way up the stick, and a place on the plate well away from it.
fn stick(l: &Look) -> Point {
    at(l, |s| [s.foot()[0], 0.5 * s.length, s.foot()[2]])
}

fn plate(l: &Look) -> Point {
    at(l, |s| s.on_plate([0.85, 0.75]))
}

#[test]
fn chosen_on_the_switch_it_is_listed_and_has_its_rows() {
    let a = app();
    let t = a.studio.synth;
    assert_eq!(a.studio.instrument(t).as_deref(), Some(POP_ID));
    assert!(a.builtin.iter().any(|p| p.id == POP_ID), "listed with the built-in instruments");
    assert_eq!(a.instrument_name(Some(POP_ID)), "tg-pop");
    assert_eq!(a.inst_pos(t), Pos::Pop);
    assert!(!crate::app::inst_switch::is_plug_in(POP_ID), "a position of its own");
    assert_eq!(a.sound_rows(CH), vec![RowKind::PopStick, RowKind::PopPlate, RowKind::PopPickup, RowKind::PopPlay]);
    assert!(crate::app::slides::takes_slides(Some(POP_ID)), "the canvas' slides bend it itself");
}

#[test]
fn every_parameter_is_a_lane_a_matrix_target_and_a_bound_control() {
    let a = app();
    let lane = crate::app::lane::LaneParams::for_instrument(Some(POP_ID));
    let ids: Vec<&str> = lane.all().iter().map(|p| p.id).collect();
    assert_eq!(ids, POP_INFO.params.iter().map(|p| p.id).collect::<Vec<_>>(), "every parameter on a lane");
    let panel = include_str!("panel/pop.rs");
    for p in POP_INFO.params {
        assert!(crate::app::matrix::find_param(POP_ID, p.id).is_some(), "{} a matrix target", p.id);
        assert!(a.inst_axes(CH, &[p.id]).iter().all(|ax| !ax.is_empty()), "{}: its axes (the move menu, pick mode, auto-automate)", p.id);
        // Its control in the panel: one of the rows' sliders or switches names it.
        assert!(panel.contains(&format!("\"{}\"", p.id)), "{} has a control in the panel", p.id);
    }
}

#[test]
fn the_panel_builds_in_both_themes_whatever_the_settings() {
    let mut a = app();
    let t = a.studio.synth;
    for round in 0..3 {
        // Every parameter at its default, its least and its most.
        if round > 0 {
            let r = a
                .studio
                .action("t", |s, k| POP_INFO.params.iter().try_for_each(|p| s.set_param_of(k, t, p.id, if round == 1 { p.min } else { p.max })));
            assert!(r.is_ok());
        }
        for p in [Palette::DARK, Palette::LIGHT] {
            theme::install(p);
            let _ = a.view();
        }
    }
    theme::install(Palette::DARK);
    // What the sliders say is lowercase.
    for p in POP_INFO.params {
        for v in [p.min, p.default, p.max] {
            let said = crate::app::panel::pop::said(p.id, v);
            assert!(!said.is_empty() && said == said.to_lowercase(), "{}: {said}", p.id);
        }
    }
}

#[test]
fn it_is_saved_with_the_project_every_parameter() {
    let mut a = app();
    let t = a.studio.synth;
    // Every parameter off its default (choices on another option).
    let set: Vec<(&str, f32)> = POP_INFO
        .params
        .iter()
        .map(|p| (p.id, if p.choices.is_empty() { p.from_normalized(0.5 * (p.to_normalized(p.default) + 0.9)) } else { p.max }))
        .collect();
    a.studio.action("pop", |s, k| set.iter().try_for_each(|(id, v)| s.set_param_of(k, t, id, *v))).unwrap();
    for ((id, v), p) in set.iter().zip(POP_INFO.params) {
        assert_ne!(*v, p.default, "{id} moved");
    }
    let dir = crate::tempdir::TempDir::new("tangents-pop-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    let o = crate::studio::Studio::open(&path).unwrap();
    assert_eq!(o.instrument(o.synth).as_deref(), Some(POP_ID));
    for (id, v) in set {
        assert_eq!(o.param_of(o.synth, id), Some(v), "{id}");
    }
}

#[test]
fn switched_away_and_back_it_is_as_it_was() {
    let mut a = app();
    let t = a.studio.synth;
    a.pop_msg(PopMsg::Material(t.0, Part::Stick, 4));
    a.pop_msg(PopMsg::Hand(Hand::Grab));
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Synth)));
    assert_eq!(a.inst_pos(t), Pos::Synth);
    assert!(a.settings_of(t).dormant.contains_key(POP_ID), "kept");
    let _ = a.update(Message::Inst(InstMsg::Pick(t.0, Pos::Pop)));
    assert_eq!(a.studio.param_of(t, "stick_stiffness"), Some(MATERIALS[4].stiffness));
}

#[test]
fn a_material_is_three_parameters_and_one_undo_step() {
    let mut a = app();
    let t = a.studio.synth;
    let undo = a.studio.engine.undo_history().len();
    for (part, ids) in [(Part::Stick, Part::Stick.ids()), (Part::Plate, Part::Plate.ids())] {
        for (i, m) in MATERIALS.iter().enumerate() {
            let _ = a.update(Message::Pop(PopMsg::Material(t.0, part, i)));
            let now = ids.map(|id| a.studio.param_of(t, id).unwrap());
            assert_eq!(now, [m.stiffness, m.density, m.damping], "{}", m.name);
            assert_eq!(crate::app::panel::pop::material_of(now[0], now[1], now[2]), Some(i), "{} is shown chosen", m.name);
            assert!(m.name == m.name.to_lowercase());
        }
    }
    assert_eq!(a.studio.engine.undo_history().len(), undo + 2 * MATERIALS.len(), "a step each");
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.param_of(t, "plate_stiffness"), Some(MATERIALS[MATERIALS.len() - 2].stiffness), "undone whole");
    assert_eq!(a.studio.param_of(t, "plate_density"), Some(MATERIALS[MATERIALS.len() - 2].density));
}

#[test]
fn a_bend_is_stored_in_one_step_and_cleared() {
    let mut a = app();
    let t = a.studio.synth;
    a.pop.open = Some(t.0);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.update(Message::Pop(PopMsg::Hand(Hand::Store { pull: [0.4, -0.7], height: 0.6 })));
    let bend = |a: &Tangents| [a.studio.param_of(t, "bend_x").unwrap(), a.studio.param_of(t, "bend_z").unwrap()];
    assert_eq!(bend(&a), [0.4, -0.7]);
    assert_eq!(a.studio.param_of(t, "grab"), Some(0.6), "and the height it was held at");
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    let _ = a.view();
    let _ = a.update(Message::Pop(PopMsg::ClearBend(t.0)));
    assert_eq!(bend(&a), [0.0, 0.0], "cleared");
    let _ = a.update(Message::Undo);
    assert_eq!(bend(&a), [0.4, -0.7], "the clear undone");
    // With the contraption put away the hand does nothing.
    let _ = a.update(Message::Pop(PopMsg::Close));
    let _ = a.update(Message::Pop(PopMsg::Hand(Hand::Store { pull: [1.0, 0.0], height: 1.0 })));
    assert_eq!(bend(&a), [0.4, -0.7]);
}

#[test]
fn it_pops_out_and_escape_puts_it_away() {
    let Some((mut l, _d)) = look() else { return };
    let t = l.app.studio.synth;
    assert_eq!(l.app.pop.open, Some(t.0));
    l.step("key=escape").unwrap();
    assert_eq!(l.app.pop.open, None, "escape closed it");
    let _ = l.app.update(Message::Pop(PopMsg::PopOut(t.0)));
    assert_eq!(l.app.pop.open, Some(t.0), "the header's button floats it");
    let _ = l.app.update(Message::Pop(PopMsg::PopOut(t.0)));
    assert_eq!(l.app.pop.open, None, "and puts it away");
    // Its track on another instrument: nothing floats, whatever was open.
    let _ = l.app.update(Message::Pop(PopMsg::PopOut(t.0)));
    let _ = l.app.update(Message::Inst(InstMsg::Pick(t.0, Pos::Synth)));
    assert!(l.app.pop_track().is_none());
}

/// The middle of the window, drawn with the contraption out and without, in both themes: it is
/// there, the window's edge is untouched, and the graphics made no error.
#[test]
fn the_contraption_is_drawn_in_the_middle_over_the_app_in_both_themes() {
    let Some((mut l, _d)) = look() else { return };
    let errors = crate::ui::gpu_guard::count();
    for mode in ["dark", "light"] {
        l.step(&format!("msg=theme:{mode}")).unwrap();
        l.settle(&[]);
        let (w, h, out) = l.pixels();
        l.step("key=escape").unwrap();
        l.settle(&[]);
        let (_, _, away) = l.pixels();
        let differs = |x0: u32, x1: u32, y0: u32, y1: u32| {
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let i = ((y * w + x) * 4) as usize;
                    out[i..i + 3] != away[i..i + 3]
                })
                .count()
        };
        let middle = differs(w / 2 - 60, w / 2 + 60, h / 2 - 40, h / 2 + 60);
        assert!(middle > 120 * 100 / 3, "{mode}: the contraption covers the middle: {middle} pixels changed");
        assert_eq!(differs(0, 40, 0, h), 0, "{mode}: the edge is untouched");
        l.step("msg=pop-wood").unwrap();
        l.settle(&[]);
        let _ = l.pixels();
        l.step("msg=pop-open").unwrap();
    }
    l.step("msg=theme:dark").unwrap();
    assert_eq!(crate::ui::gpu_guard::count(), errors, "no graphics errors");
}

/// The stick pulled and let go is a pluck, heard; the editors under it see nothing of it.
#[test]
fn a_pull_on_the_stick_plucks_and_is_heard() {
    let Some((mut l, mut d)) = look() else { return };
    let (sel, shapes, undo) = (l.app.view.selection.clone(), l.app.canvas.shapes.len(), l.app.studio.engine.undo_history().len());
    assert!(peak(&l, &mut d, 0.3) < 1e-6, "silent at first");
    let p = stick(&l);
    l.step(&format!("hold={},{},{},{}", p.x, p.y, p.x + 90.0, p.y + 10.0)).unwrap();
    assert_eq!(l.app.pop.sent, 0, "held: nothing yet");
    l.step("release=").unwrap();
    assert_eq!(l.app.pop.sent, 1, "let go: one pluck");
    let loud = peak(&l, &mut d, 0.3);
    assert!(loud > 0.01, "the pluck sounds: {loud}");
    let later = (0..40).map(|_| peak(&l, &mut d, 0.25)).last().unwrap_or(1.0);
    assert!(later < loud * 0.2, "and dies away: {later} after {loud}");
    assert_eq!(l.app.view.selection, sel, "the arrangement under it saw nothing");
    assert_eq!((l.app.canvas.shapes.len(), l.app.studio.engine.undo_history().len()), (shapes, undo), "nothing was drawn or edited under it");
    // A press on the stick let go where it stands is no pluck.
    l.step(&format!("click={},{}", p.x, p.y)).unwrap();
    assert_eq!(l.app.pop.sent, 1);
}

#[test]
fn a_press_on_the_plate_knocks_and_is_heard() {
    let Some((mut l, mut d)) = look() else { return };
    let p = plate(&l);
    l.step(&format!("click={},{}", p.x, p.y)).unwrap();
    assert_eq!(l.app.pop.sent, 1, "one knock");
    let loud = peak(&l, &mut d, 0.3);
    assert!(loud > 0.003, "the knock sounds: {loud}");
    // Beside the contraption (still in its view) a press is the camera's: no knock.
    let b = float_bounds(SIZE);
    l.step(&format!("click={},{}", b.x + 12.0, b.y + 12.0)).unwrap();
    assert_eq!(l.app.pop.sent, 1);
    assert!(l.app.pop.open.is_some());
}

/// A right click (or `b`) with the stick pulled stores that bend; let go, it plucks as ever.
#[test]
fn a_right_click_while_pulling_stores_the_bend() {
    let Some((mut l, _d)) = look() else { return };
    let t = l.app.studio.synth;
    let bend = |l: &Look| [l.app.studio.param_of(t, "bend_x").unwrap(), l.app.studio.param_of(t, "bend_z").unwrap()];
    let p = stick(&l);
    l.step(&format!("hold={},{},{},{}", p.x, p.y, p.x + 70.0, p.y)).unwrap();
    assert_eq!(bend(&l), [0.0, 0.0]);
    l.step("rpress=").unwrap();
    l.step("rrelease=").unwrap();
    let stored = bend(&l);
    assert!(stored[0].hypot(stored[1]) > 0.1, "stored: {stored:?}");
    l.step("release=").unwrap();
    assert_eq!(l.app.pop.sent, 1, "and plucked on letting go");
    // The key does the same, from another pull.
    l.step(&format!("hold={},{},{},{}", p.x, p.y, p.x - 60.0, p.y)).unwrap();
    l.step("key=b").unwrap();
    let other = bend(&l);
    assert!(other != stored && other[0].hypot(other[1]) > 0.1, "stored anew: {other:?}");
    l.step("release=").unwrap();
    // With nothing held neither stores.
    let _ = l.app.update(Message::Pop(PopMsg::ClearBend(t.0)));
    l.step("key=b").unwrap();
    assert_eq!(bend(&l), [0.0, 0.0]);
}

/// The window asks for frames while the stick swings back and the plate settles, and for none
/// once they are still (time stepped by hand).
#[test]
fn it_moves_when_excited_and_rests_when_still() {
    let Some((mut l, _d)) = look() else { return };
    let t0 = Instant::now();
    let (wanted, sent) = l.after_redraw(t0);
    assert!(wanted.is_none() && sent == 0, "at rest it asks for nothing: {wanted:?}");
    let p = stick(&l);
    l.step(&format!("drag={},{},{},{}", p.x, p.y, p.x + 90.0, p.y)).unwrap();
    let (wanted, _) = l.after_redraw(t0 + Duration::from_millis(16));
    assert!(wanted.is_some(), "the stick swings back");
    let q = plate(&l);
    l.step(&format!("click={},{}", q.x, q.y)).unwrap();
    let mut frames = 0;
    let mut now = t0;
    loop {
        now += Duration::from_millis(16);
        let (wanted, sent) = l.after_redraw(now);
        assert_eq!(sent, 0, "moving sends nothing");
        frames += 1;
        if wanted.is_none() || frames > 60 * 120 {
            break;
        }
    }
    assert!(frames > 20 && frames < 60 * 120, "it settled after {frames} frames");
    let (wanted, sent) = l.after_redraw(now + Duration::from_secs(1));
    assert!(wanted.is_none() && sent == 0, "and stays at rest");
}

/// A note struck on the track swings the stick too (the view was up before it was struck).
#[test]
fn a_note_struck_swings_the_stick() {
    let Some((mut l, _d)) = look() else { return };
    let t0 = Instant::now();
    assert!(l.after_redraw(t0).0.is_none());
    let ch = l.app.studio.audition_channel(l.app.studio.synth);
    l.app.audition.key_down(ch, 60, 100);
    let (wanted, _) = l.after_redraw(t0 + Duration::from_millis(16));
    assert!(wanted.is_some(), "the stick was plucked by the note");
    l.app.audition.key_up(ch, 60);
}
