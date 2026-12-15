//! The kit editor's panel (see `kits`): over the whole window, a dimmed backdrop around it.

use crate::ui::theme::Typeset as _;
use super::kits::{EdPopup, KitEditor, KitMsg};
use super::{Message, Tangents};
use crate::kits::{MAX_INSTRUMENTS, MAX_VARIATIONS, ROLES};
use crate::model::drums::ROWS;
use crate::ui::menu::{self, caption, item};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, Row, button, column, container, mouse_area, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding};

const W: f32 = 900.0;
const NAME_W: f32 = 150.0;
const ALIAS_W: f32 = 76.0;
const ROLE_W: f32 = 112.0;

fn k(m: KitMsg) -> Message {
    Message::Kits(m)
}

fn small<'a>(s: impl Into<String>, on: Message) -> Element<'a, Message> {
    button(text(s.into()).type_size(theme::CAPTION)).padding([3, 8]).style(theme::pill).on_press(on).into()
}

fn field<'a>(placeholder: &'a str, value: &str, w: f32, on: impl Fn(String) -> Message + 'a) -> Element<'a, Message> {
    text_input(placeholder, value).on_input(on).type_size(TEXT_SM).padding([4, 8]).width(w).style(theme::field).into()
}

/// A variation's chip: a click plays it; ‹ moves it earlier; × takes it away.
fn chip<'a>(i: usize, j: usize, label: &str) -> Element<'a, Message> {
    let name: String = label.chars().take(22).collect();
    let play = button(row![text(j.to_string()).type_size(theme::CAPTION).color(theme::text_faint()), text(name).type_size(theme::CAPTION)].spacing(5))
        .padding([3, 6])
        .style(theme::trigger(false))
        .on_press(k(KitMsg::Audition(i, j)));
    let mut r = row![play].spacing(0).align_y(Alignment::Center);
    if j > 0 {
        r = r.push(button(text("‹").type_size(theme::CAPTION).color(theme::text_dim())).padding([3, 4]).style(theme::trigger(false)).on_press(k(KitMsg::Earlier(i, j))));
    }
    r = r.push(button(text("×").type_size(theme::CAPTION).color(theme::text_dim())).padding([3, 6]).style(theme::trigger(false)).on_press(k(KitMsg::RemoveVar(i, j))));
    container(r).style(theme::card).into()
}

impl Tangents {
    pub(super) fn kit_editor<'a>(&'a self, ed: &'a KitEditor) -> Element<'a, Message> {
        let mut top = row![field("kit name", &ed.name, 260.0, |s| k(KitMsg::Name(s)))].spacing(10).align_y(Alignment::Center);
        if ed.existing {
            top = top.push(caption("changes apply to every project using this kit"));
        }
        top = top.push(space().width(Length::Fill));
        top = top.push(small("choose folder…", k(KitMsg::ChooseFolder)));
        top = top.push(small("zip…", k(KitMsg::ChooseZip)));

        let mut body = Column::new().spacing(10);
        if let Some(r) = &ed.review {
            let mut bar = row![caption(format!("sorted from \"{}\": check it, then save", r.from))].spacing(8).align_y(Alignment::Center);
            if r.sets.len() > 1 {
                let mut opts: Vec<_> = r.sets.iter().enumerate().map(|(i, s)| (s.clone(), r.set == Some(i), Some(k(KitMsg::Set(Some(i)))))).collect();
                opts.push(("all, merged".into(), r.set.is_none(), Some(k(KitMsg::Set(None)))));
                bar = bar.push(crate::ui::controls::group(opts));
            }
            bar = bar.push(space().width(Length::Fill));
            bar = bar.push(small("looks right", k(KitMsg::ReviewDone)));
            body = body.push(bar);
        }
        for n in &ed.notes {
            body = body.push(caption(n.clone()));
        }

        let mut list = Column::new().spacing(8);
        for (i, inst) in ed.instruments.iter().enumerate() {
            list = list.push(self.instrument_row(ed, i, inst));
        }
        if ed.instruments.len() < MAX_INSTRUMENTS {
            list = list.push(small("+ instrument", k(KitMsg::AddInstrument)));
        }
        if !ed.tray.is_empty() {
            list = list.push(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())));
            list = list.push(caption(format!("not placed yet ({}): assign each to an instrument, or leave it out", ed.tray.len())));
            for (n, s) in ed.tray.iter().enumerate() {
                let open = ed.popup == Some(EdPopup::Assign(n));
                let assign = button(crate::ui::controls::with_caret(text("assign to…").type_size(theme::CAPTION), open))
                    .padding([3, 8])
                    .style(theme::trigger(open))
                    .on_press(k(KitMsg::Popup(Some(EdPopup::Assign(n)))));
                let panel = open.then(|| {
                    let items = ed.instruments.iter().enumerate().map(|(i, x)| item(format!("{}  ({})", x.name, ROLES[x.row]), k(KitMsg::Assign(n, i)), false)).collect();
                    menu::panel(menu::list(items, None, 240.0, 300.0))
                });
                let line = row![
                    button(text(s.label.chars().take(40).collect::<String>()).type_size(TEXT_SM)).padding([3, 6]).style(theme::trigger(false)).on_press(k(KitMsg::TrayAudition(n))),
                    caption(s.why.clone().unwrap_or_default()),
                    space().width(Length::Fill),
                    anchored(assign, panel, Align::End, k(KitMsg::ClosePopup)),
                    small("×", k(KitMsg::TrayRemove(n))),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                list = list.push(line);
            }
        }
        body = body.push(theme::scroll(container(list).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(Length::Fill));

        let mut foot = row![].spacing(10).align_y(Alignment::Center);
        if ed.existing {
            foot = foot.push(small(if ed.delete_armed { "delete: sure?" } else { "delete kit" }, k(KitMsg::Delete)));
        }
        foot = foot.push(caption(format!(
            "drop sounds, folders or zips on the window: to the instrument marked \"drop here\", else sorted for you. {MAX_VARIATIONS} sounds per instrument at most"
        )));
        foot = foot.push(space().width(Length::Fill));
        foot = foot.push(button(text("cancel").type_size(TEXT_SM)).padding([5, 14]).style(theme::pill).on_press(k(KitMsg::Cancel)));
        foot = foot.push(button(text("save").type_size(TEXT_SM)).padding([5, 18]).style(theme::pill_primary).on_press(k(KitMsg::Save)));

        let panel = container(column![top, body, foot].spacing(14))
            .padding(theme::PANEL_PAD)
            .width(Length::Fill)
            .max_width(W)
            .height(Length::Fill)
            .max_height(720)
            .style(theme::popover);
        // Presses around the panel stop there (and close its choosers).
        let scrim = mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(crate::ui::theme::scrim())),
            ..container::Style::default()
        }))
        .on_press(k(KitMsg::ClosePopup));
        iced::widget::stack![scrim, container(panel).center(Length::Fill).padding(48)].into()
    }

    fn instrument_row<'a>(&'a self, ed: &'a KitEditor, i: usize, inst: &'a super::kits::EdInst) -> Element<'a, Message> {
        let open = ed.popup == Some(EdPopup::Role(i));
        let role = button(crate::ui::controls::with_caret(text(ROLES[inst.row]).type_size(theme::CAPTION).color(theme::text_dim()), open))
            .padding([3, 8])
            .width(ROLE_W)
            .style(theme::trigger(open))
            .on_press(k(KitMsg::Popup(Some(EdPopup::Role(i)))));
        let panel = open.then(|| {
            let items = (0..ROWS.len())
                .map(|r| {
                    let taken = ed.instruments.iter().find(|x| x.row == r && !std::ptr::eq(*x, inst)).map(|x| format!("  (swap with {})", x.name)).unwrap_or_default();
                    item(format!("{}{taken}", ROLES[r]), k(KitMsg::Role(i, r)), r == inst.row)
                })
                .collect();
            menu::panel(menu::list(items, None, 240.0, 340.0))
        });
        let armed = ed.armed == Some(i);
        let target = button(text(if armed { "drop here ●" } else { "drop here" }).type_size(theme::CAPTION).color(if armed { theme::text() } else { theme::text_dim() }))
            .padding([3, 8])
            .style(theme::trigger(armed))
            .on_press(k(KitMsg::Arm(i)));
        let head = row![
            anchored(role, panel, Align::Start, k(KitMsg::ClosePopup)),
            field("name", &inst.name, NAME_W, move |s| k(KitMsg::InstName(i, s))),
            field("in code", &inst.alias, ALIAS_W, move |s| k(KitMsg::InstAlias(i, s))),
            target,
            small("…", k(KitMsg::PickFiles(i))),
            space().width(Length::Fill),
            caption(match inst.samples.len() {
                0 => "silent".to_string(),
                1 => "1 sound".to_string(),
                n => format!("{n} sounds"),
            }),
            small("×", k(KitMsg::RemoveInstrument(i))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let chips = Row::with_children(inst.samples.iter().enumerate().map(|(j, s)| chip(i, j, &s.label))).spacing(6).wrap().vertical_spacing(6);
        column![head, container(chips).padding(Padding { left: ROLE_W + 8.0, ..Padding::ZERO })].spacing(6).into()
    }
}
