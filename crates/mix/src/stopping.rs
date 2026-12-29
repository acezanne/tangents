//! The fade a transport stop ends with (tangents fork; upstream has no such thing).
//!
//! Cut at once, a sound that is anywhere but at a zero crossing ends with a step, heard as a
//! click. So the host goes on rendering for a moment after a stop, telling the engine with
//! [`crate::MixEngine::stopping`]: what the tracks play fades out over [`STOP_FADE_SECS`] before
//! their effects (whose tails ring on uncut), nothing new is struck, and the host silences the
//! instruments ([`crate::MixEngine::reset_faded`]) once that is over. Live input being monitored
//! is not faded: it goes on after the stop.

/// How long what plays takes to fade out at a stop: long enough that a bass note does not tick,
/// short enough that a stop still feels immediate.
pub const STOP_FADE_SECS: f64 = 0.010;

/// Where the block being rendered is in the fade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopFade {
    /// Frames from the stop to the start of the block.
    pub done: usize,
    /// The instruments fade too. Not when playback ran out by itself: their notes end with their
    /// own release then.
    pub instruments: bool,
}

/// The fade's length in frames.
pub fn stop_fade_frames(sample_rate: f32) -> usize {
    (STOP_FADE_SECS * f64::from(sample_rate)).round().max(1.0) as usize
}

/// The gain `k` frames after the stop, of a fade `len` frames long (raised cosine: it leaves
/// full level and reaches silence without a corner).
pub fn stop_gain(k: usize, len: usize) -> f32 {
    if k >= len {
        return 0.0;
    }
    (0.5 + 0.5 * (std::f64::consts::PI * (k as f64 + 0.5) / len as f64).cos()) as f32
}

/// Fades the first `frames` of `buf`, which start `done` frames after the stop.
pub fn fade_stop(buf: &mut [Vec<f32>], frames: usize, done: usize, sample_rate: f32) {
    let len = stop_fade_frames(sample_rate);
    for i in 0..frames {
        let g = stop_gain(done + i, len);
        for x in buf.iter_mut().filter_map(|c| c.get_mut(i)) {
            *x *= g;
        }
    }
}
