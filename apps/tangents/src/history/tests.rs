use super::{History, InUse, Keep, Step};
use crate::model::project::ProjectFile;
use crate::studio::Studio;
use crate::tempdir::TempDir;
use soundcraft_engine::model::{ClipContent, Session};
use std::sync::Arc;
use std::time::Instant;

fn meta() -> ProjectFile {
    ProjectFile::new("p".into(), 1)
}

fn step(h: &History, id: &str) -> Step {
    h.read(|t| t.step(id).cloned()).unwrap()
}

/// A session's JSON, for comparing states.
fn json(s: &Session) -> serde_json::Value {
    serde_json::to_value(s).unwrap()
}

fn note(pitch: u8, start: i64) -> soundcraft_engine::model::soundcraft_midi::Note {
    soundcraft_engine::model::soundcraft_midi::Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length: 110 }
}

/// Runs `f` on the synth clip's notes.
fn with_notes(studio: &mut Studio, f: impl FnOnce(&mut Vec<soundcraft_engine::model::soundcraft_midi::Note>)) {
    let clip = studio.synth_clip;
    let s = studio.engine.session_mut();
    let c = s.tracks.iter_mut().filter_map(|t| t.playlist_mut()?.clip_mut(clip)).next().unwrap();
    let ClipContent::Midi { sequence } = &mut c.content else { panic!("not midi") };
    f(&mut sequence.notes);
}

/// A session with `notes` notes on the synth and, with `state`, a plugin state that large on
/// an insert of the synth track.
fn big(notes: usize, state: usize) -> Studio {
    let mut studio = Studio::new().unwrap();
    with_notes(&mut studio, |n| n.extend((0..notes).map(|i| note(36 + (i * 7 % 48) as u8, i as i64 * 120))));
    if state > 0 {
        let t = studio.synth.0;
        studio.engine.execute("mix.insert", &serde_json::json!({"track": t, "plugin": "gain", "slot": 0})).unwrap();
        // Not compressible: a hosted plugin's chunk at its worst.
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let bytes: Vec<u8> = (0..state)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        let b64 = soundcraft_engine::model::b64::encode(&bytes);
        studio.engine.execute("mix.insert_state", &serde_json::json!({"track": t, "slot": 0, "state": b64})).unwrap();
    }
    studio
}

/// One more note, in the middle.
fn one_more(studio: &mut Studio) {
    with_notes(studio, |n| n.insert(n.len() / 2, note(61, 5)));
}

#[test]
fn a_state_reads_back_whole_and_unchanged_parts_are_written_once() {
    let dir = TempDir::new("tangents-history");
    let h = History::open(&dir);
    let mut studio = big(300, 0);
    let s = studio.engine.session_arc();
    let mut m = meta();
    m.name = "night drive".into();
    let a = h.append(None, "first", Arc::clone(&s), &m, 3);
    h.flush();
    let first = step(&h, &a);
    assert!(first.written() && first.bytes > 0, "{first:?}");
    let b = h.append(Some(a.clone()), "again", Arc::clone(&s), &m, 3);
    h.flush();
    let second = step(&h, &b);
    assert_eq!(second.bytes, 0, "nothing new written for the same state");
    assert_eq!((second.session.as_str(), second.tangents.as_str()), (first.session.as_str(), first.tangents.as_str()));
    assert!(second.tracks.is_empty(), "no track changed");
    let back = h.load(&a).unwrap();
    assert_eq!(json(&back.session), json(&s), "the session, deep");
    assert_eq!(back.meta.name, "night drive");
    // A one-track change names that track.
    one_more(&mut studio);
    let c = h.append(Some(b), "note", studio.engine.session_arc(), &m, 3);
    h.flush();
    assert_eq!(step(&h, &c).tracks, vec![studio.synth.0]);
    assert_eq!(json(&h.load(&c).unwrap().session), json(studio.engine.session()));
    assert_eq!(h.read(|t| t.head().map(str::to_string)), Some(c));
}

#[test]
fn the_history_survives_reopening_and_a_torn_last_record() {
    let dir = TempDir::new("tangents-history");
    let s = Studio::new().unwrap().engine.session_arc();
    let (a, b) = {
        let h = History::open(&dir);
        let a = h.append(None, "one", Arc::clone(&s), &meta(), 0);
        let b = h.append(Some(a.clone()), "two", Arc::clone(&s), &meta(), 0);
        h.set_head(&a);
        (a, b)
    };
    // A crash in the middle of a record.
    let log = dir.join(super::DIR).join(super::LOG);
    let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    std::io::Write::write_all(&mut f, br#"{"kind":"step","id":"00ff","par"#).unwrap();
    drop(f);
    let h = History::open(&dir);
    assert_eq!(h.read(|t| t.len()), 2);
    assert_eq!(h.read(|t| t.head().map(str::to_string)), Some(a.clone()), "the head as last moved");
    assert_eq!(h.read(|t| t.redo_child(&a).map(str::to_string)), Some(b.clone()));
    let c = h.append(Some(a.clone()), "three", Arc::clone(&s), &meta(), 0);
    drop(h);
    let h = History::open(&dir);
    assert_eq!(h.read(|t| t.len()), 3, "written on a line of its own after the torn one");
    assert!(h.load(&c).is_ok());
    // Branches: b was undone and edited past; it stays, off the line.
    assert_eq!(h.read(|t| t.line().iter().map(|s| s.id.clone()).collect::<Vec<_>>()), vec![a.clone(), c.clone()]);
    assert_eq!(h.read(|t| t.branched().iter().map(|s| s.id.clone()).collect::<Vec<_>>()), vec![b]);
    assert_eq!(h.read(|t| t.redo_child(&a).map(str::to_string)), Some(c));
}

#[test]
fn a_missing_or_damaged_object_makes_its_step_unavailable_only() {
    let dir = TempDir::new("tangents-history");
    let h = History::open(&dir);
    let mut studio = big(100, 0);
    let a = h.append(None, "one", studio.engine.session_arc(), &meta(), 0);
    one_more(&mut studio);
    let b = h.append(Some(a.clone()), "two", studio.engine.session_arc(), &meta(), 0);
    h.flush();
    let root = step(&h, &b).session;
    let objects = dir.join(super::DIR).join(super::OBJECTS);
    std::fs::remove_file(objects.join(&root[..2]).join(&root[2..])).unwrap();
    drop(h);
    let h = History::open(&dir);
    let e = h.load(&b).err().unwrap();
    assert!(e.contains(&root), "{e}");
    assert!(h.read(|t| t.damaged(&b)));
    assert!(h.load(&a).is_ok(), "the others read");
    // An object whose bytes changed is found out too.
    let first = step(&h, &a).tangents;
    std::fs::write(objects.join(&first[..2]).join(&first[2..]), b"\x00{}").unwrap();
    assert!(h.load(&a).is_err());
}

#[test]
fn trimming_keeps_what_it_says_and_frees_what_it_reports() {
    let dir = TempDir::new("tangents-history");
    let trash = TempDir::new("tangents-trash");
    let h = History::open(&dir);
    let mut studio = big(400, 0);
    let mut parent = None;
    let mut ids = Vec::new();
    for _ in 0..5 {
        one_more(&mut studio);
        let id = h.append(parent.clone(), "note", studio.engine.session_arc(), &meta(), 0);
        parent = Some(id.clone());
        ids.push(id);
    }
    h.flush();
    let audio = dir.join("Audio Files");
    let takes = dir.join("Takes");
    std::fs::create_dir_all(&audio).unwrap();
    std::fs::create_dir_all(&takes).unwrap();
    std::fs::write(audio.join("used.wav"), vec![1u8; 1000]).unwrap();
    std::fs::write(audio.join("gone.wav"), vec![2u8; 3000]).unwrap();
    std::fs::write(takes.join("take-1-x.wav"), vec![3u8; 500]).unwrap();
    std::fs::write(takes.join("raw-1-x.wav"), vec![4u8; 700]).unwrap();
    let in_use = InUse { files: vec![audio.join("used.wav")] };
    let survey = h.survey(in_use.clone()).unwrap();
    assert_eq!(survey.steps, 5);
    let (_, by_steps) = survey.choices.iter().find(|c| c.0 == Keep::Steps(100)).unwrap();
    assert_eq!((by_steps.steps_left, by_steps.objects), (5, 0), "everything is within the last 100 steps");
    assert_eq!((by_steps.audio, by_steps.audio_files), (3500, 2), "unused audio and takes, never raw recordings");
    let (_, nothing) = survey.choices.iter().find(|c| c.0 == Keep::Nothing).unwrap();
    assert!(nothing.objects > 0 && nothing.steps_left == 1);
    let objects = |d: &std::path::Path| super::folder_size(&d.join(super::DIR).join(super::OBJECTS));
    let before = objects(&dir);
    let freed = h.trim(Keep::Nothing, in_use, Some(trash.to_path_buf())).unwrap();
    assert_eq!(freed, *nothing, "frees what the survey said");
    assert_eq!(before - objects(&dir), freed.objects, "and that is what went");
    assert_eq!(h.read(|t| t.len()), 1);
    let last = ids.last().unwrap();
    assert_eq!(h.read(|t| t.head().map(str::to_string)).as_ref(), Some(last), "the current step stays");
    assert_eq!(json(&h.load(last).unwrap().session), json(studio.engine.session()));
    assert!(h.load(&ids[0]).is_err());
    assert!(audio.join("used.wav").is_file() && takes.join("raw-1-x.wav").is_file());
    assert!(!audio.join("gone.wav").exists() && trash.join("gone.wav").is_file() && trash.join("take-1-x.wav").is_file(), "to the trash");
    drop(h);
    let h = History::open(&dir);
    assert_eq!(h.read(|t| (t.len(), t.step(last).and_then(|s| s.parent.clone()))), (1, None), "the log as trimmed");
    assert!(h.load(last).is_ok());
}

/// A trim with no trash to move audio to sets it aside in the history's folder; a file the
/// session names in other letters than the folder lists it under is the file in use; and when a
/// kept step cannot be read, no audio goes at all.
#[test]
fn a_trim_never_deletes_audio_and_keeps_a_file_named_in_other_letters() {
    let dir = TempDir::new("tangents-history");
    let h = History::open(&dir);
    let mut studio = big(4, 0);
    one_more(&mut studio);
    let id = h.append(None, "note", studio.engine.session_arc(), &meta(), 0);
    h.flush();
    let audio = dir.join("Audio Files");
    std::fs::create_dir_all(&audio).unwrap();
    std::fs::write(audio.join("Kick.wav"), vec![1u8; 1000]).unwrap();
    std::fs::write(audio.join("gone.wav"), vec![2u8; 3000]).unwrap();
    // The same file under a second name: what a folder that ignores case, or keeps names in
    // another Unicode form, makes of the session's "kick.wav".
    std::fs::hard_link(audio.join("Kick.wav"), dir.join("kick-as-the-session-says.wav")).unwrap();
    let in_use = InUse { files: vec![dir.join("kick-as-the-session-says.wav")] };
    let freed = h.trim(Keep::Nothing, in_use.clone(), None).unwrap();
    assert_eq!(freed.audio_files, 1, "only the file nothing names");
    assert!(audio.join("Kick.wav").is_file(), "the file in use stays, whatever it is called");
    let aside = dir.join(super::DIR).join(super::TRIMMED);
    let days: Vec<_> = std::fs::read_dir(&aside).unwrap().filter_map(Result::ok).map(|d| d.path()).collect();
    assert_eq!(days.len(), 1, "one folder for the day");
    assert_eq!(std::fs::read(days[0].join("gone.wav")).unwrap(), vec![2u8; 3000], "set aside whole, not deleted");
    // A day's folder is deleted once it is old; a newer one and anything else there stay.
    let today = chrono::Utc::now().date_naive();
    let old = aside.join((today - chrono::Days::new(40)).to_string());
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("old.wav"), b"x").unwrap();
    std::fs::write(aside.join("notes.txt"), b"x").unwrap();
    super::empty_old(&aside, today);
    assert!(!old.exists() && days[0].join("gone.wav").is_file() && aside.join("notes.txt").is_file());
    // The kept step's session can no longer be read: nobody knows what it plays.
    std::fs::write(audio.join("other.wav"), vec![3u8; 10]).unwrap();
    let session = h.read(|t| t.step(&id).map(|s| s.session.clone())).unwrap();
    std::fs::write(dir.join(super::DIR).join(super::OBJECTS).join(&session[..2]).join(&session[2..]), b"\x00{}").unwrap();
    drop(h);
    let h = History::open(&dir);
    let freed = h.trim(Keep::Nothing, InUse { files: Vec::new() }, None).unwrap();
    assert_eq!(freed.audio_files, 0);
    assert!(audio.join("other.wav").is_file() && audio.join("Kick.wav").is_file());
}

/// Appending a step for an ordinary edit (one note) to a project of 23,000 notes and a 2 MB
/// hosted plugin state (both on the edited track, the worst case), and each alone: the time on
/// the worker and the bytes written.
#[test]
fn a_one_note_step_is_small_and_quick_in_a_big_project() {
    for (notes, state) in [(23_000, 2_000_000), (23_000, 0), (500, 2_000_000), (500, 0)] {
        let dir = TempDir::new("tangents-history");
        let h = History::open(&dir);
        let mut studio = big(notes, state);
        let t = Instant::now();
        let a = h.append(None, "start", studio.engine.session_arc(), &meta(), 0);
        h.flush();
        let first = (t.elapsed(), step(&h, &a).bytes);
        let mut times = Vec::new();
        let mut sizes = Vec::new();
        let mut parent = a;
        for _ in 0..7 {
            one_more(&mut studio);
            let t = Instant::now();
            let id = h.append(Some(parent), "note", studio.engine.session_arc(), &meta(), 0);
            h.flush();
            times.push(t.elapsed());
            sizes.push(step(&h, &id).bytes);
            parent = id;
        }
        times.sort();
        let median = times[times.len() / 2];
        eprintln!(
            "history: {notes} notes, {state} bytes of plugin state: first step {:?} {} bytes; one-note steps median {median:?}, bytes {sizes:?}",
            first.0, first.1
        );
        assert!(sizes.iter().all(|b| *b < 16_000), "a few KB per step: {sizes:?}");
        assert!(median.as_millis() < 200, "{median:?}");
    }
}

/// A log written before the timeline (format 1, by the version before it: two lines from one
/// step, the later one current) reads as the same tree, its fork shown beside the step it left.
#[test]
fn a_log_from_before_the_timeline_reads_with_its_fork() {
    let t = super::Tree::parse(include_str!("fixture_v1.log"));
    assert_eq!(t.len(), 6);
    assert_eq!(t.head(), Some("b3f9c47efc78efa0"));
    let rows = crate::app::history::timeline::rows(&t);
    let shown: Vec<(String, bool, bool)> = rows.iter().map(|r| (r.label.clone(), r.is_fork(), r.here)).collect();
    assert_eq!(
        shown,
        [
            ("agent: key".to_string(), false, true),
            ("agent: tempo".to_string(), false, false),
            ("agent: bars".to_string(), true, false),
            ("agent: tempo".to_string(), false, false),
            ("history starts".to_string(), false, false),
        ]
    );
    assert_eq!(rows[2].kind, crate::app::history::timeline::Kind::Fork { steps: 2 });
    assert_eq!(t.redo_child("a3e86ba7336d0744"), Some("4ccc58245c16f37f"), "redo follows the line made last");
}
