//! `--smoke` (offline, no window, no audio device) and `--probe` (live, through the audio
//! device): checks that the document edits and the sound work end to end.

use crate::model::notes::NoteKey;
use crate::studio::{Res, Studio};
use soundcraft_engine::model::TrackId;
use soundcraft_playback::{MeterSnapshot, Player};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// Below this peak (dBFS) a bounce counts as silent.
const SILENT_DB: f64 = -90.0;

fn check(what: &str, ok: bool) -> Res<()> {
    if ok { Ok(()) } else { Err(format!("{what} did not hold")) }
}

/// The smoke run's steps; the first failure ends it.
fn smoke_steps() -> Res<String> {
    let mut s = Studio::new()?;
    check("a new project is one bar of four kicks", s.bars() == 1 && s.drum_hits().len() == 4 && s.notes().is_empty())?;
    crate::demo::fill(&mut s)?;
    let notes = s.notes();
    check("the demo notes are in", notes.len() == crate::demo::notes().len())?;
    // Move and resize a note, each one undo step.
    let a = notes[0];
    let moved = NoteKey { pitch: a.pitch + 2, start: a.start + 240, ..a };
    s.action("move", |s, k| s.change_notes(k, &[a], &[moved]))?;
    let resized = NoteKey { length: moved.length + 480, ..moved };
    s.action("resize", |s, k| s.change_notes(k, &[moved], &[resized]))?;
    check("move and resize", s.notes().contains(&resized) && !s.notes().contains(&a))?;
    s.undo()?;
    s.undo()?;
    check("undo of move and resize", s.notes().contains(&a))?;
    s.redo()?;
    check("redo", s.notes().contains(&moved))?;
    // Drum hits on and off.
    let before = s.drum_hits().len();
    s.action("hit", |s, k| s.set_drum_hit(k, 5, 240, 240, true).map(drop))?;
    check("a drum hit goes in", s.drum_hits().len() == before + 1)?;
    s.action("hit", |s, k| s.set_drum_hit(k, 5, 240, 240, false).map(drop))?;
    check("and out", s.drum_hits().len() == before)?;
    // A drum pad's highpass thins the drums; undone, they play bit for bit as before.
    let range = {
        let (start, end) = s.loop_range();
        soundcraft_time::Range::new(start, end)
    };
    let energy = |s: &Studio| -> f64 { soundcraft_mix::render_range(s.engine.session(), range, 1024).iter().flatten().map(|v| f64::from(*v).powi(2)).sum() };
    let open = energy(&s);
    s.action("hp", |s, k| s.set_drum_param(k, "bd_hp", 1.0))?;
    let thin = energy(&s);
    s.undo()?;
    let again = energy(&s);
    check(&format!("a kick's highpass thins the mix ({:.1} dB), undone the same", 10.0 * (thin / open.max(1e-12)).log10()), thin < open && again == open)?;
    // Tempo, meter, bars.
    s.action("tempo", |s, k| s.set_tempo(k, 132.0))?;
    s.action("meter", |s, k| s.set_meter(k, 7, 8))?;
    s.action("bars", |s, k| s.set_bars(k, 3))?;
    check("tempo, meter and bars", (s.bpm() - 132.0).abs() < 1e-9 && s.meter() == (7, 8) && s.bars() == 3)?;
    s.undo()?;
    check("undo of add bar", s.bars() == 2)?;
    s.action("meter", |s, k| s.set_meter(k, 4, 4))?;
    // Save, reopen, compare.
    let dir = crate::tempdir::TempDir::new("tangents-smoke");
    let path = dir.join(crate::model::project::SESSION_FILE);
    s.save(&path)?;
    let o = Studio::open(&path)?;
    let same = o.notes() == s.notes() && o.drum_hits() == s.drum_hits() && o.bars() == s.bars() && o.meter() == s.meter() && o.key() == s.key();
    check("save and reopen", same && (o.bpm() - s.bpm()).abs() < 1e-9)?;
    // Bounce.
    let wav = dir.join("bounce.wav");
    let peak = s.bounce(&wav);
    let _ = std::fs::remove_dir_all(&dir);
    let peak = peak?;
    check(&format!("a non-silent bounce (peak {peak:.1} dBFS)"), peak > SILENT_DB)?;
    Ok(format!(
        "{} notes, {} hits, {} bars at {:.0} bpm in {}/{}, reopened equal, bounce peak {peak:.1} dBFS",
        s.notes().len(),
        s.drum_hits().len(),
        s.bars(),
        s.bpm(),
        s.meter().0,
        s.meter().1
    ))
}

/// Brightness (RMS of the first difference over the RMS) of each `w`-sample window of `x`: it
/// rises as a low-pass filter opens.
fn brightness(x: &[f32], w: usize) -> Vec<f32> {
    x.chunks(w)
        .filter(|c| c.len() == w)
        .map(|c| {
            let rms = (c.iter().map(|v| v * v).sum::<f32>() / w as f32).sqrt();
            let d = (c.windows(2).map(|p| (p[1] - p[0]).powi(2)).sum::<f32>() / w as f32).sqrt();
            if rms > 1e-6 { d / rms } else { 0.0 }
        })
        .collect()
}

/// The automation part of the smoke run: a cutoff ramp across one held note must sweep it
/// (against the same passage without the lane), be one undo step, survive save and reopen, and
/// stay on its beats through a tempo change.
fn smoke_automation() -> Res<String> {
    let mut s = Studio::new()?;
    let held = NoteKey { pitch: 48, start: 0, length: 2 * s.ticks_per_bar() };
    s.action("setup", |s, k| {
        s.set_bars(k, 2)?;
        s.set_mute(k, s.drums, true)?;
        // One plain saw, its filter envelope out of the way, so only the lane moves the filter.
        for (p, v) in [("filter_env_amount", 0.0), ("osc_mix", 0.0), ("osc2_detune", 0.0), ("cutoff", 2000.0)] {
            s.set_param(k, p, v)?;
        }
        s.add_note(k, &held)
    })?;
    let (start, end) = s.loop_range();
    let range = soundcraft_time::Range::new(start, end);
    let w = 24_000;
    let plain = brightness(soundcraft_mix::render_range(s.engine.session(), range, 1024).first().map_or(&[][..], |c| &c[..]), w);
    s.action("lane", |s, k| {
        s.add_point(k, "cutoff", 0, 100.0)?;
        s.add_point(k, "cutoff", held.length, 8000.0).map(drop)
    })?;
    let swept = brightness(soundcraft_mix::render_range(s.engine.session(), range, 1024).first().map_or(&[][..], |c| &c[..]), w);
    let span = |v: &[f32]| v.iter().skip(1).fold((f32::MAX, 0.0f32), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
    let (plo, phi) = span(&plain);
    check(&format!("the plain note keeps its timbre ({plo:.3}..{phi:.3})"), phi < plo * 1.2)?;
    let rising = swept.windows(2).skip(1).all(|p| p[1] > p[0]);
    let (first, last) = (swept.get(1).copied().unwrap_or(0.0), swept.last().copied().unwrap_or(0.0));
    check(&format!("the cutoff lane sweeps the held note ({first:.3} -> {last:.3})"), rising && last > first * 1.5)?;
    let lane = s.lane_points(s.synth, "cutoff");
    s.undo()?;
    check("undo removes the lane in one step", s.lane_points(s.synth, "cutoff").is_empty())?;
    s.redo()?;
    check("redo brings it back", s.lane_points(s.synth, "cutoff") == lane)?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-lane");
    let path = dir.join(crate::model::project::SESSION_FILE);
    s.save(&path)?;
    let o = Studio::open(&path);
    let wav = dir.join("lane.wav");
    let peak = s.bounce(&wav);
    let _ = std::fs::remove_dir_all(&dir);
    let o = o?;
    check("the lane reopens equal", o.lane_points(o.synth, "cutoff") == lane && o.automated(o.synth) == vec!["cutoff".to_string()])?;
    let peak = peak?;
    check(&format!("a non-silent bounce with the lane (peak {peak:.1} dBFS)"), peak > SILENT_DB)?;
    s.action("tempo", |s, k| s.set_tempo(k, 100.0))?;
    let ticks: Vec<i64> = s.lane_points(s.synth, "cutoff").iter().map(|p| p.ticks).collect();
    check(&format!("a tempo change keeps the points on their beats ({ticks:?})"), ticks == lane.iter().map(|p| p.ticks).collect::<Vec<_>>())?;
    Ok(format!("cutoff lane brightness {first:.3} -> {last:.3} (plain {plo:.3}..{phi:.3}), undo/redo, reopen, tempo ok"))
}

/// Drum row mutes: a muted kick leaves a kick-only bounce silent while its hits stay in the
/// document (and no undo step is made), unmuting brings it back, other rows still sound with the
/// kick muted, and the mutes survive save and reopen of the project. For each built-in kit.
/// A piano roll instrument: a track of its own, not one of the canvas', whose drawn notes sound
/// in the bounce (the kicks muted, so only it plays); removed by undo.
fn smoke_rolls() -> Res<String> {
    let dir = crate::tempdir::TempDir::new("tangents-smoke-rolls");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let wav = dir.join("rolls.wav");
    let mut s = Studio::new()?;
    s.toggle_row_mute(0);
    let silent = s.bounce(&wav)?;
    let canvas = s.instruments().len();
    let t = s.action("roll", |s, k| s.add_roll_track(k, None))?;
    s.rolls.push(t);
    let clip = s.roll_tracks().first().ok_or("no piano roll instrument")?.clip;
    let notes: Vec<(NoteKey, u8)> = [48u8, 52, 55].iter().map(|&p| (NoteKey { pitch: p, start: 0, length: 960 }, 90)).collect();
    s.action("notes", |s, k| s.add_hand_notes(k, clip, &notes))?;
    let on = s.bounce(&wav)?;
    check(
        &format!("a piano roll instrument sounds alone ({silent:.1} -> {on:.1} dBFS) and is not a canvas instrument"),
        silent <= SILENT_DB && on > SILENT_DB && s.instruments().len() == canvas,
    )?;
    // A take as the record pass gives it: a key held by the pedal past its release, round a loop.
    let bar = s.samples_at(s.ticks_per_bar());
    let rec = |at: i64, status: u8, data1: u8, data2: u8| soundcraft_playback::midi::RecordedMidi { at, port: 0, status, data1, data2 };
    let played =
        [rec(0, 0x90, 60, 100), rec(bar / 8, 0xB0, 64, 127), rec(bar / 4, 0x80, 60, 0), rec(bar / 2, 0xB0, 64, 0), rec(bar * 3 / 4, 0x90, 62, 90)];
    let events = crate::midi_rec::sustained(&crate::midi_rec::pick(&played, 5, 0, |_| true));
    let range = soundcraft_time::Range::new(0, s.loop_range().1);
    let seq = soundcraft_engine::io::midi_take_notes(
        s.engine.session(),
        range,
        soundcraft_engine::io::MidiPass::Loop { stopped: Some(bar + bar / 4), marked: true },
        &events,
        &["keys".to_string()],
    );
    let lengths: Vec<i64> = seq.notes.iter().map(|n| n.length).collect();
    check(
        &format!("a recorded take reads as its notes, the pedal's length kept ({lengths:?})"),
        seq.notes.len() == 2 && lengths.first() == Some(&(s.ticks_per_bar() / 2)) && seq.ctrls.is_empty(),
    )?;
    s.undo()?;
    s.undo()?;
    s.rolls.retain(|r| *r != t);
    check("undo takes the piano roll instrument away", s.engine.session().track(t).is_none())?;
    Ok(format!("piano roll: a chord sounds alone ({on:.1} dBFS), not on the canvas, undone"))
}

fn smoke_row_mutes() -> Res<String> {
    let mut out = Vec::new();
    let dir = crate::tempdir::TempDir::new("tangents-smoke-mutes");
    let r = (|| -> Res<()> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for kit in [crate::model::drums::DRUM_SAMPLER, crate::model::drums::DRUM_SYNTH] {
            // A new project is one bar of kicks and nothing else.
            let mut s = Studio::new()?;
            if s.instrument(s.drums).as_deref() != Some(kit) {
                s.action("kit", |s, k| s.set_drum_instrument(k, kit))?;
            }
            let undo_before = s.engine.can_undo();
            let wav = dir.join(format!("{kit}.wav"));
            let on = s.bounce(&wav)?;
            s.toggle_row_mute(0);
            let off = s.bounce(&wav)?;
            check(
                &format!("{kit}: muting the kick leaves the hits and makes no undo step"),
                s.drum_hits().len() == 4 && s.engine.can_undo() == undo_before,
            )?;
            s.toggle_row_mute(0);
            let back = s.bounce(&wav)?;
            check(
                &format!("{kit}: a kick-only bounce sounds ({on:.1} dBFS), muted is silent ({off:.1}), unmuted again sounds ({back:.1})"),
                on > SILENT_DB && off <= SILENT_DB && (back - on).abs() < 0.5,
            )?;
            // Other rows still sound with the kick muted.
            s.toggle_row_mute(0);
            s.action("hats", |s, k| {
                for i in 0..4 {
                    s.set_drum_hit(k, 7, i * 960 + 480, 240, true)?;
                }
                Ok(())
            })?;
            let hats = s.bounce(&wav)?;
            check(&format!("{kit}: the hats sound with the kick muted ({hats:.1} dBFS)"), hats > SILENT_DB)?;
            // Saved with the project, restored on load.
            let store = crate::model::project::Store::new(dir.join(kit));
            let meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), crate::model::project::now());
            let id = meta.id.clone();
            let mut p = crate::app::Projects::new(Some(store.clone()), meta, s.engine.revision);
            p.note_row_mutes(&s);
            p.save(&mut s)?;
            let (mut o, m) = crate::app::Projects::load(&store, &id)?;
            check(
                &format!("{kit}: the mutes reopen ({:?})", m.muted_rows),
                o.row_mutes() == s.row_mutes() && o.muted_pitches() == s.muted_pitches(),
            )?;
            let reopened = o.bounce(&wav)?;
            check(
                &format!("{kit}: the reopened project bounces with the kick muted ({reopened:.1} vs {hats:.1} dBFS)"),
                (reopened - hats).abs() < 0.5,
            )?;
            out.push(format!("{kit}: kick {on:.1} / muted {off:.1} / back {back:.1} dBFS, hats with kick muted {hats:.1}"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r.map(|()| format!("row mutes: {}, reopened equal", out.join("; ")))
}

/// Canvas shapes: the demo's shapes (three instruments) render to notes on the rendered layer,
/// which sound with the hand-drawn layer empty and the drums muted, leave in one undo step and
/// come back on redo, and reopen on their layer.
fn smoke_canvas() -> Res<String> {
    use crate::model::render::{ScaleMap, render};
    let mut s = Studio::new()?;
    s.action("setup", |s, k| {
        s.set_bars(k, 2)?;
        s.set_mute(k, s.drums, true)?;
        s.add_instrument(k)?;
        s.add_instrument(k).map(drop)
    })?;
    let (root, mode) = s.key();
    let notes = render(&crate::demo::shapes(), &ScaleMap::new(root, &mode), crate::model::grid::Steps::per_cycle(16), s.total_ticks());
    let insts = (0..3).filter(|i| notes.iter().any(|n| n.inst == *i)).count();
    check(&format!("the shapes render to notes in three instruments ({} notes)", notes.len()), insts == 3)?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-canvas");
    let wav = dir.join("canvas.wav");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let silent = s.bounce(&wav)?;
    s.action("render", |s, k| {
        s.replace_rendered(k, &notes)?;
        s.set_canvas_mark(k, 1)
    })?;
    let r = (|| -> Res<f64> {
        check("the rendered notes sit on their own layer", s.rendered() == notes && s.notes().is_empty())?;
        let peak = s.bounce(&wav)?;
        check(&format!("rendered notes sound (peak {peak:.1} dBFS, {silent:.1} before)"), peak > SILENT_DB && silent <= SILENT_DB)?;
        s.undo()?;
        check("undo takes the rendered notes in one step", s.rendered().is_empty() && s.canvas_mark() == 0)?;
        s.redo()?;
        let path = dir.join(crate::model::project::SESSION_FILE);
        s.save(&path)?;
        let o = Studio::open(&path)?;
        check("the rendered layer reopens", o.rendered() == notes && o.notes().is_empty() && o.canvas_mark() == 1)?;
        Ok(peak)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let peak = r?;
    Ok(format!("canvas: {} rendered notes in 3 instruments, bounce {peak:.1} dBFS, undo/redo, reopen ok", notes.len()))
}

/// The first sample of `s` above silence, rendered offline (the bounce's path) with `swing`.
fn onset(s: &Studio, swing: f32) -> Option<usize> {
    let (start, end) = s.loop_range();
    let session = s.engine.session();
    let mut r = soundcraft_mix::RangeRender::new(session, None, soundcraft_time::Range::new(start, end), 512);
    r.set_swing(Some(std::sync::Arc::new(soundcraft_mix::Swing::new(swing))));
    let mut at = 0;
    while let Some((block, n)) = r.next_block(session) {
        if let Some(i) = (0..n).find(|i| block.iter().any(|c| c.get(*i).is_some_and(|x| x.abs() > 1e-4))) {
            return Some(at + i);
        }
        at += n;
    }
    None
}

/// The shuffle: a hat and then a synth note on the second 16th sound half a 16th later at full
/// shuffle (a quarter at half), the notes staying on the grid; a swung bounce differs from a
/// straight one; the amount survives a save.
fn smoke_swing() -> Res<String> {
    let mut s = Studio::new()?;
    let sixteenth = soundcraft_time::TICKS_PER_QUARTER / 4;
    s.action("setup", |s, k| {
        for i in 0..4 {
            s.set_drum_hit(k, 0, i * 4 * sixteenth, sixteenth, false)?;
        }
        s.set_drum_hit(k, 7, sixteenth, sixteenth, true).map(drop)
    })?;
    let rate = s.engine.session().sample_rate.as_f64();
    // Half a 16th at this tempo, in samples.
    let half = (rate * 60.0 / s.bpm() / 8.0).round() as i64;
    let mut out = Vec::new();
    for what in ["hat", "synth note"] {
        if what == "synth note" {
            let note = NoteKey { pitch: 60, start: sixteenth, length: sixteenth };
            s.action("note", |s, k| {
                s.set_drum_hit(k, 7, sixteenth, sixteenth, false)?;
                s.add_note(k, &note)
            })?;
        }
        let at = |swing| onset(&s, swing).map_or(-1, |i| i as i64);
        let (straight, half_way, full) = (at(0.0), at(0.5), at(1.0));
        check(
            &format!("{what}: on the second 16th at {straight}, {half_way} at 50 % shuffle, {full} at 100 % ({half} samples later)"),
            straight > 0 && (full - straight - half).abs() <= 1 && (half_way - straight - half / 2).abs() <= 1,
        )?;
        out.push(format!("{what} {straight} -> {full}"));
    }
    check("the notes stay on the grid", s.notes().iter().all(|n| n.start % sixteenth == 0))?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-swing");
    let r = (|| -> Res<()> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let (a, b) = (dir.join("straight.wav"), dir.join("swung.wav"));
        s.bounce(&a)?;
        s.set_swing(1.0);
        s.bounce(&b)?;
        let read = |p: &std::path::Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let (a, b) = (read(&a)?, read(&b)?);
        check("a swung bounce differs from a straight one, at the same length", a.len() == b.len() && a != b)?;
        let store = crate::model::project::Store::new(dir.join("store"));
        let meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), crate::model::project::now());
        let id = meta.id.clone();
        let mut p = crate::app::Projects::new(Some(store.clone()), meta, s.engine.revision);
        p.set_swing(s.swing());
        p.save(&mut s)?;
        let (o, _) = crate::app::Projects::load(&store, &id)?;
        check("the shuffle reopens", (o.swing() - 1.0).abs() < 1e-6)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r?;
    Ok(format!("shuffle: {} samples per half 16th; {}; bounce differs; reopens", half, out.join(", ")))
}

/// Cycles: an odd grid renders shapes onto exact 1/7 steps; a drum track's own shuffle changes
/// the bounce (the global one straight); "+" on the bars copies the last bar, doubling the hits.
fn smoke_cycles() -> Res<String> {
    use crate::model::grid::{CYCLE, Grid};
    use crate::model::render::{ScaleMap, render};
    let mut s = Studio::new()?;
    let seven = Grid { den: 7, triplet: false }.steps_in(s.ticks_per_bar());
    let (root, mode) = s.key();
    let notes = render(&crate::demo::shapes(), &ScaleMap::new(root, &mode), seven, s.total_ticks());
    let on_grid = notes.iter().all(|n| (0..=7).any(|k| seven.at(k) == n.key.start));
    check(
        &format!("shapes render onto a 1/7 grid ({} notes, steps of {}..{} ticks)", notes.len(), seven.len(0), seven.len(1)),
        !notes.is_empty() && on_grid && seven.at(7) == CYCLE,
    )?;
    let sixteenth = soundcraft_time::TICKS_PER_QUARTER / 4;
    s.action("hats", |s, k| {
        for i in 0..16 {
            s.set_drum_hit(k, 7, i * sixteenth, sixteenth, true)?;
        }
        Ok(())
    })?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-cycles");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let (a, b) = (dir.join("straight.wav"), dir.join("own.wav"));
        s.bounce(&a)?;
        let drums = s.base_drums;
        s.set_track_swing(drums, Some(1.0));
        s.bounce(&b)?;
        let read = |p: &std::path::Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        check("a drum track's own shuffle changes the bounce, the global one straight", read(&a)? != read(&b)? && s.swing() == 0.0)?;
        s.set_track_swing(drums, None);
        check("back to the global: the bounce is straight again", {
            s.bounce(&b)?;
            read(&a)? == read(&b)?
        })?;
        let hits = s.drum_hits().len();
        s.action("duplicate-bar", |s, k| s.duplicate_last_bar(k).map(drop))?;
        check(&format!("\"+\" copies the last bar: {hits} hits become {}", s.drum_hits().len()), s.bars() == 2 && s.drum_hits().len() == 2 * hits)?;
        s.undo()?;
        check("and its undo is one step", s.bars() == 1 && s.drum_hits().len() == hits)?;
        Ok(format!("cycles: {} notes on 1/7, own shuffle bounces differently, + doubles {hits} hits", notes.len()))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The energy (sum of squares) of each channel of `s` rendered offline (the bounce's path), over
/// the project and then `tail` samples past its end: (left, right, past the end).
fn energy(s: &Studio, tail: i64) -> (f64, f64, f64) {
    let (start, end) = s.loop_range();
    let session = s.engine.session();
    let mut r = soundcraft_mix::RangeRender::new(session, None, soundcraft_time::Range::new(start, end + tail), 512);
    let (mut l, mut rr, mut after, mut at) = (0.0, 0.0, 0.0, 0i64);
    while let Some((block, n)) = r.next_block(session) {
        for i in 0..n {
            let x = |c: usize| block.get(c).and_then(|ch| ch.get(i)).map_or(0.0, |v| f64::from(*v));
            let (a, b) = (x(0), x(1));
            if at + i as i64 >= end - start {
                after += a * a + b * b;
            } else {
                l += a * a;
                rr += b * b;
            }
        }
        at += n as i64;
    }
    (l, rr, after)
}

/// The mixer through the panel's paths (the studio calls the panel makes): a track's volume, pan
/// and mute change the bounce; an effect added changes it and removed restores it; the main
/// output's fader turns everything down; a send to aux 1 with a reverb in it leaves a tail past
/// the end, and an aux without an effect adds nothing.
fn smoke_mixer() -> Res<String> {
    use crate::model::mix::Channel;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-mixer");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let wav = dir.join("mix.wav");
        // A new project: a bar of kicks on the drums.
        let mut s = Studio::new()?;
        let ch = Channel::Drums;
        let full = s.bounce(&wav)?;
        s.action("volume", |s, k| s.set_volume(k, ch, -12.0))?;
        let quieter = s.bounce(&wav)?;
        check(
            &format!("the drums' fader at -12 db lowers the bounce by 12 db ({full:.1} -> {quieter:.1} dBFS)"),
            (full - quieter - 12.0).abs() < 0.6,
        )?;
        s.undo()?;
        let (l0, r0, _) = energy(&s, 0);
        s.action("pan", |s, k| s.set_pan(k, ch, -1.0))?;
        let (l1, r1, _) = energy(&s, 0);
        check(
            &format!("panned hard left, the right channel empties ({r0:.2} -> {r1:.4}), the left keeps sounding ({l1:.2})"),
            r1 < r0 * 0.01 && l1 > l0 * 0.5,
        )?;
        s.undo()?;
        let drums = s.drums;
        s.action("mute", |s, k| s.set_mute(k, drums, true))?;
        let muted = s.bounce(&wav)?;
        check(&format!("the drums muted: a silent bounce ({muted:.1} dBFS)"), muted <= SILENT_DB)?;
        s.undo()?;
        s.action("main", |s, k| s.set_volume(k, Channel::Main, -6.0))?;
        let main = s.bounce(&wav)?;
        check(&format!("the main fader at -6 db ({full:.1} -> {main:.1} dBFS)"), (full - main - 6.0).abs() < 0.6)?;
        s.undo()?;
        let read = |p: &std::path::Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        s.bounce(&wav)?;
        let dry = read(&wav)?;
        let slot = s.action("fx", |s, k| s.add_effect(k, ch, "saturator"))?;
        s.action("drive", |s, k| s.set_fx_param(k, ch, slot, "drive", 30.0).or(Ok(())))?;
        s.bounce(&wav)?;
        let wet = read(&wav)?;
        s.action("fx", |s, k| s.remove_effect(k, ch, slot))?;
        s.bounce(&wav)?;
        let back = read(&wav)?;
        check("an effect on the drums changes the bounce; removed, it is as before", wet != dry && back == dry)?;
        // Aux 1: a send alone adds nothing (the aux is empty); with a reverb in it, a tail.
        let tail = i64::from(s.engine.session().sample_rate.as_f64() as i32);
        let (_, _, before) = energy(&s, tail);
        s.action("send", |s, k| s.set_send(k, ch, 0, -6.0))?;
        let (_, _, empty) = energy(&s, tail);
        check(&format!("a send to an empty aux adds nothing ({before:.4} -> {empty:.4})"), (empty - before).abs() < 1e-6)?;
        s.action("aux", |s, k| s.set_aux_effect(k, 0, "plate_reverb"))?;
        let (_, _, verb) = energy(&s, tail);
        s.bounce(&wav)?;
        let sent = read(&wav)?;
        check(
            &format!("a send to aux 1 with a plate reverb rings past the end ({before:.4} -> {verb:.4}) and changes the bounce"),
            verb > before * 2.0 + 1e-3 && sent != dry,
        )?;
        s.action("send", |s, k| s.set_send(k, ch, 0, crate::model::mix::DB_OFF))?;
        let (_, _, unsent) = energy(&s, tail);
        check(&format!("the send off: no tail again ({unsent:.4})"), (unsent - before).abs() < 1e-3)?;
        Ok(format!(
            "mixer: drums {full:.1} -> {quieter:.1} dBFS at -12 db, pan left empties the right, mute silent, main -6 db {main:.1}, saturator changes and goes, aux 1 reverb tail {before:.3} -> {verb:.3}"
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// tg-duck on the demo's synth, ducked by the drums' kick (its default source), the drums
/// muted so the synth is heard alone: a dip at each kick, back by the off-beat.
fn smoke_duck() -> Res<String> {
    use crate::model::mix::Channel;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    let drums = s.base_drums;
    s.action("mute", |s, k| s.set_mute(k, drums, true))?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let dry = soundcraft_mix::render_range(s.engine.session(), range, 1024);
    let ch = Channel::Inst(0);
    s.action("fx", |s, k| {
        let slot = s.add_effect(k, ch, "tg-duck")?;
        s.store_defaults(k, ch, slot)
    })?;
    let wet = soundcraft_mix::render_range(s.engine.session(), range, 1024);
    let rate = s.engine.session().sample_rate.as_f64();
    let beat = rate * 60.0 / 124.0;
    let ms = |x: f64| (x * rate / 1000.0) as usize;
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    let ratio = |from: usize, to: usize| {
        let (d, w) = (rms(&dry[0][from..to]), rms(&wet[0][from..to]));
        (d > 1e-3).then(|| 20.0 * (w / d).log10())
    };
    let (mut dips, mut backs) = (Vec::new(), Vec::new());
    for k in 0..8 {
        let at = (k as f64 * beat) as usize;
        dips.extend(ratio(at + ms(1.5), at + ms(6.0)));
        let off = at + (beat / 2.0) as usize;
        backs.extend(ratio(off - ms(5.0), off));
    }
    let deepest = dips.iter().fold(0.0f32, |m, v| m.min(*v));
    let shallowest = dips.iter().fold(-100.0f32, |m, v| m.max(*v));
    let back = backs.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    check(
        &format!(
            "tg-duck dips the synth at each kick ({} kicks, {shallowest:.1} .. {deepest:.1} db) and it is back by the off-beat (within {back:.2} db)",
            dips.len()
        ),
        dips.len() >= 6 && shallowest < -10.0 && back < 0.5 && !backs.is_empty(),
    )?;
    Ok(format!("tg-duck: {shallowest:.1} db at the kicks, back by the off-beats"))
}

/// tg-brick on main: at amount 0 the bounce is the dry one (delayed, the same peak); pushed, the
/// bounce is louder and peaks under the ceiling.
fn smoke_brick() -> Res<String> {
    use crate::model::mix::Channel;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let measure = |s: &Studio| {
        let x = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let rate = s.engine.session().sample_rate.as_f64() as f32;
        let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate, x.len());
        m.process(&x, x.first().map_or(0, Vec::len));
        let peak = x.iter().flatten().fold(0.0f32, |p, v| p.max(v.abs()));
        (m.integrated_lufs(), soundcraft_dsp::gain_to_db(peak))
    };
    let (dry, dry_peak) = measure(&s);
    let slot = s.action("fx", |s, k| s.add_effect(k, Channel::Main, "tg-brick"))?;
    let (off, off_peak) = measure(&s);
    check(
        &format!("tg-brick at amount 0 is transparent ({dry:.2} -> {off:.2} lufs, {dry_peak:.2} -> {off_peak:.2} dbfs)"),
        (dry - off).abs() < 0.05 && (dry_peak - off_peak).abs() < 0.01,
    )?;
    s.action("brick", |s, k| s.set_fx_param(k, Channel::Main, slot, "amount", 0.8))?;
    let (hot, hot_peak) = measure(&s);
    let ceiling = soundcraft_dsp::plugins::brick::CEILING_DB;
    check(
        &format!("tg-brick pushed is louder ({off:.2} -> {hot:.2} lufs) and under the ceiling ({hot_peak:.2} dbfs)"),
        hot > off + 3.0 && hot_peak <= ceiling + 1e-3,
    )?;
    Ok(format!("tg-brick: transparent at 0 ({off:.1} lufs), {hot:.1} lufs at 0.8 peaking {hot_peak:.2} dbfs"))
}

/// tg-piano on the demo's synth: its samples load, it sounds, autotouch at 100 % plays the
/// notes differently from 0 % at about the same loudness, the same way twice.
fn smoke_piano() -> Res<String> {
    use soundcraft_dsp::plugins::piano::PIANO_ID;
    crate::piano_samples::ensure(true);
    check(
        &format!("tg-piano's samples load ({:?})", crate::piano_samples::status()),
        crate::piano_samples::status() == crate::piano_samples::Status::Ready,
    )?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    s.action("instrument", |s, k| s.set_synth_instrument(k, PIANO_ID))?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let measure = |s: &Studio| {
        let x = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let rate = s.engine.session().sample_rate.as_f64() as f32;
        let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate, x.len());
        m.process(&x, x.first().map_or(0, Vec::len));
        (m.integrated_lufs(), x)
    };
    s.action("p", |s, k| s.set_param(k, "autotouch", 0.0))?;
    let (plain, x0) = measure(&s);
    s.action("p", |s, k| s.set_param(k, "autotouch", 100.0))?;
    let (touched, x1) = measure(&s);
    let (_, again) = measure(&s);
    check(&format!("tg-piano sounds ({plain:.1} lufs)"), plain.is_finite() && plain > -60.0)?;
    check("tg-piano's autotouch plays the notes differently, the same way twice", x1 != x0 && x1 == again)?;
    check(&format!("tg-piano's autotouch keeps the loudness ({plain:.1} -> {touched:.1} lufs)"), (touched - plain).abs() < 3.0)?;
    Ok(format!("tg-piano: {plain:.1} lufs as written, {touched:.1} lufs at autotouch 100 %"))
}

/// What a device at 44.1 kHz hears of tg-piano on the demo (the session at its own rate,
/// resampled by the player) is the mixdown resampled: no click at the player's block edges.
fn smoke_live_rate() -> Res<String> {
    use soundcraft_dsp::plugins::piano::PIANO_ID;
    crate::piano_samples::ensure(true);
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    s.action("instrument", |s, k| s.set_synth_instrument(k, PIANO_ID))?;
    let (a, b) = s.loop_range();
    let mix = soundcraft_mix::render_range(s.engine.session(), soundcraft_time::Range::new(a, b), 512).into_iter().next().unwrap_or_default();
    let peak = mix.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
    let step = s.engine.session().sample_rate.as_f64() / 44_100.0;
    let (player, mut driver) = Player::driven_at(s.engine.session_arc(), 44_100);
    player.play(a, None, None);
    let frames = ((mix.len() as f64 / step) as usize).saturating_sub(8);
    let mut heard = Vec::with_capacity(frames + 1024);
    while heard.len() < frames {
        heard.extend(driver.render(1024).chunks(2).map(|f| f[0]));
    }
    let at = |pos: f64| {
        let i = pos.floor();
        let f = (pos - i) as f32;
        let x = |k: f64| if k < 0.0 { 0.0 } else { mix.get(k as usize).copied().unwrap_or(0.0) };
        let (xm1, x0, x1, x2) = (x(i - 1.0), x(i), x(i + 1.0), x(i + 2.0));
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        (((c3 * f + c2) * f + c1) * f + x0).clamp(-1.0, 1.0)
    };
    // The player reads two session frames behind.
    let worst = (64..frames).map(|n| (heard[n] - at(n as f64 * step - 2.0)).abs()).fold(0.0f32, f32::max) / peak;
    check(&format!("tg-piano heard at 44.1 kHz is its mixdown resampled (off by {worst:.1e} of the peak)"), worst < 1.0e-3)?;
    Ok(format!("live at 44.1 kHz: tg-piano within {worst:.0e} of its mixdown"))
}

/// The piano room's sound (a document of its own, see `app::piano_room::doc`): a key struck on
/// each instrument the room can choose sounds (tg-noise at a level heard); with the hd samples
/// installed they load, and a key struck on tg-piano with hd on plays them (their size and load
/// time said).
fn smoke_room() -> Res<String> {
    use crate::app::piano_room::sound::RoomSound;
    use soundcraft_dsp::plugins::{mid::MID_ID, noise::NOISE_ID, piano::{HD_PARAM, PIANO_ID}};
    crate::piano_samples::ensure(true);
    crate::gm_bank::ensure(true);
    let peak_with = |plugin: &str, set: &[(&str, f32)]| -> Res<f32> {
        let mut s = Studio::new()?;
        s.action("instrument", |s, k| s.set_synth_instrument(k, plugin))?;
        for (id, v) in set {
            s.action("param", |s, k| s.set_param(k, id, *v))?;
        }
        let (player, d) = Player::driven(s.engine.session_arc());
        player.set_live_targets(s.live_targets());
        let mut r = RoomSound::new(&player, s.audition_channel(s.synth), Some(d));
        let mut d = r.driver.take().ok_or_else(|| "no driver".to_string())?;
        let _ = d.render(512);
        r.down(60, 100);
        let mut peak = 0.0f32;
        for _ in 0..40 {
            peak = d.render(512).iter().fold(peak, |m, x| m.max(x.abs()));
        }
        r.up(60);
        Ok(peak)
    };
    let peak_of = |hd: bool| peak_with(PIANO_ID, &[(HD_PARAM, if hd { 1.0 } else { 0.0 })]);
    let synth = peak_with(crate::studio::SYNTH, &[])?;
    let mid = peak_with(MID_ID, &[])?;
    let noise = peak_with(NOISE_ID, &[("level", 0.8)])?;
    for (name, p) in [("tg-synth", synth), ("tg-mid", mid), ("tg-noise", noise)] {
        check(&format!("the piano room on {name} sounds offline (peak {p:.3})"), p > 0.01)?;
    }
    let others = format!("tg-synth {synth:.2}, tg-mid {mid:.2}, tg-noise {noise:.2}");
    let std = peak_of(false)?;
    check(&format!("the piano room's piano sounds offline (peak {std:.3})"), std > 0.01)?;
    if crate::piano_hd::installed().is_none() {
        return Ok(format!("piano room: tg-piano sounds (peak {std:.2}; {others}); hd samples not installed"));
    }
    let t = std::time::Instant::now();
    crate::piano_hd::ensure(true);
    let secs = t.elapsed().as_secs_f32();
    let crate::piano_hd::Status::Ready(bytes) = crate::piano_hd::status() else {
        return Err(format!("the hd samples did not load: {:?}", crate::piano_hd::status()));
    };
    let hd = peak_of(true)?;
    check(&format!("a key struck with hd on sounds (peak {hd:.3})"), hd > 0.01)?;
    Ok(format!("piano room: tg-piano sounds (peak {std:.2}, hd {hd:.2}; {others}); hd samples {} MB in memory, loaded in {secs:.1} s", bytes / 1_000_000))
}

/// tg-mid on the demo's synth: its bank loads, it sounds, its filter pad closed darkens it
/// (quieter), the same way twice.
fn smoke_mid() -> Res<String> {
    use soundcraft_dsp::plugins::mid::MID_ID;
    crate::gm_bank::ensure(true);
    check(&format!("tg-mid's bank loads ({:?})", crate::gm_bank::status()), crate::gm_bank::status() == crate::gm_bank::Status::Ready)?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    s.action("instrument", |s, k| s.set_synth_instrument(k, MID_ID))?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let measure = |s: &Studio| {
        let x = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let rate = s.engine.session().sample_rate.as_f64() as f32;
        let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate, x.len());
        m.process(&x, x.first().map_or(0, Vec::len));
        (m.integrated_lufs(), x)
    };
    let (plain, x0) = measure(&s);
    let (_, again) = measure(&s);
    check(&format!("tg-mid sounds ({plain:.1} lufs)"), plain.is_finite() && plain > -60.0)?;
    check("tg-mid renders the same twice", x0 == again)?;
    s.action("p", |s, k| s.set_param(k, "cutoff", 200.0))?;
    let (dark, _) = measure(&s);
    // The demo's drums play on as they were: the drop is the instrument's share.
    check(&format!("tg-mid's filter pad closed is quieter ({plain:.1} -> {dark:.1} lufs)"), dark < plain - 1.0)?;
    Ok(format!("tg-mid: {plain:.1} lufs on the grand, {dark:.1} lufs filtered at 200 hz"))
}

/// tg-noise on the demo's synth: silent at level 0 (the drums alone), sounding at 0.8, the same
/// way twice, and ducked by the main drums' bass drum (its default key) at pump 1.
fn smoke_noise() -> Res<String> {
    use soundcraft_dsp::plugins::noise::NOISE_ID;
    // Its own output at the default level 0: exactly silent.
    let mut n = soundcraft_dsp::plugins::noise::Noise::new();
    soundcraft_dsp::Plugin::prepare(&mut n, 48_000.0, 512, 2);
    let mut io = vec![vec![0.0f32; 512]; 2];
    for _ in 0..8 {
        soundcraft_dsp::Plugin::process(&mut n, &mut io, 512);
    }
    check("tg-noise at level 0 is silent on its own", io.iter().flatten().all(|v| *v == 0.0))?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    s.action("instrument", |s, k| s.set_synth_instrument(k, NOISE_ID))?;
    check("tg-noise is keyed by the main drums' bass drum", s.param("source") == Some(s.base_drums.0 as f32))?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let measure = |s: &Studio| {
        let x = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let rate = s.engine.session().sample_rate.as_f64() as f32;
        let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate, x.len());
        m.process(&x, x.first().map_or(0, Vec::len));
        (m.integrated_lufs(), x)
    };
    let (silent, x_off) = measure(&s);
    s.action("p", |s, k| s.set_param(k, "level", 0.8))?;
    let (loud, x0) = measure(&s);
    let (_, again) = measure(&s);
    check(&format!("tg-noise sounds ({silent:.1} -> {loud:.1} lufs)"), loud > silent + 0.5)?;
    check("tg-noise renders the same twice", x0 == again && x0 != x_off)?;
    s.action("p", |s, k| s.set_param(k, "pump", 1.0))?;
    let (pumped, _) = measure(&s);
    check(&format!("tg-noise's pump ducks on the kick ({loud:.1} -> {pumped:.1} lufs)"), pumped < loud - 0.3)?;
    Ok(format!("tg-noise: silent alone at level 0; demo main {silent:.1} lufs with it at level 0 (the other tracks), {loud:.1} at level 0.8, {pumped:.1} with pump 1 on the bass drum"))
}

/// tg-space: a file space (a temporary one, two taps) brought in as the app does gives back an
/// impulse at once as its taps; the generated hall rings for seconds; on main of the demo at
/// its default mix the bounce is finite and about as loud.
fn smoke_space() -> Res<String> {
    use crate::model::mix::Channel;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-space");
    let mut taps = vec![0.0f32; 4800];
    taps[0] = 0.8;
    taps[2400] = 0.4;
    crate::recording::write_wav(&dir.join("two taps.wav"), &[taps.clone(), taps], 48_000)?;
    let lib = crate::spaces::Library::scan(None, Some(&dir));
    let e = lib.find("app:two taps.wav").ok_or("the space was not listed")?;
    crate::spaces::load(e)?;
    let impulse = |space: u32, n: usize| -> Res<Vec<f32>> {
        let mut fx = soundcraft_dsp::create("tg-space").ok_or("no tg-space")?;
        fx.set_offline(true);
        fx.set_param("space", space as f32);
        fx.set_param("mix", 100.0);
        fx.prepare(48_000.0, 512, 2);
        let mut io = vec![vec![0.0f32; n], vec![0.0f32; n]];
        io[0][0] = 1.0;
        io[1][0] = 1.0;
        fx.process(&mut io, n);
        Ok(io.swap_remove(0))
    };
    let y = impulse(e.number(), 4800)?;
    let g = 1.0 / (0.8f32 * 0.8 + 0.4 * 0.4).sqrt();
    check(
        &format!("tg-space gives the file's taps back at once ({:.3} at 0, {:.3} at 50 ms)", y[0], y[2400]),
        (y[0] - 0.8 * g).abs() < 1e-3 && (y[2400] - 0.4 * g).abs() < 1e-3 && y[1..2400].iter().all(|v| v.abs() < 1e-4),
    )?;
    crate::spaces::publish_none(e.number());
    let hall = impulse(soundcraft_dsp::plugins::space::ir::DEFAULT_SPACE, 4 * 48_000)?;
    let ring = |from: f32, to: f32| hall[(from * 48_000.0) as usize..(to * 48_000.0) as usize].iter().map(|v| v * v).sum::<f32>();
    let (early, late) = (ring(0.0, 0.5), ring(2.0, 2.5));
    let drop_db = 10.0 * (early / late.max(1e-30)).log10();
    check(&format!("the hall rings on ({drop_db:.0} db down after 2 s)"), drop_db > 15.0 && drop_db < 80.0)?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let rate = s.engine.session().sample_rate.as_f64() as f32;
    let lufs = |s: &Studio| {
        let x = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate, x.len());
        m.process(&x, x.first().map_or(0, Vec::len));
        (m.integrated_lufs(), x.iter().flatten().all(|v| v.is_finite()))
    };
    let (dry, _) = lufs(&s);
    s.action("fx", |s, k| s.add_effect(k, Channel::Main, "tg-space"))?;
    let (wet, finite) = lufs(&s);
    check(&format!("tg-space on main is finite and about as loud ({dry:.2} -> {wet:.2} lufs)"), finite && (dry - wet).abs() < 3.0)?;
    Ok(format!("tg-space: two taps back at once, the hall {drop_db:.0} db down after 2 s, main {dry:.1} -> {wet:.1} lufs"))
}

/// tg-dub: an impulse comes back at the first head's time; at full intensity the loop sings on
/// by itself, bounded; on main of the demo the bounce is finite.
/// The editing history on disk, in a throwaway folder: steps written, the project "reopened",
/// the first step read back whole, then trimmed to the project as it is.
fn smoke_history() -> Res<String> {
    use crate::history::{History, InUse, Keep};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-history");
    let mut studio = Studio::new()?;
    let meta = crate::model::project::ProjectFile::new("smoke".into(), 1);
    let first = studio.engine.session_arc();
    {
        let h = History::open(&dir);
        let mut parent = Some(h.append(None, "start", Arc::clone(&first), &meta, 0));
        for bars in 2..5 {
            studio.action("bars", |s, k| s.set_bars(k, bars))?;
            parent = Some(h.append(parent, "bars", studio.engine.session_arc(), &meta, 0));
        }
    }
    let h = History::open(&dir);
    let (n, root) = h.read(|t| (t.len(), t.line().first().map(|s| s.id.clone())));
    let root = root.ok_or("no first step")?;
    let back = h.load(&root)?;
    let json = |s: &soundcraft_engine::model::Session| serde_json::to_value(s).map_err(|e| e.to_string());
    if n != 4 || json(&back.session)? != json(&first)? {
        return Err(format!("history: {n} steps, or the first did not read back"));
    }
    let freed = h.trim(Keep::Nothing, InUse::default(), None)?;
    if h.read(|t| t.len()) != 1 || h.load(&root).is_ok() {
        return Err("history: the trim kept too much".into());
    }
    Ok(format!("history: {n} steps read back after reopening, trimmed to 1 ({} freed)", crate::history::size_text(freed.total())))
}

fn smoke_dub() -> Res<String> {
    use crate::model::mix::Channel;
    use soundcraft_dsp::plugins::dub::head_ms;
    let run = |params: &[(&str, f32)], n: usize| -> Res<Vec<f32>> {
        let mut fx = soundcraft_dsp::create("tg-dub").ok_or("no tg-dub")?;
        for (id, v) in params {
            fx.set_param(id, *v);
        }
        fx.prepare(48_000.0, 512, 2);
        let mut out = Vec::with_capacity(n);
        let mut first = true;
        while out.len() < n {
            let mut io = vec![vec![0.0f32; 512], vec![0.0f32; 512]];
            if first {
                for c in &mut io {
                    c[..240].iter_mut().enumerate().for_each(|(i, v)| *v = if i % 2 == 0 { 0.4 } else { -0.4 });
                }
                first = false;
            }
            fx.process(&mut io, 512);
            out.extend_from_slice(&io[0]);
        }
        Ok(out)
    };
    let d1 = (head_ms(0.5) * 48.0) as usize;
    let y = run(&[("mix", 100.0), ("intensity", 0.0), ("wow", 0.0)], 2 * d1)?;
    let before = y[..d1 - 20].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let echo = y[d1..d1 + 260].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    check(&format!("tg-dub repeats at {:.0} ms ({before:.4} before, {echo:.2} then)", head_ms(0.5)), before < 1e-4 && echo > 0.1)?;
    let y = run(&[("mix", 100.0), ("intensity", 1.0), ("mode", 6.0)], 10 * 48_000)?;
    let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let last = &y[9 * 48_000..];
    let rms = (last.iter().map(|v| v * v).sum::<f32>() / last.len() as f32).sqrt();
    check(
        &format!("tg-dub at full intensity sings on ({rms:.3} rms after 9 s), bounded ({peak:.2})"),
        rms > 0.02 && peak < 2.0 && y.iter().all(|v| v.is_finite()),
    )?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    s.action("fx", |s, k| s.add_effect(k, Channel::Main, "tg-dub"))?;
    let (a, b) = s.loop_range();
    let x = soundcraft_mix::render_range(s.engine.session(), soundcraft_time::Range::new(a, b), 1024);
    check("tg-dub on main is finite", x.iter().flatten().all(|v| v.is_finite()))?;
    Ok(format!("tg-dub: repeats at {:.0} ms, sings bounded at full intensity ({peak:.2} peak)", head_ms(0.5)))
}

/// tg-basics' saturation: a 220 Hz sine at -18 dBFS rms passes bit for bit at 0, gains
/// harmonics as it turns up, and comes out about as loud (within 1.5 db).
fn smoke_saturation() -> Res<String> {
    let run = |sat: f32| -> Res<(Vec<f32>, Vec<f32>)> {
        let mut fx = soundcraft_dsp::create("tg-basics").ok_or("no tg-basics")?;
        fx.set_param("saturation", sat);
        fx.prepare(48_000.0, 512, 2);
        let (mut input, mut out) = (Vec::new(), Vec::new());
        for b in 0..94 {
            let mut io = vec![vec![0.0f32; 512]; 2];
            for c in &mut io {
                for (i, v) in c.iter_mut().enumerate() {
                    *v = 0.177 * (std::f32::consts::TAU * 220.0 * (b * 512 + i) as f32 / 48_000.0).sin();
                }
            }
            input.extend_from_slice(&io[0]);
            fx.process(&mut io, 512);
            out.extend_from_slice(&io[0]);
        }
        Ok((input, out))
    };
    let rms = |y: &[f32]| (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
    let rough = |y: &[f32]| {
        let s = &y[y.len() - 24_000..];
        let line = |hz: f32| {
            let (mut c, mut q) = (0.0f32, 0.0f32);
            for (i, v) in s.iter().enumerate() {
                let w = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
                c += v * w.cos();
                q += v * w.sin();
            }
            (c * c + q * q).sqrt()
        };
        (2..10).map(|k| line(220.0 * k as f32).powi(2)).sum::<f32>().sqrt() / line(220.0).max(1e-12)
    };
    let (x, off) = run(0.0)?;
    check("tg-basics' saturation at 0 is bit for bit", x == off)?;
    let (_, warm) = run(0.3)?;
    let (_, heavy) = run(1.0)?;
    let (w, h) = (rough(&warm), rough(&heavy));
    let level = 20.0 * (rms(&heavy[24_000..]) / rms(&x[24_000..])).log10();
    check(&format!("tg-basics' saturation: {:.1}% thd at 0.3, {:.0}% at full, {level:+.1} db", w * 100.0, h * 100.0), w > 0.001 && h > 4.0 * w && level.abs() <= 1.5)?;
    Ok(format!("tg-basics saturation: transparent at 0, {:.1}% thd at 0.3, {:.0}% at full, level {level:+.1} db", w * 100.0, h * 100.0))
}

/// tg-basics on the send path: a second of stereo noise to main with a tg-basics, sent to an
/// aux's bus. The send side's eq (a lowpass) darkens what the aux hears and leaves main bit for
/// bit as it was; after the fader the send follows it, before it the send does not.
fn smoke_send_fx() -> Res<String> {
    use soundcraft_engine::model::{ChannelFormat, Clip, Insert, Route, SendSlot, Session, SourceAudio, SourceId, TrackKind};
    use std::sync::Arc;
    const N: usize = 48_000;
    let noise = |seed: u32| {
        let mut x = seed;
        (0..N)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                0.5 * ((x as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect::<Vec<f32>>()
    };
    let session = |params: &[(&str, f32)], fader: f32| {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Stereo, None);
        s.pool.insert(SourceId(900), Arc::new(SourceAudio::new(craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![noise(1), noise(2)] })));
        let id = s.new_clip_id();
        let bus = s.add_bus("a", ChannelFormat::Stereo);
        let aux = s.add_track(TrackKind::Aux, ChannelFormat::Stereo, Some("a"));
        if let Some(a) = s.track_mut(aux) {
            a.mixer.input = Route::Bus(bus);
            a.mixer.output = Route::None;
        }
        if let Some(tr) = s.track_mut(t) {
            if let Some(pl) = tr.playlist_mut() {
                pl.clips.push(Clip::audio(id, "noise", SourceId(900), 0, 0, N as i64));
            }
            let mut ins = Insert::new("tg-basics");
            ins.params.extend(params.iter().map(|(k, v)| ((*k).to_string(), *v)));
            tr.mixer.inserts[0] = Some(ins);
            let mut snd = SendSlot::new(Route::Bus(bus));
            snd.level_db = 0.0;
            tr.mixer.sends[0] = Some(snd);
            tr.mixer.volume_db = fader;
        }
        (s, bus)
    };
    let range = soundcraft_time::Range::new(0, N as i64);
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    let db = |x: f32| 20.0 * x.max(1e-9).log10();
    let bright = |x: &[f32]| {
        let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
        rms(&d) / rms(x).max(1e-9)
    };
    let (plain, bus) = session(&[], 0.0);
    let (dark, _) = session(&[("send.lowpass", 0.8)], 0.0);
    let (main_a, main_b) = (soundcraft_mix::render_range(&plain, range, 512), soundcraft_mix::render_range(&dark, range, 512));
    check("tg-basics on the send: main bit for bit", main_a == main_b)?;
    let (aux_a, aux_b) = (soundcraft_mix::render_bus(&plain, bus, range, 512), soundcraft_mix::render_bus(&dark, bus, range, 512));
    let (a, b) = (bright(&aux_a[0][4800..]), bright(&aux_b[0][4800..]));
    check(&format!("tg-basics on the send: the aux darker ({a:.2} -> {b:.2})"), b < 0.5 * a)?;
    let level = |params: &[(&str, f32)], fader: f32| {
        let (s, bus) = session(params, fader);
        db(rms(&soundcraft_mix::render_bus(&s, bus, range, 512)[0][4800..]))
    };
    let post = level(&[("send.lowpass", 0.8)], 0.0) - level(&[("send.lowpass", 0.8)], -12.0);
    let pre = level(&[("send.lowpass", 0.8), ("send.pre", 1.0)], 0.0) - level(&[("send.lowpass", 0.8), ("send.pre", 1.0)], -12.0);
    check(&format!("tg-basics on the send: post follows the fader ({post:.1} db), pre does not ({pre:.1} db)"), (post - 12.0).abs() < 0.1 && pre.abs() < 0.01)?;
    Ok(format!(
        "tg-basics on the send: main unchanged ({:.1} dBFS both), aux input brightness {a:.2} -> {b:.2} with the send eq, a -12 db fader: post {:+.1} db, pre {:+.1} db",
        db(rms(&main_a[0])),
        -post,
        -pre
    ))
}

/// tg-stack: a 220 Hz sine through the amp (speaker off) stays near clean with the normal
/// volume low and squares up with both channels full; the input gain pushes it; at trash, a silent input is silent again
/// soon after a note; on main of the demo, with a speaker, it stays finite.
fn smoke_stack() -> Res<String> {
    use crate::model::mix::Channel;
    let run = |params: &[(&str, f32)], secs: f32, tone_secs: f32| -> Res<Vec<f32>> {
        let mut fx = soundcraft_dsp::create("tg-stack").ok_or("no tg-stack")?;
        for (id, v) in params {
            fx.set_param(id, *v);
        }
        fx.prepare(48_000.0, 512, 2);
        let n = (secs * 48_000.0) as usize;
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let at = out.len();
            let mut io = vec![vec![0.0f32; 512]; 2];
            for c in &mut io {
                for (i, v) in c.iter_mut().enumerate() {
                    let t = (at + i) as f32 / 48_000.0;
                    *v = if t < tone_secs { 0.25 * (std::f32::consts::TAU * 220.0 * t).sin() } else { 0.0 };
                }
            }
            fx.process(&mut io, 512);
            out.extend_from_slice(&io[0]);
        }
        Ok(out)
    };
    // Its distortion: the harmonics 2 to 9 over the 220 Hz line, in the last half second (a
    // whole number of cycles).
    let rough = |y: &[f32]| {
        let s = &y[y.len() - 24_000..];
        let line = |hz: f32| {
            let (mut c, mut q) = (0.0f32, 0.0f32);
            for (i, v) in s.iter().enumerate() {
                let w = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
                c += v * w.cos();
                q += v * w.sin();
            }
            (c * c + q * q).sqrt()
        };
        let harmonics = (2..10).map(|k| line(220.0 * k as f32).powi(2)).sum::<f32>().sqrt();
        harmonics / line(220.0).max(1e-12)
    };
    let base = [("cab", 3.0), ("condition", 0.0)];
    let clean = run(&[base[0], base[1], ("normal", 0.3), ("brite", 0.0), ("master", 0.9)], 1.0, 2.0)?;
    let roar = run(&[base[0], base[1], ("normal", 1.0), ("brite", 1.0), ("master", 0.7)], 1.0, 2.0)?;
    let (c, r) = (rough(&clean), rough(&roar));
    let peak = roar.iter().chain(&clean).fold(0.0f32, |m, v| m.max(v.abs()));
    check(
        &format!("tg-stack: clean {:.1}% thd, roaring {:.0}%, bounded ({peak:.2})", c * 100.0, r * 100.0),
        c < 0.03 && r > 0.1 && peak < 4.0 && roar.iter().chain(&clean).all(|v| v.is_finite()),
    )?;
    // The input gain pushes the clean setting (master untouched) into breakup.
    let pushed = rough(&run(&[base[0], base[1], ("normal", 0.3), ("brite", 0.0), ("master", 0.9), ("input", 24.0)], 1.0, 2.0)?);
    check(&format!("tg-stack: input +24 db pushes the clean setting to {:.0}% thd", pushed * 100.0), pushed > 4.0 * c && pushed > 0.05)?;
    let trash = run(&[("condition", 1.0), ("normal", 0.8)], 6.0, 0.5)?;
    let tail = trash[5 * 48_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    check(&format!("tg-stack at trash goes quiet after a note ({tail:e} at 5 s)"), tail == 0.0 && trash.iter().all(|v| v.is_finite()))?;
    // The floor flat out: the gain at 11 into a starved fuzz and a peaky wah, the amp roaring.
    // Bounded while the note plays, and silent again once the amp has gone to sleep.
    let floor = [("gain", 11.0), ("fuzz", 1.0), ("fuzz_stab", 0.1), ("fuzz_drive", 1.0), ("wah", 1.0), ("wah_peak", 1.0), ("wah_boost", 1.0)];
    let wild: Vec<(&str, f32)> = [base[0], base[1], ("normal", 1.0), ("brite", 1.0), ("master", 0.7)].into_iter().chain(floor).collect();
    let wild = run(&wild, 6.0, 0.5)?;
    let (top, tail) = (wild.iter().fold(0.0f32, |m, v| m.max(v.abs())), wild[5 * 48_000..].iter().fold(0.0f32, |m, v| m.max(v.abs())));
    let roar_top = roar.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    check(
        &format!("tg-stack's floor flat out stays bounded ({top:.2}, the amp alone {roar_top:.2}) and goes quiet ({tail:e} at 5 s)"),
        top < 4.0 && top < 1.5 * roar_top && tail == 0.0 && wild.iter().all(|v| v.is_finite()),
    )?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    s.action("fx", |s, k| s.add_effect(k, Channel::Main, "tg-stack"))?;
    let (a, b) = s.loop_range();
    let x = soundcraft_mix::render_range(s.engine.session(), soundcraft_time::Range::new(a, b), 1024);
    check("tg-stack on main is finite", x.iter().flatten().all(|v| v.is_finite()))?;
    Ok(format!("tg-stack: clean {:.1}% thd, roaring {:.0}%, input +24 db {:.0}%, quiet at trash after the note", c * 100.0, r * 100.0, pushed * 100.0))
}

/// tg-tune: a saw sung 40 cents sharp of E3 comes out on E3 (in C major, at the centre), and on
/// main of the demo it keeps the mix's loudness and stays finite.
/// Drum variance on the demo's drums, rendered offline as an export renders it: at intensity 0
/// the drums as written, at 0.8 another groove, the same twice and finite.
fn smoke_variance() -> Res<String> {
    use soundcraft_mix::variance_engine::{Controls, Kit};
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    let t = s.base_drums;
    let map = s.drum_map_of(t);
    let bar = s.ticks_per_bar();
    let kit = Kit {
        bar_ticks: bar,
        bars: s.bars(),
        steps: 16,
        beats: (bar / s.ticks_per_beat().max(1)).max(1),
        notes: std::array::from_fn(|r| map.note(r)),
        usable: (0..crate::model::drums::ROWS.len()).filter(|r| map.sounds(*r)).fold(0, |acc, r| acc | (1 << r)),
        seed: 1,
    };
    let (a, b) = s.loop_range();
    let render = |c: Option<Controls>| {
        let mut r = soundcraft_mix::RangeRender::new(s.engine.session(), None, soundcraft_time::Range::new(a, b), 1024);
        if let Some(c) = c {
            let v = soundcraft_mix::Variance::default();
            v.set(t, Some(&kit));
            v.set_controls(t, c);
            v.set_on(t, true);
            r.set_variance(Some(std::sync::Arc::new(v)));
        }
        let mut out = Vec::new();
        while let Some((x, n)) = r.next_block(s.engine.session()) {
            out.extend_from_slice(x.first().map_or(&[][..], |c| &c[..n]));
        }
        out
    };
    let dry = render(None);
    let zero = render(Some(Controls { intensity: 0.0, predict: 0.5 }));
    let busy = render(Some(Controls { intensity: 0.8, predict: 1.0 }));
    let again = render(Some(Controls { intensity: 0.8, predict: 1.0 }));
    let diff = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    check(&format!("variance at intensity 0 plays the drums as written ({:.1e})", diff(&zero, &dry)), diff(&zero, &dry) < 1e-4)?;
    check(
        "variance at 0.8 plays another groove, the same twice, finite",
        diff(&busy, &dry) > 1e-3 && busy == again && busy.iter().all(|v| v.is_finite()),
    )?;
    Ok(format!("variance: 0 as written, 0.8 differs by {:.2}", diff(&busy, &dry)))
}

fn smoke_tune() -> Res<String> {
    use crate::model::mix::Channel;
    let rate = 48_000.0f32;
    let mut fx = soundcraft_dsp::create("tg-tune").ok_or("no tg-tune")?;
    fx.prepare(rate, 512, 1);
    fx.set_transport(&soundcraft_dsp::Transport { tempo: 120.0, key: Some((0, 0b1010_1011_0101)), ..Default::default() });
    let hz = 440.0 * 2f32.powf((52.4 - 69.0) / 12.0);
    let mut phase = 0.0f32;
    let mut out = Vec::new();
    for _ in 0..(48_000 / 512) {
        let mut io = vec![
            (0..512)
                .map(|_| {
                    phase = (phase + hz / rate).fract();
                    0.3 * (2.0 * phase - 1.0)
                })
                .collect::<Vec<f32>>(),
        ];
        fx.process(&mut io, 512);
        out.extend_from_slice(&io[0]);
    }
    let tail = out.get(out.len() - 4_096..).ok_or("short")?;
    let sung = soundcraft_dsp::pitch_detect::yin(tail, rate, 60.0, 1200.0, 0.15).map_or(0.0, |f| 69.0 + 12.0 * (f / 440.0).log2());
    check(&format!("tg-tune pulls 52.40 to e3 ({sung:.2})"), (sung - 52.0).abs() < 0.05)?;
    let mut s = Studio::new()?;
    crate::demo::fill(&mut s)?;
    let (a, b) = s.loop_range();
    let range = soundcraft_time::Range::new(a, b);
    let lufs = |s: &Studio| {
        let x = soundcraft_mix::render_range(s.engine.session(), range, 1024);
        let mut m = soundcraft_dsp::meter::LoudnessMeter::new(rate, x.len());
        m.process(&x, x.first().map_or(0, Vec::len));
        (m.integrated_lufs(), x.iter().flatten().all(|v| v.is_finite()))
    };
    let (dry, _) = lufs(&s);
    s.action("fx", |s, k| s.add_effect(k, Channel::Main, "tg-tune"))?;
    let (wet, finite) = lufs(&s);
    check(&format!("tg-tune on main keeps the loudness ({dry:.2} -> {wet:.2} lufs) and is finite"), finite && (dry - wet).abs() < 1.5)?;
    Ok(format!("tg-tune: 52.40 sung as {sung:.2}, main {dry:.1} -> {wet:.1} lufs"))
}

/// Several drum tracks: a second one with the other kit and its own hits changes the bounce;
/// its row mutes are its own; removed it is gone from the bounce, an undo brings it back; it
/// reopens with its hits and mutes.
fn smoke_drum_tracks() -> Res<String> {
    use crate::model::drums::{DRUM_SAMPLER, DRUM_SYNTH};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-drums2");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let wav = dir.join("d.wav");
        let read = |p: &std::path::Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let mut s = Studio::new()?;
        let base = s.base_drums;
        let other = if s.instrument(base).as_deref() == Some(DRUM_SAMPLER) { DRUM_SYNTH } else { DRUM_SAMPLER };
        s.bounce(&wav)?;
        let one = read(&wav)?;
        let t = s.action("add", |s, k| s.add_drum_track(k, other))?;
        s.focus_drums(t);
        s.action("hats", |s, k| {
            for i in 0..8 {
                s.set_drum_hit(k, 7, i * 480 + 240, 240, true)?;
            }
            Ok(())
        })?;
        let peak = s.bounce(&wav)?;
        let two = read(&wav)?;
        check(
            &format!("a second drum track ({other}) with hats changes the bounce ({peak:.1} dBFS)"),
            two != one && s.instrument(t).as_deref() == Some(other),
        )?;
        s.toggle_row_mute(7);
        s.bounce(&wav)?;
        check("muting its hats (its own row mute) leaves the default's kicks as they were", read(&wav)? == one)?;
        s.toggle_row_mute(7);
        s.action("rm", |s, k| s.remove_drum_track(k, t))?;
        s.bounce(&wav)?;
        check("removed, the bounce is the default drums alone", read(&wav)? == one && s.drum_tracks().len() == 1)?;
        s.undo()?;
        s.bounce(&wav)?;
        check("an undo brings it back, hits and all", read(&wav)? == two && s.drum_hits_of(t).len() == 8)?;
        s.toggle_row_mute_of(t, 3);
        let store = crate::model::project::Store::new(dir.join("store"));
        let meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), crate::model::project::now());
        let id = meta.id.clone();
        let mut p = crate::app::Projects::new(Some(store.clone()), meta, s.engine.revision);
        p.note_row_mutes(&s);
        p.save(&mut s)?;
        let (mut o, _) = crate::app::Projects::load(&store, &id)?;
        let same = o.drum_tracks() == s.drum_tracks()
            && o.drum_hits_of(t) == s.drum_hits_of(t)
            && o.row_mutes_of(t) == s.row_mutes_of(t)
            && o.instrument(t) == s.instrument(t);
        o.bounce(&wav)?;
        let reopened = read(&wav)?;
        s.bounce(&wav)?;
        check("it reopens equal (tracks, hits, kit, mutes, bounce)", same && reopened == read(&wav)?)?;
        Ok(format!("drum tracks: a second ({other}) changes the bounce, its mutes are its own, remove/undo, reopens equal"))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Audio tracks: a made-up one-bar beat and a longer field recording are dropped in. The beat is
/// a loop over every bar, the recording a one-shot; both are in the bounce; the loop follows a
/// tempo change, the one-shot keeps its speed; mute, remove and undo; the project reopens equal,
/// its files copied into it; without them it still opens, the tracks saying so.
fn smoke_audio() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::model::audio::Mode;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-audio");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let wav = dir.join("bounce.wav");
        let read = |p: &std::path::Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let mut s = Studio::new()?;
        s.action("bars", |s, k| s.set_bars(k, 4))?;
        let rate = s.engine.session().sample_rate.hz();
        let (beat, field) = (dir.join("beat.wav"), dir.join("field.wav"));
        fixtures::write_wav(&beat, &fixtures::beat(s.bar_seconds(), rate, s.bpm()), rate)?;
        fixtures::write_wav(&field, &fixtures::field(9.5, rate), rate)?;
        let l = s.action("drop", |s, k| s.import_audio(k, &beat.to_string_lossy()))?;
        let o = s.action("drop", |s, k| s.import_audio(k, &field.to_string_lossy()))?;
        let (la, oa) = (s.audio_track(l).ok_or("no loop")?, s.audio_track(o).ok_or("no one-shot")?);
        check(
            &format!("a bar of beat is a one-bar loop over the 4 bars ({:?}, {} tiles), 9.5 s of field a one-shot", la.layout.mode, la.clips.len()),
            la.layout.mode == Mode::Loop && la.layout.bars == 1.0 && la.clips.len() == 4 && oa.layout.mode == Mode::OneShot,
        )?;
        check("newest on top", s.audio_tracks().iter().map(|a| a.track).collect::<Vec<_>>() == vec![o, l])?;
        let drums = s.drums;
        s.action("quiet drums", |s, k| s.set_mute(k, drums, true))?;
        let both = s.bounce(&wav)?;
        let with_both = read(&wav)?;
        s.action("m", |s, k| s.set_mute(k, l, true))?;
        let field_only = s.bounce(&wav)?;
        s.action("m", |s, k| s.set_mute(k, o, true))?;
        let none = s.bounce(&wav)?;
        check(
            &format!("both in the bounce ({both:.1} dBFS), the one-shot alone ({field_only:.1}), muted silent ({none:.1})"),
            both > -20.0 && field_only > -40.0 && none <= SILENT_DB && read(&wav)? != with_both,
        )?;
        s.undo()?;
        s.undo()?;
        s.action("tempo", |s, k| s.set_tempo(k, 100.0))?;
        let bar = s.samples_at(s.ticks_per_bar());
        let tile = s.engine.session().track(l).and_then(|t| t.clips().first().cloned()).ok_or("no tile")?;
        let shot = s.engine.session().track(o).and_then(|t| t.clips().first().cloned()).ok_or("no clip")?;
        check(
            &format!("at 100 bpm the loop still fills a bar a tile (stretch {:.3}), the one-shot keeps its speed", tile.stretch),
            (tile.length - bar).abs() <= 1
                && (tile.stretch - 1.2).abs() < 1e-3
                && s.audio_track(l).map(|a| a.clips.len()) == Some(4)
                && shot.stretch == 1.0,
        )?;
        s.action("rm", |s, k| s.remove_audio_track(k, l))?;
        check("removed", s.audio_tracks().len() == 1)?;
        s.undo()?;
        check("an undo brings it back", s.audio_track(l).is_some_and(|a| a.layout.mode == Mode::Loop && a.clips.len() == 4))?;
        let store = crate::model::project::Store::new(dir.join("store"));
        let meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), crate::model::project::now());
        let id = meta.id.clone();
        let mut p = crate::app::Projects::new(Some(store.clone()), meta, s.engine.revision);
        p.save(&mut s)?;
        let (mut back, _) = crate::app::Projects::load(&store, &id)?;
        back.bounce(&wav)?;
        let reopened = read(&wav)?;
        s.bounce(&wav)?;
        check("it reopens equal (tracks, layouts, bounce)", back.audio_tracks() == s.audio_tracks() && reopened == read(&wav)?)?;
        // The copies in the project, not the dropped files, are what it plays: both gone.
        let _ = std::fs::remove_file(&beat);
        let _ = std::fs::remove_file(&field);
        let copies = find_dirs(&dir.join("store"), "Audio Files");
        check(&format!("the files are copied into the project ({} folder)", copies.len()), !copies.is_empty())?;
        let (still, _) = crate::app::Projects::load(&store, &id)?;
        check("with the dropped files gone it still plays its own copies", still.audio_tracks().iter().all(|a| !a.missing))?;
        for c in &copies {
            std::fs::remove_dir_all(c).map_err(|e| format!("{}: {e}", c.display()))?;
        }
        let (gone, _) = crate::app::Projects::load(&store, &id)?;
        let tracks = gone.audio_tracks();
        check(
            "without its audio it opens, the tracks kept and marked missing",
            tracks.len() == 2 && tracks.iter().all(|a| a.missing && !a.clips.is_empty()),
        )?;
        Ok(format!(
            "audio: a one-bar loop and a 9.5 s one-shot, bounced ({both:.1} dBFS), loop follows 100 bpm, remove/undo, reopens equal, copied, missing file tolerated"
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// A one-shot that keeps playing across wraps: a 9.5 s field recording under a two-bar loop. The
/// engine is driven as the player drives it (the loop wrapping, the free clock running on). Off,
/// every pass is the file's first seconds again; on, the audio after the first wrap is not the
/// first pass but the file's later part; at its own end it starts again (repeat) or stays
/// silent (once). The bounce has no free clock: one pass, as before.
fn smoke_keep() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::model::settings::{Keep, TrackSettings, Tracks, put};
    use soundcraft_mix::{FreeRun, MixEngine};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-keep");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        s.action("bars", |s, k| s.set_bars(k, 2))?;
        let drums = s.drums;
        s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
        let rate = s.engine.session().sample_rate.hz();
        let field = dir.join("field.wav");
        fixtures::write_wav(&field, &fixtures::field(9.5, rate), rate)?;
        let t = s.action("drop", |s, k| s.import_audio(k, &field.to_string_lossy()))?;
        let end = s.samples_at(s.total_ticks());
        let len = s.engine.session().track(t).and_then(|x| x.clips().first().map(|c| c.length)).ok_or("no clip")?;
        let session = s.engine.session().clone();
        // `total` samples as the player plays them from 0: wrapping at `end` (or straight on).
        let play = |keep: Option<Keep>, looped: bool, total: usize| -> Vec<f32> {
            const BLOCK: usize = 512;
            let mut tracks = Tracks::new();
            put(&mut tracks, t.0, TrackSettings { keep, ..TrackSettings::default() });
            let free = std::sync::Arc::new(FreeRun::default());
            for (tr, repeat) in crate::app::audio::free_tracks(&s, &tracks) {
                free.set(tr, Some(repeat));
            }
            let mut eng = MixEngine::new(rate as f32, BLOCK);
            eng.free_run = Some(free);
            let mut out = vec![vec![0.0; BLOCK]; 2];
            let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::with_capacity(total));
            while got.len() < total {
                if looped && pos >= end {
                    pos = 0;
                }
                let n = if looped { BLOCK.min((end - pos) as usize) } else { BLOCK };
                eng.free_clock = Some(clock);
                eng.render(&session, pos, n, &mut out);
                got.extend_from_slice(&out[0][..n]);
                pos += n as i64;
                clock += n as i64;
            }
            got
        };
        let total = (len + 2 * end) as usize;
        let straight = play(None, false, total);
        let (e, l, n) = (end as usize, len as usize, rate as usize / 2);
        let same = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        let energy = |a: &[f32]| a.iter().map(|x| x * x).sum::<f32>();
        let off = play(None, true, total);
        check("off: after the wrap the one-shot starts again", same(&off[e..e + n], &off[..n]))?;
        let on = play(Some(Keep::Repeat), true, total);
        check(
            &format!("keep playing: past the first wrap ({:.2} s) it is the file's later part, not its first pass", end as f64 / f64::from(rate)),
            !same(&on[e..e + n], &on[..n]) && same(&on[e..e + n], &straight[e..e + n]) && same(&on[2 * e..2 * e + n], &straight[2 * e..2 * e + n]),
        )?;
        check("repeat: at its own end it begins again", same(&on[l..l + n], &straight[..n]))?;
        let once = play(Some(Keep::Once), true, total);
        check(
            "repeat off: it plays through once, then silent",
            same(&once[e..e + n], &straight[e..e + n]) && energy(&once[l..l + n]) == 0.0 && energy(&straight[..n]) > 0.0,
        )?;
        // Offline (the bounce) there is no free clock: one pass of the arrangement, as before.
        let mut eng = MixEngine::new(rate as f32, 512);
        let free = std::sync::Arc::new(FreeRun::default());
        free.set(t, Some(true));
        eng.free_run = Some(free);
        let mut out = vec![vec![0.0; 512]; 2];
        eng.render(&session, end - 512, 512, &mut out);
        check("without a clock (offline, the bounce) it is the timeline's one pass", same(&out[0], &straight[e - 512..e]))?;
        Ok(format!(
            "keep playing: a 9.5 s one-shot over a {:.1} s loop plays on through wraps, repeats or stays silent at its end",
            end as f64 / f64::from(rate)
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The 90s sampler's time stretch of a one-shot, measured on a 440 Hz test tone: its length,
/// its pitch (unchanged by the stretch, moved by the pitch alone), lines a grain rate apart at a
/// long stretch, the bounce equal to playback, and keep playing through a wrap.
fn smoke_stretch() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::model::settings::{GRAIN_MS, Keep, TrackSettings, Tracks, put};
    use soundcraft_mix::{FreeRun, MixEngine};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-stretch");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        s.action("bars", |s, k| s.set_bars(k, 2))?;
        let drums = s.drums;
        s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
        let rate = s.engine.session().sample_rate.hz();
        let sr = f64::from(rate);
        let tone: Vec<f32> = (0..(0.6 * sr) as usize).map(|i| 0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / sr).sin() as f32).collect();
        let path = dir.join("tone.wav");
        fixtures::write_wav(&path, &tone, rate)?;
        let t = s.action("drop", |s, k| s.import_audio(k, &path.to_string_lossy()))?;
        // 800 %, the default grain: as the stretch fader at the top leaves it.
        let stretch = 8.0;
        let set = TrackSettings { stretch: Some(stretch), ..TrackSettings::default() }.grain_set();
        s.set_grains(set.map(|g| (t, g)));
        let layout = s.audio_track(t).ok_or("no audio track")?.layout;
        s.action("stretch", |s, k| s.lay_out(k, t, layout))?;
        let frames = tone.len() as i64;
        let len = s.engine.session().track(t).and_then(|x| x.clips().first().map(|c| c.length)).ok_or("no clip")?;
        check("stretched 800 %: the clip is eight times the file", len == (frames as f64 * stretch).round() as i64)?;
        let end = s.samples_at(s.total_ticks());
        let grains = s.grains_arc();
        let mut tracks = Tracks::new();
        put(&mut tracks, t.0, TrackSettings { keep: Some(Keep::Repeat), ..TrackSettings::default() });
        let kept = crate::app::audio::free_tracks(&s, &tracks);
        let play = |session: &soundcraft_engine::model::Session, keep: Option<Keep>, looped: bool, total: usize| -> Vec<f32> {
            const BLOCK: usize = 512;
            let free = std::sync::Arc::new(FreeRun::default());
            for (tr, repeat) in kept.iter().filter(|_| keep.is_some()) {
                free.set(*tr, Some(*repeat));
            }
            let mut eng = MixEngine::new(rate as f32, BLOCK);
            eng.free_run = Some(free);
            eng.grains = Some(std::sync::Arc::clone(&grains));
            let mut out = vec![vec![0.0; BLOCK]; 2];
            let (mut pos, mut clock, mut got) = (0i64, 0i64, Vec::with_capacity(total));
            while got.len() < total {
                if looped && pos >= end {
                    pos = 0;
                }
                let n = if looped { BLOCK.min((end - pos) as usize) } else { BLOCK };
                eng.free_clock = Some(clock);
                eng.render(session, pos, n, &mut out);
                got.extend_from_slice(&out[0][..n]);
                pos += n as i64;
                clock += n as i64;
            }
            got.truncate(total);
            got
        };
        let session = s.engine.session().clone();
        let (l, e) = (len as usize, end as usize);
        let straight = play(&session, None, false, l + 4_800);
        let grain = (GRAIN_MS / 1000.0 * sr) as usize;
        let last = straight.iter().rposition(|v| v.abs() > 1e-4).unwrap_or(0);
        check(
            &format!("it sounds to its stretched end ({:.2} s)", len as f64 / sr),
            last < l && last + grain + 100 > l && straight[l..].iter().all(|v| *v == 0.0),
        )?;
        let pitch = pitch_of(&straight[..l - 2 * grain], sr);
        check(&format!("the stretch leaves the pitch alone (440 Hz heard as {pitch:.1})"), (pitch - 440.0).abs() < 2.0)?;
        let rate_hz = 1000.0 / GRAIN_MS;
        let lines = peaks(&straight[rate as usize..2 * rate as usize], sr, (300, 580), 30.0);
        check(
            &format!("lines a grain rate ({rate_hz:.1} Hz) apart: {lines:?}"),
            lines.len() >= 4 && lines.windows(2).all(|w| ((w[1] - w[0]) as f64 - rate_hz).abs() <= 2.0),
        )?;
        let same = |a: &[f32], b: &[f32], tol: f32| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol);
        // The bounce plays what playback plays (24-bit: within a few steps of the file).
        let wav = dir.join("bounce.wav");
        s.bounce(&wav)?;
        let bounced = read_wav_left(&wav)?;
        check("the bounce is the stretched one-shot as played", bounced.len() >= e && same(&bounced[..e], &straight[..e], 1e-4))?;
        // Keep playing: past the wrap the stretch plays on, and repeats at its own (stretched) end.
        let n = rate as usize / 2;
        let on = play(&session, Some(Keep::Repeat), true, l + n);
        check(
            "keep playing: it plays on stretched through the wrap and repeats at its stretched end",
            same(&on[e..e + n.min(l - e)], &straight[e..e + n.min(l - e)], 1e-5) && same(&on[l..l + n], &straight[..n], 1e-5),
        )?;
        // An octave up: as long, an octave higher.
        s.action("pitch", |s, k| s.change_audio(k, t, |l| l.semitones = 12.0))?;
        let up = play(s.engine.session(), None, false, l);
        let len_up = s.engine.session().track(t).and_then(|x| x.clips().first().map(|c| c.length)).ok_or("no clip")?;
        let p_up = pitch_of(&up[..l - 2 * grain], sr);
        check(&format!("pitch +12 with the stretch: as long, an octave up ({p_up:.1} Hz)"), len_up == len && (p_up - 880.0).abs() < 4.0)?;
        Ok(format!(
            "stretch: a 0.6 s tone at 800 % is {:.1} s long, still 440 Hz, buzzing in lines {rate_hz:.1} Hz apart; the bounce matches",
            len as f64 / sr
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// A loop keeping its pitch (see `stretching`): a one-bar 440 Hz loop at 100 bpm bounces at
/// 440 Hz and exactly its bars, plays live as it bounces, and by speed (366.7 Hz) with it off.
/// Transposed keep-pitch loops: a 440 Hz loop moved up a fifth at 100 bpm keeps its bars and
/// sounds 659.3 Hz in a bounce; live, a change scheduled on the free clock lands on its sample
/// (crossfading), and without a schedule the loop plays as it always did.
/// The modulation matrix: a rising curve at half speed on a tone's fader. A bounce plays the
/// first pass (quiet to the middle); an export of two passes plays the curve on into the second
/// (the middle to loud), without a jump at the wrap.
fn smoke_matrix() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::model::matrix;
    use crate::model::shapes::{Anchor, Pt, Shape};
    use soundcraft_mix::{ModConnection, ModParam, ModRange, ModTarget, Modulation};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-matrix");
    let mut s = Studio::new()?;
    s.action("bars", |s, k| s.set_bars(k, 2))?;
    let drums = s.drums;
    s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
    let rate = s.engine.session().sample_rate.hz();
    let end = s.samples_at(s.total_ticks()) as usize;
    let tone: Vec<f32> = (0..end).map(|i| 0.25 * (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(rate)).sin() as f32).collect();
    let path = dir.join("tone.wav");
    fixtures::write_wav(&path, &tone, rate)?;
    let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap_or_default()))?;
    let beats = s.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
    let rise = Shape {
        nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
        tangents: Vec::new(),
        wave: None,
        env: None,
        velocity: None,
        tidy: None,
        ink: None,
        inst: 0,
        anchors: vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(1.0, 1.0))],
        ..Default::default()
    };
    let signal = matrix::curve_signal(&[rise], matrix::points_for(beats));
    let target = ModTarget { track: t, param: ModParam::Volume, range: ModRange::Fader { low: -60.0, high: 0.0 }, rest: None };
    let conn = ModConnection {
        signal: signal.into(),
        ratio: matrix::speed_ratio(2),
        depth: 1.0,
        gain: 1.0,
        targets: vec![soundcraft_mix::ModLink::full(target)],
        live: None,
        driven: None,
        scope: soundcraft_mix::ModScope::default(),
    };
    s.engine.modulation = Some(std::sync::Arc::new(Modulation::new(0, s.total_ticks(), vec![conn])));
    let db = |x: &[f32]| 10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).max(1e-20).log10();
    let wav = dir.join("bounce.wav");
    s.bounce(&wav)?;
    let one = read_wav_left(&wav)?;
    let (head, tail) = (db(&one[..end / 16]), db(&one[end * 15 / 16..end]));
    check(&format!("a bounce: quiet to the middle ({head:.1} → {tail:.1} dB)"), tail - head > 25.0 && tail < db(&tone) - 25.0)?;
    let out = dir.join("export.wav");
    let mut job = s.export_job(&out, 2, 0.0, &[])?;
    while job.step(|| true).map_err(|e| e.to_string())?.is_none() {}
    let two = read_wav_left(&out)?;
    check("the export: two passes", two.len() >= 2 * end)?;
    let (wrap_a, wrap_b, last) = (db(&two[end - end / 32..end]), db(&two[end..end + end / 32]), db(&two[2 * end - end / 16..2 * end]));
    check(
        &format!("the curve goes on across the wrap ({wrap_a:.1} | {wrap_b:.1} dB) to loud ({last:.1} dB)"),
        (wrap_a - wrap_b).abs() < 3.0 && last > db(&tone) - 6.0,
    )?;
    Ok(format!("matrix: {head:.0} → {tail:.0} dB in a pass, on to {last:.0} dB in the second"))
}

/// Automation recording: a hand's movement (made up: the fader pulled down, held, pushed up
/// with a jump) recorded, fitted and thinned into a curve, played as a row on a tone's fader,
/// and the same curve driving a performance slider whose controller row is on the fader (the
/// audio thread's order: curves, performance values, rows). Both bounces follow the hand.
fn smoke_movement() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::model::{matrix, movement as mv};
    use soundcraft_mix::{ModConnection, ModDriver, ModLink, ModParam, ModRange, ModTarget, Modulation, PerfSlot, live_cell};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-movement");
    let mut s = Studio::new()?;
    s.action("bars", |s, k| s.set_bars(k, 2))?;
    let drums = s.drums;
    s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
    let rate = s.engine.session().sample_rate.hz();
    let end = s.samples_at(s.total_ticks()) as usize;
    let tone: Vec<f32> = (0..end).map(|i| 0.25 * (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(rate)).sin() as f32).collect();
    let path = dir.join("tone.wav");
    fixtures::write_wav(&path, &tone, rate)?;
    let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap_or_default()))?;
    // The hand: loud, down to quiet by a third, held, a jump up at 0.7.
    let mut take = mv::Take::default();
    let vol = matrix::Target { track: t.0, what: matrix::What::Volume };
    for i in 0..=600 {
        let at = f64::from(i) / 600.0;
        let v = if at < 0.33 {
            1.0 - at as f32 * 2.7
        } else if at < 0.7 {
            0.1
        } else {
            1.0
        };
        take.touch(&vol, at, v);
    }
    let lane = take.lane(&vol).ok_or("no lane")?;
    let f = mv::fit(&lane.points, mv::Length::Arrangement);
    let thin = mv::thin(&f.points, mv::DETAIL[0].0);
    check(&format!("the take thinned ({} → {} points)", lane.points.len(), thin.len()), thin.len() < 40)?;
    let stroke = mv::stroke(&thin).ok_or("no stroke")?;
    let beats = s.total_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
    let signal: std::sync::Arc<[f32]> = matrix::curve_signal(&[stroke], matrix::points_for(beats)).into();
    let target = ModTarget { track: t, param: ModParam::Volume, range: ModRange::Fader { low: -60.0, high: 0.0 }, rest: None };
    let db = |x: &[f32]| 10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).max(1e-20).log10();
    let bounce = |s: &mut Studio, name: &str| -> Res<Vec<f32>> {
        let wav = dir.join(name);
        s.bounce(&wav)?;
        read_wav_left(&wav)
    };
    let at = |x: &[f32], a: f64| db(&x[(a * end as f64) as usize..((a + 0.04) * end as f64) as usize]);
    // A row on the fader.
    let row = ModConnection {
        signal: std::sync::Arc::clone(&signal),
        ratio: 1.0,
        depth: 1.0,
        gain: 1.0,
        targets: vec![ModLink::full(target.clone())],
        live: None,
        driven: None,
        scope: soundcraft_mix::ModScope::default(),
    };
    s.engine.modulation = Some(std::sync::Arc::new(Modulation::new(0, s.total_ticks(), vec![row])));
    let direct = bounce(&mut s, "direct.wav")?;
    let (loud, low, back) = (at(&direct, 0.02), at(&direct, 0.5), at(&direct, 0.85));
    check(&format!("the fader follows the take ({loud:.1} → {low:.1} → {back:.1} dB)"), loud - low > 30.0 && back - low > 30.0)?;
    // The same curve on a performance slider; a controller row from it on the fader (its live
    // cell elsewhere: the driven slot wins).
    let driver = ModDriver { signal, ratio: 1.0, depth: 1.0, gain: 1.0, slot: 0, min: 0.0, max: 1.0, scope: soundcraft_mix::ModScope::default() };
    let fed = ModConnection {
        signal: std::sync::Arc::from(Vec::new()),
        ratio: 1.0,
        depth: 1.0,
        gain: 1.0,
        targets: vec![ModLink::full(target)],
        live: Some(live_cell(0.0)),
        driven: Some(0),
        scope: soundcraft_mix::ModScope::default(),
    };
    let table = Modulation::new(0, s.total_ticks(), vec![fed]).with_drivers(vec![driver], vec![PerfSlot::default()]);
    s.engine.modulation = Some(std::sync::Arc::new(table));
    let slider = bounce(&mut s, "slider.wav")?;
    let worst = [0.02, 0.5, 0.85].iter().map(|a| (at(&slider, *a) - at(&direct, *a)).abs()).fold(0.0f32, f32::max);
    check(&format!("through a performance slider the same (within {worst:.2} dB)"), worst < 0.5)?;
    Ok(format!("movement: {loud:.0} → {low:.0} → {back:.0} dB, the slider the same"))
}

/// Controllers: a performance pad's across on a tone's fader, through the hub, the controls
/// thread's processing and a live cell. Bounces follow where the pad is (left: quiet, right:
/// loud); a bounce is a snapshot (the cell held where it was when it started), and a slewed row
/// glides there.
fn smoke_controllers() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::controls::{Control, Feed, Hub, Processor};
    use soundcraft_mix::{ModConnection, ModParam, ModRange, ModTarget, Modulation, live_cell, live_value};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-controllers");
    let mut s = Studio::new()?;
    let drums = s.drums;
    s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
    let rate = s.engine.session().sample_rate.hz();
    let end = s.samples_at(s.total_ticks()) as usize;
    let tone: Vec<f32> = (0..end).map(|i| 0.25 * (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(rate)).sin() as f32).collect();
    let path = dir.join("tone.wav");
    fixtures::write_wav(&path, &tone, rate)?;
    let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap_or_default()))?;
    let hub = Hub::default();
    let mut p = Processor::default();
    let pad = Control::Panel { id: 1, axis: 0 };
    let cell = live_cell(0.5);
    let feed = |slew| [Feed { row: 1, control: pad.clone(), slew, rate: false, cell: std::sync::Arc::clone(&cell), offset: 0.0, lift: None, physics: None }];
    let target = ModTarget { track: t, param: ModParam::Volume, range: ModRange::Fader { low: -60.0, high: 0.0 }, rest: None };
    let conn = ModConnection {
        signal: std::sync::Arc::from(Vec::new()),
        ratio: 1.0,
        depth: 1.0,
        gain: 1.0,
        targets: vec![soundcraft_mix::ModLink::full(target)],
        live: Some(std::sync::Arc::clone(&cell)),
        driven: None,
        scope: soundcraft_mix::ModScope::default(),
    };
    s.engine.modulation = Some(std::sync::Arc::new(Modulation::new(0, s.total_ticks(), vec![conn])));
    let db = |x: &[f32]| 10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).max(1e-20).log10();
    let wav = dir.join("bounce.wav");
    let mut at = |v: f32, slew: f32, steps: usize, s: &mut Studio| -> Res<f32> {
        hub.set(pad.clone(), v);
        for _ in 0..steps {
            hub.with_raw(|r| p.step(0.004, r, &feed(slew)));
        }
        s.bounce(&wav)?;
        Ok(db(&read_wav_left(&wav)?))
    };
    let left = at(0.0, 0.0, 1, &mut s)?;
    let right = at(1.0, 0.0, 1, &mut s)?;
    check(&format!("the pad left: quiet ({left:.1} dB); right: loud ({right:.1} dB)"), right - left > 40.0 && right > db(&tone) - 6.0)?;
    let glide = at(0.0, 0.5, 25, &mut s)?;
    let held = live_value(&cell);
    check(
        &format!("slewed: a tenth of a second on its way down ({glide:.1} dB, at {held:.2})"),
        glide < right - 1.0 && glide > left + 20.0 && held > 0.7,
    )?;
    Ok(format!("controllers: a pad across a fader {left:.0} → {right:.0} dB, slewed {glide:.0} dB on its way"))
}

fn smoke_transpose() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::stretching::LoopShift;
    use soundcraft_mix::MixEngine;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-transpose");
    let mut s = Studio::new()?;
    s.action("bars", |s, k| s.set_bars(k, 2))?;
    let drums = s.drums;
    s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
    let rate = s.engine.session().sample_rate.hz();
    let sr = f64::from(rate);
    let tone: Vec<f32> = (0..2 * rate as usize).map(|i| 0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / sr).sin() as f32).collect();
    let path = dir.join("tone.wav");
    fixtures::write_wav(&path, &tone, rate)?;
    let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap_or_default()))?;
    s.set_keep_pitch([t]);
    s.action("tempo", |s, k| s.set_tempo(k, 100.0))?;
    s.settle_stretches();
    let end = s.samples_at(s.total_ticks()) as usize;
    let wav = dir.join("plain.wav");
    s.bounce(&wav)?;
    let plain = read_wav_left(&wav)?;
    // Up a fifth, in force.
    s.set_loop_shifts([(t, LoopShift { schedule: vec![(i64::MIN, 7)], want: Vec::new() })].into_iter().collect());
    let started = std::time::Instant::now();
    s.settle_stretches();
    let took = started.elapsed().as_secs_f64() * 1000.0;
    s.bounce(&wav)?;
    let up = read_wav_left(&wav)?;
    let p = pitch_of(&up[end / 8..end * 7 / 8], sr);
    let want = 440.0 * 2f64.powf(7.0 / 12.0);
    check(&format!("up a fifth: {want:.1} Hz heard as {p:.2}"), (p / want - 1.0).abs() < 0.003)?;
    check("still two bars, to the sample", up.len() == end)?;
    // Live: from as recorded to the fifth on free-clock sample `land`.
    let land = (end / 2 + 77) as i64;
    s.set_loop_shifts([(t, LoopShift { schedule: vec![(i64::MIN, 0), (land, 7)], want: Vec::new() })].into_iter().collect());
    s.settle_stretches();
    // The copy before the landing comes from the worker, as in the app.
    for _ in 0..1000 {
        s.sync_stretches();
        if !s.stretching() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let table = s.stretch_table();
    check("both copies are there", table.copy(t, 0).is_some_and(|c| c.semis == 0) && table.copy(t, 7).is_some_and(|c| c.semis == 7))?;
    let mut eng = MixEngine::new(rate as f32, 512);
    eng.stretches = Some(table);
    let mut out = vec![vec![0.0; 512]; 2];
    let mut live = Vec::with_capacity(end);
    let mut pos = 0i64;
    while live.len() < end {
        eng.free_clock = Some(pos);
        eng.render(s.engine.session(), pos, 512, &mut out);
        live.extend_from_slice(&out[0]);
        pos += 512;
    }
    live.truncate(end);
    let l = land as usize;
    let fade = (soundcraft_mix::Stretches::FADE_SECS * sr).round() as usize;
    check("before the landing: as recorded", live[..l].iter().zip(&plain).all(|(a, b)| (a - b).abs() < 1e-4))?;
    check("after it: the fifth", live[l + fade..].iter().zip(&up[l + fade..]).all(|(a, b)| (a - b).abs() < 1e-4))?;
    let step = |x: &[f32], i: usize| (x[i + 1] - x[i]).abs();
    let steady = (l + fade..end - 1).map(|i| step(&live, i)).fold(0.0f32, f32::max);
    let landing = (l - 1..l + fade).map(|i| step(&live, i)).fold(0.0f32, f32::max);
    check(&format!("no click at the landing ({landing:.4} vs {steady:.4})"), landing <= steady * 1.5)?;
    Ok(format!("transpose: a 440 Hz loop up a fifth sounds {p:.1} Hz, exact bars, lands on its sample (copy made in {took:.0} ms)"))
}

/// Audio loops' seams crossfaded (see `soundcraft_mix`'s `seams`): a two-bar sine cut
/// mid-waveform, looped over four bars and bounced: the jump where it wraps, as cut and
/// crossfaded (the whole file: a dip), then its window moved in (a pre-roll crossfade).
fn smoke_seams() -> Res<String> {
    use crate::audio_tracks::{LoopExtra, fixtures};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-seams");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        s.action("bars", |s, k| s.set_bars(k, 4))?;
        let drums = s.drums;
        s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
        let rate = s.engine.session().sample_rate.hz();
        let bar = s.samples_at(s.ticks_per_bar()) as usize;
        let tone: Vec<f32> =
            (0..2 * bar).map(|i| 0.5 * (std::f64::consts::TAU * 221.3 * i as f64 / f64::from(rate) + 0.3).sin() as f32).collect();
        let path = dir.join("tone.wav");
        fixtures::write_wav(&path, &tone, rate)?;
        let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap_or_default()))?;
        let wav = dir.join("mix.wav");
        let jumps = |s: &mut Studio, cut: bool, at: usize| -> Res<f32> {
            s.set_cut_seams(cut.then_some(t));
            s.bounce(&wav)?;
            let x = read_wav_left(&wav)?;
            check("the mixdown is the arrangement long", x.len() == 4 * bar)?;
            Ok((x[at] - x[at - 1]).abs())
        };
        let (cut, faded) = (jumps(&mut s, true, 2 * bar)?, jumps(&mut s, false, 2 * bar)?);
        check(&format!("seam: jump {cut:.2} → {faded:.2}"), cut > 0.2 && faded < 0.02)?;
        // The window moved in: half a bar on, a bar long; its seams follow.
        s.set_loop_extras([(t, LoopExtra { window: Some((0.5, 1.0)), phase: None })]);
        s.action("window", |s, k| {
            let layout = s.audio_track(t).ok_or("no audio track")?.layout;
            s.lay_out(k, t, layout)
        })?;
        let (cut2, faded2) = (jumps(&mut s, true, bar)?, jumps(&mut s, false, bar)?);
        check(&format!("moved seam: jump {cut2:.2} → {faded2:.2}"), cut2 > 0.2 && faded2 < 0.02)?;
        Ok(format!("seam: jump {cut:.2} → {faded:.2} (a dip), its window moved {cut2:.2} → {faded2:.2} (a crossfade)"))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn smoke_keep_pitch() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use soundcraft_mix::MixEngine;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-keep-pitch");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        s.action("bars", |s, k| s.set_bars(k, 2))?;
        let drums = s.drums;
        s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
        let rate = s.engine.session().sample_rate.hz();
        let sr = f64::from(rate);
        let tone: Vec<f32> = (0..2 * rate as usize).map(|i| 0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / sr).sin() as f32).collect();
        let path = dir.join("tone.wav");
        fixtures::write_wav(&path, &tone, rate)?;
        let t = s.action("audio", |s, k| s.import_audio(k, path.to_str().unwrap_or_default()))?;
        s.set_keep_pitch([t]);
        s.action("tempo", |s, k| s.set_tempo(k, 100.0))?;
        let started = std::time::Instant::now();
        s.settle_stretches();
        let took = started.elapsed().as_secs_f64() * 1000.0;
        let end = s.samples_at(s.total_ticks()) as usize;
        let wav = dir.join("keep.wav");
        s.bounce(&wav)?;
        let kept = read_wav_left(&wav)?;
        let p_kept = pitch_of(&kept[end / 8..end * 7 / 8], sr);
        check(&format!("keep pitch at 100 bpm: 440 Hz heard as {p_kept:.2}"), (p_kept - 440.0).abs() < 1.0)?;
        check("two bars at 100 bpm, to the sample", kept.len() == end)?;
        // Live, block by block, as the bounce.
        let mut eng = MixEngine::new(rate as f32, 512);
        eng.stretches = Some(s.stretch_table());
        let mut out = vec![vec![0.0; 512]; 2];
        let mut live = Vec::with_capacity(end);
        let mut pos = 0i64;
        while live.len() < end {
            eng.render(s.engine.session(), pos, 512, &mut out);
            live.extend_from_slice(&out[0]);
            pos += 512;
        }
        live.truncate(end);
        check("playback plays what the bounce plays", live.iter().zip(&kept).all(|(a, b)| (a - b).abs() < 1e-4))?;
        s.set_keep_pitch([]);
        s.sync_stretches();
        let wav = dir.join("speed.wav");
        s.bounce(&wav)?;
        let by_speed = read_wav_left(&wav)?;
        let p_speed = pitch_of(&by_speed[end / 8..end * 7 / 8], sr);
        check(&format!("off: by speed, 366.7 Hz heard as {p_speed:.2}"), (p_speed - 440.0 * 100.0 / 120.0).abs() < 1.0)?;
        Ok(format!(
            "keep pitch: a one-bar 440 Hz loop at 100 bpm stays {p_kept:.1} Hz (by speed {p_speed:.1}), exact bars, live = bounce, copy made in {took:.0} ms"
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The add menu's audio choice: an empty audio track, which saves and reopens empty, then takes
/// a file (one undo step) without a new track.
fn smoke_add() -> Res<String> {
    use crate::audio_tracks::fixtures;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-add");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        let rate = s.engine.session().sample_rate.hz();
        let t = s.action("add", |s, k| s.add_audio_track(k))?;
        check("an empty audio track", s.audio_track(t).is_some_and(|a| a.source.is_none()) && s.empty_audio_track() == Some(t))?;
        let path = dir.join("session.scraft");
        s.save(&path)?;
        let mut back = Studio::open(&path)?;
        check("it reopens, still empty", back.audio_track(t).is_some_and(|a| a.source.is_none()))?;
        let wav = dir.join("field.wav");
        fixtures::write_wav(&wav, &fixtures::field(2.5, rate), rate)?;
        let n = back.engine.session().tracks.len();
        let got = back.action("fill", |s, k| s.import_audio_into(k, &wav.to_string_lossy(), Some(t)))?;
        check(
            "a file goes into it, no new track",
            got == t && back.engine.session().tracks.len() == n && back.audio_track(t).is_some_and(|a| a.source.is_some()),
        )?;
        back.undo()?;
        check("one undo empties it again", back.audio_track(t).is_some_and(|a| a.source.is_none()))?;
        Ok("add: an empty audio track saves, reopens, takes a file and undoes".into())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Recording: a detached input fed a synthetic take, its whole bars placed as a loop on the
/// bars it was recorded on, saved and reopened; one undo empties the track.
fn smoke_record() -> Res<String> {
    use crate::recording;
    use soundcraft_playback::record::{Recorder, TakeFiles};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-record");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        let rate = s.engine.session().sample_rate.hz();
        let t = s.action("add", |s, k| s.add_audio_track(k))?;
        let bar = s.samples_at(s.ticks_per_bar());
        // Heard: free-clock 0 at 1 s on the shared clock; the take starts a bar on.
        let heard = (0i64, 1_000_000_000u64);
        let ns = |p: i64| (heard.1 as i64 + p * 1_000_000_000 / i64::from(rate)) as u64;
        let start = recording::take_start(1, 0, bar, 0);
        check("a take starts on the next bar line", start == bar)?;
        let mut rec = Recorder::detached(rate, 1);
        let raw = dir.join("raw.wav");
        rec.arm(
            vec![(t, vec![0], raw)],
            TakeFiles { samples: soundcraft_engine::io::take_file_samples(rate, rate), part: soundcraft_engine::io::take_part },
        )?;
        let mut p = 0;
        while p < 3 * bar + bar / 2 {
            let data: Vec<f32> = (p..p + 4096).map(|q| (q % 1000) as f32 / 1000.0).collect();
            rec.feed(&data, ns(p));
            p += 4096;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let started = rec.take_started().ok_or("the input sent nothing")?;
        let (files, problem) = rec.finish();
        check("the recorder wrote without trouble", problem.is_none() && !files.is_empty())?;
        let mut captured: Vec<Vec<f32>> = Vec::new();
        for (_, f) in &files {
            let (ch, _) = recording::read_wav(f)?;
            if captured.is_empty() { captured = ch } else { captured[0].extend(&ch[0]) }
        }
        let first = soundcraft_playback::clock::position_at(heard, started, rate);
        let keep = recording::whole_bars(start, 3 * bar + bar / 2, bar);
        check("a stop mid-bar keeps the whole bars", keep == 2)?;
        let kept = recording::kept(&captured, (rate, rate), (first, start), (keep, bar), 1.0);
        check("the kept part starts on the bar line", kept[0].len() as i64 == 2 * bar && (kept[0][0] - (start % 1000) as f32 / 1000.0).abs() < 1e-6)?;
        let take = dir.join("take.wav");
        recording::write_wav(&take, &kept, rate)?;
        let (phase, _) = recording::placement(start, 0, bar, keep, 4);
        let layout = crate::audio_tracks::Layout {
            mode: crate::model::audio::Mode::Loop,
            start: 0.0,
            bars: f64::from(keep),
            semitones: 0.0,
            stretch: None,
            window: None,
            phase: Some(phase),
        };
        let path = take.to_string_lossy().to_string();
        s.action("record", |s, k| s.place_take(k, t, &path, layout))?;
        check("the take is the track's loop", s.audio_track(t).is_some_and(|a| a.source.is_some() && !a.clips.is_empty()))?;
        let session = dir.join("session.scraft");
        s.save(&session)?;
        let mut back = Studio::open(&session)?;
        check("it reopens with the take", back.audio_track(t).is_some_and(|a| a.source.is_some() && a.layout.bars == 2.0))?;
        back.undo().ok();
        s.undo()?;
        check("one undo empties the track", s.audio_track(t).is_some_and(|a| a.source.is_none()))?;
        Ok("record: a synthetic take keeps its whole bars from the bar line, loops, saves, reopens and undoes".into())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Sixteen tracks of all kinds: each reached by an audition of its own, the seventeenth
/// refused (every kind), saved, reopened and bounced; the hits of the last drum track sound.
fn smoke_sixteen() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::studio::MAX_TRACKS;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-sixteen");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        let rate = s.engine.session().sample_rate.hz();
        let wav = dir.join("loop.wav");
        fixtures::write_wav(&wav, &fixtures::field(s.bar_seconds(), rate), rate)?;
        let mut k = 0;
        while s.track_count() < MAX_TRACKS {
            match k % 3 {
                0 => s.action("i", |s, key| s.add_instrument(key).map(drop))?,
                1 => s.action("d", |s, key| s.add_drum_track(key, "drum_synth").map(drop))?,
                _ => s.action("a", |s, key| s.import_audio(key, &wav.to_string_lossy()).map(drop))?,
            }
            k += 1;
        }
        s.monitor_all();
        let last = s.drum_tracks().first().map(|d| d.track).ok_or("no drum track")?;
        s.focus_drums(last);
        s.action("hit", |s, key| s.set_drum_hit(key, 0, 0, 240, true).map(drop))?;
        let (i, d, a) = (s.instruments().len(), s.drum_tracks().len(), s.audio_tracks().len());
        check("sixteen tracks of three kinds", i + d + a == MAX_TRACKS && i > 2 && d > 2 && a > 2)?;
        let mut tracks: Vec<_> = s.instruments().iter().map(|x| x.track).collect();
        tracks.extend(s.drum_tracks().iter().map(|x| x.track));
        let chans: std::collections::BTreeSet<u8> = tracks.iter().map(|t| s.audition_channel(*t)).collect();
        check("every instrument and drum track has an audition channel of its own", chans.len() == tracks.len())?;
        let refused = [
            s.action("i", |s, key| s.add_instrument(key).map(drop)).is_err(),
            s.action("d", |s, key| s.add_drum_track(key, "drum_synth").map(drop)).is_err(),
            s.action("a", |s, key| s.add_audio_track(key).map(drop)).is_err(),
            s.action("a", |s, key| s.import_audio(key, &wav.to_string_lossy()).map(drop)).is_err(),
        ];
        check("the seventeenth is refused, of every kind", refused.iter().all(|r| *r) && s.track_count() == MAX_TRACKS)?;
        let session = dir.join("session.scraft");
        s.save(&session)?;
        let mut back = Studio::open(&session)?;
        check("it reopens with sixteen", back.track_count() == MAX_TRACKS && back.drum_tracks().len() == d && back.instruments().len() == i)?;
        let peak = back.bounce(&dir.join("b.wav"))?;
        check(&format!("it bounces ({peak:.1} dBFS)"), peak.is_finite() && peak > -60.0)?;
        Ok(format!(
            "sixteen: {i} instruments, {d} drum tracks, {a} audio, each auditioned on its own, the 17th refused, reopened, bounced ({peak:.1} dBFS)"
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// MIDI out: a drum track with its own sound off is silent in a bounce; the events a sending
/// track's instrument gets go out on its port and channel, a built-in kit's notes as General
/// MIDI, and end when playback stops. A recording sink, no system MIDI.
fn smoke_midi_out() -> Res<String> {
    use soundcraft_mix::{MidiOut, OutFlags};
    use soundcraft_playback::midi_out::{MidiSender, OutRoute, Sink};
    #[derive(Clone, Default)]
    struct Log(Arc<std::sync::Mutex<Vec<Vec<u8>>>>);
    impl Sink for Log {
        fn send(&mut self, _port: &str, bytes: &[u8]) -> Result<(), String> {
            self.0.lock().map_err(|_| "log")?.push(bytes.to_vec());
            Ok(())
        }
    }
    let dir = crate::tempdir::TempDir::new("tangents-smoke-midi");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        let wav = dir.join("b.wav");
        let heard = s.bounce(&wav)?;
        s.silent = vec![s.drums];
        let silent = s.bounce(&wav)?;
        check(&format!("internal off: the drums are silent in a bounce ({heard:.1} -> {silent:.1} dBFS)"), heard > -30.0 && silent < -90.0)?;
        let out = Arc::new(MidiOut::new());
        let t = s.drums;
        out.set(t, Some(OutFlags { send: true, internal: false }));
        let log = Log::default();
        let sender = MidiSender::manual(Arc::clone(&out), Box::new(log.clone()));
        let kit = crate::model::drums::remap(crate::model::drums::map_for("drum_synth"), &crate::model::drums::GM_MAP);
        sender.set_routes(std::collections::HashMap::from([(t, OutRoute { port: "kit".into(), channel: 10, notes: kit, nrpn_null: false })]));
        out.push(t, 10, [0x90, 31, 100]);
        out.push(t, 5, [0x90, 36, 100]);
        sender.step(20);
        sender.release_all();
        let sent = log.0.lock().map_err(|_| "log")?.clone();
        let want: Vec<Vec<u8>> = vec![vec![0x99, 36, 100], vec![0x99, 37, 100], vec![0x89, 36, 0], vec![0x89, 37, 0], vec![0xB9, 123, 0]];
        check(&format!("in time order on channel 10, the rim as GM 37, ended at stop: {sent:?}"), sent == want)?;
        Ok(format!(
            "midi out: internal off silences the bounce ({heard:.1} -> {silent:.1} dBFS); events go out on their channel in time order, GM notes, ended at stop"
        ))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The median rising-zero-crossing period's frequency: the pitch within grains.
fn pitch_of(x: &[f32], sr: f64) -> f64 {
    let ups: Vec<f64> =
        x.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f64 + f64::from(w[0] / (w[0] - w[1]))).collect();
    let mut periods: Vec<f64> = ups.windows(2).map(|w| w[1] - w[0]).collect();
    periods.sort_by(f64::total_cmp);
    periods.get(periods.len() / 2).map_or(0.0, |p| sr / p)
}

/// The whole frequencies between `lo` and `hi` Hz that stand out in `x` (Hann-windowed
/// Goertzel): local maxima within `db` of the loudest.
fn peaks(x: &[f32], sr: f64, (lo, hi): (usize, usize), db: f64) -> Vec<usize> {
    let n = x.len() as f64;
    let level = |hz: f64| {
        let w = std::f64::consts::TAU * hz / sr;
        let (mut s1, mut s2) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let s0 = f64::from(*v) * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos()) + 2.0 * w.cos() * s1 - s2;
            (s2, s1) = (s1, s0);
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).max(0.0).sqrt()
    };
    let mag: Vec<f64> = (lo..=hi).map(|f| level(f as f64)).collect();
    let floor = mag.iter().copied().fold(0.0, f64::max) * 10f64.powf(-db / 20.0);
    (1..mag.len().saturating_sub(1)).filter(|&i| mag[i] > floor && mag[i] >= mag[i - 1] && mag[i] > mag[i + 1]).map(|i| lo + i).collect()
}

/// The first channel of a 16- or 24-bit PCM or 32-bit float WAV (a bounce).
pub(crate) fn read_wav_left(path: &std::path::Path) -> Res<Vec<f32>> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut at, mut fmt, mut data) = (12usize, None, None);
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = b.get(at + 8..(at + 8 + size).min(b.len())).ok_or("a short wav")?;
        match &b[at..at + 4] {
            b"fmt " if body.len() >= 16 => {
                fmt = Some((u16::from_le_bytes([body[2], body[3]]) as usize, u16::from_le_bytes([body[14], body[15]]) as usize))
            }
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    let ((channels, bits), data) = fmt.zip(data).ok_or("no fmt or data in the bounce")?;
    let width = bits / 8;
    Ok(data
        .chunks_exact(width * channels.max(1))
        .map(|f| match bits {
            16 => f32::from(i16::from_le_bytes([f[0], f[1]])) / 32_768.0,
            24 => (i32::from_le_bytes([0, f[0], f[1], f[2]]) >> 8) as f32 / 8_388_608.0,
            _ => f32::from_le_bytes([f[0], f[1], f[2], f[3]]),
        })
        .collect())
}

/// Every folder called `name` under `root`.
fn find_dirs(root: &std::path::Path, name: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n == name) {
                    out.push(p);
                } else {
                    todo.push(p);
                }
            }
        }
    }
    out
}

/// The events lane's memory: a synthetic burst of notes and curve points held to its caps and
/// its reach, and a burst of audio on a detached input's tap gated into one segment.
fn smoke_events() -> Res<String> {
    use crate::model::events::audio::{self as ea, Edge, Gate, GateSet};
    use crate::model::events::{CurvePoint, EventMemory, Note, NOTES_CAP};
    let mut m = EventMemory::default();
    let n = NOTES_CAP + 4000;
    for i in 0..n {
        let note = Note { pitch: 48 + (i % 24) as u8, vel: 100, ch: 0, port: 1, len: Some(0.2), song: None, knock: None };
        m.notes.on(i as f64 * 0.25, i as f64 * 0.03, note);
        m.controls.push(&Vec::new(), i as f64 * 0.25, i as f64 * 0.03, CurvePoint { v: (i % 7) as f32 / 7.0, song: None });
    }
    let (notes, points) = (m.notes.ring.len(), m.controls.total());
    check("the notes held to their cap", notes == NOTES_CAP)?;
    m.expire(n as f64 * 0.03 + 590.0);
    let (notes_left, points_left) = (m.notes.ring.len(), m.controls.total());
    check("what is older than the reach let go", notes_left < notes && points_left < points)?;
    let rec = soundcraft_playback::record::Recorder::detached(48_000, 2);
    let tap = rec.tap();
    tap.set_on(true);
    let mut gate = Gate::new(GateSet::new(ea::THRESHOLD_DB, ea::HOLD_MS, 48_000));
    let (mut opens, mut closes, mut popped) = (0, 0, Vec::new());
    for c in 0..200 {
        let loud = (50..65).contains(&c);
        rec.feed(&vec![if loud { 0.3 } else { 0.0 }; 960 * 2], 0);
        popped.clear();
        tap.pop_with(usize::MAX, |_, x| popped.push(x));
        for b in popped.chunks(512) {
            match gate.block(b.iter().fold(0.0f32, |m, x| m.max(x.abs())), 256) {
                Some(Edge::Open) => opens += 1,
                Some(Edge::Close) => closes += 1,
                None => {}
            }
        }
    }
    check("a burst opens the gate once and the hold shuts it", (opens, closes) == (1, 1))?;
    Ok(format!(
        "events: {n} notes and points in, {notes} notes and {points} points kept, {notes_left} and {points_left} within reach; a burst of audio, {opens} segment"
    ))
}

pub fn smoke() -> ExitCode {
    let steps = smoke_steps().and_then(|a| smoke_automation().map(|b| format!("{a}; {b}")));
    match steps
        .and_then(|a| smoke_row_mutes().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_canvas().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_rolls().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_swing().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_mixer().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_brick().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_piano().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_live_rate().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_room().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_mid().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_noise().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_tune().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_space().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_dub().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_stack().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_saturation().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_send_fx().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_duck().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_history().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_variance().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_drum_tracks().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_cycles().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_audio().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_keep().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_stretch().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_keep_pitch().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_seams().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_add().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_record().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_sixteen().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_midi_out().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_chords().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_parts().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_lead_in().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_mixdowns().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_export().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_devices().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_extract().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_pattern().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_kits().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_transpose().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_matrix().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_movement().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_controllers().map(|b| format!("{a}; {b}")))
        .and_then(|a| smoke_events().map(|b| format!("{a}; {b}")))
        .and_then(|a| crate::midi_report::smoke().map(|b| format!("{a}; {b}")))
        .and_then(|a| crate::remote::smoke().map(|b| format!("{a}; {b}")))
    {
        Ok(summary) => {
            println!("tangents --smoke: ok: {summary}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tangents --smoke: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Notes from audio: a bar of quarter notes and a bar of eighths of kick, hat and snare, as
/// audio tracks of a project, read back as the app reads them (its sounding window), found,
/// snapped and, for the melody, turned into shapes the canvas renders back into the notes.
fn smoke_extract() -> Res<String> {
    use crate::extract::{self, Snapping};
    use crate::model::grid::Grid;
    use crate::model::render::{ScaleMap, render};
    let mut s = Studio::new()?;
    let rate = s.engine.session().sample_rate.hz();
    let r = f64::from(rate);
    let bar = s.bar_seconds();
    let q = bar / 4.0;
    let tone = |m: f64, t: f64| (std::f64::consts::TAU * 440.0 * 2f64.powf((m - 69.0) / 12.0) * t).sin() as f32 * 0.5;
    let tune: Vec<f32> = (0..(bar * r) as usize)
        .map(|i| {
            let t = i as f64 / r;
            let k = (t / q) as usize;
            let within = t - k as f64 * q;
            if within > q * 0.85 { 0.0 } else { tone([60.0, 63.0, 67.0, 72.0][k.min(3)], t) }
        })
        .collect();
    let e = bar / 8.0;
    let beat: Vec<f32> = (0..(bar * r) as usize)
        .map(|i| {
            let t = i as f64 / r;
            let k = (t / e) as usize;
            let w = t - k as f64 * e;
            let noise = ((i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
            match k % 4 {
                0 => ((std::f64::consts::TAU * (50.0 + 70.0 * (-w / 0.03).exp()) * w).sin() * (-w / 0.07).exp()) as f32 * 0.8,
                2 => (0.4 * (std::f64::consts::TAU * 190.0 * w).sin() * (-w / 0.04).exp()) as f32 + noise * 0.3 * (-w / 0.05).exp() as f32,
                _ => {
                    let prev = (((i as u64).wrapping_sub(1)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
                    (noise - prev) * 0.3 * (-w / 0.02).exp() as f32
                }
            }
        })
        .collect();
    let dir = crate::tempdir::TempDir::new("tangents-smoke-extract");
    let res = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let (a, b) = (dir.join("tune.wav"), dir.join("beat.wav"));
        crate::audio_tracks::fixtures::write_wav(&a, &tune, rate)?;
        crate::audio_tracks::fixtures::write_wav(&b, &beat, rate)?;
        let ta = s.action("a", |s, k| s.import_audio(k, &a.to_string_lossy()))?;
        let tb = s.action("b", |s, k| s.import_audio(k, &b.to_string_lossy()))?;
        let steps = Grid::default().steps_in(s.ticks_per_bar());
        let scale = ScaleMap::new(0, "minor");
        let (mono, rate_a, place, _) = crate::app::extract::sounding(&s, ta, None)?;
        let found = extract::melody::melody(&mono, rate_a);
        let snap = Snapping { steps, grid: true, scale: &scale, in_scale: true, keep_all: false };
        let notes: Vec<NoteKey> = extract::snap_notes(&extract::place_notes(&found, &place), &snap, place.total).into_iter().map(|n| n.0).collect();
        let q = soundcraft_time::TICKS_PER_QUARTER;
        let starts: Vec<(i64, u8)> = notes.iter().map(|n| (n.start, n.pitch)).collect();
        check(&format!("the tune's notes ({starts:?})"), starts == vec![(0, 60), (q, 63), (2 * q, 67), (3 * q, 72)])?;
        let shapes = extract::shapes_of(&notes, &scale, steps.nominal() / 2, 0);
        let mut back: Vec<NoteKey> = render(&shapes, &scale, steps, place.total).into_iter().map(|r| r.key).collect();
        back.sort_by_key(|k| (k.start, k.pitch));
        check("the shapes render the notes", back == notes)?;
        let (mono, rate_b, place, _) = crate::app::extract::sounding(&s, tb, None)?;
        let hits = extract::snap_hits(&extract::place_hits(&extract::drums::hits(&mono, rate_b), &place), steps, true, place.total);
        let rows: Vec<(usize, i64)> = hits.iter().map(|h| (h.0, h.1)).collect();
        let want: Vec<(usize, i64)> = (0..8).map(|i| ([0, 7, 1, 7][i % 4], i as i64 * q / 2)).collect();
        check(&format!("the beat's hits ({rows:?})"), rows == want)?;
        Ok(format!("extract: {} notes in {} shapes, {} hits", notes.len(), shapes.len(), hits.len()))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    res
}

/// Another audio device, without opening one: a player opened in place of another (both on the
/// silent clock) gets every table the first was handed, and plays the arrangement on: the new
/// player's output sounds, and the session tap handed over takes it.
fn smoke_devices() -> Res<String> {
    let mut s = Studio::new()?;
    s.action("setup", |s, k| {
        s.set_mute(k, s.drums, true)?;
        s.add_note(k, &NoteKey { pitch: 60, start: 0, length: 4 * soundcraft_time::TICKS_PER_QUARTER })
    })?;
    let rate = s.engine.session().sample_rate.hz();
    let old = Player::detached(s.engine.session_arc());
    let tap = Arc::new(soundcraft_playback::session_rec::SessionTap::new(rate));
    old.set_note_mutes(s.note_mutes());
    old.set_swing(s.swing_arc());
    old.set_live_targets(s.live_targets());
    old.set_grains(s.grains_arc());
    old.set_free_run(Arc::new(soundcraft_mix::FreeRun::default()));
    old.set_midi_out(Arc::new(soundcraft_mix::MidiOut::default()));
    old.set_pitch_maps(Arc::new(soundcraft_mix::PitchMaps::default()));
    old.set_session_tap(Arc::clone(&tap));
    old.set_click(Some(false));
    let new = Player::detached(s.engine.session_arc());
    new.hand_over(&old.handed_over());
    drop(old);
    let h = new.handed_over();
    let n = [
        h.note_mutes.is_some(),
        h.swing.is_some(),
        h.live_targets.is_some(),
        h.grains.is_some(),
        h.free_run.is_some(),
        h.midi_out.is_some(),
        h.pitch_maps.is_some(),
        h.session_tap.is_some(),
        h.click.is_some(),
    ];
    check("every table handed over", n.iter().all(|x| *x))?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-devices");
    let r = (|| -> Res<(f64, f32)> {
        let cap = soundcraft_playback::session_rec::SessionCapture::start(Arc::clone(&tap), &dir.join("s.wav"), rate)?;
        let (start, end) = s.loop_range();
        new.play(start, None, Some(soundcraft_time::Range::new(start, end)));
        let scope = new.scope();
        let mut buf = vec![0.0f32; 2048];
        let mut peak = 0.0f32;
        let t0 = std::time::Instant::now();
        while (peak < 1e-3 || cap.seconds() < 0.2) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
            scope.read(&mut buf);
            peak = buf.iter().fold(peak, |a, b| a.max(b.abs()));
        }
        new.stop();
        let secs = cap.seconds();
        drop(cap);
        check("the new player sounds", peak > 1e-3)?;
        check("the session tap handed over takes the new player's output", secs >= 0.2)?;
        Ok((secs, peak))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let (secs, peak) = r?;
    Ok(format!("reopen: tables handed over, {secs:.2} s captured, peak {peak:.2}"))
}

/// The export: repeats of the arrangement as playback loops it, then a tail. A keep-playing
/// one-shot and a loop longer than the arrangement (bar-locked) go on across the passes (pass 2
/// differs from pass 1) and match the live loop closely; 1 and 3 repeats differ by two passes.
/// Then a session capture of an offline render equals the render.
fn smoke_export() -> Res<String> {
    use crate::audio_tracks::fixtures;
    use crate::model::settings::{Keep, TrackSettings, Tracks, put};
    use soundcraft_mix::{FreeRun, MixEngine};
    let dir = crate::tempdir::TempDir::new("tangents-smoke-export");
    let r = (|| -> Res<String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut out = Vec::new();
        for what in ["keep-playing one-shot", "long loop"] {
            let mut s = Studio::new()?;
            s.action("bars", |s, k| s.set_bars(k, 2))?;
            let drums = s.drums;
            s.action("quiet", |s, k| s.set_mute(k, drums, true))?;
            let rate = s.engine.session().sample_rate.hz();
            let file = dir.join(format!("{what}.wav"));
            let bar_s = 4.0 * 60.0 / s.bpm();
            let audio = if what == "long loop" { fixtures::beat(4.0 * bar_s, rate, s.bpm()) } else { fixtures::field(9.5, rate) };
            fixtures::write_wav(&file, &audio, rate)?;
            let t = s.action("drop", |s, k| s.import_audio(k, &file.to_string_lossy()))?;
            let mut tracks = Tracks::new();
            if what != "long loop" {
                put(&mut tracks, t.0, TrackSettings { keep: Some(Keep::Repeat), ..TrackSettings::default() });
            }
            let keep = crate::app::audio::free_tracks(&s, &tracks);
            let locked = s.locked_loops();
            check(&format!("{what}: it runs free"), if what == "long loop" { locked.len() == 1 } else { keep.len() == 1 })?;
            let end = s.samples_at(s.total_ticks()) as usize;
            // Live: three passes as the player loops them.
            let session = s.engine.session().clone();
            let free = std::sync::Arc::new(FreeRun::default());
            for (tr, repeat) in &keep {
                free.set(*tr, Some(*repeat));
            }
            for (tr, anchor) in &locked {
                free.set_locked(*tr, Some(*anchor));
            }
            let mut eng = MixEngine::new(rate as f32, 512);
            eng.free_run = Some(free);
            let mut buf = vec![vec![0.0; 512]; 2];
            let (mut pos, mut live) = (0usize, Vec::with_capacity(3 * end));
            while live.len() < 3 * end {
                let n = 512.min(end - pos);
                eng.free_clock = Some(live.len() as i64);
                eng.render(&session, pos as i64, n, &mut buf);
                live.extend_from_slice(&buf[0][..n]);
                pos = (pos + n) % end;
            }
            let mut lens = Vec::new();
            let mut three = Vec::new();
            for repeats in [1u32, 3] {
                let path = dir.join(format!("export {repeats}.wav"));
                let mut job = s.export_job(&path, repeats, crate::app::export::TAIL_SECS, &keep)?;
                while job.step(|| true).map_err(|e| e.to_string())?.is_none() {}
                drop(job);
                let (w, _) = crate::recording::read_wav(&path)?;
                lens.push(w.first().map_or(0, Vec::len));
                if repeats == 3 {
                    three = w.into_iter().next().unwrap_or_default();
                }
            }
            check(&format!("{what}: 3 repeats are two passes longer than 1 ({lens:?}), with a tail"), lens[1] == lens[0] + 2 * end && lens[0] > end)?;
            let n = end.min(three.len());
            let differs = three[end..end + n / 2].iter().zip(&three[..n / 2]).any(|(a, b)| (a - b).abs() > 1e-3);
            check(&format!("{what}: pass 2 goes on, not pass 1 again"), differs)?;
            let worst = three[..3 * end].iter().zip(&live).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            check(&format!("{what}: the export is the live loop (worst {worst:.1e})"), worst < 1e-4)?;
            out.push(format!("{what} {} -> {} samples", lens[0], lens[1]));
        }
        // The session record, fed an offline render block by block as the audio thread would.
        let s = Studio::new()?;
        let session = s.engine.session();
        let rate = session.sample_rate.hz();
        let (start, end) = s.loop_range();
        let tap = std::sync::Arc::new(soundcraft_playback::session_rec::SessionTap::new(rate));
        let cap = soundcraft_playback::session_rec::SessionCapture::start(std::sync::Arc::clone(&tap), &dir.join("session.wav"), rate)?;
        let mut render = soundcraft_mix::RangeRender::new(session, None, soundcraft_time::Range::new(start, end), 512);
        let mut rendered = Vec::new();
        while let Some((b, n)) = render.next_block(session) {
            tap.write(b, n, None, rate);
            rendered.extend_from_slice(&b[0][..n]);
            std::thread::sleep(Duration::from_micros(200));
        }
        let done = cap.finish()?;
        let (w, _) = crate::recording::read_wav(&done.path)?;
        let same = w.first().is_some_and(|l| l.len() == rendered.len() && l.iter().zip(&rendered).all(|(a, b)| (a - b).abs() < 1e-7));
        check(&format!("the session record is what was rendered ({} frames, {} lost)", done.frames, done.dropped), same && done.dropped == 0)?;
        out.push(format!("session record {} frames", done.frames));
        Ok(out.join(", "))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r.map(|o| format!("export: {o}"))
}

/// The fundamental of `x` (Hz) between `lo` and `hi`, by autocorrelation: the shortest lag
/// within 90 % of the best (so not a multiple of the period).
fn fundamental(x: &[f32], rate: f64, lo: f64, hi: f64) -> f64 {
    let lags = (rate / hi) as usize..=(rate / lo) as usize;
    let n = x.len().saturating_sub(*lags.end());
    let corr: Vec<(usize, f64)> = lags.map(|l| (l, (0..n).map(|i| f64::from(x[i]) * f64::from(x[i + l])).sum::<f64>())).collect();
    let best = corr.iter().map(|c| c.1).fold(f64::MIN, f64::max);
    // The first peak near the best.
    let lag = corr.windows(3).find(|w| w[1].1 >= 0.9 * best && w[1].1 >= w[0].1 && w[1].1 >= w[2].1).map_or(1, |w| w[1].0);
    rate / lag as f64
}

/// The chord field: a bounce plays the chord chosen when it starts (C4 shifted by V sounds as
/// G4), differs from one without, and comes back as written with the field off.
/// A code pattern on the synth, bounced: its notes come from the text, a named note keeps its
/// pitch under the chord field's V.
fn smoke_pattern() -> Res<String> {
    use crate::model::chords::{self, Kind as Chord, Role, Rule, Scale, Voicing};
    use crate::pattern::notes::{Kind, Target, generate};
    let mut s = Studio::new()?;
    s.action("setup", |s, k| s.set_mute(k, s.drums, true))?;
    let c = crate::pattern::compile("c4", false).map_err(|e| e.msg)?.ok_or("an empty pattern")?;
    let scale = crate::model::render::ScaleMap::new(0, "major");
    let (gens, passes) = generate(
        &c,
        &Target { bar: s.ticks_per_bar(), bars: s.bars(), kind: Kind::Inst { scale: &scale, shapes: &[] }, velocity: crate::studio::VELOCITY },
    );
    check("one c4 a bar, one pass", gens.len() as i64 == s.bars() && passes == 1 && gens.iter().all(|g| g.pitch == 60 && g.verbatim))?;
    let clip = s.synth_clip;
    s.action("pattern", |s, k| s.replace_generated(k, clip, &gens))?;
    check("the generated layer reads back", s.generated_of(clip).len() == gens.len() && s.notes().is_empty())?;
    let scale = Scale::of(0, "major").ok_or("no c major")?;
    let chord = scale.chord(4, Chord::Triad, Voicing::Shell).ok_or("no v")?;
    s.chord_maps = vec![(s.synth, chords::maps(&scale, &chord, 0, Rule::Shift, Role::Follow).into())];
    let dir = crate::tempdir::TempDir::new("tangents-smoke-pattern");
    let r = (|| -> Res<f64> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let a = dir.join("p.wav");
        s.bounce(&a)?;
        let (w, rate) = crate::recording::read_wav(&a)?;
        let rate = f64::from(rate);
        let part = w.first().map(|c| c[(rate * 0.2) as usize..(rate * 0.6) as usize].to_vec()).unwrap_or_default();
        let f = fundamental(&part, rate, 150.0, 500.0);
        check(&format!("c4 sounds as written under V ({f:.1} Hz)"), (f / 261.63 - 1.0).abs() < 0.02)?;
        Ok(f)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let f = r?;
    Ok(format!("pattern: {} notes, c4 at {f:.0} Hz under V", gens.len()))
}

/// Custom kits: a zip of made-up sounds (two kicks, a snare, and what an archive also holds)
/// sorted by the importer, saved as a kit in a kits folder and read back, played by the drum
/// sampler with each hit's variation, then taken away: silence, and nothing breaks.
fn smoke_kits() -> Res<String> {
    use crate::kits::{self, Kit, Source, Store, import};
    use std::io::Write;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-kits");
    let mut s = Studio::new()?;
    let rate = s.engine.session().sample_rate.hz();
    let tone = |hz: f64| -> Res<Vec<u8>> {
        let n = rate as usize / 2;
        let x: Vec<f32> =
            (0..n).map(|i| (0.6 * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() * (1.0 - i as f64 / n as f64)) as f32).collect();
        let p = dir.join(format!("{hz}.wav"));
        crate::audio_tracks::fixtures::write_wav(&p, &x, rate)?;
        std::fs::read(&p).map_err(|e| e.to_string())
    };
    let zip_path = dir.join("Smoke Kit.zip");
    {
        let f = std::fs::File::create(&zip_path).map_err(|e| e.to_string())?;
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in [
            ("Smoke Kit/Kick 1.wav", tone(110.0)?),
            ("Smoke Kit/Kick 2.WAV", tone(220.0)?),
            ("Smoke Kit/Snare.wav", tone(330.0)?),
            ("Smoke Kit/readme.txt", b"made up".to_vec()),
            ("__MACOSX/Smoke Kit/._Kick 1.wav", b"fork".to_vec()),
        ] {
            z.start_file(name, opts).map_err(|e| e.to_string())?;
            z.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
    }
    let g = import::gather(std::slice::from_ref(&zip_path.to_path_buf()));
    let p = import::propose(&g, Some(0), &mut |item| {
        let b = item.source.read().ok()?;
        kits::decode(item.name(), &b).ok().map(|d| import::listen(&d))
    });
    check(
        &format!("the zip is named and sorted ({:?})", p.instruments.iter().map(|i| (i.row, i.items.len())).collect::<Vec<_>>()),
        g.name == "Smoke Kit" && p.tray.is_empty(),
    )?;
    let kick = p.instruments.iter().find(|i| i.row == 0).ok_or("no kick proposed")?;
    check("two kick variations, in order", kick.items.len() == 2 && g.items[kick.items[0]].stem() == "Kick 1")?;
    let store = Store::new(&dir.join("data"));
    let mut kit = Kit::new(Store::new_id(), store.free_number(), &g.name);
    kit.instruments.clear();
    let mut sources = Vec::new();
    for x in &p.instruments {
        let names: Vec<String> = x.items.iter().map(|k| g.items[*k].name().to_string()).collect();
        kit.instruments.push(kits::Instrument { name: x.name.clone(), alias: x.alias.clone(), row: x.row, samples: names });
        sources.push(x.items.iter().map(|k| g.items[*k].source.clone()).collect::<Vec<Source>>());
    }
    store.save(&kit, &sources)?;
    let kit = store.load(&kit.id)?;
    check("the kit reads back from its folder", kit.variations(0) == 2 && kit.variations(1) == 1)?;
    let bad = kits::publish(&store, &kit);
    check("every sound decodes", bad.is_empty())?;
    let sampler = crate::model::drums::DRUM_SAMPLER;
    let number = kit.number;
    s.action("kit", |s, k| {
        if s.instrument(s.drums).as_deref() != Some(sampler) {
            s.set_drum_instrument(k, sampler)?;
        }
        s.set_drum_param(k, "kit", soundcraft_dsp::plugins::drum_sampler::CUSTOM_KIT as f32)?;
        s.set_drum_param(k, "custom", number as f32)?;
        s.set_mute(k, s.synth, true)
    })?;
    let t = s.drums;
    let old: Vec<(usize, i64)> = s.drum_hits_full(t).iter().map(|h| (h.0, h.1)).collect();
    let bar = s.ticks_per_bar();
    s.action("hits", |s, k| {
        s.delete_drum_hits(k, t, &old)?;
        // A new project is one bar: the second hit half way.
        s.add_drum_hits(k, t, &[(0, 0, 960, 100, 0), (0, bar / 2, 960, 100, 1)])
    })?;
    let wav = dir.join("kits.wav");
    s.bounce(&wav)?;
    let (w, r) = crate::recording::read_wav(&wav)?;
    let r = f64::from(r);
    let bar_s = s.bar_seconds();
    let left = w.first().ok_or("no audio")?;
    let at = |sec: f64| left.get((r * sec) as usize..(r * (sec + 0.2)) as usize).map(<[f32]>::to_vec).ok_or("the bounce is too short");
    let (f0, f1) = (fundamental(&at(0.02)?, r, 80.0, 400.0), fundamental(&at(bar_s / 2.0 + 0.02)?, r, 80.0, 400.0));
    check(
        &format!("each hit plays its variation ({f0:.0} Hz, then {f1:.0} Hz)"),
        (f0 / 110.0 - 1.0).abs() < 0.05 && (f1 / 220.0 - 1.0).abs() < 0.05,
    )?;
    kits::withdraw(number);
    s.bounce(&wav)?;
    let (w, _) = crate::recording::read_wav(&wav)?;
    let peak = w.first().map_or(0.0, |c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())));
    check("a kit taken away is silence", peak < 1.0e-3)?;
    Ok(format!("kits: {} instruments from a zip, variations at {f0:.0}/{f1:.0} Hz", kit.instruments.len()))
}

fn smoke_chords() -> Res<String> {
    use crate::model::chords::{self, Kind, Role, Rule, Scale, Voicing};
    let mut s = Studio::new()?;
    s.action("setup", |s, k| {
        s.set_mute(k, s.drums, true)?;
        s.add_note(k, &NoteKey { pitch: 60, start: 0, length: 4 * soundcraft_time::TICKS_PER_QUARTER })
    })?;
    let dir = crate::tempdir::TempDir::new("tangents-smoke-chords");
    let r = (|| -> Res<(f64, f64)> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let (a, b) = (dir.join("off.wav"), dir.join("v.wav"));
        s.bounce(&a)?;
        let scale = Scale::of(0, "major").ok_or("no c major")?;
        let chord = scale.chord(4, Kind::Triad, Voicing::Shell).ok_or("no v")?;
        let maps = chords::maps(&scale, &chord, 0, Rule::Shift, Role::Follow);
        check("C4 shifts to G4", maps.strong[60] == 67)?;
        s.chord_maps = vec![(s.synth, maps.into())];
        s.bounce(&b)?;
        let (wa, ra) = crate::recording::read_wav(&a)?;
        let (wb, _) = crate::recording::read_wav(&b)?;
        check(
            "a bounce with a chord differs from one without, at the same length",
            wa.len() == wb.len() && wa.first().map(Vec::len) == wb.first().map(Vec::len) && wa != wb,
        )?;
        let rate = f64::from(ra);
        let part = |w: &[Vec<f32>]| w.first().map(|c| c[(rate * 0.2) as usize..(rate * 0.6) as usize].to_vec()).unwrap_or_default();
        let (fa, fb) = (fundamental(&part(&wa), rate, 150.0, 500.0), fundamental(&part(&wb), rate, 150.0, 500.0));
        check(&format!("as written C4 ({fa:.1} Hz), with V G4 ({fb:.1} Hz)"), (fa / 261.63 - 1.0).abs() < 0.02 && (fb / 392.0 - 1.0).abs() < 0.02)?;
        Ok((fa, fb))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let (fa, fb) = r?;
    Ok(format!("chords: bounce {fa:.0} Hz as written, {fb:.0} Hz under V"))
}

/// Song parts (see `model::sections`): part A plays I then V, a bar each, on its own two-bar
/// loop over a one-bar arrangement; what each pass of the arrangement plays (bounced with the
/// chord in force then) follows it: C4 on the first and third pass, B3 (V's nearest tone) on
/// the second, and differs from the chords off; a mixdown of the part's whole cycle (two loops,
/// the change told on its sample) plays C4 then B3.
fn smoke_parts() -> Res<String> {
    use crate::model::chords::{self, Kind, Pick, Role, Rule, Voicing};
    use crate::model::sections::{Run, Section, Sounding, Step};
    let mut s = Studio::new()?;
    s.action("setup", |s, k| {
        s.set_mute(k, s.drums, true)?;
        s.set_bars(k, 1)?;
        s.add_note(k, &NoteKey { pitch: 60, start: 0, length: 4 * soundcraft_time::TICKS_PER_QUARTER })
    })?;
    let chord = |degree| Sounding { pick: Some(Pick { degree, kind: Kind::Triad, mode: None, abs: None }), root: 0, mode: "major".into(), own: None };
    let a = Section { id: 1, name: "A".into(), beats: 8.0, steps: vec![Step { at: 0.0, sound: chord(0) }, Step { at: 4.0, sound: chord(4) }] };
    let run = Run::of(&a, 0.0);
    let dir = crate::tempdir::TempDir::new("tangents-smoke-parts");
    let r = (|| -> Res<Vec<f64>> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut heard = Vec::new();
        for pass in 0..3 {
            let sounding = run.at(f64::from(pass) * 4.0 + 0.5).ok_or("no step")?;
            let pick = sounding.pick.as_ref().ok_or("off")?;
            let (scale, c) = chords::realise(pick, sounding.root, &sounding.mode, Voicing::Shell).ok_or("no chord")?;
            s.chord_maps = vec![(s.synth, chords::maps(&scale, &c, 0, Rule::Snap, Role::Follow).into())];
            let f = dir.join(format!("pass{pass}.wav"));
            s.bounce(&f)?;
            let (w, rate) = crate::recording::read_wav(&f)?;
            let rate = f64::from(rate);
            let part = w.first().map(|c| c[(rate * 0.2) as usize..(rate * 0.6) as usize].to_vec()).unwrap_or_default();
            heard.push(fundamental(&part, rate, 150.0, 500.0));
        }
        // The mixdown of one whole cycle (two loops in one file, as the app makes it while A
        // plays): I from the start, V from the second loop's first sample on.
        let mapped = |degree: usize| -> Res<soundcraft_mix::PitchMap> {
            let (scale, c) = chords::realise(&Pick { degree, kind: Kind::Triad, mode: None, abs: None }, 0, "major", Voicing::Shell).ok_or("no chord")?;
            let m = chords::maps(&scale, &c, 0, Rule::Snap, Role::Follow);
            Ok(soundcraft_mix::PitchMap { weak: m.weak, strong: m.strong })
        };
        let spb = s.samples_at(soundcraft_time::TICKS_PER_QUARTER) as f64;
        let change = soundcraft_mix::PitchChange { at: (4.0 * spb).round() as i64, track: s.synth, maps: mapped(4)?, notes: None, lead: None };
        let f = dir.join("cycle.wav");
        s.export_job(&f, 2, 0.5, &[])?.with_pitch_plan(&[(s.synth, mapped(0)?)], vec![change]).run().map_err(|e| e.to_string())?;
        let (w, rate) = crate::recording::read_wav(&f)?;
        let (start, end) = s.loop_range();
        let pass = (end - start) as usize;
        let rate = f64::from(rate);
        let at = |k: usize| w.first().and_then(|c| c.get(k * pass + (rate * 0.2) as usize..k * pass + (rate * 0.6) as usize)).map(<[f32]>::to_vec);
        let cycle = [fundamental(&at(0).ok_or("short")?, rate, 150.0, 500.0), fundamental(&at(1).ok_or("short")?, rate, 150.0, 500.0)];
        check(
            &format!("a mixdown of the whole cycle plays C4 then B3 ({:.1}, {:.1} Hz)", cycle[0], cycle[1]),
            (cycle[0] / heard[0] - 1.0).abs() < 0.01 && (cycle[1] / heard[1] - 1.0).abs() < 0.01 && w[0].len() >= 2 * pass,
        )?;
        s.chord_maps.clear();
        let off = dir.join("off.wav");
        s.bounce(&off)?;
        let v = crate::recording::read_wav(&dir.join("pass1.wav"))?.0;
        check("a bounce under the part's V differs from the chords off", crate::recording::read_wav(&off)?.0 != v)?;
        let near = |f: f64, want: f64| (f / want - 1.0).abs() < 0.02;
        check(
            &format!("passes 1, 2, 3 play C4, B3, C4 ({:.1}, {:.1}, {:.1} Hz)", heard[0], heard[1], heard[2]),
            near(heard[0], 261.63) && near(heard[1], 246.94) && near(heard[2], 261.63),
        )?;
        Ok(heard)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let heard = r?;
    Ok(format!(
        "parts: A plays I–V over 2 bars across a 1-bar loop ({:.0}, {:.0}, {:.0} Hz), bounce differs from off, a mixdown of a whole cycle follows it",
        heard[0], heard[1], heard[2]
    ))
}

/// A chord change's lead-in (see `soundcraft_mix::pitch_maps`), as a mixdown plays it: a one-bar
/// loop of C4 eighths, I then V by "shift" (C4 to G4), V in on the second loop's first beat
/// with a quarter-note lead-in (four sixteenth steps through C major): the eighths on the
/// lead-in's first and third step play D4 and F4, the change G4; without a lead-in C4 to the
/// change.
fn smoke_lead_in() -> Res<String> {
    let dir = crate::tempdir::TempDir::new("tangents-smoke-lead");
    let r = (|| -> Res<[f64; 4]> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let f = dir.join("lead.wav");
        let phrase = LeadPhrase { eighths: vec![60], held: None, bars: 1, rule: crate::model::chords::Rule::Shift };
        lead_demo(&f, &phrase, 1.0, false, 2)?;
        let (w, rate) = crate::recording::read_wav(&f)?;
        let rate = f64::from(rate);
        let beat = rate * 0.5;
        // A note's middle (an eighth is 0.25 s at 120 bpm).
        let at = |b: f64| -> Res<f64> {
            let i = (b * beat) as usize + (rate * 0.03) as usize;
            let part = w.first().and_then(|c| c.get(i..i + (rate * 0.18) as usize)).ok_or("short")?;
            Ok(fundamental(part, rate, 150.0, 500.0))
        };
        let heard = [at(2.5)?, at(3.0)?, at(3.5)?, at(4.0)?];
        let near = |f: f64, want: f64| (f / want - 1.0).abs() < 0.02;
        check(
            &format!("before the lead-in C4, in it D4 and F4, at the change G4 ({:.1}, {:.1}, {:.1}, {:.1} Hz)", heard[0], heard[1], heard[2], heard[3]),
            near(heard[0], 261.63) && near(heard[1], 293.66) && near(heard[2], 349.23) && near(heard[3], 392.0),
        )?;
        Ok(heard)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let h = r?;
    Ok(format!("lead-in: C4 {:.0} Hz, passing D4 {:.0} Hz and F4 {:.0} Hz, lands on G4 {:.0} Hz at the change", h[0], h[1], h[2], h[3]))
}

/// A phrase for [`lead_demo`]: eighths cycling through `eighths` (MIDI pitches) over `bars`
/// bars, a long note `held` (pitch, from beat, beats) if any, re-pitched by `rule`.
pub struct LeadPhrase {
    pub eighths: Vec<u8>,
    pub held: Option<(u8, f64, f64)>,
    pub bars: i64,
    pub rule: crate::model::chords::Rule,
}

/// A mixdown of `phrase` in C major over `passes` loops of it, a bar each of I and V in turn
/// (the change on every bar line after the first), each change approached by a lead-in
/// `lead` beats long (0: none; sixteenth steps), held notes moving too with `held`, written to
/// `path`: as the app's mixdown of a part plays it (see `app::export::chord_plan`).
pub fn lead_demo(path: &std::path::Path, phrase: &LeadPhrase, lead: f64, held: bool, passes: u32) -> Res<()> {
    use crate::model::chords::{self, Kind, Pick, Role, Voicing};
    let q = soundcraft_time::TICKS_PER_QUARTER;
    let mut s = Studio::new()?;
    s.action("setup", |s, k| {
        s.set_mute(k, s.drums, true)?;
        s.set_bars(k, phrase.bars)?;
        let n = phrase.bars * 8;
        for i in 0..n {
            let pitch = phrase.eighths[(i as usize) % phrase.eighths.len().max(1)];
            s.add_note(k, &NoteKey { pitch, start: i * q / 2, length: q / 2 - q / 16 })?;
        }
        if let Some((pitch, from, beats)) = phrase.held {
            s.add_note(k, &NoteKey { pitch, start: (from * q as f64) as i64, length: (beats * q as f64) as i64 })?;
        }
        Ok(())
    })?;
    let scale = chords::Scale::of(0, "major").ok_or("no c major")?;
    let mapped = |degree: usize| -> Res<soundcraft_mix::PitchMap> {
        let (sc, c) = chords::realise(&Pick { degree, kind: Kind::Triad, mode: None, abs: None }, 0, "major", Voicing::Shell).ok_or("no chord")?;
        let m = chords::maps(&sc, &c, 0, phrase.rule, Role::Follow);
        Ok(soundcraft_mix::PitchMap { weak: m.weak, strong: m.strong })
    };
    let spb = s.samples_at(q) as f64;
    let bars = i64::from(passes) * phrase.bars;
    let mut changes = Vec::new();
    for b in 1..bars {
        let beat = (b * 4) as f64;
        let at = (beat * spb).round() as i64;
        let lead = chords::lead_window(lead, 4.0, spb).map(|(len, steps)| soundcraft_mix::PitchLead { from: at - len, steps, scale: scale.mask(), held });
        changes.push(soundcraft_mix::PitchChange { at, track: s.synth, maps: mapped(if b % 2 == 1 { 4 } else { 0 })?, notes: None, lead });
    }
    s.export_job(path, passes, 0.5, &[])?.with_pitch_plan(&[(s.synth, mapped(0)?)], changes).run().map_err(|e| e.to_string())?;
    Ok(())
}

/// The lead-in demo (see [`lead_demo`]): the same I–V phrase with the lead-in off, an eighth, a
/// quarter, and an eighth with held notes moving, into `TANGENTS_DEMO_DIR`.
#[cfg(test)]
#[test]
#[ignore = "writes demo files; run by hand"]
fn lead_in_demo_files() {
    let Some(dir) = std::env::var_os("TANGENTS_DEMO_DIR").map(std::path::PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).unwrap();
    // An arpeggio of eighths and, across each change, a long E4 (beat 2 to beat 6 of each two bars).
    let phrase = LeadPhrase { eighths: vec![60, 64, 67, 72, 67, 64], held: Some((52, 2.0, 4.0)), bars: 2, rule: crate::model::chords::Rule::Shift };
    for (name, lead, held) in [("lead-off", 0.0, false), ("lead-1-8", 0.5, false), ("lead-1-4", 1.0, false), ("lead-1-8-held", 0.5, true)] {
        lead_demo(&dir.join(format!("{name}.wav")), &phrase, lead, held, 2).unwrap();
    }
}

/// Chord and part selectors and the mixdowns a project keeps: a swept controller picks each
/// option of eight once (equal zones) and a wobble at an edge changes nothing (hysteresis); a
/// matrix row on the chord saves and reads back; a mixdown is rendered, its length read from
/// the file, recorded in a project's tangents file in a store, listed back with it (the tile's
/// counter), and an old tangents file reads with none.
fn smoke_mixdowns() -> Res<String> {
    use crate::model::artifacts::{self, Artifact, ArtifactKind};
    use crate::model::matrix::{Matrix, Source, Target, What, zone};
    let mut held = None;
    let mut picked = Vec::new();
    for i in 0..=1000 {
        let z = zone(i as f32 / 1000.0, 8, held);
        if held != Some(z) {
            picked.push(z);
        }
        held = Some(z);
    }
    check(&format!("a sweep picks each of 8 once ({picked:?})"), picked == (0..8).collect::<Vec<_>>())?;
    let edge = 5.0 / 8.0;
    let wobble: Vec<usize> = [edge - 0.004, edge + 0.004, edge - 0.003, edge + 0.003].iter().map(|v| zone(*v, 8, Some(4))).collect();
    check("a wobble at an edge holds its option", wobble.iter().all(|z| *z == 4))?;
    let mut m = Matrix::default();
    let c = m.add_curve();
    m.add_row(Source::Curve { id: c }, vec![Target { track: 0, what: What::Chord }, Target { track: 0, what: What::Part }]).ok_or("no row")?;
    let back: Matrix = serde_json::from_str(&serde_json::to_string(&m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    check("chord and part targets read back", back == m)?;

    let dir = crate::tempdir::TempDir::new("tangents-smoke-mixdowns");
    let r = (|| -> Res<(f64, usize)> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut s = Studio::new()?;
        s.action("bars", |s, k| s.set_bars(k, 1))?;
        let wav = dir.join("mixdown.wav");
        s.export_job(&wav, 1, 0.5, &[])?.run().map_err(|e| e.to_string())?;
        let secs = artifacts::wav_seconds(&wav).ok_or("no length")?;
        let (w, rate) = crate::recording::read_wav(&wav)?;
        check("its length is the file's", (secs - w[0].len() as f64 / f64::from(rate)).abs() < 1e-6)?;
        let store = crate::model::project::Store::new(dir.join("data"));
        let mut meta = crate::model::project::ProjectFile::new(crate::model::project::new_id(), 1);
        let a = Artifact { id: crate::history::new_step_id(), kind: ArtifactKind::Mixdown, path: wav.to_string_lossy().into_owned(), created: 2, seconds: secs, part: Some("A".into()), step: None };
        meta.artifacts = vec![a.clone(), Artifact { id: "2".into(), ..a.clone() }];
        std::fs::create_dir_all(store.dir(&meta.id)).map_err(|e| e.to_string())?;
        std::fs::write(store.session_path(&meta.id), "{}").map_err(|e| e.to_string())?;
        store.write(&meta)?;
        let listed = store.list();
        let n = listed.first().map_or(0, |m| m.artifacts.len());
        check("the projects list reads them", n == 2 && artifacts::summary(&listed[0].artifacts) == "2 mixdowns" && listed[0].artifacts[0].present())?;
        let mut old = serde_json::to_value(&meta).map_err(|e| e.to_string())?;
        old.as_object_mut().ok_or("not an object")?.remove("artifacts");
        let old: crate::model::project::ProjectFile = serde_json::from_value(old).map_err(|e| e.to_string())?;
        check("an old tangents file reads with none", old.artifacts.is_empty())?;
        Ok((secs, n))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let (secs, n) = r?;
    Ok(format!(
        "mixdowns: a selector sweeps 8 options once each and holds at its edges, chord/part rows read back, a {secs:.1} s mixdown recorded and {n} listed with its project, old files read"
    ))
}

/// The loudest peaks (synth track, drum track, main) over `ms` milliseconds.
fn listen(player: &Player, studio: &Studio, ms: u64) -> (f32, f32, f32) {
    let mut snap = MeterSnapshot::default();
    let (mut synth, mut drums, mut main) = (0.0_f32, 0.0_f32, 0.0_f32);
    let peak = |snap: &MeterSnapshot, t: TrackId| snap.tracks.get(&t).map_or(0.0, |m| m.peak[0].max(m.peak[1]));
    for _ in 0..ms / 50 {
        std::thread::sleep(Duration::from_millis(50));
        let _ = player.idle();
        if player.take_meters(&mut snap) {
            synth = synth.max(peak(&snap, studio.synth));
            drums = drums.max(peak(&snap, studio.drums));
            main = main.max(snap.main.peak[0]).max(snap.main.peak[1]);
        }
    }
    (synth, drums, main)
}

fn play(player: &Player, studio: &Studio, label: &str) -> (f32, f32) {
    let (a, b) = studio.loop_range();
    player.update_session(studio.engine.session_arc());
    player.play(a, None, Some(soundcraft_time::Range::new(a, b)));
    // The first second warms up (a hosted plugin may load its samples); the second is measured.
    let _ = listen(player, studio, 1000);
    let (synth, drums, main) = listen(player, studio, 2000);
    player.stop();
    std::thread::sleep(Duration::from_millis(300));
    println!(
        "probe {label}: synth track peak {synth:.4}, drum track peak {drums:.4}, main {main:.4}, instruments {:?} / {:?}, trouble {:?}",
        studio.instrument(studio.synth),
        studio.instrument(studio.drums),
        player.trouble()
    );
    (synth, drums)
}

/// Live MIDI into a stopped player (what auditions do): the synth plays a note, the drum track a
/// snare, each on its own channel.
fn audition(player: &Player, studio: &Studio) -> (f32, f32) {
    // As the app's auditions do (see `app::audition`): one stand-in input port.
    let port_name = crate::studio::AUDITION_PORT;
    let inputs = soundcraft_playback::midi::MidiInputs::with_port_names(Vec::new(), vec![port_name.into()]);
    let feed = Arc::clone(inputs.feed());
    let port = feed.ports().assign(port_name);
    player.set_midi(Arc::clone(&feed));
    player.set_live_targets(studio.live_targets());
    let (synth_ch, drum_ch) = (studio.audition_channel(studio.synth), studio.audition_channel(studio.drums));
    player.update_session(studio.engine.session_arc());
    std::thread::sleep(Duration::from_millis(100));
    feed.receive(port, &[0x90 | (synth_ch - 1), 60, 100]);
    let (synth, _, _) = listen(player, studio, 400);
    feed.receive(port, &[0x80 | (synth_ch - 1), 60, 0]);
    std::thread::sleep(Duration::from_millis(400));
    let _ = listen(player, studio, 100);
    let snare = studio.drum_map().note(1);
    feed.receive(port, &[0x90 | (drum_ch - 1), snare, 100]);
    let (synth_during_drum, drums, _) = listen(player, studio, 400);
    feed.receive(port, &[0x80 | (drum_ch - 1), snare, 0]);
    println!(
        "probe audition (stopped, live MIDI): synth note -> synth peak {synth:.4}; snare -> drum peak {drums:.4}, synth peak meanwhile {synth_during_drum:.4}"
    );
    (synth, drums)
}

/// Live playback reads instrument automation: a level lane quiet in the first bar and full in the
/// second shows on the synth track's meter. The lane is undone afterwards.
fn lane_live(player: &Player, studio: &mut Studio) -> bool {
    let bar = studio.ticks_per_bar();
    let r = studio.action("lane", |s, k| {
        s.add_point(k, "level", 0, -46.0)?;
        s.add_point(k, "level", bar - 1, -46.0)?;
        s.add_point(k, "level", bar, 0.0).map(drop)
    });
    if let Err(e) = r {
        println!("probe lane: {e}");
        return false;
    }
    let (a, b) = studio.loop_range();
    player.update_session(studio.engine.session_arc());
    player.play(a, None, Some(soundcraft_time::Range::new(a, b)));
    let bar_ms = (studio.samples_at(bar) * 1000 / 48_000).max(1) as u64;
    // Past the start, where the level is still gliding from its last value.
    let _ = listen(player, studio, 250);
    let (quiet, _, _) = listen(player, studio, bar_ms / 2);
    let _ = listen(player, studio, bar_ms.saturating_sub(250 + bar_ms / 2) + 150);
    let (loud, _, _) = listen(player, studio, bar_ms / 2);
    player.stop();
    std::thread::sleep(Duration::from_millis(300));
    let _ = studio.undo();
    player.update_session(studio.engine.session_arc());
    let ok = loud > quiet * 5.0 && loud > 0.0;
    println!(
        "probe lane (live): synth level lane -46 dB then 0 dB -> bar 1 peak {quiet:.4}, bar 2 peak {loud:.4}: {}",
        if ok { "applied" } else { "NOT applied" }
    );
    ok
}

/// A lane on a hosted instrument's parameter (Surge XT's global volume, by name) reaches it live.
fn hosted_lane(player: &Player, studio: &mut Studio, surge: &str) -> bool {
    let params = crate::app::lane_params(Some(surge));
    let Some(p) = params
        .iter()
        .find(|p| p.name.to_lowercase().contains("global volume"))
        .or_else(|| params.iter().find(|p| p.name.to_lowercase().contains("volume")))
    else {
        println!("probe hosted lane: no volume parameter among {} parameters", params.len());
        return false;
    };
    println!("probe hosted lane: {} of {} parameters listed; automating `{}` (id {}, {}..{})", surge, params.len(), p.name, p.id, p.min, p.max);
    let (id, lo, hi) = (p.id.to_string(), p.min, p.default.max(p.min + (p.max - p.min) * 0.7));
    let bar = studio.ticks_per_bar();
    let r = studio.action("hosted", |s, k| {
        s.set_mute(k, s.drums, true)?;
        s.set_mute(k, s.synth, false)?;
        s.set_synth_instrument(k, surge)?;
        s.add_point(k, &id, 0, lo)?;
        s.add_point(k, &id, bar - 1, lo)?;
        s.add_point(k, &id, bar, hi).map(drop)
    });
    if let Err(e) = r {
        println!("probe hosted lane: {e}");
        return false;
    }
    let (a, b) = studio.loop_range();
    player.update_session(studio.engine.session_arc());
    // A hosted plugin loads first: one pass to warm up, then measure the next.
    player.play(a, None, Some(soundcraft_time::Range::new(a, b)));
    let bar_ms = (studio.samples_at(bar) * 1000 / 48_000).max(1) as u64;
    let _ = listen(player, studio, bar_ms * 2 + 250);
    let (quiet, _, _) = listen(player, studio, bar_ms / 2);
    let _ = listen(player, studio, bar_ms.saturating_sub(250 + bar_ms / 2) + 150);
    let (loud, _, _) = listen(player, studio, bar_ms / 2);
    player.stop();
    std::thread::sleep(Duration::from_millis(300));
    let ok = loud > quiet * 2.0 && loud > 0.0;
    println!("probe hosted lane (live): bar 1 peak {quiet:.4}, bar 2 peak {loud:.4}: {}", if ok { "applied" } else { "NOT applied" });
    ok
}

/// Drum row mutes while playing: muting every row with hits silences the drum track's meter and
/// unmuting the kick brings it back, without stopping or restarting playback. The player must
/// have the studio's pitch filter (`Player::set_note_mutes`).
fn row_mutes_live(player: &Player, studio: &mut Studio, label: &str) -> bool {
    let rows: Vec<usize> = {
        let mut r: Vec<usize> = studio.drum_hits().iter().map(|h| h.0).collect();
        r.sort_unstable();
        r.dedup();
        r
    };
    let (a, b) = studio.loop_range();
    player.update_session(studio.engine.session_arc());
    player.play(a, None, Some(soundcraft_time::Range::new(a, b)));
    // Warm up (a hosted plugin loads), then measure.
    let _ = listen(player, studio, 1500);
    let (_, all, _) = listen(player, studio, 1500);
    let set = |studio: &mut Studio, on: bool| {
        for &r in &rows {
            if studio.row_mutes()[r] != on {
                studio.toggle_row_mute(r);
            }
        }
    };
    set(studio, true);
    // Let what was already struck ring out.
    let _ = listen(player, studio, 600);
    let (_, muted, _) = listen(player, studio, 1500);
    let mid = player.position();
    studio.toggle_row_mute(0);
    let (_, kick, _) = listen(player, studio, 1500);
    let playing = player.is_playing();
    let moved = player.position() != mid;
    player.stop();
    std::thread::sleep(Duration::from_millis(300));
    set(studio, false);
    let ok = all > 0.0 && muted < all * 0.01 && kick > all * 0.1 && playing && moved;
    println!(
        "probe row mutes (live, {label}): rows {rows:?} -> drum peak {all:.4}; all muted {muted:.4}; kick unmuted {kick:.4}; still playing {playing}: {}",
        if ok { "applied" } else { "NOT applied" }
    );
    ok
}

pub fn probe() -> ExitCode {
    let mut studio = match Studio::new().and_then(|mut s| crate::demo::fill(&mut s).map(|()| s)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("probe: {e}");
            return ExitCode::FAILURE;
        }
    };
    let player = Player::new(studio.engine.session_arc());
    player.set_note_mutes(studio.note_mutes());
    println!("probe: output {:?} at {} Hz (silent clock: {})", player.device_name, player.device_rate, player.silent);
    let (synth, drums) = play(&player, &studio, "built-in synth and drum synth");
    let (a_synth, a_drums) = audition(&player, &studio);
    let lane = lane_live(&player, &mut studio);
    // Row mutes on the built-in sampled kit, the synth track out of the way.
    let _ = studio.action("mute", |s, k| s.set_mute(k, s.synth, true));
    let sampler = crate::model::drums::DRUM_SAMPLER;
    let mutes = studio.action("kit", |s, k| s.set_drum_instrument(k, sampler)).is_ok() && row_mutes_live(&player, &mut studio, sampler);
    let mut ok = synth > 0.0 && drums > 0.0 && a_synth > 0.0 && a_drums > 0.0 && lane && mutes;
    // A hosted plugin as the drum instrument: the hits (on the General MIDI map) reach it.
    let hosted = studio.hosted_instruments();
    println!("probe: {} hosted instruments: {:?}", hosted.len(), hosted.iter().map(|p| p.name.as_str()).collect::<Vec<_>>());
    // Drum plugins (by name), and Surge XT, which is not one: it only proves the routing.
    let drummy = |n: &str| ["drum", "sitala", "kit", "808", "909", "beat"].iter().any(|w| n.to_lowercase().contains(w));
    let mut tried: Vec<&crate::studio::Plugin> = hosted.iter().filter(|p| drummy(&p.name)).collect();
    let surge = studio.find_surge_vst3();
    tried.extend(hosted.iter().find(|p| Some(&p.id) == surge.as_ref()));
    if tried.is_empty() {
        println!("probe: no hosted instrument installed: the hosted drum path was not tried");
    }
    // Only the drums, so the drum track's meter is the plugin's own output.
    let _ = studio.action("mute", |s, k| s.set_mute(k, s.synth, true));
    let mut any = tried.is_empty();
    for p in tried {
        let id = p.id.clone();
        if let Err(e) = studio.action("drums", |s, k| s.set_drum_instrument(k, &id)) {
            println!("probe: switching the drum instrument to {} failed: {e}", p.name);
            continue;
        }
        let (_, d) = play(&player, &studio, &format!("{} as the drum instrument", p.name));
        any |= d > 0.0;
    }
    ok &= any;
    // Row mutes on a hosted drum instrument (Surge XT plays the hits as notes).
    if let Some(surge) = &surge {
        let id = surge.clone();
        ok &= studio.action("drums", |s, k| s.set_drum_instrument(k, &id)).is_ok() && row_mutes_live(&player, &mut studio, "Surge XT");
    }
    if let Some(surge) = surge {
        ok &= hosted_lane(&player, &mut studio, &surge);
    }
    drop(player);
    println!("probe: {}", if ok { "ok" } else { "SILENT somewhere (see above)" });
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
