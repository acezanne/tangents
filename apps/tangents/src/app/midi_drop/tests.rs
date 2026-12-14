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

/// What instrument track `t`'s shapes play (its rendered notes), as (start, pitch, length,
/// velocity).
fn notes_of(a: &Tangents, t: TrackId) -> Vec<(i64, u8, i64, u8)> {
    let clip = a.studio.instruments().into_iter().find(|i| i.track == t).unwrap().clip;
    let mut v: Vec<_> = a.studio.rendered_notes_of(clip).into_iter().map(|(k, vel)| (k.start, k.pitch, k.length, vel)).collect();
    v.sort_unstable();
    v
}

/// Instrument track `t`'s piano-roll notes.
fn hand_of(a: &Tangents, t: TrackId) -> Vec<(i64, u8, i64, u8)> {
    let clip = a.studio.instruments().into_iter().find(|i| i.track == t).unwrap().clip;
    let mut v: Vec<_> = a.studio.hand_notes_of(clip).into_iter().map(|(k, vel)| (k.start, k.pitch, k.length, vel)).collect();
    v.sort_unstable();
    v
}

/// Instrument track `t`'s canvas shapes.
fn shapes_of(a: &Tangents, t: TrackId) -> usize {
    let i = a.studio.instruments().iter().position(|x| x.track == t).unwrap();
    a.canvas.shapes.iter().filter(|s| s.inst == i).count()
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

/// A new project starts in A minor with a little shuffle; a file's own tempo and key still win.
#[test]
fn a_new_projects_a_minor_gives_way_to_the_files_key_and_tempo() {
    let new_app = || {
        let s = crate::studio::Studio::new_project().unwrap();
        let rev = s.engine.revision;
        let mut a = Tangents::with(s, crate::app::Projects::new(None, crate::model::project::ProjectFile::new("n".into(), 1), rev));
        a.dialogs = false;
        a
    };
    let mut a = new_app();
    assert_eq!(a.studio.key(), (9, "minor".to_string()));
    assert!(a.untouched(), "a new project, its key and shuffle included");
    let bytes = riddim();
    let _dir = drop_file(&mut a, "Sleng.MID", &bytes);
    let mut plain = app();
    let _dir2 = drop_file(&mut plain, "Sleng.MID", &bytes);
    assert_eq!((a.studio.bpm(), a.studio.key()), (plain.studio.bpm(), plain.studio.key()), "the file's, as on any untouched project");
    assert_eq!(a.studio.bpm(), 90.0);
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
    // Both are shapes on the canvas now, playing the file note for note, velocities kept; no
    // piano-roll notes besides (nothing plays twice).
    let skank = named(&a, "skank organ");
    assert_eq!(notes_of(&a, synth), file_notes(&f, 0), "the bass, note for note");
    assert_eq!(notes_of(&a, skank), file_notes(&f, 1), "every note of the chords, velocities kept");
    assert!(shapes_of(&a, synth) > 0 && shapes_of(&a, skank) >= 3, "{} {}", shapes_of(&a, synth), shapes_of(&a, skank));
    assert!(hand_of(&a, synth).is_empty() && hand_of(&a, skank).is_empty());
    assert_eq!(a.projects.meta.shapes, a.canvas.shapes, "saved with the project");
    let pinned = a.settings_of(skank);
    assert!(pinned.grid.is_some() && pinned.mode.is_some() && pinned.detail.is_some(), "{pinned:?}");
    // The canvas shows them as it shows any shape's notes.
    let skank_inst = a.studio.instruments().iter().position(|i| i.track == skank).unwrap();
    assert_eq!(a.canvas.rendered.iter().filter(|r| r.inst == skank_inst).count(), file_notes(&f, 1).len());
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
    assert!(a.canvas.shapes.is_empty(), "the shapes are gone");
    assert_eq!(a.settings_of(synth), crate::model::settings::TrackSettings::default(), "the synth's settings are its own again");
    // Redo brings everything back, playing as before.
    a.studio.redo().unwrap();
    a.sync();
    assert_eq!(notes_of(&a, synth), file_notes(&f, 0));
    assert!(shapes_of(&a, synth) > 0);
}

#[test]
fn the_files_timing_and_velocities_survive_later_canvas_edits() {
    let mut a = app();
    // Humanised: the second note 9 ticks late and short, the third early.
    let bytes = file(1, 960, &[track(Some("bass"), &[], &[(0, 0, 200, 36, 120), (0, 489, 150, 39, 70), (0, 950, 400, 43, 99)], None)]);
    let f = midi_file::read(&bytes).unwrap();
    let _dir = drop_file(&mut a, "bass.mid", &bytes);
    let synth = a.studio.instruments()[0].track;
    let mut want = file_notes(&f, 0);
    want.sort_unstable();
    assert_eq!(notes_of(&a, synth), want);
    // The project's grid changes (the track keeps its own), and a shape is drawn on another
    // track: both render the canvas again.
    a.set_grid(crate::model::grid::Grid { den: 8, triplet: false });
    a.sync();
    let key = a.studio.gesture("draw");
    let i = a.studio.add_instrument(&key).unwrap();
    let mut all = a.canvas.shapes.clone();
    all.push(crate::model::shapes::Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst: i,
        anchors: vec![
            crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(0.0, 3.0)),
            crate::model::shapes::Anchor::corner(crate::model::shapes::Pt::new(2.0, 3.0)),
        ],
        ..Default::default()
    });
    let mark = a.new_mark();
    a.commit(&key, mark, all).unwrap();
    a.studio.end_gesture();
    a.sync();
    assert_eq!(notes_of(&a, synth), want, "as the file has them still");
    // A shape moved on the grid plays what it renders: its notes leave the file's timing.
    let key = a.studio.gesture("move");
    let mut all = a.canvas.shapes.clone();
    for s in all.iter_mut().filter(|s| s.inst == 0) {
        *s = s.shifted(1.0, 0.0);
    }
    let mark = a.new_mark();
    a.commit(&key, mark, all).unwrap();
    a.studio.end_gesture();
    a.sync();
    assert!(notes_of(&a, synth).iter().all(|n| n.0 % 240 == 0), "on the grid now: {:?}", notes_of(&a, synth));
    assert_eq!(notes_of(&a, synth).len(), 3);
}

#[test]
fn the_imported_shapes_are_matrix_sources_like_any() {
    let mut a = app();
    let _dir = drop_file(&mut a, "riddim.mid", &riddim());
    let n = a.canvas.shapes.len();
    assert!(n > 0);
    let mut m = a.projects.meta.matrix.clone();
    m.rows.push(crate::model::matrix::Row::new(1, crate::model::matrix::Source::Shape { index: n - 1 }, Vec::new()));
    a.projects.set_matrix(m);
    // Taking the first shape away moves the row's source with the shape it named.
    let key = a.studio.gesture("delete");
    let all = a.canvas.shapes[1..].to_vec();
    let mark = a.new_mark();
    a.commit(&key, mark, all).unwrap();
    a.studio.end_gesture();
    let row = a.projects.meta.matrix.rows.last().unwrap();
    assert_eq!(row.source, crate::model::matrix::Source::Shape { index: n - 2 });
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
    // The two-bar bass three times over (the last time its first bar only), as shapes beside
    // the note there.
    assert_eq!(hand_of(&a, synth), [(0, 60, 480, VELOCITY)], "the note stays");
    let mut want = vec![];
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
    assert!(hand_of(&a, synth).is_empty(), "replace takes the note away");
    assert_eq!(notes_of(&a, synth), want);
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

/// A melodic channel may go to a new piano roll instrument as plain notes (no shapes).
#[test]
fn a_channel_goes_to_a_new_piano_roll_instrument_as_its_notes() {
    let mut a = app();
    touch(&mut a);
    let bytes = riddim();
    let f = midi_file::read(&bytes).unwrap();
    let _dir = drop_file(&mut a, "riddim.mid", &bytes);
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(0, Target::NewRoll)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(1, Target::Skip)));
    let _ = a.update(Message::MidiFile(MidiDropMsg::Target(2, Target::Skip)));
    let _ = a.view();
    let shapes = a.canvas.shapes.len();
    let _ = a.update(Message::MidiFile(MidiDropMsg::Import));
    assert!(a.midi_drop.dialog.is_none(), "{:?}", a.status);
    let rolls = a.studio.roll_tracks();
    assert_eq!(rolls.len(), 1, "a piano roll instrument");
    let mut got: Vec<_> = a.studio.hand_notes_of(rolls[0].clip).into_iter().map(|(k, v)| (k.start, k.pitch, k.length, v)).collect();
    got.sort_unstable();
    let mut want: Vec<_> = file_notes(&f, 0).into_iter().filter(|n| n.0 < a.studio.total_ticks()).collect();
    want.sort_unstable();
    assert_eq!(got.len(), want.len());
    assert_eq!(a.canvas.shapes.len(), shapes, "no shapes");
    assert!(a.settings_of(rolls[0].track).roll);
    let _ = a.update(Message::Undo);
    assert!(a.studio.roll_tracks().is_empty());
}
