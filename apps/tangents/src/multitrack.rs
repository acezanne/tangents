//! Multitrack recording, stage 1: an audio track's recording helper can record several input
//! channels at once, each into a mono file of its own (the same bars, the same trim as a single
//! take: one take of several channels, split when it is kept). The track then holds them as a
//! group, its waveforms stacked in its lane and a small submixer in its inspector (level, pan,
//! mute and solo per channel).
//!
//! How it plays: the channels are mixed down by their submix into one stereo file, and that file
//! is the track's audio, an ordinary take to the engine. So the group is one track (one of the
//! sixteen), its own strip (volume, pan, mute, solo, sends, effects) works on the whole group,
//! and every audio track feature (loop or one-shot, stretch, keep pitch, transposing, bouncing,
//! exporting, unrolling) works on it as on any take. A submix change mixes the channels down again
//! (one undo step, the take's settings with it, see `app::multitrack`); the channels' files and
//! their submix are kept in the tangents file ([`crate::model::settings::Multi`]).

use crate::model::mix::DB_LOW;
use crate::model::settings::{Chan, Rec};

/// The most input channels a take records at once (the recorder's meters' count).
pub const MAX_PICKS: usize = soundcraft_playback::record::PEAK_CHANNELS;

/// The input channels picked in `rec`, from 0, within a device of `n` channels.
pub fn picks(rec: &Rec, n: usize) -> Vec<usize> {
    (0..n.min(MAX_PICKS)).filter(|i| rec.picks & (1 << i) != 0).collect()
}

/// `rec` with input channel `i` picked or not.
pub fn toggle_pick(rec: &mut Rec, i: usize) {
    if i < MAX_PICKS {
        rec.picks ^= 1 << i;
    }
}

/// A channel's gain in the mixdown: none when muted, or when another is soloed and it is not.
pub fn gain_of(c: &Chan, any_solo: bool) -> f32 {
    if c.mute || (any_solo && !c.solo) || c.level_db <= DB_LOW {
        return 0.0;
    }
    10f32.powf(c.level_db / 20.0)
}

/// A mono channel's left and right gains for `pan`: centred, both whole (as a mono take on a
/// stereo track); panned, the other side fades out.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
}

/// The stereo mixdown of `channels` (mono, as long as each other) by their `subs`.
pub fn mixdown(channels: &[&[f32]], subs: &[Chan]) -> Vec<Vec<f32>> {
    let len = channels.iter().map(|c| c.len()).max().unwrap_or(0);
    let any_solo = subs.iter().any(|c| c.solo);
    let mut out = vec![vec![0.0f32; len]; 2];
    for (c, s) in channels.iter().zip(subs) {
        let g = gain_of(s, any_solo);
        if g == 0.0 {
            continue;
        }
        let (l, r) = pan_gains(s.pan);
        let (gl, gr) = (g * l, g * r);
        for (i, x) in c.iter().enumerate() {
            out[0][i] += x * gl;
            out[1][i] += x * gr;
        }
    }
    out
}

/// The channel's label in the lane and the submixer: its input's number.
pub fn label(c: &Chan) -> String {
    format!("{}", c.input + 1)
}

/// Where free-clock sample `p` sounds in the arrangement (samples): the arrangement runs from
/// `loop_start` for `loop_len` samples, its first bar at free-clock `origin`.
pub fn arranged(p: i64, origin: i64, (loop_start, loop_len): (i64, i64)) -> i64 {
    loop_start + (p - origin).rem_euclid(loop_len.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chan(input: usize) -> Chan {
        Chan { input, ..Chan::default() }
    }

    #[test]
    fn picks_are_bits_within_the_device() {
        let mut r = Rec::default();
        assert!(picks(&r, 4).is_empty());
        for i in [0, 1, 3] {
            toggle_pick(&mut r, i);
        }
        assert_eq!(picks(&r, 4), vec![0, 1, 3]);
        assert_eq!(picks(&r, 2), vec![0, 1], "a smaller device: only its own");
        toggle_pick(&mut r, 1);
        assert_eq!(picks(&r, 4), vec![0, 3]);
        toggle_pick(&mut r, 99);
        assert_eq!(picks(&r, 4), vec![0, 3], "out of range: nothing");
    }

    #[test]
    fn the_mixdown_follows_level_pan_mute_and_solo() {
        let (a, b) = (vec![1.0f32; 4], vec![0.5f32; 4]);
        let mut subs = vec![chan(0), chan(1)];
        let m = mixdown(&[&a, &b], &subs);
        assert_eq!((m[0][0], m[1][0]), (1.5, 1.5), "centred: both whole on both sides");
        subs[0].pan = -1.0;
        let m = mixdown(&[&a, &b], &subs);
        assert_eq!((m[0][0], m[1][0]), (1.5, 0.5), "the first hard left");
        subs[1].level_db = -6.0;
        let m = mixdown(&[&a, &b], &subs);
        assert!((m[1][0] - 0.5 * 10f32.powf(-0.3)).abs() < 1e-6);
        subs[1].mute = true;
        assert_eq!(mixdown(&[&a, &b], &subs)[1][0], 0.0);
        subs[1].mute = false;
        subs[1].solo = true;
        let m = mixdown(&[&a, &b], &subs);
        assert_eq!(m[0][0], m[1][0], "the soloed one alone, centred");
        subs[1].level_db = DB_LOW;
        assert_eq!(mixdown(&[&a, &b], &subs)[0][0], 0.0, "the bottom of the fader is off");
    }

    #[test]
    fn free_clock_samples_land_in_the_arrangement() {
        assert_eq!(arranged(1000, 1000, (0, 400)), 0);
        assert_eq!(arranged(1450, 1000, (0, 400)), 50);
        assert_eq!(arranged(950, 1000, (100, 400)), 450);
    }
}
