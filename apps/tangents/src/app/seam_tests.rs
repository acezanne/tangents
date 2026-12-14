//! Audio loops' seams crossfaded (see `soundcraft_mix`'s `seams`), in the app: a recorded take
//! in the lane's preview and kept, an imported loop, its window moved; on by default, a track
//! setting (an undo step) that reaches the player and the mixdown; one-shots left alone.

use crate::app::projects::Projects;
use crate::app::record::RecMsg;
use crate::app::{Message, Tangents};
use crate::model::audio::Mode;
use crate::model::project::Store;
use crate::model::settings::Window;
use crate::recording;
use crate::tempdir::TempDir;
use soundcraft_engine::model::{ClipContent, TrackId};
use soundcraft_playback::Player;
use soundcraft_playback::record::Recorder;

/// A sine cut mid-waveform wherever a whole bar ends (at 120 bpm, 48 kHz).
const HZ: f64 = 221.3;

/// The sine at sample `i`, from phase `at` (picked so that the bars' ends are far from the
/// beginning's value: a loud click as cut).
fn sine(i: i64, rate: u32, at: f64) -> f32 {
    (0.5 * (std::f64::consts::TAU * HZ * i as f64 / f64::from(rate) + at).sin()) as f32
}

/// An app on a project in a folder of its own.
fn app() -> (Tangents, TempDir) {
    let root = TempDir::new("tangents-seams");
    let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    four_bars(&mut a);
    (a, root)
}

/// `frames` of the arrangement played from its start through a driven player set up as the
/// app's (its tables), as a device plays it: the left channel, and [`SPARE`] more (the
/// output's own latency delays it).
fn live(a: &mut Tangents, frames: usize) -> Vec<f32> {
    a.studio.settle_stretches();
    let (player, mut driver) = Player::driven(a.studio.engine.session_arc());
    player.set_grains(a.studio.grains_arc());
    player.set_stretches(a.studio.stretch_table());
    player.set_free_run(std::sync::Arc::clone(&a.free_run));
    let (s, e) = a.studio.loop_range();
    player.play(s, None, Some(soundcraft_time::Range::new(s, e)));
    let mut out = Vec::new();
    while out.len() < frames + SPARE {
        out.extend(driver.render(512).chunks(2).map(|f| f[0]));
    }
    out.truncate(frames + SPARE);
    out
}

const SPARE: usize = 4_096;

/// How late `x` (played as cut, beginning with sound) comes out of the player: its first sound.
fn latency(x: &[f32]) -> usize {
    x.iter().position(|v| v.abs() > 1e-6).unwrap_or(0)
}

/// `n` samples of `x` from `lat` on.
fn from(x: &[f32], lat: usize, n: usize) -> Vec<f32> {
    x[lat..lat + n].to_vec()
}

/// The arrangement bounced (the mixdown): the left channel.
fn bounced(a: &mut Tangents, root: &TempDir) -> Vec<f32> {
    let wav = root.join("mix.wav");
    a.studio.bounce(&wav).unwrap();
    recording::read_wav(&wav).unwrap().0.remove(0)
}

/// Where track `t`'s loop wraps in the arrangement (its window's start comes round), samples.
fn seams(a: &Tangents, t: TrackId) -> Vec<usize> {
    let s = a.studio.engine.session();
    let clips = s.track(t).map(|x| x.clips().to_vec()).unwrap_or_default();
    let offset = |c: &soundcraft_engine::model::Clip| match c.content {
        ClipContent::Audio { offset, .. } => Some(offset),
        _ => None,
    };
    let first = clips.iter().filter_map(offset).min().unwrap_or(0);
    let mut at: Vec<usize> = clips.iter().filter(|c| c.start > 0 && offset(c) == Some(first)).map(|c| c.start as usize).collect();
    // And the arrangement's wrap (playing it twice).
    let total = a.studio.samples_at(a.studio.total_ticks()) as usize;
    at.extend(at.clone().into_iter().map(|x| x + total));
    at.extend([total, 2 * total]);
    at
}

/// The arrangement four bars long, its other tracks muted.
fn four_bars(a: &mut Tangents) {
    let r = a.studio.action("bars", |s, k| s.set_bars(k, 4));
    a.report(r);
    let others: Vec<TrackId> = a.studio.engine.session().tracks.iter().map(|t| t.id).collect();
    let r = a.studio.action("mute", |s, k| others.iter().try_for_each(|t| s.set_mute(k, *t, true)));
    a.report(r);
    a.sync();
}

/// The jump into sample `at` from the one before (none past the end).
fn jump(x: &[f32], at: usize) -> f32 {
    if at == 0 || at >= x.len() { 0.0 } else { (x[at] - x[at - 1]).abs() }
}

/// The largest jump anywhere in `x`.
fn roughest(x: &[f32]) -> f32 {
    (1..x.len()).map(|i| jump(x, i)).fold(0.0, f32::max)
}

/// The largest jump in `x` away from `seams` (more than 30 ms from each).
fn smooth(x: &[f32], seams: &[usize]) -> f32 {
    (1..x.len()).filter(|i| seams.iter().all(|s| i.abs_diff(*s) > 1_440)).map(|i| jump(x, i)).fold(0.0, f32::max)
}

#[test]
fn a_take_previewed_and_kept_loops_without_a_click_and_the_switch_reaches_the_mixdown() {
    let (mut a, root) = app();
    let _ = a.update(Message::AddAudio);
    let t = a.audio.first().map(|x| x.track).unwrap();
    let rate = a.studio.engine.session().sample_rate.hz();
    a.use_recorder(Recorder::detached(rate, 1));
    let bar = a.studio.samples_at(a.studio.ticks_per_bar());
    let origin = a.studio.samples_at(a.studio.loop_range().0);
    a.rec.fake_clock = Some((origin + bar / 2, 1_000_000_000));
    let _ = a.update(Message::Rec(RecMsg::Toggle(t.0)));
    let start = a.rec.take.as_ref().unwrap().start;
    // The input: the sine on the free clock, two bars and three quarters of it.
    let (h, ns) = a.rec.fake_clock.unwrap();
    let to = start + 2 * bar + bar * 3 / 4;
    let mut p = h;
    while p < to {
        let n = (to - p).min(4096);
        let data: Vec<f32> = (p..p + n).map(|i| sine(i, rate, -1.27)).collect();
        let at = (ns as i64 + (p - h) * 1_000_000_000 / i64::from(rate)) as u64;
        a.rec.recorder.as_ref().unwrap().feed(&data, at);
        p += n;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    a.rec.fake_clock = Some((to, (ns as i64 + (to - h) * 1_000_000_000 / i64::from(rate)) as u64));
    a.rec_tick();
    assert!(a.rec_space());
    a.rec_tick();
    assert!(a.rec.lane.as_ref().is_some_and(|l| l.region.is_some()), "{:?}", a.status);
    // The lane's preview is the take placed on the track: a two-bar loop, as recorded.
    assert!(a.studio.crossfades(t), "on by default");
    let wraps = seams(&a, t);
    assert!(!wraps.is_empty());
    let total = a.studio.samples_at(a.studio.total_ticks()) as usize;
    let heard = live(&mut a, 2 * total);
    // Kept: the same; and as cut (the inspector's switch, an undo step), it clicks.
    assert!(a.rec_lane_enter());
    assert_eq!(live(&mut a, 2 * total), heard);
    let undo = a.studio.engine.undo_history().len();
    let _ = a.audio(super::audio::AudioMsg::Crossfade(t.0));
    assert!(!a.studio.crossfades(t) && a.settings_of(t).cut_seams);
    assert_eq!(a.studio.engine.undo_history().len(), undo + 1);
    let cut = live(&mut a, 2 * total);
    let lat = latency(&cut);
    let (heard, cut) = (from(&heard, lat, 2 * total), from(&cut, lat, 2 * total));
    let inside = smooth(&cut, &wraps);
    assert!(roughest(&heard) <= inside * 1.5, "no click where the preview wraps: {} vs {inside}", roughest(&heard));
    let worst = wraps.iter().map(|w| jump(&cut, *w)).fold(0.0, f32::max);
    assert!(worst > 5.0 * inside, "as cut it clicks: {worst} vs {inside}");
    // The mixdown plays as playback does, either way.
    let mix = bounced(&mut a, &root);
    let d = mix.iter().zip(&cut).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(mix.len() == total && d < 1e-4, "cut: the mixdown ({} samples) differs by {d}", mix.len());
    let _ = a.update(Message::Undo);
    assert!(a.studio.crossfades(t) && !a.settings_of(t).cut_seams, "undo: crossfaded again");
    let mix = bounced(&mut a, &root);
    let d = mix.iter().zip(&heard).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(d < 1e-4, "crossfaded: the mixdown differs by {d}");
    assert!(roughest(&mix) <= inside * 1.5);
}

#[test]
fn an_imported_loop_crossfades_its_seams_where_its_window_puts_them_and_one_shots_play_as_cut() {
    let (mut a, root) = app();
    let rate = a.studio.engine.session().sample_rate.hz();
    let bar = a.studio.samples_at(a.studio.ticks_per_bar());
    // Two bars of the sine: a two-bar loop.
    let path = root.join("sine.wav");
    let x: Vec<f32> = (0..2 * bar).map(|i| sine(i, rate, 0.3)).collect();
    recording::write_wav(&path, std::slice::from_ref(&x), rate).unwrap();
    a.place(&path, None, None);
    let t = a.audio.first().map(|x| x.track).unwrap();
    assert_eq!(a.audio_of(t).unwrap().layout.mode, Mode::Loop);
    let total = a.studio.samples_at(a.studio.total_ticks()) as usize;
    let on = live(&mut a, 2 * total);
    let wraps = seams(&a, t);
    let _ = a.audio(super::audio::AudioMsg::Crossfade(t.0));
    let cut = live(&mut a, 2 * total);
    let lat = latency(&cut);
    let (on, cut) = (from(&on, lat, 2 * total), from(&cut, lat, 2 * total));
    let inside = smooth(&cut, &wraps);
    assert!(wraps.iter().any(|w| jump(&cut, *w) > 5.0 * inside), "as cut the seams click");
    assert!(roughest(&on) <= inside * 1.5, "{} vs {inside}", roughest(&on));
    // The window moved in (the part's handles): from half a bar, one bar long. Its seams
    // follow, crossfaded with what is in the file before the window.
    a.audio_settings_step(t, "window", |s| s.window = Some(Window { from: 0.5, bars: 1.0 }));
    let moved = seams(&a, t);
    assert!(moved.len() > wraps.len(), "{moved:?}");
    let cut = from(&live(&mut a, 2 * total), lat, 2 * total);
    let _ = a.audio(super::audio::AudioMsg::Crossfade(t.0));
    assert!(a.studio.crossfades(t));
    let faded = from(&live(&mut a, 2 * total), lat, 2 * total);
    let inside = smooth(&cut, &moved);
    assert!(moved.iter().any(|w| jump(&cut, *w) > 5.0 * inside), "as cut the moved seams click");
    assert!(roughest(&faded) <= inside * 1.5, "crossfaded: {} vs {inside}", roughest(&faded));
    // Only the crossfade's 10 ms before each seam changed (the pre-roll's way: the next pass
    // starts as recorded), the length neither.
    let fade = (0.010 * f64::from(rate)).round() as usize;
    assert_eq!(cut.len(), faded.len());
    for (i, (c, f)) in cut.iter().zip(&faded).enumerate() {
        if !moved.iter().any(|s| i < *s && i + fade >= *s) {
            assert_eq!(c.to_bits(), f.to_bits(), "sample {i} changed");
        }
    }
    // A one-shot plays as cut either way.
    let _ = a.audio(super::audio::AudioMsg::SetMode(t.0, Mode::OneShot));
    a.sync();
    let one = live(&mut a, total);
    let _ = a.audio(super::audio::AudioMsg::Crossfade(t.0));
    assert!(!a.studio.crossfades(t));
    assert_eq!(live(&mut a, total), one);
}
