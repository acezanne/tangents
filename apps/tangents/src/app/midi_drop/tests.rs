use super::*;
use crate::app::audio::AudioMsg;
use crate::app::roll::tests_support::app;
use crate::midi_file::tests::{conductor, file, riddim, track};
use crate::model::drums::ROWS;
use std::sync::Arc;

const BAR: i64 = 4 * 960;

/// Drops `bytes` as a file named `name`.
fn drop_file(a: &mut Tangents, name: &str, bytes: &[u8]) -> crate::tempdir::TempDir {
    let dir = crate::tempdir::TempDir::new("tangents-midi-drop");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    // Each drop on its own, not a burst of several.
    a.midi_drop.last = None;
    let _ = a.update(Message::Audio(AudioMsg::Dropped(path)));
    dir
}

/// The hand notes of instrument track `t`, as (start, pitch, length, velocity).
fn notes_of(a: &Tangents, t: TrackId) -> Vec<(i64, u8, i64, u8)> {
    let clip = a.studio.instruments().into_iter().find(|i| i.track == t).unwrap().clip;
    let mut v: Vec<_> = a.studio.hand_notes_of(clip).into_iter().map(|(k, vel)| (k.start, k.pitch, k.length, vel)).collect();
    v.sort_unstable();
    v
}

/// What the file says a channel plays, as (start, pitch, length, velocity).
fn file_notes(f: &MidiFile, ch: u8) -> Vec<(i64, u8, i64, u8)> {
    f.channel(ch).unwrap().notes.iter().map(|n| (n.start, n.pitch, n.length, n.velocity)).collect()
}

fn named(a: &Tangents, name: &str) -> TrackId {
    a.studio.engine.session().tracks.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no track {name}")).id
}

/// A one-bar edit: a note on the synth.
fn touch(a: &mut Tangents) {
    a.studio.action("note", |s, k| s.add_note(k, &NoteKey { pitch: 60, start: 0, length: 480 })).unwrap();
    a.sync();
}

#[test]
fn a_new_project_is_untouched_until_something_is_done() {
    let mut a = app();
    assert!(a.untouched(), "a new project");
    touch(&mut a);
    assert!(!a.untouched(), "a note");
    a.studio.undo().unwrap();
    a.sync();
    assert!(!a.untouched(), "an undone edit can be redone: not untouched");

    let mut a = app();
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    assert!(!a.untouched(), "two bars");
    let mut a = app();
    let t = a.studio.base_drums;
    a.studio.action("hit", |s, k| s.add_drum_hits(k, t, &[(7, 480, 120, 90, 0)])).unwrap();
    assert!(!a.untouched(), "a hat added to the kicks");
}

#[test]
fn an_untouched_project_takes_a_reasonable_file_whole_in_one_undo_step() {
    let mut a = app();
    let bytes = riddim();
    let f = midi_file::read(&bytes).unwrap();
    let synth = a.studio.instruments()[0].track;
    let _dir = drop_file(&mut a, "Sleng.MID", &bytes);
    assert!(a.midi_drop.dialog.is_none(), "no questions asked");
    assert_eq!((a.studio.bars(), a.studio.bpm(), a.studio.meter()), (2, 90.0, (4, 4)), "{:?}", a.status);
    // The synth took the first channel and its name; the next has a new track.
    assert_eq!(a.studio.engine.session().track(synth).unwrap().name, "bass");
    assert_eq!(notes_of(&a, synth), file_notes(&f, 0), "the bass, note for note");
    assert_eq!(notes_of(&a, named(&a, "skank organ")), file_notes(&f, 1), "every note of the chords, velocities kept");
    // Channel 10 replaced the kicks, each on its row.
    let row = |n: &str| ROWS.iter().position(|r| *r == n).unwrap();
    let mut hits: Vec<(usize, i64, u8)> = a.studio.drum_hits_full(a.studio.base_drums).into_iter().map(|h| (h.0, h.1, h.3)).collect();
    hits.sort_unstable();
    assert_eq!(hits, [(row("bd"), 0, 120), (row("bd"), 4 * 960, 120), (row("sd"), 2 * 960, 100), (row("sd"), 6 * 960, 100), (row("hh"), 960, 60)]);
    assert_eq!(a.studio.instruments().len(), 2);
    assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("Sleng.MID: 2 bars at 90 bpm")), "{:?}", a.status);
    // One undo step takes it all back.
    a.studio.undo().unwrap();
    a.sync();
    assert!(!a.studio.engine.can_undo());
    assert_eq!((a.studio.bars(), a.studio.bpm(), a.studio.instruments().len()), (1, 120.0, 1));
    assert_eq!(a.studio.engine.session().track(synth).unwrap().name, "synth");
    assert_eq!(a.studio.drum_hits_full(a.studio.base_drums).len(), 4, "the kicks are back");
}

#[test]
fn a_file_without_drums_clears_the_new_projects_kicks() {
    let mut a = app();
    let _dir = drop_file(&mut a, "tune.mid", &file(1, 960, &[track(Some("lead"), &[], &[(0, 0, 960, 72, 99)], None)]));
    assert!(a.studio.drum_hits_full(a.studio.base_drums).is_empty());
    assert_eq!(a.studio.engine.session().track(a.studio.instruments()[0].track).unwrap().name, "lead");
}

#[test]
fn a_touched_project_or_a_large_file_asks() {
    let mut a = app();
    touch(&mut a);
    let _dir = drop_file(&mut a, "riddim.mid", &riddim());
    let d = a.midi_drop.dialog.as_ref().expect("the dialog");
    assert_eq!(d.rows.len(), 3);
    assert_eq!(d.rows[2], Choice { target: Target::Track(a.studio.base_drums), replace: true }, "drums to the drums");
    assert_eq!(d.rows[0].target, Target::New);
    let _ = a.view();
    // Escape cancels, nothing changed.
    let tracks = a.studio.track_count();
    let _ = a.update(Message::Key(iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    }));
    assert!(a.midi_drop.dialog.is_none(), "escape cancels");
    assert_eq!(a.studio.track_count(), tracks);

    // Thirteen channels into a new project: asked too.
    let mut a = app();
    let notes: Vec<crate::midi_file::tests::N> = (0..14u8).filter(|c| *c != 9).map(|c| (c, 0, 960, 60, 64)).collect();
    let _dir = drop_file(&mut a, "many.mid", &file(1, 960, &[track(None, &[], &notes, None)]));
    assert!(a.midi_drop.dialog.is_some());
}

#[test]
fn a_short_file_repeats_and_replace_or_add_say_what_happens_to_the_notes_there() {
    let mut a = app();
    let synth = a.studio.instruments()[0].track;
    touch(&mut a);
    a.studio.action("bars", |s, k| s.set_bars(k, 5)).unwrap();
    let bytes = riddim();
    let f = midi_file::read(&bytes).unwrap();
    let _dir = drop_file(&mut a, "riddim.mid", &bytes);
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(0, Target::Track(synth))));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Replace(0, false)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(1, Target::Skip)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(2, Target::New)));
    let _ = a.view();
    let undo_depth = a.studio.engine.undo_history().len();
    let _ = a.update(Message::MidiFile(MidiDropMsg::Import));
    assert!(a.midi_drop.dialog.is_none(), "{:?}", a.status);
    assert_eq!(a.studio.engine.undo_history().len(), undo_depth + 1, "one undo step");
    assert_eq!(a.studio.bars(), 5, "the arrangement keeps its length");
    // The two-bar bass three times over (the last time its first bar only), after the note there.
    let mut want = vec![(0, 60, 480, VELOCITY)];
    for rep in 0..3 {
        for n in file_notes(&f, 0) {
            if rep * 2 * BAR + n.0 < 5 * BAR {
                want.push((rep * 2 * BAR + n.0, n.1, n.2.min(5 * BAR - rep * 2 * BAR - n.0), n.3));
            }
        }
    }
    want.sort_unstable();
    assert_eq!(notes_of(&a, synth), want, "added, repeated");
    assert!(!a.studio.engine.session().tracks.iter().any(|t| t.name == "skank organ"), "skipped");
    let drums = a.studio.drum_tracks();
    assert_eq!(drums.len(), 2, "a new drum track");
    let new = drums.iter().find(|d| d.track != a.studio.base_drums).unwrap().track;
    assert_eq!(a.studio.drum_hits_full(new).len(), 5 + 5 + 3, "every hit of 2½ repeats");
    // Replace takes the note away.
    a.studio.undo().unwrap();
    a.sync();
    let _dir = drop_file(&mut a, "riddim.mid", &bytes);
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(0, Target::Track(synth))));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Replace(0, true)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Import));
    assert!(!notes_of(&a, synth).contains(&(0, 60, 480, VELOCITY)));
    assert_eq!(notes_of(&a, synth).len(), want.len() - 1);
    // The new tracks are named after the channels.
    assert_eq!(a.studio.engine.session().track(named(&a, "skank organ")).map(|t| t.name.as_str()), Some("skank organ"));
}

#[test]
fn a_long_file_expands_the_arrangement_or_gives_the_picked_section() {
    // Eight bars, a note at the start of each, pitch 60 + bar.
    let notes: Vec<crate::midi_file::tests::N> = (0..8u32).map(|b| (0, b * 3840, 960, 60 + b as u8, 100)).collect();
    let bytes = file(1, 960, &[conductor(&[(0, 100.0), (3840, 101.0)], (4, 4)), track(Some("keys"), &[], &notes, None)]);
    let mut a = app();
    touch(&mut a);
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let _dir = drop_file(&mut a, "long.mid", &bytes);
    let _ = a.update(Message::MidiFile(MidiDropMsg::Expand(false)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Section(5)));
    let _ = a.view();
    let _ = a.update(Message::MidiFile(MidiDropMsg::Import));
    assert_eq!(a.studio.bars(), 2);
    assert_eq!(a.studio.bpm(), 120.0, "the arrangement's tempo by default");
    let keys = named(&a, "keys");
    assert_eq!(notes_of(&a, keys), [(0, 65, 960, 100), (BAR, 66, 960, 100)], "bars 6 and 7");
    a.studio.undo().unwrap();
    a.sync();
    // A section past the end is pulled back to the last that fits.
    let _dir = drop_file(&mut a, "long.mid", &bytes);
    let _ = a.update(Message::MidiFile(MidiDropMsg::Expand(false)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Section(40)));
    let plan = a.dialog_plan(a.midi_drop.dialog.as_ref().unwrap());
    assert_eq!(plan.parts[0].notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [66, 67]);
    // Expand, and the file's tempo.
    let _ = a.update(Message::MidiFile(MidiDropMsg::Expand(true)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::TakeTempo(true)));
    assert_eq!(a.midi_drop.dialog.as_ref().unwrap().file.later_tempos, 1, "said in the dialog");
    let _ = a.update(Message::MidiFile(MidiDropMsg::Import));
    assert_eq!((a.studio.bars(), a.studio.bpm()), (8, 100.0));
    assert_eq!(notes_of(&a, named(&a, "keys")).len(), 8);
}

#[test]
fn the_preview_plays_a_copy_and_leaves_the_project_alone() {
    let mut a = app();
    touch(&mut a);
    let _dir = drop_file(&mut a, "riddim.mid", &riddim());
    let before = a.studio.engine.session_arc();
    let s = a.preview_studio().unwrap();
    assert_eq!(s.instruments().len(), 3, "the copy has the new tracks");
    assert!(Arc::ptr_eq(&before, &a.studio.engine.session_arc()), "the project is as it was");
    let _ = a.update(Message::MidiFile(MidiDropMsg::Cancel));
    assert!(a.midi_drop.dialog.is_none());
    assert!(Arc::ptr_eq(&before, &a.studio.engine.session_arc()));
}

#[test]
fn drops_take_midi_by_name_or_header_one_file_at_a_time() {
    let mut a = app();
    touch(&mut a);
    // A nameless file that starts like a MIDI file.
    let _dir = drop_file(&mut a, "riddim", &riddim());
    assert!(a.midi_drop.dialog.is_some());
    // A second file in the same drop is left out, and said so.
    let path = _dir.join("riddim");
    let _ = a.update(Message::Audio(AudioMsg::Dropped(path)));
    assert!(a.status.as_ref().is_some_and(|s| s.0.starts_with("several files dropped")), "{:?}", a.status);
    let _ = a.update(Message::MidiFile(MidiDropMsg::Cancel));
    // A format 2 file is refused with a reason; nothing changes.
    let tracks = a.studio.track_count();
    let _dir2 = drop_file(&mut a, "two.mid", &file(2, 960, &[track(None, &[], &[(0, 0, 960, 60, 64)], None)]));
    assert!(a.midi_drop.dialog.is_none());
    assert!(a.status.as_ref().is_some_and(|s| s.0.contains("format 2")), "{:?}", a.status);
    assert_eq!(a.studio.track_count(), tracks);
    // Zips and audio are not MIDI.
    let dir = crate::tempdir::TempDir::new("tangents-midi-drop-zip");
    std::fs::create_dir_all(&dir).unwrap();
    for (n, b) in [("kit.zip", b"PK\x03\x04".as_slice()), ("riff.wav", b"RIFF"), ("song.MIDI", b"MThd")] {
        std::fs::write(dir.join(n), b).unwrap();
    }
    assert!(!is_midi_path(&dir.join("kit.zip")) && !is_midi_path(&dir.join("riff.wav")) && is_midi_path(&dir.join("song.MIDI")));
}
