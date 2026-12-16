//! A drum pad's attack, highpass and lowpass (the drum sampler's, see
//! `soundcraft_dsp::plugins::drum_sampler`) in the app: bound sliders in the pad's panel, one undo
//! step a gesture, kept through a save, heard from an automation lane, and a project from before
//! them plays as it did.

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
    ["_attack", "_hp", "_lp"].iter().any(|s| id.strip_suffix(s).is_some_and(|row| ROWS.contains(&row)))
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
        for s in ["attack", "hp", "lp"] {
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
