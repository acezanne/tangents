//! The pattern editor's look: a highlighter for iced's text editor over
//! [`crate::pattern::highlight`] (restrained: values white, functions and operators dimmer,
//! brackets and quotes faint, `x` in the accent; the span an error points at in the error
//! colour), and the editor's quiet field style.

use crate::pattern::highlight::{self, Kind, State};
use crate::ui::theme::{self, accent, error, ink, text_dim, text_faint};
use iced::advanced::text::highlighter::{self, Format};
use iced::widget::canvas::{Frame, LineDash, Path, Stroke};
use iced::widget::text_editor;
use iced::{Background, Border, Color, Font, Point, Rectangle, Size, Theme};
use std::ops::Range;

/// What the highlighter is told: the line and the byte range in it an error points at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub error: Option<(usize, Range<usize>)>,
}

/// A piece's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Highlight {
    Kind(Kind),
    Error,
}

pub struct PatternHighlighter {
    settings: Settings,
    /// The state at the start of each line highlighted so far.
    starts: Vec<State>,
    current: usize,
}

impl highlighter::Highlighter for PatternHighlighter {
    type Settings = Settings;
    type Highlight = Highlight;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Highlight)>;

    fn new(settings: &Settings) -> Self {
        PatternHighlighter { settings: settings.clone(), starts: vec![State::default()], current: 0 }
    }

    fn update(&mut self, new_settings: &Settings) {
        self.settings = new_settings.clone();
        self.change_line(0);
    }

    fn change_line(&mut self, line: usize) {
        self.current = line.min(self.starts.len().saturating_sub(1));
        self.starts.truncate(self.current + 1);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let start = self.starts.get(self.current).copied().unwrap_or_default();
        let (spans, end) = highlight::line(line, line, start);
        let error = self.settings.error.as_ref().filter(|(l, _)| *l == self.current).map(|(_, r)| r.clone());
        let mut out: Vec<(Range<usize>, Highlight)> = Vec::with_capacity(spans.len() + 1);
        for (r, k) in spans {
            let marked = error.as_ref().is_some_and(|e| r.start < e.end && e.start < r.end);
            out.push((r, if marked { Highlight::Error } else { Highlight::Kind(k) }));
        }
        // An error at a place with nothing on it (a missing bracket at the end): its place.
        if let Some(e) = error.filter(|e| !out.iter().any(|(r, _)| r.start < e.end && e.start < r.end) && e.start < line.len()) {
            out.push((e.start..e.end.min(line.len()), Highlight::Error));
            out.sort_by_key(|(r, _)| r.start);
        }
        self.current += 1;
        self.starts.truncate(self.current);
        self.starts.push(end);
        out.into_iter()
    }

    fn current_line(&self) -> usize {
        self.current
    }
}

/// The colour of each piece.
pub fn format(h: &Highlight, _theme: &Theme) -> Format<Font> {
    let color = match h {
        Highlight::Error => error(),
        Highlight::Kind(k) => match k {
            Kind::Value => theme::text(),
            Kind::X => accent(),
            Kind::Func | Kind::Name => text_dim(),
            Kind::Op => ink(150),
            Kind::Rest | Kind::Bracket | Kind::Quote => text_faint(),
            Kind::Comment => ink(80),
        },
    };
    Format { color: Some(color), font: None }
}

/// The editor's field: like the other text fields, the accent edge while it has focus.
pub fn style(_theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let edge = if matches!(status, text_editor::Status::Focused { .. }) { accent() } else { theme::line_strong() };
    text_editor::Style {
        background: Background::Color(theme::surface()),
        border: Border { color: edge, width: 1.0, radius: 6.0.into() },
        placeholder: text_faint(),
        value: theme::text(),
        selection: theme::fade(accent(), 0.35),
    }
}

/// A note or hit a code pattern made, in `r`: a dotted outline with a solid onset mark, read
/// only. (Hand-drawn notes and hits are filled pills, notes rendered from shapes faint filled
/// ones, muted drum hits plain outlines.)
pub fn generated_note(f: &mut Frame, r: Rectangle, color: Color, alpha: f32) {
    let rr = Rectangle { x: r.x + 0.5, y: r.y + 1.5, width: (r.width - 1.0).max(3.0), height: (r.height - 3.0).max(2.0) };
    let radius = 3.0_f32.min(rr.height / 2.0);
    let edge =
        Path::rounded_rectangle(Point::new(rr.x + 0.5, rr.y + 0.5), Size::new((rr.width - 1.0).max(2.0), (rr.height - 1.0).max(1.0)), radius.into());
    let dots = Stroke {
        line_dash: LineDash { segments: &[2.0, 2.0], offset: 0 },
        ..Stroke::default().with_width(1.0).with_color(theme::fade(color, alpha * 0.85))
    };
    f.stroke(&edge, dots);
    f.fill_rectangle(Point::new(rr.x + 0.5, rr.y + 1.0), Size::new(2.0, (rr.height - 2.0).max(1.0)), theme::fade(color, alpha * 0.95));
}

#[cfg(test)]
mod tests {
    use super::{Highlight, PatternHighlighter, Settings};
    use crate::pattern::highlight::Kind;
    use iced::advanced::text::highlighter::Highlighter;

    #[test]
    fn lines_carry_state_and_errors_are_marked() {
        let mut h = PatternHighlighter::new(&Settings { error: Some((1, 2..3)) });
        let first: Vec<_> = h.highlight_line("n(`0 1").collect();
        assert_eq!(first[0].1, Highlight::Kind(Kind::Func));
        let second: Vec<_> = h.highlight_line("2 ]`)").collect();
        assert_eq!(second[0].1, Highlight::Kind(Kind::Value), "still in the string");
        assert!(second.iter().any(|(r, k)| *r == (2..3) && *k == Highlight::Error));
        assert_eq!(h.current_line(), 2);
        h.change_line(1);
        assert_eq!(h.current_line(), 1);
        let again: Vec<_> = h.highlight_line("2 ]`)").collect();
        assert_eq!(again, second, "the start of line 1 was kept");
    }
}
