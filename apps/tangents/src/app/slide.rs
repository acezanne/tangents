//! The slide between the welcome screen and the main screen, as a slideshow moves on: going to
//! the welcome screen it comes in from the left while the main screen moves off to the right;
//! opening a project the welcome screen leaves to the left while the main screen comes in from
//! the right. [`DURATION`], eased out (cubic).
//!
//! Both screens are laid out and drawn during the slide, each the window's width, side by side
//! (`pin`s, so canvases move with their layout). Every way between the two screens slides (the
//! way-back dot, opening or making a project, "back", the look steps): a change of screen seen after
//! any message starts one. While it runs the frames tick; once it has ended nothing more is
//! drawn. Input is set aside meanwhile: both screens are inert (no events, no pointer, see
//! `ui::shift`), and keys are dropped (the audio runs on its own thread and is never held).
//!
//! The window's corner (light/dark, fullscreen, settings) stays put: over the slide a fixed one
//! stands in for the screens' own, drawn invisible meanwhile (see `corner`).
//!
//! Leaving the welcome screen the wordmark's outer handle goes first ([`lead::LEAD`]) and the
//! screens slide after it; coming back they slide first and the handle goes home after (see
//! `lead`). The piano room's slides take twice as long ([`ROOM_GLIDE`]); its first entrance
//! in a run is a sequence of its own (see `entrance`).
//!
//! **Pace.** The settings' transition speed scales every duration alike (the lead, the glide,
//! the entrance's fade and reveal: their proportions kept), and their easing is one parametric
//! curve ([`eased`]) for the glide and the lead (see `model::theme::Transitions`).
//!
//! The window's tree keeps one shape (see `tips`): a stack of the main screen's slot, the
//! welcome screen's, the piano room's, the fixed corner's and the lead's canvas, each the thing
//! or nothing; the shift round a screen is transparent to its widgets' state, so a slide
//! neither starts nor ends with a screen's state lost.

use super::lead::{self, Side, Under};
use super::{Message, Tangents};
use crate::model::theme::Transitions;
use crate::ui::shift::shift;
use iced::widget::{space, stack};
use iced::{Element, Length};
use std::time::{Duration, Instant};

/// How long the screens take to slide (the project's slides).
pub const DURATION: Duration = Duration::from_millis(320);
/// The piano room's slides, in and out: twice as long.
pub const ROOM_GLIDE: Duration = Duration::from_millis(640);

/// Which way a slide goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    /// The welcome screen in from the left, the main screen off to the right.
    Welcome,
    /// The welcome screen off to the left, the main screen in from the right.
    Main,
    /// The piano room in from the left, the welcome screen off to the right.
    Room,
    /// The piano room off to the left, the welcome screen back in from the right.
    RoomBack,
    /// The piano room off to the left, the main screen in from the right (a project made from
    /// the room's bars, see `piano_room::made`).
    RoomMain,
}

/// A slide under way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slide {
    pub toward: Toward,
    pub start: Instant,
    /// Held at this share of the way (the look's `msg=slide:<0..1>`): it never ends by itself.
    pub frozen: Option<f32>,
    /// The handle's lead (none from the room to the editor), the screens' glide, and (the
    /// room's first entrance) the background's fade before the glide and the room's reveal
    /// after it.
    pub lead: Duration,
    pub glide: Duration,
    pub fade: Duration,
    pub reveal: Duration,
    /// The speed (already in the durations) and the easing it was made with.
    pub pace: Transitions,
}

/// Where a slide is: the handle's lead 0 (in the word) … 1 (at the edge), the screens' share of
/// the way (eased), the background's fade and the room's reveal (0 … 1, linear).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phase {
    pub lead: f32,
    pub e: f32,
    pub fade: f32,
    pub reveal: f32,
}

impl Toward {
    /// Away from the welcome screen: the handle leads, then the screens slide.
    pub fn outbound(self) -> bool {
        matches!(self, Toward::Main | Toward::Room)
    }

    /// The side whose handle leads (none between the room and the editor).
    pub fn side(self) -> Option<Side> {
        match self {
            Toward::Main | Toward::Welcome => Some(Side::Right),
            Toward::Room | Toward::RoomBack => Some(Side::Left),
            Toward::RoomMain => None,
        }
    }

    /// The other way.
    pub fn reverse(self) -> Option<Toward> {
        match self {
            Toward::Main => Some(Toward::Welcome),
            Toward::Welcome => Some(Toward::Main),
            Toward::Room => Some(Toward::RoomBack),
            Toward::RoomBack => Some(Toward::Room),
            Toward::RoomMain => None,
        }
    }
}

fn share(u: f32, from: f32, len: Duration) -> f32 {
    let l = len.as_secs_f32();
    if l <= 0.0 { if u >= from { 1.0 } else { 0.0 } } else { ((u - from) / l).clamp(0.0, 1.0) }
}

/// Which ends a curve eases: the landing only (the screens' glide) or both (the lead).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    Out,
    InOut,
}

/// The one easing curve, `amount` 0 … 1: 0 linear, ½ cubic (the designed curves: the glide's
/// ease-out, the lead's ease-in-out), 1 a sixth power (strongly eased: a soft landing).
pub fn eased(t: f32, amount: f32, ends: Ends) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let a = amount.clamp(0.0, 1.0);
    let k = if a <= 0.5 { 1.0 + 4.0 * a } else { 3.0 + 6.0 * (a - 0.5) };
    match ends {
        Ends::Out => 1.0 - (1.0 - t).powf(k),
        Ends::InOut if t < 0.5 => (2.0 * t).powf(k) / 2.0,
        Ends::InOut => 1.0 - (2.0 - 2.0 * t).powf(k) / 2.0,
    }
}

/// The glide's curve at the designed easing (ease-out cubic).
#[cfg(test)]
pub fn ease(t: f32) -> f32 {
    eased(t, 0.5, Ends::Out)
}

impl Slide {
    /// A plain slide toward `toward` from `start`: the handle's lead and the screens' glide (the
    /// room's twice as long).
    pub fn new(toward: Toward, start: Instant) -> Self {
        let glide = if matches!(toward, Toward::Room | Toward::RoomBack) { ROOM_GLIDE } else { DURATION };
        let lead = if toward.side().is_some() { lead::LEAD } else { Duration::ZERO };
        Slide { toward, start, frozen: None, lead, glide, fade: Duration::ZERO, reveal: Duration::ZERO, pace: Transitions::default() }
    }

    /// This slide (at the designed pace) at the pace `p`: every duration scaled alike, its
    /// easing `p`'s.
    pub fn paced(self, p: Transitions) -> Slide {
        let k = p.scale() / self.pace.scale();
        Slide { lead: self.lead.mul_f32(k), glide: self.glide.mul_f32(k), fade: self.fade.mul_f32(k), reveal: self.reveal.mul_f32(k), pace: p, ..self }
    }

    /// The handle's lead (0 … 1, linear) eased as the pace has it (in and out).
    pub fn lead_eased(&self, lead: f32) -> f32 {
        eased(lead, self.pace.amount(), Ends::InOut)
    }

    /// The screens' share of the way (linear) eased as the pace has it (out).
    fn glide_eased(&self, t: f32) -> f32 {
        eased(t, self.pace.amount(), Ends::Out)
    }

    /// From its start to its end.
    pub fn total(&self) -> Duration {
        self.lead.max(self.fade) + self.glide + self.reveal
    }

    /// How far along it is at `now`, 0 … 1 (linear).
    pub fn progress(&self, now: Instant) -> f32 {
        if let Some(f) = self.frozen {
            return f.clamp(0.0, 1.0);
        }
        now.saturating_duration_since(self.start).as_secs_f32() / self.total().as_secs_f32().max(1e-6)
    }

    /// Where it is at progress `p` (see [`Phase`]). Outbound: the lead (with the fade), the
    /// glide, the reveal; back: the glide, then the lead home.
    pub fn phase(&self, p: f32) -> Phase {
        let u = p.clamp(0.0, 1.0) * self.total().as_secs_f32();
        if self.toward.outbound() {
            let pre = self.lead.max(self.fade).as_secs_f32();
            Phase {
                lead: share(u, 0.0, self.lead),
                e: self.glide_eased(share(u, pre, self.glide)),
                fade: share(u, 0.0, self.fade),
                reveal: share(u, pre + self.glide.as_secs_f32(), self.reveal),
            }
        } else {
            let g = self.glide.as_secs_f32();
            Phase {
                lead: if self.lead.is_zero() { 0.0 } else { 1.0 - share(u, g, self.lead) },
                e: self.glide_eased(share(u, 0.0, self.glide)),
                fade: 0.0,
                reveal: 0.0,
            }
        }
    }

    /// How far toward the screen away from the welcome screen it is (0 … 2: the lead and the
    /// glide), at progress `p`: the same in a slide and in its reverse at the same moment.
    fn away(&self, p: f32) -> f32 {
        let ph = self.phase(p);
        if self.toward.outbound() { ph.lead + ph.e } else { ph.lead + 1.0 - ph.e }
    }

    /// This slide turned round at `now`: the other way, from where it is (the handle and the
    /// screens just where they were).
    pub fn turned(&self, now: Instant) -> Option<Slide> {
        let back = self.toward.reverse()?;
        let here = self.away(self.progress(now));
        let mut s = Slide::new(back, now).paced(self.pace);
        // Its progress at the same place: the place is monotonic in it, so halve the range.
        let up = back.outbound();
        let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if (s.away(mid) < here) == up { lo = mid } else { hi = mid }
        }
        let p = (lo + hi) / 2.0;
        s.start = now.checked_sub(s.total().mul_f32(p)).unwrap_or(now);
        Some(s)
    }

    fn e(&self, now: Instant) -> f32 {
        self.phase(self.progress(now)).e
    }

    pub fn done(&self, now: Instant) -> bool {
        self.frozen.is_none() && self.progress(now) >= 1.0
    }

    /// The two screens' left edges (main, welcome) in a window `w` wide at `now`.
    pub fn offsets(&self, now: Instant, w: f32) -> (f32, f32) {
        let e = self.e(now);
        match self.toward {
            // Main from 0 to +w, welcome from -w to 0.
            Toward::Welcome => (e * w, (e - 1.0) * w),
            // Welcome from 0 to -w, main from +w to 0.
            Toward::Main => ((1.0 - e) * w, -e * w),
            // The room's slides leave the main screen where it is (off).
            Toward::Room | Toward::RoomBack => (w, self.room_offsets(now, w).0),
            Toward::RoomMain => ((1.0 - e) * w, -w),
        }
    }

    /// The welcome screen's and the piano room's left edges in a window `w` wide at `now` (the
    /// room's slides; the others leave the room off to the left).
    pub fn room_offsets(&self, now: Instant, w: f32) -> (f32, f32) {
        let e = self.e(now);
        match self.toward {
            // Welcome from 0 to +w, the room from -w to 0.
            Toward::Room => (e * w, (e - 1.0) * w),
            // The room from 0 to -w, welcome from +w to 0.
            Toward::RoomBack => ((1.0 - e) * w, -e * w),
            Toward::RoomMain => (-w, -e * w),
            Toward::Welcome | Toward::Main => (self.offsets(now, w).1, -w),
        }
    }
}

impl Tangents {
    /// After a message: if it changed which screen shows, a slide starts (or turns round).
    pub(super) fn slide_follow(&mut self, was_welcome: bool, was_room: bool) {
        let now_room = self.room.open;
        if was_room != now_room {
            let toward = match (now_room, std::mem::take(&mut self.room.to_main)) {
                (true, _) => Toward::Room,
                (false, false) => Toward::RoomBack,
                (false, true) => Toward::RoomMain,
            };
            self.slide_start(toward);
            return;
        }
        let now_welcome = self.gallery.welcome.is_some();
        if was_welcome == now_welcome {
            return;
        }
        let toward = if now_welcome { Toward::Welcome } else { Toward::Main };
        self.slide_start(toward);
    }

    /// A slide toward `toward` starts now, or the one under way turns round where it is.
    fn slide_start(&mut self, toward: Toward) {
        let now = self.slide_now();
        if let Some(s) = self.slide.filter(|s| s.frozen.is_none() && s.toward.reverse() == Some(toward) && !s.done(now)) {
            self.slide = s.turned(now);
            return;
        }
        self.slide = Some(self.slide_for(toward, Instant::now()));
        // The room's first entrance is seen once a run.
        self.room.entered |= toward == Toward::Room;
    }

    /// The slide toward `toward` from `start` (the room's first entrance: its own, see
    /// `entrance`).
    pub(crate) fn slide_for(&self, toward: Toward, start: Instant) -> Slide {
        let s = if toward == Toward::Room && !self.room.entered { super::entrance::slide(start) } else { Slide::new(toward, start) };
        s.paced(self.look.prefs.transitions)
    }

    /// The lead under way now, if any (see `lead`), for a window `w` wide.
    pub(crate) fn lead_under(&self, w: f32) -> Option<Under> {
        let s = self.slide?;
        let side = s.toward.side()?;
        let now = self.slide_now();
        let ph = s.phase(s.progress(now));
        let (screen_x, welcome_x) = match side {
            Side::Right => {
                let (m, wx) = s.offsets(now, w);
                (m, wx)
            }
            Side::Left => {
                let (wx, rx) = s.room_offsets(now, w);
                (rx, wx)
            }
        };
        Some(Under { side, lead: s.lead_eased(ph.lead), screen_x, welcome_x })
    }

    /// Whether the word's line is away with a lead (the welcome screen draws only its glow).
    pub(crate) fn lead_away(&self) -> bool {
        self.slide.is_some_and(|s| s.toward.side().is_some())
    }

    /// Where the fixed corner is drawn: making way for the room's dot; during the room's first
    /// entrance out of sight until its last layer (see `entrance`).
    fn corner_dx(&self) -> f32 {
        if self.room_layers()[3] < 0.5 { -1.0e5 } else { -lead::ROOM_DOT_SLOT * self.corner_roomward() }
    }

    /// How far into the room the corner's buttons stand (0 … 1): in the room they make way for
    /// its dot at the right.
    fn corner_roomward(&self) -> f32 {
        match self.slide {
            Some(s) => {
                let e = s.e(self.slide_now());
                match s.toward {
                    Toward::Room => e,
                    Toward::RoomBack | Toward::RoomMain => 1.0 - e,
                    Toward::Main | Toward::Welcome => 0.0,
                }
            }
            None => f32::from(u8::from(self.room.open)),
        }
    }

    /// The app's clock for the slide: its last tick, or the moment it started.
    pub(crate) fn slide_now(&self) -> Instant {
        match (self.slide, self.last_tick) {
            (Some(s), Some(t)) if t > s.start => t,
            (Some(s), _) => s.start,
            _ => Instant::now(),
        }
    }

    /// Whether a slide is under way (the frames tick, input waits).
    pub(crate) fn sliding(&self) -> bool {
        self.slide.is_some()
    }

    /// Upkeep: a slide that has run its time ends.
    pub(super) fn slide_tick(&mut self) {
        if self.slide.is_some_and(|s| s.done(self.slide_now())) {
            self.slide = None;
            // The room slid away: its piano goes now (it rang on through the slide).
            if !self.room.open {
                self.room_free();
            }
        }
    }

    /// Ends a slide now (the look, before its pictures, unless held).
    pub(crate) fn finish_slide(&mut self) {
        if self.slide.is_some_and(|s| s.frozen.is_none()) {
            self.slide = None;
        }
    }

    /// The look's `slide:<to>:<share>`: a slide toward `to` held at `share` of the way.
    pub(crate) fn freeze_slide(&mut self, toward: Toward, share: f32) {
        self.slide = Some(Slide { frozen: Some(share), ..self.slide_for(toward, Instant::now()) });
    }

    /// The main window's content: the screen that shows, or both while sliding (see the module
    /// notes), always in the one shape: the main screen's slot under the welcome screen's.
    pub(super) fn screens(&self) -> Element<'_, Message> {
        let w = self.view.window_w.max(1.0);
        let (main_x, welcome_x, room_x) = match self.slide {
            Some(s) if matches!(s.toward, Toward::Room | Toward::RoomBack) => {
                let (wx, rx) = s.room_offsets(self.slide_now(), w);
                (None, Some(wx), Some(rx))
            }
            Some(s) if s.toward == Toward::RoomMain => {
                let now = self.slide_now();
                (Some(s.offsets(now, w).0), None, Some(s.room_offsets(now, w).1))
            }
            Some(s) => {
                let (m, wx) = s.offsets(self.slide_now(), w);
                (Some(m), Some(wx), None)
            }
            None if self.room.open => (None, None, Some(0.0)),
            None if self.gallery.welcome.is_some() => (None, Some(0.0), None),
            None => (Some(0.0), None, None),
        };
        let inert = self.slide.is_some();
        let room: Element<'_, Message> = match room_x {
            Some(x) => shift(self.room_view(), x, inert).into(),
            None => space().into(),
        };
        let main: Element<'_, Message> = match main_x {
            Some(x) => shift(self.view(), x, inert).into(),
            None => space().into(),
        };
        let welcome: Element<'_, Message> = match welcome_x {
            Some(x) => shift(self.welcome_view(), x, inert).into(),
            None => space().into(),
        };
        // The corner stays put over a slide: the screens' own are drawn invisible meanwhile (see
        // `corner`).
        let corner: Element<'_, Message> =
            if inert { shift(self.window_corner(true), self.corner_dx(), true).into() } else { space().into() };
        // The lead: the word's line and the travelling handle over every screen (see `lead`).
        let lead = iced::widget::canvas(lead::LeadView {
            under: self.lead_under(w),
            pre: self.gallery.mark.bend,
            mark: &self.gallery.mark.drawn,
            phase: self.gallery.mark.phase,
            window: self.view.window_size(),
            dots: &self.dots,
        })
        .width(Length::Fill)
        .height(Length::Fill);
        // An id round every screen: a check for a focused text field keeps to this window (see
        // `nav`).
        // The setup screen over them all, while open (see `setup_view`).
        let screens = stack![main, welcome, room, corner, lead, self.setup_layer()].width(Length::Fill).height(Length::Fill);
        iced::widget::container(screens).id(super::keys::SCREENS_ROOT).width(Length::Fill).height(Length::Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::gallery::GalleryMsg;

    #[test]
    fn the_ease_is_out_cubic_from_rest_to_rest() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((ease(0.5) - 0.875).abs() < 1e-6, "quick at first, slow to land");
        assert!((0..20).all(|i| ease(i as f32 / 20.0) <= ease((i + 1) as f32 / 20.0)));
    }

    #[test]
    fn one_easing_curve_linear_to_strong_the_designed_one_in_the_middle() {
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            assert!((eased(t, 0.0, Ends::Out) - t).abs() < 1e-6 && (eased(t, 0.0, Ends::InOut) - t).abs() < 1e-6, "0: linear");
            // ½: the curves as they were (ease-out cubic, ease-in-out cubic).
            assert!((eased(t, 0.5, Ends::Out) - (1.0 - (1.0 - t).powi(3))).abs() < 1e-5);
            let io = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
            assert!((eased(t, 0.5, Ends::InOut) - io).abs() < 1e-5);
        }
        // Stronger: later to start (in), sooner near the end and softer to land.
        assert!(eased(0.2, 1.0, Ends::InOut) < eased(0.2, 0.5, Ends::InOut));
        assert!(eased(0.8, 1.0, Ends::Out) > eased(0.8, 0.5, Ends::Out));
        for a in [0.0, 0.3, 0.5, 0.8, 1.0] {
            for ends in [Ends::Out, Ends::InOut] {
                assert_eq!(eased(0.0, a, ends), 0.0);
                assert!((eased(1.0, a, ends) - 1.0).abs() < 1e-6);
                assert!((0..20).all(|i| eased(i as f32 / 20.0, a, ends) <= eased((i + 1) as f32 / 20.0, a, ends) + 1e-6));
            }
        }
    }

    #[test]
    fn the_speed_scales_every_duration_alike_and_the_easing_goes_with_the_slide() {
        let t0 = Instant::now();
        let fast = Transitions { speed: 200, easing: 50 };
        let slow = Transitions { speed: 50, easing: 0 };
        for toward in [Toward::Main, Toward::Welcome, Toward::Room, Toward::RoomBack, Toward::RoomMain] {
            let s = Slide::new(toward, t0);
            for (p, k) in [(fast, 0.5), (slow, 2.0)] {
                let q = s.paced(p);
                assert_eq!((q.lead, q.glide), (s.lead.mul_f32(k), s.glide.mul_f32(k)), "{toward:?}");
                assert!((q.total().as_secs_f32() - s.total().as_secs_f32() * k).abs() < 1e-4);
                // The proportions kept: the same share of the way is the same place.
                assert_eq!(q.phase(0.3).lead, s.phase(0.3).lead);
            }
            // Turned round, it keeps its pace.
            let q = s.paced(slow);
            if let Some(b) = q.turned(t0 + q.total() / 3) {
                assert_eq!(b.pace, slow);
                assert_eq!(b.glide, Slide::new(b.toward, t0).glide.mul_f32(2.0));
            }
        }
        // The first entrance: its fade and reveal too.
        let e = crate::app::entrance::slide(t0);
        let q = e.paced(slow);
        assert_eq!((q.fade, q.reveal), (e.fade * 2, e.reveal * 2));
        // Linear easing: half the glide's time, half its way.
        let lin = Slide::new(Toward::Welcome, t0).paced(Transitions { speed: 100, easing: 0 });
        let (m, _) = lin.offsets(t0 + DURATION / 2, 1000.0);
        assert!((m - 500.0).abs() < 1.0, "{m}");
        // The app's slides take the prefs' pace.
        let mut a = Tangents::boot_welcome(None);
        a.look.prefs.transitions = fast;
        let _ = a.update(Message::Gallery(GalleryMsg::New));
        assert_eq!(a.slide.map(|s| s.glide), Some(DURATION / 2));
        assert_eq!(a.slide.map(|s| s.lead), Some(lead::LEAD / 2));
    }

    #[test]
    fn going_to_welcome_it_comes_from_the_left_and_main_leaves_to_the_right() {
        let t0 = Instant::now();
        let s = Slide::new(Toward::Welcome, t0);
        assert_eq!(s.offsets(t0, 1000.0), (0.0, -1000.0));
        let (m, w) = s.offsets(t0 + DURATION / 2, 1000.0);
        assert!(m > 500.0 && w > -500.0 && w < 0.0, "half time, more than half way: {m} {w}");
        assert!((m - w - 1000.0).abs() < 1e-3, "side by side");
        assert_eq!(s.offsets(t0 + DURATION, 1000.0), (1000.0, 0.0), "the screens first");
        // Then the handle goes home.
        assert!(!s.done(t0 + DURATION) && s.done(t0 + DURATION + lead::LEAD));
    }

    #[test]
    fn opening_a_project_welcome_leaves_to_the_left_and_main_comes_from_the_right() {
        let t0 = Instant::now();
        let s = Slide::new(Toward::Main, t0);
        // The handle leads: the screens wait for it.
        assert_eq!(s.offsets(t0, 800.0), (800.0, 0.0));
        assert_eq!(s.offsets(t0 + lead::LEAD, 800.0), (800.0, 0.0));
        let (m, w) = s.offsets(t0 + lead::LEAD + DURATION / 2, 800.0);
        assert!(m < 400.0 && m > 0.0 && w < -400.0 && (m - w - 800.0).abs() < 1e-3);
        assert_eq!(s.offsets(t0 + lead::LEAD + DURATION, 800.0), (0.0, -800.0), "the project's slide as long as it was");
        assert_eq!(s.glide, DURATION);
    }

    #[test]
    fn a_held_slide_stays_put_until_let_go() {
        let t0 = Instant::now();
        let s = Slide { frozen: Some(0.5), ..Slide::new(Toward::Main, t0) };
        assert_eq!(s.offsets(t0 + Duration::from_secs(9), 100.0), s.offsets(t0, 100.0));
        assert!(!s.done(t0 + Duration::from_secs(9)));
    }

    #[test]
    fn the_dot_at_the_top_left_goes_to_the_welcome_screen() {
        let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else { return };
        for size in ["size=960x640", "size=1440x900"] {
            l.step(size).unwrap();
            if l.app.gallery.welcome.is_some() {
                let _ = l.app.update(Message::Gallery(GalleryMsg::Close));
                l.step("move=500,500").unwrap();
            }
            assert!(l.app.gallery.welcome.is_none());
            l.step("click=34,46").unwrap();
            assert!(l.app.gallery.welcome.is_some(), "{size}: the welcome screen");
        }
    }

    #[test]
    fn home_slides_to_welcome_back_slides_to_main_and_then_the_app_rests() {
        let mut a = Tangents::boot(None);
        assert!(!a.sliding());
        let _ = a.update(Message::Gallery(GalleryMsg::Home));
        assert!(a.gallery.welcome.is_some(), "the welcome screen");
        let s = a.slide.expect("a slide");
        assert_eq!(s.toward, Toward::Welcome);
        assert!(a.frame_reasons().contains(&"slide"));
        // Keys wait while it runs.
        let space = iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Space),
            modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Space),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Space),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::default(),
            text: Some(" ".into()),
            repeat: false,
        };
        let _ = a.update(Message::Key(space));
        assert!(!a.player.is_playing(), "space did nothing mid-slide");
        let _ = a.update(Message::Tick(s.start + DURATION / 2));
        assert!(a.sliding());
        let _ = a.update(Message::Tick(s.start + s.total() + Duration::from_millis(5)));
        assert!(!a.sliding(), "it ended");
        assert!(!a.frame_reasons().contains(&"slide"), "and rests");
        // Back: the other way.
        let _ = a.update(Message::Gallery(GalleryMsg::Close));
        assert!(a.gallery.welcome.is_none());
        assert_eq!(a.slide.map(|s| s.toward), Some(Toward::Main));
    }
}
