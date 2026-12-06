//! Popover contents: the frosted panel, lists of choices (with an optional filter field), and
//! small shared bits (captions, triggers).

use crate::app::Message;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use iced::widget::{Column, button, column, container, row, scrollable, space, text, text_input};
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
    text(s).size(CAPTION).color(theme::TEXT_FAINT).into()
}

/// A list of choices, `width` wide, scrolling past `max_h`; a divider after `divider` items.
pub fn list<'a>(items: Vec<Item>, divider: Option<usize>, width: f32, max_h: f32) -> Element<'a, Message> {
    let mut col = Column::new().spacing(1).width(Length::Fill);
    let n = items.len();
    for (i, it) in items.into_iter().enumerate() {
        col = col.push(
            button(text(it.label).size(TEXT_SM).wrapping(text::Wrapping::None))
                .padding([4, 10])
                .width(Length::Fill)
                .style(theme::menu_item(it.selected))
                .on_press(it.on),
        );
        if divider == Some(i + 1) && i + 1 < n {
            col = col.push(container(space().height(1)).padding([4, 8]).width(Length::Fill).style(theme::hairline(theme::LINE_STRONG)).height(1));
        }
    }
    if n == 0 {
        col = col.push(container(text("nothing here").size(TEXT_SM).color(theme::TEXT_FAINT)).padding([8, 10]));
    }
    let rows = n.max(1) as f32 * 24.6 + if divider.is_some_and(|d| d < n) { 9.0 } else { 0.0 } + 2.0;
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4).margin(2);
    let body = scrollable(col).direction(scrollable::Direction::Vertical(bar)).style(theme::scroller).height(Length::Fixed(rows.min(max_h)));
    container(body).width(width).into()
}

/// A list with a filter field on top.
pub fn filtered<'a>(filter: &str, on_filter: fn(String) -> Message, list: Element<'a, Message>) -> Element<'a, Message> {
    let field = text_input("type to filter", filter).id(FILTER_ID).on_input(on_filter).size(TEXT_SM).padding([6, 10]).style(theme::field);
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

/// A quiet trigger: optional caption, then the value; `open` while its popover is.
pub fn trigger<'a>(cap: Option<&'a str>, value: String, open: bool, on: Message) -> Element<'a, Message> {
    let mut r = row![].spacing(6).align_y(Alignment::Center);
    if let Some(c) = cap {
        r = r.push(caption(c));
    }
    r = r.push(text(value).size(theme::TEXT_MD).font(theme::LIGHT).wrapping(text::Wrapping::None));
    button(r).padding(Padding::from([6, 8])).height(30).style(theme::trigger(open)).on_press(on).into()
}

/// A round icon button.
pub fn icon_button<'a>(which: Icon, size: f32, on: Option<Message>, pressed: bool) -> Element<'a, Message> {
    let d = size + 14.0;
    let color = if on.is_some() { theme::TEXT_DIM } else { theme::TEXT_FAINT };
    let color = if pressed { theme::TEXT } else { color };
    button(container(icon(which, size, color)).center(Length::Fill))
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
