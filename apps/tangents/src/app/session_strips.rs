//! The session page's three strips over one time scale: the waveform, the sound's picture (one of
//! four, see `model::sound_view`), and the session as tangents draws its projects (see
//! `model::session_map`, `ui::tile`) with its chords and parts along the foot. One playhead runs
//! through all three; a press or drag on any of them scrubs. Each zooms vertically by its slider
//! or alt + scroll, and scrolls while part of it is out of view.
//!
//! The two pictures are worked out once, off the UI thread, and kept for the last few sessions
//! opened; the strips draw from them, and again only when something they show changes.

use super::session_page::Page;
use super::sessions::SessMsg;
use super::{Message, Tangents};
use crate::model::preview::Preview;
use crate::model::session_map::{self, SessionMap, Span};
use crate::model::sessions as ss;
use crate::model::sound_view::{self as sv, SoundView, Style};
use crate::model::strips::{self, LANE_H, LANES_H, Strip, VZoom, Z_MAX};
use crate::model::unroll::{self as un, Sounded};
use crate::ui::chord_block;
use crate::ui::heat::{Band, heat};
use crate::ui::theme::{self, CAPTION, fade, ink};
use crate::ui::tile;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{canvas as canvas_of, column, container, row, space, stack, vertical_slider};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};
use soundcraft_playback::session_rec::{PEAK_FRAMES, peak_of};
use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Sessions whose pictures are kept.
const KEPT: usize = 4;
/// The zoom sliders' column.
const SLIDER_W: f32 = 14.0;
/// The spectrum's picture at most: this many columns and rows.
const SPEC_COLS: f32 = 1200.0;
const SPEC_LINES: usize = 64;
/// A semitone quieter than this is not drawn.
const NOTE_FLOOR: f32 = 0.06;
const MARGIN: f32 = 2.0;

/// Both pictures of a session.
#[derive(Clone)]
pub struct Pictures {
    pub sound: Arc<SoundView>,
    pub map: Arc<SessionMap>,
}

/// The pictures being made on their thread; let go of, it stops.
pub struct Loading {
    done: Arc<Mutex<Option<Pictures>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Tangents {
    /// The page's pictures: those kept, else made on a thread (tests and pictures: here).
    pub(super) fn page_pictures(&mut self) {
        let Some(p) = &self.sess.page else { return };
        let key = (p.meta.id.clone(), p.meta.frames);
        if let Some(i) = self.sess.pictures.iter().position(|k| k.0 == key) {
            let kept = self.sess.pictures.remove(i);
            let pictures = kept.1.clone();
            self.sess.pictures.push(kept);
            if let Some(p) = &mut self.sess.page {
                p.pictures = Some(pictures);
            }
            return;
        }
        // The project as it was when the recording began (its history has it), else as it is.
        let was = p.meta.start_step.as_ref().and_then(|id| self.projects.history.as_ref()?.load(id).ok());
        let as_it_is = was.is_none();
        let (session, file) = was.map_or_else(|| (self.studio.engine.session().clone(), self.projects.meta.clone()), |s| (s.session, s.meta));
        let (dir, meta) = (p.dir.clone(), p.meta.clone());
        let done = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (d, s) = (Arc::clone(&done), Arc::clone(&stop));
        let work = move || {
            let events = un::parse(&std::fs::read_to_string(dir.join(ss::LOG)).unwrap_or_default());
            let map = Arc::new(session_map::build(&session, &file, &meta, &events));
            let mut master = crate::encode::Master::open(&dir.join(ss::MASTER)).ok();
            let mut read = |from: u64, n: usize| master.as_mut().map_or_else(Vec::new, |m| m.read(from, n));
            if let Some(sound) = sv::analyse(meta.frames, meta.rate, &mut read, &|| s.load(Ordering::Relaxed)) {
                *d.lock().unwrap_or_else(PoisonError::into_inner) = Some(Pictures { sound: Arc::new(sound), map });
            }
        };
        if cfg!(test) || crate::isolation::on() {
            work();
        } else if let Err(e) = std::thread::Builder::new().name("session pictures".into()).spawn(work) {
            self.report(Err(e.to_string()));
            return;
        }
        if let Some(p) = &mut self.sess.page {
            p.as_it_is = as_it_is;
            p.loading = Some(Loading { done, stop });
        }
        self.pictures_tick();
    }

    /// Upkeep: pictures made are shown, and kept.
    pub(super) fn pictures_tick(&mut self) {
        let Some(p) = &mut self.sess.page else { return };
        let Some(l) = &p.loading else { return };
        // (Its thread gone without them: it failed; the strips say nothing came. Asked first: it
        // may end between the two.)
        let gone = Arc::strong_count(&l.done) == 1;
        let done = l.done.lock().unwrap_or_else(PoisonError::into_inner).take();
        if done.is_none() && !gone {
            return;
        }
        p.loading = None;
        if let Some(pictures) = done {
            p.pictures = Some(pictures.clone());
            // Drawn from the project as it is now, it is made again next time.
            if !p.as_it_is {
                self.sess.pictures.push(((p.meta.id.clone(), p.meta.frames), pictures));
                let over = self.sess.pictures.len().saturating_sub(KEPT);
                self.sess.pictures.drain(..over);
            }
        }
    }

    /// The strips, their zoom sliders at the right.
    pub(super) fn session_strips<'a>(&'a self, p: &'a Page) -> Element<'a, Message> {
        let by_note = self.look.prefs.note_colours.by_note();
        let mut col = column![].spacing(strips::GAP).width(Length::Fill);
        let mut sliders = column![].spacing(strips::GAP).width(SLIDER_W);
        for s in Strip::ALL {
            col = col.push(strip(p, s, by_note));
            let z = p.zoom[s.index()].z;
            let h = if s == Strip::Tangents { s.height() - LANES_H } else { s.height() };
            let slider = vertical_slider(0.0f32..=1.0, (z.ln() / Z_MAX.ln()).clamp(0.0, 1.0), move |t| Message::Sess(SessMsg::VZoom(s, t)))
                .step(0.001f32)
                .default(0.0f32)
                .on_release(Message::Sess(SessMsg::VZoomEnd(s)))
                .width(SLIDER_W - 2.0)
                .height(h - 8.0)
                .style(theme::zoom_slider);
            sliders = sliders.push(container(slider).height(s.height()).padding([4, 0]).align_x(Alignment::Center).width(Length::Fill));
        }
        let head = canvas_of(Head { at: p.head(), frames: p.meta.frames }).width(Length::Fill).height(strips::stack_h());
        let options = Style::ALL.iter().map(|k| (k.label().to_string(), *k == p.prefs.style, Some(Message::Sess(SessMsg::Style(*k))))).collect();
        let switch = container(crate::ui::controls::group(options)).style(|_: &Theme| container::Style {
            background: Some(fade(crate::ui::note_colour::ground(), 0.86).into()),
            border: iced::Border { radius: 99.0.into(), ..iced::Border::default() },
            ..container::Style::default()
        });
        let switch = container(switch).align_x(Alignment::End).width(Length::Fill).padding(iced::Padding { top: Strip::Sound.top() + 5.0, right: 6.0, ..iced::Padding::ZERO });
        row![stack![col, head, switch].width(Length::Fill), sliders].spacing(6).into()
    }
}

impl Tangents {
    /// Screenshots: the open page's picture of the sound (`session-style:<spectrum|notes|
    /// loudness|bands>`), a strip zoomed (`session-zoom:<wave|sound|tangents>`), the export's
    /// formats, the playhead part way.
    pub(super) fn look_session_page(&mut self, name: &str) -> bool {
        let m = match name.strip_prefix("session-").unwrap_or_default() {
            "export" => SessMsg::ExportOpen,
            "head" => SessMsg::Seek(0.62),
            "zoom:wave" => SessMsg::VZoomTo(Strip::Wave, VZoom::default().zoomed(3.0, 0.5)),
            "zoom:sound" => SessMsg::VZoomTo(Strip::Sound, VZoom::default().zoomed(3.0, 0.3)),
            "zoom:tangents" => SessMsg::VZoomTo(Strip::Tangents, VZoom::default().zoomed(3.0, 0.75)),
            other => match other.strip_prefix("style:").and_then(|l| Style::ALL.into_iter().find(|s| s.label() == l)) {
                Some(s) => SessMsg::Style(s),
                None => return false,
            },
        };
        let _ = self.update(Message::Sess(m));
        self.sess.page.is_some()
    }
}

/// One strip: its ground, its picture (where it is a grid of colours), and what is drawn and
/// pressed over it.
fn strip<'a>(p: &'a Page, s: Strip, by_note: bool) -> Element<'a, Message> {
    let v = View { page: p, strip: s, by_note };
    let key = v.key();
    let drawn = canvas_of(v).width(Length::Fill).height(Length::Fill);
    let style = p.prefs.style;
    let picture: Element<'a, Message> = match &p.pictures {
        Some(k) if s == Strip::Sound && !style.centred() => {
            let (sound, zoom) = (&k.sound, p.zoom[s.index()]);
            heat(key, move |size| if style == Style::Notes { note_bands(sound, zoom, size) } else { spectrum_bands(sound, zoom, size) })
        }
        _ => space().width(Length::Fill).height(Length::Fill).into(),
    };
    container(stack![picture, drawn])
        .width(Length::Fill)
        .height(s.height())
        .style(|_: &Theme| container::Style { background: Some(theme::grid_field().into()), ..container::Style::default() })
        .into()
}

/// A level's colour, quiet to loud: out of the ground, through the spectrum's and the accent, to
/// the ink.
fn ramp(v: f32) -> Color {
    let ground = crate::ui::note_colour::ground();
    let stops = [
        (0.0f32, ground),
        (0.35, theme::mix(ground, theme::accent(), 0.35)),
        (0.7, theme::accent()),
        (0.9, theme::mix(theme::accent(), theme::spectrum(), 0.8)),
        (1.0, Color { a: 1.0, ..theme::text() }),
    ];
    let i = stops.iter().rposition(|s| v >= s.0).unwrap_or(0).min(stops.len() - 2);
    let (a, b) = (stops[i], stops[i + 1]);
    theme::mix(a.1, b.1, (v - a.0) / (b.0 - a.0))
}

fn spectrum_bands(s: &SoundView, z: VZoom, size: Size) -> Vec<Band> {
    let cols = size.width.clamp(2.0, SPEC_COLS) as usize;
    let table: Vec<Color> = (0..=255).map(|i| ramp(i as f32 / 255.0)).collect();
    let (lo, hi) = z.range();
    // A line of colours at a height of the strip, from the rows either side of it.
    let line = |j: usize| -> Vec<Color> {
        let v = hi - (hi - lo) * j as f32 / SPEC_LINES as f32;
        let r = (v * sv::SPEC_ROWS as f32 - 0.5).clamp(0.0, (sv::SPEC_ROWS - 1) as f32);
        let (a, t) = (r.floor(), r.fract());
        (0..cols)
            .map(|c| {
                let span = s.span(c, cols);
                let (p, q) = (s.spec_at(span, a as usize), s.spec_at(span, a as usize + 1));
                table[((p + (q - p) * t).powf(1.35) * 255.0) as usize]
            })
            .collect()
    };
    let lines: Vec<Vec<Color>> = (0..=SPEC_LINES).map(line).collect();
    let at = |j: usize| j as f32 / SPEC_LINES as f32;
    lines
        .windows(2)
        .enumerate()
        .map(|(j, w)| Band { top: at(j), bottom: at(j + 1), cells: w[0].iter().zip(&w[1]).map(|(a, b)| Some([*a, *b])).collect() })
        .collect()
}

fn note_bands(s: &SoundView, z: VZoom, size: Size) -> Vec<Band> {
    let cols = size.width.clamp(2.0, SPEC_COLS) as usize;
    let ground = crate::ui::note_colour::ground();
    let inks = crate::ui::note_colour::table();
    let rows = sv::NOTE_ROWS as f32;
    let mut out = Vec::new();
    for r in 0..sv::NOTE_ROWS {
        let (top, bottom) = (z.y((r + 1) as f32 / rows, 1.0), z.y(r as f32 / rows, 1.0));
        if bottom <= 0.0 || top >= 1.0 {
            continue;
        }
        let ink = inks[(usize::from(sv::NOTE_LO) + r) % 12];
        let level = |c: usize| s.note_at(s.span(c, cols), r);
        let cells = (0..cols)
            .map(|c| {
                // Drawn where it or a neighbour sounds, so it fades in and out.
                let near = level(c.saturating_sub(1)).max(level(c)).max(level((c + 1).min(cols - 1)));
                (near > NOTE_FLOOR).then(|| [theme::mix(ground, ink, level(c).powf(1.4)); 2])
            })
            .collect();
        out.push(Band { top: top.max(0.0), bottom: bottom.min(1.0), cells });
    }
    out
}

/// What is drawn on a strip, and its gestures.
struct View<'a> {
    page: &'a Page,
    strip: Strip,
    by_note: bool,
}

#[derive(Default)]
struct ViewState {
    pressed: bool,
    alt: bool,
    drawn: canvas::Cache,
    key: Cell<u64>,
}

impl View<'_> {
    fn zoom(&self) -> VZoom {
        self.page.zoom[self.strip.index()]
    }

    /// Changes whenever what is drawn does.
    fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let z = self.zoom();
        (theme::generation(), z.z.to_bits(), z.mid.to_bits(), self.by_note, self.page.prefs.style as u8).hash(&mut h);
        (&self.page.meta.id, self.page.meta.frames, self.page.pictures.is_some(), self.page.loading.is_some()).hash(&mut h);
        h.finish()
    }

    /// Whether its heights are levels about its middle (then it only grows, never scrolls).
    fn centred(&self) -> bool {
        match self.strip {
            Strip::Wave => true,
            Strip::Sound => self.page.prefs.style.centred(),
            Strip::Tangents => false,
        }
    }

    /// The height its zoom acts on (not the chords' and parts' lanes).
    fn picture_h(&self) -> f32 {
        if self.strip == Strip::Tangents { self.strip.height() - LANES_H } else { self.strip.height() }
    }

    fn wheel(&self, delta: mouse::ScrollDelta, up: f32, alt: bool) -> Option<Action<Message>> {
        let (dy, lines) = match delta {
            mouse::ScrollDelta::Lines { y, .. } => (-y * crate::model::zoom_glide::LINE_PX, true),
            mouse::ScrollDelta::Pixels { y, .. } => (-y, false),
        };
        if dy == 0.0 {
            return None;
        }
        let z = self.zoom();
        let to = if alt {
            // The arrangement's step a notch would take many turns over this range.
            let k = (crate::model::zoom_glide::wheel_ln(dy, lines) * if lines { 5.0 } else { 2.0 }).exp() as f32;
            z.zoomed(z.z * k, if self.centred() { 0.5 } else { up })
        } else if !self.centred() && z.cut() {
            z.panned(-dy / self.picture_h())
        } else {
            return None;
        };
        // At its end the page scrolls instead (never while zooming).
        (to != z || alt).then(|| Action::publish(Message::Sess(SessMsg::VZoomTo(self.strip, to))).and_capture())
    }

    fn draw_on(&self, f: &mut Frame, theme_: &Theme) {
        let size = f.size();
        let p = self.page;
        let pictures = p.pictures.as_ref();
        bar_lines(f, p, size);
        match (self.strip, pictures) {
            (Strip::Wave, _) => wave(f, p, self.zoom(), size),
            (_, None) => {
                let words = if p.loading.is_some() { "looking at the recording…" } else { "the recording could not be read" };
                say(f, words, Point::new(size.width / 2.0, size.height / 2.0), theme::text_faint(), true);
            }
            (Strip::Sound, Some(k)) => match p.prefs.style {
                Style::Spectrum => {
                    let at = |hz: f32| (hz / sv::F_LO).ln() / (sv::F_HI / sv::F_LO).ln();
                    let marks = [(100.0, "100"), (1e3, "1k"), (1e4, "10k"), (50.0, "50"), (200.0, "200"), (500.0, "500"), (2e3, "2k"), (5e3, "5k")];
                    scale(f, self.zoom(), size, marks.iter().map(|(hz, s)| (at(*hz), (*s).to_string())));
                }
                Style::Notes => {
                    let at = |n: i32| (n as f32 + 0.5) / sv::NOTE_ROWS as f32;
                    scale(f, self.zoom(), size, (0..sv::NOTE_ROWS as i32 / 12).map(|o| (at(o * 12), format!("c{}", o + 1))));
                }
                Style::Loudness => loudness(f, &k.sound, self.zoom().z, size),
                Style::Bands => bands(f, &k.sound, self.zoom().z, size),
            },
            (Strip::Tangents, Some(k)) => {
                let h = self.picture_h();
                let look = tile::Look { size: Size::new(size.width, h), strength: 1.0, by_note: self.by_note, zoom: self.zoom(), corner: 0.0, ink: None };
                f.with_clip(Rectangle::with_size(look.size), |f| tile::paint(f, &k.map.picture, &look));
                if empty(&k.map.picture) {
                    let words = if k.map.played { "no notes, hits or audio were heard" } else { "its log does not say what played" };
                    say(f, words, Point::new(size.width / 2.0, h / 2.0), theme::text_faint(), true);
                }
                lanes(f, theme_, &k.map, h, size.width, self.by_note);
            }
        }
        let edge = Path::rectangle(Point::new(0.5, 0.5), Size::new(size.width - 1.0, size.height - 1.0));
        f.stroke(&edge, Stroke::default().with_width(1.0).with_color(ink(16)));
    }
}

fn empty(p: &Preview) -> bool {
    p.lines.is_empty() && p.notes.iter().all(|n| n.notes.is_empty()) && p.drums.iter().all(|d| d.hits.is_empty()) && p.audio.iter().all(|a| a.spans.is_empty())
}

fn say(f: &mut Frame, words: &str, at: Point, color: Color, centred: bool) {
    f.fill_text(Text {
        content: words.to_string(),
        position: at,
        color,
        size: Pixels(theme::sz(CAPTION)),
        font: theme::body(),
        shaping: theme::shaping(),
        align_x: if centred { iced::widget::text::Alignment::Center } else { iced::widget::text::Alignment::Left },
        align_y: iced::alignment::Vertical::Center,
        ..Text::default()
    });
}

/// The bars, thinned to every 2^n when they crowd.
fn bar_lines(f: &mut Frame, p: &Page, size: Size) {
    let total = p.meta.frames.max(1) as f64;
    let bar = p.meta.bar_frames().max(1.0);
    let bars = (total / bar).ceil() as u64;
    let mut every = 1u64;
    while bars > 0 && size.width / (bars as f32 / every as f32) < 8.0 {
        every *= 2;
    }
    for b in (0..=bars).step_by(every as usize) {
        let x = (b as f64 * bar / total * f64::from(size.width)) as f32;
        if x > size.width {
            break;
        }
        let x = x.round() + 0.5;
        f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, size.height)), Stroke::default().with_width(1.0).with_color(ink(14)));
    }
}

/// Marks up a strip's left edge: a tick and a word at each height in view, the first ones
/// first; one without room beside those there is left out.
fn scale(f: &mut Frame, z: VZoom, size: Size, marks: impl Iterator<Item = (f32, String)>) {
    let mut there: Vec<f32> = Vec::new();
    let ground = fade(crate::ui::note_colour::ground(), 0.72);
    for (v, words) in marks {
        let y = z.y(v, size.height);
        if !(8.0..=size.height - 7.0).contains(&y) || there.iter().any(|t| (t - y).abs() < 15.0) {
            continue;
        }
        there.push(y);
        f.fill(&Path::rounded_rectangle(Point::new(5.0, y - 6.5), Size::new(chord_block::words_w(&words) + 5.0, 13.0), 3.0.into()), ground);
        f.fill_rectangle(Point::new(0.0, y - 0.5), Size::new(4.0, 1.0), ink(120));
        say(f, &words, Point::new(7.0, y), theme::text_dim(), false);
    }
}

/// The master's waveform.
fn wave(f: &mut Frame, p: &Page, z: VZoom, size: Size) {
    let n = p.peaks.len();
    if n == 0 {
        return;
    }
    let mid = size.height / 2.0;
    let cols = size.width.max(1.0) as usize;
    // Each column the loudest of its peaks; the file's last peaks span the frames.
    let per = (p.meta.frames.max(1) as f64 / PEAK_FRAMES as f64) / cols as f64;
    let path = Path::new(|b| {
        for c in 0..cols {
            let a = ((c as f64 * per) as usize).min(n - 1);
            let e = (((c + 1) as f64 * per) as usize).clamp(a + 1, n.max(a + 1));
            let peak = p.peaks.get(a..e).map_or(0.0, |s| s.iter().copied().map(peak_of).fold(0.0, f32::max));
            let y = (peak.sqrt() * (mid - MARGIN) * z.z).clamp(0.5, mid);
            b.move_to(Point::new(c as f32 + 0.5, mid - y));
            b.line_to(Point::new(c as f32 + 0.5, mid + y));
        }
    });
    f.stroke(&path, Stroke::default().with_width(1.0).with_color(fade(theme::spectrum(), 0.75)));
}

/// The shape between two heights at each of `cols` columns across `w`.
fn ribbon(cols: usize, w: f32, top: impl Fn(usize) -> f32, bottom: impl Fn(usize) -> f32) -> Path {
    let x = |c: usize| (c as f32 + 0.5) / cols as f32 * w;
    Path::new(|b| {
        b.move_to(Point::new(0.0, top(0)));
        (0..cols).for_each(|c| b.line_to(Point::new(x(c), top(c))));
        b.line_to(Point::new(w, top(cols - 1)));
        b.line_to(Point::new(w, bottom(cols - 1)));
        (0..cols).rev().for_each(|c| b.line_to(Point::new(x(c), bottom(c))));
        b.line_to(Point::new(0.0, bottom(0)));
        b.close();
    })
}

/// The left channel up and the right one down from the middle, the peaks faint behind the rms;
/// a line sways to the louder side.
fn loudness(f: &mut Frame, s: &SoundView, z: f32, size: Size) {
    let mid = size.height / 2.0;
    let cols = (size.width as usize).max(2);
    let of = |c: usize, ch: usize, peak: bool| {
        let (a, b) = s.span(c, cols);
        s.loud.get(a..b).into_iter().flatten().map(|l| if peak { l.peak[ch] } else { l.rms[ch] }).fold(0.0, f32::max)
    };
    let y = |v: f32| (v.sqrt() * (mid - MARGIN) * z).min(mid);
    for (peak, color) in [(true, fade(theme::spectrum(), 0.26)), (false, fade(theme::spectrum(), 0.8))] {
        f.fill(&ribbon(cols, size.width, |c| mid - y(of(c, 0, peak)), |c| mid + y(of(c, 1, peak))), color);
    }
    let sway = Path::new(|b| {
        let mut on = false;
        for c in 0..cols {
            let (l, r) = (of(c, 0, false), of(c, 1, false));
            // (Nothing to hear: no side.)
            if l + r < 1e-3 {
                on = false;
                continue;
            }
            let at = Point::new((c as f32 + 0.5) / cols as f32 * size.width, mid + (r - l) / (l + r) * (mid - MARGIN));
            if on { b.line_to(at) } else { b.move_to(at) }
            on = true;
        }
    });
    f.stroke(&sway, Stroke::default().with_width(1.2).with_color(crate::ui::note_colour::ground()));
    say(f, "left", Point::new(7.0, 9.0), theme::text_dim(), false);
    say(f, "right", Point::new(7.0, size.height - 9.0), theme::text_dim(), false);
}

/// The bands' names, low to high.
const BAND_NAMES: [&str; sv::BANDS] = ["sub", "low", "mid", "high", "air"];

/// The bands stacked about the middle, the lowest at the bottom.
fn bands(f: &mut Frame, s: &SoundView, z: f32, size: Size) {
    let mid = size.height / 2.0;
    let cols = (size.width as usize).max(2);
    let at: Vec<[f32; sv::BANDS]> = (0..cols)
        .map(|c| {
            let (a, b) = s.span(c, cols);
            let mut out = [0.0f32; sv::BANDS];
            for v in s.bands.get(a..b).into_iter().flatten() {
                (0..sv::BANDS).for_each(|i| out[i] = out[i].max(v[i]));
            }
            out
        })
        .collect();
    let edge = |c: usize, i: usize| {
        let all: f32 = at[c].iter().sum();
        let under: f32 = at[c].iter().take(i).sum();
        (mid + (all / 2.0 - under) * (size.height - 2.0 * MARGIN) * z).clamp(0.0, size.height)
    };
    for i in 0..sv::BANDS {
        f.fill(&ribbon(cols, size.width, |c| edge(c, i + 1), |c| edge(c, i)), fade(band_ink(i), 0.85));
    }
    let mut x = 7.0;
    for (i, name) in BAND_NAMES.iter().enumerate() {
        let back = Size::new(chord_block::words_w(name) + 15.0, 14.0);
        f.fill(&Path::rounded_rectangle(Point::new(x - 2.0, 3.0), back, 4.0.into()), fade(crate::ui::note_colour::ground(), 0.72));
        f.fill(&Path::circle(Point::new(x + 3.0, 10.0), 3.0), band_ink(i));
        say(f, name, Point::new(x + 9.0, 10.0), theme::text_dim(), false);
        x += 20.0 + chord_block::words_w(name);
    }
}

/// Band `i`'s colour: the accent low, the spectrum's high.
fn band_ink(i: usize) -> Color {
    let t = i as f32 / (sv::BANDS - 1) as f32;
    let deep = theme::mix(theme::accent(), crate::ui::note_colour::ground(), 0.45);
    if t < 0.5 { theme::mix(deep, theme::accent(), t * 2.0) } else { theme::mix(theme::accent(), theme::spectrum(), t * 2.0 - 1.0) }
}

/// The chords and the parts over time, as blocks along the foot from height `top` on.
fn lanes(f: &mut Frame, theme_: &Theme, m: &SessionMap, top: f32, w: f32, by_note: bool) {
    f.fill_rectangle(Point::new(0.0, top), Size::new(w, 1.0), ink(18));
    if !m.harmony {
        let words = "chords and parts were not logged when this was recorded";
        say(f, words, Point::new(8.0, top + LANES_H / 2.0), theme::text_faint(), false);
        return;
    }
    if m.chords.is_empty() && m.parts.is_empty() {
        say(f, "no chords or parts played", Point::new(8.0, top + LANES_H / 2.0), theme::text_faint(), false);
        return;
    }
    for c in &m.chords {
        let r = block_at(c, top + 2.0, w);
        let Sounded { root, tones, words } = &c.what;
        let inks: Vec<Color> = if by_note { tones.iter().map(|t| super::chords::root_ink(*t)).collect() } else { Vec::new() };
        let tint = root.filter(|_| by_note).map(super::chords::root_ink);
        let words = (chord_block::words_w(words) + 4.0 < r.width).then_some(words.as_str());
        chord_block::draw(f, theme_, r, &chord_block::Block { words, tint, inks: &inks, on: true, hot: false });
    }
    for p in &m.parts {
        let r = block_at(p, top + 2.0 + LANE_H, w);
        f.fill(&Path::rounded_rectangle(r.position(), r.size(), 3.0.into()), ink(18));
        if chord_block::words_w(&p.what) + 8.0 < r.width {
            say(f, &p.what, Point::new(r.x + 6.0, r.y + r.height / 2.0), theme::text_dim(), false);
        }
    }
}

fn block_at<T>(s: &Span<T>, y: f32, w: f32) -> Rectangle {
    Rectangle { x: s.from * w + 0.5, y, width: ((s.to - s.from) * w - 1.0).max(1.0), height: LANE_H - 2.0 }
}

impl canvas::Program<Message> for View<'_> {
    type State = ViewState;

    fn update(&self, state: &mut ViewState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        let seek = |p: Point| Action::publish(Message::Sess(SessMsg::Seek(strips::fraction_at(p.x - bounds.x, bounds.width)))).and_capture();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position_in(bounds)?;
                state.pressed = true;
                Some(seek(cursor.position()?))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => Some(seek(cursor.position()?)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                Some(Action::publish(Message::Sess(SessMsg::SeekEnd)).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                self.wheel(*delta, 1.0 - at.y / self.picture_h(), state.alt)
            }
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
                state.alt = m.alt();
                None
            }
            _ => None,
        }
    }

    fn draw(&self, state: &ViewState, renderer: &Renderer, theme_: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let key = self.key();
        if state.key.replace(key) != key {
            state.drawn.clear();
        }
        vec![state.drawn.draw(renderer, bounds.size(), |f| self.draw_on(f, theme_))]
    }

    fn mouse_interaction(&self, state: &ViewState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.pressed || cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

/// The one playhead, through all the strips (it takes no events).
struct Head {
    at: u64,
    frames: u64,
}

impl canvas::Program<Message> for Head {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let x = strips::x_of(self.at, self.frames, bounds.width);
        f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, bounds.height)), Stroke::default().with_width(1.5).with_color(theme::accent()));
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::sessions::tests::stored_app;
    use canvas::Program as _;

    /// An app with notes in its project, on the page of a session just recorded.
    fn on_a_page() -> (Tangents, crate::tempdir::TempDir) {
        let (mut a, d) = stored_app();
        assert!(crate::demo::fill(&mut a.studio).is_ok());
        a.projects.save(&mut a.studio).unwrap();
        let _ = a.update(Message::Sess(SessMsg::Toggle));
        let _ = a.update(Message::ToggleRowMute(2));
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(15));
            let _ = a.update(Message::Tick(std::time::Instant::now()));
        }
        let _ = a.update(Message::Sess(SessMsg::Toggle));
        assert!(a.sess.page.is_some());
        (a, d)
    }

    fn page(a: &Tangents) -> &Page {
        a.sess.page.as_ref().unwrap()
    }

    fn send(a: &mut Tangents, m: SessMsg) {
        let _ = a.update(Message::Sess(m));
    }

    /// Mouse and wheel events on strip `s`, 800 wide at (30, 40), and what they send.
    fn on_strip(a: &Tangents, s: Strip, state: &mut ViewState, e: iced::Event, at: Point) -> Option<SessMsg> {
        let v = View { page: page(a), strip: s, by_note: true };
        let b = Rectangle::new(Point::new(30.0, 40.0), Size::new(800.0, s.height()));
        match v.update(state, &e, b, mouse::Cursor::Available(at))?.into_inner().0? {
            Message::Sess(m) => Some(m),
            _ => None,
        }
    }

    #[test]
    fn a_press_and_a_drag_on_any_strip_move_the_one_playhead() {
        let (mut a, _d) = on_a_page();
        for s in Strip::ALL {
            let mut st = ViewState::default();
            // Zoomed in too.
            send(&mut a, SessMsg::VZoom(s, 0.5));
            for (e, x, frac) in [
                (mouse::Event::ButtonPressed(mouse::Button::Left), 230.0, 0.25),
                (mouse::Event::CursorMoved { position: Point::new(630.0, 0.0) }, 630.0, 0.75),
                (mouse::Event::CursorMoved { position: Point::new(9000.0, 0.0) }, 9000.0, 1.0),
            ] {
                let m = on_strip(&a, s, &mut st, iced::Event::Mouse(e), Point::new(x, 50.0)).unwrap();
                assert!(matches!(m, SessMsg::Seek(f) if (f - frac).abs() < 1e-5), "{s:?} {m:?}");
                send(&mut a, m);
                let total = page(&a).meta.frames;
                assert!((page(&a).head() as f64 - total as f64 * f64::from(frac)).abs() <= 1.0);
                assert!((strips::x_of(page(&a).head(), total, 800.0) - frac * 800.0).abs() < 0.5, "the playhead under the pointer");
            }
            let up = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(matches!(on_strip(&a, s, &mut st, up, Point::new(300.0, 50.0)), Some(SessMsg::SeekEnd)));
        }
    }

    #[test]
    fn alt_scroll_zooms_a_strip_and_plain_scroll_moves_it_only_while_it_is_cut() {
        let (mut a, _d) = on_a_page();
        let wheel = |y| iced::Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x: 0.0, y } });
        let at = Point::new(100.0, 60.0);
        for s in Strip::ALL {
            let mut st = ViewState::default();
            assert!(on_strip(&a, s, &mut st, wheel(1.0), at).is_none(), "whole: the page scrolls");
            st.alt = true;
            let m = on_strip(&a, s, &mut st, wheel(8.0), at).unwrap();
            send(&mut a, m);
            let z = page(&a).zoom[s.index()];
            assert!(z.z > 1.5, "{s:?} {z:?}");
            st.alt = false;
            let m = on_strip(&a, s, &mut st, wheel(-1.0), at);
            assert_eq!(m.is_some(), s != Strip::Wave, "the waveform only grows");
            if let Some(m) = m {
                send(&mut a, m);
                assert!(page(&a).zoom[s.index()].mid < z.mid);
            }
            // Let go twice at once: whole again.
            send(&mut a, SessMsg::VZoomEnd(s));
            assert!(page(&a).zoom[s.index()].cut());
            send(&mut a, SessMsg::VZoomEnd(s));
            assert_eq!(page(&a).zoom[s.index()], VZoom::default());
        }
    }

    #[test]
    fn the_style_and_the_format_are_kept_and_the_pictures_made_once() {
        let (mut a, _d) = on_a_page();
        assert_eq!((page(&a).prefs.style, page(&a).prefs.format), (Style::Spectrum, crate::encode::Format::Wav));
        send(&mut a, SessMsg::VZoom(Strip::Sound, 0.6));
        send(&mut a, SessMsg::Style(Style::Bands));
        assert_eq!(page(&a).zoom[1], VZoom::default(), "another picture, another range");
        send(&mut a, SessMsg::ExportFormat(crate::encode::Format::Mp3Low));
        let id = page(&a).meta.id.clone();
        let first = Arc::clone(&page(&a).pictures.as_ref().unwrap().sound);
        send(&mut a, SessMsg::Close);
        send(&mut a, SessMsg::Open(id));
        assert_eq!((page(&a).prefs.style, page(&a).prefs.format), (Style::Bands, crate::encode::Format::Mp3Low));
        assert!(Arc::ptr_eq(&first, &page(&a).pictures.as_ref().unwrap().sound), "kept, not made again");
        assert!(!a.sess.busy(), "nothing left to tick for");
    }

    #[test]
    fn a_recording_is_drawn_from_the_project_it_began_with_and_logs_its_harmony() {
        let (mut a, _d) = on_a_page();
        let p = page(&a);
        let map = Arc::clone(&p.pictures.as_ref().unwrap().map);
        assert!(!p.as_it_is, "its history step is there");
        assert!(map.harmony, "chords and parts are logged from the start");
        assert!(map.parts.is_empty(), "none played");
        assert!(!map.picture.notes.iter().all(|n| n.notes.is_empty()) && map.picture.notes.iter().all(|n| n.notes.len() == n.pcs.len()));
        let log = std::fs::read_to_string(p.dir.join(ss::LOG)).unwrap();
        assert_eq!((log.matches("\"k\":\"chord\"").count(), log.matches("\"k\":\"part\"").count()), (1, 1), "said once, unchanged");
        // Exported as another format, off this thread; recorded with its length.
        let to = a.project_dir().unwrap().join("take.mp3");
        send(&mut a, SessMsg::ExportFormat(crate::encode::Format::Mp3High));
        send(&mut a, SessMsg::ExportTo(Some(to.clone())));
        assert!(a.sess.busy());
        while a.sess.export.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = a.update(Message::Tick(std::time::Instant::now()));
        }
        assert!(to.exists() && page(&a).export_error.is_none());
        // One that cannot be written says so on the page.
        let nowhere = to.with_file_name("no such folder").join("take.mp3");
        send(&mut a, SessMsg::ExportTo(Some(nowhere)));
        while a.sess.export.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = a.update(Message::Tick(std::time::Instant::now()));
        }
        assert!(page(&a).export_error.is_some());
    }
}
