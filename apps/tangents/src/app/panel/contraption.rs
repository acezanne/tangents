//! tg-plate's and tg-workshop's panels (see `app::contraption`), the same for a track's instrument
//! and a channel's insert ([`Seat`]).
//!
//! **tg-plate**, part by part ([`PlatePart`]; an instrument's rows, an insert's one column):
//! - *plate*: its material, size, thickness, shape and damping, and how stiff the springs are
//!   that it floats on (they are not drawn); in words how long it rings and how fast it sways.
//! - *transducer* (an insert's): where it shakes the plate, its level and the sound's highpass
//!   and lowpass before it.
//! - *pickups*: one or two, what they read, how wide the two are set, and where each is.
//! - *exciters*: one or two, whose notes strike with them and which, where each strikes, and
//!   each one's material, weight and force.
//! - *output*: level and mix.
//!
//! **tg-workshop** is a bench: one part of the contraption at a time ([`Bench`]), every number of it
//! a control; its presets, the toolkit's own and the user's, are the first part.
//!
//! Every control of a parameter is a bound control. A body's material buttons are shortcuts that
//! set three parameters in one step.

use super::pop::{gpa, hz, loss, material_of};
use super::{Tangents, param_fader};
use crate::app::Message;
use crate::app::bind::pad_press;
use crate::app::contraption::{Bench, ConMsg, PlatePart, Preset, Seat, marks, place};
use crate::state::Popup;
use crate::ui::controls;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::caption;
use crate::ui::pads;
use crate::ui::place_pad::{self, Mark};
use crate::ui::popover::{Align, anchored};
use crate::ui::range::Range;
use crate::ui::theme::{self, Ruled as _, Typeset as _};
use iced::widget::{Column, Row, button, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length};
use soundcraft_dsp::plugins::contraption::presets::PRESETS;
use soundcraft_dsp::plugins::contraption::{Contraption, Hold, Kind, MATERIALS, Way};
use soundcraft_dsp::plugins::plate::{self, PLATE_ID};
use soundcraft_dsp::plugins::{pop, workshop};
use soundcraft_dsp::{ParamInfo, PluginInfo};

/// Between the parts of a long column.
const PART_GAP: f32 = 12.0;
/// A part's few sliders beside its pad, each as wide.
const FADER_W: f32 = 48.0;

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
        _ => format!("{:.0}%", v * 100.0),
    }
}

/// `p`'s value in words, as its slider says it.
fn words_of(p: &ParamInfo, v: f32) -> String {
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
        id if id.starts_with("body") && id.ends_with("_stiffness") => gpa(v),
        id if id.contains('_') && !["pickup_type"].contains(&id) => part_words(id, v),
        _ => format!("{:.0}%", v * 100.0),
    }
}

fn faint<'a>(words: String) -> Element<'a, Message> {
    text(words).type_size(theme::CAPTION).color(theme::text_faint()).into()
}

impl Tangents {
    fn desk(&self, seat: Seat) -> Option<Desk> {
        self.con_now(seat).map(|(info, c)| Desk { seat, info, c })
    }

    fn con_line<'a>(&self, label: &str, e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let label = container(text(label.to_string()).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None))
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
        let Some(p) = d.param(id) else { return space().into() };
        let (names, own) = (p.choices, self.con_value(d.seat, d.info, p.id).round().max(0.0) as usize);
        let room = pads::inner(self.pane_w()) - super::piano::LABEL_W - 6.0;
        let (seat, id) = (d.seat, p.id);
        let switch = self.bound_segments(
            self.con_axes(seat, &[id]),
            None,
            move |driven, pick| {
                let mut col = Column::new().spacing(3);
                let mut at = 0;
                for n in controls::group_rows(names, 8.0, room) {
                    let shown = at..(at + n).min(names.len());
                    let options = shown.clone().map(|i| (names[i].to_string(), i == driven.unwrap_or(own), Some(pick(i)))).collect();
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
        );
        self.con_line(label, switch)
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

    /// Whose notes strike an insert: its own track's, or another's.
    fn con_source(&self, d: &Desk) -> Element<'_, Message> {
        let seat = d.seat;
        let Some(slot) = seat.slot else { return space().into() };
        let v = |id: &str, or: f32| self.studio.fx_param(seat.ch, slot, id).unwrap_or(or);
        let (source, note) = (v("source", 0.0), v("note", -1.0));
        const OWN: &str = "this track's notes";
        let popup = Popup::DuckSource(seat.ch, slot);
        let open = self.view.popup == Some(popup);
        let words = if source < 0.5 { OWN.to_string() } else { self.studio.duck_source_text(source, note) };
        let gone = words == "source gone";
        let pick = button(controls::with_caret(
            text(words).type_size(theme::TEXT_SM).color(if gone { theme::text_dim() } else { theme::text() }).wrapping(text::Wrapping::None),
            open,
        ))
        .padding([3, 6])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(popup));
        let menu = open.then(|| self.source_menu(seat.ch, source, note, OWN, move |to| Message::Contraption(ConMsg::Source(seat, to))));
        self.con_line("struck by", anchored(pick, menu, Align::Start, Message::Dismiss))
    }

    // ---- tg-plate -------------------------------------------------------------------------

    /// One of tg-plate's rows as an instrument.
    pub(in crate::app) fn plate_row(&self, seat: Seat, part: PlatePart) -> Element<'_, Message> {
        self.desk(seat).map_or_else(|| space().into(), |d| self.plate_part(&d, part))
    }

    /// The panel of the device in an insert: tg-plate's parts in a column, or the bench.
    pub(in crate::app) fn contraption(&self, seat: Seat) -> Element<'_, Message> {
        let Some(d) = self.desk(seat) else { return space().into() };
        if d.info.id != PLATE_ID {
            return self.workshop(seat);
        }
        let mut col = Column::new().spacing(PART_GAP);
        for part in PlatePart::ALL {
            col = col.push(column![caption(part.name()), self.plate_part(&d, part)].spacing(6));
        }
        col.into()
    }

    fn plate_part(&self, d: &Desk, part: PlatePart) -> Element<'_, Message> {
        let col = Column::new().spacing(theme::ITEM_GAP);
        match part {
            PlatePart::Sheet => {
                let col = col.push(self.con_choice(d, "material", "material"));
                let lines = [("size", "size"), ("thickness", "thickness"), ("shape", "shape"), ("damping", "damping"), ("springs", "springs")];
                let col = lines.into_iter().fold(col, |col, (label, id)| col.push(self.con_slider(d, label, id)));
                let v = |id: &str| self.con_value(d.seat, d.info, id);
                let rings = plate::rings_for(v("material").round().max(0.0) as usize, v("damping"), 500.0);
                let b = &d.c.bodies[0];
                let sways = pop::bounce_hz(b.springs.stiffness, b.stuff.stiffness, b.stuff.density, b.size, b.shape, b.thickness);
                col.push(faint(format!("rings {rings:.1} s at 500 hz · sways at {}", hz(sways)))).into()
            }
            PlatePart::Transducer => {
                let pad = self.con_pad(d, "place", Mark::Transducer, "shake_x", true);
                self.con_beside(d, pad, &[("level", "drive"), ("highpass", "low_cut"), ("lowpass", "high_cut")])
            }
            PlatePart::Pickups => {
                let two = d.c.there(&d.c.pickups[1].at);
                let first = self.con_pad(d, if two { "left" } else { "place" }, Mark::Pickup, "pickup1_x", true);
                col.push(self.con_choice(d, "how many", "pickups"))
                    .push(self.con_choice(d, "they read", "pickup_type"))
                    .push(self.con_slider(d, "width", "width"))
                    .push(pads::pair(first, self.con_pad(d, "right", Mark::Pickup, "pickup2_x", two)))
                    .into()
            }
            PlatePart::Exciters => {
                let two = d.c.exciters[1].way != Way::None;
                let mut col = col.push(self.con_choice(d, "how many", "exciters"));
                if d.seat.slot.is_some() {
                    col = col.push(self.con_source(d));
                }
                if two {
                    col = col.push(self.con_choice(d, "notes strike", "notes"));
                }
                let first = self.con_pad(d, "exciter 1", Mark::Exciter, "exciter1_x", true);
                col = col.push(pads::pair(first, self.con_pad(d, "exciter 2", Mark::Exciter, "exciter2_x", two)));
                for (name, ids) in [
                    ("exciter 1", ["exciter1_material", "exciter1_weight", "exciter1_force"]),
                    ("exciter 2", ["exciter2_material", "exciter2_weight", "exciter2_force"]),
                ] {
                    if name.ends_with('2') && !two {
                        break;
                    }
                    if two {
                        col = col.push(caption(name));
                    }
                    col = col
                        .push(self.con_choice(d, "material", ids[0]))
                        .push(self.con_slider(d, "weight", ids[1]))
                        .push(self.con_slider(d, "force", ids[2]));
                }
                col.into()
            }
            PlatePart::Output => {
                let col = col.push(self.con_slider(d, "level", "level"));
                if d.seat.slot.is_some() { col.push(self.con_slider(d, "mix", "mix")).into() } else { col.into() }
            }
        }
    }

    // ---- tg-workshop ----------------------------------------------------------------------

    /// tg-workshop's bench.
    pub(in crate::app) fn workshop(&self, seat: Seat) -> Element<'_, Message> {
        let Some(d) = self.desk(seat) else { return space().into() };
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
            Bench::Presets => self.bench_presets(&d),
            Bench::Bodies => self.bench_bodies(&d),
            Bench::Joints => self.bench_joints(&d),
            Bench::Dampers => self.bench_dampers(&d),
            Bench::Exciters => self.bench_exciters(&d),
            Bench::Sound => self.bench_sound(&d),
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

    /// The materials of body `i`: one press sets its stiffness, density and loss.
    fn bench_materials(&self, d: &Desk, i: usize) -> Element<'_, Message> {
        let s = d.c.bodies[i].stuff;
        let now = material_of(s.stiffness, s.density, s.loss);
        let mut r = Row::new().spacing(2).align_y(Alignment::Center);
        for (k, m) in MATERIALS.iter().enumerate() {
            let on = now == Some(k);
            let words =
                text(m.name).type_size(theme::CAPTION).color(if on { theme::text() } else { theme::text_dim() }).wrapping(text::Wrapping::None);
            r = r.push(button(words).padding([2, 6]).style(theme::menu_item(on)).on_press(Message::Contraption(ConMsg::Material(d.seat, i, k))));
        }
        r.into()
    }

    fn bench_bodies(&self, d: &Desk) -> Element<'_, Message> {
        let mut col = Column::new().spacing(PART_GAP);
        for (i, b) in d.c.bodies.iter().enumerate() {
            let id = |what: &str| format!("body{}{what}", i + 1);
            let mut part = Column::new().spacing(theme::ITEM_GAP).push(self.con_choice(d, &format!("body {}", i + 1), &id("")));
            if b.kind != Kind::None {
                let sheet = matches!(b.kind, Kind::Plate | Kind::Bar);
                part = part.push(self.bench_materials(d, i));
                let own =
                    [("stiffness", "_stiffness"), ("density g/cm³", "_density"), ("loss", "_loss"), ("size", "_size"), ("thickness", "_thickness")];
                let held = [("shape", "_shape"), ("springs", "_springs"), ("spring loss", "_springs_loss"), ("springs inset", "_springs_place")];
                for (label, what) in own.into_iter().chain(held.into_iter().filter(|_| sheet)) {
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
                    .push(self.con_beside(d, pad, &[("weight", &id("_weight")), ("force", &id("_force"))]));
            }
            col = col.push(part);
        }
        let mut last = Column::new().spacing(theme::ITEM_GAP);
        if d.seat.slot.is_some() {
            last = last.push(self.con_source(d));
        }
        col.push(last.push(self.con_choice(d, "notes strike", "notes"))).into()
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

    /// The header button of a contraption's device: float it over the window, or put it away. None
    /// for any other device.
    pub(in crate::app) fn con_out_button(&self, seat: Seat) -> Option<Element<'_, Message>> {
        self.con_info(seat)?;
        let open = self.contraption.open.is_some() && self.contraption.open == self.studio.channel_track(seat.ch).map(|t| (t, seat.slot));
        let b = button(container(icon(Icon::Expand, 11.0, if open { theme::text() } else { theme::text_faint() })).center(11.0))
            .padding(2.0)
            .style(theme::icon_button(open))
            .on_press(Message::Contraption(ConMsg::PopOut(seat)));
        Some(crate::ui::audio_header::tip(
            b.into(),
            if open { "put the contraption away" } else { "the contraption in 3d: knock it, drag what is on it" },
        ))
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
    }
}
