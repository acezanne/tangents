//! tg-pop in the window: the contraption floating in the middle of it (see `ui::pop3d`), played
//! by hand, and the instrument's shortcuts that are not parameters' own controls (a material, the
//! stored bend).
//!
//! The stick row's header button floats it (escape, its ×, or the button again puts it away). A
//! pull let go plucks the track's instrument, a press on the plate knocks it: both go to the
//! instrument as control changes on its channel, the way a note auditioned does (see
//! `soundcraft_dsp::plugins::pop`), so they sound through the track's effects and are heard
//! while the song plays. While the stick is held, a right click or `b` stores the bend: the
//! instrument's `bend_x` and `bend_z` (and the height it was held at), one undo step; every note
//! after that is pulled that way. The line over the contraption says so and clears it.
//!
//! Which track's contraption floats is kept with the project (see `contraption`). It takes the floating object's
//! layer in the window's stack (see `object`), so the stack's shape never changes.

use super::{Message, Tangents};
use crate::model::theme::CurveColour;
use crate::ui::pop3d::scene::Look;
use crate::ui::pop3d::sim::Feel;
use crate::ui::pop3d::{self, Hand};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::pop::{self, AIM_X_CC, AIM_Y_CC, HEIGHT_CC, HOLD_CC, KNOCK_CC, MATERIALS, PLUCK_CC, POP_ID};
use soundcraft_engine::model::TrackId;

#[derive(Debug, Default)]
pub struct PopState {
    /// The track whose contraption floats in the window.
    pub open: Option<u64>,
    /// The plucks and knocks sent so far (each goes out with a value of its own: see the
    /// instrument's module text).
    pub(super) sent: u8,
}

/// A part with a material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Stick,
    Plate,
}

impl Part {
    /// Its stiffness, density and damping parameters.
    pub fn ids(self) -> [&'static str; 3] {
        match self {
            Part::Stick => ["stick_stiffness", "stick_density", "stick_damping"],
            Part::Plate => ["plate_stiffness", "plate_density", "plate_damping"],
        }
    }
}

#[derive(Debug, Clone)]
pub enum PopMsg {
    /// A track's pop-out button: float its contraption, or put it away.
    PopOut(u64),
    Close,
    /// The hand on the floating contraption.
    Hand(Hand),
    /// A track's stored bend forgotten.
    ClearBend(u64),
    /// A track's part made of the material `MATERIALS[i]`.
    Material(u64, Part, usize),
}

/// The floating view's share of the window, and its widest (as the object's).
const SHARE_W: f32 = 0.66;
const SHARE_H: f32 = 0.62;
const MAX_W: f32 = 1180.0;
/// Its quiet line's height.
const BAR_H: f32 = 30.0;

/// Where the floating view lies in a window of `size` points (as [`Tangents::float_layer`] lays
/// it out: under its line, the two centred).
#[cfg(test)]
pub(super) fn float_bounds(size: iced::Size) -> iced::Rectangle {
    let w = (size.width * SHARE_W).clamp(200.0, MAX_W);
    let h = (size.height * SHARE_H).max(160.0);
    iced::Rectangle { x: 0.5 * (size.width - w), y: 0.5 * (size.height - (BAR_H + 2.0 + h)) + BAR_H + 2.0, width: w, height: h }
}

/// A share 0 … 1 as a controller's value.
fn cc(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 127.0).round() as u8
}

impl Tangents {
    /// The track whose contraption floats, while it still plays tg-pop.
    pub(super) fn pop_track(&self) -> Option<TrackId> {
        let t = TrackId(self.pop.open?);
        (self.studio.instrument(t).as_deref() == Some(POP_ID)).then_some(t)
    }

    pub(super) fn pop_msg(&mut self, m: PopMsg) {
        match m {
            PopMsg::PopOut(t) => {
                self.pop.open = if self.pop.open == Some(t) { None } else { Some(t) };
                // One thing floats at a time.
                self.object.open = false;
                self.contraption.open = None;
            }
            PopMsg::Close => self.pop.open = None,
            PopMsg::Hand(hand) => {
                if let Some(t) = self.pop_track() {
                    self.pop_hand(t, hand);
                }
            }
            PopMsg::ClearBend(t) => self.pop_set(TrackId(t), "clear bend", &[("bend_x", 0.0), ("bend_z", 0.0)]),
            PopMsg::Material(t, part, i) => {
                let Some(m) = MATERIALS.get(i) else { return };
                let [stiffness, density, damping] = part.ids();
                self.pop_set(TrackId(t), "material", &[(stiffness, m.stiffness), (density, m.density), (damping, m.damping)]);
            }
        }
    }

    /// Parameters of track `t`'s instrument set together: one undo step.
    fn pop_set(&mut self, t: TrackId, what: &str, values: &[(&str, f32)]) {
        if self.studio.instrument(t).as_deref() != Some(POP_ID) {
            return;
        }
        let r = self.studio.action(what, |s, k| values.iter().try_for_each(|(id, v)| s.set_param_of(k, t, id, *v)));
        self.report(r);
    }

    /// The next pluck's or knock's own value (1 … 127, never the last one's).
    fn pop_next(&mut self) -> u8 {
        self.pop.sent = self.pop.sent % 127 + 1;
        self.pop.sent
    }

    /// What the hand did, to track `t`'s instrument.
    fn pop_hand(&mut self, t: TrackId, hand: Hand) {
        let ch = self.studio.audition_channel(t);
        match hand {
            Hand::Grab => self.audition.control(ch, HOLD_CC, 127),
            Hand::Drop => self.audition.control(ch, HOLD_CC, 0),
            Hand::Pluck { pull, height } => {
                let n = self.pop_next();
                for (c, v) in
                    [(HOLD_CC, 0), (AIM_X_CC, pop::aim_value(pull[0])), (AIM_Y_CC, pop::aim_value(pull[1])), (HEIGHT_CC, cc(height)), (PLUCK_CC, n)]
                {
                    self.audition.control(ch, c, v);
                }
            }
            Hand::Knock { at, strength } => {
                let n = self.pop_next();
                let aim = |a: f32| pop::aim_value(2.0 * a - 1.0);
                for (c, v) in [(AIM_X_CC, aim(at[0])), (AIM_Y_CC, aim(at[1])), (HEIGHT_CC, cc(strength)), (KNOCK_CC, n)] {
                    self.audition.control(ch, c, v);
                }
            }
            Hand::Store { pull, height } => {
                self.pop_set(t, "store bend", &[("bend_x", pull[0]), ("bend_z", pull[1]), ("grab", height.clamp(0.2, 1.0))])
            }
        }
    }

    /// Escape puts the floating contraption away: whether it did.
    pub(super) fn pop_escape(&mut self) -> bool {
        self.pop.open.take().is_some()
    }

    /// What track `t`'s contraption looks like, how it moves, and its stored bend.
    pub(super) fn pop_shape(&self, t: TrackId) -> (Look, Feel, [f32; 2]) {
        let info = &pop::POP_INFO;
        let v = |id: &str| self.studio.param_of(t, id).or_else(|| info.param(id).map(|p| p.default)).unwrap_or(0.0);
        let look = Look::of(
            [v("stick_length"), v("stick_thickness")],
            [v("plate_shape"), v("plate_thickness")],
            [v("mount_x"), v("mount_y")],
            [v("pickup_x"), v("pickup_y")],
            v("pickup_on") >= 0.5,
            v("spring_place"),
        );
        let stick = pop::stick_hz(v("stick_stiffness"), v("stick_density"), v("stick_length"), v("stick_thickness"));
        let bounce =
            pop::bounce_hz(v("spring_stiffness"), v("plate_stiffness"), v("plate_density"), v("plate_size"), v("plate_shape"), v("plate_thickness"));
        let feel = Feel::of(stick, v("stick_damping"), bounce, v("spring_damping"), v("spring_stiffness"));
        (look, feel, [v("bend_x"), v("bend_z")])
    }

    /// The window's floating layer: the contraption while one is out, else the object's (see
    /// `object`).
    pub(super) fn float_layer(&self) -> Element<'_, Message> {
        if let Some(out) = self.con_layer() {
            return out;
        }
        let Some(t) = self.pop_track() else { return self.object_layer() };
        let (look, feel, bend) = self.pop_shape(t);
        // A note struck on the track pulls the stick as the instrument does: by its velocity,
        // the stored bend's way.
        let channel = self.studio.audition_channel(t).saturating_sub(1);
        let kick = self.audition.held().last_strike_on(|_, c| c == channel).map(|(when, velocity)| {
            let amount = (f32::from(velocity.min(127)) / 127.0).powf(0.8);
            (when, if bend == [0.0, 0.0] { [amount, 0.0] } else { [bend[0] * amount, bend[1] * amount] })
        });
        let body = self.channel_of_track(t).map_or_else(|| theme::curve_ink(CurveColour::Cyan), |ch| self.channel_color(ch));
        let pop = pop3d::Pop {
            look,
            feel,
            body,
            inlay: theme::curve_ink(CurveColour::Pink),
            dark: theme::is_dark(),
            kick,
            eye: &self.contraption.eye,
            on: |h| Message::Pop(PopMsg::Hand(h)),
        };
        let stored = bend != [0.0, 0.0];
        iced::widget::responsive(move |size| {
            let w = (size.width * SHARE_W).clamp(200.0, MAX_W);
            let h = (size.height * SHARE_H).max(160.0);
            container(column![Self::pop_bar(t, stored), pop3d::view(pop, w, h)].align_x(Alignment::Center).spacing(2)).center(Length::Fill).into()
        })
        .into()
    }

    /// The quiet line over the contraption: its name, what the hand can do, the stored bend and
    /// its clear, close.
    fn pop_bar<'a>(t: TrackId, stored: bool) -> Element<'a, Message> {
        let faint = |s: &'static str| text(s).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        let mut r = row![text("tg-pop").type_size(theme::CAPTION).color(theme::text_dim()), faint("experimental"), space().width(6)]
            .spacing(6)
            .align_y(Alignment::Center);
        r = r.push(faint(if stored {
            "bend stored: notes are pulled this way"
        } else {
            "pull the stick · knock the plate · right click or b while pulling stores the bend"
        }));
        if stored {
            let clear = button(text("clear").type_size(theme::CAPTION).color(theme::text_dim()))
                .padding([3, 8])
                .style(theme::menu_item(false))
                .on_press(Message::Pop(PopMsg::ClearBend(t.0)));
            r = r.push(clear);
        }
        let close = button(text("×").type_size(theme::TEXT_SM).color(theme::text_dim()))
            .padding([1, 7])
            .style(theme::menu_item(false))
            .on_press(Message::Pop(PopMsg::Close));
        let r = r.push(space().width(4)).push(close);
        container(r).padding([2, 8]).height(BAR_H).align_y(Alignment::Center).style(theme::popover).into()
    }

    /// The look-only instance's steps: `pop` (the first instrument plays tg-pop, its inspector
    /// shown), `pop-open` (so, its contraption floating), `pop-wood` (so, a wooden stick on a
    /// glass plate, the pickup on the stick and a bend stored).
    pub(super) fn look_pop(&mut self, what: &str) -> bool {
        let _ = self.update(Message::Mix(super::mixer::MixMsg::Tab(crate::model::mix::Channel::Inst(0))));
        let t = self.studio.synth;
        let _ = self.update(Message::Inst(super::inst_switch::InstMsg::Pick(t.0, super::inst_switch::Pos::Pop)));
        match what {
            "pop" => {}
            "pop-open" => self.pop.open = Some(t.0),
            "pop-wood" => {
                self.pop.open = Some(t.0);
                self.pop_msg(PopMsg::Material(t.0, Part::Stick, 2));
                self.pop_msg(PopMsg::Material(t.0, Part::Plate, 3));
                self.pop_set(
                    t,
                    "look",
                    &[("pickup_on", 1.0), ("pickup_x", 0.6), ("stick_length", 22.0), ("mount_x", 0.7), ("mount_y", 0.3), ("plate_shape", 1.8)],
                );
                self.pop_hand(t, Hand::Store { pull: [0.5, -0.6], height: 0.7 });
            }
            _ => return false,
        }
        true
    }
}
