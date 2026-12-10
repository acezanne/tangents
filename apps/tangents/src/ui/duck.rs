//! tg-duck's two pads, side by side (stacked when the inspector is narrow), in tg-brick's family:
//! the same plate, puck, crosshair and mouse ([`crate::ui::brick::interact`]).
//!
//! "duck": across `release` (left "short", right "long"; in sync the note value), up `depth`
//! (bottom "none", top "full": silence). Behind its puck, the last four seconds of gain
//! reduction scroll by from right to left, a thin line in the track's ink rising from the
//! bottom as deep as the duck went (on the depth axis's own scale, so a full dip meets the
//! puck), with a small tick under each hit.
//!
//! "shape": across `onset` (left "early": the duck starts ahead of the hit, up to 30 ms; the
//! middle on the hit; right "soft": a slow attack after it), up `curve` (bottom "snap": most of
//! the way back at once; top "pump": it stays down, then swells back). Behind its puck, the
//! envelope those make, the hit a faint mark.
//!
//! Fed 30 times a second; drawn only while something moves.

use crate::ui::brick::{State, draw_axes, draw_plate, draw_puck, field, interact, pointer, puck_at};
use crate::ui::theme::{self, white};
use crate::ui::xy::XyInput;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::DuckReading;
use soundcraft_dsp::plugins::duck::{ANTICIPATE_MS, ATTACK_MS, DIVISIONS, RING, curve, depth_db, depth_y, division, onset_ms, release_ms};

/// Columns of trace kept: four seconds at 30 a second.
pub const TRACE: usize = 120;
const FRAME_S: f32 = 1.0 / 30.0;

/// Which of the two pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Duck,
    Shape,
}

impl Which {
    /// The parameters across and up.
    pub fn ids(self) -> [&'static str; 2] {
        match self {
            Which::Duck => ["release", "depth"],
            Which::Shape => ["onset", "curve"],
        }
    }

    /// Where a double-click puts the puck: the parameters' defaults.
    pub fn reset(self) -> (f32, f32) {
        let d = |id: &str| soundcraft_dsp::plugins::duck::DUCK_INFO.param(id).map_or(0.5, |p| p.default);
        let [a, b] = self.ids();
        (d(a), d(b))
    }
}

/// The trace as shown: a track's first tg-duck's reduction, one column a frame.
#[derive(Clone, Copy, Debug)]
pub struct Trace {
    pub slot: usize,
    /// Reduction (dB, positive) and whether a hit came, oldest first.
    pub cols: [(f32, bool); TRACE],
    seen: Option<(u64, u64)>,
    pending: Option<DuckReading>,
    since: f32,
}

impl Default for Trace {
    fn default() -> Self {
        Trace { slot: 0, cols: [(0.0, false); TRACE], seen: None, pending: None, since: 0.0 }
    }
}

impl Trace {
    pub fn feed(&mut self, slot: usize, r: DuckReading) {
        if slot != self.slot {
            *self = Trace { slot, ..Trace::default() };
        }
        self.pending = Some(r);
    }

    /// Moves on by `dt` seconds: one column a frame, the deepest of the blocks since the last.
    pub fn step(&mut self, dt: f32) {
        self.since += dt;
        if self.since < FRAME_S {
            return;
        }
        self.since = 0.0;
        let col = match self.pending.take() {
            Some(r) => {
                let (blocks, hits) = self.seen.unwrap_or((r.blocks.saturating_sub(1), r.hits));
                let new = r.blocks.saturating_sub(blocks).min(RING as u64);
                let deepest = (0..new).map(|k| r.ring[((r.blocks - k) % RING as u64) as usize]).fold(r.now_db, f32::max);
                self.seen = Some((r.blocks, r.hits));
                (deepest, r.hits > hits)
            }
            None => (0.0, false),
        };
        self.cols.copy_within(1.., 0);
        self.cols[TRACE - 1] = col;
    }

    /// Anything on the trace (frames are needed).
    pub fn live(&self) -> bool {
        self.pending.is_some() || self.cols.iter().any(|(db, hit)| *db > 0.05 || *hit)
    }
}

/// What the duck pad reads across: the release, or its note value in sync.
pub fn release_text(x: f32, sync: bool) -> String {
    if sync { format!("{} · sync", DIVISIONS[division(x)].1) } else { format!("{:.0} ms", release_ms(x)) }
}

/// What it reads up: the reduction.
pub fn depth_text(y: f32) -> String {
    match depth_db(y) {
        Some(db) if db < 0.05 => "none".into(),
        Some(db) => format!("-{db:.0} db"),
        None => "full".into(),
    }
}

/// What the shape pad reads across: how early, on the hit, or how soft.
pub fn onset_text(x: f32) -> String {
    let ms = onset_ms(x);
    if ms <= -0.5 {
        format!("{:.0} ms early", -ms)
    } else if ms >= 0.5 {
        format!("{ms:.0} ms soft")
    } else {
        "on the hit".into()
    }
}

/// What it reads up: the recovery's character.
pub fn curve_text(y: f32) -> &'static str {
    match y {
        y if y < 0.2 => "snappy",
        y if y < 0.4 => "quick",
        y if y < 0.6 => "linear",
        y if y < 0.8 => "round",
        _ => "pumpy",
    }
}

/// The pads' width and whether they stack (as tg-tune's); stacked, each takes the card's width,
/// as the other tg pads do.
pub fn layout(inner: f32) -> (f32, bool) {
    match crate::ui::tune::layout(inner) {
        (_, true) => (inner.max(1.0), true),
        beside => beside,
    }
}

pub struct Pad {
    pub which: Which,
    pub x: f32,
    pub y: f32,
    /// In sync (the duck pad's readout).
    pub sync: bool,
    pub ink: Color,
    /// The duck pad's trace.
    pub trace: Option<Trace>,
    pub automated: bool,
}

/// The trace's clearing round the puck (its glow and a little air).
const CLEAR: f32 = 11.0;

/// The tallest a pad gets: as tall as the other tg pads (tg-dub's, tg-space's).
pub const MAX_H: f32 = 150.0;

/// A pad `w` wide (see [`layout`]), as tall as wide up to [`MAX_H`].
pub fn view<'a, M: 'a>(pad: Pad, w: f32, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(w).height(w.min(MAX_H)).into();
    e.map(on)
}

impl Pad {
    fn trace(&self, f: &mut Frame, fl: Rectangle, t: &Trace, puck: Point) {
        let n = TRACE as f32;
        let x_of = |k: usize| fl.x + fl.width * (k as f32 + 0.5) / n;
        // Rising from the bottom in the depth axis's own units: a dip reaches the puck's height
        // when it goes as deep as the depth (silence: the top). Around the puck the line gives
        // way, so the handle never sits on it.
        let y_of = |db: f32| fl.y + fl.height * (1.0 - depth_y(db));
        let line = Path::new(|b| {
            let mut pen = false;
            for (k, (db, _)) in t.cols.iter().enumerate() {
                let p = Point::new(x_of(k), y_of(*db));
                if p.distance(puck) < CLEAR {
                    pen = false;
                } else if pen {
                    b.line_to(p);
                } else {
                    b.move_to(p);
                    pen = true;
                }
            }
        });
        f.stroke(&line, Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.55)));
        for (k, (_, hit)) in t.cols.iter().enumerate() {
            if *hit {
                let x = x_of(k).round() + 0.5;
                let y = fl.y + fl.height;
                f.stroke(&Path::line(Point::new(x, y - 4.0), Point::new(x, y)), Stroke::default().with_width(1.0).with_color(white(110)));
            }
        }
    }

    /// The envelope of the shape pad: gain over 30 ms before the hit to the end of a
    /// representative release, the hit a faint dashed mark.
    fn envelope(&self, f: &mut Frame, fl: Rectangle) {
        let onset = onset_ms(self.x);
        let release = 160.0;
        let (t0, t1) = (-ANTICIPATE_MS - 5.0, ATTACK_MS + release + 20.0);
        let x_of = |ms: f32| fl.x + fl.width * (ms - t0) / (t1 - t0);
        let top = fl.y + fl.height * 0.18;
        let bottom = fl.y + fl.height * 0.82;
        let y_of = |r: f32| top + (bottom - top) * r;
        let hit = x_of(0.0).round() + 0.5;
        f.stroke(&Path::line(Point::new(hit, top - 4.0), Point::new(hit, bottom + 4.0)), Stroke {
            line_dash: LineDash { segments: &[2.0, 3.0], offset: 0 },
            ..Stroke::default().with_width(1.0).with_color(white(40))
        });
        let (start, ramp) = if onset < 0.0 { (onset, -onset) } else { (0.0, onset.max(1.0)) };
        let r_at = |ms: f32| {
            if ms < start {
                0.0
            } else if ms < start + ramp {
                (ms - start) / ramp
            } else {
                let u = 1.0 - (ms - start - ramp) / release;
                if u <= 0.0 { 0.0 } else { curve(u, self.y) }
            }
        };
        let path = Path::new(|b| {
            let steps = 96;
            for i in 0..=steps {
                let ms = t0 + (t1 - t0) * i as f32 / steps as f32;
                let p = Point::new(x_of(ms), y_of(r_at(ms)));
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
        });
        f.stroke(&path, Stroke::default().with_width(1.25).with_color(theme::fade(self.ink, 0.75)));
    }
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, puck_at(bounds.size(), (self.x, self.y)))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let hot = state.hot();
        let fl = field(size);
        draw_plate(&mut f, size, hot);
        match self.which {
            Which::Duck => {
                if let Some(t) = &self.trace {
                    self.trace(&mut f, fl, t, puck_at(size, (self.x, self.y)));
                }
            }
            Which::Shape => self.envelope(&mut f, fl),
        }
        draw_puck(&mut f, fl, puck_at(size, (self.x, self.y)), state, self.automated);
        let auto = if self.automated { " · auto" } else { "" };
        let (words, values) = match self.which {
            Which::Duck => (["full", "none", "short", "long"], (format!("{}{auto}", release_text(self.x, self.sync)), depth_text(self.y))),
            Which::Shape => (["pump", "snap", "early", "soft"], (format!("{}{auto}", onset_text(self.x)), curve_text(self.y).to_string())),
        };
        draw_axes(&mut f, size, words, hot.then_some((values.0.as_str(), values.1.as_str())));
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trace_takes_a_column_a_frame_with_the_deepest_and_the_hits() {
        let mut t = Trace::default();
        let mut r = DuckReading { blocks: 10, hits: 1, ..DuckReading::default() };
        t.feed(2, r);
        t.step(FRAME_S);
        r.blocks = 14;
        r.hits = 2;
        r.ring[12 % RING] = 9.0;
        r.ring[14 % RING] = 3.0;
        t.feed(2, r);
        t.step(FRAME_S);
        assert_eq!(t.cols[TRACE - 1], (9.0, true));
        assert!(!t.cols[TRACE - 2].1, "the first reading sets the count");
        assert!(t.live());
        for _ in 0..TRACE {
            t.step(FRAME_S);
        }
        assert!(!t.live(), "gone by");
    }

    #[test]
    fn the_readouts_name_the_values() {
        assert_eq!(release_text(0.0, false), "20 ms");
        assert_eq!(release_text(1.0 / 6.0, true), "1/8 · sync");
        assert_eq!((depth_text(0.0), depth_text(0.5), depth_text(1.0)), ("none".to_string(), "-12 db".to_string(), "full".to_string()));
        assert_eq!(onset_text(0.0), "30 ms early");
        assert_eq!(onset_text(soundcraft_dsp::plugins::duck::ONSET_ZERO), "on the hit");
        assert_eq!(onset_text(1.0), "60 ms soft");
        assert_eq!((curve_text(0.0), curve_text(0.5), curve_text(1.0)), ("snappy", "linear", "pumpy"));
    }
}
