use super::*;
use crate::app::mixer::MixMsg;
use crate::app::sessions::tests::stored_app;
use crate::ui::xy::XyInput;

const MAIN: Channel = Channel::Main;

fn send(a: &mut Tangents, m: MixMsg) {
    let _ = a.update(Message::Mix(m));
}

fn in_panel(a: &mut Tangents, m: MixMsg) {
    let _ = a.update(Message::Sess(SessMsg::Master(MasterMsg::Inner(Box::new(Message::Mix(m))))));
}

/// Main's chain: its inserts, and its mastering preview.
fn sections(s: &Studio) -> (Vec<String>, Vec<String>) {
    let all: Vec<String> = s.effects(MAIN).into_iter().map(|f| f.plugin).collect();
    let (x, y) = all.split_at(s.main_inserts());
    (x.to_vec(), y.to_vec())
}

fn of(x: &[&str], y: &[&str]) -> (Vec<String>, Vec<String>) {
    let v = |l: &[&str]| l.iter().map(|s| (*s).to_string()).collect();
    (v(x), v(y))
}

/// An app on a stored project, main inspected; its chain is tg-brick alone.
fn app() -> (Tangents, crate::tempdir::TempDir) {
    let (mut a, d) = stored_app();
    if sections(&a.studio) != of(&[], &["tg-brick"]) {
        for f in a.studio.effects(MAIN).iter().rev() {
            a.studio.action("clear", |s, k| s.remove_effect(k, MAIN, f.slot)).unwrap();
        }
        a.studio.action("brick", |s, k| s.add_effect(k, MAIN, "tg-brick").map(drop)).unwrap();
    }
    send(&mut a, MixMsg::Tab(MAIN));
    (a, d)
}

fn bounce(a: &mut Tangents) -> Vec<Vec<f32>> {
    let path = crate::tempdir::TempFile::new("tangents-mastering", "b.wav");
    a.studio.bounce(&path).unwrap();
    crate::recording::read_wav(&path).unwrap().0
}

#[test]
fn effects_go_to_their_section_and_the_brick_stays_in_the_mastering() {
    let (mut a, _d) = app();
    send(&mut a, MixMsg::AddFx("eq_1band".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick"]), "an insert by default");
    assert_eq!(a.view.fx_open, [0].into(), "the new one is the one open");
    send(&mut a, MixMsg::AddMastering("saturator".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick", "saturator"]));
    send(&mut a, MixMsg::AddFx("tg-brick".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick", "saturator", "tg-brick"]), "a brick is always mastering");
    let _ = a.update(Message::Undo);
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick", "saturator"]));
    // Over the line, its place in the chain the same, and back by one undo.
    send(&mut a, MixMsg::PlaceFx(0, 0, true));
    assert_eq!(sections(&a.studio), of(&[], &["eq_1band", "tg-brick", "saturator"]));
    let _ = a.update(Message::Undo);
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick", "saturator"]));
    send(&mut a, MixMsg::PlaceFx(2, 0, false));
    assert_eq!(sections(&a.studio), of(&["saturator", "eq_1band"], &["tg-brick"]));
    // The brick refuses, quietly: a drag, the menu, alt up.
    let rev = a.studio.engine.revision;
    a.status = None;
    send(&mut a, MixMsg::PlaceFx(2, 0, false));
    send(&mut a, MixMsg::SectionFx(2, false));
    send(&mut a, MixMsg::NudgeFx(MAIN, 2, true));
    assert_eq!((a.studio.engine.revision, a.status.is_none()), (rev, true));
    // One place down over the line, then past the brick; and the menu's way back.
    send(&mut a, MixMsg::NudgeFx(MAIN, 1, false));
    assert_eq!(sections(&a.studio), of(&["saturator"], &["eq_1band", "tg-brick"]));
    send(&mut a, MixMsg::NudgeFx(MAIN, 1, false));
    assert_eq!(sections(&a.studio), of(&["saturator"], &["tg-brick", "eq_1band"]));
    // The brick gone, what was mastering still is.
    send(&mut a, MixMsg::RemoveFx(1));
    assert_eq!(sections(&a.studio), of(&["saturator"], &["eq_1band"]));
    let slot = a.studio.effects(MAIN)[1].slot;
    send(&mut a, MixMsg::SectionFx(slot, false));
    assert_eq!(sections(&a.studio), of(&["saturator", "eq_1band"], &[]));
}

/// An effect added before others: their lanes, folds and the matrix's targets follow them.
#[test]
fn what_names_an_effect_follows_it_past_a_new_insert() {
    let (mut a, _d) = app();
    let t = a.studio.main_track().unwrap();
    a.studio.merged("lane", "automation.set_point", &json!({"track": t.0, "param": "plugin:0:amount", "at": 0, "value": 0.5})).unwrap();
    a.projects.set_folded(std::iter::once(crate::app::mixer::fold_key(t, 0)).collect());
    send(&mut a, MixMsg::AddFx("eq_1band".into()));
    assert!(a.studio.fx_automated(MAIN, 1, "amount") && !a.studio.fx_automated(MAIN, 0, "amount"));
    assert!(a.projects.meta.folded.contains(&crate::app::mixer::fold_key(t, 1)));
    let _ = a.update(Message::Undo);
    assert!(a.studio.fx_automated(MAIN, 0, "amount"));
    assert!(a.projects.meta.folded.contains(&crate::app::mixer::fold_key(t, 0)));
}

/// A project from before the split: the same effects in the same order, all from the brick on in
/// the mastering preview, sounding the same, its file unchanged by it.
#[test]
fn an_old_project_keeps_its_order_and_sound() {
    let (mut a, _d) = app();
    // (As the app wrote them then: no marks.)
    let t = a.studio.main_track().unwrap();
    a.studio.merged("old", "mix.insert_param", &json!({"track": t.0, "slot": 0, "param": "amount", "value": 0.8})).unwrap();
    a.studio.merged("old", "mix.insert", &json!({"track": t.0, "plugin": "saturator"})).unwrap();
    a.studio.end_gesture();
    let dir = crate::tempdir::TempDir::new("tangents-old");
    let path = dir.join("session.scraft");
    a.studio.save(&path).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains(soundcraft_mix::mastering::MARK));
    let old = bounce(&mut a);
    let mut s = Studio::open(&path).unwrap();
    assert_eq!(sections(&s), of(&[], &["tg-brick", "saturator"]));
    // Marked (by a move and back) it is the same chain, and the arrangement's bounce the same.
    s.action("mark", |s, k| s.merged(k, "mix.insert_order", &json!({"track": t.0, "order": [0, 1], "mastering": 0})).map(drop)).unwrap();
    s.save(&path).unwrap();
    let s = Studio::open(&path).unwrap();
    assert_eq!(sections(&s), of(&[], &["tg-brick", "saturator"]), "kept with the project");
    crate::app::scoped::Scoped::set_main(&mut a.studio, s);
    assert_eq!(bounce(&mut a), old);
    assert!(old[0].iter().any(|x| x.abs() > 0.01));
}

/// Records a moment of the project; the page of what came of it is open.
fn record(a: &mut Tangents) {
    let _ = a.update(Message::Sess(SessMsg::Toggle));
    let _ = a.update(Message::ToggleRowMute(3));
    tick_for(a, 400);
    let _ = a.update(Message::Sess(SessMsg::Toggle));
    assert!(a.sess.page.as_ref().is_some_and(|p| p.meta.frames > 0));
}

fn tick_for(a: &mut Tangents, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
        let _ = a.update(Message::Tick(Instant::now()));
    }
}

fn export(a: &mut Tangents, name: &str) -> Vec<u8> {
    let to = a.project_dir().unwrap().join(name);
    let _ = a.update(Message::Sess(SessMsg::ExportFormat(crate::encode::Format::Wav)));
    let _ = a.update(Message::Sess(SessMsg::ExportTo(Some(to.clone()))));
    while a.sess.export.is_some() {
        tick_for(a, 10);
    }
    std::fs::read(&to).unwrap()
}

#[test]
fn a_recording_keeps_its_own_mastering_and_never_touches_the_projects() {
    let (mut a, _d) = app();
    a.studio.action("amount", |s, k| s.set_fx_param(k, MAIN, 0, "amount", 0.7)).unwrap();
    send(&mut a, MixMsg::AddFx("eq_1band".into()));
    let project = a.studio.engine.session().to_json().unwrap();
    record(&mut a);
    let dir = a.sess.page.as_ref().unwrap().dir.clone();
    let m = ss::read(&dir).unwrap().mastering.unwrap();
    assert_eq!(
        m.chain.iter().map(|i| (i.plugin.as_str(), i.params["amount"])).collect::<Vec<_>>(),
        [("tg-brick", 0.7)],
        "the mastering only, as it was"
    );
    assert_eq!((m.pad_db, m.limited), (-12.0, false));
    let file = std::fs::read(dir.join(ss::MASTER)).unwrap();
    assert_eq!(&file[34..36], &24u16.to_le_bytes());
    // The panel's messages act on the mixdown's chain.
    let first = export(&mut a, "one.wav");
    in_panel(&mut a, MixMsg::Brick(0, XyInput::Begin(Some((0.2, 0.95)))));
    in_panel(&mut a, MixMsg::Brick(0, XyInput::End));
    in_panel(&mut a, MixMsg::AddMastering("saturator".into()));
    in_panel(&mut a, MixMsg::PlaceFx(1, 0, true));
    let chain = |a: &Tangents| sections(Scoped::alt(&a.studio).unwrap());
    assert_eq!(chain(&a), of(&[], &["saturator", "tg-brick"]));
    // Listened to: from the file, through the chain, with its meters.
    let _ = a.update(Message::TogglePlay);
    tick_for(&mut a, 150);
    assert!(Scoped::alt(&a.meters).is_some_and(|m| !m.fx.bricks.is_empty()));
    assert!(a.meters.fx.bricks.is_empty() || !a.player.is_playing(), "not the project's");
    in_panel(&mut a, MixMsg::Bypass(0));
    let second = export(&mut a, "two.wav");
    assert_eq!(first.len(), second.len());
    assert!(first != second, "exported through the chain as it is now");
    let _ = a.update(Message::Sess(SessMsg::Close));
    assert!(Scoped::alt(&a.studio).is_none());
    // Kept with the mixdown; neither the file nor the project changed.
    let kept = ss::read(&dir).unwrap().mastering.unwrap().chain;
    assert_eq!(kept.iter().map(|i| (i.plugin.as_str(), i.bypass)).collect::<Vec<_>>(), [("saturator", true), ("tg-brick", false)]);
    assert!((kept[1].params["amount"] - 0.7).abs() > 0.1, "the pad's");
    assert_eq!(std::fs::read(dir.join(ss::MASTER)).unwrap(), file);
    assert_eq!(a.studio.engine.session().to_json().unwrap(), project);
    // Opened again: as it was left; then the project's in its place.
    let id = a.sess.listed[0].id.clone();
    let _ = a.update(Message::Sess(SessMsg::Open(id)));
    assert_eq!(chain(&a), of(&[], &["saturator", "tg-brick"]));
    let _ = a.update(Message::Sess(SessMsg::Master(MasterMsg::Copy)));
    assert_eq!(chain(&a), of(&[], &["tg-brick"]));
    assert_eq!(export(&mut a, "three.wav"), first);
    assert_eq!(a.studio.engine.session().to_json().unwrap(), project);
}

/// What the page plays is the file, its pad undone, through the chain, at main's fader.
#[test]
fn a_recording_is_heard_as_it_was() {
    let (mut a, _d) = app();
    a.studio.action("off", |s, k| s.set_bypass(k, MAIN, 0, true).and_then(|()| s.set_volume(k, MAIN, -3.0))).unwrap();
    record(&mut a);
    let p = a.sess.page.as_ref().unwrap();
    assert_eq!(p.meta.mastering.as_ref().unwrap().fader_db, -3.0);
    let mut master = crate::encode::Master::open(&p.dir.join(ss::MASTER)).unwrap();
    let file = master.read(0, usize::try_from(p.meta.frames).unwrap());
    let out = export(&mut a, "x.wav");
    let out: Vec<f32> = out[44..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    assert_eq!(out.len(), file.len());
    let gain = soundcraft_dsp::db_to_gain(12.0 - 3.0);
    assert!(file.iter().any(|x| x.abs() > 1e-2));
    assert!(file.iter().zip(&out).all(|(f, o)| (f * gain - o).abs() < 1e-5));
}

/// One recorded before there was a mastering preview: no chain, no panel, exported as it is.
#[test]
fn an_old_mixdown_stays_as_it_is() {
    let (mut a, _d) = app();
    assert!(a.look_session_made(false, false));
    let id = a.sess.listed[0].id.clone();
    let _ = a.update(Message::Sess(SessMsg::Open(id)));
    let dir = a.sess.page.as_ref().unwrap().dir.clone();
    assert!(!std::fs::read_to_string(dir.join(ss::META)).unwrap().contains("mastering"));
    assert!(!a.page_doc() && a.page_through().is_none() && Scoped::alt(&a.studio).is_none());
    assert!(export(&mut a, "old.wav") == std::fs::read(dir.join(ss::MASTER)).unwrap());
}

/// An effect that is not here is said, and the export goes on without it.
#[test]
fn a_missing_effect_is_said() {
    let (mut a, _d) = app();
    record(&mut a);
    let dir = a.sess.page.as_ref().unwrap().dir.clone();
    let id = a.sess.page.as_ref().unwrap().meta.id.clone();
    let _ = a.update(Message::Sess(SessMsg::Close));
    let mut meta = ss::read(&dir).unwrap();
    meta.mastering.as_mut().unwrap().chain.push(Insert::new("clap:not-here"));
    ss::write(&dir, &meta).unwrap();
    let _ = a.update(Message::Sess(SessMsg::Open(id)));
    {
        let _g = Scope::enter(&a.scope_on);
        assert!(a.fx_absent(MAIN, 1) && !a.fx_absent(MAIN, 0));
    }
    export(&mut a, "x.wav");
    assert!(a.status.as_ref().unwrap().0.contains("not available here"), "{:?}", a.status);
}

/// tg-plate's model floats over the page, the mixdown's and not the project's: clicked while the
/// mixdown plays it is heard through the mixdown's own plate; escape puts it away before it
/// leaves the page, and leaving puts it away too.
#[test]
fn a_plates_model_floats_over_the_page_and_is_played_there() {
    use crate::app::contraption::{ConMsg, Seat};
    use crate::ui::contraption3d::Hand;
    use soundcraft_dsp::plugins::plate::PLATE_ID;
    let (mut a, _d) = app();
    let project = a.studio.engine.session().to_json().unwrap();
    record(&mut a);
    let con = |a: &mut Tangents, m: ConMsg| {
        let _ = a.update(inner(Message::Contraption(m)));
    };
    in_panel(&mut a, MixMsg::AddMastering(PLATE_ID.into()));
    let slot = Scoped::alt(&a.studio).unwrap().effects(MAIN).last().map(|f| f.slot);
    let seat = Seat { ch: MAIN, slot };
    let shown = |a: &Tangents| a.master_float().is_some();
    assert!(shown(&a) && a.contraption.whose == Whose::Page, "shown as it is added");
    assert!(a.con_seat().is_none(), "not the project's");
    con(&mut a, ConMsg::PopOut(seat));
    assert!(!shown(&a), "the panel's row hides it");
    con(&mut a, ConMsg::PopOut(seat));
    assert!(shown(&a), "and shows it");

    // The driver by hand, silence in: a knock comes out.
    let driver = Arc::clone(&a.sess.page.as_ref().unwrap().doc.as_ref().unwrap().driver);
    let peak = || {
        let mut io = vec![0.0f32; 24_000];
        driver.lock().unwrap().feed(&mut io);
        io.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    };
    driver.lock().unwrap().feed_start(0);
    assert!(peak() < 1e-6, "silent until it is struck");
    con(&mut a, ConMsg::Hand(Hand::Knock { body: 0, at: [0.6, 0.3], strength: 1.0 }));
    let loud = peak();
    assert!(loud > 0.001, "the knock is heard: {loud}");
    assert_eq!(a.studio.engine.session().to_json().unwrap(), project);

    let _ = a.update(Message::Escape);
    assert!(a.sess.page.is_some() && !shown(&a), "escape puts it away first");
    con(&mut a, ConMsg::PopOut(seat));
    let _ = a.update(Message::Escape);
    let _ = a.update(Message::Escape);
    assert!(a.sess.page.is_none() && a.contraption.open.is_none() && a.contraption.whose == Whose::Project, "gone with the page");
}
