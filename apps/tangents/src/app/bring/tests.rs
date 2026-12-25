use super::*;
use crate::app::Message;
use crate::model::matrix::Target;
use crate::model::project::Store;
use crate::model::shapes::{Anchor, Pt};

type App = Tangents;

fn temp_store() -> (Store, crate::tempdir::TempDir) {
    let dir = crate::tempdir::TempDir::new("tangents-bring");
    (Store::new(dir.to_path_buf()), dir)
}

/// The app on a fresh project in `store`.
fn app_in(store: &Store) -> App {
    let (studio, projects, _) = crate::app::projects::Projects::boot(Some(store.clone()));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    a
}

fn save(a: &mut App) {
    a.projects.save(&mut a.studio).unwrap();
}

/// Reads project `id` and shows its tracks, as the worker would.
fn offer_from(a: &mut App, id: &str) -> Arc<Offer> {
    let _ = a.bring_from(id.to_string());
    let here = a.here();
    let r = bring::survey(a.projects.store.as_ref().unwrap(), id, &here).map(Arc::new);
    let _ = a.bring_msg(BringMsg::Surveyed(a.bring.ticket, r));
    match &a.bring.dialog {
        Some(Dialog::Tracks { offer, .. }) => offer.clone(),
        d => panic!("{d:?}"),
    }
}

/// Ticks only the tracks named (each "as new" or "replace mine").
fn pick(a: &mut App, names: &[(&str, bool)]) {
    let Some(Dialog::Tracks { offer, picks }) = &mut a.bring.dialog else { panic!() };
    for (o, p) in offer.tracks.iter().zip(picks.iter_mut()) {
        let want = names.iter().find(|n| n.0 == o.name);
        *p = Pick { on: want.is_some(), replace: want.is_some_and(|n| n.1) };
    }
}

fn shape(inst: usize, t0: f64, t1: f64, d: f64) -> Shape {
    Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        inst,
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        anchors: vec![Anchor::corner(Pt::new(t0, d)), Anchor::corner(Pt::new(t1, d + 2.0))],
        ..Default::default()
    }
}

fn track_named(a: &App, name: &str) -> TrackId {
    a.studio.engine.session().track_by_name(name).unwrap_or_else(|| panic!("no {name}")).id
}

/// The arrangement bounced with only `t` soloed.
fn bounce_soloed(a: &mut App, t: TrackId) -> Vec<Vec<f32>> {
    a.studio.action("solo", |s, k| s.set_solo(k, t, true)).unwrap();
    let path = crate::tempdir::TempFile::new("tangents-bring", "b.wav");
    a.studio.bounce(&path).unwrap();
    let (ch, _) = crate::recording::read_wav(&path).unwrap();
    a.studio.undo().unwrap();
    ch
}

/// A project with a mixed drum track "drums 2" (hits, a saturator, a send, its own grid, a
/// colour, a muted row) and a second canvas instrument "lead" with shapes, a curve row and a
/// shape row on it and a row that also moves the main drums. Saved; its id.
fn donor(a: &mut App) -> String {
    let _ = a.update(Message::AddDrumTrack);
    let d2 = a.studio.drums;
    a.studio.action("hits", |s, k| s.add_drum_hits(k, d2, &[(0, 0, 240, 110, 0), (1, 960, 240, 64, 2), (3, 2880, 240, 90, 0)])).unwrap();
    let ch = a.studio.drum_channel(d2);
    let slot = a.studio.action("fx", |s, k| s.add_effect(k, ch, "saturator")).unwrap();
    a.studio.action("drive", |s, k| s.set_fx_param(k, ch, slot, "drive", 12.0)).unwrap();
    // Its snare past the saturator, on chain b.
    a.studio.action("row", |s, k| s.set_rows_b(k, d2, 0b10)).unwrap();
    a.studio.action("send", |s, k| s.set_send(k, ch, 0, -9.0)).unwrap();
    a.studio.action("vol", |s, k| s.set_volume(k, ch, -4.0)).unwrap();
    let mut all = a.projects.meta.tracks.clone();
    settings::put(&mut all, d2.0, settings::TrackSettings { grid: Some("1/8".into()), code: Some("bd sd".into()), ..Default::default() });
    a.projects.set_tracks(all);
    a.projects.set_color(d2.0, Some("#336699".into()));
    a.studio.toggle_row_mute_of(d2, 3);
    a.projects.note_row_mutes(&a.studio);
    let _ = a.update(Message::AddInstrument);
    let lead = a.studio.instruments()[1].track;
    a.studio.action("name", |s, k| s.merged(k, "track.rename", &serde_json::json!({"track": lead.0, "name": "lead"})).map(drop)).unwrap();
    a.edit_shapes("draw", vec![shape(0, 0.0, 2.0, 3.0), shape(1, 0.0, 3.0, 5.0), shape(1, 2.0, 3.5, 1.0)]);
    let base = a.studio.base_drums;
    a.edit_matrix("rows", |m| {
        let c = m.add_curve();
        m.curve_mut(c).unwrap().strokes = vec![shape(0, 0.0, 1.0, 0.2)];
        m.add_row(Source::Curve { id: c }, vec![Target { track: lead.0, what: What::Volume }]).unwrap();
        m.add_row(Source::Shape { index: 1 }, vec![Target { track: lead.0, what: What::Pan }]).unwrap();
        m.add_row(Source::Curve { id: c }, vec![Target { track: lead.0, what: What::Pan }, Target { track: base.0, what: What::Volume }]).unwrap();
    });
    save(a);
    a.projects.meta.id.clone()
}

#[test]
fn tracks_come_over_whole_sound_the_same_and_undo_in_one_step() {
    let (store, _dir) = temp_store();
    let mut a = app_in(&store);
    let from = donor(&mut a);
    let (d2, lead) = (track_named(&a, "drums 2"), track_named(&a, "lead"));
    // Heard without the row that stays behind (it moves the lead's pan too).
    a.edit_matrix("off", |m| m.rows[2].enabled = false);
    let (drums_before, lead_before) = (bounce_soloed(&mut a, d2), bounce_soloed(&mut a, lead));
    assert!(drums_before[0].iter().any(|v| v.abs() > 1e-3) && lead_before[0].iter().any(|v| v.abs() > 1e-3), "heard");
    let meta_file = store.dir(&from).join(crate::model::project::META_FILE);
    let files = || (std::fs::read(store.session_path(&from)).unwrap(), std::fs::read(&meta_file).unwrap());
    // Another project, with a curve of its own (its ids must not meet the brought ones).
    let _ = a.update(Message::NewProject);
    let untouched = files();
    assert_ne!(a.projects.meta.id, from);
    let base = a.studio.base_drums;
    a.edit_matrix("mine", |m| {
        let c = m.add_curve();
        m.add_row(Source::Curve { id: c }, vec![Target { track: base.0, what: What::Pan }]).unwrap();
    });
    a.edit_shapes("draw", vec![shape(0, 1.0, 2.0, 0.0)]);
    let (rows0, tracks0, shapes0) = (a.projects.meta.matrix.clone(), a.studio.engine.session().tracks.len(), a.canvas.shapes.clone());
    let offer = offer_from(&mut a, &from);
    let names: Vec<&str> = offer.tracks.iter().map(|o| o.name.as_str()).collect();
    assert!(names.contains(&"drums 2") && names.contains(&"lead"), "{names:?}");
    let o = offer.tracks.iter().find(|o| o.name == "lead").unwrap();
    assert_eq!((o.kind, o.rows.len(), o.left.len()), (Kind::Canvas, 2, 1), "the row that also moves the drums stays, and is said");
    assert!(offer.tracks.iter().all(|o| o.here.is_none()), "nothing here is the same track");
    pick(&mut a, &[("drums 2", false), ("lead", false)]);
    let _ = a.bring_msg(BringMsg::Bring);
    assert!(a.bring.dialog.is_none(), "{:?}", a.status);
    let s = a.studio.engine.session();
    // A new project has both aux returns already (see `Studio::new_project`).
    assert_eq!(s.tracks.len(), tracks0 + 2, "the two (the aux the drums send to is here)");
    let (n2, nl) = (track_named(&a, "drums 2"), track_named(&a, "lead"));
    // New ids for all: clips, rows, curves.
    let clips: Vec<u64> = s.tracks.iter().flat_map(|t| t.clips().iter().map(|c| c.id.0)).collect();
    let mut uniq = clips.clone();
    uniq.sort_unstable();
    uniq.dedup();
    assert_eq!(uniq.len(), clips.len(), "clip ids are unique");
    let m = a.projects.meta.matrix.clone();
    let mut ids: Vec<u64> = m.rows.iter().map(|r| r.id).chain(m.curves.iter().map(|c| c.id)).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), m.rows.len() + m.curves.len(), "row and curve ids are unique");
    assert_eq!((m.rows.len(), m.curves.len()), (rows0.rows.len() + 2, rows0.curves.len() + 1));
    // The drum track: its hits, mixer, settings (and where it came from), colour, mutes.
    assert!(a.studio.is_drum_track(n2));
    assert_eq!(a.studio.drum_hits_full(n2).len(), 3);
    let st = settings::of(&a.projects.meta.tracks, n2.0);
    assert_eq!((st.grid.as_deref(), st.code.as_deref()), (Some("1/8"), Some("bd sd")));
    assert_eq!(st.lineage, Some(format!("{from}:{}", d2.0)), "the same track across projects");
    assert_eq!(a.projects.meta.colors.get(&n2.0.to_string()).map(String::as_str), Some("#336699"));
    assert!(a.studio.row_mutes_of(n2)[3]);
    assert_eq!(a.studio.rows_b(n2), 0b10);
    assert_eq!(a.studio.effects(a.studio.drum_channel(n2)).len(), 2, "its tg-basics and saturator");
    assert!(a.studio.aux_track(0).is_some(), "the aux it sends to is here");
    // The instrument: its shapes after mine, its rows on it.
    let inst = a.studio.instruments().iter().position(|i| i.track == nl).unwrap();
    assert_eq!(a.canvas.shapes.len(), shapes0.len() + 2);
    assert!(a.canvas.shapes[shapes0.len()..].iter().all(|s| s.inst == inst));
    let on_shape = m.rows.iter().find(|r| matches!(r.source, Source::Shape { .. })).unwrap();
    assert_eq!(on_shape.source, Source::Shape { index: shapes0.len() }, "the row reads the copy of its shape");
    assert!(m.rows[rows0.rows.len()..].iter().all(|r| r.targets.iter().all(|l| l.target.track == nl.0)));
    // Each sounds as it did.
    assert!(bounce_soloed(&mut a, n2) == drums_before, "the drum track sounds the same");
    assert!(bounce_soloed(&mut a, nl) == lead_before, "the instrument sounds the same");
    // One undo takes it all back.
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.engine.session().tracks.len(), tracks0);
    assert_eq!((&a.projects.meta.matrix, &a.canvas.shapes), (&rows0, &shapes0));
    // The source is as it was.
    assert!(files() == untouched, "the other project is only read");
}

#[test]
fn replace_mine_keeps_the_place_and_the_rows_on_it() {
    let (store, _dir) = temp_store();
    let mut a = app_in(&store);
    let parent = donor(&mut a);
    // A version of it, opened: its drums 2 changed, a row here on it.
    let v = crate::model::project::new_id();
    store.new_version(&parent, &v, "v2").unwrap();
    let _ = a.update(Message::OpenProject(v.clone()));
    assert_eq!(a.projects.meta.id, v);
    let old = track_named(&a, "drums 2");
    let base = a.studio.base_drums;
    a.studio.action("hits", |s, k| s.add_drum_hits(k, old, &[(5, 480, 240, 100, 0)])).unwrap();
    a.edit_matrix("mine", |m| {
        let c = m.add_curve();
        m.add_row(
            Source::Curve { id: c },
            vec![
                Target { track: old.0, what: What::Volume },
                Target { track: old.0, what: What::Param { slot: Slot::Insert { slot: 1, plugin: "saturator".into() }, param: "drive".into() } },
                Target { track: old.0, what: What::Param { slot: Slot::Insert { slot: 3, plugin: "comp".into() }, param: "ratio".into() } },
            ],
        )
        .unwrap();
    });
    let order: Vec<String> = a.studio.engine.session().tracks.iter().map(|t| t.name.clone()).collect();
    let offer = offer_from(&mut a, &parent);
    let theirs = offer.tracks.iter().find(|o| o.name == "drums 2").unwrap();
    assert_eq!(theirs.here, Some(old.0), "the same track in the other version");
    assert_eq!(offer.tracks.iter().find(|o| o.name == "drums").unwrap().here, Some(base.0));
    pick(&mut a, &[("drums 2", true), ("drums", true)]);
    let _ = a.bring_msg(BringMsg::Bring);
    assert!(a.bring.dialog.is_none(), "{:?}", a.status);
    let s = a.studio.engine.session();
    assert_eq!(s.tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), order, "in their places");
    let new = track_named(&a, "drums 2");
    assert!(new != old && s.track(old).is_none());
    assert_eq!(a.studio.drum_hits_full(new).len(), 3, "theirs, not mine");
    assert_ne!(a.studio.base_drums, base, "the main drum track replaced too");
    assert!(a.studio.is_drum_track(a.studio.base_drums));
    let row = a.projects.meta.matrix.rows.iter().find(|r| r.targets.iter().any(|l| l.target.track == new.0)).unwrap();
    assert_eq!(row.targets.len(), 2, "the comp is not on the new track: that target goes");
    // Undone: mine back, the main drum track found again.
    let _ = a.update(Message::Undo);
    assert_eq!(a.studio.base_drums, base);
    assert_eq!(track_named(&a, "drums 2"), old);
    assert_eq!(a.studio.drum_hits_full(old).len(), 4);
}

#[test]
fn a_shorter_track_repeats_and_the_dialog_says_so() {
    let (store, _dir) = temp_store();
    let mut a = app_in(&store);
    let _ = a.update(Message::AddDrumTrack);
    let d2 = a.studio.drums;
    a.studio.action("hits", |s, k| s.add_drum_hits(k, d2, &[(0, 0, 240, 110, 0), (1, 1920, 240, 100, 0)])).unwrap();
    save(&mut a);
    let from = a.projects.meta.id.clone();
    let _ = a.update(Message::NewProject);
    a.studio.action("bars", |s, k| s.set_bars(k, 3)).unwrap();
    a.studio.action("bpm", |s, k| s.set_tempo(k, 100.0)).unwrap();
    let offer = offer_from(&mut a, &from);
    let notes = offer.notes.join(" | ");
    assert!(notes.contains("1 bar there, 3 here: repeated to fill"), "{notes}");
    assert!(notes.contains("120 bpm there, 100 here"), "{notes}");
    pick(&mut a, &[("drums 2", false)]);
    let _ = a.bring_msg(BringMsg::Bring);
    let t = track_named(&a, "drums 2");
    let tpb = a.studio.ticks_per_bar();
    let mut starts: Vec<i64> = a.studio.drum_hits_full(t).iter().map(|h| h.1).collect();
    starts.sort_unstable();
    assert_eq!(starts, [0, 1920, tpb, tpb + 1920, 2 * tpb, 2 * tpb + 1920], "in beats, filling the three bars");
}

#[test]
fn audio_comes_once_and_a_missing_file_is_tolerated() {
    let (store, _dir) = temp_store();
    let wavs = crate::tempdir::TempDir::new("tangents-bring-wav");
    let (one, two) = (wavs.join("one.wav"), wavs.join("two.wav"));
    let beat = crate::audio_tracks::fixtures::beat(2.0, 48_000, 120.0);
    crate::audio_tracks::fixtures::write_wav(&one, &beat, 48_000).unwrap();
    crate::audio_tracks::fixtures::write_wav(&two, &beat[..48_000], 48_000).unwrap();
    let mut a = app_in(&store);
    let mut names = Vec::new();
    for p in [&one, &two] {
        let t = a.studio.action("audio", |s, k| s.import_audio(k, p.to_str().unwrap())).unwrap();
        names.push(a.studio.engine.session().track(t).unwrap().name.clone());
    }
    save(&mut a);
    let from = a.projects.meta.id.clone();
    // Here: the first file already (saved, so its copy is made the same way).
    let _ = a.update(Message::NewProject);
    a.studio.action("audio", |s, k| s.import_audio(k, one.to_str().unwrap())).unwrap();
    save(&mut a);
    let sources = a.studio.engine.session().sources.len();
    // The other project's copy of the second file is gone.
    let theirs = store.dir(&from).join("Audio Files");
    for f in std::fs::read_dir(&theirs).unwrap().filter_map(Result::ok) {
        if f.file_name().to_string_lossy().starts_with("two") {
            std::fs::remove_file(f.path()).unwrap();
        }
    }
    let offer = offer_from(&mut a, &from);
    assert_eq!(offer.reuse.len(), 1, "the first file is here already");
    assert_eq!(offer.tracks.iter().map(|o| o.missing).sum::<usize>(), 1, "the second is gone");
    let picks: Vec<(&str, bool)> = names.iter().map(|n| (n.as_str(), false)).collect();
    pick(&mut a, &picks);
    let _ = a.bring_msg(BringMsg::Bring);
    assert!(a.bring.dialog.is_none(), "{:?}", a.status);
    assert_eq!(a.studio.engine.session().sources.len(), sources + 1, "one new source, for the missing file; the other shared");
    assert_eq!(a.studio.audio_tracks().len(), 3);
    assert_eq!(a.studio.audio_tracks().iter().filter(|t| t.missing).count(), 1);
}

#[test]
fn a_curve_fills_by_beats() {
    // Two bars there, four here: the stroke over the first half of theirs, twice.
    let s = Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        inst: 0,
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        anchors: vec![Anchor::corner(Pt::new(0.0, 0.2)), Anchor::corner(Pt::new(0.5, 0.8))],
        ..Default::default()
    };
    let out = filled_strokes(&[s], 8.0, 16.0);
    let spans: Vec<(f64, f64)> = out.iter().map(|s| (s.anchors[0].at.t, s.anchors[1].at.t)).collect();
    assert_eq!(spans, [(0.0, 0.25), (0.5, 0.75)]);
}

#[test]
fn the_add_menu_offers_versions_only_when_there_are_some() {
    let (store, _dir) = temp_store();
    let mut a = app_in(&store);
    save(&mut a);
    let _ = a.update(Message::Toggle(crate::state::Popup::Add));
    assert!(a.other_versions().next().is_none() && a.bring.others.is_empty());
    let v = crate::model::project::new_id();
    store.new_version(&a.projects.meta.id, &v, "v2").unwrap();
    let _ = a.update(Message::Toggle(crate::state::Popup::Add));
    let _ = a.update(Message::Toggle(crate::state::Popup::Add));
    assert_eq!(a.other_versions().map(|o| o.id.clone()).collect::<Vec<_>>(), [v]);
    let _ = a.update(Message::Bring(BringMsg::Choose(true)));
    assert!(matches!(a.bring.dialog, Some(Dialog::Choose { versions: true })));
    let _ = a.update(Message::Bring(BringMsg::Cancel));
    assert!(a.bring.dialog.is_none());
}

#[test]
fn a_brought_chop_brings_its_own_samples_under_new_numbers() {
    use crate::chop_samples::{ChopRef, DIR, FIRST_USER};
    let (store, _dir) = temp_store();
    let mut a = app_in(&store);
    // A project whose synth's tg-chop plays a sample of its own (number 1000).
    let lead = a.studio.instruments()[0].track;
    let ch = crate::model::mix::Channel::Inst(0);
    let slot = a.studio.action("fx", |s, k| s.add_effect(k, ch, soundcraft_dsp::plugins::chop::CHOP_INFO.id)).unwrap();
    let from = a.projects.meta.id.clone();
    let folder = store.dir(&from).join(DIR);
    std::fs::create_dir_all(&folder).unwrap();
    let tone: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    crate::recording::write_wav(&folder.join("yell.wav"), &[tone], 48_000).unwrap();
    a.projects.set_chop([(FIRST_USER.to_string(), ChopRef { file: "yell.wav".into(), name: "yell".into() })].into());
    a.studio.action("sample", |s, k| s.set_fx_param(k, ch, slot, "left_sample", FIRST_USER as f32)).unwrap();
    let name = a.studio.engine.session().track(lead).unwrap().name.clone();
    save(&mut a);
    // Another project with a sample of its own at 1000 already.
    let _ = a.update(Message::NewProject);
    let here = store.dir(&a.projects.meta.id).join(DIR);
    std::fs::create_dir_all(&here).unwrap();
    std::fs::write(here.join("yell.wav"), b"mine").unwrap();
    a.projects.set_chop([(FIRST_USER.to_string(), ChopRef { file: "yell.wav".into(), name: "mine".into() })].into());
    let _ = offer_from(&mut a, &from);
    pick(&mut a, &[(&name, false)]);
    let _ = a.bring_msg(BringMsg::Bring);
    assert!(a.bring.dialog.is_none(), "{:?}", a.status);
    let new = a.studio.instruments().last().unwrap().track;
    let ins = a.studio.engine.session().track(new).unwrap().mixer.inserts.iter().flatten().find(|i| i.plugin == "tg-chop").cloned().unwrap();
    let n = ins.params.get("left_sample").copied().unwrap();
    assert_eq!(n, (FIRST_USER + 1) as f32, "a new number: 1000 is mine");
    let r = &a.projects.meta.chop[&(FIRST_USER + 1).to_string()];
    assert_eq!((r.file.as_str(), r.name.as_str()), ("yell 2.wav", "yell"));
    assert_eq!(std::fs::read(here.join("yell 2.wav")).unwrap(), std::fs::read(folder.join("yell.wav")).unwrap(), "the file copied");
    assert_eq!(std::fs::read(here.join("yell.wav")).unwrap(), b"mine", "mine untouched");
    assert_eq!(a.projects.meta.chop[&FIRST_USER.to_string()].name, "mine");
}
