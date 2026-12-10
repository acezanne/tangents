//! The input language of the panel's controls (faders, the strips' pans): press, drag, release,
//! double-click to reset, wheel steps, and a click on a label (show the parameter in the
//! automation lane, pick a pad). The controls work in normalised 0..1 travel, so log parameters
//! feel even; the app maps that through the parameter's descriptor or the fader's dB taper.
//! (The name is the rotary knobs' it replaced.)

/// Shift makes a drag this many times finer.
pub const FINE: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KnobInput {
    Begin,
    /// Moved by `dy` pixels (down is positive) while held.
    Drag {
        dy: f32,
        fine: bool,
    },
    End,
    Reset,
    /// One wheel step up (+1) or down (-1).
    Step {
        dir: i8,
        fine: bool,
    },
    /// The label was clicked: show the parameter in the automation lane.
    Lane,
    /// A right click (it does not move the control): its automation menu.
    Context(Spot),
}

/// Where a right click was (window) and the control's bounds (window), for a menu at the
/// pointer and a panel beside the control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: iced::Point,
    pub bounds: iced::Rectangle,
}

/// An input for the synth parameter `id`.
#[derive(Clone, Debug, PartialEq)]
pub struct KnobEvent {
    pub id: &'static str,
    pub input: KnobInput,
}

/// Normalised travel after one wheel step (a fiftieth, a five-hundredth with shift).
pub fn step_of(n: f32, dir: i8, fine: bool) -> f32 {
    (n + f32::from(dir) * if fine { 0.002 } else { 0.02 }).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::step_of;

    #[test]
    fn wheel_steps_are_small_and_shift_is_finer() {
        assert!((step_of(0.5, 1, false) - 0.52).abs() < 1e-6);
        assert!((step_of(0.5, -1, true) - 0.498).abs() < 1e-6);
        assert_eq!(step_of(1.0, 1, false), 1.0);
    }
}
