//! The idle audit: every state the app can rest in, stopped or paused, must stop asking for
//! frames once its motion has settled. A window that keeps asking redraws its whole user
//! interface again and again (iced rebuilds and draws every window after any message), which a
//! musician sees as a hot laptop with a paused song.
//!
//! Each test sets a state up offscreen (the look-only harness: `crate::look::Look`), lets time
//! pass (a real moment for what reads the clock itself, then [`SETTLE`] of ticks on a virtual
//! clock, past every fade and timeout the app documents), then asks:
//!
//! - nothing wants every frame (`Tangents::frame_reasons`) or the quick tick
//!   (`Tangents::busy_reasons`), nor the welcome wordmark's glow, nor the piano room's flames;
//! - the window's widgets, given a redraw (as a window gives them after each frame it draws),
//!   ask for no other and send no message.
//!
//! What still moves is named in the failure, so a future always-on animation fails here.
//! States that need sound (meters after loud playback, a tuner hearing silence) run through a
//! driven player (see `devices::driven`): the test renders the device's buffers, playing and
//! then stopped, as a device keeps calling the engine while the transport rests.

use crate::app::{Message, Tangents, devices};
use crate::look::Look;
use iced::Point;
use soundcraft_playback::Driver;
use std::time::{Duration, Instant};

/// How long the virtual clock runs on before the app is asked (past every fade: the
/// auto-automate lane's 5 s, the toast's 6 s, the autosave's settling).
const SETTLE: Duration = Duration::from_secs(10);
/// The virtual clock's step (a tick each, as the quick tick comes).
const STEP: Duration = Duration::from_millis(50);
/// A real moment for what reads the machine's clock (a pad's hit mark, a tooltip's delay).
const REAL: Duration = Duration::from_millis(700);
/// Device buffer size, frames.
const BLOCK: usize = 512;

/// An app on a new project, offscreen (none without a GPU: the audit is then skipped).
fn look() -> Option<Look> {
    Look::new(Tangents::boot(None)).ok()
}

/// So, playing through a driven player.
fn look_driven() -> Option<(Look, Driver)> {
    let (app, driver) = devices::driven(|| Tangents::boot(None));
    Some((Look::new(app).ok()?, driver))
}

fn step(l: &mut Look, s: &str) {
    l.step(s).unwrap_or_else(|e| panic!("step {s}: {e}"));
}

fn msg(l: &mut Look, m: &str) {
    // Auto-automate's lanes are audited whether or not the app has it now (see `autoauto`).
    l.app.auto.available |= m.starts_with("auto:");
    step(l, &format!("msg={m}"));
}

/// Renders `secs` seconds of device buffers, the app ticking along (every block's worth).
fn sound(l: &mut Look, d: &mut Driver, secs: f32) {
    let rate = l.app.studio.engine.session().sample_rate.hz() as f32;
    let blocks = (secs * rate / BLOCK as f32).ceil() as usize;
    for _ in 0..blocks {
        d.render(BLOCK);
        let _ = l.app.update(Message::Tick(Instant::now()));
    }
}

/// Time passes: a real moment, then [`SETTLE`] on the virtual clock, a tick and a redraw at each
/// step (and the device's buffers meanwhile, if there is one; auto-automate's clock skewed along),
/// then a real moment again for what reads the machine's clock after the last sound. The last
/// tick's time.
fn settle(l: &mut Look, mut d: Option<&mut Driver>) -> Instant {
    std::thread::sleep(REAL);
    let t0 = Instant::now();
    let rate = l.app.studio.engine.session().sample_rate.hz() as f64;
    let per_step = (STEP.as_secs_f64() * rate / BLOCK as f64).ceil() as usize;
    let steps = (SETTLE.as_millis() / STEP.as_millis()) as u32;
    let mut now = t0;
    for i in 1..=steps {
        now = t0 + STEP * i;
        l.app.auto.skew = now.saturating_duration_since(Instant::now());
        if let Some(d) = d.as_deref_mut() {
            for _ in 0..per_step {
                d.render(BLOCK);
            }
        }
        let _ = l.app.update(Message::Tick(now));
        let _ = l.after_redraw(now);
    }
    // What eases on the machine's clock (the lanes' time axes) gets a few real ticks to land.
    for _ in 0..3 {
        std::thread::sleep(REAL / 2);
        now = now.max(Instant::now()) + STEP;
        l.app.auto.skew = now.saturating_duration_since(Instant::now());
        let _ = l.app.update(Message::Tick(now));
        let _ = l.after_redraw(now);
    }
    now
}

/// What still moves after the app has settled: empty at rest.
fn moving(l: &mut Look, now: Instant) -> Vec<String> {
    let mut out: Vec<String> = l.app.frame_reasons().into_iter().map(|r| format!("frames: {r}")).collect();
    out.extend(l.app.busy_reasons().into_iter().map(|r| format!("quick tick: {r}")));
    out.extend(l.app.ambient_reasons().into_iter().map(|r| format!("ambient tick: {r}")));
    if l.app.gallery.welcome.is_some() && !l.app.room.open {
        out.push("glow tick: welcome wordmark".into());
    }
    // The welcome screen's one other allowance: the wave behind the wordmark, while the window
    // has the focus (see `gallery::sway`), named so it shows wherever else it would run.
    if l.app.welcome_sways() {
        out.push("sway tick: welcome spectrum".into());
    }
    if l.app.room.open {
        out.push("flame tick: piano room".into());
    }
    let (wanted, sent) = l.after_redraw(now + STEP);
    if let Some(w) = wanted {
        out.push(format!("a widget asks for a redraw: {w:?}"));
    }
    if sent > 0 {
        out.push(format!("widgets sent {sent} message(s) on a redraw"));
    }
    out
}

/// Sets a state up with `setup`, lets it settle, and asserts it rests.
fn rests(what: &str, setup: impl FnOnce(&mut Look)) {
    let Some(mut l) = look() else { return };
    setup(&mut l);
    let now = settle(&mut l, None);
    let m = moving(&mut l, now);
    assert!(m.is_empty(), "{what}: still moving at rest: {m:?}");
}

/// So, with sound: `setup` gets the driver too.
fn rests_driven(what: &str, setup: impl FnOnce(&mut Look, &mut Driver)) {
    let m = moving_driven(setup);
    assert!(m.is_empty(), "{what}: still moving at rest: {m:?}");
}

/// What still moves in the state `setup` makes, with sound, once settled.
fn moving_driven(setup: impl FnOnce(&mut Look, &mut Driver)) -> Vec<String> {
    let Some((mut l, mut d)) = look_driven() else { return Vec::new() };
    setup(&mut l, &mut d);
    let now = settle(&mut l, Some(&mut d));
    moving(&mut l, now)
}

/// Plays from the start for `secs` seconds of sound, then stops (the playhead stays: a pause).
fn play_then_pause(l: &mut Look, d: &mut Driver, secs: f32) {
    let _ = l.app.update(Message::TogglePlay);
    sound(l, d, secs);
    assert!(l.app.player.is_playing(), "it played");
    let _ = l.app.update(Message::TogglePlay);
    sound(l, d, 0.05);
    assert!(!l.app.player.is_playing(), "it stopped");
}

#[test]
fn a_fresh_project_stopped_rests() {
    rests("fresh project", |_| {});
}

#[test]
fn the_instrument_switch_rests_with_its_chooser_open_and_off() {
    rests("instrument switch: the plug-in chooser open", |l| msg(l, "inst:plugin"));
    rests("instrument switch: a plug-in's line", |l| msg(l, "inst:sampler"));
    rests("instrument switch: off, midi out on", |l| {
        msg(l, "inst:midi");
        msg(l, "inst:off");
    });
}

#[test]
fn the_question_before_a_turn_with_physics_rests() {
    rests("make this the 1: physics, turn anyway?", |l| {
        step(l, "size=960x640");
        l.app.ctx.menu = Some(super::context::CtxMenu { at: iced::Point::new(300.0, 120.0), kind: super::context::MenuKind::OneAsk { off: 480 } });
    });
}

#[test]
fn a_physics_tangent_edited_by_hand_and_open_rests() {
    rests("a tangent's curve dragged, its handles showing", |l| {
        step(l, "size=960x640");
        let _ = l.app.update(Message::SetEditor(crate::state::Editor::Canvas));
        assert!(super::physics::look_step(&mut l.app, "physics-shape"));
        assert!(super::physics::look_step(&mut l.app, "tangent:cutoff:0,0.5,0.2,1"));
        super::bend::tests::edit(&mut l.app);
        assert!(l.app.canvas.shapes.iter().any(|s| s.tangents.iter().any(|t| t.curve.is_some())), "edited");
        assert!(l.app.canvas.drag.is_none());
    });
}

#[test]
fn an_effect_dragged_into_another_order_rests() {
    rests("fx chain: a header dragged and let go", |l| {
        for s in ["size=960x640", "msg=fx-chain", "wheel=780,500,-60", "drag=720,534,720,605"] {
            step(l, s);
        }
    });
    rests("fx chain: a drag cancelled", |l| {
        for s in ["size=960x640", "msg=fx-chain", "wheel=780,500,-60", "hold=633,534,633,600", "key=escape", "release"] {
            step(l, s);
        }
    });
}

#[test]
fn a_project_stopped_at_bar_one_after_playing_rests() {
    rests_driven("stopped at bar 1", |l, d| {
        play_then_pause(l, d, 1.0);
        let _ = l.app.update(Message::ToStart);
    });
}

#[test]
fn a_project_paused_mid_song_rests() {
    rests_driven("paused mid-song", |l, d| {
        msg(l, "roll-chords");
        play_then_pause(l, d, 3.0);
        assert!(l.app.player.position() > 0, "paused away from the start");
    });
}

#[test]
fn the_mixer_after_loud_playback_rests() {
    rests_driven("mixer after loud playback", |l, d| {
        msg(l, "roll-chords");
        msg(l, "tab:main");
        play_then_pause(l, d, 2.0);
        assert!(l.app.meters.live(), "the meters showed the playback");
    });
}

#[test]
fn automated_xy_pads_stopped_rest() {
    for what in ["both", "one", "sends", "perf"] {
        rests(&format!("xy path {what}"), |l| msg(l, &format!("xy-path:{what}")));
    }
}

#[test]
fn an_automated_xy_pad_paused_mid_song_rests() {
    rests_driven("xy path paused", |l, d| {
        msg(l, "xy-path:both");
        play_then_pause(l, d, 1.5);
    });
}

#[test]
fn an_auto_automate_loop_kept_rests() {
    rests("auto-automate kept", |l| {
        msg(l, "auto:pad:loop");
        let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Keep));
    });
}

#[test]
fn an_auto_automate_lane_left_alone_fades_and_rests() {
    rests("auto-automate stopped", |l| {
        msg(l, "auto:slider:stopped");
    });
}

#[test]
fn an_auto_automate_capture_let_go_fades_and_rests() {
    rests("auto-automate captured, let go", |l| {
        msg(l, "auto:slider:capturing:playing");
        assert!(l.app.auto.lane.as_ref().is_some_and(|x| x.capturing()), "it captures");
        // The hand lets go: the grace runs out, the lane fades.
        if let Some(x) = l.app.auto.lane.as_mut() {
            x.stage = crate::app::autoauto::Stage::Capturing { held: false, released: Some((Instant::now(), x.cap.end())) };
        }
    });
}

#[test]
fn an_auto_automate_lane_with_the_pointer_resting_on_it_rests() {
    rests("auto-automate hovered", |l| {
        msg(l, "auto:slider:stopped");
        let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Lane(crate::ui::scope_lane::LaneInput::Hover(true))));
    });
}

#[test]
fn the_shape_panel_open_with_its_lane_faded_rests() {
    rests("shape panel, lane faded", |l| {
        msg(l, "xf-demo");
        msg(l, "auto:shape:stopped");
        // Left alone, the lane fades while the audit waits (as the slider's does).
        assert!(!l.app.view.shape_sel.is_empty(), "the panel open");
    });
}

#[test]
fn the_shape_panel_with_a_loop_tried_kept_rests() {
    rests("shape panel, loop kept", |l| {
        msg(l, "xf-demo");
        msg(l, "auto:shape:loop");
        let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Keep));
    });
}

#[test]
fn a_strip_with_its_lane_faded_rests() {
    rests("mixer strip, lane faded", |l| {
        msg(l, "auto:strip:stopped");
        // Left alone, the lane under the strips fades while the audit waits.
        assert!(l.app.auto.lane.as_ref().is_some_and(|x| x.row.key.starts_with(crate::app::autoauto::MIXER)));
    });
}

#[test]
fn a_stepped_lane_under_the_waves_faded_rests() {
    rests("waves, stepped lane faded", |l| {
        msg(l, "auto:wave:stopped");
        assert!(l.app.auto.lane.as_ref().is_some_and(|x| x.cap.steps[0] == 3), "a stepped lane");
    });
}

#[test]
fn a_stepped_loop_kept_on_the_waves_rests() {
    rests("waves, stepped loop kept", |l| {
        msg(l, "auto:wave:loop");
        let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Keep));
    });
}

#[test]
fn the_aux_solo_switchs_stepped_lane_faded_and_kept_rests() {
    rests("aux solo, stepped lane faded", |l| {
        msg(l, "auto:aux:stopped");
        assert!(l.app.auto.lane.as_ref().is_some_and(|x| x.cap.steps[0] == 1), "a stepped lane");
    });
    rests("aux solo, stepped loop kept", |l| {
        msg(l, "auto:aux:loop");
        let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Keep));
    });
}

#[test]
fn a_strip_with_a_loop_kept_rests() {
    rests("mixer strip, loop kept", |l| {
        msg(l, "auto:strip:loop");
        let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Keep));
    });
}

#[test]
fn the_sends_pad_with_its_lane_faded_rests() {
    rests("sends pad, lane faded", |l| {
        msg(l, "auto:sends:stopped");
    });
}

#[test]
fn the_super_matrix_window_rests() {
    rests("super matrix", |l| msg(l, "super:demo"));
}

#[test]
fn a_matrix_curve_row_on_a_pad_rests() {
    rests("matrix shapes", |l| msg(l, "matrix-shapes:3"));
}

#[test]
fn the_loop_dialog_rests_on_a_file_and_on_a_track() {
    rests("loop dialog on a dropped file", |l| msg(l, "loop-drop"));
    rests("loop dialog on a track", |l| msg(l, "loop-track"));
}

#[test]
fn the_performance_view_rests() {
    rests("performance view", |l| msg(l, "perf"));
    rests("performance pad", |l| msg(l, "perf-pad"));
}

#[test]
fn the_watchdogs_dog_rests_after_its_pulse() {
    rests("the dog", |l| {
        let _ = l.app.update(Message::Tick(Instant::now()));
        l.app.guard.table.shed(l.app.studio.synth, 3);
        let _ = l.app.update(Message::Tick(Instant::now() + Duration::from_secs(1)));
        assert!(l.app.frame_reasons().contains(&"watchdog pulse"));
    });
}

#[test]
fn the_key_panel_after_a_preview_rests() {
    rests_driven("key panel", |l, d| {
        msg(l, "key-panel:C:major");
        let _ = l.app.update(Message::KeyPanel(crate::app::key_panel::KeyMsg::Preview));
        sound(l, d, 0.2);
    });
}

#[test]
fn the_chord_panel_with_play_on_hover_rests() {
    rests("chord panel hover", |l| {
        msg(l, "chords:panel:hover=5,triad");
        l.app.chords.panel.hover_play = true;
    });
}

#[test]
fn the_add_menu_opened_by_hover_and_left_rests() {
    rests("add menu", |l| {
        msg(l, "add");
        l.rest_pointer(Point::new(700.0, 500.0));
        step(l, "move=700,500");
    });
}

#[test]
fn a_stack_hearing_silence_rests() {
    rests_driven("tg-stack", |l, d| {
        msg(l, "stack");
        sound(l, d, 0.5);
    });
    rests_driven("tg-stack tuner", |l, d| {
        msg(l, "stack-tuner");
        sound(l, d, 0.5);
    });
}

#[test]
fn a_mid_on_a_track_rests() {
    rests_driven("tg-mid", |l, d| {
        msg(l, "mid");
        play_then_pause(l, d, 1.0);
    });
}

#[test]
fn a_noise_on_a_track_rests_at_level_0_and_sounding() {
    rests("tg-noise at rest, level 0", |l| msg(l, "noise"));
    // (Held by a pad with a trigger down, the noise sounds with the transport stopped: its meters
    // and spectrum animate then, as for any sound, so that state is not a rest.)
    rests_driven("tg-noise sounding", |l, d| {
        msg(l, "noise-busy");
        play_then_pause(l, d, 1.0);
    });
}

#[test]
fn an_audio_track_with_a_kept_take_rests() {
    rests("audio take kept", |l| {
        msg(l, "rec:audio:stopped");
        l.app.shot_play = None;
        let _ = l.app.update(Message::RecLane(crate::app::rec_lane::RecLaneMsg::Keep));
    });
}

#[test]
fn a_piano_roll_track_selected_rests() {
    rests("piano roll", |l| msg(l, "add-roll"));
    // Choosing the chord began a chord take, and the transport with it: stopped, it waits for
    // its pick.
    // (Space first stops the take, then the transport.)
    rests("piano roll chords", |l| {
        msg(l, "roll-chords");
        let _ = l.app.update(Message::TogglePlay);
        if l.app.player.is_playing() {
            let _ = l.app.update(Message::TogglePlay);
        }
        assert!(!l.app.player.is_playing(), "stopped");
    });
}

#[test]
fn the_phone_link_on_loopback_rests() {
    rests("phone link", |l| l.app.phone_start(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)));
}

#[test]
fn dialogs_open_rest() {
    rests("settings", |l| msg(l, "settings"));
    rests("credits", |l| msg(l, "credits"));
    rests("a control panel's mapping", |l| {
        msg(l, "wire-midi");
        msg(l, "wire-map");
    });
    // The kit editor, which needs a data folder; and a sound held over another instrument.
    let dir = crate::tempdir::TempDir::new("tangents-idle-kits");
    let kits = |l: &mut Look| {
        l.app.kits = crate::app::kits::KitsState::new(Some(&dir));
        msg(l, "kit-edit");
    };
    rests("the kit editor", kits);
    rests("a kit's sound held", |l| {
        kits(l);
        step(l, "hold=435,270,474,372");
    });
}

#[test]
fn an_isolated_group_rests() {
    rests("group", |l| {
        msg(l, "group-demo");
        msg(l, "group-enter");
    });
}

#[test]
fn linked_notes_rest() {
    rests("note links", |l| {
        msg(l, "note-links");
        msg(l, "note-links-local");
        msg(l, "note-links-pen");
    });
}

#[test]
fn linked_copies_rest() {
    rests("links", |l| {
        msg(l, "links-demo");
        msg(l, "links-select");
    });
}

#[test]
fn a_controller_on_a_shape_at_rest_rests() {
    rests("controller on a shape", |l| {
        use crate::model::matrix::{PerfKind, Source, Target, What};
        use crate::model::shapes::{Anchor, Pt, Shape};
        let a = &mut l.app;
        let _ = a.update(Message::SetEditor(crate::state::Editor::Canvas));
        a.edit_shapes("line", vec![Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(6.0, 5.0))])]);
        let id = a.canvas.shapes[0].id;
        let mut slider = 0;
        a.edit_matrix("slider", |m| {
            slider = m.add_perf(PerfKind::Slider);
            let to = Target { track: 0, what: What::ShapeXf { shape: id, field: crate::model::shape_xf::Field::Dy } };
            m.add_row(Source::Control { control: crate::controls::Control::Panel { id: slider, axis: 0 } }, vec![to]).unwrap();
        });
        let mut perf = a.projects.meta.perf.clone();
        perf.values.insert(slider, [0.8, 0.0]);
        a.projects.set_perf(perf);
        a.set_panel_value(slider, [0.8, 0.0]);
        let _ = a.update(Message::Tick(Instant::now()));
        assert!(a.canvas.live.shown.is_some() && a.canvas.preview.is_some(), "the shape moved live");
    });
}

#[test]
fn a_block_chord_with_the_pointer_on_an_inner_note_rests() {
    rests("hovered block voice", |l| {
        let _ = l.app.update(Message::SetEditor(crate::state::Editor::Canvas));
        let _ = l.app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
        let b = crate::model::block::Block::new(crate::model::shapes::Pt::new(0.0, 0.0), crate::model::shapes::Pt::new(4.0, 7.0));
        let scale = l.app.inst_scale(0);
        let moved = b.voice_dragged(&scale, 1, 3.0, false).unwrap_or(b);
        l.app.edit_shapes("setup", vec![crate::model::shapes::Shape::of_block(0, moved.clone())]);
        let row = moved.voice_rows(&scale, l.app.steps().beats()).first().map(|r| r.1);
        if let Some(r) = row {
            // The canvas's place in the window: found by a press on its empty grid.
            let probe = Point::new(700.0, 300.0);
            let at = l.press_messages(probe).into_iter().find_map(|m| match m {
                Message::Canvas(crate::ui::canvas::CanvasInput::Press { at, .. }) => Some(at),
                _ => None,
            });
            l.settle(&[iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))]);
            if let Some(at) = at {
                let (x, y) = l.app.canvas_view().to_screen(crate::model::shapes::Pt::new(2.0, r.degree));
                let p = Point::new(x + probe.x - at.x, y + probe.y - at.y);
                l.rest_pointer(p);
                step(l, &format!("move={},{}", p.x, p.y));
            }
        }
    });
}

#[test]
fn autorepeat_ghosts_rest() {
    rests("autorepeat drums", |l| {
        msg(l, "autorepeat:drums");
        assert!(l.app.ar.suggest.is_some(), "ghosts showing");
    });
    rests("autorepeat canvas", |l| {
        msg(l, "autorepeat:canvas");
        assert!(l.app.ar.suggest.is_some(), "ghosts showing");
    });
}

#[test]
fn the_play_strips_rounds_rest_stopped() {
    // Kept rounds, one chosen in the tip (the pointer on the strip: it stays).
    rests("play strip: rounds kept, the tip showing", |l| {
        msg(l, "strip:rounds");
        assert!(l.app.strip_tip_shows(), "the tip showing");
    });
    // Left alone (the pointer away): the tip goes after its time, nothing ticks for it.
    rests("play strip: rounds kept, the tip faded", |l| {
        msg(l, "strip:rounds");
        let _ = l.app.update(Message::Strip(crate::app::margin_play::StripMsg::TipHover(false)));
        let _ = l.app.update(Message::Canvas(crate::ui::canvas::CanvasInput::Strip(crate::ui::play_strip::StripInput::Hover(false))));
    });
    // A round played, then stopped: its ghost stays, ready to keep.
    rests("play strip: a round stopped", |l| {
        msg(l, "strip:play");
        l.app.shot_play = None;
        let _ = l.app.update(Message::Canvas(crate::ui::canvas::CanvasInput::Strip(crate::ui::play_strip::StripInput::Release)));
        assert!(!l.app.strip_ghost().0.is_empty(), "the ghost stays");
    });
}

#[test]
fn wrap_around_drawing_rests_once_let_go() {
    let Some(mut l) = look() else { return };
    msg(&mut l, "wrap:draw");
    assert!(l.app.view.wrap_ext.is_some(), "the extension open while drawing");
    msg(&mut l, "wrap:done");
    assert!(l.app.view.wrap_ext.is_none() && l.app.canvas.shapes.len() == 1 && l.app.canvas.shapes[0].wrap, "wrapped");
    let now = settle(&mut l, None);
    // A shape drawn is auditioned (any shape is): the meters' and spectrum's slow ambient tick
    // after it is the audition's, as for any stroke, not the extension's.
    let m: Vec<String> = moving(&mut l, now).into_iter().filter(|w| !w.starts_with("ambient tick")).collect();
    assert!(m.is_empty(), "wrap drawn and let go: still moving at rest: {m:?}");
}

#[test]
fn the_history_timeline_rests() {
    rests("timeline", |l| msg(l, "timeline"));
}

/// The 3D object floating still; and after a flick, once its spin has coasted out.
#[test]
fn the_floating_object_rests() {
    rests("object out", |l| msg(l, "object"));
    rests("object spun", |l| {
        msg(l, "object");
        step(l, "drag=620,470,700,474,780,478");
    });
    rests("object zoomed", |l| {
        msg(l, "object:glass");
        step(l, "wheel=720,470,-3");
    });
}

/// The bug standing still, after a flick, and once a dance has faded out.
#[test]
fn the_bug_rests_when_stopped() {
    rests("bug out", |l| msg(l, "bug"));
    rests("bug spun", |l| {
        msg(l, "bug");
        step(l, "drag=735,430,800,434,860,438");
    });
    rests_driven("bug after a dance", |l, d| {
        msg(l, "bug");
        play_then_pause(l, d, 0.6);
    });
}

/// Its dance turned down it idles: its own spaced frames, and nothing else of the app's; put
/// away again, none.
#[test]
fn an_idling_bug_moves_alone() {
    let Some(mut l) = look() else { return };
    msg(&mut l, "bug-dance:0");
    msg(&mut l, "bug");
    let now = settle(&mut l, None);
    let m = moving(&mut l, now);
    assert!(m.len() == 1 && m[0].contains("At("), "the idle motion's frame alone: {m:?}");
    let drawn = l.app.bug_picture();
    let now = settle(&mut l, None);
    assert!(std::sync::Arc::ptr_eq(&drawn, &l.app.bug_picture()), "what it reflects is not drawn again");
    assert_eq!(moving(&mut l, now).len(), 1);
    msg(&mut l, "bug");
    let now = settle(&mut l, None);
    let m = moving(&mut l, now);
    assert!(m.is_empty(), "away: {m:?}");
}

/// A contraption floating still, and once the sound that shook it is over.
#[test]
fn the_floating_contraption_rests() {
    rests("contraption out", |l| msg(l, "workshop-open"));
    rests_driven("plate after playback", |l, d| {
        msg(l, "roll-chords");
        msg(l, "plate-fx-open");
        play_then_pause(l, d, 1.0);
    });
}

#[test]
fn both_themes_rest() {
    rests("light", |l| msg(l, "theme:light"));
    rests("dark", |l| msg(l, "theme:dark"));
}

#[test]
fn a_typography_change_rests() {
    rests("typography", |l| msg(l, "type:font=quicksand,size=120,weight=medium"));
    rests("typography reset", |l| msg(l, "type:reset"));
}

#[test]
fn each_effect_after_playback_rests() {
    for fx in ["tg-space", "tg-dub", "tg-chop", "tg-duck", "tg-brick", "tg-tune", "tg-basics", "tg-stack", "tg-plate", "tg-workshop"] {
        rests_driven(fx, |l, d| {
            msg(l, "roll-chords");
            msg(l, &format!("add-fx:main:{fx}"));
            msg(l, "tab:main");
            play_then_pause(l, d, 2.0);
        });
    }
}

/// An effect that hisses on its own (tg-dub's tape noise), on main: the engine keeps rendering
/// while stopped (every instrument is monitored for live playing), so the hiss goes on and the
/// meters, the tape display and the picture behind the window see it.
#[test]
fn a_hissing_effect_on_main_while_paused_rests() {
    let m = moving_driven(hissing);
    // The sound is there: its displays are drawn, ten times a second (not every frame).
    assert!(m.iter().all(|r| r.starts_with("ambient tick:")), "tg-dub hiss: more than its displays move: {m:?}");
}

/// tg-dub on main with its tape hiss up, played and paused.
fn hissing(l: &mut Look, d: &mut Driver) {
    use crate::model::mix::Channel;
    msg(l, "roll-chords");
    let slot = l.app.studio.action("fx", |s, k| s.add_effect(k, Channel::Main, soundcraft_dsp::plugins::dub::DUB_INFO.id)).unwrap();
    l.app.studio.action("dub", |s, k| s.set_fx_param(k, Channel::Main, slot, "noise", 0.4)).unwrap();
    l.app.sync();
    msg(l, "tab:main");
    play_then_pause(l, d, 2.0);
}

#[test]
fn a_chord_take_stopped_and_waiting_for_its_pick_rests() {
    rests("chord take picking", |l| msg(l, "chords:stopped"));
}

#[test]
fn a_part_kept_then_paused_rests() {
    rests_driven("part paused", |l, d| {
        msg(l, "chords:parts:3");
        let id = l.app.projects.meta.sections.first().map(|s| s.id).expect("a part");
        let _ = l.app.update(Message::Section(crate::app::sections::SectionMsg::Play(id)));
        sound(l, d, 1.0);
        let _ = l.app.update(Message::TogglePlay);
        sound(l, d, 0.05);
        assert!(!l.app.player.is_playing(), "it stopped");
        assert!(l.app.sections.play.is_some(), "the part is still the one chosen");
    });
}

#[test]
fn a_take_stopped_and_waiting_for_its_pick_rests() {
    // (The made-up take is shown playing for its picture: not here.)
    rests("audio take picking", |l| {
        msg(l, "rec:audio:stopped");
        l.app.shot_play = None;
    });
    rests("roll take picking", |l| {
        msg(l, "rec:roll:stopped");
        l.app.shot_play = None;
    });
    rests("drum take picking", |l| {
        msg(l, "rec:drums:stopped");
        l.app.shot_play = None;
    });
    rests("drum take kept", |l| {
        msg(l, "rec:drums:kept");
    });
}

#[test]
fn a_drum_track_armed_but_stopped_rests() {
    // The helper open (armed: the home row plays the pads), no take: nothing moves.
    rests("drums armed", |l| {
        let t = l.app.studio.drums;
        l.app.roll_rec.open = Some(t);
    });
}

/// Frames a second the window would draw in `l`'s state now, on the machine's clock for `secs`,
/// as iced's loop does: a tick message (from the subscription the state asks for: every frame at
/// [`DISPLAY_HZ`], the quick or the idle tick) rebuilds and redraws the window, and so does a
/// widget's own redraw request. Each frame is drawn offscreen. Returns frames a second and the
/// milliseconds one costs.
/// `before`: as the app chose its pace before the idle audit (the lanes and a chosen part
/// wanting every frame while they exist, the phone link the quick tick while on).
fn frames_per_second(l: &mut Look, d: &mut Driver, secs: f64, before: bool) -> (f64, f64) {
    let start = Instant::now();
    let rate = l.app.studio.engine.session().sample_rate.hz() as f64;
    let mut rendered = 0usize;
    let (mut frames, mut drawing) = (0usize, Duration::ZERO);
    let mut next = start;
    while start.elapsed().as_secs_f64() < secs {
        let now = Instant::now();
        if now < next {
            std::thread::sleep(next - now);
            continue;
        }
        // The device keeps calling the engine meanwhile.
        while (rendered as f64) < start.elapsed().as_secs_f64() * rate {
            d.render(BLOCK);
            rendered += BLOCK;
        }
        let t = Instant::now();
        let _ = l.app.update(Message::Tick(t));
        l.draw();
        let (wanted, _) = l.after_redraw(Instant::now());
        drawing += t.elapsed();
        frames += 1;
        let a = &l.app;
        let old_frames = before
            && (a.sections.take.is_some()
                || a.sections.play.is_some()
                || a.rec.lane.is_some()
                || a.auto.lane.is_some()
                || a.meters.live()
                || a.spectrum.live());
        let old_busy = before && a.phone.server.is_some();
        let tick = if old_frames || !a.frame_reasons().is_empty() {
            Duration::from_secs_f64(1.0 / DISPLAY_HZ)
        } else if old_busy || !a.busy_reasons().is_empty() {
            super::BUSY_TICK
        } else if !a.ambient_reasons().is_empty() {
            super::AMBIENT_TICK
        } else {
            super::IDLE_TICK
        };
        let widget = match wanted {
            Some(iced::window::RedrawRequest::NextFrame) => Some(Duration::from_secs_f64(1.0 / DISPLAY_HZ)),
            Some(iced::window::RedrawRequest::At(at)) => Some(at.saturating_duration_since(Instant::now())),
            _ => None,
        };
        next = t + widget.map_or(tick, |w| w.min(tick));
    }
    let n = frames.max(1) as f64;
    (frames as f64 / start.elapsed().as_secs_f64(), drawing.as_secs_f64() * 1000.0 / n)
}

/// The display's refresh rate the measure assumes (a 120 Hz ProMotion panel draws twice this).
const DISPLAY_HZ: f64 = 60.0;

/// A measure, by hand (a GPU and a minute):
/// `cargo test --release --offline -p tangents idle_frames -- --ignored --nocapture`
#[test]
#[ignore = "a measure: run by hand with --ignored --nocapture"]
fn idle_frames() {
    type Setup = fn(&mut Look, &mut Driver);
    let states: [(&str, Setup); 8] = [
        ("fresh project", |_, _| {}),
        ("paused mid-song, chord take waiting", |l, d| {
            msg(l, "roll-chords");
            play_then_pause(l, d, 2.0);
        }),
        ("paused, a part chosen", |l, d| {
            msg(l, "chords:parts:3");
            let id = l.app.projects.meta.sections.first().map(|s| s.id).expect("a part");
            let _ = l.app.update(Message::Section(crate::app::sections::SectionMsg::Play(id)));
            sound(l, d, 1.0);
            let _ = l.app.update(Message::TogglePlay);
        }),
        ("take waiting for its pick", |l, _| {
            msg(l, "rec:audio:stopped");
            l.app.shot_play = None;
        }),
        ("auto-automate lane hovered", |l, _| {
            msg(l, "auto:slider:stopped");
            let _ = l.app.update(Message::Auto(crate::app::autoauto::AutoMsg::Lane(crate::ui::scope_lane::LaneInput::Hover(true))));
        }),
        ("phone link on", |l, _| l.app.phone_start(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))),
        ("xy pads automated", |l, _| msg(l, "xy-path:both")),
        ("paused, an effect hissing on main", hissing),
    ];
    for (what, setup) in states {
        let Some((mut l, mut d)) = look_driven() else { return };
        setup(&mut l, &mut d);
        let _ = settle(&mut l, Some(&mut d));
        let (old, old_ms) = frames_per_second(&mut l, &mut d, 3.0, true);
        let (fps, ms) = frames_per_second(&mut l, &mut d, 3.0, false);
        println!("{what}: before {old:.1} frames/s ({old_ms:.1} ms each), now {fps:.1} frames/s ({ms:.1} ms each)");
    }
}


/// The first point (scanning rows of `x0..x1` from `y0` to `y1`, every 2 points) where the
/// window shows `cursor`.
fn find_cursor(l: &mut Look, (x0, x1): (f32, f32), (y0, y1): (f32, f32), cursor: iced::mouse::Interaction) -> Option<iced::Point> {
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let p = iced::Point::new(x, y);
            l.move_once(p);
            if l.interaction() == Some(cursor) {
                return Some(p);
            }
            x += 2.0;
        }
        y += 6.0;
    }
    None
}

#[test]
fn the_welcome_screen_with_its_glow_set_and_the_pointer_on_the_pad_moves_only_its_wordmark() {
    let Some(mut l) = look() else { return };
    msg(&mut l, "welcome");
    msg(&mut l, "glowpad:0.8,-0.6");
    // The look's window: 1440 by 900; the pad over the tiles' right edge, in the wordmark's band.
    let pad = find_cursor(&mut l, (1000.0, 1346.0), (60.0, 260.0), iced::mouse::Interaction::Grab).expect("the glow pad");
    l.rest_pointer(pad);
    let now = settle(&mut l, None);
    let m = moving(&mut l, now);
    assert_eq!(
        m,
        vec!["glow tick: welcome wordmark".to_string(), "sway tick: welcome spectrum".to_string()],
        "nothing new moves: the glow is still (only the welcome screen's own two ticks)"
    );
}

/// The wave behind the wordmark sways only while the window has the focus and the welcome
/// screen shows: unfocused, only the wordmark's glow tick is left; off the welcome screen,
/// nothing.
#[test]
fn the_welcome_sway_stops_without_the_focus_and_off_the_welcome_screen() {
    let Some(mut l) = look() else { return };
    msg(&mut l, "welcome");
    let _ = l.app.update(Message::Focus(false));
    let now = settle(&mut l, None);
    assert_eq!(moving(&mut l, now), vec!["glow tick: welcome wordmark".to_string()], "unfocused: no sway");
    let _ = l.app.update(Message::Focus(true));
    assert!(l.app.welcome_sways());
    rests("left the welcome screen", |l| {
        msg(l, "welcome");
        let _ = l.app.update(Message::Gallery(crate::app::gallery::GalleryMsg::New));
        assert!(l.app.gallery.welcome.is_none());
    });
}

#[test]
fn the_main_screen_with_the_glow_set_rests() {
    rests("main screen with glow", |l| msg(l, "glowpad:-1,1"));
    rests("main screen with glow, light", |l| {
        msg(l, "theme:light");
        msg(l, "glowpad:1,-0.4");
    });
}

#[test]
fn an_edge_handle_with_the_pointer_resting_on_it_rests() {
    let Some(mut l) = look() else { return };
    l.settle(&[]);
    let x = l.app.view.window_w - l.app.view.pane_w;
    let at = find_cursor(&mut l, (x - 160.0, x), (120.0, 600.0), iced::mouse::Interaction::ResizingHorizontally).expect("the right ‖");
    l.rest_pointer(at);
    let now = settle(&mut l, None);
    let m = moving(&mut l, now);
    assert!(m.is_empty(), "a hovered edge handle: still moving at rest: {m:?}");
}

#[test]
fn a_scrolled_inspector_rests_once_its_thumb_has_faded() {
    rests("inspector scrolled", |l| {
        step(l, "size=960x640");
        step(l, "wheel=860,460,-3");
        assert!(l.app.scroll_seen.is_some(), "the inspector took the turn");
        assert!(l.app.frame_reasons().contains(&"scroll fade"), "the thumb shows and fades");
    });
}

#[test]
fn the_piano_room_moves_only_its_flames_once_the_keys_are_up_and_the_notes_have_floated_off() {
    use crate::app::piano_room::RoomMsg;
    let Some(mut l) = look() else { return };
    let _ = l.app.update(Message::Room(RoomMsg::Enter));
    l.app.finish_slide();
    let _ = l.app.update(Message::Room(RoomMsg::Pointer(crate::ui::room3d::Input::Down(60, 90))));
    let t = Instant::now();
    let _ = l.app.update(Message::Tick(t));
    assert!(l.app.frame_reasons().contains(&"piano room"), "every frame while the key goes down");
    let _ = l.app.update(Message::Room(RoomMsg::Pointer(crate::ui::room3d::Input::Up(60))));
    let _ = l.app.update(Message::Tick(t + Duration::from_millis(300)));
    // The note floats off the screen (60 pt a second across the window).
    let _ = l.app.update(Message::Tick(t + Duration::from_secs(40)));
    let now = settle(&mut l, None);
    let m = moving(&mut l, now);
    let r = &l.app.room;
    assert_eq!(m, vec!["flame tick: piano room".to_string()], "only the flames' own tick ({} bars, keys down: {:?})", r.roll.bars.len(), r.sound.as_ref().map(|s| s.held()));
    // Back out: nothing at all.
    rests("left the piano room", |l| {
        let _ = l.app.update(Message::Room(RoomMsg::Enter));
        let _ = l.app.update(Message::Room(RoomMsg::Leave));
    });
}

#[test]
fn after_sliding_to_the_welcome_screen_and_back_the_app_rests() {
    rests("slid to welcome and back", |l| {
        let _ = l.app.update(Message::Gallery(crate::app::gallery::GalleryMsg::Home));
        assert!(l.app.sliding(), "a slide to the welcome screen");
        let _ = l.app.update(Message::Gallery(crate::app::gallery::GalleryMsg::Close));
        assert!(l.app.sliding() && l.app.gallery.welcome.is_none(), "and back, sliding");
    });
}

#[test]
fn ripples_and_a_todos_outline_rest_once_they_have_spread_and_faded() {
    rests("ripples: a grand set", |l| msg(l, "todo-ripple:300,200:grand"));
    rests("ripples: four sets", |l| {
        for x in [100, 300, 500, 700] {
            msg(l, &format!("todo-ripple:{x},200"));
        }
    });
    rests("a to-do's region outlined", |l| {
        let _ = l.app.update(Message::Todo(crate::app::todo_pick::TodoMsg::Start));
        let _ = l.app.update(Message::Todo(crate::app::todo_pick::TodoMsg::Cancel));
        l.app.projects.edit_jottings(|m| {
            crate::model::jottings::add_todo(&mut m.todos, "here", 1);
            m.todos[0].region = Some(crate::model::jottings::Region::of((100.0, 100.0, 200.0, 120.0), 1440.0, 900.0));
        });
        let id = l.app.projects.meta.todos[0].id;
        let _ = l.app.update(Message::Todo(crate::app::todo_pick::TodoMsg::Show(id)));
        assert!(l.app.frame_reasons().contains(&"to-do outline"));
    });
}

#[test]
fn what_an_apply_lit_rests_once_it_has_faded() {
    rests("a loop's chords applied, their part lit", |l| {
        msg(l, "events:pick");
        let _ = l.app.update(Message::Events(crate::app::events::EventsMsg::ApplyChords));
        assert!(l.app.lit.is_some() && l.app.busy_reasons().contains(&"status"));
    });
}

#[test]
fn pick_mode_waiting_for_a_drag_rests() {
    rests("creating a to-do: picking", |l| {
        msg(l, "todo-start");
        assert!(matches!(l.app.todo.phase, Some(crate::app::todo_pick::Phase::Picking)));
    });
}

#[test]
fn a_completion_sound_rests_once_its_run_is_played_and_its_notes_end() {
    rests_driven("completion sound", |l, d| {
        l.app.look.prefs.chime = true;
        msg(l, "todo-chime");
        assert!(l.app.chime_live());
        sound(l, d, 0.3);
    });
    rests_driven("completion sound: two runs, the grand one", |l, d| {
        l.app.look.prefs.chime = true;
        msg(l, "todo-chime");
        msg(l, "todo-chime:grand");
        sound(l, d, 0.3);
    });
}

/// What folds turns its chevron in the window (also where opening builds what it is in anew: the
/// events lanes), asking for frames while it does and no longer.
#[test]
fn a_chevron_turns_as_something_opens_and_then_asks_for_nothing() {
    use crate::app::events::EventsMsg;
    let Some(mut l) = look() else { return };
    let mut now = settle(&mut l, None);
    let folds: [(&str, fn() -> Message); 2] = [("the drums", || Message::ToggleDrums), ("the events lanes", || Message::Events(EventsMsg::Open))];
    for (what, fold) in folds {
        for _ in 0..2 {
            let mut asks = |still: bool| {
                crate::ui::chevron::still(still);
                let _ = l.app.update(fold());
                // (The first redraw answers what opening itself sends.)
                now += STEP;
                let _ = l.after_redraw(now);
                let turning = l.after_redraw(now + STEP).0.is_some();
                now += SETTLE;
                let _ = l.after_redraw(now);
                (turning, l.after_redraw(now).0.is_some())
            };
            assert_eq!(asks(false), (true, false), "{what}");
            assert_eq!(asks(true), (false, false), "{what}: nothing but the chevron asked");
        }
    }
}
