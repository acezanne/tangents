//! What a note, a drum hit or a canvas shape is, by the pointer; and what can be set on the
//! selection, by it.
//!
//! Hovering over one (after [`DELAY`]) shows a tooltip just above it (below, where there is no
//! room above), never over it: a note's pitch, start, length and velocity; a hit's sound (its
//! variation's name too, where a custom kit has several), place and velocity; a shape's kind,
//! instrument, span and velocity. Lowercase and terse.
//!
//! While something is selected the tooltip becomes a small panel above the selection (below,
//! where there is no room; a canvas shape's is pinned just left of the canvas, level with the
//! events lane, never over the canvas, see [`pinned_spot`]): a velocity slider for all of it, moving every velocity by the same
//! amount, so their differences stay (mixed values show as their range); for drum hits all on
//! one sound with several variations, the variations to pick; for shapes, the velocity of the
//! notes they render, "smooth" and "simplify" (see `model::tidy`), in its transform section "as steps" (see `stairs`); for brush strokes their
//! "expression" and tip (see `model::ink`). Each slider drag is one
//! undo step. The panel stays while the selection does (escape or a click elsewhere drops it),
//! hides while the selection is dragged, and takes no press outside its own controls.

use crate::ui::theme::Typeset as _;
use super::margin::Owner;
use super::{Message, Tangents};
use crate::model::notes::{NoteKey, RollView};
use crate::model::shape_xf::Field;
use crate::model::shapes::Shape;
use crate::state::Editor;
use crate::studio::VELOCITY;
use crate::ui::theme;
use iced::widget::{column, container, row, slider, stack, text};
use iced::{Alignment, Element, Length, Padding, Point, Rectangle, Size};
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// How long the pointer rests on something before its tooltip shows.
pub const DELAY: Duration = Duration::from_millis(450);
/// Space between a tooltip or panel and what it is about.
const GAP: f32 = 6.0;
/// A tooltip's height, and the panel's width (their place is found before they are laid out).
const TIP_H: f32 = 22.0;
const PANEL_W: f32 = 228.0;
/// The panel's inner padding (every side), its title's height, a row's height (each row the
/// same, sliders and pickers alike) and the space between rows.
const PANEL_PAD: f32 = 10.0;
const TITLE_H: f32 = 16.0;
pub(super) const ROW_H: f32 = 24.0;
pub(super) const ROW_GAP: f32 = 4.0;
/// The panel's columns: labels, then the slider (the rest), then the value, right-aligned.
pub(super) const LABEL_W: f32 = 62.0;
pub(super) const VALUE_W: f32 = 34.0;
pub(super) const COL_GAP: f32 = 8.0;
/// The most characters of the panel's title (a caption's are about 4 to 5 px wide).
const TITLE_CHARS: usize = 44;

/// A row of the canvas selection's panel: its name, the row, its height (see `shape_panel`).
pub(super) type Row<'a> = (&'static str, Element<'a, Message>, f32);

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Note(NoteKey),
    /// A drum hit: row, start.
    Hit(usize, i64),
    Shape(usize),
    /// The canvas playhead's handle (its tip says what a right click on it does).
    Head,
    /// The scissors on a linked shape's line (see `links`).
    Scissors(usize),
    /// The scissors or the pen of linked notes (see `note_links`).
    Link(crate::ui::note_links::Spot),
    /// The events lane (its tip says how a loop is picked; drawn by `app::events`).
    Lane,
}

#[derive(Debug, Clone)]
pub enum TipMsg {
    /// The panel's velocity slider (1 to 127, where the selection's mean was), and its release.
    Velocity(f32),
    Done,
    /// The selected hits' variation.
    Variation(u8),
    /// The selected brush strokes' expression (0 to 1) and tip (see `model::ink`).
    Expression(f32),
    Nib(Option<f32>),
    /// The transform section (see `xf_panel`): the anchor picked, the section folded or
    /// opened. (Its sliders, and a shape's velocity, smooth, simplify, steps and roll, are bound
    /// controls: see `bind`.)
    XfAnchor(u8),
    XfFold,
    /// The selected shapes into steps or back (see `stairs`).
    Steps(bool),
    /// The selected shapes' pulse (see `model::pulse`).
    Pulse(crate::model::pulse::Pulse),
    /// The selected shapes' pulse locked, or unlocked: their notes free of it.
    PulseLock(bool),
    /// Whether the selected shapes' notes play on their own instrument (a bound control's edit).
    Notes(bool),
    /// The panel's header: the selected shapes duplicated, deleted.
    Duplicate,
    Delete,
}

/// The tooltip's item and since when; a panel slider's drag: its gesture, the canvas mark, the
/// velocities when it began (and the value it began at).
#[derive(Default)]
pub struct Tips {
    pub hover: Option<(Owner, Item, Instant)>,
    drag: Option<Drag>,
    /// Where the canvas panel was last put (its top left in the canvas) and on which side: the
    /// side is kept while one of its sliders is dragged (smooth and simplify change the shape's
    /// box), so it never flips under the pointer.
    pub(super) spot: std::cell::Cell<Option<Point>>,
    /// The transform section folded or opened by hand (see `xf_panel`).
    pub(super) xf_fold: super::xf_panel::XfFold,
}

struct Drag {
    key: String,
    mark: u64,
    from: f32,
    notes: Vec<(NoteKey, u8)>,
    shapes: Vec<Shape>,
}

/// Bar, beat and sixteenth of `ticks` (from 1), the sixteenth only off the beat.
pub fn when(ticks: i64, bar: i64) -> String {
    let q = soundcraft_time::TICKS_PER_QUARTER;
    let (b, rest) = (ticks.div_euclid(bar.max(1)) + 1, ticks.rem_euclid(bar.max(1)));
    let (beat, rest) = (rest / q + 1, rest % q);
    if rest == 0 { format!("{b}.{beat}") } else { format!("{b}.{beat}.{}", rest / (q / 4).max(1) + 1) }
}

/// A length as a note value (1/16, 1/4, 1 bar …), else in beats.
pub fn length(ticks: i64, bar: i64) -> String {
    let q = soundcraft_time::TICKS_PER_QUARTER;
    if ticks == bar {
        return "1 bar".into();
    }
    if ticks > 0 && ticks % bar == 0 {
        return format!("{} bars", ticks / bar);
    }
    for n in [1, 2, 4, 8, 16, 32] {
        if ticks * n == 4 * q {
            return format!("1/{n}");
        }
    }
    let b = ticks as f64 / q as f64;
    format!("{} beats", format!("{b:.2}").trim_end_matches('0').trim_end_matches('.'))
}

/// The velocities' words: one value, or their range.
fn velocity_words(v: &[u8]) -> String {
    let (lo, hi) = v.iter().fold((u8::MAX, 0u8), |(a, b), x| (a.min(*x), b.max(*x)));
    match v {
        [] => String::new(),
        _ if lo == hi => format!("{lo}"),
        _ => format!("{lo}–{hi}"),
    }
}

/// The new velocities: each moved by `by`, within 1 to 127.
fn moved(v: u8, by: f32) -> u8 {
    (f32::from(v) + by).round().clamp(1.0, 127.0) as u8
}

/// What a shape is: how it was drawn.
fn kind(s: &Shape) -> &'static str {
    if s.mod_curve {
        return "mod curve";
    }
    if s.block.is_some() {
        return "block chord";
    }
    match (s.wave.is_some(), s.anchors.len()) {
        (true, _) => "wave",
        (false, 2) if s.anchors.iter().all(|a| a.h_in.is_none() && a.h_out.is_none()) => "line",
        (false, n) if n <= 8 && s.anchors.iter().any(|a| a.h_in.is_some() || a.h_out.is_some()) => "curve",
        _ => "brush",
    }
}

impl Tangents {
    /// The pointer is on `item` (or nothing) in editor `owner`.
    pub(super) fn hover_item(&mut self, owner: Owner, item: Option<Item>) {
        match item {
            Some(i) if self.tips.hover.is_some_and(|h| h.0 == owner && h.1 == i) => {}
            Some(i) => self.tips.hover = Some((owner, i, Instant::now())),
            None if self.tips.hover.is_some_and(|h| h.0 == owner) => self.tips.hover = None,
            None => {}
        }
    }

    /// A tooltip is waiting for its delay (the app ticks faster meanwhile).
    pub(super) fn tip_pending(&self) -> bool {
        self.tips.hover.is_some_and(|h| h.2.elapsed() < DELAY + Duration::from_millis(100))
    }

    /// The editor whose selection the panel is about, if anything is selected there and it is
    /// not being dragged.
    fn panel_owner(&self) -> Option<Owner> {
        // (The canvas' panel is pinned in the column down the left, out of a drag's way: it
        // stays; only with the select tool on.)
        if self.view.editor == Editor::Canvas && !self.view.shape_sel.is_empty() && self.view.canvas_tool == crate::state::CanvasTool::Select {
            return Some(Owner::Canvas);
        }
        if !self.view.drum_sel.is_empty() && self.drum_drag.is_none() && self.view.focus == crate::state::Focus::Drums {
            return Some(Owner::Drums(self.studio.drums.0));
        }
        if self.view.editor == Editor::Roll && !self.view.selection.is_empty() && self.drag.is_none() {
            return Some(if self.studio.is_roll_track(self.studio.synth) { Owner::Lane(self.studio.synth.0) } else { Owner::Roll });
        }
        None
    }

    /// Editor `owner`'s roll geometry and notes (with velocities).
    fn roll_of(&self, owner: Owner) -> Option<(RollView, Vec<(NoteKey, u8)>)> {
        match owner {
            Owner::Roll => {
                let clip = self.studio.synth_clip;
                Some((self.view.roll(), self.studio.shown_hand_notes_of(clip)))
            }
            Owner::Lane(t) => {
                let clip = self.studio.roll_tracks().into_iter().find(|i| i.track.0 == t)?.clip;
                let (scroll_y, row_h) = self.roll_view_of(TrackId(t));
                Some((RollView { vp: self.view.vp, scroll_y, row_h, top: 0.0 }, self.studio.shown_hand_notes_of(clip)))
            }
            _ => None,
        }
    }

    /// Where `item` is in editor `owner` (its own coordinates).
    fn rect_of(&self, owner: Owner, item: Item) -> Option<Rectangle> {
        match item {
            Item::Note(k) => {
                let (v, _) = self.roll_of(owner)?;
                let (x0, x1) = (v.vp.x_of(k.start), v.vp.x_of(k.start + k.length));
                Some(Rectangle::new(Point::new(x0, v.y_of(k.pitch)), Size::new((x1 - x0).max(1.0), v.row_h)))
            }
            Item::Hit(r, start) => {
                let Owner::Drums(t) = owner else { return None };
                let t = TrackId(t);
                let row_h = self.drum_row_h_of(t);
                let y = crate::model::drums::row_top_in(&self.drum_rows(t), r, row_h)?;
                let len = self.studio.drum_hits_full(t).iter().find(|h| (h.0, h.1) == (r, start)).map_or(1, |h| h.2);
                let (x0, x1) = (self.view.vp.x_of(start), self.view.vp.x_of(start + len));
                Some(Rectangle::new(Point::new(x0, y), Size::new((x1 - x0).max(4.0), row_h)))
            }
            Item::Lane => None,
            Item::Scissors(i) => crate::ui::links::scissors_rect(&self.link_groups(), i),
            Item::Link(s) => {
                let (Owner::Drums(t) | Owner::Lane(t)) = owner else { return None };
                self.note_links_on(TrackId(t)).rect_of(s, None)
            }
            Item::Head => {
                let x = self.view.vp.x_of(self.head_ticks());
                Some(Rectangle::new(Point::new(x - 4.0, 0.0), Size::new(8.0, crate::model::notes::RULER_H)))
            }
            Item::Shape(i) => {
                // Where it shows (its offset and scale applied, see `model::shape_xf`).
                let (t0, t1, d0, d1) = self.shown_shape(i)?.bounds()?;
                let v = self.canvas_view();
                let (x0, y1) = v.to_screen(crate::model::shapes::Pt::new(t0, d0));
                let (x1, y0) = v.to_screen(crate::model::shapes::Pt::new(t1, d1));
                Some(Rectangle::new(Point::new(x0.min(x1), y0.min(y1)), Size::new((x1 - x0).abs().max(1.0), (y1 - y0).abs().max(1.0))))
            }
        }
    }

    /// The tooltip's words for `item` in editor `owner`.
    pub(super) fn tip_words(&self, owner: Owner, item: Item) -> Option<String> {
        let bar = self.studio.ticks_per_bar();
        match item {
            Item::Note(k) => {
                let (_, notes) = self.roll_of(owner)?;
                let v = notes.iter().find(|n| n.0 == k).map_or(VELOCITY, |n| n.1);
                Some(format!(
                    "{} · {} · {} · vel {v}",
                    crate::model::scales::pitch_name(k.pitch).to_lowercase(),
                    when(k.start, bar),
                    length(k.length, bar)
                ))
            }
            Item::Hit(r, start) => {
                let Owner::Drums(t) = owner else { return None };
                let t = TrackId(t);
                let h = self.studio.drum_hits_full(t).into_iter().find(|h| (h.0, h.1) == (r, start))?;
                let kit = self.custom_kit_of(t);
                let sound = kit
                    .and_then(|k| k.on_row(r).map(|i| i.alias.clone()))
                    .unwrap_or_else(|| crate::model::drums::ROWS.get(r).copied().unwrap_or("hit").to_string());
                let names = kit.map(|k| k.variation_names(r)).unwrap_or_default();
                let var = if names.len() > 1 { names.get(usize::from(h.4)).map(|n| format!(" · {n}")).unwrap_or_default() } else { String::new() };
                Some(format!("{sound}{var} · {} · vel {}", when(start, bar), h.3))
            }
            Item::Scissors(_) | Item::Link(crate::ui::note_links::Spot::Cut(..)) => Some("unlink".into()),
            Item::Link(crate::ui::note_links::Spot::Pen(_)) => Some("pen: edits go to every copy".into()),
            Item::Head => Some("playhead · drag to move · right-click: make this the 1".into()),
            Item::Lane => Some(super::events::PICK_TIP.into()),
            Item::Shape(i) => {
                let s = self.canvas.shapes.get(i)?;
                let (t0, t1, ..) = self.shown_shape(i)?.bounds()?;
                let q = soundcraft_time::TICKS_PER_QUARTER as f64;
                let (a, b) = ((t0 * q).round() as i64, (t1 * q).round() as i64);
                let inst = self
                    .studio
                    .instruments()
                    .get(s.inst)
                    .and_then(|i| self.studio.engine.session().track(i.track).map(|t| t.name.clone()))
                    .unwrap_or_default();
                Some(format!(
                    "{} · {inst} · {} · {} · vel {}",
                    kind(s),
                    when(a.max(0), bar),
                    length((b - a).max(1), bar),
                    s.velocity.unwrap_or(VELOCITY)
                ))
            }
        }
    }

    /// Editor `owner`'s element `e` (`size` big, or as the view gives it) with its tooltip or its
    /// selection's panel over it.
    pub(super) fn with_tips<'a>(&'a self, owner: Owner, e: Element<'a, Message>, _width: f32) -> Element<'a, Message> {
        // (The scissors' tip beside a selection's panel too: the canvas' is not over the canvas.)
        let scissors = self.tips.hover.is_some_and(|h| h.0 == owner && matches!(h.1, Item::Scissors(_) | Item::Link(_)));
        let panel = self.panel_owner() == Some(owner) && !scissors;
        let tip = !panel && self.tips.hover.is_some_and(|(o, item, since)| o == owner && since.elapsed() >= DELAY && !self.tip_selected(owner, item));
        // Always a stack, the editor its first layer: were the editor alone without a tooltip,
        // its widget state (the press it holds) would start over whenever one came or went,
        // and a drag begun then would be dropped.
        if !panel && !tip {
            return stack![e, iced::widget::Space::new()].into();
        }
        // Placed once the editor's size is known, beside the item where it fits.
        let layer = iced::widget::responsive(move |size| {
            let none = || Element::from(iced::widget::Space::new());
            if panel {
                // The canvas' is pinned left of the canvas, never over it: a layer over the
                // window of its own (see `shape_margin_layer`).
                if owner == Owner::Canvas {
                    return none();
                }
                let Some((at, (w, h), p)) = self.tip_panel(owner) else { return none() };
                return placed(p, spot(at, size, w, h));
            }
            let Some((_, item, _)) = self.tips.hover else { return none() };
            let (Some(at), Some(words)) = (self.rect_of(owner, item), self.tip_words(owner, item)) else { return none() };
            let w = words.chars().count() as f32 * 6.2 + 18.0;
            let t = container(text(words).type_size(theme::CAPTION).color(theme::text())).padding([3, 8]).style(theme::popover);
            placed(t.into(), spot(at, size, w, TIP_H))
        });
        stack![e, layer].into()
    }

    fn tip_selected(&self, owner: Owner, item: Item) -> bool {
        self.panel_owner() == Some(owner)
            && match item {
                Item::Note(k) => self.view.selection.contains(&k),
                Item::Hit(r, s) => self.view.drum_sel.contains(&(r, s)),
                Item::Shape(i) => self.view.shape_sel.contains(&i),
                Item::Head | Item::Lane | Item::Scissors(_) | Item::Link(_) => false,
            }
    }

    /// The selection's velocities (notes, hits or shapes).
    fn selected_velocities(&self, owner: Owner) -> Vec<(NoteKey, u8)> {
        match owner {
            Owner::Roll | Owner::Lane(_) => {
                self.roll_of(owner).map(|(_, n)| n.into_iter().filter(|n| self.view.selection.contains(&n.0)).collect()).unwrap_or_default()
            }
            Owner::Drums(t) => {
                let t = TrackId(t);
                let map = self.studio.drum_map_of(t);
                self.studio
                    .drum_hits_full(t)
                    .into_iter()
                    .filter(|h| self.view.drum_sel.contains(&(h.0, h.1)))
                    .map(|h| (NoteKey { pitch: map.note(h.0), start: h.1, length: h.2 }, h.3))
                    .collect()
            }
            Owner::Canvas => self
                .view
                .shape_sel
                .iter()
                .filter_map(|i| self.canvas.shapes.get(*i))
                .map(|s| (NoteKey { pitch: 0, start: 0, length: 0 }, s.velocity.unwrap_or(VELOCITY)))
                .collect(),
            Owner::Events => Vec::new(),
        }
    }

    /// The panel for a roll's or a drum grid's selection: where the selection is, the panel's
    /// size, the panel. (The canvas' is its own, pinned left of the canvas: see `shape_panel`.)
    pub(super) fn tip_panel(&self, owner: Owner) -> Option<(Rectangle, (f32, f32), Element<'_, Message>)> {
        if owner == Owner::Canvas {
            return None;
        }
        let items: Vec<Item> = match owner {
            Owner::Canvas => self.view.shape_sel.iter().map(|i| Item::Shape(*i)).collect(),
            Owner::Drums(_) => self.view.drum_sel.iter().map(|h| Item::Hit(h.0, h.1)).collect(),
            _ => self.view.selection.iter().map(|k| Item::Note(*k)).collect(),
        };
        let at = items.iter().filter_map(|i| self.rect_of(owner, *i)).reduce(|a, b| a.union(&b))?;
        let vels: Vec<u8> = self.selected_velocities(owner).into_iter().map(|v| v.1).collect();
        let n = items.len();
        let title = match (owner, n) {
            (_, 1) => self.tip_words(owner, items[0]).unwrap_or_default(),
            (Owner::Canvas, n) => format!("{n} shapes"),
            (Owner::Drums(_), n) => format!("{n} hits"),
            (_, n) => format!("{n} notes"),
        };
        let mean = if vels.is_empty() { f32::from(VELOCITY) } else { vels.iter().map(|v| f32::from(*v)).sum::<f32>() / vels.len() as f32 };
        let vel = slider(1.0..=127.0, mean, |v| Message::Tip(TipMsg::Velocity(v)))
            .on_release(Message::Tip(TipMsg::Done))
            .width(Length::Fill)
            .style(theme::thin_slider);
        let mut lines = 1usize;
        let title = text(panel_title(&title)).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let title = container(title).width(Length::Fill).height(TITLE_H).align_y(Alignment::Center).clip(true);
        let vel = panel_row("velocity", vel.into(), Some(velocity_words(&vels)));
        let mut body = column![title, vel].spacing(ROW_GAP);
        if let Owner::Drums(t) = owner {
            let t = TrackId(t);
            let rows: Vec<usize> = self.view.drum_sel.iter().map(|h| h.0).collect();
            if let (Some(kit), Some(&r)) = (self.custom_kit_of(t), rows.first())
                && rows.iter().all(|x| *x == r)
                && kit.variations(r) > 1
            {
                let full = self.studio.drum_hits_full(t);
                let now: Vec<u8> = full.iter().filter(|h| self.view.drum_sel.contains(&(h.0, h.1))).map(|h| h.4).collect();
                let picks = kit.variation_names(r).into_iter().enumerate().map(|(v, name)| {
                    let v = u8::try_from(v).unwrap_or(0);
                    let on = !now.is_empty() && now.iter().all(|x| *x == v);
                    (name, on, Some(Message::Tip(TipMsg::Variation(v))))
                });
                lines += 1;
                body = body.push(panel_row("variation", crate::ui::controls::group(picks.collect()), None));
            }
        }
        Some((at, (PANEL_W, panel_height(lines)), container(body).padding(PANEL_PAD).width(PANEL_W).style(theme::popover).into()))
    }

    /// Whether the canvas selection's panel is shown (see `tool_row`): something selected on
    /// the canvas, the select tool on, the main screen's editors.
    pub(super) fn panel_in_margin(&self) -> bool {
        self.panel_owner() == Some(Owner::Canvas) && self.sess.arr.is_none() && self.sess.page.is_none()
    }

    /// The canvas selection's panel (see `shape_panel`) and where it is pinned (canvas
    /// coordinates; see [`pinned_spot`]): ending on the line in the canvas' left margin, level
    /// with the events lane (see `tool_row`), never over the grid.
    fn margin_panel(&self) -> Option<(Point, Element<'_, Message>)> {
        if !self.panel_in_margin() {
            return None;
        }
        let ((_, h), panel, _) = self.shape_panel()?;
        let (ox, oy) = self.canvas_origin();
        let (x, y) = self.panel_at();
        let p = pinned_spot(self.hist.rewind.is_some(), Point::new(ox, oy), Point::new(x, y));
        self.tips.spot.set(Some(p));
        // Taller than the room down to the zoom corner: it scrolls.
        let room = if self.hist.rewind.is_some() { self.view.window_h - oy - p.y - theme::OUTER } else { self.panel_room() };
        let room = room.max(120.0);
        let panel = if self.view.window_h > 0.0 && h > room { container(theme::scroll(panel).height(Length::Shrink)).max_height(room).into() } else { panel };
        Some((p, panel))
    }

    /// The canvas selection's panel in the column down the left, as a layer over the window (an
    /// empty layer otherwise: always a layer there, so the ones above keep their state).
    pub(super) fn shape_margin_layer(&self) -> Element<'_, Message> {
        stack![self.selection_layer(), self.sing_layer()].width(Length::Fill).height(Length::Fill).into()
    }

    fn selection_layer(&self) -> Element<'_, Message> {
        let Some((p, panel)) = self.margin_panel() else { return iced::widget::Space::new().into() };
        let (ox, oy) = self.canvas_origin();
        let panel = iced::widget::pin(iced::widget::opaque(panel)).x(ox + p.x).y(oy + p.y).width(Length::Fill).height(Length::Fill);
        // The pulse open: a press anywhere else folds it, as any dropdown.
        let away: Element<'_, Message> = if self.pulse_open() {
            iced::widget::mouse_area(iced::widget::Space::new().width(Length::Fill).height(Length::Fill)).on_press(Message::Dismiss).into()
        } else {
            iced::widget::Space::new().into()
        };
        stack![away, panel].width(Length::Fill).height(Length::Fill).into()
    }

    pub(super) fn tip_msg(&mut self, m: TipMsg) {
        let Some(owner) = self.panel_owner() else { return };
        match m {
            TipMsg::Done => {
                if self.tips.drag.take().is_some() {
                    self.studio.end_gesture();
                }
            }
            TipMsg::Variation(v) => {
                let Owner::Drums(t) = owner else { return };
                let hits = self.view.drum_sel.clone();
                let r = self.studio.action("variation", |s, k| s.set_drum_variation(k, TrackId(t), &hits, v));
                self.report(r);
            }
            TipMsg::Velocity(value) => {
                self.begin_panel_drag(owner, "velocity", value);
                let Some(d) = &self.tips.drag else { return };
                let (by, key, mark) = (value - d.from, d.key.clone(), d.mark);
                let r = match owner {
                    Owner::Canvas => {
                        let mut shapes = self.canvas.shapes.clone();
                        for (i, was) in self.view.shape_sel.iter().zip(&d.shapes) {
                            if let Some(s) = shapes.get_mut(*i) {
                                let v = moved(was.velocity.unwrap_or(VELOCITY), by);
                                s.velocity = (v != VELOCITY).then_some(v);
                            }
                        }
                        self.commit(&key, mark, shapes)
                    }
                    _ => {
                        let notes: Vec<(NoteKey, u8)> = d.notes.iter().map(|(k, v)| (*k, moved(*v, by))).collect();
                        self.set_selected_velocities(owner, &key, &notes)
                    }
                };
                self.report(r);
            }
            TipMsg::Expression(v) => self.set_expression(owner, v),
            TipMsg::Steps(on) => {
                let sel = self.view.shape_sel.clone();
                self.set_steps(&sel, on);
            }
            TipMsg::Pulse(p) => self.set_shape_pulse(p),
            TipMsg::PulseLock(on) => self.set_pulse_locked(on),
            TipMsg::Notes(on) => self.set_shape_notes(on),
            // (Whatever has the keys: these are the shapes'.)
            TipMsg::Duplicate => self.duplicate(),
            TipMsg::Delete => self.delete_shapes(),
            TipMsg::XfAnchor(a) => self.xf_anchor(a),
            TipMsg::XfFold => self.xf_fold(),
            TipMsg::Nib(n) => {
                let mut all = self.canvas.shapes.clone();
                for i in &self.view.shape_sel {
                    if let Some(ink) = all.get_mut(*i).and_then(|s| s.ink.as_mut()) {
                        ink.nib = n;
                    }
                }
                if all != self.canvas.shapes {
                    self.edit_shapes("shape-tip", all);
                }
            }
        }
    }

    /// The panel's rows for the brush strokes among `shapes`: their expression and tip (the
    /// first one's); none without brush strokes. Each with its name and height.
    pub(super) fn ink_rows(&self, shapes: &[&Shape]) -> Vec<Row<'_>> {
        use super::shape_panel::{STACK_H, line_row, stack_row};
        let Some(ink) = shapes.iter().find_map(|s| s.ink.as_deref()) else { return Vec::new() };
        let v = ink.amount;
        let s = slider(0.0..=1.0, v, |v| Message::Tip(TipMsg::Expression(v)))
            .step(0.01_f32)
            .on_release(Message::Tip(TipMsg::Done))
            .width(Length::Fill)
            .style(theme::thin_slider);
        let tip = crate::ui::nib::picker(&crate::model::ink::NIBS, ink.nib, v <= 0.0, false, |n| Message::Tip(TipMsg::Nib(n)));
        vec![("expression", stack_row("expression", s.into(), Some(percent(v)), STACK_H), STACK_H), ("tip", line_row("tip", tip, ROW_H), ROW_H)]
    }

    /// The panel's rows for the block chords among `shapes` (see `model::block`): their steps
    /// and roll (the first one's), and the chord the first plays: a chord block to drag to the
    /// scratchpad (a click sounds it), its notes' names, faint, when the chord field has no
    /// name for them. None without blocks.
    pub(super) fn block_rows(&self, shapes: &[&Shape]) -> Vec<Row<'_>> {
        use super::shape_panel::{STACK_H, line_row};
        let Some(first) = shapes.iter().find(|s| s.block.is_some()) else { return Vec::new() };
        let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        let mut out: Vec<Row<'_>> = [Field::Steps, Field::Roll].into_iter().filter_map(|f| Some((f.label(), self.shape_row(&ids, f)?, STACK_H))).collect();
        out.push(("chord", line_row("chord", self.block_chord_chip(first), ROW_H), ROW_H));
        out
    }

    /// The panel's bound slider for field `f` of the selected shapes `ids` (see `bind`), its
    /// name above it: None when none has it.
    pub(super) fn shape_row(&self, ids: &[u64], f: Field) -> Option<Element<'_, Message>> {
        let b = self.shape_binding(ids, f)?;
        Some(self.bound_hslider(&b, Some(self.shape_panel_host()), super::shape_panel::stacked()))
    }

    /// The canvas panel as the host of its bound sliders (auto-automate's lane opens in it).
    pub(super) fn shape_panel_host(&self) -> super::autoauto::HostAt {
        let inst = self.view.shape_sel.first().and_then(|i| self.canvas.shapes.get(*i)).map_or(self.studio.active, |s| s.inst);
        super::autoauto::RowAt::popup("canvas shapes", crate::model::mix::Channel::Inst(inst))
    }

    /// The chord a block plays, as the chord lane shows chords (dragged to the scratchpad or
    /// the lane; a click sounds it); its notes' names, faint, when it has no name.
    fn block_chord_chip(&self, s: &Shape) -> Element<'_, Message> {
        let i = self.canvas.shapes.iter().position(|x| std::ptr::eq(x, s)).unwrap_or(usize::MAX);
        let chip_w = super::shape_panel::PANEL_W - 2.0 * super::shape_panel::PANEL_PAD - 40.0;
        let (Some(a), Some(scale)) = (self.block_chord(s), self.chord_scale()) else {
            let names: Vec<String> = s
                .block
                .as_ref()
                .map(|b| b.pitches(&self.inst_scale(s.inst)).into_iter().map(|p| crate::model::scales::pitch_name(p).to_lowercase()).collect())
                .unwrap_or_default();
            let words = if names.is_empty() { "no notes".to_string() } else { names.join(" ") };
            return text(words).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None).into();
        };
        let msg = |m: super::chord_panel::PanelMsg| Message::Chords(super::chords::ChordMsg::Panel(m));
        let src = super::chord_panel::Source::Block(i);
        let block = self.abs_block(&a, &scale, (chip_w.min(96.0), ROW_H - 2.0), false, 1.0, false);
        iced::widget::mouse_area(block)
            .on_press(msg(super::chord_panel::PanelMsg::Press(src.clone())))
            .on_release(msg(super::chord_panel::PanelMsg::Click(src)))
            .interaction(iced::mouse::Interaction::Grab)
            .into()
    }

    /// The expression slider at `v`: the selected brush strokes' (one undo step a drag).
    fn set_expression(&mut self, owner: Owner, v: f32) {
        self.begin_panel_drag(owner, "expression", v);
        let Some(d) = &self.tips.drag else { return };
        let (key, mark) = (d.key.clone(), d.mark);
        let mut shapes = self.canvas.shapes.clone();
        for (i, was) in self.view.shape_sel.iter().zip(&d.shapes) {
            if let (Some(s), Some(ink)) = (shapes.get_mut(*i), was.ink.as_deref()) {
                s.ink = Some(Box::new(crate::model::ink::Ink { amount: v.clamp(0.0, 1.0), ..ink.clone() }));
            }
        }
        let r = self.commit(&key, mark, shapes);
        self.report(r);
    }

    /// A slider drag begins (unless it has): one gesture, the selection as it was.
    fn begin_panel_drag(&mut self, owner: Owner, what: &str, value: f32) {
        if self.tips.drag.is_some() {
            return;
        }
        let key = self.studio.gesture(what);
        let mark = if owner == Owner::Canvas { self.new_mark() } else { 0 };
        let notes = self.selected_velocities(owner);
        let mean = if notes.is_empty() { f32::from(VELOCITY) } else { notes.iter().map(|v| f32::from(v.1)).sum::<f32>() / notes.len() as f32 };
        let from = if what == "velocity" { mean } else { value };
        let shapes = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i).cloned()).collect();
        self.tips.drag = Some(Drag { key, mark, from, notes, shapes });
    }

    fn set_selected_velocities(&mut self, owner: Owner, key: &str, notes: &[(NoteKey, u8)]) -> crate::studio::Res<()> {
        let clip = match owner {
            Owner::Roll => self.studio.synth_clip,
            Owner::Lane(t) => self.studio.roll_tracks().into_iter().find(|i| i.track.0 == t).ok_or("no such track")?.clip,
            Owner::Drums(t) => self.studio.drum_clip_of(TrackId(t))?,
            Owner::Canvas | Owner::Events => return Ok(()),
        };
        self.studio.set_velocities(key, clip, notes)
    }
}

/// Where a `w` by `h` box about the item at `at` goes in an editor `size` big: above it,
/// below it, right of it or left of it, the first that fits, never over it (on top, where
/// nothing fits); its left with the item's, kept inside.
fn spot(at: Rectangle, size: Size, w: f32, h: f32) -> Point {
    let x = at.x.clamp(0.0, (size.width - w).max(0.0));
    let y = (at.y).clamp(0.0, (size.height - h).max(0.0));
    if at.y - h - GAP >= 0.0 {
        Point::new(x, at.y - h - GAP)
    } else if at.y + at.height + GAP + h <= size.height {
        Point::new(x, at.y + at.height + GAP)
    } else if at.x + at.width + GAP + w <= size.width {
        Point::new(at.x + at.width + GAP, y)
    } else if at.x - w - GAP >= 0.0 {
        Point::new(at.x - w - GAP, y)
    } else {
        Point::new(x, 0.0)
    }
}

/// Between the canvas selection's panel and the canvas at its right, while the history's
/// timeline is open (see [`pinned_spot`]).
pub(super) const PANEL_GAP: f32 = 4.0;

/// Where the panel about the canvas' selection is pinned, in the canvas' own coordinates (its
/// top left at `origin` in the window): at `at` in the window (ending on the line in the
/// canvas' left margin, level with the events lane, see `tool_row`). The layout keeps the room
/// for it (`View::reserve`), so it never goes over the grid. While the history's timeline is
/// open (`rewind`), left of the canvas, level with its top.
pub(super) fn pinned_spot(rewind: bool, origin: Point, at: Point) -> Point {
    if rewind {
        return Point::new(-PANEL_GAP - crate::app::shape_panel::NARROW_W, 0.0);
    }
    Point::new(at.x - origin.x, at.y - origin.y)
}

/// `msg=select-kind:<kind>` (see `look`): the first canvas shape of that kind selected, a wave
/// drawn first where there is none.
pub(super) fn look_select_kind(app: &mut Tangents, k: &str) -> bool {
    use crate::model::shapes::Pt;
    if !["line", "curve", "wave", "brush"].contains(&k) {
        return false;
    }
    let _ = app.update(Message::SetEditor(Editor::Canvas));
    let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
    if k == "wave" && !app.canvas.shapes.iter().any(|s| kind(s) == "wave") {
        let (v, h) = (app.canvas_view(), app.view.roll_size.height);
        let (lo, hi) = (v.to_pt(0.0, h * 0.55).d.round(), v.to_pt(0.0, h * 0.35).d.round());
        let mut shapes = app.canvas.shapes.clone();
        shapes.push(Shape::of_wave(app.studio.active, app.draft_wave(Pt::new(4.0, lo), Pt::new(6.0, hi), None)));
        app.edit_shapes("look", shapes);
    }
    let Some(i) = app.canvas.shapes.iter().position(|s| kind(s) == k) else { return false };
    app.view.shape_sel = vec![i];
    true
}

/// One of the panel's rows: its label, its control (a slider, a picker), and its value
/// (right-aligned in a column of its own; none: the control runs to the edge).
fn panel_row<'a>(name: &'static str, control: Element<'a, Message>, value: Option<String>) -> Element<'a, Message> {
    let label = container(text(name).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None)).width(LABEL_W);
    let mut r = row![label, container(control).width(Length::Fill).align_y(Alignment::Center)].spacing(COL_GAP).align_y(Alignment::Center);
    if let Some(v) = value {
        r = r.push(container(text(v).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None)).align_right(VALUE_W));
    }
    r.height(ROW_H).into()
}

/// The panel's height with its title and `lines` rows.
fn panel_height(lines: usize) -> f32 {
    2.0 * PANEL_PAD + TITLE_H + lines as f32 * (ROW_H + ROW_GAP)
}

/// A 0 to 1 setting's words: "off" at 0, else a percentage.
fn percent(v: f32) -> String {
    if v <= 0.0 { "off".to_string() } else { format!("{:.0} %", v * 100.0) }
}

/// The panel's title: the tooltip's words without the velocity (the panel's first row shows
/// it), cut short with an ellipsis where it would be wider than the panel.
fn panel_title(words: &str) -> String {
    let words = words.rsplit_once(" · vel ").map_or(words, |(w, _)| w);
    if words.chars().count() <= TITLE_CHARS {
        return words.to_string();
    }
    let cut: String = words.chars().take(TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end_matches([' ', '·']))
}

/// `e` with its top left at `p`.
fn placed(e: Element<'_, Message>, p: Point) -> Element<'_, Message> {
    container(e).padding(Padding { top: p.y, left: p.x, right: 0.0, bottom: 0.0 }).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::roll::tests_support::app;
    use crate::model::shapes::{Anchor, Pt};

    const Q: i64 = soundcraft_time::TICKS_PER_QUARTER;

    #[test]
    fn places_and_lengths_read_as_musicians_count() {
        let bar = 4 * Q;
        assert_eq!(when(0, bar), "1.1");
        assert_eq!(when(bar + 2 * Q + Q / 4, bar), "2.3.2");
        assert_eq!(length(Q / 4, bar), "1/16");
        assert_eq!(length(Q, bar), "1/4");
        assert_eq!(length(bar, bar), "1 bar");
        assert_eq!(length(3 * Q / 2, bar), "1.5 beats");
        assert_eq!(velocity_words(&[100, 100]), "100");
        assert_eq!(velocity_words(&[64, 110, 90]), "64–110");
        assert_eq!(moved(120, 20.0), 127);
        assert_eq!(moved(10, -20.0), 1);
    }

    #[test]
    fn tips_and_panels_sit_beside_what_they_are_about() {
        let size = Size::new(800.0, 220.0);
        let r = |x, y, w, h| Rectangle::new(Point::new(x, y), Size::new(w, h));
        // Room above.
        assert_eq!(spot(r(100.0, 150.0, 20.0, 10.0), size, 200.0, 60.0), Point::new(100.0, 84.0));
        // None above: below.
        assert_eq!(spot(r(100.0, 10.0, 20.0, 10.0), size, 200.0, 60.0), Point::new(100.0, 26.0));
        // A selection as tall as the grid: to its right, then its left.
        assert_eq!(spot(r(100.0, 40.0, 300.0, 170.0), size, 200.0, 90.0), Point::new(406.0, 40.0));
        assert_eq!(spot(r(300.0, 40.0, 450.0, 170.0), size, 200.0, 90.0), Point::new(94.0, 40.0));
        // Near the right edge: kept inside.
        assert_eq!(spot(r(760.0, 150.0, 20.0, 10.0), size, 200.0, 60.0).x, 600.0);
    }

    #[test]
    fn a_shapes_panel_is_pinned_just_left_of_the_canvas_under_the_compact_row() {
        let origin = Point::new(300.0, 160.0);
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let (x, y) = a.panel_at();
        let p = pinned_spot(false, origin, Point::new(x, y));
        assert_eq!((origin.x + p.x, origin.y + p.y), (x, y), "where it is asked to be");
        assert_eq!(y, a.panel_top(), "under the compact row");
        let w = crate::app::shape_panel::NARROW_W;
        assert_eq!(pinned_spot(true, origin, Point::new(x, y)), Point::new(-PANEL_GAP - w, 0.0), "beside the history's timeline: left of the canvas");
    }

    #[test]
    fn the_canvas_keeps_room_on_its_left_for_the_panel_selected_or_not_and_the_panel_stays_put() {
        const PW: f32 = crate::app::shape_panel::PANEL_W;
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        for (ww, wh, open) in [(1440.0, 900.0, false), (1440.0, 900.0, true), (960.0, 640.0, false), (960.0, 640.0, true)] {
            a.view.window_w = ww;
            a.view.window_h = wh;
            a.view.synth_open = open;
            a.view.avail_w = ww - 2.0 * theme::OUTER - theme::RAIL_W - 2.0 * theme::GAP - if open { a.view.pane_w } else { theme::PANE_HANDLE_W };
            let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Resized(Size::new(600.0, wh - 200.0))));
            let what = format!("{ww}x{wh}, inspector {open}");
            for bars in [2, 8, 64] {
                a.studio.action("bars", |s, k| s.set_bars(k, bars)).unwrap();
                let shapes = vec![
                    Shape::new(0, crate::model::shapes::smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 0.0)])),
                    Shape::new(0, crate::model::shapes::smooth(&[Pt::new(5.0, 9.0), Pt::new(6.0, 3.0), Pt::new(7.5, -8.0)])),
                ];
                a.edit_shapes("setup", shapes);
                a.view.canvas_tool = crate::state::CanvasTool::Select;
                a.view.shape_sel.clear();
                let before = a.view.block(a.studio.total_ticks());
                let room = a.view.reserve();
                assert!(before.left >= room, "{what}, {bars} bars: {} of {room}", before.left);
                assert!(before.width() >= crate::state::LEAST_EDITORS.min(a.view.avail_w) - 0.5, "{what}: the editors keep {}", before.width());
                let mut spots = Vec::new();
                for sel in [vec![0], vec![1], vec![0, 1]] {
                    a.view.shape_sel = sel;
                    assert_eq!(a.view.block(a.studio.total_ticks()), before, "{what}: nothing moves when a shape is selected");
                    let (p, _) = a.margin_panel().expect("the panel, pinned");
                    let ((w, _), _, _) = a.shape_panel().unwrap();
                    assert_eq!(w, PW, "{what}: one width whatever is selected or open");
                    spots.push(p);
                }
                assert!(spots.iter().all(|p| *p == spots[0]), "{what}: one place for every selection: {spots:?}");
                // Where the room is whole, the panel ends on the line in the canvas' margin
                // (inside the window), and the rail's option strip (a drawing tool's, the panel
                // then hidden) is clear of the canvas.
                if room >= crate::state::PANEL_ROOM {
                    let (ox, _) = a.canvas_origin();
                    let line = a.panel_line();
                    let over = a.panel_stand() == crate::app::tool_row::Stand::Over;
                    assert!(over || line <= ox - 8.0, "{what}, {bars} bars: clear of the margin where there is room");
                    assert!((ox + spots[0].x + PW - line).abs() < 0.5, "{what}, {bars} bars: the panel to {}, the line {line}", ox + spots[0].x + PW);
                    assert!(ox + spots[0].x >= -0.5, "{what}, {bars} bars: the panel from {}", ox + spots[0].x);
                    let strip = a.submenu_at().0 + theme::RAIL_W;
                    assert!(strip <= ox + 0.5, "{what}, {bars} bars: the strip to {strip}, the canvas from {ox}");
                }
                // A drag on the canvas does not take it away.
                a.canvas.drag = Some(crate::app::canvas::CanvasDrag::Ruler);
                assert!(a.margin_panel().is_some(), "{what}: it stays while the canvas is dragged");
                a.canvas.drag = None;
            }
        }
    }

    #[test]
    fn the_panels_title_drops_the_velocity_and_is_cut_short_to_fit() {
        assert_eq!(panel_title("curve · synth 3 · 2.1 · 3.75 beats · vel 100"), "curve · synth 3 · 2.1 · 3.75 beats");
        let long = panel_title("brush · a very long instrument name indeed · 12.3.4 · 3.75 beats · vel 90");
        assert!(long.ends_with('…') && long.chars().count() <= TITLE_CHARS);
        assert_eq!(panel_title("3 shapes"), "3 shapes");
        assert_eq!(percent(0.0), "off");
        assert_eq!(percent(0.35), "35 %");
    }

    /// The synth's roll with two selected notes, at velocities 64 and 100.
    fn two_notes() -> (Tangents, Vec<NoteKey>) {
        let mut a = app();
        let notes = [NoteKey { pitch: 60, start: 0, length: Q }, NoteKey { pitch: 64, start: Q, length: Q / 2 }];
        let clip = a.studio.synth_clip;
        let r = a.studio.action("notes", |s, k| s.add_hand_notes(k, clip, &[(notes[0], 64), (notes[1], 100)]));
        a.report(r);
        a.sync();
        a.view.selection = notes.to_vec();
        (a, notes.to_vec())
    }

    fn velocities(a: &Tangents, notes: &[NoteKey]) -> Vec<u8> {
        let all = a.studio.hand_notes_of(a.studio.synth_clip);
        notes.iter().map(|k| all.iter().find(|n| n.0 == *k).map_or(0, |n| n.1)).collect()
    }

    #[test]
    fn a_hovered_note_says_what_it_is_after_a_moment() {
        let (mut a, notes) = two_notes();
        a.view.selection.clear();
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Hover(Some(notes[1]))));
        assert_eq!(a.tips.hover.map(|h| (h.0, h.1)), Some((Owner::Roll, Item::Note(notes[1]))));
        assert_eq!(a.tip_words(Owner::Roll, Item::Note(notes[1])).as_deref(), Some("e4 · 1.2 · 1/8 · vel 100"));
        assert!(a.tip_pending(), "ticking until it shows");
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Hover(None)));
        assert!(a.tips.hover.is_none());
    }

    #[test]
    fn the_panels_velocity_moves_the_selection_together_one_undo_step() {
        let (mut a, notes) = two_notes();
        assert_eq!(a.panel_owner(), Some(Owner::Roll));
        // From the mean (82), up 10 then 30: each keeps its distance, within 127.
        for v in [92.0, 112.0] {
            let _ = a.update(Message::Tip(TipMsg::Velocity(v)));
        }
        let _ = a.update(Message::Tip(TipMsg::Done));
        assert_eq!(velocities(&a, &notes), [94, 127]);
        let _ = a.update(Message::Undo);
        assert_eq!(velocities(&a, &notes), [64, 100], "the drag, one step");
    }

    #[test]
    fn shapes_take_a_velocity_and_smooth_and_simplify_go_back_to_the_drawing() {
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let pts: Vec<Anchor> = (0..16).map(|i| Anchor::corner(Pt::new(f64::from(i) * 0.25, 3.0 + if i % 2 == 0 { 0.0 } else { 0.6 }))).collect();
        a.edit_shapes("draw", vec![Shape::new(0, pts.clone())]);
        a.view.canvas_tool = crate::state::CanvasTool::Select;
        a.view.shape_sel = vec![0];
        assert_eq!(a.panel_owner(), Some(Owner::Canvas));
        let rendered = |a: &Tangents| a.studio.rendered().len();
        let n = rendered(&a);
        assert!(n > 0);
        // The shapes' sliders are bound (see `bind`).
        use crate::app::bind::drag_field;
        use crate::model::shape_xf::Field;
        drag_field(&mut a, Field::Velocity, 60.0);
        assert_eq!(a.canvas.shapes[0].velocity, Some(60));
        let clip = a.studio.instruments()[0].clip;
        assert!(a.studio.raw_velocities(clip).iter().all(|v| *v == 60), "its notes as loud");
        drag_field(&mut a, Field::Simplify, 1.0);
        assert!(a.canvas.shapes[0].anchors.len() < pts.len());
        drag_field(&mut a, Field::Smooth, 0.6);
        drag_field(&mut a, Field::Smooth, 0.0);
        drag_field(&mut a, Field::Simplify, 0.0);
        assert_eq!(a.canvas.shapes[0].anchors, pts, "both at 0: as drawn");
        assert_eq!(a.canvas.shapes[0].velocity, Some(60));
        // Three undos: back before the smoothing, simplified (each drag a step).
        for _ in 0..3 {
            let _ = a.update(Message::Undo);
        }
        let s = &a.canvas.shapes[0];
        assert!(s.anchors.len() < pts.len() && s.tidy.as_ref().is_some_and(|t| t.smooth == 0.0), "each drag an undo step: simplified again");
        assert!(a.tip_words(Owner::Canvas, Item::Shape(0)).is_some_and(|w| w.starts_with("brush · ") && w.ends_with("vel 60")));
    }
}
