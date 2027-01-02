//! The plate's controls in a plugin's window: the panel at the right (the logo, then the parts of
//! the plate, tab by tab or all of them in two columns) and the bar under the plate.
//!
//! They are laid out as the app's own panel of the plate is (`app::panel::contraption`) and made
//! of the same widgets, but each control speaks to the window's [`Link`] and not to the app's
//! bound controls: a host has its own automation, and is told of every gesture.
//!
//! What the app's panel has and this one leaves out: whose notes strike it and the knocks tracks
//! (they name tracks of a tangents project), and the aura (nothing lies round the plate here).

use super::{Link, Msg, Window};
use crate::app::contraption::{PlateTab, place};
use crate::app::{CHAIN_LINES, MIC_LINES, ROOM_LINES, plate_words};
use crate::ui::controls;
use crate::ui::cymbal_curves::{self, Grab, Moves};
use crate::ui::fader::{self, Fader};
use crate::ui::knob::{self, KnobInput};
use crate::ui::pads;
use crate::ui::part_tabs;
use crate::ui::place_pad::{self, Mark};
use crate::ui::plate_bar;
use crate::ui::range::{self, Range, RangeInput};
use crate::ui::theme::{self, Typeset as _};
use crate::ui::wordmark;
use crate::ui::xy::XyInput;
use iced::widget::{Column, Row, canvas, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::plugins::contraption::{Kind, Way};
use soundcraft_dsp::plugins::plate::{self, CYMBALS, PLATE_ID};
use soundcraft_dsp::{ParamInfo, PluginInfo};

/// A column of the panel, and what is round its content.
pub const COLUMN_W: f32 = theme::PANE_W;
const EDGE: f32 = 14.0;
/// A line's label and its value's words.
const LABEL_W: f32 = 78.0;
const VALUE_W: f32 = 58.0;
/// Between the parts of a column.
const PART_GAP: f32 = 12.0;
/// A part's few sliders beside its pad, each as wide.
const FADER_W: f32 = 48.0;
/// The logo's height over the panel.
const LOGO_H: f32 = 34.0;
/// The bar under the plate: its most width, a label's, between two groups.
const BAR_W: f32 = 560.0;
const BAR_GAP: f32 = 18.0;

/// What a control of the panel did.
#[derive(Clone, Debug)]
pub enum PanelMsg {
    Tab(PlateTab),
    /// The panel's edge dragged: two columns, or one.
    Columns(bool),
    /// A lying slider of this parameter.
    Slide(&'static str, RangeInput),
    /// An upright one.
    Fade(&'static str, KnobInput),
    /// Option `i` of this choice.
    Pick(&'static str, usize),
    /// A point of a cymbal's lanes.
    Curve(Grab, XyInput),
    /// It is made the cymbal `CYMBALS[i]`.
    Cymbal(usize),
    /// Whether notes move the exciters in the picture.
    Animate(bool),
    /// The plate's wobble shown tamer (the sound is the same).
    Calm(bool),
}

fn info() -> Option<&'static PluginInfo> {
    soundcraft_dsp::plugin_info(PLATE_ID)
}

pub(super) fn param(id: &str) -> Option<&'static ParamInfo> {
    info()?.param(id)
}

/// Sets `p` to `travel` (0 … 1 along its control) if that moves it.
fn travel_to(link: &dyn Link, p: &ParamInfo, travel: f32) {
    let to = p.clamp(p.from_normalized(travel.clamp(0.0, 1.0)));
    if to != link.value(p.id) {
        link.set(p.id, to);
    }
}

/// One gesture that sets `p` to `value` at once (a pick, a reset, a wheel's step).
pub(super) fn set_once(link: &dyn Link, p: &ParamInfo, value: f32) {
    let to = p.clamp(value);
    if to != link.value(p.id) {
        link.hold(p.id, true);
        link.set(p.id, to);
        link.hold(p.id, false);
    }
}

impl Window {
    pub(super) fn panel_update(&mut self, msg: PanelMsg) {
        let link = self.link.as_ref();
        match msg {
            PanelMsg::Tab(tab) => self.tab = tab,
            PanelMsg::Columns(two) => self.two = two,
            PanelMsg::Animate(on) => self.animate = on,
            PanelMsg::Calm(calm) => self.calm = calm,
            PanelMsg::Pick(id, i) => {
                if let Some(p) = param(id) {
                    set_once(link, p, i as f32);
                }
            }
            PanelMsg::Curve(point, input) => match cymbal_curves::moves(point) {
                Moves::Both(ids) => match input {
                    XyInput::Reset => ids.iter().filter_map(|id| param(id)).for_each(|p| set_once(link, p, p.default)),
                    _ => self.mark(ids, input),
                },
                Moves::Up(id) => self.panel_update(PanelMsg::Fade(id, cymbal_curves::upright(input))),
            },
            PanelMsg::Cymbal(i) => {
                for (id, v) in CYMBALS.get(i).map(|c| c.values()).unwrap_or_default() {
                    if let Some(p) = param(id) {
                        set_once(link, p, v);
                    }
                }
            }
            PanelMsg::Slide(id, input) => {
                let Some(p) = param(id) else { return };
                let at = p.to_normalized(link.value(id));
                match input {
                    RangeInput::Begin(_) => link.hold(id, true),
                    RangeInput::Drag(_, dn) => travel_to(link, p, at + dn),
                    RangeInput::End(_) => link.hold(id, false),
                    RangeInput::Reset(_) => set_once(link, p, p.default),
                    RangeInput::Context(..) => {}
                }
            }
            PanelMsg::Fade(id, input) => {
                let Some(p) = param(id) else { return };
                let at = p.to_normalized(link.value(id));
                match input {
                    KnobInput::Begin => link.hold(id, true),
                    KnobInput::Drag { dy, fine } => travel_to(link, p, fader::dragged(at, dy, fine)),
                    KnobInput::End => link.hold(id, false),
                    KnobInput::Reset => set_once(link, p, p.default),
                    KnobInput::Step { dir, fine } => set_once(link, p, p.from_normalized(knob::step_of(at, dir, fine))),
                    KnobInput::Lane | KnobInput::Context(_) => {}
                }
            }
        }
    }

    /// How wide the panel is now, its edge with it.
    pub(super) fn panel_width(&self) -> f32 {
        crate::ui::pane_snap::WIDTH + if self.two { 2.0 * COLUMN_W } else { COLUMN_W }
    }

    fn value(&self, id: &str) -> f32 {
        self.link.value(id)
    }

    fn insert(&self) -> bool {
        !self.link.instrument()
    }

    // ---- the lines a column is made of -----------------------------------------------------

    fn line<'a>(&self, label: &str, e: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
        let label =
            container(text(label.to_string()).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(LABEL_W);
        row![label, e.into()].spacing(6).align_y(Alignment::Center).width(Length::Fill).into()
    }

    /// The slider of parameter `id` behind `label`, its value in words after it.
    fn slide(&self, label: &str, id: &str) -> Element<'_, Msg> {
        let Some(p) = param(id) else { return space().into() };
        let v = self.value(p.id);
        let id = p.id;
        let slider = range::view(Range { heads: vec![p.to_normalized(v)], ink: theme::accent(), automated: false }, move |input| {
            Msg::Panel(PanelMsg::Slide(id, input))
        });
        let words = text(plate_words(p, v)).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None);
        self.line(label, row![slider, container(words).align_right(VALUE_W)].spacing(6).align_y(Alignment::Center))
    }

    /// A choice parameter's switch in `room`: on as many lines as its options need.
    fn switch(&self, id: &str, room: f32) -> Element<'_, Msg> {
        let Some(p) = param(id) else { return space().into() };
        let (own, id) = (self.value(p.id).round().max(0.0) as usize, p.id);
        let names: Vec<&str> = p.choices.iter().map(|n| controls::short(n)).collect();
        let mut col = Column::new().spacing(3);
        let mut at = 0;
        for n in controls::group_rows(&names, 8.0, room) {
            let shown = at..(at + n).min(names.len());
            let options = shown.map(|i| (names[i].to_string(), i == own, Some(Msg::Panel(PanelMsg::Pick(id, i))))).collect();
            col = col.push(controls::group_padded(options, [2.0, 8.0]));
            at += n;
        }
        col.into()
    }

    fn choice(&self, label: &str, id: &str) -> Element<'_, Msg> {
        self.line(label, self.switch(id, COLUMN_W - 2.0 * EDGE - LABEL_W - 6.0))
    }

    fn pad_side(&self) -> f32 {
        pads::side(COLUMN_W - 2.0 * EDGE, false)
    }

    /// The pad of the place whose first parameter is `x`, named `name`; `there`: whether what it
    /// places is there.
    fn pad(&self, name: &str, what: Mark, x: &str, there: bool) -> Element<'_, Msg> {
        let Some(ids) = place(x) else { return space().into() };
        let (x, y) = (self.value(ids[0]), self.value(ids[1]));
        // What else is on the plate.
        let others = self.marks().iter().filter(|m| m.2 != ids).map(|m| (m.0, [m.1.x, m.1.y])).collect();
        let pad = place_pad::Pad {
            x,
            y,
            what,
            round: self.round(),
            others,
            there,
            ink: theme::accent(),
            automated: false,
            route: crate::ui::xy_path::Glide::default(),
        };
        let values = (format!("{:.0}%", x * 100.0), format!("{:.0}%", y * 100.0));
        pads::cell(Some(name), place_pad::view(pad, move |input: XyInput| Msg::Mark(ids, input)), values, self.pad_side())
    }

    /// `pad` with the upright sliders `ids` (label, parameter) at its right.
    fn beside<'a>(&'a self, pad: Element<'a, Msg>, ids: &[(&str, &str)]) -> Element<'a, Msg> {
        let mut r = Row::new();
        for (label, id) in ids {
            let Some(p) = param(id) else { continue };
            let v = self.value(p.id);
            let mut f = Fader::new(p.to_normalized(v), plate_words(p, v));
            f.origin = if p.min < 0.0 && p.max > 0.0 { p.to_normalized(0.0) } else { 0.0 };
            f.label = Some((*label).to_string());
            f.width = FADER_W;
            f.color = theme::accent();
            pads::fit_beside(&mut f, self.pad_side());
            let id = p.id;
            r = r.push(fader::view(f, move |input| Msg::Panel(PanelMsg::Fade(id, input))));
        }
        let r = column![space().height(pads::CAPTION_H + pads::CELL_GAP - fader::PAD), r];
        row![pad, space().width(Length::Fill), r, space().width(Length::Fill)].width(Length::Fill).into()
    }

    // ---- the plate's parts -----------------------------------------------------------------

    /// Whether it is a cymbal.
    fn round(&self) -> bool {
        self.plate.bodies[0].kind == Kind::Cymbal
    }

    /// What a cymbal is made like (as the app's panel has it).
    fn cymbal(&self) -> Element<'_, Msg> {
        let like = CYMBALS.iter().position(|c| c.is(|id| self.value(id)));
        let presets = |label: &str, real: bool| {
            let those = CYMBALS.iter().enumerate().filter(|(_, c)| c.real == real);
            let names = those.map(|(i, c)| (c.name.to_string(), like == Some(i), Some(Msg::Panel(PanelMsg::Cymbal(i))))).collect();
            self.line(label, controls::group_padded(names, [2.0, 5.0]))
        };
        let b = &self.plate.bodies[0];
        let picks = |id: &'static str| -> (Vec<(&'static str, Msg)>, usize) {
            let options = param(id).map_or(&[][..], |p| p.choices).iter().enumerate().map(|(i, n)| (*n, Msg::Panel(PanelMsg::Pick(id, i)))).collect();
            (options, self.value(id).round().max(0.0) as usize)
        };
        let ((first, a), (second, z)) = (picks("material"), picks("material2"));
        let name = |of: &[(&'static str, Msg)], i: usize| of.get(i).map_or("", |o| o.0);
        let look = cymbal_curves::Look {
            formed: b.formed,
            thin: cymbal_curves::drawn(b.thickness, b.size),
            millimetres: b.thickness,
            metal: cymbal_curves::molten(name(&first, a), name(&second, z), self.value("blend")),
            ink: theme::accent(),
            automated: Default::default(),
        };
        let lanes = cymbal_curves::view(look, COLUMN_W - 2.0 * EDGE, |point, input| Msg::Panel(PanelMsg::Curve(point, input)));
        let boxes = row![cymbal_curves::boxes(first, a, None, false), cymbal_curves::boxes(second, z, None, true)].spacing(12);
        let alloys = column![caption("two alloys"), self.slide("blend", "blend"), boxes].spacing(6);
        let begin = column![presets("realistic", true), presets("experimental", false)].spacing(theme::ITEM_GAP);
        column![begin, lanes, alloys].spacing(PART_GAP).into()
    }

    fn sheet(&self) -> Element<'_, Msg> {
        let col = Column::new().spacing(theme::ITEM_GAP).push(self.choice("body", "body"));
        let col = if self.round() { col.push(self.cymbal()) } else { col.push(self.choice("material", "material")) };
        let lines = [("size", "size"), ("thickness", "thickness"), ("shape", "shape"), ("damping", "damping"), ("springs", "springs")];
        // (A cymbal is round: it has no length over its width.)
        let round = [("size", "size"), ("thickness", "thickness"), ("hammering", "uneven"), ("damping", "damping"), ("springs", "springs")];
        let col = if self.round() { round } else { lines }.into_iter().fold(col, |col, (label, id)| col.push(self.slide(label, id)));
        let rings = plate::rings_for(self.plate.bodies[0].stuff.loss, self.value("damping"), 500.0);
        let sways = self.plate.bodies[0].sways_at();
        let sways = if sways < 100.0 { format!("{sways:.1} hz") } else { format!("{sways:.0} hz") };
        let col = col.push(faint(format!("rings {rings:.1} s at 500 hz · sways at {sways}")));
        // (A third of the sheet's modes for a third of the work, and the window drawn less often.)
        let col = col.push(self.choice("eco", "eco"));
        let chain = self.round().then(|| column![caption("chain"), self.chain()].spacing(6));
        let col = column![col].push(chain).spacing(PART_GAP);
        if !self.insert() {
            return col.into();
        }
        let pad = self.pad("place", Mark::Transducer, "shake_x", true);
        let transducer = self.beside(pad, &[("level", "drive"), ("highpass", "low_cut"), ("lowpass", "high_cut")]);
        column![col, column![caption("transducer"), transducer].spacing(6)].spacing(PART_GAP).into()
    }

    fn chain(&self) -> Element<'_, Msg> {
        let col = Column::new().spacing(theme::ITEM_GAP).push(self.choice("sizzle", "chain"));
        let lines = if self.plate.chain.on { &CHAIN_LINES[..] } else { &[] };
        lines.iter().fold(col, |col, (label, id)| col.push(self.slide(label, id))).into()
    }

    fn exciters(&self) -> Element<'_, Msg> {
        let two = self.plate.exciters[1].way != Way::None;
        let mut col = Column::new()
            .spacing(theme::ITEM_GAP)
            .push(self.choice("how many", "exciters"))
            .push(self.choice("notes strike", "notes"))
            .push(self.choice("pitch", "pitch"));
        if self.value("pitch") >= 0.5 && self.value("notes") == crate::app::contraption::BY_PLACE {
            col = col.push(faint("a tuned note has no place: it strikes both".into()));
        }
        let first = self.pad("exciter 1", Mark::Exciter, "exciter1_x", true);
        col = col.push(pads::pair(first, self.pad("exciter 2", Mark::Exciter, "exciter2_x", two)));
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
            col = col
                .push(self.choice("material", ids[0]))
                .push(self.slide("weight", ids[1]))
                .push(self.slide("force", ids[2]))
                .push(self.slide("rebound", ids[3]));
        }
        if self.plate.bodies[0].kind == Kind::Cymbal {
            col = col.push(self.choice("held", "pulse")).push(self.choice("roll", "roll"));
        }
        col.into()
    }

    fn pickups(&self) -> Element<'_, Msg> {
        let two = self.plate.there(&self.plate.pickups[1].at);
        let first = self.pad(if two { "left" } else { "place" }, Mark::Pickup, "pickup1_x", true);
        let col = Column::new()
            .spacing(theme::ITEM_GAP)
            .push(self.choice("how many", "pickups"))
            .push(self.choice("they read", "pickup_type"))
            .push(self.slide("width", "width"))
            .push(pads::pair(first, self.pad("right", Mark::Pickup, "pickup2_x", two)));
        let out = Column::new().spacing(theme::ITEM_GAP).push(self.slide("level", "level"));
        let out = if self.insert() { out.push(self.slide("mix", "mix")) } else { out };
        let on = self.plate.mics.on;
        let lines = |col, lines: &[(&str, &'static str)]| lines.iter().fold(col, |col: Column<'_, Msg>, (label, id)| col.push(self.slide(label, id)));
        let mics = Column::new().spacing(theme::ITEM_GAP).push(self.choice("stereo pair", "mics"));
        let mics = column![caption("mics"), if on { lines(mics, &MIC_LINES) } else { mics }].spacing(6);
        let room = on.then(|| column![caption("room"), lines(Column::new().spacing(theme::ITEM_GAP), &ROOM_LINES)].spacing(6));
        column![col, mics].push(room).push(column![caption("output"), out].spacing(6)).spacing(PART_GAP).into()
    }

    // ---- the panel -------------------------------------------------------------------------

    /// The panel at the window's right: fixed in width, its edge dragged out for two columns.
    pub(super) fn panel(&self) -> Element<'_, Msg> {
        let column = scrolled;
        let insert = self.insert();
        let body: Element<'_, Msg> = if self.two {
            let part = |tab: PlateTab, e| column![caption(tab.name(insert)), e].spacing(6);
            let left = column![part(PlateTab::Sheet, self.sheet()), part(PlateTab::Pickups, self.pickups())].spacing(PART_GAP);
            row![column(left.into()), column(part(PlateTab::Exciters, self.exciters()).into())].into()
        } else {
            let names = PlateTab::ALL.map(|t| t.name(insert));
            let at = PlateTab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0);
            let tabs = part_tabs::view(&names, at, |i| Msg::Panel(PanelMsg::Tab(PlateTab::ALL.get(i).copied().unwrap_or_default())));
            let body = match self.tab {
                PlateTab::Sheet => self.sheet(),
                PlateTab::Exciters => self.exciters(),
                PlateTab::Pickups => self.pickups(),
            };
            column(column![tabs, body].spacing(PART_GAP).into())
        };
        let logo = container(canvas::Canvas::new(Logo { wave: &self.wave }).width(Length::Fill).height(LOGO_H)).padding([10.0, 0.0]);
        let logo = iced::widget::stack![logo, container(self.display_button()).padding([6.0, EDGE]).align_right(Length::Fill)];
        let below = iced::Padding { top: 0.0, right: EDGE, bottom: PART_GAP, left: EDGE };
        let display = self.display_open.then(|| container(self.display_section()).padding(below));
        let edge = crate::ui::pane_snap::view(self.two, true, |two| Msg::Panel(PanelMsg::Columns(two)));
        let fill = |_: &Theme| container::Style { background: Some(theme::panel_fill().into()), ..container::Style::default() };
        let pad = container(self.pad_section()).padding(below);
        container(row![edge, column![logo].push(display).push(pad).push(body)]).width(self.panel_width()).height(Length::Fill).style(fill).into()
    }

    /// The controls under the plate, as the app has them there: what the plate is made of, the
    /// exciters and their heads, and under those the rest.
    pub(super) fn bar(&self, room: f32) -> Element<'_, Msg> {
        let inner = (room - 40.0).clamp(300.0, BAR_W);
        let picks = |id: &'static str| -> (Vec<(&'static str, Msg)>, usize) {
            let options = param(id).map_or(&[][..], |p| p.choices).iter().enumerate().map(|(i, n)| (*n, Msg::Panel(PanelMsg::Pick(id, i)))).collect();
            (options, self.value(id).round().max(0.0) as usize)
        };
        let (materials, material) = picks("material");
        let top = plate_bar::tiles(if self.round() { "cymbal" } else { "plate" }, materials, material, None);
        let two = self.value("exciters") >= 0.5;
        let mut heads = Row::new().spacing(BAR_GAP).align_y(Alignment::Center);
        for (e, (name, id), there) in [(0, ("exciter 1", "exciter1_material"), true), (1, ("exciter 2", "exciter2_material"), two)] {
            // (The first is always there; the second is the plate's "exciters: 2".)
            let on = controls::toggle("on", there, (e == 1).then(|| Msg::Panel(PanelMsg::Pick("exciters", usize::from(!two)))));
            let (options, chosen) = picks(id);
            heads = heads.push(plate_bar::exciter(name, on, plate_bar::balls(options, chosen, None, there)));
        }
        let notes = controls::toggle("animate notes", self.animate, Some(Msg::Panel(PanelMsg::Animate(!self.animate))));
        let calm = controls::toggle("reduce motion", self.calm, Some(Msg::Panel(PanelMsg::Calm(!self.calm))));
        let last = Row::new()
            .spacing(BAR_GAP)
            .align_y(Alignment::Center)
            .push(bar_line("body", self.switch("body", 120.0)))
            .push(bar_line("pickups", self.switch("pickups", 120.0)))
            .push(bar_line("mics", self.switch("mics", 120.0)))
            .push(self.round().then(|| bar_line("chain", self.switch("chain", 120.0))))
            .push(notes)
            .push(calm)
            .push(quiet(crate::app::contraption::how(&self.plate)))
            .wrap()
            .vertical_spacing(6);
        let rest = Column::new().spacing(4).push(heads.wrap().vertical_spacing(4)).push(last);
        plate_bar::frame(top, rest.into(), inner + 24.0)
    }
}

/// A column of the panel: `e` in it, scrolled where it is longer than the window is tall.
fn scrolled<'a>(e: Element<'a, Msg>) -> Element<'a, Msg> {
    let inside = container(e).padding(iced::Padding { top: 0.0, right: EDGE, bottom: EDGE, left: EDGE });
    scrollable(inside).style(theme::inspector_scroller).width(COLUMN_W).height(Length::Fill).into()
}

fn caption<'a>(words: &str) -> Element<'a, Msg> {
    text(words.to_string()).type_size(theme::CAPTION).font(theme::heading()).color(theme::text_faint()).into()
}

fn faint<'a>(words: String) -> Element<'a, Msg> {
    text(words).type_size(theme::CAPTION).color(theme::text_faint()).into()
}

fn quiet<'a>(words: &str) -> iced::widget::Text<'a> {
    text(words.to_string()).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None)
}

fn bar_line<'a>(label: &str, e: Element<'a, Msg>) -> Element<'a, Msg> {
    row![quiet(label), e].spacing(7).align_y(Alignment::Center).into()
}

/// The tangents wordmark at rest, as large as its place lets it be, on a thin line across the
/// panel: the last of what the device played (flat while it is silent).
struct Logo<'a> {
    wave: &'a [f32],
}

impl canvas::Program<Msg> for Logo<'_> {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let (mid, reach) = (bounds.height * 0.62, bounds.height * 0.36);
        let n = self.wave.len().max(2);
        let wave = canvas::Path::new(|b| {
            b.move_to(iced::Point::new(0.0, mid));
            for (i, v) in self.wave.iter().enumerate() {
                // (Loud is not drawn out of its place: it bends over toward the edge.)
                b.line_to(iced::Point::new(bounds.width * i as f32 / (n - 1) as f32, mid - reach * (v * 3.0).tanh()));
            }
            b.line_to(iced::Point::new(bounds.width, mid));
        });
        f.stroke(&wave, canvas::Stroke::default().with_width(1.0).with_color(theme::fade(theme::accent(), 0.55)));
        let line = wordmark::rest();
        let (runs, total) = wordmark::runs(line);
        wordmark::draw_strokes(&mut f, bounds.size(), line, &runs, total, 0.0, 0.5);
        vec![f.into_geometry()]
    }
}
