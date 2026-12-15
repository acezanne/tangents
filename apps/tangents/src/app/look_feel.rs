//! The settings' "look & feel" tab: light or dark, and per mode the four colours a person may
//! set (main background, panel background, secondary background, accent), each with its picker (see
//! `ui::color_picker`, `ui::theme_rules`). A drag shows the colour live; letting go keeps it in
//! `prefs.json`. A colour equal to its default is kept as the default (nothing stored).
//!
//! And the note colours (see `model::note_colour`, `ui::note_colour`): the system (each shown
//! with its twelve colours C … B as drawn), its depth (a slider, live; kept on release), and
//! whether the canvas and the arrangement colour by track or by note (the same switch as the
//! tool palette's and the key n).
//!
//! Also the settings panel's tabs, remembered for the run.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::note_colour::{ColourBy, System};
use crate::model::theme::{Mode, ModeColors, ThemePrefs};
use crate::ui::color_picker::{self, PickerInput};
use crate::ui::controls;
use crate::ui::menu::caption;
use crate::ui::theme::{self, Palette, TEXT_SM};
use crate::ui::theme_rules::{self, Role};
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length};

/// The settings panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    AudioMidi,
    LookFeel,
    HelpCredits,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 3] = [SettingsTab::AudioMidi, SettingsTab::LookFeel, SettingsTab::HelpCredits];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::AudioMidi => "audio & midi",
            SettingsTab::LookFeel => "look & feel",
            SettingsTab::HelpCredits => "help & credits",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LookMsg {
    Tab(SettingsTab),
    Mode(Mode),
    /// Opens (or closes) a colour's picker.
    Open(Role),
    Pick(Role, PickerInput),
    Swatch(Role, Color),
    Reset(Role),
    ResetAll,
    /// The note colours' system.
    System(System),
    /// Their depth (0..1) while the slider is dragged; kept on release.
    Depth(f32),
    DepthDone,
    /// What the canvas and the arrangement colour by.
    By(ColourBy),
    /// Which timing marks show (see `ui::timing`).
    Marks(crate::model::timing::Marks),
    /// Alt + scroll's direction flipped (see `model::timing::later_by`).
    TimingFlipped(bool),
    /// Auto-automate on or off (see `autoauto`).
    AutoAutomate(bool),
    /// The canvas's modulation curves' colour.
    CurveColour(crate::model::theme::CurveColour),
    /// The welcome screen's glow pad (see `ui::glow`).
    Glow(crate::ui::glow_pad::PadInput),
    /// The ripples of a to-do marked done on or off (see `todo_pick`).
    Ripples(bool),
    /// The completion sound: on or off.
    Chime(bool),
    /// The typography trial (see `look_type`).
    Type(super::look_type::TypeMsg),
}

/// The theme as the prefs keep it, the picker open and its hue, the settings tab shown.
#[derive(Debug, Clone, Default)]
pub struct LookState {
    pub prefs: ThemePrefs,
    pub open: Option<Role>,
    pub hue: f32,
    pub tab: SettingsTab,
}

/// The kept string for `role`.
fn slot(c: &mut ModeColors, role: Role) -> &mut Option<String> {
    match role {
        Role::Background => &mut c.background,
        Role::Panel => &mut c.panel,
        Role::Secondary => &mut c.secondary,
        Role::Accent => &mut c.accent,
    }
}

fn colors_mut(p: &mut ThemePrefs) -> &mut ModeColors {
    match p.mode {
        Mode::Dark => &mut p.dark,
        Mode::Light => &mut p.light,
    }
}

use crate::ui::glow_pad::PadInput;

impl Tangents {
    pub(super) fn look_msg(&mut self, m: LookMsg) {
        match m {
            LookMsg::Tab(t) => {
                self.look.tab = t;
                self.look.open = None;
            }
            LookMsg::Mode(mode) => {
                self.look.prefs.mode = mode;
                self.look.open = None;
                self.apply_look(true);
            }
            LookMsg::Open(role) => {
                self.look.open = if self.look.open == Some(role) { None } else { Some(role) };
                self.look.hue = color_picker::hue_of(role.get(&self.palette), self.look.hue);
            }
            LookMsg::Pick(role, input) => {
                let p = self.palette;
                let c = match input {
                    PickerInput::Hue(h) => {
                        self.look.hue = h;
                        theme_rules::pick_hue(&p, role, h)
                    }
                    PickerInput::Field(x, y) => theme_rules::pick(&p, role, self.look.hue, x, y),
                    PickerInput::Release => {
                        self.save_look();
                        return;
                    }
                };
                if let Some(c) = c {
                    self.set_look_color(role, Some(c), false);
                }
            }
            LookMsg::Swatch(role, c) => {
                if theme_rules::allows(&role.with(&self.palette, c), role) {
                    self.look.hue = color_picker::hue_of(c, self.look.hue);
                    self.set_look_color(role, Some(c), true);
                }
            }
            LookMsg::Reset(role) => self.set_look_color(role, None, true),
            LookMsg::ResetAll => {
                *colors_mut(&mut self.look.prefs) = ModeColors::default();
                self.apply_look(true);
            }
            LookMsg::System(s) => self.set_notes(|n| n.system = s, true),
            LookMsg::Depth(d) => self.set_notes(|n| n.depth = (d.clamp(0.0, 1.0) * 100.0).round() as u8, false),
            LookMsg::DepthDone => self.save_look(),
            LookMsg::By(by) => self.set_notes(|n| n.by = by, true),
            LookMsg::Marks(m) => {
                self.look.prefs.timing.marks = m;
                self.save_look();
            }
            LookMsg::TimingFlipped(on) => {
                self.look.prefs.timing.flipped = on;
                self.save_look();
            }
            LookMsg::AutoAutomate(on) => {
                self.look.prefs.auto_automate_off = !on;
                if !on {
                    self.auto_close_now();
                }
                self.movement.menu = None;
                self.save_look();
            }
            LookMsg::Ripples(on) => {
                self.look.prefs.ripples_off = !on;
                if !on {
                    self.todo.sets.clear();
                }
                self.save_look();
            }
            LookMsg::Chime(on) => {
                self.look.prefs.chime_off = !on;
                if !on {
                    self.chime_stop();
                }
                self.save_look();
            }
            LookMsg::CurveColour(c) => {
                self.look.prefs.curve_colour = c;
                self.save_look();
            }
            // Live through the drag, kept when let go; a double click: home (no glow).
            LookMsg::Glow(PadInput::Move(at)) => self.look.prefs.glow = at,
            LookMsg::Glow(PadInput::Release) => self.save_look(),
            LookMsg::Type(t) => self.type_msg(t),
            LookMsg::Glow(PadInput::Reset) => {
                self.look.prefs.glow = crate::model::theme::GlowPos::default();
                self.save_look();
            }
        }
    }

    /// Track or note colours, the other one (the tool palette's switch, the key n).
    pub(super) fn toggle_note_colours(&mut self) {
        let by = if self.look.prefs.note_colours.by_note() { ColourBy::Track } else { ColourBy::Note };
        self.set_notes(|n| n.by = by, true);
    }

    /// The note colours changed by `f`, installed (cached drawings redraw); kept if `save`.
    fn set_notes(&mut self, f: impl FnOnce(&mut crate::model::note_colour::NoteLook), save: bool) {
        f(&mut self.look.prefs.note_colours);
        crate::ui::note_colour::install(self.look.prefs.note_colours);
        if save {
            self.save_look();
        }
    }

    /// `role`'s colour in the mode shown (`None`, or its default: the default), the look
    /// redrawn with it; kept in the prefs if `save`.
    fn set_look_color(&mut self, role: Role, c: Option<Color>, save: bool) {
        let d = Palette::defaults(self.look.prefs.mode);
        let kept = c.filter(|c| hex_of(*c) != hex_of(role.get(&d))).map(hex_of);
        *slot(colors_mut(&mut self.look.prefs), role) = kept;
        self.apply_look(save);
    }

    /// The prefs' theme installed (repaired: see `theme_rules::repaired`); saved if `save`.
    fn apply_look(&mut self, save: bool) {
        crate::ui::note_colour::install(self.look.prefs.note_colours);
        self.set_palette(Palette::from_prefs(&self.look.prefs));
        if save {
            self.save_look();
        }
    }

    pub(super) fn save_look(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.theme == self.look.prefs {
                return;
            }
            prefs.theme = self.look.prefs.clone();
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// The tabs over the settings panel.
    pub(super) fn settings_tabs(&self) -> Element<'_, Message> {
        controls::group(SettingsTab::ALL.iter().map(|t| (t.label().to_string(), self.look.tab == *t, Some(Message::Look(LookMsg::Tab(*t))))).collect())
    }

    /// The look & feel tab.
    pub(super) fn look_section(&self) -> Element<'_, Message> {
        let mode = self.look.prefs.mode;
        let switch = controls::group(
            [(Mode::Dark, "dark"), (Mode::Light, "light")]
                .into_iter()
                .map(|(m, word)| (word.to_string(), mode == m, Some(Message::Look(LookMsg::Mode(m)))))
                .collect(),
        );
        let mut col = Column::new().spacing(6).push(caption("mode")).push(switch).push(space().height(6)).push(caption(format!("{} colours", word(mode))));
        let kept = self.look.prefs.colors(mode).clone();
        for role in Role::ALL {
            let own = match role {
                Role::Background => kept.background.is_some(),
                Role::Panel => kept.panel.is_some(),
                Role::Secondary => kept.secondary.is_some(),
                Role::Accent => kept.accent.is_some(),
            };
            col = col.push(self.color_row(role, own));
            if self.look.open == Some(role) {
                col = col.push(self.picker_block(role));
            }
        }
        let any = !kept.is_default();
        col = col.push(space().height(4)).push(
            row![
                controls::action(format!("reset all {} colours", word(mode)), any.then_some(Message::Look(LookMsg::ResetAll))),
                space().width(Length::Fill),
            ]
            .align_y(Alignment::Center),
        );
        col = col.push(
            text("colours stay readable: the pickers only give backgrounds that keep text at 7:1 (dim 4.5:1) and accents at 3:1 on the background.")
                .type_size(theme::CAPTION)
                .color(theme::text_faint()),
        );
        col.push(space().height(10))
            .push(self.typography_section())
            .push(space().height(10))
            .push(self.note_colours_section())
            .push(space().height(10))
            .push(self.timing_section())
            .push(space().height(10))
            .push(self.curve_colour_section())
            .push(space().height(10))
            .push(self.auto_section())
            .push(space().height(6))
            .push(self.autorepeat_section())
            .push(space().height(6))
            .push(self.ripples_section())
            .into()
    }

    /// A to-do marked done: its ripples (see `todo_pick`) and its sound (see `chime`), each on
    /// (the default) or off.
    fn ripples_section(&self) -> Element<'_, Message> {
        let line = |label: &'static str, on: bool, msg: fn(bool) -> LookMsg| {
            let switch = controls::group([(true, "on"), (false, "off")].into_iter().map(|(v, w)| (w.to_string(), on == v, (on != v).then(|| Message::Look(msg(v))))).collect());
            row![text(label).type_size(TEXT_SM).color(theme::text_dim()).width(64), switch, space().width(Length::Fill)].spacing(8).padding([2, 6]).align_y(Alignment::Center)
        };
        Column::new()
            .spacing(4)
            .push(caption("to-do done"))
            .push(line("ripples", !self.look.prefs.ripples_off, LookMsg::Ripples))
            .push(line("sound", !self.look.prefs.chime_off, LookMsg::Chime))
            .push(text("calm rings across the window and a soft run up the key, on the\nscale preview's instrument.").type_size(theme::CAPTION).color(theme::text_faint()))
            .into()
    }

    /// The canvas's modulation curves' colour: a swatch each (the one in use ringed), its name.
    fn curve_colour_section(&self) -> Element<'_, Message> {
        use crate::model::theme::CurveColour;
        let now = self.look.prefs.curve_colour;
        let dark = theme::is_dark();
        let mut swatches = row![].spacing(4).align_y(Alignment::Center);
        for c in CurveColour::ALL {
            let ink = theme::curve_ink(c);
            let on = c == now;
            let dot = container(space().width(12).height(12)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(ink)),
                border: iced::Border { radius: 6.0.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let ring = container(dot).padding(3).style(move |_: &iced::Theme| container::Style {
                border: iced::Border { color: if on { theme::text() } else { iced::Color::TRANSPARENT }, width: 1.0, radius: 9.0.into() },
                ..container::Style::default()
            });
            let b = button(ring).padding(0).style(theme::icon_button(false)).on_press(Message::Look(LookMsg::CurveColour(c)));
            let tip = container(text(c.name(dark)).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            swatches = swatches.push(iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Top).gap(4));
        }
        Column::new()
            .spacing(4)
            .push(caption("modulation curves"))
            .push(
                row![
                    text("colour").type_size(TEXT_SM).color(theme::text_dim()).width(64),
                    swatches,
                    text(now.name(dark)).type_size(TEXT_SM).color(theme::text()),
                    space().width(Length::Fill)
                ]
                .spacing(8)
                .padding([2, 6])
                .align_y(Alignment::Center),
            )
            .push(text("canvas shapes made modulation curves are drawn dotted in it.").type_size(theme::CAPTION).color(theme::text_faint()))
            .into()
    }

    /// Auto-automate: on or off.
    fn auto_section(&self) -> Element<'_, Message> {
        let on = self.auto_on();
        let switch = controls::group(
            [(true, "on"), (false, "off")]
                .into_iter()
                .map(|(v, w)| (w.to_string(), on == v, Some(Message::Look(LookMsg::AutoAutomate(v)))))
                .collect(),
        );
        Column::new()
            .spacing(4)
            .push(caption("auto-automate"))
            .push(
                row![text("lanes").type_size(TEXT_SM).color(theme::text_dim()).width(64), switch, space().width(Length::Fill)]
                    .spacing(8)
                    .padding([2, 6])
                    .align_y(Alignment::Center),
            )
            .push(
                text(
                    "move a slider or pad in the inspector: a little scope opens under its row. pick beats (top) or bars \
                     (bottom) of what you did, hear it loop, keep it as a matrix take.",
                )
                    .type_size(theme::CAPTION)
                    .color(theme::text_faint()),
            )
            .into()
    }

    /// Autorepeat (see `autorepeat`): on the drum grids and the canvas, or off (the piano
    /// roll has its own toggle beside its bar buttons).
    fn autorepeat_section(&self) -> Element<'_, Message> {
        let on = !self.ar.off;
        let switch = controls::group(
            [(true, "on"), (false, "off")].into_iter().map(|(v, w)| (w.to_string(), on == v, (on != v).then_some(Message::ToggleAutorepeatOff))).collect(),
        );
        Column::new()
            .spacing(4)
            .push(caption("autorepeat"))
            .push(
                row![text("drums, canvas").type_size(TEXT_SM).color(theme::text_dim()).width(64), switch, space().width(Length::Fill)]
                    .spacing(8)
                    .padding([2, 6])
                    .align_y(Alignment::Center),
            )
            .push(
                text("draw a hit, a note or a shape: dashed ghosts repeat it to the bar's end. tab fills them, \
                      tab again fills every bar after. the piano roll's toggle is under its bar buttons.")
                    .type_size(theme::CAPTION)
                    .color(theme::text_faint()),
            )
            .push(self.wrap_draw_row())
            .into()
    }

    /// Wrap drawing round (see `wrap_draw`): on (the default) or off, under autorepeat.
    fn wrap_draw_row(&self) -> Element<'_, Message> {
        let on = self.wraps();
        let switch = controls::group(
            [(true, "on"), (false, "off")].into_iter().map(|(v, w)| (w.to_string(), on == v, (on != v).then_some(Message::ToggleWrapDraw))).collect(),
        );
        Column::new()
            .spacing(4)
            .push(caption("wrap drawing round the arrangement"))
            .push(
                row![text("canvas").type_size(TEXT_SM).color(theme::text_dim()).width(64), switch, space().width(Length::Fill)]
                    .spacing(8)
                    .padding([2, 6])
                    .align_y(Alignment::Center),
            )
            .push(
                text("draw on past the end: a faint extension follows, and on release\nwhat lies past the end wraps round to the start.")
                    .type_size(theme::CAPTION)
                    .color(theme::text_faint()),
            )
            .into()
    }

    /// Micro-timing: which marks show, and which way alt + scroll moves an offset.
    fn timing_section(&self) -> Element<'_, Message> {
        use crate::model::timing::Marks;
        let t = self.look.prefs.timing;
        let labelled = |label: &'static str, e: Element<'static, Message>| -> Element<'static, Message> {
            row![text(label).type_size(TEXT_SM).color(theme::text_dim()).width(64), e, space().width(Length::Fill)]
                .spacing(8)
                .padding([2, 6])
                .align_y(Alignment::Center)
                .into()
        };
        let marks = controls::group(Marks::ALL.into_iter().map(|m| (m.label().to_string(), t.marks == m, Some(Message::Look(LookMsg::Marks(m))))).collect());
        let scroll = controls::group(
            [(false, "normal"), (true, "flipped")]
                .into_iter()
                .map(|(f, w)| (w.to_string(), t.flipped == f, Some(Message::Look(LookMsg::TimingFlipped(f)))))
                .collect(),
        );
        Column::new()
            .spacing(4)
            .push(caption("timing"))
            .push(labelled("marks", marks))
            .push(labelled("scroll", scroll))
            .push(
                text("alt + scroll over a hit, note, shape or audio: its timing in ms (normal: up or right is later); with shift, it moves by the grid. alt + double-click: back to shuffle and autotouch. solid marks are yours, dashed ones automatic.")
                    .type_size(theme::CAPTION)
                    .color(theme::text_faint()),
            )
            .into()
    }

    /// The note colours: the systems with their colours, the depth, track or note.
    fn note_colours_section(&self) -> Element<'_, Message> {
        let n = self.look.prefs.note_colours;
        let mut col = Column::new().spacing(4).push(caption("note colours"));
        for s in System::ALL {
            let on = n.system == s;
            let mut strip = row![].spacing(2).align_y(Alignment::Center);
            for pc in 0..12u8 {
                let c = crate::ui::note_colour::treated(s, n.depth(), pc);
                strip = strip.push(container(space()).width(13).height(10).style(move |_| container::Style {
                    background: Some(Background::Color(c)),
                    border: Border { radius: 2.0.into(), ..Border::default() },
                    ..container::Style::default()
                }));
            }
            let label = row![
                text(s.label()).type_size(TEXT_SM).color(if on { theme::text() } else { theme::text_dim() }).width(64),
                strip,
                space().width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            col = col.push(button(label).padding([4, 6]).width(Length::Fill).style(theme::trigger(on)).on_press(Message::Look(LookMsg::System(s))));
        }
        let depth = row![
            text("depth").type_size(TEXT_SM).color(theme::text_dim()).width(64),
            iced::widget::slider(0.0..=1.0, n.depth(), |v| Message::Look(LookMsg::Depth(v)))
                .step(0.01_f32)
                .on_release(Message::Look(LookMsg::DepthDone))
                .style(theme::thin_slider),
            text(format!("{} %", n.depth)).type_size(theme::CAPTION).color(theme::text_dim()).width(38).align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(8)
        .padding([2, 6])
        .align_y(Alignment::Center);
        let by = controls::group(
            [ColourBy::Track, ColourBy::Note].into_iter().map(|b| (b.label().to_string(), n.by == b, Some(Message::Look(LookMsg::By(b))))).collect(),
        );
        let by = row![text("colour by").type_size(TEXT_SM).color(theme::text_dim()).width(64), by, space().width(Length::Fill)]
            .spacing(8)
            .padding([2, 6])
            .align_y(Alignment::Center);
        col.push(depth)
            .push(by)
            .push(
                text("canvas and arrangement: track colours, or each note in its system's colour (n). 100 % depth: the colours as the system defines them; any too dark or too light for the background is moved in lightness just enough to read (3:1).")
                    .type_size(theme::CAPTION)
                    .color(theme::text_faint()),
            )
            .into()
    }

    fn color_row(&self, role: Role, own: bool) -> Element<'_, Message> {
        let c = role.get(&self.palette);
        let open = self.look.open == Some(role);
        let chip = container(space()).width(22).height(16).style(move |_| container::Style {
            background: Some(Background::Color(c)),
            border: Border { color: theme::line_strong(), width: 1.0, radius: 4.0.into() },
            ..container::Style::default()
        });
        let label = row![
            chip,
            text(role.label()).type_size(TEXT_SM).color(theme::text()),
            space().width(Length::Fill),
            text(hex_of(c)).type_size(theme::CAPTION).color(if own { theme::text_dim() } else { theme::text_faint() }),
            controls::caret(open),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let trigger = button(label).padding([4, 6]).width(Length::Fill).style(theme::trigger(open)).on_press(Message::Look(LookMsg::Open(role)));
        if own {
            row![trigger, button(text("reset").type_size(theme::CAPTION)).padding([3, 8]).style(theme::pill).on_press(Message::Look(LookMsg::Reset(role)))]
                .spacing(6)
                .align_y(Alignment::Center)
                .into()
        } else {
            trigger.into()
        }
    }

    /// An open picker: the field, then the curated swatches (those the rules forbid shown
    /// crossed out, not pressable).
    fn picker_block(&self, role: Role) -> Element<'_, Message> {
        let picker = color_picker::view(self.palette, role, self.look.hue, move |i| Message::Look(LookMsg::Pick(role, i)));
        let now = role.get(&self.palette);
        let mut swatches = row![].spacing(6).align_y(Alignment::Center);
        for c in theme_rules::swatches(self.look.prefs.mode, role) {
            let ok = theme_rules::allows(&role.with(&self.palette, c), role);
            let on = hex_of(c) == hex_of(now);
            let chip = container(if ok { Element::from(space()) } else { text("╱").type_size(12).color(theme::text_dim()).center().into() })
                .width(20)
                .height(20)
                .center_x(20)
                .center_y(20)
                .style(move |_| container::Style {
                    background: Some(Background::Color(if ok { c } else { theme::mix(c, theme::popover_fill(), 0.65) })),
                    border: Border { color: if on { theme::text() } else { theme::line_strong() }, width: if on { 2.0 } else { 1.0 }, radius: 999.0.into() },
                    ..container::Style::default()
                });
            let b = button(chip).padding(0).style(theme::trigger(false));
            swatches = swatches.push(if ok { b.on_press(Message::Look(LookMsg::Swatch(role, c))) } else { b });
        }
        column![picker, swatches, text(rule_of(role)).type_size(theme::CAPTION).color(theme::text_faint())].spacing(8).padding([4, 2]).into()
    }
}

fn word(m: Mode) -> &'static str {
    match m {
        Mode::Dark => "dark",
        Mode::Light => "light",
    }
}

fn rule_of(role: Role) -> &'static str {
    match role {
        Role::Background => "hatched: text would not read on it",
        Role::Panel | Role::Secondary => "hatched: text would not read, or too far from the main background",
        Role::Accent => "hatched: too faint on the background, or its text would not read",
    }
}

fn hex_of(c: Color) -> String {
    crate::ui::palette::hex(c)
}

#[cfg(test)]
mod tests;
