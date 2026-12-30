//! tg-match in the app: where it lands in main's chain, what an analysis stores and how it is
//! undone, saved and read back, a mixdown analysed as it sounds in front of it, and what is said
//! when something cannot be analysed. Time is driven by hand: an analysis is waited for by its
//! thread ([`Tangents::match_wait`]), a listening is fed the frames it waits for.

use super::*;
use crate::app::mixer::MixMsg;
use crate::app::sessions::tests::stored_app;
use crate::model::project::Store;
use crate::studio::Studio;

const MAIN: Channel = Channel::Main;

fn send(a: &mut Tangents, m: MatchMsg) {
    let _ = a.update(Message::Match(m));
}

fn mix(a: &mut Tangents, m: MixMsg) {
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

fn slot_of(s: &Studio, plugin: &str) -> usize {
    s.effects(MAIN).iter().find(|f| f.plugin == plugin).map(|f| f.slot).unwrap()
}

/// An app on a stored project, main inspected, its chain tg-brick alone.
fn bare() -> (Tangents, TempDir) {
    let (mut a, d) = stored_app();
    for f in a.studio.effects(MAIN).iter().rev() {
        a.studio.action("clear", |s, k| s.remove_effect(k, MAIN, f.slot)).unwrap();
    }
    a.studio.action("brick", |s, k| s.add_effect(k, MAIN, "tg-brick").map(drop)).unwrap();
    mix(&mut a, MixMsg::Tab(MAIN));
    (a, d)
}

/// The same with a tg-match added: its slot.
fn app() -> (Tangents, TempDir, usize) {
    let (mut a, d) = bare();
    mix(&mut a, MixMsg::AddFx("tg-match".into()));
    let slot = slot_of(&a.studio, "tg-match");
    (a, d, slot)
}

/// Noise for `secs` at `rate`: `dark` (0 … 1) takes its highs away, `side` is how much of it is
/// out of phase between the two sides.
fn noise(secs: f32, rate: u32, dark: f32, side: f32, seed: u32) -> [Vec<f32>; 2] {
    let n = (secs * rate as f32) as usize;
    let mut state = [seed.wrapping_mul(2_654_435_761).max(1), seed.wrapping_add(99).wrapping_mul(40_503).max(1)];
    let mut low = [0.0f32; 2];
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for _ in 0..n {
        let mut v = [0.0f32; 2];
        for ((s, low), v) in state.iter_mut().zip(&mut low).zip(&mut v) {
            *s ^= *s << 13;
            *s ^= *s >> 17;
            *s ^= *s << 5;
            let white = (*s as f32 / u32::MAX as f32) * 2.0 - 1.0;
            *low += (1.0 - dark) * (white - *low);
            *v = *low * 0.2;
        }
        l.push(v[0] + side * v[1]);
        r.push(v[0] - side * v[1]);
    }
    [l, r]
}

fn wav(dir: &std::path::Path, name: &str, sound: &[Vec<f32>], rate: u32) -> PathBuf {
    let path = dir.join(name);
    crate::recording::write_wav(&path, sound, rate).unwrap();
    path
}

fn profiles(s: &Studio, slot: usize) -> (Profile, Profile) {
    let get = |id: &str| s.fx_param(MAIN, slot, id);
    (profile_of(Side::Reference, get), profile_of(Side::Mix, get))
}

fn plan(s: &Studio, slot: usize) -> Plan {
    let (reference, mix) = profiles(s, slot);
    Plan::of(&reference, &mix, &settings_of(|id| s.fx_param(MAIN, slot, id)))
}

/// The open mixdown's chain's document.
fn page(a: &Tangents) -> &Studio {
    Scoped::alt(&a.studio).expect("the page's chain")
}

fn said(a: &Tangents) -> String {
    a.matching.said.as_ref().map(|(_, e)| e.clone()).unwrap_or_default()
}

/// Listens for `sound` (at the project's rate) and analyses it.
fn listen(a: &mut Tangents, slot: usize, sound: &[Vec<f32>; 2]) {
    send(a, MatchMsg::Listen(MAIN, slot));
    let frames = sound[0].len();
    let l = a.matching.listen.as_mut().expect("listening");
    l.frames = frames as u64;
    let rate = l.rate;
    assert!(a.sess.tap.armed());
    a.match_tick();
    assert!(a.matching.listen.is_some() && a.matching.job.is_none(), "it waits for what plays");
    a.sess.tap.write(sound, frames, None, rate);
    a.match_tick();
    assert!(a.matching.listen.is_none() && !a.sess.tap.armed(), "heard enough: the tap is let go of");
    a.match_wait();
}

#[test]
fn it_lands_in_front_of_the_limiter_and_is_always_mastering() {
    let (mut a, _d) = bare();
    mix(&mut a, MixMsg::AddFx("eq_1band".into()));
    mix(&mut a, MixMsg::AddMastering("saturator".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick", "saturator"]));
    // Added as any effect, it is mastering, and in front of tg-brick.
    mix(&mut a, MixMsg::AddFx("tg-match".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-match", "tg-brick", "saturator"]));
    let slot = slot_of(&a.studio, "tg-match");
    assert_eq!(a.view.fx_open, [slot].into(), "the new one is the one open");
    assert!(a.studio.in_mastering(MAIN, slot));
    // It does not go to the inserts.
    let rev = a.studio.engine.revision;
    mix(&mut a, MixMsg::SectionFx(slot, false));
    assert_eq!(a.studio.engine.revision, rev);
    let _ = a.update(Message::Undo);
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["tg-brick", "saturator"]), "adding it was one step");
    // With no limiter it goes to the end; a limiter added later goes after it, as ever.
    let brick = slot_of(&a.studio, "tg-brick");
    mix(&mut a, MixMsg::RemoveFx(brick));
    mix(&mut a, MixMsg::AddMastering("tg-match".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["saturator", "tg-match"]));
    mix(&mut a, MixMsg::AddFx("tg-brick".into()));
    assert_eq!(sections(&a.studio), of(&["eq_1band"], &["saturator", "tg-match", "tg-brick"]));
    // What a lane or the matrix can move: its seven settings, none of what holds an analysis.
    let offered: Vec<&str> = crate::app::matrix::plugin_params("tg-match").iter().map(|p| p.id).collect();
    assert_eq!(offered, soundcraft_dsp::plugins::matching::SETTINGS);
    // Its panel builds, with nothing analysed.
    a.view.fx_open = [slot_of(&a.studio, "tg-match")].into();
    let _ = a.view();
}

/// The brief's round trip: a reference chosen and a stretch listened to are one undo step each;
/// saved and opened again, the match is there without the reference file, and without the app
/// having kept its audio.
#[test]
fn a_reference_and_a_listening_are_a_step_each_and_come_back_without_the_file() {
    let (mut a, dir, slot) = app();
    let rate = a.studio.engine.session().sample_rate.hz();
    let files = TempDir::new("tangents-match-test");
    let reference = wav(&files, "bright one.wav", &noise(3.0, 44_100, 0.2, 0.6, 3), 44_100);
    let steps = |a: &Tangents| a.studio.engine.undo_history().len();
    let at_first = steps(&a);
    assert!(plan(&a.studio, slot).idle(), "nothing analysed: nothing done");
    assert!(reference_name(&a.studio.insert(MAIN, slot).unwrap()).is_none(), "a new one names no reference");
    // The reference: analysed on its own thread, then stored with its name.
    send(&mut a, MatchMsg::Picked(MAIN, slot, Some(reference.clone())));
    assert!(a.matching.busy() && steps(&a) == at_first, "under way, nothing stored yet");
    a.match_wait();
    assert!(!a.matching.busy() && said(&a).is_empty(), "{}", said(&a));
    assert_eq!(steps(&a), at_first + 1, "one undo step");
    let (r, m) = profiles(&a.studio, slot);
    assert!(r.known() && r.has_side() && (r.secs - 3.0).abs() < 0.01 && !m.known());
    assert_eq!(reference_name(&a.studio.insert(MAIN, slot).unwrap()).as_deref(), Some("bright one.wav"));
    assert!(plan(&a.studio, slot).idle(), "a reference alone does nothing yet");
    // The mix: what plays is listened to (here: a darker, narrower, quieter noise).
    let heard = noise(1.0, rate, 0.8, 0.2, 8).map(|c| c.iter().map(|x| x * 0.4).collect::<Vec<f32>>());
    listen(&mut a, slot, &heard);
    assert!(said(&a).is_empty(), "{}", said(&a));
    assert_eq!(steps(&a), at_first + 2, "one more");
    let (r, m) = profiles(&a.studio, slot);
    assert!(m.known() && (m.secs - 1.0).abs() < 0.01 && m.lufs < r.lufs - 3.0);
    let matched = plan(&a.studio, slot);
    assert!(matched.shapes() && matched.full_db(band_pos(6000.0)) > 1.0, "the highs are lifted: {}", matched.full_db(band_pos(6000.0)));
    assert!(matched.level_db > 1.0 && matched.side_db > 0.5, "louder and wider: {} {}", matched.level_db, matched.side_db);
    // The level's switch is a step, too.
    send(&mut a, MatchMsg::Set(MAIN, slot, "level", 0.0));
    assert_eq!((steps(&a), plan(&a.studio, slot).level_db), (at_first + 3, 0.0));
    // Undone one by one, and done again.
    let _ = a.update(Message::Undo);
    let _ = a.update(Message::Undo);
    assert!(profiles(&a.studio, slot).0.known() && !profiles(&a.studio, slot).1.known(), "the listening undone, the reference stays");
    let _ = a.update(Message::Undo);
    assert!(!profiles(&a.studio, slot).0.known() && reference_name(&a.studio.insert(MAIN, slot).unwrap()).is_none(), "and its name with it");
    for _ in 0..3 {
        let _ = a.update(Message::Redo);
    }
    assert_eq!(plan(&a.studio, slot).shape, matched.shape);
    // Its panel builds with the match in it.
    a.view.fx_open = [slot].into();
    let _ = a.view();
    // Saved; the reference file gone; opened again from disk.
    let kept = a.studio.insert(MAIN, slot).unwrap();
    a.projects.save(&mut a.studio).unwrap();
    std::fs::remove_file(&reference).unwrap();
    drop(files);
    let (again, _, note) = crate::app::projects::Projects::boot(Some(Store::new(dir.to_path_buf())));
    assert!(note.is_none(), "{note:?}");
    let slot = slot_of(&again, "tg-match");
    assert_eq!(again.insert(MAIN, slot).unwrap(), kept, "every parameter and the name");
    assert_eq!(plan(&again, slot).shape, matched.shape);
    assert!(sections(&again).1.starts_with(&["tg-match".to_string(), "tg-brick".to_string()]));
}

/// On a mixdown's page "analyse" takes the mixdown's own capture as it sounds in front of the
/// tg-match (its pad undone, the chain's effects before it in it, those after it not), stores it
/// in the mixdown's chain, and never touches the project's.
#[test]
fn a_mixdown_is_analysed_as_it_sounds_in_front_of_the_match_and_keeps_it() {
    let (mut a, _d, slot) = app();
    let project = a.studio.engine.session().to_json().unwrap();
    assert!(a.look_session_made(true, false));
    let id = a.sess.listed[0].id.clone();
    let _ = a.update(Message::Sess(SessMsg::Open(id.clone())));
    assert_eq!(sections(page(&a)), of(&[], &["tg-match", "tg-brick"]));
    let analyse = |a: &mut Tangents| {
        let slot = slot_of(page(a), "tg-match");
        let _ = a.update(on_page(MatchMsg::Analyse(MAIN, slot)));
        assert!(a.matching.busy());
        a.match_wait();
        assert!(!a.matching.busy() && said(a).is_empty(), "{}", said(a));
        profiles(page(a), slot).1
    };
    let first = analyse(&mut a);
    let frames = a.sess.page.as_ref().unwrap().meta.frames;
    let rate = a.sess.page.as_ref().unwrap().meta.rate;
    assert!(first.known() && (first.secs - frames as f32 / rate as f32).abs() < 0.1, "the whole file: {}", first.secs);
    assert!(!profiles(Scoped::main(&a.studio), slot).1.known(), "the project's is not touched");
    // A gain in front of it is in what it hears; behind it, it is not.
    in_panel(&mut a, MixMsg::AddMastering("trim".into()));
    in_panel(&mut a, MixMsg::PlaceFx(2, 0, true));
    assert_eq!(sections(page(&a)), of(&[], &["trim", "tg-match", "tg-brick"]));
    let trim = slot_of(page(&a), "trim");
    Scoped::alt_mut(&mut a.studio).unwrap().action("gain", |s, k| s.set_fx_param(k, MAIN, trim, "gain", 6.0)).unwrap();
    let louder = analyse(&mut a);
    assert!((louder.lufs - first.lufs - 6.0).abs() < 0.2, "{} {}", louder.lufs, first.lufs);
    in_panel(&mut a, MixMsg::PlaceFx(0, 1, true));
    assert_eq!(sections(page(&a)), of(&[], &["tg-match", "trim", "tg-brick"]));
    let behind = analyse(&mut a);
    assert!((behind.lufs - first.lufs).abs() < 0.05, "{} {}", behind.lufs, first.lufs);
    // The pad is undone: the file is 12 dB under the sound, and what is heard is not.
    let file = {
        let p = a.sess.page.as_ref().unwrap();
        work::mixdown(&p.dir.join(ss::MASTER), 0.0, rate, p.meta.bpm, &[], &mut |_| true).unwrap()
    };
    assert!((first.lufs - file.lufs - 12.0).abs() < 0.1, "{} {}", first.lufs, file.lufs);
    // Kept with the mixdown: closed, read from disk, opened again.
    let dir = a.sess.page.as_ref().unwrap().dir.clone();
    let _ = a.update(Message::Sess(SessMsg::Close));
    let chain = ss::read(&dir).unwrap().mastering.unwrap().chain;
    let kept = chain.iter().find(|i| i.plugin == "tg-match").unwrap();
    assert_eq!(profile_of(Side::Mix, |id| kept.params.get(id).copied()), behind);
    let _ = a.update(Message::Sess(SessMsg::Open(id)));
    assert_eq!(profiles(page(&a), slot_of(page(&a), "tg-match")).1, behind);
    let _ = a.update(Message::Sess(SessMsg::Close));
    assert_eq!(a.studio.engine.session().to_json().unwrap(), project);
}

/// What cannot be analysed is said in the panel and changes nothing; what can only partly be
/// matched (a mono reference, one that ends early) is matched as far as it goes, and noted.
#[test]
fn what_cannot_be_analysed_is_said_and_changes_nothing() {
    let (mut a, _d, slot) = app();
    let rate = a.studio.engine.session().sample_rate.hz();
    let files = TempDir::new("tangents-match-test");
    let rev = a.studio.engine.revision;
    let pick = |a: &mut Tangents, path: PathBuf| {
        send(a, MatchMsg::Picked(MAIN, slot, Some(path)));
        a.match_wait();
        assert!(!a.matching.busy());
        said(a)
    };
    let short = wav(&files, "short.wav", &noise(0.1, 48_000, 0.2, 0.3, 1), 48_000);
    assert!(pick(&mut a, short).contains("too short"), "{}", said(&a));
    let silent = wav(&files, "silent.wav", &[vec![0.0; 48_000], vec![0.0; 48_000]], 48_000);
    assert!(pick(&mut a, silent).contains("silent"), "{}", said(&a));
    let text = files.join("words.wav");
    std::fs::write(&text, "not a sound").unwrap();
    assert!(pick(&mut a, text).contains("not audio we can read"), "{}", said(&a));
    assert!(pick(&mut a, files.join("nowhere.flac")).contains("nowhere.flac"), "{}", said(&a));
    // Non-finite samples in a file: read as silence where they are, the rest analysed.
    let mut odd = noise(1.0, 48_000, 0.2, 0.3, 2);
    odd[0][100] = f32::NAN;
    odd[1][2000] = f32::INFINITY;
    assert_eq!((a.studio.engine.revision, a.status.is_none()), (rev, true), "nothing changed so far");
    assert!(pick(&mut a, wav(&files, "odd.wav", &odd, 48_000)).is_empty());
    let (r, _) = profiles(&a.studio, slot);
    assert!(r.known() && r.lufs.is_finite() && r.bands.iter().all(|b| b.is_finite()));
    // Silence listened to: said, with what to do; the reference stays.
    let rev = a.studio.engine.revision;
    listen(&mut a, slot, &[vec![0.0; 24_000], vec![0.0; 24_000]]);
    assert!(said(&a).contains("silent") && said(&a).contains("play the song"), "{}", said(&a));
    assert_eq!(a.studio.engine.revision, rev);
    // A mono reference at another, lower rate: matched as far as it reaches, and noted.
    let mono = wav(&files, "mono.wav", &[noise(2.0, 22_050, 0.3, 0.0, 5)[0].clone()], 22_050);
    assert!(pick(&mut a, mono).is_empty(), "{}", said(&a));
    listen(&mut a, slot, &noise(1.0, rate, 0.6, 0.5, 6));
    let (r, m) = profiles(&a.studio, slot);
    let p = plan(&a.studio, slot);
    assert!(r.known() && !r.has_side() && m.has_side() && p.shapes() && p.side_db == 0.0);
    // (Its rate ends at 11 kHz: the corrected range ends there, whatever "high" says.)
    assert!(p.full_db(band_pos(2000.0)).abs() > 0.0 && p.to < band_pos(11_100.0) && p.weight(band_pos(15_000.0)) < 1.0, "{}", p.to);
    let notes = a.match_notes(MAIN, slot, &r, &m, &p, &settings_of(|id| a.studio.fx_param(MAIN, slot, id)));
    assert!(notes.iter().any(|n| n.contains("mono reference")) && notes.iter().any(|n| n.contains("ends at")), "{notes:?}");
    // Listening is refused while a mixdown records, and ends when one is armed.
    send(&mut a, MatchMsg::Listen(MAIN, slot));
    assert!(a.matching.listen.is_some());
    a.arm_session().unwrap();
    assert!(a.matching.listen.is_none() && said(&a).contains("mixdown"), "{}", said(&a));
    send(&mut a, MatchMsg::Listen(MAIN, slot));
    assert!(a.matching.listen.is_none() && said(&a).contains("being recorded"), "{}", said(&a));
    a.discard_session("done");
    // On a track of its own it has nothing to listen to.
    mix(&mut a, MixMsg::Tab(Channel::Inst(0)));
    mix(&mut a, MixMsg::AddFx("tg-match".into()));
    let ch = a.tab();
    let on_track = a.studio.effects(ch).iter().find(|f| f.plugin == "tg-match").map(|f| f.slot).unwrap();
    send(&mut a, MatchMsg::Listen(ch, on_track));
    assert!(a.matching.listen.is_none() && said(&a).contains("whole mix"), "{}", said(&a));
}

/// Cancel: a listening is let go of at once; an analysis stops at its next look, and neither
/// leaves anything behind. One thing at a time: a second is refused while one is under way.
#[test]
fn a_cancelled_analysis_or_listening_leaves_nothing() {
    let (mut a, _d, slot) = app();
    let rev = a.studio.engine.revision;
    send(&mut a, MatchMsg::Listen(MAIN, slot));
    assert!(a.matching.busy() && a.sess.tap.armed());
    send(&mut a, MatchMsg::Picked(MAIN, slot, Some(PathBuf::from("x.wav"))));
    assert!(said(&a).contains("already under way") && a.matching.job.is_none());
    send(&mut a, MatchMsg::Cancel);
    assert!(!a.matching.busy() && !a.sess.tap.armed());
    // An analysis that goes on until it is told to stop.
    let place = a.match_place(MAIN, slot);
    let spin = |tell: &mut dyn FnMut(f32) -> bool| {
        while tell(0.5) {
            std::thread::yield_now();
        }
        Err(work::CANCELLED.to_string())
    };
    a.match_spawn(place, Side::Reference, Some("x.wav".into()), false, spin).unwrap();
    a.match_tick();
    assert!(a.matching.busy(), "still going");
    a.view.fx_open = [slot].into();
    let _ = a.view();
    send(&mut a, MatchMsg::Cancel);
    a.match_wait();
    assert!(!a.matching.busy() && a.matching.said.is_none());
    assert_eq!(a.studio.engine.revision, rev);
    // The same from the worker's side: a reference stops at the first look.
    let files = TempDir::new("tangents-match-test");
    let file = wav(&files, "r.wav", &noise(1.0, 48_000, 0.2, 0.3, 1), 48_000);
    assert_eq!(work::reference(&file, &mut |_| false).unwrap_err(), work::CANCELLED);
    let mut seen = Vec::new();
    assert!(
        work::reference(&file, &mut |x| {
            seen.push(x);
            true
        })
        .is_ok()
    );
    assert!(seen.windows(2).all(|w| w[0] <= w[1]) && seen.last() == Some(&1.0), "progress goes up to the end: {seen:?}");
}
