//! The chord sheet's "structures", under its progression rows: parts put one after the other,
//! each played as often as it says (see `model::structures`). The parts are the sheet's
//! progression rows and, on a project, its song parts; in the piano room the rows alone.
//!
//! A structure is a line of chips. The plus after the last adds a part from a list; a chip is
//! dragged to another place (or into another structure), and has, while the pointer is on it,
//! plus and minus for how often it plays and a button to take it out (a right click does too). In a line
//! too narrow for its chips the widest give way first, their names cut.
//!
//! It plays as a row does (see `super_matrix`): its parts' chord changes laid out as one long
//! part's ([`Tangents::line_section`]). A part deleted takes its items with it, in the same undo
//! step.

use super::chord_panel::{PAD_SLOT, drop_line};
use super::super_matrix::{From, NAME_ID, Over, SuperMsg};
use super::super_view::{ROW_H, RowRoom, msg, play_button, small_button, tip, tray_style};
use super::{Message, Tangents, keys};
use crate::model::sections::Step;
use crate::model::structures::{self, Item, Line, MOST_ITEMS, MOST_TIMES, PartRef, Structure, Turn};
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::tooltip::Position;
use iced::widget::{Row, button, column, container, mouse_area, pin, row, space, stack, text};
use iced::{Alignment, Element, Length, Point, Task};

/// A chip's height, its sides, its buttons' room, and about what a letter takes in it.
const CHIP_H: f32 = ROW_H - 4.0;
const CHIP_PAD: f32 = 8.0;
const CHIP_TOOLS: f32 = 28.0;
const LETTER_W: f32 = 6.6;
/// The most of a name's letters a chip has room for.
const MOST_LETTERS: usize = 16;
/// The plus's room at the line's end.
const PLUS_W: f32 = 30.0;

#[derive(Clone, Debug)]
pub enum StructureMsg {
    Add,
    Delete(u64),
    Rename(u64),
    Play(u64),
    /// The list of parts to add opened (closed if it is) for this one; closed.
    Menu(u64),
    MenuClose,
    /// A part put at its end.
    Put(u64, PartRef),
    /// Its item in this place played so many times more.
    Times(u64, usize, i32),
}

fn on(m: StructureMsg) -> Message {
    msg(SuperMsg::Structure(m))
}

/// Where an item dropped at `x` lands among chips `widths` wide: before the one whose first half
/// it is over.
pub fn landing(widths: &[f32], x: f32) -> usize {
    let mut left = 0.0;
    widths
        .iter()
        .position(|w| {
            let before = x < left + PAD_SLOT + w / 2.0;
            left += PAD_SLOT + w;
            before
        })
        .unwrap_or(widths.len())
}

/// A length in bars: "12 bars", "6.5 bars".
pub fn bars(beats: f64, bar: f64) -> String {
    let n = (beats / bar.max(1e-9) * 10.0).round() / 10.0;
    format!("{n} {}", if (n - 1.0).abs() < 1e-9 { "bar" } else { "bars" })
}

/// How often, as the chip says it: nothing for once; while it sounds, which time it is.
pub fn times_words(times: u32, turn: Option<u32>) -> String {
    match turn {
        _ if times <= 1 => String::new(),
        Some(t) => format!("{}/{times}", t + 1),
        None => format!("×{times}"),
    }
}

impl Tangents {
    // ---- its parts -------------------------------------------------------------------------

    pub(super) fn super_structure(&self, id: u64) -> Option<&Structure> {
        self.super_meta().structures.iter().find(|s| s.id == id)
    }

    /// A part's length (nothing: gone, or empty).
    pub(super) fn part_beats(&self, p: PartRef) -> f64 {
        match p {
            PartRef::Row(id) => self.super_row(id).map_or(0.0, |r| r.beats()),
            PartRef::Part(id) => self.super_meta().sections.iter().find(|s| s.id == id).map_or(0.0, |s| s.beats),
        }
    }

    /// A part's length and chord changes: a row's in the key as it is, a song part's in its own.
    pub(super) fn part_steps(&self, p: PartRef) -> Option<(f64, Vec<Step>)> {
        match p {
            PartRef::Row(id) => {
                let r = self.super_row(id).filter(|r| !r.blocks.is_empty())?;
                let (root, mode) = self.super_key();
                Some((r.beats(), r.steps(root, &mode)))
            }
            PartRef::Part(id) => self.super_meta().sections.iter().find(|s| s.id == id).map(|s| (s.beats, s.steps.clone())),
        }
    }

    fn part_name(&self, p: PartRef) -> Option<String> {
        match p {
            PartRef::Row(id) => self.super_row(id).map(|r| r.name.clone()),
            PartRef::Part(id) => self.super_meta().sections.iter().find(|s| s.id == id).map(|s| format!("part {}", s.name)),
        }
    }

    /// A part's first chord's root colour.
    pub(super) fn part_tint(&self, p: PartRef) -> Option<iced::Color> {
        match p {
            PartRef::Row(id) => self.chord_tint(self.super_row(id)?.blocks.first()?.chord.root),
            PartRef::Part(id) => self.super_meta().sections.iter().find(|s| s.id == id).and_then(|s| {
                let keyed = self.part_keyed(s);
                s.steps.iter().find_map(|s| self.stretch_ink(&s.sound, keyed))
            }),
        }
    }

    // ---- messages --------------------------------------------------------------------------

    pub(super) fn structure_msg(&mut self, m: StructureMsg) -> Task<Message> {
        match m {
            StructureMsg::Add => self.super_change("structure", |s| s.structures.push(structures::new_structure(&s.structures))),
            StructureMsg::Delete(id) => self.super_change("delete structure", |s| s.structures.retain(|s| s.id != id)),
            StructureMsg::Rename(id) => {
                if let Some(name) = self.super_structure(id).map(|s| s.name.clone()) {
                    self.super_ui.renaming = Some((Line::Structure(id), name));
                    return keys::select_all_in(keys::SUPER_ROOT, NAME_ID);
                }
            }
            StructureMsg::Play(id) => self.super_play(Line::Structure(id)),
            StructureMsg::Menu(id) => self.super_ui.adding = (self.super_ui.adding != Some(id)).then_some(id),
            StructureMsg::MenuClose => self.super_ui.adding = None,
            StructureMsg::Put(id, part) => {
                self.super_ui.adding = None;
                self.structure_edit("structure part", id, |s| {
                    if s.items.len() < MOST_ITEMS {
                        s.items.push(Item { part, times: 1 });
                    }
                });
            }
            StructureMsg::Times(id, i, by) => self.structure_edit("structure repeats", id, |s| {
                if let Some(it) = s.items.get_mut(i) {
                    it.times = it.times().saturating_add_signed(by).clamp(1, MOST_TIMES);
                }
            }),
        }
        Task::none()
    }

    /// Structure `id` changed by `f`, one undo step.
    pub(super) fn structure_edit(&mut self, label: &str, id: u64, f: impl FnOnce(&mut Structure)) {
        self.super_change(label, |s| {
            if let Some(s) = s.structures.iter_mut().find(|s| s.id == id) {
                f(s);
            }
        });
    }

    pub(super) fn item_remove(&mut self, id: u64, i: usize) {
        self.structure_edit("structure remove", id, |s| {
            if i < s.items.len() {
                s.items.remove(i);
            }
        });
    }

    /// Item `i` of structure `id` before place `to` of `to_id`.
    pub(super) fn item_move(&mut self, (id, i): (u64, usize), (to_id, to): (u64, usize)) {
        if id == to_id {
            self.structure_edit("structure order", id, |s| s.shift(i, to));
            return;
        }
        self.super_change("structure order", |s| {
            // (A full one takes no more.)
            if s.structures.iter().find(|s| s.id == to_id).is_none_or(|s| s.items.len() >= MOST_ITEMS) {
                return;
            }
            let Some(it) = s.structures.iter_mut().find(|s| s.id == id).filter(|s| i < s.items.len()).map(|s| s.items.remove(i)) else { return };
            if let Some(s) = s.structures.iter_mut().find(|s| s.id == to_id) {
                s.items.insert(to.min(s.items.len()), it);
            }
        });
    }

    // ---- the view --------------------------------------------------------------------------

    pub(super) fn super_structures(&self, w: f32) -> Element<'_, Message> {
        self.structures_in(RowRoom::sheet(w))
    }

    /// The structures, here and in the chord panel.
    pub(super) fn structures_in(&self, room: RowRoom) -> Element<'_, Message> {
        let add = tip(
            controls::action("+ structure", Some(on(StructureMsg::Add))),
            "parts one after the other: progression rows and song parts",
            Position::Top,
        );
        let head = row![caption("structures"), space().width(Length::Fill), add].align_y(Alignment::Center);
        let mut col = column![head].spacing(4);
        let playing = self.super_playing();
        for s in &self.super_meta().structures {
            let turn = playing.filter(|p| p.0 == Line::Structure(s.id)).and_then(|p| s.at(p.1, |p| self.part_beats(p)));
            col = col.push(self.structure_row(s, room, turn));
        }
        col.into()
    }

    fn structure_row<'a>(&'a self, s: &'a Structure, room: RowRoom, turn: Option<Turn>) -> Element<'a, Message> {
        let id = s.id;
        let line = Line::Structure(id);
        let lit = self.super_line_on(line);
        let beats = s.beats(|p| self.part_beats(p));
        let (_, _, bar) = self.super_time();
        let play = play_button(lit, (beats > 0.0).then_some(SuperMsg::Structure(StructureMsg::Play(id))));
        let name = self.super_name(line, &s.name, lit, SuperMsg::Structure(StructureMsg::Rename(id)), room.name);
        let long = if beats > 0.0 && !room.panel { bars(beats, bar) } else { String::new() };
        let long = text(long).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let trash = tip(menu::icon_button(Icon::Trash, 12.0, Some(on(StructureMsg::Delete(id))), false), "delete the structure", Position::Top);
        let tools = row![space().width(Length::Fill), long, trash].spacing(4).align_y(Alignment::Center).width(room.tools);
        room.line(play, name, self.structure_lane(s, room.lane, turn), tools.into())
    }

    /// The width chip `it` would take.
    fn item_want(&self, it: &Item) -> f32 {
        let letters = self.part_name(it.part).map_or(4, |n| n.chars().count().min(MOST_LETTERS));
        // (Room for "2/4", so it keeps its width as it plays.)
        let times = times_words(it.times(), Some(it.times() - 1)).chars().count();
        2.0 * CHIP_PAD + (letters + times + usize::from(times > 0)) as f32 * LETTER_W + CHIP_TOOLS
    }

    fn structure_lane<'a>(&'a self, s: &'a Structure, w: f32, turn: Option<Turn>) -> Element<'a, Message> {
        let id = s.id;
        let want: Vec<f32> = s.items.iter().map(|it| self.item_want(it)).collect();
        let widths = structures::fit(&want, w - PLUS_W - PAD_SLOT * (want.len() + 1) as f32);
        let drop_at = match self.super_landing() {
            Some(Over::Item(to, i)) if to == id => Some(i),
            _ => None,
        };
        let mut chips = Row::new().height(CHIP_H).align_y(Alignment::Center);
        for (i, it) in s.items.iter().enumerate() {
            let time = turn.filter(|t| t.item == i).map(|t| t.time);
            chips = chips.push(drop_line(drop_at == Some(i), PAD_SLOT)).push(self.item_chip((id, i), it, (widths[i], want[i]), time));
        }
        chips = chips.push(drop_line(drop_at == Some(s.items.len()), PAD_SLOT)).push(self.structure_plus(s));
        if s.items.is_empty() {
            chips = chips.push(text("add parts with +").type_size(theme::CAPTION).color(theme::text_faint()));
        }
        let lane = container(chips).width(w).height(CHIP_H).clip(true).style(tray_style(drop_at.is_some()));
        mouse_area(lane).on_move(move |p| msg(SuperMsg::Over(Some(Over::Item(id, landing(&widths, p.x)))))).on_exit(msg(SuperMsg::Over(None))).into()
    }

    /// The plus and its list: the rows, then the song parts.
    fn structure_plus(&self, s: &Structure) -> Element<'_, Message> {
        let id = s.id;
        let open = self.super_ui.adding == Some(id);
        let list = open.then(|| {
            let meta = self.super_meta();
            let item = |p: PartRef| menu::item(self.part_name(p).unwrap_or_default(), on(StructureMsg::Put(id, p)), false);
            let mut all: Vec<_> = meta.progressions.iter().map(|r| item(PartRef::Row(r.id))).collect();
            let rows = all.len();
            all.extend(meta.sections.iter().map(|s| item(PartRef::Part(s.id))));
            menu::panel(menu::list(all, Some(rows), 150.0, 260.0))
        });
        let plus = menu::icon_button(Icon::Plus, 12.0, (s.items.len() < MOST_ITEMS).then(|| on(StructureMsg::Menu(id))), open);
        anchored(tip(plus, "add a part", Position::Top), list, Align::Start, on(StructureMsg::MenuClose)).into()
    }

    /// An item's chip, `w` wide of the `want` it would take; `time`: the time it sounds now.
    fn item_chip(&self, (id, i): (u64, usize), it: &Item, (w, want): (f32, f32), time: Option<u32>) -> Element<'_, Message> {
        let src = From::Item(id, i);
        let hot = self.super_ui.hover.as_ref() == Some(&src) && !self.super_ui.dragging;
        let body = self.item_body(it, w, time, hot);
        let tools: Element<'_, Message> = if hot {
            let times = |by: i32, can: bool| {
                let ink = if can { theme::text() } else { theme::fade(theme::text(), controls::DISABLED) };
                let sign = text(if by > 0 { "+" } else { "−" }).type_size(theme::CAPTION).line_height(1.0).color(ink);
                small_button(sign, can.then_some(SuperMsg::Structure(StructureMsg::Times(id, i, by))))
            };
            let steps = column![times(1, it.times() < MOST_TIMES), times(-1, it.times() > 1)].spacing(1);
            let off = small_button(icon(Icon::Reset, 8.0, theme::text()), Some(SuperMsg::Remove(src.clone())));
            let tools = row![steps, off].spacing(1);
            // (Over the words, where the chip is cut.)
            let cut = w < want;
            let tools = container(tools).padding(1).style(move |_| container::Style {
                background: cut.then(|| theme::secondary_bg().into()),
                border: iced::Border { radius: theme::RADIUS_SM.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            container(tools).width(w).height(CHIP_H).align_right(w).center_y(CHIP_H).into()
        } else {
            space().into()
        };
        mouse_area(stack![body, tools].width(w).height(CHIP_H))
            .on_press(msg(SuperMsg::Press(src.clone())))
            .on_right_press(msg(SuperMsg::Remove(src.clone())))
            .on_enter(msg(SuperMsg::Hover(src.clone())))
            .on_exit(msg(SuperMsg::HoverOut(src)))
            .into()
    }

    /// The chip's block and words; one with nothing to play is faint.
    fn item_body(&self, it: &Item, w: f32, time: Option<u32>, hot: bool) -> Element<'_, Message> {
        let lit = time.is_some();
        let some = self.part_beats(it.part) > 0.0;
        let ink = if !some {
            theme::text_faint()
        } else if lit || hot {
            theme::text()
        } else {
            theme::text_dim()
        };
        let word = |s: String, c| text(s).type_size(theme::TEXT_SM).color(c).wrapping(text::Wrapping::None);
        let mut name = self.part_name(it.part).unwrap_or_else(|| "gone".into());
        // Where it does not fit, what tells it apart: "A" of "part A", "r1" of "row 1".
        if theme::text_w(&name, theme::TEXT_SM) > w - 2.0 * CHIP_PAD {
            name = match it.part {
                PartRef::Part(_) => name.trim_start_matches("part ").into(),
                PartRef::Row(_) => name.strip_prefix("row ").map_or(name.clone(), |n| format!("r{n}")),
            };
        }
        let times = word(times_words(it.times(), time), if lit { theme::text() } else { theme::text_faint() });
        // (The name gives way before the times do.)
        let words =
            row![container(word(name, ink)).clip(true).max_width((w - 2.0 * CHIP_PAD).max(0.0)), times].spacing(LETTER_W).align_y(Alignment::Center);
        let tint = self.part_tint(it.part);
        let status = if hot { button::Status::Hovered } else { button::Status::Active };
        button(container(words).height(Length::Fill).center_y(Length::Fill))
            .width(w)
            .height(CHIP_H)
            .padding([0.0, CHIP_PAD])
            .clip(true)
            .style(move |t, _| theme::chord_block(lit, 1.0, tint)(t, status))
            .into()
    }

    /// The item dragged, under the pointer at `at`.
    pub(super) fn item_ghost(&self, at: Point) -> Element<'_, Message> {
        let Some(From::Item(id, i)) = self.super_ui.press else { return pin(space()).into() };
        let Some(it) = self.super_structure(id).and_then(|s| s.items.get(i)) else { return pin(space()).into() };
        let w = self.item_want(it) - CHIP_TOOLS;
        pin(self.item_body(it, w, Some(0), true)).x(at.x - w / 2.0).y(at.y - CHIP_H / 2.0).into()
    }

    /// `super:structures[=…]` (see [`Tangents::look_super`]).
    pub(super) fn look_structures(&mut self, what: &str) {
        if self.super_meta().structures.is_empty() {
            let _ = self.super_msg(SuperMsg::ToPart(2));
            self.status = None;
            let last = if self.super_meta().sections.is_empty() { PartRef::Row(2) } else { PartRef::Part(1) };
            let items = [(PartRef::Row(1), 2), (PartRef::Row(2), 1), (PartRef::Row(1), 1), (last, 4)];
            self.super_change("look", |s| {
                let mut new = structures::new_structure(&s.structures);
                new.items = items.into_iter().map(|(part, times)| Item { part, times }).collect();
                s.structures.push(new);
            });
        }
        match what {
            "menu" => self.super_ui.adding = Some(1),
            "hover" => self.super_ui.hover = Some(From::Item(1, 0)),
            _ => {
                if let Ok(beat) = what.parse() {
                    let line = Line::Structure(1);
                    let chords = self.line_chords(line);
                    self.super_solo(Some(line), chords, beat);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
