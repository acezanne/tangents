//! The chord sheet's side panel (see `super_matrix`, `super_view`), down the window's right: the
//! key panel's control in a narrow form (`Tangents::key_body`), the chord panel's info and
//! transition block (`Tangents::chord_info`, `Tangents::transition`: the same controls on the
//! same bound settings), and the sheet's display options (but the three in its title;
//! most are folded under "advanced"). It scrolls where the window is short.
//! In the piano room, which has no transition, that block is the rule alone, for its loop.

use super::chord_panel::{TRANS_INSET, Trans};
use super::key_panel::{self, KeyShow};
use super::look_feel::swatch_row;
use super::super_matrix::SuperMsg;
use super::panel::unfolding;
use super::super_view::{font_weight, here, msg, tip};
use super::{Message, Tangents};
use crate::model::note_colour::System;
use crate::model::super_chords::{InkMode, Knob, NameWeight, SheetLook};
use crate::ui::chord_sheet;
use crate::ui::color_picker;
use crate::ui::controls;
use crate::ui::chevron;
use crate::ui::menu;
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::tooltip::Position;
use iced::widget::{button, column, container, mouse_area, row, slider, space, text};
use iced::{Alignment, Element, Length, Padding, Size};

/// The key's control's width; the panel's: that and the scrollbar's gutter.
pub const KEY_W: f32 = 420.0;
pub const PANEL_W: f32 = KEY_W + theme::SCROLL_GUTTER;
/// The other sections' sides, and the room over and under each.
const PAD: f32 = 14.0;
/// The display options' names' column, their values', a row's height.
const LABEL_W: f32 = 96.0;
const VALUE_W: f32 = 38.0;
const ROW_H: f32 = 24.0;
/// The "advanced" section's key (see `ui::unfold`).
pub(super) const ADVANCED: &str = "super.advanced";

fn rule<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())).into()
}

/// A section on the panel's ground.
fn section<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(e).padding(PAD).width(Length::Fill).into()
}

/// An option's name; faint where it does nothing now.
fn label<'a>(words: &'a str, live: bool) -> Element<'a, Message> {
    let ink = if live { theme::text_dim() } else { theme::fade(theme::text_dim(), controls::DISABLED) };
    container(text(words).type_size(theme::TEXT_SM).color(ink).wrapping(text::Wrapping::None)).width(LABEL_W).into()
}

fn line<'a>(name: Element<'a, Message>, control: Element<'a, Message>) -> Element<'a, Message> {
    row![name, control].align_y(Alignment::Center).height(ROW_H).into()
}

impl Tangents {
    /// The panel (closed: no width).
    pub(super) fn super_side(&self) -> Element<'_, Message> {
        if !self.super_ui.look.panel {
            return space().width(0).into();
        }
        let mut col = column![self.side_key(), rule(), section(self.side_info())];
        if !self.super_in_room() {
            col = col.push(rule()).push(section(self.side_transition()));
        } else {
            col = col.push(rule()).push(section(self.side_rule()));
        }
        let col = col.push(rule()).push(section(self.side_display()));
        let col = container(col).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO });
        let edge = container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line()));
        container(row![edge, theme::scroll(col).height(Length::Fill)])
            .width(PANEL_W)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(theme::secondary_bg().into()), ..container::Style::default() })
            .into()
    }

    fn side_key(&self) -> Element<'_, Message> {
        let (root, mode) = self.super_key();
        let geo = key_panel::narrow_geo(KEY_W);
        let show =
            KeyShow { root, mode, geo, mode_w: key_panel::MODES_W_NARROW, top: self.super_ui.list_top, one: Some(self.super_ui.look.key_view), play: self.super_key_play() };
        let body = self.key_body(&show).map(|m| match m {
            Message::KeyPanel(k) => msg(SuperMsg::Key(k)),
            m => m,
        });
        container(body).height(geo.h).into()
    }

    /// The chord last hovered, chosen or played.
    fn side_info(&self) -> Element<'_, Message> {
        let info = self.super_info();
        let w = chord_sheet::MOST_W;
        let size = Size::new(w, info.height(w, false, f32::MAX));
        container(self.chord_info(info, size, false)).center_x(Length::Fill).into()
    }

    /// In the piano room: how a chord takes the loop's notes along.
    fn side_rule(&self) -> Element<'_, Message> {
        use crate::app::chords::ChordMsg;
        use crate::model::chords::Rule;
        let rule = self.super_meta().chords.rule;
        let option = |r: Rule, words: &str| (words.to_string(), rule == r, Some(msg(SuperMsg::RoomChords(ChordMsg::Rule(r)))));
        let group = controls::group(vec![option(Rule::Snap, "snap"), option(Rule::Shift, "shift"), option(Rule::ShiftSnap, "shift + snap strong")]);
        let group = tip(group, "snap: each note to the chord's nearest; shift: along the scale, as far as the chord is from the key", Position::Top);
        let head = text("over the loop").type_size(theme::TEXT_SM).font(theme::heading()).color(theme::text_dim());
        column![head, line(label("rule", true), group)].spacing(4).into()
    }

    fn side_transition(&self) -> Element<'_, Message> {
        let t = Trans::of(KEY_W - 2.0 * (PAD + TRANS_INSET), f32::MAX, false);
        self.transition(&t).map(here)
    }

    // ---- the display options ---------------------------------------------------------------

    fn side_display(&self) -> Element<'_, Message> {
        let u = &self.super_ui;
        let bright = u.bright;
        let head = text("display").type_size(theme::TEXT_SM).font(theme::heading()).color(theme::text_dim());
        let first = |absolute: bool, words: &str| (words.to_string(), u.look.absolute == absolute, Some(msg(SuperMsg::Absolute(absolute))));
        let first = tip(controls::group(vec![first(false, "relative"), first(true, "absolute")]), "the first column: the key's root, or always c", Position::Top);
        let chevron = chevron::fold(ADVANCED, u.advanced, 10.0, theme::text_dim());
        let words = row![chevron, text("advanced").type_size(theme::CAPTION).color(theme::text_dim())].spacing(5).align_y(Alignment::Center);
        let advanced = button(words).padding([3, 6]).style(theme::trigger(false)).on_press(msg(SuperMsg::Advanced));
        // (Its chevron on the names' left edge.)
        let advanced = container(advanced).padding(Padding { left: -6.0, ..Padding::ZERO });
        let advanced = column![advanced].push(u.advanced.then(|| self.side_advanced(bright))).spacing(4);
        column![
            head,
            line(label("start", true), first),
            line(label("colours", true), self.side_schemes()),
            unfolding(ADVANCED, u.advanced, advanced),
        ]
        .spacing(4)
        .into()
    }

    /// What "advanced" unfolds: the lines between the chords, then what only the bright ones take.
    fn side_advanced(&self, bright: bool) -> Element<'_, Message> {
        let u = &self.super_ui;
        column![
            self.side_slider(Knob::LineH, "horizontal lines", true),
            self.side_slider(Knob::LineV, "vertical lines", true),
            (!bright).then(|| text("the options below are for the bright chords").type_size(theme::CAPTION).color(theme::text_faint())),
            self.side_slider(Knob::DimBy, "dim strength", bright && !u.dim_off),
            self.side_slider(Knob::GlobalDim, "global dim", bright),
            self.side_slider(Knob::RootShade, "root shade", bright),
            self.side_slider(Knob::MixShade, "mix shade", bright),
            self.side_slider(Knob::Font, "font size", bright),
            self.side_weight(false, "root weight", bright),
            self.side_weight(true, "name weight", bright),
            self.side_ink(bright),
        ]
        .spacing(4)
        .into()
    }

    /// Slider `k`; a double click on its name or its value puts it back.
    fn side_slider<'a>(&'a self, k: Knob, words: &'a str, live: bool) -> Element<'a, Message> {
        let v = self.super_ui.look.get(k);
        let (lo, hi) = k.range();
        let on = move |m: SuperMsg| msg(if live { m } else { SuperMsg::Nothing });
        let bar = slider(lo..=hi, v, move |v| on(SuperMsg::Knob(k, v))).step(if k.is_line() { 0.5_f32 } else { 0.01 }).on_release(on(SuperMsg::KnobDone)).style(move |t, s| {
            if live {
                return theme::thin_slider(t, s);
            }
            let mut st = theme::thin_slider(t, slider::Status::Active);
            let quiet = theme::line_strong();
            st.rail.backgrounds = (quiet.into(), quiet.into());
            st.handle.background = theme::fade(theme::text_faint(), controls::DISABLED).into();
            st.handle.border_color = quiet;
            st
        });
        let ink = if live { theme::text() } else { theme::fade(theme::text_dim(), controls::DISABLED) };
        let value = if k.is_line() { format!("{v}") } else { format!("{:.0}%", v * 100.0) };
        let value = text(value).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
        let reset = || on(SuperMsg::KnobReset(k));
        let name = mouse_area(label(words, live)).on_double_click(reset());
        let value = mouse_area(container(value).align_right(VALUE_W)).on_double_click(reset());
        row![name, bar, value].spacing(6).align_y(Alignment::Center).height(ROW_H).into()
    }

    /// The weight of the chords' names (`name`) or of their roots'; a double click on its name
    /// puts it back.
    fn side_weight<'a>(&'a self, name: bool, words: &'a str, live: bool) -> Element<'a, Message> {
        let l = &self.super_ui.look;
        let chosen = if name { l.name_weight } else { l.root_weight }.map_or(theme::body().weight, font_weight);
        let set = |w: Option<NameWeight>| live.then(|| msg(SuperMsg::Weight(name, w)));
        let usual = SheetLook::default();
        let usual = if name { usual.name_weight } else { usual.root_weight };
        let has = theme::weights();
        let has = |w: &NameWeight| has.iter().any(|f| f.weight == font_weight(*w));
        let options = NameWeight::ALL.into_iter().filter(has).map(|w| (w.label().to_string(), font_weight(w) == chosen, set(Some(w)))).collect();
        let label = mouse_area(label(words, live)).on_double_click(set(usual).unwrap_or(msg(SuperMsg::Nothing)));
        line(label.into(), controls::group_sm(options, theme::CAPTION))
    }

    /// The names' colour: by their ground (and how, see `InkMode`), or a free one.
    fn side_ink(&self, live: bool) -> Element<'_, Message> {
        let u = &self.super_ui;
        let mode = u.look.ink_mode;
        let option = |m: InkMode, words: &str| (words.to_string(), mode == m, live.then(|| msg(SuperMsg::InkMode(m))));
        let group = controls::group(vec![option(InkMode::Auto, "auto"), option(InkMode::HighContrast, "high contrast"), option(InkMode::Fixed, "fixed")]);
        let group = tip(group, "auto: white, on bright colours a dark tone of the root's; high contrast: white or near black", Position::Top);
        let auto = live && mode == InkMode::Auto;
        let mut col = column![
            line(label("font colour", live), group),
            self.side_slider(Knob::DarkTint, "dark tint", auto),
            self.side_slider(Knob::Flip, "flip threshold", auto),
        ]
        .spacing(4);
        if live && mode == InkMode::Fixed {
            let c = self.super_ink();
            let msgs = (msg(SuperMsg::InkOpen), msg(SuperMsg::InkMode(InkMode::Auto)));
            col = col.push(swatch_row(c, "the names in", false, u.ink_open, msgs, Some(theme::TEXT_SM)));
            if u.ink_open {
                let picker = color_picker::view_free(self.palette, c, u.ink_hue, |i| msg(SuperMsg::Ink(i)));
                col = col.push(container(picker).padding([6, 4]));
            }
        }
        col.into()
    }

    /// The note colours' system: the look's setting (see `look_feel`), here too.
    fn side_schemes(&self) -> Element<'_, Message> {
        let look = self.look.prefs.note_colours;
        let open = self.super_ui.schemes_open;
        let list = open.then(|| {
            let items = System::ALL.into_iter().map(|s| menu::item(s.label(), msg(SuperMsg::Scheme(s)), s == look.system)).collect();
            menu::panel(menu::list(items, None, 120.0, 260.0))
        });
        let trigger = menu::trigger(None, look.system.label().to_string(), open, msg(SuperMsg::Schemes));
        let words = if look.by_note() {
            "the note colours, as in the settings"
        } else {
            "the note colours, as in the settings (shown when colouring by note: the key n in the main window)"
        };
        anchored(tip(trigger, words, Position::Top), list, Align::Start, msg(SuperMsg::SchemesClose)).into()
    }
}
