//! The audio loop dialog's rules, with no window and no engine: when a file opens the dialog,
//! the tempo estimate's halving and doubling, the bar-length loops it suggests, how a handle
//! snaps to a transient, and how a chosen range is fitted to the project's tempo.
//!
//! Positions are frames of the file (at the session's rate); a bar is `bar` frames at the
//! estimated tempo (see [`bar_frames`]).

/// A file longer than this many bars at the project's tempo opens the dialog when dropped.
pub const DIALOG_OVER_BARS: f64 = 4.0;
/// The loop lengths suggested, in bars.
pub const LENGTHS: [f64; 4] = [1.0, 2.0, 4.0, 8.0];
/// A handle snaps to a transient this close (points on screen).
pub const SNAP_PX: f32 = 8.0;
/// The tempo field's range (bpm).
pub const BPM_RANGE: (f64, f64) = (20.0, 400.0);
/// A transient at least this share of the strongest one's level is a strong one.
const STRONG: f32 = 0.5;

/// A transient: where (frames) and how loud just after it (peak, 0 … 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    pub at: i64,
    pub level: f32,
}

/// Whether a file `frames` long at `rate` opens the dialog, bars `bar_seconds` long.
pub fn opens(frames: i64, rate: u32, bar_seconds: f64) -> bool {
    rate > 0 && bar_seconds > 0.0 && frames as f64 / f64::from(rate) > DIALOG_OVER_BARS * bar_seconds
}

/// A bar's frames at `bpm`, `quarters` quarter notes to a bar, at `rate`.
pub fn bar_frames(bpm: f64, quarters: f64, rate: u32) -> f64 {
    60.0 / bpm.clamp(BPM_RANGE.0, BPM_RANGE.1) * quarters.max(0.25) * f64::from(rate)
}

/// The quarter notes in a bar of `num`/`den`.
pub fn quarters(num: u32, den: u32) -> f64 {
    f64::from(num.max(1)) * 4.0 / f64::from(den.max(1))
}

/// Half or twice `bpm`, kept in [`BPM_RANGE`].
pub fn halve(bpm: f64) -> f64 {
    (bpm / 2.0).clamp(BPM_RANGE.0, BPM_RANGE.1)
}

pub fn double(bpm: f64) -> f64 {
    (bpm * 2.0).clamp(BPM_RANGE.0, BPM_RANGE.1)
}

/// The tempo typed in the field, if it is one.
pub fn parse_bpm(s: &str) -> Option<f64> {
    let v: f64 = s.trim().trim_end_matches("bpm").trim().replace(',', ".").parse().ok()?;
    (v.is_finite() && (BPM_RANGE.0..=BPM_RANGE.1).contains(&v)).then_some(v)
}

/// "120.0".
pub fn bpm_text(bpm: f64) -> String {
    format!("{bpm:.1}")
}

/// The strong transients' places: at least [`STRONG`] of the loudest's level.
pub fn strong(onsets: &[Onset]) -> Vec<i64> {
    let top = onsets.iter().map(|o| o.level).fold(0.0f32, f32::max);
    onsets.iter().filter(|o| o.level >= top * STRONG).map(|o| o.at).collect()
}

/// A suggested loop: its length in bars and its range (frames).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Suggestion {
    pub bars: f64,
    pub start: i64,
    pub end: i64,
}

/// The loops suggested for a file `frames` long, bars `bar` frames long: each of [`LENGTHS`]
/// that fits, from the first strong transient (the file's start if none), on whole bars of the
/// estimated tempo from there.
pub fn suggestions(onsets: &[Onset], frames: i64, bar: f64) -> Vec<Suggestion> {
    if bar <= 0.0 || frames <= 0 {
        return Vec::new();
    }
    let anchor = strong(onsets).first().copied().unwrap_or(0);
    LENGTHS.iter().map(|&n| Suggestion { bars: n, start: anchor, end: anchor + (n * bar).round() as i64 }).filter(|s| s.end <= frames).collect()
}

/// Frame `x` snapped to the nearest transient within `within` frames (as it is otherwise).
pub fn snap(x: i64, onsets: &[Onset], within: i64) -> i64 {
    onsets.iter().map(|o| o.at).filter(|a| a.abs_diff(x) <= within.unsigned_abs()).min_by_key(|a| a.abs_diff(x)).unwrap_or(x)
}

/// The range `(start, end)` with one handle moved to `to` (the start if `start`), kept in the
/// file and at least `least` frames long.
pub fn moved(range: (i64, i64), start: bool, to: i64, frames: i64, least: i64) -> (i64, i64) {
    let least = least.clamp(1, frames.max(1));
    if start { (to.clamp(0, (range.1 - least).max(0)), range.1) } else { (range.0, to.clamp((range.0 + least).min(frames), frames)) }
}

/// The range's length in bars `bar` frames long.
pub fn length_bars(range: (i64, i64), bar: f64) -> f64 {
    if bar <= 0.0 { 0.0 } else { (range.1 - range.0) as f64 / bar }
}

/// "4.00 bars".
pub fn length_text(bars: f64) -> String {
    if (bars - 1.0).abs() < 0.005 { "1.00 bar".into() } else { format!("{bars:.2} bars") }
}

/// How a chosen range plays as a loop at the project's tempo: the whole file is `whole` bars
/// long (so the range is whole bars: `bars`, or ½), the loop's window from bar `from`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub whole: f64,
    pub from: f64,
    pub bars: f64,
}

/// The fit of `range` in a file `frames` long, bars `bar` frames long at the estimated tempo:
/// the range is taken for the nearest whole number of bars (½ under ¾ of a bar), as a dropped
/// loop is (see `model::audio::loop_bars`); the file's length in those bars is kept to a 96th,
/// as an audio track reads it back.
pub fn fit(range: (i64, i64), frames: i64, bar: f64) -> Option<Fit> {
    let len = (range.1 - range.0) as f64;
    if len <= 0.0 || frames <= 0 || bar <= 0.0 {
        return None;
    }
    let near = len / bar;
    let bars = if near < 0.75 { 0.5 } else { near.round().max(1.0) };
    let whole = ((frames as f64 / (len / bars)) * 96.0).round() / 96.0;
    let fitted_bar = frames as f64 / whole;
    Some(Fit { whole, from: range.0 as f64 / fitted_bar, bars })
}

/// The range (frames) a loop's window marks in a file `frames` long that plays as `whole` bars.
pub fn window_range(window: Option<(f64, f64)>, whole: f64, frames: i64) -> (i64, i64) {
    match window {
        Some((from, bars)) if whole > 0.0 => {
            let bar = frames as f64 / whole;
            let a = ((from * bar).round() as i64).clamp(0, frames);
            (a, (((from + bars) * bar).round() as i64).clamp(a, frames))
        }
        _ => (0, frames),
    }
}

/// The view (first frame, frames shown) after a wheel turn `dy` at frame `at`: zoomed in
/// (`zoom`, up is in) about `at`, or scrolled; kept in the file, at least `least` frames.
pub fn wheel(view: (i64, i64), at: i64, dy: f32, zoom: bool, frames: i64, least: i64) -> (i64, i64) {
    let (from, span) = view;
    let frames = frames.max(1);
    let (from, span) = if zoom {
        let k = f64::from(1.25f32.powf(-dy.clamp(-8.0, 8.0)));
        let span2 = ((span as f64 * k).round() as i64).clamp(least.clamp(1, frames), frames);
        let at_share = if span > 0 { (at - from) as f64 / span as f64 } else { 0.0 };
        (at - (at_share * span2 as f64).round() as i64, span2)
    } else {
        (from - (f64::from(dy) * span as f64 / 10.0).round() as i64, span)
    };
    (from.clamp(0, (frames - span).max(0)), span)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn on(at: &[i64]) -> Vec<Onset> {
        at.iter().map(|&a| Onset { at: a, level: 1.0 }).collect()
    }

    #[test]
    fn over_four_bars_opens_the_dialog() {
        let bar = 2.0; // 120 bpm, 4/4
        assert!(!opens(i64::from(RATE) * 8, RATE, bar), "four bars exactly");
        assert!(opens(i64::from(RATE) * 8 + 1, RATE, bar));
        assert!(!opens(i64::from(RATE) * 3, RATE, bar));
    }

    #[test]
    fn halving_doubling_and_the_field() {
        assert_eq!((halve(140.0), double(140.0)), (70.0, 280.0));
        assert_eq!(double(300.0), BPM_RANGE.1);
        assert_eq!(parse_bpm(" 128,5 bpm"), Some(128.5));
        assert_eq!(parse_bpm("abc"), None);
        assert_eq!(parse_bpm("5"), None);
        assert_eq!(bar_frames(120.0, quarters(4, 4), RATE), 96_000.0);
        assert_eq!(quarters(6, 8), 3.0);
    }

    #[test]
    fn suggestions_start_at_the_first_strong_transient_and_land_on_bars() {
        let bar = 96_000.0;
        let mut o = on(&[100, 24_100, 48_100]);
        o.insert(0, Onset { at: 10, level: 0.1 });
        let s = suggestions(&o, 96_000 * 5, bar);
        assert_eq!(s.iter().map(|s| s.bars).collect::<Vec<_>>(), vec![1.0, 2.0, 4.0], "8 bars do not fit");
        for x in &s {
            assert_eq!(x.start, 100, "the weak one before is passed over");
            assert_eq!(x.end - x.start, (x.bars * bar) as i64, "whole bars");
        }
    }

    #[test]
    fn handles_snap_to_transients_unless_free() {
        let o = on(&[1000, 5000]);
        assert_eq!(snap(1200, &o, 300), 1000);
        assert_eq!(snap(1400, &o, 300), 1400, "too far");
        assert_eq!(snap(4800, &o, 300), 5000);
        assert_eq!(moved((1000, 5000), true, 6000, 10_000, 100), (4900, 5000), "the start stays before the end");
        assert_eq!(moved((1000, 5000), false, 20_000, 10_000, 100), (1000, 10_000), "the end stays in the file");
    }

    #[test]
    fn a_range_is_fitted_to_whole_bars() {
        let f = fit((96_000, 96_000 * 3), 96_000 * 10, 96_000.0).unwrap();
        assert_eq!((f.whole, f.from, f.bars), (10.0, 1.0, 2.0));
        // A little long: still two bars; the file a little shorter in bars.
        let f = fit((0, 200_000), 960_000, 96_000.0).unwrap();
        assert_eq!(f.bars, 2.0);
        assert!((f.whole - 9.6).abs() < 0.01, "{}", f.whole);
        assert_eq!(window_range(Some((1.0, 2.0)), 10.0, 960_000), (96_000, 288_000));
        assert_eq!(window_range(None, 10.0, 960_000), (0, 960_000));
    }

    #[test]
    fn the_wheel_zooms_about_the_pointer_and_scrolls_inside_the_file() {
        let v = wheel((0, 1000), 500, 1.0, true, 1000, 10);
        assert!(v.1 < 1000 && v.0 > 0 && v.0 < 500, "{v:?}");
        let back = wheel(v, 500, -50.0, true, 1000, 10);
        assert_eq!(back, (0, 1000), "never past the whole file");
        assert_eq!(wheel((0, 100), 0, 3.0, false, 1000, 10), (0, 100), "up scrolls back: not before the start");
        assert_eq!(wheel((0, 100), 0, -5.0, false, 1000, 10).0, 50, "down scrolls on");
        assert_eq!(wheel((880, 100), 0, -5.0, false, 1000, 10).0, 900, "not past the end");
    }
}
