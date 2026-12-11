//! The brush's smoothing: new strokes get it (10 % unless set otherwise) as the shape's own
//! "smooth" (see `model::tidy`), so the shape keeps its drawing and its panel's smooth slider
//! back at 0 shows the stroke as drawn. While the brush is the canvas tool, a small slider pops
//! out of the rail to the right of the brush's button to set it; it is app-wide, kept in the
//! prefs when the slider is let go.

use super::{Message, Tangents};
use crate::model::project::Prefs;
use crate::model::tidy::BRUSH_SMOOTH;
use crate::state::{CANVAS_TOOLS, CanvasTool, Editor};
use crate::ui::theme;
use iced::widget::{container, opaque, pin, row, slider, space, text};
use iced::{Alignment, Element, Length};

/// The slider's own length.
const SLIDER_W: f32 = 84.0;

/// The brush smoothing the prefs keep (the default without prefs or a value).
pub(super) fn saved(prefs: Option<&Prefs>) -> f32 {
    prefs.and_then(|p| p.brush_smooth).map_or(BRUSH_SMOOTH, |v| v.clamp(0.0, 1.0))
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

    /// Whether the pop-out shows: the brush is the canvas' tool and the rail is there (not the
    /// history's timeline, not a session's page or the arrangement).
    pub(super) fn brush_popout_shown(&self) -> bool {
        self.view.editor == Editor::Canvas
            && self.view.canvas_tool == CanvasTool::Brush
            && self.hist.rewind.is_none()
            && self.sess.arr.is_none()
            && self.sess.page.is_none()
    }

    /// The pop-out as a layer over the window, beside the brush's button in the rail; an empty
    /// layer while it is not shown (always a layer there, so the ones above keep their state).
    pub(super) fn brush_popout(&self) -> Element<'_, Message> {
        if !self.brush_popout_shown() {
            return space().into();
        }
        let v = self.view.brush_smooth;
        let s =
            slider(0.0..=1.0, v, Message::BrushSmooth).step(0.01_f32).on_release(Message::BrushSmoothDone).width(SLIDER_W).style(theme::thin_slider);
        let body = row![
            text("smooth").size(theme::CAPTION).color(theme::text_dim()),
            s,
            container(text(words(v)).size(theme::CAPTION).color(theme::text())).width(30),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let pill = container(body).padding([0, 12]).height(theme::RAIL_BUTTON).center_y(theme::RAIL_BUTTON).style(theme::popover);
        let (x, y) = popout_at();
        // Opaque: a press on the pill is its own, never the canvas' under it.
        pin(opaque(pill)).x(x).y(y).width(Length::Fill).height(Length::Fill).into()
    }
}

/// Where the pop-out goes in the window: just right of the rail, level with the brush's button
/// (laid out as `view::rail` lays the rail out).
pub(super) fn popout_at() -> (f32, f32) {
    let rail_top = theme::TOOLBAR_TOP + theme::TOOLBAR_H + theme::GAP;
    // The editor switch and its divider (1 high, 4 above and below) come first when shown.
    let switch = if crate::state::ROLL_VIEW { 2.0 * (theme::RAIL_BUTTON + 4.0) + 9.0 + 4.0 } else { 0.0 };
    let before = CANVAS_TOOLS.iter().position(|t| t.0 == CanvasTool::Brush).unwrap_or(0) as f32;
    let y = rail_top + 6.0 + switch + before * (theme::RAIL_BUTTON + 4.0);
    (theme::OUTER + theme::RAIL_W + 6.0, y)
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
        let s = a.brush_shape(&stroke(), true);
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
        let old = a.brush_shape(&stroke(), true);
        a.edit_shapes("setup", vec![old.clone()]);
        let _ = a.update(Message::BrushSmooth(0.6));
        let _ = a.update(Message::BrushSmoothDone);
        assert_eq!(a.canvas.shapes, vec![old], "the shapes there keep theirs");
        let new: Shape = a.brush_shape(&stroke(), true);
        assert_eq!(new.tidy.as_ref().map(|t| t.smooth), Some(0.6));
        // At 0: no smoothing at all.
        let _ = a.update(Message::BrushSmooth(0.0));
        assert!(a.brush_shape(&stroke(), true).tidy.is_none());
        let _ = a.update(Message::BrushSmooth(7.0));
        assert_eq!(a.view.brush_smooth, 1.0, "kept in range");
    }

    #[test]
    fn the_pop_out_is_there_with_the_brush_only() {
        let mut a = app();
        assert!(a.brush_popout_shown());
        for t in [CanvasTool::Select, CanvasTool::Line, CanvasTool::Curve, CanvasTool::Wave] {
            let _ = a.update(Message::SetCanvasTool(t));
            assert!(!a.brush_popout_shown(), "{t:?}");
        }
        let _ = a.update(Message::SetCanvasTool(CanvasTool::Brush));
        assert!(a.brush_popout_shown());
        a.view.editor = Editor::Roll;
        assert!(!a.brush_popout_shown(), "not with the piano roll");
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
}
