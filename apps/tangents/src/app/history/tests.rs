use crate::app::{Message, Projects, Tangents};
use crate::history::Keep;
use crate::model::project::Store;
use crate::model::shapes::{Anchor, Pt, Shape};
use crate::tempdir::TempDir;
use serde_json::Value;

/// The app on the last project of `store` (a new one the first time).
fn boot(store: &Store) -> Tangents {
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    Tangents::with(studio, projects)
}

/// What every update ends with.
fn settle(a: &mut Tangents) {
    a.sync();
    a.history_sync();
}

fn steps(a: &Tangents) -> usize {
    a.projects.history.as_ref().unwrap().read(|t| t.len())
}

fn head_label(a: &Tangents) -> String {
    let h = a.projects.history.as_ref().unwrap();
    h.flush();
    h.read(|t| t.head().and_then(|id| t.step(id)).map(|s| s.label.clone()).unwrap_or_default())
}

/// The document as it is kept: without the view (selection, zoom), the live input flags and
/// the name (its file's), which undo leaves as they are.
fn doc(a: &Tangents) -> Value {
    let mut v = serde_json::to_value(a.studio.engine.session()).unwrap();
    let m = v.as_object_mut().unwrap();
    m.remove("edit");
    m.remove("name");
    for t in m.get_mut("tracks").unwrap().as_array_mut().unwrap() {
        let mx = t.get_mut("mixer").unwrap().as_object_mut().unwrap();
        mx.remove("input_monitor");
        mx.remove("record_arm");
    }
    v
}

fn line(at: f64) -> Shape {
    Shape::new(0, vec![Anchor::corner(Pt::new(at, 3.0)), Anchor::corner(Pt::new(at + 2.0, 5.0))])
}

/// Every undoable action is one step: an action, a gesture (once it ends), a canvas edit, a
/// track setting kept under a canvas mark.
#[test]
fn every_undoable_action_is_one_history_step() {
    let dir = TempDir::new("tangents-history-app");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    assert_eq!(steps(&a), 1, "the history starts at the project as opened");
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    settle(&mut a);
    assert_eq!((steps(&a), head_label(&a).as_str()), (2, "bars"));
    let key = a.studio.gesture("tempo");
    a.studio.set_tempo(&key, 121.0).unwrap();
    settle(&mut a);
    a.studio.set_tempo(&key, 124.0).unwrap();
    settle(&mut a);
    assert_eq!(steps(&a), 2, "not while the gesture goes on");
    a.studio.end_gesture();
    settle(&mut a);
    assert_eq!((steps(&a), head_label(&a).as_str()), (3, "tempo"), "the whole drag, one step");
    a.edit_shapes("draw-shape", vec![line(0.0)]);
    settle(&mut a);
    assert_eq!((steps(&a), head_label(&a).as_str()), (4, "draw shape"));
    let t = a.studio.synth;
    let key = a.studio.gesture("settings");
    let mark = a.new_mark();
    let mut s = a.settings_of(t);
    s.keep_pitch = true;
    let mut all = a.projects.meta.tracks.clone();
    crate::model::settings::put(&mut all, t.0, s);
    a.projects.set_tracks(all);
    a.mark_settings(&key, mark).unwrap();
    a.studio.end_gesture();
    settle(&mut a);
    assert_eq!(steps(&a), 5, "a mark of settings alone is a step");
    // Undo and redo move the current step; they add none.
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(head_label(&a), "tempo");
    let _ = a.update(Message::Redo);
    assert_eq!((steps(&a), head_label(&a).as_str()), (5, "draw shape"));
    // An edit after an undo starts a branch; the step undone stays.
    a.studio.action("bars", |s, k| s.set_bars(k, 3)).unwrap();
    settle(&mut a);
    assert_eq!(steps(&a), 6);
    let h = a.projects.history.as_ref().unwrap();
    h.flush();
    assert_eq!(h.read(|t| t.branched().len()), 1);
}

/// Undo reaches back past a restart, step by step, each state as it was; redo comes back.
#[test]
fn undo_and_redo_reach_across_a_restart() {
    let dir = TempDir::new("tangents-history-app");
    let store = Store::new(dir.to_path_buf());
    let mut states = Vec::new();
    {
        let mut a = boot(&store);
        states.push((doc(&a), a.canvas.shapes.len()));
        for i in 0..3 {
            a.studio.action("bars", |s, k| s.set_bars(k, 2 + i)).unwrap();
            settle(&mut a);
            states.push((doc(&a), a.canvas.shapes.len()));
            a.edit_shapes("draw-shape", (0..=i).map(|n| line(n as f64 * 4.0)).collect());
            settle(&mut a);
            states.push((doc(&a), a.canvas.shapes.len()));
        }
        a.projects.save(&mut a.studio).unwrap();
    }
    let mut a = boot(&store);
    assert!(!a.studio.engine.can_undo(), "nothing in memory");
    assert_eq!(steps(&a), 7, "the opened state is the last step");
    assert_eq!(doc(&a), states[6].0);
    for k in (0..6).rev() {
        let _ = a.update(Message::Undo);
        assert_eq!(a.status.as_ref().map(|s| s.0.clone()), None);
        assert_eq!(doc(&a), states[k].0, "step {k}, deep");
        assert_eq!(a.canvas.shapes.len(), states[k].1, "its shapes");
        assert_eq!(a.projects.meta.shapes.len(), states[k].1);
    }
    let _ = a.update(Message::Undo);
    assert_eq!(doc(&a), states[0].0, "nothing before the first step");
    for (k, (state, shapes)) in states.iter().enumerate().skip(1) {
        let _ = a.update(Message::Redo);
        assert_eq!(doc(&a), *state, "redo {k}");
        assert_eq!(a.canvas.shapes.len(), *shapes);
    }
    assert_eq!(steps(&a), 7, "walking adds no steps");
    // And once more after another restart, from the middle.
    for _ in 0..3 {
        let _ = a.update(Message::Undo);
    }
    a.projects.save(&mut a.studio).unwrap();
    drop(a);
    let mut a = boot(&store);
    assert_eq!(doc(&a), states[3].0);
    let _ = a.update(Message::Redo);
    assert_eq!(doc(&a), states[4].0, "redo after reopening");
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(doc(&a), states[2].0);
}

/// Audio a kept step uses stays; a trim that keeps none of them sends it to the trash.
#[test]
fn audio_stays_while_a_step_uses_it_and_a_trim_frees_it() {
    let dir = TempDir::new("tangents-history-app");
    let outside = TempDir::new("tangents-history-loop");
    let trash = TempDir::new("tangents-history-trash");
    let store = Store::new(dir.to_path_buf());
    let wav = outside.join("loop.wav");
    let samples: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    crate::audio_tracks::fixtures::write_wav(&wav, &samples, 48_000).unwrap();
    let mut a = boot(&store);
    let project = store.dir(&a.projects.meta.id);
    a.studio.action("audio", |s, k| s.import_audio(k, wav.to_str().unwrap()).map(drop)).unwrap();
    settle(&mut a);
    a.projects.save(&mut a.studio).unwrap();
    let copies = || std::fs::read_dir(project.join("Audio Files")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(copies(), 1, "the loop is in the project");
    let _ = a.update(Message::Undo);
    a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
    settle(&mut a);
    a.projects.save(&mut a.studio).unwrap();
    a.trim_history(Keep::Steps(100), Some(trash.to_path_buf())).unwrap();
    assert_eq!(copies(), 1, "a step kept still uses it");
    // The import step reads back, its audio found in the project once the original is gone.
    std::fs::remove_file(&wav).unwrap();
    a.trim_history(Keep::Nothing, Some(trash.to_path_buf())).unwrap();
    assert_eq!(copies(), 0, "nothing kept uses it");
    assert_eq!(std::fs::read_dir(&*trash).unwrap().count(), 1, "in the trash");
    assert_eq!(steps(&a), 1);
    assert!(!a.studio.engine.can_undo());
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.bars(), 4, "nothing to undo; the project as it is");
}
