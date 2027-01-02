//! Lays the window out: toolbar on top; under it the tool rail (editor switch, tools, snap, the
//! instruments' swatches), the editors (piano roll or canvas, automation lane, drum header, drum
//! grid) sharing one time axis, and the synth pane; an action's message shows over the events
//! lane (see `events`), or, where that lane is not, floats at the bottom.
//!
//! The editors form one block that does not stretch: as wide as the arrangement (see
//! [`Viewport::block`](crate::model::viewport::Viewport::block)), centred in the space between
//! the rail and the pane, floating straight on the background, the shared scrollbar under it.

use crate::ui::theme::Typeset as _;
use super::lane::LaneParams;
use super::{Message, Part, Tangents};
use crate::model::automation::LANE_H;
use crate::model::drums::{DRUM_SYNTH, map_for};
use crate::model::scales;
use crate::model::viewport::{GUTTER, TAIL};
use crate::state::{CanvasTool, Editor, Focus, Popup};
use crate::studio::SYNTH;
use crate::ui::backdrop::Backdrop;
use crate::ui::canvas::Canvas;
use crate::ui::drum_header::Header;
use crate::ui::drums::{self as drum_ui, DrumGrid};
use crate::ui::icons::{Icon, icon};
use crate::ui::lane::Lane;
use crate::ui::lane_header::Header as LaneHeader;
use crate::ui::menu::{self, caption, item};
use crate::ui::piano_roll::PianoRoll;
use crate::ui::scrollbar::Scrollbar;
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::timeline::{Head, Time};
use crate::ui::toolbar::Toolbar;
use iced::widget::{Column, button, canvas, column, container, row, space, stack, text};
use iced::{Alignment, Element, Length, Padding};
use soundcraft_dsp::ParamInfo;
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;

/// The least height the piano roll or canvas keeps above the drums (they scroll instead).
pub(super) const MIN_EDITOR_H: f32 = 200.0;
/// ... and at least this share of the editors' height, so tracks added below (piano roll lanes,
/// audio, drums) scroll before they squeeze it (the piano roll's; the canvas gives way further,
/// see `fit_lanes`).
const EDITOR_SHARE: f32 = 0.42;

/// The toolbar's add menu's width.
const ADD_MENU_W: f32 = 264.0;

/// Id of the project name field.
pub const NAME_ID: &str = "tangents-name";

/// A dialog's window-dragging band: the window's top, short of the dialog's 48-point inset.
const MODAL_DRAG_H: f32 = 44.0;

/// An empty area, `w` by `h`, that a press on moves the window (it has no title bar of its own:
/// see `view`). Laid under the content, it takes only presses nothing above it took.
pub(super) fn window_drag<'a>(w: impl Into<Length>, h: impl Into<Length>) -> Element<'a, Message> {
    iced::widget::mouse_area(space().width(w).height(h)).on_press(Message::DragWindow).into()
}

/// The least a section header needs for its controls (the drum header's are the most).
const HEADER_MIN_W: f32 = 600.0;

impl Tangents {
    pub fn view(&self) -> Element<'_, Message> {
        // The toolbar spans the window (its play button on the window's centre line), laid out
        // for the width there is.
        let toolbar = iced::widget::responsive(move |size| self.toolbar(size.width)).width(Length::Fill).height(theme::TOOLBAR_H);
        let block = self.view.block(self.studio.total_ticks());
        // Headers span the gutter and grid; the canvases also the tail after them (bar buttons).
        // The automation lane belongs to the piano roll: the canvas takes its height.
        // Laid out in the height there is, so the drum area knows how much it may take.
        let editors = iced::widget::responsive(move |size| self.editors(size.height)).width(block.width());
        let left = if self.view.avail_w > 0.0 { block.left } else { 0.0 };
        let placed = container(editors).padding(Padding { left, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill);
        let editors = column![placed, self.scrollbar(), space().height(theme::BOTTOM_SPACE - theme::SCROLLBAR_H)];
        // A right click on the arrangement (that nothing in it took): the context menu.
        // A left press there that nothing took: a marquee on the nearest editor (see `margin`).
        let editors = crate::ui::context_area::context_area(editors, |p| Message::Ctx(super::context::CtxMsg::Open(p)))
            .on_left(Message::MarginPress, Message::MarginRelease)
            // The quick tool switch: the chord and its key over the editors (see `quick_tool`).
            .chord(self.quick_chord());
        // The rail and pane float over space: an outer margin, even gaps between them. A
        // session's page takes their place.
        let main: Element<'_, Message> = match (&self.sess.arr, &self.sess.page) {
            // The plugin wall, while open, in the page's place (see `wall`).
            (None, None) if self.wall.open => self.wall_view(),
            (Some(v), _) => self.arrange_view(v),
            (None, Some(p)) => self.session_page(p),
            (None, None) => {
                // The history's timeline, while open, where the rail was (and wider).
                let side = if self.hist.rewind.is_some() { self.rewind_view() } else { self.rail() };
                // (The editors go further down than the rail and the panel: see `BOTTOM_SPACE`.)
                let above = |e| container(e).padding(Padding::ZERO.bottom(theme::OUTER)).height(Length::Fill);
                let main = row![above(side), editors, above(self.pane_with_edge())].spacing(theme::GAP).height(Length::Fill);
                // The window's right margin is the panel's fold (see `pane_with_edge`).
                container(main).padding(Padding::ZERO.left(theme::OUTER)).into()
            }
        };
        // The settings, while open, at the right (see `settings_side`), the rest squeezed.
        let main = row![main, self.settings_side_view()].height(Length::Fill);
        let content = column![toolbar, main].spacing(theme::GAP).padding(Padding { top: theme::TOOLBAR_TOP, ..Padding::ZERO });
        // The window's own title bar is transparent, its title hidden, and the toolbar sits in it
        // (macOS). Under the content, the whole toolbar band drags the window: a press where no
        // control is falls through to it (`stack` hands on what the layer above ignores).
        let strip = window_drag(Length::Fill, theme::TOOLBAR_TOP + theme::TOOLBAR_H);
        // The output's picture over the backdrop, under everything else; its button in the
        // bottom-left corner (in the space under the rail), with the zoom (see `zoom_corner`).
        // (A session's page has its own zooms and no arrangement to zoom, and its arrangement
        // view its own zoom buttons: nothing over either.)
        let on_page = self.sess.page.is_some() || self.sess.arr.is_some();
        let corner = if on_page { space().into() } else { self.zoom_corner() };
        let corner = container(corner).align_left(Length::Fill).align_bottom(Length::Fill).padding(Padding {
            left: theme::OUTER + 6.0,
            bottom: theme::OUTER,
            ..Padding::ZERO
        });
        // The tool's submenu beside its button in the rail (see `tools`).
        // The welcome screen's glow, when set, behind the toolbar (nothing drawn otherwise).
        let glow = crate::ui::glow::layer(crate::ui::glow::at(self.look.prefs.glow));
        // The floating 3D object or tg-pop's contraption (see `object`, `pop`): always a layer,
        // nothing while put away.
        let mut layers = if self.wall.open && !on_page {
            // The plugin wall stands alone under the toolbar: what floats over the editors (the
            // zoom, a tool's submenu, the 3D object) is not over it.
            stack![Backdrop, glow, strip, content]
        } else {
            stack![Backdrop, glow, crate::ui::spectrum::picture(self.spectrum.picture()), strip, content, self.peek_layer(), corner, self.events_over_layer(), self.submenu_layer(), self.shape_margin_layer(), self.float_layer(), self.quick_layer()]
        };
        if let Some(h) = self.drop_highlight() {
            layers = layers.push(h);
        }
        if let Some(panel) = self.perf_layer() {
            layers = layers.push(panel);
        }
        if let Some(panel) = self.loop_layer() {
            layers = layers.push(panel);
        }
        // Notes or hits carried over another editor: a ghost at the pointer (see `carry`).
        if let Some((at, words)) = self.carry_ghost() {
            let ghost = container(text(words).type_size(theme::CAPTION).color(theme::text())).padding([3, 8]).style(theme::toast);
            layers = layers.push(iced::widget::pin(ghost).x(at.x + 14.0).y(at.y + 10.0));
        }
        let mut dialog = false;
        if let Some(ed) = &self.kits.editor {
            layers = layers.push(self.kit_editor(ed));
            dialog = true;
        }
        if let Some(d) = self.midi_dialog() {
            layers = layers.push(d);
            dialog = true;
        }
        if let Some(d) = self.bring_dialog() {
            layers = layers.push(d);
            dialog = true;
        }
        if let Some(d) = self.panel_dialog() {
            layers = layers.push(d);
            dialog = true;
        }
        if let Some(d) = self.credits_dialog() {
            layers = layers.push(d);
            dialog = true;
        }
        // A dialog's scrim covers the toolbar band: a band over it still moves the window (short
        // of the dialog's panel, which keeps 48 points from the window's edges).
        if dialog {
            layers = layers.push(window_drag(Length::Fill, MODAL_DRAG_H));
        }
        if let Some(h) = self.pick_hint() {
            layers = layers.push(h);
        }
        if let Some(m) = self.movement_layer().filter(|_| !self.movement.sheet) {
            layers = layers.push(m);
        }
        if let Some(m) = self.context_layer() {
            layers = layers.push(m);
        }
        layers = layers.push(self.lit_layer());
        // An action's message: beside what it is about (see `lit`), over the events lane while it shows (see `events::status_pill`),
        // else at the foot as before. The layer is always there (the tree keeps its shape).
        let toast: Element<'_, Message> = match &self.status {
            Some((s, _)) if !self.status_in_lane() && !self.status_beside() => {
                let toast = container(text(s.clone()).type_size(TEXT_SM)).padding([8, 16]).style(theme::toast);
                container(toast).center_x(Length::Fill).align_bottom(Length::Fill).padding(22).into()
            }
            _ => space().width(0).height(0).into(),
        };
        layers = layers.push(toast);
        // Over everything, open panels too: the top layer (ripples, an outline; creating a
        // to-do: its veil, hint and popup), which also guards the window's input while a to-do
        // is picked or named; and a right click nothing took: "create to-do" (see `todo_pick`).
        let (top, live) = self.todo_top();
        let guarded = crate::ui::guard::guard(layers, top, |e| Message::Todo(super::todo_pick::TodoMsg::Pick(e)))
            .mode(self.todo_mode())
            .live(live)
            // The bug over all of it (see `bug`).
            .fore(self.bug_fore())
            .root(super::keys::MAIN_ROOT)
            .on_right(self.todo_offered().then_some(|p| Message::Todo(super::todo_pick::TodoMsg::Menu(p))));
        // The root has an id so focus operations can keep to this window (see `keys`).
        container(guarded).id(super::keys::MAIN_ROOT).width(Length::Fill).height(Length::Fill).into()
    }

    /// The name of a plugin id, as the lists show it.
    pub(super) fn instrument_name(&self, id: Option<&str>) -> String {
        match id {
            Some(id) => self.builtin.iter().chain(&self.hosted).find(|p| p.id == id).map_or_else(|| "plugin".into(), |p| p.name.clone()),
            None => "no instrument".into(),
        }
    }

    fn toolbar(&self, width: f32) -> Element<'_, Message> {
        self.toolbar_at(width).view()
    }

    /// The toolbar's window group alone (see `corner`), placed as in the toolbar (the welcome
    /// screen's, the piano room's). `fixed`: the one over a slide, shown only while it runs; the
    /// screens' own are drawn invisible meanwhile.
    pub(super) fn window_corner(&self, fixed: bool) -> Element<'_, Message> {
        self.window_corner_with(fixed, false)
    }

    /// The corner, and (`dot`: the piano room's) the room's way back after it.
    pub(super) fn window_corner_with(&self, fixed: bool, dot: bool) -> Element<'_, Message> {
        let corner = iced::widget::responsive(move |size| {
            let mut t = self.toolbar_at(size.width);
            t.corner_hidden = self.sliding() != fixed;
            t.home = None;
            if dot {
                t.corner_dot = Some(self.home_dot(super::lead::Side::Left));
            }
            t.window_corner()
        })
        .width(Length::Fill)
        .height(theme::TOOLBAR_H);
        container(corner).padding(Padding { top: theme::TOOLBAR_TOP, ..Padding::ZERO }).into()
    }

    pub(super) fn toolbar_at(&self, width: f32) -> Toolbar<'_> {
        let (root, mode) = self.studio.key();
        let mode: &str = scales::mode_names().into_iter().find(|m| *m == mode).unwrap_or("minor");
        // A mixdown's page and its arrangement view: their own play, loop and "to the start"
        // (see `session_loop`), and less of a toolbar (see `Lean`).
        let lean = match (&self.sess.arr, &self.sess.page) {
            (Some(_), _) => Some(crate::ui::toolbar::Lean::Arrangement),
            (None, Some(_)) => Some(crate::ui::toolbar::Lean::Mixdown),
            (None, None) => None,
        };
        let listening = match (&self.sess.arr, &self.sess.page) {
            (Some(v), _) => Some((v.listening.is_some(), v.lap.on)),
            (None, Some(p)) => Some((p.listening.is_some(), p.lap.on)),
            (None, None) => None,
        };
        Toolbar {
            width,
            lean,
            popup: self.view.popup,
            playing: listening.map_or_else(|| self.player.is_playing(), |l| l.0),
            // (An open arrangement's own steps: see `arrange_doc`.)
            can_undo: if self.sess.arr.is_some() { self.arr_can_undo(true) } else { self.can_step(false) },
            can_redo: if self.sess.arr.is_some() { self.arr_can_undo(false) } else { self.can_step(true) },
            can_rewind: self.projects.history.is_some() && self.sess.arr.is_none() && self.sess.page.is_none(),
            rewind: self.hist.rewind.is_some(),
            can_jump: lean.is_some() || self.can_jump(),
            looping: listening.map_or(self.studio.looping, |l| l.1),
            follow: !self.view.follow_off,
            name: &self.projects.meta.name,
            root,
            mode,
            key_open: self.view.key_panel,
            tempo_text: &self.tempo_text,
            tempo_lock: self.tempo_lock(),
            grid: self.view.grid,
            grid_text: &self.view.grid_text,
            snap: self.view.snap,
            swing: self.studio.swing(),
            fullscreen: self.fullscreen,
            look_mode: self.look.prefs.mode,
            corner_hidden: self.sliding(),
            projects: (self.view.popup == Some(Popup::Projects)).then(|| self.project_panel()),
            // On the main screen the settings are a panel of their own (see `settings_side`).
            settings: (self.view.popup == Some(Popup::Settings) && self.screen() != super::nav::Screen::Main).then(|| self.settings_panel()),
            settings_open: self.view.popup == Some(Popup::Settings),
            export: self.export_open().then(|| self.export_panel()),
            add: (self.view.popup == Some(Popup::Add)).then(|| self.add_menu()),
            session: self.session_readout(),
            sessions: self.sess.listed.len(),
            sessions_list: (self.view.popup == Some(Popup::Sessions)).then(|| self.sessions_panel()),
            matrix_open: self.matrix_open(),
            sheet_open: self.super_window().is_some(),
            matrix: self
                .projects
                .meta
                .matrix
                .rows
                .iter()
                .map(|r| crate::ui::hero_buttons::Cable { id: r.id, color: self.row_color(&r.source), enabled: r.enabled })
                .collect(),
            perf: self.perf_button(),
            wall: crate::unfinished::WALL.then_some(self.wall.open),
            dog: self.watchdog_dog(),
            dog_panel: (self.view.popup == Some(Popup::Watchdog)).then(|| self.watchdog_panel()),
            home: Some(self.home_dot(super::lead::Side::Right)),
            corner_dot: None,
        }
    }

    /// The way back to the welcome screen at `side`'s screen (the editor's at the top left, the
    /// room's at the top right): the wordmark's handle as a dot (see `lead`), hidden while a
    /// lead draws it.
    pub(super) fn home_dot(&self, side: super::lead::Side) -> Element<'_, Message> {
        use super::lead::{HomeDot, Side};
        let hidden = self.slide.is_some_and(|s| s.toward.side() == Some(side));
        let (seen, on) = match side {
            Side::Right => (&self.dots.editor, Message::Gallery(super::gallery::GalleryMsg::Home)),
            Side::Left => (&self.dots.room, Message::Room(super::piano_room::RoomMsg::Leave)),
        };
        super::lead::home_dot(HomeDot {
            side,
            pre: self.gallery.mark.bend,
            mark: self.gallery.mark.drawn.get(),
            phase: self.gallery.mark.phase,
            window: self.view.window_size(),
            hidden,
            seen: Some(seen),
            on,
        })
    }

    /// The history's timeline (see `rewind`): its track under the toolbar's clock.
    fn rewind_view(&self) -> Element<'_, Message> {
        let Some(rw) = &self.hist.rewind else { return space().into() };
        let rows = self.rewind_rows();
        let now = chrono::Local::now();
        // Relative, so worked out at every view (the timeline redraws with the app's ticks).
        let times: Vec<String> = rows.iter().map(|r| super::history::timeline::ago(&r.time, now)).collect();
        let inks = self.rewind_inks(&rows);
        let w = self.rewind_width();
        let tl = crate::ui::rewind::Rewind {
            rows,
            times,
            inks,
            track_x: self.rewind_track_x(),
            scroll: rw.scroll,
            handle: if rw.dragging { rw.handle } else { None },
            dragging: rw.dragging,
        };
        let e: Element<'_, crate::ui::rewind::RewindInput> = canvas(tl).width(w).height(Length::Fill).into();
        // Up into the gap under the toolbar, so the track meets the clock.
        container(e.map(|i| Message::Rewind(super::rewind::RewindMsg::Input(i))))
            .padding(Padding { top: 0.0, ..Padding::ZERO })
            .width(w)
            .height(Length::Fill)
            .into()
    }

    /// The wave tool's nine kinds as small glyph buttons, the current one lit: two to a row in
    /// the rail, one row in the context menu (`wide`).
    pub(super) fn wave_kinds(&self, wide: bool) -> Element<'static, Message> {
        use crate::model::wave::WaveKind;
        let kind = |k: WaveKind| -> Element<'static, Message> {
            let on = self.view.wave_kind == k && self.view.canvas_tool == CanvasTool::Wave;
            let b = button(container(icon(Icon::Shape(k), 14.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                .width(20)
                .height(20)
                .padding(0)
                .style(theme::tool_button(on))
                .on_press(Message::WaveKind(k));
            let tip = container(text(k.name()).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Right).gap(theme::GAP).into()
        };
        if wide {
            return iced::widget::Row::from_iter(WaveKind::ALL.into_iter().map(kind)).spacing(2).into();
        }
        let mut col = Column::new().spacing(2);
        for pair in WaveKind::ALL.chunks(2) {
            col = col.push(iced::widget::Row::from_iter(pair.iter().map(|k| kind(*k))).spacing(2));
        }
        container(col).center_x(theme::RAIL_BUTTON).into()
    }

    /// The add menu: the kinds of track, each with its drawing and a line on what it is for
    /// (one at its limit faint, saying why), and tracks from elsewhere; "a" opens it too. The
    /// pointer on it keeps it open (see `add_hover`).
    fn add_menu(&self) -> Element<'_, Message> {
        let head = row![caption("add"), space().width(Length::Fill), caption("a")].align_y(Alignment::Center).padding([0, 8]);
        let panel = menu::panel(container(column![head, self.add_rows(|m| m)].spacing(6)).width(ADD_MENU_W));
        iced::widget::mouse_area(panel)
            .on_enter(Message::AddHover(super::add_hover::AddHoverMsg::Panel(true)))
            .on_exit(Message::AddHover(super::add_hover::AddHoverMsg::Panel(false)))
            .into()
    }

    /// The add menu's entries; `wrap` the message each sends (the context menu closes first).
    pub(super) fn add_rows(&self, wrap: fn(Message) -> Message) -> Element<'_, Message> {
        use crate::ui::add_menu::{Kind, entry};
        let full = (self.studio.track_count() >= crate::studio::MAX_TRACKS).then(|| format!("{} tracks at most", crate::studio::MAX_TRACKS));
        let mut col = Column::new().spacing(2).width(Length::Fill);
        for kind in Kind::TRACKS {
            let on = match kind {
                Kind::Canvas => Message::AddInstrument,
                Kind::Roll => Message::AddRollTrack,
                Kind::Drums => Message::AddDrumTrack,
                _ => Message::AddAudio,
            };
            col = col.push(entry(kind, full.is_none().then(|| wrap(on)), full.clone()));
        }
        // Tracks of another project (see `bring`).
        let versions = self.other_versions().next().is_some();
        let others = !self.bring.others.is_empty();
        if versions || others {
            col = col.push(container(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line()))).padding([3, 8]));
        }
        for (show, kind, versions) in [(versions, Kind::Version, true), (others, Kind::Project, false)] {
            if show {
                col = col.push(entry(kind, Some(wrap(Message::Bring(super::bring::BringMsg::Choose(versions)))), None));
            }
        }
        col.into()
    }

    /// A section header over the gutter and grid, then the tail's empty room. When the grid is
    /// short (one bar, zoomed out) the header may reach into the tail, so its controls are never
    /// cut off. While the canvas selection's panel shows over the margin (see `tool_row`), every
    /// header is indented so its fold chevron starts on the canvas' left border (the panel would
    /// cover it); its controls on the right give way as in a narrow header. Always the same
    /// widgets (the indent no width otherwise).
    pub(super) fn headed<'a>(&'a self, track: Option<TrackId>, header: Element<'a, Message>, unit: f32) -> Element<'a, Message> {
        let w = unit.max(HEADER_MIN_W).min(unit + TAIL);
        let indent = self.header_indent();
        let lit = track.and_then(|t| self.lit_id(|m| *m == super::lit::Mark::Track(t.0)));
        // In pick mode a track that plays notes takes a shape's (see `sends`).
        let header = match track {
            Some(t) => self.marked(t, header),
            None => header,
        };
        let header = self.sendable(track, container(super::context::object(header)).width(w - indent).into(), true);
        row![space().width(indent), Self::lit_box(header, lit), space().width(unit + TAIL - w)].into()
    }

    /// How long the track headers keep their indent after a press that began with it (a
    /// press on a chevron may drop the selection; the chevron must not move from under its
    /// click, which `ui::drag_value` passes on at its release) until the release, and then a
    /// double click's time past it (see [`Self::INDENT_AFTER`]).
    pub const INDENT_HOLD: std::time::Duration = std::time::Duration::from_millis(1500);
    /// How long past a release the indent stays: a double click's time, so its second press
    /// lands on the chevron its first did (the click itself is not waiting for it).
    pub const INDENT_AFTER: std::time::Duration = crate::ui::drag_value::DOUBLE;

    /// The track headers' indent held after a press (see `header_indent`): the app ticks
    /// meanwhile (a busy reason), so they step back once it is over.
    pub(super) fn indent_holding(&self) -> bool {
        self.view.indent_held.is_some_and(|t| std::time::Instant::now() < t)
    }

    /// How far the track headers are indented: while the canvas selection's panel shows in the
    /// margin, so their chevrons start on the canvas' left border (and on a moment after a
    /// press begun then: see [`Self::INDENT_HOLD`]); else none.
    pub(super) fn header_indent(&self) -> f32 {
        if self.panel_over_margin() || self.indent_holding() { GUTTER - theme::HEADER_PAD_X - theme::CHEVRON_PAD_X } else { 0.0 }
    }

    fn scrollbar(&self) -> Element<'_, Message> {
        let total = self.studio.total_ticks();
        let block = self.view.block(total);
        let x0 = block.left + GUTTER;
        let bar = Scrollbar {
            track: (x0, block.grid_w),
            thumb: self.view.vp.thumb(total, self.view.avail()).map(|(at, len)| (x0 + at, len)),
            dragging: self.view.thumb_grab.is_some(),
        };
        let e: Element<'_, _> = canvas(bar).width(Length::Fill).height(theme::SCROLLBAR_H).into();
        e.map(Message::Scroll)
    }

    /// The time frame of the editors of track `t` (its grid's lines).
    pub(super) fn time_of(&self, t: TrackId) -> Time {
        Time {
            vp: self.view.vp,
            steps: self.steps_of(self.grid_of(t)),
            beat: self.studio.ticks_per_beat(),
            bar: self.studio.ticks_per_bar(),
            total: self.studio.total_ticks(),
            region: self.studio.region_now(),
            looping: self.studio.looping,
        }
    }

    pub(super) fn head(&self) -> Head {
        Head { ticks: self.head_ticks(), playing: self.playing(), marker: true }
    }

    fn roll(&self) -> Element<'_, Message> {
        let roll = self.editor_roll();
        let w = self.view.block(self.studio.total_ticks()).width();
        let e: Element<'_, _> = canvas(roll).width(w).height(Length::Fill).into();
        let e = self.with_tips(super::margin::Owner::Roll, e.map(Message::Roll), w);
        crate::ui::context_area::context_area_at(e, |p, local| Message::Ctx(super::context::CtxMsg::OpenIn(None, p, local))).into()
    }

    /// The piano roll editor's canvas as it is drawn now.
    pub(super) fn editor_roll(&self) -> PianoRoll<'_> {
        // The scale hints follow the active instrument's own key, if it has one.
        let (root, mode) = self.key_of_active();
        let chord = self.studio.chord_maps.iter().find(|(t, _)| *t == self.studio.synth).map(|(_, m)| m.clone());
        PianoRoll {
            notes: &self.notes,
            ghosts: &self.ghosts,
            repeats: self.roll_ghosts(),
            autorepeat: Some(self.ar.roll_on),
            generated: self
                .shown_generated(self.studio.synth)
                .iter()
                .map(|g| crate::model::notes::NoteKey { pitch: g.pitch, start: g.start, length: g.length })
                .collect(),
            color: crate::ui::theme::track_ink(self.inst_color(self.studio.active)),
            selection: &self.view.selection,
            view: self.view.roll(),
            time: self.time_of(self.studio.synth),
            bars: self.studio.bars(),
            scale: scales::pitch_classes(root, &mode),
            root,
            head: self.head(),
            tool: self.roll_tool(),
            marquee: self.drag.as_ref().and_then(super::roll::Drag::marquee),
            sounding: self.held_key,
            muted: self.quiet().get(self.studio.active).copied().unwrap_or(false),
            focused: self.view.focus == Focus::Notes,
            caches: Some(&self.roll_caches),
            lit: self.lit_notes(),
            lane: false,
            velocities: &[],
            margin: self.margin_of(super::margin::Owner::Roll),
            timing: {
                let mut m = self.note_marks(self.studio.synth_clip, 0);
                m.extend(self.note_marks(self.studio.synth_clip, crate::studio::RENDER_CHANNEL));
                m
            },
            marks: self.look.prefs.timing.marks,
            by_note: self.look.prefs.note_colours.by_note(),
            // Its notes and the shapes' sound through the chord the instrument follows.
            sound: chord.clone(),
            ghost_sound: chord,
            flags: self.loop_flags(self.studio.synth),
        }
    }

    fn canvas_editor(&self) -> Element<'_, Message> {
        let scale = self.scale_map();
        // Muted instruments, and the others while some are soloed, recede; locked ones too;
        // hidden ones are not drawn, nor their notes (see `canvas_list`).
        let muted = self.quiet();
        let flags = self.inst_flags();
        let shown = |inst: usize| !flags.get(inst).is_some_and(|f| f.1);
        let (played, played_past) = self.strip_ghost();
        let c = Canvas {
            shapes: self.shown_shapes(),
            ghosts: self.shape_ghosts(),
            repeats: self.canvas_ghosts(),
            balls: self.ball_paths(),
            bend: self.bend_marks(),
            selected: &self.view.shape_sel,
            anchor: self.view.anchor_sel,
            points: &self.view.point_sel,
            marquee: match &self.canvas.drag {
                Some(super::canvas::CanvasDrag::Marquee { from, to, .. }) => Some((*from, *to)),
                _ => None,
            },
            cut: match &self.canvas.drag {
                Some(super::canvas::CanvasDrag::Knife { from, to, .. }) => Some((*from, *to)),
                _ => None,
            },
            draft: self.draft(),
            curve_open: self.canvas.curve.is_some(),
            view: self.view.canvas(scale.len(), self.studio.total_ticks()),
            time: self.time_of(self.studio.synth),
            bars: self.studio.bars(),
            bars_open: self.view.bars_open,
            bars_shift: self.bars_shift(),
            scale,
            head: self.head(),
            ghost_opacity: self.look.prefs.ghost(),
            notes: self.rendered_marks().into_iter().filter(|n| shown(n.inst)).collect(),
            timing: self.capsule_marks().into_iter().filter(|n| shown(n.0.inst)).collect(),
            marks: self.look.prefs.timing.marks,
            sounding: self.sounding().into_iter().filter(|n| shown(n.inst)).collect(),
            generated: self.generated_marks().into_iter().filter(|n| shown(n.inst)).collect(),
            curves: self.studio.instruments().iter().map(|i| super::pattern::follows_shapes(&self.projects.meta.tracks, i.track)).collect(),
            muted,
            locked: flags.iter().map(|f| f.0).collect(),
            hidden: flags.iter().map(|f| f.1).collect(),
            heard: self.heard_instruments(),
            colors: self.inst_inks(),
            by_note: self.look.prefs.note_colours.by_note(),
            scales: (0..self.studio.instruments().len()).map(|i| self.inst_scale(i)).collect(),
            active: self.studio.active,
            tool: self.view.canvas_tool,
            snap: self.view.snap.then(|| self.steps().beats()),
            label: self.canvas_label(),
            caches: &self.canvas.caches,
            margin: self.margin_of(super::margin::Owner::Canvas),
            curve_color: crate::ui::theme::curve_ink(self.look.prefs.curve_colour),
            sel_color: self.selection_ink(),
            curves_locked: self.curve_flags().0,
            curves_hidden: self.curve_flags().1,
            ghost: self.chord_ghost(),
            chord_drag: self.chords.panel.press.is_some(),
            group_box: self.selection_is_group(),
            dimmed: self.outside_group(),
            groups_hidden: self.group_view_flags().1,
            groups_locked: self.group_view_flags().0,
            groups_quiet: self.groups_quiet(),
            wrap: self.wrap_view(),
            strip: true,
            played,
            played_past,
            note_grips: self.shown_note_grips(false),
            slides: self.slide_marks(),
            removed: self.removed_marks(false).into_iter().map(|x| x.2).collect(),
            links: self.link_groups(),
            knife: self.knife_view(),
        };
        let w = self.view.block(self.studio.total_ticks()).width();
        let e: Element<'_, _> = canvas(c).width(w).height(Length::Fill).into();
        let e = self.with_tips(super::margin::Owner::Canvas, e.map(Message::Canvas), w);
        // Its instruments, small in the lower left corner (see `canvas_list`).
        match self.canvas_list() {
            Some(list) => stack![e, list].width(w).height(Length::Fill).into(),
            None => e,
        }
    }

    /// The lane parameter's label: the synth pane's short name with its group, else the
    /// descriptor's name.
    fn lane_label(&self, p: &ParamInfo) -> String {
        if p.id.starts_with(crate::studio::VARIANCE_LANE) {
            let name = self.studio.lane_track.and_then(|t| self.studio.engine.session().track(t).map(|tr| tr.name.clone())).unwrap_or_default();
            return format!("{name} · variance · {}", p.name);
        }
        if soundcraft_mix::device_out::DeviceAddr::parse(p.id).is_some() {
            let owner = self.studio.lane_owner();
            let name = self.studio.engine.session().track(owner).map(|tr| tr.name.clone()).unwrap_or_default();
            return format!("{name} · device · {}", self.device_param_name(owner, p.id).unwrap_or_else(|| p.name.to_string()));
        }
        match (&self.lane_params, crate::ui::synth_pane::param_label(p.id)) {
            (LaneParams::Builtin(i), Some((group, label))) if i.id == SYNTH => format!("{group} · {label}"),
            _ => p.name.trim().to_lowercase(),
        }
    }

    fn lane_header(&self) -> Element<'_, Message> {
        let info = self.lane_info();
        LaneHeader {
            open: self.view.lane_open,
            popup: self.view.popup,
            param: info.map(|p| (self.lane_label(p), self.lane_automated(p.id))),
            has_points: !self.lane_points.is_empty(),
            stamp: self.view.lane_stamp,
            stamp_icon: crate::state::CanvasTool::Wave.icon(self.view.wave_kind),
            stamp_label: self.lane_stamp_label(),
            focused: self.view.focus == Focus::Lane,
            choices: (self.view.popup == Some(Popup::LaneParam) && info.is_some()).then(|| self.lane_param_list()),
        }
        .view()
    }

    /// Whether the lane's parameter `id` has automation on the track the lane edits.
    fn lane_automated(&self, id: &str) -> bool {
        if id.starts_with(crate::studio::VARIANCE_LANE) {
            return self.studio.automated(self.studio.lane_owner()).iter().any(|a| a == id);
        }
        self.automated.iter().any(|a| a == id)
    }

    /// The lane's parameter list: automated ones marked; a filter field for hosted instruments'
    /// long lists. Then each drum track's variance controls.
    fn lane_param_list(&self) -> Element<'_, Message> {
        let all = self.lane_params.all();
        let labels: Vec<String> = all.iter().map(|p| self.lane_label(p)).collect();
        let hosted = matches!(self.lane_params, LaneParams::Hosted(..));
        let shown: Vec<usize> = if hosted {
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            menu::filter_labels(&refs, &self.view.lane_filter).into_iter().filter_map(|l| labels.iter().position(|x| x == l)).take(200).collect()
        } else {
            (0..all.len()).collect()
        };
        let mut items: Vec<_> = shown
            .into_iter()
            .filter_map(|i| {
                let p = all.get(i)?;
                let mark = if self.automated.iter().any(|a| a == p.id) { format!("  {}", crate::ui::lane_header::MARK) } else { String::new() };
                let chosen = self.studio.lane_track.is_none() && p.id == self.view.lane_param;
                Some(item(format!("{}{mark}", labels.get(i)?), Message::LaneParam(p.id.to_string()), chosen))
            })
            .collect();
        for d in self.studio.drum_tracks() {
            let auto = self.studio.automated(d.track);
            let name = self.studio.engine.session().track(d.track).map(|tr| tr.name.clone()).unwrap_or_default();
            for p in &super::variance::LANE_PARAMS {
                let mark = if auto.iter().any(|a| a == p.id) { format!("  {}", crate::ui::lane_header::MARK) } else { String::new() };
                let chosen = self.studio.lane_track == Some(d.track) && p.id == self.view.lane_param;
                items.push(item(format!("{name} · variance · {}{mark}", p.name), Message::LaneVariance(d.track.0, p.id.to_string()), chosen));
            }
        }
        // Each "midi out" track's device parameters (the lane on that track).
        for t in self.midi_tracks_all() {
            let params = self.device_lane_params(t);
            if params.is_empty() {
                continue;
            }
            let auto = self.studio.automated(t);
            let name = self.studio.engine.session().track(t).map(|tr| tr.name.clone()).unwrap_or_default();
            for p in params {
                let mark = if auto.iter().any(|a| a == p.id) { format!("  {}", crate::ui::lane_header::MARK) } else { String::new() };
                let chosen = self.studio.lane_owner() == t && p.id == self.view.lane_param;
                let label = self.device_param_name(t, p.id).unwrap_or_else(|| p.name.to_string());
                items.push(item(format!("{name} · device · {label}{mark}"), Message::LaneVariance(t.0, p.id.to_string()), chosen));
            }
        }
        let list = menu::list(items, None, 240.0, 360.0);
        if hosted { menu::panel(menu::filtered(&self.view.lane_filter, Message::LaneFilter, list)) } else { menu::panel(list) }
    }

    fn lane(&self) -> Element<'_, Message> {
        let unavailable = match &self.lane_params {
            LaneParams::Unavailable(why) if self.studio.lane_track.is_none() => Some(why.as_str()),
            _ => None,
        };
        let owner = self.studio.lane_owner();
        let param = self.lane_info();
        let lane = Lane {
            points: &self.lane_points,
            selection: &self.view.lane_selection,
            param: param.map(|p| (p, crate::ui::synth_pane::param_label(p.id).map_or(p.name, |l| l.1))),
            stored: param.and_then(|p| match p.id {
                super::variance::INTENSITY_LANE => Some(self.variance_of(owner).unwrap_or_default().intensity),
                super::variance::PREDICT_LANE => Some(self.variance_of(owner).unwrap_or_default().predict),
                id if soundcraft_mix::device_out::DeviceAddr::parse(id).is_some() => self.device_value(owner, id),
                _ => self.studio.param(p.id),
            }),
            time: self.time_of(owner),
            head: self.head(),
            tool: self.view.tool,
            focused: self.view.focus == Focus::Lane,
            marquee: self.lane_drag.as_ref().and_then(super::lane::LaneDrag::marquee),
            draft: self.lane_draft(),
            dragging: self.lane_drag.as_ref().and_then(super::lane::LaneDrag::dragging),
            unavailable,
            muted: self.studio.muted(owner),
            caches: &self.lane_caches,
        };
        let w = self.view.block(self.studio.total_ticks()).width();
        let e: Element<'_, _> = canvas(lane).width(w).height(LANE_H).into();
        e.map(Message::Lane)
    }

    /// The editor (piano roll and its lane, or canvas) over the drum area, in height `h`.
    fn editors(&self, h: f32) -> Element<'_, Message> {
        self.editors_h.set(h);
        let block = self.view.block(self.studio.total_ticks());
        let canvas = self.view.editor == Editor::Canvas;
        // (With the canvas instruments' automation along its bottom edge, see `auto_strip`.)
        let top = if canvas { self.with_auto_strip(super::auto_strip::CANVAS, self.canvas_editor(), false) } else { self.roll() };
        // The chord field over the editor, from the bars' left edge.
        // The note colours' switch in the margin left of it (the lane's toggle is at its right).
        let toggle = container(self.note_colours_toggle()).center_x(crate::model::viewport::GUTTER).center_y(self.chord_row_h()).width(crate::model::viewport::GUTTER);
        // Over it the events lane's height, what is left of that lane in a layer of its own: it
        // reaches over the lane's beginning while the pointer is on it (see `events`).
        let field = row![column![space().height(self.chord_row_top()), toggle], container(self.chord_field()).width(Length::Fill)];
        let field = iced::widget::stack![field, self.events_nav()];
        // The chord panel under the field, as wide as the canvas's grid: from the bar-1 line to
        // the grid's right edge, the margins either side left to their icons (an empty slot
        // while closed).
        let gutter = crate::model::viewport::GUTTER;
        let chord_panel = row![space().width(gutter), self.chord_panel()];
        // The key panel over the chord field, pushing it and the editor down, as wide as the
        // grid too (an empty slot while closed: the column keeps its shape).
        let panel = row![space().width(gutter), self.key_panel(block.grid_w)];
        let mut editors = column![panel, field, chord_panel, top].width(block.width()).height(Length::Fill);
        if !canvas {
            editors = editors.push(self.headed(None, self.lane_header(), block.unit()));
            if self.view.lane_open {
                editors = editors.push(self.lane());
            }
        }
        let (lanes, lanes_h) = self.drum_area(block.unit(), self.lanes_room(h));
        let editors = editors.push(lanes);
        // The edge handles over it all: the canvas runs from under the panels and the chord
        // field to the lanes (see `edge_handles`).
        let top_h = self.key_panel_h() + self.chords_h();
        let canvas_h = (h - top_h - lanes_h - self.canvas_lane_h()).max(0.0);
        // The play strip's rounds by the canvas (see `margin_play`): always a layer.
        let rounds: Element<'_, Message> = if canvas { self.strip_tip_layer(top_h) } else { space().width(Length::Fill).height(Length::Fill).into() };
        iced::widget::stack![editors, self.edge_layer(block, top_h, canvas_h, lanes_h), rounds].width(block.width()).height(Length::Fill).into()
    }

    /// The least height the editor keeps above the tracks in an editors' column `h` tall: the
    /// canvas its least ([`super::fit_lanes::CANVAS_MIN_H`]: the tracks may take the rest, see
    /// `fit_lanes`), the piano roll its share.
    pub(super) fn editor_floor(&self, h: f32) -> f32 {
        if self.view.editor == Editor::Canvas { super::fit_lanes::CANVAS_MIN_H } else { MIN_EDITOR_H.max(h * EDITOR_SHARE) }
    }

    /// The room the tracks under the editor have in an editors' column `h` tall (more than
    /// that, their area scrolls).
    pub(super) fn lanes_room(&self, h: f32) -> f32 {
        let mut used = self.editor_floor(h) + self.key_panel_h() + self.chords_h() + self.canvas_lane_h();
        if self.view.editor != Editor::Canvas {
            used += crate::model::automation::HEADER_H;
            if self.view.lane_open {
                used += LANE_H;
            }
        }
        // At least a header and a few rows, so a crowded window still shows some drums.
        (h - used).max(crate::model::drums::HEADER_H + 6.0 * self.drum_row_h())
    }

    /// The audio tracks (newest on top), then the drum tracks, top to bottom (the default last),
    /// each its header over its lane or grid. Taller than `room` (what the editor above leaves),
    /// the area scrolls (a last resort: room is made first, see `fit_lanes`). While a track's height is dragged (see `heights`) the area keeps the
    /// shape it had when the drag began: a column swapped for a scrollable would make the
    /// headers' widgets start over and drop the drag.
    fn drum_area(&self, unit: f32, room: f32) -> (Element<'_, Message>, f32) {
        let tracks = self.studio.drum_tracks();
        let (audio, mut natural) = self.audio_rows(unit);
        let (rolls, roll_h) = self.roll_rows(unit);
        natural += roll_h;
        // Whose each of the column's rows is (see `track_heads`).
        let (mut of, rows): (Vec<u64>, Vec<_>) = audio.into_iter().chain(rolls).unzip();
        let mut col = Column::with_children(rows);
        for d in &tracks {
            let t = d.track;
            let rows = self.drum_rows(t);
            natural += crate::model::drums::HEADER_H + self.lane_h(t);
            let head = self.headed(Some(t), self.drum_header(t), unit);
            col = col.push(head.map(move |m| Message::OnDrums(t.0, Box::new(m))));
            of.push(t.0);
            // The recording helper under the header, as wide as the grid (as a piano roll's).
            if self.roll_rec.open == Some(t) {
                natural += super::audio_view::HELPER_H;
                let (left, w) = super::audio_view::helper_span(unit);
                let rest = (unit + crate::model::viewport::TAIL - left - w).max(0.0);
                col = col.push(row![space().width(left), container(self.drum_rec_helper(t)).width(w), space().width(rest)]);
                of.push(t.0);
            }
            let folded = self.drum_folded(t.0);
            let grid = self.track_area(t.0, folded, self.drum_grid(t, rows).map(move |m| Message::OnDrums(t.0, Box::new(m))));
            col = col.push(self.with_auto_strip(t.0, grid, folded));
            of.push(t.0);
        }
        let col = crate::ui::track_hover::track_hover(of, self.heads.over, Message::TrackHover, col);
        let scrolls = self.view.resizing.map_or(natural > room + super::fit_lanes::SLACK, |r| r.scrolls);
        self.lanes_scroll.set(scrolls);
        if !scrolls {
            return (col, natural);
        }
        (theme::scroll(col).id(super::pad_keys::LANES).height(room).into(), room)
    }

    fn drum_header(&self, t: TrackId) -> Element<'_, Message> {
        let id = self.studio.instrument(t);
        let builtin = id.as_deref().is_none_or(|i| soundcraft_dsp::plugin_info(i).is_some());
        // The drum sampler's kit switcher.
        let kit = (id.as_deref() == Some(crate::model::drums::DRUM_SAMPLER)).then(|| {
            let at = self.studio.param_of(t, "kit").unwrap_or(0.0).round().max(0.0) as usize;
            (super::drum_switch::kits_shown(), at)
        });
        // Only the edited track's header opens its chooser (each header has one).
        let mine = t == self.studio.drums;
        Header {
            track: t.0,
            name: self.studio.engine.session().track(t).map_or_else(|| "drums".into(), |t| t.name.clone()),
            color: crate::ui::theme::track_ink(self.drum_color(t)),
            collapsed: self.drum_folded(t.0),
            hide_unused: self.projects.hides_unused(t),
            removable: t != self.studio.base_drums,
            popup: self.view.popup.filter(|_| mine),
            instrument: self.instrument_name(id.as_deref()),
            kit,
            has_editor: !builtin && self.player.has_editor(t, INSTRUMENT_SLOT),
            missing: (0..crate::model::drums::ROWS.len()).any(|r| !map_for(id.as_deref().unwrap_or(DRUM_SYNTH)).sounds(r)),
            muted: self.studio.muted(t),
            soloed: self.studio.soloed(t),
            // The header is as wide as the editors' block, narrower than the room when zoomed out.
            room: self.view.avail_w.min(self.view.block(self.studio.total_ticks()).width()),
            channel: if t == self.studio.base_drums { crate::model::mix::Channel::Drums } else { crate::model::mix::Channel::DrumTrack(t.0) },
            choices: (mine && self.view.popup == Some(Popup::DrumInstrument)).then(|| self.instrument_list(Part::Drums)),
            custom: self.on_custom(t).then(|| {
                let name = self.kit_ref(t).map(|r| r.name);
                (name, (mine && self.view.popup == Some(Popup::CustomKit)).then(|| self.custom_kit_list(t)))
            }),
            kit_missing: self.missing_kit(t),
            rec_open: self.roll_rec.open == Some(t),
            recording: self.rec.lane.as_ref().is_some_and(|l| l.track == t),
            strength: self.head_strength(t.0),
        }
        .view()
    }

    fn drum_grid(&self, t: TrackId, rows: Vec<usize>) -> Element<'_, Message> {
        let mine = t == self.studio.drums;
        let folded = self.drum_folded(t.0);
        let n = rows.len();
        let grid = DrumGrid {
            hits: self.all_hits.get(&t).map_or(&[], Vec::as_slice),
            generated: {
                let map = self.studio.drum_map_of(t);
                self.shown_generated(t).iter().filter_map(|g| map.row_of(g.pitch).map(|row| (row, g.start, g.length))).collect()
            },
            rows,
            row_h: self.drum_row_h_of(t),
            color: crate::ui::theme::track_ink(self.drum_color(t)),
            map: self.studio.drum_map_of(t),
            time: self.time_of(t),
            head: self.head(),
            collapsed: folded,
            muted: self.studio.muted(t),
            sounding: self.held_row.filter(|_| mine),
            row_mutes: self.row_mutes_heard(t),
            fake_hover: self.shot_hover.filter(|_| t == self.studio.base_drums),
            fake_point: self.shot_point.filter(|(st, _)| *st == t).map(|(_, p)| p),
            caches: self.drum_caches.get(&t),
            selecting: self.drum_selecting(),
            selected: if mine { &self.view.drum_sel } else { &[] },
            repeats: self.drum_ghosts(t),
            focused: mine && self.view.focus == Focus::Drums,
            marquee: self.drum_marquee().filter(|_| mine),
            lit: if folded { Vec::new() } else { self.lit_hits(t) },
            variation: self.variation_marks(t),
            custom: self.custom_kit_of(t).map(|k| drum_ui::Custom {
                names: std::array::from_fn(|r| k.on_row(r).map(|i| i.alias.clone())),
                variations: std::array::from_fn(|r| k.variation_names(r)),
                hits: self.studio.drum_hits_full(t).into_iter().map(|h| (h.0, h.1, h.4)).collect(),
            }),
            margin: self.margin_of(super::margin::Owner::Drums(t.0)),
            timing: if folded { Vec::new() } else { self.hit_marks(t) },
            marks: self.look.prefs.timing.marks,
            keys: self.drum_armed() == Some(t),
            chain_b: self.chain_marks(t).unwrap_or(0),
            mute_keys: std::array::from_fn(|r| self.mute_key(crate::model::mute_keys::MuteAt::Row(t.0, r))),
        };
        let w = self.view.block(self.studio.total_ticks()).width();
        let h = drum_ui::height(folded, n, self.drum_row_h_of(t));
        let e: Element<'_, _> = canvas(grid).width(w).height(h).into();
        let on_grid = move |i| match i {
            drum_ui::DrumInput::KeyMenu { row, window } => {
                Message::MuteKey(super::mute_keys::MuteKeyMsg::Menu(crate::model::mute_keys::MuteAt::Row(t.0, row), window))
            }
            i => Message::Drums(i),
        };
        let e = self.with_links(t, e.map(on_grid), (w, h), folded);
        let h = h + if folded { 0.0 } else { self.link_strip_h(t) };
        let e = self.with_tips(super::margin::Owner::Drums(t.0), e, w);
        // A hit's variation menu, where it was opened.
        match self.kits.menu.as_ref().filter(|m| m.track == t) {
            Some(m) => {
                let names = self.custom_kit_of(t).map(|k| k.variation_names(m.row)).unwrap_or_default();
                let items = names
                    .iter()
                    .enumerate()
                    .map(|(v, name)| item(format!("{v}  {name}"), Message::Kits(super::kits::KitMsg::SetVariation(v as u8)), v == m.current as usize))
                    .collect();
                let panel = self.with_todo(
                    column![
                        caption(if m.hits.len() > 1 { format!("variation of {} hits", m.hits.len()) } else { "variation".into() }),
                        menu::list(items, None, 220.0, 300.0)
                    ]
                    .spacing(6),
                );
                let anchor = crate::ui::popover::anchored(
                    iced::widget::space().width(1).height(1),
                    Some(panel),
                    crate::ui::popover::Align::Start,
                    Message::Kits(super::kits::KitMsg::CloseMenu),
                );
                let anchor = container(anchor).padding(iced::Padding { top: m.at.y, left: m.at.x, right: 0.0, bottom: 0.0 });
                iced::widget::stack![e, anchor].width(w).height(h).into()
            }
            None => e,
        }
    }

    /// The custom kit chooser: "create/edit…", then the user's kits.
    pub(super) fn custom_kit_list(&self, t: TrackId) -> Element<'_, Message> {
        use super::kits::KitMsg;
        let current = self.kit_ref(t).map(|r| r.id);
        let mut items = vec![item("create/edit…", Message::Kits(KitMsg::Edit), false)];
        if current.is_some() {
            items.push(item("new kit…", Message::Kits(KitMsg::New), false));
        }
        let divider = items.len();
        for k in &self.kits.list {
            items.push(item(k.name.clone(), Message::Kits(KitMsg::Use(k.id.clone())), current.as_deref() == Some(k.id.as_str())));
        }
        let mut col = column![menu::list(items, Some(divider), 240.0, 320.0)].spacing(6);
        if self.kits.list.is_empty() {
            col = col.push(container(caption("no custom kits yet")).padding([0, 10]));
        }
        menu::panel(col)
    }

    /// The instruments a track can have: its built-in one, then the hosted plugins.
    pub(super) fn instrument_list(&self, part: Part) -> Element<'_, Message> {
        let current = self.studio.instrument(self.track(part));
        let ours = self.builtin.iter().filter(|p| crate::model::drums::is_drum_kit(&p.id) == (part == Part::Drums));
        let mut items: Vec<_> = ours
            .map(|p| item(format!("{} (built in)", p.name), Message::SetInstrument(part, p.id.clone()), current.as_deref() == Some(p.id.as_str())))
            .collect();
        let divider = items.len();
        for p in &self.hosted {
            items.push(item(p.name.clone(), Message::SetInstrument(part, p.id.clone()), current.as_deref() == Some(p.id.as_str())));
        }
        let list = menu::list(items, Some(divider), 260.0, 320.0);
        let mut col = column![list].spacing(6);
        if self.hosted.is_empty() {
            col = col.push(container(caption("no plugin instruments found")).padding([0, 10]));
        }
        menu::panel(col)
    }

    /// The open project's editing history: its size, and trimming it.
    pub(super) fn history_section(&self) -> Element<'_, Message> {
        use super::history::HistoryMsg;
        use crate::history::size_text;
        let Some(h) = &self.projects.history else { return space().height(0).into() };
        let (steps, bytes) = h.read(|t| (t.len(), t.bytes));
        let summary =
            text(format!("{steps} {} · {}", if steps == 1 { "step" } else { "steps" }, size_text(bytes))).type_size(TEXT_SM).color(theme::text_dim());
        let toggle = crate::ui::controls::action(if self.hist.trim_open { "close" } else { "trim…" }, Some(Message::History(HistoryMsg::ToggleTrim)));
        let mut col = column![
            space().height(4),
            caption("history"),
            row![container(summary).width(Length::Fill), toggle].spacing(6).align_y(Alignment::Center).padding([0, 10])
        ]
        .spacing(6);
        if self.hist.trim_open {
            let mut choices = Column::new().spacing(2);
            match &self.hist.survey {
                None => choices = choices.push(caption("measuring…")),
                Some(s) => {
                    for (i, (keep, freed)) in s.choices.iter().enumerate() {
                        let armed = self.hist.armed == Some(i);
                        let what = if armed { format!("trim now? frees {}", size_text(freed.total())) } else { keep.label() };
                        let audio = if freed.audio_files > 0 { format!(" · {} audio files", freed.audio_files) } else { String::new() };
                        let line = column![
                            text(what).type_size(TEXT_SM).color(if armed { theme::accent() } else { theme::text() }),
                            text(format!("frees {}{audio} · {} left", size_text(freed.total()), freed.steps_left))
                                .type_size(theme::CAPTION)
                                .color(theme::text_faint())
                        ]
                        .spacing(2);
                        choices = choices.push(
                            button(line)
                                .padding([5, 10])
                                .width(Length::Fill)
                                .style(theme::menu_item(armed))
                                .on_press(Message::History(HistoryMsg::Trim(i))),
                        );
                    }
                }
            }
            // Where the audio goes is said as it is on this computer.
            let note = if crate::history::system_trash().is_some() {
                "trimming cannot be undone. the project as it is now always stays; audio nothing kept uses goes to the trash."
            } else {
                "trimming cannot be undone. the project as it is now always stays; audio nothing kept uses is set aside in the history's \"trimmed\" folder for 30 days."
            };
            col = col.push(choices).push(container(caption(note)).padding([0, 10]));
        }
        col.into()
    }
}
