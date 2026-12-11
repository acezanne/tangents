//! A loop's whole file in a thin strip, its window lit and the rest faint: the inspector's view of
//! which part of a longer take (or file) loops.

use crate::ui::theme::fade;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_engine::model::SourceAudio;
use std::sync::Arc;

/// Points per column of the strip.
const COLUMN: f32 = 2.0;

pub struct Overview {
    pub audio: Option<Arc<SourceAudio>>,
    /// The window as fractions of the file: (from, length).
    pub window: (f64, f64),
    /// Bars in the file: a tick at each bar line.
    pub bars: f64,
    pub color: Color,
}

impl<M> canvas::Program<M> for Overview {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        self.paint(&mut f, size);
        vec![f.into_geometry()]
    }
}

impl Overview {
    pub(crate) fn paint(&self, f: &mut Frame, size: Size) {
        let (w, h) = (size.width, size.height);
        let mid = h / 2.0;
        let (lo, hi) = (self.window.0 as f32 * w, (self.window.0 + self.window.1) as f32 * w);
        // The window: a faint wash and hairline ends.
        f.fill_rectangle(Point::new(lo, 0.0), Size::new((hi - lo).max(1.0), h), fade(self.color, 0.08));
        for x in [lo, hi] {
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, h)), Stroke::default().with_width(1.0).with_color(fade(self.color, 0.6)));
        }
        // Bar lines along the bottom.
        if self.bars >= 1.0 && self.bars <= 256.0 {
            let n = self.bars.floor() as usize;
            for b in 1..n {
                let x = (b as f64 / self.bars) as f32 * w;
                f.stroke(
                    &Path::line(Point::new(x, h - 3.0), Point::new(x, h)),
                    Stroke::default().with_width(1.0).with_color(fade(crate::ui::theme::text(), 0.18)),
                );
            }
        }
        let Some(audio) = &self.audio else { return };
        let frames = audio.channel(0).map_or(0, <[f32]>::len);
        if frames == 0 || w < 2.0 {
            return;
        }
        let cols = (w / COLUMN).floor().max(1.0) as usize;
        let step = frames as f64 / cols as f64;
        let mut spans: Vec<Option<(f32, f32)>> = vec![None; cols];
        for (ch, p) in audio.peaks.iter().enumerate().take(2) {
            let samples = audio.channel(ch).unwrap_or(&[]);
            for (s, got) in spans.iter_mut().zip(p.spans(samples, 0.0, step, 0.0, cols)) {
                *s = match (*s, got) {
                    (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                    (x, y) => x.or(y),
                };
            }
        }
        let half = mid - 3.0;
        for (c, s) in spans.iter().enumerate() {
            let Some((a, b)) = s else { continue };
            let x = c as f32 * COLUMN + COLUMN / 2.0;
            let lit = x >= lo && x <= hi;
            let ink = fade(self.color, if lit { 0.85 } else { 0.25 });
            let (y0, y1) = (mid - b.clamp(-1.0, 1.0) * half, mid - a.clamp(-1.0, 1.0) * half);
            f.stroke(&Path::line(Point::new(x, y0), Point::new(x, y1.max(y0 + 0.5))), Stroke::default().with_width(1.0).with_color(ink));
        }
    }
}
