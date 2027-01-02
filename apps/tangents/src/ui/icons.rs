//! Simple line icons drawn in code, on the web prototype's 24×24 grid with 1.25 point strokes and
//! round caps, in one colour. `icon(Icon::Play, 18, color)` is an element of that size.

use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke, path::Builder};
use iced::{Color, Element, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, mouse};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Unlink a linked copy (see `ui::links`).
    Scissors,
    Play,
    /// The overload watchdog (see `app::watchdog`).
    Dog,
    Undo,
    Redo,
    Folder,
    Plus,
    Expand,
    Shrink,
    /// The bug from above: its shell with the seam, its head, antennae, six legs.
    Bug,
    /// Light mode: a small sun, its rays round it.
    Sun,
    /// Dark mode: a crescent moon.
    Moon,
    Gear,
    Pencil,
    Cursor,
    Trash,
    ChevronDown,
    ChevronUp,
    ChevronRight,
    ChevronLeft,
    Speaker,
    /// A small plain speaker with one wave: "play this sound" (the drum rows' audition).
    Audition,
    Window,
    Saw,
    Square,
    Triangle,
    Sine,
    /// The piano-roll mode: a few keys.
    Keys,
    /// The computer keyboard as a MIDI keyboard: a keyboard's outline, keys and a space bar.
    Typing,
    /// Set the key to this note: a note head standing on the tonic's line, a bar above.
    Tonic,
    /// The canvas mode: a free vector stroke.
    Canvas,
    Brush,
    Line,
    Curve,
    /// Snapping: a magnet.
    Magnet,
    /// Mirror in time: chevrons pointing away from an upright axis.
    MirrorTime,
    /// Mirror in pitch: chevrons pointing away from a level axis.
    MirrorPitch,
    /// Duplicate: two overlapping frames.
    Duplicate,
    /// The spectrum behind the window: a peaked trace over a baseline.
    Spectrum,
    /// The waveform behind the window: a wave over a baseline.
    Scope,
    /// The drifting points behind the window: a trace giving off points.
    Drift,
    /// Hide unused rows: two rows kept, the empty one between them dotted away.
    Rows,
    /// Back to the global setting (or the default): a small cross.
    Reset,
    /// Keep: a small tick.
    Check,
    /// Drums: four pads.
    Pads,
    /// A gamepad: its body, a cross at the left, two buttons at the right.
    Gamepad,
    /// Audio: a short waveform of upright strokes.
    Wave,
    /// Record: a ring with a dot.
    Record,
    /// Export: an arrow up out of a tray.
    Export,
    /// Import: an arrow down into the tray.
    Import,
    /// Notes from audio: a short waveform on the left, note dashes stepping up on the right.
    Extract,
    /// A waveform between two brackets: pick a loop from a file.
    LoopPick,
    /// Back to the start: a bar with a triangle pointing at it.
    ToStart,
    /// The arrangement loops: a rounded track, an arrowhead on its top.
    Loop,
    /// Follow: a playhead, an arrow on from it.
    Follow,
    /// Stop: a small solid square.
    Stop,
    /// Pause: two upright bars.
    Pause,
    /// The performance panel: a pad with its crosshair and puck, a slider beside it.
    Perf,
    /// A wave tool mode: two cycles of that wave (see `model::wave`).
    Shape(crate::model::wave::WaveKind),
    /// An effect to add: a puzzle piece, a knob out of its top and one out of its right side.
    Puzzle,
    /// A description behind it: a circled "i" (see `ui::info`).
    Info,
    /// A new version: a stem with a branch off it, a dot at each end.
    Version,
    /// The history: a clock face, its hands at ten to two, an arrow going back round its rim.
    Clock,
    /// A parameter changed: a knob, its pointer up and to the right, ticks round it.
    Knob,
    /// The arrangement's frame (tracks, bars, tempo): a bar of music, its lines and bar lines.
    Bars,
    /// Made by an agent (the command line): a four-pointed spark.
    Agent,
    /// The brush's smoothing: a jagged line running on smooth.
    Smooth,
    /// The brush's expression: a stroke swelling thick and drawn thin again.
    Expression,
    /// The knife: a blade and its handle.
    Knife,
    /// A note per grid step: a held note cut into repeated ones on the grid's ticks.
    PerStep,
    /// Locked: a padlock.
    Lock,
    /// Unlocked: the padlock, its shackle swung open (the canvas list's lock while off).
    LockOpen,
    /// A diagonal stroke alone, to lay over another glyph in a colour of its own (the canvas
    /// list's hidden eye: struck through in the accent).
    Strike,
    /// Shown: an eye; hidden: the eye struck through.
    Eye,
    EyeOff,
    /// A target to pick (physics tangents): a ring with four ticks and a dot in it.
    Target,
    /// Tangential physics: an arc and a small ball leaving it along its tangent.
    Physics,
    /// A mixdown: a disc, its hole, a short wave across its face.
    Mixdown,
    /// The chord lane on the key's chords: three blocks climbing like degrees on a staircase.
    ChordsKey,
    /// The chord lane on the scratchpad's chords: two blocks lying loose in an open tray.
    ChordsPad,
    /// The block chord tool: a box, leaning a little, its notes as rows across it.
    BlockChord,
    /// The canvas's modulation curves: a dotted wave.
    ModCurve,
    /// A tuner: a tuning fork, its two tines over a short stem.
    Fork,
    /// The fx tab's effects, stacked bars: all folded (thin ones), all open (tall ones), or some.
    StackFolded,
    StackOpen,
    StackMixed,
    /// Search: a magnifier, its lens a ring, its handle down to the right.
    Search,
    /// Close: a thin cross.
    Close,
}

#[derive(Clone, Copy)]
struct Glyph {
    icon: Icon,
    color: Color,
    /// The stroke's width (points).
    weight: f32,
}

/// The icons' stroke, and the thin one (see [`icon_thin`]).
const WEIGHT: f32 = 1.25;
const THIN: f32 = 1.0;

/// An icon `size` pixels square drawn in a thin (1 point) stroke: the canvas list's minimal
/// glyphs.
pub fn icon_thin<'a, M: 'a>(which: Icon, size: f32, color: Color) -> Element<'a, M> {
    canvas::Canvas::new(Glyph { icon: which, color, weight: THIN }).width(size).height(size).into()
}

/// An icon `size` pixels square.
pub fn icon<'a, M: 'a>(which: Icon, size: f32, color: Color) -> Element<'a, M> {
    canvas::Canvas::new(Glyph { icon: which, color, weight: WEIGHT }).width(size).height(size).into()
}

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn poly(b: &mut Builder, pts: &[(f32, f32)]) {
    for (i, &(x, y)) in pts.iter().enumerate() {
        if i == 0 {
            b.move_to(p(x, y));
        } else {
            b.line_to(p(x, y));
        }
    }
}

/// An open arc, from `from_deg` to `to_deg` (clockwise on screen when increasing).
fn arc(b: &mut Builder, c: (f32, f32), r: f32, from_deg: f32, to_deg: f32) {
    let (s, co) = from_deg.to_radians().sin_cos();
    b.move_to(p(c.0 + co * r, c.1 + s * r));
    b.arc(canvas::path::Arc { center: p(c.0, c.1), radius: r, start_angle: Radians(from_deg.to_radians()), end_angle: Radians(to_deg.to_radians()) });
}

/// The icon's outline on the 24-unit grid; `fill` for the solid ones.
fn shape(icon: Icon) -> (Path, bool) {
    let mut fill = false;
    let path = Path::new(|b| match icon {
        Icon::Play => {
            poly(b, &[(8.0, 5.5), (8.0, 18.5), (18.5, 12.0)]);
            b.close();
            fill = true;
        }
        Icon::ToStart => {
            b.rectangle(p(6.0, 5.5), Size::new(2.0, 13.0));
            poly(b, &[(18.5, 5.5), (18.5, 18.5), (9.0, 12.0)]);
            b.close();
            fill = true;
        }
        Icon::Follow => {
            poly(b, &[(7.0, 5.0), (7.0, 19.0)]);
            poly(b, &[(11.0, 12.0), (18.5, 12.0)]);
            poly(b, &[(15.3, 8.8), (18.5, 12.0), (15.3, 15.2)]);
        }
        Icon::Loop => {
            // The track, open at its top right; the arrowhead leads into the opening.
            poly(b, &[(12.5, 7.5), (8.5, 7.5)]);
            arc(b, (8.5, 12.0), 4.5, 270.0, 90.0);
            poly(b, &[(8.5, 16.5), (15.5, 16.5)]);
            arc(b, (15.5, 12.0), 4.5, 90.0, -60.0);
            poly(b, &[(10.5, 4.8), (13.2, 7.5), (10.5, 10.2)]);
        }
        Icon::Stop => {
            b.rounded_rectangle(p(7.0, 7.0), Size::new(10.0, 10.0), 1.5.into());
            fill = true;
        }
        Icon::Pause => {
            b.rounded_rectangle(p(7.0, 6.0), Size::new(3.5, 12.0), 1.0.into());
            b.rounded_rectangle(p(13.5, 6.0), Size::new(3.5, 12.0), 1.0.into());
            fill = true;
        }
        Icon::Undo => {
            poly(b, &[(9.0, 8.5), (5.0, 8.5), (5.0, 4.5)]);
            arc(b, (12.8, 12.6), 7.6, 210.0, 497.0);
        }
        Icon::Redo => {
            poly(b, &[(15.0, 8.5), (19.0, 8.5), (19.0, 4.5)]);
            arc(b, (11.2, 12.6), 7.6, -30.0, -317.0);
        }
        Icon::Folder => {
            poly(b, &[(3.5, 7.5), (3.5, 6.0), (5.0, 4.5), (9.0, 4.5), (11.0, 6.5), (19.0, 6.5), (20.5, 8.0), (20.5, 9.0)]);
            poly(b, &[(3.5, 9.0), (20.5, 9.0), (19.0, 18.5), (5.0, 18.5)]);
            b.close();
        }
        Icon::Plus => {
            poly(b, &[(12.0, 5.0), (12.0, 19.0)]);
            poly(b, &[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Record => {
            b.circle(p(12.0, 12.0), 7.0);
            b.move_to(p(15.0, 12.0));
            b.circle(p(12.0, 12.0), 3.0);
        }
        Icon::Export => {
            poly(b, &[(4.5, 13.5), (4.5, 19.0), (19.5, 19.0), (19.5, 13.5)]);
            poly(b, &[(12.0, 4.5), (12.0, 15.0)]);
            poly(b, &[(8.0, 8.5), (12.0, 4.5), (16.0, 8.5)]);
        }
        Icon::Import => {
            poly(b, &[(4.5, 13.5), (4.5, 19.0), (19.5, 19.0), (19.5, 13.5)]);
            poly(b, &[(12.0, 4.5), (12.0, 15.0)]);
            poly(b, &[(8.0, 11.0), (12.0, 15.0), (16.0, 11.0)]);
        }
        Icon::LoopPick => {
            poly(b, &[(6.5, 5.0), (4.0, 5.0), (4.0, 19.0), (6.5, 19.0)]);
            poly(b, &[(17.5, 5.0), (20.0, 5.0), (20.0, 19.0), (17.5, 19.0)]);
            poly(b, &[(8.0, 12.0), (9.5, 12.0), (10.5, 8.0), (12.0, 16.0), (13.5, 9.5), (14.5, 12.0), (16.0, 12.0)]);
        }
        Icon::Extract => {
            poly(b, &[(4.0, 9.0), (4.0, 15.0)]);
            poly(b, &[(7.0, 6.0), (7.0, 18.0)]);
            poly(b, &[(10.0, 10.0), (10.0, 14.0)]);
            poly(b, &[(13.5, 17.0), (16.5, 17.0)]);
            poly(b, &[(16.5, 12.0), (19.5, 12.0)]);
            poly(b, &[(19.5, 7.0), (21.0, 7.0)]);
        }
        Icon::ChordsKey => {
            b.rounded_rectangle(p(3.5, 14.0), Size::new(4.5, 5.5), 1.2.into());
            b.rounded_rectangle(p(9.75, 10.5), Size::new(4.5, 9.0), 1.2.into());
            b.rounded_rectangle(p(16.0, 7.0), Size::new(4.5, 12.5), 1.2.into());
        }
        Icon::ChordsPad => {
            poly(b, &[(3.5, 12.0), (3.5, 19.5), (20.5, 19.5), (20.5, 12.0)]);
            b.rounded_rectangle(p(6.5, 9.0), Size::new(4.5, 7.5), 1.2.into());
            b.rounded_rectangle(p(13.0, 5.0), Size::new(4.5, 7.5), 1.2.into());
        }
        Icon::Pads => {
            for (x, y) in [(5.0, 5.0), (13.0, 5.0), (5.0, 13.0), (13.0, 13.0)] {
                b.rounded_rectangle(p(x, y), Size::new(6.0, 6.0), 1.5.into());
            }
        }
        Icon::Gamepad => {
            b.rounded_rectangle(p(2.5, 7.0), Size::new(19.0, 11.0), 5.0.into());
            poly(b, &[(6.0, 12.5), (10.0, 12.5)]);
            poly(b, &[(8.0, 10.5), (8.0, 14.5)]);
            b.circle(p(15.0, 11.5), 0.9);
            b.circle(p(17.5, 13.5), 0.9);
        }
        Icon::Wave => {
            for (x, h) in [(4.0, 3.0), (7.0, 8.0), (10.0, 13.0), (13.0, 6.0), (16.0, 10.0), (19.0, 4.0)] {
                poly(b, &[(x, 12.0 - h / 2.0), (x, 12.0 + h / 2.0)]);
            }
        }
        Icon::Reset => {
            poly(b, &[(7.0, 7.0), (17.0, 17.0)]);
            poly(b, &[(17.0, 7.0), (7.0, 17.0)]);
        }
        Icon::Check => poly(b, &[(5.5, 12.5), (10.0, 17.0), (18.5, 7.5)]),
        Icon::Expand => {
            for (a, c, d) in [
                ((4.0, 9.0), (4.0, 4.0), (9.0, 4.0)),
                ((20.0, 9.0), (20.0, 4.0), (15.0, 4.0)),
                ((4.0, 15.0), (4.0, 20.0), (9.0, 20.0)),
                ((20.0, 15.0), (20.0, 20.0), (15.0, 20.0)),
            ] {
                poly(b, &[a, c, d]);
            }
        }
        Icon::Bug => {
            let shell: Vec<(f32, f32)> = (0..=32)
                .map(|i| {
                    let (s, c) = (std::f32::consts::TAU * i as f32 / 32.0).sin_cos();
                    (12.0 + 5.5 * c, 14.0 + 6.0 * s)
                })
                .collect();
            poly(b, &shell);
            poly(b, &[(12.0, 11.5), (12.0, 20.0)]);
            arc(b, (12.0, 8.0), 2.8, 180.0, 360.0);
            for s in [-1.0, 1.0] {
                let x = |d: f32| 12.0 + s * d;
                poly(b, &[(x(1.6), 5.6), (x(3.6), 2.8)]);
                poly(b, &[(x(5.0), 11.0), (x(9.5), 7.5)]);
                poly(b, &[(x(5.5), 14.0), (x(10.5), 14.0)]);
                poly(b, &[(x(5.0), 17.0), (x(9.5), 20.5)]);
            }
        }
        Icon::Shrink => {
            for (a, c, d) in [
                ((9.0, 4.0), (9.0, 9.0), (4.0, 9.0)),
                ((15.0, 4.0), (15.0, 9.0), (20.0, 9.0)),
                ((9.0, 20.0), (9.0, 15.0), (4.0, 15.0)),
                ((15.0, 20.0), (15.0, 15.0), (20.0, 15.0)),
            ] {
                poly(b, &[a, c, d]);
            }
        }
        Icon::Sun => {
            // Short rays well apart from the disc (unlike the gear's ring of teeth).
            b.circle(p(12.0, 12.0), 3.6);
            for i in 0..8 {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                poly(b, &[(12.0 + c * 7.4, 12.0 + s * 7.4), (12.0 + c * 9.4, 12.0 + s * 9.4)]);
            }
        }
        Icon::Moon => {
            // A disc of radius 8 less one of radius 7 up and to its right: the outer edge the
            // long way round, then the inner one back (their crossings worked out beforehand).
            arc(b, (12.0, 12.0), 8.0, 12.0, 258.0);
            arc(b, (16.5, 7.5), 7.0, 208.4, 61.6);
        }
        Icon::Gear => {
            b.circle(p(12.0, 12.0), 3.0);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (s, c) = a.sin_cos();
                let (r0, r1) = if i % 2 == 0 { (6.8, 9.2) } else { (6.3, 8.7) };
                poly(b, &[(12.0 + c * r0, 12.0 + s * r0), (12.0 + c * r1, 12.0 + s * r1)]);
            }
            b.circle(p(12.0, 12.0), 6.3);
        }
        Icon::Pencil => {
            poly(b, &[(4.5, 19.5), (5.5, 15.0), (15.5, 5.0), (18.5, 8.0), (8.5, 18.0)]);
            b.close();
            poly(b, &[(13.5, 7.0), (16.5, 10.0)]);
        }
        Icon::Cursor => {
            poly(b, &[(6.0, 4.0), (18.5, 11.0), (13.0, 12.5), (10.0, 18.0)]);
            b.close();
        }
        Icon::Rows => {
            poly(b, &[(5.0, 7.0), (19.0, 7.0)]);
            poly(b, &[(5.0, 17.0), (19.0, 17.0)]);
            for x in [6.0, 10.5, 15.0] {
                poly(b, &[(x, 12.0), (x + 2.5, 12.0)]);
            }
        }
        Icon::StackFolded => {
            for y in [6.5, 12.0, 17.5] {
                poly(b, &[(4.0, y), (20.0, y)]);
            }
        }
        Icon::StackOpen => {
            for y in [4.0, 14.0] {
                b.rounded_rectangle(p(4.0, y), Size::new(16.0, 6.0), 1.5.into());
            }
        }
        Icon::StackMixed => {
            poly(b, &[(4.0, 4.0), (20.0, 4.0)]);
            b.rounded_rectangle(p(4.0, 8.0), Size::new(16.0, 8.0), 1.5.into());
            poly(b, &[(4.0, 20.0), (20.0, 20.0)]);
        }
        Icon::Trash => {
            poly(b, &[(5.0, 7.0), (19.0, 7.0)]);
            poly(b, &[(10.0, 7.0), (10.0, 5.0), (14.0, 5.0), (14.0, 7.0)]);
            poly(b, &[(7.0, 7.0), (8.0, 19.0), (16.0, 19.0), (17.0, 7.0)]);
        }
        Icon::ChevronDown => poly(b, &[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]),
        Icon::ChevronUp => poly(b, &[(7.0, 14.0), (12.0, 9.0), (17.0, 14.0)]),
        Icon::ChevronRight => poly(b, &[(9.5, 6.0), (15.5, 12.0), (9.5, 18.0)]),
        Icon::ChevronLeft => poly(b, &[(14.5, 6.0), (8.5, 12.0), (14.5, 18.0)]),
        Icon::Speaker => {
            poly(b, &[(4.0, 9.5), (7.5, 9.5), (12.0, 5.5), (12.0, 18.5), (7.5, 14.5), (4.0, 14.5)]);
            b.close();
            arc(b, (13.0, 12.0), 3.5, -55.0, 55.0);
            arc(b, (13.0, 12.0), 6.5, -55.0, 55.0);
        }
        Icon::Audition => {
            poly(b, &[(5.0, 10.0), (8.0, 10.0), (11.5, 7.0), (11.5, 17.0), (8.0, 14.0), (5.0, 14.0)]);
            b.close();
            arc(b, (12.5, 12.0), 6.0, -42.0, 42.0);
        }
        Icon::Window => {
            b.rectangle(p(4.0, 5.0), Size::new(16.0, 14.0));
            poly(b, &[(4.0, 9.0), (20.0, 9.0)]);
        }
        Icon::Puzzle => {
            // A square body (x and y 3.5 … 20.5 with its knobs), each knob a round on a neck.
            poly(b, &[(3.5, 8.5), (7.77, 8.5)]);
            arc(b, (9.5, 6.3), 2.8, 128.2, 411.8);
            poly(b, &[(11.23, 8.5), (15.5, 8.5), (15.5, 12.77)]);
            arc(b, (17.7, 14.5), 2.8, 218.2, 501.8);
            poly(b, &[(15.5, 16.23), (15.5, 20.5), (3.5, 20.5), (3.5, 8.5)]);
        }
        Icon::Info => {
            b.circle(p(12.0, 12.0), 9.0);
            poly(b, &[(12.0, 11.0), (12.0, 16.5)]);
            poly(b, &[(12.0, 7.6), (12.0, 7.7)]);
        }
        Icon::Shape(kind) => {
            // Two cycles (random: six steps, perlin: three features) between x 3 and 21, y 6 to 18.
            use crate::model::{
                shapes::Pt,
                wave::{Wave, WaveKind},
            };
            let cycles = match kind {
                WaveKind::Random => 6.0,
                WaveKind::Perlin => 3.0,
                _ => 2.0,
            };
            let w = Wave::in_box(kind, Pt::new(3.0, 6.0), Pt::new(21.0, 18.0), cycles, 3);
            let pts: Vec<(f32, f32)> = w.anchors().iter().map(|a| (a.at.t as f32, 24.0 - a.at.d as f32)).collect();
            poly(b, &pts);
        }
        Icon::Saw => poly(b, &[(3.0, 16.0), (11.0, 7.0), (11.0, 16.0), (19.0, 7.0), (19.0, 16.0)]),
        Icon::Square => poly(b, &[(3.0, 16.0), (7.0, 16.0), (7.0, 8.0), (13.0, 8.0), (13.0, 16.0), (19.0, 16.0), (19.0, 8.0), (21.0, 8.0)]),
        Icon::Triangle => poly(b, &[(3.0, 15.0), (8.0, 8.0), (14.0, 17.0), (19.0, 10.0), (21.0, 13.0)]),
        Icon::Sine => {
            b.move_to(p(3.0, 12.0));
            b.bezier_curve_to(p(5.0, 6.0), p(8.0, 6.0), p(10.0, 12.0));
            b.bezier_curve_to(p(12.0, 18.0), p(15.0, 18.0), p(17.0, 12.0));
            b.bezier_curve_to(p(18.0, 9.0), p(20.0, 8.0), p(21.0, 10.0));
        }
        Icon::Keys => {
            b.rectangle(p(4.5, 5.5), Size::new(15.0, 13.0));
            poly(b, &[(9.5, 5.5), (9.5, 18.5)]);
            poly(b, &[(14.5, 5.5), (14.5, 18.5)]);
            poly(b, &[(7.0, 5.5), (7.0, 12.0)]);
            poly(b, &[(12.0, 5.5), (12.0, 12.0)]);
            poly(b, &[(17.0, 5.5), (17.0, 12.0)]);
        }
        Icon::Typing => {
            b.rounded_rectangle(p(3.5, 6.5), Size::new(17.0, 11.0), 2.0.into());
            for x in [7.0, 10.0, 13.0, 16.0] {
                poly(b, &[(x, 9.5), (x + 0.5, 9.5)]);
            }
            for x in [8.5, 11.5, 14.5] {
                poly(b, &[(x, 12.0), (x + 0.5, 12.0)]);
            }
            poly(b, &[(8.5, 14.5), (15.5, 14.5)]);
        }
        Icon::Tonic => {
            b.circle(p(12.0, 15.5), 3.5);
            poly(b, &[(12.0, 12.0), (12.0, 5.5)]);
            poly(b, &[(8.0, 5.5), (16.0, 5.5)]);
            poly(b, &[(6.0, 20.5), (18.0, 20.5)]);
        }
        Icon::Canvas => {
            b.rounded_rectangle(p(4.0, 5.0), Size::new(16.0, 14.0), 2.5.into());
            b.move_to(p(7.0, 15.5));
            b.bezier_curve_to(p(9.5, 7.0), p(13.0, 16.0), p(17.0, 8.5));
        }
        Icon::Brush => {
            // A paintbrush leaning right: the handle up to its rounded end, the ferrule, and the
            // bristles swelling then drawn to a point at the bottom left.
            poly(b, &[(13.4, 9.0), (18.9, 3.5)]);
            b.bezier_curve_to(p(19.9, 2.5), p(21.5, 4.1), p(20.5, 5.1));
            poly(b, &[(20.5, 5.1), (15.0, 10.6)]);
            poly(b, &[(12.4, 8.8), (15.2, 11.6), (13.0, 13.8), (10.2, 11.0)]);
            b.close();
            b.move_to(p(10.2, 11.0));
            b.bezier_curve_to(p(7.0, 11.5), p(6.6, 15.5), p(4.0, 20.0));
            b.bezier_curve_to(p(8.5, 17.4), p(12.5, 17.0), p(13.0, 13.8));
        }
        Icon::Line => {
            poly(b, &[(6.5, 17.5), (17.5, 6.5)]);
            b.circle(p(5.5, 18.5), 1.5);
            b.circle(p(18.5, 5.5), 1.5);
        }
        Icon::Curve => {
            b.move_to(p(4.5, 18.0));
            b.bezier_curve_to(p(6.0, 8.0), p(14.0, 5.5), p(19.5, 6.0));
            poly(b, &[(4.5, 18.0), (4.5, 10.0)]);
            b.circle(p(4.5, 9.0), 1.0);
            b.rectangle(p(18.0, 4.5), Size::new(3.0, 3.0));
        }
        Icon::MirrorTime => {
            poly(b, &[(8.5, 7.5), (4.0, 12.0), (8.5, 16.5)]);
            poly(b, &[(15.5, 7.5), (20.0, 12.0), (15.5, 16.5)]);
            for y in [4.0, 9.0, 14.0, 19.0] {
                poly(b, &[(12.0, y), (12.0, y + 1.5)]);
            }
        }
        Icon::MirrorPitch => {
            poly(b, &[(7.5, 8.5), (12.0, 4.0), (16.5, 8.5)]);
            poly(b, &[(7.5, 15.5), (12.0, 20.0), (16.5, 15.5)]);
            for x in [4.0, 9.0, 14.0, 19.0] {
                poly(b, &[(x, 12.0), (x + 1.5, 12.0)]);
            }
        }
        Icon::Clock => {
            arc(b, (12.0, 12.0), 7.5, 200.0, 520.0);
            poly(b, &[(3.2, 7.6), (4.95, 9.43), (7.2, 8.4)]);
            poly(b, &[(12.0, 8.0), (12.0, 12.0), (14.8, 13.8)]);
        }
        Icon::Version => {
            // The stem between its two ends, the branch leaving it for a third.
            poly(b, &[(7.0, 7.5), (7.0, 16.5)]);
            poly(b, &[(7.0, 14.0), (14.8, 9.6)]);
            for (x, y) in [(7.0, 5.0), (7.0, 19.0), (17.0, 8.5)] {
                b.move_to(p(x + 2.4, y));
                b.circle(p(x, y), 2.4);
            }
        }
        Icon::Knob => {
            b.circle(p(12.0, 13.0), 6.0);
            poly(b, &[(12.0, 13.0), (15.0, 9.5)]);
            poly(b, &[(5.0, 19.5), (4.0, 20.5)]);
            poly(b, &[(19.0, 19.5), (20.0, 20.5)]);
            poly(b, &[(12.0, 4.5), (12.0, 3.0)]);
        }
        Icon::Bars => {
            poly(b, &[(3.5, 8.0), (20.5, 8.0)]);
            poly(b, &[(3.5, 16.0), (20.5, 16.0)]);
            for x in [3.5, 12.0, 20.5] {
                poly(b, &[(x, 8.0), (x, 16.0)]);
            }
        }
        Icon::Agent => {
            poly(b, &[(12.0, 3.5), (13.6, 10.4), (20.5, 12.0), (13.6, 13.6), (12.0, 20.5), (10.4, 13.6), (3.5, 12.0), (10.4, 10.4)]);
            b.close();
        }
        Icon::Duplicate => {
            b.rounded_rectangle(p(4.5, 8.5), Size::new(11.0, 11.0), 2.0.into());
            // The copy behind shows only its top and right edges.
            poly(b, &[(8.5, 6.5), (8.5, 4.5), (19.5, 4.5), (19.5, 15.5), (17.5, 15.5)]);
        }
        Icon::Spectrum => {
            poly(b, &[(3.5, 16.0), (8.0, 9.0), (11.5, 13.5), (15.0, 7.0), (20.5, 16.0)]);
            poly(b, &[(3.5, 19.5), (20.5, 19.5)]);
        }
        Icon::Scope => {
            // A cycle and a half of a sine, clear of the baseline.
            let pts: Vec<(f32, f32)> = (0..=32)
                .map(|i| {
                    let t = i as f32 / 32.0;
                    (3.5 + 17.0 * t, 10.5 - 4.5 * (std::f32::consts::TAU * 1.5 * t).sin())
                })
                .collect();
            poly(b, &pts);
            poly(b, &[(3.5, 19.5), (20.5, 19.5)]);
        }
        Icon::Drift => {
            // A low trace, points rising from its peaks.
            poly(b, &[(3.5, 19.5), (8.0, 16.0), (12.0, 18.0), (16.0, 15.0), (20.5, 19.5)]);
            for (x, y) in [(8.0, 10.0), (16.0, 6.0)] {
                b.move_to(p(x + 0.5, y));
                b.circle(p(x, y), 0.5);
            }
        }
        Icon::Dog => {
            // The head, two ears hanging from its top, the eyes, the nose and a smile.
            b.move_to(p(18.0, 12.5));
            b.circle(p(12.0, 12.5), 6.0);
            b.move_to(p(7.6, 8.4));
            b.bezier_curve_to(p(4.0, 5.6), p(2.2, 9.5), p(4.6, 14.6));
            b.bezier_curve_to(p(5.4, 14.2), p(5.9, 13.2), p(6.1, 12.0));
            b.move_to(p(16.4, 8.4));
            b.bezier_curve_to(p(20.0, 5.6), p(21.8, 9.5), p(19.4, 14.6));
            b.bezier_curve_to(p(18.6, 14.2), p(18.1, 13.2), p(17.9, 12.0));
            b.move_to(p(10.3, 11.2));
            b.circle(p(9.7, 11.2), 0.6);
            b.move_to(p(14.9, 11.2));
            b.circle(p(14.3, 11.2), 0.6);
            poly(b, &[(11.0, 13.6), (13.0, 13.6), (12.0, 14.8)]);
            b.close();
            poly(b, &[(12.0, 14.8), (12.0, 15.6)]);
            b.move_to(p(10.0, 15.4));
            b.bezier_curve_to(p(10.6, 16.6), p(11.6, 16.5), p(12.0, 15.6));
            b.bezier_curve_to(p(12.4, 16.5), p(13.4, 16.6), p(14.0, 15.4));
        }
        Icon::Perf => {
            b.rounded_rectangle(p(3.5, 4.5), Size::new(12.0, 15.0), 2.0.into());
            poly(b, &[(3.5, 12.0), (15.5, 12.0)]);
            poly(b, &[(9.5, 4.5), (9.5, 19.5)]);
            b.move_to(p(11.5, 9.0));
            b.circle(p(9.5, 9.0), 2.0);
            poly(b, &[(19.5, 4.5), (19.5, 19.5)]);
            poly(b, &[(17.5, 10.0), (21.5, 10.0)]);
        }
        Icon::Smooth => {
            poly(b, &[(3.0, 14.0), (5.0, 9.5), (7.0, 15.0), (9.0, 10.5)]);
            b.bezier_curve_to(p(12.0, 7.5), p(15.5, 16.5), p(21.0, 10.0));
        }
        Icon::Expression => {
            b.move_to(p(3.0, 17.0));
            b.bezier_curve_to(p(8.0, 6.0), p(15.0, 5.5), p(21.0, 9.0));
            b.bezier_curve_to(p(15.0, 10.5), p(9.0, 13.0), p(3.0, 17.0));
            b.close();
        }
        Icon::BlockChord => {
            // A box leaning right (an up-arpeggio), its top and bottom notes the edges, two rows
            // between.
            poly(b, &[(4.0, 19.0), (16.0, 19.0), (20.0, 5.0), (8.0, 5.0)]);
            b.close();
            for (y, x0, x1) in [(14.33_f32, 9.6_f32, 13.8_f32), (9.67, 10.9, 15.1)] {
                poly(b, &[(x0, y), (x1, y)]);
            }
        }
        Icon::Search => {
            b.circle(p(10.5, 10.5), 6.0);
            poly(b, &[(15.0, 15.0), (20.0, 20.0)]);
        }
        Icon::Close => {
            poly(b, &[(7.0, 7.0), (17.0, 17.0)]);
            poly(b, &[(17.0, 7.0), (7.0, 17.0)]);
        }
        Icon::Fork => {
            // The tines meet in a rounded yoke; the stem stands under it.
            poly(b, &[(17.0, 2.5), (17.0, 9.5)]);
            b.arc(canvas::path::Arc { center: p(12.0, 9.5), radius: 5.0, start_angle: Radians(0.0), end_angle: Radians(std::f32::consts::PI) });
            b.line_to(p(7.0, 2.5));
            poly(b, &[(12.0, 14.5), (12.0, 21.5)]);
        }
        Icon::ModCurve => {
            // A wave of dots.
            for k in 0..6 {
                let x = 2.5 + k as f32 * 3.8;
                let y = 12.0 - 6.0 * ((x - 2.5) / 19.0 * std::f32::consts::TAU).sin();
                b.move_to(p(x + 0.4, y));
                b.circle(p(x, y), 0.4);
            }
        }
        Icon::Scissors => {
            // Open, blades up: the two loops below, each blade from its loop through the pivot.
            b.circle(p(6.5, 18.5), 3.0);
            b.circle(p(17.5, 18.5), 3.0);
            poly(b, &[(8.2, 16.0), (17.0, 3.0)]);
            poly(b, &[(15.8, 16.0), (7.0, 3.0)]);
        }
        Icon::Knife => {
            // A kitchen knife lying across, unlike the brush's lean: the handle on the left, a
            // gap, then the blade, its spine straight out to the point and its edge sweeping up
            // to it.
            b.rounded_rectangle(p(1.5, 9.5), Size::new(7.0, 4.0), 2.0.into());
            poly(b, &[(10.0, 15.0), (10.0, 9.0), (22.5, 9.0)]);
            b.bezier_curve_to(p(19.5, 13.5), p(15.0, 15.0), p(10.0, 15.0));
            b.close();
        }
        Icon::PerStep => {
            for x in [3.5, 9.5, 15.5] {
                poly(b, &[(x, 12.0), (x + 5.0, 12.0)]);
                poly(b, &[(x, 16.5), (x, 19.0)]);
            }
            poly(b, &[(21.5, 16.5), (21.5, 19.0)]);
        }
        Icon::Lock => {
            b.rounded_rectangle(p(5.5, 11.5), Size::new(13.0, 9.0), 1.5.into());
            poly(b, &[(8.5, 11.5), (8.5, 8.0)]);
            arc(b, (12.0, 8.0), 3.5, 180.0, 360.0);
            poly(b, &[(15.5, 8.0), (15.5, 11.5)]);
        }
        Icon::LockOpen => {
            b.rounded_rectangle(p(5.5, 11.5), Size::new(13.0, 9.0), 1.5.into());
            poly(b, &[(8.5, 11.5), (8.5, 6.5)]);
            arc(b, (12.0, 6.5), 3.5, 180.0, 360.0);
            poly(b, &[(15.5, 6.5), (15.5, 8.0)]);
        }
        Icon::Strike => poly(b, &[(5.0, 19.0), (19.0, 5.0)]),
        Icon::Eye | Icon::EyeOff => {
            b.move_to(p(3.0, 12.0));
            b.bezier_curve_to(p(7.0, 6.0), p(17.0, 6.0), p(21.0, 12.0));
            b.bezier_curve_to(p(17.0, 18.0), p(7.0, 18.0), p(3.0, 12.0));
            b.move_to(p(13.8, 12.0));
            b.circle(p(12.0, 12.0), 1.8);
            if icon == Icon::EyeOff {
                poly(b, &[(5.0, 19.0), (19.0, 5.0)]);
            }
        }
        Icon::Mixdown => {
            b.circle(p(12.0, 12.0), 8.5);
            b.move_to(p(13.6, 12.0));
            b.circle(p(12.0, 12.0), 1.6);
            arc(b, (12.0, 12.0), 5.2, 200.0, 250.0);
            arc(b, (12.0, 12.0), 5.2, 20.0, 70.0);
        }
        Icon::Target => {
            b.circle(p(12.0, 12.0), 6.0);
            poly(b, &[(12.0, 3.0), (12.0, 7.5)]);
            poly(b, &[(12.0, 16.5), (12.0, 21.0)]);
            poly(b, &[(3.0, 12.0), (7.5, 12.0)]);
            poly(b, &[(16.5, 12.0), (21.0, 12.0)]);
            b.move_to(p(13.2, 12.0));
            b.circle(p(12.0, 12.0), 1.2);
        }
        Icon::Physics => {
            arc(b, (13.0, 19.0), 9.0, 180.0, 245.0);
            poly(b, &[(11.0, 10.0), (16.0, 7.7)]);
            b.move_to(p(20.6, 6.0));
            b.circle(p(19.0, 6.0), 1.6);
        }
        Icon::Magnet => {
            poly(b, &[(6.0, 5.0), (6.0, 12.0)]);
            poly(b, &[(18.0, 5.0), (18.0, 12.0)]);
            arc(b, (12.0, 12.0), 6.0, 0.0, 180.0);
            poly(b, &[(6.0, 8.0), (9.5, 8.0)]);
            poly(b, &[(14.5, 8.0), (18.0, 8.0)]);
            arc(b, (12.0, 12.0), 2.5, 0.0, 180.0);
            poly(b, &[(9.5, 5.0), (9.5, 12.0)]);
            poly(b, &[(14.5, 5.0), (14.5, 12.0)]);
        }
    });
    (path, fill)
}

/// Draws `which` `size` pixels square into a canvas frame, centred on `at` (for canvases that
/// show icons themselves, such as the drum gutter).
pub fn draw(f: &mut Frame, which: Icon, at: Point, size: f32, color: Color) {
    draw_weighted(f, which, at, size, color, WEIGHT);
}

/// [`draw`] with a stroke `weight` points wide.
pub fn draw_weighted(f: &mut Frame, which: Icon, at: Point, size: f32, color: Color, weight: f32) {
    f.with_save(|f| {
        let scale = size / 24.0;
        f.translate(Vector::new(at.x - size / 2.0, at.y - size / 2.0));
        f.scale(scale);
        let (path, fill) = shape(which);
        if fill {
            f.fill(&path, color);
        } else {
            let stroke = Stroke { width: weight / scale.max(0.1), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            f.stroke(&path, stroke.with_color(color));
        }
    });
}

impl<M> canvas::Program<M> for Glyph {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let size = bounds.width.min(bounds.height);
        draw_weighted(&mut f, self.icon, Point::new(bounds.width / 2.0, bounds.height / 2.0), size, self.color, self.weight);
        vec![f.into_geometry()]
    }
}

/// A play triangle or a stop square drawn to fill `size` (no icon margin): the triangle `size`
/// tall, the square [`STOP_SIDE`] of that, so the two weigh alike (a square reads heavier than
/// a triangle of its height). For controls whose glyph is the whole button.
pub fn play_stop<'a, M: 'a>(stop: bool, size: f32, color: Color) -> Element<'a, M> {
    canvas::Canvas::new(PlayStop { stop, color }).width(size).height(size).into()
}

/// The stop square's side, as a part of the triangle's height.
pub const STOP_SIDE: f32 = 0.72;

struct PlayStop {
    stop: bool,
    color: Color,
}

impl<M> canvas::Program<M> for PlayStop {
    type State = ();

    fn draw(&self, _state: &(), renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let h = bounds.width.min(bounds.height);
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        if self.stop {
            let s = h * STOP_SIDE;
            f.fill(&Path::rounded_rectangle(Point::new(c.x - s / 2.0, c.y - s / 2.0), Size::new(s, s), (s * 0.12).into()), self.color);
        } else {
            // Equilateral-ish (width 0.82 of its height), centred on its area's centre, not
            // its box's, so it does not lean left.
            let w = h * 0.82;
            let x0 = c.x - w / 3.0;
            let mut b = Builder::new();
            b.move_to(Point::new(x0, c.y - h / 2.0));
            b.line_to(Point::new(x0, c.y + h / 2.0));
            b.line_to(Point::new(x0 + w, c.y));
            b.close();
            f.fill(&b.build(), self.color);
        }
        vec![f.into_geometry()]
    }
}
