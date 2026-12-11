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

// ---- forks and the timeline ------------------------------------------------------------------

use crate::app::history::timeline::{self, Kind};
use crate::app::rewind::RewindMsg;
use crate::ui::rewind::RewindInput;

fn rows(a: &Tangents) -> Vec<timeline::Row> {
    let h = a.projects.history.as_ref().unwrap();
    h.flush();
    h.read(timeline::rows)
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
        })
        .collect()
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
        input(&mut a, RewindInput::Drag(r));
        // Moves come faster than frames: only the latest is loaded, at the frame.
        input(&mut a, RewindInput::Drag(r));
        a.rewind_tick();
        settle(&mut a);
        assert_eq!(doc(&a), states[6 - r], "live at row {r}");
    }
    input(&mut a, RewindInput::Drag(5));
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

/// The rows: newest at the top, the current one marked, redo-able ones above it; times today
/// show the time alone, earlier days the day too.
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
    assert_eq!(timeline::when(&r[0].time, now).len(), 5, "today: the time alone");
    let yesterday = now - chrono::Duration::days(1);
    let t = yesterday.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let shown = timeline::when(&t, now);
    assert!(shown.ends_with(&yesterday.format("%H:%M").to_string()) && shown.contains(' '), "{shown}");
    assert_eq!(timeline::when("2020-03-04T10:00:00Z", now), "4 mar 2020");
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
