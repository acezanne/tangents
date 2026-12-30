//! "Create to-do" from anywhere, with a capture of what it is about; and the ripples of a to-do
//! marked done.
//!
//! **Where.** Every right-click menu of the main window ends, under a hairline, with "create
//! to-do" ([`Tangents::with_todo`]); a right click that nothing took (the rail, the inspector,
//! the toolbar's empty band, an open panel) opens a small menu with only that. ⇧⌘T starts it
//! too. Not on the welcome screen (no project is open).
//!
//! **Picking.** The window is captured first, as it is (the menu closed, a frame or two later,
//! before any veil: see [`Phase::Arming`]), then pick mode: a crosshair over the whole window,
//! a faint veil, a one-line hint. A drag picks its rectangle (a thin glowing outline while
//! dragging); a click picks the element under the pointer: the smallest container of a sensible
//! size holding it, open panels first (`ui::guard::Finder`), else a box around the click. Esc
//! or a right click cancels. Nothing underneath gets input meanwhile (`ui::guard`); the
//! transport plays on.
//!
//! **Naming.** A popup shows the capture cut to the region, and a field: enter creates the
//! to-do in the open project (its text, the region as fractions of the window and the window's
//! size, where in the app it was, its capture as `todos/<id>.png`; see `model::jottings`) and
//! says so in a brief toast; esc or an empty enter cancels, and nothing is written.
//!
//! **Ripples.** A to-do marked done (not undone, not deleted) sends rings across the window from
//! its checkbox (see `ui::ripples`): a grander set when it was the last open one. At most
//! [`MAX_SETS`] spread at once. Off unless the prefs file says `ripples` (no setting). The panel's "show" of a
//! to-do's capture closes the panel and outlines its region for a moment.

use crate::ui::theme::{Ruled as _, Typeset as _};
use super::{Message, Tangents};
use crate::model::capture::{self, Pixels, Rect};
use crate::model::jottings::{self, Region, Todo};
use crate::ui::guard::{Finder, Mode, PickEvent};
use crate::ui::ripples::{self, MAX_SETS};
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use iced::widget::{Stack, canvas, column, container, row, space, text, text_input};
use iced::{Alignment, Element, Length, Padding, Point, Rectangle, Size, Task, window};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The to-do field's id (focused when the popup opens).
pub const FIELD_ID: &str = "todo-pick-field";
/// The popup's capture: fitted into this (points).
pub const SHOT_MAX: (f32, f32) = (280.0, 180.0);
/// A thumbnail chip in the to-do list, and the preview it opens (points).
pub const CHIP: (f32, f32) = (30.0, 18.0);
pub const PREVIEW_MAX: (f32, f32) = (360.0, 240.0);
/// A kept thumbnail's longest side (pixels; enough for the preview at scale 2).
const THUMB_PX: u32 = 720;
/// Frames drawn after the menu closed before the window is captured.
const ARM_FRAMES: u8 = 2;
/// Without a capture by then, picking goes on without one.
const ARM_TIMEOUT: Duration = Duration::from_millis(1500);
/// The least width of a menu with the entry (its words and key fit).
const MENU_MIN_W: f32 = 150.0;
/// The hint while picking.
pub const HINT: &str = "drag an area or click an element · esc cancels";

#[derive(Debug, Clone)]
pub enum TodoMsg {
    /// "Create to-do" (a menu's entry or ⇧⌘T): pick mode, after the capture.
    Start,
    /// A right click nothing took, here: the small menu.
    Menu(Point),
    Pick(PickEvent),
    /// The element a click at this point found (none: a box around it).
    Found(Point, Option<Rectangle>),
    /// The window's pixels.
    Shot(window::Screenshot),
    Input(String),
    Create,
    Cancel,
    /// Where a to-do's checkbox was pressed (the ripples start there).
    Spot(Point),
    /// A to-do's capture: its preview (hovered, or pinned by a click), and let go.
    Peek(u64, bool),
    Unpeek(u64),
    /// Its region shown in the app.
    Show(u64),
}

/// Where creating a to-do is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Waiting for the window to be drawn without the menu, then for its pixels.
    Arming {
        frames: u8,
        since: Instant,
        asked: bool,
    },
    Picking,
    /// A click's element being looked up.
    Finding,
    Naming,
}

/// One set of ripples: where, since when, grand or not.
#[derive(Debug, Clone, Copy)]
pub struct RippleSet {
    pub at: Point,
    pub start: Instant,
    pub grand: bool,
}

#[derive(Default)]
pub struct TodoPick {
    pub phase: Option<Phase>,
    /// The window's pixels and their scale.
    pub window: Option<(Pixels, f32)>,
    /// The picked region (window points) and its pixels.
    pub region: Option<Rect>,
    pub crop: Option<Pixels>,
    /// The scale the capture was taken at (pixels a point).
    pub scale: f32,
    pub text: String,
    /// Where in the app it was started ("canvas · project panel").
    pub context: Option<String>,
    pub sets: Vec<RippleSet>,
    /// A to-do's region outlined, since.
    pub flash: Option<(Rectangle, Instant)>,
    /// The look: every set held at this age (seconds).
    pub freeze: Option<f32>,
    /// Where a to-do's checkbox was last pressed.
    pub spot: Option<Point>,
    /// Captures read from the project's folder (by path), small.
    pub thumbs: HashMap<String, Pixels>,
    /// A to-do's preview: its id, pinned or hovered.
    pub peek: Option<(u64, bool)>,
    /// The completion sound's runs playing (see `chime`).
    pub chimes: Vec<super::chime::Chime>,
}

impl std::fmt::Debug for TodoPick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TodoPick").field("phase", &self.phase).field("region", &self.region).field("sets", &self.sets.len()).finish_non_exhaustive()
    }
}

/// A window's screenshot as pixels and its scale.
pub fn pixels_of(s: &window::Screenshot) -> (Pixels, f32) {
    (Pixels { w: s.size.width, h: s.size.height, rgba: std::sync::Arc::new(s.rgba.to_vec()) }, s.scale_factor)
}

fn todo(m: TodoMsg) -> Message {
    Message::Todo(m)
}

impl Tangents {
    /// Whether "create to-do" is offered: a project is open (not the welcome screen).
    pub(super) fn todo_offered(&self) -> bool {
        self.gallery.welcome.is_none()
    }

    /// The clock the ripples and the outline run on (the ticks', so a test's virtual clock).
    fn todo_now(&self) -> Instant {
        self.last_tick.unwrap_or_else(Instant::now).max(Instant::now())
    }

    pub(super) fn todo_msg(&mut self, m: TodoMsg) -> Task<Message> {
        match m {
            TodoMsg::Start => self.todo_start(),
            TodoMsg::Menu(at) => {
                if self.todo_offered() && self.todo.phase.is_none() && self.ctx.picking.is_none() {
                    self.close_menus();
                    self.ctx.menu = Some(super::context::CtxMenu { at, kind: super::context::MenuKind::Todo });
                }
            }
            TodoMsg::Pick(e) => return self.todo_pick(e),
            TodoMsg::Found(at, r) => {
                if self.todo.phase == Some(Phase::Finding) {
                    let win = self.todo_window();
                    let rect = r.map_or_else(|| capture::click_box((at.x, at.y), win), |r| (r.x, r.y, r.width, r.height));
                    return self.todo_naming(rect);
                }
            }
            TodoMsg::Shot(s) => {
                if matches!(self.todo.phase, Some(Phase::Arming { .. })) {
                    self.todo.window = Some(pixels_of(&s));
                    self.todo.phase = Some(Phase::Picking);
                }
            }
            TodoMsg::Input(s) => self.todo.text = s,
            TodoMsg::Create => self.todo_create(),
            TodoMsg::Cancel => self.todo_reset(),
            TodoMsg::Spot(p) => self.todo.spot = Some(p),
            TodoMsg::Peek(id, pin) => {
                if pin {
                    self.todo.peek = if self.todo.peek == Some((id, true)) { None } else { Some((id, true)) };
                } else if !self.todo.peek.is_some_and(|p| p.1) {
                    self.todo.peek = Some((id, false));
                }
            }
            // A press away from the preview (`u64::MAX`) lets a kept one go too.
            TodoMsg::Unpeek(id) => {
                if self.todo.peek == Some((id, false)) || id == u64::MAX {
                    self.todo.peek = None;
                }
            }
            TodoMsg::Show(id) => self.todo_show(id),
        }
        Task::none()
    }

    /// Every right-click menu closed (and a modulation pick mode ended).
    fn close_menus(&mut self) {
        self.ctx.menu = None;
        self.ctx.picking = None;
        self.ctx.axes.clear();
        self.movement.menu = None;
        self.kits.menu = None;
        if matches!(self.view.popup, Some(crate::state::Popup::PartMenu(_) | crate::state::Popup::ScratchMenu(_))) {
            self.view.popup = None;
        }
    }

    fn todo_start(&mut self) {
        if !self.todo_offered() || self.todo.phase.is_some() {
            return;
        }
        self.close_menus();
        self.todo_reset();
        self.todo.context = Some(self.todo_context());
        self.todo.phase = Some(Phase::Arming { frames: 0, since: Instant::now(), asked: false });
    }

    /// Back to rest: nothing picked, nothing kept.
    fn todo_reset(&mut self) {
        let t = &mut self.todo;
        t.phase = None;
        t.window = None;
        t.region = None;
        t.crop = None;
        t.text.clear();
        t.context = None;
    }

    /// The window's size in points.
    fn todo_window(&self) -> (f32, f32) {
        let w = if self.view.window_w > 0.0 { self.view.window_w } else { 1440.0 };
        let h = if self.view.window_h > 0.0 { self.view.window_h } else { 900.0 };
        (w, h)
    }

    /// Where in the app this is: the editor, and the panel open.
    fn todo_context(&self) -> String {
        use crate::state::Popup;
        let mut parts = vec![match self.view.editor {
            crate::state::Editor::Canvas => "canvas",
            _ => "piano roll",
        }];
        if self.sess.page.is_some() {
            parts.push("session page");
        }
        match self.view.popup {
            Some(Popup::Projects) => parts.push("project panel"),
            Some(Popup::Settings) => parts.push("settings"),
            Some(Popup::Export) => parts.push("export"),
            _ => {}
        }
        if self.movement.panel.is_some() {
            parts.push("movement panel");
        }
        parts.join(" · ")
    }

    fn todo_pick(&mut self, e: PickEvent) -> Task<Message> {
        if e == PickEvent::Cancel {
            self.todo_reset();
            return Task::none();
        }
        if self.todo.phase != Some(Phase::Picking) {
            return Task::none();
        }
        match e {
            PickEvent::Area(r) => {
                let win = self.todo_window();
                self.todo_naming(capture::drag_rect((r.x, r.y), (r.x + r.width, r.y + r.height), win))
            }
            PickEvent::Click(p) => {
                self.todo.phase = Some(Phase::Finding);
                let (w, h) = self.todo_window();
                iced::advanced::widget::operate(Finder::new(p, Size::new(w, h))).map(move |r| todo(TodoMsg::Found(p, r)))
            }
            PickEvent::Cancel => Task::none(),
        }
    }

    /// Region `r` picked: cut out of the capture, the popup open, its field focused.
    fn todo_naming(&mut self, r: Rect) -> Task<Message> {
        let win = self.todo_window();
        let r = capture::at_least(r, win);
        self.todo.region = Some(r);
        self.todo.crop = self.todo.window.as_ref().and_then(|(img, scale)| capture::crop(img, r, *scale));
        self.todo.scale = self.todo.window.as_ref().map_or(1.0, |w| w.1);
        // The whole window's pixels are not needed any more.
        self.todo.window = None;
        self.todo.phase = Some(Phase::Naming);
        super::keys::focus_in(super::keys::MAIN_ROOT, FIELD_ID)
    }

    /// Enter: the to-do made (empty: cancelled).
    fn todo_create(&mut self) {
        if self.todo.phase != Some(Phase::Naming) {
            return;
        }
        let text = self.todo.text.trim().to_string();
        if text.is_empty() {
            self.todo_reset();
            return;
        }
        let now = crate::model::project::now();
        let (ww, wh) = self.todo_window();
        let region = self.todo.region.map(|r| Region::of(r, ww, wh));
        let context = self.todo.context.clone();
        let mut id = None;
        self.projects.edit_jottings(|m| id = jottings::add_todo(&mut m.todos, &text, now));
        let Some(id) = id else { return self.todo_reset() };
        // The capture, kept in the project's folder (none without one, or without a store).
        let mut shot = None;
        if let (Some(crop), Some(store)) = (self.todo.crop.clone(), self.projects.store.clone()) {
            let rel = jottings::shot_path(id);
            let kept = capture::shrink(&crop, capture::KEEP_MAX);
            match capture::write_png(&kept, &store.dir(&self.projects.meta.id).join(&rel)) {
                Ok(()) => {
                    self.todo.thumbs.insert(self.shot_key(&rel), capture::shrink(&kept, THUMB_PX));
                    shot = Some(rel);
                }
                Err(e) => self.report(Err(format!("the capture could not be kept: {e}"))),
            }
        }
        self.projects.edit_jottings(|m| {
            if let Some(t) = m.todos.iter_mut().find(|t| t.id == id) {
                t.region = region;
                t.shot = shot;
                t.context = context;
            }
        });
        self.todo_reset();
        self.status = Some(("to-do added".into(), Instant::now()));
    }

    /// The thumbnails' key for a capture path of the open project.
    fn shot_key(&self, rel: &str) -> String {
        format!("{}/{rel}", self.projects.meta.id)
    }

    /// The open project's captures read (those not read yet), small (the panel opened).
    pub(super) fn todo_load_thumbs(&mut self) {
        let Some(store) = self.projects.store.clone() else { return };
        let dir = store.dir(&self.projects.meta.id);
        let shots: Vec<String> = self.projects.meta.todos.iter().filter_map(|t| t.shot.clone()).filter(|s| jottings::shot_path_ok(s)).collect();
        for rel in shots {
            let key = self.shot_key(&rel);
            if self.todo.thumbs.contains_key(&key) {
                continue;
            }
            if let Ok(img) = capture::read_png(&dir.join(&rel)) {
                self.todo.thumbs.insert(key, capture::shrink(&img, THUMB_PX));
            }
        }
    }

    /// A to-do's capture, if read.
    pub(super) fn todo_thumb(&self, t: &Todo) -> Option<&Pixels> {
        t.shot.as_deref().and_then(|s| self.todo.thumbs.get(&self.shot_key(s)))
    }

    /// The captures of the to-dos `before` had and the project's list no longer has, removed
    /// from its folder.
    pub(super) fn todo_files_gone(&mut self, before: &[Todo]) {
        let gone = jottings::shots_gone(before, &self.projects.meta.todos);
        let Some(store) = self.projects.store.clone() else { return };
        let dir = store.dir(&self.projects.meta.id);
        for rel in gone {
            if jottings::shot_path_ok(&rel) {
                let _ = std::fs::remove_file(dir.join(&rel));
            }
            let key = self.shot_key(&rel);
            self.todo.thumbs.remove(&key);
        }
        let _ = std::fs::remove_dir(dir.join(jottings::SHOTS_DIR));
    }

    /// "Show": the panel closes and the to-do's region is outlined for a moment.
    fn todo_show(&mut self, id: u64) {
        let Some(r) = self.projects.meta.todos.iter().find(|t| t.id == id).and_then(|t| t.region) else { return };
        let (w, h) = self.todo_window();
        let (x, y, rw, rh) = r.in_window(w, h);
        self.view.popup = None;
        self.todo.peek = None;
        self.todo.flash = Some((Rectangle::new(Point::new(x, y), Size::new(rw, rh)), self.todo_now()));
    }

    /// A to-do was marked done: where the prefs have them on (off, with no setting), ripples from its checkbox (grander when no open one is left).
    pub(super) fn todo_done_ripples(&mut self) {
        let grand = !self.projects.meta.todos.iter().any(|t| !t.done);
        self.chime_start(grand);
        if !self.look.prefs.ripples {
            self.todo.spot = None;
            return;
        }
        let (w, h) = self.todo_window();
        let at = self.todo.spot.take().unwrap_or(Point::new(w / 2.0, h / 2.0));
        if self.todo.sets.len() >= MAX_SETS {
            self.todo.sets.remove(0);
        }
        self.todo.sets.push(RippleSet { at, start: self.todo_now(), grand });
    }

    /// Upkeep: the capture asked for once the window has been drawn without the menu; spent
    /// ripples and the outline let go.
    pub(super) fn todo_tick(&mut self, now: Instant) -> Task<Message> {
        self.chime_tick(now);
        if self.todo.freeze.is_none() {
            self.todo.sets.retain(|s| now.saturating_duration_since(s.start).as_secs_f32() < ripples::set_life(s.grand));
        }
        if self.todo.flash.is_some_and(|(_, t)| now.saturating_duration_since(t).as_secs_f32() >= ripples::FLASH) {
            self.todo.flash = None;
        }
        let Some(Phase::Arming { frames, since, asked }) = self.todo.phase else { return Task::none() };
        if Instant::now().saturating_duration_since(since) > ARM_TIMEOUT {
            self.todo.phase = Some(Phase::Picking);
            return Task::none();
        }
        if asked {
            return Task::none();
        }
        let frames = frames + 1;
        let ask = frames >= ARM_FRAMES;
        self.todo.phase = Some(Phase::Arming { frames, since, asked: ask });
        if ask { self.main_window_task(window::screenshot).map(|s| todo(TodoMsg::Shot(s))) } else { Task::none() }
    }

    /// What wants frames: waiting for the capture, ripples spreading, an outline showing.
    pub(crate) fn todo_frames(&self) -> [(&'static str, bool); 4] {
        let now = self.last_tick.unwrap_or_else(Instant::now);
        let live = self.todo.freeze.is_none()
            && self.todo.sets.iter().any(|s| now.saturating_duration_since(s.start).as_secs_f32() < ripples::set_life(s.grand));
        let flash = self.todo.flash.is_some_and(|(_, t)| now.saturating_duration_since(t).as_secs_f32() < ripples::FLASH);
        [
            ("to-do capture", matches!(self.todo.phase, Some(Phase::Arming { asked: false, .. }))),
            ("ripples", live),
            ("to-do outline", flash),
            ("completion sound", self.chime_live()),
        ]
    }

    /// The guard's mode (see `ui::guard`).
    pub(super) fn todo_mode(&self) -> Mode {
        match self.todo.phase {
            None => Mode::Off,
            Some(Phase::Naming) => Mode::Modal,
            Some(_) => Mode::Pick,
        }
    }

    /// The ripples and the outline as they are now.
    pub(crate) fn halo(&self) -> ripples::Halo {
        let now = self.last_tick.unwrap_or_else(Instant::now);
        let age = |t: Instant| self.todo.freeze.unwrap_or_else(|| now.saturating_duration_since(t).as_secs_f32());
        let sets = self
            .todo
            .sets
            .iter()
            .map(|s| ripples::Set { at: s.at, age: age(s.start), grand: s.grand })
            .filter(|s| s.age < ripples::set_life(s.grand))
            .collect();
        let glow = crate::ui::glow::at(self.look.prefs.glow).map(|g| g.inner);
        let flash = self.todo.flash.map(|(r, t)| (r, now.saturating_duration_since(t).as_secs_f32())).filter(|(_, a)| *a < ripples::FLASH);
        ripples::Halo { sets, hues: ripples::hues(glow), flash }
    }

    /// The window's top layer (see `ui::guard`): the ripples and the outline; in pick mode the
    /// veil and the hint; naming, the popup. Always the same four layers.
    pub(super) fn todo_top(&self) -> (Element<'_, Message>, bool) {
        let halo = self.halo();
        let live = !halo.is_empty();
        let picking = matches!(self.todo.phase, Some(Phase::Picking | Phase::Finding | Phase::Naming));
        let veil: Element<'_, Message> = if picking {
            container(space())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_| container::Style {
                    background: Some(iced::Background::Color(theme::fade(theme::background(), if theme::is_dark() { 0.42 } else { 0.5 }))),
                    ..container::Style::default()
                })
                .into()
        } else {
            space().into()
        };
        let hint: Element<'_, Message> = if matches!(self.todo.phase, Some(Phase::Picking | Phase::Finding)) {
            let words = container(text(HINT).type_size(TEXT_SM).color(theme::text())).padding([8, 16]).style(theme::popover);
            container(words).center_x(Length::Fill).padding(Padding { top: theme::TOOLBAR_TOP + theme::TOOLBAR_H + 14.0, ..Padding::ZERO }).into()
        } else {
            space().into()
        };
        let popup: Element<'_, Message> = if self.todo.phase == Some(Phase::Naming) { self.todo_popup() } else { space().into() };
        let layers = Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(canvas(halo).width(Length::Fill).height(Length::Fill))
            .push(veil)
            .push(hint)
            .push(popup);
        (layers.into(), live)
    }

    /// The popup: the capture, and beside it the field with its quiet hints.
    fn todo_popup(&self) -> Element<'_, Message> {
        let shot: Element<'_, Message> = match &self.todo.crop {
            Some(img) => {
                let (w, h) = capture::shown(img, self.todo.scale, SHOT_MAX.0, SHOT_MAX.1);
                crate::ui::shot_view::shot_view(img.clone(), w.max(1.0).round(), h.max(1.0).round())
            }
            None => container(text("no capture").type_size(CAPTION).color(theme::text_faint())).center(Length::Fixed(120.0)).height(80).into(),
        };
        let field = text_input("what is to do here?", &self.todo.text)
            .id(FIELD_ID)
            .on_input(|s| todo(TodoMsg::Input(s)))
            .on_submit(todo(TodoMsg::Create))
            .ruled(TEXT_SM, [6.0, 10.0])
            .width(260);
        let words = column![
            text("new to-do").type_size(CAPTION).color(theme::text_faint()),
            field,
            text("enter creates · esc cancels").type_size(CAPTION).color(theme::text_faint()),
        ]
        .spacing(8);
        let body = row![shot, words].spacing(16).align_y(Alignment::Center);
        let panel = crate::ui::menu::panel(container(body).padding(4));
        container(panel).center(Length::Fill).into()
    }

    /// A to-do's capture as a small chip (none without one): hovering it shows the capture
    /// larger, a click keeps it shown, with "show" (its region in the app).
    pub(super) fn todo_chip<'a>(&'a self, t: &'a Todo) -> Element<'a, Message> {
        let Some(img) = self.todo_thumb(t) else { return space().width(0).into() };
        let (w, h) = capture::fit(img.w as f32, img.h as f32, CHIP.0, CHIP.1);
        let thumb = crate::ui::shot_view::shot_view(img.clone(), w.max(4.0).round(), h.max(4.0).round());
        let pinned = self.todo.peek == Some((t.id, true));
        let b = iced::widget::button(container(thumb).center_x(CHIP.0).center_y(CHIP.1))
            .padding(0)
            .style(theme::icon_button(pinned))
            .on_press(todo(TodoMsg::Peek(t.id, true)));
        let b = iced::widget::mouse_area(b).on_enter(todo(TodoMsg::Peek(t.id, false))).on_exit(todo(TodoMsg::Unpeek(t.id)));
        let open = self.todo.peek.is_some_and(|p| p.0 == t.id);
        let panel = open.then(|| {
            let (pw, ph) = capture::fit(img.w as f32 / 2.0, img.h as f32 / 2.0, PREVIEW_MAX.0, PREVIEW_MAX.1);
            let big = crate::ui::shot_view::shot_view(img.clone(), pw.max(4.0).round(), ph.max(4.0).round());
            let words = t.context.clone().unwrap_or_default();
            let show = t.region.is_some().then(|| todo(TodoMsg::Show(t.id)));
            let foot =
                row![text(words).type_size(CAPTION).color(theme::text_faint()), space().width(Length::Fill), crate::ui::controls::action("show", show)]
                    .spacing(8)
                    .align_y(Alignment::Center);
            crate::ui::menu::panel(column![big, foot].spacing(8).width(pw.max(160.0)))
        });
        crate::ui::popover::anchored(b, panel, crate::ui::popover::Align::End, todo(TodoMsg::Unpeek(u64::MAX))).into()
    }

    /// A menu's panel with "create to-do" last, under a hairline (when one may be made).
    pub(super) fn with_todo<'a>(&self, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        if !self.todo_offered() {
            return crate::ui::menu::panel(body);
        }
        // Shrink across, set after the pushes: the hairline and the entry (both filling) then take
        // the body's width, not the window's (a column takes a filling child's fill otherwise).
        let col = column![body.into(), super::context::hairline(), todo_entry(), space().width(MENU_MIN_W).height(0)].spacing(4).width(Length::Shrink);
        crate::ui::menu::panel(col)
    }

    /// The menu with only "create to-do" (a right click nothing else took).
    pub(super) fn todo_menu(&self) -> Element<'_, Message> {
        crate::ui::menu::panel(container(todo_entry()).width(MENU_MIN_W))
    }
}

/// The look's steps (see `look`): `todo-start` ("create to-do": the capture, pick mode),
/// `todo-ripple:<x>,<y>[:grand]` (a set of ripples from there), `todo-freeze:<seconds>` (every
/// set held at that age, for a picture). None: not one of these.
pub(crate) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    if name == "todo-start" {
        let _ = app.update(todo(TodoMsg::Start));
        return Some(app.todo.phase.is_some());
    }
    if let Some(v) = name.strip_prefix("todo-ripple:") {
        let (at, grand) = v.strip_suffix(":grand").map_or((v, false), |a| (a, true));
        let mut xy = at.split(',').map(|n| n.trim().parse::<f32>());
        let (Some(Ok(x)), Some(Ok(y))) = (xy.next(), xy.next()) else { return Some(false) };
        let start = app.todo_now();
        app.todo.sets.push(RippleSet { at: Point::new(x, y), start, grand });
        return Some(true);
    }
    if let Some(v) = name.strip_prefix("todo-chime") {
        app.chime_start(v == ":grand");
        return Some(app.chime_live());
    }
    if let Some(v) = name.strip_prefix("todo-freeze:") {
        let Ok(age) = v.parse::<f32>() else { return Some(false) };
        app.todo.freeze = Some(age);
        return Some(true);
    }
    None
}

/// The menu entry.
pub fn todo_entry<'a>() -> Element<'a, Message> {
    let words = row![
        text("create to-do").type_size(TEXT_SM).color(theme::text()),
        space().width(Length::Fill),
        text("⇧⌘t").type_size(CAPTION).color(theme::text_faint())
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    iced::widget::button(words).padding([5, 10]).width(Length::Fill).style(theme::menu_item(false)).on_press(todo(TodoMsg::Start)).into()
}

#[cfg(test)]
mod tests;
