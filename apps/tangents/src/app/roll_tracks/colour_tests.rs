//! Note colours in the piano rolls and on the chords (see `ui::note_colour`): by note, a roll
//! note takes the colour of the pitch class it sounds at and a chord its root's; by track, as
//! before.

use super::*;
use crate::app::chords::ChordMsg;
use crate::app::look_feel::LookMsg;
use crate::app::roll::tests_support::app;
use crate::model::chords::Kind;
use crate::model::note_colour::{ColourBy, System};
use crate::ui::note_colour;
use crate::ui::oklch::Oklch;
use crate::ui::palette::hex;

/// An app in C major with a piano roll instrument holding a C major scale run (C4 … C5, an
/// 8th apart) and a C major chord (C4 E4 G4) in bar 2.
fn with_run() -> (Tangents, TrackId, soundcraft_engine::model::ClipId, Vec<NoteKey>) {
    let mut a = app();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    let _ = a.update(Message::AddRollTrack);
    let r = a.studio.roll_tracks()[0];
    let q = a.studio.ticks_per_beat();
    let mut notes: Vec<NoteKey> =
        [60u8, 62, 64, 65, 67, 69, 71, 72].iter().enumerate().map(|(i, &pitch)| NoteKey { pitch, start: i as i64 * q / 2, length: q / 2 }).collect();
    notes.extend([60u8, 64, 67].map(|pitch| NoteKey { pitch, start: 4 * q, length: 2 * q }));
    let with: Vec<(NoteKey, u8)> = notes.iter().map(|n| (*n, 100)).collect();
    a.studio.action("notes", |s, k| s.add_hand_notes(k, r.clip, &with)).unwrap();
    a.sync();
    (a, r.track, r.clip, notes)
}

fn by(a: &mut Tangents, b: ColourBy) {
    let _ = a.update(Message::Look(LookMsg::By(b)));
}

/// What lane `t`'s note `n` is filled with.
fn lane_ink(a: &Tangents, t: TrackId, clip: soundcraft_engine::model::ClipId, n: &NoteKey) -> iced::Color {
    a.lane_program(t, clip).roll().ink_of(n)
}

#[test]
fn by_note_a_roll_note_takes_its_pitch_class_colour_and_by_track_the_tracks() {
    let (mut a, t, clip, notes) = with_run();
    for s in [System::Fifths, System::Castel] {
        let _ = a.update(Message::Look(LookMsg::System(s)));
        by(&mut a, ColourBy::Note);
        assert!(a.lane_program(t, clip).roll().by_note);
        for n in &notes {
            let want = note_colour::treated(s, 1.0, n.pitch % 12);
            assert_eq!(hex(lane_ink(&a, t, clip, n)), hex(want), "{s:?} pitch {}", n.pitch);
        }
        // Octaves share a colour; neighbours on the scale do not.
        assert_eq!(hex(lane_ink(&a, t, clip, &notes[0])), hex(lane_ink(&a, t, clip, &notes[7])));
        assert_ne!(hex(lane_ink(&a, t, clip, &notes[0])), hex(lane_ink(&a, t, clip, &notes[1])));
    }
    by(&mut a, ColourBy::Track);
    let track = crate::ui::theme::track_ink(a.roll_color(t));
    let roll = a.lane_program(t, clip);
    assert_eq!(roll.roll().rest_alpha(), 0.82, "by track, as before");
    for n in &notes {
        assert_eq!(hex(roll.roll().ink_of(n)), hex(track));
    }
}

#[test]
fn the_editor_colours_its_notes_the_same_way() {
    let mut a = app();
    let synth = a.studio.synth;
    a.studio
        .action("notes", |s, k| {
            for pitch in [60, 62, 64] {
                s.add_note(k, &NoteKey { pitch, start: 0, length: 240 })?;
            }
            Ok(())
        })
        .unwrap();
    a.sync();
    by(&mut a, ColourBy::Note);
    let notes = a.notes.clone();
    assert_eq!(notes.len(), 3);
    for n in &notes {
        assert_eq!(hex(a.editor_roll().ink_of(n)), hex(note_colour::of(i32::from(n.pitch))));
    }
    assert_eq!(a.editor_roll().rest_alpha(), 1.0, "by note, whole: the colour keeps its contrast");
    by(&mut a, ColourBy::Track);
    let track = crate::ui::theme::track_ink(a.inst_color(a.studio.active));
    assert_eq!(a.studio.synth, synth);
    for n in &notes {
        assert_eq!(hex(a.editor_roll().ink_of(n)), hex(track));
    }
}

#[test]
fn a_roll_following_the_chord_is_coloured_by_the_pitch_it_sounds_at() {
    let (mut a, t, clip, notes) = with_run();
    by(&mut a, ColourBy::Note);
    // V: G B D. The scale run snaps to it, so most notes sound elsewhere.
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
    let m = a.roll_sound(t).expect("it follows the chord");
    let mut moved = 0;
    for n in &notes {
        let heard = m.heard(n.pitch, n.start, n.length);
        assert_eq!(hex(lane_ink(&a, t, clip, n)), hex(note_colour::of(i32::from(heard))), "pitch {} sounds {heard}", n.pitch);
        if heard % 12 != n.pitch % 12 {
            moved += 1;
            assert_ne!(hex(lane_ink(&a, t, clip, n)), hex(note_colour::of(i32::from(n.pitch))));
        }
    }
    assert!(moved >= 3, "{moved}");
    // Its ghosts are drawn where the notes sound: each in its own pitch's colour.
    let lane = a.lane_program(t, clip);
    assert!(!lane.ghosts.is_empty());
    assert!(lane.roll().ghost_sound.is_none());
    // Its folded line the same.
    let folded = Folded {
        notes: notes.iter().map(|n| (n.start, n.length, n.pitch, 100)).collect(),
        color: iced::Color::WHITE,
        time: a.time_of(t),
        head: a.head(),
        muted: false,
        by_note: true,
        sound: a.roll_sound(t),
    };
    for n in &notes {
        let heard = m.heard(n.pitch, n.start, n.length);
        assert_eq!(hex(folded.ink(&(n.start, n.length, n.pitch, 100))), hex(note_colour::of(i32::from(heard))));
    }
    // Off: as written.
    let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
    for n in &notes {
        assert_eq!(hex(lane_ink(&a, t, clip, n)), hex(note_colour::of(i32::from(n.pitch))));
    }
}

#[test]
fn at_depth_0_the_roll_and_the_chords_are_neutral_as_on_the_canvas() {
    let (mut a, t, clip, notes) = with_run();
    by(&mut a, ColourBy::Note);
    let _ = a.update(Message::Look(LookMsg::Depth(0.0)));
    let _ = a.update(Message::Look(LookMsg::DepthDone));
    for n in &notes {
        assert!(Oklch::of(lane_ink(&a, t, clip, n)).c < 0.02, "pitch {}", n.pitch);
    }
    for c in a.chord_row_tints().into_iter().flatten() {
        assert!(Oklch::of(c).c < 0.02);
    }
}

#[test]
fn a_chord_takes_its_roots_colour_and_off_stays_neutral() {
    let (mut a, ..) = with_run();
    by(&mut a, ColourBy::Note);
    let scale = a.chord_scale().unwrap();
    let tints = a.chord_row_tints();
    assert_eq!(tints.len(), scale.len() + 1);
    assert_eq!(tints[0], None, "off");
    // C major: I on c, ii on d, …, vii° on b.
    for (d, pc) in [0u8, 2, 4, 5, 7, 9, 11].into_iter().enumerate() {
        assert_eq!(scale.pc(d as i64), pc);
        assert_eq!(tints[d + 1].map(hex), Some(hex(note_colour::of(i32::from(pc)))), "degree {d}");
    }
    // The chosen chord's cell is lit in its root's colour, not the accent.
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Triad)))));
    let lit = crate::ui::theme::chord_cell_in(true, 1.0, tints[5])(&iced::Theme::Dark, iced::widget::button::Status::Active);
    let want = crate::ui::theme::chord_wash(note_colour::of(7), 1.0);
    assert_eq!(lit.background, Some(iced::Background::Color(want)));
    by(&mut a, ColourBy::Track);
    assert!(a.chord_row_tints().iter().all(Option::is_none), "by track: the accent, as before");
}

#[test]
fn the_key_n_switches_the_rolls_and_the_chords() {
    let (mut a, t, clip, notes) = with_run();
    by(&mut a, ColourBy::Note);
    let note = hex(lane_ink(&a, t, clip, &notes[1]));
    assert!(a.chord_row_tints()[1].is_some());
    let _ = a.update(Message::ToggleNoteColours);
    assert!(!a.look.prefs.note_colours.by_note());
    assert_eq!(hex(lane_ink(&a, t, clip, &notes[1])), hex(crate::ui::theme::track_ink(a.roll_color(t))));
    assert!(a.chord_row_tints().iter().all(Option::is_none));
    let _ = a.update(Message::ToggleNoteColours);
    assert_eq!(hex(lane_ink(&a, t, clip, &notes[1])), note);
    assert!(a.chord_row_tints()[1].is_some());
}
