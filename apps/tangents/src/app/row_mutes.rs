//! The drum rows' mutes as a control of the matrix's (`What::RowMute`, a stepped target: on from
//! a half): every way of switching one (its name in the grid, the pad's dot in the sampler's
//! panel, its mute hotkey) is a bound control's pick, so the events lane keeps it, a loop of it
//! becomes its automation, and rows, drawn curves and controllers reach it as any switch.
//!
//! **Its own setting** stays what it was: a performance toggle kept in the tangents file, no undo
//! step (see `model::drums`). A take or an auto-automate loop puts it back itself.
//!
//! **Driven**, the matrix wins over it, in the mixer (`soundcraft_mix::ModParam::RowMute`: which
//! hits are struck, as with a manual mute; what sounds rings on), live and in a bounce alike. What
//! shows or plays a row by its mute asks [`Tangents::row_mutes_heard`].

use super::bind::{BoundEvent, BoundInput};
use super::mixer::MixMsg;
use super::{Message, Tangents};
use crate::model::drums::{ROWS, RowMutes};
use crate::model::matrix::{Target, What};
use crate::ui::knob::Spot;
use soundcraft_engine::model::TrackId;

/// Row `row`'s mute by name ("bd mute").
pub(super) fn name(row: u8) -> String {
    format!("{} mute", ROWS.get(usize::from(row)).copied().unwrap_or("row"))
}

impl Tangents {
    /// Drum track `t`'s row `row`'s mute as a matrix target.
    pub(super) fn row_mute_target(t: TrackId, row: usize) -> Target {
        Target { track: t.0, what: What::RowMute { row: u8::try_from(row).unwrap_or(u8::MAX) } }
    }

    fn row_mute_event(t: TrackId, row: usize, input: BoundInput, apply: Option<Message>) -> Message {
        let axes = vec![vec![Self::row_mute_target(t, row)]];
        Message::Bound(Box::new(BoundEvent { axes, input, host: None, apply: apply.map(Box::new) }))
    }

    /// Row `row` of drum track `t` muted or not, as a control's pick.
    pub(super) fn row_mute_to(t: TrackId, row: usize, on: bool) -> Message {
        Self::row_mute_event(t, row, BoundInput::Pick(usize::from(on)), Some(Message::Mix(MixMsg::RowMute(t.0, row, on))))
    }

    /// Row `row` of drum track `t` switched (its name in the grid).
    pub(super) fn row_mute_press(&self, t: TrackId, row: usize) -> Message {
        let on = !self.studio.row_mutes_of(t).get(row).copied().unwrap_or(false);
        Self::row_mute_to(t, row, on)
    }

    /// A right click on row `row`'s name at `at` in the window: its automation menu.
    pub(super) fn row_mute_menu(&self, t: TrackId, row: usize, at: iced::Point) -> Message {
        let spot = Spot { at, bounds: iced::Rectangle::new(at, iced::Size::new(1.0, 1.0)) };
        Self::row_mute_event(t, row, BoundInput::Context(spot), None)
    }

    /// Row `row` of drum track `t` muted or not: kept in the tangents file, not an undo step,
    /// heard from the next audio block.
    pub(super) fn set_row_mute(&mut self, t: TrackId, row: usize, on: bool) {
        let mut mutes = self.studio.row_mutes_of(t);
        let Some(m) = mutes.get_mut(row) else { return };
        *m = on;
        self.studio.set_row_mutes_of(t, mutes);
        self.projects.note_row_mutes(&self.studio);
        // Rows tied to parts go back to it when no part of theirs plays (see `matrix::rest_values`).
        self.apply_matrix();
    }

    /// After a take or a loop on `targets`: the drum rows' mutes among them back as they were
    /// (`rest`, travel), as the history puts back what is a step in it.
    pub(super) fn row_mutes_back(&mut self, targets: &[Target], rest: &[f32]) {
        for (t, v) in targets.iter().zip(rest) {
            if let What::RowMute { row } = t.what {
                self.set_row_mute(TrackId(t.track), usize::from(row), *v >= 0.5);
            }
        }
    }

    /// Whether the matrix drives each row of drum track `t`'s mute.
    fn row_mutes_driven(&self, t: TrackId) -> RowMutes {
        let on = self.matrix.table.as_ref().map_or(0, |m| m.mutes_on(t));
        let map = self.studio.drum_map_of(t);
        std::array::from_fn(|r| soundcraft_mix::NoteMutes::muted(on, map.note(r)))
    }

    /// Drum track `t`'s row mutes as they are heard now: as the matrix has them at the playhead,
    /// else their own.
    pub(super) fn row_mutes_heard(&self, t: TrackId) -> RowMutes {
        let (own, driven) = (self.studio.row_mutes_of(t), self.row_mutes_driven(t));
        std::array::from_fn(|r| {
            let now = driven[r].then(|| self.moved_target(&Self::row_mute_target(t, r))).flatten();
            now.map_or(own[r], |v| v >= 0.5)
        })
    }

    /// Drum track `t`'s rows muted throughout: by their own mute, with nothing driving it.
    pub(super) fn row_mutes_fixed(&self, t: TrackId) -> RowMutes {
        let (own, driven) = (self.studio.row_mutes_of(t), self.row_mutes_driven(t));
        std::array::from_fn(|r| own[r] && !driven[r])
    }
}

#[cfg(test)]
mod tests;
