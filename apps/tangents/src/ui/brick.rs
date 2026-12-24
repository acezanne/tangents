//! tg-brick's pad: a large xy pad over its brick display.
//!
//! Up is `amount` (bottom "open": nothing happens; top "bricked"), across is `character` (left
//! "clean", right "hard"). Press to put the puck there (on the puck: pick it up), drag to move it
//! (shift: ten times finer), double-click for the default (bottom centre: off). The same input as
//! the aux sends' pad ([`XyInput`]).
//!
//! Behind the puck, the bricks: a column per frequency band (log-spaced), a row per 3 dB. Bricks
//! up to the output level are lit in the track's ink; the ones between the output and the driven
//! input are signature red (what was taken off); the rest are barely there. All drawn uncached:
//! no text in a cache layer, and nothing at all while the effect is folded (no canvas).

use crate::ui::piano_roll::label;
use crate::ui::puck;
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use crate::ui::xy_path::{self, Glide, Layer};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_dsp::BrickReading;
use soundcraft_dsp::plugins::brick::BANDS;
use std::time::{Duration, Instant};

/// The height its travel tests lay it out at.
#[cfg(test)]
const HEIGHT: f32 = 128.0;
/// Rows of bricks, 3 dB each, the top one ending at 0 dBFS.
pub const ROWS: usize = 14;
const STEP_DB: f32 = 3.0;
const FLOOR_DB: f32 = -(ROWS as f32) * STEP_DB;
/// Margins around the field: the axis words above and below.
const TOP: f32 = 15.0;
const BOTTOM: f32 = 15.0;
const SIDE: f32 = 6.0;
const GAP: f32 = 2.0;
pub(crate) const PUCK_R: f32 = 7.0;
/// How near the puck a press picks it up (and the pointer shows its ring and the hand).
pub(crate) const HIT_R: f32 = PUCK_R + 4.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// The display's release (dB per second) and its frame interval.
const RELEASE_DB_S: f32 = 30.0;
const FRAME_S: f32 = 1.0 / 30.0;

/// What the pad shows: the puck's place, and the bricks.
pub struct Pad {
    pub character: f32,
    pub amount: f32,
    pub ink: Color,
    pub input: [f32; BANDS],
    pub output: [f32; BANDS],
    /// A lane drives a parameter: the puck follows playback, and moving it writes points.
    pub automated: bool,
    /// Its automation's route, dot and the hand's trail (see `xy_path`).
    pub route: Glide,
}

/// The bricks' levels as shown: instant up, released at [`RELEASE_DB_S`], stepped at most 30
/// times a second.
#[derive(Clone, Copy, Debug)]
pub struct Display {
    pub slot: usize,
    pub input: [f32; BANDS],
    pub output: [f32; BANDS],
    /// The latest reading (loudness and gain reduction for the readout).
    pub reading: BrickReading,
    pending: Option<BrickReading>,
    since: f32,
}

impl Default for Display {
    fn default() -> Self {
        Display { slot: 0, input: [FLOOR_DB; BANDS], output: [FLOOR_DB; BANDS], reading: BrickReading::default(), pending: None, since: 0.0 }
    }
}

impl Display {
    /// A fresh reading from the player (kept for the next frame).
    pub fn feed(&mut self, slot: usize, r: BrickReading) {
        if slot != self.slot {
            *self = Display { slot, ..Display::default() };
        }
        // Between two frames the louder of the readings stands.
        self.pending = Some(match self.pending {
            Some(p) => BrickReading {
                input_db: std::array::from_fn(|i| p.input_db[i].max(r.input_db[i])),
                output_db: std::array::from_fn(|i| p.output_db[i].max(r.output_db[i])),
                ..r
            },
            None => r,
        });
        self.reading = r;
    }

    /// Moves the display on by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        self.since += dt;
        if self.since < FRAME_S {
            return;
        }
        let fall = RELEASE_DB_S * self.since;
        self.since = 0.0;
        let p = self.pending.take();
        let go = |shown: &mut [f32; BANDS], now: Option<&[f32; BANDS]>| {
            for (i, s) in shown.iter_mut().enumerate() {
                let target = now.map_or(FLOOR_DB, |n| n[i].max(FLOOR_DB));
                *s = if target > *s { target } else { (*s - fall).max(target) };
            }
        };
        go(&mut self.input, p.as_ref().map(|r| &r.input_db));
        go(&mut self.output, p.as_ref().map(|r| &r.output_db));
    }

    /// Anything lit (frames are needed while it falls).
    pub fn live(&self) -> bool {
        self.input.iter().chain(&self.output).any(|v| *v > FLOOR_DB) || self.pending.is_some()
    }
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    hovered: bool,
    /// The pointer on the puck (within its hit radius): its ring shows.
    on_puck: bool,
    last: Point,
    last_press: Option<Instant>,
    shift: bool,
    /// The route's drawings and the hand's trail (see `xy_path`).
    layer: Layer,
}

pub fn view<'a, M: 'a>(pad: Pad, on: impl Fn(XyInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, XyInput> = canvas::Canvas::new(pad).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

/// The field (where the puck's centre can be) for a pad of `size`.
pub(crate) fn field(size: Size) -> Rectangle {
    Rectangle::new(Point::new(SIDE, TOP), Size::new((size.width - 2.0 * SIDE).max(1.0), (size.height - TOP - BOTTOM).max(1.0)))
}

/// Travel (character, amount; 0..1, up positive) for a point of a pad of `size`.
pub fn travel_at(size: Size, p: Point) -> (f32, f32) {
    let f = field(size);
    (((p.x - f.x) / f.width).clamp(0.0, 1.0), (1.0 - (p.y - f.y) / f.height).clamp(0.0, 1.0))
}

/// Which bricks of a column are lit: `(lit, taken)` for row `r` (0 at the bottom).
pub fn brick(input_db: f32, output_db: f32, r: usize, amount: f32) -> (bool, bool) {
    let mid = FLOOR_DB + (r as f32 + 0.5) * STEP_DB;
    let lit = output_db >= mid;
    (lit, !lit && amount > 0.0 && input_db >= mid)
}

/// Where the puck for travel `(x, y)` sits on a pad of `size`.
pub(crate) fn puck_at(size: Size, (x, y): (f32, f32)) -> Point {
    let f = field(size);
    Point::new(f.x + x.clamp(0.0, 1.0) * f.width, f.y + (1.0 - y.clamp(0.0, 1.0)) * f.height)
}

impl Pad {
    /// What it reads (see `pads::cell`): across the character, up the drive.
    pub fn values(&self) -> (String, String) {
        let drive = soundcraft_dsp::plugins::brick::drive_db(self.amount);
        (format!("{:.0}% hard", self.character * 100.0), format!("+{drive:.1} db"))
    }

    fn puck(&self, size: Size) -> Point {
        puck_at(size, (self.character, self.amount))
    }
}

/// The tg- pads' mouse: press to put the puck there (on the puck at `puck`: pick it up), drag
/// to move it (shift: finer), double-click for the default.
pub(crate) fn interact(state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor, puck: Point) -> Option<Action<XyInput>> {
    let publish = |input| Some(Action::publish(input).and_capture());
    match event {
        // A fading trail's frames.
        Event::Window(_) => state.layer.frame(event),
        Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            state.shift = m.shift();
            None
        }
        // A right click (it does not move the puck): the pad's automation menu.
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
            let at = cursor.position()?;
            publish(XyInput::Context(crate::ui::knob::Spot { at, bounds }))
        }
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            let p = cursor.position_in(bounds)?;
            let now = Instant::now();
            if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                state.last_press = None;
                return publish(XyInput::Reset);
            }
            state.last_press = Some(now);
            state.pressed = true;
            state.last = p;
            let on_puck = p.distance(puck) <= HIT_R;
            let at = travel_at(bounds.size(), if on_puck { puck } else { p });
            state.layer.begin(at);
            publish(XyInput::Begin((!on_puck).then_some(at)))
        }
        Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
            let p = cursor.position_from(bounds.position())?;
            let (dx, dy) = (p.x - state.last.x, p.y - state.last.y);
            state.last = p;
            if dx == 0.0 && dy == 0.0 {
                return None;
            }
            let f = field(bounds.size());
            let (dx, dy) = (dx / f.width, dy / f.height);
            state.layer.drag(dx, dy, state.shift);
            publish(XyInput::Drag { dx, dy, fine: state.shift })
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
            state.pressed = false;
            state.on_puck = puck::over(cursor, bounds, puck, HIT_R);
            state.layer.end();
            publish(XyInput::End)
        }
        Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
            let hovered = cursor.is_over(bounds);
            let on_puck = puck::over(cursor, bounds, puck, HIT_R);
            (hovered != state.hovered || on_puck != state.on_puck).then(|| {
                state.hovered = hovered;
                state.on_puck = on_puck;
                Action::request_redraw()
            })
        }
        _ => None,
    }
}

impl State {
    /// Hovered or held: the pad lights up.
    pub(crate) fn hot(&self) -> bool {
        self.hovered || self.pressed
    }

    /// The puck's ring: held, or the pointer (`at`, in the pad) on the puck at `p`. Read off the
    /// pointer as it is drawn (a scroll under a still pointer moves the puck away from it); the
    /// state's own note of it only asks for the redraw as the pointer comes and goes.
    pub(crate) fn ring(&self, at: Option<Point>, p: Point) -> puck::Ring {
        puck::Ring::of(self.pressed, at.is_some_and(|c| c.distance(p) <= HIT_R))
    }
}

/// The pad's card: a rounded glass plate on the secondary background (see `theme::pad_face`).
pub(crate) fn draw_plate(f: &mut Frame, size: Size, hot: bool) {
    let outline = Path::rounded_rectangle(Point::new(0.5, 0.5), Size::new(size.width - 1.0, size.height - 1.0), 5.0.into());
    for c in theme::pad_face(hot) {
        f.fill(&outline, c);
    }
    f.stroke(&outline, Stroke::default().with_width(1.0).with_color(ink(if hot { 66 } else { 44 })));
}

/// tg-brick's level line: one horizontal line through the puck at `p`, across the field (a dark
/// line under a light one, readable over lit bricks). The other pads draw none.
pub(crate) fn draw_level_line(f: &mut Frame, fl: Rectangle, p: Point, state: &State) {
    let under = Stroke::default().with_width(3.0).with_color(theme::fade(theme::background(), 0.7));
    let over = Stroke::default().with_width(1.0).with_color(ink(if state.hot() { 150 } else { 110 }));
    let line = Path::line(Point::new(fl.x, p.y), Point::new(fl.x + fl.width, p.y));
    f.stroke(&line, under);
    f.stroke(&line, over);
}

/// The puck at `p` (see `puck`): the glowing dot in `ink`, its ring under the pointer or held;
/// an accent mark in its middle while a lane drives it.
pub(crate) fn draw_puck(f: &mut Frame, p: Point, ring: puck::Ring, automated: bool, ink: Color) {
    puck::draw(f, p, ink, 1.0, ring);
    if automated {
        f.fill(&Path::circle(p, 1.5), theme::accent());
    }
}

/// A tg- pad's drawing finished from its ground `f` (the plate and what is behind the puck,
/// drawn): the automation's route (cached, see `xy_path`), then the hand's trail, the puck at
/// `p` in `ink` (the track's colour; its ring with the pointer `at` on it), and the automation's
/// dot on top.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish(
    f: Frame,
    renderer: &Renderer,
    at: Option<Point>,
    fl: Rectangle,
    p: Point,
    state: &State,
    automated: bool,
    route: &Glide,
    ink: Color,
) -> Vec<Geometry> {
    let size = f.size();
    let mut out = vec![f.into_geometry()];
    out.extend(state.layer.route(renderer, size, fl, route, ink));
    let mut top = Frame::new(renderer, size);
    state.layer.marks(&mut top, fl, route, ink, xy_path::travel(fl, p));
    draw_puck(&mut top, p, state.ring(at, p), automated, ink);
    xy_path::dot(&mut top, fl, route, ink);
    out.push(top.into_geometry());
    out
}

/// The four axis words (top, bottom, left and right along the bottom edge), in the pads' helper
/// ink. The values go under the pad (see `pads::cell`).
pub(crate) fn draw_axes(f: &mut Frame, size: Size, words: [&str; 4]) {
    let size_t = theme::CAPTION - 1.0;
    let (top_y, bottom_y) = (TOP / 2.0, size.height - BOTTOM / 2.0);
    let mid_x = size.width / 2.0;
    let [top, bottom, left, right] = words;
    let c = theme::pad_helper();
    label(f, top, Point::new(mid_x, top_y), size_t, c, Alignment::Center);
    label(f, bottom, Point::new(mid_x, bottom_y), size_t, c, Alignment::Center);
    label(f, left, Point::new(SIDE + 2.0, bottom_y), size_t, c, Alignment::Left);
    label(f, right, Point::new(size.width - SIDE - 2.0, bottom_y), size_t, c, Alignment::Right);
}

/// The pads' pointer: the drag's (a grabbing hand) while held, the hand on the puck at `puck`,
/// a crosshair over the rest of the pad.
pub(crate) fn pointer(state: &State, bounds: Rectangle, cursor: mouse::Cursor, puck: Point) -> mouse::Interaction {
    puck::interaction(state.pressed, puck::over(cursor, bounds, puck, HIT_R), cursor.is_over(bounds), mouse::Interaction::Crosshair)
}

impl canvas::Program<XyInput> for Pad {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<XyInput>> {
        interact(state, event, bounds, cursor, self.puck(bounds.size()))
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let hot = state.hot();
        let fl = field(size);
        draw_plate(&mut f, size, hot);
        // The bricks.
        let cw = fl.width / BANDS as f32;
        let rh = fl.height / ROWS as f32;
        let ink = theme::fade(self.ink, 0.62);
        let taken = theme::fade(theme::SIGNATURE, 0.9);
        for b in 0..BANDS {
            let (i, o) = (self.input.get(b).copied().unwrap_or(FLOOR_DB), self.output.get(b).copied().unwrap_or(FLOOR_DB));
            for r in 0..ROWS {
                let (lit, red) = brick(i, o, r, self.amount);
                let color = if lit {
                    ink
                } else if red {
                    taken
                } else {
                    theme::ink(10)
                };
                let x = fl.x + b as f32 * cw + GAP / 2.0;
                let y = fl.y + fl.height - (r as f32 + 1.0) * rh + GAP / 2.0;
                f.fill(&Path::rounded_rectangle(Point::new(x, y), Size::new((cw - GAP).max(1.0), (rh - GAP).max(1.0)), 1.5.into()), color);
            }
        }
        draw_axes(&mut f, size, ["bricked", "open", "clean", "hard"]);
        // Its level line (the one pad that keeps a line through the puck), the route and the
        // puck.
        draw_level_line(&mut f, fl, self.puck(size), state);
        finish(f, renderer, cursor.position_in(bounds), fl, self.puck(size), state, self.automated, &self.route, self.ink)
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        pointer(state, bounds, cursor, self.puck(bounds.size()))
    }
}

/// The loudness readout's figure: "-9.2", or a dash before anything was measured.
pub fn lufs_text(v: f32) -> String {
    if v > -70.0 { format!("{v:.1}") } else { "–".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pad_maps_up_to_amount_and_across_to_character() {
        let size = Size::new(300.0, HEIGHT);
        assert_eq!(travel_at(size, Point::new(SIDE, HEIGHT - BOTTOM)), (0.0, 0.0));
        assert_eq!(travel_at(size, Point::new(300.0, 0.0)), (1.0, 1.0));
        let (x, y) = travel_at(size, Point::new(150.0, TOP + (HEIGHT - TOP - BOTTOM) / 2.0));
        assert!((x - 0.5).abs() < 1e-6 && (y - 0.5).abs() < 1e-6);
    }

    #[test]
    fn over_the_puck_its_ring_shows_and_the_hand_elsewhere_the_crosshair_held_the_drag() {
        let bounds = Rectangle::new(Point::new(100.0, 50.0), Size::new(200.0, HEIGHT));
        let puck = puck_at(bounds.size(), (0.5, 0.5));
        let mut state = State::default();
        let moved = |p: Point| Event::Mouse(mouse::Event::CursorMoved { position: p });
        let at = |p: Point| mouse::Cursor::Available(Point::new(bounds.x + p.x, bounds.y + p.y));
        // On the pad, away from the puck: no ring, the crosshair.
        let away = Point::new(puck.x + 40.0, puck.y);
        assert!(interact(&mut state, &moved(away), bounds, at(away), puck).is_some(), "hovered: a redraw");
        assert_eq!(state.ring(Some(away), puck), puck::Ring::None);
        assert_eq!(pointer(&state, bounds, at(away), puck), mouse::Interaction::Crosshair);
        // On the dot (inside its hit radius): its ring, the hand; the move asks for one redraw.
        let on = Point::new(puck.x + HIT_R - 1.0, puck.y);
        assert!(interact(&mut state, &moved(on), bounds, at(on), puck).is_some(), "onto the puck: a redraw");
        assert!(interact(&mut state, &moved(on), bounds, at(on), puck).is_none(), "resting there: nothing more");
        assert_eq!(state.ring(Some(on), puck), puck::Ring::Hover);
        assert_eq!(pointer(&state, bounds, at(on), puck), mouse::Interaction::Pointer);
        // Held: the ring stays, the drag's cursor.
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(interact(&mut state, &press, bounds, at(on), puck).is_some());
        assert_eq!(state.ring(Some(on), puck), puck::Ring::Held);
        assert_eq!(pointer(&state, bounds, at(on), puck), mouse::Interaction::Grabbing);
        // Off the pad: nothing.
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let _ = interact(&mut state, &release, bounds, mouse::Cursor::Unavailable, puck);
        assert_eq!(state.ring(None, puck), puck::Ring::None);
        assert_eq!(pointer(&state, bounds, mouse::Cursor::Unavailable, puck), mouse::Interaction::default());
    }

    #[test]
    fn only_tg_brick_draws_a_line_through_its_puck() {
        // Every pad of the family, and the sends' and performance pads: what each draws.
        let pads = [
            ("brick", include_str!("brick.rs")),
            ("brick_bands", include_str!("brick_bands.rs")),
            ("basics", include_str!("basics.rs")),
            ("chop", include_str!("chop.rs")),
            ("dub", include_str!("dub.rs")),
            ("duck", include_str!("duck.rs")),
            ("space", include_str!("space.rs")),
            ("synth_pads", include_str!("synth_pads.rs")),
            ("tune", include_str!("tune.rs")),
            ("sunnnnnnn", include_str!("sunnnnnnn.rs")),
            ("variance", include_str!("variance.rs")),
            ("xy", include_str!("xy.rs")),
            ("perf", include_str!("perf.rs")),
        ];
        for (name, src) in pads {
            // Its code: no comments, no tests.
            let body = src.split("mod tests {").next().unwrap_or(src);
            let code: String = body.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            let draws_line = code.contains("draw_level_line(&mut f");
            assert_eq!(draws_line, name == "brick", "{name}: a line through the puck");
            assert!(!code.contains("draw_cross") && !code.contains("draw_cap"), "{name}: the old crosshair handle");
            // Each puck is the shared one.
            assert!(code.contains("puck::draw(") || code.contains("finish(f, renderer"), "{name}: the shared puck");
        }
    }

    #[test]
    fn bricks_light_to_the_output_and_redden_to_the_input_only_with_an_amount() {
        // Output at -20 dB, input at -8: rows below -20 lit, rows from -20 to -8 red.
        let rows: Vec<(bool, bool)> = (0..ROWS).map(|r| brick(-8.0, -20.0, r, 0.5)).collect();
        let lit = rows.iter().filter(|r| r.0).count();
        let red = rows.iter().filter(|r| r.1).count();
        assert_eq!(lit, 7, "-42 .. -21 (centres -40.5 .. -22.5)");
        assert_eq!(red, 4, "centres -19.5 .. -10.5");
        assert!((0..ROWS).all(|r| !brick(-8.0, -20.0, r, 0.0).1), "no red at amount 0");
    }

    #[test]
    fn the_display_rises_at_once_falls_slowly_and_steps_thirty_times_a_second() {
        let mut d = Display::default();
        let r = BrickReading { output_db: [-6.0; BANDS], input_db: [-3.0; BANDS], ..BrickReading::default() };
        d.feed(0, r);
        d.step(0.01);
        assert_eq!(d.output[0], FLOOR_DB, "not a frame yet");
        d.step(0.03);
        assert_eq!(d.output[0], -6.0);
        d.step(0.1);
        assert!((d.output[0] - (-9.0)).abs() < 1e-4, "{}", d.output[0]);
        assert!(d.live());
        for _ in 0..100 {
            d.step(0.05);
        }
        assert!(!d.live());
    }
}
