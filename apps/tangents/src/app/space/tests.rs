use super::*;
use crate::app::mixer::{MixMsg, SPACE_PAD};
use crate::recording::write_wav;
use crate::studio::Studio;
use crate::tempdir::TempDir;
use crate::ui::xy::XyInput;
use soundcraft_dsp::plugins::space::ir::{DEFAULT_SPACE, generated};
use soundcraft_playback::Player;
use soundcraft_time::Range;

const SPACE: &str = SPACE_INFO.id;

/// A test app whose spaces folder is `dir`'s (with one file in it), loading on this thread.
fn app_with_spaces() -> (Tangents, TempDir) {
    let dir = TempDir::new("tangents-app-spaces");
    let ir: Vec<Vec<f32>> =
        (0..2).map(|c| (0..4800).map(|i| (((i * 31 + c * 7) % 53) as f32 / 26.0 - 1.0) * (-(i as f32) / 800.0).exp()).collect()).collect();
    write_wav(&dir.join(crate::spaces::SPACES_DIR).join("tiny room.wav"), &ir, 48_000).unwrap();
    let mut a = crate::app::roll::tests_support::app();
    a.spaces = SpacesState::new(Some(&dir));
    a.spaces.sync = true;
    (a, dir)
}

fn add_space(a: &mut Tangents) -> usize {
    let _ = a.update(Message::Mix(MixMsg::Tab(Channel::Main)));
    let _ = a.update(Message::Mix(MixMsg::AddFx(SPACE.into())));
    a.studio.effects(Channel::Main).iter().find(|f| f.plugin == SPACE).unwrap().slot
}

#[test]
fn it_is_in_the_tg_group_and_starts_on_the_hall() {
    let fx = crate::mixer::builtin_effects();
    let tg: Vec<&str> = fx.iter().take_while(|p| crate::mixer::is_tg(&p.name)).map(|p| p.name.as_str()).collect();
    assert!(tg.contains(&"tg-space"));
    let (mut a, _dir) = app_with_spaces();
    let slot = add_space(&mut a);
    assert_eq!(a.space_number(Channel::Main, slot), DEFAULT_SPACE);
    assert_eq!(a.space_label(DEFAULT_SPACE), ("hall".to_string(), false));
}

#[test]
fn choosing_a_file_space_is_an_undo_step_and_the_project_names_it() {
    let (mut a, _dir) = app_with_spaces();
    let slot = add_space(&mut a);
    let id = "user:tiny room.wav";
    let n = crate::spaces::number_for(id);
    let _ = a.update(Message::Space(SpaceMsg::Choose(Channel::Main, slot, id.into())));
    assert_eq!(a.space_number(Channel::Main, slot), n);
    assert_eq!(a.projects.meta.spaces.get(&n.to_string()).map(|r| r.id.as_str()), Some(id));
    assert!(a.spaces.loaded.get(&n).is_some_and(Result::is_ok), "loaded");
    assert!(soundcraft_dsp::plugins::space::is_published(n), "handed to the effect");
    assert_eq!(a.space_label(n).0, "tiny room");
    a.studio.undo().unwrap();
    assert_eq!(a.space_number(Channel::Main, slot), DEFAULT_SPACE);
    // The credits name it as the user's own, with what was done to it.
    let lines = crate::spaces::credits(a.space_entry(n).unwrap(), a.spaces.loaded.get(&n).and_then(|r| r.as_ref().ok()));
    assert!(lines.iter().any(|l| l == "your own file"));
}

#[test]
fn a_space_the_project_names_but_that_is_not_here_is_missing_by_name() {
    let (mut a, _dir) = app_with_spaces();
    let n = crate::spaces::number_for("user:gone.wav");
    let mut names = a.projects.meta.spaces.clone();
    names.insert(n.to_string(), crate::spaces::SpaceRef { id: "user:gone.wav".into(), name: "gone".into() });
    a.projects.set_spaces(names);
    assert_eq!(a.space_label(n), ("gone".to_string(), true));
    a.want_space(n);
    assert!(!a.spaces.loaded.contains_key(&n), "nothing to load");
}

#[test]
fn custom_copies_the_file_in_and_plays_it_and_a_drop_on_the_open_chooser_does_too() {
    let (mut a, dir) = app_with_spaces();
    let slot = add_space(&mut a);
    let src = dir.join("elsewhere").join("cave.wav");
    write_wav(&src, &[vec![0.0; 100], vec![0.5; 100]], 44_100).unwrap();
    let _ = a.update(Message::Space(SpaceMsg::Picked(Channel::Main, slot, Some(src.clone()))));
    assert!(dir.join(crate::spaces::SPACES_DIR).join("cave.wav").is_file(), "a copy");
    assert_eq!(a.space_number(Channel::Main, slot), crate::spaces::number_for("user:cave.wav"));
    // A drop while the chooser is open: the same, under a free name.
    let _ = a.update(Message::Toggle(Popup::Space(Channel::Main, slot)));
    assert!(a.space_drop(src).is_some());
    assert_eq!(a.space_number(Channel::Main, slot), crate::spaces::number_for("user:cave 2.wav"));
    assert_eq!(a.view.popup, None);
    // Not while it is closed.
    assert!(a.space_drop(dir.join("elsewhere").join("cave.wav")).is_none());
}

#[test]
fn the_pad_moves_size_and_decay_in_one_step_on_an_aux_too() {
    let (mut a, _dir) = app_with_spaces();
    let slot = add_space(&mut a);
    let _ = a.update(Message::Mix(MixMsg::Space(Channel::Main, slot, XyInput::Begin(Some((0.8, 0.2))))));
    let _ = a.update(Message::Mix(MixMsg::Space(Channel::Main, slot, XyInput::End)));
    let v = |a: &Tangents, ch, id| a.studio.fx_param(ch, slot, id).unwrap();
    assert!((v(&a, Channel::Main, SPACE_PAD[0]) - 0.8).abs() < 1e-6 && (v(&a, Channel::Main, SPACE_PAD[1]) - 0.2).abs() < 1e-6);
    a.studio.undo().unwrap();
    assert_eq!((v(&a, Channel::Main, "size"), v(&a, Channel::Main, "decay")), (0.5, 0.5), "one step");
    // On an aux return (shown in the main tab): fully wet, and its own pad.
    let _ = a.update(Message::Mix(MixMsg::SetAux(0, SPACE.into())));
    assert_eq!(a.studio.fx_param(Channel::Aux(0), 0, "mix"), Some(100.0));
    let _ = a.update(Message::Mix(MixMsg::Space(Channel::Aux(0), 0, XyInput::Begin(Some((0.1, 0.9))))));
    let _ = a.update(Message::Mix(MixMsg::Space(Channel::Aux(0), 0, XyInput::End)));
    assert!((a.studio.fx_param(Channel::Aux(0), 0, "size").unwrap() - 0.1).abs() < 1e-6);
}

#[test]
fn every_parameter_but_the_space_number_is_a_lane_and_a_matrix_target() {
    let params = crate::app::matrix::plugin_params(SPACE);
    let ids: Vec<&str> = params.iter().map(|p| p.id).collect();
    assert_eq!(ids, ["size", "decay", "length", "pre_delay", "low_cut", "high_cut", "width", "mix"]);
}

/// The left channel of the live transport for `frames`, in device-sized blocks.
fn live(s: &Studio, frames: usize) -> Vec<f32> {
    let (player, mut driver) = Player::driven(s.engine.session_arc());
    let (a, b) = s.loop_range();
    player.play(a, None, Some(Range::new(a, b)));
    let mut out = Vec::new();
    while out.len() < frames {
        let x = driver.render(256);
        out.extend(x.chunks(2).map(|f| f[0]));
        // The driver runs far faster than the clock: the worker's first build (a few
        // milliseconds) is given that time here, as a device's block would.
        if out.len() == 256 {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    out.truncate(frames);
    out
}

#[test]
fn a_bounce_sounds_as_the_live_transport_through_tg_space_on_main() {
    let mut s = Studio::new().unwrap();
    crate::demo::fill(&mut s).unwrap();
    let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, SPACE)).unwrap();
    // The small room (its tail under a second): what the bounce's pre-roll rings into it has
    // died away after that.
    let small = generated(1).unwrap();
    s.action("space", |s, k| {
        s.set_fx_param(k, Channel::Main, slot, "space", small.number as f32)?;
        s.set_fx_param(k, Channel::Main, slot, "mix", 50.0)?;
        s.set_fx_param(k, Channel::Main, slot, "pre_delay", 20.0)
    })
    .unwrap();
    let (a, b) = s.loop_range();
    let frames = usize::try_from(b - a).unwrap().min(96_000);
    let bounced = soundcraft_mix::render_range(s.engine.session(), Range::new(a, a + frames as i64), 1024);
    let heard = live(&s, frames);
    let from = 60_000.min(frames / 2);
    let diff = (from..frames).map(|i| (heard[i] - bounced[0][i]).abs()).fold(0.0f32, f32::max);
    let peak = bounced[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.05, "it sounds ({peak})");
    assert!(diff < 1e-4, "bounce = live: {diff}");
}
