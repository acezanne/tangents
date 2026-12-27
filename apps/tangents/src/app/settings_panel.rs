//! The settings panel: the toolbar's gear (or ⌘ , / ctrl ,) opens it, again closes it, as do
//! escape and its close button.
//!
//! At the top the word "settings" in the welcome wordmark's neon (see [`Header`]), then the
//! three tabs across the whole width, free-floating words with an icon each over one thin rule,
//! the shown tab's stretch of it lit in the accent. Under them the tab's groups, scrolling where
//! the window is short.
//!
//! **One grid** for every tab: a group is a small heading (with a hairline running out to the
//! right) over its rows; a row is a label column ([`LABEL_W`]), a control column and, where
//! there is one, a value column ([`VALUE_W`]), all inset by [`INSET`]. Sub-options sit one
//! [`INDENT`] in, their label column that much narrower, so the controls stay on one line.
//! Lists of toggles and choices are full-width rows whose words start at the same inset.
//!
//! **Type**: nothing in the panel is smaller than [`SMALL`] (12 points at 100 %, scaled by the
//! typography trial like all text: see `theme::sz`). Labels and values are [`BODY`].
//!
//! **Long explanations** (more than two rows at the panel's width) show as a written two-row
//! summary after a `tldr;` label; a click shows the full text under it, another folds it again
//! (see [`tldr`]; which are open is remembered for the run).

use super::look_feel::{LookMsg, SettingsTab};
use super::{Message, Tangents};
use crate::state::Popup;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme::{self, Typeset as _};
use iced::advanced::text::Paragraph as _;
use iced::alignment::Vertical;
use iced::widget::canvas::{self, Cache, Frame, Geometry, Text};
use iced::widget::{Column, Row, button, column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::cell::Cell;

/// The panel's width (content and padding).
pub const PANEL_W: f32 = 404.0;
/// The panel's padding.
const PAD: f32 = 16.0;

/// The text sizes: the floor (notes, readouts, headings), labels and values, the `tldr;` label,
/// the tabs, and the header's word.
pub const SMALL: f32 = theme::TEXT_SM;
pub const BODY: f32 = theme::TEXT_MD;
pub const TLDR: f32 = 14.0;
pub const TAB: f32 = 15.0;
pub const HEADER: f32 = 24.0;
const _: () = assert!(SMALL >= 12.0 && BODY > SMALL && TLDR > BODY && TAB > TLDR);

/// The grid: every row's inset at both sides, the label column, the value column, the space
/// between columns; one indent step for sub-options; the space between rows and between groups.
pub const INSET: f32 = 8.0;
pub const LABEL_W: f32 = 122.0;
pub const VALUE_W: f32 = 44.0;
pub const COL_GAP: f32 = 10.0;
pub const INDENT: f32 = 16.0;
pub const ROW_GAP: f32 = 6.0;
pub const GROUP_GAP: f32 = 24.0;
/// A chooser's value inside its button.
const CHOOSER_PAD_X: f32 = 8.0;
/// A row's least height (a control's).
const ROW_H: f32 = 28.0;
/// The `tldr;` label's column.
const TLDR_W: f32 = 46.0;
/// The header's height.
const HEADER_H: f32 = 40.0;

// ---- the grid's pieces --------------------------------------------------------------------

/// A group's heading: small words in the heading role, a hairline out to the right.
pub fn heading<'a>(words: impl Into<String>) -> Element<'a, Message> {
    let rule = container(space().height(1)).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
    row![text(words.into()).type_size(SMALL).font(theme::heading()).color(theme::text_faint()).wrapping(text::Wrapping::None), rule]
        .spacing(10)
        .align_y(Alignment::Center)
        .padding(Padding { left: INSET, right: INSET, ..Padding::ZERO })
        .into()
}

/// A group: its heading over its rows.
pub fn group<'a>(words: impl Into<String>, rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    column![heading(words), Column::with_children(rows).spacing(ROW_GAP)].spacing(ROW_GAP + 4.0).into()
}

/// The groups of a tab, [`GROUP_GAP`] apart.
pub fn groups(groups: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    Column::with_children(groups).spacing(GROUP_GAP).into()
}

/// A label in the label column's words.
pub fn label<'a>(words: impl Into<String>) -> Element<'a, Message> {
    text(words.into()).type_size(BODY).color(theme::text_dim()).wrapping(text::Wrapping::None).into()
}

/// A value in the value column's words (right-aligned there).
pub fn value<'a>(words: impl Into<String>) -> Element<'a, Message> {
    text(words.into()).type_size(SMALL).font(theme::light()).color(theme::text_dim()).wrapping(text::Wrapping::None).into()
}

/// A row on the grid, `depth` indents in: label, control, and the value column if `value`.
fn grid_row<'a>(depth: u8, label_e: Element<'a, Message>, control: Element<'a, Message>, value: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let indent = INDENT * f32::from(depth);
    // (A zero-width strut keeps every row at least a control's height.)
    let mut r = row![container(label_e).width(LABEL_W - indent), container(control).width(Length::Fill)].spacing(COL_GAP).align_y(Alignment::Center);
    if let Some(v) = value {
        r = r.push(container(v).width(VALUE_W).align_x(Alignment::End));
    }
    container(row![space().width(0).height(ROW_H), r].align_y(Alignment::Center))
        .padding(Padding { left: INSET + indent, right: INSET, ..Padding::ZERO })
        .into()
}

/// A row: `label`, then `control` (the rest of the width).
pub fn setting<'a>(words: impl Into<String>, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    grid_row(0, label(words), control.into(), None)
}

/// A row with a value at its end (a slider's readout).
pub fn setting_valued<'a>(words: impl Into<String>, control: impl Into<Element<'a, Message>>, v: impl Into<String>) -> Element<'a, Message> {
    grid_row(0, label(words), control.into(), Some(value(v)))
}

/// A row whose label column holds `words` and whose control column holds `e` (readouts).
/// (Its words start where a chooser's value does, inside the chooser's padding.)
pub fn readout<'a>(words: impl Into<String>, e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let e = container(e).padding(Padding { left: CHOOSER_PAD_X, ..Padding::ZERO });
    grid_row(0, text(words.into()).type_size(SMALL).color(theme::text_faint()).into(), e.into(), None)
}

/// Anything under its parent, one [`INDENT`] in (an open picker, the remote's code).
pub fn indented<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(e).padding(Padding { left: INSET + INDENT, right: INSET, ..Padding::ZERO }).width(Length::Fill).into()
}

/// Anything at the rows' inset (a lone action, a list).
pub fn inset<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(e).padding(Padding { left: INSET, right: INSET, ..Padding::ZERO }).width(Length::Fill).into()
}

/// Under the control column (a chooser's open list).
pub fn under_control<'a>(e: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(e).padding(Padding { left: INSET + LABEL_W + COL_GAP, right: INSET, ..Padding::ZERO }).width(Length::Fill).into()
}

/// A short note (two rows at most), faint, at the rows' inset.
pub fn note<'a>(words: impl Into<String>) -> Element<'a, Message> {
    inset(text(words.into()).type_size(SMALL).color(theme::text_faint()))
}

/// A line of a list: a full-width row, lit while `on`, its words at the rows' inset.
pub fn list_row<'a>(content: impl Into<Element<'a, Message>>, on: bool, press: Message) -> Element<'a, Message> {
    button(content).padding([4.0, INSET]).width(Length::Fill).style(crate::ui::controls::toggle_style(on)).on_press(press).into()
}

/// A toggle as the settings' lists have them: its LED lit while on, then its words.
pub fn toggle_line<'a>(words: impl Into<String>, on: bool, press: Message) -> Element<'a, Message> {
    let line = row![
        crate::ui::controls::led(on, theme::accent(), true),
        text(words.into()).type_size(BODY).color(if on { theme::text() } else { theme::text_dim() })
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    list_row(line, on, press)
}

/// A sub-option's toggle line: one [`INDENT`] in.
pub fn sub_toggle_line<'a>(words: impl Into<String>, on: bool, press: Message) -> Element<'a, Message> {
    container(toggle_line(words, on, press)).padding(Padding { left: INDENT, ..Padding::ZERO }).into()
}

/// A chooser's row: `cap` in the label column, its value and caret as the control (the list
/// opens under it, see [`under_control`]).
pub fn chooser<'a>(cap: &'a str, v: String, open: bool, on: Message) -> Element<'a, Message> {
    chooser_maybe(cap, v, open, Some(on))
}

/// [`chooser`] that does not open while `on` is `None` (dim: the value is set elsewhere).
pub fn chooser_maybe<'a>(cap: &'a str, v: String, open: bool, on: Option<Message>) -> Element<'a, Message> {
    let content = row![text(v).type_size(BODY).font(theme::light()).wrapping(text::Wrapping::None), crate::ui::controls::caret(open)]
        .spacing(6)
        .align_y(Alignment::Center);
    setting(cap, button(content).padding([5.0, CHOOSER_PAD_X]).style(theme::trigger(open)).on_press_maybe(on))
}

/// The quiet press of a text block: no ground at rest, a faint one under the pointer.
fn quiet(_: &Theme, status: button::Status) -> button::Style {
    let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hot.then(|| Background::Color(theme::fade(theme::text(), 0.04))),
        text_color: theme::text(),
        border: Border { radius: theme::RADIUS_SM.into(), ..Border::default() },
        ..button::Style::default()
    }
}

/// A long explanation, folded: `tldr;` (a little larger, semibold) and the written `summary`
/// (two rows at most) beside it, a small chevron at the end; a click unfolds `full` under the
/// summary, another folds it again. `id` names it in [`LookState::notes`](super::look_feel::LookState).
pub fn tldr<'a>(open: bool, id: &'static str, summary: &'static str, full: &'static str) -> Element<'a, Message> {
    let mark = text("tldr;").type_size(TLDR).font(theme::name()).color(theme::text()).wrapping(text::Wrapping::None);
    let chevron = container(icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 9.0, if open { theme::text_dim() } else { theme::text_faint() }))
        .padding(Padding { top: 4.0, ..Padding::ZERO });
    let words = row![text(summary).type_size(BODY).color(theme::text_dim()).width(Length::Fill), chevron].spacing(8);
    let mut body = Column::new().spacing(8).width(Length::Fill).push(words);
    if open {
        body = body.push(text(full).type_size(SMALL).color(theme::text_faint()));
    }
    // The summary a point lower: its first row's baseline on the label's.
    let body = container(body).padding(Padding { top: 1.0, ..Padding::ZERO });
    let content = row![container(mark).width(TLDR_W), body].spacing(6).align_y(Alignment::Start);
    let b = button(content).padding([4.0, INSET]).width(Length::Fill).style(quiet).on_press(Message::Look(LookMsg::Note(id)));
    super::panel::unfolding(format!("tldr.{id}"), open, b)
}

/// A folding group's heading: a chevron (right: folded, down: open), its words, the hairline.
pub fn disclosure<'a>(words: &'static str, open: bool, press: Message) -> Element<'a, Message> {
    let rule = container(space().height(1)).width(Length::Fill).height(1).style(theme::hairline(theme::line()));
    let r = row![
        icon(if open { Icon::ChevronDown } else { Icon::ChevronRight }, 10.0, theme::text_dim()),
        text(words).type_size(SMALL).font(theme::heading()).color(if open { theme::text_dim() } else { theme::text_faint() }),
        rule
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    button(r).padding([4.0, INSET - 2.0]).width(Length::Fill).style(quiet).on_press(press).into()
}

impl Tangents {
    /// A long explanation by `id`, folded or open as the run has it.
    pub(super) fn tldr(&self, id: &'static str, summary: &'static str, full: &'static str) -> Element<'_, Message> {
        tldr(self.look.notes.contains(&id), id, summary, full)
    }

    /// The panel: the header, the tabs, the shown tab's groups (scrolling where the window is
    /// short).
    /// The panel hanging from the corner's gear (the welcome screen's, the piano room's).
    pub(super) fn settings_panel(&self) -> Element<'_, Message> {
        container(self.settings_ground()).width(PANEL_W).style(theme::dialog).into()
    }

    /// The panel off the main screen's right edge (see `settings_side`): as tall as its room.
    pub(super) fn settings_panel_side(&self) -> Element<'_, Message> {
        container(self.settings_ground()).width(PANEL_W).height(Length::Fill).style(theme::dialog).into()
    }

    /// The panel's content over its pinstriped ground.
    fn settings_ground(&self) -> Element<'_, Message> {
        iced::widget::stack![self.settings_content()].push_under(super::settings_side::pinstripes()).into()
    }

    fn settings_content(&self) -> Element<'_, Message> {
        let body = match self.look.tab {
            SettingsTab::AudioMidi => self.audio_midi_tab(),
            SettingsTab::LookFeel => self.look_section(),
            SettingsTab::HelpCredits => self.help_tab(),
        };
        let body = theme::scroll(container(body).padding(Padding { top: 6.0, bottom: 8.0, left: 0.0, right: theme::SCROLL_GUTTER + 4.0 }));
        let content = column![self.settings_header(), self.settings_tabs(), body].spacing(14).width(Length::Fill);
        container(content).padding(Padding { top: 10.0, bottom: PAD - 4.0, left: PAD, right: PAD - 4.0 }).width(Length::Fill).into()
    }

    /// The header: the neon word, the close button at the right.
    fn settings_header(&self) -> Element<'_, Message> {
        let mark = canvas::Canvas::new(Header).width(Length::Fill).height(HEADER_H);
        let close = button(container(icon(Icon::Reset, 12.0, theme::text_dim())).center(Length::Fill))
            .width(26)
            .height(26)
            .padding(0)
            .style(theme::icon_button(false))
            .on_press(Message::Toggle(Popup::Settings));
        row![mark, crate::ui::audio_header::tip(close.into(), "close · esc")].align_y(Alignment::Center).into()
    }

    /// The tabs: across the whole width, each a third, an icon and its words over the rule.
    fn settings_tabs(&self) -> Element<'_, Message> {
        let mut r = Row::new().width(Length::Fill);
        for t in SettingsTab::ALL {
            r = r.push(tab(t, self.look.tab == t));
        }
        r.into()
    }

    /// Help & credits: the keys, about (and the credits), the log.
    fn help_tab(&self) -> Element<'_, Message> {
        let keys = [
            ("space", "play / pause"),
            ("d  v", "draw / select"),
            ("⌘z  ⇧⌘z", "undo / redo"),
            ("⌘a", "select all"),
            ("⌫", "delete"),
            ("← →", "move by grid (⇧ beat)"),
            ("↑ ↓", "semitone (⇧ octave)"),
            ("", "lane points: value (⇧ ×10)"),
            ("click", "keys follow the editor clicked last"),
            ("⌥ drag", "lane points off the grid"),
            ("⌘ + wheel", "zoom"),
            ("b  l  c  w  r", "brush / line / curve / wave / block chord"),
            ("k", "knife: cut shapes, halve hits and notes"),
            ("left+right", "click on the editors: select / last tool; held: pick"),
            ("q", "the same: tap to toggle, hold and move to pick"),
            ("s", "snap"),
            ("n", "track / note colours"),
            ("key left of 1", "hold: aux returns only"),
            ("↩  esc", "finish / cancel a curve"),
            ("tab", "fill autorepeat's ghosts, else roll / canvas"),
            ("⌃tab  ⇧⌃tab", "next / previous channel"),
            ("⇧⌘t", "create a to-do (drag or click)"),
            (SETTINGS_KEY, "settings (again: close)"),
            (super::nav::BACK_KEY, "back toward the welcome screen"),
            (super::nav::FORWARD_KEY, "forward to the screen just left"),
            (super::nav::SCREEN_KEYS, "welcome / piano room / main screen"),
        ];
        let keys = keys.iter().fold(Column::new().spacing(3), |c, (k, what)| {
            c.push(inset(row![
                container(text(*k).type_size(SMALL).color(theme::text()).wrapping(text::Wrapping::None)).width(LABEL_W),
                text(*what).type_size(SMALL).color(theme::text_dim())
            ]
            .spacing(COL_GAP)))
        });
        let credits = row![
            crate::ui::controls::action_sm("credits", Some(Message::Credits(super::credits::CreditsMsg::Open)), SMALL),
            text("who made tangents, and what it carries").type_size(SMALL).color(theme::text_faint()).wrapping(text::Wrapping::None)
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let about = vec![
            inset(text("tangents: a playful, minimal sketchbook for electronic music").type_size(BODY).color(theme::text_dim())),
            note(format!("version {} · licence {}", crate::version::version_string(), env!("CARGO_PKG_LICENSE").to_lowercase())),
            container(inset(credits)).padding(Padding { top: 4.0, ..Padding::ZERO }).into(),
        ];
        let mut all = vec![group("keys", vec![keys.into()]), group("about", about)];
        if let Some(store) = &self.projects.store {
            // The data folder in use, and whether it is the portable one beside the app.
            let d = store.data();
            let portable = if crate::portable::is(d) { " · portable" } else { "" };
            all.push(group(
                "data folder",
                vec![
                    note(format!("{}{portable}", d.display())),
                    inset(
                        row![
                            crate::ui::controls::action_sm("open data folder", Some(Message::OpenDataFolder), SMALL),
                            crate::ui::controls::action_sm("setup…", Some(Message::Setup(super::setup_view::SetupMsg::Open)), SMALL)
                        ]
                        .spacing(10),
                    ),
                ],
            ));
        }
        if let Some(d) = self.log_folder() {
            all.push(group(
                "log",
                vec![
                    note(d.display().to_string()),
                    inset(crate::ui::controls::action_sm("open log folder", Some(Message::OpenLogFolder), SMALL)),
                ],
            ));
        }
        groups(all)
    }

    /// Audio & midi: the audio device, midi outputs and inputs, gamepads, and the phone or
    /// browser remote (its code only while it is on).
    fn audio_midi_tab(&self) -> Element<'_, Message> {
        let enabled = self.midi.enabled();
        let mut midi: Vec<Element<'_, Message>> = Vec::new();
        let mut listed: Vec<String> = match &self.midi.ports {
            Some(Ok(l)) => l.clone(),
            _ => Vec::new(),
        };
        for p in &enabled {
            if !listed.contains(p) {
                listed.push(p.clone());
            }
        }
        for p in listed {
            let there = matches!(&self.midi.ports, Some(Ok(l)) if l.contains(&p));
            let on = enabled.contains(&p);
            let words = if there { p.to_lowercase() } else { format!("{} · not connected", p.to_lowercase()) };
            midi.push(toggle_line(words, on, Message::Midi(super::midi::MidiMsg::Enable(p))));
        }
        let none = match &self.midi.ports {
            Some(Err(e)) => Some(e.to_lowercase()),
            Some(Ok(l)) if l.is_empty() && enabled.is_empty() => Some("no midi outputs found".into()),
            None => Some("looking for midi outputs…".into()),
            _ => None,
        };
        if let Some(n) = none {
            midi.push(note(n));
        }
        midi.push(note("outputs the tracks may send to."));
        let mut remote = vec![setting("remote", self.phone_button_sized(BODY)), note("a phone or browser on the same wi-fi")];
        if let Some(block) = self.phone_block_sized(SMALL) {
            remote.push(indented(block));
        }
        groups(vec![
            group("audio", vec![self.audio_section()]),
            self.audio_files_group(),
            group("midi", midi),
            group("midi inputs", vec![self.midi_inputs_section()]),
            group("gamepads", vec![self.gamepads_section()]),
            group("phone / browser remote", remote),
        ])
    }
}

/// Every long explanation's id (see [`tldr`]), in the order the tabs show them.
pub const TLDRS: [&str; 5] = ["colours", "note-colours", "autorepeat", "auto-automate", "timing"];

/// The settings' shortcut as the keys list writes it.
const SETTINGS_KEY: &str = if cfg!(target_os = "macos") { "⌘ ," } else { "⌃ ," };

/// A tab: its icon and words, centred, over its third of the rule (lit in the accent while
/// shown); the words brighten under the pointer.
fn tab<'a>(t: SettingsTab, on: bool) -> Element<'a, Message> {
    let ink = if on { theme::text() } else { theme::text_dim() };
    let words = row![icon(t.icon(), sz_icon(), ink), text(t.label()).type_size(TAB).wrapping(text::Wrapping::None)].spacing(7).align_y(Alignment::Center);
    word_tab(words.into(), on, Some(Message::Look(LookMsg::Tab(t))))
}

/// A tab in the settings' style (the inspector's sound and fx share it): `words` centred over
/// its stretch of one thin rule, lit in the accent while `on`; the words brighten under the
/// pointer. No `press`: a heading only (as the inspector's two columns have them).
pub(super) fn word_tab<'a>(words: Element<'a, Message>, on: bool, press: Option<Message>) -> Element<'a, Message> {
    let rule: Element<'a, Message> = if on {
        container(space().height(2)).width(Length::Fill).height(2).style(|_: &Theme| container::Style {
            background: Some(Background::Color(theme::accent())),
            border: Border { radius: 1.0.into(), ..Border::default() },
            ..container::Style::default()
        })
        .into()
    } else {
        container(container(space().height(1)).width(Length::Fill).height(1).style(theme::hairline(theme::line_strong())))
            .width(Length::Fill)
            .height(2)
            .align_y(Vertical::Bottom)
            .into()
    };
    let content = column![container(words).center_x(Length::Fill), rule].spacing(10).width(Length::Fill);
    button(content)
        .padding(0)
        .width(Length::Fill)
        .style(move |_: &Theme, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style { text_color: if on || hot { theme::text() } else { theme::text_dim() }, ..button::Style::default() }
        })
        .on_press_maybe(press)
        .into()
}

/// The tabs' icon size, with the text's scale.
fn sz_icon() -> f32 {
    theme::sz(15.0)
}

// ---- the header -------------------------------------------------------------------------------

/// The header's word: "settings" set in the names' semibold, its letters a little apart, each in
/// the wordmark's gradient (cyan into violet along the word) as a neon tube is: soft halos under
/// a bright core (in the light mode the inks deepened, the halos fainter). The home button's
/// small squiggle stands before it, the tube itself. The wordmark is a hand-traced line that can
/// only say "tangents", so the word is type with the wordmark's ink and glow.
struct Header;

/// The word.
pub const HEADER_WORD: &str = "settings";
/// The letters' extra spacing, of the size.
const TRACKING: f32 = 0.06;
/// The squiggle's box, and the room after it.
const MARK_D: f32 = 30.0;
const MARK_GAP: f32 = 4.0;

#[derive(Default)]
struct HeaderState {
    cache: Cache,
    key: Cell<Option<u64>>,
}

impl canvas::Program<Message> for Header {
    type State = HeaderState;

    fn draw(&self, state: &HeaderState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let key = theme::generation();
        if state.key.get() != Some(key) {
            state.cache.clear();
            state.key.set(Some(key));
        }
        vec![state.cache.draw(renderer, bounds.size(), |f| draw_header(f, bounds.size()))]
    }
}

/// Where each letter of `word` starts at `size` in `font` (no extra spacing), and the word's
/// width: each prefix measured as the text engine lays it out.
fn advances(word: &str, size: f32, font: iced::Font) -> (Vec<f32>, f32) {
    type P = <Renderer as iced::advanced::text::Renderer>::Paragraph;
    let width = |s: &str| {
        if s.is_empty() {
            return 0.0;
        }
        P::with_text(iced::advanced::Text {
            content: s,
            bounds: Size::INFINITE,
            size: Pixels(size),
            line_height: iced::widget::text::LineHeight::default(),
            font,
            align_x: iced::widget::text::Alignment::Left,
            align_y: Vertical::Top,
            shaping: iced::widget::text::Shaping::Basic,
            wrapping: iced::widget::text::Wrapping::None,
        })
        .min_bounds()
        .width
    };
    let starts = word.char_indices().map(|(i, _)| width(&word[..i])).collect();
    (starts, width(word))
}

fn draw_header(f: &mut Frame, size: Size) {
    let px = theme::sz(HEADER);
    let font = theme::name();
    let dark = theme::is_dark();
    let cy = size.height / 2.0;
    // The squiggle, centred on the word's middle.
    let pts: Vec<Point> = crate::ui::squiggle::points(MARK_D).into_iter().map(|p| Point::new(p.x - MARK_D * 0.12, p.y + cy - MARK_D / 2.0)).collect();
    crate::ui::squiggle::tube(f, &pts, 1.0);
    let x0 = MARK_D * 0.88 + MARK_GAP;
    let (starts, width) = advances(HEADER_WORD, px, font);
    let track = px * TRACKING;
    let n = HEADER_WORD.chars().count().max(2) as f32;
    let span = (width + track * (n - 1.0)).max(1.0);
    let halos: &[(f32, f32)] = if dark { &[(2.2, 0.07), (1.2, 0.14)] } else { &[(1.2, 0.08)] };
    // Eight directions round each letter for each halo, then the core.
    let dirs: [(f32, f32); 8] = [(1.0, 0.0), (0.707, 0.707), (0.0, 1.0), (-0.707, 0.707), (-1.0, 0.0), (-0.707, -0.707), (0.0, -1.0), (0.707, -0.707)];
    let letters: Vec<(char, f32, Color)> = HEADER_WORD
        .chars()
        .zip(starts)
        .enumerate()
        .map(|(i, (c, at))| {
            let x = x0 + at + track * i as f32;
            let ink = crate::ui::squiggle::ink_at((at + track * i as f32) / span);
            (c, x, if dark { ink } else { theme::deepen(ink) })
        })
        .collect();
    let put = |f: &mut Frame, c: char, at: Point, color: Color| {
        f.fill_text(Text {
            content: c.to_string(),
            position: at,
            color,
            size: Pixels(px),
            font,
            shaping: iced::widget::text::Shaping::Basic,
            align_x: iced::widget::text::Alignment::Left,
            align_y: Vertical::Center,
            ..Text::default()
        });
    };
    for (r, a) in halos {
        for &(c, x, ink) in &letters {
            for (dx, dy) in dirs {
                put(f, c, Point::new(x + dx * r, cy + dy * r), theme::fade(ink, *a));
            }
        }
    }
    for &(c, x, ink) in &letters {
        put(f, c, Point::new(x, cy), if dark { theme::mix(ink, Color::WHITE, 0.35) } else { ink });
    }
}


#[cfg(test)]
mod tests;
