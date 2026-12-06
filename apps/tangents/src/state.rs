//! The view state: everything tangents shows that is not the document (which lives in the
//! engine) — tool, selection, zoom and scroll, what is open. Not saved, not undoable.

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

/// The popovers; at most one is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popup {
    Projects,
    Settings,
    Root,
    Mode,
    SigNum,
    Grid,
    SynthInstrument,
    DrumInstrument,
}

#[derive(Debug, Clone)]
pub struct View {
    pub tool: Tool,
    /// Selected notes of the synth clip (see `model::notes::resolve`).
    pub selection: Vec<NoteKey>,
    /// The shared horizontal zoom and scroll.
    pub vp: Viewport,
    /// The piano roll's vertical scroll and row height.
    pub scroll_y: f32,
    pub row_h: f32,
    /// Last known editor sizes (for scroll limits).
    pub roll_size: Size,
    pub drums_collapsed: bool,
    pub synth_open: bool,
    pub popup: Option<Popup>,
    /// Centre the piano roll on the notes at the next resize (a new or loaded project).
    pub needs_centre: bool,
    pub mode_filter: String,
    pub grid: Grid,
}

impl Default for View {
    fn default() -> Self {
        View {
            tool: Tool::Draw,
            selection: Vec::new(),
            vp: Viewport::default(),
            scroll_y: 0.0,
            row_h: 18.0,
            roll_size: Size::ZERO,
            drums_collapsed: false,
            synth_open: true,
            popup: None,
            needs_centre: true,
            mode_filter: String::new(),
            grid: Grid::default(),
        }
    }
}

impl View {
    pub fn roll(&self) -> RollView {
        RollView { vp: self.vp, scroll_y: self.scroll_y, row_h: self.row_h }
    }

    /// Opens `p`, or closes it when it is already open.
    pub fn toggle(&mut self, p: Popup) {
        self.popup = if self.popup == Some(p) { None } else { Some(p) };
        if self.popup == Some(Popup::Mode) {
            self.mode_filter.clear();
        }
    }
}
