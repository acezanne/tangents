//! The quick tool switch: the canvas' tools changed without going to the rail, from wherever
//! the pointer is over the editors (the canvas, the lanes and grids under it, the empty space
//! around them). Two ways in, one switch:
//!
//! - **The mouse chord**: hold the left button, then press the right one. A quick right click
//!   ([`QUICK`], the pointer still) toggles between the select tool and the last other tool
//!   (the brush at first). Held, a small strip of the tools appears around the pointer, the
//!   tool now under it and lit; moving left or right lights the next tools (one per
//!   [`CELL`], held at the ends); letting the right button go takes the lit one. Letting the
//!   left button go first takes it too.
//! - **The key** ([`KEY`], held): the same from the keyboard, for a trackpad or a one-button
//!   mouse: a tap toggles; held, the strip appears at the pointer, the pointer moves the light,
//!   letting the key go takes it. Never while a text field has focus, nor under a dialog or a
//!   menu.
//!
//! Escape while the strip is up puts it away, the tool unchanged.
//!
//! **The left press's own gesture is called off.** A left press on the editors has always
//! begun something (a stroke, a line, a marquee, a note, a handle's drag, a cut …). The chord's
//! right press calls it off: every editor's drag dropped without its release, the document
//! taken back to what it was at the press (the engine's steps made since undone and forgotten:
//! no undo step, no redo step), the selections as they were, a held audition let go; and until
//! the left button comes up, what the editors make of the input is dropped (see
//! `ui::context_area`), so the release does nothing. Zoom and height handles end where they are
//! (they change the view, never the document).
//!
//! **The strip.** The tools in the rail's order, the current one under the pointer. By a window
//! edge the strip slides in to stay whole; the light still starts on the current tool and steps
//! by [`CELL`] from where the gesture began, so there it is offset from the pointer by the slide.
//! A tool not offered where the pointer is shows dim and is stepped over. On the wave tool its
//! kinds pop out in a second strip above (below, where there is no room above), the last kind
//! used under the pointer: moving onto it picks a kind (left and right), back onto the tools
//! goes on picking tools; letting go there takes the wave tool with that kind, on the wave tool
//! itself with the kind it had.

use super::{Message, Tangents};
use crate::model::autoauto::Region;
use crate::model::notes::NoteKey;
use crate::model::shapes::Anchor;
use crate::model::wave::WaveKind;
use crate::state::{CANVAS_TOOLS, CanvasTool, Editor};
use crate::ui::context_area::ChordEvent;
use crate::ui::icons::icon;
use crate::ui::theme;
use iced::keyboard::{self, Key};
use iced::widget::{Row, container, pin, space, stack};
use iced::{Border, Element, Length, Point, Size};
use soundcraft_engine::model::Session;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// A right click (a key tap) shorter than this, the pointer still, toggles; held longer, the
/// strip shows.
pub const QUICK: Duration = Duration::from_millis(200);
/// How far the pointer may move and still be still (points).
pub const STILL: f32 = 6.0;
/// A tool's cell in the strip, and the pointer's step from one tool to the next.
pub const CELL: f32 = 30.0;
/// The strip's padding round its cells.
pub const PAD: f32 = 4.0;
/// The least room between the strip and the window's edge.
pub const EDGE: f32 = 8.0;
/// Between the tools' strip and the wave kinds'.
pub const SUB_GAP: f32 = 6.0;
/// The key, held: plain q (by its Latin letter, as the tools' keys are; no cmd, ctrl or alt).
pub const KEY: char = 'q';
/// The rail's tools say how (their tips' second line).
pub const TIP: &str = "quick switch: hold left, click right (select / last tool; hold: pick) · or q";
/// The strips' container ids (tests find them on the window).
pub const STRIP_ID: &str = "tangents-quick-strip";
pub const SUB_ID: &str = "tangents-quick-kinds";

/// A loop pick kept at a press: the region, where a body drag began, whether it changed, the
/// window held (the events lane's).
pub(super) type Pick = (Option<Region>, Option<Region>, bool, Option<(f64, f64)>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum QuickMsg {
    Area(ChordEvent),
    /// The key's press, once it is clear that no text field has focus.
    KeyGo(Point),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Mouse,
    Key,
}

/// A strip of `n` cells: its top-left corner (window points), the cell the gesture began on and
/// where the pointer was then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub left: f32,
    pub top: f32,
    pub n: usize,
    pub start: usize,
    pub x0: f32,
}

impl Strip {
    pub fn width(n: usize) -> f32 {
        n as f32 * CELL + 2.0 * PAD
    }

    pub const fn height() -> f32 {
        CELL + 2.0 * PAD
    }

    /// The strip with cell `start` centred on `at`, slid in to stay whole in `window`.
    pub fn place(at: Point, start: usize, n: usize, window: Size) -> Strip {
        let (w, h) = (Self::width(n), Self::height());
        let ideal = at.x - PAD - (start as f32 + 0.5) * CELL;
        let left = ideal.min(window.width - EDGE - w).max(EDGE);
        let top = (at.y - h / 2.0).min(window.height - EDGE - h).max(EDGE);
        Strip { left, top, n, start, x0: at.x }
    }

    /// The cell the pointer at `x` picks: one per [`CELL`] from where it began, held at the ends.
    pub fn slot(&self, x: f32) -> usize {
        let steps = ((x - self.x0) / CELL).round();
        let last = self.n.saturating_sub(1) as f32;
        (self.start as f32 + steps).clamp(0.0, last) as usize
    }

    /// The bottom edge.
    pub fn bottom(&self) -> f32 {
        self.top + Self::height()
    }
}

/// The offered cell for `slot`: itself, else the next offered one on the way the pointer went
/// (from `from`), else the nearest the other way, else `from`.
pub fn nearest(avail: &[bool], slot: usize, from: usize) -> usize {
    let ok = |c: usize| avail.get(c).copied().unwrap_or(false);
    if ok(slot) {
        return slot;
    }
    let right = slot > from;
    let onward = (1..avail.len()).filter_map(|d| if right { slot.checked_add(d) } else { slot.checked_sub(d) });
    let back = (1..avail.len()).filter_map(|d| if right { slot.checked_sub(d) } else { slot.checked_add(d) });
    onward.chain(back).find(|c| ok(*c)).unwrap_or(from)
}

/// The wave kinds' strip: where, above the tools (or below), and the pointer on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sub {
    pub strip: Strip,
    pub above: bool,
    pub inside: bool,
    pub kind: usize,
}

/// The switch under way.
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    pub by: Trigger,
    since: Instant,
    origin: Point,
    moved: bool,
    /// The strip, once it shows.
    pub strip: Option<Strip>,
    /// The tool lit (an index of `CANVAS_TOOLS`).
    pub pick: usize,
    pub sub: Option<Sub>,
}

/// What a left press over the editors found (taken back to if the chord follows).
pub(super) struct Before {
    doc: Arc<Session>,
    top: Option<u64>,
    curve: Option<Vec<Anchor>>,
    shape_sel: Vec<usize>,
    anchor_sel: Option<usize>,
    selection: Vec<NoteKey>,
    drum_sel: Vec<(usize, i64)>,
    lane_selection: Vec<i64>,
    events: Pick,
    take: Option<Pick>,
    rec: Option<Pick>,
}

pub struct QuickTool {
    pub phase: Option<Phase>,
    /// After a chord, until the left button comes up: the editors' input is dropped.
    pub swallow: bool,
    pub(super) before: Option<Before>,
    /// The tool the toggle goes back to from select (the brush at first).
    pub last: CanvasTool,
    /// Tests: the clock.
    pub fake_now: Option<Instant>,
}

impl Default for QuickTool {
    fn default() -> Self {
        QuickTool { phase: None, swallow: false, before: None, last: CanvasTool::Brush, fake_now: None }
    }
}

impl QuickTool {
    /// Waiting to tell a click from a hold (a tick is wanted).
    pub fn waiting(&self) -> bool {
        self.phase.as_ref().is_some_and(|p| p.strip.is_none())
    }
}

/// Whether `e` is the switch's key: plain q, by its Latin letter (a press: no cmd, ctrl, alt).
pub fn is_key(e: &keyboard::Event) -> bool {
    let (key, physical, plain) = match e {
        keyboard::Event::KeyPressed { key, physical_key, modifiers, .. } => {
            (key, physical_key, !modifiers.command() && !modifiers.control() && !modifiers.alt())
        }
        keyboard::Event::KeyReleased { key, physical_key, .. } => (key, physical_key, true),
        keyboard::Event::ModifiersChanged(_) => return false,
    };
    plain && matches!(key, Key::Character(_)) && key.to_latin(*physical).map(|c| c.to_ascii_lowercase()) == Some(KEY)
}

fn wave_index() -> usize {
    CANVAS_TOOLS.iter().position(|t| t.0 == CanvasTool::Wave).unwrap_or(0)
}

impl Tangents {
    fn quick_now(&self) -> Instant {
        self.qt.fake_now.unwrap_or_else(Instant::now)
    }

    /// Which of the rail's tools are offered on the canvas (all of them: the canvas is the main
    /// screen's one editor; the curve editors elsewhere offer fewer, see `CanvasTool::draws`).
    fn quick_avail(&self) -> Vec<bool> {
        CANVAS_TOOLS.iter().map(|_| self.view.editor == Editor::Canvas).collect()
    }

    /// A dialog, a menu or a popover of the main screen is open.
    fn quick_dialog(&self) -> bool {
        self.midi_drop.dialog.is_some()
            || self.credits.open
            || self.panels.dialog_open()
            || self.bring.dialog.is_some()
            || self.kits.editor.is_some()
            || self.todo.phase.is_some()
            || self.ctx.menu.is_some()
            || self.ctx.picking.is_some()
            || self.view.popup.is_some()
    }

    /// A control off the editors is held (a knob, a fader, a slider, a pad, a scrollbar).
    fn quick_chrome_held(&self) -> bool {
        self.knob.is_some()
            || self.fader.is_some()
            || self.stretching.is_some()
            || self.xy.is_some()
            || self.pad_drag.is_some()
            || self.lift_hold.is_some()
            || self.tempo_key.is_some()
            || self.view.thumb_grab.is_some()
            || self.mx.held()
            || self.perf.held()
    }

    /// Whether the switch may begin now (the editors on screen, nothing over them).
    pub(super) fn quick_ready(&self) -> bool {
        self.qt.phase.is_none()
            && self.screen() == super::nav::Screen::Main
            && self.view.editor == Editor::Canvas
            && self.tools_shown()
            && !self.sliding()
            && !self.quick_dialog()
            && !self.quick_chrome_held()
    }

    /// The area's part of the switch, built with the view.
    pub(super) fn quick_chord(&self) -> crate::ui::context_area::Chord<'static, Message> {
        crate::ui::context_area::Chord {
            on: Box::new(|e| Message::Quick(QuickMsg::Area(e))),
            ready: self.quick_ready(),
            live: self.qt.phase.is_some(),
            swallow: self.qt.swallow,
            key: is_key,
        }
    }

    pub(super) fn quick_msg(&mut self, m: QuickMsg) -> iced::Task<Message> {
        match m {
            QuickMsg::Area(ChordEvent::LeftDown) => {
                // A new press: whatever came before is over. The track headers keep their indent
                // until it is let go (it may hide the panel: see `view::header_indent`).
                self.view.indent_held = (self.header_indent() > 0.0).then(|| std::time::Instant::now() + Self::INDENT_HOLD);
                self.qt.swallow = false;
                self.qt.before = Some(self.quick_before());
            }
            QuickMsg::Area(ChordEvent::RightDown(at)) => {
                if self.quick_ready() {
                    self.quick_cancel_left();
                    self.qt.swallow = true;
                    self.quick_begin(Trigger::Mouse, at);
                }
            }
            QuickMsg::Area(ChordEvent::KeyDown(at)) => {
                if self.quick_key_ready() {
                    return super::keys::unless_typing_in(super::keys::SCREENS_ROOT, Message::Quick(QuickMsg::KeyGo(at)));
                }
            }
            QuickMsg::KeyGo(at) => {
                if self.quick_key_ready() {
                    self.quick_begin(Trigger::Key, at);
                }
            }
            QuickMsg::Area(ChordEvent::Move(at)) => self.quick_point(at),
            QuickMsg::Area(ChordEvent::RightUp) => {
                if self.qt.phase.as_ref().is_some_and(|p| p.by == Trigger::Mouse) {
                    self.quick_finish();
                }
            }
            QuickMsg::Area(ChordEvent::LeftUp) => {
                // A chevron's click is passed on now; a second press may still come for a double
                // click, on the same place.
                if self.view.indent_held.is_some() {
                    self.view.indent_held = Some(std::time::Instant::now() + Self::INDENT_AFTER);
                }
                self.qt.swallow = false;
                self.qt.before = None;
                if self.qt.phase.as_ref().is_some_and(|p| p.by == Trigger::Mouse) {
                    self.quick_finish();
                }
            }
        }
        iced::Task::none()
    }

    /// The key may begin the switch: not while it plays a note (see `computer_keys`); as the chord, and no button held, nothing dragged.
    fn quick_key_ready(&self) -> bool {
        !self.rolls_ui.keys.on && self.quick_ready() && !self.nav.held && !self.qt.swallow && !self.gesture_in_progress()
    }

    fn quick_begin(&mut self, by: Trigger, at: Point) {
        let start = CANVAS_TOOLS.iter().position(|t| t.0 == self.view.canvas_tool).unwrap_or(0);
        self.qt.phase = Some(Phase { by, since: self.quick_now(), origin: at, moved: false, strip: None, pick: start, sub: None });
    }

    /// The strip shows (held long enough, or the pointer moved).
    fn quick_open(&mut self) {
        let window = self.view.window_size();
        let wave = self.view.wave_kind;
        let Some(p) = self.qt.phase.as_mut() else { return };
        if p.strip.is_some() {
            return;
        }
        let s = Strip::place(p.origin, p.pick, CANVAS_TOOLS.len(), window);
        p.strip = Some(s);
        if p.pick == wave_index() {
            p.sub = Some(sub_at(&s, p.origin.x, wave, window));
        }
    }

    /// Every tick: held long enough, the strip shows.
    pub(super) fn quick_tick(&mut self) {
        let now = self.quick_now();
        if self.qt.phase.as_ref().is_some_and(|p| p.strip.is_none() && now.saturating_duration_since(p.since) >= QUICK) {
            self.quick_open();
        }
    }

    /// The pointer at `at` while the switch is under way.
    fn quick_point(&mut self, at: Point) {
        let Some(p) = self.qt.phase.as_mut() else { return };
        if p.origin.distance(at) > STILL {
            p.moved = true;
        }
        if p.strip.is_none() {
            if !p.moved {
                return;
            }
            self.quick_open();
        }
        let avail = self.quick_avail();
        let window = self.view.window_size();
        let wave = self.view.wave_kind;
        let Some(p) = self.qt.phase.as_mut() else { return };
        let Some(s) = p.strip else { return };
        if let Some(sub) = p.sub.as_mut() {
            let onto = if sub.above { at.y < s.top } else { at.y > s.bottom() };
            sub.inside = onto;
            if onto {
                sub.kind = sub.strip.slot(at.x);
                return;
            }
        }
        p.pick = nearest(&avail, s.slot(at.x), p.pick);
        if p.pick != wave_index() {
            p.sub = None;
        } else if p.sub.is_none() {
            p.sub = Some(sub_at(&s, at.x, wave, window));
        }
    }

    /// The switch let go: a quick still click toggles; the strip's lit tool is taken.
    fn quick_finish(&mut self) {
        let Some(p) = self.qt.phase.take() else { return };
        let Some(_) = p.strip else {
            if !p.moved && self.quick_now().saturating_duration_since(p.since) < QUICK {
                self.quick_toggle();
            }
            return;
        };
        match p.sub.filter(|s| s.inside) {
            Some(s) => {
                if let Some(k) = WaveKind::ALL.get(s.kind) {
                    self.set_wave_kind(*k);
                }
                self.set_canvas_tool(CanvasTool::Wave);
            }
            None => {
                if let Some(t) = CANVAS_TOOLS.get(p.pick) {
                    self.set_canvas_tool(t.0);
                }
            }
        }
    }

    /// Select and the last other tool, the one for the other.
    pub(super) fn quick_toggle(&mut self) {
        if self.view.canvas_tool == CanvasTool::Select {
            self.set_canvas_tool(self.qt.last);
        } else {
            self.qt.last = self.view.canvas_tool;
            self.set_canvas_tool(CanvasTool::Select);
        }
    }

    /// Escape: the strip put away, the tool unchanged. Whether it took the key.
    pub(super) fn quick_escape(&mut self) -> bool {
        self.qt.phase.take().is_some()
    }

    /// A key let go: the switch's key ends a switch begun by it. Whether it was that.
    pub(super) fn quick_key_up(&mut self, e: &keyboard::Event) -> bool {
        if matches!(e, keyboard::Event::KeyReleased { .. }) && is_key(e) && self.qt.phase.as_ref().is_some_and(|p| p.by == Trigger::Key) {
            self.quick_finish();
            return true;
        }
        false
    }

    /// Focus went to another app: the switch is off, nothing taken.
    pub(super) fn quick_lost(&mut self) {
        self.qt.phase = None;
        self.qt.swallow = false;
        self.qt.before = None;
    }

    // ---- the left press's gesture called off -------------------------------------------------

    fn quick_before(&self) -> Before {
        let (undo, _) = self.studio.engine.stack_serials();
        Before {
            doc: self.studio.engine.session_arc(),
            top: undo.last().copied(),
            curve: self.canvas.curve.clone(),
            shape_sel: self.view.shape_sel.clone(),
            anchor_sel: self.view.anchor_sel,
            selection: self.view.selection.clone(),
            drum_sel: self.view.drum_sel.clone(),
            lane_selection: self.view.lane_selection.clone(),
            events: self.events_pick(),
            take: self.take_pick(),
            rec: self.rec_lane_pick(),
        }
    }

    /// What the left press began, called off: see the module's notes.
    pub(super) fn quick_cancel_left(&mut self) {
        // A held audition let go; the margin's held note ends as when focus goes.
        self.hold_key(None);
        self.held_row = None;
        self.strip_release();
        // Every editor's drag dropped, without its release.
        self.canvas.drag = None;
        self.drag = None;
        self.paint = None;
        self.drum_drag = None;
        self.lane_drag = None;
        self.audio_drag = None;
        self.part_drag = None;
        self.take_drag.on = None;
        self.margin = super::margin::MarginState::default();
        self.carry = super::carry::CarryState::default();
        self.panel_drag_cancel();
        // The view's handles end where they are.
        self.edge_end();
        self.view.resizing = None;
        self.studio.end_gesture();
        let Some(b) = self.qt.before.take() else {
            self.sync();
            return;
        };
        // The document as it was: the steps made since undone and forgotten.
        let mut guard = 0;
        while guard < 64 && self.studio.engine.stack_serials().0.last().copied() > b.top {
            if !self.studio.engine.can_undo() {
                break;
            }
            let r = self.studio.undo();
            self.report(r);
            self.drop_redo();
            guard += 1;
        }
        self.canvas.curve = b.curve;
        self.view.shape_sel = b.shape_sel;
        self.view.anchor_sel = b.anchor_sel;
        self.view.selection = b.selection;
        self.view.drum_sel = b.drum_sel;
        self.view.lane_selection = b.lane_selection;
        self.events_pick_back(b.events);
        self.take_pick_back(b.take);
        self.rec_lane_pick_back(b.rec);
        if self.canvas.curve.is_none() {
            self.wrap_end();
        }
        if !Arc::ptr_eq(&b.doc, &self.studio.engine.session_arc()) {
            crate::applog::line("quick tool: the document is not as it was at the press");
        }
        self.sync();
    }

    // ---- the view ------------------------------------------------------------------------------

    /// The strip over everything, at the pointer (an empty layer while there is none: the layer
    /// is always there).
    pub(super) fn quick_layer(&self) -> Element<'_, Message> {
        let Some((p, s)) = self.qt.phase.as_ref().and_then(|p| p.strip.map(|s| (p, s))) else {
            return space().width(0).height(0).into();
        };
        let avail = self.quick_avail();
        let in_sub = p.sub.is_some_and(|s| s.inside);
        let cells = CANVAS_TOOLS.iter().enumerate().map(|(i, t)| {
            let on = i == p.pick;
            let ink = if !avail[i] {
                theme::text_faint()
            } else if on {
                theme::text()
            } else {
                theme::text_dim()
            };
            cell(t.0.icon(self.view.wave_kind), ink, on, in_sub && on)
        });
        let main = strip(Row::from_iter(cells), STRIP_ID, theme::rail);
        let sub: Element<'_, Message> = match p.sub {
            Some(sub) => {
                let lit = sub.inside.then_some(sub.kind);
                let last = WaveKind::ALL.iter().position(|k| *k == self.view.wave_kind);
                let kinds = WaveKind::ALL.iter().enumerate().map(|(i, k)| {
                    let on = lit == Some(i);
                    let ink = if on { theme::text() } else { theme::text_dim() };
                    // The kind the wave tool has now: a faint ring while the pointer is not on the strip.
                    cell(crate::ui::icons::Icon::Shape(*k), ink, on, !sub.inside && last == Some(i))
                });
                pin(strip(Row::from_iter(kinds), SUB_ID, theme::secondary_strip)).x(sub.strip.left).y(sub.strip.top).into()
            }
            None => space().width(0).height(0).into(),
        };
        stack![pin(main).x(s.left).y(s.top), sub].width(Length::Fill).height(Length::Fill).into()
    }
}

/// The wave kinds' strip for a pointer reaching the wave tool at `x`: the kind the tool has under
/// it, above the tools where there is room, else below.
fn sub_at(main: &Strip, x: f32, kind: WaveKind, window: Size) -> Sub {
    let h = Strip::height();
    let above = main.top - SUB_GAP - h >= EDGE;
    let cy = if above { main.top - SUB_GAP - h / 2.0 } else { main.bottom() + SUB_GAP + h / 2.0 };
    let last = WaveKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    let mut strip = Strip::place(Point::new(x, cy), last, WaveKind::ALL.len(), window);
    // Its row is where it was put (the window's clamp would lay it over the tools).
    strip.top = cy - h / 2.0;
    Sub { strip, above, inside: false, kind: last }
}

/// One cell: the glyph, lit (`on`) or ringed (`ring`: the tool lit while its kinds are picked,
/// the kind the wave tool has).
fn cell<'a>(glyph: crate::ui::icons::Icon, ink: iced::Color, on: bool, ring: bool) -> Element<'a, Message> {
    container(icon(glyph, 16.0, ink))
        .center(CELL)
        .style(move |_| {
            let (fill, edge) = if on {
                (Some(theme::accent_wash(0.28)), theme::fade(theme::accent(), 0.55))
            } else if ring {
                (None, theme::line_strong())
            } else {
                (None, iced::Color::TRANSPARENT)
            };
            container::Style {
                background: fill.map(iced::Background::Color),
                border: Border { color: edge, width: 1.0, radius: 999.0.into() },
                ..container::Style::default()
            }
        })
        .into()
}

fn strip<'a>(cells: Row<'a, Message>, id: &'static str, style: fn(&iced::Theme) -> container::Style) -> Element<'a, Message> {
    container(cells).id(id).padding(PAD).style(style).into()
}
