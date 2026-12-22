//! The bug (see `ui::bug3d`): a small button over the vertical zoom brings the owner's shiny bug
//! into the middle of the window, over everything; it dances while the arrangement plays.
//!
//! UI state only, off at every start. While it is off there is no widget at all; brought back, it
//! stands in the middle again.

use super::{Message, Tangents};
use crate::model::theme::CurveColour;
use crate::ui::bug3d::{self, Bug};
use crate::ui::icons::Icon;
use crate::ui::{menu, theme};
use iced::Element;

/// The button's side.
pub(super) const BUTTON: f32 = 28.0;

impl Tangents {
    /// The bug for the window's top (see `ui::guard`), while it is out.
    pub(super) fn bug_fore(&self) -> Option<Element<'_, Message>> {
        self.bug.then(|| {
            let beat = self.studio.ticks_per_beat() as f64;
            bug3d::view(Bug {
                beat: self.head_ticks() as f64 / beat,
                bar: (self.studio.ticks_per_bar() as f64 / beat) as f32,
                playing: self.playing(),
                posed: self.shot_play.is_some(),
                body: theme::curve_ink(CurveColour::Cyan),
                inlay: theme::curve_ink(CurveColour::Pink),
                dark: theme::is_dark(),
            })
        })
    }

    pub(super) fn bug_button(&self) -> Element<'static, Message> {
        menu::icon_button(Icon::Bug, BUTTON - 14.0, Some(Message::Bug), self.bug)
    }

    /// The look-only instance's steps: `bug` (out, or away), `bug:<beat>` (out, shown playing there).
    pub(super) fn look_bug(&mut self, beat: Option<&str>) -> bool {
        let Some(beat) = beat else {
            self.bug = !self.bug;
            return true;
        };
        let Ok(beat) = beat.parse::<f64>() else { return false };
        self.bug = true;
        self.shot_play = Some((beat * self.studio.ticks_per_beat() as f64) as i64);
        true
    }
}
