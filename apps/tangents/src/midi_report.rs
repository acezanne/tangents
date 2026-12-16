//! `--midi-report <file> [--import | --bounce]`: what dropping a MIDI file would do, without a window, and
//! the smoke run's MIDI step.
//!
//! The report says what was read (channels with names, note counts and ranges, length, tempo,
//! meter, damage) and what a drop on a new project would do (imported whole, or the dialog and
//! why). With `--import` the whole import is carried out on a new project, headless (timed), and
//! its shapes' notes are checked against the file's note for note; `--bounce` then bounces it: once whole, then a track at a
//! time with the others muted, so every track's level shows it sounds.

use crate::app::midi_drop::{self, Target};
use crate::midi_file::{self, MidiFile};
use crate::model::notes::NoteKey;
use crate::studio::{Res, Studio};
use soundcraft_engine::model::TrackId;
use std::process::ExitCode;

/// Runs the report on `args` (the file, then optionally `--import` or `--bounce`).
pub fn run(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: tangents --midi-report <file.mid> [--import | --bounce]");
        return ExitCode::FAILURE;
    };
    let bounce = args.get(1).map(String::as_str) == Some("--bounce");
    let import = bounce || args.get(1).map(String::as_str) == Some("--import");
    match report(std::path::Path::new(path), import, bounce) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tangents --midi-report: {e}");
            ExitCode::FAILURE
        }
    }
}

fn report(path: &std::path::Path, import: bool, bounce: bool) -> Res<String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !midi_drop::is_midi_path(path) {
        return Err(format!("{name}: not taken as a midi file (by name or by its first bytes)"));
    }
    let f = midi_drop::read_path(path)?;
    let mut out = vec![name.clone()];
    out.extend(describe(&f));
    let mut s = Studio::new()?;
    let tpb = f.own_tpb();
    if f.channels.is_empty() {
        out.push("no notes: nothing to import".into());
        return Ok(out.join("\n"));
    }
    if !f.reasonable(tpb) {
        out.push(format!(
            "dropped on a new project: the dialog opens ({} channels, {} bars; whole without asking takes at most {} and {})",
            f.channels.len(),
            f.bars(tpb),
            midi_file::AUTO_MAX_CHANNELS,
            midi_file::AUTO_MAX_BARS
        ));
        if !import {
            return Ok(out.join("\n"));
        }
        out.push("imported whole all the same:".into());
    } else {
        out.push("dropped on a new project: imported whole, no questions asked".into());
    }
    let plan = midi_drop::auto_plan(&s, &f);
    let names: Vec<(TrackId, String)> = s.engine.session().tracks.iter().map(|t| (t.id, t.name.clone())).collect();
    let name_of = |t: TrackId| names.iter().find(|n| n.0 == t).map_or_else(String::new, |n| n.1.clone());
    for (c, p) in f.channels.iter().zip(plan.parts.iter().skip(plan.parts.len() - f.channels.len())) {
        let to = match p.target {
            Target::Track(t) if c.is_drums() => format!("the drum track \"{}\", its kicks replaced", name_of(t)),
            Target::Track(t) => format!("the synth track \"{}\", renamed \"{}\"", name_of(t), p.name.clone().unwrap_or_default()),
            Target::New => format!("a new instrument track \"{}\"", p.name.clone().unwrap_or_default()),
            Target::NewRoll => format!("a new piano roll track \"{}\"", p.name.clone().unwrap_or_default()),
            Target::Skip => "nowhere".into(),
        };
        out.push(format!("  ch {:>2} {} → {to}", c.channel + 1, c.name));
    }
    if !import {
        return Ok(out.join("\n"));
    }
    let kit = default_kit(&s);
    let t0 = std::time::Instant::now();
    let im = import_shapes(&mut s, &plan, &kit)?;
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (root, mode) = s.key();
    out.push(format!(
        "imported in {ms:.0} ms: {} bars at {} bpm in {} · {}",
        s.bars(),
        s.bpm(),
        crate::model::scales::key_text(root, &mode),
        im.said.join(", ")
    ));
    out.extend(check_notes(&s, &f, &plan, &im)?);
    if bounce {
        out.extend(levels(&mut s)?);
    }
    Ok(out.join("\n"))
}

/// `plan` carried out on `s` as the app does it, one undo step: the engine's changes, then the
/// shapes rendered (the canvas' grid the default one) and their velocities set.
fn import_shapes(s: &mut Studio, plan: &midi_drop::Plan, kit: &str) -> Res<midi_drop::Imported> {
    let tracks = crate::model::settings::Tracks::new();
    let grid = crate::model::grid::Grid::default();
    let now = midi_drop::CanvasNow { shapes: &[], tracks: &tracks, grid, curves: true };
    s.action("midi-import", |s, k| {
        let im = midi_drop::apply(s, k, plan, kit, &now)?;
        midi_drop::render_into(s, k, &im, grid)?;
        Ok(im)
    })
}

/// The kit a new project's drums play, for new drum tracks.
fn default_kit(s: &Studio) -> String {
    s.instrument(s.base_drums).unwrap_or_else(|| crate::model::drums::DRUM_SYNTH.to_string())
}

/// What was read, line by line.
fn describe(f: &MidiFile) -> Vec<String> {
    let tpb = f.own_tpb();
    let mut out = vec![format!(
        "{} channels · {} bars of {} · {} · last note ends at bar {:.2}, end of track at bar {:.2}",
        f.channels.len(),
        f.bars(tpb),
        f.meter.map_or_else(|| "4/4 (none set)".into(), |(n, d)| format!("{n}/{d}")),
        f.bpm.map_or_else(|| "no tempo (120 assumed)".into(), |b| format!("{b} bpm")),
        f.note_end() as f64 / tpb as f64,
        f.eot as f64 / tpb as f64,
    )];
    if f.later_tempos > 0 {
        out.push(format!("the tempo changes {} more times (not followed: notes keep their beats)", f.later_tempos));
    }
    for c in &f.channels {
        let range = c.range().map_or_else(String::new, |(lo, hi)| format!(", {}–{}", soundcraft_midi::note_name(lo), soundcraft_midi::note_name(hi)));
        let chords = c.notes.windows(2).filter(|w| w[0].start == w[1].start).count();
        out.push(format!("  ch {:>2} {:<24} {} notes{range}, {} sharing a start with another", c.channel + 1, c.name, c.notes.len(), chords));
        if c.is_drums() {
            let (hits, folded) = midi_file::drum_hits(&c.notes);
            let rows: Vec<String> = crate::model::drums::ROWS
                .iter()
                .enumerate()
                .map(|(r, n)| (n, hits.iter().filter(|h| h.0 == r).count()))
                .filter(|x| x.1 > 0)
                .map(|(n, k)| format!("{n} {k}"))
                .collect();
            out.push(format!("         {} hits: {}", hits.len(), rows.join(", ")));
            if !folded.is_empty() {
                let words: Vec<String> = folded.iter().map(|(g, r, k)| format!("{g} → {r} ({k})")).collect();
                out.push(format!("         folded: {}", words.join(", ")));
            }
        }
    }
    for w in &f.warnings {
        out.push(format!("damaged: {w}"));
    }
    out
}

/// Every track's notes against the plan's and the file's: the drums' hits as they are, the
/// rendered notes of a melodic track's shapes against the notes the shapes were made for, and
/// those against the file's.
fn check_notes(s: &Studio, f: &MidiFile, plan: &midi_drop::Plan, im: &midi_drop::Imported) -> Res<Vec<String>> {
    let mut out = Vec::new();
    let mut new = s.instruments().into_iter().skip(1);
    let sorted = |mut v: Vec<(NoteKey, u8)>| {
        v.sort_by_key(|(k, v)| (k.start, k.pitch, k.length, *v));
        v
    };
    for (c, p) in f.channels.iter().zip(plan.parts.iter().skip(plan.parts.len() - f.channels.len())) {
        let (clip, inst) = match p.target {
            Target::Track(t) if c.is_drums() => (s.drum_tracks().into_iter().find(|d| d.track == t).ok_or("no drum track")?.clip, None),
            Target::Track(t) => {
                let i = s.instruments().iter().position(|i| i.track == t).ok_or("no synth track")?;
                (s.instruments()[i].clip, Some(i))
            }
            Target::New => {
                let i = new.next().ok_or("a new track is missing")?;
                (i.clip, s.instruments().iter().position(|x| x.clip == i.clip))
            }
            // The automatic plan never makes piano roll tracks.
            Target::Skip | Target::NewRoll => continue,
        };
        let cut = c.notes.iter().zip(&p.notes).filter(|(a, b)| a.length != b.length).count();
        let cut = if cut > 0 { format!(" ({cut} cut at the end)") } else { String::new() };
        if c.is_drums() {
            let got = sorted(s.hand_notes_of(clip));
            let map = s.drum_tracks().into_iter().find(|d| d.clip == clip).map(|d| s.drum_map_of(d.track)).ok_or("no drum map")?;
            let want = sorted(
                midi_file::drum_hits(&p.notes).0.iter().map(|&(r, start, length, v)| (NoteKey { pitch: map.note(r), start, length }, v)).collect(),
            );
            let same = got == want;
            out.push(format!(
                "  ch {:>2}: {} hits on the drum grid, {} in the file{}{cut}",
                c.channel + 1,
                got.len(),
                c.notes.len(),
                if same { ", the same starts, lengths and velocities" } else { ", NOT the same" }
            ));
            if !same {
                return Err(out.join("\n"));
            }
            continue;
        }
        let got = sorted(s.rendered_notes_of(clip));
        let made = sorted(im.shaped.iter().find(|v| v.0 == clip).map(|v| v.1.iter().map(|d| (d.key(), d.velocity())).collect()).unwrap_or_default());
        let drawn_otherwise = im.shaped.iter().find(|v| v.0 == clip).map_or(0, |v| v.1.iter().filter(|d| d.at() != d.key()).count());
        let file = sorted(midi_file::Channel::keyed(&p.notes));
        let shapes = im.shapes.iter().filter(|x| Some(x.inst) == inst).count();
        let track = s.instruments().iter().find(|i| i.clip == clip).map(|i| i.track.0).unwrap_or_default();
        let own = crate::model::settings::of(&im.tracks, track);
        let settings: Vec<String> =
            [own.grid.map(|g| format!("grid {g}")), own.mode.map(|m| crate::model::scales::key_text(own.root.unwrap_or(0), &m))]
                .into_iter()
                .flatten()
                .collect();
        let rendered = got == made;
        let exact = made == file;
        let moved = file.len() - multiset_common(&made, &file);
        out.push(format!(
            "  ch {:>2}: {} shapes{} render {} notes ({} drawn on the grid otherwise), {} in the file{}{cut}",
            c.channel + 1,
            shapes,
            if settings.is_empty() { String::new() } else { format!(" ({})", settings.join(", ")) },
            got.len(),
            drawn_otherwise,
            c.notes.len(),
            match (rendered, exact) {
                (false, _) => ", NOT the notes the shapes were made for".to_string(),
                (true, true) => ", the same starts, pitches, lengths and velocities".to_string(),
                (true, false) => format!(", {moved} of the file's not played (doubled, or on a grid note another took)"),
            }
        ));
        if !rendered {
            return Err(out.join("\n"));
        }
    }
    Ok(out)
}

/// How many of `a` are in `b` (as multisets).
fn multiset_common(a: &[(NoteKey, u8)], b: &[(NoteKey, u8)]) -> usize {
    let mut pool: std::collections::HashMap<(NoteKey, u8), usize> = std::collections::HashMap::new();
    for x in b {
        *pool.entry(*x).or_default() += 1;
    }
    a.iter()
        .filter(|x| match pool.get_mut(x) {
            Some(c) if *c > 0 => {
                *c -= 1;
                true
            }
            _ => false,
        })
        .count()
}

/// The bounce's level, whole and per track (the others muted).
fn levels(s: &mut Studio) -> Res<Vec<String>> {
    let dir = crate::tempdir::TempDir::new("tangents-midi-report");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let wav = dir.join("bounce.wav");
    let level = |s: &mut Studio| -> Res<(f64, f64)> {
        let peak = s.bounce(&wav)?;
        let x = crate::probe::read_wav_left(&wav)?;
        let rms = (x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64).sqrt();
        Ok((peak, 20.0 * rms.max(1e-12).log10()))
    };
    let (peak, rms) = level(s)?;
    let mut out = vec![format!("bounce: peak {peak:.1} dBFS, rms {rms:.1} dBFS")];
    let mut tracks: Vec<TrackId> = s.instruments().iter().map(|i| i.track).collect();
    tracks.extend(s.drum_tracks().iter().map(|d| d.track));
    for &t in &tracks {
        for &o in &tracks {
            s.action("solo", |s, k| s.set_mute(k, o, o != t))?;
        }
        let (peak, rms) = level(s)?;
        let name = s.engine.session().track(t).map(|x| x.name.clone()).unwrap_or_default();
        out.push(format!("  {name:<24} peak {peak:>6.1} dBFS, rms {rms:>6.1} dBFS{}", if peak < -60.0 { "  SILENT" } else { "" }));
    }
    Ok(out)
}

/// The smoke run's step: a two-bar riddim written as a MIDI file in memory, read, imported
/// whole into a new project, its notes checked and bounced.
pub fn smoke() -> Res<String> {
    use soundcraft_midi::{Note, Sequence, Smf, SmfTrack};
    let q = i64::from(soundcraft_midi::PPQ);
    let note = |channel: u8, start: i64, length: i64, pitch: u8, velocity: u8| Note { pitch, velocity, release_velocity: 64, channel, start, length };
    let bass =
        Sequence { notes: vec![note(0, 0, q, 36, 100), note(0, q * 3 / 2, q / 2, 39, 90), note(0, 4 * q, 4 * q, 43, 110)], ..Sequence::default() };
    let skank =
        Sequence { notes: [1, 3, 5, 7].iter().flat_map(|&b| [60u8, 63, 67].map(|p| note(1, b * q, q / 4, p, 80))).collect(), ..Sequence::default() };
    let drums = Sequence {
        notes: vec![note(9, 0, q / 4, 36, 120), note(9, 2 * q, q / 4, 38, 100), note(9, 4 * q, q / 4, 36, 120), note(9, 6 * q, q / 4, 40, 100)],
        ..Sequence::default()
    };
    let smf = Smf {
        format: 1,
        tracks: vec![
            SmfTrack { name: "bass".into(), sequence: bass },
            SmfTrack { name: "skank".into(), sequence: skank },
            SmfTrack { name: "drums".into(), sequence: drums },
        ],
        tempos: vec![(0, 90.0)],
        meters: vec![(0, 4, 4)],
        markers: Vec::new(),
        key_sigs: Vec::new(),
    };
    let bytes = soundcraft_midi::write_smf(&smf).map_err(|e| e.to_string())?;
    let f = midi_file::read(&bytes)?;
    let check = |what: &str, ok: bool| if ok { Ok(()) } else { Err(format!("{what} did not hold")) };
    check("the file reads as 3 channels, 2 bars at 90 bpm", f.channels.len() == 3 && f.bars(f.own_tpb()) == 2 && f.bpm == Some(90.0))?;
    let mut s = Studio::new()?;
    let plan = midi_drop::auto_plan(&s, &f);
    let kit = default_kit(&s);
    let im = import_shapes(&mut s, &plan, &kit)?;
    check("the arrangement took the file's length and tempo", s.bars() == 2 && (s.bpm() - 90.0).abs() < 1e-9)?;
    let lines = check_notes(&s, &f, &plan, &im)?;
    check(&format!("every note came back exactly through the shapes: {}", lines.join(" / ")), lines.iter().all(|l| !l.contains("not played")))?;
    check("the bass and the skank are shapes", im.shapes.len() >= 3 && im.shapes.iter().any(|x| x.inst == 1))?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-midi");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let peak = s.bounce(&dir.join("riddim.wav"))?;
    check(&format!("the import sounds ({peak:.1} dBFS)"), peak > -40.0)?;
    let chords = s.instruments().get(1).map_or(0, |i| s.rendered_notes_of(i.clip).len());
    Ok(format!("midi file: 3 channels → bass, skank ({chords} chord notes from {} shapes), drums; {peak:.1} dBFS", im.shapes.len()))
}
