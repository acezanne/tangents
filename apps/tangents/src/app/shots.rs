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
    if cycles(app, plan.scene) || audio(app, plan.scene) {
        return;
    }
    // A selection, to show what selected notes look like.
    app.view.selection = app.notes.iter().copied().filter(|n| n.pitch >= 72).collect();
    app.view.needs_centre = true;
    match plan.scene {
        Scene::Collapsed => {
            app.view.folded_drums.push(app.studio.base_drums.0);
            app.view.synth_open = false;
        }
        Scene::Menu => {
            let _ = app.dispatch(Message::KeyPanel(super::key_panel::KeyMsg::Toggle));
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
        Scene::PanelDrums | Scene::PanelMain | Scene::PanelFxMenu | Scene::PanelFx | Scene::PanelXy => panel(app, plan.scene),
        Scene::PanelMeters | Scene::SoloDim => {
            shapes(app, Scene::CanvasShapes);
            app.view.shape_sel.clear();
            mixed(app, plan.scene);
        }
        Scene::Drums2Mixer => {
            shapes(app, Scene::CanvasShapes);
            app.view.shape_sel.clear();
            second_drums(app);
            mixed(app, Scene::PanelMeters);
            let t = app.studio.drum_tracks()[0].track;
            app.meters.show(Some(t), -11.0, -6.0, 0.6);
            let r = app.studio.action("sends", |s, k| {
                s.set_send(k, crate::model::mix::Channel::Inst(0), 0, -14.0)?;
                s.set_send(k, crate::model::mix::Channel::Inst(0), 1, -26.0)
            });
            app.report(r);
            app.sync();
        }
        Scene::Drums2Stacked | Scene::Drums2Hide | Scene::Drums2Ghost => {
            let t = second_drums(app);
            if plan.scene != Scene::Drums2Stacked {
                app.projects.toggle_hide_unused(t);
                app.view.lane_open = false;
            }
            if plan.scene == Scene::Drums2Ghost {
                // Over the default grid's snare row, on the third 16th (empty).
                let base = app.studio.base_drums;
                let rows = app.drum_rows(base);
                let y = crate::model::drums::row_top_in(&rows, 1, app.drum_row_h_of(base)).unwrap_or(0.0) + 8.0;
                let x = app.view.vp.x_of(480) + 6.0;
                app.shot_point = Some((base, iced::Point::new(x, y)));
            }
        }
        Scene::Spectrum => {
            let rate = app.studio.engine.session().sample_rate.as_f64() as f32;
            if app.spectrum.style == crate::model::project::Visual::Off {
                app.spectrum.set_style(crate::model::project::Visual::Spectrum);
            }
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

/// The audio scenes (on the populated project); false for the others.
fn audio(app: &mut Tangents, scene: Scene) -> bool {
    use crate::audio_tracks::fixtures;
    use crate::model::mix::Channel;
    if !matches!(scene, Scene::AudioLanes | Scene::AudioOneShot | Scene::AudioMixer | Scene::AudioDrop | Scene::AudioKeep) {
        return false;
    }
    let dir = crate::tempdir::TempDir::new("tangents-shot-audio");
    let r = (|| -> Result<(soundcraft_engine::model::TrackId, soundcraft_engine::model::TrackId), String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let s = &mut app.studio;
        s.action("bars", |s, k| s.set_bars(k, 4))?;
        let rate = s.engine.session().sample_rate.hz();
        let (beat, field) = (dir.join("break.wav"), dir.join("harbour at dusk.wav"));
        fixtures::write_wav(&beat, &fixtures::beat(s.bar_seconds(), rate, s.bpm()), rate)?;
        fixtures::write_wav(&field, &fixtures::field(9.0, rate), rate)?;
        let l = s.action("drop", |s, k| s.import_audio(k, &beat.to_string_lossy()))?;
        let o = s.action("drop", |s, k| s.import_audio(k, &field.to_string_lossy()))?;
        s.action("move", |s, k| s.change_audio(k, o, |l| l.start = 1.0))?;
        if scene == Scene::AudioOneShot {
            s.action("pitch", |s, k| s.change_audio(k, o, |l| l.semitones = -3.0))?;
        }
        Ok((l, o))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let (l, o) = match r {
        Ok(x) => x,
        Err(e) => {
            app.report(Err(e));
            return true;
        }
    };
    app.sync();
    app.view.lane_open = false;
    app.view.needs_centre = true;
    let ch = if matches!(scene, Scene::AudioOneShot | Scene::AudioKeep) { Channel::Audio(o.0) } else { Channel::Audio(l.0) };
    if scene == Scene::AudioKeep {
        let _ = app.dispatch(Message::Override(o.0, super::settings::Ov::Keep(Some(crate::model::settings::Keep::Repeat))));
    }
    app.set_tab(ch);
    match scene {
        Scene::AudioMixer => {
            app.meters.show(Some(l), -9.0, -4.0, 0.6);
            app.meters.show(Some(o), -18.0, -12.0, 0.2);
            app.meters.show(Some(app.studio.base_drums), -10.0, -6.0, 0.5);
        }
        Scene::AudioDrop => app.drop_hover = true,
        _ => {}
    }
    true
}

/// The cycles scenes (on the populated project); false for the others.
fn cycles(app: &mut Tangents, scene: Scene) -> bool {
    use super::settings::Ov;
    use crate::model::grid::Grid;
    match scene {
        Scene::CyclesCentred | Scene::CyclesCentredFolded => {
            let r = app.studio.action("bars", |s, k| s.set_bars(k, 1));
            app.report(r);
            app.sync();
            app.view.synth_open = scene == Scene::CyclesCentred;
            // A little under the default zoom, so the bar (and its "+") fits centred beside the
            // open panel in the 1280-point window; at the default it slides left just enough.
            app.view.needs_fit = false;
            app.view.vp.px_per_beat = 112.0;
        }
        Scene::CyclesOverride => {
            let t = app.studio.synth;
            let _ = app.dispatch(Message::Override(t.0, Ov::Root(Some(2))));
            app.view.head_open = Some(crate::state::HeadPanel::Overrides);
        }
        Scene::CyclesGridMenu => {
            app.view.popup = Some(Popup::Grid);
            app.view.grid_text = "13".into();
        }
        Scene::CyclesDrumsOdd => {
            let t = second_drums(app);
            let seven = Grid { den: 7, triplet: false };
            let _ = app.dispatch(Message::Override(t.0, Ov::Grid(Some(seven))));
            let steps = seven.steps_in(app.studio.ticks_per_bar());
            let r = app.studio.action("odd", |s, k| {
                for row in [4, 7, 10] {
                    for i in 0..16 {
                        s.set_drum_hit(k, row, i * 240, 240, false)?;
                    }
                }
                for k7 in 0..14 {
                    let row = if k7 % 7 == 0 || k7 % 7 == 3 { 4 } else { 7 };
                    s.set_drum_hit(k, row, steps.at(k7), steps.len(k7), true)?;
                }
                Ok(())
            });
            app.report(r);
            app.view.lane_open = false;
            app.sync();
        }
        Scene::CyclesColour => {
            app.view.popup = Some(Popup::Colour);
        }
        _ => return false,
    }
    true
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

/// Adds a second drum track (the other kit) with a hat and rim pattern; returns it.
fn second_drums(app: &mut Tangents) -> soundcraft_engine::model::TrackId {
    use crate::model::drums::{DRUM_SAMPLER, DRUM_SYNTH};
    let other = if app.studio.instrument(app.studio.base_drums).as_deref() == Some(DRUM_SAMPLER) { DRUM_SYNTH } else { DRUM_SAMPLER };
    let r = app.studio.action("drums", |s, k| s.add_drum_track(k, other));
    let Ok(t) = r else {
        app.report(r.map(drop));
        return app.studio.base_drums;
    };
    app.studio.focus_drums(t);
    let r = app.studio.action("hits", |s, k| {
        for i in 0..16 {
            s.set_drum_hit(k, 7, i * 240, 240, i % 2 == 0)?;
        }
        for i in [3, 7, 11, 15] {
            s.set_drum_hit(k, 4, i * 240, 240, true)?;
        }
        s.set_drum_hit(k, 10, 0, 240, true).map(drop)
    });
    app.report(r);
    app.studio.toggle_row_mute(5);
    app.sync();
    t
}

/// The panel's tabs and effects on the populated project.
fn panel(app: &mut Tangents, scene: Scene) {
    use crate::app::mixer::MixMsg;
    use crate::model::mix::Channel;
    let fx = |name: &str| crate::mixer::builtin_effects().into_iter().find(|p| p.name.contains(name)).map(|p| p.id);
    match scene {
        Scene::PanelDrums => {
            for row in [5, 12] {
                let _ = app.dispatch(Message::ToggleRowMute(row));
            }
            let _ = app.dispatch(Message::Mix(MixMsg::Tab(Channel::Drums)));
            app.view.pad = 1;
            let r = app.studio.action("pads", |s, k| {
                for (id, v) in [("sd_tune", 3.0), ("sd_decay", 62.0), ("sd_pan", -20.0), ("hh_level", -9.0), ("oh_level", -12.0), ("cp_level", -4.0)]
                {
                    s.set_drum_param(k, id, v)?;
                }
                Ok(())
            });
            app.report(r);
        }
        Scene::PanelXy => {
            let r = app.studio.action("sends", |s, k| {
                s.set_send(k, Channel::Inst(0), 0, -14.0)?;
                s.set_send(k, Channel::Inst(0), 1, -31.0)
            });
            app.report(r);
        }
        Scene::PanelMain => {
            let _ = app.dispatch(Message::Mix(MixMsg::Tab(Channel::Main)));
            let _ = app.dispatch(Message::Mix(MixMsg::SetAux(0, "plate_reverb".into())));
            let _ = app.dispatch(Message::Mix(MixMsg::SetAux(1, "mod_delay".into())));
            app.view.aux_open = Some(0);
            if let Some(id) = fx("limit").or_else(|| fx("comp")) {
                let _ = app.dispatch(Message::Mix(MixMsg::AddFx(id)));
            }
            app.view.fx_open.clear();
        }
        Scene::PanelFxMenu => {
            let _ = app.dispatch(Message::Mix(MixMsg::Tab(Channel::Drums)));
            app.view.popup = Some(Popup::Fx);
        }
        _ => {
            let _ = app.dispatch(Message::Mix(MixMsg::Tab(Channel::Main)));
            for name in ["eq", "reverb"] {
                if let Some(id) = fx(name) {
                    let _ = app.dispatch(Message::Mix(MixMsg::AddFx(id)));
                }
            }
            app.view.fx_open = [1].into();
            app.view.synth_open = true;
        }
    }
    app.sync();
}

/// Volumes, pans, meters (fixed readings) on three instruments; for `SoloDim`, the second soloed.
fn mixed(app: &mut Tangents, scene: Scene) {
    use crate::app::mixer::MixMsg;
    use crate::model::mix::Channel;
    let r = app.studio.action("mix", |s, k| {
        for (ch, db, pan) in [
            (Channel::Inst(0), -2.0, -0.3),
            (Channel::Inst(1), -6.5, 0.4),
            (Channel::Inst(2), -4.0, 0.0),
            (Channel::Drums, -1.5, 0.0),
            (Channel::Main, -3.0, 0.0),
        ] {
            s.set_volume(k, ch, db)?;
            if ch != Channel::Main {
                s.set_pan(k, ch, pan)?;
            }
        }
        Ok(())
    });
    app.report(r);
    if scene == Scene::SoloDim {
        let _ = app.dispatch(Message::Mix(MixMsg::Solo(Channel::Inst(1))));
        let _ = app.dispatch(Message::Mix(MixMsg::Tab(Channel::Inst(1))));
    } else {
        let tracks: Vec<_> = app.studio.instruments().iter().map(|i| i.track).chain([app.studio.drums]).collect();
        for (t, (level, peak, flash)) in tracks.into_iter().zip([(-9.0, -5.0, 0.0), (-14.0, -11.0, 0.0), (-7.0, -6.5, 0.9), (-4.0, -1.5, 0.4)]) {
            app.meters.show(Some(t), level, peak, flash);
        }
        app.meters.show(None, -5.0, -2.5, 0.2);
        app.meters.frozen = true;
    }
    app.sync();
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
    app.main_window_task(window::screenshot).map(Message::Screenshot)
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
