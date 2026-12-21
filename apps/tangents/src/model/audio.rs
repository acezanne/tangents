//! Audio tracks' rules, with no window and no engine: whether a dropped file is a loop or a
//! one-shot, how a loop is tiled over the arrangement, the vari-speed of a pitch change, the loop
//! lengths offered, and a simple onset (transient) detector.
//!
//! A *loop* is fitted to a whole number of cycles (bars) — or half a bar — and repeats from its
//! start to the arrangement's end, following the tempo. A *one-shot* plays once at its own speed
//! (off the grid: a field recording, a spoken line), from where it starts.
//!
//! Both play through the engine's vari-speed (`Clip::stretch`, resampling): fitting a loop to the
//! tempo, or shifting a one-shot's pitch, changes speed and pitch together. The engine has a
//! pitch-preserving stretch only as an offline render, which is not used yet.

/// What an audio track does with its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// Fitted to `bars` cycles, repeated to the arrangement's end.
    Loop,
    /// Once, at its own speed (shifted by its pitch).
    #[default]
    OneShot,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Loop => "loop",
            Mode::OneShot => "one-shot",
        }
    }
}

/// How far (relative) a file may be from a whole number of cycles and still be taken for a loop.
pub const LOOP_TOLERANCE: f64 = 0.04;
/// The longest file taken for a loop, in bars.
pub const MAX_LOOP_BARS: f64 = 8.0;
/// The loop lengths shown as choices (bars); any whole number of bars (and ½) can be set.
pub const LOOP_CHOICES: [f64; 5] = [0.5, 1.0, 2.0, 4.0, 8.0];
/// The longest loop that can be set, in bars.
pub const MAX_SET_BARS: f64 = 64.0;
/// The longest a whole file may play as a loop, in bars: a loop picked from a long file (see
/// `app::loop_dialog`) plays a window of it, the file as long as it is at the loop's tempo.
pub const MAX_FILE_BARS: f64 = 4096.0;
/// The pitch range of a one-shot, in semitones either way.
pub const PITCH_RANGE: f32 = 24.0;

/// The loop length (bars) a file `seconds` long is, for bars `bar_seconds` long: the nearest of
/// ½, 1, 2, … 8 bars when within [`LOOP_TOLERANCE`]; none (a one-shot) otherwise.
pub fn loop_bars(seconds: f64, bar_seconds: f64) -> Option<f64> {
    if !(seconds.is_finite() && bar_seconds.is_finite()) || seconds <= 0.0 || bar_seconds <= 0.0 {
        return None;
    }
    let bars = seconds / bar_seconds;
    if bars > MAX_LOOP_BARS * (1.0 + LOOP_TOLERANCE) {
        return None;
    }
    let candidate = if bars < 0.75 { 0.5 } else { bars.round().clamp(1.0, MAX_LOOP_BARS) };
    ((bars - candidate).abs() / candidate <= LOOP_TOLERANCE).then_some(candidate)
}

/// The tiles of a loop `len` long from `start` to `end` (all in ticks): (start, length) each, the
/// last cut at `end`. Nothing when it starts at or after the end.
pub fn tiles(start: i64, len: i64, end: i64) -> Vec<(i64, i64)> {
    let len = len.max(1);
    let mut out = Vec::new();
    let mut at = start.max(0);
    while at < end {
        out.push((at, len.min(end - at)));
        at += len;
    }
    out
}

/// The vari-speed (output length / input length) that shifts pitch by `semitones`: up is shorter.
pub fn stretch_for(semitones: f32) -> f64 {
    2f64.powf(-f64::from(semitones.clamp(-PITCH_RANGE, PITCH_RANGE)) / 12.0)
}

/// A one-shot's time stretch on its fader: 25 % at the bottom, 800 % at the top, evenly by
/// doublings (100 % at 0.4).
pub fn stretch_travel(stretch: f64) -> f32 {
    let (lo, hi) = soundcraft_mix::STRETCH_RANGE;
    ((stretch.clamp(lo, hi) / lo).log2() / (hi / lo).log2()) as f32
}

/// The stretch at fader travel `n`, to a whole percent.
pub fn stretch_at(n: f32) -> f64 {
    let (lo, hi) = soundcraft_mix::STRETCH_RANGE;
    (lo * (hi / lo).powf(f64::from(n.clamp(0.0, 1.0))) * 100.0).round() / 100.0
}

/// A one-shot's grain on its fader: 5 ms at the bottom, 120 ms at the top, by ratio.
pub fn grain_travel(ms: f64) -> f32 {
    let (lo, hi) = (soundcraft_mix::GRAIN_RANGE.0 * 1000.0, soundcraft_mix::GRAIN_RANGE.1 * 1000.0);
    ((ms.clamp(lo, hi) / lo).ln() / (hi / lo).ln()) as f32
}

/// The grain (milliseconds) at fader travel `n`, to a tenth under 10 ms, else whole.
pub fn grain_at(n: f32) -> f64 {
    let (lo, hi) = (soundcraft_mix::GRAIN_RANGE.0 * 1000.0, soundcraft_mix::GRAIN_RANGE.1 * 1000.0);
    let ms = lo * (hi / lo).powf(f64::from(n.clamp(0.0, 1.0)));
    if ms < 10.0 { (ms * 10.0).round() / 10.0 } else { ms.round() }
}

/// "250 %".
pub fn stretch_text(stretch: f64) -> String {
    format!("{:.0} %", stretch * 100.0)
}

/// "28 ms", "6.5 ms".
pub fn grain_text(ms: f64) -> String {
    if ms < 10.0 { format!("{ms:.1} ms") } else { format!("{ms:.0} ms") }
}

/// The pitch shift (semitones) of a vari-speed `stretch`, to a hundredth.
pub fn semitones_of(stretch: f64) -> f32 {
    if !stretch.is_finite() || stretch <= 0.0 {
        return 0.0;
    }
    // `+ 0.0`: no "-0".
    ((-12.0 * stretch.log2() * 100.0).round() / 100.0 + 0.0) as f32
}

/// A loop length as text: "½ bar", "1 bar", "3 bars".
pub fn bars_text(bars: f64) -> String {
    if (bars - 0.5).abs() < 1e-6 {
        "½ bar".into()
    } else if (bars - 1.0).abs() < 1e-6 {
        "1 bar".into()
    } else if (bars - bars.round()).abs() < 1e-6 {
        format!("{} bars", bars.round() as i64)
    } else {
        format!("{bars:.2} bars")
    }
}

/// One step longer (`up`) or shorter: ½ ↔ 1, then whole bars, within ½ … [`MAX_SET_BARS`].
pub fn step_bars(bars: f64, up: bool) -> f64 {
    let b = if bars < 1.0 { 0.5 } else { bars.round() };
    let next = match (up, b <= 1.0) {
        (true, _) if b < 1.0 => 1.0,
        (true, _) => b + 1.0,
        (false, true) => 0.5,
        (false, false) => b - 1.0,
    };
    next.clamp(0.5, MAX_SET_BARS)
}

/// A pitch shift as text: "0 st", "+3 st", "-12.5 st".
pub fn pitch_text(semitones: f32) -> String {
    let s = (semitones * 10.0).round() / 10.0;
    if s.abs() < 0.05 {
        "0 st".into()
    } else if (s - s.round()).abs() < 0.05 {
        format!("{:+} st", s.round() as i32)
    } else {
        format!("{s:+.1} st")
    }
}

/// Analysis hop of the onset detector (frames).
const HOP: usize = 256;

/// Onsets (frames from the file's start): where the energy of the mix jumps well above what came
/// just before. An energy-flux detector, made offline and only for showing (faint ticks): not
/// sample-exact, at most one onset per 60 ms.
pub fn onsets(channels: &[Vec<f32>], rate: u32) -> Vec<usize> {
    let frames = channels.iter().map(Vec::len).max().unwrap_or(0);
    if frames < HOP * 4 || rate == 0 {
        return Vec::new();
    }
    let n = frames / HOP;
    let energy: Vec<f32> = (0..n)
        .map(|k| {
            let mut e = 0.0f32;
            for ch in channels {
                for x in ch.iter().skip(k * HOP).take(HOP) {
                    e += x * x;
                }
            }
            (e / (HOP * channels.len().max(1)) as f32).sqrt()
        })
        .collect();
    let loudest = energy.iter().copied().fold(0.0f32, f32::max);
    if loudest <= 1e-6 {
        return Vec::new();
    }
    let gap = (rate as usize * 60 / 1000 / HOP).max(1);
    let window = 8;
    let mut out: Vec<usize> = Vec::new();
    let mut last: Option<usize> = None;
    for k in 1..n {
        let from = k.saturating_sub(window);
        let before = energy[from..k].iter().sum::<f32>() / (k - from) as f32;
        let rise = energy[k] - energy[k - 1];
        let strong = energy[k] > loudest * 0.08 && energy[k] > before * 1.8 + loudest * 0.02 && rise > loudest * 0.05;
        if strong && last.is_none_or(|l| k - l >= gap) {
            out.push(k * HOP);
            last = Some(k);
        }
    }
    out
}

/// How a clip runs on the free clock across the arrangement's wraps (see `soundcraft_mix::FreeRun`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Free {
    /// A one-shot that keeps playing: from its start on the clock, then again (`repeat`) or silent.
    Cycle { repeat: bool },
    /// A loop longer than the arrangement, bar-locked from `anchor` on the clock.
    Locked { anchor: i64 },
}

/// Which pass of the arrangement (`pass_len` samples, looping from 0) plays now, from the free
/// clock and the transport position: the clock where this pass began over a pass's length. The
/// player starts its free clock at the position it plays from, so the pass beginnings fall on
/// whole multiples (rounding takes up a reading of the two between blocks).
pub fn pass_of(free: i64, pos: i64, pass_len: i64) -> i64 {
    if pass_len <= 0 {
        return 0;
    }
    ((free - pos) as f64 / pass_len as f64).round().max(0.0) as i64
}

/// What a free-running clip (`start`, `len` samples on the timeline) plays across pass `pass` of
/// an arrangement `pass_len` long: (from, to, the clip's own sample at `from`) for each stretch
/// where it sounds, positions in the pass; silent elsewhere. Pass 0 is the first pass as played
/// from the start.
pub fn pass_segments(free: Free, start: i64, len: i64, pass_len: i64, pass: i64) -> Vec<(i64, i64, i64)> {
    let base = pass.saturating_mul(pass_len);
    let mut out = Vec::new();
    let mut p = 0;
    while p < pass_len && out.len() < 4096 {
        let room = usize::try_from(pass_len - p).unwrap_or(usize::MAX);
        let (at, run) = match free {
            Free::Cycle { repeat } => soundcraft_mix::cycle_at(start, len, base + p, room, repeat),
            Free::Locked { anchor } => soundcraft_mix::locked_at(start, len, anchor, base + p, room),
        };
        let run = i64::try_from(run).unwrap_or(pass_len).max(1);
        if let Some(s) = at {
            out.push((p, p + run, s - start));
        }
        p += run;
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_keep_playing_one_shot_shows_what_sounds_on_each_pass() {
        use super::{Free, pass_of, pass_segments};
        let once = Free::Cycle { repeat: false };
        let again = Free::Cycle { repeat: true };
        // A 250-long clip from 0 in a 100-long arrangement.
        assert_eq!(pass_segments(once, 0, 250, 100, 0), vec![(0, 100, 0)]);
        assert_eq!(pass_segments(once, 0, 250, 100, 1), vec![(0, 100, 100)]);
        assert_eq!(pass_segments(once, 0, 250, 100, 2), vec![(0, 50, 200)], "then silent after its end");
        assert_eq!(pass_segments(once, 0, 250, 100, 3), vec![]);
        assert_eq!(pass_segments(again, 0, 250, 100, 2), vec![(0, 50, 200), (50, 100, 0)], "the seam where it starts again");
        assert_eq!(pass_segments(again, 0, 250, 100, 3), vec![(0, 100, 50)]);
        // Starting 30 in: silent before it on the first pass.
        assert_eq!(pass_segments(once, 30, 250, 100, 0), vec![(30, 100, 0)]);
        assert_eq!(pass_segments(once, 30, 250, 100, 1), vec![(0, 100, 70)]);
        // Stretched (or pitched) to 80: its own length sets the cycle.
        assert_eq!(pass_segments(again, 0, 80, 100, 0), vec![(0, 80, 0), (80, 100, 0)]);
        assert_eq!(pass_segments(again, 0, 80, 100, 1), vec![(0, 60, 20), (60, 100, 0)]);
        // A 4-bar loop locked at 0 in a 2-bar arrangement (a bar = 50): its bars 1-2, then 3-4.
        let locked = Free::Locked { anchor: 0 };
        assert_eq!(pass_segments(locked, 0, 200, 100, 0), vec![(0, 100, 0)]);
        assert_eq!(pass_segments(locked, 0, 200, 100, 1), vec![(0, 100, 100)]);
        assert_eq!(pass_segments(locked, 0, 200, 100, 2), vec![(0, 100, 0)]);
        // The pass from the clocks, a block's skew between the two readings taken up.
        assert_eq!((pass_of(0, 40, 100), pass_of(140, 40, 100), pass_of(243, 40, 100), pass_of(10, 0, 0)), (0, 1, 2, 0));
    }

    use super::*;

    const BAR: f64 = 2.0; // 4/4 at 120 bpm

    #[test]
    fn the_stretch_and_grain_faders_span_their_ranges() {
        assert_eq!((stretch_at(0.0), stretch_at(0.4), stretch_at(1.0)), (0.25, 1.0, 8.0));
        assert!((stretch_travel(1.0) - 0.4).abs() < 1e-6 && stretch_travel(2.0) > 0.59 && stretch_travel(99.0) == 1.0);
        assert_eq!((grain_at(0.0), grain_at(1.0)), (5.0, 120.0));
        assert_eq!(grain_at(grain_travel(28.0)), 28.0);
        assert_eq!((stretch_text(2.5), grain_text(28.0), grain_text(6.54)), ("250 %".to_string(), "28 ms".to_string(), "6.5 ms".to_string()));
    }

    #[test]
    fn a_file_near_whole_bars_is_a_loop_and_others_are_one_shots() {
        assert_eq!(loop_bars(2.0, BAR), Some(1.0));
        assert_eq!(loop_bars(4.0, BAR), Some(2.0));
        assert_eq!(loop_bars(1.0, BAR), Some(0.5), "half a bar");
        assert_eq!(loop_bars(6.0, BAR), Some(3.0), "any whole number of bars");
        assert_eq!(loop_bars(16.0, BAR), Some(8.0));
        // Within the tolerance either way.
        assert_eq!(loop_bars(2.0 * 1.035, BAR), Some(1.0));
        assert_eq!(loop_bars(8.0 * 0.965, BAR), Some(4.0));
        // Just outside it, between bars, too short or too long: one-shots.
        assert_eq!(loop_bars(2.0 * 1.05, BAR), None);
        assert_eq!(loop_bars(5.0, BAR), None, "two and a half bars");
        assert_eq!(loop_bars(0.3, BAR), None, "a hit");
        assert_eq!(loop_bars(18.0, BAR), None, "nine bars is long: a one-shot");
        assert_eq!(loop_bars(120.0, BAR), None, "a field recording");
        assert_eq!(loop_bars(0.0, BAR), None);
        assert_eq!(loop_bars(2.0, 0.0), None);
        assert_eq!(loop_bars(f64::NAN, BAR), None);
    }

    #[test]
    fn a_loop_tiles_to_the_end_and_the_last_tile_is_cut() {
        assert_eq!(tiles(0, 3840, 15360), vec![(0, 3840), (3840, 3840), (7680, 3840), (11520, 3840)]);
        assert_eq!(tiles(0, 7680, 11520), vec![(0, 7680), (7680, 3840)], "two bars in three: cut");
        assert_eq!(tiles(3840, 1920, 7680), vec![(3840, 1920), (5760, 1920)], "from its start");
        assert!(tiles(7680, 3840, 7680).is_empty());
        assert_eq!(tiles(0, 0, 3).len(), 3, "never a zero length");
    }

    #[test]
    fn pitch_is_varispeed_and_reads_back() {
        assert!((stretch_for(12.0) - 0.5).abs() < 1e-12, "an octave up: twice as fast");
        assert!((stretch_for(-12.0) - 2.0).abs() < 1e-12);
        assert_eq!(stretch_for(0.0), 1.0);
        assert!((stretch_for(99.0) - stretch_for(PITCH_RANGE)).abs() < 1e-12, "clamped");
        for st in [-24.0, -7.0, -0.5, 0.0, 3.0, 12.0, 24.0] {
            assert_eq!(semitones_of(stretch_for(st)), st);
        }
        assert_eq!(semitones_of(0.0), 0.0);
        assert_eq!((pitch_text(0.0), pitch_text(3.0), pitch_text(-12.5)), ("0 st".into(), "+3 st".into(), "-12.5 st".into()));
    }

    #[test]
    fn loop_lengths_step_and_read() {
        assert_eq!((step_bars(0.5, true), step_bars(1.0, false), step_bars(0.5, false)), (1.0, 0.5, 0.5));
        assert_eq!((step_bars(2.0, true), step_bars(3.0, false), step_bars(64.0, true)), (3.0, 2.0, 64.0));
        assert_eq!((bars_text(0.5), bars_text(1.0), bars_text(3.0)), ("½ bar".into(), "1 bar".into(), "3 bars".into()));
    }

    #[test]
    fn onsets_find_the_clicks_of_a_click_track() {
        let rate = 48_000;
        let mut ch = vec![0.0f32; rate as usize * 2];
        // A click every half second (four), each a short decaying burst; a little noise between.
        for (i, x) in ch.iter_mut().enumerate() {
            *x = ((i as f32 * 12.9898).sin() * 43758.547).fract() * 0.002;
        }
        let clicks = [0usize, 24_000, 48_000, 72_000];
        for &c in &clicks {
            for k in 0..2_000 {
                ch[c + k] += (k as f32 * 0.3).sin() * (-(k as f32) / 400.0).exp() * 0.8;
            }
        }
        let found = onsets(&[ch], rate);
        // The first click starts the file (nothing before it to rise from): the others are found,
        // each within a hop of its start.
        let later: Vec<usize> = found.iter().copied().filter(|f| *f > 1_000).collect();
        assert_eq!(later.len(), 3, "{found:?}");
        for (f, c) in later.iter().zip(&clicks[1..]) {
            assert!(f.abs_diff(*c) <= HOP, "{f} vs {c}");
        }
        assert!(onsets(&[vec![0.0; 48_000]], rate).is_empty(), "silence has none");
        assert!(onsets(&[vec![0.3; 48_000]], rate).len() <= 1, "a steady tone at most its start");
    }
}
