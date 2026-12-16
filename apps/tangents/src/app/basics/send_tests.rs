//! tg-basics' send side (see `basics::Path`).

use super::*;
use crate::app::Message;
use crate::app::mixer::MixMsg;
use crate::model::project::Store;
use crate::ui::basics::{EqInput, Which};

type App = Tangents;

fn app() -> (App, Store, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-basics-send");
    let store = Store::new(dir.to_path_buf());
    let (studio, projects, _) = crate::app::projects::Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    (a, store, dir)
}

fn bounce(a: &mut App) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-basics-send", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

fn mix(a: &mut App, m: MixMsg) {
    let _ = a.update(Message::Mix(m));
}

#[test]
fn the_same_controls_edit_the_side_shown_one_step_each_and_it_is_kept() {
    let (mut a, store, _dir) = app();
    let ch = Channel::Inst(0);
    mix(&mut a, MixMsg::Tab(ch));
    assert!(a.basics_sends(ch, 0), "the channel's first tg-basics has a send side");
    assert_eq!(a.basics_path(ch, 0), Path::Channel);
    assert!(!a.basics_active(ch, 0, Path::Send) && !a.basics_active(ch, 0, Path::Channel), "at its defaults: no dot");
    mix(&mut a, MixMsg::BasicsPath(ch, 0, Path::Send));
    assert_eq!(a.basics_path(ch, 0), Path::Send);
    assert_eq!(a.basics_path(Channel::Drums, 0), Path::Channel, "per channel");
    // The compressor's pad on the send side: its own parameters, one step; the channel's stay.
    let steps = a.studio.engine.undo_history().len();
    mix(&mut a, MixMsg::Basics(ch, 0, Path::Send, Which::Comp, XyInput::Begin(Some((1.0, 1.0)))));
    mix(&mut a, MixMsg::Basics(ch, 0, Path::Send, Which::Comp, XyInput::End));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
    assert_eq!(a.studio.fx_param(ch, 0, "send.comp_amount"), Some(1.0));
    assert_eq!(a.studio.fx_param(ch, 0, "comp_amount"), Some(0.0));
    assert!(a.basics_active(ch, 0, Path::Send) && !a.basics_active(ch, 0, Path::Channel), "the send side's dot");
    // The graph: a fifth band on the send side.
    mix(&mut a, MixMsg::BasicsEq(ch, 0, Path::Send, EqInput::Add(0.4, 6.0)));
    assert_eq!((a.studio.fx_param(ch, 0, "send.b5_on"), a.studio.fx_param(ch, 0, "b5_on")), (Some(1.0), Some(0.0)));
    // A bound slider on a send parameter (as the lowpass fader in send view, a matrix row, a
    // controller would address it): its target is the insert's `send.` parameter.
    let axes = a.fx_axes(ch, 0, &[Path::Send.id("lowpass")]);
    assert_eq!(
        axes[0][0].what,
        crate::model::matrix::What::Param {
            slot: crate::model::matrix::Slot::Insert { slot: 0, plugin: BASICS_INFO.id.into() },
            param: "send.lowpass".into()
        }
    );
    crate::app::bind::drag_to(&mut a, &axes, 0.6);
    assert!((a.studio.fx_param(ch, 0, "send.lowpass").unwrap() - 0.6).abs() < 1e-3);
    assert_eq!(a.studio.fx_param(ch, 0, "lowpass"), Some(0.0));
    a.studio.undo().unwrap();
    assert_eq!(a.studio.fx_param(ch, 0, "send.lowpass"), Some(0.0), "undone");
    a.studio.redo().unwrap();
    // The tap: before the fader, at a level.
    mix(&mut a, MixMsg::BasicsSet(ch, 0, "send.pre", 1.0));
    let level = a.fx_axes(ch, 0, &["send.level"]);
    crate::app::bind::drag_to(&mut a, &level, -9.0);
    assert!((a.studio.fx_param(ch, 0, "send.level").unwrap() + 9.0).abs() < 0.05);
    // Kept with the project, and in the matrix's offers by name.
    a.projects.save(&mut a.studio).unwrap();
    let back = crate::studio::Studio::open(&store.session_path(&a.projects.meta.id)).unwrap();
    assert!((back.fx_param(ch, 0, "send.lowpass").unwrap() - 0.6).abs() < 1e-3);
    assert_eq!((back.fx_param(ch, 0, "send.pre"), back.fx_param(ch, 0, "send.comp_amount")), (Some(1.0), Some(1.0)));
    let offers = a.matrix_offers();
    assert!(offers.iter().any(|o| o.target == axes[0][0] && o.label().ends_with("send lowpass")), "offered, named for its side");
    // The bin on the send side: that side back to its defaults (one step); the insert stays.
    let steps = a.studio.engine.undo_history().len();
    mix(&mut a, MixMsg::BasicsResetSend(ch, 0));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
    assert_eq!((a.studio.fx_param(ch, 0, "send.lowpass"), a.studio.fx_param(ch, 0, "send.pre")), (Some(0.0), Some(0.0)));
    assert_eq!(a.studio.effects(ch).first().map(|f| f.plugin.clone()), Some(BASICS_INFO.id.to_string()));
    assert_eq!(a.basics_path(ch, 0), Path::Channel);
    assert!(!a.basics_active(ch, 0, Path::Send));
    // Its bypass: the dot goes.
    a.studio.undo().unwrap();
    mix(&mut a, MixMsg::BasicsSet(ch, 0, "send.bypass", 1.0));
    assert!(!a.basics_active(ch, 0, Path::Send), "bypassed");
}

fn bounce_of(s: &mut crate::studio::Studio) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-basics-send", "b.wav");
    s.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

/// Every insert parameter `drop` names taken out of the session file at `path` (as a project
/// saved before they were there has it).
fn strip(path: &std::path::Path, drop: impl Fn(&str) -> bool) -> usize {
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).expect("a session file is json");
    let mut n = 0;
    fn walk(v: &mut serde_json::Value, drop: &dyn Fn(&str) -> bool, n: &mut usize) {
        match v {
            serde_json::Value::Object(m) => {
                if let Some(serde_json::Value::Object(p)) = m.get_mut("params") {
                    let before = p.len();
                    p.retain(|k, _| !drop(k));
                    *n += before - p.len();
                }
                m.values_mut().for_each(|x| walk(x, drop, n));
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(|x| walk(x, drop, n)),
            _ => {}
        }
    }
    walk(&mut v, &drop, &mut n);
    std::fs::write(path, serde_json::to_string(&v).unwrap()).unwrap();
    n
}

#[test]
fn an_old_project_sounds_as_it_did_and_a_lane_on_its_send_side_plays() {
    let (mut a, _store, dir) = app();
    let ch = a.studio.drum_channel(a.studio.drums);
    a.studio
        .action("aux", |s, k| {
            s.set_aux_effect(k, 0, "gain")?;
            s.set_send(k, ch, 0, 0.0)
        })
        .unwrap();
    let now = bounce(&mut a);
    // As a project saved before the send side: none of its parameters stored.
    let path = dir.join("old.tgs");
    a.studio.save(&path).unwrap();
    assert!(strip(&path, |k| k.starts_with("send.")) > 0);
    let mut old = crate::studio::Studio::open(&path).unwrap();
    assert!(old.insert(ch, 0).is_some_and(|i| i.params.keys().all(|k| !k.starts_with("send."))));
    assert!(bounce_of(&mut old) == now, "it sounds as it did: bit for bit");
    // A lane on a send parameter it does not store: stored as it is written, and heard.
    let end = old.samples_at(old.total_ticks());
    old.action("lane", |s, k| {
        s.write_fx_point(k, (ch, 0), "send.lowpass", 0, 0.9, None)?;
        s.write_fx_point(k, (ch, 0), "send.lowpass", end, 0.9, None)
    })
    .unwrap();
    assert!(old.fx_automated(ch, 0, "send.lowpass"));
    assert!(bounce_of(&mut old) != now, "the aux hears the lane");
}

#[test]
fn only_the_auxes_hear_the_send_side_and_at_its_defaults_nothing_changes() {
    let (mut a, _store, _dir) = app();
    let ch = a.studio.drum_channel(a.studio.drums);
    let plain = bounce(&mut a);
    let busy = |a: &mut App| {
        a.studio
            .action("busy", |s, k| {
                for (id, v) in [("send.lowpass", 0.8), ("send.saturation", 1.0), ("send.comp_amount", 0.9), ("send.pre", 1.0)] {
                    s.set_fx_param(k, ch, 0, id, v)?;
                }
                Ok(())
            })
            .unwrap();
    };
    // No sends: the send side does nothing at all.
    busy(&mut a);
    assert!(bounce(&mut a) == plain, "no send, no change: bit for bit");
    a.studio.undo().unwrap();
    // A send to an aux that plays it as it comes.
    a.studio
        .action("aux", |s, k| {
            s.set_aux_effect(k, 0, "gain")?;
            s.set_send(k, ch, 0, 0.0)
        })
        .unwrap();
    let sent = bounce(&mut a);
    assert!(sent != plain);
    busy(&mut a);
    let shaped = bounce(&mut a);
    assert!(shaped != sent, "the aux hears the send side");
    // The send side's own bypass: as at its defaults, bit for bit.
    mix(&mut a, MixMsg::BasicsSet(ch, 0, "send.pre", 0.0));
    mix(&mut a, MixMsg::BasicsSet(ch, 0, "send.bypass", 1.0));
    assert!(bounce(&mut a) == sent, "bypassed and after the fader: as without it");
}

#[test]
fn a_duplicate_carries_the_send_side_and_its_lanes() {
    let (mut a, _store, _dir) = app();
    let ch = Channel::Inst(0);
    mix(&mut a, MixMsg::Tab(ch));
    let end = a.studio.samples_at(a.studio.total_ticks());
    a.studio
        .action("send side", |s, k| {
            s.set_fx_param(k, ch, 0, "send.saturation", 0.7)?;
            s.set_fx_param(k, ch, 0, "send.pre", 1.0)?;
            s.write_fx_point(k, (ch, 0), "send.lowpass", 0, 0.2, None)?;
            s.write_fx_point(k, (ch, 0), "send.lowpass", end, 0.8, None)
        })
        .unwrap();
    let src = a.studio.channel_track(ch).unwrap();
    let _ = a.update(Message::Mix(MixMsg::DuplicateTrack(ch)));
    let copy = a.studio.instruments().iter().map(|i| i.track).find(|t| *t != src).unwrap();
    let s = a.studio.engine.session();
    let (one, two) = (s.track(src).unwrap(), s.track(copy).unwrap());
    let send_params = |t: &soundcraft_engine::model::Track| {
        t.mixer
            .inserts
            .iter()
            .flatten()
            .find(|i| i.plugin == BASICS_INFO.id)
            .map(|i| i.params.iter().filter(|(k, _)| k.starts_with("send.")).map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>())
    };
    assert_eq!(send_params(two), send_params(one));
    let lane = |t: &soundcraft_engine::model::Track| {
        t.automation
            .iter()
            .find(|l| matches!(&l.param, soundcraft_engine::model::AutoParam::Plugin { param, .. } if param == "send.lowpass"))
            .map(|l| l.points.clone())
    };
    assert!(lane(one).is_some() && lane(two) == lane(one), "its lane too");
}
