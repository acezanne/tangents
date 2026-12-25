//! A session's arrangement on disk (see `app::unroll` for how one is made): kept in the
//! session's folder, never in the project.
//!
//! `<project>/Sessions/<id>/` gets:
//! - `arrangement.scraft`: the engine session (its JSON), linear: clips and lanes. Its audio
//!   sources point at the project's own files (`../../Audio Files/…`): nothing is copied.
//! - `arrangement.json` ([`ArrangeMeta`]): from which history step it was made, its tracks, what
//!   is not carried over, the caveats, and how it compares with the recorded master.
//! - `arrangement.wav`: the arrangement bounced (32-bit float), for the comparison and for
//!   listening to it beside the master.
//!
//! Made in a folder of its own (`arrangement.part`) and moved into place when complete, so a
//! cancel or a failure leaves the previous arrangement (if any) as it was. Unrolling again
//! replaces it. It is its own from then on: nothing is ever written back to the project.
//!
//! Edited in its view (see `arrange_doc`), it is written back here ([`save`]); its undo lives
//! with the open view (the engine's own steps): there is no history on disk yet.

use crate::model::project::Store;
use crate::model::sessions as ss;
use crate::model::unroll::{self as un, ArrangeMeta};
use serde_json::{Value, json};
use soundcraft_engine::Engine;
use soundcraft_engine::model::{Session, TrackKind};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PART: &str = "arrangement.part";

/// Told how far a long job is (0…1, and what it does); false: stop.
pub type Progress<'a> = &'a mut dyn FnMut(f32, &str) -> bool;

/// Session `id`'s folder in project `project` of `store`.
pub fn session_dir(store: &Store, project: &str, id: &str) -> PathBuf {
    ss::dir_of(&store.dir(project)).join(id)
}

/// Whether the session in `dir` has an arrangement.
pub fn exists(dir: &Path) -> bool {
    dir.join(un::SESSION_FILE).is_file() && dir.join(un::META_FILE).is_file()
}

/// Its sources' relative paths made relative to a file two folders down (the session's).
fn sources_from_session(s: &mut Session) {
    for src in &mut s.sources {
        if !src.path.is_empty() && !Path::new(&src.path).is_absolute() {
            src.path = format!("../../{}", src.path);
        }
    }
}

/// Unrolls session `id` of project `project` into its arrangement, compares it with the master
/// and keeps it (replacing one made before). `progress` can stop it (nothing changes then).
pub fn make(store: &Store, project: &str, id: &str, progress: Progress<'_>) -> Result<ArrangeMeta, String> {
    let dir = session_dir(store, project, id);
    let meta = ss::read(&dir)?;
    if !meta.complete {
        return Err("that session is still recording".into());
    }
    let text = std::fs::read_to_string(dir.join(ss::LOG)).map_err(|e| format!("{}: {e}", dir.join(ss::LOG).display()))?;
    let events = un::parse(&text);
    if !progress(0.02, "reading the project as it was") {
        return Err("cancelled".into());
    }
    let (a, caveat) = super::unroll::open_snapshot(store, project, meta.start_step.as_deref())?;
    if !progress(0.1, "unrolling") {
        return Err("cancelled".into());
    }
    let (mut arr, mut am) = super::unroll::unroll(&a, &meta, &events);
    drop(a);
    am.caveats.extend(caveat);
    let part = dir.join(PART);
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let r = (|| {
        let session = Arc::new(arr.clone());
        let wav = part.join(un::BOUNCE_FILE);
        bounce(&session, &am, &wav, true, &mut |f, what| progress(0.15 + 0.75 * f, what))?;
        if !progress(0.92, "comparing with the recording") {
            return Err("cancelled".to_string());
        }
        am.comparison = Some(compare(&dir, &meta, &wav)?);
        sources_from_session(&mut arr);
        arr.pool = Default::default();
        let text = soundcraft_engine::model::write_session(&arr, soundcraft_engine::model::MAX_SESSION_BYTES).map_err(|e| e.to_string())?;
        std::fs::write(part.join(un::SESSION_FILE), text).map_err(|e| e.to_string())?;
        am.write(&part)?;
        for f in [un::SESSION_FILE, un::BOUNCE_FILE, un::META_FILE] {
            std::fs::rename(part.join(f), dir.join(f)).map_err(|e| format!("{}: {e}", dir.join(f).display()))?;
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&part);
    r.map(|()| am)
}

/// The arrangement kept in `dir`, its audio read from the project's files.
pub fn load(dir: &Path) -> Result<(Session, ArrangeMeta), String> {
    let meta = ArrangeMeta::read(dir)?;
    let file = dir.join(un::SESSION_FILE);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut s = Session::from_json(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let missing = soundcraft_engine::io::decode_missing_sources(&mut s, &file);
    if let Some(m) = missing.first() {
        crate::applog::line(&format!("arrangement: missing media: {m}"));
    }
    Ok((s, meta))
}

/// Keeps the arrangement `s` (as [`load`] read it and its view edited it) and its description in
/// `dir`: each written beside its file and moved into place.
pub fn save(dir: &Path, s: &Session, meta: &ArrangeMeta) -> Result<(), String> {
    // (Its sources' paths are the file's own already; their audio is the project's.)
    let mut kept = s.clone();
    kept.pool = Default::default();
    let text = soundcraft_engine::model::write_session(&kept, soundcraft_engine::model::MAX_SESSION_BYTES).map_err(|e| e.to_string())?;
    let tmp = dir.join("arrangement.scraft.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, dir.join(un::SESSION_FILE)).map_err(|e| format!("{}: {e}", dir.display()))?;
    meta.write(dir)
}

/// Bounces `s` (the whole recording's length) to `path`: 32-bit float (`float`), else 24-bit.
pub fn bounce(s: &Arc<Session>, meta: &ArrangeMeta, path: &Path, float: bool, progress: Progress<'_>) -> Result<(), String> {
    let grains: serde_json::Map<String, Value> = meta.grains.iter().map(|(t, st, g)| (t.to_string(), json!([st, g]))).collect();
    let p = json!({
        "path": path.to_string_lossy(),
        "start": 0,
        "end": i64::try_from(meta.frames.max(1)).unwrap_or(i64::MAX),
        "format": "wav",
        "bit_depth": if float { "32f" } else { "24" },
        "dither": false,
        "grains": grains,
    });
    let e = Engine::new((**s).clone());
    let mut job = soundcraft_engine::cmd::bounce_job(&e, &p).map_err(|e| e.to_string())?;
    let mut n = 0u32;
    loop {
        let done = job.step(|| {
            n += 1;
            !n.is_multiple_of(64)
        });
        match done.map_err(|e| e.to_string())? {
            Some(_) => return Ok(()),
            None => {
                if !progress(job.progress(), "bouncing the arrangement") {
                    return Err("cancelled".into());
                }
            }
        }
    }
}

/// The recording in `dir`, as it is heard, against the bounce at `got`.
pub fn compare(dir: &Path, session: &ss::SessionMeta, got: &Path) -> Result<un::Comparison, String> {
    let tmp = crate::tempdir::TempDir::new("tangents-compare");
    let (master, _) = ss::heard(dir, session, &tmp.join(ss::MASTER), |_| true)?;
    let (rate, want) = un::read_wav(&master)?;
    let (_, have) = un::read_wav(got)?;
    Ok(un::compare(&want, &have, rate))
}

/// The tracks a stem is made of: every audio, instrument and MIDI track with clips, and every
/// multitrack group with a channel with clips (its stem is the group's sum; its channels have
/// none of their own, see `crate::multitrack`).
pub(super) fn stem_tracks(s: &Session) -> Vec<(soundcraft_engine::model::TrackId, String)> {
    let group_plays = |g: &soundcraft_engine::model::Track| {
        crate::multitrack::members_in(s, g.id).iter().any(|m| s.track(*m).is_some_and(|m| !m.clips().is_empty()))
    };
    s.tracks
        .iter()
        .filter(|t| !crate::multitrack::is_member(t))
        .filter(|t| {
            (matches!(t.kind, TrackKind::Audio | TrackKind::Instrument | TrackKind::Midi) && !t.clips().is_empty())
                || (crate::multitrack::is_group(t) && group_plays(t))
        })
        .map(|t| (t.id, t.name.clone()))
        .collect()
}

fn file_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' }).collect();
    n.trim().to_string()
}

/// README.txt: tempo, key, length, tracks and files.
fn readme(meta: &ArrangeMeta, s: &Session, session: &ss::SessionMeta, files: &[String]) -> String {
    let secs = meta.frames as f64 / f64::from(meta.rate.max(1));
    let mut t = format!(
        "{}\nrecorded with tangents\n\ntempo: {} bpm\nkey: {}\nmeter: {}/4\nlength: {} ({:.1} bars)\nsample rate: {} hz\n\ntracks:\n",
        s.name,
        crate::app::fmt_bpm(meta.bpm),
        meta.key,
        meta.beats_per_bar,
        ss::clock(secs),
        session.bars,
        meta.rate
    );
    for tr in &meta.tracks {
        t.push_str(&format!(
            "  {} ({}, {} clips{})\n",
            tr.name,
            tr.kind,
            tr.clips,
            if tr.lanes.is_empty() { String::new() } else { format!(", lanes: {}", tr.lanes.join(", ")) }
        ));
    }
    t.push_str("\nfiles:\n");
    for f in files {
        t.push_str(&format!("  {f}\n"));
    }
    if !meta.not_carried.is_empty() {
        t.push_str("\nnot carried over from the loop:\n");
        for n in &meta.not_carried {
            t.push_str(&format!("  {n}\n"));
        }
    }
    t
}

/// Exports the arrangement in `dir` to `out`: a `.wav` is the mixdown alone; anything else a zip
/// of the mixdown, a stem per track, one MIDI file of the MIDI tracks, the recorded master and a
/// README. Returns the files written into it.
pub fn export(dir: &Path, out: &Path, progress: Progress<'_>) -> Result<Vec<String>, String> {
    let (s, meta) = load(dir)?;
    let session = ss::read(dir)?;
    let s = Arc::new(s);
    if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) {
        bounce(&s, &meta, out, false, progress)?;
        return Ok(vec![out.to_string_lossy().into_owned()]);
    }
    let tmp = crate::tempdir::TempDir::new("tangents-export");
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let stems = stem_tracks(&s);
    let steps = (stems.len() + 1) as f32;
    let mix = tmp.join("mixdown.wav");
    bounce(&s, &meta, &mix, false, &mut |f, _| progress(f / steps, "bouncing the mixdown"))?;
    files.push(("mixdown.wav".into(), mix));
    for (i, (id, name)) in stems.iter().enumerate() {
        let mut solo = (*s).clone();
        for t in &mut solo.tracks {
            t.mixer.solo = t.id == *id;
        }
        let rel = format!("stems/{:02} {}.wav", i + 1, file_name(name));
        let path = tmp.join(format!("stem{i}.wav"));
        let what = format!("bouncing {name}");
        bounce(&Arc::new(solo), &meta, &path, false, &mut |f, _| progress((i as f32 + 1.0 + f) / steps, &what))?;
        files.push((rel, path));
    }
    let midi_tracks: Vec<_> = s
        .tracks
        .iter()
        .filter(|t| t.clips().iter().any(|c| matches!(c.content, soundcraft_engine::model::ClipContent::Midi { .. })))
        .map(|t| t.id)
        .collect();
    if !midi_tracks.is_empty() {
        let bytes = soundcraft_engine::io::export_midi(&Engine::new((*s).clone()), Some(&midi_tracks)).map_err(|e| e.to_string())?;
        let path = tmp.join("midi.mid");
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        files.push((format!("{}.mid", file_name(&s.name)), path));
    }
    // The recording as it is heard.
    files.push(("master.wav".into(), ss::heard(dir, &session, &tmp.join("master.wav"), |_| true)?.0));
    let mut names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    names.push("README.txt".into());
    let text = readme(&meta, &s, &session, &names);
    write_zip(out, &files, &text)?;
    Ok(names)
}

fn write_zip(out: &Path, files: &[(String, PathBuf)], readme: &str) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", out.display());
    let part = out.with_extension("zip.part");
    let f = std::fs::File::create(&part).map_err(|e| err(&e))?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    for (name, path) in files {
        z.start_file(name.as_str(), opts).map_err(|e| err(&e))?;
        let mut src = std::fs::File::open(path).map_err(|e| err(&e))?;
        std::io::copy(&mut src, &mut z).map_err(|e| err(&e))?;
    }
    z.start_file("README.txt", opts).map_err(|e| err(&e))?;
    z.write_all(readme.as_bytes()).map_err(|e| err(&e))?;
    z.finish().map_err(|e| err(&e))?;
    std::fs::rename(&part, out).map_err(|e| err(&e))
}
