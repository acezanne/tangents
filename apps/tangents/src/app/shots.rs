//! The screenshot modes inside the app: setting the scene, waiting for it to settle, capturing.

use super::{Message, Part, Tangents};
use crate::shot::{self, Plan, Scene};
use crate::state::Popup;
use iced::{Task, window};
use soundcraft_mix::INSTRUMENT_SLOT;
use soundcraft_playback::MeterSnapshot;
use std::time::Instant;

/// Puts the scene on screen (before the first frame).
pub fn stage(app: &mut Tangents, plan: &Plan) {
    if matches!(plan.scene, Scene::Plain | Scene::Surge) {
        return;
    }
    if plan.scene == Scene::Canvas {
        let _ = app.dispatch(Message::SetEditor(crate::state::Editor::Canvas));
        return;
    }
    let r = crate::demo::fill(&mut app.studio);
    app.report(r);
    app.sync();
    // A selection, to show what selected notes look like.
    app.view.selection = app.notes.iter().copied().filter(|n| n.pitch >= 72).collect();
    app.view.needs_centre = true;
    match plan.scene {
        Scene::Collapsed => {
            app.view.drums_collapsed = true;
            app.view.synth_open = false;
        }
        Scene::Menu => {
            app.view.popup = Some(Popup::Mode);
            app.view.mode_filter = "min".into();
        }
        Scene::DrumMenu => app.view.popup = Some(Popup::DrumInstrument),
        Scene::Scroll => {
            let r = app.studio.action("bars", |s, k| s.set_bars(k, 8));
            app.report(r);
            app.sync();
            // Opened at two bars: the default zoom, then lengthened, so it overflows.
            app.view.needs_fit = false;
            app.view.vp.scroll_x = 700.0;
        }
        Scene::DrumMute => {
            // The clap and the closed hat muted; the pointer over the snare's name.
            for row in [3, 7] {
                let _ = app.dispatch(Message::ToggleRowMute(row));
            }
            app.shot_hover = Some((1, crate::model::drums::GutterZone::Name));
        }
        Scene::Typing => app.view.popup = Some(Popup::Projects),
        Scene::Spectrum => {
            let rate = app.studio.engine.session().sample_rate.as_f64() as f32;
            app.spectrum.on = true;
            app.spectrum.show(&crate::ui::spectrum::demo_signal(rate, crate::ui::spectrum::FFT_N), rate);
            let _ = app.dispatch(Message::SetSwing(0.54));
        }
        Scene::Automation | Scene::AutomationCollapsed => automate(app, plan.scene == Scene::AutomationCollapsed),
        Scene::CanvasShapes | Scene::CanvasPlaying | Scene::RollGhosts => shapes(app, plan.scene),
        Scene::CanvasAnchors | Scene::CanvasBox | Scene::CanvasTransformed => {
            shapes(app, Scene::CanvasShapes);
            edited(app, plan.scene);
        }
        _ => {}
    }
}

/// The demo's shapes in three instruments; the canvas shown (one shape selected, or playing
/// mid-arrangement), or the piano roll with the first instrument's shapes as ghosts.
fn shapes(app: &mut Tangents, scene: Scene) {
    for _ in 0..2 {
        let _ = app.dispatch(Message::AddInstrument);
    }
    app.edit_shapes("demo", crate::demo::shapes());
    app.set_active(0);
    app.view.selection.clear();
    app.sync();
    match scene {
        Scene::RollGhosts => {
            // Only the hand-drawn bass, so the roll centres where the ghosts are.
            let melody: Vec<_> = app.notes.iter().copied().filter(|n| n.pitch >= 60).collect();
            let r = app.studio.action("melody", |s, k| s.delete_notes(k, &melody));
            app.report(r);
            app.sync();
            app.view.needs_centre = true;
        }
        Scene::CanvasPlaying => {
            let _ = app.dispatch(Message::SetEditor(crate::state::Editor::Canvas));
            app.shot_play = Some(app.studio.ticks_per_bar() + app.studio.ticks_per_beat() * 3 / 2);
        }
        _ => {
            let _ = app.dispatch(Message::SetEditor(crate::state::Editor::Canvas));
            app.view.canvas_tool = crate::state::CanvasTool::Select;
            app.view.shape_sel = vec![5];
        }
    }
}

/// Shape editing on the demo's shapes: an anchor's handles, a box around a selection, and
/// shapes transformed through the box's maths.
fn edited(app: &mut Tangents, scene: Scene) {
    use crate::model::transform::{Affine, mirror_pitch, transformed};
    match scene {
        Scene::CanvasAnchors => {
            app.view.shape_sel = vec![5];
            app.view.anchor_sel = Some(1);
        }
        Scene::CanvasBox => {
            app.view.shape_sel = vec![1, 2, 3, 4];
            app.view.anchor_sel = None;
        }
        _ => {
            // On the screen, as a drag on the box would do it: the arpeggio lines turned a
            // little, the second pad line skewed, the curve upside down.
            let v = app.canvas_view();
            let mut all = app.canvas.shapes.clone();
            let turn = |i: usize, deg: f64, all: &[crate::model::shapes::Shape]| {
                let r = v.sel_rect(all, &[i]).map_or((0.0, 0.0), |r| r.centre());
                Affine::rotate_about(deg.to_radians(), r.0, r.1).conjugate(&v.affine())
            };
            for (i, deg) in [(3, -35.0), (4, 25.0)] {
                let m = turn(i, deg, &all);
                all[i] = transformed(&all[i], &m);
            }
            if let Some(r) = v.sel_rect(&all, &[2]) {
                let m = Affine::skew_y(0.12, r.x0).conjugate(&v.affine());
                all[2] = transformed(&all[2], &m);
            }
            all[5] = mirror_pitch(std::slice::from_ref(&all[5])).remove(0);
            app.edit_shapes("demo-transform", all);
            app.view.shape_sel = vec![3];
        }
    }
}

/// A cutoff sweep over the two bars and a resonance swell, the lane on the cutoff.
fn automate(app: &mut Tangents, folded: bool) {
    let bar = app.studio.ticks_per_bar();
    let q = bar / 4;
    let r = app.studio.action("automation", |s, k| {
        for (t, v) in [(0, 320.0), (2 * q, 1400.0), (bar, 5200.0), (bar + 2 * q, 900.0), (2 * bar - q, 7800.0)] {
            s.add_point(k, "cutoff", t, v)?;
        }
        for (t, v) in [(0, 20.0), (2 * bar, 70.0)] {
            s.add_point(k, "resonance", t, v)?;
        }
        Ok(())
    });
    app.report(r);
    app.sync();
    app.show_in_lane("cutoff");
    app.view.lane_selection = app.lane_points.get(2).map(|p| vec![p.at]).unwrap_or_default();
    app.view.focus = if folded { crate::state::Focus::Notes } else { crate::state::Focus::Lane };
    app.view.selection.clear();
    app.view.lane_open = !folded;
    app.player.locate(app.studio.samples_at(bar + q));
}

/// The screenshot clock, run from the upkeep tick.
pub fn tick(app: &mut Tangents, now: Instant) -> Task<Message> {
    let Some(shot) = &app.shot else { return Task::none() };
    let (setup, running, due) = (shot.surge_due(now), shot.is_surge() && shot.surge_started, shot.due(now));
    if setup {
        start_surge(app);
    }
    if running {
        let mut snap = MeterSnapshot::default();
        if app.player.take_meters(&mut snap)
            && let (Some(t), Some(shot)) = (snap.tracks.get(&app.studio.synth), &mut app.shot)
        {
            shot.peak = shot.peak.max(t.peak[0]).max(t.peak[1]);
        }
    }
    if !due {
        return Task::none();
    }
    if let Some(shot) = &mut app.shot {
        shot.requested = true;
    }
    window::latest().and_then(window::screenshot).map(Message::Screenshot)
}

/// `--screenshot-surge`: Surge XT as the synth, playing, its editor open.
fn start_surge(app: &mut Tangents) {
    let surge = app.studio.find_surge_vst3();
    let result = match surge {
        Some(surge) => {
            let _ = crate::demo::fill(&mut app.studio);
            let _ = app.dispatch(Message::SetInstrument(Part::Synth, surge));
            app.sync();
            if !app.player.is_playing() {
                app.toggle_play();
            }
            let _ = app.dispatch(Message::OpenEditor(Part::Synth));
            if app.status.is_some() { Err(app.status.clone().map(|s| s.0).unwrap_or_default()) } else { Ok(()) }
        }
        None => Err("no Surge XT VST3 found".into()),
    };
    if let Some(shot) = &mut app.shot {
        shot.surge_started = true;
        shot.editor = Some(result);
    }
}

pub fn taken(app: &mut Tangents, s: &window::Screenshot) -> Task<Message> {
    let Some(shot) = app.shot.take() else { return Task::none() };
    if shot.is_surge() {
        let editor = match &shot.editor {
            Some(Ok(())) => "Ok".to_string(),
            Some(Err(e)) => format!("Err({e})"),
            None => "not tried".to_string(),
        };
        let open = app.player.editor_open(app.studio.synth, INSTRUMENT_SLOT);
        println!(
            "tangents --screenshot-surge: open_editor {editor}, editor_open {open}, track peak {:.4}, update on main thread {}, status {:?}",
            shot.peak,
            app.on_main_thread,
            app.status.as_ref().map(|s| &s.0)
        );
    }
    match shot::save(shot.path(), s) {
        Ok(()) => println!("screenshot: {} ({}x{} px, scale {})", shot.path().display(), s.size.width, s.size.height, s.scale_factor),
        Err(e) => eprintln!("screenshot: {e}"),
    }
    app.player.close_editors();
    app.player.stop();
    iced::exit()
}
