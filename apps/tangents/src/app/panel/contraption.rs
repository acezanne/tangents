//! tg-plate's and tg-workshop's panels (see `app::contraption`), the same for a track's instrument
//! and a channel's insert ([`Seat`]).
//!
//! Both begin with the model's row ([`Tangents::con_model`]): a press shows the contraption in 3D over
//! the window, or hides it.
//!
//! **tg-plate**, tab by tab ([`PlateTab`]):
//! - *plate & transducer*: whether it is a sheet or a cymbal, its material, size, thickness, shape and damping, and how stiff the
//!   springs are that it floats on (they are not drawn); in words how long it rings and how fast it
//!   sways. An insert's transducer: where it shakes the plate, its level and the sound's highpass and
//!   lowpass before it.
//! - *exciters*: one or two, whose notes strike with them and which, where each strikes, and
//!   each one's material, weight and force and how hard it is pushed back down as it bounces; on a cymbal
//!   what one goes on striking on while a gamepad's bumper is held.
//! - *pickups & output*: one or two, what they read, how wide the two are set, and where each is;
//!   level and mix. Its sensors: how many, where each sits, its smoothing and its scale (what
//!   they move is picked under the floating plate, see `app::sensors`).
//!
//! **tg-workshop** is a bench: one part of the contraption at a time ([`Bench`]), every number of it
//! a control; its presets, the toolkit's own and the user's, are the first part, its sensors the
//! last.
//!
//! Every control of a parameter is a bound control. A body's material buttons are shortcuts that
//! set three parameters in one step. A few of the controls are under the floating model too
//! ([`Tangents::con_bar`]), and the sensors' target icons are only there.

use super::pop::{gpa, hz, loss, material_of, material_row};
use super::{First, Tangents, param_fader};
use crate::app::Message;
use crate::app::bind::{BoundEvent, BoundInput, pad_press};
use crate::app::contraption::{Bench, ConMsg, PlateTab, Preset, Seat, Whose, marks, place};
use crate::app::mixer::MixMsg;
use crate::model::theme::CurveColour;
use crate::state::Popup;
use crate::ui::contraption3d;
use crate::ui::controls;
use crate::ui::cymbal_curves::{self, Lane, Moves};
use crate::ui::icons::Icon;
use crate::ui::menu::caption;
use crate::ui::pads;
use crate::ui::part_tabs;
use crate::ui::place_pad::{self, Mark};
use crate::ui::popover::{Align, anchored};
use crate::ui::range::Range;
use crate::ui::theme::{self, Ruled as _, Typeset as _};
use iced::widget::{Column, Row, button, column, container, row, space, stack, text, text_input};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::contraption::presets::PRESETS;
use soundcraft_dsp::plugins::contraption::sway::{READ_NAMES, smoothing};
use soundcraft_dsp::plugins::contraption::{Contraption, Hold, Kind, LIGHTEST, MANUALLY, SENSORS, Way};
use soundcraft_dsp::plugins::plate::{self, CYMBALS, PLATE_ID};
use soundcraft_dsp::plugins::workshop;
use soundcraft_dsp::{ParamInfo, PluginInfo};
use soundcraft_engine::model::TrackId;

/// Between the parts of a long column.
const PART_GAP: f32 = 12.0;
/// A part's few sliders beside its pad, each as wide.
const FADER_W: f32 = 48.0;

/// The model's row.
const MODEL_H: f32 = 92.0;
/// The controls under the floating model: their most width, a label's, between two groups.
const BAR_W: f32 = 560.0;
/// The floating controls' box (for the tests that measure it).
pub(in crate::app) const BAR_ID: &str = "contraption.bar";
const BAR_LABEL_W: f32 = 52.0;
const BAR_GAP: f32 = 18.0;
const AURA_W: f32 = 84.0;

/// A device and where it stands, with the contraption it says just now: what the panel is built from.
struct Desk {
    seat: Seat,
    info: &'static PluginInfo,
    c: Contraption,
}

impl Desk {
    fn param(&self, id: &str) -> Option<&'static ParamInfo> {
        self.info.param(id)
    }
}

fn force(v: f32) -> String {
    match v {
        v if v < 1000.0 => format!("{v:.0} n/m"),
        v if v < 1.0e6 => format!("{:.1} kn/m", v / 1000.0),
        v => format!("{:.1} mn/m", v / 1.0e6),
    }
}

/// The value of a part's parameter (`joint1_stiffness`: a part, its number, what it is) in words.
fn part_words(id: &str, v: f32) -> String {
    let id =
        id.trim_start_matches(|c: char| c.is_ascii_lowercase() && c != '_').trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches('_');
    match id {
        // (Of all there is, from the lightest.)
        "weight" => format!("{:.0}%", 100.0 * (v - LIGHTEST) / (1.0 - LIGHTEST)),
        "stiffness" => force(v),
        "density" => format!("{:.2}", v / 1000.0),
        "loss" | "springs_loss" => loss(v),
        "size" if v >= 100.0 => format!("{:.2} m", v / 100.0),
        "size" => format!("{v:.1} cm"),
        "thickness" => format!("{v:.1} mm"),
        "shape" => format!("{v:.2}:1"),
        "springs" => force(v),
        "level" => format!("{v:+.1} db"),
        "low_cut" | "high_cut" => hz(v),
        // A sensor's: how long its reading takes to follow, and how much it makes of what it reads.
        "smooth" => match smoothing(v) {
            t if t < 0.001 => "none".into(),
            t if t < 1.0 => format!("{:.0} ms", t * 1000.0),
            t => format!("{t:.1} s"),
        },
        "scale" => format!("×{v:.2}"),
        _ => format!("{:.0}%", v * 100.0),
    }
}

/// The sliders of the microphones and of the room, as tg-plate's panels have them: label and parameter.
pub(crate) const MIC_LINES: [(&str, &str); 12] = [
    ("over pickups", "mic_mix"),
    ("level", "mic_level"),
    ("distance", "mic_far"),
    ("around", "mic_turn"),
    ("height", "mic_up"),
    ("turn", "mic_yaw"),
    ("tilt", "mic_pitch"),
    ("roll", "mic_roll"),
    ("apart", "mic_apart"),
    ("left angle", "mic1_angle"),
    ("right angle", "mic2_angle"),
    ("pattern", "mic_pattern"),
];
pub(crate) const ROOM_LINES: [(&str, &str); 3] = [("size", "room_size"), ("reflections", "room_reflections"), ("brightness", "room_tone")];

/// And of the chain on a cymbal.
pub(crate) const CHAIN_LINES: [(&str, &str); 5] =
    [("around", "chain_turn"), ("length", "chain_length"), ("size of links", "chain_links"), ("weight", "chain_weight"), ("looseness", "chain_loose")];

/// `p`'s value in words, as its slider says it.
pub(crate) fn words_of(p: &ParamInfo, v: f32) -> String {
    match p.id {
        "level" | "drive" => format!("{v:+.1} db"),
        "mix" => format!("{v:.0}%"),
        "size" if v >= 100.0 => format!("{:.2} m", v / 100.0),
        "size" => format!("{v:.1} cm"),
        "thickness" => format!("{v:.1} mm"),
        "shape" => format!("{v:.2}:1"),
        "springs" => force(v),
        "low_cut" | "high_cut" => hz(v),
        "air" => format!("{v:.1} /s"),
        "detail" => format!("{v:.0}"),
        "uneven" => format!("{v:.2}%"),
        // A point of a cymbal's shape, its thickness, its offset.
        id if id.len() == 2 && id.starts_with('s') => format!("{v:.1}%"),
        id if id.len() == 2 && id.starts_with('t') => format!("×{v:.2}"),
        id if id.len() == 2 && id.starts_with('o') => format!("{v:+.2}"),
        id if id.starts_with("body") && id.ends_with("_stiffness") => gpa(v),
        // (A chain's weight is no exciter's.)
        "chain_weight" => format!("{:.0}%", v * 100.0),
        // The microphones about it, and the room.
        "mic_far" | "mic_apart" | "room_size" if v < 1.0 => format!("{:.0} cm", v * 100.0),
        "mic_far" | "mic_apart" | "room_size" => format!("{v:.1} m"),
        "mic_turn" | "mic_up" | "mic_yaw" | "mic_pitch" | "mic_roll" | "mic1_angle" | "mic2_angle" | "chain_turn" => format!("{v:.0}°"),
        "mic_pattern" => match (v * 4.0).round() as i32 {
            0 => "omni",
            1 => "wide",
            2 => "cardioid",
            3 => "narrow",
            _ => "figure 8",
        }
        .into(),
        id if id.contains('_') && !["pickup_type"].contains(&id) => part_words(id, v),
        _ => format!("{:.0}%", v * 100.0),
    }
}

fn faint<'a>(words: String) -> Element<'a, Message> {
    text(words).type_size(theme::CAPTION).color(theme::text_faint()).into()
}

fn quiet<'a>(words: &str) -> iced::widget::Text<'a> {
    text(words.to_string()).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)
}

/// A sensor's reading under the floating model: the target icon that aims it (lit while pick
/// mode looks for its target), its name, and where it is now about its rest.
fn reading<'a>(name: &str, v: f32, ink: iced::Color, aiming: bool, press: Message) -> Element<'a, Message> {
    const WIDE: f32 = 30.0;
    let v = v.clamp(0.0, 1.0);
    let (from, far) = (v.min(0.5) * WIDE, ((v - 0.5).abs() * WIDE).max(1.0));
    let fill = move |_: &iced::Theme| container::Style { background: Some(ink.into()), ..container::Style::default() };
    let ground = |_: &iced::Theme| container::Style { background: Some(theme::fade(theme::text(), 0.12).into()), ..container::Style::default() };
    let meter = container(row![space().width(from), container(space()).width(far).height(3).style(fill)]).width(WIDE).height(3).style(ground);
    let glyph = crate::ui::icons::icon(Icon::Target, 12.0, if aiming { theme::accent() } else { theme::text_dim() });
    let words = column![quiet(name).color(if aiming { theme::text() } else { theme::text_dim() }), meter].spacing(2);
    let b = button(row![glyph, words].spacing(4).align_y(Alignment::Center)).padding([2, 5]).style(theme::icon_button(aiming)).on_press(press);
    crate::app::tools::tipped(b, format!("target: click this, then any control the matrix reaches,\nfor the sensor's {name} to move"))
}

/// A control under the floating model, behind its label.
fn bar_line<'a>(label: &str, e: Element<'a, Message>) -> Element<'a, Message> {
    row![quiet(label), e].spacing(7).align_y(Alignment::Center).into()
}

impl Tangents {
    fn desk(&self, seat: Seat) -> Option<Desk> {
        self.con_now(seat).map(|(info, c)| Desk { seat, info, c })
    }

    fn con_line<'a>(&self, label: &str, e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        self.con_line_if(true, label, e)
    }

    /// [`Self::con_line`], its label as a disabled control's unless `on`.
    fn con_line_if<'a>(&self, on: bool, label: &str, e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let ink = if on { theme::text_dim() } else { theme::fade(theme::text_dim(), controls::DISABLED) };
        let label = container(text(label.to_string()).type_size(theme::TEXT_SM).color(ink).wrapping(text::Wrapping::None))
            .width(super::piano::LABEL_W);
        row![label, e.into()].spacing(6).align_y(Alignment::Center).width(Length::Fill).into()
    }

    /// The slider of parameter `id` behind `label`.
    fn con_slider(&self, d: &Desk, label: &str, id: &str) -> Element<'_, Message> {
        let Some(p) = d.param(id) else { return space().into() };
        let v = self.con_value(d.seat, d.info, p.id);
        let range = Range { heads: vec![p.to_normalized(v)], ink: self.channel_color(d.seat.ch), automated: self.con_automated(d.seat, p.id) };
        let (seat, id) = (d.seat, p.id);
        let slider = self.bound_range(vec![self.con_axes(seat, &[id])], None, range, move |_, input| seat.knob(id, input));
        let words = text(words_of(p, v)).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let w = super::piano::VALUE_W + 12.0;
        self.con_line(label, row![slider, container(words).align_right(w)].spacing(6).align_y(Alignment::Center))
    }

    /// A choice parameter's switch behind `label`: on as many lines as its options need.
    fn con_choice(&self, d: &Desk, label: &str, id: &str) -> Element<'_, Message> {
        self.con_line(label, self.con_switch(d, id, self.con_room_for_switch()))
    }

    /// The room a switch has beside its label.
    fn con_room_for_switch(&self) -> f32 {
        pads::inner(self.pane_w()) - super::piano::LABEL_W - 6.0
    }

    /// A choice parameter's switch in `room`.
    fn con_switch(&self, d: &Desk, id: &str, room: f32) -> Element<'_, Message> {
        self.con_switch_if(true, d, id, room)
    }

    /// A choice among `id`'s names drawn by `draw` (its options with what choosing each says,
    /// the one chosen or driven to, the one set while something drives it), bound as
    /// [`Self::con_switch`] is.
    fn con_picked<'a>(
        &'a self,
        d: &Desk,
        id: &str,
        draw: impl Fn(Vec<(&'static str, Message)>, usize, Option<usize>) -> Element<'a, Message> + 'a,
    ) -> Element<'a, Message> {
        let Some(p) = d.param(id) else { return space().into() };
        let (names, own) = (p.choices, self.con_value(d.seat, d.info, p.id).round().max(0.0) as usize);
        let (seat, id) = (d.seat, p.id);
        self.bound_segments(
            self.con_axes(seat, &[id]),
            None,
            move |driven, pick| draw(names.iter().enumerate().map(|(i, n)| (*n, pick(i))).collect(), driven.unwrap_or(own), driven.map(|_| own)),
            move |i| seat.pick(id, i),
        )
    }

    /// [`Self::con_switch`], disabled unless `on`.
    fn con_switch_if(&self, on: bool, d: &Desk, id: &str, room: f32) -> Element<'_, Message> {
        let Some(p) = d.param(id) else { return space().into() };
        let own = self.con_value(d.seat, d.info, p.id).round().max(0.0) as usize;
        let names: Vec<&str> = p.choices.iter().map(|n| controls::short(n)).collect();
        let (seat, id) = (d.seat, p.id);
        self.bound_segments(
            self.con_axes(seat, &[id]),
            None,
            move |driven, pick| {
                let mut col = Column::new().spacing(3);
                let mut at = 0;
                for n in controls::group_rows(&names, 8.0, room) {
                    let shown = at..(at + n).min(names.len());
                    let options = shown.clone().map(|i| (names[i].to_string(), i == driven.unwrap_or(own), on.then(|| pick(i)))).collect();
                    let marks: Vec<controls::Mark> = shown
                        .map(|i| match driven {
                            Some(k) if k == i => controls::Mark::Driven,
                            Some(_) if i == own => controls::Mark::Own,
                            _ => controls::Mark::None,
                        })
                        .collect();
                    col = col.push(controls::group_marked(options, [2.0, 8.0], &marks));
                    at += n;
                }
                col.into()
            },
            move |i| seat.pick(id, i),
        )
    }

    /// The pad of the place whose first parameter is `x`, named `name`; `there`: whether what it
    /// places is there.
    fn con_pad(&self, d: &Desk, name: &str, what: Mark, x: &str, there: bool) -> Element<'_, Message> {
        let Some(ids) = place(x) else { return space().into() };
        let seat = d.seat;
        let axes = self.con_axes(seat, ids);
        let press = pad_press(axes.clone());
        let at = |i: usize| self.moved_or(&press, i, self.con_value(seat, d.info, ids[i]));
        let (x, y) = (at(0), at(1));
        // What else is on the body this is on.
        let all = marks(&d.c, d.info.id == PLATE_ID, d.seat.slot.is_some());
        let body = all.iter().find(|m| m.2 == ids).and_then(|m| m.1.body);
        let others = all.iter().filter(|m| m.2 != ids && body.is_some() && m.1.body == body).map(|m| (m.0, [m.1.x, m.1.y])).collect();
        let pad = place_pad::Pad {
            x,
            y,
            what,
            round: body.is_some_and(|b| d.c.bodies[b].kind == Kind::Cymbal),
            others,
            there,
            ink: self.channel_color(seat.ch),
            automated: ids.iter().any(|id| self.con_automated(seat, id)),
            route: self.pad_glide(&press, (x, y)),
        };
        let values = (format!("{:.0}%", x * 100.0), format!("{:.0}%", y * 100.0));
        let pad = self.bound_pad(axes, None, |on| place_pad::view(pad, on), move |i| seat.pad(ids, i));
        pads::cell(Some(name), pad, values, self.pad_side(false))
    }

    /// `pad` with the upright sliders `ids` (label, parameter) at its right.
    fn con_beside<'a>(&'a self, d: &Desk, pad: Element<'a, Message>, ids: &[(&str, &str)]) -> Element<'a, Message> {
        let mut r = Row::new();
        for (label, id) in ids {
            let Some(p) = d.param(id) else { continue };
            let mut f = param_fader(p, self.con_value(d.seat, d.info, p.id), label);
            f.width = FADER_W;
            f.color = self.channel_color(d.seat.ch);
            f.automated = self.con_automated(d.seat, p.id);
            pads::fit_beside(&mut f, self.pad_side(false));
            let (seat, id) = (d.seat, p.id);
            r = r.push(self.bound_fader(self.con_axes(seat, &[id]), None, f, move |input| seat.knob(id, input)));
        }
        // The faders' tracks beside the pad (its name's line is over it: as `pads::flanked`).
        let r = column![space().height(pads::CAPTION_H + pads::CELL_GAP - crate::ui::fader::PAD), r];
        row![pad, space().width(Length::Fill), r, space().width(Length::Fill)].width(Length::Fill).into()
    }

    /// Whose notes strike it: its own track's, nobody's ("manually": only clicks on the model and the
    /// knocks kept in the events lane), or, an insert, another track's.
    fn con_source(&self, d: &Desk) -> Element<'_, Message> {
        const OWN: &str = "this track's notes";
        let seat = d.seat;
        let own = self.studio.channel_track(seat.ch);
        let v = |id: &str, or: f32| {
            let set = match seat.slot {
                Some(slot) => self.studio.fx_param(seat.ch, slot, id),
                None => own.and_then(|t| self.studio.param_of(t, id)),
            };
            set.unwrap_or(or)
        };
        let (source, note) = (v("source", 0.0), v("note", -1.0));
        let popup = seat.slot.map_or(Popup::StruckBy(seat.ch), |slot| Popup::DuckSource(seat.ch, slot));
        let open = self.view.popup == Some(popup);
        let words = match source {
            MANUALLY => "manually".to_string(),
            s if s < 0.5 => OWN.to_string(),
            _ => self.studio.duck_source_text(source, note),
        };
        let gone = words == "source gone";
        let pick = button(controls::with_caret(
            text(words).type_size(theme::TEXT_SM).color(if gone { theme::text_dim() } else { theme::text() }).wrapping(text::Wrapping::None),
            open,
        ))
        .padding([3, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(popup));
        let first = First { none: OWN, manually: Some(Message::Contraption(ConMsg::Manually(seat))), tracks: seat.slot.is_some() };
        let menu = open.then(|| self.source_menu(seat.ch, source, note, first, move |to| Message::Contraption(ConMsg::Source(seat, to))));
        self.con_line("struck by", anchored(pick, menu, Align::Start, Message::Dismiss))
    }

    /// The tracks of looped knocks that strike it besides (see `crate::knocks`), each a way to its
    /// track; nothing while there are none.
    fn con_knocks(&self, d: &Desk) -> Option<Element<'_, Message>> {
        let own = self.studio.channel_track(d.seat.ch)?;
        let tracks = self.studio.knock_tracks((own, d.seat.slot));
        if tracks.is_empty() {
            return None;
        }
        let to = |t: TrackId| {
            let ch = self.channel_of_track(t)?;
            let name = text(self.channel_name(ch)).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None);
            let b = button(name).padding([3, 6]).style(theme::trigger(false)).on_press(Message::Mix(MixMsg::Tab(ch)));
            Some(crate::ui::audio_header::tip(b.into(), "its notes are knocks on this: show the track"))
        };
        let list = Row::with_children(tracks.into_iter().filter_map(to)).spacing(4);
        Some(self.con_line("knocks", list.wrap()))
    }

    /// Which exciters the notes strike: disabled while none do (a click says itself what it strikes).
    fn con_notes(&self, d: &Desk) -> Element<'_, Message> {
        let on = !self.con_manually(d.seat);
        self.con_line_if(on, "notes strike", self.con_switch_if(on, d, "notes", self.con_room_for_switch()))
    }

    /// Whether notes sound the plate as it is or each a copy of it in tune: disabled as [`Self::con_notes`].
    fn con_pitch(&self, d: &Desk) -> Element<'_, Message> {
        let on = !self.con_manually(d.seat);
        let line = self.con_line_if(on, "pitch", self.con_switch_if(on, d, "pitch", self.con_room_for_switch()));
        let value = |id: &'static str| self.con_value(d.seat, d.info, id);
        if on && value("pitch") >= 0.5 && value("notes") == crate::app::contraption::BY_PLACE {
            return column![line, faint("a tuned note has no place: it strikes both".into())].spacing(3).into();
        }
        line
    }

    /// The model's row: over a wire drawing of it while it floats (a press hides it), over a small
    /// picture of it while it does not (a press shows it).
    fn con_model(&self, d: &Desk) -> Element<'_, Message> {
        let (seat, plate) = (d.seat, d.info.id == PLATE_ID);
        let out = self.con_is_out(seat);
        let handles = Self::con_handles(&d.c, plate, seat.slot.is_some());
        let picture = if out {
            contraption3d::wire(d.c, handles, theme::fade(theme::text(), 0.30))
        } else {
            let track = self.studio.channel_track(seat.ch).map_or(0, |t| t.0);
            contraption3d::still(contraption3d::Still {
                contraption: d.c,
                springs: !plate,
                body: self.channel_color(seat.ch),
                inlay: theme::curve_ink(CurveColour::Pink),
                dark: theme::is_dark(),
                handles,
                // (Unlike any other's, and never 0: the floating one's.)
                key: (track << 9) | (seat.slot.map_or(0, |s| s as u64 + 1) << 1) | 1,
            })
        };
        let words = if out { "hide model" } else { "show model" };
        let words = text(words).type_size(theme::TEXT_SM).color(if out { theme::text() } else { theme::text_dim() }).wrapping(text::Wrapping::None);
        let words = container(words).padding([6, 10]).align_bottom(Length::Fill);
        let inside = stack![container(picture).padding(1), words].width(Length::Fill).height(Length::Fill);
        button(inside)
            .padding(0)
            .width(Length::Fill)
            .height(MODEL_H)
            .style(theme::picture_button(out))
            .on_press(Message::Contraption(ConMsg::PopOut(seat)))
            .into()
    }

    /// The controls under the floating model: what it is made of, how many pickups and exciters
    /// it has, what the exciters' heads are, its sensors and what they move, and the aura.
    pub(in crate::app) fn con_bar(&self, seat: Seat, room: [f32; 4]) -> Element<'_, Message> {
        use crate::ui::plate_bar;
        let Some(d) = self.desk(seat) else { return space().into() };
        let plate = d.info.id == PLATE_ID;
        let inner = (self.window_width() - room[0] - room[2] - 40.0).clamp(300.0, BAR_W);
        let close = button(text("×").type_size(theme::TEXT_SM).color(theme::text_dim()))
            .padding([0, 7])
            .style(theme::menu_item(false))
            .on_press(Message::Contraption(ConMsg::Close));
        let hint = if plate { crate::app::contraption::how(&d.c) } else { "knock or pull · drag · scroll" };
        // (tg-plate's gamepad icon, here too: the panel may be folded away.)
        let pad = self.pad_icon(seat.ch, seat.slot.unwrap_or(crate::app::pad_map::INST_SLOT));
        // (What the pointer does on the model: said by a small mark, not a line of its own.)
        let how = crate::ui::audio_header::tip(container(quiet("?")).padding([0, 4]).into(), hint);
        let mut ends = Row::new().spacing(6).align_y(Alignment::Center);
        if let Some(snap) = self.con_snap(seat) {
            ends = ends.push(snap);
        }
        let aura = iced::widget::slider(0.0..=1.0, self.contraption.aura, |v| Message::Contraption(ConMsg::Aura(v)))
            .step(0.01_f32)
            .width(AURA_W)
            .on_release(Message::Contraption(ConMsg::AuraDone))
            .style(theme::thin_slider);
        let round = match self.contraption.whose {
            Whose::Room => "how far the room round it is dimmed",
            Whose::Page => "how far the page round it is dimmed",
            Whose::Project | Whose::Arrangement => "how far the arrangement round it is dimmed",
        };
        let aura = crate::ui::audio_header::tip(aura.into(), round);
        let on = self.contraption.animate;
        let notes = crate::ui::controls::toggle("animate notes", on, Some(Message::Contraption(ConMsg::Animate(!on))));
        let notes = crate::ui::audio_header::tip(notes, "whether the notes that strike it move the exciters here");
        let calm = self.contraption.calm;
        let calm = crate::ui::controls::toggle("reduce motion", calm, Some(Message::Contraption(ConMsg::Calm(!calm))));
        let calm = crate::ui::audio_header::tip(calm, "the plate is shown moving less; it sounds the same");
        let mut last = Row::new().spacing(if plate { 12.0 } else { BAR_GAP }).align_y(Alignment::Center);
        if plate {
            last = last.push(bar_line("body", self.con_switch(&d, "body", 120.0)));
            last = last.push(bar_line("pickups", self.con_switch(&d, "pickups", 120.0)));
            last = last.push(bar_line("mics", self.con_switch(&d, "mics", 120.0)));
            if d.c.bodies[0].kind == Kind::Cymbal {
                last = last.push(bar_line("chain", self.con_switch(&d, "chain", 120.0)));
            }
        }
        let last = last.push(bar_line("aura", aura)).push(notes).push(calm);
        let id = iced::advanced::widget::Id::new(BAR_ID);
        let sensors = self.con_sensors(&d);
        if !plate {
            // The workshop's bodies and heads keep their word switches.
            let switch = |id: &str| self.con_switch(&d, id, inner - BAR_LABEL_W);
            let mut col = Column::new().spacing(6);
            for (i, _) in d.c.bodies.iter().enumerate().filter(|(_, b)| b.kind != Kind::None) {
                col = col.push(bar_line(&format!("body {}", i + 1), self.bench_materials(&d, i, inner - BAR_LABEL_W)));
            }
            for ((name, id), _) in [("exciter 1", "exciter1_material"), ("exciter 2", "exciter2_material")]
                .into_iter()
                .zip(&d.c.exciters)
                .filter(|(_, e)| e.way != Way::None)
            {
                col = col.push(bar_line(name, switch(id)));
            }
            let ends = ends.push(how).push(pad).push(close);
            let last = row![container(last.wrap().vertical_spacing(6)).width(Length::Fill), ends].spacing(10).align_y(Alignment::End);
            return container(col.push(sensors).push(last)).id(id).width(inner + 24.0).padding([8, 12]).style(plate_bar::plain).into();
        }
        // What the plate is made of, standing over the bar's edge; then its exciters, each with
        // its switch and its head's materials.
        let name = if d.c.bodies[0].kind == Kind::Cymbal { "cymbal" } else { "plate" };
        let top = self.con_picked(&d, "material", move |options, chosen, own| plate_bar::tiles(name, options, chosen, own));
        // (The close at the bar's top right, beside the previews; the pointer's hint and the
        // gamepad at the end of the last line.)
        let top = iced::widget::stack![top, container(close).align_right(Length::Fill).padding([3, 4])];
        let last = last.push(ends.push(how).push(pad)).wrap().vertical_spacing(4);
        let two = d.c.exciters.get(1).is_some_and(|e| e.way != Way::None);
        let mut heads = Row::new().spacing(BAR_GAP).align_y(Alignment::Center);
        for (e, (name, id), there) in [(0, ("exciter 1", "exciter1_material"), true), (1, ("exciter 2", "exciter2_material"), two)] {
            // (The first is always there; the second is the plate's "exciters: 2".)
            let on = if e == 0 {
                crate::ui::controls::toggle("on", true, None)
            } else {
                self.con_picked(&d, "exciters", |options, chosen, _| {
                    let other = options.get(usize::from(chosen == 0)).map(|o| o.1.clone());
                    crate::ui::controls::toggle("on", chosen > 0, other)
                })
            };
            let balls = self.con_picked(&d, id, move |options, chosen, own| plate_bar::balls(options, chosen, own, there));
            heads = heads.push(plate_bar::exciter(name, on, balls));
        }
        let rest = Column::new().spacing(4).push(heads.wrap().vertical_spacing(4)).push(sensors).push(last);
        container(plate_bar::frame(top.into(), rest.into(), inner + 24.0)).id(id).into()
    }

    /// The sensors under the floating model: each with its switch and, while it is on, its three
    /// readings, each a target icon that aims it (see `sensors`); under them what the readings
    /// move, a chip each (a click: its row in the matrix; its ×: the row removed).
    fn con_sensors(&self, d: &Desk) -> Element<'_, Message> {
        use crate::app::context::CtxMsg;
        use crate::app::matrix_window::MatrixMsg;
        let seat = d.seat;
        let plate = d.info.id == PLATE_ID;
        let read = self.studio.channel_track(seat.ch).and_then(|t| self.con_sounds(t, seat));
        let ink = self.channel_color(seat.ch);
        let mut line = Row::new().spacing(BAR_GAP).align_y(Alignment::Center);
        let mut chips: Vec<Element<'_, Message>> = Vec::new();
        for n in 0..SENSORS {
            // (tg-plate has them by their number, "sensors: two"; the workshop each by the body it is on.)
            let on = if plate {
                self.con_picked(d, "sensors", move |options, chosen, _| {
                    let other = options.get(if chosen > n { n } else { n + 1 }).map(|o| o.1.clone());
                    controls::toggle("on", chosen > n, other)
                })
            } else {
                self.con_picked(d, ["sensor1_on", "sensor2_on"][n], |options, chosen, _| {
                    let other = options.get(usize::from(chosen == 0)).map(|o| o.1.clone());
                    controls::toggle("on", chosen > 0, other)
                })
            };
            let head = Column::new().spacing(3).push(quiet(&format!("sensor {}", n + 1))).push(on);
            let mut group = Row::new().spacing(5).align_y(Alignment::Center).push(head);
            if d.c.there(&d.c.sensors[n].at) {
                for (k, name) in READ_NAMES.iter().enumerate() {
                    let aiming = self.sensor_control(seat, n, k).is_some_and(|c| self.sensor_aimed() == Some(&c));
                    let v = read.map_or(0.5, |r| r.sensors[n][k]);
                    group = group.push(reading(name, v, ink, aiming, Message::Contraption(ConMsg::SensorAim(seat, n, k))));
                }
            }
            line = line.push(group);
            for (r, k) in self.sensor_rows(seat, n) {
                let Some(first) = r.targets.first() else { continue };
                let label = self.target_label(&first.target);
                let more = if r.targets.len() > 1 { format!(" +{}", r.targets.len() - 1) } else { String::new() };
                let said = format!("{} {} → {}{more}", n + 1, READ_NAMES.get(k).copied().unwrap_or(""), label.rsplit(" · ").next().unwrap_or(""));
                let dim = !r.enabled || self.source_status(&r.source).is_some() || self.target_status(&first.target).is_some();
                let word = text(said).type_size(theme::CAPTION).color(if dim { theme::text_faint() } else { theme::text() }).wrapping(text::Wrapping::None);
                let open = button(word).padding([1, 5]).style(theme::menu_item(false)).on_press(Message::Ctx(CtxMsg::ShowRow(r.id)));
                let drop = button(text("×").type_size(theme::CAPTION).color(theme::text_dim()))
                    .padding([1, 4])
                    .style(theme::menu_item(false))
                    .on_press(Message::Matrix(MatrixMsg::Remove(r.id)));
                let about = format!("sensor {} · {} moves {label}\nclick: its row in the matrix (range, depth, gain) · ×: remove it", n + 1, READ_NAMES.get(k).copied().unwrap_or(""));
                chips.push(crate::app::tools::tipped(row![open, drop].align_y(Alignment::Center), about));
            }
        }
        let mut col = Column::new().spacing(4).push(line.wrap().vertical_spacing(4));
        if !chips.is_empty() {
            let moves = Row::with_children(chips).spacing(4).align_y(Alignment::Center);
            col = col.push(row![quiet("moves"), moves.wrap().vertical_spacing(2)].spacing(7).align_y(Alignment::Center));
        }
        col.into()
    }

    /// tg-plate's snap back switch, while a gamepad plays it or is waited for (see `plate_pad`).
    fn con_snap(&self, seat: Seat) -> Option<Element<'_, Message>> {
        let slot = seat.slot.unwrap_or(crate::app::pad_map::INST_SLOT);
        let device = self.pad_device(seat.ch, slot).filter(|d| d.armed)?;
        let press = Message::PadMap(crate::app::pad_map::PadMapMsg::Spring(seat.ch, slot));
        let switch = controls::toggle("snap back", device.snap, Some(press));
        let why = if self.plate_pad_round(seat) {
            "gamepad: let go, the sticks bring the exciters back\nto where they were"
        } else {
            "gamepad: let go, the sticks and l2 r2 bring the exciters\nand the size back to where they were (or touchpad press)"
        };
        Some(crate::ui::audio_header::tip(switch, why))
    }

    /// The panel of the device at `seat`.
    pub(in crate::app) fn contraption(&self, seat: Seat) -> Element<'_, Message> {
        let Some(d) = self.desk(seat) else { return space().into() };
        let body = if d.info.id == PLATE_ID { self.plate(&d) } else { self.workshop(&d) };
        column![self.con_model(&d), body].spacing(PART_GAP).into()
    }

    // ---- tg-plate -------------------------------------------------------------------------

    fn plate(&self, d: &Desk) -> Element<'_, Message> {
        let insert = d.seat.slot.is_some();
        let now = self.contraption.tab;
        let names = PlateTab::ALL.map(|t| t.name(insert));
        let at = PlateTab::ALL.iter().position(|t| *t == now).unwrap_or(0);
        let tabs = part_tabs::view(&names, at, |i| Message::Contraption(ConMsg::Tab(PlateTab::ALL.get(i).copied().unwrap_or_default())));
        let body = match now {
            PlateTab::Sheet => {
                let mut col = Column::new().spacing(PART_GAP).push(self.plate_sheet(d));
                if insert {
                    col = col.push(column![caption("transducer"), self.plate_transducer(d)].spacing(6));
                }
                col.into()
            }
            PlateTab::Exciters => self.plate_exciters(d),
            PlateTab::Pickups => {
                let col = Column::new().spacing(theme::ITEM_GAP).push(self.con_slider(d, "level", "level"));
                let out = if insert { col.push(self.con_slider(d, "mix", "mix")) } else { col };
                let sensors = column![caption("sensors"), self.plate_sensors(d)].spacing(6);
                let part = column![self.plate_pickups(d), column![caption("mics"), self.plate_lines(d, Some("mics"), &MIC_LINES)].spacing(6)];
                let room = d.c.mics.on.then(|| column![caption("room"), self.plate_lines(d, None, &ROOM_LINES)].spacing(6));
                part.push(room).push(column![caption("output"), out].spacing(6)).push(sensors).spacing(PART_GAP).into()
            }
        };
        column![tabs, body].spacing(PART_GAP).into()
    }

    fn plate_sheet(&self, d: &Desk) -> Element<'_, Message> {
        let col = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, "body", "body"));
        let lines = [("size", "size"), ("thickness", "thickness"), ("shape", "shape"), ("damping", "damping"), ("springs", "springs")];
        // (A cymbal is round: it has no length over its width.)
        let of_round = [("size", "size"), ("thickness", "thickness"), ("hammering", "uneven"), ("damping", "damping"), ("springs", "springs")];
        let round = d.c.bodies[0].kind == Kind::Cymbal;
        let col = if round { col.push(self.cymbal(d)) } else { col.push(self.con_choice(d, "material", "material")) };
        let col = if round { of_round } else { lines }.into_iter().fold(col, |col, (label, id)| col.push(self.con_slider(d, label, id)));
        let v = |id: &str| self.con_value(d.seat, d.info, id);
        let rings = plate::rings_for(d.c.bodies[0].stuff.loss, v("damping"), 500.0);
        let sways = d.c.bodies[0].sways_at();
        let col = col.push(faint(format!("rings {rings:.1} s at 500 hz · sways at {}", hz(sways))));
        // (A third of the sheet's modes for a third of the work: see the device.)
        let col = col.push(self.con_choice(d, "eco", "eco"));
        if round { column![col, column![caption("chain"), self.plate_chain(d)].spacing(6)].spacing(PART_GAP).into() } else { col.into() }
    }

    /// The chain on a cymbal: whether there is one, and how it is hung.
    fn plate_chain(&self, d: &Desk) -> Element<'_, Message> {
        let col = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, "sizzle", "chain"));
        let lines = if d.c.chain.on { &CHAIN_LINES[..] } else { &[] };
        lines.iter().fold(col, |col, (label, id)| col.push(self.con_slider(d, label, id))).into()
    }

    /// What a cymbal is made like: one of the presets to begin with, its form in three lanes, and its two alloys
    /// with how much of each there is.
    fn cymbal(&self, d: &Desk) -> Element<'_, Message> {
        let seat = d.seat;
        let v = |id: &str| self.con_value(seat, d.info, id);
        let like = CYMBALS.iter().position(|c| c.is(v));
        let presets = |label: &str, real: bool| {
            let those = CYMBALS.iter().enumerate().filter(|(_, c)| c.real == real);
            let names = those.map(|(i, c)| (c.name.to_string(), like == Some(i), Some(Message::Contraption(ConMsg::Cymbal(seat, i))))).collect();
            self.con_line(label, controls::group_padded(names, [2.0, 5.0]))
        };
        let b = &d.c.bodies[0];
        let name = |id: &str| d.param(id).and_then(|p| p.choices.get(v(id).round().max(0.0) as usize)).copied().unwrap_or("");
        let look = cymbal_curves::Look {
            formed: b.formed,
            thin: cymbal_curves::drawn(b.thickness, b.size),
            millimetres: b.thickness,
            metal: cymbal_curves::molten(name("material"), name("material2"), v("blend")),
            ink: self.channel_color(seat.ch),
            automated: [Lane::Shape, Lane::Thick, Lane::Offset].map(|lane| {
                std::array::from_fn(|i| match cymbal_curves::moves((lane, i)) {
                    Moves::Both(ids) => ids.iter().any(|id| self.con_automated(seat, id)),
                    Moves::Up(id) => self.con_automated(seat, id),
                })
            }),
        };
        let lanes = self.pickable(cymbal_curves::view(look, pads::inner(self.pane_w()), move |point, input| {
            let (axes, input, apply) = match cymbal_curves::moves(point) {
                Moves::Both(ids) => (self.con_axes(seat, ids), BoundInput::Xy(input), seat.pad(ids, input)),
                Moves::Up(id) => {
                    let input = cymbal_curves::upright(input);
                    (self.con_axes(seat, &[id]), BoundInput::Knob(input), seat.knob(id, input))
                }
            };
            Message::Bound(Box::new(BoundEvent { axes, input, host: None, apply: Some(Box::new(apply)) }))
        }));
        let blend = self.con_slider(d, "blend", "blend");
        let first = self.con_picked(d, "material", |options, chosen, own| cymbal_curves::boxes(options, chosen, own, false));
        let second = self.con_picked(d, "material2", |options, chosen, own| cymbal_curves::boxes(options, chosen, own, true));
        let alloys = column![caption("two alloys"), blend, row![first, second].spacing(12)].spacing(6);
        let begin = column![presets("realistic", true), presets("experimental", false)].spacing(theme::ITEM_GAP);
        column![begin, lanes, alloys].spacing(PART_GAP).into()
    }

    fn plate_transducer(&self, d: &Desk) -> Element<'_, Message> {
        let pad = self.con_pad(d, "place", Mark::Transducer, "shake_x", true);
        self.con_beside(d, pad, &[("level", "drive"), ("highpass", "low_cut"), ("lowpass", "high_cut")])
    }

    fn plate_pickups(&self, d: &Desk) -> Element<'_, Message> {
        let two = d.c.there(&d.c.pickups[1].at);
        let first = self.con_pad(d, if two { "left" } else { "place" }, Mark::Pickup, "pickup1_x", true);
        Column::new()
            .spacing(theme::ITEM_GAP)
            .push(self.con_choice(d, "how many", "pickups"))
            .push(self.con_choice(d, "they read", "pickup_type"))
            .push(self.con_slider(d, "width", "width"))
            .push(pads::pair(first, self.con_pad(d, "right", Mark::Pickup, "pickup2_x", two)))
            .into()
    }

    /// The microphones' sliders or the room's, under the `switch` that has them there at all.
    fn plate_lines(&self, d: &Desk, switch: Option<&str>, lines: &[(&str, &'static str)]) -> Element<'_, Message> {
        let col = Column::new().spacing(theme::ITEM_GAP).push(switch.map(|id| self.con_choice(d, "stereo pair", id)));
        let lines = if d.c.mics.on { lines } else { &[] };
        lines.iter().fold(col, |col, (label, id)| col.push(self.con_slider(d, label, id))).into()
    }

    /// tg-plate's sensors: how many, where each sits, and each one's smoothing and scale.
    fn plate_sensors(&self, d: &Desk) -> Element<'_, Message> {
        let there = [0, 1].map(|n| d.c.there(&d.c.sensors[n].at));
        let mut col = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, "how many", "sensors"));
        let first = self.con_pad(d, "sensor 1", Mark::Sensor(0), "sensor1_x", there[0]);
        col = col.push(pads::pair(first, self.con_pad(d, "sensor 2", Mark::Sensor(1), "sensor2_x", there[1])));
        for (name, ids) in [("sensor 1", ["sensor1_smooth", "sensor1_scale"]), ("sensor 2", ["sensor2_smooth", "sensor2_scale"])].into_iter().zip(there).filter(|(_, on)| *on).map(|(s, _)| s) {
            if there[1] {
                col = col.push(caption(name));
            }
            col = col.push(self.con_slider(d, "smoothing", ids[0])).push(self.con_slider(d, "scale", ids[1]));
        }
        col.push(faint("each reads its height and its two tilts as the plate sways · what they move: the target icons under the floating plate".into())).into()
    }

    fn plate_exciters(&self, d: &Desk) -> Element<'_, Message> {
        let two = d.c.exciters[1].way != Way::None;
        let mut col = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, "how many", "exciters"));
        col = col.push(self.con_source(d)).push(self.con_notes(d)).push(self.con_pitch(d));
        if let Some(knocks) = self.con_knocks(d) {
            col = col.push(knocks);
        }
        let first = self.con_pad(d, "exciter 1", Mark::Exciter, "exciter1_x", true);
        col = col.push(pads::pair(first, self.con_pad(d, "exciter 2", Mark::Exciter, "exciter2_x", two)));
        for (name, ids) in [
            ("exciter 1", ["exciter1_material", "exciter1_weight", "exciter1_force", "exciter1_rebound"]),
            ("exciter 2", ["exciter2_material", "exciter2_weight", "exciter2_force", "exciter2_rebound"]),
        ] {
            if name.ends_with('2') && !two {
                break;
            }
            if two {
                col = col.push(caption(name));
            }
            col =
                col.push(self.con_choice(d, "material", ids[0])).push(self.con_slider(d, "weight", ids[1])).push(self.con_slider(d, "force", ids[2]));
            col = col.push(self.con_slider(d, "rebound", ids[3]));
        }
        if d.c.bodies[0].kind == Kind::Cymbal {
            col = col.push(self.con_choice(d, "held", "pulse")).push(self.con_choice(d, "roll", "roll"));
        }
        if let Some(snap) = self.con_snap(d.seat) {
            col = col.push(snap);
        }
        col.into()
    }

    // ---- tg-workshop ----------------------------------------------------------------------

    /// tg-workshop's bench.
    fn workshop(&self, d: &Desk) -> Element<'_, Message> {
        let now = self.contraption.bench;
        let names = Bench::ALL.map(Bench::name);
        let mut parts = Column::new().spacing(3);
        let mut at = 0;
        for n in controls::group_rows(&names, 8.0, pads::inner(self.pane_w())) {
            let options = Bench::ALL[at..(at + n).min(Bench::ALL.len())]
                .iter()
                .map(|b| (b.name().to_string(), *b == now, Some(Message::Contraption(ConMsg::Bench(*b)))))
                .collect();
            parts = parts.push(controls::group_marked(options, [2.0, 8.0], &[]));
            at += n;
        }
        let body = match now {
            Bench::Presets => self.bench_presets(d),
            Bench::Bodies => self.bench_bodies(d),
            Bench::Joints => self.bench_joints(d),
            Bench::Dampers => self.bench_dampers(d),
            Bench::Exciters => self.bench_exciters(d),
            Bench::Sound => self.bench_sound(d),
            Bench::Sensors => self.bench_sensors(d),
        };
        column![parts, body].spacing(PART_GAP).into()
    }

    /// The presets: the toolkit's, the user's (each with its delete), and the field to keep this
    /// one under a name.
    fn bench_presets(&self, d: &Desk) -> Element<'_, Message> {
        let seat = d.seat;
        let entry = |name: &str, about: &str, on: bool, preset: Preset| {
            let words = row![
                text(name.to_string()).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None),
                container(text(about.to_string()).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None))
                    .width(Length::Fill)
                    .clip(true),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            button(words).padding([3, 8]).width(Length::Fill).style(theme::menu_item(on)).on_press(Message::Contraption(ConMsg::Load(seat, preset)))
        };
        let mut col = Column::new().spacing(1).push(caption("made already"));
        for (i, p) in PRESETS.iter().enumerate() {
            col = col.push(entry(p.name, p.about, p.contraption == d.c, Preset::Own(i)));
        }
        col = col.push(space().height(8)).push(caption("your own"));
        if self.contraption.mine.is_empty() {
            col = col.push(container(faint("none yet: name this one below to keep it".into())).padding([3, 8]));
        }
        for s in &self.contraption.mine {
            let on = workshop::of(|id| s.values.iter().find(|v| v.0 == id).map(|v| v.1)) == d.c;
            let delete = crate::ui::menu::icon_button(Icon::Close, 11.0, Some(Message::Contraption(ConMsg::Delete(s.name.clone()))), false);
            let delete = crate::ui::audio_header::tip(delete, "delete this contraption");
            col = col.push(row![entry(&s.name, "", on, Preset::Mine(s.name.clone())), delete].spacing(4).align_y(Alignment::Center));
        }
        let name = &self.contraption.name;
        let clean = crate::contraptions::tidy(name);
        let taken = clean.as_ref().is_some_and(|n| self.contraption.mine.iter().any(|s| s.name == *n));
        let save = clean.is_some().then_some(Message::Contraption(ConMsg::Save(seat)));
        let field = text_input("name", name)
            .on_input(|t| Message::Contraption(ConMsg::Name(t)))
            .on_submit_maybe(save.clone())
            .ruled(theme::TEXT_SM, [3.0, 6.0])
            .width(Length::Fill);
        col.push(space().height(4))
            .push(
                row![field, controls::action_sm(if taken { "overwrite" } else { "save" }, save, theme::CAPTION)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            )
            .into()
    }

    /// The materials of body `i`, in `room`: one press sets its stiffness, density and loss.
    fn bench_materials(&self, d: &Desk, i: usize, room: f32) -> Element<'_, Message> {
        let s = d.c.bodies[i].stuff;
        material_row(material_of(s.stiffness, s.density, s.loss), room, |k| Message::Contraption(ConMsg::Material(d.seat, i, k)))
    }

    fn bench_bodies(&self, d: &Desk) -> Element<'_, Message> {
        let mut col = Column::new().spacing(PART_GAP);
        for (i, b) in d.c.bodies.iter().enumerate() {
            let id = |what: &str| format!("body{}{what}", i + 1);
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, &format!("body {}", i + 1), &id("")));
            if b.kind != Kind::None {
                let round = b.kind == Kind::Cymbal;
                part = part.push(self.bench_materials(d, i, pads::inner(self.pane_w())));
                let own =
                    [("stiffness", "_stiffness"), ("density g/cm³", "_density"), ("loss", "_loss"), ("size", "_size"), ("thickness", "_thickness")];
                let held = [("shape", "_shape"), ("springs", "_springs"), ("spring loss", "_springs_loss"), ("springs inset", "_springs_place")];
                for (label, what) in own.into_iter().chain(held.into_iter().filter(|(_, what)| b.kind.lies() && !(round && ["_shape", "_springs_place"].contains(what)))) {
                    part = part.push(self.con_slider(d, label, &id(what)));
                }
            }
            col = col.push(part);
        }
        col.push(self.con_choice(d, "notes tune", "tuned")).push(self.con_slider(d, "release", "release")).into()
    }

    fn bench_joints(&self, d: &Desk) -> Element<'_, Message> {
        let mut col = Column::new().spacing(PART_GAP);
        for (i, j) in d.c.joints.iter().enumerate() {
            let id = |what: &str| format!("joint{}{what}", i + 1);
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, &format!("joint {}", i + 1), &id("")));
            if j.hold != Hold::None {
                part = part.push(self.con_choice(d, "holds body", &id("_from"))).push(self.con_choice(d, "to body", &id("_to")));
                let [from, to] = [(&j.from, "_from_x", "from"), (&j.to, "_to_x", "to")]
                    .map(|(at, x, name)| self.con_pad(d, name, Mark::Joint, &id(x), d.c.there(at)));
                part = part.push(pads::pair(from, to));
                if j.hold == Hold::Spring {
                    part = part.push(self.con_slider(d, "stiffness", &id("_stiffness"))).push(self.con_slider(d, "loss", &id("_loss")));
                }
                if d.c.holds(i) == Hold::None {
                    part = part.push(faint(
                        if j.hold == Hold::Stand { "holds nothing: a stick stands on a plate or a bar" } else { "holds nothing: a body is missing" }
                            .into(),
                    ));
                }
            }
            col = col.push(part);
        }
        col.into()
    }

    fn bench_dampers(&self, d: &Desk) -> Element<'_, Message> {
        let mut col = Column::new().spacing(PART_GAP);
        for (i, damper) in d.c.dampers.iter().enumerate() {
            let id = |what: &str| format!("damper{}{what}", i + 1);
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, &format!("damper {}", i + 1), &id("_on")));
            if damper.at.body.is_some() {
                let pad = self.con_pad(d, "place", Mark::Damper, &id("_x"), d.c.there(&damper.at));
                part = part.push(self.con_beside(d, pad, &[("amount", &id("_amount")), ("width", &id("_width"))]));
            }
            col = col.push(part);
        }
        col.push(self.con_slider(d, "air", "air")).into()
    }

    fn bench_exciters(&self, d: &Desk) -> Element<'_, Message> {
        let mut col = Column::new().spacing(PART_GAP);
        for (i, e) in d.c.exciters.iter().enumerate() {
            let id = |what: &str| format!("exciter{}{what}", i + 1);
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, &format!("exciter {}", i + 1), &id("")));
            if e.way != Way::None {
                let pad = self.con_pad(d, "place", Mark::Exciter, &id("_x"), d.c.there(&e.at));
                part = part
                    .push(self.con_choice(d, "on body", &id("_on")))
                    .push(self.con_choice(d, "material", &id("_material")))
                    .push(self.con_beside(d, pad, &[("weight", &id("_weight")), ("force", &id("_force")), ("rebound", &id("_rebound"))]));
            }
            col = col.push(part);
        }
        let mut last = Column::new().spacing(theme::ITEM_GAP).push(self.con_source(d)).push(self.con_notes(d));
        if let Some(knocks) = self.con_knocks(d) {
            last = last.push(knocks);
        }
        col.push(last).into()
    }

    /// The sensors: which body each sits on and where, its smoothing and its scale.
    fn bench_sensors(&self, d: &Desk) -> Element<'_, Message> {
        let mut col = Column::new().spacing(PART_GAP);
        for (i, sensor) in d.c.sensors.iter().enumerate() {
            let id = |what: &str| format!("sensor{}{what}", i + 1);
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, &format!("sensor {}", i + 1), &id("_on")));
            if sensor.at.body.is_some() {
                let pad = self.con_pad(d, "place", Mark::Sensor(i as u8), &id("_x"), d.c.there(&sensor.at));
                part = part.push(self.con_beside(d, pad, &[("smoothing", &id("_smooth")), ("scale", &id("_scale"))]));
            }
            col = col.push(part);
        }
        col.push(faint("each reads its height and its two tilts as its body sways · what they move: the target icons under the floating model".into())).into()
    }

    fn bench_sound(&self, d: &Desk) -> Element<'_, Message> {
        let insert = d.seat.slot.is_some();
        let mut col = Column::new().spacing(PART_GAP);
        if insert {
            let at = &d.c.transducer.at;
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, "transducer", "transducer_on"));
            if at.body.is_some() {
                let pad = self.con_pad(d, "place", Mark::Transducer, "transducer_x", d.c.there(at));
                part = part.push(self.con_beside(
                    d,
                    pad,
                    &[("level", "transducer_level"), ("highpass", "transducer_low_cut"), ("lowpass", "transducer_high_cut")],
                ));
            }
            col = col.push(part);
        }
        let mut part = Column::new().spacing(theme::ITEM_GAP);
        for (i, name) in [(1, "pickup 1"), (2, "pickup 2")] {
            part = part
                .push(self.con_choice(d, name, &format!("pickup{i}_on")))
                .push(self.con_choice(d, "it reads", &format!("pickup{i}_type")))
                .push(self.con_slider(d, "level", &format!("pickup{i}_level")));
        }
        let [a, b] = [("left", "pickup1_x", 0), ("right", "pickup2_x", 1)]
            .map(|(name, x, i)| self.con_pad(d, name, Mark::Pickup, x, d.c.there(&d.c.pickups[i].at)));
        col = col.push(part.push(pads::pair(a, b)).push(self.con_slider(d, "width", "width")));
        let mut last = Column::new().spacing(theme::ITEM_GAP).push(self.con_slider(d, "detail", "detail")).push(self.con_slider(d, "level", "level"));
        if insert {
            last = last.push(self.con_slider(d, "mix", "mix"));
        }
        col.push(last).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_dsp::plugins::plate::PLATE_INFO;
    use soundcraft_dsp::plugins::workshop::WORKSHOP_INFO;

    #[test]
    fn values_are_said_in_their_own_units() {
        let say = |info: &'static PluginInfo, id: &str, v: f32| words_of(info.param(id).unwrap(), v);
        assert_eq!(say(&PLATE_INFO, "springs", 400.0), "400 n/m");
        assert_eq!(say(&PLATE_INFO, "size", 150.0), "1.50 m");
        assert_eq!(say(&PLATE_INFO, "exciter1_force", 0.7), "70%");
        assert_eq!(say(&WORKSHOP_INFO, "body2_stiffness", 200.0), "200 gpa");
        assert_eq!(say(&WORKSHOP_INFO, "body1_springs", 2500.0), "2.5 kn/m");
        assert_eq!(say(&WORKSHOP_INFO, "joint1_stiffness", 300_000.0), "300.0 kn/m");
        assert_eq!(say(&WORKSHOP_INFO, "pickup1_level", 6.0), "+6.0 db");
        assert_eq!(say(&WORKSHOP_INFO, "transducer_low_cut", 80.0), "80.0 hz");
        assert_eq!(say(&WORKSHOP_INFO, "body1_density", 7850.0), "7.85");
        assert_eq!(say(&PLATE_INFO, "sensor1_scale", 1.5), "×1.50");
        assert_eq!(say(&WORKSHOP_INFO, "sensor2_smooth", 0.5), "500 ms");
        assert_eq!(say(&PLATE_INFO, "sensor2_smooth", 0.0), "none");
    }
}
