//! Another project in the running app (tests): the player keeps running across the switch
//! (`Tangents::install`), so the project opened must sound as it does on a player of its own,
//! with nothing left over from the one before: its drum kit (stock or custom), what its
//! instruments and effects were sent. Played through a driven player, as the device plays it.

use crate::app::kits::tests::app_with_kit;
use crate::app::{Message, Projects, Tangents};
use crate::model::project::{ProjectFile, Store};
use crate::tempdir::TempDir;
use soundcraft_dsp::plugins::drum_sampler::CUSTOM_KIT;
use soundcraft_playback::{Driver, Player};
use soundcraft_time::Range;

const BLOCK: usize = 512;
const FRAMES: usize = 24_000;

/// An app holding a saved project in a projects folder of its own, with a kits folder, playing
/// through a driven player.
fn app() -> (Tangents, Driver, TempDir, TempDir, crate::kits::Kit) {
    let (mut a, kits, kit) = app_with_kit();
    let dir = TempDir::new("tangents-switch");
    let store = Store::new(dir.to_path_buf());
    crate::app::scoped::Scoped::set_main(&mut a.projects, Projects::new(Some(store), ProjectFile::new("first".into(), 1), a.studio.engine.revision));
    let (player, driver) = driven(&a);
    crate::app::scoped::Scoped::set_main(&mut a.player, player);
    (a, driver, dir, kits, kit)
}

/// A driven player of the open project, set up as the app sets its player up (as far as what
/// is heard here depends on it).
fn driven(a: &Tangents) -> (Player, Driver) {
    let (player, driver) = Player::driven(a.studio.engine.session_arc());
    player.set_swing(a.studio.swing_arc());
    player.set_note_mutes(a.studio.note_mutes());
    (player, driver)
}

/// The left channel of the arrangement's first half second as `player` plays it.
fn take(a: &Tangents, player: &Player, driver: &mut Driver) -> Vec<f32> {
    let (s, e) = a.studio.loop_range();
    player.play(s, None, Some(Range::new(s, e)));
    let mut out = Vec::new();
    while out.len() < FRAMES {
        out.extend(driver.render(BLOCK).chunks(2).map(|f| f[0]));
    }
    player.stop();
    player.silence();
    driver.render(BLOCK);
    out.truncate(FRAMES);
    out
}

/// What the app's player plays now.
fn play(a: &mut Tangents, driver: &mut Driver) -> Vec<f32> {
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    take(a, &a.player, driver)
}

/// The open project on a player of its own.
fn own(a: &Tangents) -> Vec<f32> {
    let (player, mut driver) = driven(a);
    take(a, &player, &mut driver)
}

/// The largest difference between two takes.
fn diff(x: &[f32], y: &[f32]) -> f32 {
    x.iter().zip(y).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max)
}

/// What the app's player plays now against a player of the open project's own: the same.
fn sounds_as_itself(a: &mut Tangents, driver: &mut Driver, what: &str) {
    let (heard, own) = (play(a, driver), own(a));
    let peak = own.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.01, "{what}: it plays ({peak})");
    let d = diff(&heard, &own);
    assert!(d < 1e-6, "{what}: the player plays the project before's sound (off by {d}, peak {peak})");
}

#[test]
fn a_new_project_after_a_stock_kit_plays_its_own_kit() {
    let (mut a, mut driver, _dir, _kits, _) = app();
    let _ = a.update(Message::DrumKit(1.0));
    let before = play(&mut a, &mut driver);
    let _ = a.update(Message::NewProject);
    assert_eq!(a.studio.param_of(a.studio.drums, "kit").unwrap_or(0.0), 0.0, "the switcher shows tg-808");
    assert!(diff(&before, &own(&a)) > 1e-2, "tg-909 and tg-808 differ");
    sounds_as_itself(&mut a, &mut driver, "stock kit, then new");
}

#[test]
fn a_new_project_after_a_custom_kit_plays_its_own_kit() {
    let (mut a, mut driver, _dir, _kits, kit) = app();
    let _ = a.update(Message::Kits(crate::app::kits::KitMsg::Use(kit.id.clone())));
    assert!(a.on_custom(a.studio.drums));
    let _ = play(&mut a, &mut driver);
    let _ = a.update(Message::NewProject);
    assert!(!a.on_custom(a.studio.drums));
    sounds_as_itself(&mut a, &mut driver, "custom kit, then new");
}

#[test]
fn opening_a_project_plays_its_kit_not_the_one_before() {
    let (mut a, mut driver, _dir, _kits, _) = app();
    // A project left on the stock kit as it starts (no kit stored), and one on tg-707.
    let _ = a.update(Message::NewProject);
    let plain = a.projects.meta.id.clone();
    let _ = a.update(Message::NewProject);
    let _ = a.update(Message::DrumKit(2.0));
    let seven = a.projects.meta.id.clone();
    let _ = play(&mut a, &mut driver);
    let _ = a.update(Message::OpenProject(plain.clone()));
    assert_eq!(a.projects.meta.id, plain);
    sounds_as_itself(&mut a, &mut driver, "tg-707, then a project on the first kit");
    // And back: a kit stored is played.
    let _ = a.update(Message::OpenProject(seven.clone()));
    assert_eq!(a.projects.meta.id, seven);
    sounds_as_itself(&mut a, &mut driver, "back to tg-707");
    let _ = a.update(Message::DrumKit(CUSTOM_KIT as f32));
    let _ = play(&mut a, &mut driver);
    let _ = a.update(Message::OpenProject(plain));
    sounds_as_itself(&mut a, &mut driver, "custom, then a project on the first kit");
}

#[test]
fn undoing_a_new_projects_first_kit_choice_plays_the_first_kit_again() {
    let (mut a, mut driver, _dir, _kits, _) = app();
    let _ = a.update(Message::NewProject);
    // A new project's brick drives the mix a little (its pad spot); a player that has played
    // before does not restart its limiter exactly as a fresh one does, so it is let go here.
    a.studio.action("brick open", |s, k| s.set_fx_param(k, crate::model::mix::Channel::Main, 0, "amount", 0.0)).unwrap();
    let _ = a.update(Message::DrumKit(1.0));
    let _ = play(&mut a, &mut driver);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.param_of(a.studio.drums, "kit").unwrap_or(0.0), 0.0, "the switcher shows tg-808");
    sounds_as_itself(&mut a, &mut driver, "tg-909 undone");
}

/// A held note on the open project's synth.
fn synth_note(a: &mut Tangents) {
    let clip = a.studio.synth_clip.0;
    let note = serde_json::json!({"clip": clip, "pitch": 57, "start_ticks": 0, "length_ticks": 1920, "velocity": 100});
    a.studio.action("note", |s, k| s.merged(k, "midi.note_add", &note).map(drop)).unwrap();
}

#[test]
fn a_new_project_after_an_automated_synth_plays_its_own_synth() {
    let (mut a, mut driver, _dir, _kits, _) = app();
    synth_note(&mut a);
    // A lane on its filter, shut: the value the instance was last sent.
    a.studio.action("lane", |s, k| s.add_point(k, "cutoff", 0, 40.0).map(drop)).unwrap();
    let before = play(&mut a, &mut driver);
    let _ = a.update(Message::NewProject);
    synth_note(&mut a);
    assert!(diff(&before, &own(&a)) > 1e-2, "the filter is heard");
    sounds_as_itself(&mut a, &mut driver, "automated synth, then new");
}

#[test]
fn a_version_of_a_project_with_variance_bounces_with_it() {
    let (mut a, _driver, _dir, _kits, _) = app();
    let t = a.studio.drums;
    let _ = a.update(Message::Variance(crate::app::variance::VarianceMsg::On(t.0)));
    assert!(a.studio.engine.variance.is_some(), "the bounce plays variance");
    a.projects.save(&mut a.studio).unwrap();
    let id = a.projects.meta.id.clone();
    let new = crate::model::project::new_id();
    a.projects.store.clone().unwrap().new_version(&id, &new, "first v2").unwrap();
    let _ = a.update(Message::ProjectCopied(Ok(new.clone())));
    assert_eq!(a.projects.meta.id, new);
    assert!(a.variance_of(a.studio.drums).is_some_and(|v| v.on), "the version has it on");
    assert!(a.studio.engine.variance.is_some(), "the version's bounce plays variance too");
}
