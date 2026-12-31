//! The view state: everything tangents shows that is not the document (which lives in the
//! engine) — tool, selection, zoom and scroll, what is open. Not saved, not undoable.

use crate::model::canvas::CanvasView;
use crate::model::grid::Grid;
use crate::model::notes::{NoteKey, RollView};
use crate::model::viewport::Viewport;
use iced::Size;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Draw,
    Select,
}

/// The tools in the rail: tool, label, key.
pub const TOOLS: [(Tool, &str, char); 2] = [(Tool::Draw, "draw", 'd'), (Tool::Select, "select", 'v')];

/// What the editor above the drums shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Editor {
    #[default]
    Roll,
    Canvas,
}

impl Editor {
    pub fn name(self) -> &'static str {
        match self {
            Editor::Roll => "roll",
            Editor::Canvas => "canvas",
        }
    }

    pub fn parse(s: &str) -> Editor {
        if s == "canvas" { Editor::Canvas } else { Editor::Roll }
    }

    /// The editor a project opens in: the canvas, unless the piano roll view is switched back
    /// on ([`ROLL_VIEW`]); then the one it was left in.
    pub fn opened(s: &str) -> Editor {
        if ROLL_VIEW { Editor::parse(s) } else { Editor::Canvas }
    }
}

/// The piano roll view over the drums (instead of the canvas): kept, compiled and tested, but
/// not offered (the canvas is the one editor; piano roll instruments have lanes of their own).
/// On, the toolbar's switch and the tab key bring it back.
pub const ROLL_VIEW: bool = false;

/// The canvas' tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CanvasTool {
    Select,
    #[default]
    Brush,
    Line,
    Curve,
    /// Waves in a box: sine, saw, pulse … (the kind is `View::wave_kind`; see `model::wave`).
    Wave,
    /// Cuts shapes (a click: there; a stroke: wherever it crosses them), halves drum hits and
    /// piano roll notes (see `app::knife`).
    Knife,
    /// Block chords: a box whose top and bottom are notes, steps between (see `model::block`).
    Block,
}

/// The canvas tools in the rail: tool, label, key. (`d` and `v` also pick brush and select;
/// `w` again on the wave tool cycles its kind, shift-w back.)
pub const CANVAS_TOOLS: [(CanvasTool, &str, char); 7] = [
    (CanvasTool::Select, "select · move", 'v'),
    (CanvasTool::Brush, "brush", 'b'),
    (CanvasTool::Line, "line", 'l'),
    (CanvasTool::Curve, "curve", 'c'),
    (CanvasTool::Wave, "wave", 'w'),
    (CanvasTool::Block, "block chord", 'r'),
    (CanvasTool::Knife, "knife · cut", 'k'),
];

impl CanvasTool {
    /// The tools that draw (the matrix's and movements' curve editors offer these and select).
    pub fn draws(self) -> bool {
        !matches!(self, CanvasTool::Knife | CanvasTool::Block)
    }

    /// Its glyph (the wave tool's shows its kind).
    pub fn icon(self, kind: crate::model::wave::WaveKind) -> crate::ui::icons::Icon {
        use crate::ui::icons::Icon;
        match self {
            CanvasTool::Select => Icon::Cursor,
            CanvasTool::Brush => Icon::Brush,
            CanvasTool::Line => Icon::Line,
            CanvasTool::Curve => Icon::Curve,
            CanvasTool::Wave => Icon::Shape(kind),
            CanvasTool::Knife => Icon::Knife,
            CanvasTool::Block => Icon::BlockChord,
        }
    }
}

/// Where the tool switcher sat when it could be laid out two ways. It is down the left of the
/// editors only now: a kept `horizontal` is still read (old prefs files parse) and ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolsLayout {
    #[default]
    Vertical,
    Horizontal,
}

/// The popovers; at most one is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popup {
    /// The piano room's MIDI input chooser.
    RoomInput,
    /// The piano room's root and scale choosers.
    RoomRoot,
    RoomScale,
    RoomMeterNum,
    RoomMeterDen,
    /// The piano room's holographic notes' colour system chooser.
    RoomNoteColours,
    /// The piano room's preset choosers: the sound's, the look & feel's.
    RoomSoundPresets,
    RoomLookPresets,
    /// A device's control panel: its layouts (see `app::control_panel`).
    Wire(crate::model::control_panel::Seat),
    Projects,
    Settings,
    /// The overload watchdog's (the toolbar's dog, see `app::watchdog`).
    Watchdog,
    Grid,
    SynthInstrument,
    DrumInstrument,
    /// The edited drum track's custom kit chooser.
    CustomKit,
    /// The automation lane's parameter list.
    LaneParam,
    /// A mixer strip's pan, full size.
    Pan(crate::model::mix::Channel),
    /// The effect chooser of the inspected channel.
    Fx,
    /// The effect chooser of main's mastering preview.
    MasteringFx,
    /// The effect chooser of aux return 1 or 2 (0-based).
    AuxFx(usize),
    /// The drum instrument chooser in the panel's drums tab (the drum editor's header has its own).
    PanelDrumInstrument,
    /// The custom kit chooser in the panel's drum switch (the drum editor's header has its own).
    PanelCustomKit,
    /// The inspected track's own key, scale and grid menus (override section).
    OvRoot,
    OvMode,
    OvGrid,
    /// A drawing tool's own grid, and the wave's period (its option strip, see `app::draw_aids`).
    ToolGrid,
    WavePeriod,
    /// The selected shapes' own grid (the canvas selection's panel, see `app::draw_aids`).
    Pulse,
    /// tg-mid's sound picker (the inspected tg-mid's).
    MidSound,
    /// tg-tune's own key and scale menus (its override).
    TuneRoot,
    TuneMode,
    /// The inspected track's colour picker.
    Colour,
    /// The add menu of the "+" at the bottom of the rail: instrument, drums, audio.
    Add,
    /// The chord field's mode to borrow from.
    ChordMode,
    /// The toolbar's export popup (repeats, export, the session record's options).
    Export,
    /// The toolbar's list of the open project's sessions.
    Sessions,
    /// tg-dub's mode chooser (its channel and insert slot).
    DubMode(crate::model::mix::Channel, usize),
    /// tg-duck's "ducked by" chooser (its channel and insert slot).
    DuckSource(crate::model::mix::Channel, usize),
    /// The "struck by" chooser of a contraption that is a track's instrument (its channel; an
    /// insert's is [`Popup::DuckSource`]).
    StruckBy(crate::model::mix::Channel),
    /// tg-noise's pump key chooser (its channel).
    NoiseKey(crate::model::mix::Channel),
    /// tg-space's space chooser (its channel and insert slot).
    Space(crate::model::mix::Channel, usize),
    /// An audio track's "notes from audio" popup (by track id).
    Extract(u64),
    /// An audio loop's snap chooser in its playback section (by track id).
    PartSnap(u64),
    /// A piano roll instrument's MIDI input chooser (by track id).
    RollInput(u64),
    /// The same, in its recording helper.
    RollRecInput(u64),
    /// A piano roll instrument's snap chooser, the scale or the chord (by track id).
    RollSnap(u64),
    /// A track's MIDI out port chooser (by track id).
    MidiOutPort(u64),
    /// An instrument track's plug-in chooser, from its instrument switch (by track id).
    PlugIn(u64),
    /// "+ device" on a MIDI port of "connected devices" (by its place in the list).
    RigPort(usize),
    /// A "midi out" track's device chooser (track id).
    Device(u64),
    /// A song part's right-click menu (by its id, see `app::sections`).
    PartMenu(u64),
    /// A scratchpad chord's right-click menu (by its place; see `app::chord_panel`).
    ScratchMenu(usize),
}

/// Which editor the keyboard's edits (delete, arrows, select all) act on.
/// A panel of the track head's three-way switch (see `app::head_switch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadPanel {
    /// "overrides": the track's own key, scale, grid, shuffle (and chord part).
    Overrides,
    /// "variance": a drum track's variance.
    Variance,
    /// "code pattern": the track's pattern editor.
    Pattern,
}

impl View {
    /// Opens `p` under the head's switch, or folds it when it is the one open.
    pub fn toggle_head(&mut self, p: HeadPanel) {
        self.head_open = if self.head_open == Some(p) { None } else { Some(p) };
    }

    /// Whether `p` is the panel open under the head's switch.
    pub fn head_is(&self, p: HeadPanel) -> bool {
        self.head_open == Some(p)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Focus {
    #[default]
    Notes,
    Lane,
    /// The edited drum track's grid (its selected hits).
    Drums,
    /// The edited piano roll instrument's lane (its selected notes).
    Roll,
    /// An automation strip's tab (see `app::auto_strip`).
    Autos,
}

/// A mirror's axis: time (reversed, last note first) or pitch (upside down).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Time,
    Pitch,
}

#[derive(Debug, Clone)]
pub struct View {
    /// One of the app's windows has the focus (as the windows last told; at first, yes).
    pub focused: bool,
    /// The canvas's six bar buttons shown (under its "+/−" toggle, see `ui::piano_roll`).
    pub bars_open: bool,
    /// The track headers' indent held a moment after a press that began with it (see
    /// `app::view::header_indent`): until then.
    pub indent_held: Option<std::time::Instant>,
    pub tool: Tool,
    /// Selected notes of the synth clip (see `model::notes::resolve`).
    pub selection: Vec<NoteKey>,
    /// The shared horizontal zoom and scroll.
    pub vp: Viewport,
    /// A wheel zoom gliding to its target (see `model::zoom_glide`): `vp` is the zoom shown.
    pub glide: Option<crate::model::zoom_glide::Glide>,
    /// The piano roll's vertical scroll and row height.
    pub scroll_y: f32,
    pub row_h: f32,
    /// The vertical zoom: the canvas' line spacing, the piano roll's and the drums' row heights
    /// are their defaults times this (see `app::zoom`).
    pub v_zoom: f32,
    /// The drum rows' vertical factor: `v_zoom` as the slider or a gesture last set it ("fit"
    /// changes only `v_zoom`; see `app::zoom`).
    pub drum_v: f32,
    /// The canvas' own vertical factor, on top of `v_zoom` (its = handle; 1: none; see
    /// `app::edge_handles`).
    pub canvas_v: f32,
    /// An edge handle held (see `app::edge_handles`): what it took at the press.
    pub edge_drag: Option<crate::app::edge_handles::EdgeDrag>,
    /// The block's left edge held by an edge handle's drag (an arrangement that fits stays
    /// there instead of centred), and once let go, the glide back: from where, since when.
    pub edge_pin: Option<f32>,
    pub edge_settle: Option<(f32, std::time::Instant)>,
    /// Last known piano roll size (for its vertical scroll).
    pub roll_size: Size,
    /// Where the piano roll's rows begin (see `RollView::top`): under the ruler, or 0 while a
    /// piano roll instrument's lane is being handled (see `app::roll_tracks`).
    pub roll_top: f32,
    /// The zoom corner is in its compact layout; its horizontal slider is held, so it stays as it
    /// is (see `app::zoom`).
    pub corner_compact: bool,
    pub corner_held: bool,
    /// The width the editor block is laid out in (between the tool rail and the synth pane);
    /// 0 until the first layout.
    pub avail_w: f32,
    /// While the scrollbar thumb is dragged: where on it it was grabbed.
    pub thumb_grab: Option<f32>,
    /// The folded drum tracks (track ids).
    pub folded_drums: Vec<u64>,
    /// The folded audio tracks (track ids).
    pub folded_audio: Vec<u64>,
    pub synth_open: bool,
    /// The inspector's one-row lists unfolded (a drum sound's variations: see
    /// `panel::variation_switch_of`), by key. UI state, not saved.
    pub lists_open: std::collections::BTreeSet<String>,
    /// The panel's width while open: wider with more mixer strips (see `app::panel`).
    pub pane_w: f32,
    /// What the editors and the panel share (known from the first layout on; 0 before).
    pub room: f32,
    /// The main window's width, as last told (0 before).
    pub window_w: f32,
    /// And its height.
    pub window_h: f32,
    pub popup: Option<Popup>,
    /// Centre the piano roll on the notes at the next resize (a new or loaded project).
    pub needs_centre: bool,
    /// At the first layout: the default zoom, less if the arrangement would not fit.
    pub needs_fit: bool,
    /// The arrangement's length changed while something was held: "fit" once it is let go (see
    /// `app::bars`).
    pub length_changed: bool,
    /// A new project's first canvas layout is still to come: scrolled to c1..c2 (see
    /// `app::canvas::home_canvas`).
    pub new_home: bool,
    /// Drawing past the arrangement's end wraps round turned off (the prefs; see
    /// `app::wrap_draw`), and, while a stroke is drawn on past the end, where the temporary
    /// grid extension ends (ticks; the editor block is wider for it, never saved).
    pub wrap_off: bool,
    /// The view stays put while playing (see `app::follow`).
    pub follow_off: bool,
    pub wrap_ext: Option<i64>,
    pub mode_filter: String,
    /// tg-mid's sound picker: its filter, and the family shown (none: the sound's).
    pub mid_filter: String,
    pub mid_family: Option<usize>,
    pub grid: Grid,
    /// The automation lane: open (or folded to its header), the parameter it shows, its selected
    /// points (by position in samples), the filter of its parameter list.
    pub lane_open: bool,
    pub lane_param: String,
    /// tg-noise's lift button is held with the mouse.
    pub lift_held: bool,
    pub lane_selection: Vec<i64>,
    pub lane_filter: String,
    /// The lane's wave stamp is on: a drag stamps the wave tool's kind as points.
    pub lane_stamp: bool,
    pub focus: Focus,
    /// The edited drum track's selected hits (row, start): the select tool's.
    pub drum_sel: Vec<(usize, i64)>,
    /// The canvas: shown instead of the piano roll; its tool; snapping while drawing and moving;
    /// the selected shapes (indices, ascending) and the selected anchor of a lone selected
    /// shape; its vertical scroll and row spacing.
    pub editor: Editor,
    pub canvas_tool: CanvasTool,
    /// The wave tool's kind (kept in the prefs).
    pub wave_kind: crate::model::wave::WaveKind,
    /// The smoothing new brush strokes get, 0 to 1 (kept in the prefs; see `app::brush`).
    pub brush_smooth: f32,
    /// The expression new brush strokes get, 0 to 1, and their tip (a flat nib's angle in
    /// degrees; none: round); kept in the prefs (see `app::brush`, `model::ink`).
    pub brush_expression: f32,
    pub brush_tip: Option<f32>,
    /// The drawing tools' aids (kept in the prefs; see `app::draw_aids`).
    pub draw_aids: crate::model::draw_aids::DrawAids,
    /// The canvas instrument list's row under the pointer (its toggles show).
    pub list_hover: Option<usize>,
    /// A track's height being dragged (see `app::heights`).
    pub resizing: Option<crate::app::heights::Resize>,
    pub snap: bool,
    pub shape_sel: Vec<usize>,
    /// The group being edited inside (its path; empty: none, see `app::groups`).
    pub group_iso: Vec<u64>,
    /// The layers list's "groups" row opened (with many groups, see `app::canvas_list`).
    pub groups_open: bool,
    pub anchor_sel: Option<usize>,
    /// The point subselection (shape, anchor), and what a shift marquee adds to (see
    /// `app::points`).
    pub point_sel: Vec<(usize, usize)>,
    pub point_base: Vec<(usize, usize)>,
    pub canvas_scroll_y: f32,
    pub canvas_row_h: f32,
    /// Centre the canvas on its shapes at the next resize.
    pub canvas_centre: bool,
    /// The panel: the channel inspected (its tab), the drum pad shown, the effect opened (its
    /// slot), the effect chooser's filter.
    pub tab: crate::model::mix::Channel,
    /// The panel shows the hotspots (its flame tab) instead of the inspected channel (`tab`
    /// stays: the channel to go back to).
    pub hotspots: bool,
    /// The inspector's sound and fx (see `app::inspector_tabs`): the tab shown, two columns
    /// wanted, the hotspots' column wanted (in two columns), the one column's width while two
    /// show (`pane_w` is then both), and the folded panel's peek.
    pub insp_tab: crate::app::inspector_tabs::InspTab,
    pub two_col: bool,
    pub hot_col: bool,
    /// The settings panel's place at the main screen's right (see `app::settings_side`).
    pub settings_side: crate::app::settings_side::Side,
    pub col_w: f32,
    pub peek: crate::app::inspector_tabs::Peek,
    /// The descriptions unfolded under their info icons (see `ui::info`), by key. Not saved.
    pub info_open: std::collections::BTreeSet<&'static str>,
    /// An audio track's input section in the inspector, open (every audio track's alike). Not
    /// saved: opening it opens the input device.
    pub input_open: bool,
    pub pad: usize,
    /// The effects shown open, by slot (not those open until folded: see `Tangents::default_open`),
    /// and the fx tab's round through its folds (see `app::fx_folds`). The view's, not saved.
    pub fx_open: std::collections::BTreeSet<usize>,
    pub fx_folds: Option<crate::app::fx_folds::Round>,
    /// The tg-stack panels whose tuner row is open (channel, slot): the view's, not saved.
    pub tuners: Vec<(crate::model::mix::Channel, usize)>,
    /// The tg-basics shown on their send side (see `app::basics::Path`), by channel and slot.
    pub basics_send: Vec<(crate::model::mix::Channel, usize)>,
    /// The drum tracks whose chain b the panel shows (see `app::drum_fx`): the view's, not saved.
    pub chain_b: Vec<u64>,
    pub fx_filter: String,
    /// The aux return whose effect's parameters show (main tab).
    pub aux_open: Option<usize>,
    /// The track head's panel open under its three-way switch (overrides · variance · code
    /// pattern; see `app::head_switch`): one at a time, none folded. The view's, not saved.
    pub head_open: Option<HeadPanel>,
    /// The grid menu's number field; the colour picker's hex field.
    pub grid_text: String,
    pub color_text: String,
    /// The key panel is open (see `app::key_panel`): the first row of its mode list in view
    /// (and a wheel's fraction of a row), the key it last showed.
    pub key_panel: bool,
    /// What it chooses is a modulation (see `app::chords::ChordMsg::Modulate`), not the project's key.
    pub key_modulate: bool,
    pub key_list_top: usize,
    pub key_list_frac: f32,
    pub key_seen: Option<(u8, String)>,
    /// Its tablature's instrument (kept in the prefs).
    pub tab_inst: crate::model::spelling::TabInstrument,
    /// Drum and audio tracks opened by hand while the key panel or the chord matrix holds the
    /// tracks folded (see `app::key_panel`).
    pub fold_except: Vec<u64>,
}

impl Default for View {
    fn default() -> Self {
        View {
            focused: true,
            bars_open: false,
            indent_held: None,
            tool: Tool::Draw,
            selection: Vec::new(),
            vp: Viewport::default(),
            glide: None,
            scroll_y: 0.0,
            row_h: crate::app::zoom::ROLL_ROW_H,
            v_zoom: 1.0,
            drum_v: 1.0,
            canvas_v: 1.0,
            edge_drag: None,
            edge_pin: None,
            edge_settle: None,
            roll_size: Size::ZERO,
            roll_top: crate::model::notes::RULER_H,
            corner_compact: false,
            corner_held: false,
            avail_w: 0.0,
            window_w: 0.0,
            window_h: 0.0,
            thumb_grab: None,
            folded_drums: Vec::new(),
            folded_audio: Vec::new(),
            synth_open: true,
            lists_open: std::collections::BTreeSet::new(),
            pane_w: crate::ui::theme::PANE_W,
            room: 0.0,
            popup: None,
            needs_centre: true,
            needs_fit: true,
            length_changed: false,
            new_home: false,
            wrap_off: false,
            follow_off: false,
            wrap_ext: None,
            mode_filter: String::new(),
            mid_filter: String::new(),
            mid_family: None,
            grid: Grid::default(),
            lane_open: true,
            lane_param: String::from("cutoff"),
            lift_held: false,
            lane_selection: Vec::new(),
            lane_stamp: false,
            lane_filter: String::new(),
            focus: Focus::Notes,
            drum_sel: Vec::new(),
            editor: Editor::Roll,
            canvas_tool: CanvasTool::Brush,
            wave_kind: crate::model::wave::WaveKind::Sine,
            brush_smooth: crate::model::tidy::BRUSH_SMOOTH,
            brush_expression: 0.0,
            brush_tip: None,
            draw_aids: crate::model::draw_aids::DrawAids::default(),
            list_hover: None,
            resizing: None,
            snap: true,
            shape_sel: Vec::new(),
            group_iso: Vec::new(),
            groups_open: false,
            anchor_sel: None,
            point_sel: Vec::new(),
            point_base: Vec::new(),
            canvas_scroll_y: 0.0,
            canvas_row_h: 12.0,
            canvas_centre: true,
            tab: crate::model::mix::Channel::Inst(0),
            hotspots: false,
            insp_tab: crate::app::inspector_tabs::InspTab::Sound,
            two_col: false,
            hot_col: false,
            settings_side: crate::app::settings_side::Side::default(),
            col_w: 0.0,
            peek: crate::app::inspector_tabs::Peek::default(),
            info_open: std::collections::BTreeSet::new(),
            input_open: false,
            pad: 0,
            fx_open: std::collections::BTreeSet::new(),
            fx_folds: None,
            tuners: Vec::new(),
            basics_send: Vec::new(),
            chain_b: Vec::new(),
            fx_filter: String::new(),
            aux_open: None,
            head_open: None,
            grid_text: String::new(),
            color_text: String::new(),
            key_panel: false,
            key_modulate: false,
            key_list_top: 0,
            key_list_frac: 0.0,
            key_seen: None,
            tab_inst: crate::model::spelling::TabInstrument::Guitar,
            fold_except: Vec::new(),
        }
    }
}

/// The room left of the canvas kept past the tool rail's own room, whenever the canvas is the
/// editor (see [`View::reserve`]). The canvas selection's panel and the compact tool row end on
/// a line just inside the canvas' left margin (`app::tool_row::LINE_IN` left of its grid),
/// over the margin's controls while they show, so they need only what of the panel is left of
/// that margin (`app::shape_panel::NARROW_W`: past it the panel lies over the rail's column), less the rail and the gap the layout already
/// keeps. The rail's option strip beside the rail (a drawing tool's, the panel then hidden)
/// needs its own width past the rail, clear of the canvas; that is the larger (a test holds
/// the room to both). Before: 62.
pub const PANEL_ROOM: f32 = {
    use crate::app::tool_row::{LINE_IN, STRIP_IN};
    use crate::ui::theme::{GAP, RAIL_W};
    let panel = crate::app::shape_panel::NARROW_W + LINE_IN - crate::model::viewport::GUTTER - RAIL_W;
    let strip = STRIP_IN + RAIL_W;
    (if panel > strip { panel } else { strip }) - GAP
};
/// The least the editors keep of their room when the panel's room is taken from it.
pub const LEAST_EDITORS: f32 = 300.0;

impl View {
    /// The main window's size, as last told (zero before).
    pub fn window_size(&self) -> iced::Size {
        iced::Size::new(self.window_w, self.window_h)
    }

    /// This view at a project's saved zoom (if it has one: then it is not fitted on opening).
    pub fn with_zoom(mut self, z: Option<crate::model::project::Zoom>) -> View {
        if let Some(z) = z {
            let (h, v) = crate::app::zoom::clamp(z.h, z.v);
            self.vp.px_per_beat = h;
            self.v_zoom = v;
            self.drum_v = crate::app::zoom::clamp(1.0, z.drums.unwrap_or(v)).1;
            self.canvas_v = crate::app::edge_handles::clamp_canvas_v(z.canvas.unwrap_or(1.0));
            self.row_h = crate::app::zoom::roll_row_h(v);
            self.needs_fit = false;
        }
        self
    }

    /// A new project's view: the canvas' home (see `new_home`).
    pub fn with_home(mut self, fresh: bool) -> View {
        self.new_home = fresh;
        self.canvas_centre &= !fresh;
        self
    }

    /// Where the editor block sits now (see [`Viewport::block`]).
    pub fn block(&self, total_ticks: i64) -> crate::model::viewport::Block {
        // The room left of the canvas kept for its selection's panel (see [`View::reserve`]):
        // the block is laid out in what is right of it, under the same centre.
        let r = self.reserve();
        let shift = self.centre_shift() - r / 2.0;
        let in_room = |b: crate::model::viewport::Block| crate::model::viewport::Block { left: b.left + r, ..b };
        let b = in_room(self.vp.block(total_ticks, self.avail(), shift));
        // An edge handle holds the block's left edge (see `app::edge_handles`), and once let go
        // it glides back to its place.
        let b = match (self.edge_pin, self.edge_settle) {
            (Some(left), _) => in_room(crate::model::edge_zoom::pinned(self.vp, total_ticks, self.avail(), shift, left)),
            (None, Some((from, since))) => {
                let k = crate::app::edge_handles::settled(since.elapsed());
                crate::model::viewport::Block { left: (from + (b.left - from) * k).floor(), ..b }
            }
            _ => b,
        };
        // A stroke drawn on past the end: the block keeps its place and grows to the right, as
        // far as the extension or the room goes (see `app::wrap_draw`).
        match self.wrap_ext {
            Some(ext) if self.avail_w > 0.0 => {
                let room = self.avail_w - b.left - crate::model::viewport::GUTTER - crate::model::viewport::TAIL;
                crate::model::viewport::Block { grid_w: self.vp.width_of(ext).min(room).max(b.grid_w), ..b }
            }
            _ => b,
        }
    }

    /// How far right of the middle of the editors' room the window's centre (the play button) is:
    /// the room runs from the rail to the panel, and the panel (open or folded to its handle) is
    /// not as wide as the rail.
    pub fn centre_shift(&self) -> f32 {
        let panel = if self.synth_open { self.pane_w } else { crate::ui::theme::PANE_HANDLE_W };
        (panel - crate::ui::theme::RAIL_W) / 2.0
    }

    /// The width the block is laid out in; before the first layout, as much as it wants.
    pub fn avail(&self) -> f32 {
        if self.avail_w > 0.0 { self.avail_w - self.reserve() } else { f32::MAX / 4.0 }
    }

    /// The room kept left of the editor block for the canvas selection's panel (see
    /// `app::tips`): [`PANEL_ROOM`] whenever the canvas is the editor, something selected or
    /// not (the block never jumps when a selection comes or goes); less where the editors
    /// would be left under [`LEAST_EDITORS`] wide.
    pub fn reserve(&self) -> f32 {
        if self.editor != Editor::Canvas || self.avail_w <= 0.0 {
            return 0.0;
        }
        PANEL_ROOM.min((self.avail_w - LEAST_EDITORS).max(0.0))
    }

    pub fn roll(&self) -> RollView {
        RollView { vp: self.vp, scroll_y: self.scroll_y, row_h: self.row_h, top: self.roll_top }
    }

    /// Where the canvas is looking, for a scale of `degrees` notes an octave.
    pub fn canvas(&self, degrees: i64, total_ticks: i64) -> CanvasView {
        let wrap = total_ticks as f64 / soundcraft_time::TICKS_PER_QUARTER as f64;
        CanvasView { vp: self.vp, scroll_y: self.canvas_scroll_y, row_h: self.canvas_row_h, degrees, wrap }
    }

    /// Opens `p`, or closes it when it is already open.
    pub fn toggle(&mut self, p: Popup) {
        self.popup = if self.popup == Some(p) { None } else { Some(p) };
        if self.popup == Some(Popup::Colour) {
            self.color_text.clear();
        }
        if matches!(self.popup, Some(Popup::Grid | Popup::OvGrid)) {
            self.grid_text.clear();
        }
        if matches!(self.popup, Some(Popup::OvMode | Popup::TuneMode)) {
            self.mode_filter.clear();
        }
        if self.popup == Some(Popup::LaneParam) {
            self.lane_filter.clear();
        }
        if self.popup == Some(Popup::MidSound) {
            self.mid_filter.clear();
            self.mid_family = None;
        }
    }
}
