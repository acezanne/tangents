//! Recording a loop into an audio track, the arithmetic: where a take starts and ends on the
//! free clock (whole bars, from a bar line), what part of the captured audio is kept (whole bars;
//! a bar cut short by a stop is dropped), and how the kept bars sit against the arrangement.
//! The app's side (the helper bar, the recorder, the transport) is `app::record`.
//!
//! Clocks: the player's free clock counts samples at the session rate from where playback
//! started, straight through loop wraps (see `soundcraft_mix::FreeRun`). The recorder notes when
//! a take's first sample was captured, and the player when its blocks are heard, on one clock
//! (`soundcraft_playback::clock`); together they place the take's first sample on the free clock,
//! the device's input and output latency included as far as it reports them.

use crate::studio::Res;
use std::path::Path;

/// The free-clock sample where a take begins: `wait` whole bars after the next bar line at or
/// after `now` (bars `bar` samples long, the first at `origin`).
pub fn take_start(now: i64, origin: i64, bar: i64, wait: u32) -> i64 {
    let bar = bar.max(1);
    let next = origin + (now - origin + bar - 1).div_euclid(bar) * bar;
    next + i64::from(wait) * bar
}

/// Whole bars recorded from `start` to `stop` (a bar cut short is not counted).
pub fn whole_bars(start: i64, stop: i64, bar: i64) -> u32 {
    u32::try_from((stop - start).max(0) / bar.max(1)).unwrap_or(u32::MAX)
}

/// Where the kept bars go: (`phase` in bars, `locked`): the loop's first bar falls on the bars
/// `phase` + every `bars`, on the arrangement's own bars (counted from where playback started,
/// `origin`); a loop longer than the arrangement (`arrangement` bars) plays bar-locked on the
/// free clock from the arrangement's start, so played from the top it begins at its beginning
/// (as `model::rec_take::audio_phase`).
pub fn placement(start: i64, origin: i64, bar: i64, bars: u32, arrangement: u32) -> (f64, bool) {
    let bar = bar.max(1);
    let b = (start - origin).div_euclid(bar);
    let (l, a) = (i64::from(bars.max(1)), i64::from(arrangement.max(1)));
    if l > a { (0.0, true) } else { (b.rem_euclid(a).rem_euclid(l) as f64, false) }
}

/// The kept part of a take: `channels` (as captured, at `rate`), its first frame at free-clock
/// `first` (session samples at `session_rate`), from free-clock `start` on, `bars` bars of `bar`
/// samples, times `gain`. Missing audio (the take began late) is silence.
pub fn kept(channels: &[Vec<f32>], rates: (u32, u32), (first, start): (i64, i64), (bars, bar): (u32, i64), gain: f32) -> Vec<Vec<f32>> {
    kept_span(channels, rates, (first, start), i64::from(bars) * bar, gain)
}

/// As [`kept`], `len` session samples from free-clock `start` (any length: a selection of a
/// take, see `app::rec_lane`).
pub fn kept_span(channels: &[Vec<f32>], (rate, session_rate): (u32, u32), (first, start): (i64, i64), len: i64, gain: f32) -> Vec<Vec<f32>> {
    let ratio = f64::from(rate.max(1)) / f64::from(session_rate.max(1));
    let skip = ((start - first) as f64 * ratio).round() as i64;
    let len = (len as f64 * ratio).round().max(0.0) as usize;
    channels
        .iter()
        .map(|c| {
            (0..len)
                .map(|i| {
                    let at = skip + i as i64;
                    usize::try_from(at).ok().and_then(|at| c.get(at)).map_or(0.0, |x| x * gain)
                })
                .collect()
        })
        .collect()
}

/// Writes a WAV of 32-bit float `channels` at `rate` ([`wav_bytes`]).
pub fn write_wav(path: &Path, channels: &[Vec<f32>], rate: u32) -> Res<()> {
    let b = wav_bytes(channels, rate)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
}

/// A WAV of 32-bit float `channels` at `rate`.
pub fn wav_bytes(channels: &[Vec<f32>], rate: u32) -> Res<Vec<u8>> {
    let n = channels.len().max(1);
    let frames = channels.first().map_or(0, Vec::len);
    let data_len = u32::try_from(frames * n * 4).map_err(|_| "the take is too long for a wav")?;
    let mut b = Vec::with_capacity(data_len as usize + 44);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    let ch = u16::try_from(n).map_err(|_| "too many channels")?;
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * u32::from(ch) * 4).to_le_bytes());
    b.extend_from_slice(&(ch * 4).to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        for c in channels {
            b.extend_from_slice(&c.get(i).copied().unwrap_or(0.0).to_le_bytes());
        }
    }
    Ok(b)
}

/// The channels of a 32-bit float (or 16/24-bit) WAV, as the recorder writes them.
pub fn read_wav(path: &Path) -> Res<(Vec<Vec<f32>>, u32)> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut at, mut fmt, mut data) = (12usize, None, None);
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = b.get(at + 8..(at + 8 + size).min(b.len())).ok_or("a short wav")?;
        match &b[at..at + 4] {
            b"fmt " if body.len() >= 16 => {
                let ch = usize::from(u16::from_le_bytes([body[2], body[3]]));
                let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                fmt = Some((ch, rate, usize::from(u16::from_le_bytes([body[14], body[15]]))));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    let ((n, rate, bits), data) = fmt.zip(data).ok_or("not a wav")?;
    let (n, width) = (n.max(1), (bits / 8).max(1));
    let mut out = vec![Vec::with_capacity(data.len() / (n * width)); n];
    for f in data.chunks_exact(width * n) {
        for (c, s) in out.iter_mut().zip(f.chunks_exact(width)) {
            c.push(match bits {
                16 => f32::from(i16::from_le_bytes([s[0], s[1]])) / 32_768.0,
                24 => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                _ => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            });
        }
    }
    Ok((out, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: i64 = 96_000; // 4/4 at 120 bpm, 48 kHz

    #[test]
    fn a_take_starts_on_a_bar_line_after_the_wait() {
        assert_eq!(take_start(0, 0, BAR, 2), 2 * BAR, "stopped at the start: two bars on");
        assert_eq!(take_start(BAR + 1, 0, BAR, 2), 4 * BAR, "mid-bar: from the next bar line");
        assert_eq!(take_start(3 * BAR, 0, BAR, 0), 3 * BAR, "on a bar line, no wait: now");
        assert_eq!(take_start(10, 10, BAR, 1), 10 + BAR, "bars counted from where playback started");
    }

    #[test]
    fn a_stop_mid_bar_keeps_the_whole_bars() {
        assert_eq!(whole_bars(2 * BAR, 5 * BAR + BAR / 2, BAR), 3);
        assert_eq!(whole_bars(2 * BAR, 3 * BAR - 1, BAR), 0, "under a bar: nothing");
        assert_eq!(whole_bars(2 * BAR, BAR, BAR), 0);
    }

    #[test]
    fn kept_bars_sit_on_their_bars() {
        // Recorded from bar 6 of a 4-bar arrangement, 2 bars: on the arrangement's bars 2, 0, 2…
        assert_eq!(placement(6 * BAR, 0, BAR, 2, 4), (0.0, false));
        assert_eq!(placement(5 * BAR, 0, BAR, 2, 4), (1.0, false));
        // 8 bars over a 1-bar arrangement: bar-locked. Longer than the arrangement: from its beginning at the top, whatever bar it began on.
        assert_eq!(placement(3 * BAR, 0, BAR, 8, 1), (0.0, true));
        assert_eq!(placement(11 * BAR, 0, BAR, 8, 1), (0.0, true));
    }

    #[test]
    fn the_kept_part_starts_at_the_bar_line_and_is_whole_bars() {
        // Captured from free-clock 1000 on; the take starts at 4000, 1 bar of 3000 samples.
        let ramp: Vec<f32> = (0..10_000).map(|i| i as f32).collect();
        let k = kept(std::slice::from_ref(&ramp), (48_000, 48_000), (1000, 4000), (1, 3000), 0.5);
        assert_eq!(k[0].len(), 3000);
        assert_eq!((k[0][0], k[0][2999]), (1500.0, 2999.5), "from the bar line, times the gain");
        // Captured late (from 4500): silence first.
        let k = kept(std::slice::from_ref(&ramp), (48_000, 48_000), (4500, 4000), (1, 3000), 1.0);
        assert_eq!((k[0][499], k[0][500], k[0][501]), (0.0, 0.0, 1.0));
        // An input at 44.1 kHz under a 48 kHz session: its own frames.
        let k = kept(&[ramp], (44_100, 48_000), (0, 4800), (1, 4800), 1.0);
        assert_eq!((k[0].len(), k[0][0]), (4410, 4410.0));
    }

    #[test]
    fn wavs_round_trip() {
        let dir = crate::tempdir::TempDir::new("tangents-rec-wav");
        let path = dir.join("t.wav");
        let ch = vec![vec![0.25, -0.5, 1.0], vec![0.0, 0.125, -1.0]];
        write_wav(&path, &ch, 44_100).unwrap();
        assert_eq!(read_wav(&path).unwrap(), (ch, 44_100));
        let _ = std::fs::remove_dir_all(dir);
    }
}
