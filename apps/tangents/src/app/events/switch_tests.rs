//! Switches played by hand and kept in the lane: a drum row's mute and tg-plate's materials.
//! Each is kept at its time, looped, made into its automation, and heard so: played live and in
//! the mixdown alike.

use super::tests::{at, pick_loop, rig, takes};
use super::*;
use crate::app::bind::{BoundEvent, BoundInput};
use crate::app::contraption::{ConMsg, Seat};
use crate::app::inst_switch::{InstMsg, Pos};
use crate::app::matrix::tests::{max_diff, rms};
use crate::app::mixer::MixMsg;
use crate::model::drums::{DRUM_SAMPLER, DRUM_SYNTH};
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use soundcraft_engine::model::TrackId;
use soundcraft_playback::Player;
use soundcraft_time::Range;

const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;
/// The closed hat: short, so a beat left out is silent.
const HAT: usize = 7;
const KICK: usize = 0;

/// The arrangement's first `beats` beats as the player plays them.
fn live(a: &Tangents, beats: f64) -> Vec<f32> {
    let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
    player.set_note_mutes(a.studio.note_mutes());
    if let Some(m) = &a.studio.engine.modulation {
        player.set_modulation(Arc::clone(m));
    }
    let (s, e) = a.studio.loop_range();
    player.play(s, None, Some(Range::new(s, e)));
    let frames = (beats * a.samples_per_beat()) as usize;
    let mut out = Vec::new();
    while out.len() < frames {
        out.extend(driver.render(512).chunks(2).map(|f| f[0]));
    }
    out.truncate(frames);
    out
}

/// The mixdown's first `beats` beats.
fn mixdown(a: &mut Tangents, beats: f64) -> Vec<f32> {
    let dir = crate::tempdir::TempDir::new("tangents-switches");
    let f = dir.join("mix.wav");
    a.studio.bounce(&f).unwrap();
    let (ch, _) = crate::recording::read_wav(&f).unwrap();
    ch[0][..(beats * a.samples_per_beat()) as usize].to_vec()
}

/// Which beats of `x` sound.
fn heard(a: &Tangents, x: &[f32]) -> Vec<bool> {
    let n = a.samples_per_beat() as usize;
    x.chunks(n).map(|b| rms(&b[..n / 2]) > 1e-4).collect()
}

/// Which of the mixdown's first `beats` beats sound.
fn mixed(a: &mut Tangents, beats: f64) -> Vec<bool> {
    let x = mixdown(a, beats);
    heard(a, &x)
}

/// Hits of `row` on every beat of drum track `t`, on instrument `kit`, and nothing else heard.
fn beats_of(a: &mut Tangents, t: TrackId, kit: &str, row: usize) {
    a.studio.action("kit", |s, k| s.set_drum_instrument(k, kit)).unwrap();
    let old: Vec<(usize, i64)> = a.studio.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
    a.studio.action("clear", |s, k| s.delete_drum_hits(k, t, &old)).unwrap();
    let hits: Vec<_> = (0..a.studio.bars() * 4).map(|b| (row, b * Q, 120, 110, 0)).collect();
    a.studio.action("hits", |s, k| s.add_drum_hits(k, t, &hits)).unwrap();
    let synth = a.studio.synth;
    a.studio.action("quiet", |s, k| s.set_mute(k, synth, true)).unwrap();
    a.apply_matrix();
}

fn mute_of(t: TrackId, row: usize) -> Target {
    Target { track: t.0, what: What::RowMute { row: row as u8 } }
}

/// The kinds of the curves kept.
fn kept(a: &Tangents) -> Vec<Target> {
    a.events.mem.controls.curves.iter().map(|c| c.key[0].clone()).collect()
}

/// The hat muted from song beat 5.5 to 7.5 by its name in the grid, and beats 4 … 8 looped.
fn hat_muted_and_looped(a: &mut Tangents, t: TrackId) {
    let name = Message::Drums(crate::ui::drums::DrumInput::Press { at: name_at(a, t, HAT), shift: false });
    for b in [5.5, 7.5] {
        at(a, b);
        let _ = a.update(Message::OnDrums(t.0, Box::new(name.clone())));
        let _ = a.update(Message::OnDrums(t.0, Box::new(Message::Drums(crate::ui::drums::DrumInput::Release))));
    }
    assert!(!a.studio.row_mutes_of(t)[HAT], "on and off again");
    at(a, 10.0);
    pick_loop(a, 4.0, 8.0);
}

/// The middle of row `row`'s name in track `t`'s grid.
fn name_at(a: &Tangents, t: TrackId, row: usize) -> iced::Point {
    let rows = a.drum_rows(t);
    let h = a.drum_row_h_of(t);
    let y = crate::model::drums::row_top_in(&rows, row, h).expect("shown") + h / 2.0;
    iced::Point::new(crate::model::drums::CHAIN_W + 6.0, y)
}

#[test]
fn a_row_muted_by_hand_is_kept_looped_and_automates_the_row_live_and_in_the_mixdown() {
    for kit in [DRUM_SAMPLER, DRUM_SYNTH] {
        let mut a = rig();
        let t = a.studio.base_drums;
        beats_of(&mut a, t, kit, HAT);
        assert_eq!(heard(&a, &live(&a, 8.0)), [true; 8], "{kit}: a hit a beat");
        hat_muted_and_looped(&mut a, t);
        assert_eq!(kept(&a), [mute_of(t, HAT)]);
        let c = &a.events.mem.controls.curves[0];
        assert_eq!([5.0, 6.0, 7.0, 7.9].map(|b| c.value_at(b)), [Some(0.0), Some(1.0), Some(1.0), Some(0.0)], "{kit}: at its time");
        assert!(a.events.body.curves.iter().any(|l| l.0 == Cat::Controls.index() && !l.1), "shown");
        assert!(a.matrix.preview.iter().any(|(x, _)| *x == mute_of(t, HAT)), "the loop is heard on it");
        let undo = a.studio.engine.undo_history().len();
        let _ = a.update(Message::Events(EventsMsg::Apply));
        assert_eq!(a.studio.engine.undo_history().len(), undo + 1, "one undo step");
        assert_eq!(takes(&a), [(4.0, vec![mute_of(t, HAT)])]);
        let want = [true, true, false, false, true, true, false, false];
        assert_eq!(heard(&a, &live(&a, 8.0)), want, "{kit}: live");
        assert_eq!(mixed(&mut a, 8.0), want, "{kit}: the mixdown");
        // It wins over the row's own mute, both ways; undone, the own one counts.
        a.set_row_mute(t, HAT, true);
        assert_eq!(heard(&a, &live(&a, 8.0)), want, "{kit}: its own mute waits, live");
        assert_eq!(mixed(&mut a, 8.0), want, "{kit}: and in the mixdown");
        let _ = a.update(Message::Undo);
        assert_eq!(heard(&a, &live(&a, 4.0)), [false; 4], "{kit}: undone, muted as set");
        assert_eq!(mixed(&mut a, 4.0), [false; 4]);
    }
}

#[test]
fn a_mute_that_steps_right_on_a_beat_has_that_beat_and_stays_on_its_row_in_another_kit() {
    let mut a = rig();
    let t = a.studio.base_drums;
    beats_of(&mut a, t, DRUM_SAMPLER, 2);
    for b in [5.0, 7.0] {
        at(&mut a, b);
        let _ = a.update(Message::ToggleRowMute(2));
    }
    at(&mut a, 10.0);
    pick_loop(&mut a, 4.0, 8.0);
    let _ = a.update(Message::Events(EventsMsg::Apply));
    let want = [true, false, false, true];
    assert_eq!(heard(&a, &live(&a, 4.0)), want);
    assert_eq!(mixed(&mut a, 4.0), want);
    // The rim is on another note there (and has no sound): the row's target follows.
    let _ = a.update(Message::SetInstrument(crate::app::Part::Drums, DRUM_SYNTH.into()));
    let pitch = a.studio.drum_map_of(t).note(2);
    assert_eq!(a.studio.driven_mutes(t), 1u128 << pitch);
}

#[test]
fn a_mute_tied_to_a_part_lets_the_rows_own_mute_count_elsewhere() {
    let mut a = rig();
    let t = a.studio.base_drums;
    beats_of(&mut a, t, DRUM_SAMPLER, HAT);
    hat_muted_and_looped(&mut a, t);
    let takes = a.events_loop_takes(a.events.region.unwrap(), Cat::Controls).0;
    a.put_loop_takes("tied", takes, &[7]);
    a.events_msg(EventsMsg::Clear);
    assert_eq!(heard(&a, &live(&a, 4.0)), [true; 4], "no part plays: as set");
    a.set_row_mute(t, HAT, true);
    assert_eq!(heard(&a, &live(&a, 4.0)), [false; 4], "muted by hand");
    assert_eq!(mixed(&mut a, 4.0), [false; 4]);
}

#[test]
fn a_mute_is_kept_from_the_keys_the_grid_and_the_pads_dot_and_a_category_off_keeps_none() {
    let mut a = rig();
    let t = a.studio.base_drums;
    at(&mut a, 4.0);
    let _ = a.update(Message::ToggleRowMute(KICK));
    assert_eq!(kept(&a), [mute_of(t, KICK)]);
    // The pad's dot, as the panel sends it.
    let dot = Message::Bound(Box::new(BoundEvent {
        axes: vec![vec![mute_of(t, 1)]],
        input: BoundInput::Pick(1),
        host: None,
        apply: Some(Box::new(Message::Mix(MixMsg::RowMute(t.0, 1, true)))),
    }));
    let _ = a.update(dot);
    assert_eq!(kept(&a), [mute_of(t, KICK), mute_of(t, 1)]);
    assert!(a.studio.row_mutes_of(t)[KICK] && a.studio.row_mutes_of(t)[1]);
    let _ = a.update(Message::Events(EventsMsg::Toggle(Cat::Controls.index())));
    let _ = a.update(Message::ToggleRowMute(3));
    assert!(kept(&a).is_empty() && a.studio.row_mutes_of(t)[3]);
}

// ---- tg-plate's materials -----------------------------------------------------------------

/// tg-plate on the synth, a note a beat, nothing else heard; it plays as the track's instrument
/// or (`insert`) as an effect after tg-synth.
fn plate(insert: bool) -> (Tangents, Seat) {
    let mut a = rig();
    let ch = Channel::Inst(0);
    let _ = a.update(Message::Mix(MixMsg::Tab(ch)));
    let slot = if insert {
        let _ = a.update(Message::Mix(MixMsg::AddFx(soundcraft_dsp::plugins::plate::PLATE_ID.into())));
        a.studio.effects(ch).last().map(|f| f.slot)
    } else {
        let _ = a.update(Message::Inst(InstMsg::Pick(a.studio.synth.0, Pos::Plate)));
        None
    };
    crate::app::matrix::tests::content(&mut a);
    let drums = a.studio.base_drums;
    a.studio.action("quiet", |s, k| s.set_mute(k, drums, true)).unwrap();
    let seat = Seat { ch, slot };
    // What is heard of an exciter's head as an effect is what strikes it: the synth's own notes.
    if insert {
        let own = a.studio.synth.0 as f32;
        let _ = a.update(Message::Contraption(ConMsg::Choose(seat, "source", own)));
    }
    (a, seat)
}

fn param(a: &Tangents, seat: Seat, id: &str) -> Target {
    let slot = match seat.slot {
        None => Slot::Instrument,
        Some(s) => Slot::Insert { slot: s as u8, plugin: soundcraft_dsp::plugins::plate::PLATE_ID.into() },
    };
    Target { track: a.studio.synth.0, what: What::Param { slot, param: id.into() } }
}

#[test]
fn a_plates_materials_switched_by_hand_are_kept_looped_and_change_live_and_in_the_mixdown() {
    for (insert, id) in [(false, "material"), (false, "exciter1_material"), (true, "material")] {
        let what = format!("{id}, insert {insert}");
        let (mut a, seat) = plate(insert);
        let set = |a: &Tangents| a.con_value(seat, a.con_info(seat).unwrap(), id);
        let first = set(&a);
        let still = (live(&a, 4.0), mixdown(&mut a, 4.0));
        // The pad's d-pad (or its stick) at beat 6, the panel's switch at 8.
        at(&mut a, 6.0);
        let _ = a.update(Message::Contraption(ConMsg::PadNext(seat, id, true)));
        let second = set(&a);
        assert_ne!(first, second, "{what}: the next one");
        at(&mut a, 8.0);
        let pick = BoundEvent {
            axes: a.con_axes(seat, &[id]),
            input: BoundInput::Pick(first as usize),
            host: None,
            apply: Some(Box::new(seat.pick(id, first as usize))),
        };
        let _ = a.update(Message::Bound(Box::new(pick)));
        assert_eq!(set(&a), first);
        at(&mut a, 10.0);
        let t = param(&a, seat, id);
        assert_eq!(kept(&a), std::slice::from_ref(&t), "{what}: kept");
        assert!(a.events.body.curves.iter().any(|l| l.0 == Cat::Controls.index() && !l.1), "{what}: shown");
        // (The lane's own beats ran on from the notes' laying: song beat 4 is not its fourth.)
        let ahead = a.events_beat() - 10.0;
        pick_loop(&mut a, ahead + 4.0, ahead + 8.0);
        let _ = a.update(Message::Events(EventsMsg::Apply));
        assert_eq!(takes(&a), [(4.0, vec![t.clone()])], "{what}: its automation");
        // In whole steps: the first material for two beats, then the second.
        let table = a.matrix.table.clone().unwrap();
        let mut now = Vec::new();
        let pass = a.loop_beats();
        let steps = [0.5, 1.9, 2.1, 3.5, 4.5].map(|b| {
            table.evaluate(b / pass, &mut now);
            now[0]
        });
        assert_eq!(steps, [first, first, second, second, first], "{what}");
        // Heard: as before up to the step (from where the ear is the same), another sound from it.
        let n = (2.0 * a.samples_per_beat()) as usize;
        for (how, was, is) in [("live", &still.0, live(&a, 4.0)), ("mixdown", &still.1, mixdown(&mut a, 4.0))] {
            assert!(rms(was) > 1e-4, "{what}, {how}: it plays");
            let before = max_diff(&was[..n - 512], &is[..n - 512]);
            let after = max_diff(&was[n + 512..], &is[n + 512..]);
            assert!(before < 1e-5 && after > 1e-3, "{what}, {how}: {before} before the step, {after} after");
        }
    }
}
