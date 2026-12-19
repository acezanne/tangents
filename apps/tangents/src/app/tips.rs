//! What a note, a drum hit or a canvas shape is, by the pointer; and what can be set on the
//! selection, by it.
//!
//! Hovering over one (after [`DELAY`]) shows a tooltip just above it (below, where there is no
//! room above), never over it: a note's pitch, start, length and velocity; a hit's sound (its
//! variation's name too, where a custom kit has several), place and velocity; a shape's kind,
//! instrument, span and velocity. Lowercase and terse.
//!
//! While something is selected the tooltip becomes a small panel above the selection (below,
//! where there is no room; a canvas shape's goes left of its box, vertically centred on it, and
//! only where there is no room there below it, see [`shape_spot`]): a velocity slider for all of it, moving every velocity by the same
//! amount, so their differences stay (mixed values show as their range); for drum hits all on
//! one sound with several variations, the variations to pick; for shapes, the velocity of the
//! notes they render, "smooth" and "simplify" (see `model::tidy`) and, in the title line, "steps" (see `stairs`); for brush strokes their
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

/// Which side of a canvas selection its panel is on (see [`shape_spot`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// In the canvas' left margin, beside its edge, at the selection's height, in one column
    /// (see [`margin_spot`]).
    Margin,
    Left,
    Below,
    Above,
    Right,
    Inside,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Note(NoteKey),
    /// A drum hit: row, start.
    Hit(usize, i64),
    Shape(usize),
    /// The canvas playhead's handle (its tip says what a right click on it does).
    Head,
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
    pub(super) spot: std::cell::Cell<Option<(Point, Side)>>,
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
        if self.view.editor == Editor::Canvas && !self.view.shape_sel.is_empty() && self.canvas.drag.is_none() {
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
            Item::Head => Some("playhead · drag to move · right-click: make this the 1".into()),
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
        let panel = self.panel_owner() == Some(owner);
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
                // In the canvas' margin: a layer over the window of its own (see
                // `shape_margin_layer`).
                if owner == Owner::Canvas && self.margin_panel().is_some() {
                    return none();
                }
                let Some((at, (w, h), p)) = self.tip_panel(owner, size.height, false) else { return none() };
                if owner != Owner::Canvas {
                    return placed(p, spot(at, size, w, h));
                }
                return placed(p, self.shape_panel_spot(at, size, w, h));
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
                Item::Head => false,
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
        }
    }

    /// The panel for editor `owner`'s selection, and where it goes (the selection's box).
    /// The panel for `owner`'s selection: where the selection is, the panel's size, the panel.
    /// A lone shape's open physics tangent goes in a second column when one would be taller
    /// than `room` (the editor's height), unless `one_col` (everything in one column, for the
    /// canvas' margin).
    pub(super) fn tip_panel(&self, owner: Owner, room: f32, one_col: bool) -> Option<(Rectangle, (f32, f32), Element<'_, Message>)> {
        let room = if one_col { f32::INFINITY } else { room };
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
        let mut extra = 0.0;
        let mut pw = PANEL_W;
        let title = text(panel_title(&title)).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let title = container(title).width(Length::Fill).height(TITLE_H).align_y(Alignment::Center).clip(true);
        // A lone shape with no physics tangents: their quiet "+" in the title line.
        let plus = match (owner, self.view.shape_sel.as_slice()) {
            (Owner::Canvas, [i]) => self.physics_title_plus(*i),
            _ => None,
        };
        // The transform section folded: its quiet "transform" in the title line (see `xf_panel`).
        let chip = if owner == Owner::Canvas { self.xf_title_chip() } else { None };
        // Steps on or off (see `stairs`), quiet in the title line too.
        let steps = if owner == Owner::Canvas { self.steps_chip() } else { None };
        let title: Element<'_, Message> = match (chip, plus, steps) {
            (None, None, None) => title.into(),
            (chip, plus, steps) => {
                let mut r = row![title].spacing(6).height(TITLE_H).align_y(Alignment::Center);
                for e in [steps, chip, plus].into_iter().flatten() {
                    r = r.push(e);
                }
                r.into()
            }
        };
        // A canvas shape's velocity is a bound slider (see `bind`), the others' the panel's own.
        let ids: Vec<u64> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).map(|s| s.id).collect();
        let vel = match owner {
            Owner::Canvas => self.shape_row(&ids, Field::Velocity).unwrap_or_else(|| panel_row("velocity", vel.into(), Some(velocity_words(&vels)))),
            _ => panel_row("velocity", vel.into(), Some(velocity_words(&vels))),
        };
        let mut body = column![title, vel].spacing(ROW_GAP);
        match owner {
            Owner::Drums(t) => {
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
            Owner::Canvas => {
                let shapes: Vec<&Shape> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).collect();
                // Auto-automate's lane for the panel's sliders opens at its foot (see `bind`):
                // always there, no height while closed.
                let host = self.shape_panel_host();
                let slot_h = self.auto_slot_h(&host);
                // Offset and scale (see `xf_panel`): a folded line, or four rows open.
                let (xf, n) = self.xf_rows();
                if self.xf_open() {
                    pw = PANEL_W + super::xf_panel::XF_VALUE_W - VALUE_W;
                }
                let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
                for r in [Field::Smooth, Field::Simplify].into_iter().filter_map(|f| self.shape_row(&ids, f)) {
                    lines += 1;
                    body = body.push(r);
                }
                let blocks = self.block_rows(&shapes);
                if !blocks.is_empty() {
                    lines += blocks.len();
                    for r in blocks {
                        body = body.push(r);
                    }
                } else if shapes.iter().all(|s| s.is_made()) {
                    // One line, as tall as a row (a wave's or a distorted shape's points).
                    lines += 1;
                    let note = text("points are made: nothing to smooth").type_size(theme::CAPTION).color(theme::text_faint());
                    body = body.push(container(note).height(ROW_H).align_y(Alignment::Center));
                }
                for r in self.ink_rows(&shapes) {
                    lines += 1;
                    body = body.push(r);
                }
                // The transform section, open, last: beside, in a column of its own, where the
                // editor is too short for one.
                let phys = match self.view.shape_sel.as_slice() {
                    [i] => self.physics_rows(*i),
                    _ => Vec::new(),
                };
                if n > 0 && panel_height(lines + n + phys.len()) + slot_h > room {
                    let xf_w = PANEL_W + super::xf_panel::XF_VALUE_W - VALUE_W;
                    for r in phys {
                        lines += 1;
                        body = body.push(r);
                    }
                    body = body.push(self.auto_slot(&host));
                    let side = container(iced::widget::Column::with_children(xf).spacing(ROW_GAP)).padding(Padding { top: TITLE_H + ROW_GAP, ..Padding::ZERO }).width(xf_w - 2.0 * PANEL_PAD);
                    let both = row![body.width(PANEL_W - 2.0 * PANEL_PAD), side].spacing(2.0 * PANEL_PAD);
                    let w = PANEL_W + xf_w;
                    let el = container(both).padding(PANEL_PAD).width(w).style(theme::popover).into();
                    return Some((at, (w, (panel_height(lines) + slot_h).max(panel_height(n))), el));
                }
                // A lone shape's physics tangents (see `physics`): below, or beside where the
                // editor is too short for one column.
                if !phys.is_empty() {
                    let rows = phys;
                    if rows.len() > 1 && panel_height(lines + rows.len()) + slot_h > room {
                        let n = rows.len();
                        body = body.push(self.auto_slot(&host));
                        let side = container(iced::widget::Column::with_children(rows).spacing(ROW_GAP)).padding(Padding { top: TITLE_H + ROW_GAP, ..Padding::ZERO }).width(PANEL_W - 2.0 * PANEL_PAD);
                        let both = row![body.width(pw - 2.0 * PANEL_PAD), side].spacing(2.0 * PANEL_PAD);
                        let w = pw + PANEL_W;
                        let el = container(both).padding(PANEL_PAD).width(w).style(theme::popover).into();
                        return Some((at, (w, (panel_height(lines) + slot_h).max(panel_height(n))), el));
                    }
                    for r in rows {
                        lines += 1;
                        body = body.push(r);
                    }
                }
                lines += n;
                for r in xf {
                    body = body.push(r);
                }
                body = body.push(self.auto_slot(&host));
                extra = slot_h;
            }
            _ => {}
        }
        Some((at, (pw, panel_height(lines) + extra), container(body).padding(PANEL_PAD).width(pw).style(theme::popover).into()))
    }

    /// The canvas selection's panel in one column and where it goes in the canvas' margin
    /// (canvas coordinates; see [`margin_spot`]), if it goes there: not while a slider dragged
    /// keeps it on another side.
    fn margin_panel(&self) -> Option<(Point, Element<'_, Message>)> {
        if self.panel_owner() != Some(Owner::Canvas) || self.view.editor != Editor::Canvas || self.sess.arr.is_some() || self.sess.page.is_some() {
            return None;
        }
        let lane = self.auto.lane.as_ref().is_some_and(|l| l.row.key.starts_with(super::autoauto::POPUP));
        let held = if self.tips.drag.is_some() || self.bind.held() || lane { self.tips.spot.get().map(|s| s.1) } else { None };
        if held.is_some_and(|s| s != Side::Margin) {
            return None;
        }
        let size = self.view.roll_size;
        let (at, (w, h), panel) = self.tip_panel(Owner::Canvas, size.height, true)?;
        let (ox, _) = self.canvas_origin();
        let p = margin_spot(at, size, w, h, theme::OUTER - ox, &self.tools_in_canvas())?;
        self.tips.spot.set(Some((p, Side::Margin)));
        Some((p, panel))
    }

    /// The canvas selection's panel in the canvas' margin, left of the canvas, as a layer over
    /// the window (an empty layer otherwise: always a layer there, so the ones above keep their
    /// state).
    pub(super) fn shape_margin_layer(&self) -> Element<'_, Message> {
        let Some((p, panel)) = self.margin_panel() else { return iced::widget::Space::new().into() };
        let (ox, oy) = self.canvas_origin();
        iced::widget::pin(iced::widget::opaque(panel)).x(ox + p.x).y(oy + p.y).width(Length::Fill).height(Length::Fill).into()
    }

    /// Where the canvas selection's panel goes (see [`shape_spot`]), `at` the selection, in a
    /// canvas `size` big: its side kept while a panel slider is dragged.
    fn shape_panel_spot(&self, at: Rectangle, size: Size, w: f32, h: f32) -> Point {
        // Kept while a slider is held or its auto-automate lane is open in the panel.
        let lane = self.auto.lane.as_ref().is_some_and(|l| l.row.key.starts_with(super::autoauto::POPUP));
        let held = if self.tips.drag.is_some() || self.bind.held() || lane { self.tips.spot.get().map(|s| s.1) } else { None };
        let list = self.canvas_list_reach(size);
        let (p, side) = shape_spot(at, size, w, h, list, held);
        self.tips.spot.set(Some((p, side)));
        p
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
    /// first one's); none without brush strokes.
    fn ink_rows(&self, shapes: &[&Shape]) -> Vec<Element<'_, Message>> {
        let Some(ink) = shapes.iter().find_map(|s| s.ink.as_deref()) else { return Vec::new() };
        let v = ink.amount;
        let s = slider(0.0..=1.0, v, |v| Message::Tip(TipMsg::Expression(v)))
            .step(0.01_f32)
            .on_release(Message::Tip(TipMsg::Done))
            .width(Length::Fill)
            .style(theme::thin_slider);
        let tip = crate::ui::nib::picker(&crate::model::ink::NIBS, ink.nib, v <= 0.0, false, |n| Message::Tip(TipMsg::Nib(n)));
        vec![panel_row("expression", s.into(), Some(percent(v))), panel_row("tip", tip, None)]
    }

    /// The panel's rows for the block chords among `shapes` (see `model::block`): their steps
    /// and roll (the first one's), and the chord the first plays: a chord block to drag to the
    /// scratchpad (a click sounds it), its notes' names, faint, when the chord field has no
    /// name for them. None without blocks.
    fn block_rows(&self, shapes: &[&Shape]) -> Vec<Element<'_, Message>> {
        let Some(first) = shapes.iter().find(|s| s.block.is_some()) else { return Vec::new() };
        let ids: Vec<u64> = shapes.iter().map(|s| s.id).collect();
        let mut out: Vec<Element<'_, Message>> = [Field::Steps, Field::Roll].into_iter().filter_map(|f| self.shape_row(&ids, f)).collect();
        out.push(panel_row("chord", self.block_chord_chip(first), None));
        out
    }

    /// The panel's bound slider for field `f` of the selected shapes `ids` (see `bind`): None
    /// when none has it.
    fn shape_row(&self, ids: &[u64], f: Field) -> Option<Element<'_, Message>> {
        let b = self.shape_binding(ids, f)?;
        let look = super::bind::SliderLook { label_w: LABEL_W, lead: 0.0, value_w: VALUE_W, height: ROW_H, gap: COL_GAP, cut: false };
        Some(self.bound_hslider(&b, Some(self.shape_panel_host()), look))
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
        let chip_w = PANEL_W - 2.0 * PANEL_PAD - LABEL_W - COL_GAP;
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
            Owner::Canvas => return Ok(()),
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

/// A selection's rectangle grown to what its box draws around it: the box's standing off, its
/// handles, and the rotate knob above or below.
fn box_reach(at: Rectangle) -> Rectangle {
    use crate::model::transform::{BOX_PAD, KNOB_RISE};
    let (pad, rise, half) = (BOX_PAD as f32, KNOB_RISE as f32, 6.0);
    Rectangle::new(
        Point::new(at.x - pad - half, at.y - pad - rise - half),
        Size::new(at.width + 2.0 * (pad + half), at.height + 2.0 * (pad + rise + half)),
    )
}

/// Where the panel about a canvas selection (`sel`, its notes' box) goes, `w` by `h`, in a
/// canvas `size` big, and on which side: clear of the box's handles and rotate knob (see
/// [`box_reach`]), each in turn where it fits:
///
/// 1. left of the box, vertically centred on it (slid up or down to stay inside the canvas,
///    and up off the instrument list in the lower left, `list`, while still beside the box);
/// 2. below it (its left with the box's); 3. above it; 4. right of it, centred as on the left
///    (the first of these off the instrument list, else the first that fits);
/// 5. none fits (a selection filling the canvas): inside the box, under its top edge and left
///    of its right one, away from the instrument list.
///
/// `held`, the side it was on, wins while it still fits (a slider drag in the panel).
pub(super) fn shape_spot(sel: Rectangle, size: Size, w: f32, h: f32, list: Option<Rectangle>, held: Option<Side>) -> (Point, Side) {
    let at = box_reach(sel);
    let centred = (sel.y + sel.height / 2.0 - h / 2.0).clamp(0.0, (size.height - h).max(0.0));
    let fits_tall = h <= size.height;
    let x = at.x.clamp(0.0, (size.width - w).max(0.0));
    let place = |side: Side| -> Option<Point> {
        match side {
            Side::Left => {
                let x = at.x - GAP - w;
                (x >= 0.0 && fits_tall).then(|| Point::new(x, off_list(Rectangle::new(Point::new(x, centred), Size::new(w, h)), list, at)))
            }
            Side::Below => (at.y + at.height + GAP + h <= size.height).then(|| Point::new(x, at.y + at.height + GAP)),
            Side::Above => (at.y - h - GAP >= 0.0).then(|| Point::new(x, at.y - h - GAP)),
            Side::Right => (at.x + at.width + GAP + w <= size.width && fits_tall).then(|| Point::new(at.x + at.width + GAP, centred)),
            Side::Margin => None,
            Side::Inside => {
                let x = (at.x + at.width - w - 2.0 * GAP - 12.0).clamp(0.0, (size.width - w).max(0.0));
                let y = (at.y + 2.0 * GAP + 24.0).clamp(0.0, (size.height - h).max(0.0));
                Some(Point::new(x, y))
            }
        }
    };
    if let Some(p) = held.and_then(|s| place(s).map(|p| (p, s))) {
        return p;
    }
    let clear = |p: &Point| list.is_none_or(|l| !l.intersects(&Rectangle::new(*p, Size::new(w, h))));
    let sides = [Side::Left, Side::Below, Side::Above, Side::Right];
    // Off the instrument list where some side is, else the first that fits.
    sides
        .into_iter()
        .find_map(|s| place(s).filter(clear).map(|p| (p, s)))
        .or_else(|| sides.into_iter().find_map(|s| place(s).map(|p| (p, s))))
        .unwrap_or_else(|| (place(Side::Inside).unwrap_or(Point::ORIGIN), Side::Inside))
}

/// How far a panel in the canvas' margin keeps from the tool switcher.
const TOOLS_CLEAR: f32 = 12.0;

/// The primary place of the panel about a canvas selection (`sel`), `w` by `h` (one column), by
/// a canvas `size` big: in the canvas' margin, left of the canvas (its right edge a gap short of
/// the canvas' left edge), vertically centred on the selection (slid to stay level with the
/// canvas). None where it is taller than the canvas, would reach past `min_x` (the window's
/// margin, in the canvas' coordinates) or come within [`TOOLS_CLEAR`] of the tool switcher
/// (`tools`, its parts in the canvas' coordinates): the panel goes where [`shape_spot`] puts it
/// then, as it is laid out there.
pub(super) fn margin_spot(sel: Rectangle, size: Size, w: f32, h: f32, min_x: f32, tools: &[Rectangle]) -> Option<Point> {
    let x = -GAP - w;
    if h > size.height || x < min_x {
        return None;
    }
    let y = (sel.y + sel.height / 2.0 - h / 2.0).clamp(0.0, (size.height - h).max(0.0));
    let r = Rectangle::new(Point::new(x, y), Size::new(w, h));
    let near = |t: &Rectangle| Rectangle::new(Point::new(t.x - TOOLS_CLEAR, t.y - TOOLS_CLEAR), Size::new(t.width + 2.0 * TOOLS_CLEAR, t.height + 2.0 * TOOLS_CLEAR)).intersects(&r);
    if tools.iter().any(near) {
        return None;
    }
    Some(Point::new(x, y))
}

/// The panel at `r` slid up off the instrument list (`list`), if it overlaps it and can go up
/// and still be beside the box (`at`): its top.
fn off_list(r: Rectangle, list: Option<Rectangle>, at: Rectangle) -> f32 {
    let Some(list) = list.filter(|l| l.intersects(&r)) else { return r.y };
    let y = list.y - GAP - r.height;
    if y >= 0.0 && y + r.height > at.y { y } else { r.y }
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

/// The canvas panel's velocity slider placed at `p` (its top left): its left and right ends
/// and its middle's height, for tests that drag it through the window.
#[cfg(test)]
pub(super) fn velocity_slider_in(p: Point) -> (f32, f32, f32) {
    let x0 = p.x + PANEL_PAD + LABEL_W + COL_GAP;
    let x1 = p.x + PANEL_W - PANEL_PAD - VALUE_W - COL_GAP;
    (x0, x1, p.y + PANEL_PAD + TITLE_H + ROW_GAP + ROW_H / 2.0)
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
    fn a_shapes_panel_goes_left_of_it_centred_else_below_and_keeps_its_side_while_held() {
        let size = Size::new(1000.0, 500.0);
        let r = |x, y, w, h| Rectangle::new(Point::new(x, y), Size::new(w, h));
        let (w, h) = (PANEL_W, panel_height(3));
        // Room on the left: left of the box's handles, vertically centred on the shape.
        let sel = r(500.0, 200.0, 200.0, 60.0);
        let (p, side) = shape_spot(sel, size, w, h, None, None);
        assert_eq!(side, Side::Left);
        assert!(p.x + w <= box_reach(sel).x, "clear of the handles");
        assert!((p.y + h / 2.0 - (sel.y + sel.height / 2.0)).abs() < 0.01, "centred");
        // Near the top: slid down to stay inside, still on the left.
        let (p, side) = shape_spot(r(500.0, 0.0, 200.0, 20.0), size, w, h, None, None);
        assert_eq!((side, p.y), (Side::Left, 0.0));
        // Starting near the left edge, or the full width: below, as before.
        let near = r(80.0, 100.0, 300.0, 60.0);
        let (p, side) = shape_spot(near, size, w, h, None, None);
        assert_eq!(side, Side::Below);
        assert!(p.y >= box_reach(near).y + box_reach(near).height, "clear of the handles and the knob");
        assert_eq!(shape_spot(r(0.0, 100.0, 1000.0, 60.0), size, w, h, None, None).1, Side::Below);
        // Low and full width: above; filling the canvas: inside, under its top edge.
        assert_eq!(shape_spot(r(0.0, 380.0, 1000.0, 60.0), size, w, h, None, None).1, Side::Above);
        let (p, side) = shape_spot(r(0.0, 0.0, 1000.0, 500.0), size, w, h, None, None);
        assert_eq!(side, Side::Inside);
        assert!(p.x > 500.0, "in the box's right part");
        // A full-width line low enough that below would cover the instrument list: above.
        let list = r(0.0, 420.0, 300.0, 80.0);
        assert_eq!(shape_spot(r(0.0, 240.0, 1000.0, 40.0), size, w, h, None, None).1, Side::Below);
        assert_eq!(shape_spot(r(0.0, 240.0, 1000.0, 40.0), size, w, h, Some(list), None).1, Side::Above);
        // Over the instrument list in the lower left: slid up off it while beside the box.
        let (p, side) = shape_spot(r(400.0, 380.0, 200.0, 100.0), size, w, h, Some(list), None);
        assert_eq!(side, Side::Left);
        assert!(p.y + h <= list.y, "off the list");
        // A slider dragged in a panel below keeps it below while it fits; let go, it goes left.
        let sel = r(300.0, 100.0, 200.0, 60.0);
        assert_eq!(shape_spot(sel, size, w, h, None, Some(Side::Below)).1, Side::Below);
        assert_eq!(shape_spot(sel, size, w, h, None, None).1, Side::Left);
    }

    #[test]
    fn a_shapes_panel_goes_in_the_margin_left_of_the_canvas_unless_near_the_tool_switcher() {
        let size = Size::new(1000.0, 500.0);
        let r = |x, y, w, h| Rectangle::new(Point::new(x, y), Size::new(w, h));
        let (w, h) = (PANEL_W, panel_height(8));
        // A wide margin (the arrangement shorter than the room): left of the canvas, level with
        // the shape.
        let sel = r(300.0, 200.0, 200.0, 60.0);
        let p = margin_spot(sel, size, w, h, -400.0, &[]).expect("in the margin");
        assert_eq!(p.x + w, -GAP, "its right edge a gap short of the canvas");
        assert!((p.y + h / 2.0 - (sel.y + sel.height / 2.0)).abs() < 0.01, "centred on the shape");
        // Near the top: slid down to stay level with the canvas.
        assert_eq!(margin_spot(r(300.0, 0.0, 200.0, 10.0), size, w, h, -400.0, &[]).unwrap().y, 0.0);
        // The rail at the window's margin, far left of the panel: clear of it.
        let rail = r(-400.0, -100.0, 46.0, 420.0);
        assert!(margin_spot(sel, size, w, h, -400.0, &[rail]).is_some());
        // A narrower margin brings the panel within a few points of the rail: as before.
        let min_x = -(w + GAP + 40.0);
        let near = r(min_x, -100.0, 46.0, 420.0);
        assert!(margin_spot(sel, size, w, h, min_x, &[]).is_some(), "room for it");
        assert!(margin_spot(sel, size, w, h, min_x, &[near]).is_none(), "too near the rail");
        // No room at all (the arrangement fills the window), or taller than the canvas: none.
        assert!(margin_spot(sel, size, w, h, -20.0, &[]).is_none());
        assert!(margin_spot(sel, size, w, 600.0, -400.0, &[]).is_none());
    }

    #[test]
    fn a_lone_shapes_panel_in_one_column_stacks_every_row() {
        let mut a = app();
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::Canvas(crate::ui::canvas::CanvasInput::Resized(Size::new(1000.0, 600.0))));
        let s = Shape::new(0, crate::model::shapes::smooth(&[Pt::new(4.0, 0.0), Pt::new(5.0, 3.0), Pt::new(6.0, 0.0)]));
        a.edit_shapes("setup", vec![s]);
        a.view.shape_sel = vec![0];
        let single = PANEL_W + super::super::xf_panel::XF_VALUE_W - VALUE_W;
        // Too short a canvas for one column: two as before, but one when asked.
        let (_, (w1, h1), _) = a.tip_panel(Owner::Canvas, 40.0, true).unwrap();
        assert!(w1 <= single + 0.01, "one column: {w1}");
        let (_, (w2, h2), _) = a.tip_panel(Owner::Canvas, 40.0, false).unwrap();
        assert!(w2 >= w1 && h1 >= h2);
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
