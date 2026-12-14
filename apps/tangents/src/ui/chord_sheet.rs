//! The chord panel's info drawing (see `app::chord_panel`): the chord's tones stacked on a staff
//! as one chord (seconds' heads side by side, accidentals in columns so none collide), a chord
//! diagram on the fretted instrument of the key panel's switch (shown here too), and a keyboard
//! with the chord's keys lit in their note colours, the root stronger. The staff, the switch and
//! the keyboard are the key panel's own pieces (`ui::key_panel`).
//!
//! Wide (from [`WIDE`]), the switch sits over the diagram on the right, the staff left of it;
//! narrow, the switch runs across the top. The keyboard is always underneath.

use crate::model::fretboard::{Diagram, Shape, pitch_at};
use crate::model::spelling::{Spelled, TabInstrument};
use crate::ui::key_panel::{self as kp, SheetInput, accidental, hair, head, ledgers, staff_lines, switch_boxes, text, y_at};
use crate::ui::note_colour;
use crate::ui::theme::{self, fade};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path};
use iced::widget::text::Alignment;
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

/// The drawing's height.
pub const HEIGHT: f32 = 160.0;
/// From this width on, the switch over the diagram.
pub const WIDE: f32 = 330.0;

pub struct ChordSheet {
    /// The voiced tones as written (ascending).
    pub notes: Vec<Spelled>,
    /// The root's pitch class.
    pub root: u8,
    pub inst: TabInstrument,
    pub diagram: Option<Diagram>,
}

pub fn view<'a>(s: ChordSheet) -> Element<'a, SheetInput> {
    canvas::Canvas::new(s).width(Length::Fill).height(HEIGHT).into()
}

/// The parts' boxes at a size: staff, switch, diagram, keyboard.
#[derive(Clone, Copy, Debug)]
pub struct Boxes {
    pub staff: Rectangle,
    pub switch: Rectangle,
    pub diagram: Rectangle,
    pub keys: Rectangle,
    pub sp: f32,
}

pub fn boxes(size: Size) -> Boxes {
    let w = size.width;
    let keys = Rectangle::new(Point::new(0.0, 118.0), Size::new(w.min(15.0 * 26.0), 40.0));
    if w >= WIDE {
        // Staff and diagram side by side as one unit about the keyboard's width.
        let dw = 176.0;
        let sw = (w - dw - 16.0).min(200.0);
        let x = sw + 16.0;
        Boxes {
            staff: Rectangle::new(Point::new(0.0, 8.0), Size::new(sw, 100.0)),
            switch: Rectangle::new(Point::new(x - 14.0, 0.0), Size::new(dw + 14.0, 15.0)),
            diagram: Rectangle::new(Point::new(x, 18.0), Size::new(dw, 96.0)),
            keys,
            sp: 7.5,
        }
    } else {
        let dw = 92.0;
        Boxes {
            staff: Rectangle::new(Point::new(0.0, 20.0), Size::new((w - dw - 8.0).max(40.0), 92.0)),
            switch: Rectangle::new(Point::new(-14.0, 0.0), Size::new(w + 14.0, 15.0)),
            diagram: Rectangle::new(Point::new(w - dw, 20.0), Size::new(dw, 94.0)),
            keys,
            sp: 6.5,
        }
    }
}

impl ChordSheet {
    /// The heads' places: x offset (a second's upper note beside the lower one) per note.
    fn head_shifts(&self, sp: f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.notes.len());
        let mut prev: Option<(i32, bool)> = None;
        for n in &self.notes {
            let shifted = prev.is_some_and(|(s, moved)| n.step - s == 1 && !moved);
            out.push(if shifted { sp * 1.3 } else { 0.0 });
            prev = Some((n.step, shifted));
        }
        out
    }

    /// The accidentals' columns (0 nearest the heads), from the top note down: each takes the
    /// first column where no accidental within a sixth sits.
    fn acc_columns(&self) -> Vec<usize> {
        let mut cols = vec![0usize; self.notes.len()];
        let mut placed: Vec<(i32, usize)> = Vec::new();
        for i in (0..self.notes.len()).rev() {
            let n = &self.notes[i];
            if n.acc == 0 {
                continue;
            }
            let c = (0..).find(|c| !placed.iter().any(|(s, pc)| pc == c && (s - n.step).abs() < 6)).unwrap_or(0);
            cols[i] = c;
            placed.push((n.step, c));
        }
        cols
    }

    fn staff(&self, f: &mut Frame, b: Rectangle, sp: f32) {
        let bottom = staff_lines(f, b, sp);
        let cols = self.acc_columns();
        let widest =
            self.notes.iter().zip(&cols).filter(|(n, _)| n.acc != 0).map(|(n, c)| *c as f32 + f32::from(n.acc.unsigned_abs())).fold(0.0, f32::max);
        // The chord a little right of the clef, room for its accidentals before it.
        let cx = (b.x + sp * 4.5 + widest * sp * 1.1 + (b.width - sp * 4.5) / 2.0 - sp * 2.0).min(b.x + b.width - sp * 3.0);
        let shifts = self.head_shifts(sp);
        for ((n, dx), col) in self.notes.iter().zip(&shifts).zip(&cols) {
            ledgers(f, cx + dx, n.step, bottom, sp);
            let y = y_at(bottom, n.step, sp);
            let c = note_colour::of(i32::from(n.midi));
            if n.acc != 0 {
                accidental(f, Point::new(cx - sp * 1.55 - *col as f32 * sp * 1.1, y), n.acc, sp, fade(c, 0.9));
            }
            head(f, Point::new(cx + dx, y), sp, c, n.midi % 12 == self.root % 12, false);
        }
    }

    fn switch(&self, f: &mut Frame, b: Rectangle) {
        for (t, r) in switch_boxes(b) {
            let on = t == self.inst;
            let ink = if on { theme::text() } else { theme::text_faint() };
            text(f, t.name(), Point::new(r.x + 4.0, r.y + r.height / 2.0), theme::CAPTION, ink, Alignment::Left);
            if on {
                let y = r.y + r.height + 0.5;
                f.stroke(&Path::line(Point::new(r.x + 4.0, y), Point::new(r.x + r.width - 4.0, y)), hair(1.0, fade(theme::accent(), 0.9)));
            }
        }
    }

    fn diagram(&self, f: &mut Frame, b: Rectangle) {
        let Some(d) = &self.diagram else {
            text(
                f,
                "no shape in reach",
                Point::new(b.x + b.width / 2.0, b.y + b.height / 2.0),
                theme::CAPTION,
                theme::text_faint(),
                Alignment::Center,
            );
            return;
        };
        let strings = self.inst.strings();
        let n = strings.len().max(2);
        let hi = d.frets.iter().flatten().copied().max().unwrap_or(0);
        let shown = hi.saturating_sub(d.base).saturating_add(1).clamp(4, 5);
        let marks = 11.0;
        let foot = 13.0;
        let fs = ((b.height - marks - foot) / f32::from(shown)).min(15.0).floor();
        let gs = ((b.width - 40.0) / (n - 1) as f32).min(15.0).floor();
        let w = gs * (n - 1) as f32;
        let x0 = (b.x + (b.width - w) / 2.0).round() + 0.5;
        let y0 = (b.y + marks).round() + 0.5;
        let x_of = |i: usize| x0 + i as f32 * gs;
        let y_bot = y0 + f32::from(shown) * fs;
        let line = theme::line_strong();
        // Frets, then the nut (thick at the neck's end) or the first fret's number.
        for k in 0..=shown {
            let y = y0 + f32::from(k) * fs;
            let (width, ink) = if k == 0 && d.base == 1 { (2.5, theme::text_dim()) } else { (1.0, line) };
            f.stroke(&Path::line(Point::new(x0, y), Point::new(x0 + w, y)), hair(width, ink));
        }
        if d.base > 1 {
            text(f, &format!("{}fr", d.base), Point::new(x0 - 6.0, y0 + fs / 2.0), theme::CAPTION, theme::text_faint(), Alignment::Right);
        }
        for (i, s) in strings.iter().enumerate() {
            let x = x_of(i);
            // The banjo's short string: dotted up to where it begins (its fifth fret).
            let start = if s.nut > 0 { y0 + f32::from(s.nut.saturating_sub(d.base - 1).min(shown)) * fs } else { y0 };
            if s.nut > 0 {
                let mut y = y0 + 2.0;
                while y < start - 2.0 {
                    f.fill(&Path::circle(Point::new(x, y), 0.6), theme::text_faint());
                    y += 4.0;
                }
            }
            f.stroke(&Path::line(Point::new(x, start), Point::new(x, y_bot)), hair(1.0, line));
        }
        // The barre under the dots.
        if let Some((fret, a, z)) = d.barre
            && fret >= d.base
        {
            let y = y0 + (f32::from(fret - d.base) + 0.5) * fs;
            let r = (fs * 0.34).min(gs * 0.4);
            let bar = Path::rounded_rectangle(Point::new(x_of(a) - r, y - r), Size::new(x_of(z) - x_of(a) + 2.0 * r, 2.0 * r), r.into());
            f.fill(&bar, fade(theme::text_dim(), 0.22));
            f.stroke(&bar, hair(1.0, fade(theme::text_dim(), 0.6)));
        }
        let r = (fs * 0.34).min(gs * 0.42);
        for (i, (s, fr)) in strings.iter().zip(&d.frets).enumerate() {
            let x = x_of(i);
            let top = Point::new(x, y0 - marks / 2.0 - 0.5);
            match fr {
                None => {
                    let k = 2.6;
                    let ink = hair(1.1, theme::text_faint());
                    f.stroke(&Path::line(Point::new(top.x - k, top.y - k), Point::new(top.x + k, top.y + k)), ink);
                    f.stroke(&Path::line(Point::new(top.x - k, top.y + k), Point::new(top.x + k, top.y - k)), ink);
                }
                Some(0) => {
                    let c = note_colour::of(i32::from(s.open));
                    f.stroke(&Path::circle(top, 2.8), hair(1.2, c));
                }
                Some(fr) => {
                    let p = pitch_at(*s, *fr);
                    let c = note_colour::of(i32::from(p));
                    let y = y0 + (f32::from(fr.saturating_sub(d.base)) + 0.5) * fs;
                    let dot = Path::circle(Point::new(x, y), r);
                    let root = p % 12 == self.root % 12;
                    f.fill(&dot, if root { c } else { fade(c, 0.78) });
                    if root {
                        f.stroke(&Path::circle(Point::new(x, y), r + 2.0), hair(1.0, fade(c, 0.7)));
                    }
                }
            }
        }
        let foot_words = match d.shape {
            Shape::Chord => d.code(),
            Shape::RootFifthOctave => "root · fifth · octave".to_string(),
        };
        text(f, &foot_words, Point::new(x0 + w / 2.0, y_bot + foot / 2.0 + 2.0), theme::CAPTION, theme::text_faint(), Alignment::Center);
    }

    fn keys(&self, f: &mut Frame, b: Rectangle) {
        let lo = self.notes.first().map_or(60, |n| n.midi);
        let hi = self.notes.last().map_or(72, |n| n.midi);
        let from = lo - lo % 12;
        let to = (from + 24).max(hi + (12 - hi % 12) % 12).min(127);
        let midis: Vec<u8> = self.notes.iter().map(|n| n.midi).collect();
        kp::keyboard(f, b, (from, to), &|p| midis.contains(&p), self.root, &|_| false);
    }
}

impl canvas::Program<SheetInput> for ChordSheet {
    type State = ();

    fn update(&self, _: &mut (), event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<SheetInput>> {
        let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event else { return None };
        let at = cursor.position_in(bounds)?;
        switch_boxes(boxes(bounds.size()).switch)
            .into_iter()
            .find(|(_, r)| r.contains(at))
            .map(|(t, _)| Action::publish(SheetInput::Tab(t)).and_capture())
    }

    fn draw(&self, _: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let b = boxes(bounds.size());
        self.staff(&mut f, b.staff, b.sp);
        self.switch(&mut f, b.switch);
        self.diagram(&mut f, b.diagram);
        self.keys(&mut f, b.keys);
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, _: &(), bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds) else { return mouse::Interaction::default() };
        if switch_boxes(boxes(bounds.size()).switch).iter().any(|(_, r)| r.contains(at)) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(step: i32, acc: i8) -> Spelled {
        Spelled { letter: (step % 7) as u8, acc, midi: 60, step }
    }

    #[test]
    fn the_parts_stay_inside_and_apart() {
        for w in [220.0, 280.0, WIDE - 1.0, WIDE, 480.0, 700.0] {
            let b = boxes(Size::new(w, HEIGHT));
            for r in [b.staff, b.diagram, b.keys] {
                assert!(r.x >= 0.0 && r.x + r.width <= w + 0.01 && r.y + r.height <= HEIGHT, "{w}: {r:?}");
            }
            assert!(b.staff.x + b.staff.width <= b.diagram.x, "{w}");
            assert!(b.keys.y >= b.staff.y + b.staff.height && b.keys.y >= b.diagram.y + b.diagram.height, "{w}");
            let last = switch_boxes(b.switch).last().map_or(0.0, |x| x.1.x + x.1.width);
            assert!(last <= w + 0.01, "{w}: switch to {last}");
        }
    }

    #[test]
    fn seconds_sit_side_by_side_and_accidentals_do_not_collide() {
        let s = ChordSheet { notes: vec![n(28, 0), n(29, 0), n(30, 0)], root: 0, inst: TabInstrument::Guitar, diagram: None };
        // c d e: d beside c, e back in line.
        let sh = s.head_shifts(8.0);
        assert!(sh[0] == 0.0 && sh[1] > 0.0 && sh[2] == 0.0);
        // e♭ g b♭ d♭ (thirds apart): alternate columns where within a sixth.
        let s = ChordSheet { notes: vec![n(30, -1), n(32, 0), n(34, -1), n(36, -1)], root: 3, inst: TabInstrument::Guitar, diagram: None };
        let cols = s.acc_columns();
        for i in 0..4 {
            for j in 0..4 {
                if i != j && s.notes[i].acc != 0 && s.notes[j].acc != 0 && (s.notes[i].step - s.notes[j].step).abs() < 6 {
                    assert_ne!(cols[i], cols[j], "{i} {j}: {cols:?}");
                }
            }
        }
    }
}
