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

/// How a project is looked at and what it is called are no undo steps: saved with only those
/// changed, it opens on the step it was left on, and the first undo undoes that step.
#[test]
fn a_project_saved_with_only_its_view_changed_opens_on_the_step_it_was_left_on() {
    let dir = TempDir::new("tangents-history-view");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    settle(&mut a);
    a.projects.save(&mut a.studio).unwrap();
    let left = (steps(&a), head_label(&a));
    a.projects.rename("another name");
    a.projects.set_height(a.studio.synth, Some(77.0));
    a.projects.set_tab(crate::model::mix::Channel::Inst(0));
    a.projects.save(&mut a.studio).unwrap();
    drop(a);
    let mut a = boot(&store);
    assert_eq!(a.projects.meta.name, "another name", "the view as saved");
    assert_eq!((steps(&a), head_label(&a)), left, "no step for it");
    let before = doc(&a);
    let _ = a.update(Message::Undo);
    assert_ne!(doc(&a), before, "the first undo undoes the last step");
}

/// A step taken back for good (a take thrown away, whose files go) is not what redo leads to,
/// now or after the project is opened anew.
#[test]
fn a_step_taken_back_for_good_is_never_redone() {
    let dir = TempDir::new("tangents-history-forget");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    settle(&mut a);
    let kept = doc(&a);
    a.studio.action("bars", |s, k| s.set_bars(k, 3)).unwrap();
    settle(&mut a);
    assert_eq!(steps(&a), 3);
    a.history(false);
    a.drop_redo();
    settle(&mut a);
    assert_eq!((doc(&a), steps(&a)), (kept.clone(), 2), "taken back, and out of the history");
    let _ = a.update(Message::Redo);
    assert_eq!(doc(&a), kept, "nothing to redo");
    a.projects.save(&mut a.studio).unwrap();
    drop(a);
    let mut a = boot(&store);
    assert_eq!(steps(&a), 2, "nor after a restart");
    let _ = a.update(Message::Redo);
    assert_eq!(doc(&a), kept);
    // What is done next follows the step kept.
    a.studio.action("bars", |s, k| s.set_bars(k, 4)).unwrap();
    settle(&mut a);
    let _ = a.update(Message::Undo);
    assert_eq!(doc(&a), kept);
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

// ---- forks and the timeline ------------------------------------------------------------------

use crate::app::history::timeline::{self, Kind};
use crate::app::rewind::RewindMsg;
use crate::ui::rewind::RewindInput;

fn rows(a: &Tangents) -> Vec<timeline::Row> {
    let h = a.projects.history.as_ref().unwrap();
    h.flush();
    h.read(timeline::rows)
}

/// A drag over row `r` (not scrolled).
fn drag_to(r: usize) -> RewindInput {
    RewindInput::Drag(crate::ui::rewind::row_y(r, 0.0))
}

fn input(a: &mut Tangents, i: RewindInput) {
    let _ = a.update(Message::Rewind(RewindMsg::Input(i)));
}

fn row_labels(a: &Tangents) -> Vec<String> {
    rows(a)
        .iter()
        .map(|r| match r.kind {
            Kind::Fork { steps } => format!("fork {} {steps}", r.label),
            Kind::Line => format!("{}{}{}", r.label, if r.here { " <" } else { "" }, if r.later { " later" } else { "" }),
            Kind::Artifact { missing } => format!("mixdown {}{}", r.label, if missing { " missing" } else { "" }),
        })
        .collect()
}

/// [`row_labels`] with the mixdowns' markers, as the timeline shows them.
fn shown_labels(a: &Tangents) -> Vec<String> {
    a.projects.history.as_ref().unwrap().flush();
    a.rewind_rows()
        .iter()
        .map(|r| match r.kind {
            Kind::Fork { steps } => format!("fork {} {steps}", r.label),
            Kind::Line => format!("{}{}", r.label, if r.here { " <" } else { "" }),
            Kind::Artifact { missing } => format!("mixdown {} · {}{}", r.label, r.detail, if missing { " (dim)" } else { "" }),
        })
        .collect()
}

/// A WAV of `secs` seconds of silence (48 kHz, 16-bit stereo) at `path`.
fn wav(path: &std::path::Path, secs: f64) {
    let data = (secs * 192_000.0) as u32;
    let mut b: Vec<u8> = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(48_000u32.to_le_bytes());
    b.extend(192_000u32.to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    b.extend(vec![0u8; data as usize]);
    std::fs::write(path, b).unwrap();
}

/// A mixdown is a marker on the timeline above the step it was made at, not a step: undo keeps
/// it, a press shows its file (no step loaded), a missing file dims it and the press does
/// nothing, a trim keeps it (by its time), and it is in the tangents file after reopening.
#[test]
fn a_mixdown_is_a_marker_on_the_timeline_that_shows_its_file_and_outlives_a_trim() {
    let dir = TempDir::new("tangents-history-mixdown");
    let out = TempDir::new("tangents-history-mixdown-out");
    let store = Store::new(dir.to_path_buf());
    let file = out.join("night drive.wav");
    {
        let mut a = boot(&store);
        for n in [2, 3] {
            a.studio.action("bars", |s, k| s.set_bars(k, n)).unwrap();
            settle(&mut a);
        }
        let before = steps(&a);
        wav(&file, 2.0);
        a.record_mixdown(&file, Some("B".into()), None);
        settle(&mut a);
        assert_eq!(steps(&a), before, "not a step");
        assert_eq!(shown_labels(&a), ["mixdown night drive.wav · 0:02 · part b", "bars <", "bars", "history starts"]);
        // Undo walks the steps past it; the marker stays where it was made.
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.bars(), 2);
        assert_eq!(a.projects.meta.artifacts.len(), 1, "undo does not take it back");
        assert_eq!(shown_labels(&a), ["mixdown night drive.wav · 0:02 · part b", "bars", "bars <", "history starts"]);
        let _ = a.update(Message::Redo);
        // A press shows the file and loads nothing; the version button is not there.
        a.rewind_open();
        let head = a.hist.head.clone();
        input(&mut a, RewindInput::Press(0));
        input(&mut a, RewindInput::Release);
        input(&mut a, RewindInput::Version(0));
        assert_eq!(a.export.opener.shown(), [std::path::absolute(&file).unwrap()]);
        assert_eq!((a.hist.head.clone(), a.studio.bars()), (head, 3));
        assert!(!a.projects.copying, "no version made from a marker");
        // The keys step over it.
        let _ = a.update(Message::Undo);
        let _ = a.update(Message::Redo);
        assert_eq!(a.studio.bars(), 3);
        // Gone: dimmed, said, and a press does nothing.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(shown_labels(&a)[0], "mixdown night drive.wav · file missing (dim)");
        input(&mut a, RewindInput::Press(0));
        assert_eq!(a.export.opener.shown().len(), 1);
        a.rewind_close();
        // A trim of everything keeps the record: its step is gone, its time places it.
        a.trim_history(Keep::Nothing, None).unwrap();
        settle(&mut a);
        assert_eq!(a.projects.meta.artifacts.len(), 1);
        assert_eq!(shown_labels(&a), ["mixdown night drive.wav · file missing (dim)", "bars <"]);
        a.projects.save(&mut a.studio).unwrap();
    }
    let a = boot(&store);
    assert_eq!(a.projects.meta.artifacts.len(), 1, "kept in the tangents file");
    let m = &a.projects.meta.artifacts[0];
    assert_eq!((m.kind, m.part.as_deref(), m.seconds), (crate::model::artifacts::ArtifactKind::Mixdown, Some("B"), 2.0));
    assert_eq!(store.list()[0].artifacts.len(), 1, "the projects list reads it (the tile's counter)");
}

/// A tangents file from before artifacts reads with none.
#[test]
fn an_old_tangents_file_has_no_artifacts() {
    let mut v = serde_json::to_value(crate::model::project::ProjectFile::new("x".into(), 1)).unwrap();
    assert!(v.get("artifacts").is_none(), "an empty list is not written");
    v.as_object_mut().unwrap().remove("artifacts");
    let back: crate::model::project::ProjectFile = serde_json::from_value(v).unwrap();
    assert!(back.artifacts.is_empty());
}

/// Bars 2, 3, 4, 5 (steps "bars"), then two undone and two other edits: a fork.
fn forked(a: &mut Tangents) {
    for n in 2..=5 {
        a.studio.action("bars", |s, k| s.set_bars(k, n)).unwrap();
        settle(a);
    }
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.bars(), 3);
    a.studio.action("tempo", |s, k| s.set_tempo(k, 101.0)).unwrap();
    settle(a);
    a.studio.action("key", |s, k| s.set_key(k, 2, "dorian")).unwrap();
    settle(a);
}

/// Editing after going back keeps the later steps as a fork beside the step it left; undo and
/// redo walk the current line, redo at the fork following the line used last; a press on the
/// fork switches lines.
#[test]
fn editing_from_an_earlier_step_starts_a_fork_and_keeps_the_old_line() {
    let dir = TempDir::new("tangents-history-fork");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    forked(&mut a);
    assert_eq!(steps(&a), 7, "nothing dropped");
    assert_eq!(row_labels(&a), ["key <", "tempo", "fork bars 2", "bars", "bars", "history starts"]);
    // Undo walks the current line down past the fork point; redo comes back up the same line.
    for _ in 0..3 {
        let _ = a.update(Message::Undo);
    }
    assert_eq!(a.studio.bars(), 2);
    for _ in 0..3 {
        let _ = a.update(Message::Redo);
    }
    assert_eq!((head_label(&a).as_str(), a.studio.bars()), ("key", 3));
    // The other line: a press on its row.
    a.rewind_open();
    let fork = rows(&a).iter().position(timeline::Row::is_fork).unwrap();
    input(&mut a, RewindInput::Press(fork));
    input(&mut a, RewindInput::Release);
    assert_eq!(a.studio.bars(), 5, "the old line's end");
    assert_eq!(row_labels(&a), ["bars <", "bars", "fork key 2", "bars", "bars", "history starts"]);
    assert_eq!(steps(&a), 7, "switching adds no step");
    // Down to the fork point and up again: redo follows the line used last (this one).
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.bars(), 3);
    let _ = a.update(Message::Redo);
    let _ = a.update(Message::Redo);
    assert_eq!(a.studio.bars(), 5);
    a.rewind_close();
}

/// A fork, and which line is current, survive quitting and reopening.
#[test]
fn a_fork_survives_a_restart() {
    let dir = TempDir::new("tangents-history-fork");
    let store = Store::new(dir.to_path_buf());
    let before;
    {
        let mut a = boot(&store);
        forked(&mut a);
        // On the old line, two steps down.
        a.rewind_open();
        let fork = rows(&a).iter().position(timeline::Row::is_fork).unwrap();
        input(&mut a, RewindInput::Press(fork));
        input(&mut a, RewindInput::Release);
        let _ = a.update(Message::Undo);
        a.rewind_close();
        before = row_labels(&a);
        a.projects.save(&mut a.studio).unwrap();
    }
    let mut a = boot(&store);
    assert_eq!(row_labels(&a), before);
    assert_eq!(before, ["bars later", "bars <", "fork key 2", "bars", "bars", "history starts"]);
    let _ = a.update(Message::Redo);
    assert_eq!(a.studio.bars(), 5, "redo after reopening follows the line used last");
}

/// Dragging the handle down moves the project live, step by step, adds no step, and leaves the
/// later steps for redo; closing gives the rail, the pane and the zoom back.
#[test]
fn scrubbing_moves_the_project_and_leaves_no_stray_steps() {
    let dir = TempDir::new("tangents-history-scrub");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    let mut states = vec![doc(&a)];
    for n in 2..=7 {
        a.studio.action("bars", |s, k| s.set_bars(k, n)).unwrap();
        settle(&mut a);
        states.push(doc(&a));
    }
    let made = steps(&a);
    let vp = a.view.vp;
    a.view.avail_w = 300.0;
    a.view.synth_open = true;
    a.rewind_open();
    assert!(a.hist.rewind.is_some());
    assert!(!a.view.synth_open, "too narrow for both: the pane folds while it is open");
    // Rows newest first: row k is state 6 - k.
    input(&mut a, RewindInput::Press(0));
    for r in 1..=4 {
        input(&mut a, drag_to(r));
        // Moves come faster than frames: only the latest is loaded, at the frame.
        input(&mut a, drag_to(r));
        a.rewind_tick();
        settle(&mut a);
        assert_eq!(doc(&a), states[6 - r], "live at row {r}");
    }
    input(&mut a, drag_to(5));
    input(&mut a, RewindInput::Release);
    assert_eq!(doc(&a), states[1], "the release loads where it stopped");
    assert_eq!(steps(&a), made, "scrubbing adds no step");
    // Keys: up a step, down a step.
    let up = crate::app::keys::Nudge { steps: 0, beats: 0, semitones: 1 };
    let _ = a.update(Message::Nudge(up));
    assert_eq!(doc(&a), states[2]);
    let _ = a.update(Message::Nudge(crate::app::keys::Nudge { semitones: -1, ..up }));
    assert_eq!(doc(&a), states[1]);
    let _ = a.update(Message::Escape);
    assert!(a.hist.rewind.is_none(), "escape closes it");
    assert!(a.view.synth_open, "the pane comes back");
    assert_eq!(a.view.vp, vp, "and the zoom");
    // Nothing lost: redo brings every later step back.
    for (k, state) in states.iter().enumerate().skip(2) {
        let _ = a.update(Message::Redo);
        assert_eq!(doc(&a), *state, "redo {k}");
    }
    assert_eq!(steps(&a), made);
}

/// The rows: newest at the top, the current one marked, redo-able ones above it; times are
/// relative, and the full date and time is there for the current row.
#[test]
fn the_timeline_lists_steps_newest_first_with_their_times() {
    let dir = TempDir::new("tangents-history-rows");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    for n in 2..=4 {
        a.studio.action("bars", |s, k| s.set_bars(k, n)).unwrap();
        settle(&mut a);
    }
    let _ = a.update(Message::Undo);
    assert_eq!(row_labels(&a), ["bars later", "bars <", "bars", "history starts"]);
    let now = chrono::Local::now();
    let r = rows(&a);
    assert_eq!(timeline::ago(&r[0].time, now), "now");
    let full = timeline::full(&r[0].time);
    assert!(full.ends_with(&now.format("%H:%M").to_string()) || full.len() > 12, "{full}");
    assert!(full.contains(&now.format("%Y").to_string()), "the full date has the year: {full}");
}

/// A version made from a past step holds that step's state; the project stays where it is.
#[test]
fn a_version_from_a_past_step_leaves_the_project_as_it_is() {
    let dir = TempDir::new("tangents-history-version");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    forked(&mut a);
    let now = doc(&a);
    let head = a.hist.head.clone();
    // The old line's end (bars 5), made a version of without going there.
    let tip = rows(&a).into_iter().find(timeline::Row::is_fork).unwrap();
    let job = a.version_job(&tip.id).unwrap();
    let name = job().unwrap();
    let _ = a.update(Message::Rewind(RewindMsg::Made(Ok(name.clone()))));
    assert_eq!(doc(&a), now, "the project untouched");
    assert_eq!(a.hist.head, head, "and where it is in its history");
    let listed = store.list();
    let v = listed.iter().find(|p| p.name == name).expect("the version is listed");
    let text = std::fs::read_to_string(store.session_path(&v.id)).unwrap();
    let s = soundcraft_engine::model::Session::from_json(&text).unwrap();
    let mut b = boot(&store);
    b.open_project(&v.id);
    assert_eq!(b.studio.bars(), 5, "the step's state");
    assert!(!s.tracks.is_empty());
    let meta = store.read(&v.id).unwrap();
    let l = meta.lineage.unwrap();
    assert_eq!((l.parent.as_str(), l.parent_step.as_deref()), (a.projects.meta.id.as_str(), Some(tip.id.as_str())));
    assert!(head_label(&b).starts_with("version of "), "{}", head_label(&b));
}

/// A trim that keeps the last steps keeps the forks' ends too, tied to the step kept before
/// them, and which line redo follows.
#[test]
fn trimming_keeps_forks() {
    let dir = TempDir::new("tangents-history-trim-forks");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    forked(&mut a);
    a.trim_history(Keep::Steps(3), None).unwrap();
    let r = row_labels(&a);
    assert_eq!(r, ["key <", "tempo", "fork bars 1", "bars"], "the fork's end and the step it left from stay");
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.bars(), 3);
    let _ = a.update(Message::Redo);
    assert_eq!(head_label(&a), "tempo", "redo follows the line used last");
    a.trim_history(Keep::Nothing, None).unwrap();
    assert_eq!(steps(&a), 1, "keeping only the project as it is drops the forks too");
}

/// Hundreds of steps, audio tracks among them: each step loads quickly enough to scrub.
#[test]
fn hundreds_of_steps_stay_quick_to_scrub() {
    let dir = TempDir::new("tangents-history-many");
    let outside = TempDir::new("tangents-history-many-audio");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    for k in 0..3 {
        let wav = outside.join(format!("loop{k}.wav"));
        let samples: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.01 * (k + 1) as f32).sin() * 0.4).collect();
        crate::audio_tracks::fixtures::write_wav(&wav, &samples, 48_000).unwrap();
        a.studio.action("audio", |s, k| s.import_audio(k, wav.to_str().unwrap()).map(drop)).unwrap();
        settle(&mut a);
    }
    for i in 0..300 {
        let _ = a.studio.action("tempo", |s, k| s.set_tempo(k, 90.0 + f64::from(i % 60)));
        settle(&mut a);
        if i % 3 == 0 {
            a.edit_shapes("draw-shape", (0..=i % 20).map(|n| line(f64::from(n) * 2.0)).collect());
            settle(&mut a);
        }
    }
    a.projects.save(&mut a.studio).unwrap();
    drop(a);
    // Reopened: every step comes from disk.
    let mut a = boot(&store);
    let n = steps(&a);
    assert!(n > 400, "{n} steps");
    a.rewind_open();
    let t = std::time::Instant::now();
    let r = rows(&a);
    let rows_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut times = Vec::new();
    let mut whole = Vec::new();
    for i in (1..r.len()).step_by(7).take(40) {
        let t = std::time::Instant::now();
        a.history_goto(&r[i].id, false).unwrap();
        times.push(a.hist.load_ms);
        // And the window following it (what a frame of scrubbing costs, short of drawing).
        settle(&mut a);
        whole.push(t.elapsed().as_secs_f32() * 1000.0);
    }
    let whole_avg = whole.iter().sum::<f32>() / whole.len() as f32;
    let whole_max = whole.iter().copied().fold(0.0, f32::max);
    eprintln!("history scrub: with the app following, avg {whole_avg:.1} ms, max {whole_max:.1} ms");
    let avg = times.iter().sum::<f32>() / times.len() as f32;
    let max = times.iter().copied().fold(0.0, f32::max);
    eprintln!("history scrub: {n} steps, rows {rows_ms:.2} ms, load avg {avg:.1} ms, max {max:.1} ms");
    assert!(rows_ms < 50.0 && avg < 150.0, "rows {rows_ms} ms, load avg {avg} ms");
    assert_eq!(steps(&a), n, "no step added");
}

// ---- timeline tweaks: toggles folded, subjects, times, edge scrolling ---------------------------

fn mute(a: &mut Tangents, on: bool) {
    a.studio.action("mute", |s, k| s.set_mute(k, s.synth, on)).unwrap();
    settle(a);
}

fn solo_drums(a: &mut Tangents, on: bool) {
    a.studio.action("solo", |s, k| s.set_solo(k, s.drums, on)).unwrap();
    settle(a);
}

fn tempo(a: &mut Tangents, bpm: f64) {
    a.studio.action("tempo", |s, k| s.set_tempo(k, bpm)).unwrap();
    settle(a);
}

/// Mute and solo toggles one after another are one row; a run that ends where it began shows
/// none (unless the project is at its end); the steps stay, undo walks them one by one, and the
/// row below a run is the state before it.
#[test]
fn runs_of_mute_and_solo_toggles_fold_into_one_row() {
    let dir = TempDir::new("tangents-history-toggles");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    tempo(&mut a, 100.0);
    for on in [true, false, true, false] {
        mute(&mut a, on);
    }
    assert_eq!(row_labels(&a), ["mute · 4 toggles, no change <", "tempo", "history starts"], "at its end: shown, honestly");
    tempo(&mut a, 110.0);
    assert_eq!(row_labels(&a), ["tempo <", "tempo", "history starts"], "no net change: no row");
    let before_run = doc(&a);
    mute(&mut a, true);
    solo_drums(&mut a, true);
    mute(&mut a, false);
    let after_run = doc(&a);
    tempo(&mut a, 120.0);
    assert_eq!(row_labels(&a), ["tempo <", "mute, solo · 3 toggles", "tempo", "tempo", "history starts"]);
    let h = a.projects.history.as_ref().unwrap();
    let all = h.read(|t| crate::app::history::timeline::rows_with(t, false)).len();
    assert_eq!(all, 11, "every step is still there, one row each unfolded");
    assert_eq!(steps(&a), 11);
    let run = &rows(&a)[1];
    assert_eq!(run.toggles, 3);
    assert!(run.tracks.contains(&a.studio.synth.0) && run.tracks.contains(&a.studio.drums.0), "its tracks: the synth's and the drums'");
    // The timeline: down from the run's row is the state before the run.
    a.rewind_open();
    let down = crate::app::keys::Nudge { steps: 0, beats: 0, semitones: -1 };
    let _ = a.update(Message::Nudge(down));
    assert_eq!(doc(&a), after_run, "the run's row: its end");
    let _ = a.update(Message::Nudge(down));
    assert_eq!(doc(&a), before_run, "the row below: before the run");
    let up = crate::app::keys::Nudge { semitones: 1, ..down };
    let _ = a.update(Message::Nudge(up));
    assert_eq!(doc(&a), after_run, "and up again: the run's end in one step");
    a.rewind_close();
    // Undo from the run's end walks its toggles one by one (the steps are kept as they were).
    let _ = a.update(Message::Undo);
    assert!(a.studio.soloed(a.studio.drums) && a.studio.muted(a.studio.synth), "one toggle back");
    assert_eq!(
        row_labels(&a)[..3],
        ["tempo later".to_string(), "mute later".to_string(), "mute, solo · 2 toggles <".to_string()],
        "split at the current step"
    );
}

/// Each row knows its subject: the track it changed (its colour as the lanes draw it), the drum
/// row it changed ("bd"), or the whole project (tempo: accent); and its kind of edit.
#[test]
fn rows_know_their_track_drum_row_and_kind() {
    let dir = TempDir::new("tangents-history-subjects");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    tempo(&mut a, 100.0);
    mute(&mut a, true);
    a.studio.action("hits", |s, k| s.add_drum_hits(k, s.drums, &[(0, 0, 120, 100, 0)])).unwrap();
    settle(&mut a);
    a.studio.action("hits", |s, k| s.add_drum_hits(k, s.drums, &[(1, 480, 120, 100, 0), (7, 960, 60, 90, 0)])).unwrap();
    settle(&mut a);
    let r = rows(&a);
    let labels: Vec<&str> = r.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["hits", "hits", "mute", "tempo", "history starts"]);
    assert_eq!((r[0].row.as_deref(), r[1].row.as_deref()), (None, Some("bd")), "one row changed: its shorthand; two: none");
    assert_eq!(r[1].tracks, [a.studio.drums.0]);
    assert_eq!(r[2].tracks, [a.studio.synth.0]);
    assert!(r[3].general && !r[2].general && !r[1].general, "tempo is the whole project's");
    use crate::app::history::timeline::Category;
    assert_eq!(
        [r[1].category, r[2].category, r[3].category, r[4].category],
        [Some(Category::Draw), Some(Category::Mix), Some(Category::Structure), None]
    );
    let inks = a.rewind_inks(&r);
    let synth = crate::ui::theme::track_ink(a.track_color(a.studio.synth));
    assert_eq!(inks[2], [synth], "the synth's colour");
    assert_eq!(inks[1], [crate::ui::theme::track_ink(a.track_color(a.studio.drums))]);
    // Reopened from disk, the row is still known; a step written before rows were recorded has none.
    a.projects.save(&mut a.studio).unwrap();
    drop(a);
    let a = boot(&store);
    assert_eq!(rows(&a)[1].row.as_deref(), Some("bd"));
    let old: crate::history::Step = serde_json::from_str(
        r#"{"id":"0123456789abcdef","parent":null,"time":"2026-01-01T00:00:00Z","label":"hits","tracks":[2],"session":"","tangents":""}"#,
    )
    .unwrap();
    assert_eq!((old.row, old.tracks), (None, vec![2]));
}

#[test]
fn categories_come_from_labels() {
    use crate::app::history::timeline::{Category, category, general};
    for (label, c) in [
        ("draw shape", Some(Category::Draw)),
        ("move anchor", Some(Category::Draw)),
        ("drums", Some(Category::Draw)),
        ("drums remove", Some(Category::Structure)),
        ("knob", Some(Category::Param)),
        ("automation take", Some(Category::Record)),
        ("extract melody", Some(Category::Record)),
        ("fx add", Some(Category::Sound)),
        ("instrument remove", Some(Category::Structure)),
        ("volume", Some(Category::Mix)),
        ("agent: bars", Some(Category::Agent)),
        ("keep pitch", Some(Category::Param)),
        ("opened", None),
        ("something new", None),
    ] {
        assert_eq!(category(label), c, "{label}");
    }
    assert!(general("tempo") && general("key") && general("bars") && general("part window") && general("agent: bars"));
    assert!(!general("mute") && !general("keep pitch") && !general("draw shape"));
}

/// Times are relative ("now", "4 min", "2 h", "yesterday", "3 d", "12 dec"), the full date and
/// time beside the current row's.
#[test]
fn times_are_relative() {
    use crate::app::history::timeline::{ago, full};
    use chrono::TimeZone;
    let now = chrono::Local.with_ymd_and_hms(2026, 12, 11, 15, 0, 0).unwrap();
    let at = |d: chrono::Duration| (now - d).with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    assert_eq!(ago(&at(chrono::Duration::seconds(20)), now), "now");
    assert_eq!(ago(&at(chrono::Duration::minutes(4)), now), "4 min");
    assert_eq!(ago(&at(chrono::Duration::minutes(130)), now), "2 h");
    assert_eq!(ago(&at(chrono::Duration::hours(20)), now), "yesterday");
    assert_eq!(ago(&at(chrono::Duration::days(3)), now), "3 d");
    assert_eq!(ago(&at(chrono::Duration::days(20)), now), "21 nov");
    assert_eq!(ago(&at(chrono::Duration::days(400)), now), "6 nov 2025");
    assert_eq!(ago("not a time", now), "");
    assert_eq!(full(&at(chrono::Duration::minutes(4))), "11 dec 2026 14:56");
}

/// A drag held near the bottom edge scrolls on, at every frame, the handle following the row
/// under the still pointer (loaded at the frame); the keys keep the current row in view.
#[test]
fn a_drag_held_near_an_edge_scrolls_and_keys_keep_the_row_in_view() {
    let dir = TempDir::new("tangents-history-edge");
    let store = Store::new(dir.to_path_buf());
    let mut a = boot(&store);
    for i in 0..60 {
        tempo(&mut a, 80.0 + f64::from(i));
    }
    a.rewind_open();
    let h = 240.0;
    input(&mut a, RewindInput::Resized(iced::Size::new(300.0, h)));
    input(&mut a, RewindInput::Press(0));
    let y = h - 4.0;
    input(&mut a, RewindInput::Drag(y));
    let under = a.hist.rewind.as_ref().unwrap().handle.unwrap();
    assert_eq!(a.hist.rewind.as_ref().unwrap().scroll, 0.0);
    for _ in 0..5 {
        a.rewind_edge_scroll(0.05);
        a.rewind_tick();
        settle(&mut a);
    }
    let rw = a.hist.rewind.as_ref().unwrap();
    assert!(rw.scroll > 100.0, "scrolled: {}", rw.scroll);
    let at = rw.handle.unwrap();
    assert!(at > under + 3, "the handle follows: row {at} (was {under})");
    let id = rows(&a)[at].id.clone();
    assert_eq!(a.hist.head.as_deref(), Some(id.as_str()), "and the project with it");
    // Away from the edges: no more scrolling.
    input(&mut a, RewindInput::Drag(h / 2.0));
    let s = a.hist.rewind.as_ref().unwrap().scroll;
    a.rewind_edge_scroll(0.05);
    assert_eq!(a.hist.rewind.as_ref().unwrap().scroll, s);
    input(&mut a, RewindInput::Release);
    // The keys: down to the oldest steps, the current row always shown.
    let down = crate::app::keys::Nudge { steps: 0, beats: 0, semitones: -1 };
    for _ in 0..40 {
        let _ = a.update(Message::Nudge(down));
        let r = rows(&a);
        let i = r.iter().position(|r| r.here).unwrap();
        let rw = a.hist.rewind.as_ref().unwrap();
        let y = crate::ui::rewind::row_y(i, rw.scroll);
        assert!((0.0..=h).contains(&y), "row {i} at {y}");
    }
    a.rewind_close();
}

/// The owner's history (a copy, read only), when `TANGENTS_HISTORY_PROJECT` names its folder:
/// its steps, mute and solo steps, and the timeline's rows unfolded and folded.
#[test]
#[ignore = "measures a project given by its folder"]
fn measure_a_projects_timeline() {
    let Some(dir) = std::env::var_os("TANGENTS_HISTORY_PROJECT") else { return };
    let h = crate::history::History::open(std::path::Path::new(&dir));
    let (n, toggles, before, after) = h.read(|t| {
        let toggles = t.steps().filter(|s| s.label == "mute" || s.label == "solo").count();
        (t.len(), toggles, crate::app::history::timeline::rows_with(t, false).len(), crate::app::history::timeline::rows(t).len())
    });
    eprintln!("history: {n} steps, {toggles} mute/solo, rows {before} unfolded, {after} folded");
}
