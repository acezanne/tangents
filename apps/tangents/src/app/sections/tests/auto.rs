//! The chord field's settings moved by rows, and rows tied to parts (see `app::chord_auto`).

use super::*;
use crate::model::chord_params::ChordParam;
use crate::model::matrix::{Cycle, Source as RowSource, Target, What};
use crate::model::movement;
use crate::model::structures::{Item, PartRef, Structure};
use soundcraft_mix::ModParam;

/// A curve row on `t` through `pts` (x 0…1 over a cycle of `beats`), tied to `parts`.
fn curve(a: &mut Tangents, t: Target, pts: &[(f64, f32)], beats: f64, parts: &[u64]) -> u64 {
    let mut id = 0;
    a.edit_matrix("test", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![movement::stroke(pts).unwrap()];
        id = m.add_row(RowSource::Curve { id: c }, vec![t]).unwrap();
        let r = m.row_mut(id).unwrap();
        r.cycle = Some(Cycle { beats, at: 0.0 });
        r.parts = parts.to_vec();
    });
    id
}

fn on(p: ChordParam) -> Target {
    crate::app::chord_auto::target(p)
}

fn volume(r: &Rig) -> Target {
    Target { track: r.lead.0, what: What::Volume }
}

/// A for two bars (I, V), B for one (IV).
fn parts(r: &mut Rig) {
    let step = |at: f64, d: usize| Step { at, sound: sound(Some(d), 0) };
    let all = vec![
        Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![step(0.0, 0), step(4.0, 4)] },
        Section { id: 2, name: "B".into(), beats: 4.0, steps: vec![step(0.0, 3)] },
    ];
    r.a.projects.set_sections(all);
}

fn tick(r: &mut Rig, b: f64) {
    r.at(b);
    r.a.chord_steps_tick();
    r.a.mod_part_tick();
}

fn run(r: &mut Rig, to: f64) {
    while r.beat + 0.05 < to {
        let b = r.beat + 0.05;
        tick(r, b);
    }
    tick(r, to);
}

/// Where the table has target `p` at song beat `b` (none: no row moves it).
fn moved(r: &Rig, p: &ModParam, b: f64) -> Option<f32> {
    let table = r.a.matrix.table.clone().unwrap();
    let clock = F0 + (b * r.spb()).round() as i64;
    let len = r.a.loop_beats();
    let pos = ((b.rem_euclid(len)) * r.spb()).round() as i64;
    let mut v = Vec::new();
    table.evaluate(table.time_at(r.a.studio.engine.session(), pos, Some(clock), Some(clock)), &mut v);
    let i = table.targets().iter().position(|t| &t.param == p)?;
    v.get(i).copied().filter(|v| !v.is_nan())
}

#[test]
fn the_rule_steps_under_a_part_live_as_in_its_mixdown() {
    let mut r = rig(4);
    parts(&mut r);
    // Shift for the first two beats of every bar, then snap.
    curve(&mut r.a, on(ChordParam::Rule), &[(0.0, 0.5), (0.4999, 0.5), (0.5, 0.0), (1.0, 0.0)], 4.0, &[]);
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    let part = r.section(0).clone();
    let loops = r.a.mixdown_part().map(|p| p.1).unwrap();
    let (init, _, changes) = r.a.part_plan(&part, loops);
    let lead = r.lead;
    let mine: Vec<_> = changes.iter().filter(|c| c.track == lead).collect();
    // Under I: snap from beat 2; under V: shift on the bar, snap two beats on.
    let beats: Vec<f64> = mine.iter().map(|c| (c.at as f64 / r.spb() * 48.0).round() / 48.0).take(3).collect();
    assert_eq!(beats, [2.0, 4.0, 6.0]);
    assert!(mine.iter().all(|c| c.lead.is_none()));
    let mut now = init.iter().find(|m| m.0 == lead).map(|m| m.1).unwrap();
    let mut k = 0;
    while r.beat < 16.0 {
        let next = r.beat + 0.05;
        let to = F0 + (next * r.spb()).round() as i64;
        while let Some(c) = mine.get(k).filter(|c| F0 + c.at < to) {
            for p in [48u8, 60, 62, 64, 65, 67, 71] {
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at - 1)), now.strong[usize::from(p)], "before {}", c.at);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at)), c.maps.strong[usize::from(p)], "on {}", c.at);
            }
            now = c.maps;
            k += 1;
        }
        tick(&mut r, next);
    }
    assert!(k >= 6, "{k}");
}

#[test]
fn settings_step_under_a_chord_by_hand_and_the_set_ones_come_back() {
    let mut r = lead_rig(chords::LeadIn::Off, Timing::Now);
    r.pick(Some(4));
    assert_eq!(r.c4_at(0.5), 67, "V, shift");
    let row = curve(&mut r.a, on(ChordParam::Rule), &[(0.0, 0.5), (0.4999, 0.5), (0.5, 0.0), (1.0, 0.0)], 4.0, &[]);
    run(&mut r, 1.95);
    assert_eq!((r.c4_at(1.96), r.c4_at(2.0)), (67, 59), "told ahead: snap on beat 2, and not before");
    run(&mut r, 2.5);
    assert_eq!(r.a.chord_set().rule, chords::Rule::Snap);
    assert_eq!(r.a.projects.meta.chords.rule, chords::Rule::Shift, "its own setting stays");
    assert_eq!(r.a.read_shown(&on(ChordParam::Rule)).map(|s| s.0), Some(0.0), "the control shows it");
    r.a.edit_matrix("off", |m| m.row_mut(row).unwrap().enabled = false);
    run(&mut r, 2.6);
    assert_eq!((r.a.chord_set().rule, r.c4_at(3.0)), (chords::Rule::Shift, 67));
}

#[test]
fn the_timing_is_read_when_a_chord_is_chosen() {
    let mut r = lead_rig(chords::LeadIn::Off, Timing::Now);
    // Now for a bar, next bar for a bar.
    curve(&mut r.a, on(ChordParam::Timing), &[(0.0, 0.0), (0.4999, 0.0), (0.5, 1.0), (1.0, 1.0)], 8.0, &[]);
    run(&mut r, 1.2);
    r.pick(Some(4));
    assert_eq!(r.c4_at(1.3), 67, "at once");
    run(&mut r, 5.2);
    r.pick(Some(0));
    assert_eq!((r.c4_at(7.9), r.c4_at(8.0)), (67, 60), "at the bar");
}

#[test]
fn a_row_tied_to_a_part_counts_only_while_it_plays() {
    let mut r = rig(4);
    parts(&mut r);
    let on_volume = volume(&r);
    let all = curve(&mut r.a, on_volume, &[(0.0, 0.25), (1.0, 0.25)], 4.0, &[]);
    let on_volume = volume(&r);
    curve(&mut r.a, on_volume, &[(0.0, 0.5), (1.0, 0.5)], 4.0, &[1]);
    let set = r.a.studio.engine.session().track(r.lead).unwrap().mixer.clone();
    let level = |r: &Rig, b: f64| moved(r, &ModParam::Volume, b);
    run(&mut r, 1.0);
    let global = level(&r, 1.0).unwrap();
    // A chosen on beat 1 comes in on the bar: until then the global curve.
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    r.a.mod_part_tick();
    let tied = level(&r, 4.0).unwrap();
    assert!(level(&r, 3.99) == Some(global) && tied > global, "handed over on the bar, with its chords");
    assert_eq!((r.e4_at(3.99), r.e4_at(4.0)), (64, 64));
    run(&mut r, 5.0);
    assert_eq!(level(&r, 5.0), Some(tied));
    // B: the global one again; without it, the fader's own value.
    let _ = r.a.update(Message::Section(SectionMsg::Play(2)));
    r.a.mod_part_tick();
    assert_eq!((level(&r, 7.99), level(&r, 8.0)), (Some(tied), Some(global)));
    run(&mut r, 9.0);
    r.a.edit_matrix("off", |m| m.rows.retain(|x| x.id != all));
    assert_eq!(level(&r, 9.0), None, "no row: as set");
    assert_eq!(r.a.studio.engine.session().track(r.lead).unwrap().mixer, set);
    let _ = r.a.update(Message::Section(SectionMsg::Cancel));
    r.a.mod_part_tick();
    assert_eq!(level(&r, 9.5), None);
}

#[test]
fn a_chord_setting_tied_to_a_part_steps_only_there() {
    let mut r = rig(4);
    parts(&mut r);
    curve(&mut r.a, on(ChordParam::Rule), &[(0.0, 0.5), (1.0, 0.5)], 4.0, &[2]);
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    run(&mut r, 9.0);
    assert_eq!(r.a.chord_set().rule, chords::Rule::Snap);
    let _ = r.a.update(Message::Section(SectionMsg::Play(2)));
    run(&mut r, 13.0);
    assert_eq!(r.a.chord_set().rule, chords::Rule::Shift, "in B");
    let b = r.section(1).clone();
    let (init, _, _) = r.a.part_plan(&b, 1);
    let live = r.a.chords.maps.map(r.lead, 64, true, Some(F0 + (13.0 * r.spb()) as i64));
    assert_eq!(init.iter().find(|m| m.0 == r.lead).unwrap().1.strong[64], live, "its mixdown too");
}

/// The mixdown of what plays now.
fn mixdown(a: &mut Tangents) -> Vec<Vec<f32>> {
    use crate::app::export::ExportMsg;
    let dir = crate::tempdir::TempDir::new("tangents-parts-auto");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.wav");
    let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
    while a.export.job.is_some() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let _ = a.export_tick();
    }
    crate::recording::read_wav(&path).unwrap().0
}

#[test]
fn a_mixdown_of_a_part_plays_its_rows_and_no_other_parts() {
    let mut r = rig(4);
    parts(&mut r);
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
    let _ = r.a.update(Message::Section(SectionMsg::Play(1)));
    let plain = mixdown(&mut r.a);
    let ramp = [(0.0, 0.2), (1.0, 0.6)];
    let on_volume = volume(&r);
    let row = curve(&mut r.a, on_volume, &ramp, 4.0, &[]);
    let global = mixdown(&mut r.a);
    r.a.tie_row(row, Some(1));
    assert!(mixdown(&mut r.a) == global && global != plain, "tied to the part that plays: as if global");
    r.a.tie_row(row, Some(2));
    r.a.tie_row(row, Some(1));
    assert_eq!(r.a.projects.meta.matrix.rows[0].parts, [2]);
    assert!(mixdown(&mut r.a) == plain, "tied to another: as if it were not there");
}

#[test]
fn deleting_a_part_takes_the_rows_tied_to_it_alone_in_one_step() {
    let mut r = rig(4);
    parts(&mut r);
    let mark = r.a.studio.gesture("parts");
    let m = r.a.new_mark();
    let _ = r.a.mark_settings(&mark, m);
    r.a.studio.end_gesture();
    let on_volume = volume(&r);
    curve(&mut r.a, on_volume, &[(0.0, 0.5), (1.0, 0.5)], 4.0, &[1]);
    curve(&mut r.a, on(ChordParam::Depth), &[(0.0, 0.5), (1.0, 0.5)], 4.0, &[1, 2]);
    let undo = r.undo_len();
    let _ = r.a.update(Message::Section(SectionMsg::Delete(1)));
    let ties = |r: &Rig| r.a.projects.meta.matrix.rows.iter().map(|x| x.parts.clone()).collect::<Vec<_>>();
    assert_eq!((ties(&r), r.undo_len()), (vec![vec![2]], undo + 1));
    let _ = r.a.update(Message::Undo);
    assert_eq!((ties(&r), r.a.projects.meta.sections.len()), (vec![vec![1], vec![1, 2]], 2));
}

#[test]
fn alt_digits_play_the_parts_and_alt_backquote_none() {
    let mut r = rig(4);
    parts(&mut r);
    run(&mut r, 1.0);
    let key = |r: &mut Rig, i| {
        let _ = r.a.update(Message::Section(SectionMsg::Key(i)));
        r.a.part_playing()
    };
    assert_eq!(key(&mut r, Some(5)), None, "no such part");
    assert_eq!(key(&mut r, Some(1)), Some(2));
    run(&mut r, 3.95);
    assert_eq!((r.e4_at(3.99), r.e4_at(4.0)), (64, 65), "in at the next bar, as a click");
    assert_eq!(key(&mut r, Some(7)), Some(2), "it plays on");
    assert_eq!(key(&mut r, None), None);
    assert!(!crate::app::keys::passes_text_fields(&Message::Section(SectionMsg::Key(Some(0)))), "typing keeps its keys");
}

/// Parts A (I V, two bars) and B (V, a bar), and a structure of `items`.
fn structured(r: &mut Rig, items: &[(PartRef, u32)]) {
    let step = |at: f64, d: usize| Step { at, sound: sound(Some(d), 0) };
    let mut row = crate::model::progressions::Progression { id: 1, name: "row 1".into(), blocks: Vec::new() };
    row.insert(0, abs_sound(5, false).pick.unwrap().abs.unwrap(), 4.0);
    r.a.projects.set_progressions(vec![row]);
    r.a.projects.set_sections(vec![
        Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![step(0.0, 0), step(4.0, 4)] },
        Section { id: 2, name: "B".into(), beats: 4.0, steps: vec![step(0.0, 4)] },
    ]);
    let items = items.iter().map(|&(part, times)| Item { part, times }).collect();
    r.a.projects.set_structures(vec![Structure { id: 1, name: "structure 1".into(), items }]);
    let mut field = r.a.projects.meta.chords.clone();
    field.timing = Timing::Now;
    r.a.projects.set_chords(field);
}

fn play_structure(r: &mut Rig) {
    let _ = r.a.update(Message::Section(SectionMsg::PlayStructure(1)));
}

/// Longer than A, so a second time round is told from the first.
const LONG: [(f64, f32); 2] = [(0.0, 0.1), (1.0, 0.7)];

#[test]
fn a_parts_automation_acts_through_its_turns_in_a_structure_as_when_it_plays_alone() {
    let mut r = rig(4);
    let (a, b) = (PartRef::Part(1), PartRef::Part(2));
    structured(&mut r, &[(a, 2), (PartRef::Row(1), 1), (b, 1), (a, 1)]);
    let mut alone = rig(4);
    structured(&mut alone, &[]);
    for r in [&mut r, &mut alone] {
        let on_volume = volume(r);
        curve(&mut r.a, on_volume, &LONG, 16.0, &[1]);
    }
    play_structure(&mut r);
    let _ = alone.a.update(Message::Section(SectionMsg::Play(1)));
    let level = |r: &Rig, b: f64| moved(r, &ModParam::Volume, b);
    let near = |a: Option<f32>, b: Option<f32>| (a.unwrap() - b.unwrap()).abs() < 0.05;
    // A twice: one run of its curve, as alone.
    for at in [0.5, 7.5, 8.5, 15.5] {
        run(&mut r, at);
        run(&mut alone, at);
        assert!(near(level(&r, at), level(&alone, at)), "at {at}");
    }
    assert!(level(&r, 15.9).is_some() && level(&r, 16.0).is_none(), "told ahead: over on the sample the row begins");
    run(&mut r, 18.0);
    assert_eq!((level(&r, 18.0), r.a.set_now().part), (None, None), "a row has none");
    run(&mut r, 21.0);
    assert_eq!((level(&r, 21.0), r.a.set_now().part.map(|p| p.0)), (None, Some(2)), "nor has B");
    let selector = Target { track: 0, what: What::Part };
    let shown = crate::model::matrix::zone_middle(2, r.a.selector_options(&What::Part));
    assert_eq!(r.a.target_travel(&selector), Some(shown), "the part selector shows B");
    assert!(level(&r, 23.9).is_none() && level(&r, 24.0).is_some(), "A's turn again");
    let mut again = rig(4);
    structured(&mut again, &[]);
    let on_volume = volume(&again);
    curve(&mut again.a, on_volume, &LONG, 16.0, &[1]);
    let _ = again.a.update(Message::Section(SectionMsg::Play(1)));
    run(&mut again, 3.0);
    run(&mut r, 27.0);
    assert!(near(level(&r, 27.0), level(&again, 3.0)), "from the curve's start");
    // Round again, and stopped.
    run(&mut r, 33.0);
    assert_eq!(r.a.set_now().part.map(|p| (p.0, (p.1 * 100.0).round())), Some((1, 100.0)));
    let _ = r.a.update(Message::Section(SectionMsg::Cancel));
    r.a.mod_part_tick();
    assert_eq!(level(&r, 33.5), None);
}

#[test]
fn a_chord_setting_tied_to_a_part_steps_with_its_turn_live_as_in_the_mixdown() {
    let mut r = rig(4);
    // (A ends on the chord B begins with: only the setting changes there.)
    structured(&mut r, &[(PartRef::Part(1), 1), (PartRef::Part(2), 1)]);
    curve(&mut r.a, on(ChordParam::Rule), &[(0.0, 0.5), (1.0, 0.5)], 4.0, &[2]);
    play_structure(&mut r);
    let s = r.a.line_section(Line::Structure(1)).unwrap();
    let (init, _, changes) = r.a.line_plan(Line::Structure(1), &s, 3);
    let lead = r.lead;
    let mine: Vec<_> = changes.iter().filter(|c| c.track == lead).collect();
    let beats: Vec<f64> = mine.iter().map(|c| (c.at as f64 / r.spb()).round()).take(4).collect();
    assert_eq!(beats, [4.0, 8.0, 12.0, 16.0]);
    let mut now = init.iter().find(|m| m.0 == lead).map(|m| m.1).unwrap();
    let mut k = 0;
    while r.beat < 40.0 {
        let next = r.beat + 0.05;
        let to = F0 + (next * r.spb()).round() as i64;
        while let Some(c) = mine.get(k).filter(|c| F0 + c.at < to) {
            for p in [48u8, 60, 62, 64, 65, 67, 71] {
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at - 1)), now.strong[usize::from(p)], "before {}", c.at);
                assert_eq!(r.a.chords.maps.map(lead, p, true, Some(F0 + c.at)), c.maps.strong[usize::from(p)], "on {}", c.at);
            }
            now = c.maps;
            k += 1;
        }
        tick(&mut r, next);
    }
    assert!(k >= 9, "{k}");
}

#[test]
fn a_structures_mixdown_plays_its_parts_rows_in_their_turns_only() {
    use crate::app::export::{ExportMsg, What as Render};
    let mut r = rig(1);
    structured(&mut r, &[(PartRef::Part(1), 1), (PartRef::Part(2), 1)]);
    let of = |r: &mut Rig, what: Render, line: Line| {
        let _ = r.a.update(Message::Export(ExportMsg::What(what)));
        let _ = r.a.update(Message::Export(ExportMsg::Which(line)));
        mixdown(&mut r.a).swap_remove(0)
    };
    let all = |r: &mut Rig| of(r, Render::Structure, Line::Structure(1));
    let plain = all(&mut r);
    let on_volume = volume(&r);
    let row = curve(&mut r.a, on_volume, &LONG, 16.0, &[1]);
    let tied = all(&mut r);
    let part = of(&mut r, Render::Part, Line::Part(1));
    let at = |b: f64| (b * r.spb()) as usize;
    let far = |a: &[f32], b: &[f32], from: f64, to: f64| a[at(from)..at(to)].iter().zip(&b[at(from)..at(to)]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(far(&tied, &part, 0.0, 7.9) < 1e-6, "A's stretch is A's own mixdown: {}", far(&tied, &part, 0.0, 7.9));
    assert!(far(&tied, &plain, 0.0, 7.9) > 1e-2, "its curve is heard");
    assert!(far(&tied, &plain, 8.1, 11.9) < 1e-4, "and not under B: {}", far(&tied, &plain, 8.1, 11.9));
    // Playing with the song, the arrangement's mixdown holds the same.
    let r = &mut r;
    play_structure(r);
    let _ = r.a.update(Message::Export(ExportMsg::What(Render::Arrangement)));
    let playing = mixdown(&mut r.a).swap_remove(0);
    let spb = r.spb();
    let n = (11.9 * spb) as usize;
    assert!(playing[..n].iter().zip(&tied[..n]).all(|(a, b)| (a - b).abs() < 1e-6));
    // Tied to B: the other way round.
    r.a.tie_row(row, Some(2));
    r.a.tie_row(row, Some(1));
    let b = all(r);
    let differ = |from: f64, to: f64| b[(from * spb) as usize..(to * spb) as usize].iter().zip(&plain[(from * spb) as usize..]).any(|(a, b)| (a - b).abs() > 1e-3);
    assert!(!differ(0.0, 7.9) && differ(8.1, 11.9));
}

#[test]
fn a_structure_stays_chosen_over_a_stop_as_a_part_does() {
    let mut r = rig(4);
    structured(&mut r, &[(PartRef::Part(1), 1), (PartRef::Part(2), 1)]);
    play_structure(&mut r);
    run(&mut r, 9.0);
    r.a.sections.fake = None;
    let _ = r.a.super_follow(Instant::now());
    r.a.sections_tick();
    r.a.mod_part_tick();
    assert_eq!(r.a.row_driving(), Some(Line::Structure(1)));
    // Again from its start.
    tick(&mut r, 16.0);
    tick(&mut r, 17.0);
    assert_eq!(r.a.set_now().part.map(|p| (p.0, (p.1 * 100.0).round())), Some((1, 100.0)));
    let _ = r.a.update(Message::Section(SectionMsg::Key(None)));
    assert_eq!(r.a.row_driving(), None);
}
