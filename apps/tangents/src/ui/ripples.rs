//! Ripples of serenity: when a to-do is marked done, rings spread from its checkbox across the
//! whole window, over everything, like drops falling one after another into still water (see
//! `app::todo_pick`). And the to-do's "show": its region outlined for a moment.
//!
//! A set is [`RINGS`] thin rings (a grander one, [`GRAND_RINGS`], when the last open to-do is
//! done), born [`STAGGER`] apart, each living [`LIFE`]: its radius eases out from the centre past
//! the window's farthest corner, its alpha fading as it goes. Each ring is a 1 px core under two
//! wider, fainter strokes (the glow), its hue along the theme's cool inks: cyan into violet like
//! the wordmark, into the glow pad's hue when one is set. A faint echo trails each ring (the
//! water's second wave), and the backdrop at the centre brightens a little as the first drop
//! lands. Strokes only: no per-pixel work. Drawn on one canvas in the window's top layer, which
//! takes no input and draws nothing at rest.

use crate::ui::theme;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};

/// Rings in a set, and in the grander set of the last open to-do.
pub const RINGS: usize = 6;
pub const GRAND_RINGS: usize = 9;
/// Between one ring's birth and the next's (seconds).
pub const STAGGER: f32 = 0.22;
pub const GRAND_STAGGER: f32 = 0.26;
/// A ring's life (seconds).
pub const LIFE: f32 = 2.4;
pub const GRAND_LIFE: f32 = 3.4;
/// The most sets spreading at once (a new one past it takes the oldest's place).
pub const MAX_SETS: usize = 4;
/// How far past the farthest corner a ring ends (of that distance).
const REACH: f32 = 1.08;
/// A ring's alpha at its birth.
const ALPHA: f32 = 0.85;
/// The outline of a to-do's region ("show"): how long it stays, and its last part fading.
pub const FLASH: f32 = 1.5;
const FLASH_FADE: f32 = 0.6;

/// One set of rings: where it started (window points), its age (seconds) and whether it is the
/// grander one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub at: Point,
    pub age: f32,
    pub grand: bool,
}

/// A ring now: its radius (points), alpha (0 … 1) and where it is along the hues (0 … 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub radius: f32,
    pub alpha: f32,
    pub hue: f32,
}

/// A set's rings, stagger and life.
pub fn shape(grand: bool) -> (usize, f32, f32) {
    if grand { (GRAND_RINGS, GRAND_STAGGER, GRAND_LIFE) } else { (RINGS, STAGGER, LIFE) }
}

/// How long a set lives, its last ring's end (seconds).
pub fn set_life(grand: bool) -> f32 {
    let (n, stagger, life) = shape(grand);
    (n - 1) as f32 * stagger + life
}

/// The ease of a ring's spread: quick at first, slowing as it goes (cubic ease-out).
pub fn ease_out(p: f32) -> f32 {
    let q = 1.0 - p.clamp(0.0, 1.0);
    1.0 - q * q * q
}

/// The distance from `at` to the farthest corner of a `w` × `h` window.
pub fn far_corner(at: Point, w: f32, h: f32) -> f32 {
    let dx = at.x.max(w - at.x).max(0.0);
    let dy = at.y.max(h - at.y).max(0.0);
    dx.hypot(dy)
}

/// Ring `k` of a set at age `age` (seconds) reaching `reach` points at its end; none before its
/// birth and after its life.
pub fn ring(k: usize, age: f32, grand: bool, reach: f32) -> Option<Ring> {
    let (n, stagger, life) = shape(grand);
    if k >= n {
        return None;
    }
    let a = age - k as f32 * stagger;
    if !(0.0..life).contains(&a) {
        return None;
    }
    let p = a / life;
    // Later drops are a little quieter; every ring fades as it spreads.
    let quiet = 1.0 - 0.35 * k as f32 / n as f32;
    let alpha = ALPHA * quiet * (1.0 - p).powf(1.6);
    Some(Ring { radius: reach * REACH * ease_out(p), alpha, hue: if n > 1 { k as f32 / (n - 1) as f32 } else { 0.0 } })
}

/// The backdrop's brightening at a set's centre at age `age`: its radius and alpha (none after
/// it has faded).
pub fn bloom(age: f32) -> Option<(f32, f32)> {
    const T: f32 = 0.9;
    if !(0.0..T).contains(&age) {
        return None;
    }
    let p = age / T;
    Some((40.0 + 140.0 * ease_out(p), 0.10 * (1.0 - p) * (1.0 - p)))
}

/// The outline's alpha at age `age` (seconds; none once it is gone).
pub fn flash_alpha(age: f32) -> Option<f32> {
    if !(0.0..FLASH).contains(&age) {
        return None;
    }
    let fade_from = FLASH - FLASH_FADE;
    Some(if age < fade_from { 1.0 } else { 1.0 - (age - fade_from) / FLASH_FADE })
}

/// The hues the rings go through: cyan into violet (the wordmark's), then the glow pad's hue
/// when one is set; as inks that read on the theme's ground.
pub fn hues(glow: Option<Color>) -> Vec<Color> {
    let ink = |k: usize| theme::track_ink(crate::ui::palette::PALETTE[k]);
    let mut v = vec![ink(12), ink(14)];
    if let Some(g) = glow {
        v.push(theme::track_ink(g));
    }
    v
}

/// The colour at `t` (0 … 1) along `hues`.
pub fn along(hues: &[Color], t: f32) -> Color {
    match hues {
        [] => theme::accent(),
        [c] => *c,
        _ => {
            let x = t.clamp(0.0, 1.0) * (hues.len() - 1) as f32;
            let i = (x.floor() as usize).min(hues.len() - 2);
            let f = x - i as f32;
            let (a, b) = (hues[i], hues[i + 1]);
            Color::from_rgb(a.r + (b.r - a.r) * f, a.g + (b.g - a.g) * f, a.b + (b.b - a.b) * f)
        }
    }
}

/// What the top layer draws now: ripple sets, and a region's outline with its age.
#[derive(Clone, Debug, Default)]
pub struct Halo {
    pub sets: Vec<Set>,
    pub hues: Vec<Color>,
    pub flash: Option<(Rectangle, f32)>,
}

impl Halo {
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.flash.is_none()
    }
}

/// Strokes a glowing line along `path`: two wide faint strokes under a thin core.
fn glow_stroke(frame: &mut Frame, path: &Path, c: Color, alpha: f32) {
    for (w, a) in [(7.0, 0.07), (3.0, 0.18), (1.0, 1.0)] {
        frame.stroke(path, Stroke::default().with_width(w).with_color(theme::fade(c, alpha * a)));
    }
}

impl<M> canvas::Program<M> for Halo {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let light = if theme::is_dark() { Color::WHITE } else { along(&self.hues, 0.0) };
        for s in &self.sets {
            if let Some((r, a)) = bloom(s.age) {
                // A soft disc: a few circles, each fainter and wider.
                for k in 1..=4 {
                    frame.fill(&Path::circle(s.at, r * k as f32 / 4.0), theme::fade(light, a * 0.3));
                }
            }
            let reach = far_corner(s.at, bounds.width, bounds.height);
            let (n, _, _) = shape(s.grand);
            for k in 0..n {
                let Some(r) = ring(k, s.age, s.grand, reach) else { continue };
                let c = along(&self.hues, r.hue);
                glow_stroke(&mut frame, &Path::circle(s.at, r.radius), c, r.alpha);
                // The echo: a fainter ring trailing it.
                if r.radius > 24.0 {
                    let echo = Path::circle(s.at, r.radius * 0.9);
                    frame.stroke(&echo, Stroke::default().with_width(1.0).with_color(theme::fade(c, r.alpha * 0.22)));
                }
            }
        }
        if let Some((rect, age)) = self.flash
            && let Some(a) = flash_alpha(age)
        {
            let c = along(&self.hues, 0.0);
            let path = Path::rounded_rectangle(rect.position(), rect.size(), 4.0.into());
            glow_stroke(&mut frame, &path, c, a);
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_are_born_apart_spread_with_an_ease_and_fade() {
        // Ring 0 at its birth: at the centre, brightest.
        let r0 = ring(0, 0.0, false, 1000.0).unwrap();
        assert_eq!(r0.radius, 0.0);
        assert!((r0.alpha - ALPHA).abs() < 1e-6);
        // Ring 1 is not born until one stagger later.
        assert!(ring(1, STAGGER - 0.01, false, 1000.0).is_none());
        assert!(ring(1, STAGGER + 0.01, false, 1000.0).is_some());
        // Ease-out: half its life, more than half its way; the radius grows, the alpha falls.
        let half = ring(0, LIFE / 2.0, false, 1000.0).unwrap();
        assert!(half.radius > 0.8 * 1000.0 * REACH * 0.5 && half.radius < 1000.0 * REACH);
        let mut last = ring(0, 0.0, false, 1000.0).unwrap();
        for i in 1..24 {
            let r = ring(0, i as f32 * LIFE / 24.0, false, 1000.0).unwrap();
            assert!(r.radius > last.radius && r.alpha < last.alpha, "at step {i}");
            last = r;
        }
        // At its end it is past the farthest corner, and gone.
        assert!(ring(0, LIFE - 1e-3, false, 1000.0).unwrap().radius > 1000.0);
        assert!(ring(0, LIFE, false, 1000.0).is_none());
        // Its hue: the first ring cyan's end, the last violet's.
        assert_eq!(ring(0, 0.1, false, 1.0).unwrap().hue, 0.0);
        assert_eq!(ring(RINGS - 1, (RINGS - 1) as f32 * STAGGER + 0.1, false, 1.0).unwrap().hue, 1.0);
        assert!(ring(RINGS, 10.0, false, 1.0).is_none());
    }

    #[test]
    fn a_set_lives_until_its_last_ring_ends_the_grand_one_longer() {
        assert!((set_life(false) - (5.0 * 0.22 + 2.4)).abs() < 1e-5);
        assert!(set_life(true) > set_life(false) + 1.5);
        let last = RINGS - 1;
        assert!(ring(last, set_life(false) - 0.01, false, 1.0).is_some());
        assert!((0..RINGS).all(|k| ring(k, set_life(false), false, 1.0).is_none()));
        assert_eq!(shape(true).0, GRAND_RINGS);
        // The centre's light: only at the start.
        assert!(bloom(0.1).is_some() && bloom(1.0).is_none());
    }

    #[test]
    fn rings_reach_past_the_farthest_corner_from_anywhere() {
        assert_eq!(far_corner(Point::new(0.0, 0.0), 300.0, 400.0), 500.0);
        assert_eq!(far_corner(Point::new(150.0, 200.0), 300.0, 400.0), 250.0);
        assert_eq!(far_corner(Point::new(300.0, 400.0), 300.0, 400.0), 500.0);
    }

    #[test]
    fn the_outline_stays_then_fades() {
        assert_eq!(flash_alpha(0.0), Some(1.0));
        assert_eq!(flash_alpha(FLASH - FLASH_FADE - 0.01), Some(1.0));
        assert!(flash_alpha(FLASH - 0.1).unwrap() < 0.2);
        assert_eq!(flash_alpha(FLASH), None);
    }

    #[test]
    fn hues_go_from_cyan_to_violet_and_on_to_the_glow() {
        let h = vec![Color::from_rgb(0.0, 1.0, 1.0), Color::from_rgb(1.0, 0.0, 1.0), Color::from_rgb(1.0, 1.0, 0.0)];
        assert_eq!(along(&h, 0.0), h[0]);
        assert_eq!(along(&h, 0.5), h[1]);
        assert_eq!(along(&h, 1.0), h[2]);
        let q = along(&h, 0.25);
        assert!((q.r - 0.5).abs() < 1e-6 && (q.g - 0.5).abs() < 1e-6);
    }
}
