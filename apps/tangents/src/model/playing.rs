//! Which notes light up as they are heard: a note lights at its onset as the output plays it
//! (the heard clock, swung as the player swings it) and fades over its own length, or a short
//! moment for a short note such as a drum hit. The editors draw the level ([`Ear::level`]) over
//! the note in their uncached layer.

use soundcraft_time::TICKS_PER_QUARTER;

/// How long a short note stays lit (milliseconds).
pub const FADE_MS: f64 = 160.0;

/// What the output plays now, to light notes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ear {
    /// Where the heard playhead is in the arrangement (ticks).
    pub ticks: f64,
    /// The arrangement's pass being heard (0: the first since play).
    pub pass: i64,
    /// The arrangement's length (ticks): it loops.
    pub total: i64,
    /// A short note's lit time (ticks, [`FADE_MS`] at the tempo).
    pub fade: f64,
}

impl Ear {
    pub fn new(ticks: f64, pass: i64, total: i64, bpm: f64) -> Ear {
        Ear { ticks, pass, total, fade: fade_ticks(bpm) }
    }

    /// How brightly a note of `pitch` written at `start`, `len` ticks long, is lit on a track
    /// playing with `groove`: 1 at its onset, 0 when it is not sounding.
    pub fn level(&self, pitch: u8, start: i64, len: i64, groove: &soundcraft_mix::Groove<'_>) -> f32 {
        let onset = groove.onset(Some(pitch), start as f64);
        level(onset, len as f64, self.ticks, self.fade, self.total as f64)
    }
}

/// [`FADE_MS`] in ticks at `bpm`.
pub fn fade_ticks(bpm: f64) -> f64 {
    FADE_MS / 1000.0 * bpm.max(1.0) / 60.0 * TICKS_PER_QUARTER as f64
}

/// How brightly a note heard from `onset` (ticks), `len` long, is lit with the heard playhead at
/// `heard`, in an arrangement `total` ticks long that loops (a note at its very end is still lit
/// just after the wrap): 1 at the onset, easing out to 0 over its length or `fade`, whichever
/// is longer, so it stays bright while it sounds and fades towards its end.
pub fn level(onset: f64, len: f64, heard: f64, fade: f64, total: f64) -> f32 {
    let mut d = heard - onset;
    if d < 0.0 && total > 0.0 {
        d += total;
    }
    let span = len.max(fade);
    if span <= 0.0 || !(0.0..span).contains(&d) {
        return 0.0;
    }
    let x = d / span;
    (1.0 - x * x) as f32
}

#[cfg(test)]
mod tests {
    use super::{Ear, fade_ticks, level};

    fn swung(swing: f64) -> soundcraft_mix::Groove<'static> {
        soundcraft_mix::Groove { swing, warp: None }
    }

    #[test]
    fn a_note_lights_at_its_onset_and_fades_over_its_length_or_the_moment() {
        let fade = fade_ticks(120.0);
        assert!((fade - 307.2).abs() < 1e-6, "160 ms at 120 bpm: a third of a beat");
        assert_eq!(level(960.0, 10.0, 959.0, fade, 7680.0), 0.0, "not yet");
        assert_eq!(level(960.0, 10.0, 960.0, fade, 7680.0), 1.0, "its onset");
        let mid = level(960.0, 10.0, 960.0 + fade / 2.0, fade, 7680.0);
        assert!(mid > 0.5 && mid < 1.0, "a short hit fades over the moment, not its length: {mid}");
        assert_eq!(level(960.0, 10.0, 960.0 + fade, fade, 7680.0), 0.0, "out");
        // A long note stays lit while it sounds.
        assert!(level(0.0, 1920.0, 1800.0, fade, 7680.0) > 0.0);
        assert_eq!(level(0.0, 1920.0, 1920.0, fade, 7680.0), 0.0);
        // A hit at the very end is still lit just after the wrap.
        assert!(level(7600.0, 10.0, 20.0, fade, 7680.0) > 0.5);
    }

    #[test]
    fn shuffle_moves_the_onset_as_the_player_does() {
        let ear = Ear::new(240.0, 0, 7680, 120.0);
        assert_eq!(ear.level(60, 240, 60, &swung(0.0)), 1.0, "straight: the second sixteenth sounds at 240");
        assert!(ear.level(60, 240, 60, &swung(1.0)) == 0.0, "swung: it sounds later");
        let late = Ear::new(soundcraft_mix::swung_tick(240.0, 1.0), 0, 7680, 120.0);
        assert_eq!(late.level(60, 240, 60, &swung(1.0)), 1.0);
    }
}
