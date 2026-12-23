//! The session page's three strips (the waveform, the sound's picture, the tangents view), the
//! arithmetic (pure): where each sits, the one time scale they share, and each one's own
//! vertical zoom.

/// The strips, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strip {
    Wave,
    Sound,
    Tangents,
}

impl Strip {
    pub const ALL: [Strip; 3] = [Strip::Wave, Strip::Sound, Strip::Tangents];

    /// Its place in the stack (and in lists kept per strip).
    pub fn index(self) -> usize {
        match self {
            Strip::Wave => 0,
            Strip::Sound => 1,
            Strip::Tangents => 2,
        }
    }

    pub fn height(self) -> f32 {
        match self {
            // Half of what it was when it stood alone (150).
            Strip::Wave => 75.0,
            Strip::Sound => 96.0,
            Strip::Tangents => 96.0 + LANES_H,
        }
    }

    /// Its top within the stack.
    pub fn top(self) -> f32 {
        Strip::ALL.iter().take(self.index()).map(|s| s.height() + GAP).sum()
    }
}

/// Between the strips.
pub const GAP: f32 = 6.0;
/// The chords' and the parts' lanes at the foot of the tangents view, each.
pub const LANE_H: f32 = 19.0;
pub const LANES_H: f32 = 2.0 * LANE_H + 2.0;

/// The whole stack's height.
pub fn stack_h() -> f32 {
    Strip::Tangents.top() + Strip::Tangents.height()
}

/// Where frame `at` of `frames` is across a strip `w` wide: the same on every strip.
pub fn x_of(at: u64, frames: u64, w: f32) -> f32 {
    (at.min(frames) as f64 / frames.max(1) as f64 * f64::from(w)) as f32
}

/// The fraction of the recording at `x` across a strip `w` wide.
pub fn fraction_at(x: f32, w: f32) -> f32 {
    (x / w.max(1.0)).clamp(0.0, 1.0)
}

/// The most a strip zooms in.
pub const Z_MAX: f32 = 12.0;

/// A strip's vertical zoom: how many times taller than the strip its content is, and which
/// height of the content (0 at its bottom, 1 at its top) is in the strip's middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VZoom {
    pub z: f32,
    pub mid: f32,
}

impl Default for VZoom {
    fn default() -> VZoom {
        VZoom { z: 1.0, mid: 0.5 }
    }
}

impl VZoom {
    fn held(z: f32, mid: f32) -> VZoom {
        let z = if z.is_finite() { z.clamp(1.0, Z_MAX) } else { 1.0 };
        let half = 0.5 / z;
        VZoom { z, mid: if mid.is_finite() { mid.clamp(half, 1.0 - half) } else { 0.5 } }
    }

    /// The content's heights in view, bottom and top (0 … 1).
    pub fn range(self) -> (f32, f32) {
        let half = 0.5 / self.z;
        (self.mid - half, self.mid + half)
    }

    /// Whether part of the content is out of view.
    pub fn cut(self) -> bool {
        self.z > 1.0 + 1e-4
    }

    /// Zoomed to `z`, keeping what is `at` of the way up the strip where it is.
    pub fn zoomed(self, z: f32, at: f32) -> VZoom {
        let (lo, _) = self.range();
        let y = lo + at.clamp(0.0, 1.0) / self.z;
        let z = z.clamp(1.0, Z_MAX);
        VZoom::held(z, y - at.clamp(0.0, 1.0) / z + 0.5 / z)
    }

    /// Moved up by `d` of the strip's height.
    pub fn panned(self, d: f32) -> VZoom {
        VZoom::held(self.z, self.mid + d / self.z)
    }

    /// How far down a strip `h` tall the content's height `v` (0 … 1) is drawn (outside it when
    /// out of view).
    pub fn y(self, v: f32, h: f32) -> f32 {
        let (lo, _) = self.range();
        h - (v - lo) * self.z * h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strips_stack_without_overlap_and_the_waveform_is_half_as_tall() {
        assert_eq!(Strip::Wave.height(), 75.0);
        for (a, b) in [(Strip::Wave, Strip::Sound), (Strip::Sound, Strip::Tangents)] {
            assert_eq!(a.top() + a.height() + GAP, b.top());
        }
        assert_eq!(stack_h(), Strip::ALL.iter().map(|s| s.height()).sum::<f32>() + 2.0 * GAP);
    }

    #[test]
    fn the_playhead_and_the_pointer_share_one_time_scale() {
        let (frames, w) = (480_000u64, 873.0);
        for at in [0u64, 1, 123_456, 479_999, 480_000] {
            let x = x_of(at, frames, w);
            assert!((0.0..=w).contains(&x));
            let back = f64::from(fraction_at(x, w)) * frames as f64;
            assert!((back - at as f64).abs() < 2.0, "{at} {back}");
        }
        assert_eq!(x_of(900_000, frames, w), w, "never past the end");
        assert_eq!((fraction_at(-5.0, w), fraction_at(w + 9.0, w)), (0.0, 1.0));
        assert_eq!(x_of(5, 0, w), 0.0, "an empty recording");
    }

    #[test]
    fn zoom_keeps_what_is_under_the_pointer_and_never_shows_past_the_content() {
        let v = VZoom::default();
        assert_eq!((v.range(), v.cut()), ((0.0, 1.0), false));
        assert_eq!((v.y(0.0, 80.0), v.y(1.0, 80.0)), (80.0, 0.0));
        for at in [0.2, 0.5, 0.9] {
            let z = v.zoomed(4.0, at);
            let (lo, hi) = z.range();
            assert!((hi - lo - 0.25).abs() < 1e-5 && z.cut());
            assert!((lo + at * 0.25 - at).abs() < 1e-5, "what was there stays there");
            assert!((z.y(at, 80.0) - (1.0 - at) * 80.0).abs() < 1e-3);
        }
        // Panned past an end it stops there; zoomed out it is whole again.
        let top = v.zoomed(4.0, 0.5).panned(9.0);
        assert!((top.range().1 - 1.0).abs() < 1e-6);
        let bottom = top.panned(-99.0);
        assert!(bottom.range().0.abs() < 1e-6);
        assert_eq!(bottom.zoomed(1.0, 0.1), VZoom::default());
        assert_eq!(v.zoomed(99.0, 0.5).z, Z_MAX);
        assert_eq!(v.panned(0.4), v, "nothing cut: nothing to pan");
    }
}
