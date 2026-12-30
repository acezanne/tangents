//! The settings' "look & feel" tab: light or dark, and per mode the four colours a person may
//! set (main background, panel background, secondary background, accent) and the main background's
//! gradient (plain, or to a second colour), each colour with its picker (see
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
use super::settings_panel as sp;
use super::{Message, Tangents};
use crate::model::note_colour::{ColourBy, System};
use crate::model::theme::{Mode, ModeColors, ThemePrefs, Transitions};
use crate::ui::color_picker::{self, PickerInput};
use crate::ui::controls;
use crate::ui::room3d::Gradient;
use crate::ui::theme::{self, Palette};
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
    /// The main background: plain, or a gradient to its second colour (in the mode shown).
    Gradient(Gradient),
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
    /// The canvas selection's colour (its box and the marquee; UI only).
    SelectionColour(crate::model::theme::CurveColour),
    /// The welcome screen's glow pad (see `ui::glow`).
    Glow(crate::ui::glow_pad::PadInput),
    /// The ripples of a to-do marked done on or off (see `todo_pick`).
    Ripples(bool),
    /// The completion sound: on or off.
    Chime(bool),
    /// Shapes from notes as curves (true) or steps (see `model::fit_curve`).
    ShapesAsCurves(bool),
    /// The canvas' ghost notes' opacity (0..1) while the slider is dragged; kept on release.
    Ghost(f32),
    GhostDone,
    /// The typography trial (see `look_type`).
    Type(super::look_type::TypeMsg),
    /// A long explanation's tldr; expanded to its full text, or folded back (see
    /// `settings_panel::tldr`).
    Note(&'static str),
    /// The typography group unfolded, or folded again.
    TypeFold,
    /// The transitions' speed (percent) and easing (percent) while a slider is dragged; kept on
    /// release (see `slide`). Reset: both to the designed pace.
    TransitionSpeed(f32),
    TransitionEasing(f32),
    TransitionsDone,
    TransitionsReset,
}

/// The theme as the prefs keep it, the picker open and its hue, the settings tab shown; the
/// long explanations expanded and whether the typography group is unfolded (all for the run:
/// every explanation starts as its tldr;, the typography folded).
#[derive(Debug, Clone, Default)]
pub struct LookState {
    pub prefs: ThemePrefs,
    pub open: Option<Role>,
    pub hue: f32,
    pub tab: SettingsTab,
    pub notes: Vec<&'static str>,
    pub type_open: bool,
}

/// A swatch for each of the canvas colours (see `CurveColour`), the one in use (`now`) ringed,
/// its name in a tip; a press sends `msg` with it. The curves' colour and the selection's.
fn colour_swatches<'a>(now: crate::model::theme::CurveColour, msg: fn(crate::model::theme::CurveColour) -> LookMsg) -> Element<'a, Message> {
    use crate::model::theme::CurveColour;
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
        let b = button(ring).padding(0).style(theme::icon_button(false)).on_press(Message::Look(msg(c)));
        let tip = container(text(c.name(dark)).type_size(sp::SMALL)).padding([4, 8]).style(theme::popover);
        swatches = swatches.push(iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Top).gap(4));
    }
    swatches.into()
}

/// The kept string for `role`.
fn slot(c: &mut ModeColors, role: Role) -> &mut Option<String> {
    match role {
        Role::Background => &mut c.background,
        Role::Background2 => &mut c.background2,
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
            // (The gradient's colour is dimmed and inert while the background is plain.)
            LookMsg::Open(Role::Background2) if self.palette.gradient == Gradient::Plain => {}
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
            LookMsg::Gradient(g) => {
                colors_mut(&mut self.look.prefs).gradient = (g != Gradient::Plain).then(|| g.label().to_string());
                if g == Gradient::Plain && self.look.open == Some(Role::Background2) {
                    self.look.open = None;
                }
                self.apply_look(true);
            }
            LookMsg::ResetAll => {
                if self.look.open == Some(Role::Background2) {
                    self.look.open = None;
                }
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
            LookMsg::ShapesAsCurves(on) => {
                self.look.prefs.shapes_as_steps = !on;
                self.save_look();
            }
            LookMsg::Ghost(v) => self.look.prefs.ghost_opacity = Some((v.clamp(0.0, 1.0) * 100.0).round() as u8),
            LookMsg::GhostDone => self.save_look(),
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
            LookMsg::SelectionColour(c) => {
                self.look.prefs.selection_colour = c;
                self.save_look();
            }
            // Live through the drag, kept when let go; a double click: home (no glow).
            LookMsg::Glow(PadInput::Move(at)) => self.look.prefs.glow = at,
            LookMsg::Glow(PadInput::Release) => self.save_look(),
            LookMsg::Type(t) => self.type_msg(t),
            LookMsg::Note(id) => {
                if let Some(i) = self.look.notes.iter().position(|n| *n == id) {
                    self.look.notes.remove(i);
                } else {
                    self.look.notes.push(id);
                }
            }
            LookMsg::TypeFold => self.look.type_open = !self.look.type_open,
            LookMsg::TransitionSpeed(v) => {
                self.look.prefs.transitions = Transitions { speed: (v.round().max(0.0) as u16), ..self.look.prefs.transitions }.clamped();
            }
            LookMsg::TransitionEasing(v) => {
                self.look.prefs.transitions = Transitions { easing: (v.round().clamp(0.0, 255.0) as u8), ..self.look.prefs.transitions }.clamped();
            }
            LookMsg::TransitionsDone => self.save_look(),
            LookMsg::TransitionsReset => {
                self.look.prefs.transitions = Transitions::default();
                self.save_look();
            }
            LookMsg::Glow(PadInput::Reset) => {
                self.look.prefs.glow = crate::model::theme::GlowPos::CENTRE;
                self.save_look();
            }
        }
    }

    /// The canvas selection's colour as drawn (its box, its grips, the marquee).
    pub(crate) fn selection_ink(&self) -> Color {
        theme::curve_ink(self.look.prefs.selection_colour)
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
        let d = role.unset(&self.palette);
        let kept = c.filter(|c| hex_of(*c) != hex_of(d)).map(hex_of);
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

    /// The look & feel tab: mode and colours, note colours, drawing, automation, timing, a to-do
    /// done, and (folded) the typography trial.
    pub(super) fn look_section(&self) -> Element<'_, Message> {
        sp::groups(vec![
            self.colours_group(),
            self.note_colours_section(),
            self.drawing_group(),
            self.automation_group(),
            self.timing_section(),
            self.ripples_section(),
            self.transitions_section(),
            self.typography_section(),
        ])
    }

    /// Light or dark, and the mode's colours (each with its picker), a reset.
    fn colours_group(&self) -> Element<'_, Message> {
        let mode = self.look.prefs.mode;
        let switch = controls::group_sm(
            [(Mode::Dark, "dark"), (Mode::Light, "light")]
                .into_iter()
                .map(|(m, word)| (word.to_string(), mode == m, Some(Message::Look(LookMsg::Mode(m)))))
                .collect(),
            sp::SMALL,
        );
        let mut rows = vec![sp::setting("mode", switch)];
        let kept = self.look.prefs.colors(mode).clone();
        let mut list = Column::new().spacing(2);
        for role in Role::ALL {
            let own = match role {
                Role::Background => kept.background.is_some(),
                Role::Background2 => kept.background2.is_some(),
                Role::Panel => kept.panel.is_some(),
                Role::Secondary => kept.secondary.is_some(),
                Role::Accent => kept.accent.is_some(),
            };
            if role == Role::Background2 {
                list = list.push(self.gradient_row());
            }
            list = list.push(self.color_row(role, own));
            if self.look.open == Some(role) {
                list = list.push(sp::indented(self.picker_block(role)));
            }
        }
        rows.push(list.into());
        let any = !kept.is_default();
        rows.push(sp::inset(controls::action_sm(format!("reset all {} colours", word(mode)), any.then_some(Message::Look(LookMsg::ResetAll)), sp::SMALL)));
        rows.push(self.tldr(
            "colours",
            "whatever you pick, text stays easy to read: colours that would not are left out.",
            "colours stay readable: the pickers only give backgrounds that keep text at 7:1 (dim 4.5:1) and accents at 3:1 on the background.",
        ));
        sp::group("theme", rows)
    }

    /// Drawing: autorepeat (see `autorepeat`) on the drum grids and the canvas, and in the piano
    /// rolls, each on or off; and wrapping drawing round (see
    /// `wrap_draw`), on (the default) or off; shapes from notes as curves (the default) or steps
    /// (see `stairs`).
    fn drawing_group(&self) -> Element<'_, Message> {
        let on = !self.ar.off;
        let autorepeat = controls::group_sm(
            [(true, "on"), (false, "off")].into_iter().map(|(v, w)| (w.to_string(), on == v, (on != v).then_some(Message::ToggleAutorepeatOff))).collect(),
            sp::SMALL,
        );
        let rolls = self.ar.roll_on;
        let in_rolls = controls::group_sm(
            [(true, "on"), (false, "off")]
                .into_iter()
                .map(|(v, w)| (w.to_string(), rolls == v, (rolls != v).then_some(Message::ToggleRollAutorepeat)))
                .collect(),
            sp::SMALL,
        );
        let wraps = self.wraps();
        let wrap = controls::group_sm(
            [(true, "on"), (false, "off")].into_iter().map(|(v, w)| (w.to_string(), wraps == v, (wraps != v).then_some(Message::ToggleWrapDraw))).collect(),
            sp::SMALL,
        );
        let curves = !self.look.prefs.shapes_as_steps;
        let from_notes = controls::group_sm(
            [(true, "curve"), (false, "steps")]
                .into_iter()
                .map(|(v, w)| (w.to_string(), curves == v, (curves != v).then_some(Message::Look(LookMsg::ShapesAsCurves(v)))))
                .collect(),
            sp::SMALL,
        );
        let ghost = iced::widget::slider(0.0..=1.0, self.look.prefs.ghost(), |v| Message::Look(LookMsg::Ghost(v)))
            .step(0.01_f32)
            .on_release(Message::Look(LookMsg::GhostDone))
            .style(theme::thin_slider);
        sp::group(
            "drawing",
            vec![
                sp::setting("autorepeat", autorepeat),
                sp::setting("in piano rolls", in_rolls),
                self.tldr(
                    "autorepeat",
                    "what you draw on the drum grids, the canvas and in piano rolls repeats as dashed ghosts; tab fills them.",
                    "draw a hit, a note or a shape: dashed ghosts repeat it to the bar's end. tab fills them, \
                     tab again fills every bar after. piano rolls have a switch of their own.",
                ),
                sp::setting("wrap round", wrap),
                sp::note("draw on past the end: a faint extension follows, and on release what lies past the end wraps round to the start."),
                sp::setting("shapes from notes", from_notes),
                sp::note("midi and audio extract and the canvas margin: a smooth curve with the fewest points that plays the same notes, or steps."),
                sp::setting_valued("selection colour", colour_swatches(self.look.prefs.selection_colour, LookMsg::SelectionColour), self.look.prefs.selection_colour.name(theme::is_dark())),
                sp::note("the canvas selection's dotted box, its grips and the marquee."),
                sp::setting_valued("ghost note opacity", ghost, format!("{:.0} %", self.look.prefs.ghost() * 100.0)),
                sp::note("the faint notes a shape plays, drawn flat under it. 0 hides them."),
            ],
        )
    }

    /// Automation: auto-automate on or off (where the app has it: see
    /// `autoauto::AUTO_AUTOMATE_AVAILABLE`), the events lane, and the canvas's modulation curves' colour (a swatch
    /// each, the one in use ringed, its name).
    fn automation_group(&self) -> Element<'_, Message> {
        let now = self.look.prefs.curve_colour;
        let dark = theme::is_dark();
        let swatches = colour_swatches(now, LookMsg::CurveColour);
        let mut rows = Vec::new();
        if self.auto.available {
            let on = self.auto_on();
            let auto = controls::group_sm(
                [(true, "on"), (false, "off")]
                    .into_iter()
                    .map(|(v, w)| (w.to_string(), on == v, Some(Message::Look(LookMsg::AutoAutomate(v)))))
                    .collect(),
                sp::SMALL,
            );
            rows.push(sp::setting("auto-automate", auto));
            rows.push(self.tldr(
                "auto-automate",
                "move a slider or pad in the inspector: a small scope catches it to loop and keep.",
                "move a slider or pad in the inspector: a little scope opens under its row. pick beats (top) or bars \
                 (bottom) of what you did, hear it loop, keep it as a matrix take.",
            ));
        }
        rows.push(sp::setting("events lane", self.events_shown_switch()));
        rows.extend(self.events_audio_rows());
        rows.push(sp::setting_valued("curve colour", swatches, now.name(dark)));
        rows.push(sp::note("canvas shapes made modulation curves are drawn dotted in it."));
        sp::group("automation", rows)
    }

    /// A to-do marked done: its ripples (see `todo_pick`) and its sound (see `chime`), each on
    /// (the default) or off.
    fn ripples_section(&self) -> Element<'_, Message> {
        let line = |label: &'static str, on: bool, msg: fn(bool) -> LookMsg| {
            let switch = controls::group_sm(
                [(true, "on"), (false, "off")].into_iter().map(|(v, w)| (w.to_string(), on == v, (on != v).then(|| Message::Look(msg(v))))).collect(),
                sp::SMALL,
            );
            sp::setting(label, switch)
        };
        sp::group(
            "to-do done",
            vec![
                line("ripples", !self.look.prefs.ripples_off, LookMsg::Ripples),
                line("sound", !self.look.prefs.chime_off, LookMsg::Chime),
                sp::note("calm rings across the window and a soft run up the key, on the scale preview's instrument."),
            ],
        )
    }

    /// The transitions between screens: their speed and easing (sliders, live; kept on
    /// release), a reset to the designed pace.
    fn transitions_section(&self) -> Element<'_, Message> {
        let t = self.look.prefs.transitions;
        let speed = iced::widget::slider(f32::from(Transitions::SPEED_MIN)..=f32::from(Transitions::SPEED_MAX), f32::from(t.speed), |v| {
            Message::Look(LookMsg::TransitionSpeed(v))
        })
        .step(5.0_f32)
        .on_release(Message::Look(LookMsg::TransitionsDone))
        .style(theme::thin_slider);
        let easing = iced::widget::slider(0.0..=100.0, f32::from(t.easing), |v| Message::Look(LookMsg::TransitionEasing(v)))
            .step(1.0_f32)
            .on_release(Message::Look(LookMsg::TransitionsDone))
            .style(theme::thin_slider);
        let tip = crate::ui::audio_header::tip;
        sp::group(
            "transitions",
            vec![
                sp::setting_valued("speed", tip(speed.into(), "how fast screens change · 100 %: as designed"), format!("{} %", t.speed)),
                sp::setting_valued("easing", tip(easing.into(), "0: linear · 50: as designed · 100: a soft landing"), format!("{} %", t.easing)),
                sp::note("the screens' slides, the logo's line and the piano room's entrance."),
                sp::inset(controls::action_sm("reset transitions", (!t.is_default()).then_some(Message::Look(LookMsg::TransitionsReset)), sp::SMALL)),
            ],
        )
    }

    /// Micro-timing: which marks show, and which way alt + scroll moves an offset.
    fn timing_section(&self) -> Element<'_, Message> {
        use crate::model::timing::Marks;
        let t = self.look.prefs.timing;
        let marks = controls::group_sm(Marks::ALL.into_iter().map(|m| (m.label().to_string(), t.marks == m, Some(Message::Look(LookMsg::Marks(m))))).collect(), sp::SMALL);
        let scroll = controls::group_sm(
            [(false, "normal"), (true, "flipped")]
                .into_iter()
                .map(|(f, w)| (w.to_string(), t.flipped == f, Some(Message::Look(LookMsg::TimingFlipped(f)))))
                .collect(),
            sp::SMALL,
        );
        sp::group(
            "timing",
            vec![
                sp::setting("marks", marks),
                sp::setting("scroll", scroll),
                self.tldr(
                    "timing",
                    "alt + scroll nudges a hit, note, shape or audio by milliseconds; add shift for the grid.",
                    "alt + scroll over a hit, note, shape or audio: its timing in ms (normal: up or right is later); with shift, it moves by the grid. alt + double-click: back to shuffle and autotouch. solid marks are yours, dashed ones automatic. a canvas note handle shows its own timing as its dot off-centre: early left, late right. shift + scroll over a note handle, or shift + drag it up or down: an off-scale note (a colour ring, a triangle pointing the way); back on its line it is gone.",
                ),
            ],
        )
    }

    /// The note colours: the systems with their colours, the depth, track or note.
    fn note_colours_section(&self) -> Element<'_, Message> {
        let n = self.look.prefs.note_colours;
        let mut list = Column::new().spacing(2);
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
                text(s.label()).type_size(sp::BODY).color(if on { theme::text() } else { theme::text_dim() }).width(sp::LABEL_W),
                strip,
                space().width(Length::Fill),
            ]
            .spacing(sp::COL_GAP)
            .align_y(Alignment::Center);
            list = list.push(button(label).padding([4.0, sp::INSET]).width(Length::Fill).style(theme::trigger(on)).on_press(Message::Look(LookMsg::System(s))));
        }
        let depth = iced::widget::slider(0.0..=1.0, n.depth(), |v| Message::Look(LookMsg::Depth(v)))
            .step(0.01_f32)
            .on_release(Message::Look(LookMsg::DepthDone))
            .style(theme::thin_slider);
        let by = controls::group_sm(
            [ColourBy::Track, ColourBy::Note].into_iter().map(|b| (b.label().to_string(), n.by == b, Some(Message::Look(LookMsg::By(b))))).collect(),
            sp::SMALL,
        );
        sp::group(
            "note colours",
            vec![
                list.into(),
                sp::setting_valued("depth", depth, format!("{} %", n.depth)),
                sp::setting("colour by", by),
                self.tldr(
                    "note-colours",
                    "colour notes by track or by pitch (key n); depth sets how strongly the system shows.",
                    "canvas and arrangement: track colours, or each note in its system's colour (n). 100 % depth: the colours as the system defines them; any too dark or too light for the background is moved in lightness just enough to read (3:1).",
                ),
            ],
        )
    }

    /// The main background's gradient, as the piano room's: plain, top to bottom, or from the
    /// middle out.
    fn gradient_row(&self) -> Element<'_, Message> {
        let now = self.palette.gradient;
        let switch = controls::group_sm(
            Gradient::ALL.into_iter().map(|g| (g.label().to_string(), g == now, Some(Message::Look(LookMsg::Gradient(g))))).collect(),
            sp::SMALL,
        );
        let words = "the main background: one colour, or a gradient to the gradient colour (top to bottom, or from the middle out)";
        sp::setting("gradient", crate::ui::audio_header::tip(switch, words))
    }

    fn color_row(&self, role: Role, own: bool) -> Element<'_, Message> {
        let open = self.look.open == Some(role);
        let msgs = (Message::Look(LookMsg::Open(role)), Message::Look(LookMsg::Reset(role)));
        let c = role.get(&self.palette);
        let live = role != Role::Background2 || self.palette.gradient != Gradient::Plain;
        swatch_row(if live { c } else { theme::fade(c, controls::DISABLED) }, role.label(), own, open, msgs, None)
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
        column![picker, swatches, text(rule_of(role)).type_size(sp::SMALL).color(theme::text_faint())].spacing(8).padding([6, 0]).into()
    }
}

/// A colour's row (the theme's colours here, the piano room's in its panel): its chip, its
/// label, its hex (dim when set, faint at its default), the caret that opens its picker
/// (the first of `msgs`), and a reset (the second) while it is not its default. `small`: in a
/// smaller panel's type (that size, the label dim, a narrow inset), not the settings'.
pub(super) fn swatch_row<'a>(c: Color, label: &'a str, own: bool, open: bool, msgs: (Message, Message), small: Option<f32>) -> Element<'a, Message> {
    let (open_msg, reset_msg) = msgs;
    let chip = container(space()).width(22).height(16).style(move |_| container::Style {
        background: Some(Background::Color(c)),
        border: Border { color: theme::line_strong(), width: 1.0, radius: 4.0.into() },
        ..container::Style::default()
    });
    let label = row![
        chip,
        text(label).type_size(small.unwrap_or(sp::BODY)).color(if small.is_some() { theme::text_dim() } else { theme::text() }),
        space().width(Length::Fill),
        text(hex_of(c)).type_size(sp::SMALL).font(theme::light()).color(if own { theme::text_dim() } else { theme::text_faint() }),
        controls::caret(open),
    ]
    .spacing(sp::COL_GAP)
    .align_y(Alignment::Center);
    let inset = if small.is_some() { 4.0 } else { sp::INSET };
    let trigger = button(label).padding([5.0, inset]).width(Length::Fill).style(theme::trigger(open)).on_press(open_msg);
    if own {
        row![trigger, controls::action_sm("reset", Some(reset_msg), sp::SMALL)].spacing(6).align_y(Alignment::Center).into()
    } else {
        trigger.into()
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
        Role::Background | Role::Background2 => "hatched: text would not read on it",
        Role::Panel | Role::Secondary => "hatched: text would not read, or too far from the main background",
        Role::Accent => "hatched: too faint on the background, or its text would not read",
    }
}

fn hex_of(c: Color) -> String {
    crate::ui::palette::hex(c)
}

#[cfg(test)]
mod tests;
