//! An audio track's jumps, smoothed (tangents fork; upstream has no such thing).
//!
//! While a loop plays, the app may lay it out anew: its start moved (where it begins when the
//! arrangement plays from the top), its window moved or resized, its bar-locked anchor changed.
//! The read position then jumps between one block and the next, and the step between the last
//! sample heard and the first of the new material is a click. So, when a track's layout is not
//! the one the last block played and the blocks follow each other (no seek, no loop wrap: the
//! loop's own seams are crossfaded already, see `seams`), the step is taken out over a few
//! milliseconds: the difference fades from the old last sample to nothing (raised cosine), as
//! samplers smooth a voice that is retriggered. Nothing else changes, nor where anything plays;
//! offline (one layout from start to end) it never applies.

use super::{MAX_CHANNELS, Samples, Track};
use soundcraft_model::ClipContent;

/// The smoothing's length, seconds.
pub const SMOOTH_SECS: f64 = 0.004;

/// What the last block of an audio track played: its layout's print, where the next block
/// would follow on, and its last sample per channel.
#[derive(Default)]
pub(crate) struct Jumps {
    print: u64,
    next: Option<Samples>,
    last: [f32; MAX_CHANNELS],
}

/// A print of track `t`'s audio layout as the player reads it: its clips' places and file
/// offsets, and its bar-locked anchor (`locked`).
pub(crate) fn print(t: &Track, locked: Option<Samples>) -> u64 {
    // FNV-1a over the numbers, never zero (zero: nothing played yet).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |x: i64| {
        for b in x.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for c in t.clips().iter().filter(|c| c.is_audio() && !c.muted) {
        eat(c.start);
        eat(c.length);
        if let ClipContent::Audio { offset, .. } = c.content {
            eat(offset);
        }
    }
    eat(locked.unwrap_or(i64::MIN));
    h.max(1)
}

impl Jumps {
    /// The block `buf` (`frames` from `pos`, layout `print`) after the last one: where it
    /// follows on under another layout, its start is smoothed onto the last block's end.
    pub(crate) fn after(&mut self, print: u64, (pos, frames): (Samples, usize), buf: &mut [Vec<f32>], sample_rate: f32) {
        if frames == 0 {
            return;
        }
        let follows = self.next == Some(pos) && self.print != 0;
        if follows && print != self.print {
            let n = ((SMOOTH_SECS * f64::from(sample_rate)).round() as usize).clamp(1, frames);
            for (k, ch) in buf.iter_mut().enumerate().take(MAX_CHANNELS) {
                let Some(first) = ch.first().copied() else { continue };
                let step = self.last[k] - first;
                for (i, x) in ch.iter_mut().take(n).enumerate() {
                    let along = i as f32 / n as f32;
                    *x += step * 0.5 * (1.0 + (std::f32::consts::PI * along).cos());
                }
            }
        }
        self.print = print;
        self.next = Some(pos.saturating_add(frames as i64));
        for (k, ch) in buf.iter().enumerate().take(MAX_CHANNELS) {
            self.last[k] = ch.get(frames - 1).copied().unwrap_or(0.0);
        }
    }

    /// Nothing played this block (silent, stopped): the next one does not follow on.
    pub(crate) fn rest(&mut self) {
        self.next = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_under_a_new_layout_is_smoothed_and_nothing_else() {
        let mut j = Jumps::default();
        let mut a = vec![vec![0.5f32; 64]];
        j.after(7, (0, 64), &mut a, 48_000.0);
        assert!(a[0].iter().all(|x| *x == 0.5), "the first block as it is");
        // The same layout following on: untouched, however it steps.
        let mut b = vec![vec![-0.5f32; 64]];
        j.after(7, (64, 64), &mut b, 48_000.0);
        assert!(b[0].iter().all(|x| *x == -0.5));
        // Another layout following on: it starts where the last ended, the step gone smoothly.
        let mut c = vec![vec![0.25f32; 256]];
        j.after(9, (128, 256), &mut c, 48_000.0);
        assert!((c[0][0] - (-0.5)).abs() < 1e-6, "{}", c[0][0]);
        let n = (SMOOTH_SECS * 48_000.0) as usize;
        assert!(c[0].windows(2).take(n).all(|w| (w[1] - w[0]).abs() < 0.02), "no step");
        assert!(c[0][n..].iter().all(|x| (*x - 0.25).abs() < 1e-6), "then as it is");
        // Not following on (a seek, a wrap): left alone.
        let mut d = vec![vec![0.9f32; 64]];
        j.after(11, (10_000, 64), &mut d, 48_000.0);
        assert!(d[0].iter().all(|x| *x == 0.9));
        j.rest();
        let mut e = vec![vec![0.1f32; 64]];
        j.after(12, (10_064, 64), &mut e, 48_000.0);
        assert!(e[0].iter().all(|x| *x == 0.1), "after a rest");
    }
}
