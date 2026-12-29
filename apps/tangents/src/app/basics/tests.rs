use super::*;
use crate::app::Message;
use crate::app::mixer::MixMsg;
use crate::model::project::Store;
use crate::ui::basics::{EqInput, Which};
use soundcraft_engine::model::TrackKind;

type App = Tangents;

fn store() -> (Store, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-basics");
    (Store::new(dir.to_path_buf()), dir)
}

/// The app on a new project in `store` (as the app starts one).
fn app_in(store: &Store) -> App {
    let (studio, projects, _) = crate::app::projects::Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

/// Each track but main and the returns: its name and its inserts' plugins.
fn chains(a: &App) -> Vec<(String, Vec<String>)> {
    let s = a.studio.engine.session();
    s.tracks
        .iter()
        .filter(|t| !matches!(t.kind, TrackKind::Master | TrackKind::Aux))
        .map(|t| (t.name.clone(), t.mixer.inserts.iter().flatten().map(|i| i.plugin.clone()).collect()))
        .collect()
}

fn plugins_of(a: &App, ch: Channel) -> Vec<String> {
    a.studio.effects(ch).into_iter().map(|f| f.plugin).collect()
}

fn bounce(a: &mut App) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-basics", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

const ID: &str = BASICS_INFO.id;

#[test]
fn every_track_of_a_new_project_starts_with_one_and_main_and_the_returns_do_not() {
    let (store, _dir) = store();
    let a = app_in(&store);
    let c = chains(&a);
    assert!(c.len() >= 2);
    for (name, plugins) in &c {
        assert_eq!(plugins, &[ID.to_string()], "{name}");
    }
    assert!(!plugins_of(&a, Channel::Main).contains(&ID.to_string()));
    assert!(!plugins_of(&a, Channel::Aux(0)).contains(&ID.to_string()) && !plugins_of(&a, Channel::Aux(1)).contains(&ID.to_string()));
    assert!(!a.studio.engine.can_undo(), "part of the new project, not a step");
    // Shown open, though not chosen.
    assert_eq!(a.default_open(Channel::Inst(0), 0), Some(true));
    assert_eq!(a.default_open(Channel::Main, 0), Some(true), "main's tg-brick as before");
}

#[test]
fn tracks_added_later_get_one_a_duplicate_keeps_its_own_and_a_deleted_one_stays_gone() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let before = chains(&a).len();
    for m in [Message::AddInstrument, Message::AddDrumTrack, Message::AddRollTrack, Message::AddAudio] {
        let _ = a.update(m);
    }
    let c = chains(&a);
    assert_eq!(c.len(), before + 4);
    for (name, plugins) in &c {
        assert_eq!(plugins, &[ID.to_string()], "{name}");
    }
    // A duplicate keeps the copy it has (one, with its settings).
    let ch = a.studio.drum_channel(a.studio.drums);
    a.studio.action("set", |s, k| s.set_fx_param(k, ch, 0, "b2_gain", 4.0)).unwrap();
    let _ = a.update(Message::DuplicateDrumTrack);
    let c = chains(&a);
    assert_eq!(c.len(), before + 5);
    assert!(c.iter().all(|(_, p)| p == &[ID.to_string()]), "{c:?}");
    let copy = a.studio.drums;
    assert_eq!(a.studio.fx_param(a.studio.drum_channel(copy), 0, "b2_gain"), Some(4.0), "the copy's own");
    // Deleted: gone, saved and opened again still gone.
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    let _ = a.update(Message::Mix(MixMsg::RemoveFx(0)));
    assert!(plugins_of(&a, Channel::Inst(0)).is_empty());
    a.projects.save(&mut a.studio).unwrap();
    let id = a.projects.meta.id.clone();
    let back = crate::studio::Studio::open(&store.session_path(&id)).unwrap();
    assert!(back.effects(Channel::Inst(0)).is_empty(), "stays gone");
    assert!(back.basics_on_new, "an opened project gives new tracks one too");
}

#[test]
fn tracks_of_a_project_opened_from_before_get_none() {
    let mut s = crate::studio::Studio::new().unwrap();
    assert!(!s.basics_on_new);
    let dir = crate::tempdir::TempDir::new("tangents-basics");
    let path = dir.join("s.tgs");
    s.save(&path).unwrap();
    let mut o = crate::studio::Studio::open(&path).unwrap();
    assert!(o.engine.session().tracks.iter().all(|t| t.mixer.inserts.iter().flatten().all(|i| i.plugin != ID)), "not at load");
    let key = o.gesture("t");
    let n = o.add_instrument(&key).unwrap();
    o.end_gesture();
    assert_eq!(o.effects(Channel::Inst(n)).first().map(|f| f.plugin.clone()), Some(ID.to_string()), "a new one does");
    let _ = &mut s;
}

#[test]
fn a_new_projects_bounce_is_the_same_with_and_without_them() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let with = bounce(&mut a);
    assert!(with[0].iter().any(|v| v.abs() > 1e-3), "heard (its kick)");
    let chs: Vec<Channel> = [Channel::Inst(0)].into_iter().chain(a.studio.drum_channels()).collect();
    a.studio
        .action("off", |s, k| {
            for ch in &chs {
                s.remove_effect(k, *ch, 0)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(chains(&a).iter().all(|(_, p)| p.is_empty()));
    let without = bounce(&mut a);
    assert!(with == without, "bit for bit");
}

#[test]
fn folding_is_kept_per_track_and_slot() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Inst(0))));
    let _ = a.update(Message::Mix(MixMsg::Expand(0)));
    assert_eq!(a.default_open(Channel::Inst(0), 0), Some(false));
    assert_eq!(a.default_open(Channel::Drums, 0), Some(true), "the others stay open");
    a.projects.save(&mut a.studio).unwrap();
    let id = a.projects.meta.id.clone();
    let (_, meta) = crate::app::projects::Projects::load(&store, &id).unwrap();
    let t = a.studio.channel_track(Channel::Inst(0)).unwrap();
    assert!(meta.folded.contains(&crate::app::mixer::fold_key(t, 0)));
    let _ = a.update(Message::Mix(MixMsg::Expand(0)));
    assert_eq!(a.default_open(Channel::Inst(0), 0), Some(true));
    // Any other effect opens only when chosen.
    let _ = a.update(Message::Mix(MixMsg::AddFx("tg-dub".into())));
    assert_eq!(a.default_open(Channel::Inst(0), 1), None);
}

#[test]
fn bands_are_added_up_to_five_removed_down_to_three_dragged_in_one_step_and_kept() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let ch = Channel::Inst(0);
    let eq = |a: &mut App, i| {
        let _ = a.update(Message::Mix(MixMsg::BasicsEq(ch, 0, super::Path::Channel, i)));
    };
    let on = |a: &App| (0..BANDS).filter(|n| a.studio.fx_param(ch, 0, BAND_IDS[*n][0]) == Some(1.0)).count();
    assert_eq!(on(&a), 4);
    eq(&mut a, EqInput::Add(0.5, 4.0));
    assert_eq!(on(&a), 5);
    let p = |a: &App, id| a.studio.fx_param(ch, 0, id);
    assert_eq!((p(&a, "b5_freq"), p(&a, "b5_gain"), p(&a, "b5_type")), (Some(0.5), Some(4.0), Some(BELL as f32)));
    eq(&mut a, EqInput::Add(0.3, 1.0));
    assert_eq!(on(&a), 5, "five at most");
    for n in [0, 4, 1] {
        eq(&mut a, EqInput::Remove(n));
    }
    assert_eq!(on(&a), 3, "three stay");
    assert_eq!(p(&a, "b2_on"), Some(1.0));
    // A drag: frequency and gain, one undo step.
    let steps = a.studio.engine.undo_history().len();
    eq(&mut a, EqInput::Band(2, XyInput::Begin(None)));
    eq(&mut a, EqInput::Band(2, XyInput::Drag { dx: 0.1, dy: -0.25, fine: false }));
    eq(&mut a, EqInput::Band(2, XyInput::End));
    assert_eq!(a.studio.engine.undo_history().len(), steps + 1);
    let gain = p(&a, "b3_gain").unwrap();
    assert!((gain - 9.0).abs() < 0.01, "a quarter of the height up: +9 db, {gain}");
    eq(&mut a, EqInput::Q(2, 2.0));
    assert!(p(&a, "b3_q").unwrap() > 1.2);
    // Kept with the project.
    a.projects.save(&mut a.studio).unwrap();
    let back = crate::studio::Studio::open(&store.session_path(&a.projects.meta.id)).unwrap();
    let q = |id| back.fx_param(ch, 0, id).unwrap();
    assert_eq!((q("b1_on"), q("b2_on"), q("b5_on")), (0.0, 1.0, 0.0));
    assert!((q("b3_gain") - 9.0).abs() < 0.01);
    // A double-click puts a band back at 0 db.
    eq(&mut a, EqInput::Band(2, XyInput::Reset));
    assert_eq!(p(&a, "b3_gain"), Some(0.0));
}

#[test]
fn an_eq_bands_gain_automates_and_the_pads_move_the_compressor_and_modulation() {
    let (store, _dir) = store();
    let mut a = app_in(&store);
    let ch = a.studio.drum_channel(a.studio.drums);
    let plain = bounce(&mut a);
    let peak = |b: &[Vec<f32>]| b[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // A lane on the low shelf's gain: +18 db all along.
    let end = a.studio.samples_at(a.studio.total_ticks());
    a.studio
        .action("lane", |s, k| {
            s.write_fx_point(k, (ch, 0), "b1_gain", 0, 18.0, None)?;
            s.write_fx_point(k, (ch, 0), "b1_gain", end, 18.0, None)
        })
        .unwrap();
    assert!(a.studio.fx_automated(ch, 0, "b1_gain"));
    let lifted = bounce(&mut a);
    assert!(peak(&lifted) > peak(&plain) * 1.5, "the kick's low end up: {} vs {}", peak(&lifted), peak(&plain));
    a.studio.undo().unwrap();
    // The compressor pad: a press at the top right compresses hard.
    let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
    let _ = a.update(Message::Mix(MixMsg::Basics(ch, 0, super::Path::Channel, Which::Comp, XyInput::Begin(Some((1.0, 1.0))))));
    let _ = a.update(Message::Mix(MixMsg::Basics(ch, 0, super::Path::Channel, Which::Comp, XyInput::End)));
    assert_eq!((a.studio.fx_param(ch, 0, "comp_character"), a.studio.fx_param(ch, 0, "comp_amount")), (Some(1.0), Some(1.0)));
    let made_up = bounce(&mut a);
    let _ = a.update(set(ch, 0, "auto_makeup", 0.0));
    let squashed = bounce(&mut a);
    a.studio.undo().unwrap();
    let energy = |b: &[Vec<f32>]| b[0].iter().map(|v| v * v).sum::<f32>();
    assert!(peak(&squashed) <= peak(&plain), "never louder: {} vs {}", peak(&squashed), peak(&plain));
    assert!(energy(&squashed) < energy(&plain) * 0.8, "squashed: {} vs {}", energy(&squashed), energy(&plain));
    // Auto makeup, on from the start, gives the loudness back.
    assert!(energy(&made_up) > energy(&squashed) * 2.0, "made up: {} vs {}", energy(&made_up), energy(&squashed));
    // Taking the makeup over: auto off at the auto value, one step.
    let auto = 12.5;
    let _ = a.update(Message::Mix(MixMsg::BasicsOverride(ch, 0, super::Path::Channel, auto)));
    assert_eq!((a.studio.fx_param(ch, 0, "auto_makeup"), a.studio.fx_param(ch, 0, "makeup")), (Some(0.0), Some(auto)));
    // The modulation's type and depth.
    let _ = a.update(set(ch, 0, "mod_type", 1.0));
    let _ = a.update(Message::Mix(MixMsg::Basics(ch, 0, super::Path::Channel, Which::Mod, XyInput::Begin(Some((0.5, 0.6))))));
    let _ = a.update(Message::Mix(MixMsg::Basics(ch, 0, super::Path::Channel, Which::Mod, XyInput::End)));
    assert_eq!((a.studio.fx_param(ch, 0, "mod_type"), a.studio.fx_param(ch, 0, "mod_depth")), (Some(1.0), Some(0.6)));
}
