//! The piano room's first entrance in a run: slower, and in steps.
//!
//! At once the wordmark's left handle leads (see `lead`) while the welcome screen's background
//! fades to the room's ([`FADE`]); then the welcome screen slides out, twice as slowly as a
//! project's ([`slide::ROOM_GLIDE`]), the room coming in bare; then the room shows itself
//! ([`REVEAL`]), each layer fading in over the one before: the floor (from the middle out),
//! the piano, the things on the floor (the candles and their light, the metronome, the roll
//! mod), then the panel, the roll and the corner. About 2.8 s in all (at the designed pace: the
//! settings' transition speed scales it, see `slide`). A press or a key skips
//! to the end. Later entrances in the run are plain slides (twice a project's, in and out).
//!
//! The 3D layers come through the room's own uniforms (the floor's reach, the piano's lines
//! and textures, the candles' light) and by drawing a layer or not (see `ui::room3d`); the
//! panel fades under a veil of the room's background, the roll's ink fades, and the corner and
//! the roll's buttons come in at the last layer's middle. Nothing of it is kept but whether
//! the entrance has been seen.

use super::slide::{self, Slide, Toward};
use super::{Message, Tangents};
use iced::Color;
use std::time::{Duration, Instant};

/// The welcome screen's background fading to the room's (the handle's lead runs meanwhile).
pub const FADE: Duration = Duration::from_millis(600);
/// The room showing itself, layer by layer, after the slide.
pub const REVEAL: Duration = Duration::from_millis(1560);

/// Each layer's span within the reveal (0 … 1): the floor, the piano, the things on the floor,
/// the panel and the controls; each fades in over the one before.
const SPANS: [(f32, f32); 4] = [(0.0, 0.42), (0.24, 0.62), (0.44, 0.82), (0.64, 1.0)];

/// The layers' opacities (0 … 1) at the reveal's share `t`: the floor, the piano, the things on
/// the floor, the panel and the controls.
pub fn layers(t: f32) -> [f32; 4] {
    SPANS.map(|(a, b)| {
        let k = ((t - a) / (b - a)).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    })
}

/// The first entrance from `start`.
pub fn slide(start: Instant) -> Slide {
    Slide { fade: FADE, glide: slide::ROOM_GLIDE, reveal: REVEAL, ..Slide::new(Toward::Room, start) }
}

/// Whether `s` is a first entrance.
pub fn is_entrance(s: &Slide) -> bool {
    s.toward == Toward::Room && !s.reveal.is_zero()
}

impl Tangents {
    /// The first entrance under way (not held by the look).
    pub(crate) fn entrance_running(&self) -> bool {
        self.slide.is_some_and(|s| is_entrance(&s) && s.frozen.is_none())
    }

    /// A press or a key during the first entrance: straight to the end.
    pub(crate) fn entrance_skip(&mut self) {
        if self.entrance_running() {
            self.slide = None;
        }
    }

    /// The first entrance's phase now, if one is under way.
    fn entrance_phase(&self) -> Option<slide::Phase> {
        let s = self.slide.filter(is_entrance)?;
        Some(s.phase(s.progress(self.slide_now())))
    }

    /// The look's `slide:room-first:<share>`: the first entrance held at `share` of the way.
    pub(crate) fn look_entrance(&mut self, share: Option<&str>) -> bool {
        let share = share.and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.5);
        if !self.room.open {
            let _ = self.update(Message::Room(super::piano_room::RoomMsg::Enter));
        }
        self.slide = Some(Slide { frozen: Some(share), ..slide(Instant::now()).paced(self.look.prefs.transitions) });
        true
    }

    /// The welcome screen's background's fade to the room's (0 … 1).
    pub(crate) fn entrance_fade(&self) -> f32 {
        self.entrance_phase().map_or(0.0, |p| p.fade)
    }

    /// The room's layers' opacities now (all 1 but during the first entrance; see [`layers`]).
    pub(crate) fn room_layers(&self) -> [f32; 4] {
        self.entrance_phase().map_or([1.0; 4], |p| layers(p.reveal))
    }

    /// The room's background as a flat colour (its gradient's middle), for what fades to it.
    pub(crate) fn room_ground(&self) -> Color {
        let mode = self.look.prefs.mode;
        let r = &self.room;
        let bg = r.colour(super::piano_room::RoomColour::Background, mode).0;
        match r.gradient(mode) {
            crate::ui::room3d::Gradient::Plain => bg,
            _ => crate::ui::theme::mix(bg, r.colour(super::piano_room::RoomColour::Background2, mode).0, 0.5),
        }
    }

    /// The veil over the welcome screen's background: the room's ground, as far as it has faded.
    pub(crate) fn entrance_veil(&self) -> iced::Element<'_, Message> {
        let c = Color { a: self.entrance_fade(), ..self.room_ground() };
        iced::widget::container(iced::widget::space())
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .style(move |_: &iced::Theme| iced::widget::container::Style { background: Some(iced::Background::Color(c)), ..Default::default() })
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::piano_room::RoomMsg;

    #[test]
    fn the_layers_come_in_order_each_over_the_one_before() {
        assert_eq!(layers(0.0), [0.0; 4]);
        assert_eq!(layers(1.0), [1.0; 4]);
        // Each starts after the one before has started, and ends after it ends.
        for i in 1..4 {
            assert!(SPANS[i].0 > SPANS[i - 1].0 && SPANS[i].1 > SPANS[i - 1].1);
            assert!(SPANS[i].0 < SPANS[i - 1].1, "overlapping");
        }
        let mid = layers(0.3);
        assert!(mid[0] > mid[1] && mid[1] > 0.0 && mid[2] == 0.0 && mid[3] == 0.0, "{mid:?}");
        let total = slide(Instant::now()).total();
        assert!((total.as_secs_f32() - 2.8).abs() < 0.05, "about 2.8 s: {total:?}");
    }

    #[test]
    fn the_first_entrance_fades_slides_slowly_then_reveals_and_only_once_a_run() {
        let mut a = Tangents::boot_welcome(None);
        let _ = a.update(Message::Room(RoomMsg::Enter));
        let s = a.slide.expect("a slide");
        assert!(is_entrance(&s), "the first entrance");
        let at = |a: &mut Tangents, t: f32| {
            let _ = a.update(Message::Tick(s.start + Duration::from_secs_f32(t)));
        };
        at(&mut a, 0.3);
        assert!(a.entrance_fade() > 0.3 && a.entrance_fade() < 1.0, "the background fading");
        assert_eq!(a.slide.unwrap().room_offsets(s.start + Duration::from_secs_f32(0.3), 1000.0), (0.0, -1000.0), "the screens wait for it");
        assert_eq!(a.room_layers(), [0.0; 4], "the room bare");
        at(&mut a, 0.9);
        assert_eq!(a.entrance_fade(), 1.0);
        let (wx, _) = a.slide.unwrap().room_offsets(s.start + Duration::from_secs_f32(0.9), 1000.0);
        assert!(wx > 0.0 && wx < 1000.0, "sliding: {wx}");
        // The layers in order.
        let mut seen = Vec::new();
        for k in 0..=40 {
            at(&mut a, 1.24 + 1.56 * k as f32 / 40.0 - 0.001);
            if a.slide.is_none() {
                break;
            }
            let l = a.room_layers();
            for (i, v) in l.iter().enumerate() {
                if *v > 0.0 && !seen.contains(&i) {
                    seen.push(i);
                }
            }
        }
        assert_eq!(seen, vec![0, 1, 2, 3], "floor, piano, things, panel");
        at(&mut a, 3.0);
        assert!(a.slide.is_none(), "over");
        // Back, and in again: a plain slide, twice a project's, and the way out too.
        let _ = a.update(Message::Room(RoomMsg::Leave));
        assert_eq!(a.slide.map(|s| s.glide), Some(slide::ROOM_GLIDE));
        a.finish_slide();
        let _ = a.update(Message::Room(RoomMsg::Enter));
        let again = a.slide.expect("a slide");
        assert!(!is_entrance(&again) && again.glide == slide::ROOM_GLIDE && again.glide == slide::DURATION * 2);
    }

    #[test]
    fn a_press_or_a_key_skips_the_first_entrance() {
        let mut a = Tangents::boot_welcome(None);
        let _ = a.update(Message::Room(RoomMsg::Enter));
        assert!(a.entrance_running());
        let _ = a.update(Message::Insp(crate::app::inspector_tabs::InspMsg::Button(true)));
        assert!(a.slide.is_none() && a.room.open, "a press: the room as it ends");
        assert_eq!(a.room_layers(), [1.0; 4]);
        let mut b = Tangents::boot_welcome(None);
        let _ = b.update(Message::Room(RoomMsg::Enter));
        let esc = iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        };
        let _ = b.update(Message::Key(esc));
        assert!(b.slide.is_none() && b.room.open, "a key: the end, the key taken by the skip");
    }
}
