use super::{Rate, lines, rate};
use crate::app::roll::tests_support::app;
use crate::app::roll_tracks::RollMsg;
use crate::app::{Message, Tangents};
use crate::model::grid::Grid;
use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
use soundcraft_playback::repeat::RepeatGrid;

const SIXTEENTH: Grid = Grid { den: 16, triplet: false };
const BAR: i64 = 3840;

fn event(code: Code, down: bool, modifiers: Modifiers) -> keyboard::Event {
    // Alt composes other characters: only the key's place counts.
    let k = Key::Character("å".into());
    let physical_key = Physical::Code(code);
    if down {
        let modified_key = k.clone();
        keyboard::Event::KeyPressed { key: k, modified_key, physical_key, location: Location::Standard, modifiers, text: None, repeat: false }
    } else {
        keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key, location: Location::Standard, modifiers }
    }
}

fn key(a: &mut Tangents, code: Code, down: bool, m: Modifiers) {
    let _ = a.update(Message::Key(event(code, down, m)));
}

fn mods(a: &mut Tangents, m: Modifiers) {
    let _ = a.update(Message::Key(keyboard::Event::ModifiersChanged(m)));
}

/// A piano roll instrument edited, on the project's grid of sixteenths, the keyboard on.
fn playing() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks()[0].track;
    let _ = a.update(Message::OnRoll(t.0, RollMsg::Keys));
    assert!(a.rolls_ui.keys.on);
    assert_eq!(a.grid_of(t), SIXTEENTH);
    a
}

/// Strikes a bar now (None: nothing repeats), and the pitches repeating.
fn now(a: &Tangents) -> (Option<u32>, Vec<u8>) {
    let r = a.audition.repeat();
    (r.grid().map(|g| g.n / 4), r.held().iter().map(|k| k.1).collect())
}

fn sounding(a: &Tangents) -> usize {
    a.audition.held().pitches(|_, _| true).len()
}

#[test]
fn each_modifier_and_their_mixes_have_their_rate() {
    let n = |g: Grid, m: Modifiers| lines(g, BAR, rate(m).unwrap()).unwrap();
    let (alt, ctrl, shift) = (Modifiers::ALT, Modifiers::CTRL, Modifiers::SHIFT);
    let bar = |g, m| f64::from(n(g, m).n) / 4.0;
    let all = [alt, ctrl, shift, ctrl | shift, alt | shift, alt | ctrl, alt | ctrl | shift];
    let of = |g: Grid| all.map(|m| bar(g, m));
    assert_eq!(of(SIXTEENTH), [16.0, 8.0, 24.0, 12.0, 24.0, 8.0, 12.0], "sixteenths");
    assert_eq!(of(Grid { den: 8, triplet: false }), [8.0, 4.0, 12.0, 6.0, 12.0, 4.0, 6.0], "eighths");
    assert_eq!(of(Grid { den: 16, triplet: true }), [24.0, 12.0, 24.0, 12.0, 24.0, 12.0, 12.0], "triplets are triplets already");
    assert_eq!(of(Grid { den: 1, triplet: false })[..4], [1.0, 0.5, 1.5, 0.75], "whole notes: half is every other bar");
    assert_eq!(rate(Modifiers::empty()), None);
    assert_eq!(rate(Modifiers::LOGO | shift), None, "cmd's shortcuts repeat nothing");
    assert_eq!(rate(ctrl | shift), Some(Rate { half: true, triplet: true }));
}

#[test]
fn the_strikes_are_on_the_grids_own_lines() {
    for den in [1, 3, 7, 16, 67] {
        let g = Grid { den, triplet: false };
        let r: RepeatGrid = lines(g, BAR, rate(Modifiers::ALT).unwrap()).unwrap();
        let steps = g.steps_in(BAR);
        assert!((-5..200).all(|k| r.at(k) == steps.at(k)), "1/{den}");
    }
}

#[test]
fn a_modifier_repeats_what_is_held_and_ends_with_it_or_with_the_key() {
    let mut a = playing();
    // The note first: struck as ever; then alt.
    key(&mut a, Code::KeyA, true, Modifiers::empty());
    assert_eq!(now(&a), (None, vec![]));
    mods(&mut a, Modifiers::ALT);
    assert_eq!(now(&a), (Some(16), vec![48]));
    // Another key joins; the rate follows the modifiers.
    key(&mut a, Code::KeyD, true, Modifiers::ALT);
    assert_eq!(now(&a), (Some(16), vec![48, a.rolls_ui.keys.held()[1]]));
    mods(&mut a, Modifiers::CTRL);
    assert_eq!(now(&a).0, Some(8));
    mods(&mut a, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(now(&a).0, Some(12));
    mods(&mut a, Modifiers::SHIFT);
    assert_eq!(now(&a).0, Some(24));
    // The modifier let go: silent, the keys still down.
    mods(&mut a, Modifiers::empty());
    assert_eq!((now(&a), sounding(&a), a.rolls_ui.keys.held().len()), ((None, vec![]), 0, 2));
    // And on again.
    mods(&mut a, Modifiers::ALT);
    assert_eq!(now(&a).1.len(), 2);
    key(&mut a, Code::KeyA, false, Modifiers::ALT);
    assert_eq!(now(&a).1.len(), 1);
    key(&mut a, Code::KeyD, false, Modifiers::ALT);
    assert_eq!((now(&a), sounding(&a)), ((None, vec![]), 0));
}

#[test]
fn focus_lost_and_caps_lock_off_stop_it() {
    let mut a = playing();
    for way in 0..3 {
        key(&mut a, Code::KeyA, true, Modifiers::ALT);
        key(&mut a, Code::KeyQ, true, Modifiers::ALT);
        assert_eq!((now(&a).1.len(), sounding(&a)), (2, 2), "way {way}: alt first");
        match way {
            0 => drop(a.update(Message::Focus(false))),
            1 => a.press_note_input(),
            _ => a.release_computer_keys(),
        }
        assert_eq!((now(&a), sounding(&a)), ((None, vec![]), 0), "way {way}");
        if !a.rolls_ui.keys.on {
            a.press_note_input();
        }
    }
}

#[test]
fn two_keys_on_one_note_repeat_it_once_until_both_are_let_go() {
    let mut a = playing();
    key(&mut a, Code::KeyK, true, Modifiers::ALT);
    key(&mut a, Code::KeyQ, true, Modifiers::ALT);
    let n = a.rolls_ui.keys.held();
    assert_eq!(n[0], n[1], "seven notes on is the row above");
    assert_eq!(now(&a).1, [n[0]]);
    key(&mut a, Code::KeyK, false, Modifiers::ALT);
    assert_eq!(now(&a).1, [n[0]]);
    key(&mut a, Code::KeyQ, false, Modifiers::ALT);
    assert_eq!(now(&a), (None, vec![]));
}

#[test]
fn the_velocity_and_the_grid_set_meanwhile_are_followed() {
    let mut a = playing();
    key(&mut a, Code::KeyA, true, Modifiers::ALT);
    assert_eq!(a.audition.repeat().held()[0].2, 100);
    // The arrows stay the keyboard's, the modifier held.
    key(&mut a, Code::ArrowRight, true, Modifiers::ALT);
    assert_eq!((a.rolls_ui.keys.feel.velocity, a.audition.repeat().held()[0].2), (108, 108));
    key(&mut a, Code::ArrowUp, true, Modifiers::ALT);
    assert_eq!((a.rolls_ui.keys.feel.octave, now(&a).1), (1, vec![48]), "a held note keeps its pitch");
    let _ = a.update(Message::SetGrid(Grid { den: 8, triplet: false }));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(now(&a).0, Some(8));
}

#[test]
fn no_shortcut_acts_while_a_note_repeats_and_all_do_without_one() {
    let mut a = playing();
    let field = |a: &Tangents| format!("{:?} {:?} {:?}", a.studio.row_mutes_of(a.studio.base_drums), a.view.popup, a.view.tool);
    let shot = |a: &Tangents| (field(a), a.studio.engine.undo_history().len(), a.projects.meta.chords.pick.clone());
    key(&mut a, Code::KeyA, true, Modifiers::empty());
    let before = shot(&a);
    for m in [Modifiers::ALT, Modifiers::CTRL, Modifiers::SHIFT, Modifiers::CTRL | Modifiers::SHIFT] {
        for c in [Code::Digit1, Code::Digit2, Code::Backquote, Code::Tab, Code::Backspace] {
            let _ = a.update(Message::Key(event(c, true, m)));
            assert!(a.repeat_press(&event(c, true, m)).is_some(), "{m:?} {c:?} is taken");
        }
    }
    assert_eq!(shot(&a), before);
    // Space still starts and stops; cmd's shortcuts are cmd's.
    let space = keyboard::Event::KeyPressed {
        key: Key::Named(keyboard::key::Named::Space),
        modified_key: Key::Named(keyboard::key::Named::Space),
        physical_key: Physical::Code(Code::Space),
        location: Location::Standard,
        modifiers: Modifiers::ALT,
        text: None,
        repeat: false,
    };
    assert!(a.repeat_press(&space).is_none());
    assert!(a.repeat_press(&event(Code::KeyZ, true, Modifiers::LOGO | Modifiers::SHIFT)).is_none());
    // Without a note key down they are shortcuts as before.
    key(&mut a, Code::KeyA, false, Modifiers::empty());
    for (c, m) in [(Code::Digit1, Modifiers::ALT), (Code::Digit1, Modifiers::SHIFT), (Code::Tab, Modifiers::CTRL), (Code::ArrowLeft, Modifiers::ALT)]
    {
        assert!(a.repeat_press(&event(c, true, m)).is_none(), "{m:?} {c:?}");
        assert!(a.computer_key(&event(c, true, m)).is_none(), "{m:?} {c:?}");
    }
    key(&mut a, Code::Digit1, true, Modifiers::SHIFT);
    assert_ne!(shot(&a).2, before.2, "shift 1: the first chord");
}

// ---- the strikes kept ---------------------------------------------------------------------------

use crate::state::{CanvasTool, Editor};
use soundcraft_playback::Driver;

/// Device buffers, the app ticking along.
fn sound(a: &mut Tangents, d: &mut Driver, frames: usize) {
    for _ in 0..frames.div_ceil(512) {
        d.render(512);
        let _ = a.update(Message::Tick(std::time::Instant::now()));
    }
}

/// The events lane's notes: start, length (beats; none while held), pitch, velocity.
fn lane(a: &Tangents) -> Vec<(f64, Option<f64>, u8, u8)> {
    a.events.mem.notes.ring.iter().map(|s| (s.at, s.v.len, s.v.pitch, s.v.vel)).collect()
}

/// (The song's place is read in whole ticks, 1/960 beat.)
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 2.5e-3
}

#[test]
fn the_events_lane_keeps_each_strike_where_and_as_long_as_it_sounds() {
    let (mut a, mut d) = crate::app::devices::driven(playing);
    a.player.play(0, None, None);
    sound(&mut a, &mut d, 1024);
    key(&mut a, Code::KeyA, true, Modifiers::ALT);
    assert!(lane(&a).is_empty(), "the held key is no note itself");
    // A beat and a bit: five lines, a sixteenth apart, half a step each.
    sound(&mut a, &mut d, 33_000);
    key(&mut a, Code::KeyA, false, Modifiers::ALT);
    sound(&mut a, &mut d, 12_000);
    let got = lane(&a);
    assert_eq!(got.len(), 5, "{got:?}");
    assert!(got.iter().all(|n| (n.2, n.3) == (48, 100) && n.1.is_some_and(|l| near(l, 0.125))), "{got:?}");
    assert!(got.windows(2).all(|w| near(w[1].0 - w[0].0, 0.25)), "{got:?}");
    let song: Vec<f64> = a.events.mem.notes.ring.iter().filter_map(|s| s.v.song).collect();
    assert!(song.iter().enumerate().all(|(i, s)| near(*s, 0.25 * (i + 1) as f64)), "on the song's lines: {song:?}");
    // Pressed plain, then repeating: the plain note ends at the first strike.
    a.events.mem.notes.ring.clear();
    key(&mut a, Code::KeyS, true, Modifiers::empty());
    sound(&mut a, &mut d, 1024);
    mods(&mut a, Modifiers::ALT);
    sound(&mut a, &mut d, 7000);
    key(&mut a, Code::KeyS, false, Modifiers::ALT);
    sound(&mut a, &mut d, 1024);
    let got = lane(&a);
    assert!(got.len() >= 2 && got.iter().all(|n| n.1.is_some()), "{got:?}");
    assert!((got[0].0 + got[0].1.unwrap() - got[1].0).abs() < 0.05, "{got:?}");
}

#[test]
fn stopped_the_strikes_are_as_far_apart_as_they_sound() {
    let (mut a, mut d) = crate::app::devices::driven(playing);
    key(&mut a, Code::KeyA, true, Modifiers::ALT);
    sound(&mut a, &mut d, 14_000);
    assert!(lane(&a).len() <= 2, "what is not heard yet waits");
    assert!(a.busy_reasons().contains(&"note repeat"));
    std::thread::sleep(std::time::Duration::from_millis(350));
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    key(&mut a, Code::KeyA, false, Modifiers::ALT);
    sound(&mut a, &mut d, 512);
    let got = lane(&a);
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got.windows(2).all(|w| (w[1].0 - w[0].0 - 0.25).abs() < 0.02), "{got:?}");
    assert!(!a.busy_reasons().contains(&"note repeat"));
}

/// The canvas in front (two bars), playing from its start, note input on.
fn canvas() -> (Tangents, Driver) {
    let (mut a, d) = crate::app::devices::driven(app);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    a.press_note_input();
    a.player.play(0, None, Some(soundcraft_time::Range::new(0, a.studio.loop_range().1)));
    (a, d)
}

/// A level line from beat `t0` to `t1` drawn with the line tool, a note per grid step.
fn drawn(a: &mut Tangents, pitch: u8, t0: f64, t1: f64, grid: Option<&str>) -> crate::model::shapes::Shape {
    use crate::model::shapes::{Anchor, Pt, Shape};
    a.view.draw_aids.line.per_step = true;
    a.view.draw_aids.line.grid = grid.map(Into::into);
    let tick = |t: f64| (t * 960.0).round() / 960.0;
    let y = crate::model::margin_play::degree_for(&a.inst_scale(a.studio.active), pitch);
    a.stamped(Shape::new(a.studio.active, vec![Anchor::corner(Pt::new(tick(t0), y)), Anchor::corner(Pt::new(tick(t1), y))]), CanvasTool::Line)
}

#[test]
fn a_repeated_key_is_suggested_on_the_canvas_as_the_line_one_would_draw() {
    // The track's own grid; triplets of it, which the shape carries.
    for (m, grid, step) in [(Modifiers::ALT, None, 0.25), (Modifiers::SHIFT, Some("1/16t"), 1.0 / 6.0)] {
        let (mut a, mut d) = canvas();
        sound(&mut a, &mut d, 1024);
        key(&mut a, Code::KeyA, true, m);
        sound(&mut a, &mut d, 23_000);
        assert!(a.strip_tab() && a.canvas.shapes.is_empty(), "held: tab waits");
        key(&mut a, Code::KeyA, false, m);
        mods(&mut a, Modifiers::empty());
        sound(&mut a, &mut d, 2048);
        let strikes = a.events.mem.notes.ring.len() as f64;
        let want = drawn(&mut a, 48, step, step * (strikes + 1.0), grid);
        let (ghost, _) = a.strip_ghost();
        assert_eq!(ghost.len(), 1, "{ghost:?}");
        assert!(ghost[0].per_step && near(ghost[0].anchors[0].at.t, want.anchors[0].at.t), "{ghost:?} {want:?}");
        let _ = a.update(Message::AutoTab);
        assert_eq!(a.canvas.shapes, [want], "as drawn");
        assert_eq!(a.studio.rendered().len(), strikes as usize, "a note a strike");
    }
}

#[test]
fn a_chord_repeats_on_a_shape_each_and_a_repeat_round_the_loop_is_in_both_rounds() {
    let (mut a, mut d) = canvas();
    // Eight beats at 120 bpm.
    sound(&mut a, &mut d, 192_000 - 13_000);
    for c in [Code::KeyA, Code::KeyD] {
        key(&mut a, c, true, Modifiers::ALT);
    }
    sound(&mut a, &mut d, 13_000 + 7000);
    for c in [Code::KeyA, Code::KeyD] {
        key(&mut a, c, false, Modifiers::ALT);
    }
    sound(&mut a, &mut d, 1024);
    assert_eq!(a.strip_kept(), 1);
    let ends = |s: &[crate::model::shapes::Shape]| s.iter().map(|s| (s.anchors[0].at.t, s.anchors[1].at.t)).collect::<Vec<_>>();
    let (ghost, _) = a.strip_ghost();
    assert_eq!(ends(&ghost), [(0.0, 0.5); 2], "{ghost:?}");
    a.strip_step(-1);
    let (ghost, past) = a.strip_ghost();
    assert!(past);
    assert_eq!(ends(&ghost), [(7.5, 8.0); 2], "{ghost:?}");
}
