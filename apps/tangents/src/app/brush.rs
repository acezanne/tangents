//! The brush's smoothing: new strokes get it (10 % unless set otherwise) as the shape's own
//! "smooth" (see `model::tidy`), so the shape keeps its drawing and its panel's smooth slider
//! back at 0 shows the stroke as drawn. While the brush is the canvas tool, its submenu (see
//! `tools`) has a slider to set it; it is app-wide, kept in the prefs when the slider is let go.
//!
//! Beside it, the brush's expression (0 unless set: "off") and its tip (round, or a flat nib at
//! an angle): a stroke keeps the speed it was drawn at as its thickness, and the expression is
//! how much of that (and of the nib's angle) shows and plays (see `model::ink`). Both go to new
//! strokes only, as the shape's own; the shape's panel changes them afterwards.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::ink::NIBS;
use crate::model::project::Prefs;
use crate::model::tidy::BRUSH_SMOOTH;
use super::tools::{Dir, tipped};
use crate::state::{CanvasTool, Editor};
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use iced::widget::{column, container, row, slider, space, text, vertical_slider};
use iced::{Alignment, Element, Length};

/// The sliders' own length across; in a short row the shorter one. Upright, in the strip.
const SLIDER_W: f32 = 84.0;
const SLIDER_NARROW: f32 = 44.0;
const SLIDER_UP: f32 = 64.0;

/// The brush smoothing the prefs keep (the default without prefs or a value).
pub(super) fn saved(prefs: Option<&Prefs>) -> f32 {
    prefs.and_then(|p| p.brush_smooth).map_or(BRUSH_SMOOTH, |v| v.clamp(0.0, 1.0))
}

/// The brush expression and tip the prefs keep (0 and round without prefs or values).
pub(super) fn saved_ink(prefs: Option<&Prefs>) -> (f32, Option<f32>) {
    let expression = prefs.and_then(|p| p.brush_expression).map_or(0.0, |v| v.clamp(0.0, 1.0));
    (expression, prefs.and_then(|p| p.brush_tip).map(|d| d.rem_euclid(180.0)))
}

/// The amount as the pop-out shows it.
fn words(v: f32) -> String {
    if v <= 0.0 { "off".into() } else { format!("{:.0} %", v * 100.0) }
}

impl Tangents {
    /// The slider was let go: the brush's smoothing kept in the prefs.
    pub(super) fn keep_brush_smooth(&mut self) {
        let v = self.view.brush_smooth;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.brush_smooth != Some(v) {
                prefs.brush_smooth = Some(v);
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// The brush's expression or tip changed: kept in the prefs.
    pub(super) fn keep_brush_ink(&mut self) {
        let (v, tip) = (self.view.brush_expression, self.view.brush_tip);
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            let want = ((v > 0.0).then_some(v), tip);
            if (prefs.brush_expression, prefs.brush_tip) != want {
                (prefs.brush_expression, prefs.brush_tip) = want;
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// The brush's submenu (see `tools`): smoothing and expression, each a slider with its
    /// value, and the tip. Down the strip beside the rail: an icon over an upright slider over
    /// its number (the tooltip says what it is); across: a word or an icon before a slider.
    pub(super) fn brush_menu(&self, dir: Dir) -> Element<'_, Message> {
        let (v, x) = (self.view.brush_smooth, self.view.brush_expression);
        // The tip shows only with some expression: faint until then.
        let quiet = x <= 0.0;
        let across = dir != Dir::Down;
        let tip_words = |w: &str, v: f32| format!("{w}  {}", words(v));
        if !across {
            let group = |glyph: Icon, s: Element<'static, Message>, v: f32, name: &str| {
                let c = column![icon(glyph, 15.0, theme::text_dim()), s, text(short(v)).type_size(theme::CAPTION - 1.0).color(theme::text_dim())]
                    .spacing(4)
                    .align_x(Alignment::Center);
                tipped(c, tip_words(name, v), false)
            };
            let upright = |v: f32, on: fn(f32) -> Message, done: Message| -> Element<'static, Message> {
                vertical_slider(0.0..=1.0, v, on).step(0.01_f32).on_release(done).height(SLIDER_UP).width(16).style(theme::thin_slider).into()
            };
            let rule = || container(space()).width(18).height(1).style(theme::hairline(theme::line_strong()));
            let nibs = tipped(crate::ui::nib::picker(&NIBS, self.view.brush_tip, quiet, true, Message::BrushTip), "tip".into(), false);
            return column![
                group(Icon::Smooth, upright(v, Message::BrushSmooth, Message::BrushSmoothDone), v, "smooth"),
                rule(),
                group(Icon::Expression, upright(x, Message::BrushExpression, Message::BrushExpressionDone), x, "expression"),
                rule(),
                nibs
            ]
            .spacing(8)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .into();
        }
        let labels = dir == (Dir::Across { labels: true });
        let w = if labels { SLIDER_W } else { SLIDER_NARROW };
        let s = slider(0.0..=1.0, v, Message::BrushSmooth).step(0.01_f32).on_release(Message::BrushSmoothDone).width(w).style(theme::thin_slider);
        let e =
            slider(0.0..=1.0, x, Message::BrushExpression).step(0.01_f32).on_release(Message::BrushExpressionDone).width(w).style(theme::thin_slider);
        let tip = crate::ui::nib::picker(&NIBS, self.view.brush_tip, quiet, false, Message::BrushTip);
        let rule = || container(space()).width(1).height(12).style(theme::hairline(theme::line_strong()));
        if !labels {
            // Short of room: icons for the words, the amounts in the tooltips.
            let icon_w = |glyph: Icon| icon(glyph, 15.0, theme::text_dim());
            return row![
                tipped(row![icon_w(Icon::Smooth), s].spacing(6).align_y(Alignment::Center), tip_words("smooth", v), true),
                rule(),
                tipped(row![icon_w(Icon::Expression), e].spacing(6).align_y(Alignment::Center), tip_words("expression", x), true),
                rule(),
                tipped(tip, "tip".into(), true)
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into();
        }
        let label = |w: &'static str| text(w).type_size(theme::CAPTION).color(theme::text_dim());
        let value = |v: f32| container(text(words(v)).type_size(theme::CAPTION).color(theme::text())).width(30);
        row![label("smooth"), s, value(v), rule(), label("expression"), e, value(x), rule(), label("tip"), tip].spacing(8).align_y(Alignment::Center).into()
    }
}

/// The amount as the vertical strip shows it, under its slider: a bare number.
fn short(v: f32) -> String {
    if v <= 0.0 { "off".into() } else { format!("{:.0}", v * 100.0) }
}

/// Made-up strokes for the look-only instance (`msg=ink`): a wave drawn slow, quick and slow
/// again (round tip), and a looping calligraphy stroke with a flat nib at 45°, both at the
/// brush's expression 80 % (also the brush's own now, with that nib; the brush is the tool).
pub(super) fn look_ink(app: &mut Tangents) {
    let _ = app.update(Message::SetEditor(Editor::Canvas));
    let _ = app.update(Message::SetCanvasTool(CanvasTool::Brush));
    app.view.brush_expression = 0.8;
    let top = crate::model::notes::RULER_H;
    let x0 = crate::model::viewport::GUTTER + 40.0;
    // A wave: slow at its ends, quick in its middle.
    let (mut pts, mut times, mut t) = (Vec::new(), Vec::new(), 0.0_f32);
    for i in 0..=90 {
        let u = i as f32 / 90.0;
        pts.push(iced::Point::new(x0 + 340.0 * u, top + 70.0 + 34.0 * (u * std::f32::consts::TAU * 1.5).sin()));
        times.push(t);
        // Seconds a step: 40 ms at the ends, 4 ms in the middle.
        t += 0.004 + 0.036 * (2.0 * u - 1.0).powi(2);
    }
    app.view.brush_tip = None;
    let wave = app.brush_shape(&pts, &times, false);
    // A cursive line of loops, at an even pace: the nib alone swings it thick and thin.
    let (mut pts, mut times) = (Vec::new(), Vec::new());
    for i in 0..=160 {
        let u = i as f32 / 160.0;
        let a = u * std::f32::consts::TAU * 3.0;
        pts.push(iced::Point::new(x0 + 40.0 + 300.0 * u - 26.0 * a.sin(), top + 150.0 + 28.0 * a.cos()));
        times.push(u * 1.6);
    }
    app.view.brush_tip = Some(45.0);
    let loops = app.brush_shape(&pts, &times, false);
    let mut all = app.canvas.shapes.clone();
    all.extend([wave, loops]);
    app.edit_shapes("look-ink", all);
    app.view.shape_sel.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::shapes::Shape;
    use crate::model::tidy::Tidy;
    use iced::Point;

    fn app() -> Tangents {
        let mut a = Tangents::boot(None);
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        a
    }

    /// A wobbly stroke across the canvas (screen points).
    fn stroke() -> Vec<Point> {
        (0..60).map(|i| Point::new(120.0 + i as f32 * 6.0, 200.0 + if i % 2 == 0 { 0.0 } else { 14.0 } + i as f32)).collect()
    }

    #[test]
    fn new_strokes_get_ten_percent_and_zero_gives_the_drawing_back() {
        let a = app();
        assert!((a.view.brush_smooth - 0.1).abs() < 1e-6, "the default");
        let s = a.brush_shape(&stroke(), &[], true);
        let t = s.tidy.as_deref().cloned().expect("smoothed");
        assert!((t.smooth - 0.1).abs() < 1e-6 && t.simplify == 0.0);
        assert_ne!(s.anchors, t.base, "the smoothing shows");
        // The shape's own smooth back at 0 (its panel's slider): the stroke as drawn.
        let raw = crate::model::tidy::tidy(&s, Some(0.0), None);
        assert_eq!(raw.anchors, t.base, "exactly the drawing");
        assert!(raw.tidy.is_none());
        // And up again from there: as it was.
        assert_eq!(crate::model::tidy::tidy(&raw, Some(0.1), None).anchors, s.anchors);
        assert_eq!(Tidy::of(&s), t, "its panel reads 10 %");
    }

    #[test]
    fn the_slider_sets_what_new_strokes_get_not_the_shapes_there() {
        let mut a = app();
        let old = a.brush_shape(&stroke(), &[], true);
        a.edit_shapes("setup", vec![old.clone()]);
        let _ = a.update(Message::BrushSmooth(0.6));
        let _ = a.update(Message::BrushSmoothDone);
        assert_eq!(a.canvas.shapes, vec![old], "the shapes there keep theirs");
        let new: Shape = a.brush_shape(&stroke(), &[], true);
        assert_eq!(new.tidy.as_ref().map(|t| t.smooth), Some(0.6));
        // At 0: no smoothing at all.
        let _ = a.update(Message::BrushSmooth(0.0));
        assert!(a.brush_shape(&stroke(), &[], true).tidy.is_none());
        let _ = a.update(Message::BrushSmooth(7.0));
        assert_eq!(a.view.brush_smooth, 1.0, "kept in range");
    }

    #[test]
    fn the_submenu_is_there_with_the_brush_and_the_wave_only() {
        use super::super::tools::Dir;
        let mut a = app();
        assert!(a.submenu(Dir::Down).is_some());
        for t in [CanvasTool::Select, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Wave] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert_eq!(a.submenu(Dir::Down).is_some(), t == CanvasTool::Wave, "{t:?}");
        }
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        assert!(a.submenu(Dir::Across { labels: true }).is_some());
        a.view.editor = Editor::Roll;
        assert!(a.submenu(Dir::Down).is_none(), "not with the piano roll");
    }

    #[test]
    fn the_prefs_keep_it_app_wide() {
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("brush-smooth");
        let boot = || Tangents::boot(Some(Store::new(root.to_path_buf())));
        let mut a = boot();
        assert!((a.view.brush_smooth - BRUSH_SMOOTH).abs() < 1e-6, "none kept: the default");
        assert!((saved(None) - BRUSH_SMOOTH).abs() < 1e-6);
        let _ = a.update(Message::BrushSmooth(0.35));
        assert_eq!(Store::new(root.to_path_buf()).prefs().brush_smooth, None, "not kept while held");
        let _ = a.update(Message::BrushSmoothDone);
        assert_eq!(Store::new(root.to_path_buf()).prefs().brush_smooth, Some(0.35), "kept when let go");
        drop(a);
        assert_eq!(boot().view.brush_smooth, 0.35, "the next start has it");
        assert_eq!(Prefs::default().brush_smooth, None, "nothing in a fresh file");
    }

    /// A stroke across the canvas, quick for its first half and slow for its second: (points,
    /// seconds).
    fn timed() -> (Vec<Point>, Vec<f32>) {
        let (mut pts, mut times) = (Vec::new(), Vec::new());
        let (mut x, mut t) = (120.0_f32, 0.0_f32);
        for i in 0..80 {
            pts.push(Point::new(x, 220.0 + (i as f32 * 0.2).sin() * 30.0));
            times.push(t);
            x += if i < 40 { 14.0 } else { 3.0 };
            t += 0.012;
        }
        (pts, times)
    }

    #[test]
    fn every_new_stroke_keeps_its_speed_and_takes_the_brush_expression_and_tip() {
        let mut a = app();
        assert_eq!((a.view.brush_expression, a.view.brush_tip), (0.0, None), "off and round unless set");
        let (pts, times) = timed();
        let s = a.brush_shape(&pts, &times, true);
        let ink = s.ink.as_deref().expect("kept at 0 too");
        assert!(ink.amount == 0.0 && !ink.shows() && ink.nib.is_none());
        let (head, tail) = ink.speed.split_at(ink.speed.len() / 2);
        assert!(head.iter().sum::<f32>() < tail.iter().sum::<f32>(), "quick first: thinner");
        // The smoothing (and the shape's own smooth back at 0) keeps it.
        assert_eq!(crate::model::tidy::tidy(&s, Some(0.0), None).ink, s.ink);
        let _ = a.update(Message::BrushExpression(0.8));
        let _ = a.update(Message::BrushExpressionDone);
        let _ = a.update(Message::BrushTip(Some(45.0)));
        let ink = a.brush_shape(&pts, &times, true).ink.expect("ink");
        assert_eq!((ink.amount, ink.nib), (0.8, Some(45.0)));
        // While drawn, the preview has it already.
        a.canvas.drag = Some(super::super::canvas::CanvasDrag::Brush { pts: pts.clone(), times: times.clone(), from: std::time::Instant::now() });
        assert!(a.draft().is_some_and(|d| crate::model::ink::along(&d).is_some()));
        a.canvas.drag = None;
    }

    #[test]
    fn a_strokes_expression_changes_its_notes_one_undo_step_and_survives_a_reopen() {
        use crate::app::Projects;
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("brush-ink");
        let (studio, projects, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let mut a = Tangents::with(studio, projects);
        let _ = a.update(Message::Roll(crate::ui::piano_roll::RollInput::Resized(iced::Size::new(1000.0, 600.0))));
        let _ = a.update(Message::SetEditor(Editor::Canvas));
        // Drawn quickly all along: thin.
        let pts: Vec<Point> = (0..60).map(|i| Point::new(120.0 + i as f32 * 12.0, 200.0 + i as f32 * 2.0)).collect();
        let times: Vec<f32> = (0..60).map(|i| i as f32 * 0.004).collect();
        let s = a.brush_shape(&pts, &times, true);
        a.edit_shapes("draw", vec![s]);
        let by_start = |a: &Tangents| {
            let mut v: Vec<crate::model::notes::NoteKey> = a.studio.rendered().into_iter().map(|r| r.key).collect();
            v.sort_by_key(|k| k.start);
            v
        };
        let before = by_start(&a);
        assert!(before.len() > 2);
        let plain = Shape { ink: None, ..a.canvas.shapes[0].clone() };
        assert_eq!(
            a.studio.rendered(),
            crate::app::canvas::render_for(&a.studio, &[plain], a.view.grid, &a.projects.meta.tracks),
            "at 0: as without"
        );
        a.view.shape_sel = vec![0];
        for v in [0.5, 1.0] {
            let _ = a.update(Message::Tip(super::super::tips::TipMsg::Expression(v)));
        }
        let _ = a.update(Message::Tip(super::super::tips::TipMsg::Done));
        let after = by_start(&a);
        assert_eq!(after.len(), before.len());
        assert!(after.iter().zip(&before).all(|(x, y)| x.start == y.start && x.length < y.length), "shorter");
        assert!(after.windows(2).all(|w| w[0].end() < w[1].start), "gaps between them");
        let _ = a.update(Message::Undo);
        assert_eq!(by_start(&a), before, "the drag, one undo step");
        assert_eq!(a.canvas.shapes[0].ink.as_ref().map(|i| i.amount), Some(0.0));
        let _ = a.update(Message::Redo);
        assert_eq!(by_start(&a), after);
        // The tip: an undo step of its own.
        let _ = a.update(Message::Tip(super::super::tips::TipMsg::Nib(Some(90.0))));
        assert_eq!(a.canvas.shapes[0].ink.as_ref().and_then(|i| i.nib), Some(90.0));
        let _ = a.update(Message::Undo);
        assert_eq!(a.canvas.shapes[0].ink.as_ref().map(|i| (i.nib, i.amount)), Some((None, 1.0)));
        // Saved and opened again: the same shape and notes, nothing to repair.
        let notes = a.studio.rendered();
        a.projects.save(&mut a.studio).unwrap();
        let (again, p2, _) = Projects::boot(Some(Store::new(root.to_path_buf())));
        let b = Tangents::with(again, p2);
        assert_eq!(b.canvas.shapes, a.canvas.shapes);
        assert_eq!(b.studio.rendered(), notes);
        assert!(!b.studio.engine.can_undo(), "no repair step");
    }

    #[test]
    fn the_prefs_keep_the_expression_and_tip() {
        use crate::model::project::Store;
        let root = crate::tempdir::TempDir::new("brush-ink-prefs");
        let boot = || Tangents::boot(Some(Store::new(root.to_path_buf())));
        let mut a = boot();
        let _ = a.update(Message::BrushExpression(0.4));
        assert_eq!(Store::new(root.to_path_buf()).prefs().brush_expression, None, "not kept while held");
        let _ = a.update(Message::BrushExpressionDone);
        let _ = a.update(Message::BrushTip(Some(135.0)));
        let p = Store::new(root.to_path_buf()).prefs();
        assert_eq!((p.brush_expression, p.brush_tip), (Some(0.4), Some(135.0)));
        drop(a);
        let b = boot();
        assert_eq!((b.view.brush_expression, b.view.brush_tip), (0.4, Some(135.0)), "the next start has them");
        assert_eq!(saved_ink(None), (0.0, None));
    }
}
