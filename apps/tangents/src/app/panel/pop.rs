//! tg-pop's panel: four rows of plain sliders, each a parameter of the instrument.
//!
//! - **stick**: a material (rubber … steel: its stiffness, density and damping at once), then
//!   those three, its length and thickness; under them the pitch it rings at when plucked by
//!   hand (a note sets the stiffness itself, to its pitch). The header's button floats the contraption (see
//!   `app::pop`).
//! - **plate · springs**: the plate's material and size, shape and thickness, the four springs'
//!   stiffness, damping and how far in from the corners they stand; the plate's lowest mode and
//!   how fast it bounces.
//! - **mount · pickup**: where on the plate the stick stands; the pickup on the plate or the
//!   stick, what it reads (position, velocity, air), and where it is.
//! - **play · bend**: level, how high the stick is taken, how hard the knocks are, how soon a
//!   note let go is stopped; and the stored bend (the way every note is pulled), with its clear.
//!
//! Every control of a parameter is a bound control (the inspector's sliders and switches), so each
//! has the move menu, pick mode, auto-automate, the matrix and controllers. The material buttons
//! are shortcuts that set three of those parameters in one step.

use super::Tangents;
use super::rows::Scope;
use crate::app::Message;
use crate::app::bind::knob_press;
use crate::app::hotspots::RowKind;
use crate::app::pop::{Part, PopMsg};
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::caption;
use crate::ui::pads;
use crate::ui::range::Range;
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Column, Row, button, container, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::pop::{self, MATERIALS, PICKUP_ON, PICKUP_TYPE};
use soundcraft_engine::model::TrackId;

/// A stiffness (GPa) in words.
pub(super) fn gpa(v: f32) -> String {
    if v < 1.0 {
        format!("{v:.2} gpa")
    } else if v < 10.0 {
        format!("{v:.1} gpa")
    } else {
        format!("{v:.0} gpa")
    }
}

/// A loss factor or damping ratio, as a percentage.
pub(super) fn loss(v: f32) -> String {
    let p = v * 100.0;
    if p < 1.0 {
        format!("{p:.2}%")
    } else if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

pub(super) fn hz(v: f32) -> String {
    if v < 100.0 {
        format!("{v:.1} hz")
    } else if v < 10_000.0 {
        format!("{v:.0} hz")
    } else {
        format!("{:.1} khz", v / 1000.0)
    }
}

/// A parameter's value in words, as its slider says it.
pub(in crate::app) fn said(id: &str, v: f32) -> String {
    match id {
        "level" => format!("{v:+.1} db"),
        "stick_stiffness" | "plate_stiffness" => gpa(v),
        "stick_density" | "plate_density" => format!("{:.2}", v / 1000.0),
        "stick_damping" | "plate_damping" | "spring_damping" => loss(v),
        "stick_length" | "plate_size" => format!("{v:.1} cm"),
        "stick_thickness" | "plate_thickness" => format!("{v:.1} mm"),
        "plate_shape" => format!("{v:.2}:1"),
        "spring_stiffness" if v < 1000.0 => format!("{v:.0} n/m"),
        "spring_stiffness" => format!("{:.1} kn/m", v / 1000.0),
        "bend_x" | "bend_z" => format!("{v:+.2}"),
        _ => format!("{:.0}%", v * 100.0),
    }
}

/// Which material's the three values are, if any's (near enough: a preset moved a hair is still
/// it).
pub(in crate::app) fn material_of(stiffness: f32, density: f32, damping: f32) -> Option<usize> {
    let near = |a: f32, b: f32| (a / b.max(1e-9)).ln().abs() < 0.02;
    MATERIALS.iter().position(|m| near(stiffness, m.stiffness) && near(density, m.density) && near(damping, m.damping))
}

/// The materials to choose from, on as many lines as `room` needs, the one it is (`now`) lit.
pub(super) fn material_row<'a>(now: Option<usize>, room: f32, on: impl Fn(usize) -> Message) -> Element<'a, Message> {
    let names = MATERIALS.map(|m| m.name);
    let mut lines = Column::new().spacing(1);
    let mut at = 0;
    for n in controls::group_rows(&names, 6.0, room) {
        let mut line = Row::new().align_y(Alignment::Center);
        for (i, name) in names.iter().enumerate().skip(at).take(n) {
            let lit = now == Some(i);
            let ink = if lit { theme::text() } else { theme::text_dim() };
            let word = text(*name).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
            line = line.push(button(word).padding([2, 6]).style(theme::menu_item(lit)).on_press(on(i)));
        }
        lines = lines.push(line);
        at += n;
    }
    lines.into()
}

impl Tangents {
    /// A parameter's value as shown: what sounds at the playhead where a lane drives it, what the
    /// matrix moves it to while playing, else the stored one.
    fn pop_value(&self, info: &'static PluginInfo, s: &Scope, id: &'static str) -> f32 {
        let Some(p) = info.param(id) else { return 0.0 };
        let automated = s.automated.iter().any(|a| a == id);
        let v = if automated { self.studio.sounding(s.track, id, self.player.position()) } else { self.studio.param_of(s.track, id) };
        self.moved_or(&knob_press(self.inst_axes(s.ch, &[p.id])), 0, v.unwrap_or(p.default))
    }

    /// The slider of parameter `id` behind `label`.
    fn pop_slider(&self, info: &'static PluginInfo, s: &Scope, label: &str, id: &'static str) -> Element<'_, Message> {
        let v = self.pop_value(info, s, id);
        let travel = info.param(id).map_or(0.0, |p| p.to_normalized(v));
        let automated = s.automated.iter().any(|a| a == id);
        self.slider(s, label, Range { heads: vec![travel], ink: self.channel_color(s.ch), automated }, &[id], said(id, v))
    }

    /// A choice parameter's switch behind `label`.
    fn pop_choice(
        &self,
        info: &'static PluginInfo,
        s: &Scope,
        label: &'static str,
        id: &'static str,
        names: &'static [&'static str],
    ) -> Element<'_, Message> {
        let own = self.pop_value(info, s, id).round().max(0.0) as usize;
        let switch = self.bound_segments(
            self.inst_axes(s.ch, &[id]),
            None,
            move |driven, pick| {
                let options = names.iter().enumerate().map(|(i, m)| ((*m).to_string(), i == driven.unwrap_or(own), Some(pick(i)))).collect();
                let marks: Vec<controls::Mark> = (0..names.len())
                    .map(|i| match driven {
                        Some(d) if d == i => controls::Mark::Driven,
                        Some(_) if i == own => controls::Mark::Own,
                        _ => controls::Mark::None,
                    })
                    .collect();
                controls::group_marked(options, [2.0, 8.0], &marks)
            },
            move |i| Message::Choice(id, i as f32),
        );
        row![container(text(label).type_size(theme::TEXT_SM).color(theme::text_dim())).width(super::piano::LABEL_W), switch]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    }

    /// The materials of `part`: one press sets its stiffness, density and damping.
    fn pop_materials(&self, info: &'static PluginInfo, s: &Scope, part: Part) -> Element<'_, Message> {
        let [stiffness, density, damping] = part.ids().map(|id| self.pop_value(info, s, id));
        let track = s.track.0;
        material_row(material_of(stiffness, density, damping), pads::inner(self.pane_w()), |i| Message::Pop(PopMsg::Material(track, part, i)))
    }

    /// A quiet line of words under a row's sliders.
    fn pop_words<'a>(words: String) -> Element<'a, Message> {
        container(caption(words)).padding([0, 1]).into()
    }

    /// tg-pop's rows (see the module text).
    pub(in crate::app) fn pop_row(&self, info: &'static PluginInfo, s: &Scope, kind: &RowKind) -> Element<'_, Message> {
        let line = |label: &str, id: &'static str| self.pop_slider(info, s, label, id);
        let v = |id: &'static str| self.pop_value(info, s, id);
        let mut col = Column::new().spacing(theme::ITEM_GAP);
        match kind {
            RowKind::PopStick => {
                col = col.push(self.pop_materials(info, s, Part::Stick));
                for (label, id) in [
                    ("stiffness", "stick_stiffness"),
                    ("density g/cm³", "stick_density"),
                    ("damping", "stick_damping"),
                    ("length", "stick_length"),
                    ("thickness", "stick_thickness"),
                ] {
                    col = col.push(line(label, id));
                }
                let rings = pop::stick_hz(v("stick_stiffness"), v("stick_density"), v("stick_length"), v("stick_thickness"));
                col.push(Self::pop_words(format!("by hand it rings at {} · notes retune it", hz(rings)))).into()
            }
            RowKind::PopPlate => {
                col = col.push(self.pop_materials(info, s, Part::Plate));
                for (label, id) in [
                    ("stiffness", "plate_stiffness"),
                    ("density g/cm³", "plate_density"),
                    ("damping", "plate_damping"),
                    ("size", "plate_size"),
                    ("shape", "plate_shape"),
                    ("thickness", "plate_thickness"),
                    ("springs", "spring_stiffness"),
                    ("spring damping", "spring_damping"),
                    ("springs inset", "spring_place"),
                ] {
                    col = col.push(line(label, id));
                }
                let plate = [v("plate_stiffness"), v("plate_density"), v("plate_size"), v("plate_shape"), v("plate_thickness")];
                let low = pop::plate_hz(plate[0], plate[1], plate[2], plate[3], plate[4]);
                let bounce = pop::bounce_hz(v("spring_stiffness"), plate[0], plate[1], plate[2], plate[3], plate[4]);
                col.push(Self::pop_words(format!("lowest mode {} · bounces at {}", hz(low), hz(bounce)))).into()
            }
            RowKind::PopPickup => {
                let on_stick = v("pickup_on") >= 0.5;
                col.push(line("stick along", "mount_x"))
                    .push(line("stick across", "mount_y"))
                    .push(self.pop_choice(info, s, "pickup on", "pickup_on", &PICKUP_ON))
                    .push(self.pop_choice(info, s, "it reads", "pickup_type", &PICKUP_TYPE))
                    .push(line(if on_stick { "pickup height" } else { "pickup along" }, "pickup_x"))
                    .push(line("pickup across", "pickup_y"))
                    .into()
            }
            _ => {
                for (label, id) in [
                    ("level", "level"),
                    ("hand height", "grab"),
                    ("hardness", "hardness"),
                    ("release", "release"),
                    ("bend along", "bend_x"),
                    ("bend across", "bend_z"),
                ] {
                    col = col.push(line(label, id));
                }
                col.push(self.pop_bend_line(s.track, [v("bend_x"), v("bend_z")])).into()
            }
        }
    }

    /// Whether a bend is stored, in words, and its clear (always there; quiet with none stored).
    fn pop_bend_line(&self, t: TrackId, bend: [f32; 2]) -> Element<'_, Message> {
        let stored = bend != [0.0, 0.0];
        let words = if stored { "bend stored: every note is pulled this way" } else { "no bend stored: notes pull along the plate" };
        let clear = button(text("clear").type_size(theme::CAPTION).color(if stored {
            theme::text_dim()
        } else {
            theme::fade(theme::text_dim(), controls::DISABLED)
        }))
        .padding([2, 8])
        .style(theme::trigger(false))
        .on_press_maybe(stored.then_some(Message::Pop(PopMsg::ClearBend(t.0))));
        row![Self::pop_words(words.into()), space().width(Length::Fill), clear].spacing(6).align_y(Alignment::Center).into()
    }

    /// The stick row's header button: float the contraption, or put it away.
    pub(in crate::app) fn pop_out_button(&self, t: TrackId) -> Element<'_, Message> {
        let open = self.pop.open == Some(t.0);
        let b = button(container(icon(Icon::Expand, 11.0, if open { theme::text() } else { theme::text_faint() })).center(11.0))
            .padding(2.0)
            .style(theme::icon_button(open))
            .on_press(Message::Pop(PopMsg::PopOut(t.0)));
        crate::ui::audio_header::tip(
            b.into(),
            if open { "put the contraption away" } else { "the contraption in 3d: pull the stick, knock the plate" },
        )
    }
}
