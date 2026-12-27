use super::*;
use crate::app::roll::tests_support::app;
use crate::model::project::ProjectFile;

/// An app in c major, the panel open.
fn panel() -> Tangents {
    let mut a = app();
    let _ = a.update(Message::SetRoot(0));
    let _ = a.update(Message::SetMode("major".into()));
    a.chords.open = true;
    a
}

fn send(a: &mut Tangents, m: PanelMsg) {
    let _ = a.update(Message::Chords(ChordMsg::Panel(m)));
}

/// A press and release on `s` without moving: a click.
fn click(a: &mut Tangents, s: Source) {
    send(a, PanelMsg::Press(s.clone()));
    send(a, PanelMsg::Click(s));
    send(a, PanelMsg::Release);
}

fn triad(root: u8, minor: bool) -> Abs {
    Abs { root, kind: Kind::Triad, stack: vec![0, if minor { 3 } else { 4 }, 7], implied: None }
}

fn held(a: &Tangents) -> Vec<u8> {
    let port = a.audition.port();
    a.audition.held().pitches(|pt, _| pt == port)
}

#[test]
fn the_info_shows_the_chord_hovered_else_chosen_else_the_tonic() {
    let mut a = panel();
    assert_eq!(a.info_chord(), Some(triad(0, false)), "nothing chosen: the tonic's triad");
    let _ = a.update(Message::Chords(ChordMsg::Key(Some(4))));
    assert_eq!(a.info_chord(), Some(triad(7, false)), "V chosen");
    send(&mut a, PanelMsg::Hover(triad(9, true)));
    assert_eq!(a.info_chord(), Some(triad(9, true)), "vi hovered");
    // Leaving another chord changes nothing; leaving this one falls back.
    send(&mut a, PanelMsg::HoverOut(triad(2, true)));
    assert_eq!(a.info_chord(), Some(triad(9, true)));
    send(&mut a, PanelMsg::HoverOut(triad(9, true)));
    assert_eq!(a.info_chord(), Some(triad(7, false)));
}

#[test]
fn a_click_previews_on_the_scale_previews_instrument_stopped_or_playing_and_writes_nothing() {
    let mut a = panel();
    a.auto.available = true;
    let (rev, notes, sections) = (a.studio.engine.revision, a.studio.notes(), a.projects.meta.sections.clone());
    let undo = a.studio.engine.undo_history().len();
    click(&mut a, Source::Cell(4, Kind::Triad));
    assert!(!a.player.is_playing(), "the panel's click starts no transport");
    assert!(a.sections.take.is_none(), "and no take");
    let s = a.chords.panel.sound.as_ref().expect("sounding");
    assert_eq!(Some(s.track), a.preview_track(), "the scale preview's instrument");
    assert_eq!(s.pitches, vec![55, 59, 62], "G B D from the octave under middle c");
    assert_eq!(held(&a), vec![55, 59, 62]);
    assert_eq!(a.projects.meta.chords.pick.as_ref().map(|p| p.degree), Some(4), "chosen too");
    assert_eq!((a.studio.engine.revision, a.studio.notes(), a.studio.engine.undo_history().len()), (rev, notes.clone(), undo), "nothing written");
    assert_eq!(a.projects.meta.sections, sections);
    // About a beat on, it ends: nothing left sounding.
    let until = s.until;
    a.chord_panel_follow(until + Duration::from_millis(1));
    assert!(a.chords.panel.sound.is_none());
    // The next one ends what sounded before it.
    click(&mut a, Source::Cell(0, Kind::Triad));
    click(&mut a, Source::Cell(5, Kind::Seventh));
    assert_eq!(held(&a), vec![57, 60, 64, 67], "Am7 alone");
    a.chord_preview_stop();
    assert!(held(&a).is_empty());
    // Playback starting under a preview ends it.
    click(&mut a, Source::Cell(3, Kind::Triad));
    a.toggle_play();
    a.chord_panel_follow(Instant::now());
    assert!(held(&a).is_empty(), "stopped by the transport");
    // Playing: a click sounds too, over the arrangement, and writes nothing.
    let (rev, undo) = (a.studio.engine.revision, a.studio.engine.undo_history().len());
    click(&mut a, Source::Cell(1, Kind::Triad));
    assert!(a.player.is_playing(), "the transport rolls on");
    assert_eq!(held(&a), vec![50, 53, 57], "Dm while playing");
    a.chord_panel_follow(Instant::now());
    assert_eq!(held(&a), vec![50, 53, 57], "the transport rolling does not end it");
    assert_eq!((a.studio.engine.revision, a.studio.notes(), a.studio.engine.undo_history().len()), (rev, notes, undo), "nothing written");
    let until = a.chords.panel.sound.as_ref().expect("sounding").until;
    a.chord_panel_follow(until + Duration::from_millis(1));
    assert!(a.chords.panel.sound.is_none() && held(&a).is_empty(), "it ends after its beat");
    assert_eq!(a.projects.meta.chords.pick.as_ref().map(|p| p.degree), Some(1), "still chosen");
    a.player.stop();
    // No instrument to play on: no preview.
    assert_eq!(preview_pitches(&triad(0, false), Voicing::default(), 1), vec![52, 55, 60], "the first inversion");
}

#[test]
fn play_on_hover_waits_its_dwell_and_only_when_switched_on_stopped_or_playing() {
    let mut a = panel();
    let t0 = Instant::now();
    send(&mut a, PanelMsg::Hover(triad(5, false)));
    a.chord_panel_follow(t0 + DWELL * 3);
    assert!(a.chords.panel.sound.is_none(), "off by default");
    assert!(!crate::model::project::Prefs::default().chords_hover_play);
    a.chords.panel.hover_play = true;
    send(&mut a, PanelMsg::HoverOut(triad(5, false)));
    send(&mut a, PanelMsg::Hover(triad(9, true)));
    let at = a.chords.panel.dwell.expect("waiting");
    a.chord_panel_follow(at + DWELL / 2);
    assert!(a.chords.panel.sound.is_none(), "not yet");
    // Moved on before the dwell: the first never sounds.
    send(&mut a, PanelMsg::HoverOut(triad(9, true)));
    send(&mut a, PanelMsg::Hover(triad(2, true)));
    let at = a.chords.panel.dwell.expect("waiting");
    a.chord_panel_follow(at + DWELL);
    assert_eq!(held(&a), vec![50, 53, 57], "Dm after the dwell");
    assert!(a.chords.panel.dwell.is_none(), "once");
    assert_eq!(a.projects.meta.chords.pick, None, "hovering chooses nothing");
    // Playing: it sounds too, chooses nothing and is no undo step; leaving it lets it ring out
    // its beat as stopped.
    a.chord_preview_stop();
    a.toggle_play();
    let (rev, undo) = (a.studio.engine.revision, a.studio.engine.undo_history().len());
    send(&mut a, PanelMsg::HoverOut(triad(2, true)));
    send(&mut a, PanelMsg::Hover(triad(7, false)));
    let at = a.chords.panel.dwell.expect("waiting");
    a.chord_panel_follow(at + DWELL / 2);
    assert!(a.chords.panel.sound.is_none(), "not yet");
    a.chord_panel_follow(at + DWELL);
    assert!(a.player.is_playing());
    assert_eq!(held(&a), vec![55, 59, 62], "G while playing");
    assert_eq!(a.projects.meta.chords.pick, None, "hovering chooses nothing");
    assert_eq!((a.studio.engine.revision, a.studio.engine.undo_history().len()), (rev, undo));
    send(&mut a, PanelMsg::HoverOut(triad(7, false)));
    assert!(a.chords.panel.hover.is_none() && a.chords.panel.dwell.is_none());
    let until = a.chords.panel.sound.as_ref().expect("sounding").until;
    a.chord_panel_follow(until + Duration::from_millis(1));
    assert!(held(&a).is_empty());
    // A hover after leaving waits its own dwell again.
    send(&mut a, PanelMsg::Hover(triad(4, true)));
    assert!(a.chords.panel.sound.is_none());
    a.player.stop();
}

#[test]
fn the_scratchpad_previews_while_playing_too_and_the_lane_only_chooses() {
    let mut a = panel();
    send(&mut a, PanelMsg::Add(triad(9, true)));
    assert_eq!(a.projects.meta.scratchpad, vec![triad(9, true)]);
    a.toggle_play();
    let (rev, undo) = (a.studio.engine.revision, a.studio.engine.undo_history().len());
    // The scratchpad: a click, and play on hover.
    click(&mut a, Source::Scratch(0));
    assert_eq!(held(&a), vec![57, 60, 64], "Am from the scratchpad");
    a.chord_preview_stop();
    a.chords.panel.hover_play = true;
    send(&mut a, PanelMsg::Hover(triad(9, true)));
    let at = a.chords.panel.dwell.expect("waiting");
    a.chord_panel_follow(at + DWELL);
    assert_eq!(held(&a), vec![57, 60, 64], "Am hovered in the scratchpad");
    send(&mut a, PanelMsg::HoverOut(triad(9, true)));
    a.chord_preview_stop();
    // The lane (its own messages, not the panel's): the panel closed or open alike.
    a.chords.open = false;
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((3, Kind::Triad)))));
    assert!(a.player.is_playing());
    assert!(held(&a).is_empty() && a.chords.panel.sound.is_none(), "F from the lane: chosen, not previewed");
    assert_eq!(a.projects.meta.chords.pick.as_ref().map(|p| p.degree), Some(3), "chosen");
    let _ = a.update(Message::Chords(ChordMsg::Key(Some(4))));
    assert_eq!(a.projects.meta.chords.pick.as_ref().map(|p| p.degree), Some(4), "by its key");
    let _ = a.update(Message::Chords(ChordMsg::Abs(triad(9, true))));
    assert_eq!(a.projects.meta.chords.pick.as_ref().and_then(|p| p.abs.clone()), Some(triad(9, true)), "a scratchpad chord");
    let _ = a.update(Message::Chords(ChordMsg::Pick(None)));
    assert!(held(&a).is_empty() && a.chords.panel.sound.is_none(), "none of them heard");
    a.player.stop();
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((3, Kind::Triad)))));
    assert!(held(&a).is_empty() && a.chords.panel.sound.is_none(), "nor stopped");
    assert_eq!(a.studio.engine.revision, rev, "nothing written");
    assert_eq!(a.studio.engine.undo_history().len(), undo, "no undo step");
    a.chord_preview_stop();
    a.player.stop();
}

#[test]
fn nothing_previews_while_a_take_records_it_would_be_captured() {
    let mut a = panel();
    let _ = a.update(Message::AddRollTrack);
    let t = a.studio.roll_tracks().last().unwrap().track;
    a.roll_rec.test_position = Some(0);
    a.chords.panel.hover_play = true;
    // A preview sounding when the take begins ends.
    click(&mut a, Source::Cell(0, Kind::Triad));
    assert!(!held(&a).is_empty());
    let _ = a.update(Message::RollRec(crate::app::roll_record::RollRecMsg::Toggle(t.0)));
    assert!(a.roll_rec.take.is_some(), "{:?}", a.roll_rec.note);
    assert!(a.preview_recorded());
    a.chord_panel_follow(Instant::now());
    assert!(held(&a).is_empty(), "ended by the take");
    // Clicks and hovers in the panel and on the lane sound nothing.
    click(&mut a, Source::Cell(4, Kind::Triad));
    send(&mut a, PanelMsg::Hover(triad(2, true)));
    let at = a.chords.panel.dwell.expect("waiting");
    a.chord_panel_follow(at + DWELL);
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((3, Kind::Triad)))));
    assert!(a.chords.panel.sound.is_none() && held(&a).is_empty());
    a.player.stop();
}

#[test]
fn the_scratchpad_adds_ignores_duplicates_reorders_and_removes_each_an_undo_step() {
    let mut a = panel();
    let (c, g, am, f) = (triad(0, false), triad(7, false), triad(9, true), triad(5, false));
    let undo = a.studio.engine.undo_history().len();
    // Dragged in from the matrix: to the place it is let go over.
    for (cell, at) in [((0, Kind::Triad), 0), ((4, Kind::Triad), 1), ((5, Kind::Triad), 1)] {
        send(&mut a, PanelMsg::Press(Source::Cell(cell.0, cell.1)));
        send(&mut a, PanelMsg::Move(Point::new(10.0, 10.0)));
        send(&mut a, PanelMsg::Move(Point::new(40.0, 10.0)));
        send(&mut a, PanelMsg::Over(Some(at)));
        send(&mut a, PanelMsg::Release);
    }
    assert_eq!(a.projects.meta.scratchpad, vec![c.clone(), am.clone(), g.clone()]);
    assert_eq!(a.studio.engine.undo_history().len(), undo + 3, "one step each");
    assert!(a.chords.panel.press.is_none() && !a.chords.panel.dragging);
    // Again: ignored, the one there pulses.
    assert!(!a.scratch_add(g.clone(), Some(0)));
    assert_eq!(a.chords.panel.pulse.map(|p| p.0), Some(2));
    assert_eq!(a.studio.engine.undo_history().len(), undo + 3);
    // A drag let go nowhere adds nothing.
    send(&mut a, PanelMsg::Press(Source::Cell(3, Kind::Triad)));
    send(&mut a, PanelMsg::Move(Point::new(0.0, 0.0)));
    send(&mut a, PanelMsg::Move(Point::new(50.0, 0.0)));
    send(&mut a, PanelMsg::Release);
    assert_eq!(a.projects.meta.scratchpad.len(), 3);
    // Reordered by dragging: G to the front; by its menu: C right.
    send(&mut a, PanelMsg::Press(Source::Scratch(2)));
    send(&mut a, PanelMsg::Move(Point::new(0.0, 0.0)));
    send(&mut a, PanelMsg::Move(Point::new(-50.0, 0.0)));
    send(&mut a, PanelMsg::Over(Some(0)));
    send(&mut a, PanelMsg::Release);
    assert_eq!(a.projects.meta.scratchpad, vec![g.clone(), c.clone(), am.clone()]);
    send(&mut a, PanelMsg::Shift(1, 1));
    assert_eq!(a.projects.meta.scratchpad, vec![g.clone(), am.clone(), c.clone()]);
    send(&mut a, PanelMsg::Shift(2, 1));
    assert_eq!(a.projects.meta.scratchpad, vec![g.clone(), am.clone(), c.clone()], "held at the end");
    send(&mut a, PanelMsg::Remove(0));
    assert_eq!(a.projects.meta.scratchpad, vec![am.clone(), c.clone()]);
    send(&mut a, PanelMsg::Add(f.clone()));
    assert_eq!(a.projects.meta.scratchpad, vec![am.clone(), c.clone(), f]);
    // Undone step by step, and redone.
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.scratchpad, vec![am.clone(), c.clone()]);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.scratchpad, vec![g.clone(), am.clone(), c.clone()]);
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(a.projects.meta.scratchpad, vec![c.clone(), am.clone(), g.clone()]);
    let _ = a.update(Message::Redo);
    assert_eq!(a.projects.meta.scratchpad, vec![g, c, am]);
}

#[test]
fn the_scratchpad_and_the_lanes_mode_are_saved_and_old_files_load() {
    let mut p = ProjectFile::new("x".into(), 1);
    let old = serde_json::to_string(&p).unwrap();
    assert!(!old.contains("scratchpad") && !old.contains("lane_scratch"), "nothing written while empty");
    let back: ProjectFile = serde_json::from_str(&old).unwrap();
    assert!(back.scratchpad.is_empty() && !back.lane_scratch, "an older file loads: empty, the key's chords");
    p.scratchpad = vec![triad(10, false), Abs { root: 4, kind: Kind::Seventh, stack: vec![0, 4, 7, 10], implied: None }];
    p.lane_scratch = true;
    let back: ProjectFile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back, p);
}

#[test]
fn a_scratchpad_chord_keeps_its_identity_across_keys() {
    let mut a = panel();
    let e7 = Abs { root: 4, kind: Kind::Seventh, stack: vec![0, 4, 7, 10], implied: None };
    a.projects.set_scratchpad(vec![triad(0, false), e7.clone(), triad(10, false)]);
    let words = |a: &Tangents| -> Vec<String> {
        let (root, mode) = a.panel_key();
        let s = chords::Scale::of(root, &mode).unwrap();
        a.projects.meta.scratchpad.iter().map(|c| c.numeral(&s).unwrap_or_else(|| c.symbol())).collect()
    };
    assert_eq!(words(&a), ["I", "III7", "Bb"], "c major: E7 on iii's root, Bb outside it");
    let _ = a.update(Message::SetRoot(9));
    let _ = a.update(Message::SetMode("minor".into()));
    assert_eq!(a.projects.meta.scratchpad[1], e7, "the chord itself unchanged");
    assert_eq!(words(&a), ["III", "V7", "Bb"], "a minor: E7 its dominant, Bb still outside");
    // Chosen there, it is that chord in any key.
    let _ = a.update(Message::Chords(ChordMsg::Abs(e7.clone())));
    assert_eq!(a.chosen_abs(), Some(e7));
}

#[test]
fn the_lane_shows_the_scratchpad_in_its_mode_and_the_digits_and_targets_follow() {
    use crate::model::matrix::{Target, What, zone_middle};
    let mut a = panel();
    assert!(!a.projects.meta.lane_scratch);
    assert_eq!(a.selector_options(&What::Chord), 8, "off and the key's seven");
    send(&mut a, PanelMsg::LaneMode);
    assert!(a.projects.meta.lane_scratch);
    // Empty: off alone; a digit chooses nothing.
    assert_eq!(a.selector_options(&What::Chord), 1);
    let _ = a.update(Message::Chords(ChordMsg::Key(Some(0))));
    assert_eq!(a.projects.meta.chords.pick, None);
    let _ = a.view();
    let bb = triad(10, false);
    a.projects.set_scratchpad(vec![bb.clone(), triad(9, true)]);
    a.drive_build();
    assert_eq!(a.selector_options(&What::Chord), 3, "off and the two");
    let t = Target { track: 0, what: What::Chord };
    assert_eq!(a.target_text(&t, 0.0), "off");
    assert_eq!(a.target_text(&t, zone_middle(1, 3)), "Bb");
    assert_eq!(a.target_text(&t, 1.0), "vi");
    // A controller in Bb's zone, and the digit 1: the scratchpad's first.
    a.chord_by_control(Some(0));
    assert_eq!(a.chosen_abs(), Some(bb.clone()));
    let _ = a.update(Message::Chords(ChordMsg::Key(None)));
    let _ = a.update(Message::Chords(ChordMsg::Key(Some(1))));
    assert_eq!(a.chosen_abs(), Some(triad(9, true)));
    let _ = a.update(Message::Chords(ChordMsg::Key(Some(2))));
    assert_eq!(a.chosen_abs(), Some(triad(9, true)), "no third: nothing");
    let _ = a.view();
    // Back: the key's chords, and the chord chosen still sounds.
    send(&mut a, PanelMsg::LaneMode);
    assert!(!a.projects.meta.lane_scratch);
    assert_eq!(a.selector_options(&What::Chord), 8);
    assert_eq!(a.chosen_abs(), Some(triad(9, true)));
}

#[test]
fn the_scratchpad_wraps_its_chords_rather_than_squeezing_them() {
    for w in [236.0, 300.0, 420.0, 600.0] {
        for n in 0..24 {
            let (per, bw) = pad_rows(w, n);
            assert!(per >= 1 && (PAD_MIN..=PAD_W).contains(&bw), "{w} {n}");
            let row = per.min(n.max(1)) as f32 * (bw + PAD_SLOT + 2.0) + PAD_SLOT + 2.0;
            assert!(row <= w, "{w} {n}: a row of {per} at {bw} fits");
        }
    }
    assert_eq!(pad_rows(236.0, 3).1, PAD_W.min(pad_rows(236.0, 3).1), "few: full width");
    assert!(pad_rows(236.0, 12).0 < 12, "many in a narrow column: wrapped");
}

/// The window sizes looked at: the room the editors have (rail and inspector out), bars.
fn sizes() -> Vec<(f32, i64)> {
    [1, 4, 16].into_iter().flat_map(|bars| [560.0, 700.0, 960.0, 1240.0, 1700.0].map(|avail| (avail, bars))).collect()
}

fn at_size(a: &mut Tangents, avail: f32, bars: i64) {
    let r = a.studio.action("bars", |s, k| s.set_bars(k, bars));
    a.report(r);
    a.view.avail_w = avail;
}

#[test]
fn the_panels_span_the_grid_exactly() {
    use crate::model::viewport::GUTTER;
    let mut a = panel();
    for (avail, bars) in sizes() {
        at_size(&mut a, avail, bars);
        let block = a.view.block(a.studio.total_ticks());
        // Both panels sit after the gutter (the editors' column starts at the block's left) and
        // are the grid's width: their edges the bar-1 line and the grid's right edge.
        let what = format!("{avail} {bars}");
        assert!((a.chord_room() - block.grid_w).abs() < 0.01, "{what}");
        let left = block.left + GUTTER;
        let right = left + a.chord_room();
        assert!((left - (block.left + GUTTER)).abs() < 0.01 && (right - (block.left + block.unit())).abs() < 0.01, "{what}");
        // The chord panel's sides fill it: the left side, the secondary side, the edge.
        let g = a.panel_geo();
        assert!((g.l.left + g.l.right + EDGE - block.grid_w).abs() < 0.01, "{what}: {:?}", g.l);
        // The key panel's info and its left side within it.
        a.view.key_panel = true;
        let g = a.key_geo(block.grid_w);
        assert!(g.info_w > 0.0 && g.info_w < block.grid_w && g.h > 0.0, "{what}");
        a.view.key_panel = false;
    }
}

#[test]
fn the_matrix_columns_sit_under_the_lanes_blocks_and_match_them() {
    let mut a = panel();
    for scratch in [false, true] {
        if scratch {
            // Twelve scratchpad chords in the lane: crowded, its pitch is the matrix's still.
            let pad: Vec<Abs> = (0..12u8).map(|r| triad(r, r % 2 == 1)).collect();
            a.projects.set_scratchpad(pad);
            a.projects.set_lane_scratch(true);
        }
        for (avail, bars) in sizes() {
            at_size(&mut a, avail, bars);
            let fit = a.lane_fit();
            let g = a.panel_geo_at(false);
            let what = format!("{scratch} {avail} {bars}: {fit:?} {:?}", g.l);
            if g.l.right < RIGHT_MIN + 0.5 {
                continue; // a grid too narrow for the matrix and the info side by side
            }
            // Column i at i × pitch from the grid's left edge, as lane block i.
            assert_eq!(g.l.pitch, fit.pitch(), "{what}");
            assert_eq!(g.l.gap, fit.gap, "{what}");
            assert_eq!(g.l.block, (fit.chord, crate::app::sections::BLOCK_H), "{what}: the lane's blocks' size");
            for i in 0..8 {
                assert_eq!(i as f32 * g.l.pitch, i as f32 * (fit.chord + fit.gap), "{what}");
            }
            // Compact keeps the columns, only their height changes.
            let c = a.panel_geo_at(true);
            assert_eq!((c.l.pitch, c.l.block.0), (g.l.pitch, g.l.block.0), "{what}");
            assert!(c.panel_h() < g.panel_h(), "{what}: compact is shorter");
        }
    }
}

#[test]
fn the_info_block_is_centred_in_its_room() {
    let mut a = panel();
    for (avail, bars) in sizes() {
        at_size(&mut a, avail, bars);
        for compact in [false, true] {
            let g = a.panel_geo_at(compact);
            let (x, y) = info_place(g.room, g.comp);
            let what = format!("{avail} {bars} {compact}: {g:?}");
            assert!(g.comp.width <= g.room.width + 0.01 && g.comp.height <= g.room.height + 0.01, "{what}: it fits");
            assert!((x + g.comp.width / 2.0 - g.room.width / 2.0).abs() <= 1.0, "{what}: across");
            assert!((y + g.comp.height / 2.0 - g.room.height / 2.0).abs() <= 1.0, "{what}: down");
            // (Beside the matrix the padding above is less than its.)
            let tabs = if g.trans.strip { TABS_H } else { TABS_H + RIGHT_TOP - PAD };
            let taken = g.trans.h + g.scratch_h + tabs;
            assert!((taken + g.room.height - g.content_h).abs() < 0.01, "{what}: the room is what the scratchpad, the tabs and the transition block leave");
        }
    }
}

#[test]
fn a_short_window_makes_the_panel_compact_and_leaves_some_canvas() {
    let mut a = panel();
    let room = 960.0 - crate::ui::theme::RAIL_W - a.view.pane_w;
    at_size(&mut a, room, 1);
    a.editors_h.set(0.0);
    assert!(!a.panel_geo().l.compact, "before the first layout: full size");
    a.editors_h.set(900.0);
    assert!(!a.panel_geo().l.compact, "a tall window: the lane's block height");
    a.editors_h.set(470.0);
    let g = a.panel_geo();
    assert!(g.l.compact, "960 × 640: compact");
    assert!(g.panel_h() < a.panel_geo_at(false).panel_h());
    // All of it shows there (418: what the window leaves it), five chords in the scratchpad
    // and a chord of four notes chosen (an inversion more).
    let pad: Vec<Abs> = (0..5u8).map(|r| triad(r, false)).collect();
    a.projects.set_scratchpad(pad);
    let _ = a.update(Message::Chords(ChordMsg::Pick(Some((4, Kind::Seventh)))));
    a.projects.meta.chords.voicing = Voicing::Full;
    let g = a.panel_geo_at(true);
    assert!(g.trans.strip && g.panel_h() <= 418.0, "{} {g:?}", g.panel_h());
}

#[test]
fn the_options_flow_into_lines_within_the_width() {
    for width in [200.0, 260.0, 400.0, 900.0] {
        let widths = [126.0, 94.0, 94.0, 178.0, 88.0, 162.0, 223.0, 58.0, 70.0];
        let lines = flow(&widths, width);
        let mut seen: Vec<usize> = lines.iter().flatten().copied().collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..widths.len()).collect::<Vec<_>>(), "{width}: each once");
        for l in &lines {
            let used = l.iter().map(|i| widths[*i]).sum::<f32>() + GROUP_GAP * (l.len() as f32 - 1.0);
            assert!(used <= width || l.len() == 1, "{width}: {l:?}");
            assert!(l.windows(2).all(|p| p[0] < p[1]), "{width}: in order within a line");
        }
    }
}

#[test]
fn the_transition_block_stands_at_the_right_sides_foot_or_across_a_narrow_panel() {
    // Wide: three rows of two, in order; narrower: a line per group, the two switches
    // sharing one; the side too narrow for the lead-in: across the panel, timing and lead-in a line each.
    let rows = vec![vec![0, 1], vec![2, 3], vec![4, 5]];
    let wide = Trans::of(420.0, 900.0, false);
    assert!(!wide.strip && wide.lines == rows, "{wide:?}");
    let narrow = Trans::of(250.0, 512.0, false);
    assert_eq!((narrow.strip, narrow.lines.clone()), (false, vec![vec![0], vec![1, 3], vec![2], vec![4], vec![5]]));
    let strip = Trans::of(127.0, 365.0, true);
    assert!(strip.strip && strip.lines == [vec![0, 1], vec![2, 3], vec![4], vec![5]], "{strip:?}");
    let across = Trans::of(226.0, 512.0, false);
    assert!(across.strip && across.lines == [vec![0, 1], vec![2, 3], vec![4, 5]], "{across:?}");
    for t in [wide, narrow, strip, across] {
        assert!(t.slider >= DEPTH_LEAST, "{t:?}");
    }
}

#[test]
fn the_left_side_sets_the_panels_height_at_full_size() {
    let mut a = panel();
    let room = 1440.0 - crate::ui::theme::RAIL_W - a.view.pane_w;
    // (A one-bar grid's side is too narrow for the transition block: it runs across, below.)
    at_size(&mut a, room, 1);
    assert!(a.panel_geo_at(false).trans.strip);
    for bars in [2, 4] {
        at_size(&mut a, room, bars);
        let g = a.panel_geo_at(false);
        assert!(!g.trans.strip);
        assert_eq!(g.content_h, a.left_h(&g.l, &g.trans), "{bars} bars: {g:?}");
        // The right side fits in it: the info as tall as is left, or less.
        assert!(g.scratch_h + g.comp.height + g.trans.h <= g.content_h + 0.01, "{bars} bars: {g:?}");
    }
}

#[test]
fn an_off_scale_cell_chooses_drags_and_draws_like_any_other() {
    let mut a = panel();
    let rows = a.off_rows();
    assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), Off::ALL);
    assert!(rows.iter().all(|r| r.1.len() == 7), "one a degree");
    // Borrowed vi: Ab, clicked: chosen as an absolute chord with its scale, heard, the notes
    // moved to it.
    let ab = rows[0].1[5].clone();
    click(&mut a, Source::Chord(ab.clone()));
    assert_eq!(a.projects.meta.chords.pick, Some(Pick::of_abs(ab.clone())));
    assert_eq!(held(&a), vec![56, 60, 63], "Ab C Eb");
    let t = a.studio.synth;
    assert_eq!(a.chord_maps_of(t, None).weak[64], 63);
    let c_minor = chords::Scale::of(0, "minor").unwrap().mask();
    assert_eq!(a.lead_scale(t), c_minor, "a lead-in walks along the scale it brings");
    let _ = a.update(Message::Chords(ChordMsg::Rule(Rule::Shift)));
    assert_eq!([60, 64, 67].map(|p: usize| a.chord_maps_of(t, None).weak[p]), [68, 72, 75]);
    // Dragged into the scratchpad it keeps its scale; the project's file keeps it all.
    send(&mut a, PanelMsg::Press(Source::Chord(ab.clone())));
    send(&mut a, PanelMsg::Move(Point::new(10.0, 10.0)));
    send(&mut a, PanelMsg::Move(Point::new(40.0, 40.0)));
    send(&mut a, PanelMsg::Over(Some(0)));
    send(&mut a, PanelMsg::Release);
    assert_eq!(a.projects.meta.scratchpad, vec![ab.clone()]);
    let back: ProjectFile = serde_json::from_str(&serde_json::to_string(&a.projects.meta).unwrap()).unwrap();
    assert_eq!((back.scratchpad, back.chords.pick), (vec![ab.clone()], Some(Pick::of_abs(ab))));
    // A scale with no parallel leaves the borrowed row out.
    let _ = a.update(Message::SetMode("whole tone".into()));
    assert_eq!(a.off_rows().iter().map(|r| r.0).collect::<Vec<_>>(), [Off::Leading, Off::Opposite]);
}

#[test]
fn a_bright_cells_words_end_before_its_notes() {
    use crate::model::super_chords::QUALITIES;
    for q in QUALITIES {
        let name = q.label;
        for (w, size) in [(80.0, 1.0), (40.0, 1.0), (24.0, 1.0), (12.0, 1.0), (40.0, 1.6), (4.0, 1.6)] {
            let (s, px) = bright_fit(Some(name), &[4, 7, 11], w, size, theme::body());
            assert!(s.is_empty() || theme::text_w(&s, px) <= w + 0.01, "{name} in {w}: {s} at {px}");
        }
    }
    assert_eq!(bright_fit(Some("maj13"), &[], 80.0, 1.0, theme::body()).0, "maj13");
    assert_eq!(bright_fit(Some("maj13"), &[], 26.0, 1.0, theme::body()).0, "M13");
    let cut = theme::text_w("M…", SHORT_LEAST) + 0.1;
    assert!(theme::text_w("M13", SHORT_LEAST) <= cut || bright_fit(Some("maj13"), &[], cut, 1.0, theme::body()).0.ends_with('…'));
}
