//! tangents' widgets and look. Nothing here touches the engine: views get what they show from the
//! app state and send [`crate::app::Message`]s back.

pub mod backdrop;
pub mod piano_roll;
pub mod theme;
pub mod toolbar;

use crate::app::Message;
use iced::widget::{row, space, text};
use iced::{Element, Length};
use theme::white;

/// Height of the status line.
pub const STATUS_H: f32 = 20.0;

pub const HINT: &str = "click a cell to add or remove a note  ·  drag to paint  ·  space plays  ·  cmd z undo  ·  shift cmd z redo";

/// The slim line at the bottom: the hint, or the last engine error, and what is playing.
pub fn status_line<'a>(error: Option<&'a str>, instrument: &'a str) -> Element<'a, Message> {
    let left = match error {
        Some(e) => text(e).size(12).color(theme::ERROR),
        None => text(HINT).size(12).color(white(120)),
    };
    let right = text(format!("{instrument}  ·  1 bar  ·  4/4")).size(12).color(white(120));
    row![left, space().width(Length::Fill), right].height(STATUS_H).into()
}
