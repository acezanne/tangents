//! The session page's three strips over one time scale: the sound's bands, its picture (one of
//! three, see `model::sound_view`), and the session as tangents draws its projects (see
//! `model::session_map`, `ui::tile`) with its chords and parts along the foot. One playhead runs
//! through all three; a press or drag on any of them scrubs. Each zooms vertically by its slider
//! or alt + scroll, and scrolls while part of it is out of view. Across they zoom together, as
//! the editors' lanes do: cmd or ctrl + scroll, about the pointer; scrolling then moves them.
//!
//! The project's to-dos with a time in the recording are small marks along the top; a press on
//! one takes the playhead there.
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
use crate::model::strips::{self, Across, LANE_H, LANES_H, Strip, VZoom, Z_MAX};
use crate::model::unroll::{self as un, Sounded};
use crate::ui::chord_block;
use crate::ui::heat::{Band, heat};
use crate::ui::theme::{self, CAPTION, fade, ink};
use crate::ui::tile;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{canvas as canvas_of, column, container, row, space, stack, vertical_slider};
use iced::{Alignment, Color, Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};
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
/// A to-do's mark: its size, and how near it a press takes it.
const MARK: f32 = 5.0;
const MARK_NEAR: f32 = 7.0;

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
            // As loud as it was heard before its mastering.
            if let (Some(m), Some(k)) = (&mut master, &meta.mastering) {
                m.gain = k.undo_gain();
            }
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
            col = col.push(strip(p, s, by_note, if s == Strip::Bands { self.page_marks(p) } else { Vec::new() }));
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
        let area = p.lap.shown(p.meta.frames).map(|(a, b)| (strips::fraction_of(a, p.meta.frames), strips::fraction_of(b, p.meta.frames)));
        let head = canvas_of(Head { at: strips::fraction_of(p.head(), p.meta.frames), across: p.across, area, round: p.lap.on })
            .width(Length::Fill)
            .height(strips::stack_h());
        let options = Style::ALL.iter().map(|k| (k.label().to_string(), *k == p.prefs.style, Some(Message::Sess(SessMsg::Style(*k))))).collect();
        let switch = container(crate::ui::controls::group(options)).style(|_: &Theme| container::Style {
            background: Some(fade(crate::ui::note_colour::ground(), 0.86).into()),
            border: iced::Border { radius: 99.0.into(), ..iced::Border::default() },
            ..container::Style::default()
        });
        let switch = container(switch).align_x(Alignment::End).width(Length::Fill).padding(iced::Padding { top: Strip::Sound.top() + 5.0, right: 6.0, ..iced::Padding::ZERO });
        // The ruler over them: the bars' numbers, and the loop area a drag in it sets.
        let ruler = canvas_of(LoopBar { page: p }).width(Length::Fill).height(RULER_H);
        column![row![ruler, space().width(SLIDER_W)].spacing(6), row![stack![col, head, switch].width(Length::Fill), sliders].spacing(6)].spacing(2).into()
    }
}

/// The ruler's height.
const RULER_H: f32 = 18.0;

/// The page's ruler (see `session_loop`): a drag sets the loop area on the beats (freely with
/// shift or alt), a click the playhead.
struct LoopBar<'a> {
    page: &'a Page,
}

#[derive(Default)]
struct BarState {
    ruler: super::session_loop::Ruler,
    free: bool,
}

impl LoopBar<'_> {
    fn x_of(&self, frame: u64, w: f32) -> f32 {
        self.page.across.x(strips::fraction_of(frame, self.page.meta.frames), w)
    }

    fn beat(&self) -> f64 {
        (self.page.meta.bar_frames() / f64::from(self.page.meta.beats_per_bar.max(1))).max(1.0)
    }
}

impl canvas::Program<Message> for LoopBar<'_> {
    type State = BarState;

    fn update(&self, state: &mut BarState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        use super::session_loop::Ruled;
        let (p, w) = (self.page, bounds.width);
        let total = p.meta.frames;
        let sent = |m: SessMsg| Some(Action::publish(Message::Sess(m)).and_capture());
        let told = |r: Ruled| match r {
            Ruled::Area(a) => sent(SessMsg::Loop(a)),
            Ruled::Kept => sent(SessMsg::LoopEnd),
            Ruled::Click(x) => sent(SessMsg::Place(p.across.at(x, w))),
        };
        match event {
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
                state.free = m.shift() || m.alt();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                let area = p.lap.shown(total).map(|(a, b)| ((a, b), (self.x_of(a, w), self.x_of(b, w))));
                match state.ruler.press(at.x, area) {
                    Some(r) => told(r),
                    None => Some(Action::capture()),
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.ruler.held() => {
                let x = cursor.position()?.x - bounds.x;
                let (beat, free) = (self.beat(), state.free);
                let frame = |x: f32| f64::from(p.across.at(x, w)) * total as f64;
                let snap = |f: f64| if free { f.round() as i64 } else { ((f / beat).round() * beat).round() as i64 };
                let least = if free { (beat / 16.0).max(1.0) } else { beat };
                state.ruler.drag(x, total, least.round() as u64, frame, snap).and_then(told)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.ruler.held() => state.ruler.release().and_then(told),
            _ => None,
        }
    }

    fn draw(&self, _: &BarState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let (p, size) = (self.page, bounds.size());
        // The bars' numbers, thinned as they crowd.
        let total = p.meta.frames.max(1) as f64;
        let bar = p.meta.bar_frames().max(1.0);
        let bars = (total / bar).ceil() as u64;
        let mut every = 1u64;
        while bars > 0 && size.width * p.across.z as f32 / (bars as f32 / every as f32) < 34.0 {
            every *= 2;
        }
        for b in (0..bars).step_by(every as usize) {
            let x = p.across.x(b as f64 * bar / total, size.width);
            if (0.0..=size.width - 12.0).contains(&x) {
                say(&mut f, &format!("{}", b + 1), Point::new(x + 3.0, size.height / 2.0), theme::text_faint(), false);
            }
        }
        if let Some((a, b)) = p.lap.shown(p.meta.frames) {
            let (x0, x1) = (self.x_of(a, size.width).max(0.0), self.x_of(b, size.width).min(size.width));
            if x1 > x0 {
                let colour = if p.lap.on { theme::accent() } else { theme::text_faint() };
                f.fill_rectangle(Point::new(x0, size.height - 5.0), Size::new(x1 - x0, 4.0), fade(colour, 0.85));
            }
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, state: &BarState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let Some(at) = cursor.position_in(bounds) else {
            return if state.ruler.held() { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::default() };
        };
        let near = self.page.lap.shown(self.page.meta.frames).is_some_and(|(a, b)| {
            let hit = crate::model::region::HANDLE_HIT;
            (self.x_of(a, bounds.width) - at.x).abs() <= hit || (self.x_of(b, bounds.width) - at.x).abs() <= hit
        });
        if near || state.ruler.held() { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::Pointer }
    }
}

impl Tangents {
    /// Where the project's open to-dos about this recording point, fractions of its length.
    fn page_marks(&self, p: &Page) -> Vec<f32> {
        let mine = self.projects.meta.todos.iter().filter(|t| !t.done && t.mixdown.as_ref() == Some(&p.meta.id));
        mine.filter_map(|t| Some((t.at? / p.meta.seconds.max(1e-3)).clamp(0.0, 1.0) as f32)).collect()
    }

    /// Screenshots: the open page's picture of the sound (`session-style:<spectrum|notes|
    /// loudness>`), a strip zoomed (`session-zoom:<bands|sound|tangents>`) or all across
    /// (`session-zoom:across`), the export's formats, the playhead part way, a to-do typed with
    /// its time (`session-todo`), some made (`session-todos`).
    pub(super) fn look_session_page(&mut self, name: &str) -> bool {
        let m = match name.strip_prefix("session-").unwrap_or_default() {
            "export" => SessMsg::ExportOpen,
            "head" => SessMsg::Seek(0.62),
            // A loop area over the second third of the recording.
            "loop" => {
                let frames = self.sess.page.as_ref().map_or(0, |p| p.meta.frames);
                SessMsg::Loop(Some((frames / 3, frames * 2 / 3)))
            }
            "zoom:bands" => SessMsg::VZoomTo(Strip::Bands, VZoom::default().zoomed(3.0, 0.5)),
            "zoom:sound" => SessMsg::VZoomTo(Strip::Sound, VZoom::default().zoomed(3.0, 0.3)),
            "zoom:tangents" => SessMsg::VZoomTo(Strip::Tangents, VZoom::default().zoomed(3.0, 0.75)),
            "zoom:across" => SessMsg::Across(Across::default().zoomed(6.0, 0.55, 1.0)),
            "todo" => {
                let _ = self.update(Message::Sess(SessMsg::Seek(0.47)));
                let _ = self.update(Message::Sess(SessMsg::TodoTimed));
                SessMsg::TodoInput("snare too loud here".into())
            }
            "todos" => {
                let _ = self.update(Message::Sess(SessMsg::TodoTimed));
                for (t, x) in [("softer kick", 0.21), ("longer tail", 0.73)] {
                    let _ = self.update(Message::Sess(SessMsg::Seek(x)));
                    let _ = self.update(Message::Sess(SessMsg::TodoInput(t.into())));
                    let _ = self.update(Message::Sess(SessMsg::TodoAdd));
                }
                self.status = None;
                SessMsg::TodoTimed
            }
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
fn strip<'a>(p: &'a Page, s: Strip, by_note: bool, marks: Vec<f32>) -> Element<'a, Message> {
    let v = View { page: p, strip: s, by_note, marks };
    let key = v.key();
    let drawn = canvas_of(v).width(Length::Fill).height(Length::Fill);
    let style = p.prefs.style;
    let picture: Element<'a, Message> = match &p.pictures {
        Some(k) if s == Strip::Sound && !style.centred() => {
            let (sound, zoom, across) = (&k.sound, p.zoom[s.index()], p.across);
            heat(key, move |size| if style == Style::Notes { note_bands(sound, zoom, across, size) } else { spectrum_bands(sound, zoom, across, size) })
        }
        _ => space().width(Length::Fill).height(Length::Fill).into(),
    };
    container(stack![picture, drawn])
        .width(Length::Fill)
        .height(s.height())
        .style(|_: &Theme| container::Style { background: Some(theme::grid_field().into()), ..container::Style::default() })
        .into()
}

fn spectrum_bands(s: &SoundView, z: VZoom, across: Across, size: Size) -> Vec<Band> {
    let cols = size.width.clamp(2.0, SPEC_COLS) as usize;
    let table: Vec<Color> = (0..=255).map(|i| theme::heat(i as f32 / 255.0)).collect();
    let (lo, hi) = z.range();
    // A line of colours at a height of the strip, from the rows either side of it.
    let line = |j: usize| -> Vec<Color> {
        let v = hi - (hi - lo) * j as f32 / SPEC_LINES as f32;
        let r = (v * sv::SPEC_ROWS as f32 - 0.5).clamp(0.0, (sv::SPEC_ROWS - 1) as f32);
        let (a, t) = (r.floor(), r.fract());
        (0..cols)
            .map(|c| {
                let of = |row: usize| s.over(across, c, cols, |c| s.spec_at((c, c + 1), row));
                let (p, q) = (of(a as usize), of(a as usize + 1));
                // The levels are in decibels already, evenly from the floor to the loudest.
                table[((p + (q - p) * t) * 255.0).round() as usize]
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

fn note_bands(s: &SoundView, z: VZoom, across: Across, size: Size) -> Vec<Band> {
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
        let levels: Vec<f32> = (0..cols).map(|c| s.over(across, c, cols, |c| s.note_at((c, c + 1), r))).collect();
        let level = |c: usize| levels[c];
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
    /// The to-dos' marks (fractions of the length).
    marks: Vec<f32>,
}

#[derive(Default)]
struct ViewState {
    pressed: bool,
    /// The press took a to-do's mark (nothing to drag).
    marked: bool,
    alt: bool,
    /// Cmd or ctrl held: the wheel zooms across.
    zoom: bool,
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
        (self.page.across.z.to_bits(), self.page.across.left.to_bits()).hash(&mut h);
        self.marks.iter().for_each(|m| m.to_bits().hash(&mut h));
        h.finish()
    }

    /// Whether its heights are levels about its middle (then it only grows, never scrolls).
    fn centred(&self) -> bool {
        match self.strip {
            Strip::Bands => true,
            Strip::Sound => self.page.prefs.style.centred(),
            Strip::Tangents => false,
        }
    }

    /// The height its zoom acts on (not the chords' and parts' lanes).
    fn picture_h(&self) -> f32 {
        if self.strip == Strip::Tangents { self.strip.height() - LANES_H } else { self.strip.height() }
    }

    fn wheel(&self, delta: mouse::ScrollDelta, at: Point, w: f32, state: &ViewState) -> Option<Action<Message>> {
        let line = crate::model::zoom_glide::LINE_PX;
        let (dx, dy, lines) = match delta {
            mouse::ScrollDelta::Lines { x, y } => (-x * line, -y * line, true),
            mouse::ScrollDelta::Pixels { x, y } => (-x, -y, false),
        };
        // The arrangement's step a notch would take many turns over these ranges.
        let k = || (crate::model::zoom_glide::wheel_ln(dy, lines) * if lines { 5.0 } else { 2.0 }).exp();
        let sent = |m: SessMsg| Some(Action::publish(Message::Sess(m)).and_capture());
        let (z, across) = (self.zoom(), self.page.across);
        if state.zoom {
            return sent(SessMsg::Across(across.zoomed(k(), at.x, w)));
        }
        if state.alt {
            let up = if self.centred() { 0.5 } else { 1.0 - at.y / self.picture_h() };
            return sent(SessMsg::VZoomTo(self.strip, z.zoomed(z.z * k() as f32, up)));
        }
        if dx.abs() <= dy.abs() && !self.centred() && z.cut() {
            let to = z.panned(-dy / self.picture_h());
            return if to == z { None } else { sent(SessMsg::VZoomTo(self.strip, to)) };
        }
        // As the drum grid, which has nothing to scroll up and down either. At its end the page
        // scrolls instead.
        let to = across.scrolled(if dx.abs() > dy.abs() { dx } else { dy }, w);
        if to == across { None } else { sent(SessMsg::Across(to)) }
    }

    /// The to-do's mark at `p`.
    fn mark_at(&self, p: Point, w: f32) -> Option<f32> {
        let off = |m: f32| (self.page.across.x(f64::from(m), w) - p.x).abs();
        let near = self.marks.iter().copied().min_by(|a, b| off(*a).total_cmp(&off(*b)))?;
        (off(near) <= MARK_NEAR && (0.0..=2.0 * MARK_NEAR).contains(&p.y)).then_some(near)
    }

    fn draw_on(&self, f: &mut Frame, theme_: &Theme) {
        let size = f.size();
        let p = self.page;
        let pictures = p.pictures.as_ref();
        bar_lines(f, p, size);
        match (self.strip, pictures) {
            (_, None) => {
                let words = if p.loading.is_some() { "looking at the recording…" } else { "the recording could not be read" };
                say(f, words, Point::new(size.width / 2.0, size.height / 2.0), theme::text_faint(), true);
            }
            (Strip::Bands, Some(k)) => bands(f, &k.sound, self.zoom().z, p.across, size),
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
                Style::Loudness => loudness(f, &k.sound, self.zoom().z, p.across, size),
            },
            (Strip::Tangents, Some(k)) => {
                let h = self.picture_h();
                let look = tile::Look { size: Size::new(size.width, h), strength: 1.0, by_note: self.by_note, zoom: self.zoom(), across: p.across, corner: 0.0, ink: None };
                f.with_clip(Rectangle::with_size(look.size), |f| tile::paint(f, &k.map.picture, &look));
                if empty(&k.map.picture) {
                    let words = if k.map.played { "no notes, hits or audio were heard" } else { "its log does not say what played" };
                    say(f, words, Point::new(size.width / 2.0, h / 2.0), theme::text_faint(), true);
                }
                f.with_clip(Rectangle::with_size(size), |f| lanes(f, theme_, &k.map, h, size.width, p.across, self.by_note));
            }
        }
        for x in self.marks.iter().map(|m| p.across.x(f64::from(*m), size.width)).filter(|x| (0.0..=size.width).contains(x)) {
            let flag = Path::new(|b| {
                b.move_to(Point::new(x - MARK, 0.0));
                b.line_to(Point::new(x + MARK, 0.0));
                b.line_to(Point::new(x, MARK * 1.4));
                b.close();
            });
            f.fill(&flag, theme::text());
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, size.height)), Stroke::default().with_width(1.0).with_color(fade(theme::text(), 0.3)));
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
    while bars > 0 && size.width * p.across.z as f32 / (bars as f32 / every as f32) < 8.0 {
        every *= 2;
    }
    for b in (0..=bars).step_by(every as usize) {
        let x = p.across.x(b as f64 * bar / total, size.width);
        if x > size.width {
            break;
        }
        if x < 0.0 {
            continue;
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
fn loudness(f: &mut Frame, s: &SoundView, z: f32, across: Across, size: Size) {
    let mid = size.height / 2.0;
    let cols = (size.width as usize).max(2);
    let of = |c: usize, ch: usize, peak: bool| {
        s.over(across, c, cols, |c| s.loud.get(c).map_or(0.0, |l| if peak { l.peak[ch] } else { l.rms[ch] }))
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
fn bands(f: &mut Frame, s: &SoundView, z: f32, across: Across, size: Size) {
    let mid = size.height / 2.0;
    let cols = (size.width as usize).max(2);
    let at: Vec<[f32; sv::BANDS]> = (0..cols)
        .map(|c| std::array::from_fn(|i| s.over(across, c, cols, |c| s.bands.get(c).map_or(0.0, |b| b[i]))))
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
fn lanes(f: &mut Frame, theme_: &Theme, m: &SessionMap, top: f32, w: f32, across: Across, by_note: bool) {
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
        let Some(r) = block_at(c, top + 2.0, w, across) else { continue };
        let Sounded { root, tones, words } = &c.what;
        let inks: Vec<Color> = if by_note { tones.iter().map(|t| super::chords::root_ink(*t)).collect() } else { Vec::new() };
        let tint = root.filter(|_| by_note).map(super::chords::root_ink);
        let words = (chord_block::words_w(words) + 4.0 < r.width).then_some(words.as_str());
        chord_block::draw(f, theme_, r, &chord_block::Block { words, tint, inks: &inks, on: true, hot: false });
    }
    for p in &m.parts {
        let Some(r) = block_at(p, top + 2.0 + LANE_H, w, across) else { continue };
        f.fill(&Path::rounded_rectangle(r.position(), r.size(), 3.0.into()), ink(18));
        if chord_block::words_w(&p.what) + 8.0 < r.width {
            say(f, &p.what, Point::new(r.x + 6.0, r.y + r.height / 2.0), theme::text_dim(), false);
        }
    }
}

/// The part of a block in view, its words with it.
fn block_at<T>(s: &Span<T>, y: f32, w: f32, across: Across) -> Option<Rectangle> {
    let (a, b) = (across.x(f64::from(s.from), w).max(0.0), across.x(f64::from(s.to), w).min(w));
    (b > 0.0 && a < w).then(|| Rectangle { x: a + 0.5, y, width: (b - a - 1.0).max(1.0), height: LANE_H - 2.0 })
}

impl canvas::Program<Message> for View<'_> {
    type State = ViewState;

    fn update(&self, state: &mut ViewState, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        let seek = |p: Point| Action::publish(Message::Sess(SessMsg::Seek(self.page.across.at(p.x - bounds.x, bounds.width)))).and_capture();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(bounds)?;
                if let Some(m) = self.mark_at(at, bounds.width) {
                    // (Let go, a playback it paused goes on from there.)
                    state.marked = true;
                    return Some(Action::publish(Message::Sess(SessMsg::Seek(m))).and_capture());
                }
                state.pressed = true;
                Some(seek(cursor.position()?))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => Some(seek(cursor.position()?)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed || state.marked => {
                (state.pressed, state.marked) = (false, false);
                Some(Action::publish(Message::Sess(SessMsg::SeekEnd)).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_in(bounds)?;
                self.wheel(*delta, at, bounds.width, state)
            }
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
                state.alt = m.alt();
                state.zoom = m.command() || m.control();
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

/// The one playhead and the loop area, through all the strips (it takes no events).
struct Head {
    /// Where it is, a fraction of the length.
    at: f64,
    across: Across,
    /// The loop area (fractions of the length), and whether playback goes round it.
    area: Option<(f64, f64)>,
    round: bool,
}

impl canvas::Program<Message> for Head {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        if let Some((a, b)) = self.area {
            let (x0, x1) = (self.across.x(a, bounds.width).max(0.0), self.across.x(b, bounds.width).min(bounds.width));
            if x1 > x0 {
                let colour = if self.round { theme::accent() } else { theme::text_faint() };
                f.fill_rectangle(Point::new(x0, 0.0), Size::new(x1 - x0, bounds.height), fade(colour, 0.08));
                for x in [x0, x1] {
                    f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, bounds.height)), Stroke::default().with_width(1.0).with_color(fade(colour, 0.5)));
                }
            }
        }
        let x = self.across.x(self.at, bounds.width);
        if (-0.5..=bounds.width + 0.5).contains(&x) {
            f.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, bounds.height)), Stroke::default().with_width(1.5).with_color(theme::accent()));
        }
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
        let v = View { page: page(a), strip: s, by_note: true, marks: a.page_marks(page(a)) };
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
                assert!((page(&a).across.x(strips::fraction_of(page(&a).head(), total), 800.0) - frac * 800.0).abs() < 0.5, "the playhead under the pointer");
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
            assert_eq!(m.is_some(), s != Strip::Bands, "the bands only grow");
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

    /// Cmd or ctrl + scroll zooms all the strips across, about the pointer; scrolling then moves
    /// them, and scrubbing and the playhead follow.
    #[test]
    fn cmd_scroll_zooms_every_strip_across_about_the_pointer() {
        let (mut a, _d) = on_a_page();
        let wheel = |x, y| iced::Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Lines { x, y } });
        let at = Point::new(430.0, 60.0);
        for m in [iced::keyboard::Modifiers::COMMAND, iced::keyboard::Modifiers::CTRL] {
            for s in Strip::ALL {
                send(&mut a, SessMsg::Across(Across::default()));
                let mut st = ViewState::default();
                assert!(on_strip(&a, s, &mut st, wheel(3.0, 0.0), at).is_none(), "whole: nothing to scroll");
                let held = iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
                assert!(on_strip(&a, s, &mut st, held, at).is_none());
                let to = on_strip(&a, s, &mut st, wheel(0.0, 9.0), at).unwrap();
                send(&mut a, to);
                let v = page(&a).across;
                assert!(v.z > 2.0 && (v.at(400.0, 800.0) - 0.5).abs() < 1e-5, "{s:?} {v:?}");
                st.zoom = false;
                for (dx, dy) in [(-2.0, 0.0), (0.0, -2.0)] {
                    let was = page(&a).across;
                    let to = on_strip(&a, s, &mut st, wheel(dx, dy), at).unwrap();
                    send(&mut a, to);
                    assert!(page(&a).across.left > was.left && page(&a).across.z == was.z);
                }
                let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
                let to = on_strip(&a, s, &mut st, press, at).unwrap();
                send(&mut a, to);
                let p = page(&a);
                assert!((p.across.x(strips::fraction_of(p.head(), p.meta.frames), 800.0) - 400.0).abs() < 2.0, "the playhead under the pointer");
            }
        }
    }

    /// A to-do made on the page is the project's own, and says which recording and where in it:
    /// where the playhead was last put by hand, else where it was when the typing began.
    #[test]
    fn a_todo_from_the_page_points_into_the_recording() {
        let (mut a, _d) = on_a_page();
        let (id, secs) = (page(&a).meta.id.clone(), page(&a).meta.seconds);
        let add = |a: &mut Tangents, t: &str| {
            for i in 1..=t.len() {
                send(a, SessMsg::TodoInput(t[..i].into()));
            }
            send(a, SessMsg::TodoAdd);
            a.projects.meta.todos.last().cloned().unwrap()
        };
        let t = add(&mut a, "plain");
        assert_eq!((t.text.as_str(), t.mixdown.as_ref(), t.at), ("plain", Some(&id), None));
        send(&mut a, SessMsg::TodoTimed);
        // Never put anywhere by hand: where it was as the typing began, not as it ended.
        let frames = page(&a).meta.frames;
        a.sess.page.as_mut().unwrap().at = frames / 4;
        send(&mut a, SessMsg::TodoInput("k".into()));
        a.sess.page.as_mut().unwrap().at = frames / 2;
        let t = add(&mut a, "kick");
        assert!((t.at.unwrap() - secs / 4.0).abs() < 0.01, "{t:?}");
        // Put there by hand: that, wherever it plays on to.
        send(&mut a, SessMsg::Seek(0.75));
        send(&mut a, SessMsg::SeekEnd);
        a.sess.page.as_mut().unwrap().at = frames / 8;
        let t = add(&mut a, "hat");
        assert!((t.at.unwrap() - secs * 0.75).abs() < 0.01, "{t:?}");
        // Nothing typed, nothing made.
        send(&mut a, SessMsg::TodoInput("  ".into()));
        send(&mut a, SessMsg::TodoAdd);
        assert_eq!(a.projects.meta.todos.len(), 3);
        // Its mark takes the playhead there; so does the to-do itself, from the project panel.
        let mut st = ViewState::default();
        let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let m = on_strip(&a, Strip::Bands, &mut st, press, Point::new(30.0 + 603.0, 44.0)).unwrap();
        assert!(matches!(m, SessMsg::Seek(f) if (f - 0.75).abs() < 1e-3), "{m:?}");
        send(&mut a, SessMsg::Close);
        send(&mut a, SessMsg::TodoGo(t.id));
        assert!((page(&a).head() as f64 / frames as f64 - 0.75).abs() < 0.01);
        // Kept with the project.
        a.projects.save(&mut a.studio).unwrap();
        let kept = a.projects.store.as_ref().unwrap().list();
        let me = kept.iter().find(|p| p.id == a.projects.meta.id).unwrap();
        assert_eq!(me.todos, a.projects.meta.todos);
    }

    #[test]
    fn the_style_and_the_format_are_kept_and_the_pictures_made_once() {
        let (mut a, _d) = on_a_page();
        assert_eq!((page(&a).prefs.style, page(&a).prefs.format), (Style::Spectrum, crate::encode::Format::Wav));
        send(&mut a, SessMsg::VZoom(Strip::Sound, 0.6));
        send(&mut a, SessMsg::Style(Style::Loudness));
        assert_eq!(page(&a).zoom[1], VZoom::default(), "another picture, another range");
        send(&mut a, SessMsg::ExportFormat(crate::encode::Format::Mp3Low));
        let id = page(&a).meta.id.clone();
        let first = Arc::clone(&page(&a).pictures.as_ref().unwrap().sound);
        send(&mut a, SessMsg::Close);
        send(&mut a, SessMsg::Open(id));
        assert_eq!((page(&a).prefs.style, page(&a).prefs.format), (Style::Loudness, crate::encode::Format::Mp3Low));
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

    /// The page of a session twelve bars long, unrolled (see `look_session_unrolled`).
    fn on_a_long_page() -> (Tangents, crate::tempdir::TempDir) {
        let (mut a, d) = stored_app();
        assert!(a.look_session_unrolled() && a.sess.page.is_some());
        (a, d)
    }

    /// A mouse event on the page's ruler, 800 wide at (30, 40), with the pointer at `x` in it.
    fn on_bar(a: &Tangents, state: &mut BarState, e: mouse::Event, x: f32) -> Option<SessMsg> {
        let b = Rectangle::new(Point::new(30.0, 40.0), Size::new(800.0, RULER_H));
        let at = mouse::Cursor::Available(Point::new(b.x + x, b.y + RULER_H / 2.0));
        match (LoopBar { page: page(a) }).update(state, &iced::Event::Mouse(e), b, at)?.into_inner().0? {
            Message::Sess(m) => Some(m),
            _ => None,
        }
    }

    /// The toolbar over the page: what it leaves out, whether it shows playing and looping,
    /// and whether "to the start" is on.
    fn bar(a: &Tangents) -> (Option<crate::ui::toolbar::Lean>, bool, bool, bool) {
        let t = a.toolbar_at(1440.0);
        (t.lean, t.playing, t.looping, t.can_jump)
    }

    /// The output takes what plays, as a device would, until `done` says so (false: ten
    /// seconds passed first).
    fn hear(a: &Tangents, mut done: impl FnMut(&Tangents) -> bool) -> bool {
        let listen = Arc::clone(&a.sess.listen);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut out = [0.0f32; 1024];
        while std::time::Instant::now() < until {
            listen.mix_into(&mut out, 2);
            if done(a) {
                return true;
            }
            std::thread::yield_now();
        }
        false
    }

    #[test]
    fn a_drag_in_the_pages_ruler_sets_the_loop_area_and_the_toolbars_buttons_play_round_it() {
        let (mut a, _d) = on_a_long_page();
        let total = page(&a).meta.frames;
        let beat = (page(&a).meta.bar_frames() / f64::from(page(&a).meta.beats_per_bar.max(1))).round() as u64;
        let at = |x: f32| f64::from(x) / 800.0 * total as f64;
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        let up = mouse::Event::ButtonReleased(mouse::Button::Left);
        let moved = |x: f32| mouse::Event::CursorMoved { position: Point::new(x, 0.0) };
        let mut st = BarState::default();
        assert_eq!(bar(&a), (Some(crate::ui::toolbar::Lean::Mixdown), false, false, true));

        // A click in the ruler puts the playhead there when it is let go.
        assert!(on_bar(&a, &mut st, press, 500.0).is_none());
        let m = on_bar(&a, &mut st, up, 500.0).unwrap();
        assert!(matches!(m, SessMsg::Place(_)), "{m:?}");
        send(&mut a, m);
        assert!((page(&a).head() as f64 - at(500.0)).abs() < beat as f64 / 8.0 && page(&a).lap.area.is_none() && page(&a).listening.is_none());

        // A drag makes the area, on the beats, and switches the loop on.
        assert!(on_bar(&a, &mut st, press, 200.0).is_none());
        let m = on_bar(&a, &mut st, moved(420.0), 420.0).unwrap();
        let SessMsg::Loop(Some((from, to))) = m else { panic!("{m:?}") };
        assert!(from < to && from % beat <= 1 && to % beat <= 1, "{from} to {to} on {beat}");
        assert!((from as f64 - at(200.0)).abs() <= beat as f64 && (to as f64 - at(420.0)).abs() <= beat as f64);
        send(&mut a, m);
        let m = on_bar(&a, &mut st, up, 420.0).unwrap();
        assert!(matches!(m, SessMsg::LoopEnd), "{m:?}");
        send(&mut a, m);
        assert_eq!((page(&a).lap.on, page(&a).lap.area), (true, Some((from, to))));

        // The toolbar's play is the page's: begun past the area, it starts at the area's start;
        // from just before its end it goes round it.
        let _ = a.update(Message::TogglePlay);
        assert!(page(&a).listening.is_some() && !a.player.is_playing());
        assert!(hear(&a, |a| page(a).head() > from) && page(&a).head() < to, "from the area's start: {}", page(&a).head());
        let near = (to - beat / 4) as f32 / total as f32;
        send(&mut a, SessMsg::Place(near));
        assert!(page(&a).listening.is_some() && bar(&a).1 && bar(&a).2);
        let (mut last, mut most) = (page(&a).head(), 0);
        let round = hear(&a, |a| {
            let now = page(a).head();
            most = most.max(now);
            let back = now < last;
            last = now;
            back
        });
        assert!(round && most <= to && (from..to).contains(&last), "round it: {last} after {most} in {from}..{to}");

        // The loop switched off: on to the area's end, and there it stops, the playhead at its start.
        send(&mut a, SessMsg::Place(near));
        let _ = a.update(Message::ToggleLoop);
        assert!(!page(&a).lap.on && page(&a).listening.is_some() && !bar(&a).2, "it plays on");
        let mut most = 0;
        assert!(hear(&a, |a| {
            most = most.max(page(a).head());
            page(a).listening.as_ref().is_some_and(soundcraft_playback::session_rec::Listening::finished)
        }));
        let _ = a.update(Message::Tick(std::time::Instant::now()));
        assert!(page(&a).listening.is_none() && most <= to && page(&a).head() == from, "ended at {most} of {from}..{to}");

        // "To the start" is the area's start.
        send(&mut a, SessMsg::Place(0.9));
        assert!(page(&a).head() > to);
        let _ = a.update(Message::ToStart);
        assert_eq!(page(&a).head(), from);

        // A double-click on the area clears it, and the switch with it: play is to the end.
        let mid = 800.0 * ((from + to) / 2) as f32 / total as f32;
        assert!(on_bar(&a, &mut st, press, mid).is_none());
        let m = on_bar(&a, &mut st, up, mid).unwrap();
        send(&mut a, m);
        let m = on_bar(&a, &mut st, press, mid).unwrap();
        assert!(matches!(m, SessMsg::Loop(None)), "{m:?}");
        send(&mut a, m);
        assert_eq!(page(&a).lap, crate::app::session_loop::Loop::default());
    }
}
