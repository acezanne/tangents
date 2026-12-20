//! The window's corner: at the top right of every screen (the editor's toolbar, the welcome
//! screen, the piano room) the same three buttons in the same place, left to right: light or
//! dark, full screen, settings (its panel hangs from it; while open it is lit and closes it).
//!
//! The light/dark button sends what the look & feel tab's mode switch sends, so the mode is
//! kept in the prefs the same way. It shows the mode it switches to: a sun while dark ("light
//! mode"), a moon while light ("dark mode").
//!
//! The full screen button gives way at the narrowest windows, as it always has, and at the
//! least width the light/dark one too where the scale's name would be cut short beside it (see
//! `ui::toolbar::fit`). While the screens slide the corner stays put: each screen's own is
//! drawn invisible and one over the slide stands in for them (see `slide`).

use super::Message;
use super::look_feel::LookMsg;
use crate::model::theme::Mode;
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::tooltip::Position;
use iced::widget::{button, container, text, tooltip};
use iced::{Color, Element, Length};

/// What the corner shows.
pub struct Corner<'a> {
    /// The mode shown now.
    pub mode: Mode,
    pub fullscreen: bool,
    /// Whether the window has room for the full screen button and the light/dark one (see
    /// `ui::toolbar::fit`).
    pub full_button: bool,
    pub light_button: bool,
    /// The settings panel hanging from the gear, while open there.
    pub settings: Option<Element<'a, Message>>,
    /// The settings are open (hanging here, or as the main screen's panel): the gear lit.
    pub settings_open: bool,
    /// Drawn invisible (during a slide, where the fixed corner stands in for it).
    pub hidden: bool,
}

/// The mode the light/dark button switches to, its icon and its tip.
pub fn mode_toggle(mode: Mode) -> (Mode, Icon, &'static str) {
    match mode {
        Mode::Dark => (Mode::Light, Icon::Sun, "light mode"),
        Mode::Light => (Mode::Dark, Icon::Moon, "dark mode"),
    }
}

/// One of the corner's icon buttons (as `menu::icon_button`), with its tip under it.
fn corner_button<'a>(which: Icon, size: f32, on: Message, lit: bool, tip: &'a str, hidden: bool) -> Element<'a, Message> {
    let d = size + 14.0;
    let ink = match (hidden, lit) {
        (true, _) => Color::TRANSPARENT,
        (false, true) => theme::text(),
        (false, false) => theme::text_dim(),
    };
    let style = theme::icon_button(lit);
    let b = button(container(icon(which, size, ink)).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(move |t, s| if hidden { button::Style::default() } else { style(t, s) })
        .on_press(on);
    tooltip(b, container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), Position::Bottom).gap(4).into()
}

/// The corner's buttons, left to right.
pub fn items(c: Corner<'_>) -> Vec<Element<'_, Message>> {
    let (to, which, tip) = mode_toggle(c.mode);
    let mut v = Vec::new();
    if c.light_button {
        v.push(corner_button(which, 16.0, Message::Look(LookMsg::Mode(to)), false, tip, c.hidden));
    }
    if c.full_button {
        let (which, tip) = if c.fullscreen { (Icon::Shrink, "leave full screen") } else { (Icon::Expand, "full screen") };
        v.push(corner_button(which, 16.0, Message::Fullscreen, false, tip, c.hidden));
    }
    let open = c.settings_open || c.settings.is_some();
    let gear = corner_button(Icon::Gear, 17.0, Message::Toggle(Popup::Settings), open && !c.hidden, "settings", c.hidden);
    v.push(anchored(gear, if c.hidden { None } else { c.settings }, Align::End, Message::Dismiss).into());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Tangents;
    use crate::model::project::Store;

    /// What the corner's light/dark button sends on `a` now.
    fn toggle(a: &Tangents) -> Message {
        Message::Look(LookMsg::Mode(mode_toggle(a.look.prefs.mode).0))
    }

    #[test]
    fn the_sun_switches_to_light_and_the_moon_to_dark() {
        assert_eq!(mode_toggle(Mode::Dark), (Mode::Light, Icon::Sun, "light mode"));
        assert_eq!(mode_toggle(Mode::Light), (Mode::Dark, Icon::Moon, "dark mode"));
    }

    #[test]
    fn three_buttons_fewer_where_they_give_way() {
        let c = |full_button, light_button| Corner { mode: Mode::Dark, fullscreen: false, full_button, light_button, settings: None, settings_open: false, hidden: false };
        assert_eq!(items(c(true, true)).len(), 3);
        assert_eq!(items(c(false, true)).len(), 2);
        assert_eq!(items(c(false, false)).len(), 1);
    }

    #[test]
    fn light_and_dark_flip_from_every_screen_and_are_kept_in_the_prefs() {
        crate::piano_samples::ensure(true);
        let root = crate::tempdir::TempDir::new("tangents-corner-mode");
        let boot = || {
            let (studio, projects, _) = crate::app::projects::Projects::boot(Some(Store::new(root.to_path_buf())));
            let mut a = Tangents::with(studio, projects);
            a.dialogs = false;
            a
        };
        let kept = || Store::new(root.to_path_buf()).prefs().theme.mode;
        let mut a = boot();
        assert_eq!(a.look.prefs.mode, Mode::Dark);
        // The editor, the welcome screen, the piano room: each flips the mode and keeps it.
        let screens: [(&str, Option<Message>); 3] = [
            ("editor", None),
            ("welcome", Some(Message::Gallery(crate::app::gallery::GalleryMsg::Home))),
            ("piano room", Some(Message::Room(crate::app::piano_room::RoomMsg::Enter))),
        ];
        for (name, go) in screens {
            if let Some(m) = go {
                let _ = a.update(m);
                a.finish_slide();
            }
            let before = a.look.prefs.mode;
            let _ = a.update(toggle(&a));
            assert_ne!(a.look.prefs.mode, before, "{name}: flipped");
            assert_eq!(a.palette.mode, a.look.prefs.mode, "{name}: drawn so");
            assert_eq!(kept(), a.look.prefs.mode, "{name}: kept");
            assert_eq!(boot().look.prefs.mode, a.look.prefs.mode, "{name}: as it starts again");
            let _ = a.update(toggle(&a));
            assert_eq!(a.look.prefs.mode, before, "{name}: and back");
            assert_eq!(kept(), before, "{name}: kept back");
        }
        assert!(a.room.open && a.gallery.welcome.is_some());
    }
}
