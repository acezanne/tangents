//! A project made from the room's bars (see `made`): the room's time, key and sound, the notes
//! of the bars chosen (a plain copy on the metronome's grid, fitted on bars found), the kick
//! muted, made as "new project" makes one, the `made` line, the room's own document untouched.

use super::beats::{self, Corrections};
use super::capture::{self, Line};
use super::made::{self, Bars, Take};
use super::metronome::Clock;
use super::roll::Bar;
use super::{RoomMsg, Tangents};
use crate::app::scoped::Scoped;
use crate::app::{Message, Projects};
use crate::model::project::Store;
use soundcraft_dsp::plugins::basics::BASICS_INFO;
use soundcraft_engine::model::{ClipContent, Track};

fn app(store: Option<Store>) -> Tangents {
    crate::piano_samples::ensure(true);
    let (studio, projects, _) = Projects::boot(store);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn entered(store: Option<Store>) -> Tangents {
    let mut a = app(store);
    let _ = a.update(Message::Room(RoomMsg::Enter));
    a.finish_slide();
    a
}

/// The room's sound changed from its defaults: a parameter, an effect with a setting, the level.
fn shaped(a: &mut Tangents) {
    let ch = a.room_channel();
    a.in_room(|a| {
        a.studio.action("shape", |s, k| {
            s.set_param(k, "cutoff", 3000.0)?;
            let slot = s.add_effect(k, ch, BASICS_INFO.id)?;
            s.set_fx_param(k, ch, slot, "lowpass", 0.3)?;
            s.set_volume(k, ch, -4.5)
        })
    })
    .unwrap()
    .unwrap();
    a.room_doc_heard();
}

/// The metronome on at `bpm` in `meter`, bar 1 at 0 on the room's clock, `notes` played (start,
/// pitch, length in beats), bars `from..to` (from 0) chosen.
fn played(a: &mut Tangents, bpm: f32, meter: (u8, u8), notes: &[(f64, u8, f64)], bars: (i64, i64)) -> Clock {
    let r = &mut a.room;
    (r.metronome, r.code.bpm, r.meter, r.clock_t0) = (true, bpm, meter, 0.0);
    (r.root, r.scale) = (2, "dorian".into());
    let c = r.music();
    r.roll.bars = notes.iter().map(|&(b, p, len)| Bar { pitch: p, start: b * c.beat_len(), end: Some((b + len) * c.beat_len()), vel: 90 }).collect();
    r.time = (c.bar_start(bars.1) + 1.0) as f32;
    (r.band, r.band_file) = (Some((c.bar_start(bars.0), c.bar_start(bars.1))), false);
    c
}

fn track<'a>(a: &'a Tangents, name: &str) -> Option<&'a Track> {
    a.studio.engine.session().tracks.iter().find(|t| t.name == name)
}

fn notes_of(t: &Track) -> Vec<(u8, i64, i64, u8)> {
    let mut out: Vec<_> = t
        .playlists
        .iter()
        .flat_map(|p| &p.clips)
        .filter_map(|c| match &c.content {
            ClipContent::Midi { sequence } => Some(sequence.notes.iter().map(|n| (n.pitch, n.start, n.length, n.velocity)).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    out.sort_by_key(|n| (n.1, n.0));
    out
}

#[test]
fn a_project_from_the_metronomes_bars_has_the_rooms_time_key_sound_and_notes_and_no_kick() {
    let dir = crate::tempdir::TempDir::new("tangents-room-made");
    let store = Store::new(dir.to_path_buf());
    let mut a = entered(Some(store.clone()));
    let before_id = a.projects.meta.id.clone();
    shaped(&mut a);
    // Bars 2 and 3 of 3/4 at 90: one note before them (left out), one at bar 2's first beat, one
    // an eighth late in it, one into bar 3 under the pedal, one running past the end (cut).
    let notes = [(1.0, 60, 1.0), (3.0, 62, 1.0), (4.5, 64, 0.5), (6.0, 67, 0.5), (8.0, 69, 3.0)];
    let c = played(&mut a, 90.0, (3, 4), &notes, (1, 3));
    a.room.roll.pedal = vec![(6.2 * c.beat_len(), 127), (7.0 * c.beat_len(), 0)];
    a.room_put(&Line::Tempo { t: 0.0, bpm: 90.0 });
    let room_before = Scoped::alt(&a.studio).unwrap().engine.session().to_json().unwrap();
    let room_track = Scoped::alt(&a.studio).unwrap().engine.session().track(a.room_track().unwrap()).cloned().unwrap();
    let was = (a.gallery.welcome.is_some(), a.room.open);
    a.room_make_project().unwrap();
    a.slide_follow(was.0, was.1);
    // The room's own document as it was (it is let go when its slide is over).
    assert_eq!(Scoped::alt(&a.studio).unwrap().engine.session().to_json().unwrap(), room_before, "the room's document untouched");
    // Made and opened as a new project: named, written, the one before left as it leaves it.
    assert!(a.projects.meta.name.starts_with("piano room "), "{}", a.projects.meta.name);
    assert_ne!(a.projects.meta.id, before_id);
    assert!(store.list().iter().any(|p| p.id == a.projects.meta.id), "written at once, in the list");
    assert!(!a.room.open && a.gallery.welcome.is_none(), "the editor shows it");
    assert_eq!(a.slide.map(|s| s.toward), Some(crate::app::slide::Toward::RoomMain));
    // Time and key.
    assert!((a.studio.bpm() - 90.0).abs() < 1e-9);
    assert_eq!(a.studio.meter(), (3, 4));
    assert_eq!(a.studio.key(), (2, "dorian".to_string()));
    assert_eq!(a.studio.bars(), 2, "as many bars as chosen");
    // The track: the room's channel whole, the notes of bars 2 and 3 copied (ticks from bar 2).
    let t = track(&a, made::TRACK).expect("the piano room capture track").clone();
    assert!(a.studio.is_roll_track(t.id), "a piano roll instrument");
    let i = |x: &Track| serde_json::to_value((&x.instrument, &x.mixer.inserts, x.mixer.volume_db, &x.mixer.pan)).unwrap();
    assert_eq!(i(&t), i(&room_track), "instrument, parameters, effects and level as in the room");
    let beat = 960;
    let got = notes_of(&t);
    assert_eq!(
        got,
        vec![(62, 0, beat, 90), (64, beat * 3 / 2, beat / 2, 90), (67, beat * 3, beat, 90), (69, beat * 5, beat, 90)],
        "a plain copy: the pedal holds 67 to its release, 69 is cut at the end"
    );
    // The kick's pad muted on the default drum track, nothing else.
    let mutes = a.studio.row_mutes_of(a.studio.base_drums);
    assert!(mutes[0] && mutes[1..].iter().all(|m| !m), "{mutes:?}");
    assert_eq!(store.read(&a.projects.meta.id).unwrap().muted_rows, vec!["bd".to_string()]);
    // A clean history: undo takes nothing of it away.
    let _ = a.studio.undo();
    assert!(track(&a, made::TRACK).is_some() && (a.studio.bpm() - 90.0).abs() < 1e-9);
    // The capture's `made` line.
    let caps = capture::list(&dir.join(capture::DIR));
    let lines = capture::lines(&std::fs::read_to_string(&caps[0].path).unwrap());
    let made = lines.iter().find_map(|l| match l {
        Line::Made { bars, bpm, name, from, .. } => Some((*bars, *bpm, name.clone(), *from)),
        _ => None,
    });
    assert_eq!(made, Some((2, 90.0, a.projects.meta.name.clone(), c.bar_start(1))));
}

#[test]
fn the_open_project_is_left_as_new_project_leaves_it() {
    let dir = crate::tempdir::TempDir::new("tangents-room-made-left");
    let store = Store::new(dir.to_path_buf());
    // An open project with a change: new project keeps it; so does make project.
    let left = |make: bool| {
        let mut a = app(Some(store.clone()));
        let _ = a.update(Message::NewProject);
        a.studio.action("tempo", |s, k| s.set_tempo(k, 133.0)).unwrap();
        let id = a.projects.meta.id.clone();
        if make {
            let _ = a.update(Message::Room(RoomMsg::Enter));
            a.finish_slide();
            played(&mut a, 120.0, (4, 4), &[(4.0, 60, 1.0)], (1, 2));
            a.room_make_project().unwrap();
        } else {
            let _ = a.update(Message::NewProject);
        }
        assert_ne!(a.projects.meta.id, id);
        (store.read(&id).map(|m| m.bpm).ok(), a.projects.meta.name.clone())
    };
    let (by_new, _) = left(false);
    let (by_make, name) = left(true);
    assert_eq!(by_new, Some(133.0));
    assert_eq!(by_make, by_new, "kept as new project keeps it");
    assert!(name.starts_with("piano room "));
}

#[test]
fn without_bars_chosen_nothing_is_made() {
    let mut a = entered(None);
    let id = a.projects.meta.id.clone();
    assert!(a.room_take().is_none());
    let _ = a.update(Message::Room(RoomMsg::Make));
    assert_eq!(a.projects.meta.id, id);
    assert!(a.room.open);
}

/// The ramp 80 → 110 piece (see `beats_tests`), its bars found, eight of them chosen.
fn ramp() -> (super::beats::tests::Score, Take) {
    let s = super::beats::tests::render(16, 4, |k| 80.0 + 30.0 * k as f64 / 64.0, super::beats::tests::four_four, 0.0, 3);
    let m = beats::analyse(&s.notes, &Corrections::default()).unwrap();
    let bars = m.bar_times();
    let span = (bars[2], bars[10]);
    let bpm = (m.bpm(Some(span)) * 10.0).round() / 10.0;
    let notes = s.notes.iter().map(|&(p, a, b, v)| (p, a, b, v)).collect();
    let take = Take { span, bars: Bars::Map(m), notes, pedal: Vec::new(), bpm, meter: (4, 4), key: (0, "major".into()) };
    (s, take)
}

#[test]
fn bars_found_in_free_playing_are_fitted_to_one_tempo_keeping_the_feel_in_the_beat() {
    let (s, take) = ramp();
    let f = made::fit(&take);
    assert_eq!(f.bars, 8);
    let bpb = match &take.bars {
        Bars::Map(m) => m.beats_per_bar,
        Bars::Clock(_) => 0,
    };
    let sec = |ticks: i64| ticks as f64 / 960.0 * 60.0 / take.bpm;
    // Each chosen note against where the score has it on the grid (its beat, at the one tempo),
    // and against where it was played (from the first bar chosen).
    let first = s.bars.iter().position(|b| (b - take.span.0).abs() < 0.07).expect("the bar chosen is the score's");
    let mut grid = Vec::new();
    let mut played = Vec::new();
    for (p, a, ..) in s.notes.iter().filter(|n| n.1 >= take.span.0 - 1e-6 && n.1 < take.span.1 - 1e-6) {
        let k = s.beats.partition_point(|b| *b <= a + 1e-9) - 1;
        let into = (a - s.beats[k]) / (s.beats[k + 1] - s.beats[k]);
        let ideal = ((k - first * 4) as f64 + into) * 60.0 / take.bpm;
        let n = f.notes.iter().filter(|n| n.0 == *p).min_by(|x, y| (sec(x.1) - ideal).abs().total_cmp(&(sec(y.1) - ideal).abs())).unwrap();
        grid.push((sec(n.1) - ideal).abs() * 1e3);
        played.push((sec(n.1) - (a - take.span.0)).abs() * 1e3);
    }
    let stat = |v: &[f64]| (v.iter().fold(0.0f64, |m, x| m.max(*x)), v.iter().sum::<f64>() / v.len() as f64);
    let (gmax, gmean) = stat(&grid);
    let (pmax, pmean) = stat(&played);
    eprintln!(
        "ramp 80 → 110, bars 3–10 at {:.1} bpm, {} notes: from the grid max {gmax:.1} ms mean {gmean:.1} ms; from as played max {pmax:.1} ms mean {pmean:.1} ms",
        take.bpm,
        grid.len()
    );
    assert!(bpb == 4 && f.notes.len() == grid.len());
    assert!(gmax < 25.0 && gmean < 8.0, "on the grid where the score has them (max {gmax:.1}, mean {gmean:.1} ms)");
    assert!(pmax > 50.0, "the rubato flattened: notes moved from where they were played");
}

#[test]
fn the_pedal_holds_a_note_to_its_release_or_its_next_strike() {
    let notes = [(60, 0.0, 0.5, 80), (62, 0.2, 0.4, 80), (60, 1.0, 1.2, 80), (64, 3.0, 3.1, 80)];
    let pedal = [(0.1, 127), (1.5, 0), (2.9, 100)];
    let ends = made::sustained(&notes, &pedal, 4.0);
    assert_eq!(ends, vec![1.0, 1.5, 1.5, 4.0], "struck again ends it, the release ends it, a pedal never let up holds to the end");
    let c = Clock { bpm: 120.0, num: 4, den: 4, t0: 0.0 };
    let take = Take { span: (0.0, 2.0), bars: Bars::Clock(c), notes: notes.to_vec(), pedal: pedal.to_vec(), bpm: 120.0, meter: (4, 4), key: (0, "major".into()) };
    let f = made::fit(&take);
    assert_eq!(f.lengthened, 3);
    assert_eq!(f.notes[0], (60, 0, 1920, 80));
}

#[test]
fn a_room_in_another_signature_counts_its_beats_in_quarters() {
    let mut a = entered(None);
    played(&mut a, 180.0, (6, 8), &[(6.0, 60, 1.0)], (1, 2));
    let t = a.room_take().unwrap();
    assert_eq!((t.bpm, t.meter), (90.0, (6, 8)), "180 eighths a minute are 90 quarters");
    let f = made::fit(&t);
    assert_eq!(f.notes, vec![(60, 0, 480, 90)]);
}

#[test]
fn a_project_made_has_the_rooms_scratchpad_progression_rows_and_structures() {
    use crate::model::chords::{Abs, Kind};
    use crate::model::{progressions, structures};
    let mut a = entered(None);
    let e7 = Abs { root: 4, kind: Kind::Seventh, stack: vec![0, 4, 7, 10], implied: None };
    let mut row = progressions::new_row(&[]);
    row.insert(0, e7.clone(), 4.0);
    let room = Scoped::alt_mut(&mut a.projects).unwrap();
    room.set_scratchpad(vec![e7.clone()]);
    room.set_progressions(vec![row.clone()]);
    let mut twice = structures::new_structure(&[]);
    twice.items.push(structures::Item { part: structures::PartRef::Row(row.id), times: 2 });
    room.set_structures(vec![twice.clone()]);
    played(&mut a, 120.0, (4, 4), &[(4.0, 60, 1.0)], (1, 2));
    a.room_make_project().unwrap();
    let made = &Scoped::main(&a.projects).meta;
    assert_eq!((&made.scratchpad, &made.progressions, &made.structures), (&vec![e7], &vec![row], &vec![twice]));
    assert!(made.sections.is_empty(), "the rows stay rows");
}
