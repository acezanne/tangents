//! The key panel's drawing (see `app::key_panel`): the scale on a five-line staff with a treble
//! clef, its tablature on a fretted instrument (with the instrument switch over it), and a
//! two-octave keyboard with the scale's keys lit in their note colours, the root stronger. All
//! thin vector lines: the clef, the accidentals and the note heads are paths drawn here, no
//! glyphs. The note playing in a preview lights up on all three.
//!
//! Wide, the staff and the tab sit side by side over the keyboard; narrow (under [`WIDE`]), they
//! stack: staff, tab, keyboard.

use crate::model::spelling::{Spelled, TabInstrument};
use crate::ui::note_colour;
use crate::ui::theme::{self, fade};
use iced::alignment::Vertical;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text, path::arc::Elliptical};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Pixels, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, mouse};

/// The drawing's height (both layouts).
pub const HEIGHT: f32 = 150.0;
/// From this width on, staff and tab side by side.
pub const WIDE: f32 = 460.0;
/// The keyboard: c4 up to c6.
const KEYS_FROM: u8 = 60;
const KEYS_TO: u8 = 84;

pub struct Sheet {
    pub notes: Vec<Spelled>,
    pub tab: Vec<(usize, u8)>,
    pub inst: TabInstrument,
    /// The note sounding in a preview (its place in `notes`).
    pub lit: Option<usize>,
    pub root: u8,
    /// The scale's pitch classes.
    pub pcs: [bool; 12],
}

/// What the drawing says: an instrument picked in the tab's switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetInput {
    Tab(TabInstrument),
}

pub fn view<'a>(s: Sheet) -> Element<'a, SheetInput> {
    canvas::Canvas::new(s).width(Length::Fill).height(HEIGHT).into()
}

/// The three parts' boxes at a size: staff, tab (its switch on top), keyboard.
#[derive(Clone, Copy, Debug)]
pub struct Boxes {
    pub staff: Rectangle,
    pub tab: Rectangle,
    pub keys: Rectangle,
    /// The staff's line spacing.
    pub sp: f32,
    /// The tab's string spacing, and its first string's distance under the box's top.
    pub string_gap: f32,
    pub strings_top: f32,
    /// The strings' labels' size.
    pub label: f32,
}

pub fn boxes(size: Size) -> Boxes {
    let w = size.width;
    if w >= WIDE {
        let sw = (w * 0.5).floor();
        Boxes {
            staff: Rectangle::new(Point::ORIGIN, Size::new(sw, 80.0)),
            tab: Rectangle::new(Point::new(sw + 18.0, 0.0), Size::new(w - sw - 18.0, 80.0)),
            keys: Rectangle::new(Point::new(0.0, 90.0), Size::new(w.min(15.0 * 30.0), 56.0)),
            sp: 8.5,
            string_gap: 10.0,
            strings_top: 26.0,
            label: theme::CAPTION,
        }
    } else {
        Boxes {
            staff: Rectangle::new(Point::ORIGIN, Size::new(w, 50.0)),
            tab: Rectangle::new(Point::new(0.0, 50.0), Size::new(w, 64.0)),
            keys: Rectangle::new(Point::new(0.0, 118.0), Size::new(w.min(15.0 * 26.0), 32.0)),
            sp: 6.0,
            string_gap: 8.4,
            strings_top: 20.0,
            label: 8.5,
        }
    }
}

/// The switch's labels' boxes in the tab's box.
pub fn switch_boxes(tab: Rectangle) -> Vec<(TabInstrument, Rectangle)> {
    let mut x = tab.x + 14.0;
    TabInstrument::ALL
        .into_iter()
        .map(|t| {
            let w = t.name().chars().count() as f32 * 5.6 + 8.0;
            let r = Rectangle::new(Point::new(x - 4.0, tab.y), Size::new(w, 15.0));
            x += w + 6.0;
            (t, r)
        })
        .collect()
}

pub fn text(f: &mut Frame, s: &str, at: Point, size: f32, color: Color, align: Alignment) {
    f.fill_text(Text {
        content: s.to_string(),
        position: at,
        color,
        size: Pixels(size),
        align_x: align,
        align_y: Vertical::Center,
        ..Text::default()
    });
}

pub fn hair(width: f32, color: Color) -> Stroke<'static> {
    Stroke::default().with_width(width).with_color(color)
}

impl Sheet {
    fn colour(&self, midi: u8) -> Color {
        note_colour::of(i32::from(midi))
    }

    /// The notes' x positions in a box from `x0` to `x1`, after `lead` points.
    fn xs(&self, x0: f32, x1: f32, lead: f32, most: f32) -> Vec<f32> {
        let n = self.notes.len().max(2);
        let dx = ((x1 - x0 - lead - 8.0) / (n - 1) as f32).min(most);
        (0..self.notes.len()).map(|i| x0 + lead + i as f32 * dx).collect()
    }

    fn staff(&self, f: &mut Frame, b: Rectangle, sp: f32) {
        let bottom = staff_lines(f, b, sp);
        let xs = self.xs(b.x, b.x + b.width, sp * 5.2, sp * 4.4);
        for (i, (n, x)) in self.notes.iter().zip(&xs).enumerate() {
            let y = y_at(bottom, n.step, sp);
            let lit = self.lit == Some(i);
            let c = self.colour(n.midi);
            ledgers(f, *x, n.step, bottom, sp);
            accidental(f, Point::new(*x - sp * 1.55, y), n.acc, sp, fade(c, 0.9));
            head(f, Point::new(*x, y), sp, c, i == 0 || i + 1 == self.notes.len(), lit);
        }
    }

    fn tab(&self, f: &mut Frame, b: Rectangle, gap: f32, top: f32, label: f32) {
        // The switch.
        for (t, r) in switch_boxes(b) {
            let on = t == self.inst;
            let ink = if on { theme::text() } else { theme::text_faint() };
            text(f, t.name(), Point::new(r.x + 4.0, r.y + r.height / 2.0), theme::CAPTION, ink, Alignment::Left);
            if on {
                let y = r.y + r.height + 0.5;
                f.stroke(&Path::line(Point::new(r.x + 4.0, y), Point::new(r.x + r.width - 4.0, y)), hair(1.0, fade(theme::accent(), 0.9)));
            }
        }
        let strings = self.inst.strings();
        let n = strings.len();
        let first_y = b.y + top;
        // The top line is the first string (the last listed).
        let y_of = |i: usize| first_y + (n - 1 - i) as f32 * gap;
        let lx = b.x + 14.0;
        let x1 = b.x + b.width;
        let xs = self.xs(lx, x1, 18.0, 30.0);
        let lines = theme::line_strong();
        for (i, s) in strings.iter().enumerate() {
            let y = y_of(i).round() + 0.5;
            // The banjo's short string starts a fifth of the way along, a peg there.
            let start = if s.nut > 0 { lx + (x1 - lx) * 0.1 } else { lx };
            text(f, s.label, Point::new(b.x + 3.0, y), label, theme::text_faint(), Alignment::Center);
            if s.nut > 0 {
                // Dotted up to where the short string begins, its peg there.
                let mut x = lx;
                while x < start - 4.0 {
                    f.fill(&Path::circle(Point::new(x, y), 0.6), theme::text_faint());
                    x += 4.0;
                }
                f.stroke(&Path::circle(Point::new(start, y), 2.0), hair(1.0, theme::text_dim()));
            }
            // The string, broken where a fret number sits on it.
            let mut at = if s.nut > 0 { start + 2.0 } else { lx };
            for (k, (si, fret)) in self.tab.iter().enumerate() {
                if *si != i {
                    continue;
                }
                let x = xs.get(k).copied().unwrap_or(x1);
                let half = if *fret >= 10 { 7.0 } else { 4.5 };
                if x - half > at {
                    f.stroke(&Path::line(Point::new(at, y), Point::new(x - half, y)), hair(1.0, lines));
                }
                at = x + half;
            }
            if x1 > at {
                f.stroke(&Path::line(Point::new(at, y), Point::new(x1, y)), hair(1.0, lines));
            }
        }
        // The tab's bars at its ends.
        let (ya, yb) = (y_of(n - 1), y_of(0));
        f.stroke(&Path::line(Point::new(lx, ya), Point::new(lx, yb)), hair(1.0, lines));
        for (k, ((si, fret), x)) in self.tab.iter().zip(&xs).enumerate() {
            let y = y_of(*si);
            let c = self.notes.get(k).map_or_else(theme::text, |n| self.colour(n.midi));
            if self.lit == Some(k) {
                f.fill(&Path::circle(Point::new(*x, y), gap * 0.75), fade(c, 0.28 * theme::glow() + 0.12));
            }
            text(f, &fret.to_string(), Point::new(*x, y), theme::CAPTION + 0.5, c, Alignment::Center);
        }
    }

    fn keys(&self, f: &mut Frame, b: Rectangle) {
        let lit = self.lit.and_then(|i| self.notes.get(i)).map(|n| n.midi);
        keyboard(f, b, (KEYS_FROM, KEYS_TO), &|p| self.pcs[usize::from(p % 12)], self.root, &|p| lit == Some(p));
    }
}

/// A keyboard from `range.0` to `range.1` (white keys at both ends) in box `b`: the keys
/// `inside` washed in their note colours with a bar at their foot, the root's (`root`, a pitch
/// class) stronger with a dot; the keys `lit` filled. Shared by the key and chord panels.
pub fn keyboard(f: &mut Frame, b: Rectangle, range: (u8, u8), inside: &dyn Fn(u8) -> bool, root: u8, lit: &dyn Fn(u8) -> bool) {
    let whites: Vec<u8> = (range.0..=range.1).filter(|p| !is_black(*p)).collect();
    let kw = (b.width / whites.len().max(1) as f32).min(30.0).floor();
    let kh = b.height;
    let x_of_white = |p: u8| whites.iter().position(|w| *w == p).map_or(0.0, |i| b.x + i as f32 * kw);
    let line = theme::line_strong();
    let key = |f: &mut Frame, p: u8, r: Rectangle, black: bool| {
        let pc = p % 12;
        let inside = inside(p);
        let c = note_colour::of(i32::from(p));
        let is_root = pc == root % 12;
        let shape = Path::rounded_rectangle(r.position(), r.size(), 2.0.into());
        if black {
            f.fill(&shape, theme::over(theme::shade(120), theme::background()));
        }
        if inside {
            let a = if is_root { 0.34 } else { 0.12 };
            f.fill(&shape, fade(c, if black { a + 0.2 } else { a }));
            let bar = Path::line(Point::new(r.x + 3.0, r.y + r.height - 3.5), Point::new(r.x + r.width - 3.0, r.y + r.height - 3.5));
            f.stroke(&bar, hair(if is_root { 2.0 } else { 1.2 }, c));
        }
        if lit(p) {
            f.fill(&shape, fade(c, 0.75));
        }
        f.stroke(&shape, hair(1.0, if inside { fade(c, 0.7) } else { line }));
        if inside && is_root {
            f.fill(&Path::circle(Point::new(r.x + r.width / 2.0, r.y + r.height - 10.0), 2.2), c);
        }
    };
    for &p in &whites {
        key(f, p, Rectangle::new(Point::new(x_of_white(p) + 0.5, b.y + 0.5), Size::new(kw - 1.0, kh - 1.0)), false);
    }
    for p in (range.0..=range.1).filter(|p| is_black(*p)) {
        let x = x_of_white(p - 1) + kw * 0.68;
        key(f, p, Rectangle::new(Point::new(x, b.y + 0.5), Size::new(kw * 0.62, kh * 0.6)), true);
    }
}

/// A five-line staff across box `b` (line spacing `sp`) with its treble clef; the bottom line's
/// y (e4's).
pub fn staff_lines(f: &mut Frame, b: Rectangle, sp: f32) -> f32 {
    let top = b.y + b.height / 2.0 - 2.0 * sp + if b.height > 60.0 { 1.0 } else { -1.0 };
    let bottom = top + 4.0 * sp;
    let lines = theme::line_strong();
    for i in 0..5 {
        let y = (top + i as f32 * sp).round() + 0.5;
        f.stroke(&Path::line(Point::new(b.x, y), Point::new(b.x + b.width, y)), hair(1.0, lines));
    }
    clef(f, Point::new(b.x + sp * 1.5, y_at(bottom, 32, sp)), sp, theme::text_dim());
    bottom
}

/// The y of staff step `step` (middle c is 28; e4, the bottom line, 30).
pub fn y_at(bottom: f32, step: i32, sp: f32) -> f32 {
    bottom - (step - 30) as f32 * sp / 2.0
}

/// The ledger lines a note at `step` needs, centred on `x`: below e4, above f5.
pub fn ledgers(f: &mut Frame, x: f32, step: i32, bottom: f32, sp: f32) {
    let lines = theme::line_strong();
    let mut one = |s: i32| {
        let ly = y_at(bottom, s, sp).round() + 0.5;
        f.stroke(&Path::line(Point::new(x - sp * 1.1, ly), Point::new(x + sp * 1.1, ly)), hair(1.0, lines));
    };
    let mut s = 28;
    while s >= step {
        one(s);
        s -= 2;
    }
    let mut s = 40;
    while s <= step {
        one(s);
        s += 2;
    }
}

pub fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// A whole note's head at `c` (a tilted oval): stroked in its colour, lightly filled; the root's
/// fuller; the one sounding filled with a halo.
pub fn head(f: &mut Frame, c: Point, sp: f32, ink: Color, root: bool, lit: bool) {
    let oval = Path::new(|b| {
        b.ellipse(Elliptical {
            center: c,
            radii: Vector::new(sp * 0.68, sp * 0.46),
            rotation: Radians(-0.35),
            start_angle: Radians(0.0),
            end_angle: Radians(std::f32::consts::TAU),
        });
    });
    if lit {
        f.fill(&Path::circle(c, sp * 1.35), fade(ink, 0.22 * theme::glow() + 0.1));
        f.fill(&oval, ink);
    } else {
        f.fill(&oval, fade(ink, if root { 0.55 } else { 0.22 }));
    }
    f.stroke(&oval, hair(1.2, ink));
}

/// Sharps (`acc` > 0) or flats (< 0) ending at `at` (right edge, centred on the note's line).
pub fn accidental(f: &mut Frame, at: Point, acc: i8, sp: f32, ink: Color) {
    let n = acc.unsigned_abs();
    for k in 0..n {
        let x = at.x - k as f32 * sp * 1.0;
        if acc > 0 {
            sharp(f, Point::new(x, at.y), sp, ink);
        } else {
            flat(f, Point::new(x, at.y), sp, ink);
        }
    }
}

fn sharp(f: &mut Frame, c: Point, sp: f32, ink: Color) {
    let (h, w) = (sp * 1.25, sp * 0.42);
    let s = hair(1.0, ink);
    for dx in [-w * 0.5, w * 0.5] {
        f.stroke(&Path::line(Point::new(c.x + dx, c.y - h + 0.6 * (dx.signum())), Point::new(c.x + dx, c.y + h + 0.6 * dx.signum())), s);
    }
    for dy in [-sp * 0.38, sp * 0.38] {
        f.stroke(&Path::line(Point::new(c.x - w * 1.3, c.y + dy + 1.0), Point::new(c.x + w * 1.3, c.y + dy - 1.0)), hair(1.6, ink));
    }
}

fn flat(f: &mut Frame, c: Point, sp: f32, ink: Color) {
    let x = c.x - sp * 0.3;
    let p = Path::new(|b| {
        b.move_to(Point::new(x, c.y - sp * 1.6));
        b.line_to(Point::new(x, c.y + sp * 0.5));
        b.bezier_curve_to(Point::new(x + sp * 0.9, c.y), Point::new(x + sp * 0.85, c.y - sp * 0.75), Point::new(x, c.y - sp * 0.15));
    });
    f.stroke(&p, hair(1.1, ink));
}

/// A treble clef, its curl around the g line at `g`, `sp` the line spacing: one continuous
/// stroke, from the curl's centre out round the g, up through the top loop, down past the
/// staff to a hook with a dot.
pub fn clef(f: &mut Frame, g: Point, sp: f32, ink: Color) {
    let p = |x: f32, y: f32| Point::new(g.x + x * sp, g.y + y * sp);
    let path = Path::new(|b| {
        b.move_to(p(0.12, 0.28));
        b.bezier_curve_to(p(-0.45, 0.2), p(-0.42, -0.72), p(0.22, -0.82));
        b.bezier_curve_to(p(1.05, -0.92), p(1.25, 0.55), p(0.3, 0.86));
        b.bezier_curve_to(p(-0.75, 1.15), p(-1.35, 0.05), p(-0.78, -0.92));
        b.bezier_curve_to(p(-0.25, -1.85), p(0.95, -2.6), p(0.82, -3.55));
        b.bezier_curve_to(p(0.75, -4.4), p(0.12, -4.45), p(0.0, -3.85));
        b.bezier_curve_to(p(-0.12, -3.2), p(0.35, -0.5), p(0.5, 2.0));
        b.bezier_curve_to(p(0.6, 2.75), p(-0.25, 2.95), p(-0.38, 2.35));
    });
    f.stroke(&path, Stroke::default().with_width(1.3).with_color(ink).with_line_cap(canvas::LineCap::Round));
    f.fill(&Path::circle(p(-0.22, 2.32), sp * 0.24), ink);
}

impl canvas::Program<SheetInput> for Sheet {
    type State = ();

    fn update(&self, _: &mut (), event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<SheetInput>> {
        let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event else { return None };
        let at = cursor.position_in(bounds)?;
        let b = boxes(bounds.size());
        switch_boxes(b.tab).into_iter().find(|(_, r)| r.contains(at)).map(|(t, _)| Action::publish(SheetInput::Tab(t)).and_capture())
    }

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let b = boxes(bounds.size());
        self.staff(&mut f, b.staff, b.sp);
        self.tab(&mut f, b.tab, b.string_gap, b.strings_top, b.label);
        self.keys(&mut f, b.keys);
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &(), bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        let b = boxes(bounds.size());
        if switch_boxes(b.tab).iter().any(|(_, r)| r.contains(at)) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::{WIDE, boxes, switch_boxes};
    use iced::Size;

    #[test]
    fn the_parts_never_overlap_and_stay_inside() {
        for w in [240.0, 300.0, WIDE - 1.0, WIDE, 700.0, 1200.0] {
            let b = boxes(Size::new(w, super::HEIGHT));
            for r in [b.staff, b.tab, b.keys] {
                assert!(r.x >= 0.0 && r.x + r.width <= w + 0.01 && r.y >= 0.0 && r.y + r.height <= super::HEIGHT, "{w}: {r:?}");
            }
            assert!(b.staff.intersection(&b.tab).is_none_or(|i| i.width < 0.5 || i.height < 0.5), "{w}");
            assert!(b.keys.y >= b.staff.y + b.staff.height && b.keys.y >= b.tab.y + b.tab.height, "{w}");
            // The switch's labels fit the tab's width from the narrow layout up.
            if w >= 280.0 {
                let last = switch_boxes(b.tab).last().map_or(0.0, |x| x.1.x + x.1.width);
                assert!(last <= b.tab.x + b.tab.width, "{w}: switch {last}");
            }
        }
    }
}
