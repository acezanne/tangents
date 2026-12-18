//! The inspector's sound and fx: under the head's three-way switch two tabs in the settings
//! panel's style, "sound" (the sound chooser, the instrument's or drum sampler's panels, an
//! audio track's playback, a group's submixer, main's aux returns) and "fx" (the channel's
//! effects); only the shown tab's content is built (the other's slot an empty one, so the
//! widget tree keeps its shape). The tab shown is one choice for every channel, kept in the
//! prefs.
//!
//! **Two columns** (its toggle at the tabs' right end): the panel twice as wide, sound in the
//! left column under the head, fx in the right one, each scrolling on its own, each with a
//! heading in the tabs' style. Where the editors would keep less than
//! [`panel::MIN_CENTRAL_W`](super::panel::MIN_CENTRAL_W), the toggle is disabled and the tabs
//! show. The mixer above spans the wide panel (its strips centred, as in one column).
//!
//! **The hotspots' column** (two columns only, its flame beside the toggle): the hotspots in the
//! left column for good, the head and the tabs in the right one.
//!
//! **Peek**: in full screen with the panel folded, the pointer resting at the window's right
//! edge slides the panel in over the editors (not pushing them), in its layout, fully usable;
//! leaving it (nothing of it held or open) slides it out again a moment later, coming back
//! keeps it. Its fold chevron pins it open. The edge is watched by a 2-point strip's enter and
//! leave (no message per pointer move): nothing is drawn while it is hidden.

use super::panel::MIN_CENTRAL_W;
use super::{Message, Tangents};
use crate::ui::flame::{Flame, flame};
use crate::ui::icons::{Icon, icon_thin as icon};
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
    pub fn label(self) -> &'static str {
        match self {
            InspTab::Sound => "sound",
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
/// The tabs' words' size (the settings panel's).
const TAB: f32 = super::settings_panel::TAB;
/// The second column's scrollable, and the hotspots' column's.
pub const FX_SCROLL: &str = "tangents-inspector-fx";
pub const HOT_SCROLL: &str = "tangents-inspector-hot";
/// The toggles' cells.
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
    fn two_fits(&self) -> bool {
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
            InspMsg::Button(down) => self.peek_button(down),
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

    /// The tabs, full width, the layout's toggles at their right end.
    pub(super) fn insp_tabs(&self) -> Element<'_, Message> {
        let tab = |t: InspTab| {
            let on = self.view.insp_tab == t;
            let words = text(t.label()).type_size(TAB).wrapping(text::Wrapping::None);
            super::settings_panel::word_tab(words.into(), on, Some(Message::Insp(InspMsg::Tab(t))))
        };
        row![tab(InspTab::Sound), tab(InspTab::Fx), self.layout_toggles()].align_y(Alignment::Start).into()
    }

    /// A column's heading in the tabs' style (lit, not a switch), the toggles after the fx one.
    pub(super) fn col_heading(&self, t: InspTab, toggles: bool) -> Element<'_, Message> {
        let words = text(t.label()).type_size(TAB).wrapping(text::Wrapping::None);
        let h = super::settings_panel::word_tab(words.into(), true, None);
        if toggles { row![h, self.layout_toggles()].align_y(Alignment::Start).into() } else { h }
    }

    /// Two columns (disabled where the window is too narrow), and in two columns the hotspots'
    /// column.
    fn layout_toggles(&self) -> Element<'_, Message> {
        let two = self.two_cols();
        let fits = self.two_fits();
        let ink = if two { theme::text() } else { theme::text_dim() };
        let cols = button(container(icon(Icon::Columns, 16.0, if fits { ink } else { theme::text_faint() })).center(TOGGLE))
            .width(TOGGLE)
            .height(TOGGLE)
            .padding(0)
            .style(theme::icon_button(two))
            .on_press_maybe((fits || two).then_some(Message::Insp(InspMsg::TwoColumns)));
        let says = if two {
            "one column: sound and fx as tabs"
        } else if fits {
            "two columns: sound beside fx (the panel twice as wide)"
        } else {
            "two columns: the window is too narrow for them"
        };
        let mut r = Row::new().align_y(Alignment::Center).push(space().width(6)).push(crate::ui::audio_header::tip(cols.into(), says));
        // Always there (its cell empty in one column): the row keeps its shape.
        let hot: Element<'_, Message> = if two {
            let on = self.view.hot_col;
            let b = button(container(flame(if on { Flame::Fire } else { Flame::Off(theme::text_dim()) }, 13.0)).center(TOGGLE))
                .width(TOGGLE)
                .height(TOGGLE)
                .padding(0)
                .style(theme::icon_button(on))
                .on_press(Message::Insp(InspMsg::HotColumn));
            crate::ui::audio_header::tip(b.into(), if on { "hotspots: back to sound beside fx" } else { "hotspots: in the left column, for good" })
        } else {
            space().width(0).into()
        };
        r = r.push(hot);
        r.into()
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
    fn peek_in(&self) -> f32 {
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
/// columns toggled), `insp:hot` (the hotspots' column toggled), `peek` (the panel folded, full
/// screen, peeking as after a rest at the edge).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let m = match name {
        "insp:sound" => InspMsg::Tab(InspTab::Sound),
        "insp:fx" => InspMsg::Tab(InspTab::Fx),
        "insp:two" => InspMsg::TwoColumns,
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
