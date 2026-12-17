//! The welcome screen's top: the handwritten wordmark (see `ui::wordmark`) and, under it, the
//! quote of the day (see `model::quotes`).
//!
//! The handles' bends are kept for the run (leaving the welcome screen and coming back keeps
//! them) and never saved: the next start is unbent. The gradient moves on a slow tick while the
//! welcome screen shows (see `Tangents::subscription`), and not at all otherwise; the look tool
//! never ticks it, so its shots are the same each time (`msg=glow:<s>` sets the phase).

use crate::ui::theme::Typeset as _;
use super::{GalleryMsg, Message};
use crate::model::quotes;
use crate::model::theme::GlowPos;
use crate::ui::theme::{self, CAPTION};
use crate::ui::wordmark::{self, Bend, MarkInput, Moved, Wordmark};
use iced::widget::{canvas, column, container, row, text};
use iced::{Element, Length};
use std::time::{Duration, Instant};

/// The gradient's tick: slow enough to cost little, quick enough to look smooth at its pace.
pub const GLOW_TICK: Duration = Duration::from_millis(80);
/// The longest step a tick moves the gradient (after a pause it carries on, no jump).
const MAX_STEP_S: f32 = 0.25;
/// The wordmark's widest (pixels): large, not a banner.
const MAX_W: f32 = 760.0 + 2.0 * (crate::ui::glow_pad::SIDE + PAD_GAP);
/// Between the wordmark's box and the glow pad.
const PAD_GAP: f32 = 12.0;

#[derive(Default)]
pub struct Mark {
    pub bend: Bend,
    /// The gradient's phase, seconds.
    pub phase: f32,
    last: Option<Instant>,
    /// Where the wordmark was last drawn in the window (its canvas' bounds).
    pub drawn: std::cell::Cell<iced::Rectangle>,
}

impl Mark {
    pub fn bend(&mut self, m: Moved) {
        if m.handle < self.bend.len() {
            wordmark::bend_to(&mut self.bend, m.handle, m.to);
        }
    }

    /// The shape back to rest (a double click on the wordmark).
    pub fn reset(&mut self) {
        self.bend = Bend::default();
    }

    pub fn glow(&mut self, now: Instant) {
        if let Some(last) = self.last {
            self.phase = (self.phase + now.saturating_duration_since(last).as_secs_f32().min(MAX_STEP_S)) % (wordmark::CYCLE_S * 1000.0);
        }
        self.last = Some(now);
    }

    /// The phase set (the look tool's `glow:<s>`).
    pub fn set_phase(&mut self, s: f32) {
        self.phase = s;
        self.last = None;
    }

    /// The wordmark with its glow pad; `window`: the window's size (handles may go anywhere in
    /// it; the glow reaches with its height).
    pub fn view(&self, glow: GlowPos, window: iced::Size) -> Element<'_, Message> {
        let mark: Element<'_, MarkInput> = canvas(Wordmark { bend: &self.bend, phase: self.phase, handles: true, weight: 1.0, glow: crate::ui::glow::at(glow), window, seen: Some(&self.drawn) })
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        // The glow pad to the wordmark's right, on its middle line (a fixed width either side,
        // so the word stays centred).
        let tip = container(text("glow · double-click resets").type_size(CAPTION)).padding([4, 8]).style(theme::popover);
        let pad: Element<'_, Message> = crate::ui::glow_pad::view(glow).map(|i| Message::Look(crate::app::look_feel::LookMsg::Glow(i)));
        let pad = iced::widget::tooltip(pad, tip, iced::widget::tooltip::Position::Bottom).gap(6);
        let side = crate::ui::glow_pad::SIDE + PAD_GAP;
        // The piano room's door to the wordmark's left, mirroring the glow pad (see
        // `app::piano_room`).
        let door = iced::widget::tooltip(
            crate::ui::menu::icon_button(crate::ui::icons::Icon::Piano, 30.0, Some(Message::Room(crate::app::piano_room::RoomMsg::Enter)), false),
            container(text("piano room").type_size(CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(6);
        let mark = row![
            container(door).width(side).center_y(Length::Fill),
            mark.map(|m| Message::Gallery(match m {
                MarkInput::Moved(m) => GalleryMsg::Bend(m),
                MarkInput::Reset => GalleryMsg::Unbend,
            })),
            container(pad).width(side).align_right(side).center_y(Length::Fill),
        ]
        .height(Length::Fill);
        let mark = container(mark).max_width(MAX_W).width(Length::Fill).height(Length::Fill);
        let q = quotes::of_day(crate::model::project::now());
        let quote = row![
            text(format!("\u{201c}{}\u{201d}", q.text)).type_size(CAPTION).color(theme::text_dim()),
            text(format!("\u{2014} {}", q.by)).type_size(CAPTION).color(theme::text_faint()),
        ]
        .spacing(8);
        column![container(mark).center_x(Length::Fill).height(Length::Fill), container(quote).center_x(Length::Fill)]
            .spacing(2)
            .padding(iced::Padding { bottom: 6.0, ..iced::Padding::ZERO })
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Tangents;
    use crate::ui::wordmark::{handle_at, handle_rest};

    #[test]
    fn a_fresh_app_starts_unbent_and_a_bend_lasts_the_run_only() {
        let mut a = Tangents::boot_welcome(None);
        assert_eq!(a.gallery.mark.bend, Bend::default(), "unbent");
        let h = handle_rest(1);
        let _ = a.update(Message::Gallery(GalleryMsg::Bend(Moved { handle: 1, to: (h.0 - 20.0, h.1 + 30.0) })));
        assert!((handle_at(&a.gallery.mark.bend, 1).1 - (h.1 + 30.0)).abs() < 1e-3);
        // The welcome screen still works: a cell is focused, the new project opens.
        let _ = a.update(Message::Gallery(GalleryMsg::Focus(0)));
        assert_eq!(a.gallery.focus, 0);
        let bend = a.gallery.mark.bend;
        let _ = a.update(Message::Gallery(GalleryMsg::New));
        assert!(a.gallery.welcome.is_none(), "the new project is open");
        a.show_welcome(true);
        assert_eq!(a.gallery.mark.bend, bend, "kept for the run");
        // Nothing of it is in what is saved: the next start is unbent.
        assert_eq!(Tangents::boot_welcome(None).gallery.mark.bend, Bend::default());
        // A handle that is not there is ignored.
        let _ = a.update(Message::Gallery(GalleryMsg::Bend(Moved { handle: 99, to: (0.0, 0.0) })));
        assert_eq!(a.gallery.mark.bend, bend);
        // Far off the canvas (below the tiles): taken as it is.
        let _ = a.update(Message::Gallery(GalleryMsg::Bend(Moved { handle: 2, to: (400.0, 2400.0) })));
        assert!((handle_at(&a.gallery.mark.bend, 2).1 - 2400.0).abs() < 1e-2);
        // A double click on the wordmark: its shape back to rest.
        let _ = a.update(Message::Gallery(GalleryMsg::Unbend));
        assert_eq!(a.gallery.mark.bend, Bend::default());
    }

    #[test]
    fn the_glow_moves_with_time_and_by_small_steps() {
        let mut m = Mark::default();
        let t = Instant::now();
        m.glow(t);
        assert_eq!(m.phase, 0.0, "the first tick only starts the clock");
        m.glow(t + Duration::from_millis(80));
        assert!((m.phase - 0.08).abs() < 1e-4);
        m.glow(t + Duration::from_secs(60));
        assert!((m.phase - 0.08 - MAX_STEP_S).abs() < 1e-4, "after a pause: a small step");
        m.set_phase(12.0);
        m.glow(t + Duration::from_secs(61));
        assert_eq!(m.phase, 12.0, "set: the clock starts again");
    }
}
