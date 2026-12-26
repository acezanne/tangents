//! Unrolling, end to end: a performance played through the real-time engine (a driven player,
//! block by block) and logged as stage 1 logs it, then unrolled, compared, exported.

use super::super::Tangents;
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use crate::model::project::Store;
use crate::model::sessions::{self as ss, SessionMeta, Summary};
use crate::model::unroll::{self as un, ArrangeMeta};
use serde_json::json;
use soundcraft_engine::model::{AutoParam, ClipContent, Session, TrackId};
use soundcraft_playback::Player;
use soundcraft_time::Range;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const BLOCK: usize = 512;

/// A float stereo WAV of `samples` (interleaved).
fn write_wav(path: &Path, rate: u32, samples: &[f32]) {
    let data = u32::try_from(samples.len() * 4).unwrap();
    let mut b = Vec::with_capacity(44 + samples.len() * 4);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(data + 36).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 8).to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// Every file of a project's folder but its sessions, with its bytes.
fn project_files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(d: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(d).unwrap().filter_map(Result::ok) {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == ss::DIR) {
                continue;
            }
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, &mut out);
    out
}

/// What the performance does at a moment.
enum Act {
    Volume(f32),
    Cutoff(f32),
    Mute(bool),
    Row(usize),
}

/// A recorded performance: the app (its project saved as it was before), the store, the
/// project's and the session's ids, the loop's length and the start step.
struct Played {
    a: Tangents,
    store: Store,
    project: String,
    session: String,
    len: i64,
    _d: crate::tempdir::TempDir,
}

/// Two bars at 120 with a shuffle, a synth line with an off-beat 16th, kicks and snares; then
/// `passes` passes played through the driven player while `script` happens, logged as a session.
fn perform(passes: i64, script: &[(f64, Act)], edited: bool) -> Played {
    let (mut a, d) = super::super::sessions::tests::stored_app();
    let synth = a.studio.synth;
    let drums = a.studio.base_drums;
    a.studio
        .action("setup", |s, k| {
            s.set_bars(k, 2)?;
            for (p, st) in [(60u8, 0i64), (63, 240), (67, 960), (70, 2400), (72, 4080)] {
                s.add_note(k, &crate::model::notes::NoteKey { pitch: p, start: st, length: 200 })?;
            }
            for b in 0..2 {
                s.set_drum_hit(k, 1, b * 3840 + 960, 240, true)?;
                s.set_drum_hit(k, 0, b * 3840 + 1920, 240, true)?;
            }
            s.set_param(k, "cutoff", 1200.0)
        })
        .unwrap();
    a.studio.set_swing(0.5);
    a.projects.meta.swing = 0.5;
    a.projects.save(&mut a.studio).unwrap();
    a.history_sync();
    if let Some(h) = &a.projects.history {
        h.flush();
    }
    let start_step = a.hist.head.clone();
    assert!(start_step.is_some(), "a step to begin on");
    let store = a.projects.store.clone().unwrap();
    let project = a.projects.meta.id.clone();
    let (start, end) = a.studio.loop_range();
    let len = end - start;
    let rate = a.studio.engine.session().sample_rate.hz();
    let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
    player.set_swing(a.studio.swing_arc());
    player.set_note_mutes(a.studio.note_mutes());
    player.play(start, None, Some(Range::new(start, end)));
    let frames = usize::try_from(len * passes).unwrap();
    let mut master = Vec::with_capacity(frames * 2);
    let mut log = vec![
        json!({"kind": "tangents-session-log", "format": 1, "rate": rate, "clock": "master frames"}),
        json!({"f": 0, "ms": 0, "k": "start", "pos": start, "step": start_step, "playing": true}),
    ];
    for t in [synth, drums] {
        log.push(json!({"f": 0, "ms": 0, "k": "mute", "track": t.0, "on": false, "init": true}));
    }
    let mut todo: Vec<(usize, &Act)> = script.iter().map(|(at, act)| (((at * len as f64) as usize / BLOCK) * BLOCK, act)).collect();
    todo.sort_by_key(|t| t.0);
    let mut done = 0usize;
    while done < frames {
        while let Some((at, act)) = todo.first().filter(|t| t.0 <= done).map(|t| (t.0, t.1)) {
            todo.remove(0);
            let key = a.studio.gesture("perform");
            let e = match act {
                Act::Volume(db) => {
                    a.studio.set_volume(&key, Channel::Inst(0), *db).unwrap();
                    let t = Target { track: synth.0, what: What::Volume };
                    json!({"f": at, "k": "move", "target": t, "v": a.target_travel(&t).unwrap()})
                }
                Act::Cutoff(hz) => {
                    a.studio.set_param(&key, "cutoff", *hz).unwrap();
                    let t = Target { track: synth.0, what: What::Param { slot: Slot::Instrument, param: "cutoff".into() } };
                    json!({"f": at, "k": "move", "target": t, "v": a.target_travel(&t).unwrap()})
                }
                Act::Mute(on) => {
                    a.studio.set_mute(&key, drums, *on).unwrap();
                    json!({"f": at, "k": "mute", "track": drums.0, "on": on})
                }
                Act::Row(row) => {
                    let on = a.studio.toggle_row_mute_of(drums, *row);
                    json!({"f": at, "k": "row", "track": drums.0, "row": row, "on": on})
                }
            };
            a.studio.end_gesture();
            player.update_session(a.studio.engine.session_arc());
            log.push(e);
        }
        let n = BLOCK.min(frames - done);
        master.extend(driver.render(n));
        done += n;
    }
    log.push(json!({"f": frames, "k": "end", "frames": frames}));
    let id = crate::model::project::new_id();
    let dir = ss::dir_of(&store.dir(&project)).join(&id);
    let bpm = a.studio.bpm();
    let mut meta = SessionMeta {
        format: ss::FORMAT,
        id: id.clone(),
        project: project.clone(),
        name: "session 1".into(),
        number: 1,
        created: crate::model::project::now(),
        start_step,
        rate,
        frames: frames as u64,
        seconds: frames as f64 / f64::from(rate),
        bars: 0.0,
        bpm,
        beats_per_bar: 4,
        loop_bars: 2,
        passes: passes as u64,
        edited,
        complete: true,
        recovered: false,
        dropped: 0,
        latency_ms: None,
        mastering: None,
        summary: Summary::default(),
    };
    meta.bars = meta.bars_in(meta.frames);
    ss::write(&dir, &meta).unwrap();
    let text: String = log.iter().map(|v| format!("{v}\n")).collect();
    std::fs::write(dir.join(ss::LOG), text).unwrap();
    write_wav(&dir.join(ss::MASTER), rate, &master);
    // The project as it is now (the fader where the performance left it) is saved too: the
    // arrangement must come from the step it began on, not from this.
    a.projects.save(&mut a.studio).unwrap();
    Played { a, store, project, session: id, len, _d: d }
}

fn lane(s: &Session, t: TrackId, p: &AutoParam) -> soundcraft_engine::model::AutomationLane {
    s.track(t).and_then(|t| t.lane(p)).cloned().unwrap_or_else(|| panic!("a {p:?} lane on {t:?}"))
}

#[test]
fn a_performance_unrolls_into_passes_and_lanes_that_sound_as_recorded() {
    let script = [(1.5, Act::Volume(-12.0)), (2.25, Act::Cutoff(400.0)), (2.0, Act::Mute(true)), (2.5, Act::Mute(false)), (3.0, Act::Row(1))];
    let p = perform(4, &script, false);
    let pdir = p.store.dir(&p.project);
    let before = project_files(&pdir);
    let (synth, drums) = (p.a.studio.synth, p.a.studio.base_drums);
    let kick = p.a.studio.drum_map_of(drums).note(0);
    let snare = p.a.studio.drum_map_of(drums).note(1);
    let am = super::super::arrangement::make(&p.store, &p.project, &p.session, &mut |_, _| true).unwrap();
    let sdir = super::super::arrangement::session_dir(&p.store, &p.project, &p.session);
    assert_eq!(project_files(&pdir), before, "the project is not written");
    assert!(!sdir.join("arrangement.part").exists());
    let (arr, meta) = super::super::arrangement::load(&sdir).unwrap();
    assert_eq!(meta, am);
    assert!(am.caveats.is_empty() && am.from_step.is_some(), "{:?}", am.caveats);
    // One clip per pass, on the pass lines.
    for t in [synth, drums] {
        let starts: Vec<i64> = arr.track(t).unwrap().clips().iter().map(|c| c.start).collect();
        assert_eq!(starts, (0..4).map(|k| k * p.len).collect::<Vec<_>>(), "{t:?}");
    }
    // The shuffle baked: the off-beat 16th (tick 240) half a 16th late at 0.5: 300.
    let first = &arr.track(synth).unwrap().clips()[0];
    let ClipContent::Midi { sequence } = &first.content else { panic!("a MIDI clip") };
    let starts: Vec<i64> = sequence.notes.iter().map(|n| n.start).collect();
    assert_eq!(starts, vec![0, 300, 960, 2400, 4140], "only the off-beat 16ths move");
    // The snare row muted from pass 4: its hits are gone there, the kicks stay.
    let pitches = |i: usize| -> Vec<u8> {
        let ClipContent::Midi { sequence } = &arr.track(drums).unwrap().clips()[i].content else { panic!() };
        sequence.notes.iter().map(|n| n.pitch).collect()
    };
    assert!(pitches(2).contains(&snare) && !pitches(3).contains(&snare) && pitches(3).contains(&kick), "{:?}", pitches(3));
    // The fader where it was, then where it went; the cutoff; the mutes.
    let at = |k: f64| (k * p.len as f64) as i64;
    let vol = lane(&arr, synth, &AutoParam::Volume);
    assert!(vol.value_at(at(1.0), 99.0).abs() < 0.01 && (vol.value_at(at(1.8), 0.0) + 12.0).abs() < 0.01, "{:?}", vol.points);
    let cut = lane(&arr, synth, &soundcraft_mix::instrument_param("cutoff"));
    assert!((cut.value_at(at(2.0), 0.0) - 1200.0).abs() < 1.0 && (cut.value_at(at(2.6), 0.0) - 400.0).abs() < 1.0);
    let mute = lane(&arr, drums, &AutoParam::Mute);
    assert_eq!([at(1.0), at(2.1), at(2.6)].map(|f| mute.value_at(f, 0.0)), [0.0, 1.0, 0.0]);
    // It sounds as recorded.
    let c = am.comparison.clone().unwrap();
    eprintln!("comparison: {c:?}");
    // Every 85 ms window within 0.5 dB once the output's own delay (tg-brick's look-ahead) is out.
    assert!(c.matches && c.max_db < 0.5 && c.mean_db < 0.05 && (c.lag_ms - 6.0).abs() < 2.0, "{c:?}");
    // Unrolled again: replaced.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let again = super::super::arrangement::make(&p.store, &p.project, &p.session, &mut |_, _| true).unwrap();
    assert!(again.made > am.made && ArrangeMeta::read(&sdir).unwrap().made == again.made);
    assert_eq!(project_files(&pdir), before);
    // A cancel leaves it as it was.
    let r = super::super::arrangement::make(&p.store, &p.project, &p.session, &mut |f, _| f < 0.5);
    assert!(r.is_err() && ArrangeMeta::read(&sdir).unwrap().made == again.made && !sdir.join("arrangement.part").exists());
    exported(&sdir, &am);
}

/// The zip: the mixdown, a stem per track (sounding, the recording's length), a MIDI file, the
/// master and the README.
fn exported(sdir: &Path, am: &ArrangeMeta) {
    let out = crate::tempdir::TempDir::new("tangents-unroll-zip");
    let zip_path = out.join("s.zip");
    let files = super::super::arrangement::export(sdir, &zip_path, &mut |_, _| true).unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert_eq!(names, files);
    for want in ["mixdown.wav", "stems/01 synth.wav", "stems/02 drums.wav", "master.wav", "README.txt"] {
        assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
    }
    for n in names.iter().filter(|n| n.starts_with("stems/") || *n == "mixdown.wav") {
        let mut f = z.by_name(n).unwrap();
        let path = out.join("x.wav");
        std::io::copy(&mut f, &mut std::fs::File::create(&path).unwrap()).unwrap();
        let (_, s) = un::read_wav(&path).unwrap();
        assert_eq!(s.len() as u64, am.frames * 2, "{n}: the recording's length");
        assert!(s.iter().any(|v| v.abs() > 0.01), "{n} sounds");
    }
    let mid = names.iter().find(|n| n.ends_with(".mid")).expect("a MIDI file");
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name(mid).unwrap(), &mut bytes).unwrap();
    assert_eq!(&bytes[0..4], b"MThd");
    let mut readme = String::new();
    std::io::Read::read_to_string(&mut z.by_name("README.txt").unwrap(), &mut readme).unwrap();
    assert!(readme.contains("tempo: 120") && readme.contains("synth") && readme.contains("stems/02 drums.wav"), "{readme}");
    // A .wav is the mixdown alone.
    let wav = out.join("m.wav");
    super::super::arrangement::export(sdir, &wav, &mut |_, _| true).unwrap();
    assert_eq!(un::read_wav(&wav).unwrap().1.len() as u64, am.frames * 2);
}

#[test]
fn a_session_edited_while_recording_carries_the_caveat_and_the_cli_reads_it() {
    let p = perform(2, &[(0.5, Act::Volume(-6.0))], true);
    let dir = p.store.data().to_path_buf();
    let d = dir.to_string_lossy().into_owned();
    let run = |args: &[&str]| {
        let mut all = vec!["--data-dir", d.as_str(), "--json"];
        all.extend_from_slice(args);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::cli::run(all, &mut out, &mut err);
        assert_eq!(code, 0, "{args:?}: {}", String::from_utf8_lossy(&err));
        serde_json::from_slice::<serde_json::Value>(&out).unwrap()
    };
    let l = run(&["session", "list", &p.project]);
    assert_eq!(l["sessions"][0]["arrangement"], false);
    let u = run(&["session", "unroll", &p.project, "1"]);
    assert!(u["caveats"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().contains("edited while recording")), "{u}");
    let l = run(&["session", "list", &p.project]);
    assert_eq!(l["sessions"][0]["arrangement"], true);
    let c = run(&["session", "compare", &p.project, "session 1"]);
    assert!(c["text"].as_str().unwrap().starts_with("matches") || c["text"].as_str().unwrap().starts_with("differs"));
    let zip = dir.join("out.zip");
    let e = run(&["session", "export", &p.project, &p.session, "--out", &zip.to_string_lossy()]);
    assert!(zip.is_file() && e["files"].as_array().unwrap().len() >= 5, "{e}");
}

/// A session of `passes` passes on `a`'s project as it is (saved, its step the start), nothing
/// moved, its master silent.
fn quiet_session(a: &mut Tangents, passes: i64) -> (Store, String, String, i64) {
    a.projects.save(&mut a.studio).unwrap();
    a.history_sync();
    if let Some(h) = &a.projects.history {
        h.flush();
    }
    let store = a.projects.store.clone().unwrap();
    let project = a.projects.meta.id.clone();
    let (start, end) = a.studio.loop_range();
    let frames = (end - start) * passes;
    let rate = a.studio.engine.session().sample_rate.hz();
    let id = crate::model::project::new_id();
    let dir = ss::dir_of(&store.dir(&project)).join(&id);
    let meta = SessionMeta {
        format: ss::FORMAT,
        id: id.clone(),
        project: project.clone(),
        name: "session 1".into(),
        number: 1,
        created: crate::model::project::now(),
        start_step: a.hist.head.clone(),
        rate,
        frames: frames as u64,
        seconds: frames as f64 / f64::from(rate),
        bars: 0.0,
        bpm: a.studio.bpm(),
        beats_per_bar: 4,
        loop_bars: a.studio.bars(),
        passes: passes as u64,
        edited: false,
        complete: true,
        recovered: false,
        dropped: 0,
        latency_ms: None,
        mastering: None,
        summary: Summary::default(),
    };
    ss::write(&dir, &meta).unwrap();
    std::fs::write(dir.join(ss::LOG), format!("{}\n", json!({"f": 0, "ms": 0, "k": "start", "pos": start, "playing": true}))).unwrap();
    write_wav(&dir.join(ss::MASTER), rate, &vec![0.0; usize::try_from(frames).unwrap() * 2]);
    (store, project, id, end - start)
}

#[test]
fn a_part_longer_than_the_loop_plays_through_in_the_right_clips() {
    let (mut a, _d) = super::super::sessions::tests::stored_app();
    a.studio.action("bars", |s, k| s.set_bars(k, 2)).unwrap();
    let t = super::super::parts::tests::give_part(&mut a, 4);
    let (store, project, id, len) = quiet_session(&mut a, 3);
    let am = super::super::arrangement::make(&store, &project, &id, &mut |_, _| true).unwrap();
    let (arr, _) = super::super::arrangement::load(&super::super::arrangement::session_dir(&store, &project, &id)).unwrap();
    let clips = arr.track(t).unwrap().clips();
    assert_eq!(clips.iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, len, 2 * len]);
    let pitches: Vec<Vec<u8>> = clips
        .iter()
        .map(|c| match &c.content {
            ClipContent::Midi { sequence } => sequence.notes.iter().map(|n| n.pitch).collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(pitches, vec![vec![60, 61], vec![62, 63], vec![60, 61]], "the part's bars 1-2, 3-4, then round again");
    assert!(am.caveats.iter().any(|c| c.contains("start counting")), "{:?}", am.caveats);
}

#[test]
fn a_time_warp_is_baked_as_the_shuffle_is() {
    let (mut a, _d) = super::super::sessions::tests::stored_app();
    let synth = a.studio.synth;
    a.studio
        .action("setup", |s, k| {
            s.set_bars(k, 2)?;
            [0i64, 240, 720].into_iter().try_for_each(|start| s.add_note(k, &crate::model::notes::NoteKey { pitch: 60, start, length: 200 }))
        })
        .unwrap();
    a.studio.set_swing(0.0);
    a.projects.meta.swing = 0.0;
    a.warp_look(synth.0, None, 75.0).unwrap();
    let (store, project, id, len) = quiet_session(&mut a, 2);
    super::super::arrangement::make(&store, &project, &id, &mut |_, _| true).unwrap();
    let (arr, _) = super::super::arrangement::load(&super::super::arrangement::session_dir(&store, &project, &id)).unwrap();
    let clips = arr.track(synth).unwrap().clips();
    assert_eq!(clips.iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, len]);
    let g = a.studio.groove(synth);
    for c in clips {
        let ClipContent::Midi { sequence } = &c.content else { panic!("a MIDI clip") };
        let got: Vec<i64> = sequence.notes.iter().map(|n| n.start).collect();
        assert_eq!(got, vec![0, 360, 840]);
        assert_eq!(got, [0i64, 240, 720].map(|t| g.onset(Some(60), t as f64).round() as i64), "as it plays");
        let end = sequence.notes[1].start + sequence.notes[1].length;
        assert!((end - g.onset(None, 440.0).round() as i64).abs() <= 1, "ends too: {end}");
    }
}

/// A drum row's mute driven by the matrix: its hits left out of the clips where it was on, the
/// other rows' all there.
#[test]
fn an_automated_row_mute_leaves_its_hits_out_of_the_clips() {
    use crate::model::matrix::{Cycle, Source};
    let (mut a, _d) = super::super::sessions::tests::stored_app();
    let drums = a.studio.base_drums;
    a.studio
        .action("setup", |s, k| {
            s.set_bars(k, 2)?;
            (0..8).try_for_each(|b| [0, 1].into_iter().try_for_each(|row| s.set_drum_hit(k, row, b * 960, 240, true).map(drop)))
        })
        .unwrap();
    // Row 0 muted in the second half of each bar, row 1 not at all.
    a.edit_matrix("mute", |m| {
        let id = m.add_curve();
        let at = [(0.0, 0.0), (0.5, 0.0), (0.5001, 1.0), (1.0, 1.0)];
        m.curve_mut(id).unwrap().strokes = vec![crate::model::movement::stroke(&at).unwrap()];
        let row = m.add_row(Source::Curve { id }, vec![Tangents::row_mute_target(drums, 0)]).unwrap();
        m.row_mut(row).unwrap().cycle = Some(Cycle { beats: 4.0, at: 0.0 });
    });
    let (store, project, id, _) = quiet_session(&mut a, 2);
    super::super::arrangement::make(&store, &project, &id, &mut |_, _| true).unwrap();
    let (arr, _) = super::super::arrangement::load(&super::super::arrangement::session_dir(&store, &project, &id)).unwrap();
    let map = a.studio.drum_map_of(drums);
    let clips = arr.track(drums).unwrap().clips();
    assert_eq!(clips.len(), 2);
    for c in clips {
        let ClipContent::Midi { sequence } = &c.content else { panic!("a MIDI clip") };
        let mut kick: Vec<i64> = sequence.notes.iter().filter(|n| n.pitch == map.note(0)).map(|n| n.start / 960).collect();
        kick.sort_unstable();
        assert_eq!(kick, [0, 1, 4, 5]);
        assert_eq!(sequence.notes.iter().filter(|n| n.pitch == map.note(1)).count(), 8);
    }
}
