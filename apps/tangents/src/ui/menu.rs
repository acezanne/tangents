//! Popover contents: the frosted panel, lists of choices (with an optional filter field), and
//! small shared bits (captions, triggers).

use crate::ui::theme::{Ruled as _, Typeset as _};
use crate::app::Message;
use crate::model::grid::{GRIDS, Grid};
use crate::model::scales::{COMMON_COUNT, NOTE_NAMES, mode_names};
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use iced::widget::{Column, button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding};

/// Id of the filter field of a filterable list (focused when it opens).
pub const FILTER_ID: &str = "tangents-filter";

/// One choice in a list.
pub struct Item {
    pub label: String,
    pub on: Message,
    pub selected: bool,
}

pub fn item(label: impl Into<String>, on: Message, selected: bool) -> Item {
    Item { label: label.into(), on, selected }
}

/// A frosted popover panel around `content`.
pub fn panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).padding(theme::POPOVER_PAD).style(theme::popover).into()
}

/// A small dim caption.
pub fn caption<'a>(s: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(s).type_size(CAPTION).font(theme::heading()).color(theme::text_faint()).into()
}

/// A list of choices, `width` wide, scrolling past `max_h`; a divider after `divider` items.
pub fn list<'a>(items: Vec<Item>, divider: Option<usize>, width: f32, max_h: f32) -> Element<'a, Message> {
    grouped(items, divider.as_slice(), width, max_h)
}

/// [`list`] with a divider after each count of items in `dividers` (groups).
pub fn grouped<'a>(items: Vec<Item>, dividers: &[usize], width: f32, max_h: f32) -> Element<'a, Message> {
    let mut col = Column::new().spacing(1).width(Length::Fill);
    let n = items.len();
    for (i, it) in items.into_iter().enumerate() {
        col = col.push(
            button(text(it.label).type_size(TEXT_SM).wrapping(text::Wrapping::None))
                .padding([4, 10])
                .width(Length::Fill)
                .style(theme::menu_item(it.selected))
                .on_press(it.on),
        );
        if dividers.contains(&(i + 1)) && i + 1 < n {
            col = col.push(container(space().height(1)).padding([4, 8]).width(Length::Fill).style(theme::hairline(theme::line_strong())).height(1));
        }
    }
    if n == 0 {
        col = col.push(container(text("nothing here").type_size(TEXT_SM).color(theme::text_faint())).padding([8, 10]));
    }
    let lines = dividers.iter().filter(|d| **d > 0 && **d < n).count();
    let rows = n.max(1) as f32 * 24.6 + lines as f32 * 9.0 + 2.0;
    let body = theme::scroll(col).height(Length::Fixed(rows.min(max_h)));
    container(body).width(width).into()
}

/// A list with a filter field on top.
pub fn filtered<'a>(filter: &str, on_filter: fn(String) -> Message, list: Element<'a, Message>) -> Element<'a, Message> {
    let field = text_input("type to filter", filter).id(FILTER_ID).on_input(on_filter).ruled(TEXT_SM, [6.0, 10.0]);
    container(column![field, list].spacing(4)).width(Length::Shrink).max_width(260).into()
}

/// Items whose label contains every word of `query`; best matches first (exact, prefix, word
/// prefix, anywhere), otherwise in their order.
pub fn filter_labels<'s>(labels: &[&'s str], query: &str) -> Vec<&'s str> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return labels.to_vec();
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let first = words.first().copied().unwrap_or("");
    let mut ranked: Vec<(u8, usize, &'s str)> = labels
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let lower = l.to_lowercase();
            if !words.iter().all(|w| lower.contains(w)) {
                return None;
            }
            let rank = if lower == q {
                0
            } else if lower.starts_with(&q) {
                1
            } else if lower.split([' ', '-']).any(|w| w.starts_with(first)) {
                2
            } else {
                3
            };
            Some((rank, i, *l))
        })
        .collect();
    ranked.sort_by_key(|r| (r.0, r.1));
    ranked.into_iter().map(|r| r.2).collect()
}

/// The root menu: the twelve notes in rows of four; `pick` makes the message of a choice.
pub fn roots_menu<'a>(current: u8, pick: impl Fn(u8) -> Message) -> Element<'a, Message> {
    let mut rows = column![].spacing(4);
    for chunk in (0..12u8).collect::<Vec<_>>().chunks(4) {
        let mut r = iced::widget::Row::new().spacing(4);
        for &i in chunk {
            r = r.push(
                button(container(text(NOTE_NAMES[usize::from(i)].to_lowercase()).type_size(TEXT_SM)).center_x(Length::Fill))
                    .width(44)
                    .padding([6, 0])
                    .style(crate::ui::controls::option_style(i == current % 12))
                    .on_press(pick(i)),
            );
        }
        rows = rows.push(r);
    }
    panel(column![caption("root"), rows].spacing(8).padding(6))
}

/// The scale menu: the common modes, then the rest, with a filter field.
pub fn modes_menu<'a>(current: &str, filter: &str, pick: impl Fn(String) -> Message) -> Element<'a, Message> {
    let names = mode_names();
    let shown = filter_labels(&names, filter);
    let filtering = !filter.trim().is_empty();
    let items = shown.iter().map(|m| item(*m, pick((*m).to_string()), *m == current)).collect();
    let l = list(items, (!filtering).then_some(COMMON_COUNT), 240.0, 360.0);
    panel(filtered(filter, Message::ModeFilter, l))
}

/// Id of the grid menu's number field.
pub const GRID_FIELD_ID: &str = "tangents-grid-steps";

/// The grid menu: the usual grids, then a field to type any number of steps a cycle (1 to 67),
/// which return applies (see `model::grid`). `pick` makes the message of a choice.
pub fn grid_menu<'a>(current: Grid, typed: &str, pick: impl Fn(Grid) -> Message) -> Element<'a, Message> {
    let mut items: Vec<Item> = GRIDS.iter().map(|g| item(g.label(), pick(*g), *g == current)).collect();
    let custom = !GRIDS.contains(&current);
    if custom {
        items.push(item(current.label(), pick(current), true));
    }
    let list = list(items, Some(6), 150.0, 420.0);
    let field = text_input("1 – 67", typed)
        .id(GRID_FIELD_ID)
        .on_input(Message::GridText)
        .on_submit(Message::GridTyped)
        .ruled(TEXT_SM, [5.0, 8.0])
        .width(64);
    let typed_row = row![field, text("steps a cycle").type_size(CAPTION).color(theme::text_faint())].spacing(8).align_y(Alignment::Center);
    let hint = text("for euclidean rhythms and other experiments").type_size(CAPTION).color(theme::text_faint()).width(150);
    let rule = container(space().height(1)).width(Length::Fill).style(theme::hairline(theme::line_strong())).height(1);
    panel(column![list, rule, column![typed_row, hint].spacing(4).padding([2, 4])].spacing(8).width(150))
}

/// A quiet trigger: optional caption, then the value; `open` while its popover is.
pub fn trigger<'a>(cap: Option<&'a str>, value: String, open: bool, on: Message) -> Element<'a, Message> {
    trigger_with(cap, value, open, on, true)
}

/// [`trigger`] with its caret or (where there is no room for it) without.
pub fn trigger_with<'a>(cap: Option<&'a str>, value: String, open: bool, on: Message, caret: bool) -> Element<'a, Message> {
    let mut r = row![].spacing(6).align_y(Alignment::Center);
    if let Some(c) = cap {
        r = r.push(caption(c));
    }
    r = r.push(text(value).type_size(theme::TEXT_MD).font(theme::light()).wrapping(text::Wrapping::None));
    if caret {
        r = r.push(crate::ui::controls::caret(open));
    }
    button(r).padding(Padding::from([6, 8])).height(30).style(theme::trigger(open)).on_press(on).into()
}

/// A round icon button.
pub fn icon_button<'a>(which: Icon, size: f32, on: Option<Message>, pressed: bool) -> Element<'a, Message> {
    let color = if on.is_some() { theme::text_dim() } else { theme::fade(theme::text_dim(), crate::ui::controls::DISABLED) };
    let color = if pressed { theme::text() } else { color };
    round_button(icon(which, size, color), size, on, pressed)
}

/// [`icon_button`] round a glyph `size` square of its own.
pub fn round_button<'a>(glyph: Element<'a, Message>, size: f32, on: Option<Message>, pressed: bool) -> Element<'a, Message> {
    let d = size + 14.0;
    button(container(glyph).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(theme::icon_button(pressed))
        .on_press_maybe(on)
        .into()
}

#[cfg(test)]
mod tests {
    use super::filter_labels;

    #[test]
    fn the_filter_matches_every_word_and_ranks_prefixes_first() {
        let labels = ["harmonic minor", "minor", "melodic minor", "dorian", "minor pentatonic"];
        assert_eq!(filter_labels(&labels, "minor")[0], "minor", "an exact match leads");
        assert_eq!(filter_labels(&labels, "minor")[1], "minor pentatonic", "then prefixes");
        assert_eq!(filter_labels(&labels, "mel min"), vec!["melodic minor"]);
        assert!(filter_labels(&labels, "xyz").is_empty());
        assert_eq!(filter_labels(&labels, "  ").len(), labels.len());
    }
}
