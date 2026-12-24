//! tg-brick premium's band pad: one wide plate over 20 Hz … 20 kHz (log, tg-basics' graph's
//! scale), cut by its two crossovers into low, mid and high. In tg-brick's family: the same
//! plate and puck.
//!
//! - **The separators** are the crossovers: drag one sideways to move it (it stops at its range's
//!   ends and keeps its distance from the other one, see `bands::split_range`), double-click it
//!   for its default. Its frequency is written under it.
//! - **Each band is an xy pad** of its own compressor: across its character (left gentle, right
//!   hard), up its amount (bottom off). Press to put its puck there (on the puck: pick it up),
//!   drag to move it (shift: ten times finer), double-click for off, right-click for the pad's
//!   menu: the tg- pads' input ([`XyInput`]), the band named with it.
//!
//! Behind each puck its compressor's curve (input level across the band, output up), the band's
//! level now (a faint fill from the bottom) and its reduction now (a bar down from the top at
//! its right, in the track's ink). Over each band what its puck says ("4.0:1 · -18 db"), under it its name.
//! All drawn uncached, as tg-brick's bricks.

use crate::ui::basics::hz_text;
use crate::ui::brick::{HIT_R, draw_plate};
use crate::ui::knob::Spot;
use crate::ui::piano_roll::label;
use crate::ui::puck;
use crate::ui::theme::{self, ink};
use crate::ui::xy::XyInput;
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_dsp::plugins::basics::{band_hz, reduction};
use soundcraft_dsp::plugins::brick::premium::BAND_NAMES;
use soundcraft_dsp::plugins::brick::premium::bands::{BANDS, BandsReading, MAX_THRESHOLD, character, threshold};
use std::time::{Duration, Instant};

/// Margins around the field: what the pucks say above, the names and frequencies below.
const TOP: f32 = 15.0;
const BOTTOM: f32 = 15.0;
const SIDE: f32 = 6.0;
/// How far a band's own field stays from its edges (its puck never sits on a separator).
const INSET: f32 = 9.0;
/// How near a separator a press picks it up.
pub const GRIP: f32 = 5.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
/// The reduction a band's bar shows at full height, dB.
const GR_FULL_DB: f32 = 24.0;
/// The least room a band's name is written in, and half the room a separator's frequency takes
/// beside it; the narrowest band with all its puck says, and the narrowest that keeps its
/// threshold.
const NAME_W: f32 = 30.0;
const FREQ_HALF: f32 = 26.0;
const WORDS_W: f32 = 150.0;
const THRESHOLD_W: f32 = 40.0;

/// What a press takes hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Band `n`'s pad (0 low, 1 mid, 2 high).
    Band(usize),
    /// Crossover `k` (0 lower, 1 upper).
    Split(usize),
}

/// A separator's input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitInput {
    Begin,
    /// Dragged to this travel (over 20 Hz … 20 kHz), not yet kept in its range.
    To(f32),
    End,
    Reset,
}

/// What the pad asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BandsInput {
    /// Band `n`'s puck picked up, dragged, let go, reset or right-clicked (as a pad's:
    /// character across, amount up).
    Band(usize, XyInput),
    /// Crossover `k` picked up, dragged, let go or reset.
    Split(usize, SplitInput),
}

/// The pad as shown.
#[derive(Clone, Copy, Debug)]
pub struct Bands {
    /// The crossovers as they sound: travel over 20 Hz … 20 kHz, the lower one first.
    pub splits: [f32; 2],
    /// Each band's puck: (character, amount).
    pub pucks: [(f32, f32); BANDS],
    pub ink: Color,
    /// The bands' levels and reductions now.
    pub reading: BandsReading,
    /// Bands with a lane on their compressor.
    pub automated: [bool; BANDS],
}

#[derive(Default)]
pub struct State {
    held: Option<Part>,
    /// The pointer over the pad, and what it is on (a puck: true).
    over: bool,
    on: Option<(Part, bool)>,
    last: Point,
    /// A held separator: how far from it the press was.
    grab: f32,
    last_press: Option<(Instant, Part)>,
    shift: bool,
}

pub fn view<'a, M: 'a>(bands: Bands, on: impl Fn(BandsInput) -> M + 'a) -> Element<'a, M> {
    let e: Element<'a, BandsInput> = canvas::Canvas::new(bands).width(Length::Fill).height(Length::Fill).into();
    e.map(on)
}

/// The whole field (20 Hz at its left edge, 20 kHz at its right) for a pad of `size`.
pub fn field(size: Size) -> Rectangle {
    Rectangle::new(Point::new(SIDE, TOP), Size::new((size.width - 2.0 * SIDE).max(1.0), (size.height - TOP - BOTTOM).max(1.0)))
}

/// The travel (over 20 Hz … 20 kHz) of `x` in field `fl`.
pub fn travel_of(fl: Rectangle, x: f32) -> f32 {
    ((x - fl.x) / fl.width).clamp(0.0, 1.0)
}

/// Travel `(x, y)` (up positive) of a point of a band's field `bf`, and back.
pub fn travel_in(bf: Rectangle, p: Point) -> (f32, f32) {
    (((p.x - bf.x) / bf.width).clamp(0.0, 1.0), (1.0 - (p.y - bf.y) / bf.height).clamp(0.0, 1.0))
}

pub fn point_in(bf: Rectangle, (x, y): (f32, f32)) -> Point {
    Point::new(bf.x + x.clamp(0.0, 1.0) * bf.width, bf.y + (1.0 - y.clamp(0.0, 1.0)) * bf.height)
}

impl Bands {
    /// Where separator `k` is in field `fl`.
    pub fn split_x(&self, fl: Rectangle, k: usize) -> f32 {
        fl.x + fl.width * self.splits[k.min(1)].clamp(0.0, 1.0)
    }

    /// Band `n`'s stretch of field `fl`: from its lower edge to its upper one.
    pub fn span(&self, fl: Rectangle, n: usize) -> (f32, f32) {
        let edges = [fl.x, self.split_x(fl, 0), self.split_x(fl, 1), fl.x + fl.width];
        let n = n.min(BANDS - 1);
        (edges[n], edges[n + 1].max(edges[n]))
    }

    /// Band `n`'s own field (where its puck's centre can be): its stretch, a little in from its
    /// edges.
    pub fn band_field(&self, fl: Rectangle, n: usize) -> Rectangle {
        let (a, b) = self.span(fl, n);
        let inset = INSET.min((b - a) / 4.0);
        Rectangle::new(Point::new(a + inset, fl.y), Size::new((b - a - 2.0 * inset).max(1.0), fl.height))
    }

    /// Where band `n`'s puck is on a pad of `size`.
    pub fn puck(&self, size: Size, n: usize) -> Point {
        point_in(self.band_field(field(size), n), self.pucks[n.min(BANDS - 1)])
    }

    /// What a press at `p` (on a pad of `size`) takes hold of, and whether it is on a puck: a
    /// puck under it first, then a separator beside it, else the band it is in.
    pub fn part_at(&self, size: Size, p: Point) -> (Part, bool) {
        let fl = field(size);
        if let Some(n) = (0..BANDS).find(|n| self.puck(size, *n).distance(p) <= HIT_R) {
            return (Part::Band(n), true);
        }
        if let Some(k) = (0..2).find(|k| (self.split_x(fl, *k) - p.x).abs() <= GRIP) {
            return (Part::Split(k), false);
        }
        let n = (0..BANDS).find(|n| p.x < self.span(fl, *n).1).unwrap_or(BANDS - 1);
        (Part::Band(n), false)
    }

    /// What band `n`'s puck says: its ratio and attack, its threshold (or off).
    pub fn texts(&self, n: usize) -> (String, String) {
        let (x, y) = self.pucks[n.min(BANDS - 1)];
        let (ratio, att, _, _) = character(x, n);
        (format!("{ratio:.1}:1 · {att:.0} ms"), if y <= 0.0 { "off".to_string() } else { format!("{:.0} db", threshold(y)) })
    }

    /// The crossovers as the panel writes them: "180 hz · 2.40 khz".
    pub fn splits_text(&self) -> String {
        format!("{} · {}", hz_text(band_hz(self.splits[0])), hz_text(band_hz(self.splits[1])))
    }

    /// Band `n`'s ground: its level now, its compressor's curve, its reduction now.
    fn ground(&self, f: &mut Frame, fl: Rectangle, n: usize) {
        let (a, b) = self.span(fl, n);
        let bf = self.band_field(fl, n);
        let floor = -MAX_THRESHOLD;
        let level = self.reading.level_db[n];
        if level > floor {
            let h = fl.height * (1.0 - level.min(0.0) / floor);
            f.fill_rectangle(Point::new(a + 1.0, fl.y + fl.height - h), Size::new((b - a - 2.0).max(0.0), h), theme::fade(self.ink, 0.1));
        }
        // The curve: input level across the band's field, output up, the floor … 0 dB.
        let (x, y) = self.pucks[n];
        let (ratio, _, _, knee) = character(x, n);
        let t = threshold(y);
        let at = |l: f32, o: f32| Point::new(bf.x + bf.width * (l - floor) / -floor, bf.y + bf.height * (o / floor));
        let steps = MAX_THRESHOLD as usize;
        let curve = Path::new(|p| {
            for i in 0..=steps {
                let l = floor + i as f32;
                let o = if y > 0.0 { l - reduction(l, t, ratio, knee) } else { l };
                if i == 0 { p.move_to(at(l, o)) } else { p.line_to(at(l, o)) }
            }
        });
        f.stroke(&curve, Stroke::default().with_width(1.25).with_color(theme::pad_helper()));
        let gr = self.reading.gr_db[n];
        if gr > 0.05 {
            let h = fl.height * (gr / GR_FULL_DB).min(1.0);
            f.fill_rectangle(Point::new(b - INSET, fl.y), Size::new(3.0, h), theme::fade(self.ink, 0.85));
        }
    }

    /// Band `n`'s words: over it what its puck says (all of it where there is room, else its
    /// threshold), under it its name.
    fn words(&self, f: &mut Frame, size: Size, fl: Rectangle, n: usize) {
        let (a, b) = self.span(fl, n);
        let mid = (a + b) / 2.0;
        let size_t = theme::CAPTION - 1.0;
        let (across, up) = self.texts(n);
        let says = if b - a >= WORDS_W { format!("{across} · {up}") } else { up };
        if b - a >= THRESHOLD_W {
            label(f, &says, Point::new(mid, TOP / 2.0), size_t, theme::text_dim(), Alignment::Center);
        }
        // Its name between the frequencies written under its separators.
        let (l, r) = (if n > 0 { a + FREQ_HALF } else { a }, if n + 1 < BANDS { b - FREQ_HALF } else { b });
        if r - l >= NAME_W {
            label(f, BAND_NAMES[n], Point::new((l + r) / 2.0, size.height - BOTTOM / 2.0), size_t, theme::pad_helper(), Alignment::Center);
        }
    }

    /// Separator `k`: its line, its grip, its frequency under it.
    fn separator(&self, f: &mut Frame, size: Size, fl: Rectangle, k: usize, lit: bool) {
        let x = self.split_x(fl, k).round() + 0.5;
        let line = Path::line(Point::new(x, fl.y - 2.0), Point::new(x, fl.y + fl.height + 2.0));
        f.stroke(&line, Stroke::default().with_width(1.0).with_color(ink(if lit { 170 } else { 80 })));
        let grip = Path::rounded_rectangle(Point::new(x - 2.5, fl.y + fl.height / 2.0 - 9.0), Size::new(5.0, 18.0), 2.5.into());
        f.fill(&grip, theme::background());
        f.stroke(&grip, Stroke::default().with_width(1.0).with_color(ink(if lit { 200 } else { 110 })));
        let color = if lit { theme::text() } else { theme::text_dim() };
        label(f, &hz_text(band_hz(self.splits[k])), Point::new(x, size.height - BOTTOM / 2.0), theme::CAPTION - 1.0, color, Alignment::Center);
    }
}

impl canvas::Program<BandsInput> for Bands {
    type State = State;

    fn update(&self, s: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<BandsInput>> {
        let publish = |i| Some(Action::publish(i).and_capture());
        let size = bounds.size();
        let fl = field(size);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                s.shift = m.shift();
                None
            }
            // A right click on a band (it does not move its puck): the pad's menu.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let (Part::Band(n), _) = self.part_at(size, cursor.position_in(bounds)?) else { return None };
                publish(BandsInput::Band(n, XyInput::Context(Spot { at: cursor.position()?, bounds })))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let (part, on_puck) = self.part_at(size, p);
                let now = Instant::now();
                if s.last_press.is_some_and(|(t, was)| now.duration_since(t) < DOUBLE_CLICK && was == part) {
                    s.last_press = None;
                    return publish(match part {
                        Part::Band(n) => BandsInput::Band(n, XyInput::Reset),
                        Part::Split(k) => BandsInput::Split(k, SplitInput::Reset),
                    });
                }
                s.last_press = Some((now, part));
                s.held = Some(part);
                s.last = p;
                publish(match part {
                    Part::Band(n) => BandsInput::Band(n, XyInput::Begin((!on_puck).then(|| travel_in(self.band_field(fl, n), p)))),
                    Part::Split(k) => {
                        s.grab = p.x - self.split_x(fl, k);
                        BandsInput::Split(k, SplitInput::Begin)
                    }
                })
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if s.held.is_some() => {
                let p = cursor.position_from(bounds.position())?;
                let (dx, dy) = (p.x - s.last.x, p.y - s.last.y);
                s.last = p;
                // A drag is not the first of two clicks.
                s.last_press = None;
                match s.held? {
                    Part::Band(n) => {
                        if dx == 0.0 && dy == 0.0 {
                            return None;
                        }
                        let bf = self.band_field(fl, n);
                        publish(BandsInput::Band(n, XyInput::Drag { dx: dx / bf.width, dy: dy / bf.height, fine: s.shift }))
                    }
                    Part::Split(k) => {
                        (dx != 0.0).then(|| Action::publish(BandsInput::Split(k, SplitInput::To(travel_of(fl, p.x - s.grab)))).and_capture())
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if s.held.is_some() => {
                let part = s.held.take()?;
                s.on = cursor.position_in(bounds).map(|p| self.part_at(size, p));
                publish(match part {
                    Part::Band(n) => BandsInput::Band(n, XyInput::End),
                    Part::Split(k) => BandsInput::Split(k, SplitInput::End),
                })
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let over = cursor.is_over(bounds);
                let on = cursor.position_in(bounds).map(|p| self.part_at(size, p));
                (over != s.over || on != s.on).then(|| {
                    s.over = over;
                    s.on = on;
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(&self, s: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let fl = field(size);
        draw_plate(&mut f, size, s.over || s.held.is_some());
        for n in 0..BANDS {
            self.ground(&mut f, fl, n);
            self.words(&mut f, size, fl, n);
        }
        // What the pointer is on, read as it is drawn (the pad may have moved under it).
        let at = cursor.position_in(bounds);
        let on = at.map(|p| self.part_at(size, p));
        for k in 0..2 {
            let lit = s.held == Some(Part::Split(k)) || (s.held.is_none() && on == Some((Part::Split(k), false)));
            self.separator(&mut f, size, fl, k, lit);
        }
        for n in 0..BANDS {
            let p = self.puck(size, n);
            let ring = puck::Ring::of(s.held == Some(Part::Band(n)), s.held.is_none() && on == Some((Part::Band(n), true)));
            puck::draw(&mut f, p, self.ink, 1.0, ring);
            if self.automated[n] {
                f.fill(&Path::circle(p, 1.5), theme::accent());
            }
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, s: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let on = cursor.position_in(bounds).map(|p| self.part_at(bounds.size(), p));
        match (s.held, on) {
            (Some(Part::Split(_)), _) | (None, Some((Part::Split(_), _))) => mouse::Interaction::ResizingHorizontally,
            (held, on) => puck::interaction(held.is_some(), matches!(on, Some((_, true))), cursor.is_over(bounds), mouse::Interaction::Crosshair),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::canvas::Program as _;

    const SIZE: Size = Size::new(400.0, 150.0);

    fn bands() -> Bands {
        Bands {
            splits: [0.3, 0.7],
            pucks: [(0.5, 0.0), (0.25, 0.5), (1.0, 1.0)],
            ink: Color::WHITE,
            reading: BandsReading::default(),
            automated: [false; BANDS],
        }
    }

    fn at(p: Point) -> mouse::Cursor {
        mouse::Cursor::Available(p)
    }

    fn published(a: Option<Action<BandsInput>>) -> Option<BandsInput> {
        a.and_then(|a| a.into_inner().0)
    }

    #[test]
    fn each_band_is_a_pad_between_its_separators_and_its_puck_stays_off_them() {
        let b = bands();
        let fl = field(SIZE);
        let mut last = fl.x;
        for n in 0..BANDS {
            let (lo, hi) = b.span(fl, n);
            assert!((lo - last).abs() < 1e-3 && hi > lo, "{n}: the bands tile the field");
            last = hi;
            let bf = b.band_field(fl, n);
            assert!(bf.x > lo && bf.x + bf.width < hi, "{n}: its field is inside its stretch");
            // Its corners are the travel's ends, and a point's travel leads back to the point.
            assert_eq!(travel_in(bf, Point::new(bf.x, bf.y + bf.height)), (0.0, 0.0));
            assert_eq!(travel_in(bf, Point::new(bf.x + bf.width, bf.y)), (1.0, 1.0));
            let p = point_in(bf, (0.3, 0.8));
            let (x, y) = travel_in(bf, p);
            assert!((x - 0.3).abs() < 1e-5 && (y - 0.8).abs() < 1e-5);
            // The puck at its hardest is still clear of the separator's grip.
            assert!(hi - point_in(bf, (1.0, 0.5)).x > GRIP, "{n}");
        }
        assert!((last - (fl.x + fl.width)).abs() < 1e-3);
    }

    #[test]
    fn a_press_takes_the_puck_under_it_then_a_separator_then_the_band() {
        let b = bands();
        let fl = field(SIZE);
        let mid = fl.y + fl.height / 2.0;
        assert_eq!(b.part_at(SIZE, b.puck(SIZE, 1)), (Part::Band(1), true));
        assert_eq!(b.part_at(SIZE, Point::new(b.split_x(fl, 0) + GRIP - 1.0, mid)), (Part::Split(0), false));
        assert_eq!(b.part_at(SIZE, Point::new(b.split_x(fl, 1) - GRIP + 1.0, mid)), (Part::Split(1), false));
        assert_eq!(b.part_at(SIZE, Point::new(fl.x + 2.0, mid)), (Part::Band(0), false));
        assert_eq!(b.part_at(SIZE, Point::new(b.split_x(fl, 0) + 30.0, fl.y + 2.0)), (Part::Band(1), false));
        assert_eq!(b.part_at(SIZE, Point::new(fl.x + fl.width - 2.0, mid)), (Part::Band(2), false));
    }

    #[test]
    fn a_band_is_played_as_a_pad_and_a_separator_dragged_sideways() {
        let b = bands();
        let bounds = Rectangle::new(Point::ORIGIN, SIZE);
        let fl = field(SIZE);
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let moved = |p: Point| Event::Mouse(mouse::Event::CursorMoved { position: p });
        // On the mid band, away from its puck: the puck goes there, then follows the drag in
        // the band's own travel.
        let mut s = State::default();
        let bf = b.band_field(fl, 1);
        let p = point_in(bf, (0.75, 0.25));
        let Some(BandsInput::Band(1, XyInput::Begin(Some((x, y))))) = published(b.update(&mut s, &press, bounds, at(p))) else { panic!("a begin") };
        assert!((x - 0.75).abs() < 1e-5 && (y - 0.25).abs() < 1e-5);
        let to = Point::new(p.x - bf.width / 4.0, p.y - bf.height / 2.0);
        let Some(BandsInput::Band(1, XyInput::Drag { dx, dy, fine: false })) = published(b.update(&mut s, &moved(to), bounds, at(to))) else {
            panic!("a drag")
        };
        assert!((dx + 0.25).abs() < 1e-5 && (dy + 0.5).abs() < 1e-5, "{dx} {dy}");
        assert_eq!(published(b.update(&mut s, &release, bounds, at(to))), Some(BandsInput::Band(1, XyInput::End)));
        // On its puck: picked up where it is.
        let mut s = State::default();
        assert_eq!(published(b.update(&mut s, &press, bounds, at(b.puck(SIZE, 2)))), Some(BandsInput::Band(2, XyInput::Begin(None))));
        let _ = b.update(&mut s, &release, bounds, at(b.puck(SIZE, 2)));
        // A separator, held a little beside its line: it goes where the pointer goes, less that.
        let mut s = State::default();
        let x0 = b.split_x(fl, 0);
        let grab = Point::new(x0 + 3.0, 60.0);
        assert_eq!(published(b.update(&mut s, &press, bounds, at(grab))), Some(BandsInput::Split(0, SplitInput::Begin)));
        assert_eq!(b.mouse_interaction(&s, bounds, at(grab)), mouse::Interaction::ResizingHorizontally);
        let to = Point::new(x0 + 3.0 + fl.width * 0.1, 20.0);
        let Some(BandsInput::Split(0, SplitInput::To(t))) = published(b.update(&mut s, &moved(to), bounds, at(to))) else { panic!("a move") };
        assert!((t - 0.4).abs() < 1e-4, "{t}");
        assert_eq!(published(b.update(&mut s, &release, bounds, at(to))), Some(BandsInput::Split(0, SplitInput::End)));
        // Twice quickly: its default. The same on a band: its compressor off.
        let _ = b.update(&mut s, &press, bounds, at(grab));
        let _ = b.update(&mut s, &release, bounds, at(grab));
        assert_eq!(published(b.update(&mut s, &press, bounds, at(grab))), Some(BandsInput::Split(0, SplitInput::Reset)));
        let mut s = State::default();
        let _ = b.update(&mut s, &press, bounds, at(p));
        let _ = b.update(&mut s, &release, bounds, at(p));
        assert_eq!(published(b.update(&mut s, &press, bounds, at(p))), Some(BandsInput::Band(1, XyInput::Reset)));
    }

    #[test]
    fn a_band_says_its_ratio_and_threshold_and_off_at_the_bottom() {
        let b = bands();
        assert_eq!(b.texts(0).1, "off");
        assert_eq!(b.texts(2).1, format!("{:.0} db", -MAX_THRESHOLD));
        // The same character moves slower in the lows than in the highs.
        let same = Bands { pucks: [(0.5, 0.5); BANDS], ..b };
        let ms = |n: usize| character(same.pucks[n].0, n).1;
        assert!(ms(0) > ms(1) && ms(1) > ms(2));
        assert!(b.splits_text().contains("hz"));
    }
}
