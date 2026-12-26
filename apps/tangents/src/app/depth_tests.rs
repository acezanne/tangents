//! The chord field's transposition depth in the app (its arithmetic: `model::depth`): what the
//! player and a mixdown play, the project file, undo.

use super::Message;
use super::Tangents;
use super::chords::ChordMsg;
use super::roll::tests_support::app;
use crate::model::chords::Kind;
use crate::model::notes::NoteKey;
use crate::ui::knob::KnobInput;
use soundcraft_engine::model::TrackId;

const DRAWN: [(u8, i64, i64); 8] =
    [(60, 0, 480), (64, 480, 240), (69, 960, 960), (72, 1920, 240), (76, 2160, 120), (57, 2880, 960), (65, 3840, 480), (60, 4560, 120)];

/// A canvas instrument and a piano roll one, each with a phrase in C major.
fn rig() -> (Tangents, TrackId, TrackId) {
    let mut a = app();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let lead = a.studio.synth;
    let _ = a.update(Message::AddRollTrack);
    let roll = *a.studio.roll_tracks().last().unwrap();
    let canvas = a.studio.instruments()[0];
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let keys = |down: u8| DRAWN.map(|(p, start, length)| (NoteKey { pitch: p - down, start, length }, 90));
    a.studio.action("notes", |s, k| s.add_hand_notes(k, canvas.clip, &keys(0))).unwrap();
    a.studio.action("notes", |s, k| s.add_hand_notes(k, roll.clip, &keys(24))).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_eq!(canvas.track, lead);
    (a, lead, roll.track)
}

fn five(a: &mut Tangents) {
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
}

fn turn(a: &mut Tangents, i: KnobInput) {
    let _ = a.update(Message::Chords(ChordMsg::Depth(i)));
}

/// The slider dragged from where it is to `percent`, in three moves.
fn drag(a: &mut Tangents, percent: f32) {
    let by = (a.projects.meta.chords.depth.percent() - percent) / 100.0 * crate::ui::fader::DRAG_RANGE_PX;
    turn(a, KnobInput::Begin);
    for _ in 0..3 {
        turn(a, KnobInput::Drag { dy: by / 3.0, fine: false });
    }
    turn(a, KnobInput::End);
    assert_eq!(a.projects.meta.chords.depth.percent(), percent);
}

/// What the player's table makes of `t`'s phrase, `down` semitones lower: pitch and gain.
fn plays(a: &Tangents, t: TrackId, down: u8) -> Vec<(u8, u16)> {
    let strong = |start: i64, len: i64| start % 960 == 0 || len >= 960;
    DRAWN.iter().map(|(p, start, len)| a.chords.maps.sound(t, (p - down, Some(*start)), strong(*start, *len), None)).collect()
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let dir = crate::tempdir::TempDir::new("tangents-depth");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("b.wav");
    a.studio.bounce(&f).unwrap();
    crate::recording::read_wav(&f).unwrap().0
}

#[test]
fn the_depth_moves_some_of_the_notes_in_the_player_and_the_editors_alike() {
    let (mut a, lead, roll) = rig();
    let written: Vec<(u8, u16)> = DRAWN.iter().map(|n| (n.0, 1000)).collect();
    five(&mut a);
    let full = plays(&a, lead, 0);
    let full_maps = a.studio.chord_maps.clone();
    assert!(full.iter().zip(&written).filter(|(f, w)| f != w).count() >= 4);
    assert!(full_maps.iter().all(|m| m.1.notes.is_none()), "at 100 % the maps alone, as before");
    drag(&mut a, 0.0);
    assert_eq!(plays(&a, lead, 0), written);
    assert!(a.studio.chord_maps.is_empty() && a.roll_sound(roll).is_none());
    drag(&mut a, 50.0);
    let half = plays(&a, lead, 0);
    let low = plays(&a, roll, 24);
    assert!(half.iter().zip(full.iter().zip(&written)).all(|(h, (f, w))| h == f || h == w));
    let moved = half.iter().zip(&written).filter(|(h, w)| h != w).count() + low.iter().zip(&written).filter(|(h, w)| h.0 + 24 != w.0).count();
    assert!(moved > 0 && half != full, "{half:?} {low:?}");
    // The editors draw what plays.
    for (t, down) in [(lead, 0), (roll, 24)] {
        let v = a.studio.chord_maps.iter().find(|m| m.0 == t).unwrap().1.clone();
        let seen: Vec<u8> = DRAWN.iter().map(|(p, s, l)| v.heard(p - down, *s, *l)).collect();
        assert_eq!(seen, plays(&a, t, down).iter().map(|p| p.0).collect::<Vec<_>>());
    }
    let sounding = a.sounding_notes(roll, &DRAWN.map(|(p, start, length)| NoteKey { pitch: p - 24, start, length }));
    assert!(sounding.iter().any(|n| DRAWN.iter().any(|d| d.1 == n.start && d.0 - 24 != n.pitch)));
    // Back at 100 %: as it was.
    turn(&mut a, KnobInput::Reset);
    assert_eq!((plays(&a, lead, 0), &a.studio.chord_maps), (full, &full_maps));
}

#[test]
fn a_mixdown_plays_the_depth_and_its_ends_are_the_old_ones() {
    let (mut a, _, _) = rig();
    let off = bounce(&mut a);
    five(&mut a);
    let full = bounce(&mut a);
    assert_ne!(off, full);
    drag(&mut a, 0.0);
    assert_eq!(bounce(&mut a), off, "0 %: as with the chords off");
    drag(&mut a, 50.0);
    let half = bounce(&mut a);
    assert!(half != off && half != full);
    let _ = a.update(Message::Chords(ChordMsg::DepthDim));
    let velocities =
        |a: &Tangents| a.studio.instruments().iter().chain(&a.studio.roll_tracks()).flat_map(|i| a.studio.hand_notes_of(i.clip)).collect::<Vec<_>>();
    let stored = velocities(&a);
    assert_ne!(bounce(&mut a), half, "dimmed");
    assert!(stored == velocities(&a) && stored.iter().all(|n| n.1 == 90), "stored velocities stay");
    drag(&mut a, 100.0);
    assert_eq!(bounce(&mut a), full, "100 %, dimming on or off: all of the chord");
}

#[test]
fn a_drag_is_one_undo_step_and_the_switch_another() {
    let (mut a, lead, _) = rig();
    five(&mut a);
    let full = plays(&a, lead, 0);
    drag(&mut a, 30.0);
    let some = plays(&a, lead, 0);
    let _ = a.update(Message::Chords(ChordMsg::DepthDim));
    assert!(a.projects.meta.chords.depth.dim);
    let _ = a.update(Message::Undo);
    let d = a.projects.meta.chords.depth;
    assert_eq!((d.percent(), d.dim), (30.0, false));
    assert_eq!(plays(&a, lead, 0), some);
    let _ = a.update(Message::Undo);
    assert_eq!((a.projects.meta.chords.depth.percent(), plays(&a, lead, 0)), (100.0, full));
    assert!(a.projects.meta.chords.pick.is_some(), "the chord stays chosen");
    assert_eq!(a.studio.hand_notes_of(a.studio.instruments()[0].clip).len(), DRAWN.len());
    let _ = a.update(Message::Redo);
    assert_eq!((a.projects.meta.chords.depth.percent(), plays(&a, lead, 0)), (30.0, some));
}

#[test]
fn an_edit_ranks_the_notes_again() {
    let (mut a, _, _) = rig();
    five(&mut a);
    drag(&mut a, 50.0);
    let before = a.studio.chord_maps.clone();
    let clip = a.studio.instruments()[0].clip;
    a.studio.action("more", |s, k| s.add_hand_notes(k, clip, &[(NoteKey { pitch: 72, start: 5760, length: 960 }, 90)])).unwrap();
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    assert_ne!(a.studio.chord_maps, before);
}

#[test]
fn it_is_kept_in_the_project_file_and_absent_in_an_old_one() {
    let (mut a, _, _) = rig();
    five(&mut a);
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    assert!(!text.contains("\"depth\":") && !text.contains("depth_dim"), "nothing written at 100 %, off");
    let old: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(old.chords.depth, crate::model::depth::Depth::default());
    assert_eq!(old.chords.depth.percent(), 100.0);
    drag(&mut a, 40.0);
    let _ = a.update(Message::Chords(ChordMsg::DepthDim));
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(back.chords, a.projects.meta.chords);
    assert_eq!((back.chords.depth.percent(), back.chords.depth.dim), (40.0, true));
}

#[test]
fn a_parts_mixdown_plan_ranks_each_of_its_chords() {
    use crate::model::chords::Pick;
    use crate::model::sections::{Section, Sounding, Step};
    let (mut a, lead, _) = rig();
    let chord = |at: f64, degree: usize| Step {
        at,
        sound: Sounding { pick: Some(Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into(), own: None },
    };
    let part = Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![chord(0.0, 3), chord(4.0, 4)] };
    let (_, notes, changes) = a.part_plan(&part, 2);
    assert!(notes.is_empty() && changes.iter().all(|c| c.notes.is_none()), "100 %: the maps alone");
    drag(&mut a, 50.0);
    let (init, notes, changes) = a.part_plan(&part, 2);
    let first = &notes.iter().find(|n| n.0 == lead).unwrap().1;
    let then = changes.iter().find(|c| c.track == lead).unwrap().notes.clone().unwrap();
    assert!(init.iter().any(|i| i.0 == lead) && first.notes() != then.notes(), "a table for each chord");
}

/// What the notes sounded like before the mixer worked the depth out at each note (the samples'
/// hashes then, by this machine's arithmetic): a bounce, dimming off and on, and a part's mixdown,
/// lead-in held or not, at 0, 37, 50 and 100 %.
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
const BEFORE: [[u64; 4]; 3] = [
    [0x1f2b_8d9b_7105_5baa, 0x250e_dd17_9f50_a0a3, 0x508d_084f_89d5_3b49, 0x6ccb_e6bf_50f5_4b05],
    [0x1f2b_8d9b_7105_5baa, 0x0c1d_e447_e43f_f3ea, 0x1efc_fdf5_a7f3_27b2, 0x6ccb_e6bf_50f5_4b05],
    [0xa599_72d3_37a0_8266, 0x8c04_ac97_e2f8_52cf, 0x933b_5fc3_7702_f07f, 0xa17c_ee45_e5d4_86bf],
];

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[test]
fn a_depth_at_rest_sounds_to_the_sample_as_it_did() {
    use crate::app::export::ExportMsg;
    use crate::app::sections::SectionMsg;
    use crate::model::chords::Pick;
    use crate::model::sections::{Section, Sounding, Step};
    use std::hash::{Hash as _, Hasher as _};
    let hash = |w: &[Vec<f32>]| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in w {
            for x in c {
                x.to_bits().hash(&mut h);
            }
        }
        h.finish()
    };
    let (mut a, _, _) = rig();
    five(&mut a);
    for (dim, was) in [false, true].into_iter().zip(BEFORE) {
        for (p, was) in [0.0, 37.0, 50.0, 100.0].into_iter().zip(was) {
            a.projects.set_depth(crate::model::depth::Depth { dim, ..Default::default() }.at(p));
            a.apply_chords(false);
            assert_eq!(hash(&bounce(&mut a)), was, "{p} %, dimming {dim}");
        }
    }
    let chord = |at: f64, degree: usize| Step {
        at,
        sound: Sounding { pick: Some(Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into(), own: None },
    };
    a.projects.set_sections(vec![Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![chord(0.0, 3), chord(4.0, 4)] }]);
    a.sections.fake = Some(0);
    let _ = a.update(Message::Section(SectionMsg::Play(1)));
    let dir = crate::tempdir::TempDir::new("tangents-depth-base");
    std::fs::create_dir_all(&dir).unwrap();
    for held in [false, true] {
        for (p, was) in [0.0, 37.0, 50.0, 100.0].into_iter().zip(BEFORE[2]) {
            let mut f = a.projects.meta.chords.clone();
            f.lead_held = held;
            f.depth = crate::model::depth::Depth { dim: true, ..Default::default() }.at(p);
            a.projects.set_chords(f);
            let path = dir.join("p.wav");
            let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
            while a.export.job.is_some() {
                std::thread::sleep(std::time::Duration::from_millis(5));
                let _ = a.export_tick();
            }
            assert_eq!(hash(&crate::recording::read_wav(&path).unwrap().0), was, "a part at {p} %");
        }
    }
}

/// The depth ramped from 1.3 to 99.3 % over the arrangement (no note starts right on a step of a
/// percent).
fn ramp(a: &mut Tangents) {
    use crate::model::chord_params::ChordParam;
    a.edit_matrix("ramp", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![crate::model::movement::stroke(&[(0.0, 0.013), (1.0, 0.993)]).unwrap()];
        m.add_row(crate::model::matrix::Source::Curve { id: c }, vec![super::chord_auto::target(ChordParam::Depth)]);
    });
    a.chord_steps_tick();
}

#[test]
fn a_ramp_moves_the_notes_in_the_order_of_their_thresholds() {
    use soundcraft_mix::PitchDepth;
    let (mut a, lead, _) = rig();
    five(&mut a);
    ramp(&mut a);
    let at = |percent: f32| -> Vec<u8> {
        let table = a.chords.maps.at(PitchDepth { percent, dim: false });
        DRAWN.iter().map(|(p, s, l)| table.sound(lead, (*p, Some(*s)), s % 960 == 0 || *l >= 960, None).0).collect()
    };
    let (none, all) = (at(0.0), at(100.0));
    assert_eq!(none, DRAWN.map(|n| n.0));
    let mut count = 0;
    for p in 0..=100 {
        let now = at(p as f32);
        let moved = now.iter().zip(&all).zip(&none).filter(|((n, f), w)| n == f && f != w).count();
        assert!(moved >= count && now.iter().zip(all.iter().zip(&none)).all(|(n, (f, w))| n == f || n == w), "{p}");
        count = moved;
    }
    assert!(count >= 4);
}

#[test]
fn a_mixdown_reads_a_moving_depth_as_each_note_starts() {
    let (mut a, lead, roll) = rig();
    five(&mut a);
    ramp(&mut a);
    let heard = bounce(&mut a);
    // The same, its notes written by hand where the ramp has them, the chords off.
    let total = a.studio.total_ticks() as f32;
    let written: Vec<Vec<NoteKey>> = [(lead, 0u8), (roll, 24)]
        .into_iter()
        .map(|(t, down)| {
            let v = &a.studio.chord_maps.iter().find(|m| m.0 == t).unwrap().1;
            let one = |(p, start, length): (u8, i64, i64)| {
                let d = soundcraft_mix::PitchDepth { percent: 1.3 + start as f32 / total * 98.0, dim: false };
                NoteKey { pitch: v.played(p - down, start, start % 960 == 0 || length >= 960, d).0, start, length }
            };
            DRAWN.map(one).to_vec()
        })
        .collect();
    let as_drawn: Vec<u8> = DRAWN.iter().map(|n| n.0).collect();
    let moved = written[0].iter().zip(&as_drawn).filter(|(n, d)| n.pitch != **d).count();
    assert!(moved > 0 && moved < DRAWN.len(), "some of them");
    let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
    a.edit_matrix("off", |m| m.rows.clear());
    let clips = [a.studio.instruments()[0].clip, a.studio.roll_tracks().last().unwrap().clip];
    for (clip, (notes, down)) in clips.into_iter().zip(written.iter().zip([0u8, 24])) {
        let old: Vec<NoteKey> = DRAWN.iter().map(|(p, start, length)| NoteKey { pitch: p - down, start: *start, length: *length }).collect();
        a.studio.action("move", |s, k| s.delete_hand_notes(k, clip, &old)).unwrap();
        let new: Vec<(NoteKey, u8)> = notes.iter().map(|n| (*n, 90)).collect();
        a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &new)).unwrap();
    }
    a.sync();
    a.apply_chords(false);
    assert!(bounce(&mut a) == heard);
}
