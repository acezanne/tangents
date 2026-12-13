//! Micro-timing, the pure side: how alt + scroll turns into milliseconds (or grid steps), how
//! an offset reads, and what the look & feel keeps about it.
//!
//! A note, drum hit, canvas shape or audio clip can sound a little before or after where it is
//! written: automatically (the shuffle, autotouch) or by hand (a manual offset, which overrides
//! the automatic ones; see `soundcraft_mix::timing`). Over an item, alt + scroll nudges its
//! manual offset by [`MS_PER_NOTCH`] a wheel notch (a trackpad's pixels add up to notches);
//! alt + shift + scroll moves it by grid steps instead, as the arrow keys do. Wheel up (away)
//! or a swipe right is later; the look & feel can flip that.

use serde::{Deserialize, Serialize};

/// Milliseconds a wheel notch nudges.
pub const MS_PER_NOTCH: f64 = 1.0;
/// Pixels a notch is (the editors give a wheel's lines as 16 px each).
pub const NOTCH_PX: f32 = 16.0;
/// A trackpad's pixels a notch is: finer, a swipe is many pixels.
pub const PAD_NOTCH_PX: f32 = 8.0;
/// A burst of scrolling ends after this long without (s): one undo step each.
pub const BURST_S: f64 = 0.6;
/// Two alt presses on an item within this long are a double-click (s).
pub const DOUBLE_S: f64 = 0.4;

/// Which timing marks the editors draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Marks {
    /// Manual and automatic offsets.
    #[default]
    All,
    /// Manual offsets only.
    Manual,
    Off,
}

impl Marks {
    pub const ALL: [Marks; 3] = [Marks::Off, Marks::Manual, Marks::All];

    pub fn label(self) -> &'static str {
        match self {
            Marks::All => "all",
            Marks::Manual => "manual only",
            Marks::Off => "off",
        }
    }

    /// Whether a mark of this kind (manual or automatic) is drawn at all.
    pub fn shows(self, manual: bool) -> bool {
        match self {
            Marks::All => true,
            Marks::Manual => manual,
            Marks::Off => false,
        }
    }
}

/// The look & feel's micro-timing settings (kept in `prefs.json` with the theme).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TimingLook {
    #[serde(default, skip_serializing_if = "is_all")]
    pub marks: Marks,
    /// Alt + scroll the other way round: wheel down (towards you) or a swipe left is later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
}

fn is_all(m: &Marks) -> bool {
    *m == Marks::All
}

impl TimingLook {
    pub fn is_default(&self) -> bool {
        *self == TimingLook::default()
    }
}

/// How much later a scroll asks for, in its own units (positive: later), from the editors'
/// deltas (`dx`, `dy`: the wheel's lines times 16 px or a trackpad's pixels, as the views
/// scroll: positive `dy` is the wheel towards you, positive `dx` a swipe left). The larger
/// axis counts: up (away) is later, a swipe right is later; `flipped` turns both round.
pub fn later_by(dx: f32, dy: f32, flipped: bool) -> f32 {
    let v = if dx.abs() > dy.abs() { -dx } else { -dy };
    if flipped { -v } else { v }
}

/// A burst's scrolling, added up: the notches it makes, the rest kept for the next event.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Wheel {
    rest: f32,
}

impl Wheel {
    /// Adds `amount` (from [`later_by`]); whole notches out (a wheel's line, or
    /// [`PAD_NOTCH_PX`] of a trackpad's pixels when `pixels`).
    pub fn add(&mut self, amount: f32, pixels: bool) -> i64 {
        let unit = if pixels { PAD_NOTCH_PX } else { NOTCH_PX };
        // A wheel's notch always counts, however the system scales it.
        let amount = if !pixels && amount != 0.0 && amount.abs() < unit { unit * amount.signum() } else { amount };
        self.rest += amount;
        let n = (self.rest / unit).trunc();
        self.rest -= n * unit;
        n as i64
    }

    pub fn reset(&mut self) {
        self.rest = 0.0;
    }
}

/// An offset as a person reads it: "+7 ms late", "−4 ms early", "auto" (none).
pub fn words(ms: Option<f64>) -> String {
    match ms {
        Some(ms) if ms > 0.0 => format!("+{} ms late", short(ms)),
        Some(ms) if ms < 0.0 => format!("\u{2212}{} ms early", short(-ms)),
        _ => "auto".into(),
    }
}

/// An offset in a mark's caption: "+7 ms", "−4 ms", "+12.5 ms".
pub fn caption(ms: f64) -> String {
    let sign = if ms < 0.0 { "\u{2212}" } else { "+" };
    format!("{sign}{} ms", short(ms.abs()))
}

fn short(ms: f64) -> String {
    let r = (ms * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 { format!("{}", r.round() as i64) } else { format!("{r:.1}") }
}

/// The readout while nudging: the value, for how many items, and what 0 means.
pub fn readout(ms: Option<f64>, count: usize, what: &str) -> String {
    let v = words(ms);
    let v = if ms.is_none() { "auto (0 ms: back to shuffle and autotouch)".to_string() } else { v };
    if count > 1 { format!("{count} {what}: {v}") } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_or_a_swipe_right_is_later_and_flips() {
        // The wheel away (up) is negative dy in the views' deltas.
        assert!(later_by(0.0, -16.0, false) > 0.0);
        assert!(later_by(0.0, 16.0, false) < 0.0);
        // A swipe right is negative dx.
        assert!(later_by(-10.0, 2.0, false) > 0.0);
        assert!(later_by(0.0, -16.0, true) < 0.0);
        assert!(later_by(-10.0, 0.0, true) < 0.0);
    }

    #[test]
    fn notches_add_up_and_a_wheel_notch_always_counts() {
        let mut w = Wheel::default();
        assert_eq!(w.add(16.0, false), 1);
        assert_eq!(w.add(-32.0, false), -2);
        assert_eq!(w.add(4.0, false), 1, "a small notch from a scaled wheel still counts");
        w.reset();
        assert_eq!(w.add(5.0, true), 0);
        assert_eq!(w.add(5.0, true), 1, "a trackpad's pixels add up");
        assert_eq!(w.add(-30.0, true), -3);
    }

    #[test]
    fn words_read_as_late_early_or_auto() {
        assert_eq!(words(Some(7.0)), "+7 ms late");
        assert_eq!(words(Some(-4.0)), "\u{2212}4 ms early");
        assert_eq!(words(Some(12.5)), "+12.5 ms late");
        assert_eq!(words(None), "auto");
        assert_eq!(caption(-3.0), "\u{2212}3 ms");
        assert_eq!(readout(Some(2.0), 3, "hits"), "3 hits: +2 ms late");
        assert!(readout(None, 1, "hits").starts_with("auto"));
    }

    #[test]
    fn the_settings_default_to_all_marks_unflipped_and_old_prefs_read() {
        let t: TimingLook = serde_json::from_str("{}").unwrap_or_default();
        assert_eq!(t, TimingLook::default());
        assert!(t.is_default() && t.marks == Marks::All && !t.flipped);
        let f = TimingLook { marks: Marks::Manual, flipped: true };
        let back: TimingLook = serde_json::from_str(&serde_json::to_string(&f).unwrap_or_default()).unwrap_or_default();
        assert_eq!(back, f);
        assert!(Marks::Manual.shows(true) && !Marks::Manual.shows(false) && !Marks::Off.shows(true));
    }
}
