//! The floating roll along the bottom of the room: every note played is a bar in the accent
//! colour that starts at the right edge (now) and grows while the key is held; everything
//! drifts left at [`SPEED`] and is dropped once it is off screen. The rows always fit every
//! note on screen: the range eases to the lowest and highest pitch shown, with a margin. Only a
//! faint baseline, and a fade at the left edge. Its top edge drags to resize it.

use crate::ui::theme;
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

/// How fast the notes drift left (points a second).
pub const SPEED: f32 = 60.0;
/// The rows kept above and below the notes, and the fewest shown.
const MARGIN: f32 = 2.0;
const MIN_SPAN: f32 = 12.0;
/// How fast the rows follow the notes (time constant, seconds).
const EASE: f32 = 0.35;
/// The band at the top that drags.
pub const GRIP: f32 = 8.0;
/// The fade at the left edge (points).
const FADE: f32 = 120.0;
/// Most bars kept (the oldest go first).
const MAX_BARS: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub pitch: u8,
    /// Seconds on the room's clock.
    pub start: f32,
    /// None while held.
    pub end: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloatRoll {
    pub bars: Vec<Bar>,
    /// The pitch range shown (eased), low to high.
    pub lo: f32,
    pub hi: f32,
}

impl Default for FloatRoll {
    fn default() -> Self {
        FloatRoll { bars: Vec::new(), lo: 54.0, hi: 66.0 }
    }
}

impl FloatRoll {
    pub fn on(&mut self, pitch: u8, t: f32) {
        self.off(pitch, t);
        if self.bars.len() >= MAX_BARS {
            self.bars.remove(0);
        }
        self.bars.push(Bar { pitch, start: t, end: None });
    }

    pub fn off(&mut self, pitch: u8, t: f32) {
        for b in self.bars.iter_mut().filter(|b| b.pitch == pitch && b.end.is_none()) {
            b.end = Some(t.max(b.start));
        }
    }

    /// Where time `at` is drawn at time `now` across `width` (the right edge is now).
    pub fn x_of(now: f32, at: f32, width: f32) -> f32 {
        width - (now - at) * SPEED
    }

    /// The bars still on screen at `now` across `width`.
    pub fn visible(&self, now: f32, width: f32) -> impl Iterator<Item = &Bar> {
        self.bars.iter().filter(move |b| FloatRoll::x_of(now, b.end.unwrap_or(now), width) >= 0.0)
    }

    /// The range every bar on screen fits in, with the margin (None: no bar).
    pub fn wanted(&self, now: f32, width: f32) -> Option<(f32, f32)> {
        let (lo, hi) = self.visible(now, width).fold((f32::MAX, f32::MIN), |(lo, hi), b| (lo.min(f32::from(b.pitch)), hi.max(f32::from(b.pitch))));
        if lo > hi {
            return None;
        }
        let (mut lo, mut hi) = (lo - MARGIN, hi + 1.0 + MARGIN);
        if hi - lo < MIN_SPAN {
            let mid = (lo + hi) / 2.0;
            (lo, hi) = (mid - MIN_SPAN / 2.0, mid + MIN_SPAN / 2.0);
        }
        Some((lo, hi))
    }

    /// Time goes on to `now` (`dt` since the last step): bars off screen go, the rows ease
    /// toward the notes, never leaving one out (the range only ever eases outward past what is
    /// wanted, and widens at once to take a note in). True while anything still moves.
    pub fn step(&mut self, now: f32, dt: f32, width: f32) -> bool {
        self.bars.retain(|b| FloatRoll::x_of(now, b.end.unwrap_or(now), width) >= 0.0);
        let Some((lo, hi)) = self.wanted(now, width) else { return false };
        // A note outside: take it in at once (every note always shows).
        self.lo = self.lo.min(lo);
        self.hi = self.hi.max(hi);
        let k = 1.0 - (-dt.max(0.0) / EASE).exp();
        self.lo += (lo - self.lo) * k;
        self.hi += (hi - self.hi) * k;
        true
    }

    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }
}

/// What the roll's canvas reports: its top edge dragged by `dy` (down is positive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RollInput {
    Resize(f32),
    Done,
}

pub struct RollView<'a> {
    pub roll: &'a FloatRoll,
    pub now: f32,
    pub accent: Color,
    pub ink: Color,
}

#[derive(Default)]
pub struct RollState {
    drag: Option<f32>,
}

impl canvas::Program<RollInput> for RollView<'_> {
    type State = RollState;

    fn update(&self, state: &mut RollState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RollInput>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                (p.y <= GRIP).then(|| {
                    state.drag = cursor.position().map(|p| p.y);
                    Action::capture()
                })
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let y0 = state.drag?;
                state.drag = Some(position.y);
                Some(Action::publish(RollInput::Resize(position.y - y0)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.drag.take()?;
                Some(Action::publish(RollInput::Done).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &RollState, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let hot = state.drag.is_some() || cursor.position_in(bounds).is_some_and(|p| p.y <= GRIP);
        // The baseline, and the grip when it is near.
        f.stroke(
            &Path::line(Point::new(0.0, h - 0.5), Point::new(w, h - 0.5)),
            Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.10)),
        );
        if hot {
            f.stroke(
                &Path::line(Point::new(0.0, 0.5), Point::new(w, 0.5)),
                Stroke::default().with_width(1.0).with_color(theme::fade(self.ink, 0.35)),
            );
        }
        let (lo, hi) = (self.roll.lo, self.roll.hi.max(self.roll.lo + 1.0));
        let top = GRIP + 2.0;
        let row = (h - top - 4.0).max(1.0) / (hi - lo);
        let bar_h = (row * 0.8).clamp(1.5, 10.0);
        for b in self.roll.visible(self.now, w) {
            let x0 = FloatRoll::x_of(self.now, b.start, w);
            let x1 = FloatRoll::x_of(self.now, b.end.unwrap_or(self.now), w).max(x0 + 2.0);
            let y = top + (hi - f32::from(b.pitch) - 0.5) * row - bar_h / 2.0;
            // The fade at the left edge, by the bar's middle.
            let a = (((x0 + x1) / 2.0) / FADE).clamp(0.0, 1.0);
            let held = b.end.is_none();
            let r = Rectangle::new(Point::new(x0.max(0.0), y), Size::new((x1 - x0.max(0.0)).max(1.0), bar_h));
            f.fill_rectangle(r.position(), r.size(), theme::fade(self.accent, a * if held { 1.0 } else { 0.82 }));
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &RollState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.drag.is_some() || cursor.position_in(bounds).is_some_and(|p| p.y <= GRIP) {
            mouse::Interaction::ResizingVertically
        } else {
            mouse::Interaction::default()
        }
    }
}

// ---- the roll mod's paper ---------------------------------------------------------------------

use crate::ui::room3d::mechanism::{self, RUN_ON, SPEED as PAPER_SPEED};

/// A perforation cut by a note (or the sustain pedal, [`mechanism::PEDAL`]) played: the paper's travel
/// when it began and when it ended (None while it sounds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub pitch: f32,
    pub from: f32,
    pub to: Option<f32>,
}

/// A note of a playing file, ahead or sounding: its pitch (or [`mechanism::PEDAL`]) and its start and end
/// on the file's clock (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ahead {
    pub pitch: f32,
    pub on: f64,
    pub off: f64,
    /// Its velocity, and when its release begins (its end, or later: the sustain pedal held).
    pub vel: u8,
    pub sound: f64,
}

/// The mechanism's paper: how far it has moved, until when it moves (on the room's clock: it
/// runs while anything sounds or a file plays, and [`RUN_ON`] after), and the perforations cut
/// at the tracker bar by what was played.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paper {
    pub travel: f32,
    pub until: f32,
    pub slots: Vec<Slot>,
}

/// Most perforations kept (the oldest go first).
const MAX_SLOTS: usize = 512;

impl Paper {
    /// A note (or the pedal) begins: cut from the bar on.
    pub fn on(&mut self, pitch: f32) {
        self.off(pitch);
        if self.slots.len() >= MAX_SLOTS {
            self.slots.remove(0);
        }
        self.slots.push(Slot { pitch, from: self.travel, to: None });
    }

    pub fn off(&mut self, pitch: f32) {
        for s in self.slots.iter_mut().filter(|s| s.pitch == pitch && s.to.is_none()) {
            s.to = Some(self.travel);
        }
    }

    /// Whether the paper moves at `now`.
    pub fn moving(&self, now: f32) -> bool {
        now < self.until
    }

    /// Time goes on to `now` (`dt` since the last step), `busy` while anything sounds or a file
    /// plays: the paper runs (and on for [`RUN_ON`] after), what has run off the take-up spool
    /// goes.
    pub fn step(&mut self, now: f32, dt: f32, busy: bool) {
        if busy {
            self.until = now + RUN_ON;
        }
        if self.moving(now) || busy {
            self.travel += PAPER_SPEED * dt.max(0.0);
        }
        let gone = mechanism::path_len() - mechanism::bar_s() + 0.01;
        let travel = self.travel;
        self.slots.retain(|s| travel - s.to.unwrap_or(travel) <= gone);
    }

    /// The perforations to draw: each (pitch, its top's and its bottom's place along the paper's
    /// path); what was played below the bar, a playing file's notes (`ahead`, at `file_t` on
    /// its clock) coming down to it, each reaching the bar as it sounds. At most `max`.
    pub fn marks(&self, ahead: &[Ahead], file_t: Option<f64>, max: usize) -> Vec<[f32; 4]> {
        let bar = mechanism::bar_s();
        let end = mechanism::path_len();
        let mut out: Vec<[f32; 4]> = Vec::new();
        if let Some(t) = file_t {
            for a in ahead.iter().filter(|a| a.off > t) {
                let bottom = bar - PAPER_SPEED * (a.on - t).max(0.0) as f32;
                if bottom < 0.0 {
                    continue;
                }
                let top = bar - PAPER_SPEED * (a.off - t) as f32;
                out.push([a.pitch, top.max(-0.01), bottom, 0.0]);
            }
        }
        for s in self.slots.iter().rev() {
            let top = bar + (self.travel - s.to.unwrap_or(self.travel));
            let bottom = (bar + (self.travel - s.from)).max(top + 0.001);
            if top <= end {
                out.push([s.pitch, top, bottom, 0.0]);
            }
        }
        out.truncate(max);
        out
    }
}

// ---- the roll mod's holographic pane ----------------------------------------------------------

use crate::ui::room3d::holo::{self, Cross, Half};

/// A note played, for the holographic pane (on the room's clock, seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct Struck {
    pub pitch: u8,
    pub velocity: u8,
    pub start: f32,
    /// The key let go (None while held), and the release begun (the pedal let go too).
    pub end: Option<f32>,
    pub sound_end: Option<f32>,
}

/// How long after its release a note is still drawn (with depth) and how long the pedal can
/// hold one on before it has died away, seconds.
fn sustain_cap(pitch: u8) -> f32 {
    3.0 * holo::ring(pitch)
}

/// The holographic pane: what was played (on the room's clock), kept while it can still be seen
/// out along the pane, and the sustain pedal (down or not).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pane {
    pub notes: Vec<Struck>,
    pub pedal: bool,
    /// How far back its history is scrolled (seconds; 0 now).
    pub scroll: f32,
}

impl Pane {
    pub fn on(&mut self, pitch: u8, velocity: u8, t: f32) {
        self.off(pitch, t);
        if self.notes.len() >= MAX_SLOTS {
            self.notes.remove(0);
        }
        self.notes.push(Struck { pitch, velocity, start: t, end: None, sound_end: None });
    }

    pub fn off(&mut self, pitch: u8, t: f32) {
        let pedal = self.pedal;
        for b in self.notes.iter_mut().filter(|b| b.pitch == pitch && b.end.is_none()) {
            b.end = Some(t.max(b.start));
            if !pedal {
                b.sound_end = b.end;
            }
        }
    }

    /// The sustain pedal down or up at `t`: let up, the notes it held are released.
    pub fn pedal(&mut self, down: bool, t: f32) {
        self.pedal = down;
        if !down {
            for b in self.notes.iter_mut().filter(|b| b.end.is_some() && b.sound_end.is_none()) {
                b.sound_end = Some(t.max(b.start));
            }
        }
    }

    /// Note `b` on half `half` at `now`, running away from its birth line.
    pub fn note(b: &Struck, now: f32, half: Half) -> holo::Note {
        let held = b.end.unwrap_or(now) - b.start;
        let sound = (b.sound_end.unwrap_or(now) - b.start).min(held.max(sustain_cap(b.pitch)));
        holo::Note {
            pitch: b.pitch,
            colour: [1.0; 3],
            half,
            onset: holo::SPEED * (now - b.start).max(0.0),
            away: true,
            held: held.max(0.0),
            sound: sound.max(held).max(0.0),
            velocity: b.velocity,
            sounding: b.sound_end.is_none() && now - b.start < held.max(sustain_cap(b.pitch)),
        }
    }

    /// Whether anything on it moves (notes out on it, its history scrolled, or `busy`: a file
    /// playing).
    pub fn moving(&self, busy: bool) -> bool {
        busy || !self.notes.is_empty() || self.scroll > 0.0
    }

    /// How far back its history goes at `now` (seconds): to the oldest note kept.
    pub fn kept(&self, now: f32) -> f32 {
        self.notes.iter().map(|b| now - b.start).fold(0.0, f32::max)
    }

    /// Its notes become a file's up to `t` (on the file's clock, real seconds), placed as if
    /// heard until `now` (the room's clock): those sounding at `t` held while `open`, else let
    /// go now.
    pub fn seed(&mut self, ahead: &[Ahead], t: f64, now: f32, open: bool) {
        let at = |x: f64| now - (t - x) as f32;
        let gone = |x: f64| if x <= t { Some(at(x)) } else if open { None } else { Some(now) };
        self.notes = ahead
            .iter()
            .filter(|a| a.pitch >= 0.0 && a.on < t && t - a.sound < f64::from(holo::REACH / holo::SPEED))
            .map(|a| Struck { pitch: a.pitch.clamp(0.0, 127.0) as u8, velocity: a.vel, start: at(a.on), end: gone(a.off), sound_end: gone(a.sound) })
            .collect();
        self.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.scroll = 0.0;
    }

    /// Time goes on to `now`: notes gone out of reach (their release too) go.
    pub fn step(&mut self, now: f32) {
        self.notes.retain(|b| {
            let n = Pane::note(b, now, Half::Back);
            n.d_at(n.len(true)) < holo::REACH
        });
    }

    /// The notes to draw at `now`, at most `max`: what was played (a file's notes too, as they
    /// sound), running away on `travel`; and with the `extension` while a file plays
    /// (`file_t` on its clock) what is coming on the other half, each reaching the birth line as
    /// it sounds. Colours are left to the caller.
    pub fn marks(&self, now: f32, travel: Half, extension: bool, ahead: &[Ahead], file_t: Option<f64>, max: usize) -> Vec<holo::Note> {
        let at = now - self.scroll;
        let mut out: Vec<holo::Note> = self.notes.iter().rev().filter(|b| b.start <= at).map(|b| Pane::note(b, at, travel)).collect();
        if let (Some(t), true) = (file_t, extension) {
            for a in ahead.iter().filter(|a| a.pitch >= 0.0 && a.sound + 0.5 > t) {
                let onset = holo::SPEED * (a.on - t) as f32;
                if onset < holo::REACH {
                    let pitch = a.pitch.clamp(0.0, 127.0) as u8;
                    out.push(holo::Note {
                        pitch,
                        colour: [1.0; 3],
                        half: travel.other(),
                        onset,
                        away: false,
                        held: (a.off - a.on) as f32,
                        sound: (a.sound - a.on) as f32,
                        velocity: a.vel,
                        sounding: false,
                    });
                }
            }
        }
        out.truncate(max);
        out
    }

    /// The bar and beat lines while a file is there (`file_t` on its clock; `beats` its beats,
    /// seconds, bars marked): those gone by on `travel`, those coming on the other half with the
    /// `extension`; nearest first, at most `max`.
    pub fn lines(file_t: Option<f64>, beats: &[(f64, bool)], travel: Half, extension: bool, max: usize) -> Vec<Cross> {
        let Some(t) = file_t else { return Vec::new() };
        let mut out: Vec<Cross> = beats
            .iter()
            .filter_map(|&(g, bar)| {
                let d = holo::SPEED * (t - g).abs() as f32;
                let half = if g <= t { travel } else if extension { travel.other() } else { return None };
                (d < holo::LINE_REACH).then_some(Cross { half, d, bar })
            })
            .collect();
        out.sort_by(|a, b| a.d.total_cmp(&b.d));
        out.truncate(max);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_drift_left_at_a_constant_speed_and_go_off_screen() {
        let mut r = FloatRoll::default();
        r.on(60, 0.0);
        r.off(60, 0.5);
        let w = 600.0;
        assert_eq!(FloatRoll::x_of(0.5, 0.5, w), w, "a note ends at the right edge");
        assert!((FloatRoll::x_of(2.5, 0.5, w) - (w - 2.0 * SPEED)).abs() < 1e-4, "two seconds: 2 × speed further left");
        assert!(r.step(9.0, 0.1, w), "on screen after 8.5 s at 60 pt/s across 600");
        assert!(!r.step(10.6, 0.1, w), "off screen once its end passed the left edge");
        assert!(r.is_empty());
    }

    #[test]
    fn a_held_note_grows_and_stays_at_the_right_edge() {
        let mut r = FloatRoll::default();
        r.on(64, 1.0);
        for t in [2.0, 30.0, 300.0] {
            r.step(t, 0.016, 400.0);
            assert_eq!(r.bars.len(), 1, "held at {t}: never dropped");
            assert_eq!(FloatRoll::x_of(t, r.bars[0].end.unwrap_or(t), 400.0), 400.0);
        }
    }

    #[test]
    fn the_rows_always_show_every_note_on_screen() {
        let mut r = FloatRoll::default();
        let w = 800.0;
        let mut t = 0.0;
        for (i, p) in [21u8, 108, 60, 33, 96, 72].iter().enumerate() {
            r.on(*p, t);
            r.off(*p, t + 0.2);
            for _ in 0..5 {
                t += 0.016;
                r.step(t, 0.016, w);
                for b in r.visible(t, w) {
                    let p = f32::from(b.pitch);
                    assert!(r.lo <= p && p + 1.0 <= r.hi, "note {} in {}..{} (after {i})", b.pitch, r.lo, r.hi);
                }
            }
        }
        // Later, with only the high ones left, the range eases in to them.
        let mut late = FloatRoll::default();
        late.on(21, 0.0);
        late.off(21, 0.1);
        late.on(90, 5.0);
        late.off(90, 5.1);
        late.step(5.2, 0.016, 200.0);
        for i in 0..400 {
            late.step(5.2 + i as f32 * 0.016, 0.016, 200.0);
        }
        assert!(late.lo > 80.0, "eased in to the note left: {}", late.lo);
    }
}

#[cfg(test)]
mod paper_tests {
    use super::*;
    use crate::ui::room3d::mechanism::{PAPER_W, PEDAL, SPEED, USABLE, bar_s, paper_x};

    #[test]
    fn pitches_spread_evenly_over_the_papers_usable_width_low_on_the_left() {
        let (lo, hi) = (paper_x(21.0), paper_x(108.0));
        let step = USABLE / 88.0;
        assert!((lo - (-0.5 * USABLE + 0.5 * step)).abs() < 1e-6 && (hi - (0.5 * USABLE - 0.5 * step)).abs() < 1e-6, "{lo} {hi}");
        for p in 21..108 {
            assert!((paper_x(f32::from(p as u8 + 1)) - paper_x(f32::from(p as u8)) - step).abs() < 1e-6);
        }
        assert!((paper_x(60.5) - paper_x(60.0) - 0.5 * step).abs() < 1e-6);
        // The pedal's track at the left edge, outside the notes, on the paper.
        assert!(paper_x(PEDAL) < lo - step && paper_x(PEDAL) > -0.5 * PAPER_W);
    }

    #[test]
    fn a_live_note_is_cut_at_the_bar_and_runs_down_with_the_paper() {
        let mut p = Paper::default();
        p.step(0.0, 0.0, true);
        p.on(60.0);
        let m = p.marks(&[], None, 256);
        assert_eq!(m.len(), 1);
        assert!((m[0][1] - bar_s()).abs() < 1e-6 && (m[0][2] - bar_s()).abs() < 0.0011, "at the bar at its start: {m:?}");
        // Held a second: its top stays at the bar, its start has run down a second's worth.
        for i in 1..=60 {
            p.step(i as f32 / 60.0, 1.0 / 60.0, true);
        }
        let m = p.marks(&[], None, 256)[0];
        assert!((m[1] - bar_s()).abs() < 1e-6 && (m[2] - (bar_s() + SPEED)).abs() < 1e-4, "{m:?}");
        p.off(60.0);
        p.step(1.5, 0.5, false);
        let m = p.marks(&[], None, 256)[0];
        assert!((m[1] - (bar_s() + 0.5 * SPEED)).abs() < 1e-4, "let go, it goes down whole: {m:?}");
    }

    #[test]
    fn a_files_note_comes_down_and_reaches_the_bar_as_it_sounds() {
        let p = Paper::default();
        let ahead = [Ahead { pitch: 64.0, on: 2.0, off: 2.5, vel: 80, sound: 2.5 }, Ahead { pitch: 67.0, on: 9.0, off: 9.5, vel: 80, sound: 9.5 }];
        let frame = 1.0 / 60.0;
        for t in [0.5, 1.0, 1.9, 2.0 - frame] {
            let m = p.marks(&ahead, Some(t), 256);
            assert_eq!(m.len(), 1, "the far one not on the paper yet at {t}: {m:?}");
            assert!(m[0][2] < bar_s() && m[0][1] < m[0][2], "above the bar, coming down at {t}: {m:?}");
        }
        let at = p.marks(&ahead, Some(2.0), 256)[0];
        assert!((at[2] - bar_s()).abs() <= SPEED * frame as f32 + 1e-6, "at the bar at its onset (within a frame): {at:?}");
        let gone = p.marks(&ahead, Some(2.6), 256);
        assert!(gone.is_empty(), "over (what was played goes on as a live cut): {gone:?}");
    }

    #[test]
    fn the_paper_is_still_when_nothing_sounds_and_runs_on_a_little_after() {
        let mut p = Paper::default();
        for i in 0..100 {
            p.step(i as f32 * 0.1, 0.1, false);
        }
        assert_eq!(p.travel, 0.0, "idle: nothing moves");
        assert!(!p.moving(10.0));
        p.step(10.0, 0.1, true);
        p.step(11.0, 1.0, false);
        assert!(p.moving(11.0) && p.travel > 0.0);
        p.step(12.5, 1.5, false);
        assert!(!p.moving(12.5), "still {RUN_ON} s after");
        let t = p.travel;
        p.step(13.0, 0.5, false);
        assert_eq!(p.travel, t);
    }
}

#[cfg(test)]
mod pane_tests {
    use super::*;
    use crate::ui::room3d::holo::{self, Half, SPEED};

    #[test]
    fn a_played_note_runs_away_from_its_birth_line_on_its_half_at_the_panes_speed() {
        for half in [Half::Back, Half::Front] {
            let mut p = Pane::default();
            p.on(60, 100, 1.0);
            for now in [1.0, 1.5, 4.0] {
                let n = p.marks(now, half, false, &[], None, 256)[0];
                assert_eq!(n.half, half);
                assert!(n.away && (n.onset - SPEED * (now - 1.0)).abs() < 1e-5, "onset = speed × age: {n:?}");
                assert!(n.d_at(n.held).abs() < 1e-5, "held: its newest part at the birth line");
                assert!(n.sounding);
            }
            p.off(60, 4.0);
            let n = p.marks(6.0, half, false, &[], None, 256)[0];
            assert!((n.onset - 5.0 * SPEED).abs() < 1e-5 && (n.d_at(n.held) - 2.0 * SPEED).abs() < 1e-5, "{n:?}");
            assert!(!n.sounding);
            p.step(4.0 + holo::REACH / SPEED + 2.0);
            assert!(p.notes.is_empty() && !p.moving(false), "out of reach: gone, idle");
        }
    }

    #[test]
    fn the_pedal_holds_a_note_on_until_it_is_let_up() {
        let mut p = Pane::default();
        p.pedal(true, 0.0);
        p.on(48, 90, 0.0);
        p.off(48, 0.5);
        let n = p.marks(2.0, Half::Back, false, &[], None, 8)[0];
        assert!((n.held - 0.5).abs() < 1e-6 && (n.sound - 2.0).abs() < 1e-6 && n.sounding, "{n:?}");
        p.pedal(false, 3.0);
        let n = p.marks(4.0, Half::Back, false, &[], None, 8)[0];
        assert!((n.sound - 3.0).abs() < 1e-6 && !n.sounding);
    }

    #[test]
    fn a_files_notes_come_on_the_extension_and_reach_the_birth_line_at_their_onsets() {
        let p = Pane::default();
        let ahead = [Ahead { pitch: 62.0, on: 3.0, off: 3.4, vel: 70, sound: 3.4 }];
        assert!(p.marks(0.0, Half::Back, false, &ahead, Some(1.0), 256).is_empty(), "no extension: nothing coming");
        let n = p.marks(0.0, Half::Back, true, &ahead, Some(1.0), 256)[0];
        assert_eq!((n.half, n.away), (Half::Front, false));
        assert!((n.onset - 2.0 * SPEED).abs() < 1e-5, "two seconds away: {n:?}");
        let at = p.marks(0.0, Half::Back, true, &ahead, Some(3.0 - 1.0 / 60.0), 256)[0];
        assert!(at.onset >= 0.0 && at.onset <= SPEED / 60.0 + 1e-6, "at the birth line within a frame of its onset: {at:?}");
        let past = p.marks(0.0, Half::Front, true, &ahead, Some(3.2), 256)[0];
        assert_eq!(past.half, Half::Back);
        let (a, _) = past.shown(false).expect("its rest still coming");
        assert!(past.d_at(a).abs() < 1e-5, "clipped at the birth line, never over the keys");
        assert!(p.marks(0.0, Half::Back, true, &ahead, Some(4.5), 256).is_empty(), "over: gone");
        // A file's note played is born at its onset like a live one (the room hears it).
        let mut q = Pane::default();
        q.on(62, 70, 10.0);
        let n = q.marks(10.5, Half::Back, true, &ahead, Some(3.5), 256)[0];
        assert!(n.away && n.half == Half::Back && (n.onset - 0.5 * SPEED).abs() < 1e-5);
    }

    #[test]
    fn bar_and_beat_lines_only_with_a_file_and_running_with_the_notes() {
        let beats: Vec<(f64, bool)> = (0..16).map(|i| (f64::from(i) * 0.5, i % 4 == 0)).collect();
        assert!(Pane::lines(None, &beats, Half::Back, true, 128).is_empty(), "no file: no lines");
        let l = Pane::lines(Some(2.25), &beats, Half::Back, false, 128);
        assert!(l.iter().all(|c| c.half == Half::Back), "without the extension only those gone by");
        assert!(l.iter().any(|c| c.bar && (c.d - 0.25 * SPEED).abs() < 1e-5), "the bar at 2 s, a quarter second gone: {l:?}");
        assert!(l.iter().any(|c| !c.bar && (c.d - 0.75 * SPEED).abs() < 1e-5));
        let e = Pane::lines(Some(2.25), &beats, Half::Back, true, 128);
        assert!(e.iter().any(|c| c.half == Half::Front && (c.d - 0.25 * SPEED).abs() < 1e-5), "the beat at 2.5 s coming");
        assert!(e.windows(2).all(|w| w[0].d <= w[1].d));
    }
}
