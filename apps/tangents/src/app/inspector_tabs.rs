//! The inspector's sound and fx: under the head's three-way switch two tabs
//! (`ui::section_tabs`, in thirds of the row), the sound's ("audio" on an audio track,
//! "instrument" on every other: the sound
//! chooser, the instrument's or drum sampler's panels, an audio track's playback, a group's
//! submixer, main's aux returns) and "fx" (the channel's effects); both sides' content is
//! built, one shown. The side shown is one choice for every channel, kept in the prefs (as the tab
//! and the two columns always were: `fx` is the right tab, `two_columns` both).
//!
//! **The fx tab clicked while it shows** folds all its effects, then opens all, then has them as
//! they were (see `fx_folds`); its icon says how they are.
//!
//! **One over the other**: where the list is high enough for sound and fx as they are folded
//! now, both show, each under its own head (see `ui::sticky`, which measures them); the side
//! last pressed in is the tab shown once they no longer fit.
//!
//! **Both: two columns** (the panel's left edge dragged out a little; dragged back in: one, see
//! `ui::pane_snap`; a click on a tab: that side alone): the panel twice as wide, the head across both (the track's
//! toggles and its three-way switch at the top right), the switch across both under it (each
//! word over its own column), sound in the left column, fx in the right one, each scrolling on
//! its own. Main has no switch: its inserts, and its aux sends (its sound side) beside or under
//! them (see `panel`). Where the editors would keep less than
//! [`panel::MIN_CENTRAL_W`](super::panel::MIN_CENTRAL_W), the edge does nothing and
//! a wish for it shows as sound or fx. The mixer above
//! spans the wide panel (its strips centred, as in one column).
//!
//! **The hotspots' column** (two columns only, its flame beside the switch): the hotspots in the
//! left column for good, the head and the switch in the right one (its words switch sound and
//! fx there; the flame: back to sound beside fx).
//!
//! **Peek**: in full screen with the panel folded, the pointer resting at the window's right
//! edge slides the panel in over the editors (not pushing them), in its layout, fully usable;
//! leaving it (nothing of it held or open) slides it out again a moment later, coming back
//! keeps it. Its fold chevron pins it open. The edge is watched by a 2-point strip's enter and
//! leave (no message per pointer move): nothing is drawn while it is hidden.

use super::panel::MIN_CENTRAL_W;
use super::{Message, Tangents};
use crate::model::mix::Channel;
use crate::ui::flame::{Flame, flame};
use crate::ui::section_tabs::{self, Rest, Tabs};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{Row, button, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length, Padding, Task};
use std::time::{Duration, Instant};

/// The tab shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspTab {
    #[default]
    Sound,
    Fx,
}

impl InspTab {
    /// Its word: the sound's says what the channel sounds with.
    pub fn label(self, ch: Channel) -> &'static str {
        match self {
            InspTab::Sound if matches!(ch, Channel::Audio(_)) => "audio",
            InspTab::Sound => "instrument",
            InspTab::Fx => "fx",
        }
    }
}

/// The folded panel's peek.
#[derive(Clone, Copy, Debug, Default)]
pub struct Peek {
    /// Over the editors (sliding in, in, or sliding out).
    pub shown: bool,
    /// Since when the pointer rests on the window's right edge.
    pub edge_at: Option<Instant>,
    /// Since when the pointer is off the shown panel.
    pub leave_at: Option<Instant>,
    /// The slide under way: in (true) or out, since when.
    pub slide: Option<(bool, Instant)>,
    /// The pointer on it (as its enter and leave said), and a press begun on it still held.
    pub over: bool,
    pub pressed: bool,
}

#[derive(Clone, Debug)]
pub enum InspMsg {
    Tab(InspTab),
    TwoColumns,
    /// A tab clicked: that side, in one column (the hotspots' column kept).
    Show(InspTab),
    /// A press in this side while both stand one over the other.
    Side(InspTab),
    /// The fx's head clicked there (or its tab, while it shows): all folded, all open, as before.
    FxFolds,
    /// The panel's edge dragged: two columns, or one.
    Columns(bool),
    HotColumn,
    /// The pointer on the window's right edge (true) or off it.
    Edge(bool),
    /// The left button pressed anywhere (true; let go: see `peek_button`).
    Button(bool),
    /// The pointer moved, while the panel peeks (see `peek_event`).
    Cursor(iced::Point),
}

/// While the panel peeks: every pointer move, captured by a control or not (so a drag that
/// leaves it is seen), as [`InspMsg::Cursor`]. Subscribed only then (see `Tangents::subscription`).
pub(crate) fn peek_event(e: iced::Event, _status: iced::event::Status, id: iced::window::Id) -> Option<Message> {
    match e {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => Some(Message::In(id, Box::new(Message::Insp(InspMsg::Cursor(position))))),
        _ => None,
    }
}

/// How long the pointer rests on the edge before the panel peeks, how long it may be off it
/// before it goes, and the slide's length.
pub const PEEK_REST: Duration = Duration::from_millis(150);
pub const PEEK_LEAVE: Duration = Duration::from_millis(300);
pub const PEEK_SLIDE: Duration = Duration::from_millis(140);
/// The edge's watched strip.
pub const EDGE_W: f32 = 2.0;
/// The second column's scrollable, and the hotspots' column's.
pub const FX_SCROLL: &str = "tangents-inspector-fx";
pub const HOT_SCROLL: &str = "tangents-inspector-hot";
/// The hotspots' column's toggle's cell.
const TOGGLE: f32 = 24.0;

/// The panel's width for one column `col_w` wide, in two columns: twice it (each column keeps
/// its own margins, the gutter between them the panel's padding).
pub fn two_width(col_w: f32) -> f32 {
    2.0 * col_w
}

/// Whether two columns `col_w` wide leave the editors their least in `room`.
pub fn two_fit(col_w: f32, room: f32) -> bool {
    room > 0.0 && room - two_width(col_w) >= MIN_CENTRAL_W
}

/// A tab's click.
fn tab_msg(r: Rest) -> Message {
    Message::Insp(InspMsg::Show(if r == Rest::Right { InspTab::Fx } else { InspTab::Sound }))
}

/// Room at the left and the right.
fn sides((left, right): (f32, f32)) -> Padding {
    Padding { left, right, ..Padding::ZERO }
}

impl Tangents {
    /// Two columns show (wanted, and the window wide enough: see `panel::fit_pane`).
    pub(in crate::app) fn two_cols(&self) -> bool {
        self.view.two_col && self.view.col_w > 0.0 && self.view.pane_w > self.view.col_w + 1.0
    }

    /// The hotspots' column shows.
    pub(in crate::app) fn hot_column(&self) -> bool {
        self.two_cols() && self.view.hot_col
    }

    /// The hotspots show in the inspector's place (its flame tab), not in a column of their own.
    pub(in crate::app) fn hot_in_place(&self) -> bool {
        self.view.hotspots && !self.hot_column()
    }

    /// One column's width (the controls are laid out for it).
    pub(in crate::app) fn col_w(&self) -> f32 {
        if self.two_cols() { self.view.col_w } else { self.view.pane_w }
    }

    /// Whether two columns would fit the window now.
    pub(super) fn two_fits(&self) -> bool {
        let col = if self.view.col_w > 0.0 { self.view.col_w } else { self.view.pane_w };
        two_fit(col, self.view.room)
    }

    pub(super) fn insp_msg(&mut self, m: InspMsg) -> Task<Message> {
        match m {
            InspMsg::Tab(t) => {
                if self.view.insp_tab != t {
                    self.view.insp_tab = t;
                    self.view.popup = None;
                    self.save_inspector_prefs();
                    // The new tab's content from its top.
                    return iced::widget::operation::snap_to(
                        super::autoauto::INSPECTOR_SCROLL,
                        iced::widget::operation::RelativeOffset { x: 0.0, y: 0.0 },
                    );
                }
            }
            InspMsg::TwoColumns => {
                self.view.two_col = !self.view.two_col;
                self.fit_pane();
                self.save_inspector_prefs();
            }
            InspMsg::Side(t) => {
                if self.view.insp_tab != t {
                    self.view.insp_tab = t;
                    self.save_inspector_prefs();
                }
            }
            InspMsg::FxFolds => self.fx_folds_next(),
            InspMsg::Show(InspTab::Fx) if self.insp_rest() == Rest::Right => self.fx_folds_next(),
            InspMsg::Show(to) => return self.insp_switch(to),
            InspMsg::Columns(two) => {
                if two && !self.two_fits() {
                    return Task::none();
                }
                self.view.two_col = two;
                self.view.popup = None;
                self.fit_pane();
                self.save_inspector_prefs();
            }
            InspMsg::HotColumn => {
                self.view.hot_col = !self.view.hot_col;
                self.save_inspector_prefs();
            }
            InspMsg::Edge(on) => {
                let can = self.peek_allowed() && !self.view.peek.shown;
                self.view.peek.edge_at = (on && can).then(Instant::now);
            }
            InspMsg::Cursor(at) => {
                // Only while it shows (see `peek_event`): on it, or off it.
                let x0 = self.view.window_w - self.view.pane_w - theme::OUTER;
                let on = at.x >= x0 && at.y >= theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
                if on != self.view.peek.over || (!on && self.view.peek.leave_at.is_none()) {
                    self.peek_over(on);
                }
            }
            InspMsg::Button(down) => {
                self.peek_button(down);
                if down {
                    return self.head_name_press();
                }
            }
        }
        Task::none()
    }

    /// What the tabs show: the middle while sound and fx are side by side, else the tab's side.
    pub(in crate::app) fn insp_rest(&self) -> Rest {
        if self.two_cols() && !self.view.hot_col {
            Rest::Middle
        } else if self.view.insp_tab == InspTab::Fx {
            Rest::Right
        } else {
            Rest::Left
        }
    }

    /// Shows `to` alone (the hotspots' column kept).
    fn insp_switch(&mut self, to: InspTab) -> Task<Message> {
        let tab = std::mem::replace(&mut self.view.insp_tab, to);
        if !self.hot_column() {
            self.view.two_col = false;
        }
        self.view.popup = None;
        self.fit_pane();
        self.save_inspector_prefs();
        if self.view.insp_tab != tab {
            // The new side's content from its top.
            return iced::widget::operation::snap_to(super::autoauto::INSPECTOR_SCROLL, iced::widget::operation::RelativeOffset { x: 0.0, y: 0.0 });
        }
        Task::none()
    }

    /// The fx tab shown (an effect was added: it shows there).
    pub(super) fn show_fx_tab(&mut self) {
        if self.view.insp_tab != InspTab::Fx {
            self.view.insp_tab = InspTab::Fx;
            self.save_inspector_prefs();
        }
    }

    /// The inspector's layout from the prefs (at start).
    pub(super) fn load_inspector_prefs(&mut self) {
        let Some(s) = &self.projects.store else { return };
        let p = s.prefs().inspector.unwrap_or_default();
        self.view.insp_tab = if p.fx { InspTab::Fx } else { InspTab::Sound };
        (self.view.two_col, self.view.hot_col) = (p.two_columns, p.hotspots_column);
    }

    fn save_inspector_prefs(&mut self) {
        let Some(store) = &self.projects.store else { return };
        let mut prefs = store.prefs();
        let p = crate::model::project::InspectorPrefs {
            fx: self.view.insp_tab == InspTab::Fx,
            two_columns: self.view.two_col,
            hotspots_column: self.view.hot_col,
        };
        let want = (p != crate::model::project::InspectorPrefs::default()).then_some(p);
        if prefs.inspector != want {
            prefs.inspector = want;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    // ---- the tabs ---------------------------------------------------------------------------

    fn insp_tabs(&self) -> Tabs<'static> {
        let ch = self.tab();
        Tabs { left: InspTab::Sound.label(ch), right: InspTab::Fx.label(ch), rest: self.insp_rest(), both: false, mark: (self.insp_rest() == Rest::Right).then(|| self.fx_folds_icon()) }
    }

    /// The tabs, full width (their thirds: sound, between them, fx), and in two columns the
    /// hotspots' column's flame after them (its cell empty otherwise: the row keeps its shape);
    /// `pad` inside the room their lines run through.
    pub(super) fn insp_switch_row(&self, pad: (f32, f32)) -> Element<'_, Message> {
        const GAP: f32 = 6.0;
        let two = self.two_cols();
        let tabs = section_tabs::thirds(self.insp_tabs(), (pad.0, if two { 0.0 } else { pad.1 }), tab_msg);
        let hot: Element<'_, Message> = if two { row![space().width(GAP), self.hot_toggle()].align_y(Alignment::Center).into() } else { space().width(0).into() };
        let row = Row::new().push(container(tabs).width(Length::Fill)).push(hot).align_y(Alignment::Center);
        let beside = if two { GAP + TOGGLE } else { 0.0 };
        section_tabs::lined(container(row).padding(sides(pad)).into(), self.insp_rest(), (pad.0, pad.1 + beside))
    }

    /// The sound's and the fx's heads where they stand one over the other; `pad` as
    /// [`Self::insp_switch_row`]'s, the hotspots' column's flame on the sound's.
    pub(super) fn insp_heads(&self, pad: (f32, f32)) -> [Element<'_, Message>; 2] {
        let ch = self.tab();
        let sound = section_tabs::head(InspTab::Sound.label(ch), None, pad, None);
        let flame = self.two_cols().then(|| container(self.hot_toggle()).padding(sides((0.0, pad.1))).align_right(Length::Fill).center_y(Length::Fill));
        let fx = section_tabs::head(InspTab::Fx.label(ch), Some(self.fx_folds_icon()), pad, Some(Message::Insp(InspMsg::FxFolds)));
        [iced::widget::stack![sound].push(flame).into(), fx]
    }

    /// Sound beside fx: the tabs across both columns (`left` and `right` their contents'
    /// widths), each word over its own column; `pad` as [`Self::insp_switch_row`]'s.
    pub(super) fn insp_switch_wide(&self, left: f32, right: f32, pad: (f32, f32)) -> Element<'_, Message> {
        let tabs = section_tabs::over(self.insp_tabs(), left, right, pad, tab_msg);
        section_tabs::lined(container(tabs).padding(sides(pad)).into(), self.insp_rest(), pad)
    }

    /// The hotspots' column's toggle (two columns only): its flame.
    pub(super) fn hot_toggle(&self) -> Element<'_, Message> {
        let on = self.view.hot_col;
        let b = button(container(flame(if on { Flame::Fire } else { Flame::Off(theme::text_dim()) }, 13.0)).center(TOGGLE))
            .width(TOGGLE)
            .height(TOGGLE)
            .padding(0)
            .style(theme::icon_button(on))
            .on_press(Message::Insp(InspMsg::HotColumn));
        let back = match InspTab::Sound.label(self.tab()) {
            "audio" => "hotspots: back to audio beside fx",
            _ => "hotspots: back to instrument beside fx",
        };
        crate::ui::audio_header::tip(b.into(), if on { back } else { "hotspots: in the left column, for good" })
    }

    /// A description behind an info icon (see `ui::info`), by `key`: the icon for its row's end,
    /// and the text's place under the row (unfolded while open).
    pub(in crate::app) fn info_pair(&self, key: &'static str, says: impl Into<String>) -> (Element<'_, Message>, Element<'_, Message>) {
        let says = says.into();
        let open = self.view.info_open.contains(key);
        (crate::ui::info::icon(says.clone(), open, Message::Info(key)), crate::ui::info::unfolded(says, open))
    }

    // ---- peek -------------------------------------------------------------------------------

    /// Peeking is for full screen with the panel folded, on the main screen.
    fn peek_allowed(&self) -> bool {
        self.fullscreen && !self.view.synth_open && self.sess.arr.is_none() && self.sess.page.is_none()
    }

    /// Something of the peeking panel held or open: it stays.
    fn peek_held(&self) -> bool {
        self.view.popup.is_some() || self.bind.held() || self.view.peek.pressed
    }

    /// The pointer on the shown panel or off it: off it, the wait to hide begins.
    fn peek_over(&mut self, on: bool) {
        let p = &mut self.view.peek;
        if p.shown {
            p.over = on;
            p.leave_at = (!on).then(Instant::now);
        }
    }

    /// The left button down (a press on the shown panel holds it) or let go (off it, the
    /// wait to hide begins again).
    pub(super) fn peek_button(&mut self, down: bool) {
        let p = &mut self.view.peek;
        if !p.shown {
            return;
        }
        if down {
            p.pressed = p.over;
        } else if p.pressed {
            p.pressed = false;
            if !p.over {
                p.leave_at = Some(Instant::now());
            }
        }
    }

    /// The peek's timers are running (the busy tick checks them).
    pub(super) fn peek_waiting(&self) -> bool {
        let p = &self.view.peek;
        p.edge_at.is_some() || p.leave_at.is_some()
    }

    /// The peek slides (frames for it).
    pub(super) fn peek_sliding(&self) -> bool {
        self.view.peek.slide.is_some()
    }

    /// Shows the peek after its rest on the edge, hides it after the pointer left it, ends a
    /// slide.
    pub(super) fn peek_tick(&mut self, now: Instant) {
        let (allowed, held) = (self.peek_allowed(), self.peek_held());
        let p = &mut self.view.peek;
        if !allowed {
            // Pinned (the chevron), windowed, another screen: no peek.
            *p = Peek::default();
            return;
        }
        if let Some(at) = p.edge_at
            && now.duration_since(at) >= PEEK_REST
        {
            p.edge_at = None;
            if !p.shown {
                p.shown = true;
                p.leave_at = None;
                p.slide = Some((true, now));
            }
        }
        if let Some(at) = p.leave_at
            && now.duration_since(at) >= PEEK_LEAVE
            && !held
        {
            p.leave_at = None;
            p.slide = Some((false, now));
        }
        if let Some((into, at)) = p.slide
            && now.duration_since(at) >= PEEK_SLIDE
        {
            p.slide = None;
            if !into {
                *p = Peek::default();
            }
        }
    }

    /// How far the peek is in (0: out, 1: in).
    pub(super) fn peek_in(&self) -> f32 {
        let p = &self.view.peek;
        match p.slide {
            Some((into, at)) => {
                let t = (at.elapsed().as_secs_f32() / PEEK_SLIDE.as_secs_f32()).clamp(0.0, 1.0);
                let t = 1.0 - (1.0 - t) * (1.0 - t);
                if into { t } else { 1.0 - t }
            }
            None if p.shown => 1.0,
            None => 0.0,
        }
    }

    /// The peek's layer over the window: the edge's watched strip while hidden, the panel (and
    /// its fold chevron, which pins it) while shown; nothing where it does not apply.
    pub(super) fn peek_layer(&self) -> Element<'_, Message> {
        let top = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
        if !self.peek_allowed() {
            return space().width(0).height(0).into();
        }
        if !self.view.peek.shown {
            let strip = mouse_area(space().width(EDGE_W).height(Length::Fill))
                .on_enter(Message::Insp(InspMsg::Edge(true)))
                .on_exit(Message::Insp(InspMsg::Edge(false)));
            return container(strip).padding(Padding { top, ..Padding::ZERO }).align_right(Length::Fill).height(Length::Fill).into();
        }
        let pin = crate::ui::pane_edge::view(true, 0.0, theme::OUTER, Message::ToggleSynthPane, None);
        let pin = iced::widget::tooltip(
            pin,
            container(text("keep the panel open").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Left,
        )
        .gap(4);
        let panel = row![self.panel_open(), pin].height(Length::Fill);
        // Opaque to the pointer (the editors under it are not hovered through it); whether the
        // pointer is on it comes from its moves (see `peek_event`).
        let over = mouse_area(panel).interaction(iced::mouse::Interaction::Idle);
        let off = (1.0 - self.peek_in()) * (self.view.pane_w + theme::OUTER);
        container(over).padding(Padding { top, bottom: theme::OUTER, right: -off, left: 0.0 }).align_right(Length::Fill).height(Length::Fill).into()
    }
}

/// The look's steps (see `look`): `insp:sound`, `insp:fx` (the tab shown), `insp:two` (two
/// columns toggled), `insp:folds` (the fx tab clicked while it shows), `insp:hot` (the hotspots' column toggled), `status:<words>` (an action's
/// message, see `events`), `peek` (the panel folded, full
/// screen, peeking as after a rest at the edge).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let m = match name {
        "insp:sound" => InspMsg::Tab(InspTab::Sound),
        "insp:fx" => InspMsg::Tab(InspTab::Fx),
        "insp:folds" => InspMsg::FxFolds,
        "insp:two" => InspMsg::TwoColumns,
        // (An action's message over the events lane, beside the inspector's: see `events`.)
        st if st.starts_with("status:") => return Some(super::events::look::status(app, st)),
        "insp:hot" => InspMsg::HotColumn,
        // The inspected audio track played as a one-shot (see `audio_view::playback`).
        "oneshot" => {
            let crate::model::mix::Channel::Audio(t) = app.tab() else { return Some(false) };
            let _ = app.update(Message::Audio(super::audio::AudioMsg::SetMode(t, crate::model::audio::Mode::OneShot)));
            return Some(true);
        }
        // A description unfolded under its info icon (see `ui::info`).
        "info:wave" | "info:tempo" | "info:transpose" | "info:oneshot" => {
            let key = match name {
                "info:wave" => "playback.wave",
                "info:tempo" => "playback.tempo",
                "info:transpose" => "playback.transpose",
                _ => "playback.oneshot",
            };
            let _ = app.update(Message::Info(key));
            return Some(true);
        }
        "peek" => {
            app.fullscreen = true;
            app.view.synth_open = false;
            app.view.peek = Peek { shown: true, ..Peek::default() };
            return Some(true);
        }
        _ => return None,
    };
    let _ = app.update(Message::Insp(m));
    Some(true)
}

#[cfg(test)]
mod tests;
