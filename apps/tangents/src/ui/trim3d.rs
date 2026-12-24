//! When a 3D view lets go of its render targets.
//!
//! iced trims a shader pipeline's storage after each window's draw. A pipeline that is asked
//! "were you drawn since the last trim?" and frees its targets on the first no frees them every
//! frame as soon as a second window is open: the window that does not show the view reports it
//! unused, and the one that does makes them again (a full-window room's 4× multisampled targets
//! are well over a hundred megabytes). So the targets go only once the view was not drawn for
//! [`IDLE_TRIMS`] trims in a row: a few frames after it closed, whatever number of windows.

/// Trims in a row without a draw before the targets go.
pub const IDLE_TRIMS: u8 = 12;

/// A pipeline's use since its last trims.
#[derive(Debug, Default)]
pub struct Use {
    drawn: bool,
    idle: u8,
}

impl Use {
    pub const fn new() -> Use {
        Use { drawn: false, idle: 0 }
    }

    /// The view was drawn.
    pub fn drawn(&mut self) {
        self.drawn = true;
    }

    /// A trim: whether the targets should go now.
    pub fn trimmed(&mut self) -> bool {
        self.idle = if std::mem::take(&mut self.drawn) { 0 } else { self.idle.saturating_add(1) };
        self.idle == IDLE_TRIMS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a second window open every other trim follows a draw without the view: the targets
    /// stay. Once the view is gone they go, once.
    #[test]
    fn targets_stay_while_the_view_is_drawn_in_any_window_and_go_a_little_after_it_closed() {
        let mut u = Use::new();
        for _ in 0..1000 {
            u.drawn();
            assert!(!u.trimmed(), "the window that shows it");
            assert!(!u.trimmed(), "the window that does not");
        }
        let gone: Vec<bool> = (0..100).map(|_| u.trimmed()).collect();
        assert_eq!(gone.iter().filter(|g| **g).count(), 1, "let go of once");
        assert!(gone.iter().position(|g| *g).is_some_and(|at| at > 1), "not at the first frame without it");
    }
}
