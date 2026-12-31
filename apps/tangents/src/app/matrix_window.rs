//! The matrix window: a second OS window beside the main one (the app runs as an iced daemon;
//! `app::run` opens the main window, the toolbar's round matrix button this one).
//!
//! **Windows.** The main window's close button quits (editors closed, the project saved); the
//! matrix window's only closes it, its place and size kept in the prefs for next time. Each
//! window's own events come tagged with it ([`Message::In`]): keys reach only the window that has
//! focus, so typing in the picker's search or pressing a letter here never acts in the main
//! window. Here space plays and stops, home goes to the start, cmd z undoes, escape closes the
//! picker (or ends a curve being placed), and the canvas tool keys pick the curve tools. Each
//! window draws its own frames: nothing here shares a canvas cache with the main window.
//!
//! **Rows** (see `model::matrix`): source → standard transformer → scope → targets, with an LED
//! (on, or bypassed) and remove. A drag on a pad, a range or the gain sounds at once and is one
//! undo step when let go ([`Tangents::matrix_live`], [`Tangents::matrix_done`]).
//!
//! **The picker** comes in place of the rows: sources | transformers | targets, a search over
//! all three, and filters by kind of target and by track. Sources and targets are picked any
//! number at once; "connect" makes a row for each source, with every target picked. A new curve
//! opens its own rectangle to draw in, with the canvas' tools beside it.

use super::matrix::{Kind, Missing, Offer};
use super::{Message, Tangents, keys};
use crate::controls::{Control, Learn, PadInput, StickMode};
use crate::model::canvas::Pick;
use crate::model::curve_handles;
use crate::model::matrix::{self, Link, MAX_ROWS, MAX_TARGETS, Source, Standard, Target};
use crate::model::notes::DRAG_THRESHOLD;
use crate::model::project::WindowPlace;
use crate::model::shapes::{self, Anchor, Pt, Shape};
use crate::model::transform::{self, BoxHandle, Mods, Rect};
use crate::state::{CanvasTool, Tool};
use crate::ui::matrix::{CurveInput, End, Grabs, Plot, RangeInput, curve_affine, curve_pick, curve_pt, curve_pt_free, curve_rect, curve_xy};
use crate::ui::knob::KnobInput;
use crate::ui::xy::{self, XyInput};
use iced::{Point, Size, Task, window};
use std::collections::HashMap;
use std::sync::Arc;

/// The matrix window's size the first time, and its least (a row's flow chart fits across).
pub const DEFAULT_SIZE: Size = Size::new(1180.0, 640.0);
pub const MIN_SIZE: Size = Size::new(1060.0, 400.0);
/// Points a row's preview keeps of its signals (one pass).
pub const PREVIEW_POINTS: usize = 1024;
/// Id of the picker's search field.
pub const SEARCH_ID: &str = "tangents-matrix-search";
/// How near (pixels) the curve through a brush stroke's handles keeps to it.
const BRUSH_TOLERANCE: f32 = 3.5;
/// How near (pixels) a press must be to a stroke to take it.
const HIT_TOL: f32 = 6.0;

/// The matrix window's settings: where it was last, else centred.
pub fn matrix_window(place: Option<WindowPlace>) -> window::Settings {
    let size = place.map_or(DEFAULT_SIZE, |p| Size::new(p.w.max(MIN_SIZE.width), p.h.max(MIN_SIZE.height)));
    let position = match place.and_then(|p| p.at) {
        Some((x, y)) => window::Position::Specific(Point::new(x, y)),
        None => window::Position::Centered,
    };
    window::Settings {
        size,
        position,
        min_size: Some(MIN_SIZE),
        // Its close button closes it (the app keeps running); see `close_matrix`.
        exit_on_close_request: false,
        // Deep space under the traffic lights, as in the main window.
        #[cfg(target_os = "macos")]
        platform_specific: window::settings::PlatformSpecific { title_hidden: true, titlebar_transparent: true, fullsize_content_view: true },
        ..window::Settings::default()
    }
}

#[derive(Debug, Clone)]
pub enum MatrixMsg {
    /// The toolbar's button: open the window, or bring it forward.
    Open,
    /// A press on the title strip: move the window.
    Drag,
    /// A row on or off (bypassed), removed.
    Enable(u64),
    Remove(u64),
    /// A row tied to a part or no longer (none: "all", tied to none).
    Parts(u64, Option<u64>),
    /// A row's pad (speed across, depth up).
    Pad(u64, XyInput),
    Tangent(u64),
    /// A controller row's slew slider (its position 0 … 1).
    Slew(u64, f32),
    /// A stick's row: by position or nudging.
    StickMode(u64, StickMode),
    /// A row's gain slider (below ×0 the signal is upside down).
    Gain(u64, KnobInput),
    /// A slider let go: the live edit becomes one undo step.
    Done,
    /// A row's target's range (by its place in the row).
    Range(u64, usize, RangeInput),
    RemoveTarget(u64, usize),
    /// "+ target": the picker for more targets of a row.
    AddTargets(u64),
    /// A row's curve: open its rectangle, or fold it back to the miniature.
    ToggleCurve(u64),
    CurveTool(CanvasTool),
    /// The pointer on curve `id`'s rectangle.
    Curve(u64, CurveInput),
    ClearCurve(u64),
    /// The open curve's selected stroke: a variation, reset, made plain.
    Stroke(StrokeOp),
    Pick(PickMsg),
    /// The window opened: whether it is on a screen there is now (see `open_matrix`).
    Placed(window::Id, bool),
}

#[derive(Debug, Clone)]
pub enum PickMsg {
    /// The big "+" (or "connect" in the title): the picker for new rows.
    Open,
    Cancel,
    Query(String),
    Kind(Option<Kind>),
    Track(Option<u64>),
    Source(SourcePick),
    Target(Target),
    Connect,
}

/// A source in the picker: a new curve, a new performance control (its first source), "learn",
/// device motion (shown, not available), or a source there is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourcePick {
    NewCurve,
    NewPad,
    NewSlider,
    Learn(Learn),
    Motion,
    Is(Source),
}

/// What the picker is for: new rows, or more targets of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickFor {
    Rows,
    Targets(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    pub for_: PickFor,
    pub query: String,
    pub kind: Option<Kind>,
    pub track: Option<u64>,
    pub sources: Vec<SourcePick>,
    pub targets: Vec<Target>,
}

impl Picker {
    pub fn new(for_: PickFor) -> Picker {
        Picker { for_, query: String::new(), kind: None, track: None, sources: Vec::new(), targets: Vec::new() }
    }

    /// How many more targets may be picked (a row holds [`MAX_TARGETS`]).
    pub fn room(&self, have: usize) -> usize {
        MAX_TARGETS.saturating_sub(have)
    }
}

/// A source the picker lists: what it is, its label, its group ("" for "new", "curves", or the
/// instrument a canvas shape belongs to) and that instrument's track.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceItem {
    pub pick: SourcePick,
    pub label: String,
    pub group: String,
    pub track: Option<u64>,
}

/// The sources that pass the search and the track filter ("new" always does; curves belong to no
/// track and pass the track filter).
pub fn filter_sources<'a>(items: &'a [SourceItem], query: &str, track: Option<u64>) -> Vec<&'a SourceItem> {
    items
        .iter()
        .filter(|i| {
            i.pick == SourcePick::NewCurve
                || (track.is_none_or(|t| i.track.is_none_or(|it| it == t)) && words_in(&format!("{} {}", i.group, i.label), query))
        })
        .collect()
}

/// The targets that pass the search, the kind filter and the track filter.
pub fn filter_offers<'a>(offers: &'a [Offer], query: &str, kind: Option<Kind>, track: Option<u64>) -> Vec<&'a Offer> {
    offers.iter().filter(|o| kind.is_none_or(|k| o.kind == k) && track.is_none_or(|t| o.target.track == t) && o.matches(query)).collect()
}

fn words_in(label: &str, query: &str) -> bool {
    let l = label.to_lowercase();
    query.split_whitespace().all(|w| l.contains(&w.to_lowercase()))
}

/// One track's targets in the picker's tree: its label, and its things ("mixer", "kit", an
/// effect) each with their parameters.
pub struct Branch<'a> {
    pub track: &'a str,
    pub things: Vec<(&'a str, Vec<&'a Offer>)>,
}

/// `offers` (in the order `matrix_offers` gives them) as a tree by track, then thing.
pub fn tree<'a>(offers: &[&'a Offer]) -> Vec<Branch<'a>> {
    let mut out: Vec<Branch<'a>> = Vec::new();
    // By id and name: the app's own targets (physics, chords) share id 0.
    let mut last_track: Option<(u64, &str)> = None;
    for o in offers {
        if last_track != Some((o.target.track, o.track.as_str())) {
            out.push(Branch { track: &o.track, things: Vec::new() });
            last_track = Some((o.target.track, o.track.as_str()));
        }
        let Some(b) = out.last_mut() else { continue };
        match b.things.last_mut() {
            Some((thing, list)) if *thing == o.thing => list.push(o),
            _ => b.things.push((&o.thing, vec![o])),
        }
    }
    out
}

/// The tracks the picker's track filter offers (id, label), in order.
pub fn tracks_of(offers: &[Offer]) -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = Vec::new();
    for o in offers {
        if !out.iter().any(|(t, _)| *t == o.target.track) {
            out.push((o.target.track, o.track.clone()));
        }
    }
    out
}

/// A row's signals over one pass, thinned for drawing: the source as drawn, and what the
/// transformer reads (the source, or its tangent).
pub struct Preview {
    pub source: Arc<[f32]>,
    pub signal: Arc<[f32]>,
}

/// A drag on a curve's rectangle.
#[derive(Debug, Clone, PartialEq)]
pub enum CurveDrag {
    /// The brush's path so far (pixels).
    Brush(Vec<Point>),
    Line(Pt, Pt),
    /// The selected stroke, moved from here.
    Move(Pt),
    /// The wave tool's box (curve space), its cycle length (None: one across) and the wheel's
    /// travel not yet a step.
    Wave(Pt, Pt, Option<f64>, f32),
    /// Handle `k` of the selected stroke held (see `model::curve_handles`): the stroke as it was,
    /// where the press was, whether it has moved since.
    Handle {
        k: usize,
        orig: Shape,
        from: Point,
        moved: bool,
    },
    /// The selected wave's frequency handle (or a pulse's width handle, `width`) held: the
    /// stroke as it was, where the press was.
    Grip {
        width: bool,
        orig: Shape,
        from: Point,
    },
    /// A handle of the selected stroke's box held (scale, stretch, rotate, skew; cmd on a
    /// corner distorts, cmd alt tapers): the box and the stroke as they were.
    Box {
        handle: BoxHandle,
        rect: Rect,
        orig: Shape,
        from: Point,
    },
}

impl CurveDrag {
    /// Whether letting go now may be the end of a click: nothing drawn or, as far as this knows,
    /// moved.
    pub fn may_be_a_click(&self) -> bool {
        match self {
            CurveDrag::Brush(pts) => pts.iter().all(|p| p.distance(pts[0]) < DRAG_THRESHOLD),
            CurveDrag::Line(..) | CurveDrag::Wave(..) => false,
            CurveDrag::Move(_) | CurveDrag::Handle { .. } | CurveDrag::Grip { .. } | CurveDrag::Box { .. } => true,
        }
    }
}

/// The stroke whose line is under `at` (the top one).
pub(super) fn stroke_under(strokes: &[Shape], at: Point, plot: Plot) -> Option<usize> {
    shapes::hit_test(strokes, (at.x, at.y), HIT_TOL, |p| curve_xy(p, plot))
}

/// What a curve's shape menu does to the selected stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrokeOp {
    /// A random or perlin wave's next variation.
    Variation,
    /// A distorted stroke undistorted.
    Reset,
    /// A made stroke (a wave, or distorted) as plain anchors.
    Plain,
}

/// The curve being edited: the drag, the selected stroke, a curve being placed (its anchors).
#[derive(Debug, Default)]
pub struct CurveEdit {
    pub drag: Option<CurveDrag>,
    pub selected: Option<usize>,
    pub placing: Option<Vec<Anchor>>,
    /// Where the curve lies on its canvas, as of the last input.
    pub plot: Plot,
    pub wheel: f32,
}

/// The windows, and the matrix window's own state.
pub struct MatrixUi {
    pub main: Option<window::Id>,
    pub window: Option<window::Id>,
    /// Where the matrix window is (kept in the prefs when it closes and when the app quits).
    pub place: Option<WindowPlace>,
    place_changed: bool,
    pub picker: Option<Picker>,
    /// The row whose curve's rectangle is open.
    pub curve_open: Option<u64>,
    pub tool: CanvasTool,
    pub curve: CurveEdit,
    /// A pad held: its row and the puck (unsnapped).
    pad: Option<(u64, (f32, f32))>,
    /// A live edit not yet kept as an undo step: what it is.
    pub(super) live: Option<&'static str>,
    /// A gain slider held: where the pointer has it (travel).
    gain_at: f32,
    pub previews: HashMap<u64, Preview>,
    /// A row lit (the arrangement's context menu opened the window on it).
    pub flash: Option<u64>,
}

impl MatrixUi {
    /// Something in the matrix window is held or being edited live.
    pub fn held(&self) -> bool {
        self.curve.drag.is_some() || self.pad.is_some() || self.live.is_some()
    }
}

impl MatrixUi {
    pub fn new(place: Option<WindowPlace>) -> MatrixUi {
        MatrixUi {
            main: None,
            window: None,
            place,
            place_changed: false,
            picker: None,
            curve_open: None,
            tool: CanvasTool::Brush,
            curve: CurveEdit::default(),
            pad: None,
            live: None,
            gain_at: 0.5,
            previews: HashMap::new(),
            flash: None,
        }
    }
}

/// A row as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RowView {
    pub id: u64,
    pub enabled: bool,
    pub source: Source,
    pub source_label: String,
    pub source_missing: Option<Missing>,
    /// The curve it reads, if it reads one (it can be drawn here).
    pub curve: Option<u64>,
    /// The controller it reads, if it reads one.
    pub control: Option<Control>,
    pub st: Standard,
    pub speed: &'static str,
    /// How many times it plays its signal over a pass of the arrangement (see `row_ratio`).
    pub ratio: f64,
    /// Where the source is read now (0 … 1 across one pass of it), and the row's output now.
    pub read: f32,
    pub out: Option<f32>,
    pub targets: Vec<LinkView>,
    /// Its physics transformer's settings, if it has one (see `physics`).
    pub physics: Option<crate::model::physics::Settings>,
    /// The parts it is tied to (none: all), and whether it can be (see `part_scopes`).
    pub parts: Vec<u64>,
    pub scoped: bool,
}

/// A row's target as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkView {
    pub label: String,
    pub missing: Option<Missing>,
    pub min: f32,
    pub max: f32,
    /// The travel the row drives it to now (None: it does not play).
    pub value: Option<f32>,
    /// Other rows drive this parameter too (the tooltip says how they add up).
    pub shared: bool,
    /// A track's notes (see `sends`): on or off, no range.
    pub notes: bool,
}

/// What a target box's tooltip says.
pub fn target_tip(l: &LinkView) -> String {
    let mut s = l.label.clone();
    if l.notes {
        match l.missing {
            Some(m) => s.push_str(&format!("\n{m}: this target does nothing")),
            None => s.push_str("\nthe shape's notes play here too, as well as on its own instrument; the row's speed, depth, gain and range do nothing to them"),
        }
        return s;
    }
    match l.missing {
        Some(m) => s.push_str(&format!("\n{m}: this target does nothing until it is back")),
        None => s.push_str("\nfollows the matrix only: its own setting and any automation lane wait until the last row on it goes"),
    }
    if l.shared {
        s.push_str("\nseveral rows: ");
        s.push_str(matrix::SUM_RULE);
    }
    s.push_str("\ndrag the ends for its range (min past max: upside down); double-click: the whole travel");
    s
}

/// `sig` thinned to `n` points over one pass.
fn thin(sig: &[f32], n: usize) -> Arc<[f32]> {
    (0..n).map(|k| soundcraft_mix::sample_signal(sig, k as f64 / n as f64)).collect()
}

impl Tangents {
    /// `f` on the main window (the latest if it is not known yet).
    pub(super) fn main_window_task<T: Send + 'static>(&self, f: impl Fn(window::Id) -> Task<T> + Send + 'static) -> Task<T> {
        match self.mx.main {
            Some(id) => f(id),
            None => window::latest().and_then(f),
        }
    }

    /// Window `id`'s view.
    pub fn view_window(&self, id: window::Id) -> iced::Element<'_, Message> {
        // The app's palette is the one everything draws from (it is, after boot and every
        // change: this only keeps it so).
        crate::ui::theme::install(self.palette);
        crate::ui::theme::set_scroll_glow(self.scroll_glow());
        crate::ui::theme::set_scroll_pinned(self.scroll_from_margin && self.scroll_fading());
        let content = if self.mx.window == Some(id) {
            self.matrix_view()
        } else if self.super_ui.window == Some(id) {
            self.super_view()
        } else {
            // The welcome screen or the main one, or both while they slide (see `slide`).
            self.screens()
        };
        // A graphics error is logged and the frame dropped, not the app (see `gpu_guard`).
        iced::widget::stack![content, crate::ui::gpu_guard::view()].into()
    }

    pub fn title(&self, id: window::Id) -> String {
        if self.mx.window == Some(id) {
            "tangents · matrix".into()
        } else if self.super_ui.window == Some(id) {
            "tangents · chord sheet".into()
        } else {
            "tangents".into()
        }
    }

    pub fn matrix_open(&self) -> bool {
        self.mx.window.is_some()
    }

    /// Whether `id` is the main window (neither the matrix window nor the chord sheet).
    pub(super) fn in_main(&self, id: window::Id) -> bool {
        self.super_ui.window != Some(id) && self.mx.window != Some(id)
    }

    /// A window's own event: the matrix window's to it, the main window's as they always were
    /// (but for its size and place, `update` has taken those out of their wrapping already).
    pub(super) fn window_msg(&mut self, id: window::Id, m: Message) -> Task<Message> {
        if self.super_ui.window == Some(id) {
            return self.super_window_msg(m);
        }
        if self.in_main(id) {
            return match m {
                Message::Resized(s) => {
                    // The main window's width: where the history timeline's track goes.
                    self.view.window_w = s.width;
                    let old = std::mem::replace(&mut self.view.window_h, s.height);
                    // Room for the tracks under the canvas (see `fit_lanes`).
                    self.lane_fit_window(old, s.height);
                    Task::none()
                }
                Message::Moved(_) => Task::none(),
                m => self.update(m),
            };
        }
        match m {
            Message::Key(e) => self.matrix_key(&e),
            Message::CloseRequested => self.close_matrix(),
            Message::Moved(p) => {
                let place = self.mx.place.get_or_insert(WindowPlace { at: None, w: DEFAULT_SIZE.width, h: DEFAULT_SIZE.height });
                place.at = Some((p.x, p.y));
                self.mx.place_changed = true;
                Task::none()
            }
            Message::Resized(s) => {
                let place = self.mx.place.get_or_insert(WindowPlace { at: None, w: DEFAULT_SIZE.width, h: DEFAULT_SIZE.height });
                (place.w, place.h) = (s.width, s.height);
                self.mx.place_changed = true;
                Task::none()
            }
            Message::Scrolled => self.update(Message::Scrolled),
            // Files dropped here are not taken (tracks come in through the main window).
            _ => Task::none(),
        }
    }

    /// A key in the matrix window: the transport and undo as in the main window, escape, and
    /// the curve tools. Nothing else acts here.
    fn matrix_key(&mut self, e: &iced::keyboard::Event) -> Task<Message> {
        if let Some(up) = keys::type_size_key(e) {
            self.type_msg(super::look_type::TypeMsg::Size(up));
            return Task::none();
        }
        match keys::shortcut(e) {
            Some(m @ (Message::TogglePlay | Message::ToStart | Message::ToggleLoop | Message::Undo | Message::Redo)) => self.update(m),
            Some(Message::Escape) => {
                self.ctl.controls.hub.learn(None);
                if self.mx.curve.placing.take().is_none() && self.mx.picker.take().is_none() {
                    self.mx.curve.selected = None;
                }
                Task::none()
            }
            Some(Message::Enter | Message::Events(super::events::EventsMsg::PartKey)) => {
                self.finish_placing();
                Task::none()
            }
            Some(Message::DeleteSelection) => {
                self.delete_stroke();
                Task::none()
            }
            Some(Message::SetCanvasTool(t)) => self.matrix_msg(MatrixMsg::CurveTool(t)),
            // w: the wave tool, or its next kind (shift: the one before) when it is the tool.
            Some(Message::WaveKey(back)) => {
                if self.mx.tool == CanvasTool::Wave {
                    self.set_wave_kind(self.view.wave_kind.cycled(back));
                    Task::none()
                } else {
                    self.matrix_msg(MatrixMsg::CurveTool(CanvasTool::Wave))
                }
            }
            Some(Message::SetTool(t)) => {
                self.matrix_msg(MatrixMsg::CurveTool(if t == Tool::Select { CanvasTool::Select } else { CanvasTool::Brush }))
            }
            _ => Task::none(),
        }
    }

    /// Opens the matrix window (or brings it forward).
    fn open_matrix(&mut self) -> Task<Message> {
        if let Some(id) = self.mx.window {
            return window::gain_focus(id);
        }
        let (id, open) = window::open(matrix_window(self.mx.place));
        self.mx.window = Some(id);
        self.refresh_previews();
        // A remembered place may be on a screen that is gone: once open, ask for the screen it
        // is on; none means off every screen (see `placed`).
        open.then(|id| window::monitor_size(id).map(move |m| Message::Matrix(MatrixMsg::Placed(id, m.is_some()))))
    }

    /// The window opened at a remembered place is on no screen: forget the place and open it
    /// again where a new one would go (centred, its last size).
    fn placed(&mut self, id: window::Id, on_screen: bool) -> Task<Message> {
        let remembered = self.mx.place.is_some_and(|p| p.at.is_some());
        if on_screen || self.mx.window != Some(id) || !remembered {
            return Task::none();
        }
        if let Some(p) = self.mx.place.as_mut() {
            p.at = None;
        }
        self.mx.place_changed = true;
        self.mx.window = None;
        window::close::<Message>(id).chain(self.open_matrix())
    }

    /// Closes the matrix window: a live edit is kept, the window's place too.
    fn close_matrix(&mut self) -> Task<Message> {
        self.matrix_done();
        self.mx.pad = None;
        self.mx.curve = CurveEdit::default();
        self.keep_matrix_place();
        let Some(id) = self.mx.window.take() else { return Task::none() };
        self.mx.previews.clear();
        window::close(id)
    }

    /// The matrix window's place into the prefs, if it changed.
    pub(super) fn keep_matrix_place(&mut self) {
        if !std::mem::take(&mut self.mx.place_changed) {
            return;
        }
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            prefs.matrix_window = self.mx.place;
            let r = store.write_prefs(&prefs);
            self.report(r);
        }
    }

    /// Every row's preview, while the window is open (after every change of the document).
    pub(super) fn refresh_previews(&mut self) {
        if self.mx.window.is_none() {
            self.mx.previews.clear();
            return;
        }
        let mut out = HashMap::new();
        for r in &self.projects.meta.matrix.rows {
            let Some((src, beats)) = self.row_source(r) else { continue };
            let signal = if r.standard().tangent { thin(&matrix::tangent(&src, beats), PREVIEW_POINTS) } else { thin(&src, PREVIEW_POINTS) };
            out.insert(r.id, Preview { source: thin(&src, PREVIEW_POINTS), signal });
        }
        self.mx.previews = out;
    }

    /// Arrangement passes from where playback started to now (stopped: where the playhead is in
    /// the first pass).
    pub fn matrix_passes(&self) -> f64 {
        let len = self.studio.total_ticks();
        if len <= 0 {
            return 0.0;
        }
        let at = (self.head_ticks() as f64 / len as f64).clamp(0.0, 1.0);
        let pass = if self.player.is_playing() {
            let (_, end) = self.studio.loop_range();
            crate::model::audio::pass_of(self.player.lap_position(), self.player.position(), end)
        } else {
            0
        };
        pass as f64 + at
    }

    /// Link `l` of row `r`, called `label`, as a target box shows it, without its value now.
    pub(super) fn link_view(&self, r: &matrix::Row, l: &matrix::Link, label: String) -> LinkView {
        let missing = self.link_status(r, &l.target);
        let shared = self.projects.meta.matrix.rows.iter().filter(|o| o.targets.iter().any(|x| x.target == l.target)).count() > 1;
        LinkView { label, missing, min: l.min, max: l.max, value: None, shared, notes: l.target.what == matrix::What::Notes }
    }

    /// The rows as the window shows them, at `passes`.
    pub fn matrix_rows(&self, passes: f64) -> Vec<RowView> {
        let m = &self.projects.meta.matrix;
        let offers = self.matrix_offers();
        let label = |t: &Target| offers.iter().find(|o| &o.target == t).map_or_else(|| self.target_label(t), Offer::label);
        m.rows
            .iter()
            .map(|r| {
                let st = r.standard();
                let ratio = self.row_ratio(r);
                // Tied to parts: it reads only while one plays, a loop from the part's start.
                let playing = self.set_now().part.filter(|p| r.parts.contains(&p.0));
                let since = playing.filter(|_| r.cycle.is_some()).map(|p| p.1 / self.arrangement_beats().max(1e-9));
                let active = r.parts.is_empty() || playing.is_some();
                let read = since.unwrap_or(passes) * ratio;
                let source_missing = self.source_status(&r.source);
                let control = r.source.control().cloned();
                let out = match control {
                    Some(_) => self.live_value(r.id).filter(|_| source_missing.is_none()).map(|v| st.apply(v)),
                    None => self
                        .mx
                        .previews
                        .get(&r.id)
                        .filter(|_| source_missing.is_none())
                        .map(|p| st.apply(soundcraft_mix::sample_signal(&p.signal, read))),
                };
                let targets = r
                    .targets
                    .iter()
                    .map(|l| {
                        let v = self.link_view(r, l, label(&l.target));
                        let value = out.filter(|_| r.enabled && active && v.missing.is_none()).map(|o| l.map(o));
                        LinkView { value, ..v }
                    })
                    .collect();
                RowView {
                    id: r.id,
                    enabled: r.enabled,
                    source: r.source.clone(),
                    source_label: match r.cycle {
                        Some(c) => format!("{} · loops {}", self.source_label(&r.source), crate::model::autoauto::beats_text(c.beats)),
                        None => self.source_label(&r.source),
                    },
                    source_missing,
                    curve: match r.source {
                        Source::Curve { id } => m.curve(id).map(|c| c.id),
                        _ => None,
                    },
                    control,
                    st,
                    speed: matrix::speed(st.speed).1,
                    ratio,
                    read: read.rem_euclid(1.0) as f32,
                    out,
                    targets,
                    physics: r.physics(),
                    parts: r.parts.clone(),
                    scoped: r.targets.is_empty() || r.targets.iter().any(|l| self.part_scopes(&l.target)),
                }
            })
            .collect()
    }

    /// The sources the picker lists: a new curve, the curves there are, the canvas' shapes by
    /// instrument, the controllers.
    pub fn source_items(&self) -> Vec<SourceItem> {
        let mut out = vec![SourceItem { pick: SourcePick::NewCurve, label: "new: automation curve".into(), group: String::new(), track: None }];
        for c in &self.projects.meta.matrix.curves {
            out.push(SourceItem { pick: SourcePick::Is(Source::Curve { id: c.id }), label: c.name.clone(), group: "curves".into(), track: None });
        }
        let insts = self.studio.instruments();
        let s = self.studio.engine.session();
        let mut shapes: Vec<(usize, SourceItem)> = self
            .canvas
            .shapes
            .iter()
            .enumerate()
            .map(|(i, sh)| {
                let source = Source::Shape { index: i };
                let track = insts.get(sh.inst).map(|t| t.track);
                let group = track.and_then(|t| s.track(t)).map_or_else(|| "instrument".into(), |t| t.name.to_lowercase());
                let n = self.canvas.shapes.iter().take(i + 1).filter(|x| x.inst == sh.inst).count();
                (sh.inst, SourceItem { pick: SourcePick::Is(source), label: format!("shape {n}"), group, track: track.map(|t| t.0) })
            })
            .collect();
        shapes.sort_by_key(|(inst, _)| *inst);
        out.extend(shapes.into_iter().map(|(_, i)| i));
        out.extend(self.controller_items());
        out
    }

    /// The picker's controllers: MIDI (learn, and the ones learnt or in use), the gamepads'
    /// inputs (learn, and each of the connected pads'), the performance panel's (new ones, and
    /// each axis of the ones there are), device motion (not available).
    fn controller_items(&self) -> Vec<SourceItem> {
        let item = |pick: SourcePick, label: String, group: &str| SourceItem { pick, label, group: group.into(), track: None };
        let used: Vec<Control> = self.projects.meta.matrix.rows.iter().filter_map(|r| r.source.control().cloned()).collect();
        let known = |pred: &dyn Fn(&Control) -> bool| {
            let mut v: Vec<Control> = Vec::new();
            for c in self.ctl.learned.iter().chain(&used) {
                if pred(c) && !v.contains(c) {
                    v.push(c.clone());
                }
            }
            v
        };
        let learning = self.ctl.controls.hub.learning();
        let mut out = Vec::new();
        let midi = "controllers · midi";
        let learn = |k: Learn| if learning == Some(k) { "learn: move a control now…  (click to stop)".to_string() } else { "learn…".to_string() };
        out.push(item(SourcePick::Learn(Learn::Midi), learn(Learn::Midi), midi));
        for c in known(&|c| matches!(c, Control::Midi { .. })) {
            out.push(item(SourcePick::Is(Source::Control { control: c.clone() }), c.label(), midi));
        }
        let pad = "controllers · gamepad";
        out.push(item(SourcePick::Learn(Learn::Pad), learn(Learn::Pad), pad));
        let mut pads: Vec<Control> = Vec::new();
        for p in &self.ctl.status.pads {
            for c in p.controls() {
                let nudge = matches!(c, Control::Pad { input: PadInput::Stick { mode: StickMode::Nudge, .. }, .. });
                if !nudge && !pads.contains(&c) {
                    pads.push(c);
                }
            }
        }
        for c in known(&|c| matches!(c, Control::Pad { .. })) {
            if !pads.contains(&c) {
                pads.push(c);
            }
        }
        for c in pads {
            out.push(item(SourcePick::Is(Source::Control { control: c.clone() }), c.label(), pad));
        }
        let perf = "controllers · performance";
        out.push(item(SourcePick::NewPad, "new: perf ctrl · xy pad".into(), perf));
        out.push(item(SourcePick::NewSlider, "new: perf ctrl · slider".into(), perf));
        for c in &self.projects.meta.matrix.perf {
            let axes: &[u8] = if c.kind == matrix::PerfKind::Pad { &[0, 1] } else { &[0] };
            for &axis in axes {
                let control = Control::Panel { id: c.id, axis };
                out.push(item(SourcePick::Is(Source::Control { control: control.clone() }), self.control_label(&control), perf));
            }
        }
        out.push(item(SourcePick::Motion, "device motion: not available on this computer".into(), "controllers · device motion"));
        // The sensors on tg-plates and tg-workshops (see `sensors`).
        out.extend(self.sensor_items());
        out
    }

    /// A change while something is held (a pad, a range, the gain, a stroke moved): heard at
    /// once, kept as one undo step when let go ([`Tangents::matrix_done`]).
    pub(super) fn matrix_live(&mut self, what: &'static str, f: impl FnOnce(&mut matrix::Matrix)) {
        let mut m = self.projects.meta.matrix.clone();
        f(&mut m);
        if m == self.projects.meta.matrix {
            return;
        }
        self.projects.set_matrix(m);
        self.mx.live = Some(what);
        self.apply_matrix();
    }

    /// The live edit so far as one undo step.
    pub(super) fn matrix_done(&mut self) {
        let Some(what) = self.mx.live.take() else { return };
        let key = self.studio.gesture(what);
        let r = self.put_matrix(&key, self.projects.meta.matrix.clone());
        self.studio.end_gesture();
        self.report(r);
    }

    /// Row `id`'s gain slider: a press to its release one undo step, so is a wheel step; a
    /// double-click is ×1 again.
    fn matrix_gain(&mut self, id: u64, input: KnobInput) {
        let Some(gain) = self.projects.meta.matrix.rows.iter().find(|r| r.id == id).map(|r| r.standard().gain) else { return };
        let to = match input {
            KnobInput::Begin => {
                self.matrix_done();
                self.mx.gain_at = matrix::gain_pos(gain);
                return;
            }
            KnobInput::Drag { dy, fine } => {
                // (Where the pointer is, apart from the gain it catches on.)
                self.mx.gain_at = crate::ui::fader::dragged(self.mx.gain_at, dy, fine);
                matrix::gain_at(self.mx.gain_at)
            }
            KnobInput::End => return self.matrix_done(),
            KnobInput::Reset => Standard::default().gain,
            KnobInput::Step { dir, fine } => matrix::gain_step(gain, dir, fine),
            KnobInput::Lane | KnobInput::Context(_) => return,
        };
        self.matrix_live("matrix-gain", |m| {
            if let Some(r) = m.row_mut(id) {
                r.standard_mut().gain = to;
            }
        });
        if !matches!(input, KnobInput::Drag { .. }) {
            self.matrix_done();
        }
    }

    pub(super) fn matrix_msg(&mut self, m: MatrixMsg) -> Task<Message> {
        match m {
            MatrixMsg::Open => return self.open_matrix(),
            MatrixMsg::Drag => return self.mx.window.map_or_else(Task::none, window::drag),
            MatrixMsg::Enable(id) => self.edit_matrix("matrix-enable", |m| {
                if let Some(r) = m.row_mut(id) {
                    r.enabled = !r.enabled;
                }
            }),
            MatrixMsg::Remove(id) => {
                if self.mx.curve_open == Some(id) {
                    self.mx.curve_open = None;
                    self.mx.curve = CurveEdit::default();
                }
                self.edit_matrix("matrix-remove", |m| m.rows.retain(|r| r.id != id));
            }
            MatrixMsg::Parts(id, part) => self.tie_row(id, part),
            MatrixMsg::Pad(id, input) => self.matrix_pad(id, input),
            MatrixMsg::Tangent(id) => self.edit_matrix("matrix-tangent", |m| {
                if let Some(r) = m.row_mut(id) {
                    let s = r.standard_mut();
                    s.tangent = !s.tangent;
                }
            }),
            MatrixMsg::Slew(id, pos) => self.matrix_live("matrix-slew", |m| {
                if let Some(r) = m.row_mut(id) {
                    r.standard_mut().slew = matrix::slew_at(pos);
                }
            }),
            MatrixMsg::StickMode(id, mode) => self.edit_matrix("matrix-stick", |m| {
                if let Some(r) = m.row_mut(id)
                    && let Source::Control { control: Control::Pad { input: PadInput::Stick { mode: m, .. }, .. } } = &mut r.source
                {
                    *m = mode;
                }
            }),
            MatrixMsg::Gain(id, input) => self.matrix_gain(id, input),
            MatrixMsg::Done => self.matrix_done(),
            MatrixMsg::Range(id, i, input) => match input {
                RangeInput::Set(end, v) => self.matrix_live("matrix-range", |m| {
                    if let Some(l) = m.row_mut(id).and_then(|r| r.targets.get_mut(i)) {
                        match end {
                            End::Min => l.min = v,
                            End::Max => l.max = v,
                        }
                    }
                }),
                RangeInput::Done => self.matrix_done(),
                RangeInput::Reset => {
                    self.matrix_done();
                    self.edit_matrix("matrix-range", |m| {
                        if let Some(l) = m.row_mut(id).and_then(|r| r.targets.get_mut(i)) {
                            (l.min, l.max) = (0.0, 1.0);
                        }
                    });
                }
            },
            MatrixMsg::RemoveTarget(id, i) => self.edit_matrix("matrix-target", |m| {
                if let Some(r) = m.row_mut(id)
                    && i < r.targets.len()
                {
                    r.targets.remove(i);
                }
            }),
            MatrixMsg::AddTargets(id) => {
                self.mx.picker = Some(Picker::new(PickFor::Targets(id)));
                return keys::focus_in(keys::MATRIX_ROOT, SEARCH_ID);
            }
            MatrixMsg::ToggleCurve(id) => {
                self.mx.curve = CurveEdit::default();
                self.mx.curve_open = if self.mx.curve_open == Some(id) { None } else { Some(id) };
            }
            MatrixMsg::CurveTool(t) => {
                if t != CanvasTool::Curve {
                    self.finish_placing();
                }
                self.mx.tool = t;
            }
            MatrixMsg::Curve(cid, input) => self.curve_input(cid, input),
            MatrixMsg::ClearCurve(cid) => {
                self.mx.curve = CurveEdit::default();
                self.edit_matrix("matrix-curve", |m| {
                    if let Some(c) = m.curve_mut(cid) {
                        c.strokes.clear();
                    }
                });
            }
            MatrixMsg::Stroke(op) => self.stroke_op(op),
            MatrixMsg::Pick(p) => return self.pick_msg(p),
            MatrixMsg::Placed(id, on_screen) => return self.placed(id, on_screen),
        }
        Task::none()
    }

    /// A row's pad: the puck follows while held (snapped to the speed steps), one undo step
    /// when let go; a double-click puts it back (×1, as drawn).
    fn matrix_pad(&mut self, id: u64, input: XyInput) {
        let Some((st, live)) = self.projects.meta.matrix.rows.iter().find(|r| r.id == id).map(|r| (r.standard(), r.source.control().is_some()))
        else {
            return;
        };
        // A controller has no speed: its pad moves the depth only.
        let set = move |a: &mut Tangents, at: (f32, f32)| {
            a.matrix_live("matrix-pad", |m| {
                if let Some(r) = m.row_mut(id) {
                    let s = r.standard_mut();
                    *s = s.at(if live { 0.5 } else { at.0 }, at.1);
                }
            });
        };
        match input {
            // Taken before it gets here (see `movement`).
            XyInput::Context(_) => {}
            XyInput::Begin(at) => {
                let at = at.unwrap_or_else(|| st.puck());
                self.mx.pad = Some((id, at));
                set(self, at);
            }
            XyInput::Drag { dx, dy, fine } => {
                let Some((_, at)) = self.mx.pad.as_mut().filter(|(r, _)| *r == id) else { return };
                *at = xy::dragged(*at, dx, dy, fine);
                let at = *at;
                set(self, at);
            }
            XyInput::End => {
                self.mx.pad = None;
                self.matrix_done();
            }
            XyInput::Reset => {
                self.mx.pad = None;
                self.matrix_done();
                self.edit_matrix("matrix-pad", |m| {
                    if let Some(r) = m.row_mut(id) {
                        let s = r.standard_mut();
                        (s.speed, s.depth) = (0, 1.0);
                    }
                });
            }
        }
    }

    fn pick_msg(&mut self, p: PickMsg) -> Task<Message> {
        if let PickMsg::Open = p {
            self.mx.picker = Some(Picker::new(PickFor::Rows));
            return keys::focus_in(keys::MATRIX_ROOT, SEARCH_ID);
        }
        let have = match self.mx.picker.as_ref().map(|p| p.for_) {
            Some(PickFor::Targets(id)) => self.projects.meta.matrix.rows.iter().find(|r| r.id == id).map_or(0, |r| r.targets.len()),
            _ => 0,
        };
        let Some(pk) = self.mx.picker.as_mut() else { return Task::none() };
        match p {
            PickMsg::Open => {}
            PickMsg::Cancel => {
                self.mx.picker = None;
                self.ctl.controls.hub.learn(None);
            }
            PickMsg::Query(q) => pk.query = q,
            PickMsg::Kind(k) => pk.kind = k,
            PickMsg::Track(t) => pk.track = t,
            PickMsg::Source(SourcePick::Learn(k)) => self.toggle_learn(k),
            PickMsg::Source(SourcePick::Motion) => {}
            PickMsg::Source(s) => toggle(&mut pk.sources, s, MAX_ROWS),
            PickMsg::Target(t) => {
                let room = pk.room(have);
                toggle(&mut pk.targets, t, room);
            }
            PickMsg::Connect => self.connect(),
        }
        Task::none()
    }

    /// The picker's choice: a row for each source picked (a new curve made for "new") with every
    /// target picked; or the targets added to the row it is for. One undo step.
    fn connect(&mut self) {
        let Some(pk) = self.mx.picker.take() else { return };
        self.ctl.controls.hub.learn(None);
        let mut opened = None;
        let mut perf = false;
        match pk.for_ {
            PickFor::Rows => {
                if pk.sources.is_empty() {
                    self.mx.picker = Some(pk);
                    return;
                }
                let mut m = self.projects.meta.matrix.clone();
                for s in &pk.sources {
                    let (source, new) = match s {
                        SourcePick::NewCurve => (Source::Curve { id: m.add_curve() }, true),
                        SourcePick::NewPad => (Source::Control { control: Control::Panel { id: m.add_perf(matrix::PerfKind::Pad), axis: 0 } }, false),
                        SourcePick::NewSlider => {
                            (Source::Control { control: Control::Panel { id: m.add_perf(matrix::PerfKind::Slider), axis: 0 } }, false)
                        }
                        SourcePick::Learn(_) | SourcePick::Motion => continue,
                        SourcePick::Is(s) => (s.clone(), false),
                    };
                    perf |= matches!(source, Source::Control { control: Control::Panel { .. } });
                    let Some(id) = m.add_row(source, pk.targets.clone()) else { break };
                    if new && opened.is_none() {
                        opened = Some(id);
                    }
                }
                self.edit_matrix("matrix-connect", |x| *x = m);
            }
            PickFor::Targets(id) => self.edit_matrix("matrix-target", |m| {
                if let Some(r) = m.row_mut(id) {
                    for t in pk.targets {
                        if r.targets.len() < MAX_TARGETS && !r.targets.iter().any(|l| l.target == t) {
                            r.targets.push(Link::full(t));
                        }
                    }
                }
            }),
        }
        if opened.is_some() {
            self.mx.curve = CurveEdit::default();
            self.mx.curve_open = opened;
        }
        // A performance control made or connected: the panel shows it.
        if perf {
            self.open_perf(true);
        }
    }

    // ---- curves -----------------------------------------------------------------------------

    /// The stroke being drawn, or the curve being placed, in curve space.
    pub fn curve_draft(&self) -> Option<Shape> {
        let e = &self.mx.curve;
        let anchors = match &e.drag {
            Some(CurveDrag::Brush(pts)) => pts.iter().map(|p| Anchor::corner(curve_pt(*p, e.plot))).collect(),
            Some(CurveDrag::Line(a, b)) => vec![Anchor::corner(*a), Anchor::corner(*b)],
            Some(CurveDrag::Wave(a, b, period, _)) => return Some(Shape::of_wave(0, self.curve_wave(*a, *b, *period))),
            _ => e.placing.clone()?,
        };
        Some(Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), wave: None, env: None, velocity: None, tidy: None, ink: None, inst: 0, anchors, ..Default::default() })
    }

    pub(super) fn curve_input(&mut self, cid: u64, input: CurveInput) {
        let (CurveInput::Press { size, .. }
        | CurveInput::Drag { size, .. }
        | CurveInput::Release { size, .. }
        | CurveInput::Wheel { size, .. }
        | CurveInput::Context { size, .. }) = input;
        self.curve_input_on(cid, input, size.into());
    }

    /// The curve tools on curve `cid` lying at `plot`.
    pub(super) fn curve_input_on(&mut self, cid: u64, input: CurveInput, plot: Plot) {
        let Some(strokes) = self.projects.meta.matrix.curve(cid).map(|c| c.strokes.clone()) else { return };
        self.mx.curve.plot = plot;
        match input {
            CurveInput::Press { at, double, mods, .. } => {
                let pt = plot.snapped(at, mods.alt);
                if matches!(self.mx.tool, CanvasTool::Select | CanvasTool::Brush) && self.handle_press(cid, &strokes, at, plot, double) {
                    return;
                }
                match self.mx.tool {
                    CanvasTool::Select => self.curve_select(&strokes, at, plot, mods),
                    CanvasTool::Brush => self.mx.curve.drag = Some(CurveDrag::Brush(vec![at])),
                    CanvasTool::Line => self.mx.curve.drag = Some(CurveDrag::Line(pt, pt)),
                    CanvasTool::Wave => self.mx.curve.drag = Some(CurveDrag::Wave(pt, pt, None, 0.0)),
                    CanvasTool::Knife | CanvasTool::Block => {}
                    CanvasTool::Curve => {
                        if double && self.mx.curve.placing.is_some() {
                            self.finish_placing();
                        } else {
                            self.mx.curve.placing.get_or_insert_with(Vec::new).push(Anchor::corner(pt));
                        }
                    }
                }
            }
            CurveInput::Drag { at, mods, .. } => {
                let pt = plot.snapped(at, mods.alt);
                match self.mx.curve.drag.as_mut() {
                    Some(CurveDrag::Brush(pts)) => pts.push(at),
                    Some(CurveDrag::Line(_, b) | CurveDrag::Wave(_, b, ..)) => *b = pt,
                    Some(CurveDrag::Move(from)) => {
                        let (dt, dd) = (pt.t - from.t, pt.d - from.d);
                        *from = pt;
                        let Some(i) = self.mx.curve.selected else { return };
                        self.matrix_live("matrix-curve", |m| {
                            if let Some(s) = m.curve_mut(cid).and_then(|c| c.strokes.get_mut(i)) {
                                *s = s.shifted(dt, dd);
                            }
                        });
                    }
                    Some(CurveDrag::Handle { moved, from, .. }) => {
                        *moved |= from.distance(at) >= DRAG_THRESHOLD;
                        let (true, Some(d)) = (*moved, self.mx.curve.drag.clone()) else { return };
                        if let Some(new) = self.curve_held(&d, at, plot, mods) {
                            self.set_stroke_live(cid, new);
                        }
                    }
                    Some(CurveDrag::Grip { .. } | CurveDrag::Box { .. }) => {
                        let Some(d) = self.mx.curve.drag.clone() else { return };
                        if let Some(new) = self.curve_held(&d, at, plot, mods) {
                            self.set_stroke_live(cid, new);
                        }
                    }
                    None => {}
                }
            }
            CurveInput::Release { at, .. } => match self.mx.curve.drag.take() {
                // A click: the stroke under it, its handles to be taken.
                Some(d @ CurveDrag::Brush(_)) if d.may_be_a_click() => {
                    self.mx.curve.selected = stroke_under(&strokes, at, plot);
                }
                Some(CurveDrag::Brush(pts)) => {
                    self.add_stroke(cid, brushed(&pts, plot));
                    self.mx.curve.selected = Some(strokes.len());
                }
                Some(CurveDrag::Line(a, b)) => {
                    if a != b {
                        self.add_stroke(cid, vec![Anchor::corner(a), Anchor::corner(b)]);
                    }
                }
                Some(CurveDrag::Move(_) | CurveDrag::Handle { .. } | CurveDrag::Grip { .. } | CurveDrag::Box { .. }) => self.matrix_done(),
                Some(CurveDrag::Wave(a, b, period, _)) if (b.t - a.t).abs() > 1e-3 => {
                    let w = self.curve_wave(a, b, period);
                    self.add_curve_shape(cid, Shape::of_wave(0, w));
                }
                Some(CurveDrag::Wave(..)) => {}
                None => {}
            },
            CurveInput::Wheel { at, dy, lines, mods, .. } => self.curve_wheel(cid, &strokes, at, plot, dy, lines, mods),
            CurveInput::Context { at, .. } => {
                if self.mx.curve.drag.is_none() {
                    let hit = stroke_under(&strokes, at, plot);
                    if hit.is_some() {
                        self.mx.tool = CanvasTool::Select;
                    }
                    self.mx.curve.selected = hit;
                }
            }
        }
    }

    /// A press on a handle of the selected stroke (it is held; a double click takes it out), or a
    /// double click on a stroke's line (a new handle there, held). Whether it was either.
    fn handle_press(&mut self, cid: u64, strokes: &[Shape], at: Point, plot: Plot, double: bool) -> bool {
        let sel = self.mx.curve.selected;
        let k = Grabs::of(self.mx.tool).handle(strokes, sel, plot, at);
        if let (Some(k), Some(s)) = (k, sel.and_then(|i| strokes.get(i))) {
            if !double {
                self.mx.curve.drag = Some(CurveDrag::Handle { k, orig: s.clone(), from: at, moved: false });
            } else if let Some(new) = curve_handles::removed(s, k) {
                self.set_stroke_live(cid, new);
                self.matrix_done();
            }
            return true;
        }
        let Some(i) = double.then(|| stroke_under(strokes, at, plot)).flatten().filter(|i| !strokes[*i].is_made()) else { return false };
        let Some(on) = shapes::nearest(&strokes[i], (at.x, at.y), |p| curve_xy(p, plot)) else { return false };
        let (orig, k) = curve_handles::inserted(&strokes[i], on.seg, on.u);
        self.mx.curve.selected = Some(i);
        self.set_stroke_live(cid, orig.clone());
        self.mx.curve.drag = Some(CurveDrag::Handle { k, orig, from: at, moved: false });
        true
    }

    /// A press with the select tool: a wave's handle, the box's, a stroke (selected and moved)
    /// or nothing (the selection dropped).
    fn curve_select(&mut self, strokes: &[Shape], at: Point, plot: Plot, mods: Mods) {
        let pt = plot.snapped(at, mods.alt);
        let sel = self.mx.curve.selected;
        let held = sel.and_then(|i| strokes.get(i)).cloned();
        self.mx.curve.drag = match (curve_pick(strokes, sel, plot, at), held) {
            (Pick::Freq(_), Some(orig)) => Some(CurveDrag::Grip { width: false, orig, from: at }),
            (Pick::Width(_), Some(orig)) => Some(CurveDrag::Grip { width: true, orig, from: at }),
            (Pick::Box(handle), Some(orig)) => curve_rect(strokes, sel, plot).map(|rect| CurveDrag::Box { handle, rect, orig, from: at }),
            (Pick::Shape(i), _) => {
                self.mx.curve.selected = Some(i);
                Some(CurveDrag::Move(pt))
            }
            _ => {
                self.mx.curve.selected = None;
                None
            }
        };
    }

    /// The held stroke as the pointer at `at` has it now (None before it has really moved).
    fn curve_held(&self, d: &CurveDrag, at: Point, plot: Plot, mods: Mods) -> Option<Shape> {
        let to_pt = move |x: f32, y: f32| curve_pt_free(Point::new(x, y), plot);
        match d {
            CurveDrag::Handle { k, orig, from, .. } => {
                let by = to_pt(at.x, at.y).sub(to_pt(from.x, from.y));
                let beat = self.curve_bar() * self.studio.ticks_per_beat() as f64 / self.studio.ticks_per_bar().max(1) as f64;
                Some(curve_handles::dragged(orig, *k, by, mods.alt, crate::model::note_grips::PULL_BEATS * beat))
            }
            CurveDrag::Grip { width, orig, from } => {
                let w = orig.wave?;
                (from.distance(at) >= DRAG_THRESHOLD)
                    .then(|| orig.with_wave(super::canvas::gripped(orig, w, to_pt(at.x, at.y), *width, mods.shift, self.curve_bar())))
            }
            CurveDrag::Box { handle, rect, orig, from } => {
                if from.distance(at) < DRAG_THRESHOLD {
                    return None;
                }
                if let BoxHandle::Scale { x, y } = *handle
                    && mods.cmd
                    && x != 0
                    && y != 0
                {
                    return Some(super::canvas_edit::distort(to_pt, orig, (x, y), *from, at, mods));
                }
                let screen =
                    transform::drag_map(*handle, rect, (f64::from(from.x), f64::from(from.y)), (f64::from(at.x), f64::from(at.y)), mods, |p| plot.snapped_at(p, mods.alt));
                Some(transform::transformed(orig, &screen.conjugate(&curve_affine(plot))))
            }
            _ => None,
        }
    }

    /// The open curve's selected stroke becomes `new`, live (one undo step when let go).
    fn set_stroke_live(&mut self, cid: u64, new: Shape) {
        let Some(i) = self.mx.curve.selected else { return };
        self.matrix_live("matrix-curve", |m| {
            if let Some(s) = m.curve_mut(cid).and_then(|c| c.strokes.get_mut(i)) {
                *s = new;
            }
        });
    }

    /// The wheel on a curve: while a wave is drawn, its cycles; with alt over the selected wave
    /// (select tool), its frequency (an undo step a notch).
    #[allow(clippy::too_many_arguments)]
    fn curve_wheel(&mut self, cid: u64, strokes: &[Shape], at: Point, plot: Plot, dy: f32, lines: bool, mods: Mods) {
        let bar = self.curve_bar();
        let drawing = matches!(self.mx.curve.drag, Some(CurveDrag::Wave(..)));
        let target = self.mx.curve.selected.filter(|i| {
            !drawing
                && mods.alt
                && self.mx.tool == CanvasTool::Select
                && strokes.get(*i).is_some_and(|s| {
                    s.wave.is_some() && shapes::hit_test(std::slice::from_ref(s), (at.x, at.y), HIT_TOL * 2.0, |p| curve_xy(p, plot)).is_some()
                })
        });
        if !drawing && target.is_none() {
            return;
        }
        self.mx.curve.wheel += dy;
        let unit = if lines { 16.0 } else { 40.0 };
        let notches = (self.mx.curve.wheel / unit).trunc();
        self.mx.curve.wheel -= notches * unit;
        // Up (the wheel away) is faster.
        let by = -(notches as i32);
        if by == 0 {
            return;
        }
        if let Some(CurveDrag::Wave(a, b, period, _)) = self.mx.curve.drag.clone() {
            let now = self.curve_wave(a, b, period).period();
            if let Some(CurveDrag::Wave(_, _, p, _)) = self.mx.curve.drag.as_mut() {
                *p = Some(crate::model::wave::stepped_period(now, bar, by));
            }
        } else if let Some(i) = target {
            self.edit_matrix("wave-frequency", |m| {
                if let Some(s) = m.curve_mut(cid).and_then(|c| c.strokes.get_mut(i))
                    && let Some(w) = s.wave
                {
                    *s = s.with_wave(w.with_period(crate::model::wave::stepped_period(w.period(), bar, by)));
                }
            });
        }
    }

    /// What the shape menu can do to the open curve's selected stroke (its words and op).
    pub fn stroke_ops(&self) -> Vec<(&'static str, StrokeOp)> {
        let Some(s) = self.selected_stroke() else { return Vec::new() };
        let mut out = Vec::new();
        if s.wave.is_some_and(|w| matches!(w.kind, crate::model::wave::WaveKind::Random | crate::model::wave::WaveKind::Perlin)) {
            out.push(("new variation", StrokeOp::Variation));
        }
        if s.env.is_some() {
            out.push(("reset shape", StrokeOp::Reset));
        }
        if s.is_made() {
            out.push(("make plain", StrokeOp::Plain));
        }
        out
    }

    fn selected_stroke(&self) -> Option<&Shape> {
        let cid = self.open_curve()?;
        self.projects.meta.matrix.curve(cid)?.strokes.get(self.mx.curve.selected?)
    }

    /// The open curve's selected stroke changed by `op`: one undo step.
    pub(super) fn stroke_op(&mut self, op: StrokeOp) {
        let (Some(cid), Some(i)) = (self.open_curve(), self.mx.curve.selected) else { return };
        let Some(s) = self.selected_stroke().cloned() else { return };
        let new = match op {
            StrokeOp::Variation => s.wave.map(|w| s.with_wave(crate::model::wave::Wave { seed: super::context::new_seed(w.seed), ..w })),
            StrokeOp::Reset => s.env.is_some().then(|| s.reset()),
            StrokeOp::Plain => s.is_made().then(|| s.plain()),
        };
        let Some(new) = new else { return };
        let what = match op {
            StrokeOp::Variation => "wave-variation",
            StrokeOp::Reset => "shape-reset",
            StrokeOp::Plain => "shape-plain",
        };
        self.edit_matrix(what, |m| {
            if let Some(slot) = m.curve_mut(cid).and_then(|c| c.strokes.get_mut(i)) {
                *slot = new;
            }
        });
    }

    /// A bar in curve space (the curve spans the arrangement, unless its plot says otherwise).
    fn curve_bar(&self) -> f64 {
        if let Some(b) = self.mx.curve.plot.bar {
            return b;
        }
        let total = self.studio.total_ticks().max(1);
        (self.studio.ticks_per_bar() as f64 / total as f64).min(1.0)
    }

    /// The wave the wave tool draws in a curve from `a` to `b` (curve space), cycles `period`
    /// long; a box with no height spans the middle half.
    fn curve_wave(&self, a: Pt, b: Pt, period: Option<f64>) -> crate::model::wave::Wave {
        let (a, b) = if (b.d - a.d).abs() < 0.02 { (Pt::new(a.t, 0.25), Pt::new(b.t, 0.75)) } else { (a, b) };
        let w = crate::model::wave::Wave::in_box(self.view.wave_kind, a, b, 1.0, 1);
        period.map_or(w, |p| w.with_period(p))
    }

    /// The readout of the wave being drawn in a curve.
    pub fn curve_wave_label(&self) -> Option<String> {
        let Some(CurveDrag::Wave(a, b, period, _)) = &self.mx.curve.drag else { return None };
        Some(crate::model::wave::freq_label(&self.curve_wave(*a, *b, *period), self.curve_bar()))
    }

    fn add_stroke(&mut self, cid: u64, anchors: Vec<Anchor>) {
        if anchors.is_empty() {
            return;
        }
        self.add_curve_shape(cid, Shape::new(0, anchors));
    }

    fn add_curve_shape(&mut self, cid: u64, s: Shape) {
        self.edit_matrix("matrix-curve", |m| {
            if let Some(c) = m.curve_mut(cid) {
                c.strokes.push(s);
            }
        });
    }

    /// Ends a curve being placed: a stroke if it has two anchors or more.
    pub(super) fn finish_placing(&mut self) {
        let Some(anchors) = self.mx.curve.placing.take() else { return };
        let Some(cid) = self.open_curve() else { return };
        if anchors.len() >= 2 {
            self.add_stroke(cid, anchors);
        }
    }

    /// The selected stroke of the open curve deleted.
    pub(super) fn delete_stroke(&mut self) {
        let (Some(cid), Some(i)) = (self.open_curve(), self.mx.curve.selected.take()) else { return };
        self.edit_matrix("matrix-curve", |m| {
            if let Some(c) = m.curve_mut(cid)
                && i < c.strokes.len()
            {
                c.strokes.remove(i);
            }
        });
    }

    /// The curve whose rectangle is open.
    pub fn open_curve(&self) -> Option<u64> {
        let row = self.mx.curve_open?;
        match self.projects.meta.matrix.rows.iter().find(|r| r.id == row)?.source {
            Source::Curve { id } => Some(id),
            _ => None,
        }
    }
}

/// The brush's path (pixels) as a stroke of a few handles (see `model::curve_handles`).
fn brushed(pts: &[Point], plot: Plot) -> Vec<Anchor> {
    let inside: Vec<(f32, f32)> = pts.iter().map(|p| curve_xy(curve_pt(*p, plot), plot)).collect();
    let (w, h) = (f64::from(plot.w.max(1.0)), f64::from(plot.h.max(1.0)));
    let off = |p: Pt| Pt::new(p.t / w, -p.d / h);
    let on = |p: Pt| curve_pt(Point::new(p.t as f32, p.d as f32), plot);
    let fitted = curve_handles::fit(&inside, BRUSH_TOLERANCE);
    fitted.into_iter().map(|a| Anchor { at: on(a.at), h_in: a.h_in.map(off), h_out: a.h_out.map(off), note: None }).collect()
}

/// `x` in or out of `list` (in only while it holds fewer than `cap`).
fn toggle<T: PartialEq>(list: &mut Vec<T>, x: T, cap: usize) {
    if let Some(i) = list.iter().position(|y| *y == x) {
        list.remove(i);
    } else if list.len() < cap {
        list.push(x);
    }
}

#[cfg(test)]
mod tests;
