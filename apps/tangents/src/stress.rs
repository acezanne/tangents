//! `tangents --stress [--frames N] [--seconds S] [--json <file>] [scenario]...`: how much the
//! audio path takes before it would glitch.
//!
//! Each scenario builds a session, plays it round a loop through a driven player (the device
//! callback's own code run block by block here: no device, no clock) and times every callback
//! against its buffer period. A callback's load is its render time as a share of the time its
//! buffer lasts; at 1.0 it overran, which on a device is a dropout. The numbers are this
//! machine's, single-threaded as the audio callback is; run it on the machine that plays.
//!
//! Scenarios (none named: all of them):
//! - `voices`: one track of each built-in instrument holding chords of 1 to 128 notes;
//! - `tracks`: sixteen tracks of eight-note chords with the project's default effects;
//! - `scan`: a clip with many thousands of notes outside the loop (what scheduling costs);
//! - `black`: dense clusters, a few hundred notes a beat across sixteen tracks;
//! - `burst`: 128 notes struck on the same sample, every beat;
//! - `edit`: instruments and effects added while it plays (the callback that takes them in);
//! - `overload`: a machine too slow for the session (every callback's time is scaled up until
//!   it overruns), without and with the overload watchdog shedding notes.

use crate::studio::{Res, Studio};
use soundcraft_engine::model::soundcraft_midi::Note;
use soundcraft_engine::model::{ClipContent, Session, TrackId};
use soundcraft_mix::Watchdog;
use soundcraft_playback::Player;
use soundcraft_time::Range;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

/// One scenario's reading.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Reading {
    pub scenario: String,
    pub case: String,
    pub callbacks: usize,
    /// Mean, 99th percentile and worst callback load (1.0: the buffer period).
    pub mean: f64,
    pub p99: f64,
    pub worst: f64,
    /// Callbacks over their period.
    pub late: usize,
}

struct Opts {
    frames: usize,
    seconds: f64,
    json: Option<std::path::PathBuf>,
    names: Vec<String>,
}

const ALL: [&str; 7] = ["voices", "tracks", "scan", "black", "burst", "edit", "overload"];

fn opts(args: &[String]) -> Res<Opts> {
    let mut o = Opts { frames: 256, seconds: 4.0, json: None, names: Vec::new() };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--frames" => o.frames = it.next().and_then(|v| v.parse().ok()).filter(|n| (16..=8192).contains(n)).ok_or("--frames: 16 to 8192")?,
            "--seconds" => {
                o.seconds = it.next().and_then(|v| v.parse().ok()).filter(|s: &f64| *s > 0.0 && *s <= 600.0).ok_or("--seconds: up to 600")?
            }
            "--json" => o.json = Some(it.next().ok_or("--json: a file")?.into()),
            name if ALL.contains(&name) => o.names.push(name.to_string()),
            other => return Err(format!("unknown scenario or option `{other}` (scenarios: {})", ALL.join(", "))),
        }
    }
    if o.names.is_empty() {
        o.names = ALL.iter().map(|s| (*s).to_string()).collect();
    }
    Ok(o)
}

pub fn run(args: &[String]) -> ExitCode {
    let o = match opts(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("tangents --stress: {e}");
            return ExitCode::from(2);
        }
    };
    let mut all = Vec::new();
    for name in &o.names {
        let r = match name.as_str() {
            "voices" => voices(&o),
            "tracks" => tracks(&o),
            "scan" => scan(&o),
            "black" => black(&o),
            "burst" => burst(&o),
            "overload" => overload(&o),
            _ => edit(&o),
        };
        match r {
            Ok(mut readings) => {
                for r in &readings {
                    println!("{}", line(r));
                }
                all.append(&mut readings);
            }
            Err(e) => {
                eprintln!("tangents --stress: {name}: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(path) = &o.json {
        let text = serde_json::to_string_pretty(&all).unwrap_or_default();
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("tangents --stress: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn line(r: &Reading) -> String {
    format!(
        "{:<8} {:<44} mean {:>6.1}%  p99 {:>6.1}%  worst {:>6.1}%  late {}/{}",
        r.scenario,
        r.case,
        r.mean * 100.0,
        r.p99 * 100.0,
        r.worst * 100.0,
        r.late,
        r.callbacks
    )
}

/// Plays `session` round `looped` for `seconds` in buffers of `frames` and reads the callbacks'
/// loads. The first pass of the loop is played but not counted (pages are touched, tables
/// built). `during` runs before each counted callback (its index, the player): a scenario edits
/// the session there.
fn measure(session: Arc<Session>, looped: Range, o: &Opts, during: impl FnMut(usize, &Player)) -> (Vec<f64>, f64) {
    measure_slowed(session, looped, o, (1.0, None), during)
}

/// [`measure`] on a machine `slow` times slower (each callback's time is scaled; the loads read
/// are the scaled ones), with the overload watchdog `watchdog` told of them as a device callback
/// tells it.
fn measure_slowed(
    session: Arc<Session>,
    looped: Range,
    o: &Opts,
    (slow, watchdog): (f64, Option<Arc<Watchdog>>),
    mut during: impl FnMut(usize, &Player),
) -> (Vec<f64>, f64) {
    let rate = f64::from(session.sample_rate.hz());
    let (player, mut driver) = Player::driven(session);
    if let Some(w) = watchdog {
        player.set_watchdog(w);
    }
    let mut out = vec![0.0f32; o.frames * 2];
    player.play(looped.start, None, Some(looped));
    let warm = usize::try_from((looped.end - looped.start).max(0)).unwrap_or(0) / o.frames + 1;
    for _ in 0..warm {
        driver.render_into(&mut out);
    }
    let period = o.frames as f64 / rate;
    let n = ((o.seconds * rate) / o.frames as f64).ceil() as usize;
    let mut loads = Vec::with_capacity(n);
    let mut peak = 0.0f64;
    for i in 0..n {
        during(i, &player);
        let t = Instant::now();
        driver.render_into(&mut out);
        let took = t.elapsed().as_secs_f64() * slow;
        driver.note_load(took, o.frames);
        loads.push(took / period);
        peak = out.iter().fold(peak, |m, x| m.max(f64::from(x.abs())));
    }
    player.stop();
    (loads, peak)
}

fn reading(scenario: &str, case: String, mut loads: Vec<f64>) -> Reading {
    let callbacks = loads.len();
    let mean = loads.iter().sum::<f64>() / callbacks.max(1) as f64;
    let late = loads.iter().filter(|l| **l > 1.0).count();
    loads.sort_by(f64::total_cmp);
    let p99 = loads.get((callbacks * 99 / 100).min(callbacks.saturating_sub(1))).copied().unwrap_or(0.0);
    let worst = loads.last().copied().unwrap_or(0.0);
    Reading { scenario: scenario.into(), case, callbacks, mean, p99, worst, late }
}

/// The notes of track `t`'s first clip, replaced by `notes` (ticks from the clip's start).
fn set_notes(s: &mut Session, t: TrackId, notes: Vec<Note>) -> Res<()> {
    let clip = s.track_mut(t).and_then(|t| t.playlist_mut()).and_then(|p| p.clips.first_mut()).ok_or("the track has no clip")?;
    let ClipContent::Midi { sequence } = &mut clip.content else { return Err("not a note clip".into()) };
    sequence.notes = notes;
    sequence.sort();
    Ok(())
}

fn note(pitch: u8, start: i64, length: i64) -> Note {
    Note { pitch, velocity: 100, release_velocity: 64, channel: 0, start, length: length.max(1) }
}

/// A studio of `bars` bars with one instrument track per entry of `plugins` (the first replaces
/// the new project's synth), the session and the tracks.
fn studio_with(plugins: &[&str], bars: i64, project: bool) -> Res<(Studio, Vec<TrackId>)> {
    let mut s = if project { Studio::new_project()? } else { Studio::new()? };
    s.action("bars", |s, key| s.set_bars(key, bars))?;
    let mut tracks = Vec::new();
    for (i, plugin) in plugins.iter().enumerate() {
        if i > 0 {
            s.action("track", |s, key| s.add_instrument(key).map(drop))?;
        }
        let t = s.instruments().get(i).map(|x| x.track).ok_or("no instrument track")?;
        s.action("instrument", |s, key| s.put_instrument(key, t, plugin, None))?;
        tracks.push(t);
    }
    Ok((s, tracks))
}

/// The whole arrangement as a loop.
fn whole(s: &Studio) -> Range {
    Range { start: 0, end: s.samples_at(s.total_ticks()) }
}

/// `k` pitches spread over the keyboard from `low`.
fn chord(k: usize, low: u8) -> impl Iterator<Item = u8> {
    (0..k).map(move |i| low.saturating_add(u8::try_from(i * 96 / k.max(1)).unwrap_or(96)).min(127))
}

/// One track of each instrument, holding chords of `k` notes struck every bar.
fn voices(o: &Opts) -> Res<Vec<Reading>> {
    let mut out = Vec::new();
    for plugin in ["subtractive_synth", "tg-mid", "tg-piano", "tg-noise", "drum_sampler", "drum_synth"] {
        for k in [1usize, 8, 32, 64, 128] {
            let (s, tracks) = studio_with(&[plugin], 2, false)?;
            let bar = s.ticks_per_bar();
            let mut session = (*s.engine.session_arc()).clone();
            let notes = (0..2).flat_map(|b| chord(k, 24).map(move |p| note(p, b * bar, bar - 30))).collect();
            set_notes(&mut session, *tracks.first().ok_or("no track")?, notes)?;
            let (loads, peak) = measure(Arc::new(session), whole(&s), o, |_, _| {});
            if peak <= 0.0 {
                return Err(format!("{plugin}: silent"));
            }
            out.push(reading("voices", format!("{plugin} × {k} held"), loads));
        }
    }
    Ok(out)
}

/// Sixteen tracks (the most a project takes) of eight-note chords, with the new project's mix
/// (tg-basics a track, tg-space and tg-dub on the auxes, tg-brick on main).
fn tracks(o: &Opts) -> Res<Vec<Reading>> {
    let mut out = Vec::new();
    for n in [4usize, 8, 14] {
        let plugins: Vec<&str> = (0..n).map(|i| ["tg-mid", "subtractive_synth", "tg-piano"][i % 3]).collect();
        let (s, tracks) = studio_with(&plugins, 2, true)?;
        let bar = s.ticks_per_bar();
        let mut session = (*s.engine.session_arc()).clone();
        for (i, t) in tracks.iter().enumerate() {
            let low = 36 + u8::try_from(i % 3).unwrap_or(0) * 5;
            let notes = (0..8).flat_map(|q| chord(8, low).map(move |p| note(p, q * bar / 4, bar / 4 - 10))).collect();
            set_notes(&mut session, *t, notes)?;
        }
        let (loads, _) = measure(Arc::new(session), whole(&s), o, |_, _| {});
        out.push(reading("tracks", format!("{n} instruments × 8 notes + drums + mix"), loads));
    }
    Ok(out)
}

/// What the notes of a clip cost when they do not sound: the loop plays bar 1, the notes are
/// in the bars after it.
fn scan(o: &Opts) -> Res<Vec<Reading>> {
    let mut out = Vec::new();
    for n in [0usize, 10_000, 100_000, 500_000] {
        let (s, tracks) = studio_with(&["tg-mid"], 64, false)?;
        let bar = s.ticks_per_bar();
        let mut session = (*s.engine.session_arc()).clone();
        let span = 62 * bar;
        let notes = (0..n).map(|i| note(36 + u8::try_from(i % 48).unwrap_or(0), 2 * bar + (i as i64 * span) / n.max(1) as i64, 30)).collect();
        set_notes(&mut session, *tracks.first().ok_or("no track")?, notes)?;
        let looped = Range { start: 0, end: s.samples_at(bar) };
        let (loads, _) = measure(Arc::new(session), looped, o, |_, _| {});
        out.push(reading("scan", format!("{n} notes in the clip, none in the loop"), loads));
    }
    Ok(out)
}

/// Dense clusters: `per_beat` short notes a beat on every one of `n` tg-mid tracks.
fn black(o: &Opts) -> Res<Vec<Reading>> {
    let mut out = Vec::new();
    for (n, per_beat) in [(1usize, 64usize), (1, 256), (4, 256), (14, 256), (14, 1024)] {
        let plugins = vec!["tg-mid"; n];
        let (s, tracks) = studio_with(&plugins, 4, false)?;
        let beat = s.ticks_per_beat();
        let beats = 4 * s.ticks_per_bar() / beat;
        let mut session = (*s.engine.session_arc()).clone();
        for (ti, t) in tracks.iter().enumerate() {
            let notes = (0..beats)
                .flat_map(|b| {
                    (0..per_beat).map(move |i| {
                        let pitch = 24 + u8::try_from((i * 7 + ti * 3) % 84).unwrap_or(0);
                        note(pitch, b * beat + (i as i64 * beat) / per_beat as i64, beat / 2)
                    })
                })
                .collect();
            set_notes(&mut session, *t, notes)?;
        }
        let (loads, _) = measure(Arc::new(session), whole(&s), o, |_, _| {});
        out.push(reading("black", format!("{n} × tg-mid, {per_beat} notes a beat each"), loads));
    }
    Ok(out)
}

/// 128 notes struck on the very same sample, every beat.
fn burst(o: &Opts) -> Res<Vec<Reading>> {
    let mut out = Vec::new();
    for plugin in ["tg-mid", "subtractive_synth", "tg-piano"] {
        let (s, tracks) = studio_with(&[plugin], 1, false)?;
        let beat = s.ticks_per_beat();
        let mut session = (*s.engine.session_arc()).clone();
        let notes = (0..4).flat_map(|b| (0u8..128).map(move |p| note(p, b * beat, beat / 8))).collect();
        set_notes(&mut session, *tracks.first().ok_or("no track")?, notes)?;
        let (loads, _) = measure(Arc::new(session), whole(&s), o, |_, _| {});
        out.push(reading("burst", format!("{plugin}: 128 note-ons on one sample, each beat"), loads));
    }
    Ok(out)
}

/// What the callback that takes a new instrument or effect in costs: each is added while the
/// project plays, a second apart. The worst callback is the one that built it.
fn edit(o: &Opts) -> Res<Vec<Reading>> {
    let mut out = Vec::new();
    let per_second = (48_000 / o.frames).max(1);
    for plugin in ["subtractive_synth", "tg-mid", "tg-piano", "tg-noise", "drum_sampler"] {
        let (mut s, _) = studio_with(&["subtractive_synth"], 2, true)?;
        let looped = whole(&s);
        let mut added = 0usize;
        let (loads, _) = measure(s.engine.session_arc(), looped, o, |i, player| {
            if i % per_second == per_second / 2 && added < 3 {
                added += 1;
                let made = s.action("track", |s, key| {
                    s.add_instrument(key)?;
                    let t = s.instruments().last().map(|x| x.track).ok_or("no track")?;
                    s.put_instrument(key, t, plugin, None)
                });
                if made.is_ok() {
                    player.update_session(s.engine.session_arc());
                }
            }
        });
        out.push(reading("edit", format!("a {plugin} track added while playing (3×)"), loads));
    }
    for plugin in ["tg-space", "tg-dub", "tg-brick", "tg-tune", "tg-chop", "tg-sunnnnnnn", "tg-plate", "room_reverb"] {
        let (mut s, _) = studio_with(&["subtractive_synth"], 2, true)?;
        let looped = whole(&s);
        let mut added = 0usize;
        let (loads, _) = measure(s.engine.session_arc(), looped, o, |i, player| {
            if i % per_second == per_second / 2 && added < 3 {
                added += 1;
                if s.action("fx", |s, key| s.add_effect(key, crate::model::mix::Channel::Inst(0), plugin)).is_ok() {
                    player.update_session(s.engine.session_arc());
                }
            }
        });
        out.push(reading("edit", format!("{plugin} added to a track while playing (3×)"), loads));
    }
    Ok(out)
}

/// A drum track and eight synth tracks of 16-note chords struck every beat, plus one track of
/// single notes, on a machine slowed until the callbacks overrun: first as it is, then with the
/// overload watchdog (the drums protected, as the app protects them).
fn overload(o: &Opts) -> Res<Vec<Reading>> {
    let mut plugins = vec!["drum_sampler"];
    plugins.extend(["subtractive_synth"; 9]);
    let (s, tracks) = studio_with(&plugins, 2, false)?;
    let beat = s.ticks_per_beat();
    let beats = 2 * s.ticks_per_bar() / beat;
    let mut session = (*s.engine.session_arc()).clone();
    for (ti, t) in tracks.iter().enumerate() {
        let notes: Vec<Note> = match ti {
            0 => (0..beats * 2).map(|i| note(36 + u8::try_from(i % 3).unwrap_or(0) * 2, i * beat / 2, beat / 4)).collect(),
            9 => (0..beats).map(|b| note(72 + u8::try_from(b % 5).unwrap_or(0), b * beat, beat / 2)).collect(),
            _ => (0..beats).flat_map(|b| chord(16, 30 + u8::try_from(ti).unwrap_or(0)).map(move |p| note(p, b * beat, beat - 30))).collect(),
        };
        set_notes(&mut session, *t, notes)?;
    }
    let session = Arc::new(session);
    let (plain, _) = measure(Arc::clone(&session), whole(&s), o, |_, _| {});
    let mean = plain.iter().sum::<f64>() / plain.len().max(1) as f64;
    // Slow enough that the session as it is takes 105% of the buffer on average.
    let slow = 1.05 / mean.max(1e-6);
    let mut out = vec![reading("overload", "as measured (no slowdown)".into(), plain)];
    let (loads, _) = measure_slowed(Arc::clone(&session), whole(&s), o, (slow, None), |_, _| {});
    out.push(reading("overload", format!("{slow:.1}× slower machine, no watchdog"), loads));
    let w = Arc::new(Watchdog::new());
    if let Some(drums) = tracks.first() {
        w.protect(*drums, true);
    }
    let (loads, _) = measure_slowed(session, whole(&s), o, (slow, Some(Arc::clone(&w))), |_, _| {});
    out.push(reading("overload", format!("{slow:.1}× slower machine, watchdog shedding"), loads));
    let status = w.status();
    let shed = |i: usize| tracks.get(i).and_then(|t| status.tracks.iter().find(|x| x.track == *t)).map_or(0, |x| x.shed);
    println!(
        "overload the watchdog shed {} note-ons: drums {}, the single-note track {}, the chord tracks {:?}; ended {:?}",
        status.shed,
        shed(0),
        shed(9),
        (1..9).map(shed).collect::<Vec<_>>(),
        status.pressure
    );
    Ok(out)
}
