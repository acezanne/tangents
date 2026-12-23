use super::*;
use crate::app::keys::Nudge;
use crate::app::roll::tests_support::app;

fn open(a: &mut Tangents) {
    if !a.view.key_panel {
        let _ = a.update(Message::KeyPanel(KeyMsg::Toggle));
    }
}

#[test]
fn stepping_holds_at_the_list_ends_and_goes_round_the_roots() {
    let names = scales::mode_names();
    assert_eq!(step_mode(&names, "major", -1), "major", "held at the top");
    assert_eq!(step_mode(&names, "major", 1), names[1]);
    let last = names[names.len() - 1];
    assert_eq!(step_mode(&names, last, 1), last, "held at the bottom");
    assert_eq!(step_mode(&names, last, -1), names[names.len() - 2]);
    assert_eq!(step_root(11, 1), 0, "b up is c");
    assert_eq!(step_root(0, -1), 11, "c down is b");
    assert_eq!(step_root(4, 3), 7);
    // The list's window follows the selection, moving as little as it can.
    assert_eq!(keep_in_view(0, 3, 10, 110), 0);
    assert_eq!(keep_in_view(0, 10, 10, 110), 1);
    assert_eq!(keep_in_view(50, 20, 10, 110), 20);
    assert_eq!(keep_in_view(105, 109, 10, 110), 100);
}

#[test]
fn the_arrows_step_the_mode_and_shift_the_root_while_the_panel_is_open() {
    let mut a = app();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    // Closed: the arrows are the editors' (the panel takes nothing).
    assert!(a.key_panel_takes(&Message::Nudge(Nudge { steps: 0, beats: 0, semitones: 1 })).is_none());
    open(&mut a);
    // Open: up, down and shift up, down are the panel's (sent on once no field has focus), and
    // left and right are still the editors'.
    for semis in [1, -1, 12, -12] {
        assert!(a.key_panel_takes(&Message::Nudge(Nudge { steps: 0, beats: 0, semitones: semis })).is_some(), "{semis}");
    }
    assert!(a.key_panel_takes(&Message::Nudge(Nudge { steps: 1, beats: 0, semitones: 0 })).is_none());
    // The selected notes stay where they are under an arrow while it is open.
    let notes = a.studio.notes();
    a.view.selection = notes.clone();
    let _ = a.update(Message::Nudge(Nudge { steps: 0, beats: 0, semitones: 1 }));
    assert_eq!(a.studio.notes(), notes, "no semitone nudge while the panel is open");
    // What the keys send: the mode down the list (held at the top), the root round.
    let _ = a.update(Message::KeyPanel(KeyMsg::StepMode(-1)));
    assert_eq!(a.studio.key(), (0, "major".into()), "held at the list's top");
    let _ = a.update(Message::KeyPanel(KeyMsg::StepMode(1)));
    assert_eq!(a.studio.key().1, scales::mode_names()[1]);
    let _ = a.update(Message::KeyPanel(KeyMsg::StepRoot(-1)));
    assert_eq!(a.studio.key().0, 11, "c down is b");
    let _ = a.update(Message::KeyPanel(KeyMsg::StepRoot(1)));
    assert_eq!(a.studio.key().0, 0);
    // Each one undo step, as the old pickers made.
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.key().0, 11);
    // The last mode, then on: held; the list window has it in view.
    let names = scales::mode_names();
    let last = names[names.len() - 1];
    let _ = a.update(Message::SetMode(last.into()));
    let _ = a.update(Message::KeyPanel(KeyMsg::StepMode(1)));
    assert_eq!(a.studio.key().1, last);
    assert!(a.view.key_list_top + a.modes_shown() > names.len() - 1 && a.view.key_list_top < names.len());
    // Escape closes it; choosing a value does not.
    let _ = a.update(Message::KeyPanel(KeyMsg::Mode(2)));
    let _ = a.update(Message::KeyPanel(KeyMsg::Root(5)));
    assert!(a.view.key_panel, "choosing keeps it open");
    assert_eq!(a.studio.key(), (5, names[2].to_string()));
    let _ = a.update(Message::Escape);
    assert!(!a.view.key_panel);
}

#[test]
fn the_toolbar_opens_and_closes_it_and_it_is_no_undo_step() {
    let mut a = app();
    let undo = a.studio.engine.can_undo();
    let rev = a.studio.engine.revision;
    let _ = a.update(Message::KeyPanel(KeyMsg::Toggle));
    assert!(a.view.key_panel);
    // A popover opening elsewhere or a click elsewhere leaves it.
    let _ = a.update(Message::Toggle(crate::state::Popup::Grid));
    let _ = a.update(Message::Dismiss);
    assert!(a.view.key_panel);
    let _ = a.update(Message::KeyPanel(KeyMsg::Toggle));
    assert!(!a.view.key_panel);
    assert_eq!((a.studio.engine.can_undo(), a.studio.engine.revision), (undo, rev));
}

#[test]
fn the_preview_plays_on_the_inspected_instrument_or_the_first() {
    let (i1, i2, r) = (TrackId(10), TrackId(11), TrackId(12));
    let all = [i1, i2, r];
    assert_eq!(preview_target(Channel::Inst(1), i2, &all), Some(i2), "the inspected canvas instrument");
    assert_eq!(preview_target(Channel::Roll(12), i1, &all), Some(r), "the inspected piano roll instrument");
    for tab in [Channel::Drums, Channel::DrumTrack(40), Channel::Audio(41), Channel::Main] {
        assert_eq!(preview_target(tab, i2, &all), Some(i1), "{tab:?}: the arrangement's first");
    }
    assert_eq!(preview_target(Channel::Drums, i2, &[]), None, "none: nothing to play on");
    assert_eq!(preview_target(Channel::Inst(0), i2, &[]), None);
    // In the app: the synth inspected; the drums inspected; the button off with none.
    let mut a = app();
    let first = a.studio.instruments()[0].track;
    let _ = a.update(Message::AddInstrument);
    let second = a.studio.instruments()[1].track;
    a.set_tab(Channel::Inst(1));
    assert_eq!(a.preview_track(), Some(second));
    a.set_tab(Channel::Drums);
    assert_eq!(a.preview_track(), Some(first));
}

#[test]
fn the_preview_sounds_the_scale_and_leaves_the_project_as_it_was() {
    let mut a = app();
    let _ = a.update(Message::SetRoot(2));
    let _ = a.update(Message::SetMode("dorian".into()));
    open(&mut a);
    let (rev, undo, notes) = (a.studio.engine.revision, a.studio.engine.can_undo(), a.studio.notes());
    let port = a.audition.port();
    let t0 = Instant::now();
    a.preview_start(t0);
    let p = a.scale_preview.clone().expect("playing");
    assert_eq!(p.pitches.len(), 8, "root to octave");
    assert_eq!(p.pitches[0], 62);
    assert_eq!(p.lit(), Some(0));
    assert_eq!(a.audition.held().pitches(|pt, _| pt == port), vec![62], "the root sounds through the auditions");
    // Each step on: the next note, the one before ended.
    a.preview_tick(t0 + STEP * 3);
    assert_eq!(a.scale_preview.as_ref().and_then(Preview::lit), Some(3));
    assert_eq!(a.audition.held().pitches(|pt, _| pt == port), vec![p.pitches[3]]);
    // Past the top: it ends, nothing left sounding.
    a.preview_tick(t0 + STEP * 20);
    assert!(a.scale_preview.is_none());
    assert!(a.audition.held().pitches(|pt, _| pt == port).is_empty());
    assert_eq!((a.studio.engine.revision, a.studio.engine.can_undo(), a.studio.notes()), (rev, undo, notes), "nothing written");
}

#[test]
fn the_preview_stops_and_restarts_cleanly() {
    let mut a = app();
    open(&mut a);
    let port = a.audition.port();
    let held = |a: &Tangents| a.audition.held().pitches(|pt, _| pt == port);
    // Pressed again: it stops, its note ends.
    let _ = a.update(Message::KeyPanel(KeyMsg::Preview));
    assert!(a.scale_preview.is_some() && !held(&a).is_empty());
    let _ = a.update(Message::KeyPanel(KeyMsg::Preview));
    assert!(a.scale_preview.is_none() && held(&a).is_empty());
    // A new mode restarts it in the new key, from its root.
    let _ = a.update(Message::KeyPanel(KeyMsg::Preview));
    a.preview_tick(Instant::now() + STEP * 2);
    let _ = a.update(Message::KeyPanel(KeyMsg::StepRoot(1)));
    let p = a.scale_preview.clone().expect("restarted");
    assert_eq!(p.key, a.studio.key());
    assert_eq!(held(&a), vec![p.pitches[0]], "only the new root sounds");
    // Closing the panel stops it.
    let _ = a.update(Message::KeyPanel(KeyMsg::Close));
    assert!(a.scale_preview.is_none() && held(&a).is_empty());
    // So does another project.
    open(&mut a);
    let _ = a.update(Message::KeyPanel(KeyMsg::Preview));
    let _ = a.update(Message::NewProject);
    assert!(a.scale_preview.is_none() && held(&a).is_empty() && !a.view.key_panel);
}

#[test]
fn drum_and_audio_tracks_fold_while_the_panel_or_the_matrix_is_open() {
    let mut a = app();
    let d = a.studio.base_drums.0;
    let _ = a.update(Message::AddDrumTrack);
    let d2 = a.studio.drum_tracks().iter().map(|x| x.track.0).find(|t| *t != d).expect("a second drum track");
    // The user's own fold on the second.
    a.toggle_fold(false, d2);
    assert!(!a.drum_folded(d) && a.drum_folded(d2));
    let mine = a.view.folded_drums.clone();
    // The panel: both fold; closed, each as it was.
    open(&mut a);
    assert!(a.drum_folded(d) && a.drum_folded(d2));
    let _ = a.update(Message::KeyPanel(KeyMsg::Close));
    assert!(!a.drum_folded(d) && a.drum_folded(d2));
    assert_eq!(a.view.folded_drums, mine, "the user's folds untouched");
    // The matrix the same.
    let _ = a.update(Message::Chords(super::super::chords::ChordMsg::Open));
    assert!(a.chords.open && a.drum_folded(d));
    // Both: held until the last closes.
    open(&mut a);
    let _ = a.update(Message::Chords(super::super::chords::ChordMsg::Open));
    assert!(a.drum_folded(d), "the panel still holds them");
    let _ = a.update(Message::KeyPanel(KeyMsg::Toggle));
    assert!(!a.drum_folded(d) && a.drum_folded(d2));
    // Opened by hand meanwhile: open now and afterwards; folded by hand: folded afterwards.
    open(&mut a);
    a.toggle_fold(false, d);
    assert!(!a.drum_folded(d));
    a.toggle_fold(false, d2);
    assert!(!a.drum_folded(d2), "the user's own fold undone by hand");
    a.toggle_fold(false, d2);
    assert!(a.drum_folded(d2));
    let _ = a.update(Message::KeyPanel(KeyMsg::Close));
    assert!(!a.drum_folded(d) && a.drum_folded(d2));
    assert!(a.view.fold_except.is_empty());
    // Another project while open: nothing left folded by the panel.
    open(&mut a);
    let _ = a.update(Message::NewProject);
    let base = a.studio.base_drums.0;
    assert!(!a.view.key_panel && !a.drum_folded(base));
    // An audio track the same.
    open(&mut a);
    assert!(a.audio_folded(4242));
    let _ = a.update(Message::KeyPanel(KeyMsg::Close));
    assert!(!a.audio_folded(4242));
}

#[test]
fn every_haiku_fits_the_chord_sheets_column_and_the_panel_line_by_line() {
    let w = super::narrow_geo(crate::app::super_panel::KEY_W).info_w.min(HAIKU_W);
    assert!(panel_w(364.0) > 364.0 && panel_w(364.0) <= 364.0 + crate::model::viewport::TAIL, "wider over a small grid, within its margin");
    assert_eq!(panel_w(600.0), 600.0, "as wide as the grid where that is room enough");
    for m in crate::model::scales::mode_names() {
        for l in crate::model::mode_info::haiku(m).unwrap() {
            let has = crate::ui::theme::text_w(l, crate::ui::theme::CAPTION);
            assert!(has <= w, "{m}: \"{l}\" is {has} wide, the column {w}");
        }
    }
}
