//! An xy pad's automation, drawn on the pad (every xy pad: the inspector's tg- pads and the
//! synth's, the sends' pad, the performance panel's): the route its point travels as a thin
//! glowing vector line, a small bright dot travelling along it at the song's position, and the
//! hand's own stroke as a brighter trail that lingers after the pad is let go.
//!
//! - **The route** ([`Glide::route`], see `model::xy_route`): a wide soft glow in the pad's ink
//!   under a thin paler core, round caps and joins. iced's canvas has no blur, so the glow is a
//!   few translucent strokes of falling width (as the canvas' shapes glow). While playing the
//!   glow breathes slowly ([`breath`]: 0.75 + 0.25 · sin(t / [`BREATH_MS`])); stopped it is
//!   still. The route's geometry is cached ([`Layer`]): it is tessellated again only when the
//!   route, the pad's size, its ink or the theme change; the breathing steps through a few
//!   cached glow levels, so nothing of the route is rebuilt per frame.
//! - **The dot** ([`Glide::dot`]): where the automation is at the playhead (resting there when
//!   stopped), drawn over the route and under the pad's own puck, so the puck (the glass cap)
//!   stays the handle and the dot reads as a beam head inside it when the two meet.
//! - **The hand's trail**: the puck's path while the pad is held, fully lit; let go, it holds
//!   for [`HOLD`], then fades as a whole on a cosine ease to nothing at [`GONE`]. It frames
//!   itself while it fades (and asks for nothing once it has).
//! - **A live pad** ([`Glide::live`]: moved by controllers through the matrix, no route): no
//!   line, only a short fading tail of where the puck has just been ([`TAIL`]).
//!
//! On a light ground there is no additive light: the glow becomes a tinted shadow in the ink
//! deepened for paper (`theme::deepen`) under a core of the deeper ink (`theme::glow_core`), and
//! the hand's trail is the same ink, darker, instead of near white.

use crate::model::xy_route::Route;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{Action, Cache, Event, Frame, Geometry, LineCap, LineJoin, Path, Stroke, path::Builder};
use iced::{Color, Point, Rectangle, Renderer, Size, window};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The breathing's period over 2π (milliseconds), as warped golf's pad breathes.
pub const BREATH_MS: f64 = 900.0;
/// Let go, the hand's trail stays fully lit this long, then fades to nothing by [`GONE`].
pub const HOLD: Duration = Duration::from_millis(500);
pub const GONE: Duration = Duration::from_millis(5000);
/// A live pad's tail: how far back it reaches.
pub const TAIL: Duration = Duration::from_millis(700);
/// The most points a trail keeps (the oldest go first).
const TRAIL_MAX: usize = 1200;
/// The breathing's cached glow levels.
const LEVELS: usize = 8;
/// A fading trail's frames.
const FRAME: Duration = Duration::from_millis(33);

/// What a pad shows of its automation (made by the app for each pad, see `app::xy_route`).
#[derive(Clone, Debug)]
pub struct Glide {
    /// The route its point travels, if the timeline moves an axis.
    pub route: Option<Arc<Route>>,
    /// Where the automation is now (travel, up positive).
    pub dot: Option<(f32, f32)>,
    /// The glow's level, 0.5 … 1 (1: still).
    pub breath: f32,
    /// Moved live by controllers (no route): a short fading tail.
    pub live: bool,
}

impl Default for Glide {
    fn default() -> Glide {
        Glide { route: None, dot: None, breath: 1.0, live: false }
    }
}

/// The glow's level `ms` milliseconds into playback: 0.75 + 0.25 · sin(t / [`BREATH_MS`]).
pub fn breath(ms: f64) -> f32 {
    (0.75 + 0.25 * (ms / BREATH_MS).sin()) as f32
}

/// The cached level for glow level `b` (0.5 … 1).
fn level(b: f32) -> usize {
    (((b.clamp(0.5, 1.0) - 0.5) / 0.5) * (LEVELS - 1) as f32).round() as usize
}

/// What a cached drawing of a route is of: the route, the field, the ink, the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    route: u64,
    field: [u32; 4],
    ink: [u32; 4],
    theme: u64,
}

impl Key {
    fn of(route: &Route, fl: Rectangle, ink: Color) -> Key {
        Key {
            route: route.key,
            field: [fl.x, fl.y, fl.width, fl.height].map(f32::to_bits),
            ink: [ink.r, ink.g, ink.b, ink.a].map(f32::to_bits),
            theme: theme::generation(),
        }
    }
}

/// The hand's stroke (travel points).
#[derive(Default)]
struct Hand {
    pts: Vec<(f32, f32)>,
    at: (f32, f32),
    held: bool,
    lift: Option<Instant>,
}

/// A pad's part of its widget state: the route's cached drawings, the hand's trail, a live
/// pad's tail.
pub struct Layer {
    glow: [Cache; LEVELS],
    core: Cache,
    drawn: Cell<Option<Key>>,
    hand: Hand,
    tail: RefCell<Vec<(Instant, (f32, f32))>>,
}

impl Default for Layer {
    fn default() -> Layer {
        Layer {
            glow: std::array::from_fn(|_| Cache::new()),
            core: Cache::new(),
            drawn: Cell::new(None),
            hand: Hand::default(),
            tail: RefCell::new(Vec::new()),
        }
    }
}

/// Travel (up positive) as a point of field `fl`.
pub fn point(fl: Rectangle, (x, y): (f32, f32)) -> Point {
    Point::new(fl.x + x.clamp(0.0, 1.0) * fl.width, fl.y + (1.0 - y.clamp(0.0, 1.0)) * fl.height)
}

/// The travel of point `p` of field `fl`.
pub fn travel(fl: Rectangle, p: Point) -> (f32, f32) {
    (((p.x - fl.x) / fl.width.max(1.0)).clamp(0.0, 1.0), (1.0 - (p.y - fl.y) / fl.height.max(1.0)).clamp(0.0, 1.0))
}

/// The hand trail's brightness `since` its let go: 1, held for [`HOLD`], then a cosine ease to
/// 0 at [`GONE`].
pub fn trail_light(since: Duration) -> f32 {
    if since <= HOLD {
        return 1.0;
    }
    let s = ((since - HOLD).as_secs_f32() / (GONE - HOLD).as_secs_f32()).clamp(0.0, 1.0);
    if s >= 1.0 { 0.0 } else { 0.5 + 0.5 * (std::f32::consts::PI * s).cos() }
}

/// The colours of the drawing for ink `ink`, by the theme (see the module notes).
struct Inks {
    glow: Color,
    core: Color,
    halo: Color,
    beam: Color,
}

fn inks(ink: Color) -> Inks {
    let ink = Color { a: 1.0, ..ink };
    if theme::is_dark() {
        let pale = theme::mix(ink, Color::WHITE, 0.55);
        Inks { glow: ink, core: pale, halo: theme::mix(ink, Color::WHITE, 0.7), beam: theme::mix(ink, Color::WHITE, 0.9) }
    } else {
        let deep = theme::deepen(ink);
        Inks { glow: deep, core: theme::glow_core(deep), halo: deep, beam: theme::glow_core(deep) }
    }
}

fn line(w: f32, c: Color) -> Stroke<'static> {
    Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_width(w).with_color(c) }
}

fn polyline(fl: Rectangle, pts: &[(f32, f32)], close: bool) -> Path {
    let mut b = Builder::new();
    for (i, p) in pts.iter().enumerate() {
        let q = point(fl, *p);
        if i == 0 { b.move_to(q) } else { b.line_to(q) }
    }
    if close {
        b.close();
    }
    b.build()
}

/// The glow's strokes (width, alpha) and the core's (width, alpha), by the theme.
fn glow_strokes() -> &'static [(f32, f32)] {
    if theme::is_dark() { &[(11.0, 0.04), (6.5, 0.08), (3.4, 0.15)] } else { &[(7.0, 0.05), (3.6, 0.1)] }
}

fn core_stroke() -> (f32, f32) {
    if theme::is_dark() { (1.1, 0.75) } else { (1.2, 0.85) }
}

impl Layer {
    /// The hand on the pad at travel `at` (a press).
    pub fn begin(&mut self, at: (f32, f32)) {
        self.hand = Hand { pts: vec![at], at, held: true, lift: None };
    }

    /// The hand moved by (`dx`, `dy`) of the field (down positive; `fine`: shift), as the pads
    /// move their pucks (`xy::dragged`).
    pub fn drag(&mut self, dx: f32, dy: f32, fine: bool) {
        let at = crate::ui::xy::dragged(self.hand.at, dx, dy, fine);
        self.to(at);
    }

    /// The hand at travel `at`.
    pub fn to(&mut self, at: (f32, f32)) {
        if !self.hand.held {
            return;
        }
        self.hand.at = at;
        if self.hand.pts.last().is_some_and(|p| (p.0 - at.0).abs() + (p.1 - at.1).abs() < 1e-4) {
            return;
        }
        if self.hand.pts.len() >= TRAIL_MAX {
            self.hand.pts.remove(0);
        }
        self.hand.pts.push(at);
    }

    /// The hand let go: the trail starts to linger.
    pub fn end(&mut self) {
        if self.hand.held {
            self.hand.held = false;
            self.hand.lift = Some(Instant::now());
        }
    }

    /// Frames while a trail or a tail fades (on each redraw, the next one a frame later), and
    /// what has faded dropped.
    pub fn frame<M>(&mut self, event: &Event) -> Option<Action<M>> {
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return None };
        let now = *now;
        if self.hand.lift.is_some_and(|l| now.saturating_duration_since(l) >= GONE) {
            self.hand.pts.clear();
            self.hand.lift = None;
        }
        let tail = self.tail.get_mut();
        tail.retain(|(t, _)| now.saturating_duration_since(*t) < TAIL);
        let fading = self.hand.lift.is_some() && !self.hand.pts.is_empty();
        (fading || tail.len() > 1).then(|| Action::request_redraw_at(now + FRAME))
    }

    /// The route's drawings (the glow at its level, then the core), cached: tessellated again
    /// only when the route, the field, the ink or the theme changed. Nothing without a route.
    pub fn route(&self, renderer: &Renderer, size: Size, fl: Rectangle, g: &Glide, ink: Color) -> Vec<Geometry> {
        let Some(r) = &g.route else { return Vec::new() };
        self.refresh(Key::of(r, fl, ink));
        let c = inks(ink);
        let lift = 0.5 + 0.5 * level(g.breath) as f32 / (LEVELS - 1) as f32;
        let k = level(g.breath);
        // A small pad (the sends' pad) a narrower glow.
        let wide = (fl.width.min(fl.height) / 96.0).clamp(0.5, 1.0);
        let glow = self.glow[k].draw(renderer, size, |f| {
            let path = polyline(fl, &r.pts, r.closed);
            for (w, a) in glow_strokes() {
                f.stroke(&path, line(*w * wide, fade(c.glow, a * lift)));
            }
        });
        let core = self.core.draw(renderer, size, |f| {
            let (w, a) = core_stroke();
            f.stroke(&polyline(fl, &r.pts, r.closed), line(w, fade(c.core, a)));
        });
        vec![glow, core]
    }

    /// Clears the cached drawings when what they are of changed.
    fn refresh(&self, key: Key) {
        if self.drawn.get() != Some(key) {
            for c in &self.glow {
                c.clear();
            }
            self.core.clear();
            self.drawn.set(Some(key));
        }
    }

    /// Whether the drawings kept are of `route` in `fl` with `ink` (the tests).
    #[cfg(test)]
    fn kept(&self, route: &Route, fl: Rectangle, ink: Color) -> bool {
        self.drawn.get() == Some(Key::of(route, fl, ink))
    }

    /// The marks over the route and under the puck: the hand's trail, and a live pad's tail
    /// (the puck at travel `puck` now).
    pub fn marks(&self, f: &mut Frame, fl: Rectangle, g: &Glide, ink: Color, puck: (f32, f32)) {
        let c = inks(ink);
        let now = Instant::now();
        self.draw_trail(f, fl, &c, now);
        if g.live {
            let mut tail = self.tail.borrow_mut();
            tail.retain(|(t, _)| now.saturating_duration_since(*t) < TAIL);
            if tail.last().is_none_or(|(_, p)| (p.0 - puck.0).abs() + (p.1 - puck.1).abs() > 1e-4) {
                tail.push((now, puck));
            }
            for w in tail.windows(2) {
                let age = now.saturating_duration_since(w[0].0).as_secs_f32() / TAIL.as_secs_f32();
                let a = (1.0 - age).clamp(0.0, 1.0);
                let seg = Path::line(point(fl, w[0].1), point(fl, w[1].1));
                f.stroke(&seg, line(4.0, fade(c.glow, 0.14 * a)));
                f.stroke(&seg, line(1.2, fade(c.core, 0.7 * a)));
            }
        } else if !self.tail.borrow().is_empty() {
            self.tail.borrow_mut().clear();
        }
    }

    fn draw_trail(&self, f: &mut Frame, fl: Rectangle, c: &Inks, now: Instant) {
        let h = &self.hand;
        let k = match h.lift {
            None if h.held => 1.0,
            None => 0.0,
            Some(l) => trail_light(now.saturating_duration_since(l)),
        };
        if k <= 0.004 || h.pts.is_empty() {
            return;
        }
        let dark = theme::is_dark();
        if let [p] = h.pts.as_slice() {
            // A tap: a soft glow where it landed.
            f.fill(&Path::circle(point(fl, *p), 9.0 * (1.6 - 0.6 * k)), fade(c.halo, 0.22 * k));
            return;
        }
        let path = polyline(fl, &h.pts, false);
        let halo: &[(f32, f32)] = if dark { &[(10.0, 0.07), (6.0, 0.13), (3.2, 0.2)] } else { &[(7.0, 0.07), (3.4, 0.14)] };
        for (w, a) in halo {
            f.stroke(&path, line(*w, fade(c.halo, a * k)));
        }
        f.stroke(&path, line(if dark { 1.6 } else { 1.4 }, fade(c.beam, 0.88 * k)));
    }
}

/// The automation's dot (over the puck: inside its cap where the puck follows it).
pub fn dot(f: &mut Frame, fl: Rectangle, g: &Glide, ink: Color) {
    let Some(d) = g.dot else { return };
    let c = inks(ink);
    let p = point(fl, d);
    if theme::is_dark() {
        f.fill(&Path::circle(p, 6.0), fade(c.glow, 0.10));
        f.fill(&Path::circle(p, 3.6), fade(c.core, 0.28));
        f.fill(&Path::circle(p, 2.2), fade(c.beam, 0.95));
    } else {
        f.fill(&Path::circle(p, 5.0), fade(c.glow, 0.14));
        f.fill(&Path::circle(p, 2.4), fade(c.core, 0.95));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::xy_route::{Axis, Drive};

    fn route(v: f32) -> Arc<Route> {
        let a = Axis::sample(1.0, 512, |u| u as f32 * v);
        Arc::new(Route::new(Drive::Moves(Arc::new(a)), Drive::Still(0.5), 1e-4).expect("route"))
    }

    #[test]
    fn the_trail_holds_then_eases_out() {
        assert_eq!(trail_light(Duration::ZERO), 1.0);
        assert_eq!(trail_light(HOLD), 1.0);
        let mid = trail_light(HOLD + (GONE - HOLD) / 2);
        assert!((mid - 0.5).abs() < 1e-3, "{mid}");
        assert!(trail_light(GONE - Duration::from_millis(100)) < 0.01);
        assert_eq!(trail_light(GONE), 0.0);
    }

    #[test]
    fn the_breath_stays_between_half_and_full() {
        for ms in (0..20_000).step_by(37) {
            let b = breath(f64::from(ms));
            assert!((0.5 - 1e-6..=1.0 + 1e-6).contains(&b), "{b}");
            assert!(level(b) < LEVELS);
        }
        assert_eq!(level(1.0), LEVELS - 1);
        assert_eq!(level(0.5), 0);
        assert_eq!(level(0.0), 0, "clamped");
    }

    #[test]
    fn the_drawing_is_kept_until_the_route_or_the_pad_changes() {
        let layer = Layer::default();
        let fl = Rectangle::new(Point::new(6.0, 15.0), Size::new(120.0, 98.0));
        let ink = Color::from_rgb(0.6, 0.8, 1.0);
        let a = route(1.0);
        layer.refresh(Key::of(&a, fl, ink));
        assert!(layer.kept(&a, fl, ink));
        // The same route again (the app's memo hands back the same one): kept.
        layer.refresh(Key::of(&a, fl, ink));
        assert!(layer.kept(&a, fl, ink));
        // A new route (the automation changed): not the one kept.
        let b = route(0.5);
        assert!(!layer.kept(&b, fl, ink));
        layer.refresh(Key::of(&b, fl, ink));
        assert!(layer.kept(&b, fl, ink) && !layer.kept(&a, fl, ink));
        // Another size or ink: drawn again.
        let wider = Rectangle { width: 200.0, ..fl };
        assert!(!layer.kept(&b, wider, ink));
        assert!(!layer.kept(&b, fl, Color::WHITE));
    }

    #[test]
    fn the_hand_records_its_stroke_and_lets_go() {
        let mut layer = Layer::default();
        layer.to((0.9, 0.9));
        assert!(layer.hand.pts.is_empty(), "nothing before a press");
        layer.begin((0.5, 0.5));
        layer.drag(0.1, -0.1, false);
        layer.drag(0.1, 0.0, true);
        assert_eq!(layer.hand.pts.len(), 3);
        let last = layer.hand.pts[2];
        assert!((last.0 - 0.61).abs() < 1e-5 && (last.1 - 0.6).abs() < 1e-5, "{last:?}");
        assert!(layer.hand.lift.is_none());
        layer.end();
        assert!(layer.hand.lift.is_some());
        // A frame while it fades asks for the next.
        let now = Instant::now();
        assert!(layer.frame::<()>(&Event::Window(window::Event::RedrawRequested(now))).is_some());
        // Gone: dropped, and no more frames.
        let later = now + GONE + Duration::from_millis(10);
        assert!(layer.frame::<()>(&Event::Window(window::Event::RedrawRequested(later))).is_none());
        assert!(layer.hand.pts.is_empty());
    }
}
