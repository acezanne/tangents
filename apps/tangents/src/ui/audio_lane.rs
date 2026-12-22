//! An audio track's lane: its file's waveform on the shared time grid, as thin and quiet as the
//! canvas' shapes. A loop draws every repetition (the first full strength, the repeats dimmer,
//! a faint line where each begins); a one-shot draws its one region at its true length, dimmer
//! past the arrangement's end, where it is cut. A one-shot that keeps playing across wraps fades
//! out at the arrangement's edge under a small continuation mark instead (one chevron: once; two:
//! it repeats, its repeats drawn dimmer after it). While playing, such a one-shot (and a loop
//! longer than the arrangement, bar-locked) shows instead what sounds during this pass of the
//! arrangement: the stretch of its file heard at each place, the seam where it starts again,
//! silence after its end; the lane is drawn again only when the pass changes. Onsets are faint
//! ticks. A file that is missing leaves only a dashed outline. A
//! one-shot can be dragged along time.
//!
//! A multitrack take (see `crate::multitrack`) draws its channels instead, stacked in thin
//! bands, one above the other (the first on top), each scaled on its own; while one records,
//! what has come in so far, on the bars it lands on.
//!
//! The waveform comes from the engine's peak pyramid for the file (made when it is decoded), so
//! drawing is a lookup of one min/max per couple of points at any zoom. No text is drawn here:
//! every lane has layers of its own all the same (see the drum grid's note on shared caches).

use crate::model::viewport::GUTTER;
use crate::ui::piano_roll::Layer;
use crate::ui::theme::{self, fade};
use crate::ui::timeline::{self, Head, Time};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineDash, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_engine::model::SourceAudio;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The lane's height, and folded.
pub const LANE_H: f32 = 64.0;
pub const FOLDED_H: f32 = 22.0;
/// Points per waveform column.
const COLUMN: f32 = 1.5;

/// Pointer input on a lane.
#[derive(Debug, Clone)]
pub enum AudioInput {
    Press { at: Point },
    /// `free`: alt held (no snapping).
    Drag { at: Point, free: bool },
    Release,
    Wheel { at: Point, dx: f32, dy: f32, zoom: bool, lines: bool },
    /// Alt + scroll over the audio (see `app::timing`): as `Wheel`'s deltas; `pixels` a
    /// trackpad's; `grid`: shift held too.
    TimingWheel { dx: f32, dy: f32, pixels: bool, grid: bool },
    /// A release with alt held and no drag between (two soon: a double-click, the offset
    /// cleared); it is a release too.
    AltClick,
}

#[derive(Default)]
pub struct Caches {
    pub wave: Layer,
}

pub struct AudioLane<'a> {
    /// The file's audio (none: missing).
    pub audio: Option<Arc<SourceAudio>>,
    pub frames: i64,
    /// The clips: (start, length) in ticks.
    pub clips: Vec<(i64, i64)>,
    /// Ticks the whole file spans as it plays (a loop's whole file; a one-shot's clip).
    pub span: i64,
    /// The file's frame at each clip's start (a loop's window).
    pub offset: i64,
    pub looped: bool,
    /// A loop longer than the arrangement, playing bar-locked through its wraps: drawn as a
    /// one-shot that keeps playing (fading at the edge, the continuation mark).
    pub locked: bool,
    /// Onsets, frames into the file.
    pub onsets: &'a [usize],
    pub color: Color,
    pub muted: bool,
    pub time: Time,
    pub head: Head,
    pub collapsed: bool,
    /// A one-shot keeping on across wraps: `Some(repeats at its end)`.
    pub keep: Option<bool>,
    /// While it plays on across wraps (a keep-playing one-shot, a bar-locked loop): what sounds
    /// during this pass, as (from, to, the clip's own tick at `from`) in ticks of the pass.
    pub pass: Option<Vec<(i64, i64, i64)>>,
    /// Its own layers (none yet: drawn afresh, never another lane's).
    pub caches: Option<&'a Caches>,
    /// A multitrack take's channels, each a channel of this (as long as the file, at its own
    /// rate): drawn stacked instead of the file.
    pub stack: Option<Arc<SourceAudio>>,
    /// The stacked channels muted (or not soloed) in its submix: drawn receded.
    pub quiet: Vec<bool>,
    /// A multitrack take recording: per channel, (tick, min, max) of what has come in.
    pub live: Option<Vec<Vec<(i64, f32, f32)>>>,
    /// The track's timing (see `ui::timing`): its manual offset (ms), and which marks show.
    pub timing: Option<f32>,
    pub marks: crate::model::timing::Marks,
    /// Where the loop begins anew in the arrangement, when it does not at the top (see
    /// `app::parts::loop_flags`): flagged in `color`.
    pub flags: Vec<i64>,
}

/// Which waveform a part draws: the file's (its channels together), or a stacked channel's.
#[derive(Clone, Copy)]
enum Src {
    File,
    Chan(usize),
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    free: bool,
    zoom: bool,
    over: bool,
    shift: bool,
    /// The press under way has dragged.
    dragged: bool,
}

impl AudioLane<'_> {
    /// What the waveform layer is drawn from: it is drawn again only when this changes (a new
    /// pass, an edit, a zoom), never for the playhead alone.
    fn key(&self, size: Size) -> u64 {
        let mut h = DefaultHasher::new();
        size.width.to_bits().hash(&mut h);
        size.height.to_bits().hash(&mut h);
        self.time.hash_into(&mut h);
        (&self.clips, self.span, self.frames, self.looped, self.muted, self.collapsed, self.onsets.len(), self.keep).hash(&mut h);
        (self.offset, self.locked, &self.pass).hash(&mut h);
        (self.timing.map(f32::to_bits), self.marks).hash(&mut h);
        self.audio.as_ref().map(|a| Arc::as_ptr(a) as usize).hash(&mut h);
        self.stack.as_ref().map(|a| Arc::as_ptr(a) as usize).hash(&mut h);
        self.quiet.hash(&mut h);
        if let Some(live) = &self.live {
            for c in live {
                (c.len(), c.last().map(|p| (p.0, p.1.to_bits(), p.2.to_bits()))).hash(&mut h);
            }
        }
        [self.color.r, self.color.g, self.color.b].map(f32::to_bits).hash(&mut h);
        h.finish()
    }

    /// Whether `x` is over the (one-shot's) region.
    fn on_region(&self, x: f32) -> bool {
        let vp = &self.time.vp;
        !self.looped && self.clips.first().is_some_and(|&(a, len)| x >= vp.x_of(a) && x <= vp.x_of(a + len) && x >= GUTTER)
    }

    /// Whether `x` is over any of the clips (a loop's too): where alt + scroll is its timing.
    fn on_audio(&self, x: f32) -> bool {
        let vp = &self.time.vp;
        x >= GUTTER && self.clips.iter().any(|&(a, len)| x >= vp.x_of(a) && x <= vp.x_of(a + len))
    }

    fn draw_wave(&self, f: &mut Frame, size: Size) {
        let h = size.height;
        let area = timeline::body(size.width, 0.0, h);
        let vp = &self.time.vp;
        let end_x = vp.x_of(self.time.total);
        let mid = h / 2.0;
        let half = (h / 2.0 - if self.collapsed { 2.0 } else { 5.0 }).max(2.0);
        let base = if self.muted { 0.45 } else { 1.0 };
        let keeps_on = f.with_clip(area, |f| {
            timeline::grid(f, &self.time, 0.0, h, size.width);
            if let Some(live) = &self.live {
                self.draw_live(f, live, h, base);
                return false;
            }
            if let (Some(segs), Some(_)) = (&self.pass, &self.audio) {
                return self.draw_pass(f, segs, (mid, half), base, end_x);
            }
            let Some(&(first, _)) = self.clips.first() else { return false };
            let last = self.clips.last().map_or(first, |&(a, l)| a + l);
            // The region (or the loop's whole run): a faint wash and a hairline frame.
            let (x0, x1) = (vp.x_of(first), vp.x_of(last));
            let band = Rectangle { x: x0 + 0.5, y: 1.5, width: (x1 - x0 - 1.0).max(1.0), height: h - 3.0 };
            let outline = Path::rounded_rectangle(band.position(), band.size(), 3.0.into());
            match &self.audio {
                None => {
                    let dash = Stroke { line_dash: LineDash { segments: &[3.0, 3.0], offset: 0 }, ..Stroke::default().with_width(1.0).with_color(fade(self.color, 0.45 * base)) };
                    f.stroke(&outline, dash);
                    return false;
                }
                Some(_) => {
                    f.fill(&outline, fade(self.color, 0.05 * base));
                    f.stroke(&outline, Stroke::default().with_width(theme::HAIR * 2.0).with_color(fade(self.color, 0.22 * base)));
                }
            }
            let gain = self.gain();
            let mut parts: Vec<(i64, i64)> = self.clips.to_vec();
            // A one-shot that keeps playing and repeats: its repeats after it, to the end.
            if !self.looped && self.keep == Some(true) && let Some(&(a, len)) = self.clips.first() && len > 0 {
                let mut at = a + len;
                while at < self.time.total && parts.len() < 256 {
                    parts.push((at, len));
                    at += len;
                }
            }
            let mut on_past = false;
            for (i, &(a, len)) in parts.iter().enumerate() {
                let strength = base * if i == 0 { 1.0 } else { 0.5 };
                if i > 0 {
                    timeline::hair_v(f, vp.x_of(a), 3.0, h - 3.0, fade(self.color, 0.35 * base));
                }
                let past = (!self.looped || self.locked) && vp.x_of(a + len) > end_x + 0.5;
                on_past |= past;
                // A one-shot past the arrangement's end: cut where the grid stops (dimmer past
                // it), or, keeping on, fading out into it.
                let end = match (past, self.keep) {
                    (false, _) => End::Open,
                    (true, None) => End::Cut(end_x),
                    (true, Some(_)) => End::Fade(end_x),
                };
                self.draw_bands(f, a, (a, a + len), (mid, half, gain), strength, end);
            }
            on_past
        });
        // A manual timing offset: the mark at the region's start (see `ui::timing`).
        if let (Some(ms), Some(&(first, _))) = (self.timing, self.clips.first())
            && self.marks.shows(true)
        {
            // (a loop's first window may start before the arrangement: it sounds from there)
            let m = crate::ui::timing::Mark { x: vp.x_of(first.max(0)), y: mid, ms, manual: true };
            let cap = crate::ui::timing::MAX_PX;
            f.with_clip(area, |f| {
                crate::ui::timing::draw(f, &m, cap, theme::text());
                if !self.collapsed {
                    crate::ui::timing::draw_caption(f, &m, cap, theme::text_dim());
                }
            });
        }
        // The mark sits just past the edge, outside the body's clip.
        if let Some(repeat) = self.keep
            && (!self.looped || self.locked)
            && (keeps_on || repeat)
            && !self.clips.is_empty()
            && self.audio.is_some()
        {
            continuation(f, end_x, mid, repeat, fade(self.color, 0.8 * base));
        }
        timeline::gutter(f, 0.0, h);
    }

    /// The waveform's scale: louder than full scale never, a quiet file up to four times.
    fn gain(&self) -> f32 {
        let Some(audio) = &self.audio else { return 1.0 };
        let mut peak = 0.0f32;
        for (ch, p) in audio.peaks.iter().enumerate().take(2) {
            let samples = audio.channel(ch).unwrap_or(&[]);
            let (lo, hi) = p.minmax(samples, 0, samples.len());
            peak = peak.max(lo.abs()).max(hi.abs());
        }
        if peak <= 1e-4 { 1.0 } else { (0.92 / peak).min(4.0) }
    }

    /// This pass of a clip that plays on across wraps: each stretch that sounds (a wash, the
    /// waveform heard there, a hairline at a seam where it starts again), fading into the
    /// arrangement's edge when it goes on past it. Whether it does.
    fn draw_pass(&self, f: &mut Frame, segs: &[(i64, i64, i64)], (mid, half): (f32, f32), base: f32, end_x: f32) -> bool {
        let vp = &self.time.vp;
        let h = mid * 2.0;
        let gain = self.gain();
        let mut on = false;
        for (i, &(from, to, own)) in segs.iter().enumerate() {
            let (x0, x1) = (vp.x_of(from), vp.x_of(to));
            let band = Rectangle { x: x0 + 0.5, y: 1.5, width: (x1 - x0 - 1.0).max(1.0), height: h - 3.0 };
            f.fill(&Path::rounded_rectangle(band.position(), band.size(), 3.0.into()), fade(self.color, 0.05 * base));
            if i > 0 && own == 0 {
                timeline::hair_v(f, x0, 3.0, h - 3.0, fade(self.color, 0.35 * base));
            }
            let reaches = to >= self.time.total;
            on |= reaches;
            let end = if reaches { End::Fade(end_x) } else { End::Open };
            self.draw_bands(f, from - own, (from, to), (mid, half, gain), base, end);
        }
        on
    }

    /// The bands of a stack of `n` channels in a lane `h` high: each one's (middle, half height).
    fn bands(&self, n: usize, h: f32) -> Vec<(f32, f32)> {
        let bh = (h - 3.0) / n.max(1) as f32;
        (0..n).map(|k| (1.5 + bh * (k as f32 + 0.5), (bh / 2.0 - 1.0).max(0.5))).collect()
    }

    /// A clip's waveform: the file's, or a multitrack take's channels in their bands.
    fn draw_bands(&self, f: &mut Frame, a: i64, span: (i64, i64), (mid, half, gain): (f32, f32, f32), strength: f32, end: End) {
        let Some(stack) = &self.stack else {
            self.draw_clip(f, a, span, (mid, half * gain), strength, end, Src::File);
            return;
        };
        let n = stack.buffer.channels.len();
        for (k, (m, hh)) in self.bands(n, mid * 2.0).into_iter().enumerate() {
            let g = channel_gain(stack, k);
            let k_strength = if self.quiet.get(k).copied().unwrap_or(false) { strength * 0.3 } else { strength };
            self.draw_clip(f, a, span, (m, hh * g), k_strength, end, Src::Chan(k));
        }
    }

    /// A take recording: each channel in its band, a hairline from min to max per block.
    fn draw_live(&self, f: &mut Frame, live: &[Vec<(i64, f32, f32)>], h: f32, base: f32) {
        let vp = &self.time.vp;
        let peak = live.iter().flatten().fold(0.0f32, |p, &(_, lo, hi)| p.max(lo.abs()).max(hi.abs()));
        let gain = if peak <= 1e-4 { 1.0 } else { (0.92 / peak).min(4.0) };
        for (c, (m, hh)) in live.iter().zip(self.bands(live.len(), h)) {
            let path = Path::new(|b| {
                for &(t, lo, hi) in c {
                    let x = vp.x_of(t);
                    b.move_to(Point::new(x, m - (hi * gain).clamp(-1.0, 1.0) * hh));
                    b.line_to(Point::new(x, m - (lo * gain).clamp(-1.0, 1.0) * hh + 0.5));
                }
            });
            f.stroke(&path, Stroke::default().with_width(1.0).with_color(fade(self.color, 0.72 * base)));
        }
    }

    /// A clip's waveform between ticks `from` and `to`, the clip starting at tick `a`: a faint
    /// filled envelope and its thin luminous edges, `strength` of full. Past `cut` (an x) it is
    /// drawn dimmer. Its parts are drawn as separate paths (no nested clips: iced's nested clip
    /// regions misplace paths).
    #[allow(clippy::too_many_arguments)]
    fn draw_clip(&self, f: &mut Frame, a: i64, (from, to): (i64, i64), (mid, half): (f32, f32), strength: f32, end: End, src: Src) {
        let vp = &self.time.vp;
        let (x0, x1) = (vp.x_of(from).max(GUTTER), vp.x_of(to).min(f.width() + GUTTER));
        // (Inside the body's clip the frame is the body: its right edge is at its width + the gutter.)
        match end {
            End::Cut(cx) if cx < x1 => {
                self.draw_part(f, a, (x0, cx.max(x0)), (mid, half), strength, src);
                self.draw_part(f, a, (cx.max(x0), x1), (mid, half), strength * 0.3, src);
            }
            // (The body's clip ends at the arrangement's edge, so `x1` is often exactly there.)
            End::Fade(cx) if cx <= x1 + 0.5 => {
                // Full strength up to a short way before the edge, then thinning out to it.
                let from = (cx - FADE).max(x0);
                self.draw_part(f, a, (x0, from), (mid, half), strength, src);
                let n = 6;
                let w = (cx - from) / n as f32;
                for k in 0..n {
                    let xa = from + w * k as f32;
                    self.draw_part(f, a, (xa, xa + w), (mid, half), strength * (1.0 - (k as f32 + 0.5) / n as f32), src);
                }
            }
            _ => self.draw_part(f, a, (x0, x1), (mid, half), strength, src),
        }
    }

    /// The waveform of the clip starting at tick `a` between `x0` and `x1`.
    fn draw_part(&self, f: &mut Frame, a: i64, (x0, x1): (f32, f32), (mid, half): (f32, f32), k: f32, src: Src) {
        let (audio, chans) = match (src, &self.stack) {
            (Src::Chan(c), Some(stack)) => (stack, c..c + 1),
            _ => match &self.audio {
                Some(a) => (a, 0..2),
                None => return,
            },
        };
        let vp = &self.time.vp;
        if x1 - x0 < 1.0 || self.span <= 0 || self.frames <= 0 {
            return;
        }
        let cols = ((x1 - x0) / COLUMN).ceil().max(1.0) as usize;
        // Frames per point, and the frame at x0.
        let fpx = self.frames as f64 / f64::from(vp.width_of(self.span).max(1e-3));
        // A stacked channel at its own rate: its frames per the file's.
        let scale = if matches!(src, Src::Chan(_)) { audio.frames() as f64 / self.frames.max(1) as f64 } else { 1.0 };
        let start = (self.offset as f64 + f64::from(x0 - vp.x_of(a)) * fpx) * scale;
        let step = f64::from(COLUMN) * fpx * scale;
        let mut spans: Vec<Option<(f32, f32)>> = vec![None; cols];
        for (ch, p) in audio.peaks.iter().enumerate().skip(chans.start).take(chans.len()) {
            let samples = audio.channel(ch).unwrap_or(&[]);
            for (s, got) in spans.iter_mut().zip(p.spans(samples, start, step, 0.0, cols)) {
                *s = match (*s, got) {
                    (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                    (x, y) => x.or(y),
                };
            }
        }
        let points: Vec<(f32, f32, f32)> = spans
            .iter()
            .enumerate()
            .filter_map(|(c, s)| s.map(|(lo, hi)| ((x0 + c as f32 * COLUMN).min(x1), mid - hi.clamp(-1.0, 1.0) * half, mid - lo.clamp(-1.0, 1.0) * half)))
            .collect();
        if points.len() < 2 {
            return;
        }
        let envelope = Path::new(|b| {
            b.move_to(Point::new(points[0].0, points[0].1));
            for p in &points[1..] {
                b.line_to(Point::new(p.0, p.1));
            }
            for p in points.iter().rev() {
                b.line_to(Point::new(p.0, p.2));
            }
            b.close();
        });
        let edge = |top: bool| {
            Path::new(|b| {
                let y = |p: &(f32, f32, f32)| if top { p.1 } else { p.2 };
                b.move_to(Point::new(points[0].0, y(&points[0])));
                for p in &points[1..] {
                    b.line_to(Point::new(p.0, y(p)));
                }
            })
        };
        f.fill(&envelope, fade(self.color, 0.13 * k));
        let s = Stroke::default().with_width(0.8).with_color(fade(self.color, 0.72 * k));
        f.stroke(&edge(true), s);
        f.stroke(&edge(false), s);
        if !self.collapsed && matches!(src, Src::File) {
            for &o in self.onsets {
                let x = vp.x_of(a) + ((o as f64 - self.offset as f64) / fpx) as f32;
                if x >= x0 && x <= x1 {
                    timeline::hair_v(f, x, mid - half - 3.0, mid - half, fade(self.color, 0.5 * k));
                }
            }
        }
    }
}

impl canvas::Program<AudioInput> for AudioLane<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<AudioInput>> {
        let at = cursor.position_in(bounds);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.zoom = m.command() || m.control();
                state.free = m.alt();
                state.shift = m.shift();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = at.filter(|p| p.x <= timeline::right(bounds.width))?;
                state.pressed = true;
                state.dragged = false;
                Some(Action::publish(AudioInput::Press { at }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                let click = state.free && !state.dragged && cursor.position_in(bounds).is_some_and(|p| self.on_audio(p.x));
                Some(Action::publish(if click { AudioInput::AltClick } else { AudioInput::Release }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                state.dragged = true;
                let p = cursor.position()?;
                Some(Action::publish(AudioInput::Drag { at: Point::new(p.x - bounds.x, p.y - bounds.y), free: state.free }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let over = at.is_some_and(|p| self.on_region(p.x));
                (over != state.over).then(|| {
                    state.over = over;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                // Alt over the audio: its timing, not the view (see `app::timing`).
                if state.free && !state.zoom && self.on_audio(at.x) {
                    let pixels = matches!(delta, mouse::ScrollDelta::Pixels { .. });
                    return Some(Action::publish(AudioInput::TimingWheel { dx, dy, pixels, grid: state.shift }).and_capture());
                }
                Some(Action::publish(AudioInput::Wheel { at, dx, dy, zoom: state.zoom, lines: matches!(delta, mouse::ScrollDelta::Lines { .. }) }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, _state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let key = self.key(size);
        let wave = match self.caches {
            Some(c) => c.wave.draw(renderer, size, key, |f| self.draw_wave(f, size)),
            None => {
                let mut f = Frame::new(renderer, size);
                self.draw_wave(&mut f, size);
                f.into_geometry()
            }
        };
        // The playhead moves over this pass's waveform: no other mark of what sounds is needed.
        let mut live = Frame::new(renderer, size);
        if !self.collapsed {
            for &at in &self.flags {
                timeline::loop_flag(&mut live, &self.time, at, (0.0, size.height), size.width, self.color);
            }
        }
        crate::ui::region::dim(&mut live, &self.time, (0.0, size.height), size.width);
        timeline::playhead(&mut live, &self.time, Head { marker: false, ..self.head }, (0.0, size.height), size.width);
        vec![wave, live.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, _bounds: Rectangle, _cursor: mouse::Cursor) -> mouse::Interaction {
        match (state.pressed, state.over) {
            (true, true) => mouse::Interaction::Grabbing,
            (false, true) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}

/// How a one-shot's waveform ends at the arrangement's edge (an x).
#[derive(Clone, Copy)]
enum End {
    /// It does not reach it.
    Open,
    /// Cut there (it starts again with the next wrap); dimmer past it.
    Cut(f32),
    /// Fading out into it (it keeps playing across the wrap).
    Fade(f32),
}

/// Points over which a one-shot that keeps playing fades out before the arrangement's edge.
const FADE: f32 = 28.0;

/// The continuation mark at the arrangement's edge `x`: a small chevron (two: it repeats).
fn continuation(f: &mut Frame, x: f32, mid: f32, repeat: bool, color: Color) {
    let s = Stroke::default().with_width(1.0).with_color(color);
    let n = if repeat { 2 } else { 1 };
    for k in 0..n {
        let cx = x + 4.0 + 5.0 * k as f32;
        f.stroke(&Path::new(|b| {
            b.move_to(Point::new(cx, mid - 4.0));
            b.line_to(Point::new(cx + 3.5, mid));
            b.line_to(Point::new(cx, mid + 4.0));
        }), s);
    }
}

/// A stacked channel's scale: louder than full scale never, a quiet one up to four times.
fn channel_gain(stack: &SourceAudio, ch: usize) -> f32 {
    let (Some(p), Some(samples)) = (stack.peaks.get(ch), stack.channel(ch)) else { return 1.0 };
    let (lo, hi) = p.minmax(samples, 0, samples.len());
    let peak = lo.abs().max(hi.abs());
    if peak <= 1e-4 { 1.0 } else { (0.92 / peak).min(4.0) }
}

/// A lane's height.
pub fn height(collapsed: bool) -> f32 {
    if collapsed { FOLDED_H } else { LANE_H }
}

/// A lane's height with `n` stacked channels: from the third on, a little more each, at most
/// [`STACK_MAX_H`].
pub fn stacked_height(collapsed: bool, n: usize) -> f32 {
    if collapsed || n <= 2 { height(collapsed) } else { (LANE_H + (n - 2) as f32 * STACK_STEP_H).min(STACK_MAX_H) }
}

/// What each stacked channel past the second adds to a lane, and the tallest a lane grows.
const STACK_STEP_H: f32 = 16.0;
const STACK_MAX_H: f32 = 160.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::grid::Steps;
    use crate::model::viewport::Viewport;

    fn lane(pass: Option<Vec<(i64, i64, i64)>>, head: i64) -> AudioLane<'static> {
        AudioLane {
            audio: None,
            frames: 48_000,
            clips: vec![(0, 3840)],
            span: 3840,
            offset: 0,
            looped: false,
            locked: false,
            onsets: &[],
            color: theme::accent(),
            muted: false,
            time: Time { vp: Viewport::default(), steps: Steps::per_cycle(16), beat: 480, bar: 1920, total: 1920, region: None, looping: true },
            head: Head { ticks: head, playing: true, marker: false },
            collapsed: false,
            keep: Some(true),
            pass,
            caches: None,
            stack: None,
            quiet: Vec::new(),
            live: None,
            timing: None,
            marks: crate::model::timing::Marks::All,
            flags: Vec::new(),
        }
    }

    #[test]
    fn the_waveform_is_drawn_again_when_the_pass_changes_only() {
        let size = Size::new(800.0, LANE_H);
        let first = Some(vec![(0, 1920, 0)]);
        let second = Some(vec![(0, 1920, 1920)]);
        assert_eq!(lane(first.clone(), 0).key(size), lane(first.clone(), 1500).key(size), "the playhead moving: the same layer");
        assert_ne!(lane(first.clone(), 0).key(size), lane(second.clone(), 0).key(size), "the next pass: drawn again");
        assert_eq!(lane(second.clone(), 10).key(size), lane(second, 900).key(size));
        assert_ne!(lane(first, 0).key(size), lane(None, 0).key(size), "stopped: the first pass as laid out");
    }
}
