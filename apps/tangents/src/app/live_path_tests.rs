//! The live path against the mixdown, for the sampled instruments (tg-piano, tg-mid): what a
//! device hears must be the mixdown's sound, at the session's rate and at another, in callbacks
//! of any size. Synthetic notes only: a held chord, a note repeated fast, a chord past the
//! voices' limit, a line of short notes.
//!
//! The device runs through the player's own callback path, driven (`Player::driven_at`); the
//! mixdown is the offline render. At the session's rate the two are the same, frame for frame;
//! at another rate the device's is the mixdown resampled, and is compared with the mixdown
//! resampled here independently (4-point Hermite, as the player does).

use crate::app::{Message, Part, Projects, Tangents};
use crate::model::notes::NoteKey;
use soundcraft_playback::Player;

fn app(instrument: &str) -> Tangents {
    crate::piano_samples::ensure(true);
    crate::gm_bank::ensure(true);
    let (studio, projects, _) = Projects::boot(None);
    let mut a = Tangents::with(studio, projects);
    a.dialogs = false;
    let _ = a.update(Message::SetInstrument(Part::Synth, instrument.into()));
    let q = a.studio.ticks_per_beat();
    a.studio
        .action("notes", |s, k| {
            s.set_bars(k, 2)?;
            // A held chord.
            for p in [36u8, 43, 48, 52, 55] {
                s.add_note(k, &NoteKey { pitch: p, start: 0, length: 4 * q })?;
            }
            // One note repeated fast (32nds), as a rag's repeated notes.
            for i in 0..16 {
                s.add_note(k, &NoteKey { pitch: 76, start: i * q / 8, length: q / 8 })?;
            }
            // A chord past any voice limit, then a quick line.
            for p in 0..60u8 {
                s.add_note(k, &NoteKey { pitch: 30 + p, start: 4 * q, length: q })?;
            }
            for (i, p) in [72u8, 74, 76, 79, 77, 76, 74, 72, 84, 83, 81, 79].iter().enumerate() {
                s.add_note(k, &NoteKey { pitch: *p, start: 5 * q + i as i64 * q / 4, length: q / 4 })?;
            }
            Ok(())
        })
        .unwrap();
    a
}

/// The mixdown's left channel over the arrangement.
fn mixdown(a: &Tangents) -> Vec<f32> {
    let end = a.studio.samples_at(a.studio.total_ticks());
    let s = a.studio.engine.session();
    soundcraft_mix::render_range(s, soundcraft_time::Range::new(0, end), 512).into_iter().next().unwrap_or_default()
}

/// What a device at `rate` hears (left), played from the start in callbacks of `calls` frames
/// in turn, `frames` of it.
fn live(a: &Tangents, rate: u32, calls: &[usize], frames: usize) -> Vec<f32> {
    let (player, mut driver) = Player::driven_at(a.studio.engine.session_arc(), rate);
    player.play(0, None, None);
    let mut out = Vec::new();
    let mut k = 0;
    while out.len() < frames {
        let n = calls[k % calls.len()];
        k += 1;
        out.extend(driver.render(n).chunks(2).map(|f| f[0]));
    }
    out.truncate(frames);
    out
}

/// `x` at `pos` (4-point Hermite; 0 outside).
fn hermite(x: &[f32], pos: f64) -> f32 {
    let i = pos.floor();
    let f = (pos - i) as f32;
    let i = i as i64;
    let at = |k: i64| usize::try_from(k).ok().and_then(|k| x.get(k)).copied().unwrap_or(0.0);
    let (xm1, x0, x1, x2) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

/// The old resampler (held the last frame at each 512-frame block's edge), for the "before"
/// numbers: `x` read at steps of `step`.
fn held_at_edges(x: &[f32], step: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            let pos = n as f64 * step;
            let i0 = pos.floor() as usize;
            let fr = (pos - i0 as f64) as f32;
            let a = x.get(i0).copied().unwrap_or(0.0);
            let b = if !(i0 + 1).is_multiple_of(512) { x.get(i0 + 1).copied().unwrap_or(a) } else { a };
            a * (1.0 - fr) + b * fr
        })
        .collect()
}

/// The largest difference of `a` and `b` (from frame `from`) at the best of a few frames' lag
/// of `a`, and that lag.
fn best_diff(a: &[f32], b: &[f32], from: usize) -> (f32, usize) {
    (0..4)
        .map(|lag| {
            let d = (from..b.len().min(a.len().saturating_sub(lag))).map(|i| (a[i + lag] - b[i]).abs()).fold(0.0f32, f32::max);
            (d, lag)
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .unwrap_or((f32::MAX, 0))
}

fn check(instrument: &str) {
    let a = app(instrument);
    // The device's output is clipped at full scale (the mixdown is not): compared clipped.
    let raw = mixdown(&a);
    let off: Vec<f32> = raw.iter().map(|x| x.clamp(-1.0, 1.0)).collect();
    let peak = off.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.01, "{instrument}: it sounds ({peak})");
    let session_rate = a.studio.engine.session().sample_rate.hz();
    let irregular = [441, 512, 1024, 37, 999, 128];
    // At the session's own rate: frame for frame.
    let same = live(&a, session_rate, &irregular, off.len());
    let (d, _) = best_diff(&same, &off, 0);
    eprintln!("{instrument}: live at {session_rate} Hz vs mixdown: largest difference {:.2e} of the peak", d / peak);
    assert!(d <= peak * 1.0e-4, "{instrument}: the live path at the session's rate is the mixdown ({d} vs peak {peak})");
    // At 44.1 kHz in callbacks of 1024 (the owner's device), and of any size.
    for calls in [&[1024][..], &irregular[..]] {
        let step = f64::from(session_rate) / 44_100.0;
        let frames = (off.len() as f64 / step) as usize - 8;
        let heard = live(&a, 44_100, calls, frames);
        let ideal: Vec<f32> = (0..frames).map(|n| hermite(&raw, n as f64 * step).clamp(-1.0, 1.0)).collect();
        // The player reads two session frames behind: the ideal, lagged, matches it (clipped
        // after resampling, as the device's is).
        let lagged: Vec<f32> = (0..frames).map(|n| hermite(&raw, n as f64 * step - 2.0).clamp(-1.0, 1.0)).collect();
        let (d, _) = best_diff(&heard, &lagged, 64);
        let before: Vec<f32> = held_at_edges(&raw, step, frames).into_iter().map(|x| x.clamp(-1.0, 1.0)).collect();
        let (was, _) = best_diff(&before, &ideal, 64);
        eprintln!("{instrument}: live at 44100 Hz {calls:?} vs the mixdown resampled: largest difference {:.2e} of the peak (the old resampler's: {:.2e})", d / peak, was / peak);
        assert!(d <= peak * 1.0e-3, "{instrument}, {calls:?}: the live path at 44.1 kHz is the mixdown resampled ({d} vs peak {peak})");
    }
}

#[test]
fn tg_piano_live_is_its_mixdown_at_any_rate_and_any_callback() {
    check(soundcraft_dsp::plugins::piano::PIANO_ID);
}

#[test]
fn tg_mid_live_is_its_mixdown_at_any_rate_and_any_callback() {
    check(soundcraft_dsp::plugins::mid::MID_ID);
}

