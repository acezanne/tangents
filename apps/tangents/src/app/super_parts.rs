//! The chord sheet's "parts" in the piano room, over its progression rows: the song parts its
//! project will have, there to play over the loop (see `piano_room::moves`), to edit as in the
//! chord panel (see `panel_parts`) and to put in a structure. One is made from a row ("→ part") or
//! from what is chosen over the loop ("+ part"). A project's are in its chord panel.

use super::super_matrix::SuperMsg;
use super::super_view::{RowRoom, msg, per_beat, play_button, tip};
use super::{Message, Tangents};
use crate::model::sections::Section;
use crate::model::structures::{self, Line, PartRef};
use crate::ui::controls;
use crate::ui::icons::Icon;
use crate::ui::menu::{self, caption};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::tooltip::Position;
use iced::widget::{column, row, space, text};
use iced::{Alignment, Element, Length};

impl Tangents {
    /// None on a project.
    pub(super) fn super_parts(&self, w: f32) -> Option<Element<'_, Message>> {
        if !self.super_in_room() {
            return None;
        }
        let parts = &self.super_meta().sections;
        let can = self.room_as_part(parts).is_some();
        let add = tip(
            controls::action("+ part", can.then_some(msg(SuperMsg::LoopPart))),
            "a new part from the chords and keys over the loop",
            Position::Top,
        );
        let head = row![caption("parts"), space().width(Length::Fill), add].align_y(Alignment::Center);
        let mut col = column![head].spacing(4);
        let (_, _, bar) = self.super_time();
        let room = RowRoom::sheet(w);
        let rows: Vec<_> = parts.iter().filter_map(|s| self.part_as_row(s.id)).collect();
        let scale = self.super_edge_scale().unwrap_or_else(|| per_beat(&rows, room.lane, bar));
        for r in rows {
            let line = Line::Part(r.id);
            let id = r.id;
            let on = self.super_line_on(line);
            let at = self.super_playing().filter(|p| p.0 == line).map(|p| p.1);
            let name = self.super_name(line, &r.name, on, SuperMsg::RenamePart(id), room.name);
            let trash = tip(menu::icon_button(Icon::Trash, 12.0, Some(msg(SuperMsg::DeletePart(id))), false), "delete the part", Position::Top);
            let tools = row![space().width(Length::Fill), trash].align_y(Alignment::Center).width(room.tools);
            let lane = self.super_lane(PartRef::Part(id), r, room.lane, scale, at);
            col = col.push(room.line(play_button(on, Some(SuperMsg::PlayPart(id))), name, lane, tools.into()));
        }
        if parts.is_empty() {
            col = col.push(
                text("choose chords or keys over the loop, then press + part; or make one of a row")
                    .type_size(theme::CAPTION)
                    .color(theme::text_faint()),
            );
        }
        Some(col.into())
    }

    /// `s` among the parts of what the sheet is attached to, named next.
    pub(super) fn super_new_part(&mut self, s: &Section) -> String {
        if !self.super_in_room() {
            return self.new_part(s.beats, s.steps.clone()).1;
        }
        let new = crate::model::sections::named_next(&self.super_meta().sections, s.beats, s.steps.clone());
        let name = new.name.clone();
        self.super_change(&format!("part {name}"), |a| a.parts.push(new));
        name
    }

    pub(super) fn super_delete_part(&mut self, id: u64) {
        self.super_change("delete part", |s| {
            s.parts.retain(|p| p.id != id);
            structures::forget(&mut s.structures, PartRef::Part(id));
        });
    }
}
