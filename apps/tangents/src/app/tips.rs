//! What a note, a drum hit or a canvas shape is, by the pointer; and what can be set on the
//! selection, by it.
//!
//! Hovering over one (after [`DELAY`]) shows a tooltip just above it (below, where there is no
//! room above), never over it: a note's pitch, start, length and velocity; a hit's sound (its
//! variation's name too, where a custom kit has several), place and velocity; a shape's kind,
//! instrument, span and velocity. Lowercase and terse.
//!
//! While something is selected the tooltip becomes a small panel above the selection (below,
//! where there is no room): a velocity slider for all of it, moving every velocity by the same
//! amount, so their differences stay (mixed values show as their range); for drum hits all on
//! one sound with several variations, the variations to pick; for shapes, the velocity of the
//! notes they render and "smooth" and "simplify" (see `model::tidy`); for brush strokes their
//! "expression" and tip (see `model::ink`). Each slider drag is one
//! undo step. The panel stays while the selection does (escape or a click elsewhere drops it),
//! hides while the selection is dragged, and takes no press outside its own controls.

use super::margin::Owner;
use super::{Message, Tangents};
use crate::model::notes::{NoteKey, RollView};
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

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Note(NoteKey),
    /// A drum hit: row, start.
    Hit(usize, i64),
    Shape(usize),
}

#[derive(Debug, Clone)]
pub enum TipMsg {
    /// The panel's velocity slider (1 to 127, where the selection's mean was), and its release.
    Velocity(f32),
    Done,
    /// The selected hits' variation.
    Variation(u8),
    /// The selected shapes' smooth and simplify (0 to 1).
    Smooth(f32),
    Simplify(f32),
    /// The selected brush strokes' expression (0 to 1) and tip (see `model::ink`).
    Expression(f32),
    Nib(Option<f32>),
}

/// The tooltip's item and since when; a panel slider's drag: its gesture, the canvas mark, the
/// velocities when it began (and the value it began at).
#[derive(Default)]
pub struct Tips {
    pub hover: Option<(Owner, Item, Instant)>,
    drag: Option<Drag>,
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
        _ => format!("mixed {lo}–{hi}"),
    }
}

/// The new velocities: each moved by `by`, within 1 to 127.
fn moved(v: u8, by: f32) -> u8 {
    (f32::from(v) + by).round().clamp(1.0, 127.0) as u8
}

/// What a shape is: how it was drawn.
fn kind(s: &Shape) -> &'static str {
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
            Item::Shape(i) => {
                let (t0, t1, d0, d1) = self.canvas.shapes.get(i)?.bounds()?;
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
            Item::Shape(i) => {
                let s = self.canvas.shapes.get(i)?;
                let (t0, t1, ..) = s.bounds()?;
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
                let Some((at, h, p)) = self.tip_panel(owner) else { return none() };
                // Shapes: clear of their box's handles and rotate knob, so each can be taken.
                let at = if owner == Owner::Canvas { box_reach(at) } else { at };
                return placed(p, spot_clear(at, size, PANEL_W, h));
            }
            let Some((_, item, _)) = self.tips.hover else { return none() };
            let (Some(at), Some(words)) = (self.rect_of(owner, item), self.tip_words(owner, item)) else { return none() };
            let w = words.chars().count() as f32 * 6.2 + 18.0;
            let t = container(text(words).size(theme::CAPTION).color(theme::text())).padding([3, 8]).style(theme::popover);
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
    fn tip_panel(&self, owner: Owner) -> Option<(Rectangle, f32, Element<'_, Message>)> {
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
        let label = |s: &'static str| container(text(s).size(theme::CAPTION).color(theme::text_dim())).width(58);
        let vel = row![
            label("velocity"),
            slider(1.0..=127.0, mean, |v| Message::Tip(TipMsg::Velocity(v)))
                .on_release(Message::Tip(TipMsg::Done))
                .width(Length::Fill)
                .style(theme::thin_slider),
            container(text(velocity_words(&vels)).size(theme::CAPTION).color(theme::text())).width(64),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mut lines = 1usize;
        let mut body = column![text(title).size(theme::CAPTION).color(theme::text_dim()), vel].spacing(6);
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
                    body = body.push(row![label("variation"), crate::ui::controls::group(picks.collect())].spacing(6).align_y(Alignment::Center));
                }
            }
            Owner::Canvas => {
                let shapes: Vec<&Shape> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).collect();
                if shapes.iter().any(|s| !s.is_made()) {
                    let first = shapes.iter().find(|s| !s.is_made()).map(|s| crate::model::tidy::Tidy::of(s)).unwrap_or_default();
                    for (name, value, m) in
                        [("smooth", first.smooth, TipMsg::Smooth as fn(f32) -> TipMsg), ("simplify", first.simplify, TipMsg::Simplify)]
                    {
                        let s = slider(0.0..=1.0, value, move |v| Message::Tip(m(v)))
                            .step(0.01_f32)
                            .on_release(Message::Tip(TipMsg::Done))
                            .width(Length::Fill)
                            .style(theme::thin_slider);
                        let words = if value <= 0.0 { "off".to_string() } else { format!("{:.0} %", value * 100.0) };
                        lines += 1;
                        body = body.push(
                            row![label(name), s, container(text(words).size(theme::CAPTION).color(theme::text())).width(64)]
                                .spacing(6)
                                .align_y(Alignment::Center),
                        );
                    }
                } else {
                    body = body
                        .push(text("a wave's or a distorted shape's points are made: no smoothing").size(theme::CAPTION).color(theme::text_faint()));
                }
                for r in self.ink_rows(&shapes) {
                    lines += 1;
                    body = body.push(r);
                }
            }
            _ => {}
        }
        // Its height: the title and a row per control, padded.
        let h = 16.0 + 18.0 + 28.0 * lines as f32;
        Some((at, h, container(body).padding([8, 10]).width(PANEL_W).style(theme::popover).into()))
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
            TipMsg::Smooth(v) | TipMsg::Simplify(v) => {
                let smooth = matches!(m, TipMsg::Smooth(_));
                self.begin_panel_drag(owner, if smooth { "smooth" } else { "simplify" }, v);
                let Some(d) = &self.tips.drag else { return };
                let (key, mark) = (d.key.clone(), d.mark);
                let mut shapes = self.canvas.shapes.clone();
                for (i, was) in self.view.shape_sel.iter().zip(&d.shapes) {
                    if let Some(s) = shapes.get_mut(*i) {
                        *s = if smooth { crate::model::tidy::tidy(was, Some(v), None) } else { crate::model::tidy::tidy(was, None, Some(v)) };
                    }
                }
                let r = self.commit(&key, mark, shapes);
                self.report(r);
            }
        }
    }

    /// The panel's rows for the brush strokes among `shapes`: their expression and tip (the
    /// first one's); none without brush strokes.
    fn ink_rows(&self, shapes: &[&Shape]) -> Vec<Element<'_, Message>> {
        let Some(ink) = shapes.iter().find_map(|s| s.ink.as_deref()) else { return Vec::new() };
        let label = |s: &'static str| container(text(s).size(theme::CAPTION).color(theme::text_dim())).width(58);
        let v = ink.amount;
        let s = slider(0.0..=1.0, v, |v| Message::Tip(TipMsg::Expression(v)))
            .step(0.01_f32)
            .on_release(Message::Tip(TipMsg::Done))
            .width(Length::Fill)
            .style(theme::thin_slider);
        let words = if v <= 0.0 { "off".to_string() } else { format!("{:.0} %", v * 100.0) };
        let tip = crate::ui::nib::picker(&crate::model::ink::NIBS, ink.nib, v <= 0.0, false, |n| Message::Tip(TipMsg::Nib(n)));
        vec![
            row![label("expression"), s, container(text(words).size(theme::CAPTION).color(theme::text())).width(64)]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
            row![label("tip"), tip].spacing(6).align_y(Alignment::Center).into(),
        ]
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

/// As [`spot`], but where no side has room the panel goes inside `at`, under its top edge and
/// left of its right one, rather than over its top left corner.
fn spot_clear(at: Rectangle, size: Size, w: f32, h: f32) -> Point {
    let room = at.y - h - GAP >= 0.0
        || at.y + at.height + GAP + h <= size.height
        || at.x + at.width + GAP + w <= size.width
        || at.x - w - GAP >= 0.0;
    if room {
        return spot(at, size, w, h);
    }
    // Its right part: the canvas' instrument list is in the lower left.
    let x = (at.x + at.width - w - 2.0 * GAP - 12.0).clamp(0.0, (size.width - w).max(0.0));
    let y = (at.y + 2.0 * GAP + 24.0).clamp(0.0, (size.height - h).max(0.0));
    Point::new(x, y)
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
        assert_eq!(velocity_words(&[64, 110, 90]), "mixed 64–110");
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
        let _ = a.update(Message::Tip(TipMsg::Velocity(60.0)));
        let _ = a.update(Message::Tip(TipMsg::Done));
        assert_eq!(a.canvas.shapes[0].velocity, Some(60));
        let clip = a.studio.instruments()[0].clip;
        assert!(a.studio.raw_velocities(clip).iter().all(|v| *v == 60), "its notes as loud");
        let _ = a.update(Message::Tip(TipMsg::Simplify(1.0)));
        let _ = a.update(Message::Tip(TipMsg::Done));
        assert!(a.canvas.shapes[0].anchors.len() < pts.len());
        let _ = a.update(Message::Tip(TipMsg::Smooth(0.6)));
        let _ = a.update(Message::Tip(TipMsg::Done));
        for m in [TipMsg::Smooth(0.0), TipMsg::Done, TipMsg::Simplify(0.0), TipMsg::Done] {
            let _ = a.update(Message::Tip(m));
        }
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
