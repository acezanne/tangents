//! The key panel: the project's root and mode chosen in one large panel over the editors, as
//! wide as the canvas's grid (from the bar-1 line to its right edge), pushing the chord row and
//! the canvas down while it is open (the toolbar's key and scale both open and close it). On the
//! left the twelve roots as blocks in one column, c at the top (the chord blocks' shape, a little
//! less tall: the chosen one washed in its note colour, the others just their colour line; the
//! panel as tall as the column, its blocks less tall in a short window), then the mode list (as
//! many rows as the panel's height holds); on the
//! right, on the secondary background, what the scale is: its name, a word on its character, its
//! notes on a staff and as tablature (guitar, bass, ukulele or banjo, see `model::spelling`; the
//! switch stacked beside it), a keyboard with its keys lit, and a preview that plays it up on the
//! selected instrument.
//!
//! While open: ↑/↓ the mode before or after (stopping at the list's ends), shift ↑/↓ the root
//! (round the twelve), escape closes it; nothing else takes those keys then, and a focused text
//! field keeps them. It closes only by its close button, the toolbar's key or scale again, or
//! escape. Whether it is open is the window's state: not in the project, no undo step. Setting
//! the root or mode goes through the same messages as ever (`SetRoot`, `SetMode`: one undo step
//! each).
//!
//! **Project key or modulate.** What is chosen is the project's key (what the notes are written in
//! and the shapes land on), or, switched to "modulate", the key the tracks are moved to from there:
//! chosen like a chord ([`ChordMsg::Modulate`]), it comes in at the next beat or bar, is kept by the
//! events lane, makes parts, and is no undo step. The project's key stays; "back" returns to it.
//!
//! **The preview** plays the scale up, root to octave, on the inspected instrument (a canvas or
//! piano roll instrument), or with drums, audio or main inspected on the arrangement's first
//! instrument; with none the button is off. Its notes go out as auditions (`audition`): the same
//! live path as the keys on the gutter, so they sound as the instrument does, and nothing is
//! written into the project. The app's upkeep tick steps it (the busy subscription runs while
//! it plays), against times fixed at its start so it keeps time whatever the tick does. Pressed
//! again it stops; a new root or mode restarts it; closing the panel, the instrument going or
//! another project stops it, each time ending the note that sounds.
//!
//! **Folding.** While the panel or the chord matrix is open, the drum and audio tracks show
//! folded, so the editors keep their room. Nothing is changed for that: a track shows folded if
//! the user folded it, or while one of the two is open unless the user opened it since (the
//! `fold_except` list, emptied when both are closed). A fold or unfold by hand meanwhile is the
//! user's own and stays afterwards.

use crate::ui::theme::Typeset as _;
use super::chords::ChordMsg;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::mode_info;
use crate::model::scales::{self, COMMON_COUNT, NOTE_NAMES};
use crate::model::spelling::{self, Spelled, TabInstrument};
use crate::ui::icons::{Icon, icon};
use crate::ui::key_panel::{self as draw, Part, Sheet, SheetInput};
use crate::ui::theme;
use iced::widget::{Column, button, column, container, mouse_area, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding, Task};
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// The room under the panel before the chord row.
const BELOW: f32 = 10.0;
/// The roots' blocks (one column of twelve; a little less tall than the chord blocks) and the gap
/// between them, full and compact (when the canvas would keep less than
/// `chord_panel::CANVAS_KEEP` under the full panel); the modes' rows.
pub const ROOT_W: f32 = 30.0;
pub const ROOT_H: f32 = 24.0;
const ROOT_GAP: f32 = 3.0;
const ROOT_H_COMPACT: f32 = 21.0;
const ROOT_GAP_COMPACT: f32 = 2.0;
const MODE_H: f32 = 20.0;
/// Under the mode list: the room and the keys' hint.
const HINT_H: f32 = 6.0 + 14.0;
/// The modes' column, wide and narrow (under [`MODES_WIDE_FROM`] points of panel).
const MODES_W: f32 = 172.0;
pub(super) const MODES_W_NARROW: f32 = 112.0;
const MODES_WIDE_FROM: f32 = 700.0;
/// The panel's edge, the secondary side's padding.
const EDGE: f32 = 1.0;
const SIDE_PAD: f32 = 10.0;
/// The mode's haiku: its lines, each this tall.
const ABOUT_LINES: usize = 3;
const ABOUT_LINE_H: f32 = 14.0;
/// Room for the longest line of a haiku.
const HAIKU_W: f32 = 200.0;
/// The line that says what is chosen: the project's key or a modulation.
const AIM_H: f32 = 22.0;
/// The title line's height.
const TITLE_H: f32 = 24.0;
/// Rows of the mode list in view at the least (the panel's height may hold more, see
/// [`KeyGeo::shown`]).
pub const MODES_SHOWN: usize = 10;
const PAD: f32 = 12.0;
/// The preview: a note every `STEP`, each sounding `NOTE`, the octave at the top `LAST`.
pub const STEP: Duration = Duration::from_millis(300);
const NOTE: Duration = Duration::from_millis(280);
const LAST: Duration = Duration::from_millis(750);
const VELOCITY: u8 = 96;

#[derive(Debug, Clone)]
pub enum KeyMsg {
    /// The toolbar's key or scale: open or close.
    Toggle,
    Close,
    /// A mode by its place in the list, or a root (from the columns).
    Mode(usize),
    Root(u8),
    /// The mode `n` places on (clamped at the list's ends), the root `n` semitones on (round).
    StepMode(i32),
    StepRoot(i32),
    /// The mode list scrolled by rows (fractions add up).
    Scroll(f32),
    /// What is chosen is a modulation (true), or the project's key.
    Modulate(bool),
    /// From the modulation back to the project's key.
    Home,
    Preview,
    Tab(TabInstrument),
    /// The notes on a keyboard, on a staff or as tablature, where one shows at a time (the chord sheet's).
    Part(Part),
}

/// The panel's measures at a width (see [`Tangents::key_geo`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyGeo {
    pub info_w: f32,
    /// The panel's height (without the room under it).
    pub h: f32,
    /// The mode list's rows in view.
    pub shown: usize,
    /// The roots' blocks less tall (a short window).
    pub compact: bool,
}

/// The key's control as one place shows it (see [`Tangents::key_body`]): the panel here, or the
/// chord sheet's side panel.
pub(super) struct KeyShow {
    pub root: u8,
    pub mode: String,
    pub geo: KeyGeo,
    pub mode_w: f32,
    /// The mode list's first row in view.
    pub top: usize,
    /// Narrow: the keyboard, the staff or the tab at a time with their switch, the notes' names on a line of
    /// their own, no close button. None: the panel, with all.
    pub one: Option<Part>,
    pub play: KeyPlay,
}

/// The preview as the control shows it: whether there is something to play it on, whether it
/// plays, the note sounding (its place in the scale).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct KeyPlay {
    pub can: bool,
    pub on: bool,
    pub lit: Option<usize>,
}

/// The narrow control's measures, `width` wide: as tall as the roots' column, compact (one view
/// at a time needs no more).
pub(super) fn narrow_geo(width: f32) -> KeyGeo {
    let left = PAD + roots_w() + PAD + 1.0 + PAD + MODES_W_NARROW + PAD;
    let h = roots_h(true);
    KeyGeo { info_w: width - left - 2.0 * SIDE_PAD, h: h + 2.0 * PAD, shown: ((h - HINT_H) / MODE_H).floor() as usize, compact: true }
}

/// How wide the panel is over a grid `grid` wide: as wide, but where that would cut a haiku's
/// lines (a small window) some way into the margin at its right.
pub(super) fn panel_w(grid: f32) -> f32 {
    let left = PAD + roots_w() + PAD + 1.0 + PAD + MODES_W_NARROW + PAD;
    let least = left + EDGE + 2.0 * SIDE_PAD + HAIKU_W;
    grid.max(least.min(grid + crate::model::viewport::TAIL))
}

/// The roots' column's height: twelve blocks and the gaps between.
pub fn roots_h(compact: bool) -> f32 {
    if compact { 12.0 * ROOT_H_COMPACT + 11.0 * ROOT_GAP_COMPACT } else { 12.0 * ROOT_H + 11.0 * ROOT_GAP }
}

/// A preview playing.
#[derive(Debug, Clone)]
pub struct Preview {
    pub track: TrackId,
    channel: u8,
    /// The key it plays (a change restarts it).
    key: (u8, String),
    pub pitches: Vec<u8>,
    /// The next note to play, and when.
    at: usize,
    next: Instant,
    sounding: Option<u8>,
}

impl Preview {
    /// The note sounding now (its place in the scale), if any.
    pub fn lit(&self) -> Option<usize> {
        self.sounding.and(self.at.checked_sub(1))
    }
}

/// The mode `by` places from `current` in `names`, held at the ends.
pub fn step_mode<'a>(names: &[&'a str], current: &str, by: i32) -> &'a str {
    let at = names.iter().position(|m| *m == current).unwrap_or(0) as i64;
    let to = (at + i64::from(by)).clamp(0, names.len() as i64 - 1).max(0) as usize;
    names.get(to).copied().unwrap_or("minor")
}

/// The root `by` semitones from `root`, round the twelve.
pub fn step_root(root: u8, by: i32) -> u8 {
    (i32::from(root % 12) + by).rem_euclid(12) as u8
}

/// The first row of a list window of `shown` rows over `n`, moved as little as possible from
/// `top` so row `sel` is in it.
pub fn keep_in_view(top: usize, sel: usize, shown: usize, n: usize) -> usize {
    let top = if sel < top {
        sel
    } else if sel >= top + shown {
        sel + 1 - shown
    } else {
        top
    };
    top.min(n.saturating_sub(shown))
}

/// The track a preview plays on: the inspected instrument (a canvas instrument is `synth`, the
/// active one), else the first of `instruments` (arrangement order), else none.
pub fn preview_target(tab: Channel, synth: TrackId, instruments: &[TrackId]) -> Option<TrackId> {
    let own = match tab {
        Channel::Inst(_) => Some(synth),
        Channel::Roll(t) => Some(TrackId(t)),
        _ => None,
    };
    own.filter(|t| instruments.contains(t)).or_else(|| instruments.first().copied())
}

/// Whether a drum or audio track shows folded: folded by the user, or held folded (the panel or
/// the matrix open) and not opened by hand since.
pub fn shown_folded(user: &[u64], hold: bool, except: &[u64], t: u64) -> bool {
    user.contains(&t) || (hold && !except.contains(&t))
}

impl Tangents {
    // ---- folding -----------------------------------------------------------------------------

    /// The panel or the chord matrix is open: the drum and audio tracks show folded.
    pub(super) fn fold_hold(&self) -> bool {
        self.view.key_panel || self.chords.open
    }

    pub(super) fn drum_folded(&self, t: u64) -> bool {
        shown_folded(&self.view.folded_drums, self.fold_hold(), &self.view.fold_except, t)
    }

    pub(super) fn audio_folded(&self, t: u64) -> bool {
        shown_folded(&self.view.folded_audio, self.fold_hold(), &self.view.fold_except, t)
    }

    /// A drum (or audio) track folded or opened by hand: the user's own from now on.
    pub(super) fn toggle_fold(&mut self, audio: bool, t: u64) {
        let shown = if audio { self.audio_folded(t) } else { self.drum_folded(t) };
        let hold = self.fold_hold();
        let user = if audio { &mut self.view.folded_audio } else { &mut self.view.folded_drums };
        user.retain(|x| *x != t);
        if shown {
            if hold && !self.view.fold_except.contains(&t) {
                self.view.fold_except.push(t);
            }
        } else {
            user.push(t);
            self.view.fold_except.retain(|x| *x != t);
        }
    }

    // ---- messages ----------------------------------------------------------------------------

    /// The key the panel shows and sets: the project's, or the modulation (see the module notes).
    fn panel_aim(&self) -> (u8, String) {
        if self.view.key_panel && self.view.key_modulate { self.hand_key() } else { self.studio.key() }
    }

    /// The panel's key becomes `root` `mode` (one of them another than now).
    fn aim_at(&mut self, root: u8, mode: &str) -> Task<Message> {
        if self.view.key_modulate {
            return self.dispatch(Message::Chords(ChordMsg::Modulate(Some((root % 12, mode.to_string())))));
        }
        if root % 12 != self.studio.key().0 { self.dispatch(Message::SetRoot(root % 12)) } else { self.dispatch(Message::SetMode(mode.to_string())) }
    }

    pub(super) fn key_msg(&mut self, m: KeyMsg) -> Task<Message> {
        let names = scales::mode_names();
        let (root, mode) = self.panel_aim();
        let shown = self.modes_shown();
        match m {
            KeyMsg::Toggle => {
                if self.view.key_panel {
                    self.close_key_panel();
                } else {
                    self.view.popup = None;
                    self.view.key_panel = true;
                    self.view.key_list_top = names
                        .iter()
                        .position(|m| *m == mode)
                        .map_or(0, |sel| keep_in_view(sel.saturating_sub(shown / 2 - 1), sel, shown, names.len()));
                }
            }
            KeyMsg::Close => self.close_key_panel(),
            KeyMsg::Mode(i) => {
                if let Some(m) = names.get(i).filter(|m| **m != mode) {
                    return self.aim_at(root, m);
                }
            }
            KeyMsg::Root(r) => {
                if r % 12 != root {
                    return self.aim_at(r, &mode);
                }
            }
            KeyMsg::StepMode(by) => {
                let to = step_mode(&names, &mode, by);
                if let Some(sel) = names.iter().position(|m| *m == to) {
                    self.view.key_list_top = keep_in_view(self.view.key_list_top, sel, shown, names.len());
                }
                if to != mode {
                    return self.aim_at(root, to);
                }
            }
            KeyMsg::StepRoot(by) => return self.aim_at(step_root(root, by), &mode),
            KeyMsg::Modulate(on) => self.view.key_modulate = on,
            KeyMsg::Home => return self.dispatch(Message::Chords(ChordMsg::Modulate(None))),
            KeyMsg::Scroll(rows) => {
                let f = self.view.key_list_frac + rows;
                let whole = f.trunc();
                self.view.key_list_frac = f - whole;
                let most = names.len().saturating_sub(shown) as i64;
                self.view.key_list_top = (self.view.key_list_top as i64 + whole as i64).clamp(0, most) as usize;
            }
            KeyMsg::Preview => {
                if self.scale_preview.is_some() {
                    self.preview_stop();
                } else {
                    self.preview_start(Instant::now());
                }
            }
            KeyMsg::Tab(t) => self.set_tab_instrument(t),
            KeyMsg::Part(_) => {}
        }
        Task::none()
    }

    fn close_key_panel(&mut self) {
        self.view.key_panel = false;
        self.preview_stop();
    }

    /// The tablature's instrument, kept in the prefs (app-wide).
    pub(super) fn set_tab_instrument(&mut self, t: TabInstrument) {
        if self.view.tab_inst == t {
            return;
        }
        self.view.tab_inst = t;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            let want = (t != TabInstrument::default()).then_some(t);
            if prefs.tab_instrument != want {
                prefs.tab_instrument = want;
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// What the panel takes while open: ↑/↓ (shift: the root) and escape.
    pub(super) fn key_panel_takes(&mut self, m: &Message) -> Option<Task<Message>> {
        if !self.view.key_panel {
            return None;
        }
        match m {
            Message::Escape if self.view.popup.is_none() && self.ctx.menu.is_none() => {
                self.close_key_panel();
                Some(Task::none())
            }
            Message::Nudge(n) if n.steps == 0 && n.beats == 0 && n.semitones != 0 => {
                // Up is the row above (the list's order); with shift the semitones are twelve.
                let by = if n.semitones > 0 { -1 } else { 1 };
                let step = if n.semitones.abs() >= 12 { KeyMsg::StepRoot(by) } else { KeyMsg::StepMode(by) };
                Some(super::keys::unless_typing(Message::KeyPanel(step)))
            }
            _ => None,
        }
    }

    /// After every message: the preview follows the panel, the key and its instrument; the
    /// mode list keeps a mode set elsewhere (an undo) in view; the hand-opened tracks are
    /// forgotten once nothing holds the tracks folded.
    pub(super) fn key_panel_follow(&mut self) {
        if !self.fold_hold() && !self.view.fold_except.is_empty() {
            self.view.fold_except.clear();
        }
        let key = self.panel_aim();
        if self.view.key_panel && self.view.key_seen.as_ref() != Some(&key) {
            let names = scales::mode_names();
            if let Some(sel) = names.iter().position(|m| *m == key.1) {
                self.view.key_list_top = keep_in_view(self.view.key_list_top, sel, self.modes_shown(), names.len());
            }
            self.view.key_seen = Some(key.clone());
        }
        let Some(p) = &self.scale_preview else { return };
        let gone = self.studio.engine.session().track(p.track).is_none();
        if !(self.view.key_panel || self.super_keys_shown()) || gone {
            self.preview_stop();
        } else if p.key != key {
            self.preview_stop();
            self.preview_start(Instant::now());
        }
    }

    // ---- the preview -------------------------------------------------------------------------

    /// The instruments in arrangement order (canvas and piano roll ones).
    fn instruments_in_order(&self) -> Vec<TrackId> {
        let ours: Vec<TrackId> = self.studio.instruments().iter().chain(self.studio.roll_tracks().iter()).map(|i| i.track).collect();
        self.studio.engine.session().tracks.iter().map(|t| t.id).filter(|t| ours.contains(t)).collect()
    }

    pub(super) fn preview_track(&self) -> Option<TrackId> {
        preview_target(self.tab(), self.studio.synth, &self.instruments_in_order())
    }

    pub(super) fn preview_start(&mut self, now: Instant) {
        self.preview_stop();
        let Some(track) = self.preview_track() else { return };
        let key = self.panel_aim();
        let pitches: Vec<u8> = spelling::spell(key.0, &key.1).unwrap_or_default().iter().map(|n| n.midi).collect();
        if pitches.is_empty() {
            return;
        }
        let channel = self.studio.audition_channel(track);
        self.scale_preview = Some(Preview { track, channel, key, pitches, at: 0, next: now, sounding: None });
        self.preview_tick(now);
    }

    /// Ends the preview and its note.
    pub(super) fn preview_stop(&mut self) {
        if let Some(p) = self.scale_preview.take()
            && let Some(n) = p.sounding
        {
            self.audition.release(p.channel, n);
        }
    }

    /// Plays the notes due by `now`; past the last one's time, the preview ends.
    pub(super) fn preview_tick(&mut self, now: Instant) {
        loop {
            let Some(p) = &mut self.scale_preview else { return };
            if p.next > now {
                return;
            }
            if let Some(n) = p.sounding.take() {
                self.audition.release(p.channel, n);
            }
            let Some(&pitch) = p.pitches.get(p.at) else {
                self.scale_preview = None;
                return;
            };
            let last = p.at + 1 == p.pitches.len();
            self.audition.play(p.channel, pitch, VELOCITY, if last { LAST } else { NOTE });
            p.sounding = Some(pitch);
            p.at += 1;
            p.next += if last { LAST } else { STEP };
        }
    }

    /// Whether the preview plays (the busy tick runs then).
    pub(super) fn preview_live(&self) -> bool {
        self.scale_preview.is_some()
    }

    // ---- the view ----------------------------------------------------------------------------

    /// The panel's height in the editors' column (none while closed).
    pub(super) fn key_panel_h(&self) -> f32 {
        if self.view.key_panel { self.key_geo(self.chord_room()).h + BELOW } else { 0.0 }
    }

    /// The mode list's rows in view as the panel is laid out now.
    pub(super) fn modes_shown(&self) -> usize {
        self.key_geo(self.chord_room()).shown
    }

    /// The panel's measures at `width`: compact when the canvas would keep less than
    /// `chord_panel::CANVAS_KEEP` under the full panel (as the chord panel goes compact).
    pub(super) fn key_geo(&self, width: f32) -> KeyGeo {
        let full = self.key_geo_at(width, false);
        let editors = self.editors_h.get();
        if editors <= 0.0 {
            return full;
        }
        let rest = super::chords::ROW_H + self.events_slot_h() + super::chord_panel::DRUMS_LEAST;
        if editors - rest - full.h - BELOW < super::chord_panel::CANVAS_KEEP { self.key_geo_at(width, true) } else { full }
    }

    /// The panel's measures at `width`, `compact` or not: the info's width; the panel's height
    /// (the roots' column's or the info's, whichever is taller); the mode list's rows (as many
    /// as that height holds, never fewer than [`MODES_SHOWN`]).
    fn key_geo_at(&self, width: f32, compact: bool) -> KeyGeo {
        let width = panel_w(width);
        let (root, mode) = self.panel_aim();
        let mode_w = if width >= MODES_WIDE_FROM { MODES_W } else { MODES_W_NARROW };
        let left = PAD + roots_w() + PAD + 1.0 + PAD + mode_w + PAD;
        let info_w = (width - EDGE - left - 2.0 * SIDE_PAD).max(100.0);
        let notes = spelling::spell(root, &mode).unwrap_or_default();
        let span = (notes.first().map_or(60, |n| n.midi), notes.last().map_or(72, |n| n.midi));
        let info_h = TITLE_H + 4.0 + AIM_H + 4.0 + ABOUT_LINES as f32 * ABOUT_LINE_H + 4.0 + draw::boxes(info_w, span, None).size.height;
        let content_h = roots_h(compact).max(info_h).max(MODES_SHOWN as f32 * MODE_H + HINT_H);
        let shown = (((content_h - HINT_H) / MODE_H).floor() as usize).max(MODES_SHOWN);
        KeyGeo { info_w, h: content_h + 2.0 * PAD + 2.0 * EDGE, shown, compact }
    }

    /// The panel over the canvas's grid, `width` wide (see [`panel_w`]); while closed an empty
    /// slot (the column keeps its shape).
    pub(super) fn key_panel(&self, width: f32) -> Element<'_, Message> {
        if !self.view.key_panel {
            return space().height(0).into();
        }
        let (root, mode) = self.panel_aim();
        let mode_w = if width >= MODES_WIDE_FROM { MODES_W } else { MODES_W_NARROW };
        let g = self.key_geo(width);
        let play = self.key_play((root, &mode));
        let show = KeyShow { root, mode, geo: g, mode_w, top: self.view.key_list_top, one: None, play };
        let panel = container(self.key_body(&show))
            .padding(Padding { top: EDGE, bottom: EDGE, left: 0.0, right: EDGE })
            .width(panel_w(width))
            .height(g.h)
            .style(theme::panel);
        container(panel).padding(Padding { bottom: BELOW, ..Padding::ZERO }).into()
    }

    /// The preview on the project's instrument, as the control for `key` shows it.
    pub(super) fn key_play(&self, key: (u8, &str)) -> KeyPlay {
        let p = self.scale_preview.as_ref();
        KeyPlay { can: self.preview_track().is_some(), on: p.is_some(), lit: p.filter(|p| (p.key.0, p.key.1.as_str()) == key).and_then(Preview::lit) }
    }

    /// The control itself, here and in the chord sheet's side panel (see `super_panel`): the
    /// roots and the modes, and on the secondary background what the scale is. Its messages are
    /// [`Message::KeyPanel`]'s.
    pub(super) fn key_body(&self, s: &KeyShow) -> Element<'_, Message> {
        let g = s.geo;
        let columns = row![self.roots_column(s.root, g.compact), vrule(), self.modes_column(&scales::mode_names(), &s.mode, s.mode_w, g.shown, s.top)];
        // (Narrow, it is on the secondary ground already: the columns have the panel's own.)
        let narrow = s.one.is_some();
        let left = container(columns.spacing(PAD).padding(PAD)).height(Length::Fill).style(move |_| container::Style {
            background: narrow.then(|| theme::panel_ground().into()),
            ..container::Style::default()
        });
        let right = container(self.info(s)).padding([PAD, SIDE_PAD]).width(Length::Fill).height(Length::Fill);
        let right = right.style(move |t| if narrow { container::Style::default() } else { theme::secondary_side(t) });
        row![left, right].height(Length::Fill).into()
    }

    /// The twelve roots as blocks in one column (c, c♯, d … b, top to bottom; `compact` less
    /// tall): the chosen one washed in its note colour, the others just their name over their
    /// colour line.
    pub(super) fn roots_column(&self, root: u8, compact: bool) -> Element<'_, Message> {
        let (h, gap) = if compact { (ROOT_H_COMPACT, ROOT_GAP_COMPACT) } else { (ROOT_H, ROOT_GAP) };
        let mut col = Column::new().spacing(gap).width(roots_w());
        for pc in 0..12u8 {
            let on = pc == root % 12;
            col = col.push(root_block(pc, on).height(h).on_press(Message::KeyPanel(KeyMsg::Root(pc))));
        }
        col.into()
    }

    /// The mode list, `shown` rows in view from row `top`.
    pub(super) fn modes_column(&self, names: &[&'static str], mode: &str, w: f32, shown: usize, top: usize) -> Element<'_, Message> {
        let top = top.min(names.len().saturating_sub(shown));
        let mut col = Column::new().width(Length::Fill);
        for i in top..top + shown {
            let Some(name) = names.get(i) else {
                col = col.push(space().height(MODE_H));
                continue;
            };
            let on = *name == mode;
            let b = button(text(*name).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None))
                .padding([0, 8])
                .width(Length::Fill)
                .style(move |t, s| {
                    let mut st = theme::menu_item(on)(t, s);
                    if on {
                        st.background = Some(iced::Background::Color(theme::accent_wash(0.16)));
                    }
                    st
                })
                .on_press(Message::KeyPanel(KeyMsg::Mode(i)));
            let b = container(b).height(if i == COMMON_COUNT { MODE_H - 1.0 } else { MODE_H }).align_y(Alignment::Center).clip(true);
            // The common modes set apart from the rest by a hairline.
            let line =
                container(space()).width(Length::Fill).height(if i == COMMON_COUNT { 1 } else { 0 }).style(theme::hairline(theme::line_strong()));
            col = col.push(column![line, b]);
        }
        // Where the window is in the list: a thin track with its thumb.
        let n = names.len().max(1) as f32;
        let track_h = shown as f32 * MODE_H;
        let (y, h) = (track_h * top as f32 / n, (track_h * shown as f32 / n).max(12.0));
        let thumb = column![
            space().height(y),
            container(space()).width(2).height(h).style(|_| container::Style {
                background: Some(iced::Background::Color(theme::thumb())),
                border: iced::Border { radius: 1.0.into(), ..iced::Border::default() },
                ..container::Style::default()
            })
        ];
        let list = row![col, thumb].spacing(4);
        let list = mouse_area(list).on_scroll(|d| {
            Message::KeyPanel(KeyMsg::Scroll(match d {
                iced::mouse::ScrollDelta::Lines { y, .. } => -y,
                iced::mouse::ScrollDelta::Pixels { y, .. } => -y / MODE_H,
            }))
        });
        let hint = text("↑↓ scale   ⇧↑↓ root").type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        column![list, space().height(Length::Fill), hint].width(w).into()
    }

    fn info(&self, s: &KeyShow) -> Element<'_, Message> {
        let (root, mode, w) = (s.root, s.mode.as_str(), s.geo.info_w);
        let own_line = s.one.is_some();
        let notes: Vec<Spelled> = spelling::spell(root, mode).unwrap_or_default();
        let tonic = notes.first().map_or_else(|| NOTE_NAMES[usize::from(root % 12)].to_lowercase(), Spelled::name);
        let mut title =
            row![text(format!("{tonic} {mode}")).type_size(theme::TEXT_MD).font(theme::light()).color(theme::text()).wrapping(text::Wrapping::None)]
                .spacing(10)
                .align_y(Alignment::Center);
        // The notes' names in their colours, where there is room for them (always the same
        // widgets: empty where there is none).
        let names_w = notes.iter().map(|n| n.name().chars().count() as f32 * 6.0 + 7.0).sum::<f32>();
        let room = own_line || w - (tonic.len() + mode.len()) as f32 * 7.5 - 200.0 > names_w;
        let row_notes = notes.iter().take(notes.len().saturating_sub(1)).fold(row![].spacing(7), |r, n| {
            r.push(text(if room { n.name() } else { String::new() }).type_size(theme::CAPTION).color(crate::ui::note_colour::of(i32::from(n.midi))))
        });
        let mut under: Option<Element<'_, Message>> = None;
        if own_line {
            under = Some(row_notes.into());
        } else {
            title = title.push(row_notes);
        }
        let narrow = w < 220.0;
        let mut title = row![container(title).width(Length::Fill).clip(true), preview_button(narrow, s.play)].spacing(6).align_y(Alignment::Center).height(TITLE_H);
        if !own_line {
            title = title.push(close_button());
        }
        let mut about = Column::new().spacing(1).height(ABOUT_LINES as f32 * ABOUT_LINE_H + if own_line { 6.0 } else { 0.0 });
        for l in mode_info::haiku(mode).unwrap_or(&[""; ABOUT_LINES]) {
            about = about.push(text(*l).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None));
        }
        let sheet = Sheet {
            tab: spelling::tab(self.view.tab_inst, &notes),
            notes,
            inst: self.view.tab_inst,
            lit: s.play.lit,
            root,
            pcs: scales::pitch_classes(root, mode),
            one: s.one,
        };
        let sheet = draw::view(sheet, w).map(|SheetInput::Tab(t)| Message::KeyPanel(KeyMsg::Tab(t)));
        let Some(part) = s.one else { return column![title, self.aim_row(w), about, sheet].spacing(4).width(w).into() };
        let option = |p: Part, words: &str| (words.to_string(), p == part, (p != part).then_some(Message::KeyPanel(KeyMsg::Part(p))));
        let parts = crate::ui::controls::group_sm(vec![option(Part::Keyboard, "keyboard"), option(Part::Staff, "staff"), option(Part::Tab, "tabs")], theme::CAPTION);
        column![title, column![under], about, parts, sheet].spacing(5).width(w).into()
    }

    /// What the panel chooses, the project's key or a modulation, and while there is one what it is,
    /// with the way back.
    fn aim_row(&self, w: f32) -> Element<'_, Message> {
        let to = self.view.key_modulate;
        let on = |m: KeyMsg| Message::KeyPanel(m);
        let option = |v: bool, words: &str| (words.to_string(), to == v, (to != v).then(|| on(KeyMsg::Modulate(v))));
        let aim = crate::ui::controls::group_sm(vec![option(false, "project key"), option(true, "modulate")], theme::CAPTION);
        let aim = tooltip(
            aim,
            container(text("project key: the key the notes are written in\nmodulate: move the tracks to another key, as a chord is chosen; the events lane keeps it for parts").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            tooltip::Position::Bottom,
        )
        .gap(4);
        let key = self.projects.meta.chords.key.as_ref();
        // (Narrow, only what fits beside the switch; to modulate, the title says the key.)
        let wide = w >= 360.0;
        let words = key.filter(|_| wide && !to).map_or_else(String::new, |k| format!("in {}", super::sections::key_words((k.0, &k.1))));
        let words = text(words).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let home = self.studio.key();
        let back = match key {
            Some(_) if wide => format!("back to {}", super::sections::key_words((home.0, &home.1))),
            Some(_) => "back".into(),
            None => String::new(),
        };
        let back = button(text(back).type_size(theme::CAPTION).wrapping(text::Wrapping::None))
            .padding([2, 4])
            .style(theme::trigger(false))
            .on_press_maybe(key.map(|_| on(KeyMsg::Home)));
        container(row![aim, container(words).clip(true), back].spacing(if wide { 8 } else { 2 }).align_y(Alignment::Center)).height(AIM_H).clip(true).into()
    }
}

/// The preview's button (`narrow`: its icon alone, the words in its tip).
fn preview_button<'a>(narrow: bool, KeyPlay { can, on: playing, .. }: KeyPlay) -> Element<'a, Message> {
    let ink = if !can {
        theme::fade(theme::text_dim(), crate::ui::controls::DISABLED)
    } else if playing {
        theme::text()
    } else {
        theme::text_dim()
    };
    let words = if narrow { "" } else if playing { "stop" } else { "preview" };
    let label = row![icon(if playing { Icon::Stop } else { Icon::Play }, 10.0, ink), text(words).type_size(theme::CAPTION).color(ink)]
    .spacing(6)
    .align_y(Alignment::Center);
    let b = button(label)
        .padding([3.0, if narrow { 6.0 } else { 10.0 }])
        .height(22)
        .style(theme::trigger(playing))
        .on_press_maybe(can.then_some(Message::KeyPanel(KeyMsg::Preview)));
    let tip = if !can {
        "no instrument to play it on: add one"
    } else if playing {
        "stop the preview"
    } else {
        "play the scale up on the instrument"
    };
    tooltip(b, container(text(tip).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4).into()
}

fn close_button<'a>() -> Element<'a, Message> {
    let b = crate::ui::menu::icon_button(Icon::Reset, 11.0, Some(Message::KeyPanel(KeyMsg::Close)), false);
    tooltip(b, container(text("close  esc").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4).into()
}

/// The roots' column's width: one block.
pub fn roots_w() -> f32 {
    ROOT_W
}

/// Root `pc`'s block: its name over its colour line, as a chord block a little less tall; `on`
/// (the chosen root) washed in its note colour (the chord block's lit style), else no fill and no
/// edge (a quiet wash under the pointer).
pub fn root_block<'a>(pc: u8, on: bool) -> button::Button<'a, Message> {
    let c = crate::ui::note_colour::of(i32::from(pc));
    let name = text(NOTE_NAMES[usize::from(pc)].to_lowercase()).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None);
    let body = super::chords::block_body(name.into(), on, 1.0, Some(c), vec![c]);
    button(body).width(ROOT_W).height(ROOT_H).padding(0).style(move |t, status| {
        if on {
            return theme::chord_block(true, 1.0, Some(c))(t, status);
        }
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: hot.then(|| iced::Background::Color(theme::fade(c, if theme::is_dark() { 0.12 } else { 0.1 }))),
            text_color: if hot { theme::text() } else { theme::text_dim() },
            border: iced::Border { radius: theme::BLOCK_RADIUS.into(), ..iced::Border::default() },
            ..button::Style::default()
        }
    })
}

pub(super) fn vrule<'a>() -> Element<'a, Message> {
    container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line())).into()
}

// ---- look steps --------------------------------------------------------------------------------

impl Tangents {
    /// `key-panel[:<root>:<mode>][:tab=<instrument>][:preview=<i>]`: the panel open (the root by
    /// name, the mode with dashes for spaces), the tab on an instrument, a preview held on its
    /// `i`th note.
    pub(super) fn look_key_panel(&mut self, spec: &str) -> bool {
        if !self.view.key_panel {
            let _ = self.key_msg(KeyMsg::Toggle);
        }
        let mut parts = spec.split(':').filter(|s| !s.is_empty()).peekable();
        while let Some(p) = parts.next() {
            if p == "modulate" {
                self.view.key_modulate = true;
            } else if let Some(t) = p.strip_prefix("tab=") {
                let Some(t) = TabInstrument::parse(t) else { return false };
                self.view.tab_inst = t;
            } else if let Some(i) = p.strip_prefix("preview=") {
                let Ok(i) = i.parse::<u32>() else { return false };
                let now = Instant::now();
                self.preview_start(now);
                self.preview_tick(now + STEP * i);
                // Held there for the picture.
                if let Some(p) = &mut self.scale_preview {
                    p.next = now + Duration::from_secs(3600);
                }
            } else {
                let Some(r) = NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(p)) else { return false };
                let Some(m) = parts.next().map(|m| m.replace('-', " ")).filter(|m| scales::is_mode(m)) else { return false };
                if self.view.key_modulate {
                    let _ = self.aim_at(r as u8, &m);
                } else {
                    let _ = self.dispatch(Message::SetRoot(r as u8));
                    let _ = self.dispatch(Message::SetMode(m));
                }
            }
        }
        self.key_panel_follow();
        true
    }
}

#[cfg(test)]
mod tests;
