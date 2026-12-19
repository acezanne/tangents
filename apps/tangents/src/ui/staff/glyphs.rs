//! The music font (SMuFL code points): loaded at runtime from `assets/fonts-notation` (or the
//! bundle's `Resources/fonts-notation`) when the file is there, nothing compiled in. Glyphs are
//! drawn as paths from their outlines (so a glyph's origin sits exactly on the staff line or
//! space it is placed at, the SMuFL convention), cached once per glyph at a reference size.

use iced::Font;
use iced::advanced::graphics::text::{Paragraph, cosmic_text, font_system};
use iced::advanced::text::{Alignment, LineHeight, Paragraph as _, Shaping, Text, Wrapping};
use iced::widget::canvas::Path;
use iced::{Pixels, Point, Size, alignment};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::OnceLock;

/// The font file, in the notation fonts folder.
const FILE: &str = "Bravura.otf";
const DIR: &str = "fonts-notation";

/// The size outlines are read at (scaled when drawn).
const REF: f32 = 100.0;

// SMuFL code points.
pub const BRACE: char = '\u{E000}';
pub const G_CLEF: char = '\u{E050}';
pub const F_CLEF: char = '\u{E062}';
pub const TIME_0: u32 = 0xE080;
pub const HEAD_WHOLE: char = '\u{E0A2}';
pub const HEAD_HALF: char = '\u{E0A3}';
pub const HEAD_BLACK: char = '\u{E0A4}';
pub const DOT: char = '\u{E1E7}';
pub const FLAGS_UP: [char; 3] = ['\u{E240}', '\u{E242}', '\u{E244}'];
pub const FLAGS_DOWN: [char; 3] = ['\u{E241}', '\u{E243}', '\u{E245}'];
pub const FLAT: char = '\u{E260}';
pub const NATURAL: char = '\u{E261}';
pub const SHARP: char = '\u{E262}';
pub const DOUBLE_SHARP: char = '\u{E263}';
pub const DOUBLE_FLAT: char = '\u{E264}';
/// Whole, half, quarter, eighth, sixteenth, thirty-second.
pub const RESTS: [char; 6] = ['\u{E4E3}', '\u{E4E4}', '\u{E4E5}', '\u{E4E6}', '\u{E4E7}', '\u{E4E8}'];
pub const TUPLET_3: char = '\u{E883}';

/// The font file's path: beside the executable in a bundle, else the checkout's.
fn file() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let bundled = exe.as_ref().and_then(|e| Some(e.parent()?.parent()?.join("Resources").join(DIR).join(FILE)));
    let checkout = Some(FsPath::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(DIR).join(FILE));
    [bundled, checkout].into_iter().flatten().find(|p| p.is_file())
}

/// The music font, loaded the first time it is asked; none if its file is not there.
pub fn font() -> Option<Font> {
    static FONT: OnceLock<Option<Font>> = OnceLock::new();
    *FONT.get_or_init(|| {
        let bytes = std::fs::read(file()?).ok()?;
        let mut fs = font_system().write().ok()?;
        let families = |fs: &mut iced::advanced::graphics::text::FontSystem| -> Vec<String> {
            fs.raw().db().faces().flat_map(|f| f.families.iter().map(|(n, _)| n.clone())).collect()
        };
        let before = families(&mut fs);
        fs.load_font(std::borrow::Cow::Owned(bytes));
        // The family the file declares: the one that was not there before.
        let name = families(&mut fs).into_iter().find(|n| !before.contains(n))?;
        let name: &'static str = Box::leak(name.into_boxed_str());
        Some(Font { family: iced::font::Family::Name(name), ..Font::DEFAULT })
    })
}

/// One outline command, at the reference size, y down.
#[derive(Debug, Clone, Copy)]
enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A glyph's outline at the reference size.
#[derive(Debug, Clone, Default)]
struct Outline {
    segs: Vec<Seg>,
    /// Its ink's extent: left, top, right, bottom (y down from the baseline).
    bounds: [f32; 4],
}

thread_local! {
    static OUTLINES: RefCell<HashMap<char, Outline>> = RefCell::new(HashMap::new());
}

fn read(c: char, font: Font) -> Outline {
    let content = c.to_string();
    let paragraph = Paragraph::with_text(Text {
        content: content.as_str(),
        bounds: Size::INFINITE,
        size: Pixels(REF),
        line_height: LineHeight::default(),
        font,
        align_x: Alignment::Left,
        align_y: alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    });
    let mut out = Outline { bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN], ..Outline::default() };
    let mut cache = cosmic_text::SwashCache::new();
    let Ok(mut fs) = font_system().write() else {
        return out;
    };
    for run in paragraph.buffer().layout_runs() {
        for g in run.glyphs {
            let (ox, oy) = (g.x + g.x_offset, g.y_offset);
            let Some(cmds) = cache.get_outline_commands(fs.raw(), g.physical((0.0, 0.0), 1.0).cache_key) else {
                continue;
            };
            for cmd in cmds {
                out.segs.push(seg(*cmd, ox, oy));
            }
        }
    }
    for s in &out.segs {
        let pts: &[(f32, f32)] = &match *s {
            Seg::Move(x, y) | Seg::Line(x, y) => vec![(x, y)],
            Seg::Quad(a, b, x, y) => vec![(a, b), (x, y)],
            Seg::Cubic(a, b, c, d, x, y) => vec![(a, b), (c, d), (x, y)],
            Seg::Close => vec![],
        };
        for &(x, y) in pts {
            out.bounds = [out.bounds[0].min(x), out.bounds[1].min(y), out.bounds[2].max(x), out.bounds[3].max(y)];
        }
    }
    if out.segs.is_empty() {
        out.bounds = [0.0; 4];
    }
    out
}

fn seg(cmd: cosmic_text::Command, ox: f32, oy: f32) -> Seg {
    use cosmic_text::Command;
    match cmd {
        Command::MoveTo(a) => Seg::Move(a.x + ox, oy - a.y),
        Command::LineTo(a) => Seg::Line(a.x + ox, oy - a.y),
        Command::QuadTo(a, b) => Seg::Quad(a.x + ox, oy - a.y, b.x + ox, oy - b.y),
        Command::CurveTo(a, b, c) => Seg::Cubic(a.x + ox, oy - a.y, b.x + ox, oy - b.y, c.x + ox, oy - c.y),
        Command::Close => Seg::Close,
    }
}

fn with<R>(c: char, f: impl FnOnce(&Outline) -> R) -> Option<R> {
    let font = font()?;
    OUTLINES.with(|o| {
        let mut o = o.borrow_mut();
        let outline = o.entry(c).or_insert_with(|| read(c, font));
        Some(f(outline))
    })
}

/// Glyph `c` at `size` (one em: four staff spaces) with its origin at `at`.
pub fn path(c: char, size: f32, at: Point) -> Option<Path> {
    with(c, |o| {
        let k = size / REF;
        let q = |x: f32, y: f32| Point::new(at.x + x * k, at.y + y * k);
        Path::new(|b| {
            for s in &o.segs {
                match *s {
                    Seg::Move(x, y) => b.move_to(q(x, y)),
                    Seg::Line(x, y) => b.line_to(q(x, y)),
                    Seg::Quad(a, c, x, y) => b.quadratic_curve_to(q(a, c), q(x, y)),
                    Seg::Cubic(a, c, d, e, x, y) => b.bezier_curve_to(q(a, c), q(d, e), q(x, y)),
                    Seg::Close => b.close(),
                }
            }
        })
    })
}

/// Glyph `c`'s ink width at `size` (0 without the font).
pub fn width(c: char, size: f32) -> f32 {
    with(c, |o| (o.bounds[2] - o.bounds[0]).max(0.0) * size / REF).unwrap_or(0.0)
}

/// Glyph `c`'s ink extent at `size`: left, top, right, bottom from its origin (y down).
pub fn bounds(c: char, size: f32) -> [f32; 4] {
    with(c, |o| o.bounds.map(|v| v * size / REF)).unwrap_or([0.0; 4])
}
