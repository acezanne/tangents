//! The canvas editor: the alternative to the piano roll above the drums. Shapes are drawn as thin
//! glowing vector strokes in their instrument's colour on very quiet graph paper:
//!
//! - time: the shared grid lines (steps, beats, bars), as on the drum grid;
//! - pitch: one line per scale degree, but only the roots are drawn (a hint of colour, labelled
//!   in the gutter), the fifths and fourths fainter, the rest only under the pointer (with its
//!   note name);
//! - under the shapes, faintly, every note they render, at the pitch it sounds (a contrast
//!   floor keeps any colour readable); while playing, the notes heard now light up on their lines
//!   (rendered, hand-placed and pattern notes alike) and each shape glows where the playhead
//!   crosses it.
//!
//! With the select tool the selected shapes are brighter; a lone selected shape shows its anchors
//! (and the selected anchor its handles), and a thin box with eight square handles and a round
//! rotate knob stands off the selection. Whatever the pointer would take hold of brightens, and
//! the cursor says what a drag will do ([`pick`] decides, as it does for the app's presses).
//!
//! Colour by note (the look's switch, see `ui::note_colour`): each stroke is painted through the
//! colours of the pitches it passes (the colour at a point is its pitch's, blended in OKLab
//! between the lines around it), a small bead of its instrument's colour where it starts (whose
//! it is); the notes under the shapes each in its own pitch's colour. The colour depends only on
//! the height, so a stroke is painted with vertical gradients, one per band of three degrees
//! (a gradient holds eight stops), each clipped to its band.
//!
//! The glow is faked with layered translucent strokes (iced's canvas has no blur). Like the
//! piano roll it only draws and reports the pointer ([`CanvasInput`]); the app decides
//! (`app::canvas`). Layers: graph paper, the quiet notes and the shapes are cached; the rest is
//! drawn per frame.

use crate::model::bars::BarStep;
use crate::model::canvas::{CanvasView, KNOB_TOP, Pick, pick_notes, snapped};
use crate::model::note_grips::Handle;
use crate::model::notes::RULER_H;
use crate::model::render::{ScaleMap, line_of};
use crate::model::shapes::{Pt, Shape, Side};
use crate::model::transform::{BOX_PAD, BoxHandle, Mods, Rect, box_handles, knob_y};
use crate::model::viewport::GUTTER;
use crate::state::CanvasTool;
use crate::ui::margin;
use crate::ui::play_strip::StripInput;
use crate::ui::piano_roll::{Layer, TailHit, draw_folding_buttons, folding_hit, label, ruler};
use crate::ui::theme::{self, fade, ink};
use crate::ui::timeline::{self, Head, Time, hair_h, rounded, vline};
use iced::keyboard;
use iced::widget::canvas::{self, Action, Event, Fill, Frame, Geometry, LineCap, LineJoin, Path, Stroke, Style};
use iced::widget::text::Alignment;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

/// Two presses this close in time and space are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

/// What the pointer did; positions are canvas-local.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasInput {
    Press {
        at: Point,
        mods: Mods,
        double: bool,
    },
    Drag {
        at: Point,
        mods: Mods,
    },
    Release {
        at: Point,
    },
    /// `lines`: a mouse wheel's notches (else a trackpad's pixels); `mods` held.
    Wheel {
        at: Point,
        dx: f32,
        dy: f32,
        zoom: bool,
        lines: bool,
        mods: Mods,
    },
    /// A right press: canvas-local and in the window.
    Context {
        at: Point,
        window: Point,
    },
    /// One of the bar buttons right of the grid.
    Bars(BarStep),
    /// Their "+/−" toggle: the six shown or folded (a press elsewhere folds them).
    BarsOpen(bool),
    /// While a chord is dragged from the chord panel: the pointer over the grid (none: off it).
    ChordOver(Option<Point>),
    Resized(Size),
    /// A left press it did not take, with the select tool on (see `ui::margin`): where, clamped
    /// to the grid, and how far from it.
    Outside {
        at: Point,
        dist: f32,
        mods: Mods,
    },
    /// A marquee from `at` (a press in the margin it was nearest to).
    Marquee {
        at: Point,
        mods: Mods,
    },
    /// The shape under the pointer changed (for its tooltip).
    Hover(Option<usize>),
    /// A right press on the playhead's handle in the ruler, at this place in the window.
    HeadMenu { window: Point },
    /// The scissors on this shape's line pressed: it is linked no more (see `ui::links`).
    Unlink(usize),
    /// The pointer came onto a shape's scissors, or left them (for their tooltip).
    UnlinkTip(Option<usize>),
    /// The pointer came onto the playhead's handle or left it (for its tooltip).
    HeadTip(bool),
    /// The play strip in the margin (see `ui::play_strip`).
    Strip(crate::ui::play_strip::StripInput),
}

/// A note a code pattern made, in canvas terms (its degree in its instrument's scale, between
/// lines for a note off the scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GenMark {
    pub inst: usize,
    /// Start and end in beats.
    pub from: f64,
    pub to: f64,
    pub degree: f64,
}

/// A note on the canvas: one its shapes render (the quiet layer), or one sounding now, lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    pub inst: usize,
    /// Start and end in beats.
    pub from: f64,
    pub to: f64,
    /// Its degree at the pitch it sounds (fractional off the scale).
    pub degree: f64,
    /// The pitch it sounds (its colour by note).
    pub pitch: u8,
    /// How brightly it is lit (see `model::playing`); 0 in the quiet layer.
    pub level: f32,
}

#[derive(Default)]
pub struct Caches {
    pub paper: Layer,
    /// The quiet layer of the notes the shapes render.
    pub notes: Layer,
    pub shapes: Layer,
}

/// A physics tangent's ball path (see `app::physics`): its shape, the path (beats, degrees),
/// its colour, and whether its shape is the lone selected one (drawn brighter).
#[derive(Clone, Debug, PartialEq)]
pub struct BallPath {
    pub shape: usize,
    pub pts: Vec<crate::model::shapes::Pt>,
    pub color: Color,
    pub selected: bool,
    /// Its curve is the user's own (see `model::bend`): a small open ring by its start.
    pub edited: bool,
}

/// The open physics tangent's curve as bezier anchors on the canvas (beats, degrees; see
/// `app::bend`): its anchors as small dots in its colour, the selected one's handles.
#[derive(Clone, Debug, PartialEq)]
pub struct BendMarks {
    pub anchors: Vec<crate::model::shapes::Anchor>,
    pub color: Color,
    pub sel: Option<usize>,
}

/// Where an edited tangent's mark goes: just after its start `p` (screen; inside the grid for a
/// shape starting at the arrangement's start), on the side the path leaves (`toward`, a point
/// a little along it) clear of it.
pub fn badge_spot(p: Point, toward: Point) -> Point {
    Point::new(p.x + 5.0, if toward.y < p.y { p.y + 9.0 } else { p.y - 9.0 })
}

/// The mark's radius (and how near a press is on it).
pub const BADGE_R: f32 = 2.6;

pub struct Canvas<'a> {
    /// The shapes as they show: their offsets and scales applied (see `model::shape_xf`).
    pub shapes: std::borrow::Cow<'a, [Shape]>,
    /// The selected shapes moved or scaled away from their drawing: their drawing, as faint
    /// dashed ghosts.
    pub ghosts: Vec<Shape>,
    /// Autorepeat's ghosts (see `app::autorepeat`): copies where a tab puts them.
    pub repeats: Vec<Shape>,
    /// The physics tangents' ball paths to show (thin dashed glows; a ball on each under the
    /// playhead while playing).
    pub balls: Vec<BallPath>,
    /// The open tangent's anchors and handles, while it shows (see [`BendMarks`]).
    pub bend: Option<BendMarks>,
    /// The selected shapes, and the selected anchor of a lone selected shape.
    pub selected: &'a [usize],
    pub anchor: Option<usize>,
    /// The point subselection (shape, anchor): drawn filled, the rest of their shapes' points
    /// hollow.
    pub points: &'a [(usize, usize)],
    /// A marquee being dragged (corners).
    pub marquee: Option<(Point, Point)>,
    /// The knife's stroke being dragged (its ends).
    pub cut: Option<(Point, Point)>,
    /// The shape being drawn, and whether a curve is open (a rubber band follows the pointer).
    pub draft: Option<Shape>,
    pub curve_open: bool,
    pub view: CanvasView,
    pub time: Time,
    pub bars: i64,
    /// The six bar buttons shown under their toggle.
    pub bars_open: bool,
    /// How far down the bar buttons are moved (see `app::edge_handles::bars_shift`).
    pub bars_shift: f32,
    pub scale: ScaleMap,
    pub head: Head,
    /// Every note the shapes render, at the pitch it sounds: a quiet layer under the shapes.
    pub notes: Vec<Sounding>,
    /// The notes sounding now, lit.
    pub sounding: Vec<Sounding>,
    /// The notes code patterns made, in the pass sounding now (dotted outlines).
    pub generated: Vec<GenMark>,
    /// Per instrument: its shapes are curves for its pattern's `x` only (drawn fainter).
    pub curves: Vec<bool>,
    /// Per instrument: muted (its shapes drawn faded).
    pub muted: Vec<bool>,
    /// Per instrument: its shapes locked (drawn receded, not picked) or hidden (neither drawn
    /// nor picked; see `app::canvas_list`).
    pub locked: Vec<bool>,
    pub hidden: Vec<bool>,
    /// Per instrument: heard now (`Tangents::heard_track`): only those shapes light under the
    /// playhead.
    pub heard: Vec<bool>,
    /// Per instrument: its colour.
    pub colors: Vec<Color>,
    /// Colour by note (else by instrument), and per instrument its scale (its degrees' pitches).
    pub by_note: bool,
    /// The ghost notes' opacity, 0 to 1 (0: not drawn; see `model::theme::GHOST_DEFAULT`).
    pub ghost_opacity: f32,
    pub scales: Vec<ScaleMap>,
    pub active: usize,
    pub tool: CanvasTool,
    /// The grid step in beats while snapping is on.
    pub snap: Option<f64>,
    /// A readout by the pointer (a wave's frequency while it is drawn or its handle dragged).
    pub label: Option<(Point, String)>,
    pub caches: &'a Caches,
    pub margin: crate::ui::margin::Margin,
    /// Timing (see `ui::timing`): the rendered notes moved automatically (the shuffle,
    /// autotouch), each with its offset (ms), marked on its capsule; and which marks show. A
    /// shape's manual offset (`Shape::nudge_ms`) is marked at its start.
    pub timing: Vec<(Sounding, f32)>,
    pub marks: crate::model::timing::Marks,
    /// Modulation curves (see `Shape::mod_curve`): their colour, and whether the layer is
    /// locked and hidden (see `app::canvas_list`).
    pub curve_color: Color,
    /// The selection's colour: its box and the marquee (see `ThemePrefs::selection_colour`).
    pub sel_color: Color,
    pub curves_locked: bool,
    pub curves_hidden: bool,
    /// A chord being dragged in from the chord panel: the block it would make (drawn as ghost
    /// notes).
    pub ghost: Option<Shape>,
    /// A chord may be being dragged from the chord panel: the pointer's place over the grid is
    /// published ([`CanvasInput::ChordOver`]).
    pub chord_drag: bool,
    /// The selection is a group (its box gets corner brackets), and the shapes outside the group
    /// being edited inside (drawn dimmed; see `app::groups`).
    pub group_box: bool,
    pub dimmed: Vec<usize>,
    /// Canvas groups hidden, locked, and not heard (muted, or outside the soloed ones): their
    /// members as if their layer were (see `app::groups`).
    pub groups_hidden: Vec<u64>,
    pub groups_locked: Vec<u64>,
    pub groups_quiet: Vec<u64>,
    /// A stroke drawn on past the arrangement's end (see `app::wrap_draw`): the temporary grid
    /// extension shows, one arrangement long, with its wrapped part as a dashed ghost at the
    /// start. None at rest.
    pub wrap: Option<Wrap>,
    /// The play strip in the margin is on (see `ui::play_strip`).
    pub strip: bool,
    /// The notes played on it as a ghost (see `app::margin_play`); `played_past`: an earlier
    /// round's, fainter.
    pub played: Vec<Shape>,
    pub played_past: bool,
    /// The highlighted shapes' note handles (see `model::note_grips`), shown instead of a lone
    /// shape's anchors while ctrl is not held. None: a lone shape shows its anchors.
    pub note_grips: Option<Vec<Handle>>,
    /// The slides of those note handles (see `app::slides`): their stretches of the curve.
    pub slides: Vec<crate::model::note_grips::slide::SlideMark>,
    /// Where those shapes' notes removed by hand were (see `app::note_handles`): faint hollow
    /// rings (a double-click brings one back).
    pub removed: Vec<Pt>,
    /// The linked copies' lines (see `ui::links`).
    pub links: Vec<crate::ui::links::Group>,
    /// The knife's landmarks, while it is the tool (see [`KnifeMarks`]).
    pub knife: Option<KnifeMarks>,
}

/// What the knife cuts between (see `app::knife`), shown while it is the tool: the note
/// handles' places (`notes`) of the shapes that can be cut (`shapes`, places in the list); with
/// ctrl held their curve points instead. The shapes in `points` have no note handles: theirs
/// are their curve points either way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnifeMarks {
    pub notes: Vec<Pt>,
    pub points: Vec<usize>,
    pub shapes: Vec<usize>,
}

/// The temporary grid extension while a stroke is drawn on past the end.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrap {
    /// The part of the stroke past the end, where it will play: at the start.
    pub ghost: Option<Shape>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Hover {
    #[default]
    None,
    Ruler,
    /// On the playhead's handle in the ruler (see [`HEAD_HIT`]).
    Head,
    Bar(BarStep),
    /// On the bar buttons' "+/−" toggle.
    BarsToggle,
    /// On the scissors of this shape's line to its linked copies.
    Scissors(usize),
    /// On the grid; what the select tool would take hold of there.
    Grid(Pick),
}

#[derive(Default)]
pub struct Pointer {
    pressed: bool,
    hover: Hover,
    at: Option<Point>,
    mods: Mods,
    zoom: bool,
    /// What the press in progress took hold of.
    grip: Pick,
    size: Size,
    last_press: Option<(Instant, Point)>,
    /// The shape under the pointer, as last told (its tooltip).
    tip: Option<usize>,
    /// On the playhead's handle, as last told (its tooltip).
    head_tip: bool,
    /// The scissors under the pointer, as last told (their tooltip).
    scissors_tip: Option<usize>,
    /// A press on the play strip is held; the pointer is on the strip, as last told.
    strip: bool,
    strip_hover: bool,
}

impl Pointer {
    /// What the pointer came onto or left, told once (for its tooltip): the playhead's handle, a
    /// linked shape's scissors, or shape `tip`. None: nothing new.
    fn tip_action(&mut self, tip: Option<usize>) -> Option<Action<CanvasInput>> {
        let head = self.hover == Hover::Head;
        let scissors = if let Hover::Scissors(i) = self.hover { Some(i) } else { None };
        let news = if head != self.head_tip {
            CanvasInput::HeadTip(head)
        } else if scissors != self.scissors_tip {
            CanvasInput::UnlinkTip(scissors)
        } else if tip != self.tip {
            CanvasInput::Hover(tip)
        } else {
            return None;
        };
        (self.head_tip, self.scissors_tip, self.tip) = (head, scissors, tip);
        Some(Action::publish(news))
    }
}

/// A selected shape's handles (its anchors) at rest: a ring filled with the ground, its radius,
/// its line's width and strength. (In the dark the welcome wordmark's are drawn as these: see
/// `ui::wordmark`.)
pub const ANCHOR_R: f32 = 2.8;
pub const ANCHOR_W: f32 = 1.0;
pub const ANCHOR_A: f32 = 0.8;
/// The dot in a note handle's ring, at rest (points).
const NOTE_DOT: f32 = crate::ui::note_mark::DOT;
/// The dot at the end of a note handle's length line (its grip; before, a short upright bar).
pub const NOTE_END_DOT: f32 = 2.0;
/// How long (ticks) a note handle's dot takes to settle after its note began.
const LIT_FALL: f64 = 480.0;

/// How brightly a note handle's dot is lit with the playhead at `head` (ticks) and its note
/// sounding over `on` (from, to): nothing outside the note; full as it begins, settling to
/// half while it is held (so a long note still shows as sounding). The playhead alone decides
/// it: nothing is animated at rest.
pub fn lit(head: i64, on: (i64, i64)) -> f32 {
    if head < on.0 || head >= on.1 {
        return 0.0;
    }
    0.5 + 0.5 * (-((head - on.0) as f64) / LIT_FALL).exp() as f32
}

/// How far either side of the playhead a press in the ruler is on its handle (points): wider
/// than the small triangle, so it is easy to hit.
pub const HEAD_HIT: f32 = 7.0;

fn hash_of(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

/// Hashes shapes by their numbers' bits (they hold floats).
pub fn hash_shapes(shapes: &[Shape], h: &mut impl Hasher) {
    for s in shapes {
        s.inst.hash(h);
        for a in &s.anchors {
            for p in [Some(a.at), a.h_in, a.h_out].into_iter().flatten() {
                (p.t.to_bits(), p.d.to_bits()).hash(h);
            }
            (a.h_in.is_some(), a.h_out.is_some()).hash(h);
            a.note.map(|m| (m.start, m.nudge_ms.map(f32::to_bits), m.len.map(f64::to_bits), m.accidental, m.slide_in.map(f64::to_bits), m.slide_out.map(f64::to_bits), m.removed)).hash(h);
        }
        if let Some(i) = &s.ink {
            (i.amount.to_bits(), i.nib.map(f32::to_bits), i.aspect.to_bits()).hash(h);
            i.speed.iter().for_each(|v| v.to_bits().hash(h));
        }
        s.nudge_ms.map(f32::to_bits).hash(h);
        (s.mod_curve, s.wrap, &s.group, s.per_step, &s.grid, s.euclid, s.free, s.silent).hash(h);
        if let Some(b) = &s.block {
            (b.steps, b.skew.to_bits(), b.roll.to_bits()).hash(h);
            b.chord.as_ref().map(|c| (&c.pitches, c.at.to_bits())).hash(h);
            b.voices.iter().map(|v| v.map(|v| (v.at.to_bits(), v.free))).for_each(|v| v.hash(h));
        }
    }
}

/// The degree on the path at time `t`, reached latest along it (as the renderer reads it).
pub fn degree_on(shape: &Shape, t: f64) -> Option<f64> {
    let pts = shape.flatten();
    if let [only] = pts.as_slice() {
        return ((only.t - t).abs() < 1e-9).then_some(only.d);
    }
    pts.windows(2).rev().find(|w| w[0].t.min(w[1].t) <= t && t <= w[0].t.max(w[1].t)).map(|w| {
        let dt = w[1].t - w[0].t;
        if dt.abs() < 1e-12 { w[1].d } else { w[0].d + (w[1].d - w[0].d) * (t - w[0].t) / dt }
    })
}

fn polyline(pts: &[Point]) -> Path {
    Path::new(|b| {
        for (i, p) in pts.iter().enumerate() {
            if i == 0 {
                b.move_to(*p);
            } else {
                b.line_to(*p);
            }
        }
    })
}

/// The quiet layer's contrast against the background: (fill, edge), the active instrument's and
/// the others'. About what the old violet ghosts had (edge 2.5:1, fill 1.2:1), a little under, so
/// the shapes stay the figure; now the same in every colour.
const NOTE_ACTIVE: (f32, f32) = (1.15, 2.0);
const NOTE_OTHER: (f32, f32) = (1.07, 1.5);

/// What a stroke is painted with at an alpha: one colour faded, or a gradient with its stops
/// faded.
type Ink<'a> = &'a dyn Fn(f32) -> Style;

fn filled(style: Style) -> Fill {
    Fill { style, ..Fill::default() }
}

/// A glowing vector stroke: wide faint strokes under a thin bright core. `level` 1 is the
/// resting look; more is brighter (selected, hovered, under the playhead).
fn glow(f: &mut Frame, pts: &[Point], ink: Ink<'_>, level: f32, alpha: f32) {
    let style = |w: f32, a: f32| Stroke {
        width: w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        style: ink((a * alpha).min(1.0)),
        ..Stroke::default()
    };
    if let [p] = pts {
        let g = theme::glow();
        for (r, a) in [(6.0, 0.06 * g), (3.8, 0.14 * level * g), (2.2, 0.9)] {
            f.fill(&Path::circle(*p, r), filled(ink((a * alpha).min(1.0))));
        }
        return;
    }
    let path = polyline(pts);
    let g = theme::glow();
    for (w, a) in [(10.0, 0.035 * level * g), (5.5, 0.075 * level * g), (3.0, 0.16 * level * g), (1.4, 0.92)] {
        f.stroke(&path, style(w, a));
    }
    if level > 1.2 {
        f.stroke(&path, style(1.0, 0.5 * (level - 1.0)).with_color(fade(theme::text(), 0.5 * (level - 1.0) * alpha)));
    }
}

/// A group's box: dashed corner brackets a little outside its handles.
fn group_brackets(f: &mut Frame, r: &Rect) {
    let g = r.grown(crate::model::transform::BOX_PAD + 5.0);
    let (x0, y0, x1, y1) = (g.x0 as f32, g.y0 as f32, g.x1 as f32, g.y1 as f32);
    let arm = 14.0_f32.min((x1 - x0) / 3.0).min((y1 - y0) / 3.0);
    let dash = canvas::LineDash { segments: &[3.0, 2.0], offset: 0 };
    let stroke = Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(fade(theme::accent(), 0.85)) };
    for (cx, cy, sx, sy) in [(x0, y0, 1.0, 1.0), (x1, y0, -1.0, 1.0), (x1, y1, -1.0, -1.0), (x0, y1, 1.0, -1.0)] {
        let path = Path::new(|b| {
            b.move_to(Point::new(cx + sx * arm, cy));
            b.line_to(Point::new(cx, cy));
            b.line_to(Point::new(cx, cy + sy * arm));
        });
        f.stroke(&path, stroke);
    }
}

/// A modulation curve: a soft glow under a line of bright dots, in `c`.
fn curve_dots(f: &mut Frame, pts: &[Point], c: Color, level: f32, alpha: f32) {
    if pts.len() < 2 {
        return glow(f, pts, &|a| Style::Solid(fade(c, a)), level, alpha);
    }
    let path = polyline(pts);
    let g = theme::glow();
    let wide = |w: f32, a: f32| Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_color(fade(c, (a * alpha).min(1.0))) };
    for (w, a) in [(9.0, 0.03 * level * g), (4.5, 0.07 * level * g)] {
        f.stroke(&path, wide(w, a));
    }
    let dots = canvas::LineDash { segments: &[0.01, 4.5], offset: 0 };
    let core = if level > 1.2 { 2.6 } else { 2.0 };
    f.stroke(&path, Stroke { line_dash: dots, ..wide(core, 0.95) });
}

/// A band along `pts`, `ws` wide at each (screen points), its ends round: a variable-width
/// stroke as one fill (no overlaps, so translucent layers stay even).
fn ribbon(pts: &[Point], ws: &[f32]) -> Path {
    // Points a hair apart only.
    let mut keep: Vec<(Point, f32)> = Vec::with_capacity(pts.len());
    for (p, w) in pts.iter().zip(ws) {
        if keep.last().is_none_or(|(q, _)| q.distance(*p) > 0.05) {
            keep.push((*p, *w));
        }
    }
    let n = keep.len();
    let normal = |i: usize| {
        let (a, b) = (keep[i.saturating_sub(1)].0, keep[(i + 1).min(n - 1)].0);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = dx.hypot(dy).max(1e-6);
        (-dy / l, dx / l)
    };
    Path::new(|b| {
        if n < 2 {
            if let Some((p, w)) = keep.first() {
                b.circle(*p, w / 2.0);
            }
            return;
        }
        let side = |i: usize, k: f32| {
            let (nx, ny) = normal(i);
            let (p, w) = keep[i];
            Point::new(p.x + k * nx * w / 2.0, p.y + k * ny * w / 2.0)
        };
        // Half a turn round an end, from one side to the other (`turn`: half a turn more at
        // the start, which is gone round from the right side).
        let cap = |b: &mut canvas::path::Builder, i: usize, turn: f32| {
            let (nx, ny) = normal(i);
            let (p, w) = keep[i];
            let a0 = ny.atan2(nx) + turn;
            for k in 1..8 {
                let a = a0 - std::f32::consts::PI * k as f32 / 8.0;
                b.line_to(Point::new(p.x + a.cos() * w / 2.0, p.y + a.sin() * w / 2.0));
            }
        };
        b.move_to(side(0, 1.0));
        for i in 1..n {
            b.line_to(side(i, 1.0));
        }
        cap(b, n - 1, 0.0);
        for i in (0..n).rev() {
            b.line_to(side(i, -1.0));
        }
        cap(b, 0, std::f32::consts::PI);
        b.close();
    })
}

/// [`glow`] for a stroke with ink (see `model::ink`): each layer as wide as the plain stroke's
/// plus what the thickness `thick` (at each point) adds to its core.
fn glow_ink(f: &mut Frame, pts: &[Point], thick: &[f32], ink: Ink<'_>, level: f32, alpha: f32) {
    let g = theme::glow();
    let core: Vec<f32> = thick.iter().map(|e| crate::model::ink::width(*e)).collect();
    for (w, a) in [(10.0, 0.035 * level * g), (5.5, 0.075 * level * g), (3.0, 0.16 * level * g), (1.4, 0.92)] {
        let ws: Vec<f32> = core.iter().map(|c| w + (c - crate::model::ink::CORE)).collect();
        f.fill(&ribbon(pts, &ws), filled(ink((a * alpha).min(1.0))));
    }
    if level > 1.2 {
        let ws: Vec<f32> = core.iter().map(|c| c * 0.7).collect();
        f.fill(&ribbon(pts, &ws), fade(theme::text(), 0.5 * (level - 1.0) * alpha));
    }
}

/// Degrees per band of a stroke painted by note: a gradient holds eight stops, one every half
/// degree.
const BAND: i64 = 3;

impl Canvas<'_> {
    /// Shape `s` drawn glowing (as wide as its ink makes it, if it has any that shows) in its
    /// instrument's colour, or by note through its pitches' colours; `clip` is the frame's clip
    /// (the bands' clips are cut to it).
    fn stroke_shape(&self, f: &mut Frame, s: &Shape, level: f32, alpha: f32, clip: Rectangle) {
        if s.mod_curve {
            return curve_dots(f, &self.screen(s), self.curve_color, level, alpha);
        }
        let Some(b) = &s.block else {
            // A shape that goes round the arrangement's end: each part of it where it plays,
            // nothing of it outside the arrangement.
            if s.wrap && self.view.wrap > 0.0 {
                let (x0, x1) = (self.view.x_of(0.0).max(clip.x), self.view.x_of(self.view.wrap).min(clip.x + clip.width));
                let inside = Rectangle::new(Point::new(x0, clip.y), Size::new((x1 - x0).max(0.0), clip.height));
                let px = f64::from(self.view.vp.px_per_beat);
                for turn in crate::model::render::turns_of(&s.flatten(), true, self.view.wrap) {
                    self.stroke_path(f, s, level, alpha, inside, Some(-(turn * px) as f32));
                }
                return;
            }
            return self.stroke_path(f, s, level, alpha, clip, None);
        };
        self.block_container(f, s, level, alpha);
        self.block_rows(f, s.inst, b, level, alpha, false);
    }

    /// A block chord's container (its box, skewed or turned as the shape is): only its notes are
    /// in colour, the box a fine dotted line in the selection box's quiet grey (see
    /// [`box_marks`]), a little fainter and thinner so a selection still reads as one; a touch
    /// brighter under the pointer, selected or under the playhead (`level` over 1). The dots are
    /// in screen points, the same at every zoom.
    fn block_container(&self, f: &mut Frame, s: &Shape, level: f32, alpha: f32) {
        let pts = self.screen(s);
        let Some(first) = pts.first() else { return };
        let mut b = canvas::path::Builder::new();
        b.move_to(*first);
        for p in &pts[1..] {
            b.line_to(*p);
        }
        let a = if level > 1.2 { 0.34 } else { 0.22 };
        let dots = canvas::LineDash { segments: &[1.0, 3.0], offset: 0 };
        f.stroke(&b.build(), Stroke { line_dash: dots, ..Stroke::default().with_width(1.0).with_color(fade(theme::text(), a * alpha)) });
    }

    /// A transformed shape's drawing (see `model::shape_xf`): a thin dashed line, faint, in its
    /// colour.
    fn ghost_outline(&self, f: &mut Frame, s: &Shape) {
        let pts = self.screen(s);
        if pts.len() < 2 {
            return;
        }
        let c = if s.mod_curve { self.curve_color } else { self.color(s.inst) };
        let mut b = canvas::path::Builder::new();
        b.move_to(pts[0]);
        for p in &pts[1..] {
            b.line_to(*p);
        }
        let dash = canvas::LineDash { segments: &[3.0, 4.0], offset: 0 };
        f.stroke(&b.build(), Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(fade(c, 0.55 * self.alpha_shape(s))) });
    }

    /// An autorepeat ghost: the shape's path (a block chord's box), dashed and faintly glowing
    /// in its colour.
    fn repeat_outline(&self, f: &mut Frame, s: &Shape) {
        let c = if s.mod_curve { self.curve_color } else { self.color(s.inst) };
        if let Some(b) = &s.block {
            let (a, z) = (self.view.to_screen(Pt::new(b.t0, b.d1)), self.view.to_screen(Pt::new(b.t1, b.d0)));
            let r = iced::Rectangle { x: a.0.min(z.0), y: a.1.min(z.1), width: (z.0 - a.0).abs(), height: (z.1 - a.1).abs().max(4.0) };
            crate::ui::autorepeat::ghost_rect(f, r, c);
            return;
        }
        let pts = self.screen(s);
        if pts.len() < 2 {
            return;
        }
        let mut b = canvas::path::Builder::new();
        b.move_to(pts[0]);
        for p in &pts[1..] {
            b.line_to(*p);
        }
        crate::ui::autorepeat::ghost_path(f, &b.build(), c);
    }

    /// A block chord's notes: a glowing row across it for each, in its note's colour (by note)
    /// or the instrument's; `ghost`: as the ghost notes of a chord being dropped (soft capsules).
    fn block_rows(&self, f: &mut Frame, inst: usize, b: &crate::model::block::Block, level: f32, alpha: f32, ghost: bool) {
        let scale = self.scales.get(inst).unwrap_or(&self.scale);
        let row_h = (self.view.y_of(0.0) - self.view.y_of(1.0)).abs();
        for r in b.rows(scale, self.time.steps.beats()) {
            let y = self.view.y_of(r.degree);
            let (x0, x1) = (self.view.x_of(r.from), self.view.x_of(r.to));
            let c = match self.scales.get(inst) {
                Some(sc) if self.by_note => crate::ui::note_colour::at_degree(sc, r.degree),
                _ => self.color(inst),
            };
            if ghost {
                let h = (row_h * 0.7).clamp(3.0, 12.0);
                let rect = Rectangle { x: x0, y: y - h / 2.0, width: (x1 - x0).max(1.0), height: h };
                rounded(f, rect, h / 2.0, fade(c, 0.12 * alpha));
                let dash = canvas::LineDash { segments: &[4.0, 3.0], offset: 0 };
                f.stroke(
                    &Path::rounded_rectangle(Point::new(rect.x, rect.y), rect.size(), (h / 2.0).into()),
                    Stroke { line_dash: dash, ..Stroke::default().with_width(1.2).with_color(fade(c, 0.85 * alpha)) },
                );
                continue;
            }
            let inset = 3.0_f32.min((x1 - x0) / 4.0);
            glow(f, &[Point::new(x0 + inset, y), Point::new(x1 - inset, y)], &|a| Style::Solid(fade(c, a)), level * 0.8, alpha * 0.85);
        }
    }

    /// A shape's path as a glowing stroke (see [`Canvas::stroke_shape`]).
    fn stroke_path(&self, f: &mut Frame, s: &Shape, level: f32, alpha: f32, clip: Rectangle, round: Option<f32>) {
        let mut pts = self.screen(s);
        // A part of a shape that goes round: moved to where it plays, cut to `clip`.
        if let Some(dx) = round {
            pts.iter_mut().for_each(|p| p.x += dx);
        }
        let thick = crate::model::ink::along(s).filter(|t| t.len() == pts.len());
        let draw = |f: &mut Frame, ink: Ink<'_>| match &thick {
            Some(t) => glow_ink(f, &pts, t, ink, level, alpha),
            None => glow(f, &pts, ink, level, alpha),
        };
        let Some(scale) = self.scales.get(s.inst).filter(|_| self.by_note) else {
            let c = self.color(s.inst);
            if round.is_some() {
                return f.with_clip(clip, |f| draw(f, &|a| Style::Solid(fade(c, a))));
            }
            return draw(f, &|a| Style::Solid(fade(c, a)));
        };
        if pts.is_empty() {
            return;
        }
        // Each band of degrees the glow reaches: a vertical gradient through its colours.
        let pad = 6.0 + thick.as_ref().map_or(0.0, |t| t.iter().fold(0.0f32, |m, e| m.max(crate::model::ink::width(*e))));
        let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
        let (top, bottom) = (self.view.d_at(y0 - pad), self.view.d_at(y1 + pad));
        let (k0, k1) = ((bottom.min(top).floor() as i64).div_euclid(BAND), (bottom.max(top).floor() as i64).div_euclid(BAND));
        for k in k0..=k1 {
            let d0 = (k * BAND) as f64;
            let (ya, yb) = (self.view.y_of(d0), self.view.y_of(d0 + BAND as f64));
            let band = Rectangle { x: clip.x, y: ya.min(yb).floor(), width: clip.width, height: (ya.max(yb).floor() - ya.min(yb).floor()).max(0.0) };
            let Some(cut) = band.intersection(&clip) else { continue };
            let stops: Vec<Color> = (0..=2 * BAND).map(|i| crate::ui::note_colour::at_degree(scale, d0 + i as f64 / 2.0)).collect();
            let n = stops.len() as f32 - 1.0;
            let ink = |a: f32| {
                let g = stops
                    .iter()
                    .enumerate()
                    .fold(canvas::gradient::Linear::new(Point::new(0.0, ya), Point::new(0.0, yb)), |g, (i, c)| g.add_stop(i as f32 / n, fade(*c, a)));
                Style::Gradient(canvas::Gradient::Linear(g))
            };
            f.with_clip(cut, |f| draw(f, &ink));
        }
    }

    /// By note: a small bead of the instrument's colour where shape `s` starts (whose it is).
    /// A block chord's in the container's grey (only its notes are in colour).
    fn start_bead(&self, f: &mut Frame, s: &Shape, alpha: f32) {
        let Some(p) = s.flatten().first().map(|p| self.at(*p)) else { return };
        let c = if s.block.is_some() { fade(theme::text(), 0.4) } else { self.color(s.inst) };
        f.fill(&Path::circle(p, 3.4), fade(theme::background(), 0.85 * alpha));
        f.fill(&Path::circle(p, 2.3), fade(c, alpha));
    }

    /// The colour of instrument `inst` at degree `d`: its own, or by note.
    fn color_at(&self, inst: usize, d: f64) -> Color {
        match self.scales.get(inst).filter(|_| self.by_note) {
            Some(scale) => crate::ui::note_colour::at_degree(scale, d),
            None => self.color(inst),
        }
    }

    /// Instrument `i`'s colour.
    fn color(&self, i: usize) -> Color {
        self.colors.get(i).copied().unwrap_or_else(|| theme::instrument(i))
    }

    fn screen(&self, shape: &Shape) -> Vec<Point> {
        shape.flatten().into_iter().map(|p| self.at(p)).collect()
    }

    fn at(&self, p: Pt) -> Point {
        let (x, y) = self.view.to_screen(p);
        Point::new(x, y)
    }

    /// The selection's handle at `p`, if one is drawn there (see [`Pick::is_grip`]); the open
    /// tangent's first.
    fn grip_at(&self, p: Point, ctrl: bool) -> Option<Pick> {
        if self.selected.is_empty() {
            return None;
        }
        // With a drawing tool only the note handles are taken.
        if self.tool != CanvasTool::Select {
            return self.notes_shown(ctrl).and_then(|n| crate::model::canvas::note_under(self.view, n, (p.x, p.y)));
        }
        if let Some(b) = &self.bend
            && let Some((i, side)) = crate::model::bend::grip_under(&b.anchors, b.sel, (p.x, p.y), crate::model::canvas::GRIP_TOL, |q| self.view.to_screen(q))
        {
            return Some(Pick::Bend(i, side));
        }
        Some(pick_notes(self.view, &self.shapes, self.selected, self.anchor, (p.x, p.y), |s| self.usable(s), self.notes_shown(ctrl))).filter(|g| g.is_grip())
    }

    /// The note handles while they show (ctrl held: the anchors instead).
    fn notes_shown(&self, ctrl: bool) -> Option<&[Handle]> {
        self.note_grips.as_deref().filter(|_| !ctrl && self.tool != CanvasTool::Knife)
    }

    /// Note handle `h`: the line to its note's end with the grip there, its ring and the dot
    /// in it; `hot` brightens the ring (1) or the end grip (2) under the pointer, `held` the
    /// one dragged.
    fn draw_note_handle(&self, f: &mut Frame, h: &Handle, hot: u8, held: bool) {
        let p = self.at(h.at);
        self.draw_slide_handles(f, h, None);
        let (ex, ey) = crate::model::canvas::note_end(self.view, h);
        let end = Point::new(ex, ey);
        let a = if hot == 2 { 0.95 } else { 0.5 };
        let line = Stroke::default().with_width(1.0).with_color(fade(theme::text(), a));
        // Over a ground of its own, so it reads on the stroke and the notes under it.
        let under = Stroke::default().with_width(3.0).with_color(fade(theme::background(), 0.6));
        let from = Point::new(p.x + crate::ui::note_mark::RING_R, p.y);
        f.stroke(&Path::line(from, end), under);
        f.stroke(&Path::line(from, end), line);
        // The length's grip: a little dot on its ground.
        let r = if hot == 2 { NOTE_END_DOT + 0.6 } else { NOTE_END_DOT };
        f.fill(&Path::circle(end, r + 1.0), fade(theme::background(), 0.6));
        f.fill(&Path::circle(end, r), fade(theme::text(), if hot == 2 { 1.0 } else { 0.78 }));
        let ring = crate::ui::ring::Ring { hot: hot == 1, held: held && hot == 1, dim: false };
        crate::ui::ring::draw_w(f, p, crate::ui::note_mark::RING_R, crate::ui::note_mark::RING_W, ring);
        // In it the dot, or its accidental's triangle, off the centre by its own timing; round
        // it the colour ring of a note off the scale (see `ui::note_mark`).
        crate::ui::note_mark::draw(f, p, crate::ui::note_mark::mark(h.acc, h.off, h.nudge), hot == 1);
    }

    /// A removed note's place: a faint hollow ring on its ground, the size of a handle's.
    fn draw_removed(&self, f: &mut Frame, at: Pt) {
        let p = self.at(at);
        let r = crate::ui::note_mark::RING_R;
        f.fill(&Path::circle(p, r + 1.0), fade(theme::background(), 0.75));
        f.stroke(&Path::circle(p, r), Stroke::default().with_width(1.0).with_color(fade(theme::text(), 0.38)));
    }

    /// The slides' stretches of the curve (see `app::slides`): a thin line over the path in the
    /// slide's colour (the warning tone where another note bends with it), the parts held at
    /// the bend range in the error colour.
    fn draw_slides(&self, f: &mut Frame) {
        for m in &self.slides {
            let pts: Vec<Point> = m.pts.iter().map(|p| self.at(*p)).collect();
            if pts.len() < 2 {
                continue;
            }
            let ink = if m.warn { theme::slide_warn() } else { theme::slide() };
            // A lit wire over the path: a wide glow in the slide's colour, a thin bright core.
            f.stroke(&polyline(&pts), Stroke::default().with_width(7.0).with_color(fade(ink, 0.22)));
            f.stroke(&polyline(&pts), Stroke::default().with_width(2.5).with_color(ink));
            f.stroke(&polyline(&pts), Stroke::default().with_width(0.8).with_color(fade(theme::text(), 0.85)));
            for c in &m.clamped {
                let c: Vec<Point> = c.iter().map(|p| self.at(*p)).collect();
                if c.len() >= 2 {
                    f.stroke(&polyline(&c), Stroke::default().with_width(3.0).with_color(theme::error()));
                }
            }
        }
    }

    /// Note handle `h`'s two slide handles (see `app::slides`): at rest short arcs hugging its
    /// ring below it, left and right; a slide's at its stretch's far end, a short tick across
    /// the path. `hot`: the one under the pointer, brighter.
    fn draw_slide_handles(&self, f: &mut Frame, h: &Handle, hot: Option<crate::model::note_grips::slide::SlideSide>) {
        use crate::model::canvas::{SLIDE_DEG, SLIDE_R, slide_spot};
        use crate::model::note_grips::slide::SlideSide;
        let k = self.note_grips.as_deref().and_then(|n| n.iter().position(|x| x == h));
        let p = self.at(h.at);
        for side in [SlideSide::In, SlideSide::Out] {
            let i = side.index();
            let warn = k.is_some_and(|k| self.slides.iter().any(|m| m.handle == k && m.side == i && m.warn));
            let ink = fade(if warn { theme::slide_warn() } else { theme::slide() }, if hot == Some(side) { 1.0 } else { 0.8 });
            let w = if hot == Some(side) { 2.0 } else { 1.5 };
            let (x, y) = slide_spot(self.view, h, side);
            if h.ends[i].is_some() {
                // A hair from the stretch's end on the path down to a short bar: the handle.
                let top = y - crate::model::canvas::SLIDE_END_DROP;
                f.stroke(&Path::line(Point::new(x, top + 2.0), Point::new(x, y - 3.0)), Stroke::default().with_width(1.0).with_color(fade(ink, 0.45)));
                f.stroke(&Path::line(Point::new(x - 4.0, y), Point::new(x + 4.0, y)), Stroke::default().with_width(w + 0.5).with_color(ink));
            } else {
                let mid = std::f32::consts::FRAC_PI_2 + SLIDE_DEG.to_radians() * if i == 0 { 1.0 } else { -1.0 };
                let half = 0.26;
                let arc = Path::new(|b| {
                    b.arc(iced::widget::canvas::path::Arc {
                        center: p,
                        radius: SLIDE_R,
                        start_angle: iced::Radians(mid - half),
                        end_angle: iced::Radians(mid + half),
                    });
                });
                f.stroke(&arc, Stroke::default().with_width(w).with_color(ink));
            }
        }
    }

    /// While the arrangement plays: the dot of each note handle whose note sounds now, grown
    /// and lit (see [`lit`]).
    fn draw_lit_notes(&self, f: &mut Frame, state: &Pointer) {
        if !self.head.playing {
            return;
        }
        for h in self.notes_shown(state.mods.ctrl).into_iter().flatten() {
            let level = lit(self.head.ticks, h.on);
            if level <= 0.0 {
                continue;
            }
            // (Where its mark is: off the centre by its own timing.)
            let m = crate::ui::note_mark::mark(h.acc, h.off, h.nudge);
            let p = m.centre(self.at(h.at));
            f.fill(&Path::circle(p, NOTE_DOT + 4.6 * level), fade(theme::accent(), 0.3 * level));
            f.fill(&Path::circle(p, NOTE_DOT + 2.2 * level), fade(theme::accent(), 0.5 + 0.5 * level));
            match m.glyph {
                crate::ui::note_mark::Glyph::Dot => f.fill(&Path::circle(p, NOTE_DOT + 0.6 * level), theme::text()),
                g => crate::ui::note_mark::glyph(f, g, p, theme::text()),
            }
        }
    }

    fn hover_at(&self, p: Point, size: Size, ctrl: bool) -> Hover {
        // A handle first, wherever it is drawn (in the gutter, the ruler, by the bar buttons).
        if let Some(g) = self.grip_at(p, ctrl) {
            return Hover::Grid(g);
        }
        match folding_hit(size, self.bars_shift, self.bars_open, p).filter(|_| self.wrap.is_none()) {
            Some(TailHit::Toggle) => return Hover::BarsToggle,
            Some(TailHit::Step(step)) => return Hover::Bar(step),
            None => {}
        }
        if p.x > timeline::right(size.width) || p.x < GUTTER {
            return Hover::None;
        }
        if p.y < RULER_H {
            return if self.on_head(p, size) { Hover::Head } else { Hover::Ruler };
        }
        let v = self.view;
        if self.tool == CanvasTool::Select {
            if let Some(i) = crate::ui::links::scissors_at(&self.links, p) {
                return Hover::Scissors(i);
            }
            // A block chord's inner note: its voice is dragged up or down.
            if let Some((i, k)) = self.voice_at(p) {
                return Hover::Grid(Pick::Voice(i, k));
            }
            return Hover::Grid(pick_notes(v, &self.shapes, self.selected, self.anchor, (p.x, p.y), |s| self.usable(s), self.notes_shown(ctrl)));
        }
        Hover::Grid(crate::model::canvas::hit(v, &self.shapes, (p.x, p.y), |s| self.usable(s)).map_or(Pick::Empty, Pick::Shape))
    }

    /// The block chord's inner voice under `p` (see `model::canvas::voice_under`).
    fn voice_at(&self, p: Point) -> Option<(usize, usize)> {
        crate::model::canvas::voice_under(self.view, &self.shapes, &self.scales, &self.scale, self.time.steps.beats(), (p.x, p.y), |s| self.usable(s))
    }

    /// The inner voice the pointer is on or drags: its row brighter, a soft band behind it.
    fn draw_hot_voice(&self, f: &mut Frame, i: usize, k: usize) {
        let Some((s, b)) = self.shapes.get(i).and_then(|s| Some((s, s.block.as_deref()?))) else { return };
        let scale = self.scales.get(s.inst).unwrap_or(&self.scale);
        let Some((_, r)) = b.voice_rows(scale, self.time.steps.beats()).into_iter().find(|(v, _)| *v == k) else { return };
        let (x0, x1, y) = (self.view.x_of(r.from), self.view.x_of(r.to), self.view.y_of(r.degree));
        let c = self.color_at(s.inst, r.degree);
        let h = (self.view.row_h * 0.8).clamp(4.0, 12.0);
        rounded(f, Rectangle { x: x0, y: y - h / 2.0, width: (x1 - x0).max(1.0), height: h }, h / 2.0, fade(c, 0.16));
        let inset = 3.0_f32.min((x1 - x0) / 4.0);
        glow(f, &[Point::new(x0 + inset, y), Point::new(x1 - inset, y)], &|a| Style::Solid(fade(c, a)), 1.8, self.alpha_of(s.inst));
        // Up and down: two small chevrons over and under its middle.
        let (mx, gap, w) = ((x0 + x1) / 2.0, h / 2.0 + 3.0, 3.5);
        let ink = Stroke::default().with_width(1.2).with_color(fade(theme::text(), 0.8)).with_line_cap(LineCap::Round);
        for dir in [-1.0_f32, 1.0] {
            let tip = y + dir * (gap + w);
            f.stroke(&polyline(&[Point::new(mx - w, tip - dir * w), Point::new(mx, tip), Point::new(mx + w, tip - dir * w)]), ink);
        }
    }

    /// A press it does not take: a margin marquee's candidate while the select tool is on.
    fn outside(&self, local: Point, size: Size, mods: Mods) -> Option<Action<CanvasInput>> {
        let grid = grid_rect(size);
        self.margin.armed.then(|| Action::publish(CanvasInput::Outside { at: margin::clamp(local, grid), dist: margin::distance(local, grid), mods }))
    }

    /// The lone selected shape (its anchors are shown).
    fn lone(&self) -> Option<&Shape> {
        match self.selected {
            [i] if self.tool == CanvasTool::Select => self.shapes.get(*i),
            _ => None,
        }
    }

    fn alpha_of(&self, inst: usize) -> f32 {
        let muted = if self.muted.get(inst).copied().unwrap_or(false) { 0.45 } else { 1.0 };
        let locked = if self.locked.get(inst).copied().unwrap_or(false) { 0.5 } else { 1.0 };
        muted * locked
    }

    fn hidden(&self, inst: usize) -> bool {
        self.hidden.get(inst).copied().unwrap_or(false)
    }

    /// Whether shape `s` is not drawn (its layer hidden: its instrument's, or the curves').
    fn hides(&self, s: &Shape) -> bool {
        let layer = if s.mod_curve { self.curves_hidden } else { self.hidden(s.inst) };
        layer || s.group.iter().any(|g| self.groups_hidden.contains(g))
    }

    /// How strongly a shape's groups let it be drawn (locked or not heard: receding).
    fn alpha_groups(&self, s: &Shape) -> f32 {
        if s.group.iter().any(|g| self.groups_locked.contains(g) || self.groups_quiet.contains(g)) { 0.5 } else { 1.0 }
    }

    /// How strongly shape `s` is drawn (its layer muted or locked recedes).
    fn alpha_shape(&self, s: &Shape) -> f32 {
        let layer = if s.mod_curve {
            if self.curves_locked { 0.5 } else { 1.0 }
        } else {
            self.alpha_of(s.inst)
        };
        layer * self.alpha_groups(s)
    }

    /// Whether shape `s` may be picked (its layer neither locked nor hidden).
    fn usable(&self, s: &Shape) -> bool {
        if s.group.iter().any(|g| self.groups_hidden.contains(g) || self.groups_locked.contains(g)) {
            return false;
        }
        if s.mod_curve {
            return !self.curves_hidden && !self.curves_locked;
        }
        !self.hidden(s.inst) && !self.locked.get(s.inst).copied().unwrap_or(false)
    }

    fn visible_degrees(&self, height: f32) -> std::ops::RangeInclusive<i64> {
        let lo = (self.view.d_at(height).floor() as i64).max(self.view.bottom());
        let hi = (self.view.d_at(RULER_H).ceil() as i64).min(self.view.top());
        lo..=hi
    }

    fn name_of(&self, d: i64) -> Option<String> {
        self.scale.pitch(d).map(crate::model::scales::pitch_name)
    }

    /// The paper: the time grid, the root lines (labelled) and the fainter fifths and fourths,
    /// the gutter edge and the ruler.
    fn draw_paper(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            timeline::grid(f, &self.time, area.y, size.height, size.width);
            for d in self.visible_degrees(size.height) {
                let c = match self.scale.rank(d) {
                    (true, _) => theme::canvas_root(),
                    (_, true) => theme::canvas_fifth(),
                    _ => continue,
                };
                hair_h(f, self.view.y_of(d as f64), GUTTER, timeline::right(size.width), c);
            }
        });
        let gutter = Rectangle { x: 0.0, y: RULER_H, width: GUTTER, height: size.height - RULER_H };
        f.with_clip(gutter, |f| {
            for d in self.visible_degrees(size.height).filter(|d| self.scale.rank(*d).0) {
                if let Some(name) = self.name_of(d) {
                    label(f, &name, Point::new(GUTTER - 10.0, self.view.y_of(d as f64)), 9.5, theme::text_faint(), Alignment::Right);
                }
            }
            if self.strip {
                crate::ui::play_strip::draw_rest(f, &self.view, &self.scale, self.visible_degrees(size.height));
            }
        });
        timeline::gutter(f, RULER_H, size.height);
        ruler(f, &self.time, self.bars, size);
    }

    fn draw_shapes(&self, f: &mut Frame, size: Size, notes: Option<&[Handle]>, ctrl: bool) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            // A shape that is only a curve for its pattern's x is drawn thinner and fainter.
            let curve = |inst: usize| if self.curves.get(inst).copied().unwrap_or(false) { 0.5 } else { 1.0 };
            for (i, s) in self.shapes.iter().enumerate().filter(|(_, s)| !self.hides(s)) {
                if !self.selected.contains(&i) {
                    let dim = if self.dimmed.contains(&i) { 0.3 } else { 1.0 };
                    self.stroke_shape(f, s, curve(s.inst), self.alpha_shape(s) * curve(s.inst) * dim, area);
                }
            }
            for g in &self.ghosts {
                self.ghost_outline(f, g);
            }
            for g in &self.repeats {
                self.repeat_outline(f, g);
            }
            for s in self.selected.iter().filter_map(|i| self.shapes.get(*i)) {
                self.stroke_shape(f, s, 1.7, self.alpha_shape(s) * curve(s.inst).max(0.75), area);
            }
            if self.by_note {
                for s in self.shapes.iter().filter(|s| !self.hides(s) && !s.mod_curve) {
                    self.start_bead(f, s, self.alpha_of(s.inst) * curve(s.inst).max(0.6));
                }
            }
            // Manual timing offsets: a mark at each nudged shape's start (see `ui::timing`).
            if self.marks.shows(true) {
                let spacing = self.time.vp.width_of(self.time.steps.len(0));
                for (i, s) in self.shapes.iter().enumerate().filter(|(_, s)| !self.hides(s) && !s.mod_curve) {
                    let (Some(ms), Some(p)) = (s.nudge_ms, s.flatten().first().map(|p| self.at(*p))) else { continue };
                    if !crate::ui::timing::visible(true, self.marks, spacing) {
                        continue;
                    }
                    let m = crate::ui::timing::Mark { x: p.x, y: p.y, ms, manual: true };
                    let ink = fade(theme::text(), self.alpha_of(s.inst));
                    crate::ui::timing::draw(f, &m, crate::ui::timing::cap_for(spacing).max(12.0), ink);
                    // Its value beside it while it is selected.
                    if self.selected.contains(&i) {
                        crate::ui::timing::draw_caption(f, &m, crate::ui::timing::cap_for(spacing).max(12.0), fade(ink, 0.8));
                    }
                }
                // A curve's notes with offsets of their own: a mark where each starts.
                for (i, s) in self.shapes.iter().enumerate().filter(|(_, s)| !self.hides(s) && !s.mod_curve) {
                    if !crate::ui::timing::visible(true, self.marks, spacing) {
                        break;
                    }
                    // (Not where its note handles show: there the handle's dot is offset.)
                    if notes.is_some() && self.selected.contains(&i) {
                        continue;
                    }
                    for a in &s.anchors {
                        let Some(ms) = a.note.and_then(|m| m.nudge_ms) else { continue };
                        let p = self.at(a.at);
                        let m = crate::ui::timing::Mark { x: p.x, y: p.y, ms, manual: true };
                        let ink = fade(theme::text(), self.alpha_of(s.inst));
                        crate::ui::timing::draw(f, &m, crate::ui::timing::cap_for(spacing).max(12.0), ink);
                        if self.selected.contains(&i) {
                            crate::ui::timing::draw_caption(f, &m, crate::ui::timing::cap_for(spacing).max(12.0), fade(ink, 0.8));
                        }
                    }
                }
            }
            let lone = self.lone_index();
            if let Some(s) = self.lone() {
                if s.is_made() {
                    self.draw_made(f, s, None);
                } else if notes.is_none() {
                    self.draw_anchors(f, s, None, &self.sub_of(lone.unwrap_or(usize::MAX)));
                }
            }
            if notes.is_some() {
                self.draw_slides(f);
            }
            if notes.is_some() {
                for p in &self.removed {
                    self.draw_removed(f, *p);
                }
            }
            for h in notes.into_iter().flatten() {
                self.draw_note_handle(f, h, 0, false);
            }
            self.draw_knife_marks(f, ctrl);
            // The other shapes with subselected points: theirs too (not under note handles).
            let mut others: Vec<usize> = self.points.iter().map(|p| p.0).filter(|i| notes.is_none() && Some(*i) != lone && self.selected.contains(i)).collect();
            others.sort_unstable();
            others.dedup();
            for i in others {
                if let Some(s) = self.shapes.get(i).filter(|s| !s.is_made()) {
                    self.draw_anchors(f, s, None, &self.sub_of(i));
                }
            }
        });
    }

    /// A lone selected shape's anchors, and the selected anchor's handles; `hot` brightens what
    /// the pointer is on.
    /// Shape `i`'s subselected anchors.
    fn sub_of(&self, i: usize) -> Vec<usize> {
        self.points.iter().filter(|p| p.0 == i).map(|p| p.1).collect()
    }

    fn lone_index(&self) -> Option<usize> {
        match self.selected {
            [i] if self.tool == CanvasTool::Select => Some(*i),
            _ => None,
        }
    }

    fn draw_anchors(&self, f: &mut Frame, s: &Shape, hot: Option<Pick>, sub: &[usize]) {
        let line = |a: f32| Stroke::default().with_width(ANCHOR_W).with_color(fade(theme::text(), a));
        if let Some(a) = self.anchor.and_then(|i| s.anchors.get(i)) {
            let p = self.at(a.at);
            for (side, h) in [(Side::In, a.h_in), (Side::Out, a.h_out)] {
                let Some(h) = h else { continue };
                let q = self.at(a.at.add(h));
                let on = hot == Some(Pick::Handle(self.anchor.unwrap_or(0), side));
                f.stroke(&Path::line(p, q), line(if on { 0.7 } else { 0.38 }));
                f.fill(&Path::circle(q, if on { 3.4 } else { 2.6 }), if on { theme::text() } else { fade(theme::text(), 0.8) });
            }
        }
        for (i, a) in s.anchors.iter().enumerate() {
            let p = self.at(a.at);
            let on = hot == Some(Pick::Anchor(i));
            let chosen = self.anchor == Some(i) || sub.contains(&i);
            let r = if on { 3.6 } else { ANCHOR_R };
            // A square for a corner, a circle for a smooth anchor, as in drawing programs.
            let mark = if a.has_handles() { Path::circle(p, r) } else { Path::rectangle(Point::new(p.x - r, p.y - r), Size::new(2.0 * r, 2.0 * r)) };
            f.fill(&mark, if chosen { theme::text() } else { theme::background() });
            f.stroke(&mark, line(if on || chosen { 1.0 } else { ANCHOR_A }));
        }
    }

    /// A lone selected made shape's marks (see [`made_marks`]).
    fn draw_made(&self, f: &mut Frame, s: &Shape, hot: Option<Pick>) {
        let i = self.selected.first().copied().unwrap_or(0);
        made_marks(f, s, |p| self.at(p), hot == Some(Pick::Freq(i)), hot == Some(Pick::Width(i)));
    }

    /// A small readout by `at`.
    fn draw_label(&self, f: &mut Frame, at: Point, words: &str, size: Size) {
        let w = 6.2 * words.chars().count() as f32 + 14.0;
        let x = (at.x + 14.0).min(size.width - w - 4.0).max(GUTTER);
        let y = (at.y - 26.0).max(RULER_H + 2.0);
        let r = Rectangle { x, y, width: w, height: 18.0 };
        rounded(f, r, 9.0, fade(theme::background(), 0.92));
        label(f, words, Point::new(x + 7.0, y + 9.0), 10.5, theme::text(), Alignment::Left);
    }

    /// The selection's box (see [`box_marks`]).
    fn draw_box(&self, f: &mut Frame, r: &Rect, hot: Option<BoxHandle>) {
        box_marks(f, r, hot, f64::from(KNOB_TOP), self.sel_color);
    }

    /// The knife's stroke: a thin dashed line from where it was put down to the pointer, a
    /// small dot at each end.
    fn draw_cut(&self, f: &mut Frame) {
        let Some((a, b)) = self.cut else { return };
        let dash = canvas::LineDash { segments: &[5.0, 4.0], offset: 0 };
        // Over a ground of its own, so it reads on the strokes it crosses.
        f.stroke(&Path::line(a, b), Stroke::default().with_width(3.0).with_color(fade(theme::background(), 0.5)));
        f.stroke(&Path::line(a, b), Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(ink(85)) });
        for p in [a, b] {
            f.fill(&Path::circle(p, 2.0), ink(85));
        }
    }

    /// The knife's landmarks (see [`KnifeMarks`]): the note handles as quiet rings with their
    /// dots (marks only, nothing to take hold of), or (`ctrl`) the curve points.
    fn draw_knife_marks(&self, f: &mut Frame, ctrl: bool) {
        let Some(k) = &self.knife else { return };
        let echo = self.view.wrap;
        for i in if ctrl { &k.shapes } else { &k.points } {
            let Some(s) = self.shapes.get(*i) else { continue };
            for a in &s.anchors {
                // (A shape that goes round shows an arrangement earlier too.)
                let again = (s.wrap && echo > 0.0).then(|| Pt::new(a.at.t - echo, a.at.d));
                for at in [Some(a.at), again].into_iter().flatten() {
                    let p = self.at(at);
                    let r = 2.4;
                    let mark = if a.has_handles() { Path::circle(p, r) } else { Path::rectangle(Point::new(p.x - r, p.y - r), Size::new(2.0 * r, 2.0 * r)) };
                    f.fill(&mark, theme::background());
                    f.stroke(&mark, Stroke::default().with_width(1.0).with_color(fade(theme::text(), 0.8)));
                }
            }
        }
        if ctrl {
            return;
        }
        for at in &k.notes {
            let p = self.at(*at);
            crate::ui::ring::draw(f, p, crate::ui::ring::R - 1.0, crate::ui::ring::Ring { hot: false, held: false, dim: false });
            f.fill(&Path::circle(p, NOTE_DOT), fade(theme::text(), 0.8));
        }
    }

    fn draw_marquee(&self, f: &mut Frame) {
        let Some((a, b)) = self.marquee else { return };
        let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
        let r = Path::rectangle(Point::new(x0.round() + 0.5, y0.round() + 0.5), Size::new((a.x - b.x).abs().round(), (a.y - b.y).abs().round()));
        f.fill(&r, fade(self.sel_color, 8.0 / 255.0));
        f.stroke(&r, box_line(self.sel_color));
    }

    /// The notes sounding now, as soft blocks on their lines (under the shapes), and the notes
    /// code patterns made, as dotted outlines (the active instrument's brighter).
    fn draw_sounding(&self, f: &mut Frame, size: Size) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            let h = (self.view.row_h * 0.8).clamp(6.0, 14.0);
            for n in &self.generated {
                let (x0, x1) = (self.view.x_of(n.from), self.view.x_of(n.to));
                if x0 > size.width || x1 < GUTTER {
                    continue;
                }
                let y = self.view.y_of(n.degree);
                let r = Rectangle { x: x0, y: y - h / 2.0 - 1.5, width: (x1 - x0).max(4.0), height: h + 3.0 };
                let a = self.alpha_of(n.inst) * if n.inst == self.active { 0.95 } else { 0.5 };
                crate::ui::code::generated_note(f, r, self.color_at(n.inst, n.degree), a);
            }
            for n in &self.sounding {
                let r = self.note_rect(n);
                if r.x > size.width || r.x + r.width < GUTTER {
                    continue;
                }
                let c = if self.by_note { crate::ui::note_colour::of(i32::from(n.pitch)) } else { self.color(n.inst) };
                timeline::lit_pill(f, r, r.height / 2.0, c, n.level);
            }
        });
    }

    /// A note's pill on its line.
    fn note_rect(&self, n: &Sounding) -> Rectangle {
        let h = (self.view.row_h * 0.72).clamp(6.0, 14.0);
        let (x0, x1) = (self.view.x_of(n.from), self.view.x_of(n.to));
        let y = self.view.y_of(n.degree);
        Rectangle { x: x0 + 0.5, y: y - h / 2.0, width: (x1 - x0 - 1.0).max(3.0), height: h }
    }

    /// The quiet layer: every note the shapes render, a faint flat pill on its line under the
    /// shapes (the shape stays the figure): no outline, at the ghost opacity (0:
    /// none). Its ink is a contrast floor against the background, so a dark ink reads as clearly
    /// as a light one; the active instrument's a little clearer.
    fn draw_notes(&self, f: &mut Frame, size: Size) {
        if self.ghost_opacity <= 0.0 {
            return;
        }
        let area = timeline::body(size.width, RULER_H, size.height);
        let ghost = self.ghost_opacity;
        // Per instrument: the ghosts' ink (the strength the old outline had) at the opacity.
        let inks: Vec<Color> = (0..self.colors.len().max(self.active + 1))
            .map(|i| {
                let (_, edge) = if i == self.active { NOTE_ACTIVE } else { NOTE_OTHER };
                fade(theme::faint(self.color(i), theme::background(), edge), self.alpha_of(i) * ghost)
            })
            .collect();
        // By note: per pitch class, the others' and the active instrument's (faded by the
        // instrument's alpha at each note).
        let by_pc: Vec<[Color; 12]> = if self.by_note {
            [NOTE_OTHER, NOTE_ACTIVE]
                .iter()
                .map(|(_, edge)| crate::ui::note_colour::table().map(|c| fade(theme::faint(c, theme::background(), *edge), ghost)))
                .collect()
        } else {
            Vec::new()
        };
        f.with_clip(area, |f| {
            for n in &self.notes {
                let r = self.note_rect(n);
                if r.x > size.width || r.x + r.width < GUTTER || r.y > size.height || r.y + r.height < RULER_H {
                    continue;
                }
                let Some(mut fill) = inks.get(n.inst).copied() else { continue };
                if let Some(t) = by_pc.get(usize::from(n.inst == self.active)) {
                    fill = fade(t[usize::from(crate::model::note_colour::pitch_class(i32::from(n.pitch)))], self.alpha_of(n.inst));
                }
                rounded(f, r, r.height / 2.0, fill);
            }
            // The capsules' automatic timing marks (see `ui::timing`).
            let steps = self.time.steps;
            for (n, ms) in &self.timing {
                let r = self.note_rect(n);
                let tick = (n.from * soundcraft_time::TICKS_PER_QUARTER as f64) as i64;
                let spacing = self.time.vp.width_of(steps.len(steps.index(tick)));
                if !crate::ui::timing::visible(false, self.marks, spacing) || r.x > size.width + 30.0 || r.x + 30.0 < GUTTER {
                    continue;
                }
                let m = crate::ui::timing::Mark { x: r.x, y: r.center_y(), ms: *ms, manual: false };
                crate::ui::timing::draw(f, &m, crate::ui::timing::cap_for(spacing), theme::text_dim());
            }
        });
    }

    fn draw_over(&self, f: &mut Frame, size: Size, state: &Pointer, origin: Point) {
        let area = timeline::body(size.width, RULER_H, size.height);
        f.with_clip(area, |f| {
            self.draw_pointer_line(f, size, state, origin);
            self.draw_links(f, state);
            if self.head.playing {
                self.draw_head_glow(f, area);
            }
            if let (Hover::Grid(Pick::Shape(i)), false) = (state.hover, state.pressed)
                && !self.selected.contains(&i)
                && self.tool == CanvasTool::Select
                && let Some(s) = self.shapes.get(i)
            {
                self.stroke_shape(f, s, 1.4, self.alpha_of(s.inst), area);
            }
            let voice = match (state.pressed, state.grip, state.hover) {
                (true, Pick::Voice(i, k), _) | (false, _, Hover::Grid(Pick::Voice(i, k))) => Some((i, k)),
                _ => None,
            };
            if let Some((i, k)) = voice.filter(|_| self.tool == CanvasTool::Select) {
                self.draw_hot_voice(f, i, k);
            }
            self.draw_balls(f);
            self.draw_bend(f, state);
            self.draw_played(f);
            self.draw_extension(f, size);
            self.draw_draft(f, state, area);
        });
        self.draw_extension_ruler(f, size);
        if let Some((at, words)) = &self.label {
            self.draw_label(f, *at, words, size);
        }
        // The box may stand out past the grid's ends; it stays below the ruler.
        f.with_clip(Rectangle { x: 0.0, y: RULER_H, width: size.width, height: size.height - RULER_H }, |f| self.draw_selection(f, state));
        let hot = match state.hover {
            Hover::Bar(s) => Some(TailHit::Step(s)),
            Hover::BarsToggle => Some(TailHit::Toggle),
            _ => None,
        };
        // Hidden while a stroke goes on into the extension (where they would stand).
        if self.wrap.is_none() {
            draw_folding_buttons(f, self.bars, (size, self.bars_shift), self.bars_open, hot);
        }
        crate::ui::region::dim(f, &self.time, (RULER_H, size.height), size.width);
        crate::ui::region::bar(f, &self.time, size.width);
        self.draw_playhead(f, size);
    }

    /// The selected shapes' lines to their linked copies.
    fn draw_links(&self, f: &mut Frame, state: &Pointer) {
        let hot = if let Hover::Scissors(i) = state.hover { Some(i) } else { None };
        for g in &self.links {
            crate::ui::links::draw(f, g, self.tool == CanvasTool::Select, hot);
        }
    }

    /// The notes played on the strip: autorepeat's ghost look (an earlier round's fainter).
    fn draw_played(&self, f: &mut Frame) {
        let a = if self.played_past { 0.5 } else { 1.0 };
        for s in &self.played {
            let pts = self.screen(s);
            if pts.len() < 2 {
                continue;
            }
            crate::ui::autorepeat::ghost_path(f, &polyline(&pts), fade(self.color(s.inst), a));
        }
    }

    /// The play strip's line under the pointer, or the one held, lit.
    fn draw_strip(&self, f: &mut Frame, size: Size, state: &Pointer, origin: Point) {
        if !self.strip || !(state.strip || (state.strip_hover && !state.pressed)) {
            return;
        }
        let Some(p) = state.at else { return };
        let d = crate::ui::play_strip::degree_at(&self.view, p.y, size);
        let gutter = Rectangle { x: 0.0, y: RULER_H, width: GUTTER, height: (size.height - RULER_H).max(0.0) };
        f.with_clip(gutter, |f| crate::ui::play_strip::draw_lit(f, &self.view, &self.scale, d, state.mods.shift, state.strip, origin));
    }

    /// The box, and the anchors and handles again when one is hot (over the cached ones).
    fn draw_selection(&self, f: &mut Frame, state: &Pointer) {
        let hot = if state.pressed {
            state.grip
        } else if let Hover::Grid(p) = state.hover {
            p
        } else {
            Pick::Empty
        };
        // The note handle under the pointer or held (with the drawing tools too), and the
        // sounding notes' dots.
        if let (Pick::Note(k) | Pick::NoteEnd(k), Some(n)) = (hot, self.notes_shown(state.mods.ctrl))
            && let Some(h) = n.get(k)
        {
            self.draw_note_handle(f, h, if matches!(hot, Pick::Note(_)) { 1 } else { 2 }, state.pressed);
        }
        // A slide handle under the pointer or held: brighter, and its tip where its slide
        // bends another note too or goes past the bend range.
        if let (Pick::Slide(k, side), Some(n)) = (hot, self.notes_shown(state.mods.ctrl))
            && let Some(h) = n.get(k)
        {
            self.draw_slide_handles(f, h, Some(side));
            let mark = self.slides.iter().find(|m| m.handle == k && m.side == side.index());
            let words = match mark {
                Some(m) if m.warn => Some(crate::model::note_grips::slide::OVERLAP_TIP),
                Some(m) if !m.clamped.is_empty() => Some(crate::model::note_grips::slide::CLAMP_TIP),
                _ => None,
            };
            if let (Some(words), Some(at)) = (words, state.at) {
                self.draw_label(f, at, words, state.size);
            }
        }
        self.draw_lit_notes(f, state);
        if self.tool != CanvasTool::Select {
            // (The knife's stroke while it is dragged.)
            self.draw_cut(f);
            return;
        }
        if let Some(r) = self.view.sel_rect(&self.shapes, self.selected) {
            self.draw_box(f, &r, if let Pick::Box(h) = hot { Some(h) } else { None });
            if self.group_box {
                group_brackets(f, &r);
            }
        }
        if let Some(s) = self.lone()
            && matches!(hot, Pick::Anchor(_) | Pick::Handle(..))
        {
            self.draw_anchors(f, s, Some(hot), &self.sub_of(self.lone_index().unwrap_or(usize::MAX)));
        }
        if let Some(s) = self.lone()
            && s.is_made()
            && matches!(hot, Pick::Freq(_) | Pick::Width(_))
        {
            self.draw_made(f, s, Some(hot));
        }
        // What cmd does on the box: distort a corner, taper with alt, skew on an edge.
        if let (Pick::Box(BoxHandle::Scale { x, y }), Some(at), true) = (hot, state.at, state.mods.cmd) {
            let words = match (x != 0 && y != 0, state.mods.alt) {
                (true, true) => "taper",
                (true, false) => "distort",
                (false, _) => "skew",
            };
            if x == 0 || y == 0 || self.selected.len() == 1 {
                self.draw_label(f, at, words, state.size);
            }
        }
        self.draw_marquee(f);
    }

    /// The pitch line under the pointer, its name in the gutter. `origin`: the canvas' corner in
    /// the window.
    fn draw_pointer_line(&self, f: &mut Frame, size: Size, state: &Pointer, origin: Point) {
        let Some(p) = state.at.filter(|p| p.y >= RULER_H && p.x >= GUTTER && p.x <= timeline::right(size.width)) else { return };
        let d = line_of(self.view.d_at(p.y)).clamp(self.view.bottom(), self.view.top());
        let y = self.view.y_of(d as f64);
        hair_h(f, y, GUTTER, timeline::right(size.width), theme::canvas_hover());
        if let Some(name) = self.name_of(d) {
            f.with_clip(Rectangle { x: 0.0, y: RULER_H, width: GUTTER, height: size.height }, |f| {
                // Over the root's own label when it is a root: clear it first.
                f.fill_rectangle(Point::new(GUTTER - 40.0, y - 7.0), Size::new(38.0, 14.0), crate::ui::backdrop::colour_at(origin + iced::Vector::new(GUTTER - 21.0, y)));
                label(f, &name, Point::new(GUTTER - 10.0, y), 9.5, theme::text(), Alignment::Right);
            });
        }
    }

    /// Where the playhead crosses a shape: the stroke brightens around it and a point of light
    /// sits on the path.
    fn draw_head_glow(&self, f: &mut Frame, area: Rectangle) {
        let t = self.head.ticks as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let x = self.view.x_of(t);
        for s in self.shapes.iter().filter(|s| self.heard.get(s.inst).copied().unwrap_or(false) && !self.hides(s) && !s.mod_curve) {
            let Some(d) = degree_on(s, t) else { continue };
            let c = self.color_at(s.inst, d);
            let a = self.alpha_of(s.inst);
            for (half, level) in [(26.0, 1.4), (12.0, 2.0)] {
                let Some(clip) = Rectangle { x: x - half, y: 0.0, width: 2.0 * half, height: 1e5 }.intersection(&area) else { continue };
                f.with_clip(clip, |f| self.stroke_shape(f, s, level, a, clip));
            }
            let p = Point::new(x, self.view.y_of(d));
            for (r, al) in [(9.0, 0.08), (5.0, 0.22), (2.4, 0.95)] {
                f.fill(&Path::circle(p, r), fade(if r < 3.0 { theme::glow_core(c) } else { c }, al * a));
            }
        }
    }

    /// The physics tangents' paths, dashed and thin, and while playing a ball on each under
    /// the playhead.
    fn draw_balls(&self, f: &mut Frame) {
        let t = self.head.ticks as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        let g = theme::glow();
        for b in &self.balls {
            let a = self.shapes.get(b.shape).map_or(1.0, |s| self.alpha_of(s.inst));
            let pts: Vec<Point> = b.pts.iter().map(|p| self.at(*p)).collect();
            let path = polyline(&pts);
            let lit = if b.selected { 1.0 } else { 0.55 };
            f.stroke(&path, Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default().with_width(4.0).with_color(fade(b.color, 0.07 * g * lit * a)) });
            let dash = canvas::LineDash { segments: &[5.0, 3.0], offset: 0 };
            f.stroke(&path, Stroke { line_dash: dash, ..Stroke::default().with_width(1.1).with_color(fade(b.color, 0.8 * lit * a)) });
            // Edited by hand: a small open ring by its start.
            if b.edited
                && let Some(p) = pts.first()
            {
                let toward = pts[pts.len().min(4) - 1];
                let ring = Stroke::default().with_width(1.0).with_color(fade(b.color, 0.9 * lit * a));
                f.stroke(&Path::circle(badge_spot(*p, toward), BADGE_R), ring);
            }
            if !self.head.playing {
                continue;
            }
            let (Some(first), Some(last)) = (b.pts.first(), b.pts.last()) else { continue };
            if t < first.t || t > last.t {
                continue;
            }
            let Some(d) = b.pts.windows(2).find(|w| w[0].t <= t && t <= w[1].t).map(|w| {
                let dt = w[1].t - w[0].t;
                if dt.abs() < 1e-12 { w[1].d } else { w[0].d + (w[1].d - w[0].d) * (t - w[0].t) / dt }
            }) else {
                continue;
            };
            let p = Point::new(self.view.x_of(t), self.view.y_of(d));
            for (r, al) in [(8.0, 0.1), (4.5, 0.3), (2.2, 1.0)] {
                f.fill(&Path::circle(p, r), fade(if r < 3.0 { theme::glow_core(b.color) } else { b.color }, al * a));
            }
        }
    }

    /// The open tangent's anchors (small dots ringed in its colour: a circle smooth, a square a
    /// corner, as the shapes' are) and the selected one's handles; brighter where the pointer
    /// would take hold.
    fn draw_bend(&self, f: &mut Frame, state: &Pointer) {
        let Some(b) = self.bend.as_ref().filter(|_| self.tool == CanvasTool::Select) else { return };
        let hot = match (state.pressed, state.grip, state.hover) {
            (true, g @ Pick::Bend(..), _) | (false, _, Hover::Grid(g @ Pick::Bend(..))) => Some(g),
            _ => None,
        };
        let line = |a: f32| Stroke::default().with_width(1.0).with_color(fade(theme::text(), a));
        if let Some((i, a)) = b.sel.and_then(|i| b.anchors.get(i).map(|a| (i, *a))) {
            let p = self.at(a.at);
            for (side, h) in [(Side::In, a.h_in), (Side::Out, a.h_out)] {
                let Some(h) = h else { continue };
                let q = self.at(a.at.add(h));
                let on = hot == Some(Pick::Bend(i, Some(side)));
                f.stroke(&Path::line(p, q), line(if on { 0.7 } else { 0.38 }));
                f.fill(&Path::circle(q, if on { 3.4 } else { 2.6 }), if on { theme::text() } else { fade(theme::text(), 0.8) });
            }
        }
        let (sx, sy) = (f64::from(self.view.vp.px_per_beat), f64::from(self.view.row_h));
        for (i, a) in b.anchors.iter().enumerate() {
            let p = self.at(a.at);
            let on = hot == Some(Pick::Bend(i, None));
            let chosen = b.sel == Some(i);
            let r = if on { 3.6 } else { 2.8 };
            let inner = a.h_in.is_some() && a.h_out.is_some();
            let mark = if !inner || crate::model::bend::is_smooth(a, sx, sy) {
                Path::circle(p, r)
            } else {
                Path::rectangle(Point::new(p.x - r, p.y - r), Size::new(2.0 * r, 2.0 * r))
            };
            f.fill(&mark, if chosen { b.color } else { theme::background() });
            f.stroke(&mark, Stroke::default().with_width(1.0).with_color(fade(b.color, if on || chosen { 1.0 } else { 0.85 })));
        }
    }

    /// The extension's span on screen: from the arrangement's end to one arrangement later (or
    /// the visible grid's edge), if any of it shows.
    fn extension_x(&self, size: Size) -> Option<(f32, f32)> {
        self.wrap.as_ref()?;
        let vp = &self.time.vp;
        let a = vp.x_of(self.time.total).max(GUTTER);
        let b = vp.x_of(2 * self.time.total).min(timeline::right(size.width));
        (b > a + 0.5).then_some((a, b))
    }

    /// The temporary grid extension: a fainter field and lines (bars, beats) past the end, and
    /// the wrapped part of the stroke as a dashed ghost at the start.
    fn draw_extension(&self, f: &mut Frame, size: Size) {
        let Some(w) = &self.wrap else { return };
        if let Some((a, b)) = self.extension_x(size) {
            let t = &self.time;
            f.fill_rectangle(Point::new(a, RULER_H), Size::new(b - a, size.height - RULER_H), fade(theme::grid_field(), 0.5));
            let (beat, bar) = (t.beat.max(1), t.bar.max(1));
            if t.vp.width_of(beat) >= 5.0 {
                for i in t.vp.visible_lines(beat, a, b, 2 * t.total) {
                    let at = i * beat;
                    if at > t.total && at % bar != 0 {
                        timeline::hair_v(f, t.vp.x_of(at), RULER_H, size.height, fade(theme::grid_beat(), 0.5));
                    }
                }
            }
            let every = t.vp.stride(bar, 5.0);
            for i in t.vp.visible_lines(bar, a, b, 2 * t.total) {
                if i * bar > t.total && i % every == 0 {
                    timeline::hair_v(f, t.vp.x_of(i * bar), RULER_H, size.height, fade(theme::grid_bar(), 0.4));
                }
            }
        }
        if let Some(g) = &w.ghost {
            self.ghost_outline(f, g);
        }
    }

    /// The extension's bar numbers in the ruler, faint: the bars they wrap to (1, 2 …).
    fn draw_extension_ruler(&self, f: &mut Frame, size: Size) {
        let Some((a, b)) = self.extension_x(size) else { return };
        let t = &self.time;
        let bar = t.bar.max(1);
        let bar_px = t.vp.width_of(bar).max(0.01);
        let mut every = 1;
        while bar_px * every as f32 <= 28.0 && every < 1 << 20 {
            every *= 2;
        }
        let ticks = t.vp.stride(bar, 5.0);
        f.with_clip(Rectangle { x: a, y: 0.0, width: b - a, height: RULER_H }, |f| {
            for i in t.vp.visible_lines(bar, a - bar_px, b, 2 * t.total) {
                let k = i - t.total / bar;
                if k < 0 || i * bar >= 2 * t.total {
                    continue;
                }
                let x = t.vp.x_of(i * bar);
                if k % ticks == 0 {
                    timeline::vline(f, x, RULER_H - 8.0, RULER_H - 1.0, fade(theme::text_faint(), 0.5));
                }
                if k % every == 0 {
                    label(f, &(k + 1).to_string(), Point::new(x + 5.0, RULER_H / 2.0), 10.5, theme::text_faint(), Alignment::Left);
                }
            }
        });
    }

    /// The shape being drawn, its anchors, and a curve's rubber band to the pointer.
    fn draw_draft(&self, f: &mut Frame, state: &Pointer, area: Rectangle) {
        // A chord dragged in from the chord panel: its block faint, its notes as ghost notes.
        if let Some(g) = &self.ghost
            && let Some(b) = &g.block
        {
            self.stroke_path(f, g, 0.8, 0.45, area, None);
            self.block_rows(f, g.inst, b, 1.0, 1.0, true);
        }
        let Some(d) = &self.draft else { return };
        let c = self.color(self.active);
        self.stroke_shape(f, d, 1.3, 1.0, area);
        if self.tool == CanvasTool::Curve {
            for a in &d.anchors {
                let p = self.at(a.at);
                f.stroke(&Path::circle(p, 2.6), Stroke::default().with_width(1.0).with_color(ink(200)));
            }
        }
        if self.curve_open
            && !state.pressed
            && let (Some(last), Some(at)) = (d.anchors.last(), state.at)
        {
            let to = self.view.to_pt(at.x, at.y);
            let to = self.snap.map_or(to, |s| snapped(to, s));
            let dash = canvas::LineDash { segments: &[3.0, 4.0], offset: 0 };
            let path = Path::line(self.at(last.at), self.at(to));
            f.stroke(&path, Stroke { line_dash: dash, ..Stroke::default().with_width(1.0).with_color(fade(c, 0.6)) });
        }
    }

    /// Whether `p` (in the ruler) is on the playhead's handle: within [`HEAD_HIT`] of it, where
    /// it is drawn.
    fn on_head(&self, p: Point, size: Size) -> bool {
        let x = self.time.vp.x_of(self.head.ticks);
        let shown = x >= GUTTER - 0.5 && x <= timeline::right(size.width) + 0.5 && self.head.ticks <= self.time.total;
        shown && p.y < RULER_H && (p.x - x).abs() <= HEAD_HIT
    }

    /// The playhead: a faint line; the shapes' glow shows where it is.
    fn draw_playhead(&self, f: &mut Frame, size: Size) {
        let x = self.time.vp.x_of(self.head.ticks);
        if x < GUTTER - 0.5 || x > timeline::right(size.width) + 0.5 || self.head.ticks > self.time.total {
            return;
        }
        vline(f, x, RULER_H, size.height, timeline::head_line(self.head.playing));
        timeline::head_marker(f, x, 0.0);
    }
}

impl canvas::Program<CanvasInput> for Canvas<'_> {
    type State = Pointer;

    fn update(&self, state: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<CanvasInput>> {
        let size = bounds.size();
        if state.size != size && crate::ui::margin::reports_size(event) {
            state.size = size;
            return Some(Action::publish(CanvasInput::Resized(size)));
        }
        let at = cursor.position_in(bounds);
        let local = cursor.position().map(|p| Point::new(p.x - bounds.x, p.y - bounds.y));
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                let was = state.mods.ctrl;
                state.mods = Mods { shift: m.shift(), alt: m.alt(), cmd: m.command(), ctrl: m.control() };
                state.zoom = m.command() || m.control();
                // Ctrl swaps a highlighted curve's note handles for its anchors and back.
                if was != state.mods.ctrl && self.note_grips.is_some() {
                    state.hover = state.at.map_or(Hover::None, |p| self.hover_at(p, state.size, state.mods.ctrl));
                    return Some(Action::request_redraw());
                }
                // And the knife's landmarks, note handles for curve points; a stroke held
                // hears of it at once (it cuts by what is held when it is let go).
                if was != state.mods.ctrl && self.knife.is_some() {
                    return Some(match state.at.filter(|_| state.pressed) {
                        Some(at) => Action::publish(CanvasInput::Drag { at, mods: state.mods }),
                        None => Action::request_redraw(),
                    });
                }
                None
            }
            // The bar buttons shown: a press anywhere but on them folds them (here or
            // elsewhere in the window: not taken, what is there takes it too).
            Event::Mouse(mouse::Event::ButtonPressed(_))
                if self.bars_open && at.is_none_or(|p| folding_hit(size, self.bars_shift, true, p).is_none() || self.wrap.is_some()) =>
            {
                Some(Action::publish(CanvasInput::BarsOpen(false)))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(at) = at else { return self.outside(local?, size, state.mods) };
                match self.hover_at(at, size, state.mods.ctrl) {
                    Hover::Grid(g) if g.is_grip() => {}
                    Hover::Bar(s) => return Some(Action::publish(CanvasInput::Bars(s)).and_capture()),
                    Hover::BarsToggle => return Some(Action::publish(CanvasInput::BarsOpen(!self.bars_open)).and_capture()),
                    Hover::Scissors(i) => return Some(Action::publish(CanvasInput::Unlink(i)).and_capture()),
                    // The play strip: a note.
                    _ if self.strip && crate::ui::play_strip::on(at, size) => {
                        state.strip = true;
                        state.at = Some(at);
                        let d = crate::ui::play_strip::degree_at(&self.view, at.y, size);
                        return Some(Action::publish(CanvasInput::Strip(StripInput::Press { d, free: state.mods.shift })).and_capture());
                    }
                    // Right of the grid, and the pitch gutter left of it (only labels): margins.
                    _ if at.x > timeline::right(size.width) || (at.x < GUTTER && at.y >= RULER_H) => {
                        return self.outside(at, size, state.mods);
                    }
                    _ => {}
                }
                let now = Instant::now();
                let double = state.last_press.is_some_and(|(t, p)| now.duration_since(t) <= DOUBLE_CLICK && p.distance(at) <= 6.0);
                state.last_press = if double { None } else { Some((now, at)) };
                state.pressed = true;
                state.grip = if let Hover::Grid(p) = self.hover_at(at, size, state.mods.ctrl) { p } else { Pick::Empty };
                Some(Action::publish(CanvasInput::Press { at, mods: state.mods, double }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if !state.pressed && at.is_some_and(|p| self.on_head(p, size)) => {
                Some(Action::publish(CanvasInput::HeadMenu { window: cursor.position()? }).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if !state.pressed => {
                let at = at.filter(|p| p.y >= RULER_H && p.x >= GUTTER && p.x <= timeline::right(size.width))?;
                let window = cursor.position()?;
                Some(Action::publish(CanvasInput::Context { at, window }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.strip => {
                let p = local?;
                state.at = Some(p);
                let d = crate::ui::play_strip::degree_at(&self.view, p.y, size);
                Some(Action::publish(CanvasInput::Strip(StripInput::Move { d, free: state.mods.shift })).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.strip => {
                state.strip = false;
                Some(Action::publish(CanvasInput::Strip(StripInput::Release)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                state.hover = at.map_or(Hover::None, |p| self.hover_at(p, size, state.mods.ctrl));
                Some(Action::publish(CanvasInput::Release { at: local.unwrap_or(Point::ORIGIN) }).and_capture())
            }
            // A marquee begun in the margin (see `ui::margin`): its moves and release.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.margin.owner && !state.pressed => {
                Some(Action::publish(CanvasInput::Drag { at: margin::clamp(local?, grid_rect(size)), mods: state.mods }))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.margin.owner && !state.pressed => {
                Some(Action::publish(CanvasInput::Release { at: margin::clamp(local?, grid_rect(size)) }))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) if self.chord_drag && !state.pressed => {
                let over = at.filter(|p| p.x >= GUTTER && p.y >= RULER_H && p.x <= timeline::right(size.width));
                Some(Action::publish(CanvasInput::ChordOver(over)))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                state.at = local;
                Some(Action::publish(CanvasInput::Drag { at: local?, mods: state.mods }).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                state.at = at;
                state.hover = at.map_or(Hover::None, |p| self.hover_at(p, size, state.mods.ctrl));
                let grip = matches!(state.hover, Hover::Grid(g) if g.is_grip());
                let strip = self.strip && !grip && at.is_some_and(|p| crate::ui::play_strip::on(p, size));
                if strip != state.strip_hover {
                    state.strip_hover = strip;
                    return Some(Action::publish(CanvasInput::Strip(StripInput::Hover(strip))));
                }
                // The shape under the pointer, for its tooltip: what the hover found (hit-tested
                // again only where the select tool found a handle or the box).
                let v = self.view;
                let tip = match state.hover {
                    Hover::Grid(Pick::Shape(i) | Pick::Voice(i, _)) => Some(i),
                    Hover::Grid(Pick::Empty) | Hover::None | Hover::Ruler | Hover::Head | Hover::Bar(_) | Hover::BarsToggle | Hover::Scissors(_) => None,
                    Hover::Grid(_) => at.and_then(|p| crate::model::canvas::hit(v, &self.shapes, (p.x, p.y), |s| self.usable(s))),
                };
                Some(state.tip_action(tip).unwrap_or_else(Action::request_redraw))
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let (dx, dy, lines) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 16.0, -y * 16.0, true),
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y, false),
                };
                // While a press is held (a wave being drawn) the wheel goes to the app wherever
                // the pointer is.
                let at = if state.pressed { local? } else { at? };
                Some(Action::publish(CanvasInput::Wheel { at, dx, dy, zoom: state.zoom, lines, mods: state.mods }).and_capture())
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
            self.view.degrees.hash(h);
            self.time.hash_into(h);
        };
        let paper_key = hash_of(|h| {
            view_key(h);
            (&self.scale, self.bars, self.strip).hash(h);
        });
        let shapes_key = hash_of(|h| {
            view_key(h);
            hash_shapes(&self.shapes, h);
            hash_shapes(&self.ghosts, h);
            hash_shapes(&self.repeats, h);
            (self.selected, self.anchor, self.tool == CanvasTool::Select, self.tool == CanvasTool::Knife, &self.muted, &self.curves).hash(h);
            (&self.locked, &self.hidden, self.points).hash(h);
            (self.by_note, &self.scales, self.curves_locked, self.curves_hidden, &self.dimmed).hash(h);
            (&self.groups_hidden, &self.groups_locked, &self.groups_quiet).hash(h);
            let notes = self.notes_shown(state.mods.ctrl);
            notes.is_some().hash(h);
            notes.into_iter().flatten().for_each(|n| (n.at.t.to_bits(), n.at.d.to_bits(), n.end.to_bits(), n.acc, n.off, n.nudge.map(f32::to_bits)).hash(h));
            // The slides (see `app::slides`): where they reach, their warnings and clamps.
            for m in &self.slides {
                (m.handle, m.side, m.warn, m.pts.len(), m.clamped.len()).hash(h);
                m.pts.iter().chain(m.clamped.iter().flatten()).for_each(|p| (p.t.to_bits(), p.d.to_bits()).hash(h));
            }
            if let Some(k) = &self.knife {
                (state.mods.ctrl, &k.points, &k.shapes).hash(h);
                k.notes.iter().for_each(|p| (p.t.to_bits(), p.d.to_bits()).hash(h));
            }
            for c in self.colors.iter().chain([&self.curve_color]) {
                [c.r, c.g, c.b].map(f32::to_bits).hash(h);
            }
        });
        let notes_key = hash_of(|h| {
            view_key(h);
            self.notes.len().hash(h);
            for n in &self.notes {
                (n.inst, n.from.to_bits(), n.to.to_bits(), n.degree.to_bits(), n.pitch).hash(h);
            }
            (&self.muted, self.active, self.by_note, self.ghost_opacity.to_bits()).hash(h);
            for c in &self.colors {
                [c.r, c.g, c.b].map(f32::to_bits).hash(h);
            }
            for (n, ms) in &self.timing {
                (n.inst, n.from.to_bits(), n.degree.to_bits(), ms.to_bits()).hash(h);
            }
            self.marks.hash(h);
        });
        let paper = self.caches.paper.draw(renderer, size, paper_key, |f| self.draw_paper(f, size));
        let notes = self.caches.notes.draw(renderer, size, notes_key, |f| self.draw_notes(f, size));
        let mut under = Frame::new(renderer, size);
        self.draw_sounding(&mut under, size);
        let shapes = self.caches.shapes.draw(renderer, size, shapes_key, |f| self.draw_shapes(f, size, self.notes_shown(state.mods.ctrl), state.mods.ctrl));
        let mut over = Frame::new(renderer, size);
        self.draw_over(&mut over, size, state, bounds.position());
        self.draw_strip(&mut over, size, state, bounds.position());
        vec![paper, notes, under.into_geometry(), shapes, over.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.strip {
            return mouse::Interaction::Pointer;
        }
        if cursor.position_in(bounds).is_none() && !state.pressed {
            return mouse::Interaction::default();
        }
        if state.strip_hover && !state.pressed {
            return mouse::Interaction::Pointer;
        }
        let grip = if state.pressed {
            state.grip
        } else if let Hover::Grid(p) = state.hover {
            p
        } else {
            Pick::Empty
        };
        match state.hover {
            Hover::Bar(s) if s.refusal(self.bars).is_some() => mouse::Interaction::NotAllowed,
            Hover::Bar(_) | Hover::BarsToggle | Hover::Ruler | Hover::Head | Hover::Scissors(_) => mouse::Interaction::Pointer,
            // The drawing tools (the brush too): the system's crosshair, which follows the pointer
            // at once (a glyph drawn in the canvas lagged a frame or more behind it).
            Hover::Grid(_) if self.tool != CanvasTool::Select && !matches!(grip, Pick::Note(_) | Pick::NoteEnd(_)) => mouse::Interaction::Crosshair,
            Hover::Grid(_) => cursor_for(grip, state.pressed, state.mods),
            _ if state.pressed => cursor_for(grip, true, state.mods),
            _ => mouse::Interaction::default(),
        }
    }
}

/// The grid's rectangle in a canvas `size` big: under the ruler, from the gutter to the bar
/// buttons.
fn grid_rect(size: Size) -> Rectangle {
    Rectangle::new(Point::new(GUTTER, RULER_H), Size::new((timeline::right(size.width) - GUTTER).max(0.0), (size.height - RULER_H).max(0.0)))
}

/// The cursor for what the select tool would hold: resizing arrows on the box (pointing the way
/// the handle pulls; a skew with cmd on an edge, a pointing hand on the rotate knob), the move
/// cross on anchors and handles, a hand on shapes.
fn cursor_for(grip: Pick, pressed: bool, mods: Mods) -> mouse::Interaction {
    use mouse::Interaction as I;
    match grip {
        Pick::Box(BoxHandle::Rotate) => {
            if pressed {
                I::Grabbing
            } else {
                I::Pointer
            }
        }
        // Cmd on a corner distorts it (alt: tapers its side).
        Pick::Box(BoxHandle::Scale { x, y }) if x != 0 && y != 0 && mods.cmd => I::Crosshair,
        Pick::Box(BoxHandle::Scale { x, y }) if x != 0 && y != 0 => {
            if x == y {
                I::ResizingDiagonallyDown
            } else {
                I::ResizingDiagonallyUp
            }
        }
        // Cmd on an edge skews: the edge slides along itself.
        Pick::Box(BoxHandle::Scale { x: 0, .. }) => {
            if mods.cmd {
                I::ResizingHorizontally
            } else {
                I::ResizingVertically
            }
        }
        Pick::Box(BoxHandle::Scale { .. }) => {
            if mods.cmd {
                I::ResizingVertically
            } else {
                I::ResizingHorizontally
            }
        }
        Pick::Anchor(_) | Pick::Handle(..) | Pick::Bend(..) | Pick::Note(_) => I::Move,
        Pick::Freq(_) | Pick::Width(_) | Pick::NoteEnd(_) | Pick::Slide(..) => I::ResizingHorizontally,
        // A block chord's inner note: up or down.
        Pick::Voice(..) => I::ResizingVertically,
        Pick::Shape(_) if pressed => I::Grabbing,
        Pick::Shape(_) => I::Grab,
        Pick::Empty => I::default(),
    }
}

/// A lone selected made shape: its envelope's outline (if distorted) and a wave's handles
/// (frequency: a ring on the centre line at the end of the first cycle; pulse width: a small
/// diamond on the top line); `freq_hot`, `width_hot` brighten the one the pointer is on. `at`
/// takes the shape's space to the frame.
pub fn made_marks(f: &mut Frame, s: &Shape, at: impl Fn(Pt) -> Point, freq_hot: bool, width_hot: bool) {
    let line = |a: f32| Stroke::default().with_width(1.0).with_color(fade(theme::text(), a));
    if let Some(q) = s.quad() {
        let pts: Vec<Point> = [q[0], q[1], q[2], q[3], q[0]].iter().map(|p| at(*p)).collect();
        f.stroke(&polyline(&pts), line(0.3));
        for p in &pts[..4] {
            f.fill(&Path::circle(*p, 2.2), fade(theme::text(), 0.55));
        }
    }
    let Some(w) = &s.wave else { return };
    let p = at(s.shown(w.freq_handle()));
    let on = freq_hot;
    let r = if on { 5.0 } else { 4.2 };
    f.fill(&Path::circle(p, r), theme::background());
    f.stroke(&Path::circle(p, r), Stroke::default().with_width(1.5).with_color(if on { theme::accent() } else { fade(theme::accent(), 0.8) }));
    f.fill(&Path::circle(p, 1.4), if on { theme::text() } else { fade(theme::text(), 0.8) });
    if let Some(q) = w.width_handle() {
        let p = at(s.shown(q));
        let on = width_hot;
        let r = if on { 4.2 } else { 3.4 };
        let diamond = Path::new(|b| {
            b.move_to(Point::new(p.x, p.y - r));
            b.line_to(Point::new(p.x + r, p.y));
            b.line_to(Point::new(p.x, p.y + r));
            b.line_to(Point::new(p.x - r, p.y));
            b.close();
        });
        f.fill(&diamond, theme::background());
        f.stroke(&diamond, line(if on { 1.0 } else { 0.75 }));
    }
}

/// The dotted line of the selection's box (and its knob's stem, and the marquee's edge), in the
/// selection's colour `c` (see `ThemePrefs::selection_colour`).
pub fn box_line(c: Color) -> Stroke<'static> {
    Stroke { line_dash: canvas::LineDash { segments: &BOX_DOTS, offset: 0 }, ..Stroke::default().with_width(1.0).with_color(fade(c, 0.5)) }
}

/// The dots of [`box_line`]: a point on, two off.
pub const BOX_DOTS: [f32; 2] = [1.0, 2.0];

/// The selection's box: a dotted frame (in the selection's colour `c`) standing off the shapes, square handles on its corners
/// and edges, a round knob above for rotating (below when above is higher than `top`).
pub fn box_marks(f: &mut Frame, r: &Rect, hot: Option<BoxHandle>, top: f64, c: Color) {
    let g = r.grown(BOX_PAD);
    let (x0, y0, x1, y1) = (g.x0 as f32, g.y0 as f32, g.x1 as f32, g.y1 as f32);
    let thin = |a: f32| Stroke::default().with_width(1.0).with_color(fade(c, a));
    let frame = Path::rectangle(Point::new(x0.round() + 0.5, y0.round() + 0.5), Size::new((x1 - x0).round(), (y1 - y0).round()));
    f.stroke(&frame, box_line(c));
    let cx = ((x0 + x1) / 2.0).round() + 0.5;
    let ky = knob_y(r, top) as f32;
    let (from, to) = if ky < y0 { (y0, ky + 3.5) } else { (y1, ky - 3.5) };
    f.stroke(&Path::line(Point::new(cx, from), Point::new(cx, to)), box_line(c));
    for (h, (x, y)) in box_handles(r, top) {
        let p = Point::new(x as f32, y as f32);
        let on = hot == Some(h);
        let a = if on { 1.0 } else { 0.62 };
        let mark = if h == BoxHandle::Rotate {
            Path::circle(p, if on { 4.2 } else { 3.4 })
        } else {
            let r = if on { 3.6 } else { 2.8 };
            Path::rectangle(Point::new(p.x - r, p.y - r), Size::new(2.0 * r, 2.0 * r))
        };
        f.fill(&mark, theme::background());
        f.stroke(&mark, thin(a));
    }
}

#[cfg(test)]
mod tests {
    use super::degree_on;
    use crate::model::shapes::{Anchor, Pt, Shape};

    #[test]
    fn the_glow_sits_where_the_renderer_reads_the_path() {
        let s = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: [(0.0, 0.0), (2.0, 4.0), (2.0, 6.0)].iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect(),
            ..Default::default()
        };
        assert_eq!(degree_on(&s, 1.0), Some(2.0));
        assert_eq!(degree_on(&s, 2.0), Some(6.0), "the latest point at that time");
        assert_eq!(degree_on(&s, 3.0), None);
    }
}
