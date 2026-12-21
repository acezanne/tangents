//! The drawing tools' aids in their option strips (see `model::draw_aids`): brush, line, curve
//! and wave each have "note per grid step" (a toggle) and a grid of their own ("follow": the
//! global grid); the wave also its period ("free", or locked to a musical length). App-wide,
//! kept in the prefs at once; they go to new shapes only (a shape keeps what it was drawn with),
//! and they are drawing aids, not sound parameters: never automated.
//!
//! The line's and the curve's strips hold the aids alone; the brush's and the wave's put them
//! under their own options, past a hairline.
//!
//! The canvas selection's panel (see `shape_panel`) has the same two for the selected shapes
//! themselves: changing one renders their notes anew, one undo step. Several selected: all of
//! them change, a mixed state shows while they differ. Shapes without note handles (made
//! shapes, block chords, modulation curves: see `note_grips::takes`) do not take them: with
//! only those selected the controls are unavailable.

use super::tools::tipped;
use super::{Message, Tangents};
use crate::model::draw_aids::{PERIODS, ToolAid, period_label};
use crate::model::grid::{GRIDS, Grid, Steps};
use crate::model::shapes::Shape;
use crate::state::{CanvasTool, Editor, Popup};
use crate::ui::icons::{Icon, icon};
use crate::ui::menu;
use crate::ui::popover::{Align, anchored};
use crate::ui::theme;
use crate::ui::theme::Typeset as _;
use iced::widget::{Column, button, container, space, text};
use iced::{Alignment, Element, Length};

#[derive(Debug, Clone, PartialEq)]
pub enum AidMsg {
    /// A tool's "note per grid step" on or off.
    PerStep(CanvasTool, bool),
    /// A tool's own grid (none: follow the global one).
    Grid(CanvasTool, Option<Grid>),
    /// The wave's period in bars (none: free).
    WavePeriod(Option<f64>),
}

/// The popover lists' width.
const LIST_W: f32 = 96.0;

impl Tangents {
    pub(super) fn draw_aid(&mut self, m: AidMsg) {
        match m {
            AidMsg::PerStep(t, on) => {
                if let Some(a) = self.view.draw_aids.of_mut(t) {
                    a.per_step = on;
                }
            }
            AidMsg::Grid(t, g) => {
                if let Some(a) = self.view.draw_aids.of_mut(t) {
                    a.grid = g.map(Grid::label);
                }
                self.view.popup = None;
            }
            AidMsg::WavePeriod(p) => {
                self.view.draw_aids.wave_period = p;
                self.view.popup = None;
            }
        }
        self.keep_draw_aids();
    }

    fn keep_draw_aids(&mut self) {
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.draw_aids != self.view.draw_aids {
                prefs.draw_aids = self.view.draw_aids.clone();
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// The steps drawing snaps to: the canvas tool's own grid if it has one, else the active
    /// instrument's.
    pub(super) fn draw_steps(&self) -> Steps {
        let own = if self.view.editor == Editor::Canvas { self.view.draw_aids.of(self.view.canvas_tool).and_then(ToolAid::grid) } else { None };
        own.map_or_else(|| self.steps(), |g| g.steps_in(self.studio.ticks_per_bar()))
    }

    /// `shape` as drawn with `tool`: with the tool's note per grid step and its own grid.
    pub(super) fn stamped(&self, mut shape: Shape, tool: CanvasTool) -> Shape {
        if let Some(a) = self.view.draw_aids.of(tool) {
            shape.per_step = a.per_step;
            shape.grid = a.grid().map(Grid::label);
        }
        shape
    }

    /// The steps the notes of `s` are on: its own grid's, else its instrument's.
    pub(super) fn shape_steps(&self, s: &Shape) -> Steps {
        crate::model::render::shape_steps(s, self.inst_steps(s.inst))
    }

    /// The selected shapes that take their own aids (see [`takes_aids`]) changed by `f`, one
    /// undo step (nothing when none changes).
    pub(super) fn set_shape_aid(&mut self, f: impl Fn(&mut Shape), name: &str) {
        let mut all = self.canvas.shapes.clone();
        for i in &self.view.shape_sel {
            if let Some(s) = all.get_mut(*i).filter(|s| takes_aids(s)) {
                f(s);
            }
        }
        if all != self.canvas.shapes {
            self.edit_shapes(name, all);
        }
    }

    /// What the selected shapes that take their own aids have of them: note per grid step and
    /// own grid, each the same for all or mixed (none: no shape takes them, unavailable).
    pub(super) fn shape_aids(&self) -> (Option<Common<bool>>, Option<Common<Option<Grid>>>) {
        let mine: Vec<&Shape> = self.view.shape_sel.iter().filter_map(|i| self.canvas.shapes.get(*i)).filter(|s| takes_aids(s)).collect();
        (common(mine.iter().map(|s| s.per_step)), common(mine.iter().map(|s| s.grid.as_deref().and_then(Grid::parse))))
    }

    /// The panel's row of the selected shapes' note per grid step and own grid: the strips'
    /// toggle and trigger, a mixed state where they differ, unavailable (faint, inert) where
    /// none of them takes them.
    pub(super) fn shape_aids_row(&self) -> Element<'_, Message> {
        use super::tips::TipMsg;
        let (per, grid) = self.shape_aids();
        let live = per.is_some();
        let on = per == Some(Common::All(true));
        let ink = match per {
            Some(Common::All(true)) => theme::text(),
            Some(Common::Mixed) => theme::text_dim(),
            _ if live => theme::text_dim(),
            _ => theme::text_faint(),
        };
        let mut glyph = iced::widget::Stack::new().push(container(icon(Icon::PerStep, 14.0, ink)).center(Length::Fill));
        if per == Some(Common::Mixed) {
            // Mixed: a short bar under the icon, as a part-way toggle.
            let bar = container(space()).width(8).height(1).style(theme::hairline(theme::text()));
            glyph = glyph.push(container(bar).center_x(Length::Fill).align_bottom(Length::Fill).padding([2, 0]));
        }
        let mut toggle = button(glyph).width(22).height(22).padding(0).style(theme::tool_button(on));
        if live {
            toggle = toggle.on_press(Message::Tip(TipMsg::PerStep(!on)));
        }
        let state = match per {
            Some(Common::All(true)) => "on",
            Some(Common::Mixed) => "mixed",
            _ if live => "off",
            _ => "not for these shapes",
        };
        let toggle = tipped(toggle, format!("note per grid step  {state}\na note on every step, held pitches repeated"));
        let label = match &grid {
            Some(Common::All(Some(g))) => g.label(),
            Some(Common::All(None)) => "follow".into(),
            Some(Common::Mixed) => "mixed".into(),
            None => "–".into(),
        };
        let open = live && self.view.popup == Some(Popup::ShapeGrid);
        let trig: Element<'_, Message> = if live {
            trigger(label, open, Popup::ShapeGrid)
        } else {
            container(text(label).type_size(theme::CAPTION - 1.0).color(theme::text_faint())).center_x(Length::Fill).padding([3, 0]).width(Length::Fill).into()
        };
        let pick = |g: Option<Grid>| matches!(&grid, Some(Common::All(x)) if *x == g);
        let list = open.then(|| {
            let mut items = vec![menu::item("follow", Message::Tip(TipMsg::ShapeGrid(None)), pick(None))];
            items.extend(GRIDS.iter().map(|g| menu::item(g.label(), Message::Tip(TipMsg::ShapeGrid(Some(*g))), pick(Some(*g)))));
            menu::panel(menu::list(items, Some(1), LIST_W, 420.0))
        });
        let trig = anchored(trig, list, Align::BesideTop, Message::Dismiss);
        let trig = if open { trig.into() } else { tipped(trig, "the shape's own grid\nfollow: its track's".into()) };
        let controls = iced::widget::row![toggle, trig].spacing(6).align_y(Alignment::Center);
        super::shape_panel::stack_row("per step · grid", controls.into(), None, super::shape_panel::AIDS_H)
    }

    /// The line's and the curve's option strips: the aids alone.
    pub(super) fn aids_menu(&self, tool: CanvasTool) -> Element<'_, Message> {
        Column::with_children(self.aid_controls(tool)).spacing(8).align_x(Alignment::Center).width(Length::Fill).into()
    }

    /// The aids of `tool` down the strip: the note-per-step toggle, the grid's trigger (and the
    /// wave's period's).
    pub(super) fn aid_controls(&self, tool: CanvasTool) -> Vec<Element<'_, Message>> {
        let Some(aid) = self.view.draw_aids.of(tool) else { return Vec::new() };
        let on = aid.per_step;
        let toggle = button(container(icon(Icon::PerStep, 14.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
            .width(22)
            .height(22)
            .padding(0)
            .style(theme::tool_button(on))
            .on_press(Message::DrawAid(AidMsg::PerStep(tool, !on)));
        let toggle = tipped(toggle, format!("note per grid step  {}\na note on every step, held pitches repeated", if on { "on" } else { "off" }));
        let own = aid.grid();
        let open = self.view.popup == Some(Popup::ToolGrid);
        let grid = trigger(own.map_or_else(|| "follow".into(), Grid::label), open, Popup::ToolGrid);
        let list = open.then(|| {
            let mut items = vec![menu::item("follow", Message::DrawAid(AidMsg::Grid(tool, None)), own.is_none())];
            items.extend(GRIDS.iter().map(|g| menu::item(g.label(), Message::DrawAid(AidMsg::Grid(tool, Some(*g))), own == Some(*g))));
            menu::panel(menu::list(items, Some(1), LIST_W, 420.0))
        });
        let grid = anchored(grid, list, Align::BesideTop, Message::Dismiss);
        let grid = if open { grid.into() } else { tipped(grid, "grid while drawing\nfollow: the toolbar's".into()) };
        let mut out = vec![toggle, grid];
        if tool == CanvasTool::Wave {
            let now = self.view.draw_aids.wave_period;
            let open = self.view.popup == Some(Popup::WavePeriod);
            let period = trigger(period_label(now), open, Popup::WavePeriod);
            let list = open.then(|| {
                let mut items = vec![menu::item("free", Message::DrawAid(AidMsg::WavePeriod(None)), now.is_none())];
                items.extend(PERIODS.iter().map(|(w, b)| menu::item(*w, Message::DrawAid(AidMsg::WavePeriod(Some(*b))), now == Some(*b))));
                menu::panel(menu::list(items, Some(1), LIST_W, 420.0))
            });
            let period = anchored(period, list, Align::BesideTop, Message::Dismiss);
            out.push(if open { period.into() } else { tipped(period, "the wave's period\nfree: the drag sets it".into()) });
        }
        out
    }
}

/// A strip's small trigger: its value in caption type, a popover `which` opens beside it.
fn trigger<'a>(value: String, open: bool, which: Popup) -> Element<'a, Message> {
    button(container(text(value).type_size(theme::CAPTION - 1.0).wrapping(text::Wrapping::None)).center_x(Length::Fill))
        .width(Length::Fill)
        .padding([3, 0])
        .style(theme::trigger(open))
        .on_press(Message::Toggle(which))
        .into()
}

/// What several shapes have of one thing: all the same, or mixed.
#[derive(Clone, Debug, PartialEq)]
pub enum Common<T> {
    All(T),
    Mixed,
}

/// The common value of `v` (none: nothing to have one).
pub fn common<T: PartialEq>(mut v: impl Iterator<Item = T>) -> Option<Common<T>> {
    let first = v.next()?;
    Some(if v.all(|x| x == first) { Common::All(first) } else { Common::Mixed })
}

/// Whether shape `s` takes its own note per grid step and grid in the panel: one with note
/// handles (see `note_grips::takes`).
pub fn takes_aids(s: &Shape) -> bool {
    crate::model::note_grips::takes(s)
}

/// A hairline between a tool's own options and its aids.
pub(super) fn rule<'a>() -> Element<'a, Message> {
    container(space()).width(18).height(1).style(theme::hairline(theme::line_strong())).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::project::Store;
    use crate::model::shapes::{Anchor, Pt};

    fn app() -> Tangents {
        let mut a = Tangents::boot(None);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        a
    }

    /// The notes of shape `i` (start, length), as it plays.
    fn notes(a: &Tangents, i: usize) -> Vec<(i64, i64)> {
        a.notes_of(&a.canvas.shapes[i]).iter().map(|n| (n.key.start, n.key.length)).collect()
    }

    /// A level line from beat `t0` to `t1` drawn with the line tool, as the release adds it.
    fn line(a: &mut Tangents, t0: f64, t1: f64) {
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let s = a.stamped(Shape::new(a.studio.active, vec![Anchor::corner(Pt::new(t0, 0.0)), Anchor::corner(Pt::new(t1, 0.0))]), CanvasTool::Line);
        let mut all = a.canvas.shapes.clone();
        all.push(s);
        a.edit_shapes("draw", all);
    }

    #[test]
    fn a_shape_drawn_with_note_per_grid_step_keeps_one_note_a_step_after_the_toggle_goes_off() {
        let mut a = app();
        let step = a.steps().at(1);
        line(&mut a, 0.0, 1.0);
        assert_eq!(notes(&a, 0).len(), 1, "a held line: one note");
        let _ = a.update(Message::DrawAid(AidMsg::PerStep(CanvasTool::Line, true)));
        line(&mut a, 0.0, 1.0);
        let per = notes(&a, 1);
        assert_eq!(per.len() as i64, soundcraft_time::TICKS_PER_QUARTER / step, "one note a step");
        assert!(per.iter().all(|(_, l)| *l == step));
        assert!(a.canvas.shapes[1].per_step && !a.canvas.shapes[0].per_step, "the first shape is not changed");
        let _ = a.update(Message::DrawAid(AidMsg::PerStep(CanvasTool::Line, false)));
        assert_eq!(notes(&a, 1), per, "kept after the toggle goes off");
        assert!(!a.stamped(Shape::default(), CanvasTool::Line).per_step, "new shapes: off again");
        // Other tools keep theirs.
        assert!(!a.view.draw_aids.brush.per_step);
    }

    #[test]
    fn a_grid_of_its_own_sets_the_snap_and_the_shapes_step_while_the_global_grid_differs() {
        let mut a = app();
        let global = a.steps();
        assert_eq!(a.draw_steps(), global, "follow");
        let eighth = Grid { den: 8, triplet: false };
        let _ = a.update(Message::DrawAid(AidMsg::Grid(CanvasTool::Line, Some(eighth))));
        let _ = a.update(Message::DrawAid(AidMsg::PerStep(CanvasTool::Line, true)));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Line));
        let own = eighth.steps_in(a.studio.ticks_per_bar());
        assert_ne!(own, global);
        assert_eq!(a.draw_steps(), own, "the line snaps to its own");
        assert!((a.snap(Pt::new(0.3, 0.0)).t - 0.5).abs() < 1e-9, "on an eighth");
        line(&mut a, 0.0, 1.0);
        assert_eq!(a.canvas.shapes[0].grid.as_deref(), Some("1/8"));
        assert_eq!(notes(&a, 0), vec![(0, own.at(1)), (own.at(1), own.at(1))], "two eighths");
        // The brush follows the global grid still.
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        assert_eq!(a.draw_steps(), global);
        // Back to follow: new shapes as always; the one drawn keeps its grid.
        let _ = a.update(Message::DrawAid(AidMsg::Grid(CanvasTool::Line, None)));
        assert_eq!(a.canvas.shapes[0].grid.as_deref(), Some("1/8"));
        assert!(a.stamped(Shape::default(), CanvasTool::Line).grid.is_none());
    }

    #[test]
    fn the_wave_period_lock_sets_the_period_whatever_the_drag() {
        let mut a = app();
        let bar = a.bar_beats();
        let (from, to) = (Pt::new(0.0, 0.0), Pt::new(3.0, 4.0));
        assert!((a.draft_wave(from, to, None).period() - 3.0).abs() < 1e-9, "free: one cycle across the drag");
        let _ = a.update(Message::DrawAid(AidMsg::WavePeriod(Some(0.25))));
        for to in [Pt::new(3.0, 4.0), Pt::new(7.5, 2.0)] {
            assert!((a.draft_wave(from, to, None).period() - 0.25 * bar).abs() < 1e-9, "a quarter of a bar");
        }
        let _ = a.update(Message::DrawAid(AidMsg::WavePeriod(None)));
        assert!((a.draft_wave(from, to, None).period() - 3.0).abs() < 1e-9, "free again");
    }

    #[test]
    fn a_slide_works_on_notes_made_per_grid_step() {
        use crate::model::shapes::NoteMark;
        let mut a = app();
        let _ = a.update(Message::DrawAid(AidMsg::PerStep(CanvasTool::Line, true)));
        line(&mut a, 0.0, 1.0);
        let before = notes(&a, 0);
        assert!(before.len() >= 4);
        // A slide out of the first note over two steps: the second note is taken into it.
        let mut s = a.canvas.shapes[0].clone();
        let step = before[1].0 as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        s.anchors[0].note = Some(NoteMark { slide_out: Some(2.0 * step), ..NoteMark::default() });
        a.edit_shapes("slide", vec![s]);
        let s = &a.canvas.shapes[0];
        let g = crate::model::render::shape_notes(s, 0, &a.inst_scale(0), a.inst_steps(0), a.studio.total_ticks(), &crate::model::render::Open);
        assert!(g[0].slide[1] > 0.0, "the first note slides out");
        assert!(g[1].swallowed, "the next step's note taken into it");
        assert!(!g[2].swallowed);
        // Its handles: the swallowed one has none, the others keep theirs.
        assert_eq!(a.notes_of(s).len(), before.len() - 1);
    }

    #[test]
    fn the_aids_are_kept_in_the_prefs() {
        let root = crate::tempdir::TempDir::new("draw-aids");
        let boot = || Tangents::boot(Some(Store::new(root.to_path_buf())));
        let mut a = boot();
        assert!(a.view.draw_aids.is_default());
        let _ = a.update(Message::DrawAid(AidMsg::PerStep(CanvasTool::Curve, true)));
        let _ = a.update(Message::DrawAid(AidMsg::Grid(CanvasTool::Brush, Some(Grid { den: 16, triplet: true }))));
        let _ = a.update(Message::DrawAid(AidMsg::WavePeriod(Some(2.0))));
        let kept = Store::new(root.to_path_buf()).prefs().draw_aids;
        assert_eq!(kept, a.view.draw_aids);
        drop(a);
        let b = boot();
        assert!(b.view.draw_aids.curve.per_step && !b.view.draw_aids.line.per_step);
        assert_eq!(b.view.draw_aids.brush.grid(), Some(Grid { den: 16, triplet: true }));
        assert_eq!(b.view.draw_aids.wave_period, Some(2.0));
    }

    #[test]
    fn every_drawing_tool_has_its_strip_with_the_aids() {
        let mut a = app();
        for t in [CanvasTool::Brush, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Wave] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert!(a.submenu().is_some(), "{t:?}");
            assert_eq!(a.aid_controls(t).len(), if t == CanvasTool::Wave { 3 } else { 2 }, "{t:?}");
        }
        for t in [CanvasTool::Select, CanvasTool::Block, CanvasTool::Knife] {
            assert!(a.aid_controls(t).is_empty(), "{t:?}");
        }
    }
}

#[cfg(test)]
mod old_tests {
    use super::*;
    use crate::app::Projects;
    use crate::model::project::Store;
    use crate::model::shapes::{Anchor, Pt};

    fn mix(a: &Tangents) -> Vec<f32> {
        let end = a.studio.samples_at(a.studio.total_ticks());
        soundcraft_mix::render_range(a.studio.engine.session(), soundcraft_time::Range::new(0, end), 512).into_iter().next().unwrap_or_default()
    }

    #[test]
    fn an_old_project_loads_and_bounces_bit_for_bit_whatever_the_aids() {
        let root = crate::tempdir::TempDir::new("draw-aids-old");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        // Shapes as an old project saved them: no aids' fields.
        let shapes = vec![
            Shape::new(0, vec![Anchor::corner(Pt::new(0.0, 0.0)), Anchor::corner(Pt::new(2.0, 0.0))]),
            Shape::new(0, vec![Anchor::corner(Pt::new(2.0, 1.0)), Anchor::corner(Pt::new(4.0, 5.0))]),
        ];
        let json = serde_json::to_string(&shapes).unwrap();
        assert!(!json.contains("per_step") && !json.contains("\"grid\""));
        a.edit_shapes("old", serde_json::from_str(&json).unwrap());
        let (notes, before) = (a.studio.rendered(), mix(&a));
        assert!(before.iter().any(|v| v.abs() > 1e-4), "it plays");
        // Every aid on: the shapes there are not changed.
        for t in [CanvasTool::Brush, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Wave] {
            let _ = a.update(Message::DrawAid(AidMsg::PerStep(t, true)));
            let _ = a.update(Message::DrawAid(AidMsg::Grid(t, Some(Grid { den: 8, triplet: true }))));
        }
        let _ = a.update(Message::DrawAid(AidMsg::WavePeriod(Some(1.0))));
        assert_eq!(a.studio.rendered(), notes);
        assert_eq!(mix(&a), before, "bit for bit");
        // Saved and opened again: the same shapes, notes and mixdown, nothing to repair.
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let b = Tangents::with(again, p2);
        assert_eq!(b.canvas.shapes, a.canvas.shapes);
        assert_eq!(b.studio.rendered(), notes);
        assert_eq!(mix(&b), before, "bit for bit");
        assert!(!b.studio.engine.can_undo(), "no repair step");
    }
}
