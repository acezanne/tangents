//! A drum pad's attack, highpass and lowpass (the drum sampler's, see
//! `soundcraft_dsp::plugins::drum_sampler`) in the app: bound sliders in the pad's panel, one undo
//! step a gesture, kept through a save, heard from an automation lane, and a project from before
//! them plays as it did. So too a bundled kit's pad variation (`<pad>_var`), a bound choice.

use super::Tangents;
use crate::model::drums::ROWS;
use crate::model::mix::Channel;
use crate::model::project::Store;
use serde_json::Value;

fn store() -> (Store, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-drum-shape");
    (Store::new(dir.to_path_buf()), dir)
}

fn app_in(store: &Store) -> Tangents {
    let (studio, projects, _) = crate::app::projects::Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-drum-shape", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

fn energy(x: &[Vec<f32>]) -> f64 {
    x.iter().flatten().map(|v| f64::from(*v) * f64::from(*v)).sum()
}

/// One of the new parameters' ids ("bd_attack", "sd_hp", "cb_lp"...).
fn is_new(id: &str) -> bool {
    ["_attack", "_hp", "_lp", "_var"].iter().any(|s| id.strip_suffix(s).is_some_and(|row| ROWS.contains(&row)))
}

/// `v` as a project from before them: every one of the new parameters taken out.
fn without_them(v: &mut Value) -> usize {
    let mut n = 0;
    match v {
        Value::Object(m) => {
            let before = m.len();
            m.retain(|k, _| !is_new(k));
            n += before - m.len();
            m.values_mut().for_each(|x| n += without_them(x));
        }
        Value::Array(a) => {
            let before = a.len();
            a.retain(|x| {
                !x.as_object().is_some_and(|o| ["id", "param", "name"].iter().any(|k| o.get(*k).and_then(Value::as_str).is_some_and(is_new)))
            });
            n += before - a.len();
            a.iter_mut().for_each(|x| n += without_them(x));
        }
        _ => {}
    }
    n
}

#[test]
fn each_pads_attack_and_filters_are_bound_sliders_one_undo_step_a_gesture() {
    let mut a = crate::app::roll::tests_support::app();
    let drums = a.studio.drums;
    for row in ROWS {
        for s in ["attack", "hp", "lp"] {
            let id = format!("{row}_{s}");
            assert_eq!(a.studio.param_of(drums, &id), Some(0.0), "{id}: off by default");
            a.studio.reset_history();
            let axes = a.inst_axes(Channel::Drums, &[id.as_str()]);
            assert_eq!(axes.len(), 1, "{id}: a target");
            crate::app::bind::drag_through(&mut a, &axes, &[0.2, 0.6]);
            let now = a.studio.param_of(drums, &id).unwrap();
            assert!((now - 0.6).abs() < 0.02, "{id}: {now}");
            assert_eq!(a.studio.engine.undo_history().len(), 1, "{id}: one gesture, one step");
            let _ = a.update(super::Message::Undo);
            assert_eq!(a.studio.param_of(drums, &id), Some(0.0), "{id}: undone");
        }
    }
}

#[test]
fn they_are_kept_through_a_save_and_a_project_from_before_them_plays_as_it_did() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let plain = bounce(&mut a);
    assert!(energy(&plain) > 0.0, "heard (its kick)");
    // Saved and opened as it is: the same bounce.
    a.projects.save(&mut a.studio).unwrap();
    let id = a.projects.meta.id.clone();
    let path = store.session_path(&id);
    // The same project written without the new parameters (as before them): opened, its pads at
    // attack 0 and the filters open, its bounce bit for bit the same.
    let text = std::fs::read_to_string(&path).unwrap();
    let mut v: Value = serde_json::from_str(&text).unwrap();
    without_them(&mut v);
    let old = path.with_extension("old.tgs");
    std::fs::write(&old, serde_json::to_string(&v).unwrap()).unwrap();
    let mut o = crate::studio::Studio::open(&old).unwrap();
    let drums = o.drums;
    for row in ROWS {
        for s in ["attack", "hp", "lp", "var"] {
            assert_eq!(o.param_of(drums, &format!("{row}_{s}")), Some(0.0));
        }
    }
    let b = crate::tempdir::TempFile::new("tangents-drum-shape", "o.wav");
    o.bounce(&b).unwrap();
    let mut same = crate::studio::Studio::open(&path).unwrap();
    let b0 = crate::tempdir::TempFile::new("tangents-drum-shape", "s.wav");
    same.bounce(&b0).unwrap();
    let (old_mix, as_saved) = (crate::recording::read_wav(&b).unwrap().0, crate::recording::read_wav(&b0).unwrap().0);
    assert!(energy(&as_saved) > 0.0);
    assert!(old_mix == as_saved, "bit for bit");
    // Set, saved and opened again: kept.
    a.studio.action("set", |s, k| s.set_drum_param(k, "bd_attack", 0.5).and_then(|()| s.set_drum_param(k, "bd_hp", 0.7))).unwrap();
    let shaped = bounce(&mut a);
    assert!(shaped != plain, "heard");
    a.projects.save(&mut a.studio).unwrap();
    let mut back = crate::studio::Studio::open(&path).unwrap();
    let t = back.drums;
    assert_eq!((back.param_of(t, "bd_attack"), back.param_of(t, "bd_hp"), back.param_of(t, "bd_lp")), (Some(0.5), Some(0.7), Some(0.0)));
    let b2 = crate::tempdir::TempFile::new("tangents-drum-shape", "k.wav");
    back.bounce(&b2).unwrap();
    assert!(crate::recording::read_wav(&b2).unwrap().0 == shaped, "plays as it did");
}

#[test]
fn an_automation_lane_on_a_pads_highpass_is_heard() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let plain = bounce(&mut a);
    let drums = a.studio.drums;
    a.studio.action("lane", |s, k| s.write_point_of(k, drums, "bd_hp", 0, 1.0, None).map(drop)).unwrap();
    assert!(a.studio.automated(drums).iter().any(|p| p == "bd_hp"));
    assert_eq!(a.studio.param_of(drums, "bd_hp"), Some(0.0), "its own setting as it was");
    let lane = bounce(&mut a);
    // The kick through a 2 kHz highpass: its body gone.
    assert!(energy(&lane) < 0.5 * energy(&plain), "{} vs {}", energy(&lane), energy(&plain));
}

/// The chooser's pick of option `i` of pad `id` (`bd_var` ...), as the panel sends it.
fn pick_variation(a: &Tangents, id: &'static str, i: usize) -> super::Message {
    use crate::app::bind::{BoundEvent, BoundInput};
    let axes = a.inst_axes(Channel::Drums, &[id]);
    let apply = Some(Box::new(super::Message::Mix(crate::app::mixer::MixMsg::DrumChoice(a.studio.drums.0, id, i as f32))));
    super::Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Pick(i), host: None, apply }))
}

#[test]
fn a_kit_pads_variation_is_a_bound_choice_shown_only_where_it_has_some() {
    let mut a = crate::app::roll::tests_support::app();
    let drums = a.studio.drums;
    assert_eq!(a.studio.param_of(drums, "kit"), Some(0.0), "tg-808");
    let s = a.scope(Channel::Drums, false);
    assert!(a.kit_variations(&s, "bd").is_some(), "the kick has takes");
    assert!(a.kit_variations(&s, "tb").is_none(), "the tambourine has one");
    let t = a.inst_target(Channel::Drums, "bd_var");
    assert_eq!(a.target_steps(&t), 5, "a stepped target of six options");
    a.studio.reset_history();
    let plain = bounce(&mut a);
    let m = pick_variation(&a, "bd_var", 3);
    let _ = a.update(m);
    assert_eq!(a.studio.param_of(drums, "bd_var"), Some(3.0), "the long kick");
    assert_eq!(a.studio.engine.undo_history().len(), 1, "one step");
    let long = bounce(&mut a);
    assert!(long != plain, "heard in the bounce");
    let _ = a.update(super::Message::Undo);
    assert_eq!(a.studio.param_of(drums, "bd_var"), Some(0.0));
    assert!(bounce(&mut a) == plain, "back as it was");
    // The custom kit: none of these.
    a.studio.action("kit", |s, k| s.set_drum_param(k, "kit", soundcraft_dsp::plugins::drum_sampler::CUSTOM_KIT as f32)).unwrap();
    let s = a.scope(Channel::Drums, false);
    assert!(a.kit_variations(&s, "bd").is_none());
}

#[test]
fn pick_mode_connects_a_shape_to_a_pads_variation() {
    let mut a = crate::app::xf_tests::canvas_app(vec![crate::app::xf_tests::line(&[(0.0, 0.0), (4.0, 2.0)])]);
    let _ = a.update(super::Message::Ctx(crate::app::context::CtxMsg::AddTarget(0)));
    let m = pick_variation(&a, "sd_var", 2);
    let _ = a.update(m);
    assert_eq!(a.studio.param_of(a.studio.drums, "sd_var"), Some(0.0), "picked, not switched");
    assert_eq!(a.projects.meta.matrix.rows[0].targets[0].target, a.inst_target(Channel::Drums, "sd_var"));
}

#[test]
fn an_automation_lane_on_a_pads_variation_is_heard_in_the_bounce() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let plain = bounce(&mut a);
    let drums = a.studio.drums;
    let kit = a.studio.param_of(drums, "kit").unwrap_or(0.0) as usize;
    let takes = soundcraft_dsp::plugins::drum_sampler::variation_names(kit, 0).count();
    assert!(takes > 1, "the kick has takes in this kit");
    let v = a.studio.action("lane", |s, k| s.write_point_of(k, drums, "bd_var", 0, 1.0, None)).unwrap();
    assert_eq!(v, 1.0);
    assert!(a.studio.automated(drums).iter().any(|p| p == "bd_var"));
    assert_eq!(a.studio.param_of(drums, "bd_var"), Some(0.0), "its own setting as it was");
    assert!(bounce(&mut a) != plain, "the lane's take heard");
}
