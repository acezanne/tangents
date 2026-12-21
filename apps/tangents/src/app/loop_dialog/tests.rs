//! The loop dialog and copying dropped audio into the project, driven as the app is (time and
//! the workers run here: see `Tangents::loop_settle`).

use super::{Grab, LoopMsg, Origin, Stage};
use crate::app::audio::{AudioMsg, arrive};
use crate::app::{Message, Projects, Tangents};
use crate::audio_files::FOLDER;
use crate::model::audio::Mode;
use crate::model::project::Store;
use crate::tempdir::TempDir;
use crate::ui::loop_wave::WaveInput;
use iced::{Point, Size};
use soundcraft_engine::model::TrackId;
use std::path::{Path, PathBuf};

fn boot(store: &Store) -> Tangents {
    let (studio, projects, _) = Projects::boot(Some(store.clone()));
    Tangents::with(studio, projects)
}

/// A beat at 120 bpm (a kick a beat, a tick between), `seconds` long, in `dir`.
fn beat(dir: &Path, name: &str, seconds: f64, rate: u32) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    crate::audio_tracks::fixtures::write_wav(&p, &crate::audio_tracks::fixtures::beat(seconds, rate, 120.0), rate).unwrap();
    p
}

/// The file at `p` dropped: copied in (as the app would) and decoded, here.
fn drop_file(a: &mut Tangents, p: &Path) {
    let rate = a.studio.engine.session().sample_rate.hz();
    let got = arrive(p, a.copy_target().as_deref(), rate);
    let _ = a.update(Message::Audio(AudioMsg::Decoded(p.to_path_buf(), None, got)));
}

fn rate(a: &Tangents) -> u32 {
    a.studio.engine.session().sample_rate.hz()
}

fn audio_files(a: &Tangents) -> Vec<String> {
    let dir = a.projects.store.as_ref().unwrap().dir(&a.projects.meta.id).join(FOLDER);
    let mut v: Vec<String> =
        std::fs::read_dir(dir).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn source_path(a: &Tangents, t: TrackId) -> String {
    let s = a.studio.engine.session();
    let id = a.studio.audio_track(t).unwrap().source.unwrap();
    s.source(id).unwrap().path.clone()
}

#[test]
fn over_four_bars_opens_the_dialog_and_shorter_does_not() {
    let root = TempDir::new("tangents-loopdlg-open");
    let out = TempDir::new("tangents-loopdlg-src");
    let store = Store::new(root.to_path_buf());
    let mut a = boot(&store);
    let r = rate(&a);
    let before = a.studio.audio_tracks().len();
    drop_file(&mut a, &beat(&out, "short.wav", 6.0, r));
    assert!(a.loops.dialog.is_none(), "three bars: placed at once");
    assert_eq!(a.studio.audio_tracks().len(), before + 1);
    drop_file(&mut a, &beat(&out, "long.wav", 20.0, r));
    assert!(a.loops.dialog.is_some(), "ten bars: the dialog");
    assert_eq!(a.studio.audio_tracks().len(), before + 1, "nothing placed yet");
}

/// A long file dropped and its dialog analysed.
fn long_dialog(a: &mut Tangents, out: &Path) -> PathBuf {
    let p = beat(out, "long.wav", 20.0, rate(a));
    drop_file(a, &p);
    a.loop_settle();
    let d = a.loops.dialog.as_ref().unwrap();
    assert_eq!(d.stage, Stage::Ready);
    p
}

#[test]
fn the_tempo_is_found_and_the_suggestions_land_on_bars() {
    let root = TempDir::new("tangents-loopdlg-tempo");
    let out = TempDir::new("tangents-loopdlg-src2");
    let mut a = boot(&Store::new(root.to_path_buf()));
    long_dialog(&mut a, &out);
    let d = a.loops.dialog.as_ref().unwrap();
    let est = d.estimate.unwrap();
    assert!((est - 120.0).abs() < 1.0, "{est}");
    let bar = d.bar(a.studio.meter(), rate(&a));
    let s = a.loop_suggestions();
    assert_eq!(s.iter().map(|s| s.bars).collect::<Vec<_>>(), vec![1.0, 2.0, 4.0, 8.0]);
    for x in &s {
        assert!(((x.end - x.start) as f64 - x.bars * bar).abs() <= 1.0, "whole bars");
        let beat = bar / 4.0;
        assert!((x.start as f64 / beat - (x.start as f64 / beat).round()).abs() * beat < f64::from(rate(&a)) * 0.03, "on a beat: {}", x.start);
    }
    assert_eq!(d.range, (s[2].start, s[2].end), "four bars to start from");
    // ÷2 and ×2, and typed.
    let _ = a.update(Message::Loop(LoopMsg::Half));
    assert!((a.loops.dialog.as_ref().unwrap().bpm - est / 2.0).abs() < 1e-9);
    let _ = a.update(Message::Loop(LoopMsg::Double));
    let _ = a.update(Message::Loop(LoopMsg::Double));
    assert!((a.loops.dialog.as_ref().unwrap().bpm - est * 2.0).abs() < 1e-9);
    let _ = a.update(Message::Loop(LoopMsg::BpmText("124".into())));
    assert_eq!(a.loops.dialog.as_ref().unwrap().bpm, 124.0);
}

#[test]
fn handles_snap_to_transients_unless_alt_is_held() {
    let root = TempDir::new("tangents-loopdlg-snap");
    let out = TempDir::new("tangents-loopdlg-src3");
    let mut a = boot(&Store::new(root.to_path_buf()));
    long_dialog(&mut a, &out);
    let d = a.loops.dialog.as_ref().unwrap();
    let o = d.onsets[3].at;
    let (end, fpp) = (d.range.1, 100.0);
    let _ = a.update(Message::Loop(LoopMsg::Wave(WaveInput::Move { start: true, frame: o + 300, fpp, free: false })));
    assert_eq!(a.loops.dialog.as_ref().unwrap().range, (o, end), "snapped");
    let _ = a.update(Message::Loop(LoopMsg::Wave(WaveInput::Move { start: true, frame: o + 300, fpp, free: true })));
    assert_eq!(a.loops.dialog.as_ref().unwrap().range, (o + 300, end), "alt: where it is");
}

#[test]
fn use_loop_fits_the_range_to_the_tempo_in_one_step() {
    let root = TempDir::new("tangents-loopdlg-use");
    let out = TempDir::new("tangents-loopdlg-src4");
    let mut a = boot(&Store::new(root.to_path_buf()));
    let before = a.studio.audio_tracks().len();
    let original = long_dialog(&mut a, &out);
    let s = a.loop_suggestions()[1];
    let _ = a.update(Message::Loop(LoopMsg::Suggest(1)));
    let _ = a.update(Message::Loop(LoopMsg::UseLoop));
    assert!(a.loops.dialog.is_none());
    let t = a.studio.audio_tracks()[0].track;
    let l = a.studio.audio_track(t).unwrap().layout;
    assert_eq!(l.mode, Mode::Loop);
    assert!((l.bars - 10.0).abs() < 0.02, "the whole file at the project's tempo: {}", l.bars);
    let (from, bars) = l.window.unwrap();
    assert_eq!(bars, 2.0, "two bars");
    let bar = a.studio.audio_track(t).unwrap().frames as f64 / l.bars;
    assert!((from * bar - s.start as f64).abs() < f64::from(rate(&a)) * 0.002, "from the range's start");
    let tpb = a.studio.ticks_per_bar();
    assert_eq!(a.studio.loop_parts(&a.studio.audio_track(t).unwrap())[0].1, 2 * tpb, "two bars a pass");
    // The original path kept as a note; the copy in the project.
    assert_eq!(a.settings_of(t).origin.as_deref(), Some(original.display().to_string().as_str()));
    assert!(source_path(&a, t).contains(FOLDER));
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.audio_tracks().len(), before, "one undo step");
}

#[test]
fn use_whole_file_is_as_before_and_cancel_leaves_nothing() {
    let root = TempDir::new("tangents-loopdlg-whole");
    let out = TempDir::new("tangents-loopdlg-src5");
    let mut a = boot(&Store::new(root.to_path_buf()));
    let before = a.studio.audio_tracks().len();
    let p = long_dialog(&mut a, &out);
    let _ = a.update(Message::Loop(LoopMsg::UseWhole));
    let t = a.studio.audio_tracks()[0].track;
    let l = a.studio.audio_track(t).unwrap().layout;
    assert_eq!((l.mode, l.window), (Mode::OneShot, None), "ten bars: a one-shot, as before");
    assert_eq!(a.studio.audio_tracks().len(), before + 1);
    // Another, cancelled (escape): nothing placed, its copy gone, the original as it was.
    let bytes = std::fs::read(&p).unwrap();
    let other = beat(&out, "other.wav", 30.0, rate(&a));
    drop_file(&mut a, &other);
    assert_eq!(audio_files(&a).len(), 2, "copied while the dialog is open");
    let _ = a.update(Message::Key(iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::default(),
        text: None,
        repeat: false,
    }));
    assert!(a.loops.dialog.is_none(), "escape cancels");
    assert_eq!(a.studio.audio_tracks().len(), before + 1);
    assert_eq!(audio_files(&a), vec!["long.wav".to_string()], "the cancelled copy removed");
    assert!(other.exists() && std::fs::read(&p).unwrap() == bytes, "originals untouched");
}

#[test]
fn from_a_track_it_marks_the_loop_and_applying_is_one_undo_step() {
    let root = TempDir::new("tangents-loopdlg-track");
    let out = TempDir::new("tangents-loopdlg-src6");
    let mut a = boot(&Store::new(root.to_path_buf()));
    long_dialog(&mut a, &out);
    let _ = a.update(Message::Loop(LoopMsg::UseWhole));
    let t = a.studio.audio_tracks()[0].track;
    let was = a.studio.audio_track(t).unwrap().layout;
    let _ = a.update(Message::Loop(LoopMsg::Open(t.0)));
    a.loop_settle();
    let d = a.loops.dialog.as_ref().unwrap();
    assert!(matches!(d.origin, Origin::Track(x) if x == t));
    assert_eq!(d.range, (0, d.frames), "a one-shot: the whole file marked");
    let _ = a.update(Message::Loop(LoopMsg::Suggest(2)));
    let _ = a.update(Message::Loop(LoopMsg::UseLoop));
    let l = a.studio.audio_track(t).unwrap().layout;
    assert_eq!((l.mode, l.window.map(|w| w.1)), (Mode::Loop, Some(4.0)));
    // Opened again: its window marked.
    let _ = a.update(Message::Loop(LoopMsg::Open(t.0)));
    a.loop_settle();
    let d = a.loops.dialog.as_ref().unwrap();
    let s = crate::model::loop_pick::window_range(l.window, l.bars, d.frames);
    assert_eq!(d.range, s);
    let _ = a.update(Message::Loop(LoopMsg::Cancel));
    assert_eq!(a.studio.audio_track(t).unwrap().layout, l, "cancel changes nothing");
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.audio_track(t).unwrap().layout, was, "one undo step back");
}

#[test]
fn the_panel_moves_and_resizes_inside_the_window_and_is_remembered() {
    let root = TempDir::new("tangents-loopdlg-panel");
    let out = TempDir::new("tangents-loopdlg-src7");
    let store = Store::new(root.to_path_buf());
    let mut a = boot(&store);
    long_dialog(&mut a, &out);
    a.loops.area.set(Size::new(960.0, 640.0));
    let m = |a: &mut Tangents, m: LoopMsg| {
        let _ = a.update(Message::Loop(m));
    };
    m(&mut a, LoopMsg::Hover(Point::new(20.0, 10.0)));
    m(&mut a, LoopMsg::Grab(Grab::Move));
    m(&mut a, LoopMsg::Drag(Point::new(-400.0, 900.0)));
    let ((x, y), (w, h)) = a.loop_place();
    assert_eq!((x, y + h), (0.0, 640.0), "kept in the window");
    m(&mut a, LoopMsg::Release);
    m(&mut a, LoopMsg::Grab(Grab::Corner));
    m(&mut a, LoopMsg::Drag(Point::new(5000.0, 5000.0)));
    let (_, (w2, h2)) = a.loop_place();
    assert!(w2 <= 960.0 && h2 <= 640.0 && w2 > w, "bigger, still inside: {w2}×{h2}");
    m(&mut a, LoopMsg::Grab(Grab::Right));
    m(&mut a, LoopMsg::Drag(Point::new(10.0, 10.0)));
    assert_eq!(a.loop_place().1.0, super::MIN.width, "no narrower than its least");
    m(&mut a, LoopMsg::Release);
    let kept = a.loops.place;
    assert!(kept.is_some());
    assert_eq!(store.prefs().loop_dialog, kept, "in the prefs");
    let again = boot(&store);
    assert_eq!(again.loops.place, kept, "where it was, next time");
}

#[test]
fn copying_dedupes_turns_off_and_is_forced_when_portable() {
    let root = TempDir::new("tangents-loopdlg-copy");
    let out = TempDir::new("tangents-loopdlg-src8");
    let store = Store::new(root.to_path_buf());
    let mut a = boot(&store);
    let p = beat(&out, "short.wav", 6.0, rate(&a));
    let bytes = std::fs::read(&p).unwrap();
    drop_file(&mut a, &p);
    drop_file(&mut a, &p);
    assert_eq!(audio_files(&a), vec!["short.wav".to_string()], "one copy for the same content");
    let t = a.studio.audio_tracks()[0].track;
    assert!(Path::new(&source_path(&a, t)).starts_with(store.dir(&a.projects.meta.id).join(FOLDER)));
    // Saved: the copy is the project's file; nothing else is written.
    a.projects.save(&mut a.studio).unwrap();
    assert_eq!(audio_files(&a), vec!["short.wav".to_string()]);
    // Off: by reference.
    let _ = a.update(Message::Audio(AudioMsg::CopySwitch));
    assert!(store.prefs().copy_audio_off && a.copy_target().is_none());
    let q = beat(&out, "other.wav", 5.0, rate(&a));
    drop_file(&mut a, &q);
    let t2 = a.studio.audio_tracks()[0].track;
    assert_eq!(source_path(&a, t2), q.display().to_string(), "the original itself");
    assert_eq!(std::fs::read(&p).unwrap(), bytes, "originals untouched");
    // Portable: always on, the switch says why.
    let portable = Store::new(root.to_path_buf()).on_machine(Some("this".into()));
    let mut b = boot(&portable);
    assert!(b.copy_forced() && b.copy_target().is_some(), "on though the prefs say off");
    let _ = b.update(Message::Audio(AudioMsg::CopySwitch));
    assert!(portable.prefs().copy_audio_off, "the switch does nothing");
    assert!(b.status.as_ref().is_some_and(|s| s.0.contains("portable")));
}

#[test]
fn collect_copies_outside_files_in_one_step_and_locate_relinks() {
    let root = TempDir::new("tangents-loopdlg-collect");
    let out = TempDir::new("tangents-loopdlg-src9");
    let store = Store::new(root.to_path_buf());
    let mut prefs = store.prefs();
    prefs.copy_audio_off = true;
    store.write_prefs(&prefs).unwrap();
    let mut a = boot(&store);
    let p = beat(&out, "loop.wav", 4.0, rate(&a));
    let bytes = std::fs::read(&p).unwrap();
    drop_file(&mut a, &p);
    let t = a.studio.audio_tracks()[0].track;
    let was = a.studio.audio_track(t).unwrap();
    assert_eq!(source_path(&a, t), p.display().to_string());
    let dir = store.dir(&a.projects.meta.id);
    assert_eq!(a.outside_files(&dir).len(), 1);
    let _ = a.update(Message::Audio(AudioMsg::Collect));
    assert!(Path::new(&source_path(&a, t)).starts_with(dir.join(FOLDER)), "repointed");
    let now = a.studio.audio_track(t).unwrap();
    assert_eq!((now.layout, now.clips.clone()), (was.layout, was.clips.clone()), "laid out as it was");
    assert!(a.outside_files(&dir).is_empty());
    assert_eq!(std::fs::read(&p).unwrap(), bytes, "the original untouched");
    let _ = a.update(Message::Undo);
    assert_eq!(source_path(&a, t), p.display().to_string(), "one undo step");
    // Locate: the track plays another file, as laid out, one step.
    let q = beat(&out, "found.wav", 4.0, rate(&a));
    let got = arrive(&q, None, rate(&a));
    let _ = a.update(Message::Audio(AudioMsg::Relinked(t.0, q.clone(), got)));
    assert_eq!(source_path(&a, t), q.display().to_string());
    assert_eq!(a.studio.audio_track(t).unwrap().layout, was.layout);
    let _ = a.update(Message::Undo);
    assert_eq!(source_path(&a, t), p.display().to_string());
}

#[test]
fn an_old_project_loads_and_bounces_as_before() {
    let root = TempDir::new("tangents-loopdlg-old");
    let out = TempDir::new("tangents-loopdlg-src10");
    let mut s = crate::studio::Studio::new().unwrap();
    let p = beat(&out, "beat.wav", 2.0, s.engine.session().sample_rate.hz());
    s.action("audio", |s, k| s.import_audio(k, p.to_str().unwrap()).map(drop)).unwrap();
    std::fs::create_dir_all(&*root).unwrap();
    let session = root.join("session.scraft");
    s.save(&session).unwrap();
    let first = root.join("a.wav");
    s.bounce(&first).unwrap();
    let mut back = crate::studio::Studio::open(&session).unwrap();
    assert_eq!(back.audio_tracks(), s.audio_tracks());
    let second = root.join("b.wav");
    back.bounce(&second).unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap(), "bit for bit");
    // Settings from before (no origin) read and written as they were.
    let old = r#"{"window":{"from":0.0,"bars":1.0},"keep_pitch":true}"#;
    let v: crate::model::settings::TrackSettings = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_string(&v).unwrap(), old);
}
