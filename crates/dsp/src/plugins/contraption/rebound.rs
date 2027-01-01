//! What an exciter does after it has struck, as a stick in a drummer's hand: it comes off with a share of
//! its speed (its tip's [`Tip::lively`](super::Tip)) and is pushed back down by the fingers, lands a
//! little softer and a little sooner, and so on until it lies still. The push is the only setting:
//! at 0 the stick is taken away after one hit; a light one lets it fly high and land a few times, far
//! apart; a firm one keeps it close, a fast flutter; all the way it is pressed into a buzz.
//!
//! The push may change while it bounces, and what is in the air then follows it: pushed harder, it comes
//! down sooner. A push that comes a moment after the hit ([`CAUGHT`]) still catches the stick.

use super::TIPS;

/// The seconds between a full hit and the next, a wooden tip pushed as lightly and as hard as can be.
const LIGHT: f64 = 0.3;
const PRESSED: f64 = 0.018;
/// The seconds a stick nobody pushes stays near enough to be caught.
const CAUGHT: f64 = 0.08;
/// Landing softer than this, or this soon again, it lies still.
const SOFTEST: f64 = 0.015;
const SOONEST: f64 = 0.003;
/// The longest it goes on bouncing, seconds (about: pushed as lightly as can be).
pub(super) const LASTS: f64 = 1.5;

/// An exciter in the air.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bounce {
    /// How high it is and how fast it goes up, where a full hit comes down at speed 1.
    height: f64,
    speed: f64,
    /// The hit it began with: no landing is harder.
    first: f64,
    /// The seconds since anything pushed it.
    free: f64,
    /// The voice it struck, and the note that had it.
    pub voice: usize,
    pub note: Option<u8>,
}

/// It lands: after so many seconds, and how hard (0 … 1).
pub(super) struct Land {
    pub after: f64,
    pub strength: f64,
}

fn lively(tip: usize) -> f64 {
    TIPS.get(tip).unwrap_or(&TIPS[0]).lively
}

/// How fast a push of `down` (over 0 … 1) turns it round.
fn pull(down: f64, weight: f64) -> f64 {
    let gap = LIGHT * (PRESSED / LIGHT).powf(down.clamp(0.0, 1.0));
    2.0 * TIPS[0].lively / gap * 2f64.powf(0.5 - weight.clamp(0.0, 1.0))
}

impl Bounce {
    /// As it comes off a hit of `strength`.
    pub fn off(strength: f64, tip: usize, voice: usize, note: Option<u8>) -> Bounce {
        Bounce { height: 0.0, speed: lively(tip) * strength, first: strength, free: 0.0, voice, note }
    }

    /// Whether it is still to land, pushed `down`.
    pub fn flies(&self, down: f64) -> bool {
        self.speed.is_finite() && if down > 0.0 { self.speed != 0.0 || self.height > 0.0 } else { self.free < CAUGHT }
    }

    /// On for at most `seconds`, pushed `down` (0 … 1): up to where it lands, if it does.
    pub fn fly(&mut self, seconds: f64, down: f64, weight: f64, tip: usize) -> Option<Land> {
        if down <= 0.0 {
            self.height += self.speed.max(0.0) * seconds;
            self.free += seconds;
            return None;
        }
        self.free = 0.0;
        if self.speed == 0.0 && self.height <= 0.0 {
            return None;
        }
        let a = pull(down, weight);
        let lands = (self.speed * self.speed + 2.0 * a * self.height).max(0.0).sqrt();
        let after = (self.speed + lands) / a;
        if after > seconds {
            self.height = (self.height + (self.speed - 0.5 * a * seconds) * seconds).max(0.0);
            self.speed -= a * seconds;
            return None;
        }
        let strength = lands.min(self.first);
        let up = lively(tip) * strength;
        // (Too soft or too soon again: it lies still.)
        let still = up < SOFTEST || 2.0 * up / a < SOONEST;
        (self.height, self.speed) = (0.0, if still { 0.0 } else { up });
        Some(Land { after: after.max(0.0), strength })
    }
}
