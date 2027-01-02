//! The piano roll canvas: a bar ruler on top, a piano-key gutter with note names on the left,
//! scale-aware pitch lanes, the shared time grid, the notes (in the active instrument's colour;
//! the notes its canvas shapes render shown as dim read-only ghosts), the playhead, and the bar
//! buttons right of the grid ("+4", "+1", "×2", "/2", "−1", "−4" under "bars", see
//! `model::bars`; in a column, or two by two where the editor is short).
//!
//! The canvas only draws and reports the pointer ([`RollInput`]); what a press or drag does is
//! decided by the app (`app::roll`), so it can be tested without a window. Hover is the canvas's
//! own state. Three cached layers (lanes and lines, notes, gutter and ruler) are redrawn only when
//! what they show changes; the rest is cheap and drawn every frame.

use crate::model::bars::BarStep;
use crate::model::notes::{self, NoteKey, PITCH_MAX, PITCH_MIN, RULER_H, RollView, Zone};
use crate::model::viewport::{GUTTER, TAIL};
use crate::state::Tool;
use crate::ui::margin;
use crate::ui::theme::{self, fade, ink};
use crate::ui::region;
use crate::ui::timeline::{self, Head, Time, hair_h, hline, rounded, vline};
use iced::alignment::Vertical;
use iced::keyboard;
use iced::widget::canvas::{self, Action, Cache, Event, Frame, Geometry, Path, Stroke, Text};
use iced::widget::text::Alignment;
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// The bar buttons' size and spacing, and the height of the "bars" label's line above them; the
/// least gap in one column (else two by two); the two columns' centres either side of the
/// tail's middle.
const BAR_D: f32 = 28.0;
const BAR_GAP: f32 = 8.0;
const BAR_LABEL: f32 = 22.0;
const COLUMN_GAP: f32 = 4.0;
const PAIR_DX: f32 = 15.0;
const BLACK: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];

/// What the pointer did; positions are canvas-local.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RollInput {
    /// Notes or hits dragged from another editor: the pointer over this one (none: it left),
    /// in its coordinates and the window's; let go on it (`copy`: alt or shift held).
    CarryOver {
        at: Option<Point>,
        window: Point,
    },
    CarryDrop {
        at: Point,
        copy: bool,
    },
    Press {
        at: Point,
        shift: bool,
    },
    Drag {
        at: Point,
        shift: bool,
    },
    Release {
        at: Point,
    },
    /// A drag that began in the ruler, now at `x` (`free`: alt held, off the grid).
    Header {
        x: f32,
        free: bool,
    },
    /// Wheel or trackpad: `zoom` with cmd/ctrl held; `dx`/`dy` in pixels.
    Wheel {
        at: Point,
        dx: f32,
        dy: f32,
        zoom: bool,
        /// Whole lines (a mouse's notches), not a trackpad's pixels.
        lines: bool,
    },
    /// One of the bar buttons right of the grid.
    Bars(BarStep),
    /// Autorepeat's toggle under them (see `app::autorepeat`).
    AutoRepeat,
    /// The canvas has a new size.
    Resized(Size),
    /// A piano roll instrument's lane: one of the small controls left of its keys.
    Control(LaneControl),
    /// A lane: alt held on a note, its velocity to drag up or down (the drags follow as usual).
    VelocityPress {
        at: Point,
    },
    /// A left press it did not take, with the select tool on (see `ui::margin`): where, clamped
    /// to the grid, and how far from it.
    Outside {
        at: Point,
        dist: f32,
        shift: bool,
    },
    /// A marquee from `at` (a press in the margin it was nearest to).
    Marquee {
        at: Point,
        shift: bool,
    },
    /// The note under the pointer changed (for its tooltip).
    Hover(Option<NoteKey>),
    /// A lane: the wheel with alt held, rows taller or shorter.
    RowsWheel {
        at: Point,
        dy: f32,
    },
    /// Alt + scroll over a note (see `app::timing`): as `Wheel`'s deltas; `pixels` a
    /// trackpad's; `grid`: shift held too (a move by grid steps).
    TimingWheel {
        note: NoteKey,
        dx: f32,
        dy: f32,
        pixels: bool,
        grid: bool,
    },
    /// An alt press on a note (two soon: a double-click, its offset cleared).
    AltPress {
        note: NoteKey,
    },
}

/// The small controls left of a lane's keys, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaneControl {
    ZoomIn,
    ZoomOut,
    OctaveUp,
    OctaveDown,
    /// The rows fit the notes (or the key's default octave without notes).
    Fit,
}

impl LaneControl {
    fn tip(self) -> &'static str {
        match self {
            LaneControl::ZoomIn => "taller rows",
            LaneControl::ZoomOut => "shorter rows",
            LaneControl::OctaveUp => "an octave up",
            LaneControl::OctaveDown => "an octave down",
            LaneControl::Fit => "fit to the notes",
        }
    }
}

/// A lane's controls: their strip's width (the keys take the rest of the gutter).
pub const STRIP_W: f32 = GUTTER / 2.0;
/// A control's button: its height and width, the room between two of a pair and between
/// groups (zoom in/out, octave up/down, fit), roomy and compact. The column stands on the
/// track headers' fold chevrons' axis ([`CONTROLS_X`]), so it is as wide as still ends on the
/// strip's edge.
pub const BUTTON_H: f32 = 16.0;
pub const BUTTON_W: f32 = 2.0 * (STRIP_W - CONTROLS_X);
/// The controls' centre line, from the lane's left: the track headers' fold chevron's.
pub const CONTROLS_X: f32 = theme::CHEVRON_X;
const PAIR_GAP: f32 = 2.0;
const GROUP_GAP: f32 = 7.0;
const GROUP_GAP_TIGHT: f32 = 3.0;
/// The margin kept above and below the column.
const EDGE: f32 = 3.0;

/// What a control's place holds: a control, or "more" (the controls folded away).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Control(LaneControl),
    More,
}

/// The controls laid out in a lane `h` tall: one column on the chevrons' axis ([`CONTROLS_X`]), the pairs
/// together and the groups apart, centred top to bottom. Where they do not all fit (the lane
/// at its least), the zoom pair and fit fold into "more" (the octave pair stays out: the most
/// used), which opens them beside it (see [`popout`]). Each slot's box, top to bottom, and the
/// controls folded.
pub fn control_layout(h: f32) -> (Vec<(Slot, Rectangle)>, Vec<LaneControl>) {
    use LaneControl::*;
    let full = |gap: f32| 5.0 * BUTTON_H + 2.0 * PAIR_GAP + 2.0 * gap;
    let (groups, folded): (Vec<Vec<Slot>>, Vec<LaneControl>) = if h >= full(GROUP_GAP_TIGHT) + 2.0 * EDGE {
        (vec![vec![Slot::Control(ZoomIn), Slot::Control(ZoomOut)], vec![Slot::Control(OctaveUp), Slot::Control(OctaveDown)], vec![Slot::Control(Fit)]], Vec::new())
    } else {
        (vec![vec![Slot::Control(OctaveUp), Slot::Control(OctaveDown)], vec![Slot::More]], vec![ZoomIn, ZoomOut, Fit])
    };
    let gap = if h >= full(GROUP_GAP) + 2.0 * EDGE { GROUP_GAP } else { GROUP_GAP_TIGHT };
    let n: usize = groups.iter().map(Vec::len).sum();
    let total = n as f32 * BUTTON_H + groups.iter().map(|g| g.len().saturating_sub(1) as f32 * PAIR_GAP).sum::<f32>() + (groups.len() - 1) as f32 * gap;
    let mut y = ((h - total) / 2.0).max(EDGE).round();
    let x = CONTROLS_X - BUTTON_W / 2.0;
    let mut out = Vec::with_capacity(n);
    for (gi, g) in groups.iter().enumerate() {
        if gi > 0 {
            y += gap;
        }
        for (k, slot) in g.iter().enumerate() {
            if k > 0 {
                y += PAIR_GAP;
            }
            out.push((*slot, Rectangle::new(Point::new(x, y), Size::new(BUTTON_W, BUTTON_H))));
            y += BUTTON_H;
        }
    }
    (out, folded)
}

/// The folded controls opened beside "more" (over the keys), in their order, kept inside the
/// lane.
pub fn popout(more: Rectangle, folded: &[LaneControl], h: f32) -> Vec<(LaneControl, Rectangle)> {
    let n = folded.len() as f32;
    let total = n * BUTTON_H + (n - 1.0).max(0.0) * PAIR_GAP;
    let y0 = (more.y + more.height / 2.0 - total / 2.0).clamp(EDGE, (h - total - EDGE).max(EDGE)).round();
    let x = STRIP_W + 2.0;
    folded.iter().enumerate().map(|(i, c)| (*c, Rectangle::new(Point::new(x, y0 + i as f32 * (BUTTON_H + PAIR_GAP)), Size::new(BUTTON_W, BUTTON_H)))).collect()
}

/// What is at `p` in a lane `h` tall (`open`: "more" opened): a control (in the column or the
/// opened ones), "more", or nothing.
pub fn slot_at(p: Point, h: f32, open: bool) -> Option<Slot> {
    let (slots, folded) = control_layout(h);
    if open
        && let Some((_, more)) = slots.iter().find(|s| s.0 == Slot::More)
        && let Some((c, _)) = popout(*more, &folded, h).into_iter().find(|(_, r)| r.contains(p))
    {
        return Some(Slot::Control(c));
    }
    if p.x >= STRIP_W || p.x < 0.0 {
        return None;
    }
    // The whole strip's width answers for a button, and the gaps of a pair.
    slots.into_iter().find(|(_, r)| p.y >= r.y - PAIR_GAP / 2.0 && p.y < r.y + r.height + PAIR_GAP / 2.0).map(|(s, _)| s)
}

/// A cached layer and the fingerprint of what it shows.
#[derive(Default)]
pub struct Layer {
    cache: Cache,
    key: Cell<u64>,
}

impl Layer {
    pub fn draw(&self, renderer: &Renderer, size: Size, key: u64, f: impl FnOnce(&mut Frame)) -> Geometry {
        if self.rekey(key) {
            self.cache.clear();
        }
        self.cache.draw(renderer, size, f)
    }

    /// Takes `key` (with the theme's generation folded in, so a new palette redraws every
    /// layer); true if it differs from the one drawn last, and the cache must be cleared.
    fn rekey(&self, key: u64) -> bool {
        let key = key ^ theme::generation().wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let stale = self.key.get() != key;
        self.key.set(key);
        stale
    }
}

#[derive(Default)]
pub struct Caches {
    pub lanes: Layer,
    pub notes: Layer,
    pub chrome: Layer,
}

pub struct PianoRoll<'a> {
    pub notes: &'a [NoteKey],
    /// Notes rendered from canvas shapes: drawn faint, not editable here.
    pub ghosts: &'a [NoteKey],
    /// The notes a code pattern made, in the pass sounding now: dotted outlines, read only.
    pub generated: Vec<NoteKey>,
    /// Autorepeat's ghosts (see `app::autorepeat`).
    pub repeats: Vec<NoteKey>,
    /// The active instrument's colour.
    pub color: Color,
    pub selection: &'a [NoteKey],
    pub view: RollView,
    pub time: Time,
    pub bars: i64,
    /// Pitch classes in the scale, and the root.
    pub scale: [bool; 12],
    pub root: u8,
    pub head: Head,
    pub tool: Tool,
    pub marquee: Option<Rectangle>,
    /// The key being played from the gutter.
    pub sounding: Option<u8>,
    /// Notes drawn faded (the track is muted).
    pub muted: bool,
    /// The keyboard acts on the notes (else on the automation lane): selected notes get their
    /// white edge only then.
    pub focused: bool,
    /// Its own layers (None: drawn uncached; a layer is never shared by two rolls, see
    /// `RollsUi::caches`).
    pub caches: Option<&'a Caches>,
    /// The notes lit as they are heard (see `model::playing`).
    pub lit: Vec<(NoteKey, f32)>,
    /// A piano roll instrument's lane: no ruler and no bar buttons; half-wide keys with the
    /// lane's controls left of them; notes shown by velocity (brighter: louder).
    pub lane: bool,
    /// The notes' velocities, where they are not the default (a lane).
    pub velocities: &'a [(NoteKey, u8)],
    pub margin: crate::ui::margin::Margin,
    /// The notes (and ghosts) that sound away from where they are written (see `ui::timing`):
    /// note, offset (ms), manual; and which marks show.
    pub timing: Vec<(NoteKey, f32, bool)>,
    pub marks: crate::model::timing::Marks,
    /// Colour by note (the look's switch, see `ui::note_colour`): each note in its pitch class's
    /// colour, the one it sounds at; else every note in `color`.
    pub by_note: bool,
    /// What the notes sound at where that is not as written (snap to scale, the chord followed):
    /// by note, a note takes the colour of the pitch it sounds at. None: as written.
    pub sound: Option<crate::model::depth::Voiced>,
    /// The same for the ghosts (none where they are drawn where they sound already: a lane's).
    pub ghost_sound: Option<crate::model::depth::Voiced>,
    /// Where the part's loop begins anew in the arrangement, when it does not at the top
    /// (see `app::parts::loop_flags`): flagged in `color`.
    pub flags: Vec<i64>,
    /// Autorepeat's toggle under the bar buttons, and whether it is on (None: not shown).
    pub autorepeat: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Hover {
    #[default]
    None,
    Note(NoteKey, Zone),
    Key(u8),
    Ruler,
    Bar(BarStep),
    /// Autorepeat's toggle, under the bar buttons.
    Repeat,
    Control(LaneControl),
    More,
}

#[derive(Default)]
pub struct Pointer {
    /// A lane's "more" opened (its folded controls beside it).
    more: bool,
    pressed: bool,
    /// The press began in the ruler (see `app::loop_region`).
    ruler: bool,
    hover: Hover,
    shift: bool,
    /// cmd or ctrl held: the wheel zooms.
    zoom: bool,
    /// alt held (a lane: velocity drags, row zoom).
    alt: bool,
    size: Size,
    /// A carried drag's pointer is over this editor.
    carry_in: bool,
}

fn hash_of(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

/// The bar buttons (see `model::bars`): the "bars" label's centre and the buttons' centres,
/// just right of the visible grid, in the middle of an editor with a ruler. In one column top
/// to bottom where the editor has room for all six and one more step (autorepeat's toggle
/// under them); else two by two in three rows (+1 +4, ×2 /2, −1 −4), the tail just wide
/// enough. A short editor packs them closer.
pub fn tail_buttons(size: Size) -> (Point, [(BarStep, Point); 6]) {
    let x = timeline::right(size.width) + TAIL / 2.0;
    let room = size.height - RULER_H;
    let one_column = room >= BAR_LABEL + 7.0 * BAR_D + 6.0 * COLUMN_GAP + 8.0;
    let rows = if one_column { 6.0 } else { 3.0 };
    let gap = ((room - BAR_LABEL - rows * BAR_D - 8.0) / (rows - 1.0)).clamp(2.0, BAR_GAP);
    let total = BAR_LABEL + rows * BAR_D + (rows - 1.0) * gap;
    let top = RULER_H + ((room - total) / 2.0).max(2.0);
    let row_y = |i: f32| top + BAR_LABEL + BAR_D / 2.0 + i * (BAR_D + gap);
    let mut i = 0.0;
    let at = BarStep::ALL.map(|s| {
        let c = if one_column {
            Point::new(x, row_y(i))
        } else {
            // (row, side): the small steps on the left, the big ones on the right.
            let (r, side) = match s {
                BarStep::Add => (0.0, -1.0),
                BarStep::Add4 => (0.0, 1.0),
                BarStep::Double => (1.0, -1.0),
                BarStep::Halve => (1.0, 1.0),
                BarStep::Remove => (2.0, -1.0),
                BarStep::Remove4 => (2.0, 1.0),
            };
            Point::new(x + side * PAIR_DX, row_y(r))
        };
        i += 1.0;
        (s, c)
    });
    (Point::new(x, top + BAR_LABEL / 2.0 - 1.0), at)
}

/// Which bar button `p` is on (a disabled one too: it takes the click and says why).
pub fn tail_button_at(size: Size, p: Point) -> Option<BarStep> {
    tail_buttons(size).1.into_iter().find(|(_, c)| p.distance(*c) <= BAR_D / 2.0 + 1.0).map(|(s, _)| s)
}

/// Draws the bar buttons at `bars` bars; `hot`: the one under the pointer, which says what it
/// does (or why not) beside it.
pub fn draw_tail_buttons(f: &mut Frame, bars: i64, size: Size, hot: Option<BarStep>) {
    let (top, buttons) = tail_buttons(size);
    label(f, &bars_words(bars), top, 10.0, theme::text_faint(), Alignment::Center);
    for (step, c) in buttons {
        let on = step.refusal(bars).is_none();
        bar_button(f, c, step.glyph(), on, hot == Some(step));
    }
    bar_tip(f, bars, &buttons, hot);
}

/// The label over the bar buttons: "1 bar", "8 bars".
pub fn bars_words(bars: i64) -> String {
    if bars == 1 { "1 bar".to_string() } else { format!("{bars} bars") }
}

/// What of the canvas's folding bar buttons a point is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TailHit {
    Toggle,
    Step(BarStep),
}

/// The canvas's bar buttons, folded under one "+/−" toggle: the label's centre, the toggle's
/// (where the first row of [`tail_buttons`] is) and, shown, the six's (as [`tail_buttons`]
/// places them, a row lower; moved up where that would leave the editor; in the shortest
/// all of it moves up, so they stay clear of the toggle).
///
/// All of it `shift`ed down (see `app::edge_handles::bars_shift`).
pub fn folding_buttons(size: Size, shift: f32) -> (Point, Point, [(BarStep, Point); 6]) {
    let (label, toggle, six) = folding_buttons_at_rest(size);
    let to = |p: Point| Point::new(p.x, p.y + shift);
    (to(label), to(toggle), six.map(|(s, c)| (s, to(c))))
}

fn folding_buttons_at_rest(size: Size) -> (Point, Point, [(BarStep, Point); 6]) {
    let (label, b) = tail_buttons(size);
    let first = b.iter().map(|(_, c)| c.y).fold(f32::MAX, f32::min);
    let second = b.iter().map(|(_, c)| c.y).filter(|y| *y > first + 0.5).fold(f32::MAX, f32::min);
    let last = b.iter().map(|(_, c)| c.y).fold(f32::MIN, f32::max);
    let down = (second - first).min(size.height - BAR_D / 2.0 - 4.0 - last).max(0.0);
    if (label.x - b[0].1.x).hypot(down) < BAR_D {
        // Too short for the six under the toggle there: it stands at the top, the label under
        // it, the six over the label.
        let toggle = Point::new(label.x, RULER_H + BAR_D / 2.0 + 3.0);
        let up = first - (toggle.y + BAR_D + 2.0);
        return (Point::new(label.x, toggle.y + BAR_D / 2.0 + 9.0), toggle, b.map(|(s, c)| (s, Point::new(c.x, c.y - up))));
    }
    (label, Point::new(label.x, first), b.map(|(s, c)| (s, Point::new(c.x, c.y + down))))
}

/// Which of the folding bar buttons `p` is on (a disabled one too: it takes the click and says
/// why); the six only while `open`.
pub fn folding_hit(size: Size, shift: f32, open: bool, p: Point) -> Option<TailHit> {
    let (_, toggle, six) = folding_buttons(size, shift);
    if p.distance(toggle) <= BAR_D / 2.0 + 1.0 {
        return Some(TailHit::Toggle);
    }
    six.into_iter().filter(|_| open).find(|(_, c)| p.distance(*c) <= BAR_D / 2.0 + 1.0).map(|(s, _)| TailHit::Step(s))
}

/// Draws the canvas's folding bar buttons at `bars` bars: the label, the "+/−" toggle (lit
/// while open) and, open, the six on a popup's ground under it; `hot` says what it does.
pub fn draw_folding_buttons(f: &mut Frame, bars: i64, (size, shift): (Size, f32), open: bool, hot: Option<TailHit>) {
    let (top, toggle, six) = folding_buttons(size, shift);
    label(f, &bars_words(bars), top, 10.0, theme::text_faint(), Alignment::Center);
    bar_button(f, toggle, "+/−", true, hot == Some(TailHit::Toggle) || open);
    if open {
        let r = BAR_D / 2.0 + 5.0;
        let (x0, x1) = (six.iter().map(|(_, c)| c.x).fold(f32::MAX, f32::min) - r, six.iter().map(|(_, c)| c.x).fold(f32::MIN, f32::max) + r);
        let (y0, y1) = (six.iter().map(|(_, c)| c.y).fold(f32::MAX, f32::min) - r, six.iter().map(|(_, c)| c.y).fold(f32::MIN, f32::max) + r);
        let ground = Path::rounded_rectangle(Point::new(x0, y0), Size::new(x1 - x0, y1 - y0), (BAR_D / 2.0 + 5.0).into());
        f.fill(&ground, theme::popover_fill());
        f.stroke(&ground, Stroke::default().with_width(1.0).with_color(theme::line_strong()));
        for (step, c) in six {
            bar_button(f, c, step.glyph(), step.refusal(bars).is_none(), hot == Some(TailHit::Step(step)));
        }
    }
    match hot {
        Some(TailHit::Step(s)) if open => bar_tip(f, bars, &six, Some(s)),
        Some(TailHit::Toggle) => {
            let words = if open { "fold the bar buttons" } else { "add or remove bars" };
            hint_left(f, words, toggle.x - BAR_D / 2.0, toggle.y);
        }
        _ => {}
    }
}

/// What the bar button `hot` does (or why not), left of the buttons.
fn bar_tip(f: &mut Frame, bars: i64, buttons: &[(BarStep, Point); 6], hot: Option<BarStep>) {
    let Some((step, c)) = buttons.iter().copied().find(|(s, _)| hot == Some(*s)) else { return };
    // Left of the buttons (of the left ones, two by two).
    let left = buttons.iter().map(|(_, c)| c.x).fold(f32::MAX, f32::min);
    hint_left(f, step.refusal(bars).unwrap_or(step.hint()), left - BAR_D / 2.0, c.y);
}

/// A hint's words on a pill ending 8 points left of `right`, centred on `y`.
fn hint_left(f: &mut Frame, words: &str, right: f32, y: f32) {
    let w = 6.0 * words.chars().count() as f32 + 16.0;
    let r = Rectangle { x: (right - 8.0 - w).max(2.0), y: y - 10.0, width: w, height: 20.0 };
    rounded(f, r, 10.0, fade(theme::background(), 0.94));
    label(f, words, Point::new(r.x + w / 2.0, y), 10.5, theme::text_dim(), Alignment::Center);
}

/// Autorepeat's toggle: under the bar buttons, a step below the last.
pub fn repeat_button(size: Size) -> Point {
    let (label, b) = tail_buttons(size);
    let last = b.iter().map(|(_, c)| c.y).fold(f32::MIN, f32::max);
    let before = b.iter().map(|(_, c)| c.y).filter(|y| *y < last - 0.5).fold(f32::MIN, f32::max);
    Point::new(label.x, last + (last - before) + 6.0)
}

/// Autorepeat's toggle: a button as the bar buttons are, its icon a note and its dashed
/// repeat; lit while on. Hovered, it says what it does beside it.
fn draw_repeat_button(f: &mut Frame, size: Size, on: bool, hot: bool) {
    let c = repeat_button(size);
    let disc = Path::circle(c, BAR_D / 2.0);
    f.fill(&disc, if hot { theme::surface_3() } else { theme::surface() });
    f.stroke(&disc, Stroke::default().with_width(1.0).with_color(if on { theme::accent() } else { theme::line_strong() }));
    let col = if on { theme::text() } else { theme::text_faint() };
    // A note, and its repeat as a dashed ghost.
    rounded(f, Rectangle { x: c.x - 6.0, y: c.y - 2.0, width: 5.0, height: 4.0 }, 1.0, col);
    let ghost = Path::rounded_rectangle(Point::new(c.x + 1.5, c.y - 1.5), Size::new(4.5, 3.0), 1.0.into());
    let dash = canvas::LineDash { segments: &[1.5, 1.0], offset: 0 };
    f.stroke(&ghost, Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(col) });
    if !hot {
        return;
    }
    let words = if on { "autorepeat on: tab fills the ghosts" } else { "autorepeat off: click to suggest repeats" };
    let w = 6.0 * words.chars().count() as f32 + 16.0;
    let r = Rectangle { x: (c.x - BAR_D / 2.0 - 8.0 - w).max(2.0), y: c.y - 10.0, width: w, height: 20.0 };
    rounded(f, r, 10.0, fade(theme::background(), 0.94));
    label(f, words, Point::new(r.x + w / 2.0, c.y), 10.5, theme::text_dim(), Alignment::Center);
}

/// One bar button: a ghost circle with its text; a disabled one fainter, not lit.
fn bar_button(f: &mut Frame, c: Point, glyph: &str, on: bool, hot: bool) {
    let disc = Path::circle(c, BAR_D / 2.0);
    f.fill(&disc, if on && hot { theme::surface_3() } else { theme::surface() });
    f.stroke(&disc, Stroke::default().with_width(1.0).with_color(if on { theme::line_strong() } else { theme::line() }));
    let color = match (on, hot) {
        (false, _) => fade(theme::text_faint(), 0.5),
        (true, true) => theme::text(),
        (true, false) => theme::text_dim(),
    };
    label(f, glyph, Point::new(c.x, c.y - 0.5), 11.5, color, Alignment::Center);
}

/// What `n` sounds at through `maps` (none: as written).
fn heard(maps: Option<&crate::model::depth::Voiced>, n: &NoteKey) -> u8 {
    maps.map_or(n.pitch, |m| m.heard(n.pitch, n.start, n.length))
}

impl PianoRoll<'_> {
    /// Note `n`'s colour: by note, its sounding pitch class's (see `ui::note_colour`); else the
    /// instrument's.
    pub fn ink_of(&self, n: &NoteKey) -> Color {
        if self.by_note { crate::ui::note_colour::of(i32::from(heard(self.sound.as_ref(), n))) } else { self.color }
    }

    /// A ghost's colour (see [`Self::ink_of`]).
    fn ghost_ink(&self, n: &NoteKey) -> Color {
        if self.by_note { crate::ui::note_colour::of(i32::from(heard(self.ghost_sound.as_ref(), n))) } else { self.color }
    }

    /// A key's colour in the gutter: by note, its pitch class's; else the instrument's.
    fn key_ink(&self, pitch: u8) -> Color {
        if self.by_note { crate::ui::note_colour::of(i32::from(pitch)) } else { self.color }
    }

    /// A note's fill strength when it is not selected: by note, whole (so its colour keeps the
    /// guard's contrast; selection lightens it and edges it); else a little under.
    pub fn rest_alpha(&self) -> f32 {
        if self.by_note { 1.0 } else { 0.82 }
    }

    /// The note grid's rectangle in a canvas `size` big: under the ruler, from the keys to the
    /// end of the arrangement.
    fn grid_rect(&self, size: Size) -> Rectangle {
        let top = if self.lane { 0.0 } else { self.view.top };
        Rectangle::new(Point::new(GUTTER, top), Size::new((timeline::right(size.width) - GUTTER).max(0.0), (size.height - top).max(0.0)))
    }

    /// A press it does not take: a margin marquee's candidate while the select tool is on.
    fn outside(&self, local: Point, size: Size, shift: bool) -> Option<Action<RollInput>> {
        let grid = self.grid_rect(size);
        self.margin.armed.then(|| Action::publish(RollInput::Outside { at: margin::clamp(local, grid), dist: margin::distance(local, grid), shift }))
    }

    fn hover_at(&self, p: Point, size: Size) -> Hover {
        if self.lane {
            if p.x > timeline::right(size.width) {
                return Hover::None;
            }
            if p.x < STRIP_W {
                return match slot_at(p, size.height, false) {
                    Some(Slot::Control(c)) => Hover::Control(c),
                    Some(Slot::More) => Hover::More,
                    None => Hover::None,
                };
            }
            if p.x < GUTTER {
                let pitch = self.view.pitch_at(p.y);
                return u8::try_from(pitch).ok().filter(|p| (PITCH_MIN..=PITCH_MAX).contains(p)).map_or(Hover::None, Hover::Key);
            }
            return notes::hit_test(self.notes, p, &self.view).map_or(Hover::None, |(n, z)| Hover::Note(n, z));
        }
        if let Some(step) = tail_button_at(size, p) {
            return Hover::Bar(step);
        }
        if self.autorepeat.is_some() && p.distance(repeat_button(size)) <= BAR_D / 2.0 + 1.0 {
            return Hover::Repeat;
        }
        if p.x > timeline::right(size.width) {
            return Hover::None;
        }
        if p.y < RULER_H {
            return if p.x >= GUTTER { Hover::Ruler } else { Hover::None };
        }
        if p.x < GUTTER {
            let pitch = self.view.pitch_at(p.y);
            return u8::try_from(pitch).ok().filter(|p| (PITCH_MIN..=PITCH_MAX).contains(p)).map_or(Hover::None, Hover::Key);
        }
        notes::hit_test(self.notes, p, &self.view).map_or(Hover::None, |(n, z)| Hover::Note(n, z))
    }

    fn visible_pitches(&self, height: f32) -> std::ops::RangeInclusive<u8> {
        let top = self.view.pitch_at(self.view.top).clamp(i32::from(PITCH_MIN), i32::from(PITCH_MAX));
        let bottom = self.view.pitch_at(height - 1.0).clamp(i32::from(PITCH_MIN), i32::from(PITCH_MAX));
        u8::try_from(bottom).unwrap_or(PITCH_MIN)..=u8::try_from(top).unwrap_or(PITCH_MAX)
    }

    /// The graph paper: pitch rows in the scale faintly tinted (the root's a little more), row
    /// lines with brighter octave (C) boundaries, then the time lines over them.
    fn draw_lanes(&self, f: &mut Frame, size: Size) {
        let v = &self.view;
        let area = timeline::body(size.width, self.view.top, size.height);
        f.with_clip(area, |f| {
            for pitch in self.visible_pitches(size.height) {
                let pc = usize::from(pitch % 12);
                let y = v.y_of(pitch);
                let lane = if pc == usize::from(self.root % 12) {
                    Some(theme::root_lane())
                } else if self.scale[pc] {
                    Some(theme::scale_lane())
                } else {
                    None
                };
                if let Some(c) = lane {
                    f.fill_rectangle(Point::new(GUTTER, y), Size::new(area.width, v.row_h), c);
                }
                hair_h(f, y + v.row_h, GUTTER, size.width, if pc == 0 { theme::grid_octave() } else { theme::grid_row() });
            }
        });
        // The time grid draws in the canvas' own coordinates; clip it the same way.
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, area.y, size.height, size.width);
        });
    }

    fn draw_notes(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, self.view.top, size.height);
        let alpha = if self.muted { 0.5 } else { 1.0 };
        f.with_clip(area, |f| {
            let range = self.visible_pitches(size.height);
            for n in self.generated.iter().filter(|n| range.contains(&n.pitch)) {
                let r = self.view.note_rect(n);
                if r.x > size.width || r.x + r.width < GUTTER {
                    continue;
                }
                crate::ui::code::generated_note(f, r, self.ghost_ink(n), alpha);
            }
            for n in self.ghosts.iter().filter(|n| range.contains(&n.pitch)) {
                let r = self.view.note_rect(n);
                if r.x > size.width || r.x + r.width < GUTTER {
                    continue;
                }
                ghost(f, r, self.ghost_ink(n), alpha);
            }
            let mut sel: Vec<NoteKey> = self.selection.to_vec();
            for n in self.notes.iter().filter(|n| range.contains(&n.pitch)) {
                let r = self.view.note_rect(n);
                if r.x > size.width || r.x + r.width < GUTTER {
                    continue;
                }
                let selected = sel.iter().position(|s| s == n).map(|i| sel.swap_remove(i)).is_some();
                // In a lane, quieter notes are dimmer (velocity as brightness).
                let a = match self.velocities.iter().find(|v| v.0 == *n) {
                    Some(v) if self.lane => alpha * (0.35 + 0.65 * f32::from(v.1) / 127.0) / (0.35 + 0.65 * 100.0 / 127.0),
                    _ => alpha,
                };
                let look = Look { selected, hovered: false, focused: self.focused, rest: self.rest_alpha() };
                note(f, r, self.ink_of(n), look, a.min(1.0));
            }
            for n in self.repeats.iter().filter(|n| range.contains(&n.pitch)) {
                let r = self.view.note_rect(n);
                if r.x > size.width || r.x + r.width < GUTTER {
                    continue;
                }
                crate::ui::autorepeat::ghost_rect(f, r, self.ink_of(n));
            }
            self.draw_timing(f, size, None);
        });
    }

    /// The notes' timing marks (see `ui::timing`), only those in sight; with `hovered`, that
    /// note's mark alone with its value beside it.
    fn draw_timing(&self, f: &mut Frame, size: Size, hovered: Option<NoteKey>) {
        use crate::ui::timing::{Mark, cap_for, draw, draw_caption, visible};
        let range = self.visible_pitches(size.height);
        let steps = self.time.steps;
        for &(n, ms, manual) in &self.timing {
            if hovered.is_some_and(|h| h != n) || !range.contains(&n.pitch) {
                continue;
            }
            let spacing = self.time.vp.width_of(steps.len(steps.index(n.start)));
            if !visible(manual, self.marks, spacing) && hovered.is_none() {
                continue;
            }
            let r = self.view.note_rect(&n);
            if r.x > size.width + 30.0 || r.x + 30.0 < GUTTER {
                continue;
            }
            let m = Mark { x: r.x, y: r.center_y(), ms, manual };
            let ink = if manual { theme::text() } else { theme::text_dim() };
            if hovered.is_some() {
                draw_caption(f, &m, cap_for(spacing), ink);
            } else {
                draw(f, &m, cap_for(spacing), ink);
            }
        }
    }

    fn draw_chrome(&self, f: &mut Frame, size: Size, sounding: Option<u8>, hovered: Option<u8>, control: Option<Slot>, more_open: bool) {
        let top = self.view.top;
        timeline::gutter(f, top, size.height);
        let v = &self.view;
        // A lane's keys are half as wide: its controls stand left of them.
        let left = if self.lane { STRIP_W } else { 0.0 };
        if self.lane {
            self.draw_controls(f, size.height, control);
        }
        let popped = self.lane && more_open;
        let keys = Rectangle { x: left, y: top, width: GUTTER - left, height: size.height - top };
        f.with_clip(keys, |f| {
            let key_w = GUTTER - left - 4.0;
            for pitch in self.visible_pitches(size.height) {
                let pc = usize::from(pitch % 12);
                let black = BLACK[pc];
                let y = v.y_of(pitch);
                if self.lane {
                    // Minimal keys: a hairline under each, the black ones a darker band; the root
                    // a touch of the track's colour (by note, the root's own).
                    if black {
                        f.fill_rectangle(Point::new(left + 2.0, y), Size::new(key_w * 0.6, v.row_h), theme::black_key(200));
                    }
                    if pc == usize::from(self.root % 12) {
                        f.fill_rectangle(Point::new(GUTTER - 3.0, y + 1.0), Size::new(2.0, (v.row_h - 2.0).max(1.0)), fade(self.key_ink(pitch), 0.7));
                    }
                    hline(f, y + v.row_h, left + 2.0, GUTTER - 2.0, if pc == 0 { ink(46) } else { ink(18) });
                    if Some(pitch) == sounding {
                        f.fill_rectangle(Point::new(left + 2.0, y + 0.5), Size::new(key_w, v.row_h - 1.0), fade(theme::accent(), 0.75));
                    } else if Some(pitch) == hovered {
                        f.fill_rectangle(Point::new(left + 2.0, y + 0.5), Size::new(key_w, v.row_h - 1.0), ink(30));
                    }
                    if pc == 0 && v.row_h >= 7.0 {
                        let name = crate::model::scales::pitch_name(pitch);
                        label(f, &name, Point::new(GUTTER - 6.0, y + v.row_h / 2.0), 9.0, theme::text_dim(), Alignment::Right);
                    }
                    continue;
                }
                let r = Rectangle { x: 2.0, y: y + 0.5, width: if black { key_w * 0.58 } else { key_w }, height: v.row_h - 1.0 };
                rounded(f, r, 2.5, if black { theme::black_key(217) } else { ink(30) });
                // By note: a quiet sliver of the key's colour at its end.
                if self.by_note && v.row_h >= 5.0 {
                    let s = Rectangle { x: 2.0 + key_w - 3.0, y: r.y + 1.0, width: 1.5, height: (r.height - 2.0).max(1.0) };
                    f.fill_rectangle(s.position(), s.size(), fade(self.key_ink(pitch), 0.55));
                }
                if Some(pitch) == sounding {
                    rounded(f, r, 2.5, fade(theme::accent(), 0.75));
                } else if Some(pitch) == hovered {
                    rounded(f, r, 2.5, ink(36));
                }
                if pc == 0 && v.row_h >= 9.0 {
                    let name = crate::model::scales::pitch_name(pitch);
                    label(
                        f,
                        &name,
                        Point::new(GUTTER - 8.0, y + v.row_h / 2.0),
                        9.5,
                        if Some(pitch) == sounding { theme::text() } else { theme::text_dim() },
                        Alignment::Right,
                    );
                }
            }
        });
        if popped {
            self.draw_popout(f, size.height, control);
        }
        if !self.lane {
            ruler(f, &self.time, self.bars, size);
        }
    }

    /// A lane's controls: small vector glyphs of one weight in a column on the strip's centre
    /// line (see [`control_layout`]); the one under the pointer on a quiet plate, its words
    /// beside the keys.
    fn draw_controls(&self, f: &mut Frame, h: f32, hot: Option<Slot>) {
        let (slots, _) = control_layout(h);
        for (slot, r) in slots {
            draw_button(f, slot, r, hot == Some(slot));
            if hot == Some(slot) {
                let words = match slot {
                    Slot::Control(c) => c.tip(),
                    Slot::More => "zoom and fit",
                };
                label(f, words, Point::new(GUTTER + 6.0, r.center_y()), 9.5, theme::text_dim(), Alignment::Left);
            }
        }
    }

    /// The folded controls opened beside "more", on a small panel over the keys.
    fn draw_popout(&self, f: &mut Frame, h: f32, hot: Option<Slot>) {
        let (slots, folded) = control_layout(h);
        let Some((_, more)) = slots.iter().find(|s| s.0 == Slot::More) else { return };
        let boxes = popout(*more, &folded, h);
        let (Some(first), Some(last)) = (boxes.first(), boxes.last()) else { return };
        let plate = Rectangle::new(Point::new(first.1.x - 2.0, first.1.y - 2.0), Size::new(first.1.width + 4.0, last.1.y + last.1.height - first.1.y + 4.0));
        rounded(f, plate, 4.0, theme::over(theme::panel_fill(), theme::background()));
        f.stroke(&Path::rounded_rectangle(plate.position(), plate.size(), 4.0.into()), Stroke::default().with_width(1.0).with_color(theme::line_strong()));
        for (c, r) in boxes {
            draw_button(f, Slot::Control(c), r, hot == Some(Slot::Control(c)));
        }
    }
}

/// One control's button at `r`: its glyph (every one about 9 points across, 1.3 thick, centred
/// on the box), a plate when `hot`.
fn draw_button(f: &mut Frame, slot: Slot, r: Rectangle, hot: bool) {
    // (Across on the half point, so the column keeps the chevrons' axis exactly.)
    let (cx, cy) = ((r.center_x() * 2.0).round() / 2.0, r.center_y().round());
    let ink = if hot { theme::text() } else { theme::text_dim() };
    if hot {
        rounded(f, r, 3.0, theme::ink(20));
    }
    let s = Stroke { line_cap: canvas::LineCap::Round, line_join: canvas::LineJoin::Round, ..Stroke::default().with_width(1.3).with_color(ink) };
    let line = |f: &mut Frame, a: (f32, f32), b: (f32, f32)| f.stroke(&Path::line(Point::new(cx + a.0, cy + a.1), Point::new(cx + b.0, cy + b.1)), s);
    match slot {
        Slot::Control(LaneControl::ZoomIn) => {
            line(f, (-4.5, 0.0), (4.5, 0.0));
            line(f, (0.0, -4.5), (0.0, 4.5));
        }
        Slot::Control(LaneControl::ZoomOut) => line(f, (-4.5, 0.0), (4.5, 0.0)),
        // An octave: an arrow and a small "8", the pair centred together.
        Slot::Control(c @ (LaneControl::OctaveUp | LaneControl::OctaveDown)) => {
            let d = if c == LaneControl::OctaveUp { -1.0 } else { 1.0 };
            let ax = -2.5;
            line(f, (ax, -4.5 * d), (ax, 4.5 * d));
            line(f, (ax - 3.0, 1.5 * d), (ax, 4.5 * d));
            line(f, (ax + 3.0, 1.5 * d), (ax, 4.5 * d));
            label(f, "8", Point::new(cx + 4.0, cy + 0.5), 8.5, ink, Alignment::Center);
        }
        // Fit: two bars, an arrow between them reaching both.
        Slot::Control(LaneControl::Fit) => {
            line(f, (-4.5, -5.0), (4.5, -5.0));
            line(f, (-4.5, 5.0), (4.5, 5.0));
            line(f, (0.0, -2.5), (0.0, 2.5));
            line(f, (-2.0, -0.5), (0.0, -2.5));
            line(f, (2.0, -0.5), (0.0, -2.5));
            line(f, (-2.0, 0.5), (0.0, 2.5));
            line(f, (2.0, 0.5), (0.0, 2.5));
        }
        // More: three dots in a row.
        Slot::More => {
            for dx in [-4.0, 0.0, 4.0] {
                f.fill(&Path::circle(Point::new(cx + dx, cy), 1.2), ink);
            }
        }
    }
}

/// The bar ruler on top of an editor: bar numbers and ticks, beat ticks when there is room.
pub fn ruler(f: &mut Frame, t: &Time, bars: i64, size: Size) {
    {
        let right = timeline::right(size.width);
        hline(f, RULER_H - 1.0, 0.0, right, theme::line());
        let area = Rectangle { x: GUTTER, y: 0.0, width: right - GUTTER, height: RULER_H };
        f.with_clip(area, |f| {
            let bar_px = t.vp.width_of(t.bar).max(0.01);
            let mut every = 1;
            while bar_px * every as f32 <= 28.0 && every < 1 << 20 {
                every *= 2;
            }
            let ticks = t.vp.stride(t.bar, 5.0);
            for i in t.vp.visible_lines(t.bar, GUTTER - bar_px * every as f32, size.width, t.total) {
                if i % ticks != 0 {
                    continue;
                }
                let x = t.vp.x_of(i * t.bar);
                vline(f, x, RULER_H - 8.0, RULER_H - 1.0, ink(56));
                if i < bars && i % every == 0 {
                    label(f, &(i + 1).to_string(), Point::new(x + 5.0, RULER_H / 2.0), 10.5, theme::text_dim(), Alignment::Left);
                }
            }
            if t.vp.width_of(t.beat) >= 12.0 {
                for i in t.vp.visible_lines(t.beat, GUTTER, size.width, t.total) {
                    if (i * t.beat) % t.bar != 0 {
                        vline(f, t.vp.x_of(i * t.beat), RULER_H - 4.0, RULER_H - 1.0, ink(31));
                    }
                }
            }
        });
    }
}

impl PianoRoll<'_> {
    fn draw_live(&self, f: &mut Frame, size: Size, hover: Hover) {
        if !self.lit.is_empty() {
            let area = timeline::body(size.width, self.view.top, size.height);
            f.with_clip(area, |f| {
                for (n, level) in &self.lit {
                    let r = self.view.note_rect(n);
                    let rr = Rectangle { x: r.x + 0.5, y: r.y + 1.5, width: (r.width - 1.0).max(3.0), height: (r.height - 3.0).max(2.0) };
                    timeline::lit_note(f, rr, 5.0_f32.min(rr.height / 2.0), self.ink_of(n), *level);
                }
            });
        }
        if let Hover::Note(n, _) = hover {
            let area = timeline::body(size.width, self.view.top, size.height);
            f.with_clip(area, |f| {
                let look = Look { selected: self.selection.contains(&n), hovered: true, focused: self.focused, rest: self.rest_alpha() };
                note(f, self.view.note_rect(&n), self.ink_of(&n), look, if self.muted { 0.5 } else { 1.0 });
                self.draw_timing(f, size, Some(n));
            });
        }
        if let Some(r) = self.marquee {
            f.fill_rectangle(r.position(), r.size(), theme::fade(theme::accent(), 20.0 / 255.0));
            let dash = canvas::LineDash { segments: &[4.0, 3.0], offset: 0 };
            let rect = Path::rectangle(Point::new(r.x.round() + 0.5, r.y.round() + 0.5), Size::new(r.width.round(), r.height.round()));
            f.stroke(&rect, Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(ink(140)) });
        }
        let hot = if let Hover::Bar(s) = hover { Some(s) } else { None };
        if !self.lane {
            draw_tail_buttons(f, self.bars, size, hot);
            if let Some(on) = self.autorepeat {
                draw_repeat_button(f, size, on, hover == Hover::Repeat);
            }
        }
        for &at in &self.flags {
            timeline::loop_flag(f, &self.time, at, (self.view.top, size.height), size.width, self.color);
        }
        region::dim(f, &self.time, (self.view.top, size.height), size.width);
        if !self.lane {
            region::bar(f, &self.time, size.width);
        }
        timeline::playhead(f, &self.time, self.head, (0.0, size.height), size.width);
    }
}

/// A note rendered from a canvas shape: a faint pill with a hairline edge, read only.
fn ghost(f: &mut Frame, r: Rectangle, color: Color, alpha: f32) {
    let rr = Rectangle { x: r.x + 0.5, y: r.y + 1.5, width: (r.width - 1.0).max(3.0), height: (r.height - 3.0).max(2.0) };
    let radius = 5.0_f32.min(rr.height / 2.0);
    // A contrast floor rather than a fixed alpha: as readable in a dark ink as in a light one.
    rounded(f, rr, radius, fade(theme::faint(color, theme::background(), 1.2), alpha));
    let edge = Path::rounded_rectangle(Point::new(rr.x + 0.5, rr.y + 0.5), Size::new(rr.width - 1.0, rr.height - 1.0), radius.into());
    f.stroke(&edge, Stroke::default().with_width(1.0).with_color(fade(theme::faint(color, theme::background(), 2.4), alpha)));
}

/// A note's state as drawn: selected, under the pointer, the keyboard on the notes (a selected
/// note's edge shows only then), and its fill strength at rest.
#[derive(Clone, Copy)]
struct Look {
    selected: bool,
    hovered: bool,
    focused: bool,
    rest: f32,
}

/// One note: a soft pill in its colour; selected ones brighter with a white edge.
fn note(f: &mut Frame, r: Rectangle, color: Color, look: Look, alpha: f32) {
    let Look { selected, hovered, focused, rest } = look;
    let x = r.x + 0.5;
    let y = r.y + 1.5;
    let w = (r.width - 1.0).max(3.0);
    let h = (r.height - 3.0).max(2.0);
    let rr = Rectangle { x, y, width: w, height: h };
    let radius = 5.0_f32.min(h / 2.0);
    rounded(f, rr, radius, fade(color, alpha * if selected { 1.0 } else { rest }));
    if selected || hovered {
        rounded(f, rr, radius, fade(theme::text(), alpha * if selected { 0.38 } else { 0.18 }));
    }
    if selected && focused {
        let edge = Path::rounded_rectangle(Point::new(x + 0.5, y + 0.5), Size::new(w - 1.0, h - 1.0), radius.into());
        f.stroke(&edge, Stroke::default().with_width(1.0).with_color(fade(theme::text(), alpha)));
    }
}

/// The "+" (or "−") button in the tail.
pub fn label(f: &mut Frame, s: &str, at: Point, size: f32, color: Color, align: Alignment) {
    f.fill_text(label_text(s, at, size, color, align));
}

pub fn label_text(s: &str, at: Point, size: f32, color: Color, align: Alignment) -> Text {
    Text {
        content: s.to_string(),
        position: at,
        color,
        size: Pixels(theme::sz(size)),
        font: theme::body(),
        shaping: theme::shaping(),
        align_x: align,
        align_y: Vertical::Center,
        ..Text::default()
    }
}

impl canvas::Program<RollInput> for PianoRoll<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<RollInput>> {
        let size = bounds.size();
        if state.size != size && crate::ui::margin::reports_size(event) {
            state.size = size;
            return Some(Action::publish(RollInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
                state.zoom = m.command() || m.control();
                state.alt = m.alt();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(at) = at else {
                    state.more = false;
                    return self.outside(margin::local(cursor, bounds)?, size, state.shift);
                };
                // A lane's "more": opens its folded controls beside it; one of them pressed, or
                // a press anywhere else, closes them again.
                if self.lane {
                    let open = std::mem::take(&mut state.more);
                    match slot_at(at, size.height, open) {
                        Some(Slot::More) => {
                            state.more = !open;
                            return Some(Action::request_redraw().and_capture());
                        }
                        Some(Slot::Control(c)) => return Some(Action::publish(RollInput::Control(c)).and_capture()),
                        None if open => return Some(Action::request_redraw().and_capture()),
                        None => {}
                    }
                }
                match self.hover_at(at, size) {
                    Hover::Control(c) => return Some(Action::publish(RollInput::Control(c)).and_capture()),
                    _ if self.lane && at.x < STRIP_W => return self.outside(at, size, state.shift),
                    Hover::Bar(s) => return Some(Action::publish(RollInput::Bars(s)).and_capture()),
                    Hover::Repeat => return Some(Action::publish(RollInput::AutoRepeat).and_capture()),
                    // The tail is outside the arrangement: nothing to press there.
                    _ if at.x > timeline::right(size.width) => return self.outside(at, size, state.shift),
                    _ => {}
                }
                // Alt on a note (not in a lane, where it drags the velocity): its timing.
                if !self.lane
                    && state.alt
                    && let Hover::Note(note, _) = self.hover_at(at, size)
                {
                    return Some(Action::publish(RollInput::AltPress { note }).and_capture());
                }
                state.pressed = true;
                state.ruler = self.hover_at(at, size) == Hover::Ruler;
                if self.lane && state.alt && matches!(self.hover_at(at, size), Hover::Note(..)) {
                    return Some(Action::publish(RollInput::VelocityPress { at }).and_capture());
                }
                Some(Action::publish(RollInput::Press { at, shift: state.shift }).and_capture())
            }
            // Notes or hits dragged in another editor (see `app::carry`): the pointer over this
            // one, and a drop on it.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.margin.carry && !state.pressed => {
                if at.is_none() && !state.carry_in {
                    return None;
                }
                state.carry_in = at.is_some();
                Some(Action::publish(RollInput::CarryOver { at, window: cursor.position().unwrap_or(Point::ORIGIN) }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.margin.carry && !state.pressed => {
                state.carry_in = false;
                at.map(|at| Action::publish(RollInput::CarryDrop { at, copy: state.alt || state.shift }))
            }
            // A marquee begun in the margin (see `ui::margin`): its moves and release.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.margin.owner && !state.pressed => {
                Some(Action::publish(RollInput::Drag { at: margin::clamp(margin::local(cursor, bounds)?, self.grid_rect(size)), shift: state.shift }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.margin.owner && !state.pressed => {
                Some(Action::publish(RollInput::Release { at: margin::clamp(margin::local(cursor, bounds)?, self.grid_rect(size)) }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                let at = cursor.position().map_or(Point::ORIGIN, |p| Point::new(p.x - bounds.x, p.y - bounds.y));
                state.hover = cursor.position_in(bounds).map_or(Hover::None, |p| self.hover_at(p, size));
                Some(Action::publish(RollInput::Release { at }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                let p = cursor.position()?;
                if state.ruler {
                    return Some(Action::publish(RollInput::Header { x: p.x - bounds.x, free: state.alt }).and_capture());
                }
                Some(Action::publish(RollInput::Drag { at: Point::new(p.x - bounds.x, p.y - bounds.y), shift: state.shift }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let opened = |p: Point| match slot_at(p, size.height, true) {
                    Some(Slot::Control(c)) if state.more && p.x >= STRIP_W => Some(Hover::Control(c)),
                    _ => None,
                };
                let hover = at.map_or(Hover::None, |p| opened(p).unwrap_or_else(|| self.hover_at(p, size)));
                let note = |h: Hover| if let Hover::Note(k, _) = h { Some(k) } else { None };
                let was = std::mem::replace(&mut state.hover, hover);
                if note(hover) != note(was) {
                    return Some(Action::publish(RollInput::Hover(note(hover))));
                }
                (hover != was).then(Action::request_redraw)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = at?;
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                let zoom = state.zoom;
                // Alt over a note: its timing, not the view (see `app::timing`).
                if state.alt
                    && !zoom
                    && let Hover::Note(note, _) = self.hover_at(at, bounds.size())
                {
                    let pixels = matches!(delta, mouse::ScrollDelta::Pixels { .. });
                    return Some(Action::publish(RollInput::TimingWheel { note, dx, dy, pixels, grid: state.shift }).and_capture());
                }
                if self.lane && state.alt && !zoom {
                    return Some(Action::publish(RollInput::RowsWheel { at, dy: if dy == 0.0 { dx } else { dy } }).and_capture());
                }
                Some(Action::publish(RollInput::Wheel { at, dx, dy, zoom, lines: matches!(delta, mouse::ScrollDelta::Lines { .. }) }).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, state: &Pointer, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.size();
        let view_key = |h: &mut DefaultHasher| {
            size.width.to_bits().hash(h);
            size.height.to_bits().hash(h);
            self.view.scroll_y.to_bits().hash(h);
            self.view.row_h.to_bits().hash(h);
            self.view.top.to_bits().hash(h);
            self.time.hash_into(h);
        };
        let lanes_key = hash_of(|h| {
            view_key(h);
            (self.scale, self.root).hash(h);
        });
        let notes_key = hash_of(|h| {
            view_key(h);
            (self.notes, self.ghosts, &self.generated, self.selection, self.muted, self.focused, self.velocities).hash(h);
            self.repeats.hash(h);
            for m in &self.timing {
                (m.0, m.1.to_bits(), m.2).hash(h);
            }
            self.marks.hash(h);
            [self.color.r, self.color.g, self.color.b].map(f32::to_bits).hash(h);
            self.by_note.hash(h);
            for m in [&self.sound, &self.ghost_sound] {
                m.as_ref().map(crate::model::depth::Voiced::drawn).hash(h);
            }
        });
        let hovered_key = match state.hover {
            Hover::Key(p) => Some(p),
            _ => None,
        };
        let control = match state.hover {
            Hover::Control(c) => Some(Slot::Control(c)),
            Hover::More => Some(Slot::More),
            _ => None,
        };
        let more_open = state.more;
        let chrome_key = hash_of(|h| {
            view_key(h);
            (self.bars, self.sounding, hovered_key, control, more_open, self.lane, self.root, self.by_note).hash(h);
            [self.color.r, self.color.g, self.color.b].map(f32::to_bits).hash(h);
        });
        let layer = |l: Option<&Layer>, key: u64, f: &dyn Fn(&mut Frame)| match l {
            Some(l) => l.draw(renderer, size, key, f),
            None => {
                let mut frame = Frame::new(renderer, size);
                f(&mut frame);
                frame.into_geometry()
            }
        };
        let c = self.caches;
        let lanes = layer(c.map(|c| &c.lanes), lanes_key, &|f| self.draw_lanes(f, size));
        let notes = layer(c.map(|c| &c.notes), notes_key, &|f| self.draw_notes(f, size));
        let chrome = layer(c.map(|c| &c.chrome), chrome_key, &|f| self.draw_chrome(f, size, self.sounding, hovered_key, control, more_open));
        let mut live = Frame::new(renderer, size);
        self.draw_live(&mut live, size, if state.pressed { Hover::None } else { state.hover });
        vec![lanes, notes, chrome, live.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.position_in(bounds).is_none() && !state.pressed {
            return mouse::Interaction::default();
        }
        match state.hover {
            Hover::Bar(s) if s.refusal(self.bars).is_some() => mouse::Interaction::NotAllowed,
            Hover::Bar(_) | Hover::Repeat | Hover::Ruler | Hover::Key(_) | Hover::Control(_) | Hover::More => mouse::Interaction::Pointer,
            Hover::Note(_, Zone::End) => mouse::Interaction::ResizingHorizontally,
            Hover::Note(_, Zone::Body) if state.pressed => mouse::Interaction::Grabbing,
            Hover::Note(_, Zone::Body) => mouse::Interaction::Grab,
            Hover::None if cursor.position_in(bounds).is_some_and(|p| p.x > timeline::right(bounds.width)) => mouse::Interaction::default(),
            Hover::None if self.tool == Tool::Draw => mouse::Interaction::Crosshair,
            Hover::None => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Layer;
    use crate::ui::theme::{self, Palette};

    #[test]
    fn a_new_palette_clears_every_cached_layer() {
        let layer = Layer::default();
        assert!(!layer.rekey(0), "a fresh layer at key 0 in the default palette is current");
        assert!(layer.rekey(7), "a new key redraws");
        assert!(!layer.rekey(7), "the same key keeps the drawing");
        theme::install(Palette::LIGHT);
        assert!(layer.rekey(7), "the same key in a new palette redraws");
        assert!(!layer.rekey(7));
        theme::install(Palette::DARK);
        assert!(layer.rekey(7), "and back");
    }

    /// The lane's buttons: one column on one centre line, equal boxes, pairs closer than
    /// groups, none overlapping or leaving the lane at any height from the least up; at the
    /// least the zoom pair and fit fold into "more", whose opened ones stay in the lane too.
    #[test]
    fn the_lane_buttons_line_up_apart_and_inside_at_every_height() {
        use super::{BUTTON_H, BUTTON_W, LaneControl, STRIP_W, Slot, control_layout, popout, slot_at};
        let least = crate::app::heights::ROLL_MIN;
        let mut h = least;
        while h <= 400.0 {
            let (slots, folded) = control_layout(h);
            let centre = slots[0].1.center_x();
            for (k, (slot, r)) in slots.iter().enumerate() {
                assert_eq!((r.width, r.height), (BUTTON_W, BUTTON_H), "{h}: equal sizes");
                assert!((r.center_x() - centre).abs() < 0.01 && r.x >= 0.0 && r.x + r.width <= STRIP_W, "{h}: one centre line, in the strip");
                assert!(r.y >= 0.0 && r.y + r.height <= h, "{h}: {slot:?} inside the lane");
                if let Some((_, next)) = slots.get(k + 1) {
                    assert!(next.y >= r.y + r.height, "{h}: {slot:?} overlaps the next");
                }
                // The pointer on it finds it.
                assert_eq!(slot_at(r.center(), h, false), Some(*slot), "{h}");
            }
            let order: Vec<Slot> = slots.iter().map(|s| s.0).collect();
            if folded.is_empty() {
                use LaneControl::*;
                assert_eq!(order, [ZoomIn, ZoomOut, OctaveUp, OctaveDown, Fit].map(Slot::Control), "{h}: the order kept");
                let gap = |a: usize| slots[a + 1].1.y - (slots[a].1.y + BUTTON_H);
                assert!(gap(0) < gap(1) && gap(2) < gap(3) && (gap(1) - gap(3)).abs() < 0.01, "{h}: pairs together, groups apart");
            } else {
                assert_eq!(order, [Slot::Control(LaneControl::OctaveUp), Slot::Control(LaneControl::OctaveDown), Slot::More], "{h}");
                assert_eq!(folded, [LaneControl::ZoomIn, LaneControl::ZoomOut, LaneControl::Fit]);
                let more = slots[2].1;
                let out = popout(more, &folded, h);
                for (k, (c, r)) in out.iter().enumerate() {
                    assert!(r.y >= 0.0 && r.y + r.height <= h && r.x >= STRIP_W, "{h}: {c:?} opened inside, beside the strip");
                    assert_eq!(slot_at(r.center(), h, true), Some(Slot::Control(*c)));
                    assert_eq!(slot_at(r.center(), h, false), None, "closed: not there");
                    if let Some((_, next)) = out.get(k + 1) {
                        assert!(next.y >= r.y + r.height);
                    }
                }
            }
            h += 2.0;
        }
        assert!(!control_layout(least).1.is_empty(), "the least height folds");
        assert!(control_layout(190.0).1.is_empty(), "a lane's usual height shows them all");
    }
}
