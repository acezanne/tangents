//! A thin vertical fader, in the shuffle slider's style: a hairline track, the value lit along it
//! from its zero, a small round thumb. It works in normalised 0..1 travel (the app maps that
//! through the parameter or the dB taper) and speaks the knob's language (`KnobInput`): drag up
//! or down anywhere on it (shift: ten times finer), the wheel steps, a double-click resets, and
//! a click on its label shows the parameter in the automation lane (where that applies).
//!
//! A mixer fader also carries its channel's meter in the track itself ("disco ink" kept to the
//! data): the level lights the track in the channel's colour, a short tick holds the peak and
//! sinks, a new hit flashes the lit part brighter for a moment. Nothing extra while silent.
//!
//! The main output's fader is the traditional kind instead: two segmented LED columns, left and
//! right, green in the body, orange towards the top, red at 0 dBFS and over, each holding its peak
//! on a segment for a moment, centred in the strip, and no track of its own: the cap rides on the
//! columns. At rest the cap is glass (a faint light body, a thin light edge, a level line across),
//! the lit segments readable through it; while dragged it is only a thin outline. The columns and
//! the cap share one scale (the dB taper): the cap at 0 dB sits where the red begins.

use crate::model::mix::Meter;
use crate::ui::knob::{FINE, KnobInput};
use crate::ui::piano_roll::label;
use crate::ui::theme::{self, ink};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};
use std::time::{Duration, Instant};

/// Points of drag for the whole travel (shift: ten times as many).
pub const DRAG_RANGE_PX: f32 = 160.0;
/// Room under the track for the label.
pub const LABEL_H: f32 = 16.0;
/// Room above the track for a readout.
const TOP_H: f32 = 12.0;
/// Space above and below the track (the thumb's radius and a little); lying down, left and
/// right of it.
pub const PAD: f32 = 8.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

/// New travel after a drag of `dy` points (down positive).
pub fn dragged(n: f32, dy: f32, fine: bool) -> f32 {
    (n - dy / (DRAG_RANGE_PX * if fine { FINE } else { 1.0 })).clamp(0.0, 1.0)
}

#[derive(Clone, Debug)]
pub struct Fader {
    /// Travel 0..1, and where the lit part starts (the zero of a bipolar range).
    pub value: f32,
    pub origin: f32,
    /// Under the track (none: no label row), and what it says while hovered or dragged.
    pub label: Option<String>,
    pub readout: String,
    /// The lit part's colour (the channel's, or the accent).
    pub color: Color,
    pub meter: Option<Meter>,
    /// Small ticks beside the track (0 dB on a volume fader).
    pub marks: Vec<f32>,
    pub automated: bool,
    pub in_lane: bool,
    /// The label stands for something chosen (a selected pad).
    pub chosen: bool,
    /// Drawn receded (a muted channel or pad).
    pub dim: bool,
    /// No label: the readout shows above the track while hovered or dragged (room kept for it).
    pub top_readout: bool,
    /// A mixer strip's: a heavier track and a cap-shaped thumb (the parameter faders share the
    /// cap, a size smaller).
    pub sturdy: bool,
    /// Lying down: the track runs left to right (drag right or up to raise it), the level and
    /// its peak along it; no label or readout (the caller shows the value beside it).
    pub horizontal: bool,
    /// The main output's: its left and right meters as segmented LED columns beside the track
    /// (`meter` is then not drawn).
    pub stereo: Option<[Meter; 2]>,
    /// While the value shown is driven (rows, a loop being tried, a controller): where its own
    /// setting is (travel), drawn as a quiet tick on the track, the thumb ringed in the accent.
    pub set_mark: Option<f32>,
    /// Lying down only: as wide as its place (`width` is then not used).
    pub fill: bool,
    pub width: f32,
    pub height: f32,
    /// Between the track's foot and the label's room (default [`PAD`]; a pad row's side slider
    /// sets its label on the pads' readout line, see `pads::slider`).
    pub label_gap: f32,
}

impl Fader {
    pub fn new(value: f32, readout: String) -> Fader {
        Fader {
            value,
            origin: 0.0,
            label: None,
            readout,
            color: theme::accent(),
            meter: None,
            marks: Vec::new(),
            automated: false,
            in_lane: false,
            chosen: false,
            dim: false,
            top_readout: false,
            sturdy: false,
            horizontal: false,
            stereo: None,
            set_mark: None,
            fill: false,
            width: 44.0,
            height: 96.0,
            label_gap: PAD,
        }
    }

    /// The track's top and foot, down from the fader's top.
    pub fn track(&self) -> (f32, f32) {
        let bottom = self.height - if self.label.is_some() { self.label_gap + LABEL_H } else { PAD };
        let top = PAD + if self.top_readout { TOP_H } else { 0.0 };
        (top, bottom.max(top + 1.0))
    }

    /// Under the track's foot, the room before the label (none: before the fader's foot).
    fn below(&self) -> f32 {
        if self.label.is_some() { self.label_gap } else { PAD }
    }

    /// The label's middle, down from the fader's top.
    pub fn label_mid(&self) -> f32 {
        self.track().1 + self.below() + LABEL_H / 2.0 - 1.0
    }
}

#[derive(Default)]
pub struct State {
    pressed: bool,
    hovered: bool,
    last_y: f32,
    last_x: f32,
    last_press: Option<Instant>,
    shift: bool,
}

/// The fader as an element of size `width` × `height`, its input mapped by `on`.
pub fn view<'a, M: 'a>(f: Fader, on: impl Fn(KnobInput) -> M + 'a) -> Element<'a, M> {
    let (w, h) = (if f.fill { iced::Length::Fill } else { iced::Length::Fixed(f.width) }, f.height);
    let e: Element<'a, KnobInput> = canvas::Canvas::new(f).width(w).height(h).into();
    e.map(on)
}

impl canvas::Program<KnobInput> for Fader {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<KnobInput>> {
        let publish = |input| Some(Action::publish(input).and_capture());
        let (_, bottom) = self.track();
        let body = Rectangle { height: bottom + self.below(), ..bounds };
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                None
            }
            // A right click: its menu (automation), where it is.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds) => {
                let at = cursor.position()?;
                publish(KnobInput::Context(crate::ui::knob::Spot { at, bounds }))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.label.is_some()
                    && cursor.is_over(Rectangle { y: bounds.y + bottom + self.below(), height: bounds.height - bottom - self.below(), ..bounds }) =>
            {
                publish(KnobInput::Lane)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if cursor.is_over(body) => {
                let now = Instant::now();
                if state.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    state.last_press = None;
                    return publish(KnobInput::Reset);
                }
                state.last_press = Some(now);
                state.pressed = true;
                state.last_y = cursor.position().map_or(0.0, |p| p.y);
                state.last_x = cursor.position().map_or(0.0, |p| p.x);
                publish(KnobInput::Begin)
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.pressed => {
                // Lying down, right is up (and the travel is the track's length, not the drag
                // range's); either way up raises it.
                let dy = if self.horizontal {
                    (position.y - state.last_y) - (position.x - state.last_x) * DRAG_RANGE_PX / (bounds.width - 2.0 * PAD).max(1.0)
                } else {
                    position.y - state.last_y
                };
                state.last_y = position.y;
                state.last_x = position.x;
                if dy == 0.0 {
                    return None;
                }
                publish(KnobInput::Drag { dy, fine: state.shift })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                publish(KnobInput::End)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let hovered = cursor.is_over(bounds);
                (hovered != state.hovered).then(|| {
                    state.hovered = hovered;
                    Action::request_redraw()
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(body) => {
                let d = match *delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 16.0,
                };
                if d.abs() < 0.2 {
                    return Some(Action::capture());
                }
                publish(KnobInput::Step { dir: if d > 0.0 { 1 } else { -1 }, fine: state.shift })
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let hot = state.hovered || state.pressed;
        if self.horizontal {
            self.draw_lying(&mut f, bounds.width, hot, state.pressed);
            return vec![f.into_geometry()];
        }
        let (top, bottom) = self.track();
        if let Some(lr) = &self.stereo {
            self.draw_main(&mut f, lr, (top, bottom), state.hovered, state.pressed);
            return vec![f.into_geometry()];
        }
        let x = (self.width / 2.0).round() + 0.5;
        let y_of = |n: f32| bottom - n.clamp(0.0, 1.0) * (bottom - top);
        let line = |w: f32, c: Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) };
        let fade = |c: Color, a: f32| theme::fade(c, if self.dim { a * 0.45 } else { a });
        let track_w = if self.sturdy { 3.0 } else { 2.0 };
        f.stroke(&Path::line(Point::new(x, top), Point::new(x, bottom)), line(track_w, ink(if hot { 46 } else { 30 })));
        for m in &self.marks {
            let y = y_of(*m).round() + 0.5;
            f.stroke(&Path::line(Point::new(x - 6.0, y), Point::new(x - 3.5, y)), line(1.0, ink(70)));
        }
        let (y0, y1) = (y_of(self.origin), y_of(self.value));
        if (y0 - y1).abs() > 0.5 {
            f.stroke(&Path::line(Point::new(x, y0), Point::new(x, y1)), line(track_w, fade(self.color, 0.55)));
        }
        if let Some(m) = &self.meter
            && m.live()
        {
            // The level lights the track in the channel's colour; a hit flashes it brighter.
            let ym = y_of(m.level);
            if m.level > 0.0 {
                let glow = fade(self.color, 0.14 + 0.2 * m.flash);
                f.stroke(&Path::line(Point::new(x, bottom), Point::new(x, ym)), line(track_w + 4.0, glow));
                let core = Color { a: 1.0, ..theme::flash(self.color, 0.45 * m.flash) };
                f.stroke(&Path::line(Point::new(x, bottom), Point::new(x, ym)), line(track_w + 0.5, fade(core, 0.95)));
            }
            if m.peak > 0.0 {
                let yp = y_of(m.peak).round() + 0.5;
                f.stroke(&Path::line(Point::new(x + 3.0, yp), Point::new(x + 7.0, yp)), line(1.0, fade(self.color, 0.9)));
            }
        }
        // The thumb: a small cap, wider than tall, with a hairline across its middle.
        let (cw, ch) = if self.sturdy { ((self.width - 10.0).clamp(12.0, 18.0), 9.0) } else { (14.0, 8.0) };
        let (cw, ch) = if state.pressed { (cw + 2.0, ch + 1.0) } else { (cw, ch) };
        let cap = |pad: f32| {
            Path::rounded_rectangle(
                Point::new(x - cw / 2.0 - pad, y1 - ch / 2.0 - pad),
                iced::Size::new(cw + 2.0 * pad, ch + 2.0 * pad),
                (ch / 2.0 + pad).into(),
            )
        };
        let mid = y1.round() + 0.5;
        let across = Path::line(Point::new(x - cw / 2.0 + 3.0, mid), Point::new(x + cw / 2.0 - 3.0, mid));
        if theme::is_dark() {
            f.fill(&cap(1.5), theme::background());
            f.fill(&cap(0.0), if hot { theme::text() } else { fade(theme::text(), 0.85) });
            f.stroke(&across, line(1.0, theme::fade(theme::background(), 0.55)));
        } else {
            light_cap(&mut f, &cap(0.0), hot);
            f.stroke(&across, line(1.0, ink(if hot { 200 } else { 150 })));
        }
        if self.automated {
            f.fill(&Path::circle(Point::new(x + 7.0, top + 1.0), 2.0), theme::accent());
        }
        if self.top_readout && hot {
            label(&mut f, &self.readout, Point::new(self.width / 2.0, TOP_H / 2.0 + 1.0), theme::CAPTION - 1.0, theme::text(), Alignment::Center);
        }
        if let Some(text) = &self.label {
            let color = if hot {
                theme::text()
            } else if self.in_lane || self.chosen {
                theme::accent()
            } else if self.dim {
                theme::text_faint()
            } else {
                theme::text_dim()
            };
            let shown = if hot { self.readout.as_str() } else { text.as_str() };
            label(&mut f, shown, Point::new(self.width / 2.0, self.label_mid()), theme::CAPTION, color, Alignment::Center);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if self.horizontal {
            return if state.pressed || cursor.is_over(bounds) { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::default() };
        }
        if state.pressed {
            return mouse::Interaction::ResizingVertically;
        }
        let (_, bottom) = self.track();
        match cursor.position_in(bounds) {
            Some(p) if p.y > bottom + self.below() && self.label.is_some() => mouse::Interaction::Pointer,
            Some(_) => mouse::Interaction::ResizingVertically,
            None => mouse::Interaction::default(),
        }
    }
}

impl Fader {
    /// The lying-down fader: the track across the middle, the value lit from its origin, the
    /// level glowing along it with its peak tick, the thumb a small upright cap.
    fn draw_lying(&self, f: &mut Frame, width: f32, hot: bool, pressed: bool) {
        let (left, right) = (PAD, (width - PAD).max(PAD + 1.0));
        let y = (self.height / 2.0).round() + 0.5;
        let x_of = |n: f32| left + n.clamp(0.0, 1.0) * (right - left);
        let line = |w: f32, c: Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) };
        f.stroke(&Path::line(Point::new(left, y), Point::new(right, y)), line(2.0, ink(if hot { 46 } else { 30 })));
        let (x0, x1) = (x_of(self.origin), x_of(self.value));
        if (x0 - x1).abs() > 0.5 {
            f.stroke(&Path::line(Point::new(x0, y), Point::new(x1, y)), line(2.0, theme::fade(self.color, 0.55)));
        }
        if let Some(m) = &self.meter
            && m.live()
        {
            if m.level > 0.0 {
                let xm = x_of(m.level);
                f.stroke(&Path::line(Point::new(left, y), Point::new(xm, y)), line(6.0, theme::fade(self.color, 0.14 + 0.2 * m.flash)));
                let core = Color { a: 1.0, ..theme::flash(self.color, 0.45 * m.flash) };
                f.stroke(&Path::line(Point::new(left, y), Point::new(xm, y)), line(2.5, theme::fade(core, 0.95)));
            }
            if m.peak > 0.0 {
                let xp = x_of(m.peak).round() + 0.5;
                f.stroke(&Path::line(Point::new(xp, y + 3.0), Point::new(xp, y + 7.0)), line(1.0, theme::fade(self.color, 0.9)));
            }
        }
        // Driven: its own setting, a quiet tick across the track.
        if let Some(m) = self.set_mark {
            let xm = x_of(m).round() + 0.5;
            f.stroke(&Path::line(Point::new(xm, y - 4.0), Point::new(xm, y + 4.0)), line(1.0, theme::text_faint()));
        }
        let (cw, ch) = if pressed { (9.0, 16.0) } else { (8.0, 14.0) };
        let cap = |pad: f32| {
            Path::rounded_rectangle(
                Point::new(x1 - cw / 2.0 - pad, y - ch / 2.0 - pad),
                iced::Size::new(cw + 2.0 * pad, ch + 2.0 * pad),
                (cw / 2.0 + pad).into(),
            )
        };
        if theme::is_dark() {
            f.fill(&cap(1.5), theme::background());
            f.fill(&cap(0.0), if hot { theme::text() } else { theme::fade(theme::text(), 0.85) });
        } else {
            light_cap(f, &cap(0.0), hot);
        }
        // Driven: the thumb ringed in the accent (the value it shows is the rows').
        if self.set_mark.is_some() {
            f.stroke(&cap(2.0), Stroke::default().with_width(1.2).with_color(theme::accent()));
        }
    }
}

/// A fader's cap on paper: a light body lifted by a soft shadow, a fine ink edge (in place of
/// dark mode's solid light cap, which reads as a heavy blot on a light ground).
fn light_cap(f: &mut Frame, cap: &Path, hot: bool) {
    f.fill(cap, theme::popover_fill());
    f.stroke(cap, Stroke::default().with_width(if hot { 1.4 } else { 1.0 }).with_color(ink(if hot { 230 } else { 170 })));
}

/// A meter segment's height and the gap above it; a column's width and the gap between the two.
const SEG_H: f32 = 2.0;
const SEG_GAP: f32 = 1.0;
const COLUMN_W: f32 = 3.0;
const COLUMN_GAP: f32 = 2.0;
/// The meter's colours: calm versions of a desk's green, orange and red.
pub const METER_GREEN: Color = Color::from_rgb(0.49, 0.85, 0.66);
pub const METER_ORANGE: Color = Color::from_rgb(0.96, 0.74, 0.45);
pub const METER_RED: Color = Color::from_rgb(1.0, 0.45, 0.48);
/// Where the orange starts and the red (dBFS).
pub const ORANGE_DB: f32 = -9.0;
pub const RED_DB: f32 = 0.0;

/// A segment's colour for a level of `db` dBFS.
pub fn segment_color(db: f32) -> Color {
    if db >= RED_DB {
        METER_RED
    } else if db >= ORANGE_DB {
        METER_ORANGE
    } else {
        METER_GREEN
    }
}

/// How many segments fit a column from `top` to `bottom`, and which are lit for travel `level`
/// (0..1): the bottom `lit` of them.
pub fn segments(top: f32, bottom: f32, level: f32) -> (usize, usize) {
    let n = ((bottom - top + SEG_GAP) / (SEG_H + SEG_GAP)).floor().max(0.0) as usize;
    let lit = (level.clamp(0.0, 1.0) * n as f32).round() as usize;
    (n, lit.min(n))
}

/// The axis of a stereo fader in a strip this wide: its middle (the columns and the cap are
/// centred on it, and so are the words above the strip).
pub fn stereo_axis(width: f32) -> f32 {
    width / 2.0
}

/// A stereo fader's meter columns in a strip this wide, centred on its axis: the left column's
/// x, a column's width and the gap between the two. As wide as the strip allows, within reason.
pub fn stereo_columns(width: f32) -> (f32, f32, f32) {
    let w = ((width - 12.0) / 3.0).floor().clamp(COLUMN_W, 6.0);
    let gap = if w >= 6.0 { 3.0 } else { COLUMN_GAP };
    let left = (stereo_axis(width) - (2.0 * w + gap) / 2.0).round();
    (left, w, gap)
}

/// A stereo fader's cap in a strip this wide: (width, height), a little wider than the columns
/// it rides on, inside the strip.
pub fn stereo_cap(width: f32) -> (f32, f32) {
    let (_, w, gap) = stereo_columns(width);
    ((2.0 * w + gap + 6.0).min(width - 2.0), 9.0)
}

impl Fader {
    /// The main output's fader: the columns, the 0 dB mark beside them, the glass cap on them.
    fn draw_main(&self, f: &mut Frame, lr: &[Meter; 2], (top, bottom): (f32, f32), hovered: bool, pressed: bool) {
        self.draw_segments(f, lr, top, bottom);
        let (left, w, gap) = stereo_columns(self.width);
        let y_of = |n: f32| bottom - n.clamp(0.0, 1.0) * (bottom - top);
        let line = |w: f32, c: Color| Stroke { line_cap: LineCap::Round, ..Stroke::default().with_width(w).with_color(c) };
        for m in &self.marks {
            let y = y_of(*m).round() + 0.5;
            f.stroke(&Path::line(Point::new(left - 4.5, y), Point::new(left - 2.0, y)), line(1.0, ink(70)));
        }
        let x = left + (2.0 * w + gap) / 2.0;
        let y = y_of(self.value);
        let (cw, ch) = stereo_cap(self.width);
        let cap = Path::rounded_rectangle(Point::new(x - cw / 2.0 + 0.5, y - ch / 2.0 + 0.5), iced::Size::new(cw - 1.0, ch - 1.0), 2.5.into());
        let dim = if self.dim { 0.6 } else { 1.0 };
        if pressed {
            // Out of the way while it moves: an outline only.
            f.stroke(&cap, Stroke::default().with_width(1.0).with_color(ink((200.0 * dim) as u8)));
        } else {
            // Glass: a faint light body, a thin light edge, the level line across.
            f.fill(&cap, theme::fade(theme::text(), if hovered { 0.16 } else { 0.11 } * dim));
            f.stroke(&cap, Stroke::default().with_width(1.0).with_color(theme::fade(theme::text(), if hovered { 0.8 } else { 0.58 } * dim)));
            let mid = y.round() + 0.5;
            f.stroke(
                &Path::line(Point::new(x - cw / 2.0 + 3.0, mid), Point::new(x + cw / 2.0 - 3.0, mid)),
                line(1.0, theme::fade(theme::text(), 0.7 * dim)),
            );
        }
        if self.automated {
            f.fill(&Path::circle(Point::new(left + 2.0 * w + gap + 3.0, top + 1.0), 2.0), theme::accent());
        }
        if self.top_readout && (hovered || pressed) {
            label(f, &self.readout, Point::new(stereo_axis(self.width), TOP_H / 2.0 + 1.0), theme::CAPTION - 1.0, theme::text(), Alignment::Center);
        }
    }

    /// The two segmented columns.
    fn draw_segments(&self, f: &mut Frame, lr: &[Meter; 2], top: f32, bottom: f32) {
        let pitch = SEG_H + SEG_GAP;
        let (x0, w, gap) = stereo_columns(self.width);
        for (c, m) in lr.iter().enumerate() {
            let left = x0 + c as f32 * (w + gap);
            let (n, lit) = segments(top, bottom, m.level);
            let peak = if m.peak > 0.0 { segments(top, bottom, m.peak).1 } else { 0 };
            for k in 0..n {
                let y = bottom - (k + 1) as f32 * pitch + SEG_GAP;
                let db = crate::model::mix::pos_to_db((k as f32 + 0.5) / n.max(1) as f32);
                let on = k < lit || (peak > 0 && k + 1 == peak);
                let color = if on { theme::track_ink(segment_color(db)) } else { ink(16) };
                let color = if self.dim && on { theme::fade(color, 0.5) } else { color };
                f.fill_rectangle(Point::new(left, y), iced::Size::new(w, SEG_H), color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DRAG_RANGE_PX, METER_GREEN, METER_ORANGE, METER_RED, dragged, segment_color, segments, stereo_axis, stereo_cap, stereo_columns};

    #[test]
    fn the_main_columns_and_cap_are_centred_and_fit_at_any_strip_width() {
        // The main strip is 44 points beside full strips, 26 beside the narrowest.
        for width in [44.0f32, 26.0, 30.0, 37.0] {
            let (left, w, gap) = stereo_columns(width);
            let right = left + 2.0 * w + gap;
            let (cw, _) = stereo_cap(width);
            assert!(((left + right) / 2.0 - stereo_axis(width)).abs() <= 0.5, "{width}: columns centred");
            assert!(left >= 6.0 && right <= width - 2.0, "{width}: inside, room for the 0 dB mark");
            assert!(cw > right - left && cw <= width - 2.0, "{width}: the cap covers the columns, inside the strip");
        }
        assert_eq!(stereo_columns(44.0), (15.0, 6.0, 3.0));
        assert_eq!(stereo_axis(44.0), 22.0, "the words above are centred on the strip");
    }
    use crate::model::mix::db_to_pos;

    #[test]
    fn the_main_meter_lights_green_then_orange_then_red_from_the_bottom() {
        assert_eq!(
            (segment_color(-30.0), segment_color(-6.0), segment_color(0.0), segment_color(4.0)),
            (METER_GREEN, METER_ORANGE, METER_RED, METER_RED)
        );
        let (n, lit) = segments(8.0, 104.0, 0.0);
        assert_eq!((n, lit), (32, 0), "3 points a segment");
        assert_eq!(segments(8.0, 104.0, 1.0).1, 32);
        assert_eq!(segments(8.0, 104.0, db_to_pos(0.0)).1, 27, "0 dBFS lights five sixths");
    }

    #[test]
    fn dragging_up_raises_it_and_shift_is_finer() {
        assert!(dragged(0.5, -10.0, false) > 0.5);
        assert!(dragged(0.5, 10.0, false) < 0.5);
        assert!(dragged(0.5, -10.0, true) - 0.5 < (dragged(0.5, -10.0, false) - 0.5) / 5.0);
        assert_eq!(dragged(0.0, -DRAG_RANGE_PX, false), 1.0, "the whole travel in one sweep");
        assert_eq!(dragged(0.2, 1000.0, false), 0.0);
    }
}
