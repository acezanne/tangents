//! Behind the welcome wordmark, the background's spectrum line (`ui::spectrum`, the same
//! drawing and the same levels as the main screen's): while something sounds, the output's
//! spectrum; in silence, a quiet made-up wave swaying slowly.
//!
//! **What it costs.** The sway moves on its own tick ([`SWAY_TICK`], 25 a second), only while
//! the welcome screen shows (not the piano room over it) and the app's window has the focus
//! ([`Tangents::welcome_sways`]); nothing ticks for it anywhere else. The look tool never ticks
//! it: its shots show the wave at its start.

use super::super::Tangents;
use crate::model::project::Visual;
use crate::ui::spectrum::{self, Picture};
use iced::Element;
use std::time::{Duration, Instant};

/// The sway's tick: about 25 frames a second, enough for a slow movement.
pub const SWAY_TICK: Duration = Duration::from_millis(40);
/// The made-up wave's points across the window.
const POINTS: usize = 96;
/// The longest step a tick moves it (after a pause it carries on, no jump).
const MAX_STEP_S: f32 = 0.25;

/// The made-up wave and where it is in its sway.
pub struct Sway {
    /// Seconds swayed.
    pub phase: f32,
    last: Option<Instant>,
    /// The wave's levels now (0 … 1).
    pub levels: Vec<f32>,
}

impl Default for Sway {
    fn default() -> Self {
        Sway { phase: 0.0, last: None, levels: wave(0.0) }
    }
}

impl Sway {
    /// One tick at `now`.
    pub fn tick(&mut self, now: Instant) {
        if let Some(last) = self.last {
            self.phase += now.saturating_duration_since(last).as_secs_f32().min(MAX_STEP_S);
        }
        self.last = Some(now);
        self.levels = wave(self.phase);
    }
}

/// The made-up wave at `t` seconds: low, slow, two gentle swells drifting against each other.
pub fn wave(t: f32) -> Vec<f32> {
    use std::f32::consts::TAU;
    (0..POINTS)
        .map(|i| {
            let x = i as f32 / (POINTS - 1) as f32;
            // Fading in at the ends, so it does not stop short at the window's edges.
            let ends = (x * (1.0 - x) * 4.0).sqrt();
            let swell = 0.10 * (TAU * (1.3 * x + 0.05 * t)).sin() + 0.05 * (TAU * (3.1 * x - 0.09 * t)).sin();
            (0.22 + swell) * ends
        })
        .collect()
}

impl Tangents {
    /// Whether the sway ticks: the welcome screen shows, the window has the focus.
    pub(crate) fn welcome_sways(&self) -> bool {
        self.gallery.welcome.is_some() && !self.room.open && self.view.focused
    }

    /// Whether the line shows the output's spectrum (something sounds), not the made-up wave.
    pub(crate) fn welcome_hears(&self) -> bool {
        matches!(self.spectrum.style, Visual::Spectrum | Visual::Drift) && self.spectrum.analyzer.showing()
    }

    /// The line, a layer the size of the wordmark's band.
    pub(in crate::app) fn welcome_spectrum(&self) -> Element<'_, super::Message> {
        let p = if self.welcome_hears() {
            Picture::Behind(self.spectrum.analyzer.levels(), 1.0)
        } else {
            Picture::Behind(&self.gallery.sway.levels, 0.75)
        };
        spectrum::picture(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::app::gallery::GalleryMsg;

    #[test]
    fn the_wave_is_low_and_sways_slowly() {
        let (a, b) = (wave(0.0), wave(0.5));
        assert!(a.iter().chain(&b).all(|l| (0.0..=0.4).contains(l)), "low");
        let moved = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(moved > 0.0 && moved < 0.03, "slow: {moved} in half a second");
        let mut s = Sway::default();
        let t0 = Instant::now();
        s.tick(t0);
        s.tick(t0 + Duration::from_secs(5));
        assert!((s.phase - MAX_STEP_S).abs() < 1e-6, "after a pause: no jump");
    }

    #[test]
    fn the_sway_ticks_only_on_the_welcome_screen_with_the_focus() {
        let mut a = Tangents::boot_welcome(None);
        assert!(a.gallery.welcome.is_some() && a.welcome_sways(), "the welcome screen, focused");
        let _ = a.update(Message::Focus(false));
        assert!(!a.welcome_sways(), "the window lost the focus: still");
        let _ = a.update(Message::Focus(true));
        assert!(a.welcome_sways());
        // Ticks move it (time driven here).
        let t0 = Instant::now();
        let _ = a.update(Message::Gallery(GalleryMsg::Sway(t0)));
        let _ = a.update(Message::Gallery(GalleryMsg::Sway(t0 + SWAY_TICK)));
        assert!(a.gallery.sway.phase > 0.0);
        // Off the welcome screen: still.
        let _ = a.update(Message::Gallery(crate::app::gallery::GalleryMsg::New));
        assert!(a.gallery.welcome.is_none() && !a.welcome_sways(), "the main screen: no sway");
    }
}
