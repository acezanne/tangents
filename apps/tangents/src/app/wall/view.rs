//! The plugin wall as the main window shows it (see `wall`): a line with the switch, the tiles'
//! heads and the ground each editor sits on, and the small tiles at the foot. The editors
//! themselves are not drawn here: they are native views the hosts put over each tile's ground.

use super::{BAR_H, HEAD_H, Key, Laid, PAD, SMALL, Show, Tile, WallMsg};
use crate::app::{Message, Tangents};
use crate::ui::controls;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Stack, button, container, mouse_area, pin, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding, Rectangle, Size};

fn msg(m: WallMsg) -> Message {
    Message::Wall(m)
}

fn tipped<'a>(e: impl Into<Element<'a, Message>>, tip: &'a str) -> Element<'a, Message> {
    tooltip(e, container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Top).gap(4).into()
}

/// A head's small button.
fn head_button<'a>(label: &'a str, tip: &'a str, press: WallMsg) -> Element<'a, Message> {
    let b = button(container(text(label).type_size(theme::CAPTION).wrapping(text::Wrapping::None)).center_y(Length::Fill))
        .height(HEAD_H - 6.0)
        .padding([0, 6])
        .style(theme::icon_button(false))
        .on_press(msg(press));
    tipped(b, tip)
}

/// What a tile's head says of its editor's fit: its scale when it is not its own size, and
/// whether its edges are cut.
fn fit_words(t: &Tile, scale: f32) -> String {
    match t.fit {
        Some(f) if f.cut => "cut".into(),
        Some(f) if (f.scale - 1.0).abs() > 0.005 => format!("{:.0}%", f.scale * 100.0),
        _ if (scale * t.factor - 1.0).abs() > 0.005 => format!("{:.0}%", scale * t.factor * 100.0),
        _ => String::new(),
    }
}

impl Tangents {
    /// The wall, where the page under the toolbar is.
    pub(in crate::app) fn wall_view(&self) -> Element<'_, Message> {
        iced::widget::responsive(move |size| {
            self.wall.area.set(size);
            self.wall_page(size, self.wall.laid(size))
        })
        .into()
    }

    fn wall_page(&self, size: Size, laid: Laid) -> Element<'_, Message> {
        let mut layers = Stack::new().width(Length::Fill).height(Length::Fill);
        layers = layers.push(self.wall_bar(&laid));
        if laid.tiles.is_empty() && laid.small.is_empty() {
            let words = if self.wall.tiles.is_empty() { "no third-party plugins in this project" } else { "none of that kind in this project" };
            layers = layers.push(container(text(words).type_size(theme::TEXT_SM).color(theme::text_faint())).center(Length::Fill));
        }
        for (i, tile, content) in &laid.tiles {
            let t = &self.wall.tiles[*i];
            layers = layers.push(pin(self.wall_tile(t, *tile, *content, laid.scale)).x(tile.x).y(tile.y));
        }
        for (i, at) in &laid.small {
            layers = layers.push(pin(wall_small(&self.wall.tiles[*i])).x(at.x).y(at.y));
        }
        if self.wall_held() {
            let follow = mouse_area(space().width(Length::Fill).height(Length::Fill))
                .on_move(|p| msg(WallMsg::Drag(p)))
                .on_release(msg(WallMsg::Release))
                .interaction(iced::mouse::Interaction::ResizingHorizontally);
            layers = layers.push(follow);
        }
        container(layers).width(size.width).height(size.height).clip(true).into()
    }

    /// The line over the tiles: which plugins show, and what the wall holds.
    fn wall_bar(&self, laid: &Laid) -> Element<'_, Message> {
        let show = self.wall.show;
        let option = |label: &str, s: Show| (label.to_string(), show == s, Some(msg(WallMsg::Show(s))));
        let pick = controls::group(vec![option("instruments", Show::Instruments), option("fx", Show::Fx), option("both", Show::Both)]);
        let mut words = match laid.tiles.len() {
            1 => "1 plugin".to_string(),
            n => format!("{n} plugins"),
        };
        if laid.over {
            words.push_str(" · more than fit: minimize some");
        } else if laid.scale < 0.995 {
            words.push_str(&format!(" at {:.0}%", laid.scale * 100.0));
        }
        let r = row![
            text("plugins").type_size(theme::TEXT_SM).color(theme::text()),
            pick,
            text(words).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        container(r).height(BAR_H - 6.0).padding(Padding { left: PAD, right: PAD, ..Padding::ZERO }).into()
    }

    /// A tile: its head (the plugin's name, how it fits, its buttons) over the ground its editor
    /// sits on. A press on the head with a modifier is a shortcut (see `wall`).
    fn wall_tile<'a>(&'a self, t: &'a Tile, tile: Rectangle, content: Rectangle, scale: f32) -> Element<'a, Message> {
        let k: Key = t.key;
        let name =
            container(text(&t.name).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None)).width(Length::Fill).clip(true);
        let fit = text(fit_words(t, scale)).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let held = self.wall.grab.as_ref().is_some_and(|g| g.0 == k);
        let grip = mouse_area(
            container(text("<>").type_size(theme::CAPTION).color(if held { theme::text() } else { theme::text_dim() }))
                .padding([0, 6])
                .center_y(HEAD_H - 6.0),
        )
        .on_press(msg(WallMsg::Grip(k)))
        .interaction(iced::mouse::Interaction::ResizingHorizontally);
        let head = row![
            name,
            fit,
            head_button("-", "smaller", WallMsg::Step(k, false)),
            head_button("+", "larger (the others get smaller)", WallMsg::Step(k, true)),
            tipped(grip, "drag to resize"),
            head_button("1:1", "its own size", WallMsg::OwnSize(k)),
            head_button("_", "minimize", WallMsg::Minimize(k, true)),
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        let head = mouse_area(
            container(head)
                .width(tile.width)
                .height(HEAD_H - 2.0)
                .padding(Padding { left: 8.0, right: 3.0, ..Padding::ZERO })
                .center_y(HEAD_H - 2.0)
                .style(theme::card),
        )
        .on_press(msg(WallMsg::Head(k)))
        .on_double_click(msg(WallMsg::OwnSize(k)));
        // What is under the editor, seen until it is there (and while a menu hides it).
        let own = t.own.map_or_else(String::new, |s| format!("{:.0} × {:.0}", s.width, s.height));
        let ground = container(text(own).type_size(theme::CAPTION).color(theme::text_faint()))
            .center(Length::Fill)
            .width(content.width)
            .height(content.height)
            .style(theme::card);
        // (A column, not a stack: a stack of the tile's height would stretch the head to it.)
        let under = row![space().width((content.x - tile.x).max(0.0)), ground];
        iced::widget::column![head, space().height((content.y - tile.y - (HEAD_H - 2.0)).max(0.0)), under].width(tile.width).into()
    }
}

/// A small tile at the foot: a minimized plugin (a click brings it back), or one that cannot be
/// on the wall (its tip says why).
fn wall_small(t: &Tile) -> Element<'_, Message> {
    let out = t.out.as_deref();
    let ink = if out.is_some() { theme::text_faint() } else { theme::text_dim() };
    let name = container(text(&t.name).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None)).width(Length::Fill).clip(true);
    let b = button(container(name).center_y(Length::Fill))
        .width(SMALL.width)
        .height(SMALL.height)
        .padding([0, 10])
        .style(controls::action_style(false))
        .on_press_maybe(out.is_none().then(|| msg(WallMsg::Minimize(t.key, false))));
    tipped(b, out.unwrap_or("bring back"))
}
