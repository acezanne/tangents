use super::*;
use crate::app::chord_panel::Source;
use crate::app::export::{ExportMsg, What};
use crate::app::roll::tests_support::app;
use crate::model::chords::{LeadIn, Rule, Timing};

fn say(a: &mut Tangents, m: SuperMsg) {
    let _ = a.update(Message::Super(SuperMsg::InPanel(Box::new(m))));
}

fn click(a: &mut Tangents, s: From) {
    say(a, SuperMsg::Press(s.clone()));
    say(a, SuperMsg::Click(s));
}

/// In C major: song parts 1 (I V vi IV, a bar each) and 2 (ii, a gap, V), rows and structures.
fn shown() -> Tangents {
    let mut a = app();
    assert!(a.look_chord_panel(":parts"));
    a
}

fn names(a: &Tangents, id: u64) -> Vec<(String, f64)> {
    let row = a.part_as_row(id).unwrap();
    row.blocks.iter().map(|b| (if b.chord.is_rest() { "off".into() } else { b.chord.name_in(0, "major") }, b.beats)).collect()
}

fn first(a: &Tangents, id: u64) -> Vec<String> {
    names(a, id).into_iter().map(|n| n.0).collect()
}

#[test]
fn a_part_shows_its_chords_and_gaps_and_is_edited_as_a_row_one_undo_step_each() {
    let mut a = shown();
    let was = names(&a, 2);
    assert_eq!(was.iter().map(|b| b.1).collect::<Vec<_>>(), [4.0, 2.0, 2.0]);
    assert_eq!(was[1].0, "off");
    let one = first(&a, 1);
    // Moved within, dropped in from the matrix.
    a.part_drop(&From::Step(1, 0), Over::Part(1, 3));
    assert_eq!(first(&a, 1), [&one[1], &one[2], &one[0], &one[3]].map(String::as_str));
    let c = a.cell_abs(0, crate::model::chords::Kind::Triad).unwrap();
    a.super_drop_new(c, Over::Part(1, 0));
    assert_eq!((first(&a, 1).len(), a.projects.meta.sections[0].beats), (5, 20.0));
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert_eq!(first(&a, 1), one);
    // From a part to a row: moved over, both in one step.
    let rows = a.projects.meta.progressions[0].blocks.len();
    a.part_drop(&From::Step(1, 1), Over::Row(1, 0));
    assert_eq!((a.projects.meta.progressions[0].blocks.len(), first(&a, 1).len()), (rows + 1, 3));
    let _ = a.update(Message::Undo);
    assert_eq!((a.projects.meta.progressions[0].blocks.len(), first(&a, 1)), (rows, one));
    // A gap is no row's; a part's last chord stays.
    a.part_drop(&From::Step(2, 1), Over::Row(1, 0));
    assert_eq!((a.projects.meta.progressions[0].blocks.len(), names(&a, 2)), (rows, was));
    a.part_edit("test", 2, |b| b.truncate(1));
    a.part_drop(&From::Step(2, 0), Over::Part(1, 0));
    assert_eq!((first(&a, 1).len(), first(&a, 2).len()), (5, 1));
}

#[test]
fn a_part_played_goes_on_with_its_edit() {
    let mut a = shown();
    a.sections.fake = Some(0);
    let _ = a.update(Message::Section(SectionMsg::Play(1)));
    a.part_edit("test", 1, |b| b.truncate(2));
    a.sections_tick();
    let p = a.sections.play.as_ref().unwrap();
    let heard = p.next.as_ref().map_or(&p.now, |n| &n.1);
    assert_eq!((heard.id, heard.run.beats, heard.run.steps.len()), (Some(1), 8.0, 2));
}

#[test]
fn a_chord_picked_in_a_part_has_a_transition_of_its_own() {
    let mut a = shown();
    let base = a.projects.meta.chords.clone();
    click(&mut a, From::Step(1, 1));
    assert!(a.is_picked(PartRef::Part(1), 1));
    assert_eq!(a.projects.meta.chords.pick, base.pick, "it is not chosen");
    let _ = a.update(Message::Chords(ChordMsg::Rule(Rule::Shift)));
    let _ = a.update(Message::Chords(ChordMsg::Lead(LeadIn::Quarter)));
    assert_eq!(a.projects.meta.chords, base, "the project's stay");
    let at = |a: &Tangents, i: usize| {
        let s = a.projects.meta.sections[0].blocks()[i].0.clone();
        let f = a.field_of(Some(&s));
        (f.rule, f.lead)
    };
    assert_eq!(at(&a, 1), (Rule::Shift, LeadIn::Quarter));
    assert_eq!(at(&a, 0), (base.rule, base.lead));
    assert_eq!((a.shown_field().rule, a.shown_field().lead), at(&a, 1));
    // Everywhere: the project's hold and are what is set; the chord's own are kept.
    let _ = a.update(Message::Chords(ChordMsg::Everywhere));
    let _ = a.update(Message::Chords(ChordMsg::Timing(Timing::Now)));
    assert_eq!((at(&a, 1), a.projects.meta.chords.timing), ((base.rule, base.lead), Timing::Now));
    let _ = a.update(Message::Chords(ChordMsg::Everywhere));
    assert_eq!(at(&a, 1), (Rule::Shift, LeadIn::Quarter));
    // Saved and read back.
    let text = serde_json::to_string(&a.projects.meta).unwrap();
    let back: crate::model::project::ProjectFile = serde_json::from_str(&text).unwrap();
    assert_eq!(back.sections, a.projects.meta.sections);
    // Set as the project is, it follows the project; let go, the block is the project's.
    let _ = a.update(Message::Chords(ChordMsg::Lead(base.lead)));
    let _ = a.update(Message::Chords(ChordMsg::Rule(base.rule)));
    let _ = a.update(Message::Chords(ChordMsg::Timing(Timing::Now)));
    assert!(a.projects.meta.sections[0].steps.iter().all(|s| s.sound.own.is_none()));
    click(&mut a, From::Step(1, 1));
    assert!(a.picked_open().is_none());
    // Another chord in its place is not picked.
    click(&mut a, From::Step(1, 1));
    a.part_drop(&From::Step(1, 1), Over::Part(1, 4));
    assert!(a.picked_open().is_none());
}

#[test]
fn the_mixdown_of_a_part_plays_each_chords_own_transition() {
    let mut a = shown();
    let part = |a: &Tangents| a.projects.meta.sections[0].clone();
    let leads = |a: &mut Tangents| {
        let s = part(a);
        let changes = a.part_plan(&s, 4).2;
        let lead = a.studio.synth;
        let spb = a.samples_per_beat();
        changes.iter().filter(|c| c.track == lead).take(3).map(|c| c.lead.map(|l| ((c.at - l.from) as f64 / spb).round())).collect::<Vec<_>>()
    };
    assert_eq!(leads(&mut a), [None, None, None]);
    click(&mut a, From::Step(1, 2));
    let _ = a.update(Message::Chords(ChordMsg::Lead(LeadIn::Quarter)));
    assert_eq!(leads(&mut a), [None, Some(1.0), None], "only into the third chord");
    let _ = a.update(Message::Chords(ChordMsg::Everywhere));
    assert_eq!(leads(&mut a), [None, None, None]);
}

#[test]
fn a_parts_automation_is_counted_muted_and_tied_elsewhere_and_undone() {
    let mut a = shown();
    let ids: Vec<u64> = a.tied_to(1).map(|r| r.id).collect();
    assert_eq!((ids.len(), a.tied_to(2).count()), (2, 1));
    let w = 400.0;
    let shut = a.parts_h(w);
    let _ = a.update(msg(PanelMsg::Automation(1)));
    assert!(a.auto_listed(1) && a.parts_h(w) > shut);
    let _ = a.update(Message::Matrix(MatrixMsg::Enable(ids[0])));
    assert!(a.tied_to(1).any(|r| r.id == ids[0] && !r.enabled), "muted, still listed");
    let _ = a.update(Message::Undo);
    assert!(a.tied_to(1).all(|r| r.enabled));
    let _ = a.update(Message::Matrix(MatrixMsg::Parts(ids[0], Some(2))));
    let _ = a.update(Message::Matrix(MatrixMsg::Parts(ids[0], Some(1))));
    assert_eq!((a.tied_to(1).count(), a.tied_to(2).count()), (1, 2));
    let _ = a.update(Message::Undo);
    assert_eq!(a.tied_to(1).count(), 2);
}

#[test]
fn the_panel_grows_for_the_parts_as_far_as_the_editors_have_room() {
    let mut a = shown();
    a.editors_h.set(0.0);
    let open = a.panel_geo();
    assert!(open.room.height + 0.5 >= a.parts_h(open.room.width), "no scrolling");
    for h in [500.0, 700.0, 900.0, 1400.0] {
        a.editors_h.set(h);
        a.chords.panel.parts_tab = false;
        let base = a.panel_geo().panel_h();
        a.chords.panel.parts_tab = true;
        let now = a.panel_geo().panel_h();
        assert!(now >= base && now <= open.panel_h().max(base) + 0.5 && (now == base || now < h), "{h}: {base} {now}");
    }
}

#[test]
fn a_chord_dragged_from_a_part_drops_on_the_scratchpad() {
    let mut a = shown();
    let n = a.projects.meta.scratchpad.len();
    say(&mut a, SuperMsg::Press(From::Step(1, 0)));
    a.super_panel_move(Point::new(10.0, 10.0));
    a.super_panel_move(Point::new(60.0, 60.0));
    assert!(a.panel_chord_dragged());
    a.chords.panel.drop_at = Some(0);
    let _ = a.update(msg(PanelMsg::Release));
    assert!(!a.super_ui.in_panel && a.projects.meta.scratchpad.len() == n + 1);
    // One of the matrix's onto a part.
    let was = first(&a, 1).len();
    let p = &mut a.chords.panel;
    (p.press, p.dragging) = (Some(Source::Cell(1, crate::model::chords::Kind::Triad)), true);
    a.super_ui.over = Some(Over::Part(1, 0));
    let _ = a.update(msg(PanelMsg::Release));
    assert_eq!(first(&a, 1).len(), was + 1);
}

#[test]
fn a_structure_plays_from_the_lane_and_its_cancel_stops_it() {
    let mut a = shown();
    a.sections.fake = Some(0);
    let _ = a.update(Message::Section(SectionMsg::PlayStructure(1)));
    assert_eq!(a.row_driving(), Some(Line::Structure(1)));
    assert!(a.parts_playing());
    let _ = a.update(Message::Section(SectionMsg::Cancel));
    assert!(!a.parts_playing());
}

#[test]
fn a_mixdown_of_a_part_or_a_structure_plays_it_exactly_so_many_times() {
    let mut a = shown();
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 3));
    a.report(r);
    let _ = a.update(Message::Tick(std::time::Instant::now()));
    let dir = crate::tempdir::TempDir::new("tangents-mixdown-choice");
    std::fs::create_dir_all(&dir).unwrap();
    let pass = 0.5 * f64::from(48_000);
    let render = |a: &mut Tangents, name: &str| {
        let path = dir.join(name);
        let _ = a.update(Message::Export(ExportMsg::To(Some(path.clone()))));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while a.export.job.is_some() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = a.export_tick();
        }
        crate::recording::read_wav(&path).unwrap().0[0].len()
    };
    a.export.repeats = 1;
    let plain = render(&mut a, "plain.wav");
    let tail = plain as f64 - 12.0 * a.samples_per_beat();
    // Part 2 (8 beats) in an arrangement of 12: once, then twice.
    let _ = a.update(Message::Export(ExportMsg::What(What::Part)));
    let _ = a.update(Message::Export(ExportMsg::Which(Line::Part(2))));
    let once = render(&mut a, "once.wav");
    assert_eq!(a.projects.meta.artifacts.last().unwrap().part.as_deref(), Some("B"));
    let _ = a.update(Message::Export(ExportMsg::Repeats(1)));
    let twice = render(&mut a, "twice.wav");
    let spb = a.samples_per_beat();
    assert!(((twice - once) as f64 - 8.0 * spb).abs() < pass, "{once} {twice}");
    assert!((once as f64 - 8.0 * spb - tail).abs() < pass, "{once} {plain}");
    // Structure 1: A twice, B once: 40 beats.
    let _ = a.update(Message::Export(ExportMsg::What(What::Structure)));
    let _ = a.update(Message::Export(ExportMsg::Repeats(-1)));
    let long = render(&mut a, "structure.wav");
    assert!((long as f64 - 40.0 * spb - tail).abs() < pass, "{long}");
    // Nothing to choose from: no mixdown, said so.
    a.projects.set_structures(Vec::new());
    assert!(a.start_export(&dir.join("none.wav")).is_err());
    let _ = a.update(Message::Export(ExportMsg::What(What::Arrangement)));
    assert_eq!(render(&mut a, "again.wav"), plain, "the arrangement as ever");
    let _ = std::fs::remove_dir_all(&dir);
}
