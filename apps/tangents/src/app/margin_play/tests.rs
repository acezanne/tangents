use super::*;
use crate::app::roll::tests_support::app;
use crate::model::notes::NoteKey;
use crate::state::Editor;
use crate::ui::canvas::CanvasInput;

/// A sixteenth, a quarter (ticks).
const S: i64 = 240;
const Q: i64 = 4 * S;

/// An app on the canvas (c minor, sixteenths, two bars), stopped.
fn canvas_app() -> Tangents {
    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let _ = a.update(Message::SetEditor(Editor::Canvas));
    let _ = a.update(Message::Canvas(CanvasInput::Resized(iced::Size::new(1000.0, 600.0))));
    a.studio.reset_history();
    a
}

fn strip(a: &mut Tangents, i: StripInput) {
    let _ = a.update(Message::Canvas(CanvasInput::Strip(i)));
}

fn press(a: &mut Tangents, d: f64) {
    strip(a, StripInput::Press { d, free: false });
}

fn glide(a: &mut Tangents, d: f64) {
    strip(a, StripInput::Move { d, free: false });
}

fn release(a: &mut Tangents) {
    strip(a, StripInput::Release);
}

/// The pitches sounding on the app's own port (the live path).
fn sounding(a: &Tangents) -> Vec<u8> {
    let port = a.audition.port();
    a.audition.held().pitches(|p, _| p == port)
}

/// Shown playing at `ticks` (a tick goes by).
fn at(a: &mut Tangents, ticks: i64) {
    a.shot_play = Some(ticks);
    let _ = a.update(Message::Tick(Instant::now()));
}

fn stop(a: &mut Tangents) {
    a.shot_play = None;
    let _ = a.update(Message::Tick(Instant::now()));
}

fn rendered(a: &Tangents) -> Vec<NoteKey> {
    a.studio.rendered().into_iter().map(|r| r.key).collect()
}

/// A phrase played while the arrangement plays: c3 from 0, a glide to eb3 at two sixteenths,
/// let go after a beat; f3 from beat 2 to beat 3.
fn phrase(a: &mut Tangents) {
    at(a, 0);
    at(a, 10);
    press(a, 0.1);
    at(a, 2 * S + 12);
    glide(a, 2.2);
    at(a, Q - 9);
    release(a);
    at(a, 2 * Q + 20);
    press(a, 3.0);
    at(a, 3 * Q + 30);
    release(a);
}

fn played() -> Vec<NoteKey> {
    vec![
        NoteKey { pitch: 48, start: 0, length: 2 * S },
        NoteKey { pitch: 51, start: 2 * S, length: 2 * S },
        NoteKey { pitch: 53, start: 2 * Q, length: Q },
    ]
}

#[test]
fn a_press_plays_the_line_on_the_live_path_a_drag_glides_shift_plays_the_semitone() {
    let mut a = canvas_app();
    // c minor: degree 0 is c3, 1 d3, 2 eb3.
    press(&mut a, 0.3);
    assert_eq!(sounding(&a), [48], "snapped to the line");
    assert_eq!(a.strip_held(), Some(48));
    glide(&mut a, 0.9);
    assert_eq!(sounding(&a), [50], "the next line: the new note on, the old off");
    glide(&mut a, 1.1);
    assert_eq!(sounding(&a), [50], "the same line: nothing new");
    glide(&mut a, 2.0);
    assert_eq!(sounding(&a), [51]);
    release(&mut a);
    assert!(sounding(&a).is_empty(), "let go: it ends");
    // With shift, the semitone between c3 and d3.
    strip(&mut a, StripInput::Press { d: 0.5, free: true });
    assert_eq!(sounding(&a), [49]);
    release(&mut a);
    // Stopped: only heard, no ghost, no round.
    assert!(a.strip_ghost().0.is_empty() && a.mplay.round.notes.is_empty() && a.mplay.kept.is_empty());
    assert!(!a.strip_tab(), "tab does what it did");
    assert!(!a.studio.engine.can_undo(), "no edit");
}

#[test]
fn every_kind_of_instrument_hears_the_strip_on_its_own_channel() {
    let mut a = canvas_app();
    a.add_instrument();
    let i = a.studio.active;
    assert_eq!(i, 1);
    let track = a.studio.instruments()[i].track;
    let channel = a.studio.audition_channel(track);
    press(&mut a, 0.0);
    let port = a.audition.port();
    assert_eq!(a.audition.held().pitches(|p, c| p == port && c + 1 == channel), [48], "the active instrument's channel");
    // Another instrument in front: the held note ends.
    a.set_active(0);
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(sounding(&a).is_empty());
}

#[test]
fn playing_while_the_arrangement_plays_draws_the_ghost_and_tab_keeps_exactly_those_notes() {
    let mut a = canvas_app();
    phrase(&mut a);
    let (ghost, past) = a.strip_ghost();
    assert!(!past);
    assert_eq!(ghost.len(), 2, "the glide is one line, the note after the gap another: {ghost:?}");
    assert_eq!(ghost[0].anchors.len(), 4);
    // Not on the canvas yet, not heard, not an edit.
    assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty() && !a.studio.engine.can_undo());
    assert!(a.strip_tip_shows());
    let _ = a.update(Message::AutoTab);
    assert_eq!(a.canvas.shapes.len(), 2);
    assert_eq!(rendered(&a), played(), "the notes played");
    assert_eq!(a.view.shape_sel, [0, 1], "selected");
    assert!(a.canvas.shapes.iter().all(|s| s.id != 0 && s.group.len() == 1 && s.group == a.canvas.shapes[0].group), "grouped");
    assert!(a.mplay.round.notes.is_empty() && !a.strip_tip_shows(), "the round is kept: the tip rests");
    // Autorepeat suggests their repeats; the next tab fills them.
    let s = a.ar.suggest.as_ref().expect("a suggestion");
    assert_eq!(s.shapes.len(), 2);
    assert!(!a.canvas_ghosts().is_empty());
    let _ = a.update(Message::AutoTab);
    assert!(a.canvas.shapes.len() > 2, "filled");
    // One undo step each.
    let _ = a.update(Message::Undo);
    assert_eq!(a.canvas.shapes.len(), 2);
    let _ = a.update(Message::Undo);
    assert!(a.canvas.shapes.is_empty() && rendered(&a).is_empty());
}

#[test]
fn a_held_note_grows_with_the_playhead_and_tab_waits_for_it() {
    let mut a = canvas_app();
    at(&mut a, 0);
    at(&mut a, Q);
    press(&mut a, 0.0);
    at(&mut a, Q + 3 * S + 7);
    let (g, _) = a.strip_ghost();
    let end = g[0].anchors.last().map(|p| p.at.t).unwrap_or_default();
    assert!((end - (Q + 3 * S + 7) as f64 / Q as f64).abs() < 1e-9, "to the playhead: {end}");
    assert!(a.strip_tab(), "tab is taken while held");
    assert!(a.canvas.shapes.is_empty(), "but waits for the note to end");
    release(&mut a);
    assert!(a.strip_tab());
    assert_eq!(rendered(&a), [NoteKey { pitch: 48, start: Q, length: 3 * S }], "let go a hair past the step: on it");
}

#[test]
fn escape_lets_the_round_go_then_the_kept_ones() {
    let mut a = canvas_app();
    phrase(&mut a);
    let _ = a.update(Message::Escape);
    assert!(a.mplay.round.notes.is_empty() && a.strip_ghost().0.is_empty());
    // A round gone round is kept; escape clears the kept ones.
    phrase(&mut a);
    at(&mut a, 2 * Q + 5);
    assert_eq!(a.mplay.kept.len(), 1);
    let _ = a.update(Message::Escape);
    assert!(a.mplay.kept.is_empty());
    assert!(!a.strip_tip_shows());
}

#[test]
fn going_round_clears_the_ghost_keeps_the_round_and_cuts_a_held_note_at_the_end() {
    let mut a = canvas_app();
    let total = a.studio.total_ticks();
    at(&mut a, 0);
    at(&mut a, total - 2 * Q);
    press(&mut a, 4.0);
    at(&mut a, total - 10);
    at(&mut a, 15);
    assert!(a.mplay.round.notes.is_empty(), "a new round");
    assert_eq!(a.mplay.kept.len(), 1);
    assert_eq!(a.mplay.kept[0].notes, [Played { pitch: 55, from: total - 2 * Q, to: Some(total) }], "cut at the end");
    // Still sounding; let go, the new round has nothing.
    assert_eq!(sounding(&a), [55]);
    release(&mut a);
    assert!(a.mplay.round.notes.is_empty());
    // The kept round shows (fainter) while the tip does; tab keeps it.
    let (g, past) = a.strip_ghost();
    assert!(past && g.len() == 1);
    assert!(a.strip_tab());
    assert_eq!(rendered(&a), [NoteKey { pitch: 55, start: total - 2 * Q, length: 2 * Q }]);
    assert!(a.mplay.kept.is_empty());
}

#[test]
fn eight_rounds_with_notes_are_kept_and_the_arrows_step_through_them() {
    let mut a = canvas_app();
    let total = a.studio.total_ticks();
    at(&mut a, 0);
    for k in 0..15 {
        // Every third round nothing is played: it is not kept.
        if k % 3 != 2 {
            at(&mut a, Q);
            press(&mut a, f64::from(k));
            at(&mut a, 2 * Q);
            release(&mut a);
        }
        at(&mut a, total - 5);
        at(&mut a, 3);
    }
    assert_eq!(a.mplay.kept.len(), mp::KEEP);
    assert_eq!(a.strip_tip_words().as_deref(), Some("round 8 of 8"));
    // The arrows step while the pointer is on the strip.
    let left = Message::Nudge(crate::app::keys::Nudge { steps: -1, beats: 0, semitones: 0 });
    let _ = a.update(left.clone());
    assert_eq!(a.strip_tip_words().as_deref(), Some("round 8 of 8"), "not on the strip: the arrows are the canvas'");
    strip(&mut a, StripInput::Hover(true));
    let _ = a.update(left.clone());
    let _ = a.update(left);
    assert_eq!(a.strip_tip_words().as_deref(), Some("round 6 of 8"));
    let _ = a.update(Message::Strip(StripMsg::Forward));
    assert_eq!(a.strip_tip_words().as_deref(), Some("round 7 of 8"));
    for _ in 0..12 {
        let _ = a.update(Message::Strip(StripMsg::Back));
    }
    assert_eq!(a.strip_tip_words().as_deref(), Some("round 1 of 8"), "no further back");
    let first = a.mplay.kept[0].notes[0].pitch;
    let _ = a.update(Message::AutoTab);
    assert_eq!(rendered(&a).first().map(|n| n.pitch), Some(first), "the round chosen");
    assert_eq!(a.mplay.kept.len(), mp::KEEP - 1);
    // Playing again in a round: it is the one shown, the kept ones behind it.
    at(&mut a, Q);
    press(&mut a, 0.0);
    assert_eq!(a.strip_tip_words().as_deref(), Some("this round"));
    release(&mut a);
    let _ = a.update(Message::Strip(StripMsg::Back));
    assert_eq!(a.strip_tip_words().as_deref(), Some("round 7 of 7"));
    let _ = a.update(Message::Strip(StripMsg::Clear));
    assert!(a.mplay.kept.is_empty());
    assert_eq!(a.strip_tip_words().as_deref(), Some("this round"));
}

#[test]
fn a_round_is_kept_on_the_instrument_it_was_played_on() {
    let mut a = canvas_app();
    phrase(&mut a);
    stop(&mut a);
    // Stopped: the round stays, ready to keep.
    assert_eq!(a.strip_ghost().0.len(), 2);
    a.add_instrument();
    assert_eq!(a.studio.active, 1);
    let _ = a.update(Message::AutoTab);
    assert_eq!(a.canvas.shapes.len(), 2);
    assert!(a.canvas.shapes.iter().all(|s| s.inst == 0), "on the instrument it was played on");
    // Starting again begins a new round; the last one is kept.
    phrase(&mut a);
    stop(&mut a);
    at(&mut a, 0);
    assert_eq!(a.mplay.kept.len(), 1);
    assert!(a.mplay.round.notes.is_empty());
}

#[test]
fn playing_dismisses_autorepeats_ghosts_and_a_round_takes_tab_from_them() {
    let mut a = canvas_app();
    assert!(a.look_autorepeat("canvas"));
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(a.ar.suggest.is_some());
    let n = a.canvas.shapes.len();
    press(&mut a, 0.0);
    assert!(a.ar.suggest.is_none(), "playing dismissed it");
    release(&mut a);
    // A round's ghost and a suggestion both: tab is the round's.
    phrase(&mut a);
    assert!(a.look_autorepeat("canvas"));
    let _ = a.update(Message::Tick(Instant::now()));
    assert!(a.ar.suggest.is_some());
    let before = a.canvas.shapes.len();
    let _ = a.update(Message::AutoTab);
    assert_eq!(a.canvas.shapes.len(), before + 2, "the round kept ({n} before the look)");
}

#[test]
fn the_tip_fades_after_a_while_and_comes_back_on_the_strip() {
    let mut a = canvas_app();
    phrase(&mut a);
    stop(&mut a);
    at(&mut a, 0);
    stop(&mut a);
    assert_eq!(a.mplay.kept.len(), 1);
    assert!(a.strip_tip_shows());
    let later = Instant::now() + TIP_FOR + Duration::from_secs(1);
    let _ = a.update(Message::Tick(later));
    assert!(!a.strip_tip_shows() && a.strip_ghost().0.is_empty() && !a.strip_tab(), "faded: no earlier round shows, tab is not taken");
    strip(&mut a, StripInput::Hover(true));
    assert!(a.strip_tip_shows() && a.strip_ghost().1);
    // Nothing ticks for the tip (the idle audit has the rest: `idle_tests`).
    assert!(a.busy_reasons().is_empty(), "{:?}", a.busy_reasons());
}

#[test]
fn a_new_project_forgets_the_rounds() {
    let mut a = canvas_app();
    phrase(&mut a);
    a.strip_forget();
    assert!(a.mplay.round.notes.is_empty() && a.mplay.kept.is_empty() && a.strip_held().is_none());
}

// ---- through the window's widgets ----------------------------------------------------------

mod window {
    use super::*;
    use crate::look::Look;
    use crate::model::viewport::GUTTER;
    use iced::{Event, Point, Vector, mouse};

    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    /// The app on the canvas offscreen, and where the canvas' own origin is in the window.
    fn window() -> Option<(Look, Vector)> {
        let mut look = Look::new(Tangents::boot(None)).ok()?;
        let _ = look.app.update(Message::SetEditor(Editor::Canvas));
        let _ = look.app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
        look.settle(&[]);
        let probe = Point::new(700.0, 300.0);
        let at = look.press_messages(probe).into_iter().find_map(|m| match m {
            Message::Canvas(CanvasInput::Press { at, .. }) => Some(at),
            _ => None,
        })?;
        look.settle(&[RELEASE]);
        Some((look, Vector::new(probe.x - at.x, probe.y - at.y)))
    }

    fn strip_press(m: &[Message]) -> Option<f64> {
        m.iter().find_map(|m| match m {
            Message::Canvas(CanvasInput::Strip(StripInput::Press { d, .. })) => Some(*d),
            _ => None,
        })
    }

    #[test]
    fn the_strip_is_the_margins_right_half_on_the_canvas_lines_at_any_height() {
        let Some((mut look, off)) = window() else { return };
        for v in [1.0f32, 2.5, 0.5] {
            look.app.set_canvas_v(v);
            look.settle(&[]);
            let cv = look.app.canvas_view();
            let d = cv.d_at(cv.y_of(3.0)).round();
            let y = cv.y_of(d) + off.y;
            // The right half plays the line there; a hair above it too.
            let got = strip_press(&look.press_messages(Point::new(off.x + GUTTER - 6.0, y - 2.0)));
            look.settle(&[RELEASE]);
            assert!(got.is_some_and(|g| crate::model::render::line_of(g) == d as i64), "factor {v}: {got:?} for {d}");
            assert_eq!(look.interaction(), Some(mouse::Interaction::Pointer), "a pointing hand on the strip");
            // The left half does not.
            let left = look.press_messages(Point::new(off.x + GUTTER / 2.0 - 6.0, y));
            look.settle(&[RELEASE]);
            assert!(strip_press(&left).is_none(), "factor {v}: the left half is free");
        }
        let _ = look.app.update(Message::Canvas(CanvasInput::Strip(StripInput::Release)));
        assert!(look.app.strip_held().is_none());
    }

    #[test]
    fn the_edge_handle_wins_in_its_area_and_grid_presses_stay_the_grids() {
        let Some((mut look, off)) = window() else { return };
        let h = look.app.view.roll_size.height;
        // The ‖ stands just over the canvas' list, on the chevrons' axis (its right end over the
        // strip's left edge).
        let list = look.app.canvas_list_h();
        let on_handle = Point::new(
            off.x + crate::ui::theme::CHEVRON_X,
            off.y + h - list - crate::app::edge_handles::LIST_GAP - crate::ui::edge_handle::HIT_H / 2.0,
        );
        let m = look.press_messages(on_handle);
        look.settle(&[RELEASE]);
        assert!(strip_press(&m).is_none(), "{m:?}");
        assert!(m.iter().any(|m| matches!(m, Message::Edge(_))), "the handle took it: {m:?}");
        // On the grid: the grid's press.
        let m = look.press_messages(Point::new(off.x + GUTTER + 40.0, off.y + h * 0.7));
        look.settle(&[RELEASE]);
        assert!(m.iter().any(|m| matches!(m, Message::Canvas(CanvasInput::Press { .. }))) && strip_press(&m).is_none(), "{m:?}");
    }

    #[test]
    fn a_selected_shapes_box_handle_over_the_strip_is_the_boxs() {
        let Some((mut look, off)) = window() else { return };
        // A line across the whole arrangement, selected: its box's left handles over the margin.
        crate::app::look_step(&mut look.app, "full-width");
        look.settle(&[]);
        let v = look.app.canvas_view();
        let r = v.sel_rect(&look.app.canvas.shapes, &look.app.view.shape_sel).expect("a box");
        let handles = crate::model::transform::box_handles(&r, f64::from(crate::model::canvas::KNOB_TOP));
        let (_, (x, y)) =
            handles.into_iter().filter(|(_, (x, _))| (*x as f32) < GUTTER).min_by(|a, b| a.1.1.total_cmp(&b.1.1)).expect("a handle in the margin");
        let p = Point::new(x as f32 + off.x, y as f32 + off.y);
        let m = look.press_messages(p);
        look.settle(&[RELEASE]);
        assert!(strip_press(&m).is_none(), "the box's handle: {m:?}");
    }
}

// ---- played on a device or the computer keyboard ----------------------------------------------

/// What plays a pitch of the phrase.
#[derive(Clone, Copy, Debug)]
enum From {
    Device,
    Keys,
}

/// The same app with a stand-in device plugged in and note input on.
fn live_app() -> Tangents {
    let mut a = canvas_app();
    a.audition.stand_in_devices(&["a keyboard"]);
    a.press_note_input();
    a
}

fn live(a: &mut Tangents, from: From, pitch: u8, down: bool) {
    match from {
        From::Device => {
            let ports = std::sync::Arc::clone(a.audition.feed().ports());
            let port = (0..u8::MAX).find(|i| ports.name(*i) == Some("a keyboard")).expect("plugged in");
            a.live.ear().hear(port, &[if down { 0x90 } else { 0x80 }, pitch, 70]);
        }
        From::Keys => {
            use crate::app::computer_keys::{KeyAct, act, pitch as pitch_of};
            use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};
            let (root, mode) = a.studio.key();
            let codes = [Code::KeyA, Code::KeyS, Code::KeyD, Code::KeyF, Code::KeyG, Code::KeyQ, Code::KeyW, Code::KeyE, Code::KeyR, Code::KeyT];
            let plays = |c: &Code| matches!(act(*c), Some(KeyAct::Note { octave, step }) if pitch_of(root, &mode, octave, step) == Some(pitch));
            let code = codes.into_iter().find(plays).unwrap_or_else(|| panic!("a key for {pitch}"));
            let key = Key::Character("x".into());
            let (modified_key, physical_key, location, modifiers) = (key.clone(), Physical::Code(code), Location::Standard, Modifiers::empty());
            let _ = a.update(Message::Key(if down {
                keyboard::Event::KeyPressed { key, modified_key, physical_key, location, modifiers, text: None, repeat: false }
            } else {
                keyboard::Event::KeyReleased { key, modified_key, physical_key, location, modifiers }
            }));
        }
    }
    let _ = a.update(Message::Tick(Instant::now()));
}

/// The strip's `phrase`, played on `from`.
fn live_phrase(a: &mut Tangents, from: From) {
    let [low, up, last] = [played()[0].pitch, played()[1].pitch, played()[2].pitch];
    at(a, 0);
    at(a, 10);
    live(a, from, low, true);
    at(a, 2 * S + 12);
    live(a, from, up, true);
    live(a, from, low, false);
    at(a, Q - 9);
    live(a, from, up, false);
    at(a, 2 * Q + 20);
    live(a, from, last, true);
    at(a, 3 * Q + 30);
    live(a, from, last, false);
}

#[test]
fn notes_from_a_device_or_the_computer_keyboard_are_suggested_as_the_strips() {
    let mut s = canvas_app();
    phrase(&mut s);
    let want: Vec<_> = s.strip_ghost().0.into_iter().map(|s| (s.inst, s.anchors)).collect();
    for from in [From::Device, From::Keys] {
        let mut a = live_app();
        // Stopped: nothing is captured.
        live(&mut a, from, played()[0].pitch, true);
        live(&mut a, from, played()[0].pitch, false);
        assert!(a.strip_ghost().0.is_empty());
        live_phrase(&mut a, from);
        let (ghost, past) = a.strip_ghost();
        assert!(!past && a.strip_tip_shows());
        assert_eq!(ghost.into_iter().map(|s| (s.inst, s.anchors)).collect::<Vec<_>>(), want, "{from:?}");
        // Tab keeps it, autorepeat goes on from there.
        let _ = a.update(Message::AutoTab);
        assert_eq!(rendered(&a), played(), "{from:?}");
        assert!(a.ar.suggest.is_some() && a.strip_ghost().0.is_empty());
        // Escape lets the next one go.
        live(&mut a, from, played()[0].pitch, true);
        assert!(!a.strip_ghost().0.is_empty() && a.ar.suggest.is_none());
        live(&mut a, from, played()[0].pitch, false);
        let _ = a.update(Message::Escape);
        assert!(a.mplay.round.notes.is_empty());
    }
}

#[test]
fn a_live_note_ends_where_the_loop_turns_and_tab_waits_for_it() {
    for from in [From::Device, From::Keys] {
        let mut a = live_app();
        let total = a.studio.total_ticks();
        let p = played()[0].pitch;
        at(&mut a, total - 2 * Q);
        live(&mut a, from, p, true);
        assert!(a.strip_tab() && a.canvas.shapes.is_empty(), "held: tab waits");
        at(&mut a, total - 10);
        at(&mut a, 20);
        assert!(a.mplay.round.notes.is_empty(), "a new round");
        assert_eq!(a.mplay.kept.len(), 1);
        let n = a.mplay.kept[0].notes[0];
        assert_eq!((n.pitch, n.to), (p, Some(total)), "cut at the end");
        live(&mut a, from, p, false);
        assert!(a.mplay.round.notes.is_empty() && a.mplay.live.is_empty());
    }
}

#[test]
fn a_chord_played_live_is_kept_whole() {
    let mut a = live_app();
    let chord = [48, 51, 55];
    at(&mut a, 0);
    chord.iter().for_each(|p| live(&mut a, From::Device, *p, true));
    at(&mut a, Q);
    chord.iter().for_each(|p| live(&mut a, From::Device, *p, false));
    let _ = a.update(Message::AutoTab);
    assert_eq!(rendered(&a), chord.map(|pitch| NoteKey { pitch, start: 0, length: Q }));
}

#[test]
fn live_notes_for_another_instrument_or_a_lost_key_stay_out_of_the_round() {
    let mut a = live_app();
    at(&mut a, 0);
    // Its release never comes: the device is pulled out.
    live(&mut a, From::Device, 48, true);
    assert_eq!(a.mplay.live.len(), 1);
    a.audition.stand_in_devices(&[]);
    at(&mut a, Q);
    assert!(a.mplay.live.is_empty() && a.mplay.round.notes.iter().all(|n| n.to.is_some()));
    let n = a.mplay.round.notes.len();
    a.audition.stand_in_devices(&["a keyboard"]);
    // A piano roll instrument is edited: the devices play that.
    let _ = a.update(Message::AddRollTrack);
    live(&mut a, From::Device, 50, true);
    assert_eq!((a.mplay.round.notes.len(), a.mplay.live.len()), (n, 0));
}

#[test]
fn the_strip_keeps_curves_or_steps_as_set_the_same_notes() {
    let kept = |steps: bool| {
        let mut a = canvas_app();
        let _ = a.update(Message::Look(crate::app::look_feel::LookMsg::ShapesAsCurves(!steps)));
        phrase(&mut a);
        let _ = a.update(Message::AutoTab);
        assert_eq!(rendered(&a), played());
        a.canvas.shapes.clone()
    };
    let (curve, stairs) = (kept(false), kept(true));
    assert!(curve[0].anchors.iter().any(|x| x.has_handles()) && curve[0].anchors.len() <= stairs[0].anchors.len(), "the glide a curve");
    assert!(stairs[0].anchors.iter().all(|x| !x.has_handles()) && stairs[0].stairs.is_some(), "steps");
}
