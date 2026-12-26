//! The rings that run out over a sheet from the transducer while it plays: where it is loud now they
//! start high, and what it played a moment ago is that much farther out. The shader draws them
//! (`wave_at` in `contraption.wgsl`); this keeps how loud it was.

use std::f32::consts::TAU;
use std::time::Instant;

/// The levels kept: the one now, and one each [`STEP`] seconds before.
pub const LEVELS: usize = 16;
const STEP: f32 = 0.07;
/// How fast they run (the contraption's units a second), and from one to the next.
const SPEED: f32 = 0.7;
const LENGTH: f32 = 0.13;
/// Lower than this there is nothing to see.
const LEAST: f32 = 0.01;
/// The longest step taken at once, seconds.
const MAX_STEP: f32 = 0.05;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Waves {
    /// The newest first (0 … 1).
    levels: [f32; LEVELS],
    /// How long ago the second was, a share of [`STEP`].
    since: f32,
    /// Where in its swing the transducer is (0 … a turn).
    phase: f32,
    last: Option<Instant>,
}

impl Waves {
    /// On to `now`, the transducer playing at `level` (0 … 1).
    pub fn step(&mut self, now: Instant, level: f32) {
        self.levels[0] = if level > LEAST { level.min(1.0) } else { 0.0 };
        if !self.moving() {
            *self = Waves::default();
            return;
        }
        let dt = self.last.map_or(1.0 / 60.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(MAX_STEP);
        self.last = Some(now);
        self.phase = (self.phase + TAU * SPEED / LENGTH * dt) % TAU;
        self.since += dt / STEP;
        // (A step is longer than any `dt`.)
        if self.since >= 1.0 {
            self.since -= 1.0;
            self.levels.copy_within(0..LEVELS - 1, 1);
        }
    }

    /// Whether any is on its way.
    pub fn moving(&self) -> bool {
        self.levels.iter().any(|l| *l > 0.0)
    }

    /// How far out the transducer's cone is (−1 … 1).
    pub fn cone(&self) -> f32 {
        self.levels[0] * self.phase.sin()
    }

    /// As the shader has them, starting at `at`, `radius` out: `wave`, `ring`, `levels`.
    pub fn floats(&self, at: [f32; 3], radius: f32) -> [f32; 8 + LEVELS] {
        let mut f = [0.0; 8 + LEVELS];
        f[..8].copy_from_slice(&[at[0], at[1], at[2], radius, self.phase, TAU / LENGTH, 1.0 / (SPEED * STEP), self.since]);
        f[8..].copy_from_slice(&self.levels);
        f
    }
}
