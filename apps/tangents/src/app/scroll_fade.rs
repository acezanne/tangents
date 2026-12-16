//! The scrollbars' fade (see `theme::scroll`): a scroll wheel or trackpad turn that a widget
//! took marks the moment; the thumb of the scrollable under the pointer then shows, holds for
//! [`HOLD`] and fades over [`FADE`]. The frames run only for that second and stop: nothing
//! ticks at rest (see `idle_tests`).

use super::Tangents;
use std::time::{Duration, Instant};

/// How long a just-scrolled thumb stays at full strength.
pub const HOLD: Duration = Duration::from_millis(700);
/// Then how long it takes to fade out.
pub const FADE: Duration = Duration::from_millis(300);

/// The thumb's strength `since` the last scroll: 1 through [`HOLD`], down to 0 over [`FADE`].
pub fn glow(since: Duration) -> f32 {
    if since <= HOLD {
        1.0
    } else if since >= HOLD + FADE {
        0.0
    } else {
        let t = (since - HOLD).as_secs_f32() / FADE.as_secs_f32();
        1.0 - t
    }
}

impl Tangents {
    /// Something was scrolled (a wheel or trackpad turn a widget took).
    pub(super) fn scrolled(&mut self) {
        self.scroll_seen = Some(Instant::now());
    }

    /// The time since the last scroll, by the app's clock (its last tick, or now if none
    /// came since).
    fn since_scroll(&self) -> Option<Duration> {
        let seen = self.scroll_seen?;
        let now = self.last_tick.filter(|t| *t > seen).unwrap_or(seen);
        Some(now.saturating_duration_since(seen))
    }

    /// The thumb's strength now (0 when nothing was just scrolled).
    pub(crate) fn scroll_glow(&self) -> f32 {
        self.since_scroll().map_or(0.0, glow)
    }

    /// Whether the fade still runs (the frames go on until it ends).
    pub(crate) fn scroll_fading(&self) -> bool {
        self.since_scroll().is_some_and(|d| d < HOLD + FADE)
    }

    /// Upkeep: the fade over, the moment is forgotten.
    pub(super) fn scroll_fade_tick(&mut self) {
        if self.scroll_seen.is_some() && !self.scroll_fading() {
            self.scroll_seen = None;
            self.scroll_from_margin = false;
        }
    }

    /// A wheel or trackpad turn in the window's margin right of the panel: the inspector
    /// scrolls by it, as fast as under the pointer (iced's 60 points a line), and its thumb
    /// shows and fades. Folded, nothing.
    pub(super) fn margin_wheel(&mut self, d: iced::mouse::ScrollDelta) -> iced::Task<super::Message> {
        if !self.view.synth_open {
            return iced::Task::none();
        }
        let dy = margin_scroll(d);
        if dy == 0.0 {
            return iced::Task::none();
        }
        self.scrolled();
        self.scroll_from_margin = true;
        let by = iced::widget::operation::AbsoluteOffset { x: 0.0, y: dy };
        iced::widget::operation::scroll_by(iced::advanced::widget::Id::new(super::autoauto::INSPECTOR_SCROLL), by)
    }
}

/// How far down a turn `d` scrolls (as a scrollable under the pointer does: 60 points a line).
pub fn margin_scroll(d: iced::mouse::ScrollDelta) -> f32 {
    match d {
        iced::mouse::ScrollDelta::Lines { y, .. } => -y * 60.0,
        iced::mouse::ScrollDelta::Pixels { y, .. } => -y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{self, Thumb};

    #[test]
    fn the_thumb_holds_then_fades_then_is_gone() {
        assert_eq!(glow(Duration::ZERO), 1.0);
        assert_eq!(glow(HOLD), 1.0);
        let mid = glow(HOLD + FADE / 2);
        assert!((mid - 0.5).abs() < 0.01, "{mid}");
        assert_eq!(glow(HOLD + FADE), 0.0);
        assert_eq!(glow(Duration::from_secs(5)), 0.0);
    }

    #[test]
    fn a_thumb_shows_near_the_edge_when_held_or_just_scrolled() {
        // At rest, nothing: no track, no thumb.
        assert_eq!(theme::scroll_thumb(false, false, false, 0.0), Thumb::Hidden);
        assert_eq!(theme::scroll_thumb(true, false, false, 0.0), Thumb::Hidden);
        // Scrolled under the pointer: thin, as strong as the fade says.
        assert_eq!(theme::scroll_thumb(true, false, false, 0.4), Thumb::Thin(0.4));
        // Another scrollable, not under the pointer, stays hidden.
        assert_eq!(theme::scroll_thumb(false, false, false, 1.0), Thumb::Hidden);
        // Near the edge or held: thick.
        assert_eq!(theme::scroll_thumb(true, true, false, 0.0), Thumb::Thick);
        assert_eq!(theme::scroll_thumb(true, false, true, 0.0), Thumb::Thick);
    }

    #[test]
    fn the_scrollbar_takes_no_layout_width() {
        // Floating: no spacing set, so iced lays the content out under it at full width.
        let s = theme::scrollbar();
        let d = format!("{s:?}");
        assert!(d.contains("spacing: None"), "{d}");
        const { assert!(theme::SCROLL_THIN < theme::SCROLL_THUMB && theme::SCROLL_THUMB <= theme::SCROLL_RAIL) };
    }

    #[test]
    fn a_scroll_fades_and_then_the_app_rests() {
        let mut a = Tangents::boot(None);
        assert!(!a.scroll_fading());
        a.scrolled();
        let t0 = a.scroll_seen.unwrap();
        assert!(a.scroll_fading());
        assert!(a.frame_reasons().contains(&"scroll fade"));
        assert_eq!(a.scroll_glow(), 1.0);
        let _ = a.update(super::super::Message::Tick(t0 + HOLD + FADE / 2));
        assert!(a.scroll_glow() > 0.0 && a.scroll_glow() < 1.0);
        let _ = a.update(super::super::Message::Tick(t0 + HOLD + FADE + Duration::from_millis(20)));
        assert_eq!(a.scroll_glow(), 0.0);
        assert!(a.scroll_seen.is_none());
        assert!(!a.frame_reasons().contains(&"scroll fade"));
    }
}
