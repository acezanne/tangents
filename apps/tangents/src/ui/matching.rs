//! tg-match's graph: three curves over tg-basics' equalizer grid (20 Hz … 20 kHz, the same
//! plate and field), and nothing to grab.
//!
//! - **mix**: the mix's long-term average spectrum, a thin line in the dim text colour;
//! - **reference**: the reference's, a dashed line in the text colour;
//! - **applied**: the correction as it sounds now (the amount in it), in the channel's ink, on
//!   the grid's own scale (its lines at ±6 and ±12 dB).
//!
//! The two spectra share one zero (their mean where both were heard) and a scale of their own
//! ([`SPECTRUM_DB`] from the middle to an edge): they are there to be compared with each other.
//! The corrected range ends at two faint upright lines. Each curve is told by its stroke as well
//! as its colour, and named at the top.

use crate::ui::basics::{eq_field, eq_grid, gain_travel};
use crate::ui::brick::draw_plate;
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, ink};
use iced::widget::canvas::{self, Frame, Geometry, LineDash, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Theme, mouse};
use soundcraft_dsp::plugins::basics::{F_HI, F_LO, MAX_GAIN, band_travel};
use soundcraft_dsp::plugins::matching::curve::{Plan, applied_db};
use soundcraft_dsp::plugins::matching::profile::{BANDS, Profile, band_hz, band_pos, has_data, pos_hz};

/// The spectra's scale: this many dB from the field's middle to its top.
pub const SPECTRUM_DB: f32 = 36.0;

/// The graph as shown.
#[derive(Clone, Debug)]
pub struct Graph {
    pub reference: Profile,
    pub mix: Profile,
    /// The correction the settings make of the two, and how much of it is applied (0 … 1).
    pub plan: Plan,
    pub amount: f32,
    pub ink: Color,
}

pub fn view<'a, M: 'a>(graph: Graph) -> Element<'a, M> {
    canvas::Canvas::new(graph).width(Length::Fill).height(Length::Fill).into()
}

/// The level the two spectra are drawn around: the mean of the bands both were heard in (of one
/// alone where there is only one).
fn zero_db(a: &Profile, b: &Profile) -> f32 {
    let mean = |pick: &dyn Fn(usize) -> Option<f32>| {
        let v: Vec<f32> = (0..BANDS).filter_map(pick).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
    };
    let of = |p: &Profile, i: usize| p.bands.get(i).copied().filter(|db| has_data(*db));
    let both = mean(&|i| Some((of(a, i)? + of(b, i)?) / 2.0));
    both.or_else(|| mean(&|i| of(a, i))).or_else(|| mean(&|i| of(b, i))).unwrap_or(0.0)
}

/// A spectrum's line in field `fl`, around `zero`: a run of points for each stretch of bands
/// that were heard (inside the graph's span).
pub fn spectrum(p: &Profile, zero: f32, fl: Rectangle) -> Vec<Vec<Point>> {
    let mut runs: Vec<Vec<Point>> = vec![Vec::new()];
    for (i, db) in p.bands.iter().enumerate() {
        let hz = band_hz(i);
        if !has_data(*db) || !(F_LO..=F_HI).contains(&hz) {
            if runs.last().is_some_and(|r| !r.is_empty()) {
                runs.push(Vec::new());
            }
            continue;
        }
        let up = ((db - zero) / SPECTRUM_DB).clamp(-1.0, 1.0);
        let at = Point::new(fl.x + fl.width * band_travel(hz), fl.y + fl.height * 0.5 * (1.0 - up));
        if let Some(run) = runs.last_mut() {
            run.push(at);
        }
    }
    runs.retain(|r| r.len() >= 2);
    runs
}

/// The applied correction's line in field `fl`, a point every two pixels.
pub fn applied(plan: &Plan, amount: f32, fl: Rectangle) -> Vec<Point> {
    let n = (fl.width / 2.0).max(8.0) as usize;
    let span = (F_HI / F_LO).ln();
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let db = applied_db(plan.full_db(band_pos(F_LO * (span * t).exp())), amount).clamp(-MAX_GAIN, MAX_GAIN);
            Point::new(fl.x + fl.width * t, fl.y + fl.height * (1.0 - gain_travel(db)))
        })
        .collect()
}

fn polyline(points: &[Point]) -> Path {
    Path::new(|b| {
        for (i, p) in points.iter().enumerate() {
            if i == 0 { b.move_to(*p) } else { b.line_to(*p) }
        }
    })
}

/// A curve's name at the top, a sample of its stroke before it; where the next one starts.
fn legend(f: &mut Frame, at: f32, word: &str, stroke: Stroke) -> f32 {
    let small = theme::CAPTION - 2.0;
    let y = 8.5;
    f.stroke(&Path::line(Point::new(at, y), Point::new(at + 12.0, y)), stroke);
    label(f, word, Point::new(at + 16.0, y), small, theme::text_faint(), Alignment::Left);
    at + 16.0 + word.chars().count() as f32 * small * 0.56 + 10.0
}

impl<M> canvas::Program<M> for Graph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let mut f = Frame::new(renderer, size);
        let fl = eq_field(size);
        draw_plate(&mut f, size, false);
        eq_grid(&mut f, size, fl);
        let thin = |c: Color| Stroke::default().with_width(1.0).with_color(c);
        let mix = thin(theme::text_dim());
        let reference = Stroke { line_dash: LineDash { segments: &[3.0, 2.0], offset: 0 }, ..thin(theme::text()) };
        let applied_stroke = Stroke::default().with_width(1.5).with_color(self.ink);
        if !self.reference.known() && !self.mix.known() {
            let mid = Point::new(fl.x + fl.width / 2.0, fl.y + fl.height / 2.0 - 9.0);
            label(&mut f, "nothing analysed yet", mid, theme::CAPTION, theme::text_faint(), Alignment::Center);
            return vec![f.into_geometry()];
        }
        // The corrected range's ends.
        if self.plan.shapes() {
            for pos in [self.plan.from, self.plan.to] {
                let x = (fl.x + fl.width * band_travel(pos_hz(pos))).round() + 0.5;
                f.stroke(&Path::line(Point::new(x, fl.y), Point::new(x, fl.y + fl.height)), thin(ink(34)));
            }
        }
        let zero = zero_db(&self.reference, &self.mix);
        for run in spectrum(&self.mix, zero, fl) {
            f.stroke(&polyline(&run), mix);
        }
        for run in spectrum(&self.reference, zero, fl) {
            f.stroke(&polyline(&run), reference);
        }
        f.stroke(&polyline(&applied(&self.plan, self.amount, fl)), applied_stroke);
        let mut x = fl.x;
        for (word, stroke) in [("mix", mix), ("reference", reference), ("applied", applied_stroke)] {
            x = legend(&mut f, x, word, stroke);
        }
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Size;
    use soundcraft_dsp::plugins::matching::curve::Settings;
    use soundcraft_dsp::plugins::matching::profile::NO_DATA;

    /// A flat spectrum heard from band `from` up, `step` dB more over 1 kHz and as much less
    /// under it.
    fn profile(step: f32, from: usize) -> Profile {
        let db = |i: usize| -40.0 + if band_hz(i) > 1000.0 { step } else { -step };
        Profile { bands: std::array::from_fn(|i| if i >= from { db(i) } else { NO_DATA }), lufs: -14.0, side_db: -10.0, secs: 60.0 }
    }

    /// The curves stay in the field; a spectrum is drawn only where it was heard; the applied
    /// line is over the middle where the reference is the brighter one, on the middle outside the
    /// corrected range, and flat with the amount at nothing.
    #[test]
    fn the_curves_are_in_the_field_and_say_what_is_applied() {
        let fl = eq_field(Size::new(300.0, 140.0));
        let (reference, mix) = (profile(4.0, 0), profile(0.0, 14));
        let set = Settings { amount: 1.0, smoothing: 0.3, limit_db: 6.0, level: true, width: 1.0, low_hz: 100.0, high_hz: 5000.0 };
        let plan = Plan::of(&reference, &mix, &set);
        let inside = |p: &Point| p.x >= fl.x - 0.5 && p.x <= fl.x + fl.width + 0.5 && p.y >= fl.y - 0.5 && p.y <= fl.y + fl.height + 0.5;
        let zero = zero_db(&reference, &mix);
        let (r, m) = (spectrum(&reference, zero, fl), spectrum(&mix, zero, fl));
        assert!(r.iter().chain(&m).flatten().all(inside));
        let left = |runs: &[Vec<Point>]| runs.iter().flatten().map(|p| p.x).fold(f32::MAX, f32::min);
        assert!(left(&m) > left(&r), "the mix was not heard as far down as the reference");
        let line = applied(&plan, 1.0, fl);
        assert!(line.iter().all(inside));
        let mid = fl.y + fl.height * (1.0 - gain_travel(0.0));
        let y_at = |line: &[Point], hz: f32| {
            let x = fl.x + fl.width * band_travel(hz);
            line.iter().min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs())).map_or(mid, |p| p.y)
        };
        assert!(y_at(&line, 4000.0) < mid - 2.0 && y_at(&line, 150.0) > mid + 2.0, "a boost up high, a cut down low");
        assert!((y_at(&line, 25.0) - mid).abs() < 0.5 && (y_at(&line, 19_000.0) - mid).abs() < 0.5, "nothing outside the range");
        assert!(applied(&plan, 0.0, fl).iter().all(|p| (p.y - mid).abs() < 0.01));
        // Nothing analysed: no spectrum, a flat line.
        assert!(spectrum(&Profile::NONE, 0.0, fl).is_empty());
        assert!(applied(&Plan::NONE, 1.0, fl).iter().all(|p| (p.y - mid).abs() < 0.01));
    }
}
