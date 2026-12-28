//! The toolbar, across the window's top, its controls floating straight on the background. On
//! the left, from the rail's left edge: the project (its list, a new one), export, then undo,
//! redo and the history's clock (its timeline runs down from it while open, see `ui::rewind`).
//! The transport in the middle, the play button on the window's centre line whatever is beside
//! it: the session record left of it (armed or recording: its readout and cancel beside it), "to
//! the start", the loop switch and the follow toggle right of it. Between the history and the record button, centred in that room, the
//! making group: the add "+" (its menu also opens on hover, see `app::add_hover`), the matrix
//! window's ring of jacks, and the performance panel's button once it exists. A project with
//! sessions shows their count after export, a list under it. On the right the
//! musical settings (key, scale; tempo, grid, snap, shuffle) and the window's (fullscreen,
//! settings). Every control opens its popover in place, but the key and the scale, which both
//! open the key panel over the editors (see `app::key_panel`). Narrower windows drop the right end's
//! extras first (see [`fit`]). There is no metre: a bar is a cycle of four beats, and the grid
//! alone says how it is divided.

use crate::ui::theme::{Ruled as _, Typeset as _};
use crate::app::Message;
use crate::app::add_hover::AddHoverMsg;
use crate::app::tempo_lock::Lock;
use crate::model::grid::Grid;
use crate::model::scales::NOTE_NAMES;
use crate::state::Popup;
use crate::ui::drag_value::drag_value;
use crate::ui::hero_buttons;
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Row, button, container, mouse_area, row, slider, space, text, text_input};
use iced::{Alignment, Element, Length, Padding, mouse};

/// Id of the tempo field.
pub const TEMPO_ID: &str = "tangents-tempo";

pub struct Toolbar<'a> {
    /// The window's width (the toolbar spans it).
    pub width: f32,
    pub popup: Option<Popup>,
    pub playing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The history's timeline: whether there is a history to show, and whether it is open (the
    /// project's name then keeps its estimated width exactly, so the clock is where
    /// [`clock_x`] says).
    pub can_rewind: bool,
    pub rewind: bool,
    /// Whether "to start" may jump now (not while a take records).
    pub can_jump: bool,
    /// The loop switch (see `app::loop_region`).
    pub looping: bool,
    /// The view follows the playhead (see `app::follow`).
    pub follow: bool,
    pub name: &'a str,
    pub root: u8,
    pub mode: &'a str,
    /// The key panel is open (the key and the scale both open and close it).
    pub key_open: bool,
    pub tempo_text: &'a str,
    pub tempo_lock: Lock,
    pub grid: Grid,
    /// The grid menu's number field.
    pub grid_text: &'a str,
    /// Snap to the grid (its toggle between the grid and the shuffle).
    pub snap: bool,
    /// The shuffle, 0 to 1.
    pub swing: f32,
    pub fullscreen: bool,
    /// The mode shown (the corner's light/dark button, see `app::corner`).
    pub look_mode: crate::model::theme::Mode,
    /// The corner drawn invisible (a slide's fixed corner stands in for it, see `app::slide`).
    pub corner_hidden: bool,
    /// The projects, settings, export and add panels (built by the app, while open).
    pub projects: Option<Element<'a, Message>>,
    pub settings: Option<Element<'a, Message>>,
    /// The settings are open (here or as the main screen's own panel): the gear lit.
    pub settings_open: bool,
    pub export: Option<Element<'a, Message>>,
    pub add: Option<Element<'a, Message>>,
    /// While a session is armed or recording: what its readout says.
    pub session: Option<crate::app::sessions::Readout>,
    /// The open project's sessions (the counter shows when there are any), and their list.
    pub sessions: usize,
    pub sessions_list: Option<Element<'a, Message>>,
    /// The matrix window is open, and its connections (rows), shown as cords on its button.
    pub matrix_open: bool,
    pub matrix: Vec<hero_buttons::Cable>,
    /// The chord sheet window is open.
    pub sheet_open: bool,
    /// The performance panel's button: shown once a control exists; whether it is open.
    pub perf: Option<bool>,
    /// The plugin wall's button, where the build offers it (see `app::wall`): whether it is open.
    pub wall: Option<bool>,
    /// The overload watchdog's dog (see `app::watchdog`): there while the audio load is heavy,
    /// and its popover while open.
    pub dog: Option<Dog>,
    pub dog_panel: Option<Element<'a, Message>>,
    /// The way back to the welcome screen: the wordmark's handle as a dot (see `app::lead`),
    /// first in the left group, in the round buttons' slot.
    pub home: Option<Element<'a, Message>>,
    /// The piano room's dot after the corner's buttons (see `window_corner`).
    pub corner_dot: Option<Element<'a, Message>>,
    /// A mixdown's page or its arrangement view is open (see [`Lean`]).
    pub lean: Option<Lean>,
}

/// The toolbar over a mixdown's page or its arrangement view: without what makes the project
/// or times its loop (add, the matrix, the chord sheet, the session record, key and scale, the
/// grid, snap and the shuffle). The page has no tempo either; the arrangement keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lean {
    Mixdown,
    Arrangement,
}

/// The overload watchdog as the toolbar shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dog {
    /// Notes are being dropped (else the load is only heavy).
    pub dropping: bool,
    /// The audio callback's share of its buffer period lately (1.0: all of it).
    pub load: f32,
    /// How far into its alarm red it is now (0 at rest): it pulses as notes are dropped.
    pub pulse: f32,
}

/// What the toolbar shows at a width (see [`fit`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// The captions "key" and "grid".
    pub captions: bool,
    /// The caption "bpm" between the tempo's chevrons (it takes next to no room: it stays longer).
    pub bpm: bool,
    /// The shuffle's slider, and its caption (without either, its percentage stays: scroll on it).
    pub shuffle_slider: bool,
    pub shuffle_caption: bool,
    pub fullscreen: bool,
    /// The corner's light/dark button (at the least widths it gives way rather than cut the
    /// scale's name short).
    pub light: bool,
    /// The snap toggle (at the least widths it gives way, after the light/dark button, rather
    /// than cut the scale's name short; `s` still switches snap).
    pub snap: bool,
    /// The most the mode's name and the project's name may take.
    pub mode_w: f32,
    pub name_w: f32,
    /// The new project button (at the least widths it gives way to the history's clock; a new
    /// project is also in the projects list).
    pub new_button: bool,
    /// The centre's buttons at their smaller sizes (at the least widths, after the new project
    /// button).
    pub compact: bool,
    /// Smaller still ([`CENTRE_TIGHT`]).
    pub tight: bool,
    /// The folder glyph in the project's trigger (at the least widths it gives way: the way-back
    /// dot beside it marks the place).
    pub folder: bool,
}

impl Fit {
    pub fn centre(&self) -> Centre {
        if self.tight {
            CENTRE_TIGHT
        } else if self.compact {
            CENTRE_COMPACT
        } else {
            CENTRE_FULL
        }
    }
}

/// The centre's sizes: the play button, and the round ones (add, matrix, chord sheet, performance; record,
/// to the start).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Centre {
    pub play: f32,
    pub round: f32,
    /// Between the making group's buttons.
    pub gap: f32,
    /// Either side of the play button.
    pub by: f32,
    /// Between "to the start", the loop switch and the follow toggle.
    pub near: f32,
    /// Either side of the right end's hairlines.
    pub sep: f32,
}

/// The sizes the centre has room for from a little over the least width up, and below that.
pub const CENTRE_FULL: Centre = Centre { play: 46.0, round: 30.0, gap: 8.0, by: 24.0, near: 4.0, sep: theme::GROUP_GAP / 2.0 + 2.0 };
pub const CENTRE_COMPACT: Centre = Centre { play: 42.0, round: 24.0, gap: 6.0, by: 24.0, near: 2.0, sep: 6.0 };
/// At the least widths, where even those leave the left end no room (the hairlines' room gives
/// the play button's: the snap toggle keeps its place).
pub const CENTRE_TIGHT: Centre = Centre { round: 20.0, gap: 4.0, by: 12.0, near: 1.0, sep: 2.5, ..CENTRE_COMPACT };
/// Between the making group and the record button, at the least (it is centred in its room, so
/// it is mostly more).
const MAKE_MIN: f32 = 12.0;

impl Centre {
    /// The making group's width: add, matrix, chord sheet and the performance panel's button (its room kept
    /// whether it shows or not).
    pub fn make_w(self) -> f32 {
        // (A build that offers the plugin wall has its button after the chord sheet's.)
        let n = if crate::unfinished::WALL { 5.0 } else { 4.0 };
        n * self.round + (n - 1.0) * self.gap
    }
}

/// The scale's name: as wide as it is up to the longest built-in name ("neapolitan major
/// pentatonic"); narrower windows give it what the right end has left, down to the least, a
/// longer name ending in "…".
const MODE_MAX_W: f32 = 180.0;
const MODE_MIN_W: f32 = 56.0;
/// A chooser's caret and the gap before it (see `controls`).
const CARET_W: f32 = 9.0 + 6.0;
/// The least window width (`app::run`'s `min_size`).
pub const MIN_WINDOW_W: f32 = 960.0;
/// The project name's least room (a few letters; at the least width, recording, the folder on
/// the rail's centre line leaves no more).
const NAME_MIN_W: f32 = 27.0;
/// Between the side groups, the making group and the transport, at the least.
const MIN_GAP: f32 = 16.0;
const ROUND_D: f32 = 32.0;
/// The right end's distance from the window's edge.
pub const TOOLBAR_RIGHT: f32 = theme::OUTER + theme::TOOLBAR_PAD;
/// The room before undo (after export).
const UNDO_GAP: f32 = 12.0;
/// The sessions counter after export (its room is kept whether it shows or not).
const COUNTER_W: f32 = 42.0;
/// A session's readout and its cancel, beside the record button.
const READOUT_W: f32 = 62.0;
const CANCEL_D: f32 = 18.0;
const SESSION_W: f32 = CANCEL_D + 8.0 + READOUT_W + 8.0;

/// The id of the left end's group (the project's name and the buttons after it), and of the
/// play button's box: what the window's geometry test measures (one centre line).
pub const LEFT_ID: &str = "toolbar.left";
pub const PLAY_ID: &str = "toolbar.play";
/// The making group's box, the dog's and the record button's.
pub const MAKE_ID: &str = "toolbar.make";
pub const DOG_ID: &str = "toolbar.dog";
pub const REC_ID: &str = "toolbar.rec";
/// The dog's least room either side, and its least size.
const DOG_AIR: f32 = 1.0;
const DOG_MIN: f32 = 12.0;
/// The loop switch's box.
pub const LOOP_ID: &str = "toolbar.loop";
/// The follow toggle's.
pub const FOLLOW_ID: &str = "toolbar.follow";

/// How wide `s` is at `px`, in whole points (measured: no letter is clipped).
fn text_w(s: &str, px: f32) -> f32 {
    theme::text_w(s, px).ceil()
}

/// The scale's name's (it is set light).
fn mode_text_w(s: &str) -> f32 {
    theme::text_w_in(s, theme::TEXT_MD, theme::light()).ceil()
}

/// The left group's width without the project's name. While a session is armed or recording,
/// new project, export and the sessions counter step aside for its readout. `round`: the way-back
/// dot's slot (the round buttons', see [`Centre`]), first in the group.
fn left_fixed(recording: bool, new_button: bool, round: f32, folder: bool) -> f32 {
    let item = theme::ITEM_GAP / 2.0;
    let home = round + item - if folder { 0.0 } else { FOLDER_W };
    let new = if new_button { 0.0 } else { item + 30.0 };
    // Trigger (padding, folder, gap, caret, padding), new project, create mixdown, the counter, the
    // gap, undo, redo, the clock.
    let middle = if recording { 0.0 } else { item + 30.0 + item + 30.0 + item + COUNTER_W };
    // While a session is armed or recording the clock steps aside too.
    let clock = if recording { 0.0 } else { item + ROUND_D };
    home + TRIGGER_FIXED + middle - new + UNDO_GAP + ROUND_D + item + ROUND_D + clock
}

/// The project trigger's width without its name: padding, folder, gap, gap, caret, padding.
const TRIGGER_FIXED: f32 = theme::PROJECT_PAD_X + theme::FOLDER_BOX + 8.0 + 8.0 + 9.0 + 10.0;
/// The folder glyph and its gap, in the trigger.
const FOLDER_W: f32 = theme::FOLDER_BOX + 8.0;

/// The history clock's centre from the window's left edge, at window width `width` (the
/// toolbar laid out as [`fit`] says, the name at its full estimated width): where the
/// timeline's track runs down.
pub fn clock_x(width: f32, name: &str, key: &str, mode: &str, grid: &str, recording: bool, sessions: bool) -> f32 {
    let f = fit(width, name, key, mode, grid, recording);
    let item = theme::ITEM_GAP / 2.0;
    let new = if f.new_button { item + 30.0 } else { 0.0 };
    let middle = if recording { 0.0 } else { new + item + 30.0 + if sessions { item + COUNTER_W } else { 0.0 } };
    // The room before undo: a space between two items' gaps.
    let gap = item + (UNDO_GAP - theme::ITEM_GAP) + item;
    let home = f.centre().round + item - if f.folder { 0.0 } else { FOLDER_W };
    theme::TOOLBAR_LEFT + home + TRIGGER_FIXED + f.name_w + middle + gap + ROUND_D + item + ROUND_D + item + ROUND_D / 2.0
}

/// The centre's reach left and right of the window's centre: on the left the record button (a
/// session's readout beside it), the least gap, then the making group, which sits centred in
/// the room between the history and the record button; on the right "to the start", the loop
/// switch and the follow toggle.
pub fn centre_reach(recording: bool, c: Centre) -> (f32, f32) {
    let elapsed = if recording { SESSION_W } else { 0.0 };
    (c.play / 2.0 + c.by + c.round + elapsed + MAKE_MIN + c.make_w(), c.play / 2.0 + c.by + 3.0 * c.round + 2.0 * c.near)
}

/// The right group's width with `f`'s choices, the key `key` and the grid `grid`.
fn right_w(f: &Fit, key: &str, mode: &str, grid: &str) -> f32 {
    let item = theme::ITEM_GAP / 2.0;
    let cap = |c: &str| if f.captions { text_w(c, theme::CAPTION) + 6.0 } else { 0.0 };
    let key = 16.0 + text_w(key, theme::TEXT_MD) + cap("key") + CARET_W;
    let mode = 16.0 + mode_text_w(mode).min(f.mode_w) + CARET_W;
    let tempo = TEMPO_W + 6.0 + if f.bpm { text_w("bpm", theme::CAPTION) } else { STEP_W } + lock_w(f);
    let grid = 16.0 + text_w(grid, theme::TEXT_MD) + cap("grid") + if grid_caret(f) { CARET_W } else { 0.0 };
    let snap = if f.snap { SNAP_D + item } else { 0.0 };
    let shuffle = 32.0 + if f.shuffle_caption { text_w("shuffle", theme::CAPTION) + 8.0 } else { 0.0 } + if f.shuffle_slider { 64.0 + 8.0 } else { 0.0 };
    // The corner: light/dark, fullscreen (where it fits), settings.
    let window = 31.0 + if f.light { 30.0 + item } else { 0.0 } + if f.fullscreen { 30.0 + item } else { 0.0 };
    let sep = 1.0 + 2.0 * f.centre().sep;
    key + item + mode + sep + tempo + item + grid + item + snap + shuffle + sep + window
}

/// What fits at window width `width`: the right end gives way first by the shuffle's caption
/// (its tooltip names it then), then "key" and "grid", then "bpm", the shuffle's slider, the fullscreen button, and a shorter mode name (the light/dark
/// button last of all, where keeping it would cut the scale's name short); the project's
/// name narrows to what is left of the centre cluster; at the least widths the new project button
/// gives way, then the centre's buttons take their smaller sizes.
pub fn fit(width: f32, name: &str, key: &str, mode: &str, grid: &str, recording: bool) -> Fit {
    let room = |c: Centre, new, folder| width / 2.0 - centre_reach(recording, c).0 - MIN_GAP - theme::TOOLBAR_LEFT - left_fixed(recording, new, c.round, folder);
    let full = Fit {
        captions: true,
        bpm: true,
        shuffle_slider: true,
        shuffle_caption: true,
        fullscreen: true,
        light: true,
        snap: true,
        mode_w: MODE_MAX_W,
        name_w: 0.0,
        new_button: true,
        compact: false,
        tight: false,
        folder: true,
    };
    let steps = [
        full,
        Fit { shuffle_caption: false, ..full },
        Fit { captions: false, shuffle_caption: false, ..full },
        Fit { captions: false, bpm: false, shuffle_caption: false, ..full },
        Fit { captions: false, bpm: false, shuffle_slider: false, shuffle_caption: false, ..full },
        Fit { captions: false, bpm: false, shuffle_slider: false, shuffle_caption: false, fullscreen: false, ..full },
        Fit { captions: false, bpm: false, shuffle_slider: false, shuffle_caption: false, fullscreen: false, mode_w: MODE_MIN_W, ..full },
    ];
    // The right end's room and step with the centre at `c`'s sizes.
    let room_r = |c: Centre| width / 2.0 - centre_reach(recording, c).1 - MIN_GAP - TOOLBAR_RIGHT;
    let step = |c: Centre| steps.iter().position(|f| right_w(&Fit { compact: c != CENTRE_FULL, tight: c == CENTRE_TIGHT, ..*f }, key, mode, grid) <= room_r(c)).unwrap_or(steps.len() - 1);
    // At the last step the scale's name takes what the rest of the right end leaves it.
    let last = steps.len() - 1;
    // (Unclamped, with the light/dark button or without it.)
    let mode_raw = |c: Centre, light, snap| room_r(c) - right_w(&Fit { mode_w: 0.0, light, snap, compact: c != CENTRE_FULL, tight: c == CENTRE_TIGHT, ..steps[last] }, key, mode, grid);
    let mode_room = |c: Centre| mode_raw(c, false, false).clamp(MODE_MIN_W, MODE_MAX_W);
    // The scale's name whole, as far as it may ever show.
    let whole = mode_text_w(mode).min(MODE_MAX_W);
    // Smaller centre buttons when the name has no room, or when they leave the right end more
    // (the scale's name would be cut short beside the full ones, or the snap or light/dark button
    // go).
    let cut = step(CENTRE_FULL) == last && mode_raw(CENTRE_FULL, true, true) < whole;
    let compact = room(CENTRE_FULL, recording, true) < NAME_MIN_W || cut;
    // (Made smaller for those, the room is theirs: the fullscreen button does not come back.)
    let at = if cut { last } else { step(if compact { CENTRE_COMPACT } else { CENTRE_FULL }) };
    // Smaller still where either end has no room beside the compact ones (the snap and light/dark
    // buttons are kept so).
    let tight = compact && (room(CENTRE_COMPACT, recording, false) < NAME_MIN_W || (at == last && mode_raw(CENTRE_COMPACT, true, true) < whole));
    let mut f = Fit { compact, tight, ..steps[at] };
    let centre = f.centre();
    if at == last {
        // The light/dark button stays where the scale's name is whole beside it; else it gives
        // way and the name takes the room (no more than it needs, so a wider window is never
        // barer).
        // So does the snap toggle, after the light/dark button.
        f.snap = mode_raw(centre, false, true) >= whole;
        f.light = f.snap && mode_raw(centre, true, true) >= whole;
        f.mode_w = if f.light {
            mode_raw(centre, true, true).min(whole.max(MODE_MIN_W))
        } else if f.snap {
            mode_raw(centre, false, true).min(whole.max(MODE_MIN_W))
        } else {
            mode_room(centre).min(whole.max(MODE_MIN_W))
        };
    }
    // The left end beside the centre as it is shown.
    f.new_button = recording || room(centre, true, true) >= NAME_MIN_W;
    f.folder = room(centre, f.new_button, true) >= NAME_MIN_W;
    let room_l = room(centre, f.new_button, f.folder);
    f.name_w = text_w(name, theme::TEXT_MD).min(room_l).max(NAME_MIN_W);
    f
}

/// The right group's width at a width, for the checks in the tests.
#[cfg(test)]
fn right_at(width: f32, key: &str, mode: &str, grid: &str, recording: bool) -> f32 {
    right_w(&fit(width, "", key, mode, grid, recording), key, mode, grid)
}

fn sep<'a>() -> Element<'a, Message> {
    container(space()).width(1).height(18).style(theme::hairline(theme::line_strong())).into()
}

/// `s`, `width` wide as shown, in `w`: whole, or cut short with "…".
pub fn cut_in(s: &str, w: f32, width: impl Fn(&str) -> f32) -> String {
    let n = s.chars().count();
    (1..=n).rev().map(|k| cut_to(s, k)).find(|t| width(t) <= w).unwrap_or_else(|| cut_to(s, 1))
}

/// The scale's name as it shows in `w`.
pub fn ellipsized(s: &str, w: f32) -> String {
    cut_in(s, w, mode_text_w)
}

/// `s` in `n` letters at the most: whole, or its first ones and "…".
pub fn cut_to(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect::<String>().trim_end().to_string();
    out.push('…');
    out
}

/// A text clipped to `w` at the most (`exact`: `w` wide whatever it says).
fn clipped<'a>(t: iced::widget::Text<'a>, w: f32, exact: bool) -> Element<'a, Message> {
    let c = container(t.wrapping(text::Wrapping::None));
    let c = if exact { c.width(w) } else { c.max_width(w) };
    c.clip(true).into()
}

impl<'a> Toolbar<'a> {
    fn open(&self, p: Popup) -> bool {
        self.popup == Some(p)
    }

    /// Two halves either side of the play button, as wide as each other, so it sits on the
    /// window's centre line: on the left the left group, the making group centred in the room
    /// after it, the record button; on the right "to the start" and the right group.
    pub fn view(mut self) -> Element<'a, Message> {
        let key = NOTE_NAMES[usize::from(self.root % 12)].to_lowercase();
        let f = fit(self.width, self.name, &key, self.mode, &self.grid.label(), self.session.is_some());
        let c = f.centre();
        // On the row's centre line like the rest (the traffic lights, windowed on macOS, end
        // above it).
        let left = container(self.left(&f)).id(LEFT_ID);
        let dog_d = self.dog_room(&f);
        let make = self.making(c);
        // The overload watchdog's dog, in the middle between the making group and the record.
        let dog: Element<'a, Message> = match self.dog {
            Some(dog) => {
                let b = dog_button(dog, self.open(Popup::Watchdog), dog_d);
                container(anchored(b, self.dog_panel.take(), Align::Start, Message::Dismiss)).id(DOG_ID).into()
            }
            None => space().width(0).into(),
        };
        let rec = if self.lean.is_some() { space().width(0).into() } else { self.record(c) };
        let right = self.right(&f, key);
        let to_start = to_start_button(self.can_jump, c.round);
        let play = container(hero_buttons::play(self.playing, c.play, Message::TogglePlay)).id(PLAY_ID);
        let west = row![left, space().width(Length::Fill), container(make).id(MAKE_ID), container(dog).center_x(Length::Fill), container(rec).id(REC_ID)]
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .padding(Padding { left: theme::TOOLBAR_LEFT, ..Padding::ZERO });
        let looping = container(loop_button(self.looping, self.can_jump, c.round)).id(LOOP_ID);
        let follow = container(follow_button(self.follow, c.round)).id(FOLLOW_ID);
        let east = row![to_start, space().width(c.near), looping, space().width(c.near), follow, space().width(Length::Fill), right]
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .padding(Padding { right: TOOLBAR_RIGHT, ..Padding::ZERO });
        row![west, play, east].spacing(c.by).align_y(Alignment::Center).width(Length::Fill).height(theme::TOOLBAR_H).into()
    }

    /// The dog's size: a round button's, less where the room between the making group and the
    /// record button is less (the least widths).
    fn dog_room(&self, f: &Fit) -> f32 {
        let c = f.centre();
        let recording = self.session.is_some();
        let left = theme::TOOLBAR_LEFT + left_fixed(recording, f.new_button, c.round, f.folder) + f.name_w;
        let make = if self.perf.is_some() { c.make_w() } else { c.make_w() - c.round - c.gap };
        let rec = c.round + if recording { SESSION_W } else { 0.0 };
        let gap = (self.width / 2.0 - c.play / 2.0 - c.by - rec - left - make) / 2.0;
        c.round.min(gap - 2.0 * DOG_AIR).max(DOG_MIN)
    }

    /// Add (its menu opens on hover too), the matrix, the chord sheet, the performance panel's button.
    fn making(&mut self, c: Centre) -> Element<'a, Message> {
        let hover = Message::AddHover;
        // Always the same shape (a mouse area round the button, the popover round that), so
        // hovering and the menu coming and going never start the button's state over.
        let add = mouse_area(hero_buttons::add(self.open(Popup::Add), c.round, hover(AddHoverMsg::Press)))
            .on_enter(hover(AddHoverMsg::Button(true)))
            .on_exit(hover(AddHoverMsg::Button(false)));
        let add = anchored(add, self.add.take(), Align::Start, Message::Dismiss);
        let matrix = matrix_button(self.matrix_open, std::mem::take(&mut self.matrix), c.round);
        let mut make = match self.lean {
            Some(_) => row![],
            None => row![add, matrix, sheet_button(self.sheet_open, c.round)],
        }
        .spacing(c.gap)
        .align_y(Alignment::Center);
        if let Some(open) = self.wall.filter(|_| self.lean.is_none()) {
            make = make.push(wall_button(open, c.round));
        }
        if let Some(open) = self.perf {
            make = make.push(perf_button(open, c.round));
        }
        make.into()
    }

    /// The session record, a session's readout before it while armed or recording.
    fn record(&mut self, c: Centre) -> Element<'a, Message> {
        let toggle = Message::Sess(crate::app::sessions::SessMsg::Toggle);
        let mut r = row![].spacing(8).align_y(Alignment::Center);
        let rec = match self.session.take() {
            Some(s) => {
                r = r.push(readout(&s));
                let (lamp, tip) = if s.recording { (Lamp::Recording, "end the session") } else { (Lamp::Armed, "disarm") };
                tipped(rec_button(lamp, s.pulse, toggle, c.round), tip, iced::widget::tooltip::Position::Bottom)
            }
            None => tipped(rec_button(Lamp::Off, 0.0, toggle, c.round), "record a session", iced::widget::tooltip::Position::Bottom),
        };
        r.push(rec).into()
    }

    /// The project (its list, a new one), create mixdown, undo and redo.
    fn left(&mut self, f: &Fit) -> Element<'a, Message> {
        let open = self.open(Popup::Projects);
        let name = button(
            row![
                // The folder's room, kept empty (the name where it was); at the least widths
                // it gives way.
                space().width(if f.folder { theme::FOLDER_BOX } else { 0.0 }),
                space().width(if f.folder { 8.0 } else { 0.0 }),
                clipped(text(cut_in(self.name, f.name_w, |t| text_w(t, theme::TEXT_MD))).type_size(theme::TEXT_MD).color(theme::text_dim()), f.name_w, self.rewind),
                space().width(8),
                crate::ui::controls::caret(open)
            ]
            .align_y(Alignment::Center),
        )
        .padding(Padding { top: 6.0, bottom: 6.0, left: theme::PROJECT_PAD_X, right: 10.0 })
        .height(30)
        .style(theme::trigger(open))
        .on_press(Message::Toggle(Popup::Projects));
        let projects = anchored(name, self.projects.take(), Align::Start, Message::Dismiss);
        // First: the dot home to the welcome screen (see `app::lead`).
        let round = f.centre().round;
        let home: Element<'a, Message> = match self.home.take() {
            Some(h) => container(h).width(round).height(round).into(),
            None => space().width(round).height(round).into(),
        };
        let new =
            tipped(menu::icon_button(Icon::Plus, 16.0, Some(Message::NewProject), false), "new project", iced::widget::tooltip::Position::Bottom);
        let export = anchored(
            tipped(
                menu::icon_button(Icon::Export, 16.0, Some(Message::Toggle(Popup::Export)), self.open(Popup::Export)),
                "create mixdown",
                iced::widget::tooltip::Position::Bottom,
            ),
            self.export.take(),
            Align::Start,
            Message::Dismiss,
        );
        let clock = Message::Rewind(crate::app::rewind::RewindMsg::Toggle);
        let clock = menu::icon_button(Icon::Clock, 18.0, (self.can_rewind || self.rewind).then_some(clock), self.rewind);
        let clock = if self.rewind {
            tipped(clock, "close the history  esc", iced::widget::tooltip::Position::Bottom)
        } else {
            tipped(clock, "history: go back to any step", iced::widget::tooltip::Position::Bottom)
        };
        let mut history = row![
            menu::icon_button(Icon::Undo, 18.0, self.can_undo.then_some(Message::Undo), false),
            menu::icon_button(Icon::Redo, 18.0, self.can_redo.then_some(Message::Redo), false),
        ];
        if self.session.is_none() || self.rewind {
            history = history.push(clock);
        }
        let history = history.spacing(theme::ITEM_GAP / 2.0).align_y(Alignment::Center);
        let mut r = row![home, projects].spacing(theme::ITEM_GAP / 2.0).align_y(Alignment::Center);
        if self.session.is_none() {
            if f.new_button {
                r = r.push(new);
            }
            r = r.push(export);
            if self.sessions > 0 {
                let open = self.open(Popup::Sessions);
                let counter = button(
                    row![
                        icon(Icon::Record, 11.0, theme::fade(theme::rec(), if open { 1.0 } else { 0.8 })),
                        text(self.sessions.to_string()).type_size(TEXT_SM).color(if open { theme::text() } else { theme::text_dim() }),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([6, 6])
                .width(COUNTER_W)
                .height(30)
                .style(theme::trigger(open))
                .on_press(Message::Toggle(Popup::Sessions));
                let counter: Element<'a, Message> =
                    if open { counter.into() } else { tipped(counter.into(), "this project's sessions", iced::widget::tooltip::Position::Bottom) };
                r = r.push(anchored(counter, self.sessions_list.take(), Align::Start, Message::Dismiss));
            }
        }
        r.push(space().width(UNDO_GAP - theme::ITEM_GAP)).push(history).into()
    }

    /// The corner (see `app::corner`): light/dark, fullscreen (when `f` has room for it) and
    /// settings, with its panel when open.
    fn window_items(&mut self, f: &Fit) -> Vec<Element<'a, Message>> {
        crate::app::corner::items(crate::app::corner::Corner {
            mode: self.look_mode,
            fullscreen: self.fullscreen,
            full_button: f.fullscreen,
            light_button: f.light,
            settings: self.settings.take(),
            settings_open: self.settings_open,
            hidden: self.corner_hidden,
        })
    }

    /// Only the window group (the corner: light/dark, fullscreen, settings), where the toolbar
    /// has it: the other screens' top right, so the buttons stay put between screens.
    pub fn window_corner(mut self) -> Element<'a, Message> {
        let key = NOTE_NAMES[usize::from(self.root % 12)].to_lowercase();
        let f = fit(self.width, self.name, &key, self.mode, &self.grid.label(), self.session.is_some());
        let mut group = Row::from_vec(self.window_items(&f)).spacing(theme::ITEM_GAP / 2.0).align_y(Alignment::Center);
        if let Some(dot) = self.corner_dot.take() {
            group = group.push(container(dot).width(crate::app::lead::ROOM_DOT_D).height(crate::app::lead::ROOM_DOT_D));
        }
        row![space().width(Length::Fill), group]
            .align_y(Alignment::Center)
            .padding(Padding { left: theme::TOOLBAR_LEFT, right: TOOLBAR_RIGHT, ..Padding::ZERO })
            .width(Length::Fill)
            .height(theme::TOOLBAR_H)
            .into()
    }

    /// Key, scale; tempo, grid, snap, shuffle; the corner (light/dark, fullscreen, settings).
    fn right(&mut self, f: &Fit, key: String) -> Element<'a, Message> {
        let cap = |c: &'a str| f.captions.then_some(c);
        let toggle = || Message::KeyPanel(crate::app::key_panel::KeyMsg::Toggle);
        let root = menu::trigger(cap("key"), key, self.key_open, toggle());
        let mode_label = row![
            clipped(text(ellipsized(self.mode, f.mode_w)).type_size(theme::TEXT_MD).font(theme::light()), f.mode_w, false),
            crate::ui::controls::caret(self.key_open)
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mode = button(mode_label).padding([6, 8]).height(30).style(theme::trigger(self.key_open)).on_press(toggle());
        let tempo_field = text_input("120", self.tempo_text)
            .id(TEMPO_ID)
            .on_input(Message::TempoInput)
            .on_submit(Message::TempoDone)
            .ruled(theme::TEXT_MD, [3.0, 2.0])
            .width(TEMPO_W)
            .align_x(Alignment::End);
        // (The space its line had under it, before every field had its own.)
        let tempo_field = iced::widget::column![tempo_field, container(space()).width(TEMPO_W).height(1)].spacing(1);
        // Drag up or down on the tempo to change it (shift: finely); a click types; the small
        // chevrons over and under "bpm" step it by one.
        let tempo_row = row![tempo_field, tempo_steps(f.bpm)].spacing(6).align_y(Alignment::Center);
        let tempo_drag = drag_value(tempo_row, Message::TempoDrag, Message::TempoDragEnd);
        let tempo = mouse_area(tempo_drag)
            .on_scroll(|d| Message::TempoStep(if scroll_y(d) > 0.0 { 1.0 } else { -1.0 }))
            .interaction(mouse::Interaction::ResizingVertically);
        // (An arrangement's tempo is its own: the project's lock is not about it.)
        let tempo = match self.lean {
            Some(_) => row![tempo],
            None => row![tempo, container(tempo_lock(self.tempo_lock)).width(lock_w(f)).align_x(Alignment::End)],
        }
        .align_y(Alignment::Center);
        let grid = anchored(
            menu::trigger_with(cap("grid"), self.grid.label(), self.open(Popup::Grid), Message::Toggle(Popup::Grid), grid_caret(f)),
            self.open(Popup::Grid).then(|| menu::grid_menu(self.grid, self.grid_text, Message::SetGrid)),
            Align::End,
            Message::Dismiss,
        );
        // The shuffle: a slider with its percentage; narrower windows keep the percentage, which
        // scroll changes by 5 %.
        let swing = self.swing;
        let value = mouse_area(container(text(format!("{:.0}%", swing * 100.0)).type_size(TEXT_SM).color(theme::text_dim())).width(32))
            .on_scroll(move |d| Message::SetSwing((swing + if scroll_y(d) > 0.0 { 0.05 } else { -0.05 }).clamp(0.0, 1.0)))
            .interaction(mouse::Interaction::ResizingVertically);
        let mut shuffle = row![].spacing(8).align_y(Alignment::Center);
        if f.shuffle_caption {
            shuffle = shuffle.push(caption("shuffle"));
        }
        if f.shuffle_slider {
            shuffle = shuffle.push(slider(0.0..=1.0, self.swing, Message::SetSwing).step(0.01_f32).width(64).style(theme::thin_slider));
        }
        let shuffle: Element<'a, Message> = if f.shuffle_caption {
            shuffle.push(value).into()
        } else {
            tipped(shuffle.push(value).into(), "shuffle", iced::widget::tooltip::Position::Bottom)
        };
        // Snap to the grid, between the grid and the shuffle.
        let (snap_tip, lit) = if self.snap { ("snap on  s", true) } else { ("snap off  s", false) };
        let snap = tipped(menu::icon_button(Icon::Magnet, SNAP_D - 14.0, Some(Message::ToggleSnap), lit), snap_tip, iced::widget::tooltip::Position::Bottom);
        let snap: Element<'a, Message> = if f.snap { container(snap).id(SNAP_ID).into() } else { space().width(0).into() };
        let window = self.window_items(f);
        // Groups (key, time: tempo, grid, snap and shuffle, the corner) set apart by a hairline with room
        // around it.
        let group = |items: Vec<Element<'a, Message>>| Row::from_vec(items).spacing(theme::ITEM_GAP / 2.0).align_y(Alignment::Center);
        match self.lean {
            Some(Lean::Mixdown) => row![group(window)],
            Some(Lean::Arrangement) => row![group(vec![tempo.into()]), sep(), group(window)],
            None => {
                row![group(vec![root, mode.into()]), sep(), group(vec![tempo.into(), container(grid).id(GRID_ID).into(), snap, container(shuffle).id(SHUFFLE_ID).into()]), sep(), group(window)]
            }
        }
        .spacing(f.centre().sep)
        .align_y(Alignment::Center)
        .into()
    }
}

/// The snap toggle's side, and its id (what the tests measure).
const SNAP_D: f32 = 30.0;
pub const SNAP_ID: &str = "toolbar.snap";
/// The grid's trigger and the shuffle (what the tests measure the snap toggle between).
pub const GRID_ID: &str = "toolbar.grid";
pub const SHUFFLE_ID: &str = "toolbar.shuffle";

/// The tempo field's width (the number and its underline).
/// The tempo field's width (its number right-aligned in it). Before: 40.
const TEMPO_W: f32 = 34.0;
/// A tempo chevron's hit (as wide as the least "bpm"), and its glyph's box (thin, the
/// chevron itself a third of it).
const STEP_W: f32 = 14.0;
const STEP_H: f32 = 12.0;
const STEP_GLYPH: f32 = 12.0;
/// The ids of the tempo's up and down chevrons (what the tests press).
pub const TEMPO_UP_ID: &str = "toolbar.tempo-up";
pub const TEMPO_DOWN_ID: &str = "toolbar.tempo-down";

/// The tempo's chevrons, up over "bpm" (where the captions show) and down under it: each a
/// press steps the tempo by one (as the wheel does).
fn tempo_steps<'a>(caption_shown: bool) -> Element<'a, Message> {
    let step = |which: Icon, d: f64, id: &'static str| -> Element<'a, Message> {
        let b = button(container(crate::ui::icons::icon_thin(which, STEP_GLYPH, theme::text_dim())).center(Length::Fill))
            .width(STEP_W)
            .height(STEP_H)
            .padding(0)
            .style(theme::icon_button(false))
            .on_press(Message::TempoStep(d));
        container(b).id(id).into()
    };
    let mid: Element<'a, Message> = if caption_shown { caption("bpm") } else { space().height(0).into() };
    iced::widget::column![step(Icon::ChevronUp, 1.0, TEMPO_UP_ID), mid, step(Icon::ChevronDown, -1.0, TEMPO_DOWN_ID)]
        .align_x(Alignment::Center)
        .into()
}

/// The tempo's lock (see `app::tempo_lock`), and its id (what the tests press).
const LOCK_W: f32 = 17.0;
const LOCK_GAP: f32 = 2.0;
const LOCK_TIGHT: f32 = 11.0;
pub const TEMPO_LOCK_ID: &str = "toolbar.tempo-lock";

/// The room the lock takes: in narrow windows no more than its glyph, so that nothing else has
/// to give way for it at the least width.
fn lock_w(f: &Fit) -> f32 {
    if f.shuffle_slider { LOCK_GAP + LOCK_W } else { LOCK_TIGHT }
}

/// Whether the grid shows its caret: not where even the snap toggle has given way (the tempo's
/// lock has its room then).
fn grid_caret(f: &Fit) -> bool {
    f.snap || f.shuffle_slider
}

fn tempo_lock<'a>(lock: Lock) -> Element<'a, Message> {
    let (which, ink) = match lock {
        Lock::Off => (Icon::LockOpen, theme::text_faint()),
        Lock::On => (Icon::Lock, theme::text()),
        Lock::Away(_) => (Icon::LockOpen, theme::accent()),
    };
    let b = button(container(crate::ui::icons::icon_thin(which, 12.0, ink)).center(Length::Fill))
        .width(Length::Fill)
        .height(24)
        .padding(0)
        .style(theme::icon_button(false))
        .on_press(Message::TempoLock);
    let tip = container(text(lock.tip()).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
    container(iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Bottom).gap(4)).max_width(LOCK_W).id(TEMPO_LOCK_ID).into()
}

fn scroll_y(d: mouse::ScrollDelta) -> f32 {
    match d {
        mouse::ScrollDelta::Lines { y, .. } => y,
        mouse::ScrollDelta::Pixels { y, .. } => y / 8.0,
    }
}

/// `b` with a small tip under (or beside) it.
fn tipped<'a>(b: Element<'a, Message>, tip: &'a str, at: iced::widget::tooltip::Position) -> Element<'a, Message> {
    iced::widget::tooltip(b, container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), at).gap(4).into()
}

/// "To the start": its glyph on a small round of the tool rail's ground, as big as the record
/// button.
fn to_start_button<'a>(can_jump: bool, d: f32) -> Element<'a, Message> {
    let ink = if can_jump { theme::text_dim() } else { theme::fade(theme::text_dim(), crate::ui::controls::DISABLED) };
    let b = button(container(icon(Icon::ToStart, (d * 0.5).round(), ink)).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(theme::flat_round)
        .on_press_maybe(can_jump.then_some(Message::ToStart));
    tipped(b.into(), if can_jump { "to the start  home" } else { "to the start (not while a take records)" }, iced::widget::tooltip::Position::Bottom)
}

/// The loop switch, a round like "to the start" beside it: lit while the arrangement (or its
/// region) loops.
fn loop_button<'a>(on: bool, can_change: bool, d: f32) -> Element<'a, Message> {
    let ink = if on { theme::accent() } else { theme::text_dim() };
    let ink = if can_change { ink } else { theme::fade(ink, crate::ui::controls::DISABLED) };
    let b = button(container(icon(Icon::Loop, (d * 0.6).round(), ink)).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(theme::flat_round)
        .on_press_maybe(can_change.then_some(Message::ToggleLoop));
    let tip = match (can_change, on) {
        (false, _) => "loop (not while a take records)",
        (_, true) => "loop on  cmd l",
        (_, false) => "loop off: plays to the end, then stops  cmd l",
    };
    tipped(b.into(), tip, iced::widget::tooltip::Position::Bottom)
}

/// The follow glyph's least size (smaller, its strokes run together).
const FOLLOW_MIN: f32 = 15.0;

/// The follow toggle, a round as the loop switch beside it: lit while the view keeps the playhead
/// in sight.
fn follow_button<'a>(on: bool, d: f32) -> Element<'a, Message> {
    let ink = if on { theme::accent() } else { theme::text_dim() };
    let b = button(container(icon(Icon::Follow, (d * 0.6).round().max(FOLLOW_MIN), ink)).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(theme::flat_round)
        .on_press(Message::ToggleFollow);
    let tip = if on { "follow playhead on" } else { "follow playhead off: the view stays put" };
    tipped(b.into(), tip, iced::widget::tooltip::Position::Bottom)
}

/// The overload watchdog's dog: its face in a ring, in the warning colour while notes are
/// dropped, pulsing red as they go. It opens its popover (what is heavy, and a longer buffer).
fn dog_button<'a>(dog: Dog, open: bool, d: f32) -> Element<'a, Message> {
    let ink = if dog.dropping { theme::error() } else { theme::text() };
    let ink = theme::mix(ink, theme::rec_lamp(), dog.pulse);
    let b = button(container(icon(Icon::Dog, d * 0.62, ink)).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(move |_, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: (hot || open).then_some(iced::Background::Color(theme::surface())),
                border: iced::Border { color: if hot || open { ink } else { theme::fade(ink, 0.7) }, width: 1.5, radius: (d / 2.0).into() },
                shadow: iced::Shadow { color: theme::fade(theme::rec_lamp(), 0.7 * dog.pulse), offset: iced::Vector::ZERO, blur_radius: 12.0 * dog.pulse },
                ..button::Style::default()
            }
        })
        .on_press(Message::Toggle(Popup::Watchdog));
    let tip = if dog.dropping { "audio overloaded: dropping notes to keep the beat" } else { "audio load is heavy" };
    tipped(b.into(), tip, iced::widget::tooltip::Position::Bottom)
}

/// The performance panel's button: a small pad with its puck; lit while the panel is open.
fn perf_button<'a>(open: bool, d: f32) -> Element<'a, Message> {
    let b = button(container(icon(Icon::Perf, d * 0.5, if open { theme::text() } else { theme::text_dim() })).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(move |_, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: (hot || open).then_some(iced::Background::Color(theme::surface())),
                border: iced::Border {
                    color: if open {
                        theme::fade(theme::accent(), 0.9)
                    } else if hot {
                        theme::text()
                    } else {
                        theme::text_dim()
                    },
                    width: 1.5,
                    radius: (d / 2.0).into(),
                },
                ..button::Style::default()
            }
        })
        .on_press(Message::Perf(crate::app::perf::PerfMsg::Toggle));
    tipped(b.into(), if open { "close the performance panel" } else { "performance panel" }, iced::widget::tooltip::Position::Bottom)
}

/// The matrix window's button: a ring of jacks, a cord between two of them for each
/// connection in its own colour (see `hero_buttons`); lit while the window is open.
fn matrix_button<'a>(open: bool, cables: Vec<hero_buttons::Cable>, d: f32) -> Element<'a, Message> {
    let tip = match cables.len() {
        0 => "modulation matrix (its own window)".to_string(),
        1 => "modulation matrix: 1 connection".to_string(),
        n => format!("modulation matrix: {n} connections"),
    };
    let b = hero_buttons::matrix(open, cables, d, Message::Matrix(crate::app::matrix_window::MatrixMsg::Open));
    iced::widget::tooltip(b, container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), iced::widget::tooltip::Position::Bottom)
        .gap(4)
        .into()
}

/// The chord sheet window's button (the toolbar's, the piano room's): a grid of cells (see
/// `hero_buttons`); lit while the window is open.
pub fn sheet_button<'a>(open: bool, d: f32) -> Element<'a, Message> {
    let b = hero_buttons::sheet(open, d, Message::Super(crate::app::super_matrix::SuperMsg::Open));
    tipped(b, "chord sheet", iced::widget::tooltip::Position::Bottom)
}

/// The plugin wall's button: a few tiles packed; lit while the wall is open.
fn wall_button<'a>(open: bool, d: f32) -> Element<'a, Message> {
    let b = hero_buttons::wall(open, d, Message::Wall(crate::app::wall::WallMsg::Toggle));
    tipped(b, if open { "close the plugin wall (p)" } else { "plugin wall: every plugin's window side by side (p)" }, iced::widget::tooltip::Position::Bottom)
}

/// The record button's lamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    Off,
    /// Waiting for the loop or the first move: a red ring, the dot blinking.
    Armed,
    Recording,
}

/// A session's readout beside the record button: a cancel, the time over the bar and pass
/// ("armed" over what it waits for). Cancel asks once while recording ("discard?").
fn readout<'a>(r: &crate::app::sessions::Readout) -> Element<'a, Message> {
    let cancel = button(container(text("×").type_size(14).color(if r.cancel_armed { theme::error() } else { theme::text_dim() })).center(Length::Fill))
        .width(CANCEL_D)
        .height(CANCEL_D)
        .padding(0)
        .style(theme::icon_button(r.cancel_armed))
        .on_press(Message::Sess(crate::app::sessions::SessMsg::Cancel));
    let tip = if !r.recording {
        "disarm"
    } else if r.cancel_armed {
        "press again to discard the session"
    } else {
        "cancel: nothing is kept"
    };
    let cancel = tipped(cancel.into(), tip, iced::widget::tooltip::Position::Bottom);
    let (top, ink) = if r.cancel_armed {
        ("discard?".to_string(), theme::error())
    } else {
        (r.top.clone(), if r.recording { theme::rec() } else { theme::text_dim() })
    };
    let words = iced::widget::column![
        text(top).type_size(TEXT_SM).color(ink).wrapping(text::Wrapping::None),
        text(r.bottom.clone()).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None),
    ]
    .spacing(0)
    .width(READOUT_W)
    .align_x(Alignment::End);
    row![cancel, words].spacing(8).align_y(Alignment::Center).into()
}

/// The record button's least size in the toolbar (the session record's, compact), and its
/// ring's width there and above; a smaller one's ring and glow narrow with it (the ring to a
/// point at the least).
const REC_FULL_D: f32 = CENTRE_COMPACT.round;
const REC_RING_W: f32 = 1.5;

/// The record button, `d` across: the classic one, a red dot in a white ring. Armed, the ring
/// turns red and the dot blinks with `pulse`; recording, the dot fills more of the ring and
/// glows, the glow breathing with `pulse`. The session record's (the toolbar's), and smaller
/// the track headers' (see `app::rec_lane`).
pub fn rec_button<'a>(lamp: Lamp, pulse: f32, press: Message, d: f32) -> Element<'a, Message> {
    rec_button_with(lamp, pulse, press, d, false)
}

/// [`rec_button`]; `bright_at_rest`: its idle ring white at rest and dim under the pointer (the
/// track headers'), else dim at rest and white under the pointer (the toolbar's).
pub fn rec_button_with<'a>(lamp: Lamp, pulse: f32, press: Message, d: f32, bright_at_rest: bool) -> Element<'a, Message> {
    let k = (d / REC_FULL_D).min(1.0);
    let on = lamp == Lamp::Recording;
    let dot_d = d * if on { 0.66 } else { 0.5 };
    let dot_color = if lamp == Lamp::Armed { theme::fade(theme::rec_lamp(), 0.35 + 0.65 * pulse) } else { theme::rec_lamp() };
    let dot = container(space()).width(dot_d).height(dot_d).style(move |_| container::Style {
        background: Some(iced::Background::Color(dot_color)),
        border: iced::Border { radius: (dot_d / 2.0).into(), ..iced::Border::default() },
        shadow: if on {
            iced::Shadow { color: theme::fade(theme::rec_lamp(), 0.35 + 0.45 * pulse), offset: iced::Vector::ZERO, blur_radius: k * (6.0 + 8.0 * pulse) }
        } else {
            iced::Shadow::default()
        },
        ..container::Style::default()
    });
    button(container(dot).center(Length::Fill))
        .width(d)
        .height(d)
        .padding(0)
        .style(move |_, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let ring = match lamp {
                Lamp::Armed => theme::rec(),
                _ if on => theme::text(),
                _ if hot != bright_at_rest => theme::text(),
                _ => theme::text_dim(),
            };
            button::Style {
                background: hot.then_some(iced::Background::Color(theme::surface())),
                border: iced::Border { color: ring, width: (REC_RING_W * k).max(1.0), radius: (d / 2.0).into() },
                ..button::Style::default()
            }
        })
        .on_press(press)
        .into()
}

#[cfg(test)]
mod tests {
    use super::{
        CENTRE_COMPACT, CENTRE_FULL, MIN_GAP, MIN_WINDOW_W, MODE_MAX_W, TOOLBAR_RIGHT, centre_reach, ellipsized, fit, left_fixed, mode_text_w,
        right_at, text_w,
    };
    use crate::model::scales;
    use crate::ui::theme;

    /// The longest mode name, the widest key and grid labels.
    fn worst() -> (String, &'static str, &'static str) {
        let mode = scales::mode_names().into_iter().max_by_key(|m| m.chars().count()).unwrap_or("minor").to_string();
        (mode, "c#", "1/16t")
    }

    #[test]
    fn nothing_overlaps_from_the_least_window_width_up() {
        let (mode, key, grid) = worst();
        for recording in [false, true] {
            for w in (MIN_WINDOW_W as u32..=2400).step_by(20) {
                let w = w as f32;
                let f = fit(w, &"x".repeat(60), key, &mode, grid, recording);
                let (l, r) = centre_reach(recording, f.centre());
                let right = right_at(w, key, &mode, grid, recording);
                assert!(w - TOOLBAR_RIGHT - right >= w / 2.0 + r + MIN_GAP - 0.01, "right group into the centre at {w}");
                assert!(
                    theme::TOOLBAR_LEFT + left_fixed(recording, f.new_button, f.centre().round, f.folder) + f.name_w <= w / 2.0 - l - MIN_GAP + 0.01,
                    "left group into the centre at {w} (recording {recording}): {f:?} over by {}",
                    theme::TOOLBAR_LEFT + left_fixed(recording, f.new_button, f.centre().round, f.folder) + f.name_w - (w / 2.0 - l - MIN_GAP)
                );
            }
        }
    }

    #[test]
    fn every_built_in_scale_shows_whole_at_1440_and_the_longest_as_far_as_it_fits() {
        for m in scales::mode_names() {
            assert!(mode_text_w(m) <= MODE_MAX_W, "{m} wider than the most");
            let f = fit(1440.0, "untitled", "c#", m, "1/16t", false);
            assert!(f.mode_w >= mode_text_w(m), "{m} cut at 1440: {f:?}");
            assert_eq!(ellipsized(m, f.mode_w), m);
        }
        // The least window: the longest name takes what the right end leaves it, more than the
        // least, cut short with "…" (nothing overlaps: see above).
        let (mode, key, grid) = worst();
        let f = fit(MIN_WINDOW_W, "untitled", key, &mode, grid, false);
        let shown = ellipsized(&mode, f.mode_w);
        assert!(mode_text_w(&shown) <= f.mode_w + 0.01 && shown.ends_with('…'), "{shown} in {}", f.mode_w);
        assert!(f.mode_w > 56.0, "{f:?}");
        // The church modes whole at the least width too; longer names as far as they fit.
        for m in ["major", "minor", "dorian", "phrygian", "lydian", "mixolydian", "locrian"] {
            let f = fit(MIN_WINDOW_W, "untitled", key, m, grid, false);
            assert_eq!(ellipsized(m, f.mode_w), m, "{f:?}");
        }
        assert_eq!(ellipsized("minor", 56.0), "minor");
        assert_eq!(ellipsized("harmonic minor", mode_text_w("harmonic…")), "harmonic…");
    }

    #[test]
    fn the_right_end_gives_way_in_order() {
        let (mode, key, grid) = worst();
        let at = |w: f32| fit(w, "untitled", key, &mode, grid, false);
        assert!(at(1800.0).captions && at(1800.0).shuffle_slider && at(1800.0).fullscreen && !at(1800.0).compact);
        // The default window keeps the centre's buttons at their full size (but beside a
        // long scale's name: there the snap and light/dark buttons stay instead).
        assert!(!fit(1280.0, "untitled", key, "minor", grid, false).compact && !at(1500.0).compact);
        let narrow = at(MIN_WINDOW_W);
        assert!(!narrow.captions && !narrow.shuffle_slider);
        // Wider is never barer.
        let mut last = at(MIN_WINDOW_W);
        for w in (MIN_WINDOW_W as u32..=1800).step_by(10) {
            let f = at(w as f32);
            assert!(
                f.captions >= last.captions
                    && f.bpm >= last.bpm
                    && f.shuffle_slider >= last.shuffle_slider
                    && f.fullscreen >= last.fullscreen
                    && f.light >= last.light
                    && f.snap >= last.snap
                    && f.mode_w >= last.mode_w
                    && f.compact <= last.compact
                    && f.tight <= last.tight,
                "at {w}: {f:?} after {last:?}"
            );
            last = f;
        }
        assert_eq!(fit(1400.0, "untitled", key, "minor", grid, false).name_w, text_w("untitled", theme::TEXT_MD), "a short name whole");
    }

    #[test]
    fn the_folders_room_lines_up_with_the_rail_and_the_left_end_clears_the_window_controls() {
        // The folder's (empty) room centred on the rail's centre line, the trigger 30 high
        // centred in the row, under the traffic lights' circles (12 points, centred in their
        // band) where they are.
        let folder_mid = theme::TOOLBAR_LEFT + theme::PROJECT_PAD_X + theme::FOLDER_BOX / 2.0;
        assert!((folder_mid - (theme::OUTER + theme::RAIL_W / 2.0)).abs() < 0.01, "{folder_mid}");
        let trigger_top = theme::TOOLBAR_TOP + (theme::TOOLBAR_H - 30.0) / 2.0;
        assert!(trigger_top >= theme::TRAFFIC_LIGHTS_H / 2.0 + 6.0 + 2.0, "{trigger_top}");
        let row_mid = theme::TOOLBAR_TOP + theme::TOOLBAR_H / 2.0;
        for c in [CENTRE_FULL, CENTRE_COMPACT] {
            // The top margin is the side margin: the play button's top `OUTER` down (the full
            // size's metal within two points of it).
            assert!((row_mid - c.play / 2.0 - theme::OUTER).abs() <= 2.0, "{c:?}");
        }
    }

    /// The boxes of the containers with `ids` in the main window, as laid out now.
    fn boxes(l: &mut crate::look::Look, ids: &[&'static str]) -> Vec<(&'static str, iced::Rectangle)> {
        use iced::advanced::widget::{Id, Operation};
        struct B(Vec<&'static str>, Vec<(&'static str, iced::Rectangle)>);
        impl Operation for B {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
                if let Some(n) = self.0.iter().find(|n| id == Some(&Id::new(n))) {
                    self.1.push((*n, bounds));
                }
            }
        }
        let mut b = B(ids.to_vec(), Vec::new());
        l.operate(&mut b);
        b.1
    }

    fn window(size: &str) -> Option<crate::look::Look> {
        let Ok(mut l) = crate::look::Look::new(crate::app::Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return None;
        };
        l.step(&format!("size={size}")).ok()?;
        Some(l)
    }

    #[test]
    fn in_the_window_the_left_end_shares_the_play_buttons_centre_line_at_both_sizes() {
        for size in ["1440x900", "960x640"] {
            let Some(mut l) = window(size) else { return };
            let b = boxes(&mut l, &[super::LEFT_ID, super::PLAY_ID]);
            let (left, play) = (b.iter().find(|x| x.0 == super::LEFT_ID).unwrap().1, b.iter().find(|x| x.0 == super::PLAY_ID).unwrap().1);
            assert!((left.center_y() - play.center_y()).abs() <= 0.5, "{size}: the left end centred at {}, the play button at {}", left.center_y(), play.center_y());
        }
    }

    #[test]
    fn in_the_window_the_play_button_has_twice_the_room_and_the_dog_sits_between_the_groups() {
        use super::{DOG_ID, MAKE_ID, PLAY_ID, REC_ID};
        for (size, was) in [("1440x900", 12.0), ("960x640", 6.0)] {
            let Some(mut l) = window(size) else { return };
            let ids = [MAKE_ID, DOG_ID, REC_ID, PLAY_ID, super::LOOP_ID, super::LEFT_ID];
            let at = |b: &[(&str, iced::Rectangle)], id: &str| b.iter().find(|x| x.0 == id).map(|x| x.1);
            let calm = boxes(&mut l, &ids);
            let (rec, play) = (at(&calm, REC_ID).unwrap(), at(&calm, PLAY_ID).unwrap());
            assert!((play.x - rec.x - rec.width - 2.0 * was).abs() < 0.5, "{size}: {rec:?} {play:?}");
            let c = fit(l.app.view.window_w, "untitled", "a", "minor", "1/16", false).centre();
            let looping = at(&calm, super::LOOP_ID).unwrap();
            assert!((looping.x - c.near - c.round - play.x - play.width - 2.0 * was).abs() < 0.5, "{size}: {play:?} {looping:?}");
            assert!((play.center_x() - l.app.view.window_w / 2.0).abs() < 0.5, "{size}: on the window's centre");
            assert!(at(&calm, DOG_ID).is_none(), "{size}: calm, no dog");
            l.step("msg=watchdog").unwrap();
            let b = boxes(&mut l, &ids);
            let (make, dog) = (at(&b, MAKE_ID).unwrap(), at(&b, DOG_ID).expect("the dog"));
            assert_eq!((make, at(&b, REC_ID)), (at(&calm, MAKE_ID).unwrap(), Some(rec)), "{size}: it moves nothing");
            let mid = (make.x + make.width + rec.x) / 2.0;
            assert!((dog.center_x() - mid).abs() < 0.6, "{size}: {dog:?} between {make:?} and {rec:?}");
            assert!(dog.x > make.x + make.width && dog.x + dog.width < rec.x, "{size}: clear of both");
        }
    }

    #[test]
    fn in_the_window_the_tempos_chevrons_step_it_and_it_still_takes_typing() {
        for size in ["1440x900", "960x640"] {
            let Some(mut l) = window(size) else { return };
            let b = boxes(&mut l, &[super::TEMPO_UP_ID, super::TEMPO_DOWN_ID]);
            let at = |id: &str| b.iter().find(|x| x.0 == id).map(|x| x.1.center()).unwrap();
            let (up, down) = (at(super::TEMPO_UP_ID), at(super::TEMPO_DOWN_ID));
            assert!(up.y < down.y, "{size}: up over down");
            let bpm = l.app.studio.bpm();
            l.step(&format!("click={},{}", up.x, up.y)).unwrap();
            assert_eq!(l.app.studio.bpm(), bpm + 1.0, "{size}: up one");
            l.step(&format!("click={},{}", down.x, down.y)).unwrap();
            l.step(&format!("click={},{}", down.x, down.y)).unwrap();
            assert_eq!(l.app.studio.bpm(), bpm - 1.0, "{size}: down two");
            // The number still takes typing (a click focuses it, as before).
            let mut focus = iced::advanced::widget::operation::focusable::focus::<()>(iced::advanced::widget::Id::new(super::TEMPO_ID));
            l.operate(&mut focus);
            for _ in 0..3 {
                l.step("key=backspace").unwrap();
            }
            l.step("type=97").unwrap();
            l.step("key=enter").unwrap();
            assert_eq!(l.app.studio.bpm(), 97.0, "{size}: typed");
        }
    }

    #[test]
    fn in_the_window_the_snap_toggle_is_between_the_grid_and_the_shuffle_and_switches_snap() {
        for size in ["1440x900", "960x640"] {
            let Some(mut l) = window(size) else { return };
            let b = boxes(&mut l, &[super::GRID_ID, super::SNAP_ID, super::SHUFFLE_ID]);
            let at = |id: &str| b.iter().find(|x| x.0 == id).map(|x| x.1).unwrap_or_else(|| panic!("{size}: {id}"));
            let (grid, snap, shuffle) = (at(super::GRID_ID), at(super::SNAP_ID), at(super::SHUFFLE_ID));
            assert!(grid.x + grid.width <= snap.x && snap.x + snap.width <= shuffle.x, "{size}: {grid:?} {snap:?} {shuffle:?}");
            assert!((snap.center_y() - grid.center_y()).abs() <= 0.5, "{size}: on the row's line");
            let was = l.app.view.snap;
            let c = snap.center();
            l.step(&format!("click={},{}", c.x, c.y)).unwrap();
            assert_eq!(l.app.view.snap, !was, "{size}: switched");
        }
    }
}

#[cfg(test)]
mod tempo_tests {
    use super::{TEMPO_ID, TEMPO_W};
    use crate::app::Tangents;
    use iced::Rectangle;
    use iced::advanced::widget::{Id, Operation, operation::TextInput};

    /// The tempo field in the window, and the "bpm" caption.
    #[derive(Default)]
    struct Find(Option<Rectangle>, Option<Rectangle>);
    impl Operation for Find {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
        fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, _: &mut dyn TextInput) {
            if id == Some(&Id::new(TEMPO_ID)) {
                self.0 = Some(bounds);
            }
        }
        fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
            if text == "bpm" {
                self.1 = Some(bounds);
            }
        }
    }

    #[test]
    fn the_tempo_field_is_narrower_its_number_right_aligned_the_bpm_beside_it() {
        const { assert!(TEMPO_W < 40.0, "a bit less wide than before") };
        let Ok(mut l) = crate::look::Look::new(Tangents::boot(None)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        l.step("size=1440x900").unwrap();
        l.settle(&[]);
        let mut f = Find::default();
        l.operate(&mut f);
        let field = f.0.expect("the tempo field");
        assert!((field.width - TEMPO_W).abs() < 0.5, "{field:?}");
        let bpm = f.1.expect("the bpm caption");
        assert!(bpm.x >= field.x + field.width && bpm.x - (field.x + field.width) < 20.0, "bpm right beside it: {field:?} {bpm:?}");
        // The number's ink lies to the right: nothing in its first quarter.
        let (w, _, px) = l.pixels();
        let k = w as f32 / 1440.0;
        let at = |x: f32, y: f32| {
            let i = 4 * ((y * k) as usize * w as usize + (x * k) as usize);
            px[i..i + 3].iter().map(|v| u32::from(*v)).sum::<u32>()
        };
        let ground = at(field.x + 1.0, field.y + 2.0);
        let ink = |x0: f32, x1: f32| {
            let mut x = x0;
            let mut found = false;
            while x < x1 {
                let mut y = field.y + 3.0;
                while y < field.y + field.height - 3.0 {
                    found |= at(x, y).abs_diff(ground) > 120;
                    y += 1.0;
                }
                x += 1.0;
            }
            found
        };
        assert!(ink(field.x + field.width / 2.0, field.x + field.width - 1.0), "the number shows");
        assert!(!ink(field.x + 1.0, field.x + field.width / 4.0), "right-aligned: its left quarter empty");
    }
}
