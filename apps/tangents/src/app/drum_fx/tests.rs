use super::*;
use crate::app::roll::tests_support::app;
use crate::drum_fx::has;
use crate::model::drums::{CHAIN_W, DRUM_SYNTH, DRUM_SYNTH_MAP, GM_MAP, row_top_in};
use crate::model::matrix::{Slot, What};
use crate::ui::drums::DrumInput;
use iced::Point;
use soundcraft_engine::model::Insert;

const CH: Channel = Channel::Drums;

fn mix(a: &mut Tangents, m: MixMsg) {
    let _ = a.update(Message::Mix(m));
}

/// An app on the drums' inspector, their chains empty.
fn drums() -> (Tangents, TrackId) {
    let mut a = app();
    mix(&mut a, MixMsg::Tab(CH));
    while let Some(f) = a.studio.effects(CH).first() {
        let slot = f.slot;
        mix(&mut a, MixMsg::RemoveFx(slot));
    }
    let t = a.studio.base_drums;
    (a, t)
}

fn add(a: &mut Tangents, b: bool, plugin: &str) {
    mix(a, MixMsg::ShowChain(CH, b));
    mix(a, MixMsg::AddFx(plugin.into()));
}

fn chain(a: &Tangents, b: bool) -> Vec<String> {
    a.studio.chain(CH, b).into_iter().map(|f| f.plugin).collect()
}

fn slot(a: &Tangents, b: bool, plugin: &str) -> usize {
    a.studio.chain(CH, b).iter().find(|f| f.plugin == plugin).unwrap().slot
}

/// A press on the a/b mark of `row`.
fn press_mark(a: &mut Tangents, row: usize) {
    let (rows, h) = (a.drum_rows(a.studio.drums), a.drum_row_h_of(a.studio.drums));
    let at = Point::new(CHAIN_W / 2.0, row_top_in(&rows, row, h).unwrap() + h / 2.0);
    let _ = a.update(Message::Drums(DrumInput::Press { at, shift: false }));
    let _ = a.update(Message::Drums(DrumInput::Release));
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-drum-fx", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

/// The mixer sends each row where its mark says, for the notes of both the app's maps.
#[test]
fn a_rows_note_is_its_row_to_the_mixer() {
    use soundcraft_dsp::plugins::drums::pad_of;
    for (kit, map) in [("drum_sampler", GM_MAP), (DRUM_SYNTH, DRUM_SYNTH_MAP)] {
        for row in (0..ROWS.len()).filter(|r| map.sounds(*r)) {
            assert_eq!(pad_of(kit, map.note(row)), Some(row), "{kit} {}", ROWS[row]);
        }
    }
}

#[test]
fn the_chain_shown_is_the_one_added_to_ordered_and_emptied() {
    let (mut a, _) = drums();
    for (b, p) in [(false, "saturator"), (true, "phaser"), (false, "eq_1band"), (true, "tg-space")] {
        add(&mut a, b, p);
    }
    assert_eq!((chain(&a, false), chain(&a, true)), (vec!["saturator".into(), "eq_1band".into()], vec!["phaser".into(), "tg-space".to_string()]));
    // The first of a gone, its slot is free before b's: what b gets still goes to b's end.
    let first = slot(&a, false, "saturator");
    mix(&mut a, MixMsg::ShowChain(CH, false));
    mix(&mut a, MixMsg::RemoveFx(first));
    let space = slot(&a, true, "tg-space");
    a.view.fx_open = [space].into();
    let serial = a.studio.engine.stack_serials().0.len();
    add(&mut a, true, "saturator");
    assert_eq!(chain(&a, true), ["phaser", "tg-space", "saturator"]);
    assert_eq!(chain(&a, false), ["eq_1band"]);
    assert_eq!(a.view.fx_open, [slot(&a, true, "saturator")].into(), "the new one is open");
    assert_eq!(a.studio.engine.stack_serials().0.len(), serial + 1, "one undo step");
    // Its order, by a drag of the chain shown and by the menu (whichever shows).
    mix(&mut a, MixMsg::MoveFx(CH, 2, 0));
    assert_eq!((chain(&a, true)[0].as_str(), chain(&a, false).len()), ("saturator", 1));
    mix(&mut a, MixMsg::ShowChain(CH, false));
    let s = slot(&a, true, "saturator");
    mix(&mut a, MixMsg::NudgeFx(CH, s, false));
    assert_eq!(chain(&a, true), ["phaser", "saturator", "tg-space"]);
    let s = slot(&a, true, "phaser");
    mix(&mut a, MixMsg::NudgeFx(CH, s, true));
    assert_eq!(chain(&a, true)[0], "phaser", "already first of its chain");
}

#[test]
fn a_rows_mark_and_its_pad_move_it_one_undo_step_each() {
    let (mut a, t) = drums();
    press_mark(&mut a, 1);
    assert_eq!(a.studio.rows_b(t), 0b10);
    assert!(!a.studio.row_mutes_of(t)[1], "the name beside it is not pressed");
    a.view.pad = 7;
    mix(&mut a, MixMsg::PadChain(t.0, 7, true));
    assert_eq!(crate::drum_fx::names(a.studio.rows_b(t)), ["sd", "hh"]);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.rows_b(t), 0b10);
    press_mark(&mut a, 1);
    assert_eq!(a.studio.rows_b(t), 0);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.rows_b(t), 0, "back to before the first");
}

/// Kits, a plug-in and back, a copy of the track, a save: the rows and both chains stay.
#[test]
fn the_rows_and_both_chains_are_kept() {
    let (mut a, t) = drums();
    add(&mut a, false, "saturator");
    add(&mut a, true, "phaser");
    a.set_row_chain(t, 1, true);
    a.studio.action("hits", |s, k| s.add_drum_hits(k, t, &[(0, 0, 240, 110, 0), (1, 960, 240, 90, 0), (7, 480, 120, 60, 0)])).unwrap();
    let whole = |a: &Tangents, t: TrackId| {
        let ch = a.studio.drum_channel(t);
        let of = |b| a.studio.chain(ch, b).into_iter().map(|f| f.plugin).collect::<Vec<_>>();
        (a.studio.rows_b(t), of(false), of(true))
    };
    let want = (0b10, vec!["saturator".to_string()], vec!["phaser".to_string()]);
    let _ = a.update(Message::DrumKit(2.0));
    assert_eq!(whole(&a, t), want, "another kit");
    // A plug-in: chain b is not offered, nothing of it is lost.
    let own = a.studio.engine.session().track(t).unwrap().instrument.clone();
    a.studio.engine.session_mut().track_mut(t).unwrap().instrument = Some(Insert::new("clap:some.kit"));
    assert!(a.chain_marks(t).is_none() && !a.shows_chain_b(CH), "a shows");
    press_mark(&mut a, 3);
    assert!(a.studio.rows_b(t) == 0b10 && a.studio.row_mutes_of(t)[3], "no mark there: the name");
    let _ = a.update(Message::ToggleRowMute(3));
    a.studio.engine.session_mut().track_mut(t).unwrap().instrument = own;
    assert_eq!(whole(&a, t), want);
    // A copy, heard as its source.
    let _ = a.update(Message::OnDrums(t.0, Box::new(Message::DuplicateDrumTrack)));
    let copy = a.studio.drums;
    assert_ne!(copy, t);
    assert_eq!(whole(&a, copy), want);
    // Saved and opened again.
    let dir = crate::tempdir::TempDir::new("tangents-drum-fx-save");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    crate::app::scoped::Scoped::set_main(&mut a.studio, crate::studio::Studio::open(&path).unwrap());
    assert_eq!((whole(&a, t), whole(&a, copy)), (want.clone(), want));
}

/// Chain b's parameters are bound as chain a's: offered by name, each its own, moved on the
/// effect itself, by a lane too; what moves them follows it.
#[test]
fn an_effect_of_b_is_bound_and_automated_as_one_of_a() {
    let (mut a, t) = drums();
    a.studio.action("hits", |s, k| s.add_drum_hits(k, t, &[(0, 0, 240, 110, 0), (1, 1920, 240, 110, 0)])).unwrap();
    add(&mut a, false, "gain");
    add(&mut a, true, "phaser");
    add(&mut a, true, "gain");
    a.set_row_chain(t, 1, true);
    let (on_a, on_b) = (slot(&a, false, "gain"), slot(&a, true, "gain"));
    let axes = |a: &Tangents, slot| a.mix_axes(super::super::mixer::Target::Fx(CH, slot), "gain", CH)[0][0].clone();
    let (ta, tb) = (axes(&a, on_a), axes(&a, on_b));
    assert_ne!(ta, tb);
    assert!(a.resolve_target(&ta).is_ok() && a.resolve_target(&tb).is_ok());
    let (la, lb) = (a.target_label(&ta), a.target_label(&tb));
    assert!(la.contains("gain ·") && lb.contains("gain b ·"), "{la} / {lb}");
    // A lane on b's turns the snare down, not the kick.
    let open = bounce(&mut a);
    a.studio.action("lane", |s, k| s.write_fx_point(k, (CH, on_b), "gain", 0, -60.0, None)).unwrap();
    let shut = bounce(&mut a);
    let half = a.studio.samples_at(1920) as usize;
    assert_eq!(open[0][..half], shut[0][..half], "the kick on a");
    let _ = a.update(Message::ToggleRowMute(1));
    let kick = bounce(&mut a);
    let _ = a.update(Message::ToggleRowMute(1));
    let apart = |x: &[Vec<f32>]| x[0].iter().zip(&kick[0]).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max);
    assert!(apart(&open) > 0.05 && apart(&shut) < apart(&open) * 0.01, "the snare on b: {} {}", apart(&open), apart(&shut));
    // Moved up its chain: the lane, and a matrix row, go with it.
    a.edit_matrix("row", |m| {
        let c = m.add_curve();
        m.add_row(crate::model::matrix::Source::Curve { id: c }, vec![tb.clone()]);
    });
    mix(&mut a, MixMsg::NudgeFx(CH, on_b, true));
    let now = slot(&a, true, "gain");
    assert_ne!(now, on_b);
    assert!(a.studio.fx_automated(CH, now, "gain") && slot(&a, false, "gain") == on_a);
    let row = &a.projects.meta.matrix.rows[0].targets[0].target;
    assert!(matches!(&row.what, What::Param { slot: Slot::Insert { slot, .. }, .. } if usize::from(*slot) == now));
    assert!(has(a.studio.rows_b(t), 1));
}

/// Each chain's effects show their own readings.
#[test]
fn the_displays_read_their_own_chain() {
    let (mut a, t) = drums();
    a.studio.action("hits", |s, k| s.add_drum_hits(k, t, &[(0, 0, 240, 110, 0), (1, 0, 240, 110, 0)])).unwrap();
    add(&mut a, false, "tg-basics");
    add(&mut a, true, "tg-basics");
    a.set_row_chain(t, 1, true);
    let (player, mut driver) = soundcraft_playback::Player::driven(a.studio.engine.session_arc());
    let (from, to) = a.studio.loop_range();
    player.play(from, None, Some(soundcraft_time::Range::new(from, to)));
    let mut now = std::time::Instant::now();
    for _ in 0..20 {
        let _ = driver.render(512);
        now += std::time::Duration::from_millis(11);
        a.meters.tick(&player, now);
    }
    for b in [false, true] {
        let s = slot(&a, b, "tg-basics");
        assert_eq!(a.displays(CH, s).basics.get(&t).map(|r| r.0), Some(s), "chain b: {b}");
        assert_eq!(a.basics_sends(CH, s), !b, "only a's first feeds the auxes on its own path");
    }
}

/// The player, its second instance made off the audio thread, plays what a bounce writes.
#[test]
fn the_player_plays_a_split_kit_as_a_bounce_does() {
    let (mut a, t) = drums();
    a.studio
        .action("hits", |s, k| s.add_drum_hits(k, t, &[(0, 0, 240, 110, 0), (8, 240, 240, 100, 0), (7, 480, 240, 90, 0), (1, 960, 240, 110, 0)]))
        .unwrap();
    add(&mut a, false, "saturator");
    add(&mut a, true, "maximizer");
    a.set_row_chain(t, 1, true);
    a.set_row_chain(t, 7, true);
    let written = bounce(&mut a);
    let (player, mut driver) = soundcraft_playback::Player::driven(a.studio.engine.session_arc());
    let (from, to) = a.studio.loop_range();
    player.play(from, None, Some(soundcraft_time::Range::new(from, to)));
    let played: Vec<f32> = (0..60).flat_map(|_| driver.render(512).chunks(2).map(|f| f[0]).collect::<Vec<_>>()).collect();
    // (The limiter's latency: a bounce is put back on the timeline, the player is not.)
    let late = soundcraft_dsp::create("maximizer").unwrap().latency();
    let far = played[late..].iter().zip(&written[0]).map(|(p, w)| (p - w).abs()).fold(0.0, f32::max);
    assert!(written[0][..24_000].iter().any(|x| x.abs() > 0.05) && far < 1.0e-3, "apart by {far}");
}
