//! The arrangement's zoom, and its corner controls.
//!
//! Across, one zoom for every lane (the shared `Viewport`: points per beat). Up and down, one
//! factor (`View::v_zoom`) for the canvas' line spacing, the piano roll's rows and the drum
//! rows. Both are view settings: kept in the tangents file, never undo steps.
//!
//! In the bottom-left corner: a vertical slider (vertical zoom) over "fit", and beside "fit" a
//! horizontal slider (horizontal zoom), then the button of the picture behind the window. The sliders run on a log
//! scale, so each step looks alike. Horizontal zoom keeps the playhead where it is when it is in
//! view, else the middle of the view; vertical zoom keeps the middle of the canvas or piano roll.
//! The gestures (cmd/ctrl + scroll, cmd + / −) change the same values, so the sliders follow
//! them. "Fit" shows the whole arrangement across, and up and down the pitches in use on the
//! editor shown; it leaves the drum and audio tracks' heights as they are (the drum rows keep
//! the factor the slider last set, `View::drum_v`).

use super::{Message, Tangents};
use crate::model::canvas::row_h_for;
use crate::model::drums::{HEADER_H, ROW_H};
use crate::model::notes::{NoteKey, RULER_H, initial_range};
use crate::model::project::Visual;
use crate::model::project::Zoom;
use crate::model::viewport::{GUTTER, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT, grid_room};
use crate::state::Editor;
use crate::ui::icons::Icon;
use crate::ui::menu;
use crate::ui::theme;
use iced::widget::{button, column, container, row, slider, space, text, vertical_slider};
use iced::{Alignment, Element, Length};

/// The picture's button: this much further from the horizontal slider than the slider's gaps.
const SWITCH_GAP: f32 = 6.0;

/// The vertical factor's range.
pub const V_MIN: f32 = 0.5;
pub const V_MAX: f32 = 3.0;
/// The piano roll's row height at factor 1.
pub const ROLL_ROW_H: f32 = 18.0;
/// The sliders' travel.
const H_SLIDER_W: f32 = 88.0;
const V_SLIDER_H: f32 = 72.0;

/// `h` and `v` within their ranges.
pub fn clamp(h: f32, v: f32) -> (f32, f32) {
    let ok = |x: f32, d: f32| if x.is_finite() { x } else { d };
    (ok(h, crate::model::viewport::DEFAULT_PX_PER_BEAT).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT), ok(v, 1.0).clamp(V_MIN, V_MAX))
}

pub fn roll_row_h(v: f32) -> f32 {
    (ROLL_ROW_H * v).clamp(8.0, 48.0)
}

pub fn drum_row_h(v: f32) -> f32 {
    (ROW_H * v).clamp(10.0, 40.0)
}

/// The canvas' line spacing in an editor `view_h` tall with `degrees` a scale.
pub fn canvas_row_h(view_h: f32, degrees: i64, v: f32) -> f32 {
    (row_h_for(view_h, degrees) * v).clamp(3.0, 64.0)
}

/// A value on a log scale from `lo` to `hi` as a slider position 0 to 1, and back.
fn pos(x: f32, lo: f32, hi: f32) -> f32 {
    ((x / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

fn at(t: f32, lo: f32, hi: f32) -> f32 {
    lo * (hi / lo).powf(t.clamp(0.0, 1.0))
}

impl Tangents {
    /// The drum rows' height: the vertical factor's as the slider or a gesture last set it
    /// ("fit" leaves the drums as they are).
    pub(super) fn drum_row_h(&self) -> f32 {
        drum_row_h(self.view.drum_v)
    }

    /// The canvas' line spacing at the editor's height now.
    pub(super) fn canvas_row_h_now(&self) -> f32 {
        canvas_row_h(self.view.roll_size.height, self.scale_map().len(), self.view.v_zoom)
    }

    pub(super) fn zoom_msg(&mut self, m: &Message) {
        match m {
            Message::ZoomH(t) => self.set_h_zoom(at(*t, MIN_PX_PER_BEAT, MAX_PX_PER_BEAT)),
            Message::ZoomV(t) => self.set_v_zoom(at(*t, V_MIN, V_MAX)),
            Message::ZoomFit => self.fit_zoom(),
            _ => {}
        }
    }

    /// Points per beat `ppb`, about the playhead when it is in view, else the view's middle.
    pub(super) fn set_h_zoom(&mut self, ppb: f32) {
        let total = self.studio.total_ticks();
        let grid_w = self.view.block(total).grid_w;
        let head = self.view.vp.x_of(self.head_ticks());
        let anchor = if (GUTTER..=GUTTER + grid_w).contains(&head) { head } else { GUTTER + grid_w / 2.0 };
        let (ppb, _) = clamp(ppb, 1.0);
        self.view.vp = self.view.vp.zoomed_at(anchor, ppb / self.view.vp.px_per_beat, total, self.view.avail());
        self.save_zoom();
    }

    /// The vertical factor `v`, keeping the middle of the canvas and of the piano roll where it is.
    pub(super) fn set_v_zoom(&mut self, v: f32) {
        let (_, v) = clamp(1.0, v);
        let h = self.view.roll_size.height;
        let mid = RULER_H + (h - RULER_H).max(0.0) / 2.0;
        // The canvas: the degree under the middle stays there.
        let d = self.canvas_view().d_at(mid);
        // The piano roll: the row under the middle stays there.
        let rows = (mid - RULER_H + self.view.scroll_y) / self.view.row_h;
        self.view.v_zoom = v;
        self.view.drum_v = v;
        self.view.row_h = roll_row_h(v);
        if h > RULER_H {
            self.view.canvas_row_h = self.canvas_row_h_now();
            let cv = self.canvas_view();
            self.view.canvas_scroll_y = (self.view.canvas_scroll_y + cv.y_of(d) - mid).clamp(0.0, cv.max_scroll_y(h));
            self.view.scroll_y = (rows * self.view.row_h - (mid - RULER_H)).clamp(0.0, self.view.roll().max_scroll_y(h));
        }
        self.save_zoom();
    }

    pub(super) fn save_zoom(&mut self) {
        self.projects.set_zoom(Zoom { h: self.view.vp.px_per_beat, v: self.view.v_zoom, drums: Some(self.view.drum_v) });
    }

    /// The whole arrangement across; up and down the largest factor that shows the pitches in
    /// use on the editor shown with the drum and audio tracks under it as they are (their
    /// heights are left alone).
    pub(super) fn fit_zoom(&mut self) {
        let total = self.studio.total_ticks();
        let beats = total as f32 / self.studio.ticks_per_beat().max(1) as f32;
        let room = grid_room(self.view.avail()) - 8.0;
        if beats > 0.0 && room > 0.0 {
            let (ppb, _) = clamp(room / beats, 1.0);
            self.view.vp = crate::model::viewport::Viewport { px_per_beat: ppb, scroll_x: 0.0 }.clamped(total, self.view.avail());
        }
        let v = self.fitting_v();
        self.view.v_zoom = v;
        self.view.row_h = roll_row_h(v);
        // Centred on what is in use once the editor has its new height (see the resize).
        self.view.canvas_centre = true;
        self.view.needs_centre = true;
        let h = self.fitted_editor_h(v);
        if h > RULER_H {
            self.view.canvas_row_h = canvas_row_h(h, self.scale_map().len(), v);
            self.centre_on_use(h);
        }
        self.save_zoom();
    }

    /// The vertical factor "fit" picks (see [`Tangents::fit_zoom`]).
    pub(super) fn fitting_v(&self) -> f32 {
        let editors = self.editors_h.get();
        if editors <= 0.0 {
            return self.view.v_zoom;
        }
        let canvas = self.view.editor == Editor::Canvas;
        let n = self.scale_map().len();
        let span = if canvas {
            let (lo, hi) = self.degrees_in_use();
            (hi - lo).max(1.0) as f32
        } else {
            let (lo, hi) = self.pitches_in_use();
            f32::from(hi.saturating_sub(lo)) + 1.0
        };
        let mut v = V_MAX;
        while v > V_MIN {
            let h = self.fitted_editor_h(v);
            let drums_fit = h >= super::view::MIN_EDITOR_H;
            let editor_fits = if canvas {
                span * canvas_row_h(h, n, v) + 2.0 * crate::model::canvas::PAD + RULER_H <= h
            } else {
                span * roll_row_h(v) + RULER_H <= h
            };
            if drums_fit && editor_fits {
                return v;
            }
            v *= 0.97;
        }
        V_MIN
    }

    /// The canvas or piano roll's height at factor `v` with the drums as they are and all
    /// showing (the editors' column less the chord field, the lane, and the drums).
    fn fitted_editor_h(&self, v: f32) -> f32 {
        let mut fixed = self.chords_h() + self.tools_row_h();
        if self.view.editor != Editor::Canvas {
            fixed += crate::model::automation::HEADER_H + if self.view.lane_open { crate::model::automation::LANE_H } else { 0.0 };
        }
        let _ = v;
        self.editors_h.get() - fixed - self.drums_natural_h(self.drum_row_h())
    }

    /// The drum and audio tracks' height, every row shown, rows `row_h` high.
    pub(super) fn drums_natural_h(&self, row_h: f32) -> f32 {
        let audio: f32 = self.audio.iter().map(|a| HEADER_H + crate::ui::audio_lane::height(self.view.folded_audio.contains(&a.track.0))).sum();
        let drums: f32 = self
            .studio
            .drum_tracks()
            .iter()
            .map(|d| HEADER_H + crate::ui::drums::height(self.view.folded_drums.contains(&d.track.0), self.drum_rows(d.track).len(), row_h))
            .sum();
        audio + drums
    }

    /// The canvas degrees the shapes and generated notes span (the root octave if none).
    fn degrees_in_use(&self) -> (f64, f64) {
        let n = self.scale_map().len() as f64;
        let marks = self.generated_marks();
        self.canvas
            .shapes
            .iter()
            .filter_map(crate::model::shapes::Shape::bounds)
            .map(|(_, _, lo, hi)| (lo, hi))
            .chain(marks.iter().map(|m| (m.degree, m.degree)))
            .fold(None, |acc: Option<(f64, f64)>, (lo, hi)| Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi)))))
            .unwrap_or((-0.25 * n, 1.25 * n))
    }

    /// The piano roll's pitches in use (drawn, rendered and generated notes).
    fn pitches_in_use(&self) -> (u8, u8) {
        let generated = self.shown_generated(self.studio.synth);
        let all: Vec<NoteKey> = self
            .notes
            .iter()
            .chain(&self.ghosts)
            .copied()
            .chain(generated.iter().map(|g| NoteKey { pitch: g.pitch, start: g.start, length: g.length }))
            .collect();
        initial_range(&all)
    }

    /// Centres the canvas and the piano roll, `h` tall, on what is in use.
    fn centre_on_use(&mut self, h: f32) {
        let (lo, hi) = self.degrees_in_use();
        self.view.canvas_scroll_y = self.canvas_view().centred_on(lo, hi, h);
        let (lo, hi) = self.pitches_in_use();
        self.view.scroll_y = self.view.roll().centred_on(lo, hi, h);
    }

    /// The bottom-left corner: the vertical zoom over "fit", the horizontal zoom beside it, then
    /// the picture's button.
    pub(super) fn zoom_corner(&self) -> Element<'_, Message> {
        let tip = |e: Element<'static, Message>, t: &'static str| -> Element<'static, Message> {
            iced::widget::tooltip(
                e,
                container(text(t).size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
                iced::widget::tooltip::Position::Top,
            )
            .gap(4)
            .into()
        };
        let v = vertical_slider(0.0..=1.0, pos(self.view.v_zoom, V_MIN, V_MAX), Message::ZoomV)
            .step(0.001_f32)
            .height(V_SLIDER_H)
            .width(12)
            .style(theme::zoom_slider);
        let h = slider(0.0..=1.0, pos(self.view.vp.px_per_beat, MIN_PX_PER_BEAT, MAX_PX_PER_BEAT), Message::ZoomH)
            .step(0.001_f32)
            .width(H_SLIDER_W)
            .style(theme::zoom_slider);
        let fit = button(text("fit").size(theme::CAPTION)).padding([2, 8]).style(theme::pill).on_press(Message::ZoomFit);
        // "fit" in the corner, under the vertical slider; the picture's button after the
        // horizontal one.
        let style = self.spectrum.style;
        let glyph = match style {
            Visual::Spectrum | Visual::Off => Icon::Spectrum,
            Visual::Scope => Icon::Scope,
            Visual::Drift => Icon::Drift,
        };
        let switch = menu::icon_button(glyph, theme::ZOOM_ROW_H - 14.0, Some(Message::NextVisual), style != Visual::Off);
        let switch_tip = match style {
            Visual::Off => format!("background off · click: {}", style.next().name()),
            _ => format!("background: {} · click: {}", style.name(), style.next().name()),
        };
        let switch = iced::widget::tooltip(
            switch,
            container(text(switch_tip).size(theme::CAPTION)).padding([4, 8]).style(theme::popover),
            iced::widget::tooltip::Position::Top,
        )
        .gap(4);
        let up = container(tip(v.into(), "zoom up and down")).center_x(theme::RAIL_BUTTON);
        let corner = container(tip(fit.into(), "fit the arrangement")).center_x(theme::RAIL_BUTTON);
        let across = row![corner, tip(h.into(), "zoom across  ⌘ + / −"), space().width(SWITCH_GAP), switch].spacing(10).align_y(Alignment::Center);
        column![up, across].spacing(10).align_x(Alignment::Start).width(Length::Shrink).into()
    }
}

#[cfg(test)]
mod tests {
    use super::{V_MAX, V_MIN, at, canvas_row_h, drum_row_h, pos, roll_row_h};
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::viewport::{MAX_PX_PER_BEAT, MIN_PX_PER_BEAT};

    #[test]
    fn slider_positions_run_on_a_log_scale_and_back() {
        for x in [MIN_PX_PER_BEAT, 128.0, MAX_PX_PER_BEAT] {
            assert!((at(pos(x, MIN_PX_PER_BEAT, MAX_PX_PER_BEAT), MIN_PX_PER_BEAT, MAX_PX_PER_BEAT) - x).abs() < 0.01);
        }
        assert!((pos(1.0, V_MIN, V_MAX) - (2.0f32.ln() / 6.0f32.ln())).abs() < 1e-5);
        assert_eq!(at(-1.0, V_MIN, V_MAX), V_MIN);
        assert_eq!(at(2.0, V_MIN, V_MAX), V_MAX);
        assert_eq!(drum_row_h(1.0), crate::model::drums::ROW_H);
        assert_eq!(roll_row_h(1.0), 18.0);
        assert_eq!((drum_row_h(0.1), drum_row_h(9.0)), (10.0, 40.0), "clamped");
        assert!(canvas_row_h(400.0, 7, 2.0) > canvas_row_h(400.0, 7, 1.0));
    }

    #[test]
    fn the_sliders_zoom_within_limits_and_are_kept_but_not_undone() {
        let mut a = app();
        let _ = a.update(Message::ZoomH(1.0));
        assert_eq!(a.view.vp.px_per_beat, MAX_PX_PER_BEAT);
        let _ = a.update(Message::ZoomH(0.0));
        assert_eq!(a.view.vp.px_per_beat, MIN_PX_PER_BEAT);
        let _ = a.update(Message::ZoomV(1.0));
        assert_eq!(a.view.v_zoom, V_MAX);
        assert_eq!(a.view.row_h, roll_row_h(V_MAX));
        assert_eq!(a.drum_row_h(), drum_row_h(V_MAX));
        let _ = a.update(Message::ZoomV(0.0));
        assert_eq!(a.view.v_zoom, V_MIN);
        assert_eq!(a.projects.meta.zoom, Some(crate::model::project::Zoom { h: MIN_PX_PER_BEAT, v: V_MIN, drums: Some(V_MIN) }), "kept in the tangents file");
        assert!(!a.studio.engine.can_undo(), "not an undo step");
        // The gesture moves the same zoom the slider shows.
        let _ = a.update(Message::Zoom(1.25));
        assert!((a.view.vp.px_per_beat - MIN_PX_PER_BEAT * 1.25).abs() < 0.01);
        // Reopened at that zoom, not fitted.
        let v = crate::state::View::default().with_zoom(a.projects.meta.zoom);
        assert_eq!((v.vp.px_per_beat, v.v_zoom, v.needs_fit), (MIN_PX_PER_BEAT * 1.25, V_MIN, false), "the gesture's zoom is kept too");
        let wild = crate::state::View::default().with_zoom(Some(crate::model::project::Zoom { h: f32::NAN, v: 99.0, drums: None }));
        assert_eq!((wild.vp.px_per_beat, wild.v_zoom), (crate::model::viewport::DEFAULT_PX_PER_BEAT, V_MAX));
    }

    #[test]
    fn vertical_zoom_keeps_the_middle_of_the_piano_roll() {
        let mut a = app();
        let h = a.view.roll_size.height;
        let mid = crate::model::notes::RULER_H + (h - crate::model::notes::RULER_H) / 2.0;
        let before = a.view.roll().pitch_at(mid);
        let _ = a.update(Message::ZoomV(0.8));
        assert_eq!(a.view.roll().pitch_at(mid), before);
    }

    #[test]
    fn fit_leaves_the_drum_rows_as_they_are() {
        let mut a = app();
        a.editors_h.set(900.0);
        for z in [0.1, 0.9] {
            let _ = a.update(Message::ZoomV(z));
            let rows = a.drum_row_h();
            let _ = a.update(Message::ZoomFit);
            assert_eq!(a.drum_row_h(), rows, "fit changes the editor above, not the drums");
            assert_eq!(a.projects.meta.zoom.and_then(|z| z.drums), Some(at(z, V_MIN, V_MAX)), "kept");
            // Reopened: the same.
            let v = crate::state::View::default().with_zoom(a.projects.meta.zoom);
            assert_eq!(v.drum_v, at(z, V_MIN, V_MAX));
        }
        // An older file (one factor): the drums follow it.
        let old = crate::state::View::default().with_zoom(Some(crate::model::project::Zoom { h: 100.0, v: 2.0, drums: None }));
        assert_eq!(old.drum_v, 2.0);
    }

    #[test]
    fn fit_shows_the_whole_arrangement_and_every_drum_row() {
        let mut a = app();
        a.editors_h.set(600.0);
        let _ = a.update(Message::ZoomH(1.0));
        let _ = a.update(Message::ZoomV(0.3));
        let _ = a.update(Message::ZoomFit);
        let total = a.studio.total_ticks();
        assert!(!a.view.vp.scrolls(total, a.view.avail()), "the whole length in view");
        assert_eq!(a.view.vp.scroll_x, 0.0);
        let v = a.view.v_zoom;
        assert!((V_MIN..V_MAX).contains(&v));
        // Every drum row shows under an editor of at least its least height.
        let fixed = a.chords_h() + crate::model::automation::HEADER_H + crate::model::automation::LANE_H;
        assert!(600.0 - fixed - a.drums_natural_h(a.drum_row_h()) >= crate::app::view::MIN_EDITOR_H - 0.01);
        // A taller window fits taller.
        a.editors_h.set(1400.0);
        assert!(a.fitting_v() > v);
    }
}
