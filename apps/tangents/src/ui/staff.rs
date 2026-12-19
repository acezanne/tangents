//! A static staff view (a spike, not part of the product UI): a [`Score`] drawn on a canvas as
//! a grand staff, in systems that wrap to the width, thin lines in the theme's ink, glyphs from
//! the music font (see `glyphs`). Simple proportional spacing by duration; clef and key on every
//! system, the time signature on the first (and where it changes). No interaction. Seen
//! through `--screenshot-staff` (see `shot`).

pub mod glyphs;
mod paint;
pub mod shot;

use crate::notation::{Bar, Event, Score};
use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry};
use iced::{Point, Rectangle, Renderer, Theme, mouse};

/// A staff space, in points.
pub const SP: f32 = 7.0;
/// Left and right margins.
const MARGIN: f32 = 44.0;
/// The first system's top (room for the title above).
const TOP: f32 = 78.0;
/// From the treble staff's bottom line to the bass staff's top line, in spaces.
const STAFF_GAP: f32 = 7.0;
/// From one system's bass bottom line to the next system's treble top line, in spaces.
const SYSTEM_GAP: f32 = 10.0;

/// The view: a score, its title, a canvas cache.
pub struct StaffView {
    pub score: Score,
    pub title: String,
    cache: canvas::Cache,
}

impl StaffView {
    pub fn new(score: Score, title: String) -> StaffView {
        StaffView { score, title, cache: canvas::Cache::new() }
    }
}

impl<M> canvas::Program<M> for StaffView {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        vec![self.cache.draw(renderer, bounds.size(), |f| draw(f, &self.score, &self.title))]
    }
}

/// Where a bar's events go: its left and right edges and its columns' notehead x by time.
#[derive(Debug, Clone)]
pub(crate) struct BarPlace {
    pub index: usize,
    pub x0: f32,
    pub x1: f32,
    pub cols: Vec<(i64, f32)>,
}

impl BarPlace {
    pub fn x_of(&self, at: i64) -> f32 {
        self.cols.iter().find(|c| c.0 == at).map_or(self.x0, |c| c.1)
    }
}

/// A system: its treble staff's top, where its header ends, its bars.
#[derive(Debug, Clone)]
pub(crate) struct System {
    pub top: f32,
    pub left: f32,
    pub right: f32,
    pub header: Header,
    pub bars: Vec<BarPlace>,
}

/// What a system's header shows and where.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Header {
    pub clef_x: f32,
    pub key_x: f32,
    pub time_x: Option<f32>,
}

/// A column's natural lead (room for accidentals) and width.
fn columns(bar: &Bar) -> Vec<(i64, f32, f32)> {
    let events: Vec<&Event> = bar.staves.iter().flat_map(|s| s.voices.iter().flat_map(|v| v.events.iter())).collect();
    let mut ats: Vec<i64> = events.iter().map(|e| e.at).collect();
    ats.sort_unstable();
    ats.dedup();
    let len = bar.meter.bar_len();
    ats.iter()
        .enumerate()
        .map(|(i, &at)| {
            let dt = ats.get(i + 1).copied().unwrap_or(len) - at;
            let here: Vec<&&Event> = events.iter().filter(|e| e.at == at).collect();
            let accs = here.iter().map(|e| e.notes.iter().filter(|n| n.accidental.is_some()).count()).max().unwrap_or(0);
            let lead = if accs > 0 { SP * (0.4 + 1.1 * accs.min(3) as f32) } else { 0.0 };
            let dots = here.iter().map(|e| e.dur.dots).max().unwrap_or(0);
            let width = SP * (1.4 + 1.7 * (1.0 + dt as f32 / 12.0).log2()) + f32::from(dots) * SP * 0.6;
            (at, lead, width)
        })
        .collect()
}

/// A bar's natural width.
fn natural(cols: &[(i64, f32, f32)]) -> f32 {
    SP * 1.6 + cols.iter().map(|c| c.1 + c.2).sum::<f32>()
}

/// The header's places from `x` (the system line): clef, key, time (when shown); and where the
/// first bar starts.
fn header(x: f32, score: &Score, time: bool) -> (Header, f32) {
    let size = SP * 4.0;
    let clef_x = x + SP * 0.9;
    let clef_w = glyphs::width(glyphs::G_CLEF, size).max(glyphs::width(glyphs::F_CLEF, size)).max(SP * 2.6);
    let key_x = clef_x + clef_w + SP * 0.9;
    let n = score.key.fifths.unsigned_abs() as f32;
    let acc = if score.key.fifths >= 0 { glyphs::SHARP } else { glyphs::FLAT };
    let key_w = n * (glyphs::width(acc, size).max(SP * 0.9) + SP * 0.15);
    let after_key = key_x + key_w + if n > 0.0 { SP * 0.8 } else { 0.0 };
    let (time_x, end) = if time { (Some(after_key), after_key + SP * 2.6) } else { (None, after_key) };
    (Header { clef_x, key_x, time_x }, end + SP * 0.6)
}

/// The systems that fit `size`.
pub(crate) fn layout(score: &Score, width: f32, height: f32) -> Vec<System> {
    let pitch = SP * (8.0 + STAFF_GAP + SYSTEM_GAP);
    let left = MARGIN + SP * 2.2;
    let right = width - MARGIN;
    let mut systems = Vec::new();
    let mut next = 0;
    let mut top = TOP;
    while next < score.bars.len() && top + SP * (8.0 + STAFF_GAP) + SP * 1.5 <= height {
        let time_change = next == 0 || score.bars[next].meter != score.bars[next - 1].meter;
        let (head, start) = header(left, score, time_change);
        let avail = (right - start).max(SP * 10.0);
        // Greedy: as many bars as fit (at least one).
        let mut chosen: Vec<(usize, Vec<(i64, f32, f32)>, f32)> = Vec::new();
        let mut used = 0.0;
        while let Some(bar) = score.bars.get(next) {
            let cols = columns(bar);
            let w = natural(&cols);
            if !chosen.is_empty() && used + w > avail {
                break;
            }
            used += w;
            chosen.push((next, cols, w));
            next += 1;
        }
        // Stretch to the width (the last system only if it is nearly full).
        let last = next >= score.bars.len();
        let k = if last && used < avail * 0.75 { 1.0 } else { avail / used.max(1.0) };
        let mut x = start;
        let mut bars = Vec::new();
        for (index, cols, w) in chosen {
            let x0 = x;
            let mut cx = x0 + SP * 1.2 * k;
            let mut places = Vec::new();
            for (at, lead, width) in cols {
                cx += lead * k;
                places.push((at, cx));
                cx += width * k;
            }
            x += w * k;
            bars.push(BarPlace { index, x0, x1: x, cols: places });
        }
        systems.push(System { top, left, right: x, header: head, bars });
        top += pitch;
    }
    systems
}

/// The whole view.
fn draw(f: &mut Frame, score: &Score, title: &str) {
    let size = f.size();
    let systems = layout(score, size.width, size.height);
    let shown = systems.iter().flat_map(|s| s.bars.iter()).count();
    let key = paint::key_name(score.key);
    let meter = score.bars.first().map(|b| format!("{}/{}", b.meter.num, b.meter.den)).unwrap_or_default();
    let hands = match score.hands {
        crate::notation::Hands::Parts => "hands by the file's parts",
        crate::notation::Hands::Pitch => "hands split by pitch",
    };
    let line = format!("{title}   ·   {key}   ·   {meter}   ·   {hands}   ·   bars 1–{shown} of {}", score.bars.len());
    paint::caption(f, Point::new(MARGIN, 26.0), &line, theme::text_dim());
    if glyphs::font().is_none() {
        paint::caption(f, Point::new(MARGIN, 46.0), "the notation font is not installed (assets/fonts-notation): no glyphs", theme::text());
    }
    let mut ties = Vec::new();
    for (i, sys) in systems.iter().enumerate() {
        ties.extend(paint::system(f, score, sys, i, i + 1 == systems.len() && shown == score.bars.len()));
    }
    paint::ties(f, &ties, &systems);
}

/// The y of a staff's bottom line (0 treble, 1 bass) in a system from `top`.
pub(crate) fn bottom(top: f32, staff: usize) -> f32 {
    top + SP * 4.0 + staff as f32 * SP * (4.0 + STAFF_GAP)
}
