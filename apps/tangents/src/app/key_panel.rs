//! The key panel: the project's root and mode chosen in one large panel over the editors, as
//! wide as the canvas, pushing the chord row and the canvas down while it is open (the
//! toolbar's key and scale both open and close it). On the left the twelve roots in their note
//! colours, then the mode list, then what the scale is: its name, a word on its character, its
//! notes on a staff and as tablature (guitar, bass, ukulele or banjo, see `model::spelling`), a
//! keyboard with its keys lit, and a preview that plays it up on the selected instrument.
//!
//! While open: ↑/↓ the mode before or after (stopping at the list's ends), shift ↑/↓ the root
//! (round the twelve), escape closes it; nothing else takes those keys then, and a focused text
//! field keeps them. It closes only by its close button, the toolbar's key or scale again, or
//! escape. Whether it is open is the window's state: not in the project, no undo step. Setting
//! the root or mode goes through the same messages as ever (`SetRoot`, `SetMode`: one undo step
//! each).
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

use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::model::mode_info;
use crate::model::scales::{self, COMMON_COUNT, NOTE_NAMES};
use crate::model::spelling::{self, Spelled, TabInstrument};
use crate::ui::icons::{Icon, icon};
use crate::ui::key_panel::{self as draw, Sheet, SheetInput};
use crate::ui::theme;
use iced::widget::{Column, button, column, container, mouse_area, row, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding, Task};
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// The panel's height, and the room under it before the chord row.
pub const PANEL_H: f32 = 252.0;
const BELOW: f32 = 10.0;
/// The roots' and the modes' columns.
const ROOT_W: f32 = 50.0;
const ROOT_H: f32 = 17.0;
const MODE_H: f32 = 20.0;
/// Rows of the mode list in view.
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
    Preview,
    Tab(TabInstrument),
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

/// `words` in lines of at most `chars` characters, at most `lines` of them (the last ends with
/// "…" when there was more).
pub fn wrap(words: &str, chars: usize, lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    for w in words.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + w.chars().count() > chars {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        out.push(line);
    }
    if out.len() > lines {
        out.truncate(lines);
        if let Some(l) = out.last_mut() {
            while l.chars().count() + 1 > chars {
                l.pop();
            }
            l.push('…');
        }
    }
    out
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

    pub(super) fn key_msg(&mut self, m: KeyMsg) -> Task<Message> {
        let names = scales::mode_names();
        let (root, mode) = self.studio.key();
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
                        .map_or(0, |sel| keep_in_view(sel.saturating_sub(MODES_SHOWN / 2 - 1), sel, MODES_SHOWN, names.len()));
                }
            }
            KeyMsg::Close => self.close_key_panel(),
            KeyMsg::Mode(i) => {
                if let Some(m) = names.get(i).filter(|m| **m != mode) {
                    return self.dispatch(Message::SetMode((*m).to_string()));
                }
            }
            KeyMsg::Root(r) => {
                if r % 12 != root {
                    return self.dispatch(Message::SetRoot(r % 12));
                }
            }
            KeyMsg::StepMode(by) => {
                let to = step_mode(&names, &mode, by);
                if let Some(sel) = names.iter().position(|m| *m == to) {
                    self.view.key_list_top = keep_in_view(self.view.key_list_top, sel, MODES_SHOWN, names.len());
                }
                if to != mode {
                    return self.dispatch(Message::SetMode(to.to_string()));
                }
            }
            KeyMsg::StepRoot(by) => return self.dispatch(Message::SetRoot(step_root(root, by))),
            KeyMsg::Scroll(rows) => {
                let f = self.view.key_list_frac + rows;
                let whole = f.trunc();
                self.view.key_list_frac = f - whole;
                let most = names.len().saturating_sub(MODES_SHOWN) as i64;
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
        let key = self.studio.key();
        if self.view.key_panel && self.view.key_seen.as_ref() != Some(&key) {
            let names = scales::mode_names();
            if let Some(sel) = names.iter().position(|m| *m == key.1) {
                self.view.key_list_top = keep_in_view(self.view.key_list_top, sel, MODES_SHOWN, names.len());
            }
            self.view.key_seen = Some(key.clone());
        }
        let Some(p) = &self.scale_preview else { return };
        let gone = self.studio.engine.session().track(p.track).is_none();
        if !self.view.key_panel || gone {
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
        let key = self.studio.key();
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
        if self.view.key_panel { PANEL_H + BELOW } else { 0.0 }
    }

    /// The panel, `width` wide; while closed an empty slot (the column keeps its shape).
    pub(super) fn key_panel(&self, width: f32) -> Element<'_, Message> {
        if !self.view.key_panel {
            return space().height(0).into();
        }
        let (root, mode) = self.studio.key();
        let names = scales::mode_names();
        let mode_w = if width >= 760.0 { 172.0 } else { 136.0 };
        let info_w = (width - 2.0 * PAD - ROOT_W - mode_w - 2.0 - 4.0 * PAD).max(120.0);
        let body = row![self.roots_column(root), vrule(), self.modes_column(&names, &mode, mode_w), vrule(), self.info(root, &mode, info_w)]
            .spacing(PAD)
            .height(Length::Fill);
        let panel =
            container(body).padding(Padding { top: PAD, bottom: PAD, left: PAD, right: PAD + 2.0 }).width(width).height(PANEL_H).style(theme::panel);
        container(panel).padding(Padding { bottom: BELOW, ..Padding::ZERO }).into()
    }

    fn roots_column(&self, root: u8) -> Element<'_, Message> {
        let mut col = Column::new().width(ROOT_W);
        for pc in 0..12u8 {
            let c = crate::ui::note_colour::of(i32::from(pc));
            let on = pc == root % 12;
            let mark = container(space()).width(3).height(if on { 11 } else { 5 }).style(move |_| container::Style {
                background: Some(iced::Background::Color(if on { c } else { theme::fade(c, 0.55) })),
                border: iced::Border { radius: 1.5.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let name = text(NOTE_NAMES[usize::from(pc)].to_lowercase()).size(theme::TEXT_SM).color(if on { theme::text() } else { c });
            let label = row![container(mark).center_y(ROOT_H).width(6), name].spacing(6).align_y(Alignment::Center);
            let b = button(label).padding(Padding { left: 4.0, ..Padding::ZERO }).width(Length::Fill).height(ROOT_H).style(move |_, status| {
                let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if on {
                        Some(iced::Background::Color(theme::fade(c, 0.2)))
                    } else {
                        hot.then_some(iced::Background::Color(theme::surface_2()))
                    },
                    border: iced::Border { radius: theme::RADIUS_SM.into(), ..iced::Border::default() },
                    ..button::Style::default()
                }
            });
            col = col.push(b.on_press(Message::KeyPanel(KeyMsg::Root(pc))));
        }
        col.into()
    }

    fn modes_column(&self, names: &[&'static str], mode: &str, w: f32) -> Element<'_, Message> {
        let top = self.view.key_list_top.min(names.len().saturating_sub(MODES_SHOWN));
        let mut col = Column::new().width(Length::Fill);
        for i in top..top + MODES_SHOWN {
            let Some(name) = names.get(i) else {
                col = col.push(space().height(MODE_H));
                continue;
            };
            let on = *name == mode;
            let b = button(text(*name).size(theme::TEXT_SM).wrapping(text::Wrapping::None))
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
        let track_h = MODES_SHOWN as f32 * MODE_H;
        let (y, h) = (track_h * top as f32 / n, (track_h * MODES_SHOWN as f32 / n).max(12.0));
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
        let hint = text("↑↓ scale   ⇧↑↓ root").size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None);
        column![list, space().height(Length::Fill), hint].width(w).into()
    }

    fn info(&self, root: u8, mode: &str, w: f32) -> Element<'_, Message> {
        let notes: Vec<Spelled> = spelling::spell(root, mode).unwrap_or_default();
        let tonic = notes.first().map_or_else(|| NOTE_NAMES[usize::from(root % 12)].to_lowercase(), Spelled::name);
        let mut title =
            row![text(format!("{tonic} {mode}")).size(theme::TEXT_MD).font(theme::LIGHT).color(theme::text()).wrapping(text::Wrapping::None)]
                .spacing(10)
                .align_y(Alignment::Center);
        // The notes' names in their colours, where there is room for them.
        let names_w = notes.iter().map(|n| n.name().chars().count() as f32 * 6.0 + 7.0).sum::<f32>();
        if w - (tonic.len() + mode.len()) as f32 * 7.5 - 200.0 > names_w {
            let row_notes = notes
                .iter()
                .take(notes.len().saturating_sub(1))
                .fold(row![].spacing(7), |r, n| r.push(text(n.name()).size(theme::CAPTION).color(crate::ui::note_colour::of(i32::from(n.midi)))));
            title = title.push(row_notes);
        }
        let title = row![title, space().width(Length::Fill), self.preview_button(), close_button()].spacing(6).align_y(Alignment::Center).height(24);
        let words = mode_info::info(mode).unwrap_or("");
        let chars = ((w / 5.1) as usize).max(20);
        let lines = wrap(words, chars, 3);
        let mut about = Column::new().spacing(1).height(3.0 * 14.0);
        for l in lines {
            about = about.push(text(l).size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None));
        }
        let lit = self.scale_preview.as_ref().filter(|p| p.key.0 == root && p.key.1 == mode).and_then(Preview::lit);
        let sheet = Sheet {
            tab: spelling::tab(self.view.tab_inst, &notes),
            notes,
            inst: self.view.tab_inst,
            lit,
            root,
            pcs: scales::pitch_classes(root, mode),
        };
        let sheet = draw::view(sheet).map(|SheetInput::Tab(t)| Message::KeyPanel(KeyMsg::Tab(t)));
        column![title, about, sheet].spacing(4).width(Length::Fill).into()
    }

    fn preview_button(&self) -> Element<'_, Message> {
        let playing = self.scale_preview.is_some();
        let can = self.preview_track().is_some();
        let ink = if !can {
            theme::fade(theme::text_dim(), crate::ui::controls::DISABLED)
        } else if playing {
            theme::text()
        } else {
            theme::text_dim()
        };
        let label = row![
            icon(if playing { Icon::Stop } else { Icon::Play }, 10.0, ink),
            text(if playing { "stop" } else { "preview" }).size(theme::CAPTION).color(ink)
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let b = button(label)
            .padding([3, 10])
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
        tooltip(b, container(text(tip).size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4).into()
    }
}

fn close_button<'a>() -> Element<'a, Message> {
    let b = crate::ui::menu::icon_button(Icon::Reset, 11.0, Some(Message::KeyPanel(KeyMsg::Close)), false);
    tooltip(b, container(text("close  esc").size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4).into()
}

fn vrule<'a>() -> Element<'a, Message> {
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
            if let Some(t) = p.strip_prefix("tab=") {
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
                let _ = self.dispatch(Message::SetRoot(r as u8));
                let _ = self.dispatch(Message::SetMode(m));
            }
        }
        self.key_panel_follow();
        true
    }
}

#[cfg(test)]
mod tests;
