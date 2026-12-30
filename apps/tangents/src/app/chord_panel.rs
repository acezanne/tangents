//! The chord panel: the chord field's whole matrix in a panel like the key panel's (see
//! `key_panel`), as wide as the canvas, under the chord lane, pushing the canvas down while it is
//! open (the lane's chevron opens and closes it, as does its close button; escape closes it).
//!
//! **Left**, the matrix (a row per kind, a column per degree, each chord a block as the lane's;
//! under a hairline three rows from outside the scale, see `model::chords::off`) and its options. **Right**, the chord scratchpad on top and under it what the chord the
//! pointer is on is (else the chosen one, else the key's tonic chord): its name and roman
//! numeral, its notes spelled in the key and stacked on a staff, a chord diagram for the key
//! panel's fretted instrument (its switch here too; see `model::fretboard`) and a keyboard with
//! its keys lit. Hovering changes only what the widgets show, never their shape.
//!
//! **Layout.** The panel spans the canvas's grid exactly (from the bar-1 line to the grid's right
//! edge; the margins' icons stay in the margins). **Left**, on the panel's own ground, the matrix:
//! its blocks the lane's blocks (the same width and height), its columns under the lane's (column
//! `i` under lane chord `i`; the row labels under the lane's "off"), then the options under it.
//! **Right**, on the secondary background (`theme::secondary_bg`, a full-height side with the
//! panel's rounded corners), the scratchpad on top, the chord's info centred in the room under
//! it as one composition, and the "transition" block at its foot: how a chord comes in (depth
//! and velocity dimming; rule and pin lowest; timing and lead-in, a row each, wrapped where the
//! side is narrow). A side too narrow for the block's widest group (a one-bar grid at 960 × 640)
//! hands it on: it runs under both sides, across the whole panel, and the scratchpad over both
//! (see [`Trans`]). In a short window (when the canvas would keep less than
//! [`CANVAS_KEEP`]) the panel is compact: the matrix's blocks less tall, the options tighter, the
//! keyboard smaller (see [`layout`]).
//!
//! **The scratchpad** is the project's own list of chords (absolute: a root and a stack, so a
//! chord keeps its identity when the key changes; see `model::chords::Abs`), saved in its
//! tangents file, every change an undo step. A chord is dragged into it from the matrix (a line
//! shows where it lands; one already there pulses instead), reordered by dragging inside it,
//! and removed or moved by its right-click menu. Its chords behave as the lane's: a click
//! chooses one for the arrangement (`ChordMsg::Abs`), with the lead-in, the held notes, a take
//! recording it, the matrix targets; the chord lane can show them instead of the key's (its
//! toggle in the canvas margin, see `chords`), and a chord can be dropped on the lane then too.
//!
//! **Preview.** A chord clicked (in the matrix, the scratchpad or the lane) also sounds, stopped
//! or playing, on the key panel's preview instrument (the inspected instrument, else
//! the first one; see `key_panel::preview_target`), through the same audition path, voiced as
//! the chord engine plays it (its tones, the inversion's in the bass) for a beat; another click
//! cuts it off. "play on hover" (an app-wide switch among the options, off by default) sounds a
//! chord the pointer rests on for [`DWELL`]. Nothing is written into the project. Playing, the
//! preview sounds over the arrangement as a key played live does (the same live input of the
//! instrument, see `audition`); it is silent while a take or a session records, which would
//! capture it (as the to-do chime is). Closing the panel, playback starting under a preview,
//! another project or another preview instrument ends what sounds.

use crate::ui::theme::Typeset as _;
use super::bright_block::{self, BrightLook, Colours};
use super::chords::{ChordMsg, block_body, block_frame, plain_block, root_ink};
use super::{Message, Tangents};
use crate::model::chord_params::ChordParam;
use crate::model::chords::off::Off;
use crate::model::chords::{self, Abs, Kind, LeadIn, Pick, Rule, Timing, Voicing};
use crate::model::sections::Fit;
use crate::model::fretboard;
use crate::model::spelling::{self, Spelled, TabInstrument};
use crate::state::Popup;
use crate::ui::chord_sheet::{self as sheet, ChordSheet};
use crate::ui::controls;
use crate::ui::icons::Icon;
use crate::ui::key_panel::SheetInput;
use crate::ui::menu::{self, caption};
use crate::ui::popover::{Align, anchored};
use super::super_matrix::From;
use crate::ui::section_tabs::{self, Rest, Tabs};
use crate::ui::theme;
use iced::widget::{Column, Row, button, column, container, mouse_area, row, space, stack, text, tooltip};
use iced::{Alignment, Element, Length, Padding, Point};
use soundcraft_engine::model::TrackId;
use std::time::{Duration, Instant};

/// The room under the panel before the canvas.
pub const BELOW: f32 = 10.0;
const PAD: f32 = 12.0;
/// The secondary side's inner padding, and its least width (the info stacked).
const SIDE_PAD: f32 = 10.0;
pub const RIGHT_MIN: f32 = sheet::LEAST_STACKED_W + 2.0 * SIDE_PAD;
/// The panel's edge (its content inside it).
const EDGE: f32 = 1.0;
/// A compact matrix's blocks' height and row pitch (else the lane's blocks', a gap apart).
const BLOCK_H_COMPACT: f32 = 17.0;
const ROW_COMPACT: f32 = 19.0;
pub(super) const ROW_GAP: f32 = 3.0;
/// How much of its colours a chord from outside the scale keeps (the chord sheet's nearest too).
pub(super) const OFF_NEAR: f32 = 0.45;

/// How a matrix cell is drawn: how much of its colours it keeps, and whether (and how) they fill
/// it.
#[derive(Clone, Copy)]
pub(super) struct CellLook {
    pub near: f32,
    pub bright: Option<BrightLook>,
    /// Its corners' radius.
    pub round: f32,
}

impl Default for CellLook {
    fn default() -> CellLook {
        CellLook { near: 1.0, bright: None, round: theme::BLOCK_RADIUS }
    }
}
/// What the hairline between the scale's rows and the off-scale ones takes, besides a row's gap.
const DIVIDER_H: f32 = 5.0;
/// A matrix column's narrowest pitch.
const MIN_PITCH: f32 = 20.0;
/// The options' left inset (in line with the row labels' words).
const OPT_INSET: f32 = 6.0;
/// The least room the canvas keeps under an open panel before it goes compact, and what the
/// drum tracks under it take at least (folded).
pub const CANVAS_KEEP: f32 = 100.0;
pub(super) const DRUMS_LEAST: f32 = 56.0;
/// An options line's height (compact), the gap between groups on it; the notes' line under them.
const OPTION_H: f32 = 25.0;
const OPTION_H_COMPACT: f32 = 22.0;
const GROUP_GAP: f32 = 12.0;
const NOTE_H: f32 = 14.0;
/// The options narrower than this (one line of them) have less padding.
const OPTIONS_ROOMY: f32 = 440.0;
/// The mode borrowed is hidden for now; its stored value works on.
const INVERSIONS: [&str; 7] = ["root", "1st", "2nd", "3rd", "4th", "5th", "6th"];
const SHOW_MODE: bool = false;
/// The transition block: its caption's height, the gap over it, its groups' padding (the
/// roomiest that keeps each row on one line, else [`TRANS_PAD`]), its depth slider's least.
const TRANS_HEAD_H: f32 = 18.0;
const TRANS_GAP: f32 = 8.0;
/// The transition block's inset round its content; at the right side's foot it reaches that far
/// into the side's own padding, so its content keeps the side's width.
pub(super) const TRANS_INSET: f32 = 6.0;
const TRANS_PADS: [f32; 2] = [7.0, TRANS_PAD];
const TRANS_PAD: f32 = 5.0;
/// The same compact across the panel, where height is scarcest: the caption's height, the gap
/// over it, a line's height, the matrix's row pitch, the panel's padding above and below.
const STRIP_HEAD_H: f32 = 16.0;
const STRIP_GAP: f32 = 6.0;
const STRIP_LINE_H: f32 = 20.0;
const STRIP_ROW: f32 = 18.0;
const STRIP_PAD: f32 = 8.0;
/// A toggle's box, gaps and padding beside its words.
const TOGGLE_W: f32 = 28.0;
const DEPTH_LEAST: f32 = 80.0;
/// The scratchpad: its header's height, its blocks' height and widest, narrowest width.
const PAD_HEAD_H: f32 = 18.0;
const PAD_BLOCK_H: f32 = 24.0;
pub(super) const PAD_W: f32 = 62.0;
const PAD_MIN: f32 = 30.0;
/// The gap under the scratchpad.
const PAD_GAP: f32 = 6.0;
/// The right side's padding above: less than the matrix's, so the scratchpad's caption is level
/// with the matrix's first row.
const RIGHT_TOP: f32 = 7.0;
/// The tabs over the info, with the gap under them; a side narrower than this has shorter words.
const TABS_GAP: f32 = 4.0;
const TABS_H: f32 = section_tabs::HEIGHT + TABS_GAP;
const TABS_WIDE: f32 = 280.0;
/// How long the pointer rests on a chord before "play on hover" sounds it.
pub const DWELL: Duration = Duration::from_millis(120);
/// How long a chord dragged in again pulses where it already is.
const PULSE: Duration = Duration::from_millis(700);
/// How far the pointer moves with the button down before a press is a drag.
const DRAG_FROM: f32 = 4.0;
const VELOCITY: u8 = 92;

/// What a press in the panel is on.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A matrix cell: its degree and kind.
    Cell(usize, Kind),
    /// An off-scale row's chord.
    Chord(Abs),
    /// A scratchpad chord by its place.
    Scratch(usize),
    /// The chord a block chord on the canvas plays (its popup's chord), by the shape's place.
    Block(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PanelMsg {
    /// The pointer onto a chord, or off one (only that one: moving between two neighbours
    /// never shows nothing in between).
    Hover(Abs),
    HoverOut(Abs),
    /// The button down on a chord (it may become a drag), up on it (a click).
    Press(Source),
    Click(Source),
    /// The pointer over the panel, at a point in it.
    Move(Point),
    /// Over the scratchpad: where a chord dropped now lands (none: not over it).
    Over(Option<usize>),
    /// Over the chord lane (a drop target in scratchpad mode).
    OverLane(bool),
    /// The button up anywhere (the window's events): a drag ends.
    Release,
    /// A scratchpad chord's menu; played (from it); removed; moved by places.
    Menu(usize),
    Play(usize),
    Remove(usize),
    Shift(usize, i32),
    /// A chord added from a piano roll's recognised chords.
    Add(Abs),
    /// The chord lane between the key's chords and the scratchpad's.
    LaneMode,
    HoverPlay,
    Tab(TabInstrument),
    /// The chord's info, or (true) the parts and structures.
    PartsTab(bool),
    /// The transition block back on the project's settings.
    Unpick,
    /// A part's automation listed, or no more.
    Automation(u64),
    Close,
}

/// A chord sounding as a preview.
#[derive(Clone, Debug)]
pub struct Sounding {
    pub track: TrackId,
    channel: u8,
    pub pitches: Vec<u8>,
    until: Instant,
    project: String,
    /// Begun while playing (playback starting later ends a preview begun stopped).
    rolling: bool,
}

/// The panel's passing state (none of it in the project).
#[derive(Clone, Debug, Default)]
pub struct PanelState {
    /// The chord the pointer is on, and since when while "play on hover" waits to sound it.
    pub hover: Option<Abs>,
    dwell: Option<Instant>,
    /// A press on a chord; whether it became a drag; where the pointer was first and is now.
    pub press: Option<Source>,
    pub dragging: bool,
    from: Option<Point>,
    pub at: Option<Point>,
    /// Where a chord dropped now lands in the scratchpad; over the lane.
    pub drop_at: Option<usize>,
    pub over_lane: bool,
    /// Over the canvas: where (a chord dropped there becomes a block chord, see
    /// `block_chords`).
    pub canvas_at: Option<Point>,
    /// Where the pointer was first seen over the canvas during a press (a drag from there).
    pub canvas_from: Option<Point>,
    /// A scratchpad chord pulsing (dragged in again), since when.
    pub pulse: Option<(usize, Instant)>,
    pub sound: Option<Sounding>,
    /// "play on hover" (kept in the prefs).
    pub hover_play: bool,
    /// The parts and structures shown, not the chord's info; the chord in one of them whose
    /// transition the block shows, and the part whose automation is listed (see `panel_parts`).
    pub parts_tab: bool,
    pub picked: Option<super::panel_parts::Picked>,
    pub auto_open: Option<u64>,
}

impl PanelState {
    /// Another project is open.
    pub fn forget(&mut self) {
        (self.picked, self.auto_open) = (None, None);
    }
}

/// The scratchpad's `n` chords in a tray `w` wide: how many to a row and each one's width (as
/// wide as they can be up to `PAD_W`, never under `PAD_MIN`: past that they wrap).
pub fn pad_rows(w: f32, n: usize) -> (usize, f32) {
    // The tray's padding and edge, a drop line and a little room each.
    let avail = w - 8.0;
    let fit = |k: usize| ((avail - (k + 1) as f32 * (PAD_SLOT + 2.0)) / k as f32).floor();
    let per = (1..=n.max(1)).rev().find(|k| fit(*k) >= PAD_MIN).unwrap_or(1);
    (per, fit(per).clamp(PAD_MIN, PAD_W))
}

/// A drop line's width between scratchpad chords.
pub(super) const PAD_SLOT: f32 = 3.0;

/// The pitches a chord's preview plays: its voiced tones from the inversion's on up, stacked
/// from the octave under middle c (as the chord engine would land a track's notes on them).
pub fn preview_pitches(a: &Abs, voicing: Voicing, inversion: usize) -> Vec<u8> {
    let tones = a.tones(voicing);
    let n = tones.len().max(1);
    let mut out: Vec<u8> = Vec::with_capacity(tones.len());
    for k in 0..tones.len() {
        let pc = tones[(inversion + k) % n];
        let mut p = 48 + pc;
        if let Some(&last) = out.last() {
            while p <= last {
                p += 12;
            }
        }
        out.push(p);
    }
    out
}

/// The panel's options laid out: which groups go on which line, at `width` (each group's
/// width in `widths`, in order). First fit: each group on the first line with room for it (the
/// order kept within a line), so short groups fill the gaps long ones leave.
pub fn flow(widths: &[f32], width: f32) -> Vec<Vec<usize>> {
    let mut lines: Vec<(Vec<usize>, f32)> = Vec::new();
    for (i, w) in widths.iter().enumerate() {
        match lines.iter_mut().find(|(_, used)| used + GROUP_GAP + w <= width) {
            Some((line, used)) => {
                line.push(i);
                *used += GROUP_GAP + w;
            }
            None => lines.push((vec![i], *w)),
        }
    }
    lines.into_iter().map(|(l, _)| l).collect()
}

/// How wide a caption's words are.
fn est(s: &str) -> f32 {
    theme::text_w(s, theme::CAPTION)
}

/// How wide a block's words are, and a little over (they must never touch its edges).
fn est_block(s: &str) -> f32 {
    1.1 * theme::text_w(s, theme::TEXT_SM)
}

/// A segmented group's width for these labels after a caption, each label padded `pad` a side.
fn group_w(caption: &str, labels: &[&str], pad: f32) -> f32 {
    est(caption) + 6.0 + controls::group_width(labels, pad)
}

/// The insertion place in a list of `n` scratchpad blocks for a pointer at `x` in block `i`
/// `w` wide.
pub fn insertion(i: usize, x: f32, w: f32) -> usize {
    if x < w / 2.0 { i } else { i + 1 }
}

/// The panel's geometry (see the module's layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub compact: bool,
    /// A matrix column's pitch (the lane's: a block and the gap after it), the gap, a block's
    /// size, a row's pitch down.
    pub pitch: f32,
    pub gap: f32,
    pub block: (f32, f32),
    pub row: f32,
    /// The matrix's width (the label column and the degrees' columns).
    pub matrix_w: f32,
    /// The left side's width (from the panel's left edge, the matrix and the room after it),
    /// the secondary side's (to the panel's right edge, inside its 1-point edge), the options'.
    pub left: f32,
    pub right: f32,
    pub options: f32,
}

/// The panel's geometry over a grid `grid_w` wide whose lane has blocks `fit`, for `degrees`
/// columns (and the row labels' under "off"); `compact` in a short window.
///
/// The matrix's columns take the lane's pitch, so they sit under its blocks; only a grid too
/// narrow to leave the secondary side its least ([`RIGHT_MIN`]) narrows them.
pub fn layout(grid_w: f32, fit: &Fit, degrees: usize, compact: bool) -> Layout {
    let cols = (degrees + 1) as f32;
    let most = ((grid_w - EDGE - PAD - RIGHT_MIN) / cols).floor();
    let pitch = fit.pitch().min(most).max(MIN_PITCH);
    let gap = fit.gap.min(pitch - 1.0);
    let bh = if compact { BLOCK_H_COMPACT } else { super::sections::BLOCK_H };
    let row = if compact { ROW_COMPACT } else { bh + ROW_GAP };
    let matrix_w = cols * pitch - gap;
    let left = matrix_w + PAD;
    let right = (grid_w - EDGE - left).max(0.0);
    Layout { compact, pitch, gap, block: (pitch - gap, bh), row, matrix_w, left, right, options: (left - PAD / 2.0 - OPT_INSET).max(0.0) }
}

/// Where the info composition `comp` sits in its room `room`: centred, on whole points.
pub fn info_place(room: iced::Size, comp: iced::Size) -> (f32, f32) {
    (((room.width - comp.width) / 2.0).floor().max(0.0), ((room.height - comp.height) / 2.0).floor().max(0.0))
}

/// The panel's measures at one moment: its layout, its content's height, the scratchpad's, the
/// info composition's size and its room.
#[derive(Clone, Debug)]
pub struct Geo {
    pub l: Layout,
    pub content_h: f32,
    pub scratch_h: f32,
    pub comp: iced::Size,
    pub room: iced::Size,
    pub trans: Trans,
}

/// The transition block laid out: under both sides (`strip`) or at the right side's foot; its
/// width, its groups' lines (by their place in `transition_groups`), its height with the gap
/// over it, its groups' padding and its depth slider's width.
#[derive(Clone, Debug, PartialEq)]
pub struct Trans {
    pub strip: bool,
    pub w: f32,
    pub lines: Vec<Vec<usize>>,
    pub h: f32,
    /// An options line's height, here and under the matrix; the caption's; the gap over it.
    line: f32,
    head: f32,
    gap: f32,
    pad: f32,
    slider: f32,
}

impl Trans {
    /// The block at a right side `inner` wide in a grid `grid_w` wide.
    pub fn of(inner: f32, grid_w: f32, compact: bool) -> Trans {
        let strip = inner < lead_w(TRANS_PAD);
        let w = if strip { (grid_w - EDGE - 2.0 * OPT_INSET).max(0.0) } else { inner };
        let pad = TRANS_PADS.into_iter().find(|p| timing_w(*p) + GROUP_GAP + lead_w(*p) <= w).unwrap_or(TRANS_PAD);
        let depth = est("depth") + 18.0 + super::chords::DEPTH_VALUE_W;
        let dim = est("velocity dimming") + TOGGLE_W;
        let pin = est("pin lowest to root") + TOGGLE_W;
        let rule = group_w("rule", &["snap", "shift", "shift + snap strong"], pad);
        let beside = (w - depth - GROUP_GAP - dim).floor();
        // Neither switch fits beside its row's first group: the two share a line between.
        let paired = beside < DEPTH_LEAST && rule + GROUP_GAP + pin > w && dim + GROUP_GAP + pin <= w;
        let slider = if beside < DEPTH_LEAST { w - depth } else { beside }.clamp(DEPTH_LEAST, super::chords::DEPTH_W);
        let rows = [[depth + slider, dim], [rule, pin], [timing_w(pad), lead_w(pad)]];
        // A row of two groups each; one too wide for `w` takes a line per group.
        let lines: Vec<Vec<usize>> =
            rows.iter().enumerate().flat_map(|(r, ws)| flow(ws, w).into_iter().map(move |l| l.into_iter().map(|i| r * 2 + i).collect())).collect();
        let lines = if paired { vec![vec![0], vec![1, 3], vec![2], vec![4], vec![5]] } else { lines };
        let (gap, head, line) = match (compact, strip) {
            (true, true) => (STRIP_GAP, STRIP_HEAD_H, STRIP_LINE_H),
            (true, false) => (TRANS_GAP, TRANS_HEAD_H, OPTION_H_COMPACT),
            _ => (TRANS_GAP, TRANS_HEAD_H, OPTION_H),
        };
        let h = gap + if strip { 0.0 } else { TRANS_INSET } + head + lines.len() as f32 * line;
        Trans { strip, w, lines, h, line, head, gap, pad, slider }
    }
}

fn timing_w(pad: f32) -> f32 {
    group_w("timing", &["now", "next beat", "next bar"], pad)
}

/// The lead-in's group with its custom length's stepper.
fn lead_w(pad: f32) -> f32 {
    group_w("lead-in", &["off", "1/8", "1/4", "custom"], pad) + 6.0 + 64.0
}


impl Geo {
    /// The panel's height (inside the room under it).
    pub fn panel_h(&self) -> f32 {
        self.content_h + 2.0 * self.pad() + 2.0 * EDGE
    }

    /// The panel's padding above and below.
    fn pad(&self) -> f32 {
        if self.l.compact && self.trans.strip { STRIP_PAD } else { PAD }
    }
}

impl Tangents {
    // ---- the scratchpad ------------------------------------------------------------------------

    /// The scratchpad as `pad`, one undo step `label`.
    pub(super) fn put_scratchpad(&mut self, label: &str, pad: Vec<Abs>) {
        if pad == self.projects.meta.scratchpad {
            return;
        }
        let key = self.studio.gesture(label);
        self.projects.set_scratchpad(pad);
        let mark = self.new_mark();
        let r = self.mark_settings(&key, mark);
        self.studio.end_gesture();
        self.report(r);
    }

    /// Adds `a` at `at` (none: the end); one already there pulses instead. Whether it was added.
    pub(super) fn scratch_add(&mut self, a: Abs, at: Option<usize>) -> bool {
        let pad = &self.projects.meta.scratchpad;
        if let Some(i) = pad.iter().position(|c| c.same(&a)) {
            self.chords.panel.pulse = Some((i, Instant::now()));
            return false;
        }
        let mut pad = pad.clone();
        let at = at.unwrap_or(pad.len()).min(pad.len());
        pad.insert(at, a);
        self.put_scratchpad("scratchpad add", pad);
        true
    }

    /// Moves chord `from` to land before place `to` (in the list as it is).
    pub(super) fn scratch_move(&mut self, from: usize, to: usize) {
        let mut pad = self.projects.meta.scratchpad.clone();
        if from >= pad.len() {
            return;
        }
        let c = pad.remove(from);
        let to = if to > from { to - 1 } else { to }.min(pad.len());
        pad.insert(to, c);
        self.put_scratchpad("scratchpad order", pad);
    }

    /// Whether `a` is in the scratchpad.
    pub(super) fn in_scratchpad(&self, a: &Abs) -> bool {
        self.projects.meta.scratchpad.iter().any(|c| c.same(a))
    }

    // ---- what the panel shows ------------------------------------------------------------------

    /// The key the panel reads the matrix in: the active instrument's (its root, the mode
    /// borrowed or its own).
    pub(super) fn panel_key(&self) -> (u8, String) {
        let (root, mode) = self.chord_key();
        (root, self.projects.meta.chords.borrow.clone().unwrap_or(mode))
    }

    /// The chord a matrix cell plays, absolute.
    pub(super) fn cell_abs(&self, degree: usize, kind: Kind) -> Option<Abs> {
        self.chord_scale().and_then(|s| s.chord(degree, kind, self.chord_set().voicing)).map(|c| Abs::of(&c))
    }

    /// The chord sounding now, absolute (in the key the active instrument hears).
    pub(super) fn chosen_abs(&self) -> Option<Abs> {
        let (root, mode, _) = self.heard_key(self.studio.synth);
        self.sounding_pick().and_then(|p| p.absolute(root, &mode, self.chord_set().voicing))
    }

    /// What the info shows: the chord hovered, else the one chosen, else the tonic's triad.
    pub(super) fn info_chord(&self) -> Option<Abs> {
        self.chords.panel.hover.clone().or_else(|| self.chosen_abs()).or_else(|| self.cell_abs(0, Kind::Triad))
    }

    /// The info as the panel shows it.
    fn panel_info(&self) -> Info {
        let what = if self.chords.panel.hover.is_some() {
            ""
        } else if self.chosen_abs().is_some() {
            "chosen"
        } else {
            "tonic"
        };
        Info { chord: self.info_chord(), key: self.panel_key(), scale: self.chord_scale(), voicing: self.chord_set().voicing, what }
    }

    /// The off-scale rows for the key the panel reads (a row its scale has no sensible chords
    /// for is left out).
    pub(super) fn off_rows(&self) -> Vec<(Off, Vec<Abs>)> {
        let (_, mode) = self.panel_key();
        let Some(scale) = self.chord_scale() else { return Vec::new() };
        Off::ALL.into_iter().filter_map(|r| scale.off_row(&mode, r).map(|c| (r, c))).collect()
    }

    // ---- messages ----------------------------------------------------------------------------

    pub(super) fn panel_msg(&mut self, m: PanelMsg) {
        let now = Instant::now();
        match m {
            PanelMsg::Hover(a) => {
                if self.chords.panel.hover.as_ref() != Some(&a) {
                    self.chords.panel.hover = Some(a);
                    self.chords.panel.dwell = Some(now);
                }
            }
            PanelMsg::HoverOut(a) => {
                if self.chords.panel.hover.as_ref() == Some(&a) {
                    self.chords.panel.hover = None;
                    self.chords.panel.dwell = None;
                }
            }
            PanelMsg::Press(s) => {
                let p = &mut self.chords.panel;
                p.press = Some(s);
                p.dragging = false;
                p.from = None;
            }
            PanelMsg::Click(s) => {
                let p = &mut self.chords.panel;
                if p.dragging || p.press.as_ref() != Some(&s) {
                    return;
                }
                p.press = None;
                match s {
                    Source::Cell(d, k) => self.chord_click(ChordMsg::Pick(Some((d, k))), true),
                    Source::Chord(a) => self.chord_click(ChordMsg::Abs(a), true),
                    Source::Scratch(i) => {
                        if let Some(a) = self.projects.meta.scratchpad.get(i).cloned() {
                            self.chord_click(ChordMsg::Abs(a), true);
                        }
                    }
                    Source::Block(i) => {
                        if let Some(a) = self.canvas.shapes.get(i).and_then(|s| self.block_chord(s)) {
                            self.chord_preview(&a);
                        }
                    }
                }
            }
            PanelMsg::Move(at) => {
                self.super_panel_move(at);
                let p = &mut self.chords.panel;
                p.at = Some(at);
                if p.press.is_some() && !p.dragging {
                    let from = *p.from.get_or_insert(at);
                    if (at.x - from.x).hypot(at.y - from.y) >= DRAG_FROM {
                        p.dragging = true;
                    }
                }
            }
            PanelMsg::Over(at) => self.chords.panel.drop_at = at,
            PanelMsg::OverLane(on) => self.chords.panel.over_lane = on,
            PanelMsg::Release => self.panel_release(),
            PanelMsg::Menu(i) => {
                let want = Some(Popup::ScratchMenu(i));
                self.view.popup = if self.view.popup == want { None } else { want };
            }
            PanelMsg::Play(i) => {
                self.view.popup = None;
                if let Some(a) = self.projects.meta.scratchpad.get(i).cloned() {
                    self.chord_click(ChordMsg::Abs(a), true);
                }
            }
            PanelMsg::Remove(i) => {
                self.view.popup = None;
                let mut pad = self.projects.meta.scratchpad.clone();
                if i < pad.len() {
                    pad.remove(i);
                    self.put_scratchpad("scratchpad remove", pad);
                }
            }
            PanelMsg::Shift(i, by) => {
                self.view.popup = None;
                let n = self.projects.meta.scratchpad.len() as i64;
                let to = (i as i64 + i64::from(by)).clamp(0, (n - 1).max(0)) as usize;
                if to != i {
                    self.scratch_move(i, if to > i { to + 1 } else { to });
                }
            }
            PanelMsg::Add(a) => {
                self.scratch_add(a, None);
            }
            PanelMsg::LaneMode => {
                let on = !self.projects.meta.lane_scratch;
                self.projects.set_lane_scratch(on);
                // The matrix targets follow the lane: their options start over.
                self.drive_build();
            }
            PanelMsg::HoverPlay => {
                let on = !self.chords.panel.hover_play;
                self.chords.panel.hover_play = on;
                if let Some(store) = &self.projects.store {
                    let mut prefs = store.prefs();
                    prefs.chords_hover_play = on;
                    let r = store.write_prefs(&prefs);
                    self.report(r);
                }
            }
            PanelMsg::Tab(t) => self.set_tab_instrument(t),
            PanelMsg::PartsTab(on) => self.chords.panel.parts_tab = on,
            PanelMsg::Unpick => self.chords.panel.picked = None,
            PanelMsg::Automation(id) => {
                let p = &mut self.chords.panel;
                p.auto_open = (p.auto_open != Some(id)).then_some(id);
            }
            PanelMsg::Close => self.close_chord_panel(),
        }
    }

    /// The button up: a drag drops where it is (into the scratchpad, or onto the lane in
    /// scratchpad mode); a press that never moved was a click (its cell's own message).
    /// A press or drag of a chord called off: nothing dropped, nothing moved (see `quick_tool`).
    pub(super) fn panel_drag_cancel(&mut self) {
        let p = &mut self.chords.panel;
        p.press = None;
        p.dragging = false;
        p.from = None;
        p.at = None;
        p.drop_at = None;
        p.over_lane = false;
        p.canvas_at = None;
        p.canvas_from = None;
    }

    fn panel_release(&mut self) {
        if self.super_ui.in_panel {
            self.super_panel_release();
            return;
        }
        let p = std::mem::take(&mut self.chords.panel.press);
        let dragging = std::mem::take(&mut self.chords.panel.dragging);
        self.chords.panel.from = None;
        let (drop_at, lane) = (self.chords.panel.drop_at.take(), self.chords.panel.over_lane && self.projects.meta.lane_scratch);
        let canvas_at = self.chords.panel.canvas_at.take();
        self.chords.panel.canvas_from = None;
        let Some(src) = p.filter(|_| dragging) else { return };
        // Onto a row or a song part.
        if let Some(over) = self.super_ui.over.take() {
            if let Some(a) = self.dragged_chord(&src) {
                self.super_drop_new(a, over);
            }
            return;
        }
        if drop_at.is_none() && !lane && self.chord_drop(&src, canvas_at) {
            return;
        }
        let target = drop_at.or(lane.then_some(self.projects.meta.scratchpad.len()));
        let Some(at) = target else { return };
        match src {
            Source::Cell(d, k) => {
                if let Some(a) = self.cell_abs(d, k) {
                    self.scratch_add(a, Some(at));
                }
            }
            Source::Scratch(i) => self.scratch_move(i, at),
            Source::Chord(_) | Source::Block(_) => {
                if let Some(a) = self.dragged_chord(&src) {
                    self.scratch_add(a, Some(at));
                }
            }
        }
    }

    pub(super) fn close_chord_panel(&mut self) {
        if self.chords.open {
            self.chord_msg(ChordMsg::Open);
        }
    }

    /// Escape closes the panel (the key panel, when open too, takes it first).
    pub(super) fn chord_panel_takes(&mut self, m: &Message) -> bool {
        if matches!(m, Message::Escape) && self.panel_parts_escape() {
            return true;
        }
        // A chord being dragged: escape drops the drag (nothing is made), not the panel.
        if matches!(m, Message::Escape) && self.chord_drag_escape() {
            return true;
        }
        if !self.chords.open || self.view.key_panel {
            return false;
        }
        if matches!(m, Message::Escape) && self.view.popup.is_none() && self.ctx.menu.is_none() {
            self.close_chord_panel();
            return true;
        }
        false
    }

    // ---- the preview -------------------------------------------------------------------------

    /// Sounds `a` as a preview (stopped or playing; not while recording), ending one sounding.
    pub(super) fn chord_preview(&mut self, a: &Abs) {
        self.chord_preview_stop();
        if self.preview_recorded() {
            return;
        }
        let Some(track) = self.preview_track() else { return };
        let field = &self.projects.meta.chords;
        let pitches = preview_pitches(a, field.voicing, field.inversion);
        let channel = self.studio.audition_channel(track);
        let beat = Duration::from_secs_f64((60.0 / self.studio.bpm().max(1.0)).clamp(0.25, 1.2));
        for p in &pitches {
            self.audition.play(channel, *p, VELOCITY, beat);
        }
        let project = self.projects.meta.id.clone();
        let rolling = self.player.is_playing();
        self.chords.panel.sound = Some(Sounding { track, channel, pitches, until: Instant::now() + beat, project, rolling });
    }

    /// Whether a preview would be captured: a take records the instrument's live input (the
    /// previews' port among it), a session the master mix.
    pub(super) fn preview_recorded(&self) -> bool {
        self.roll_rec.take.is_some() || self.sess.live.as_ref().is_some_and(|l| l.recording())
    }

    /// Ends a preview's notes.
    pub(super) fn chord_preview_stop(&mut self) {
        if let Some(s) = self.chords.panel.sound.take() {
            for p in s.pitches {
                self.audition.release(s.channel, p);
            }
        }
    }

    /// After every message: what sounds ends when playing starts under it, recording starts, the
    /// project or the preview instrument changes; "play on hover" sounds a chord rested on; a pulse runs out; a press
    /// is forgotten once the panel closes.
    pub(super) fn chord_panel_follow(&mut self, now: Instant) {
        if let Some(s) = &self.chords.panel.sound {
            let ended = now >= s.until;
            let started = self.player.is_playing() && !s.rolling;
            let moved = started || s.project != self.projects.meta.id || self.preview_track() != Some(s.track);
            let moved = moved || self.preview_recorded();
            if moved || ended {
                self.chord_preview_stop();
            }
        }
        if !self.chords.open {
            let p = &mut self.chords.panel;
            p.hover = None;
            p.dwell = None;
            p.drop_at = None;
            // (A block chord's chord, pressed in its popup, may be dragged to the lane.)
            if p.press.is_some() && !p.dragging && !matches!(p.press, Some(Source::Block(_))) {
                p.press = None;
            }
        }
        if self.chords.panel.pulse.is_some_and(|(_, at)| now.duration_since(at) >= PULSE) {
            self.chords.panel.pulse = None;
        }
        let due = self.chords.panel.dwell.filter(|at| now.duration_since(*at) >= DWELL);
        if due.is_some() {
            self.chords.panel.dwell = None;
            if self.chords.panel.hover_play
                && self.chords.open
                && self.chords.panel.press.is_none()
                && let Some(a) = self.chords.panel.hover.clone()
            {
                self.chord_preview(&a);
            }
        }
    }

    /// Whether the panel needs the busy tick: a dwell waiting, a pulse, a preview sounding.
    pub(super) fn chord_panel_live(&self) -> bool {
        let p = &self.chords.panel;
        (p.dwell.is_some() && p.hover_play) || p.pulse.is_some() || p.sound.is_some()
    }

    // ---- the view ----------------------------------------------------------------------------

    fn panel_degrees(&self) -> usize {
        self.chord_scale().map_or(7, |s| s.len())
    }

    /// The options' groups' widths (see [`flow`]), in the order [`Self::option_groups`] makes
    /// them, their labels padded `pad`.
    fn option_widths(&self, pad: f32) -> Vec<f32> {
        let field = &self.projects.meta.chords;
        let tones = self.chosen_tones();
        let mut widths = vec![group_w("inversion", &INVERSIONS[..tones.min(INVERSIONS.len())], pad), group_w("voicing", &["shell", "full"], pad), est("held notes") + 18.0, est("play on hover") + 18.0];
        if SHOW_MODE {
            let borrow = field.borrow.clone().unwrap_or_else(|| "own scale".into());
            widths.push(est("mode") + 6.0 + est(&borrow) + 30.0 + if field.borrow.is_some() { 46.0 } else { 0.0 });
        }
        widths
    }

    /// The left side's height: the matrix, the options' lines and their note (beside the
    /// transition block's caption when that runs across the panel).
    fn left_h(&self, l: &Layout, t: &Trans) -> f32 {
        let rows = self.chord_scale().map_or(0, |s| s.matrix(self.chord_set().voicing).len()) + self.off_rows().len();
        let grid = rows as f32 * l.row - (l.row - l.block.1) + DIVIDER_H;
        grid + 6.0 + flow(&self.option_widths(option_pad(l)), l.options).len() as f32 * t.line + if t.strip { 0.0 } else { NOTE_H }
    }

    /// The panel's measures at `compact` (none without a scale).
    fn panel_geo_at(&self, compact: bool) -> Geo {
        let grid_w = self.chord_room();
        let mut l = layout(grid_w, &self.lane_fit(), self.panel_degrees(), compact);
        let inner = (l.right - 2.0 * SIDE_PAD).max(0.0);
        let n = self.projects.meta.scratchpad.len();
        let trans = Trans::of(inner, grid_w, compact);
        if compact && trans.strip {
            l.row = STRIP_ROW;
        }
        let lines = n.max(1).div_ceil(pad_rows(if trans.strip { trans.w } else { inner }, n).0) as f32;
        let scratch_h = PAD_HEAD_H + lines * (PAD_BLOCK_H + 2.0) + 2.0 + PAD_GAP;
        let comp_w = inner.min(sheet::MOST_W);
        let info = self.panel_info();
        // The info has the right side but for the scratchpad and the block at its foot; as
        // strips those are over and under both sides.
        let others = scratch_h + trans.h;
        // (Beside the matrix its padding above is less: see `RIGHT_TOP`.)
        let (beside, across) = if trans.strip { (TABS_H, others) } else { (others + TABS_H + RIGHT_TOP - PAD, 0.0) };
        // The left side sets the panel's height: the info is drawn as tall as that leaves it.
        let left_h = self.left_h(&l, &trans);
        let comp_h = info.height(comp_w, compact, left_h - beside);
        let body_h = left_h.max(comp_h + beside);
        let content_h = body_h + across;
        let comp = iced::Size::new(comp_w, comp_h);
        Geo { l, content_h, scratch_h, comp, room: iced::Size::new(inner, body_h - beside), trans }
    }

    /// The panel's measures as laid out now: compact when the canvas would keep less than
    /// [`CANVAS_KEEP`] under it at full size.
    pub(super) fn panel_geo(&self) -> Geo {
        let mut g = self.panel_geo_as();
        if !self.chords.panel.parts_tab {
            return g;
        }
        // The parts and structures take what they need, as far as the canvas keeps its least
        // (what is under it may be scrolled to).
        let editors = self.editors_h.get();
        let spare = if editors > 0.0 { self.chord_panel_room(editors) - CANVAS_KEEP - DRUMS_LEAST - g.panel_h() } else { f32::MAX };
        let more = (self.parts_h(g.room.width) - g.room.height).min(spare).max(0.0);
        g.content_h += more;
        g.room.height += more;
        g
    }

    /// The room for the panel and the canvas under it in the editors' height.
    fn chord_panel_room(&self, editors: f32) -> f32 {
        editors - super::chords::ROW_H - self.events_slot_h() - self.key_panel_h() - BELOW
    }

    /// The measures as the matrix and the info make them.
    fn panel_geo_as(&self) -> Geo {
        let full = self.panel_geo_at(false);
        let editors = self.editors_h.get();
        if editors <= 0.0 {
            return full;
        }
        let room = self.chord_panel_room(editors);
        if room - DRUMS_LEAST - full.panel_h() >= CANVAS_KEEP {
            return full;
        }
        // Left with less than the drums take folded, it fills the room rather than showing a
        // sliver of them.
        let mut g = self.panel_geo_at(true);
        let left = room - g.panel_h();
        if left > 0.0 && left < DRUMS_LEAST {
            g.content_h += left;
            g.room.height += left;
        }
        g
    }

    /// The panel's height with the options' lines at its width (none while closed).
    pub(super) fn chord_panel_h(&self) -> f32 {
        if !self.chords.open || self.chord_scale().is_none() {
            return 0.0;
        }
        self.panel_geo().panel_h() + BELOW
    }

    /// The panel, as wide as the canvas's grid; while closed an empty slot (the column keeps its
    /// shape).
    pub(super) fn chord_panel(&self) -> Element<'_, Message> {
        if !self.chords.open {
            return space().height(0).into();
        }
        let Some(scale) = self.chord_scale() else { return space().height(0).into() };
        let g = self.panel_geo();
        let l = g.l;
        let grid = self.matrix_grid(&scale, &l);
        let options = container(self.panel_options(&l, &g.trans)).padding(Padding { left: OPT_INSET, ..Padding::ZERO });
        let left = column![grid, space().height(6), options].width(l.left);
        let (x, y) = info_place(g.room, g.comp);
        let info: Element<'_, Message> = if self.chords.panel.parts_tab {
            self.panel_parts(g.room)
        } else {
            let info = container(self.chord_info(self.panel_info(), g.comp, l.compact));
            info.padding(Padding { left: x, top: y, ..Padding::ZERO }).width(g.room.width).height(g.room.height).into()
        };
        let info = column![self.panel_tabs(g.room.width), info];
        let strip = g.trans.strip;
        let scratch: Element<'_, Message> = container(self.scratchpad_view(if strip { g.trans.w } else { g.room.width })).height(g.scratch_h).into();
        // The scratchpad and the transition block, over and under the info or across the panel
        // over and under both sides (the other place an empty slot).
        let block = self.transition(&g.trans);
        let none = || -> Element<'_, Message> { space().height(0).into() };
        let (head, foot, over, under) = if strip { (none(), none(), scratch, block) } else { (scratch, block, none(), none()) };
        let pad = g.pad();
        let side_pad = if strip { 0.0 } else { pad };
        let left = left.padding(Padding { top: side_pad, ..Padding::ZERO });
        // The transition block's inset reaches into the side's padding, on three sides.
        let bleed = if strip { 0.0 } else { TRANS_INSET };
        let upper = column![head, info].padding([0.0, SIDE_PAD]);
        let foot = container(foot).padding(Padding { left: SIDE_PAD - bleed, ..Padding::ZERO });
        let right = column![upper, foot].padding(Padding { top: if strip { 0.0 } else { RIGHT_TOP }, bottom: (side_pad - bleed).max(0.0), ..Padding::ZERO });
        let right = container(right).width(l.right).height(Length::Fill).style(move |t| {
            let mut s = theme::secondary_side(t);
            if strip {
                s.border.radius = 0.0.into();
            }
            s
        });
        let edge = if strip { pad } else { 0.0 };
        let over = container(over).width(OPT_INSET + g.trans.w).padding(Padding { left: OPT_INSET, top: edge, ..Padding::ZERO });
        let under = container(under).padding(Padding { left: OPT_INSET, bottom: edge, ..Padding::ZERO });
        let body = column![over, row![left, right].height(Length::Fill), under];
        let msg = |m: PanelMsg| Message::Chords(ChordMsg::Panel(m));
        let body = mouse_area(body).on_move(move |p| msg(PanelMsg::Move(p)));
        // The chord dragged, under the pointer (an empty pin when there is none).
        let ghost: Element<'_, Message> = match (&self.chords.panel.press, self.chords.panel.dragging, self.chords.panel.at) {
            // Over the canvas the canvas shows it (as the notes it would drop).
            (Some(src), true, Some(at)) if self.chords.panel.canvas_at.is_none() => {
                let a = self.dragged_chord(src);
                let e: Element<'_, Message> = match a {
                    Some(a) => self.abs_block(&a, &scale, (PAD_W, PAD_BLOCK_H), true, 1.0, true),
                    None => space().into(),
                };
                iced::widget::pin(e).x(at.x - PAD_W / 2.0).y(at.y - PAD_BLOCK_H / 2.0).into()
            }
            _ => self.panel_ghost(),
        };
        let inner = stack![body, ghost].width(Length::Fill).height(Length::Fill);
        let panel = container(inner)
            .padding(Padding { top: EDGE, bottom: EDGE, left: 0.0, right: EDGE })
            .width(self.chord_room())
            .height(g.panel_h())
            .style(theme::panel);
        container(panel).padding(Padding { bottom: BELOW, ..Padding::ZERO }).into()
    }

    /// The tabs over the right side's middle, `w` wide: the chord's info, the parts and
    /// structures; each word in its own room, the lines crossing between them.
    fn panel_tabs(&self, w: f32) -> Element<'_, Message> {
        let rest = if self.chords.panel.parts_tab { Rest::Right } else { Rest::Left };
        let (left, right) = if w < TABS_WIDE { ("info", "parts") } else { ("chord info", "parts & structures") };
        let share = if w < TABS_WIDE { 0.5 } else { 0.4 };
        let msg = |r: Rest| Message::Chords(ChordMsg::Panel(PanelMsg::PartsTab(r == Rest::Right)));
        let cross = (w * share).round();
        let tabs = section_tabs::split(Tabs { left, right, rest, both: false, mark: None }, cross, w, msg);
        container(tabs).width(w).height(TABS_H).into()
    }

    /// A block for absolute chord `a`: its numeral in the key over its name where there is
    /// room (the symbol alone outside the key), washed in its root's colour.
    pub(super) fn abs_block(&self, a: &Abs, scale: &chords::Scale, size: (f32, f32), on: bool, glow: f32, hot: bool) -> Element<'_, Message> {
        let tint = self.chord_tint(a.root);
        let inks = if self.look.prefs.note_colours.by_note() {
            a.tones(self.chord_set().voicing).iter().map(|pc| root_ink(*pc)).collect()
        } else {
            Vec::new()
        };
        let (root, mode) = self.panel_key();
        plain_block(abs_label(a, a.name_in(root, &mode), scale, size.0, tint), on, glow, tint, inks, size, hot)
    }

    /// A matrix cell's block, here and in the chord sheet (see `super_view`): its `name` (none:
    /// its notes) over the colours of `root` and `tones` (the root first); `near` below 1: a chord
    /// from outside the scale, its colours held back unless it is lit (`on`, at `glow`) or `hot`.
    /// Its words are the block's own: dim, white only lit or under the pointer. `bright`: filled
    /// with its colours instead, its name without the root (see `bright_block`; `tones` are all of
    /// its notes then).
    pub(super) fn matrix_block(&self, name: Option<&str>, root: u8, tones: &[u8], CellLook { near, bright, round }: CellLook, (on, glow, hot): (bool, f32, bool), size: (f32, f32)) -> Element<'static, Message> {
        if let Some(look) = bright {
            let by_note = self.look.prefs.note_colours.by_note();
            let notes: Vec<_> = tones.iter().filter(|_| by_note).map(|pc| root_ink(*pc)).collect();
            let system = self.look.prefs.note_colours.system;
            let mix: Vec<_> = tones.iter().filter(|_| by_note).map(|pc| root_ink(system.mix_pc(root, *pc))).collect();
            let near = if on || hot { 1.0 } else { look.kept(near) };
            let colours = Colours::new(&notes, &mix, theme::accent(), bright_block::complexity(root, tones), near, theme::panel_ground(), &look);
            // (The root is in its own block already.)
            let rest = name.map(|n| bright_block::rest_name(n, root));
            let label = bright_words(rest, tones.get(1..).unwrap_or_default(), bright_block::name_w(size, &look), look.font, theme::weighted(look.name_weight));
            return bright_block::bright_block(bright_block::root_name(name, root), label, tones, &colours, (on, glow, hot), size, &look);
        }
        let label = chord_words(name, tones, size.0);
        let quiet = |c: iced::Color| if on || hot || near >= 1.0 { c } else { theme::fade(c, near) };
        let inks = if self.look.prefs.note_colours.by_note() { tones.iter().map(|pc| quiet(root_ink(*pc))).collect() } else { Vec::new() };
        let tint = Some(quiet(self.chord_tint(root).unwrap_or_else(theme::accent)));
        let glow = if on { glow } else { 1.0 };
        block_frame(block_body(label, on, glow, tint, inks), (on, glow, hot), tint, size, round)
    }

    /// The matrix: a row per kind, its label in the column under the lane's "off", then a block
    /// per degree, each column under the lane's chord of that place (the lane's pitch and
    /// block width; its block height unless compact).
    fn matrix_grid(&self, scale: &chords::Scale, l: &Layout) -> Element<'_, Message> {
        let (bw, bh) = l.block;
        let field = &self.projects.meta.chords;
        let sounding = self.sounding_pick();
        let glow = if self.chords_pending() { self.pending_pulse() } else { 1.0 };
        let msg = |m: PanelMsg| Message::Chords(ChordMsg::Panel(m));
        let mut grid = Column::new().spacing(l.row - bh);
        for r in scale.matrix(self.chord_set().voicing) {
            let mut line = Row::new().spacing(l.gap).align_y(Alignment::Center).height(bh);
            let (words, size) = row_label(r.kind, &r.label, bw);
            let words = text(words).type_size(size).color(theme::text_faint()).wrapping(text::Wrapping::None);
            line = line.push(container(words).width(bw).center_x(bw).center_y(bh).padding(Padding { bottom: super::chords::BLOCK_FOOT, ..Padding::ZERO }).clip(true));
            for (d, c) in r.cells.iter().enumerate() {
                let Some(c) = c else {
                    line = line.push(space().width(bw));
                    continue;
                };
                let p = Pick { degree: d, kind: r.kind, mode: field.borrow.clone(), abs: None };
                let on = sounding == Some(&p);
                let a = Abs::of(c);
                let hot = self.chords.panel.hover.as_ref() == Some(&a);
                let b = self.matrix_block(c.name.as_deref(), scale.pc(d as i64), &c.tones, CellLook::default(), (on, glow, hot), (bw, bh));
                let src = Source::Cell(d, r.kind);
                let b = mouse_area(b)
                    .on_press(msg(PanelMsg::Press(src.clone())))
                    .on_release(msg(PanelMsg::Click(src)))
                    .on_enter(msg(PanelMsg::Hover(a.clone())))
                    .on_exit(msg(PanelMsg::HoverOut(a)))
                    .interaction(iced::mouse::Interaction::Pointer);
                line = line.push(b);
            }
            grid = grid.push(line);
        }
        // The off-scale rows apart, under a hairline: quieter blocks, their colours held back.
        let (root, mode) = self.panel_key();
        let rule = container(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line_strong()))).width(l.matrix_w).center_y(DIVIDER_H);
        let mut off = Column::new().spacing(l.row - bh);
        for (r, cells) in self.off_rows() {
            let (words, size) = off_label(r, bw);
            let words = text(words).type_size(size).color(theme::text_faint()).wrapping(text::Wrapping::None);
            let words = container(words).width(bw).center_x(bw).center_y(bh).padding(Padding { bottom: super::chords::BLOCK_FOOT, ..Padding::ZERO }).clip(true);
            let mut line = Row::new().spacing(l.gap).align_y(Alignment::Center).height(bh).push(words);
            for a in cells {
                let on = sounding.and_then(|p| p.abs.as_ref()).is_some_and(|b| b.same(&a));
                let hot = self.chords.panel.hover.as_ref() == Some(&a);
                let name = a.name().map(|_| a.name_in(root, &mode));
                let b = self.matrix_block(name.as_deref(), a.root, &a.full(), CellLook { near: OFF_NEAR, ..CellLook::default() }, (on, glow, hot), (bw, bh));
                let src = Source::Chord(a.clone());
                line = line.push(
                    mouse_area(b)
                        .on_press(msg(PanelMsg::Press(src.clone())))
                        .on_release(msg(PanelMsg::Click(src)))
                        .on_enter(msg(PanelMsg::Hover(a.clone())))
                        .on_exit(msg(PanelMsg::HoverOut(a)))
                        .interaction(iced::mouse::Interaction::Pointer),
                );
            }
            off = off.push(line);
        }
        // (The column's own gap above the hairline and half of it under: in all a row's gap and
        // the divider.)
        column![grid, space().height((l.row - bh) / 2.0), rule, space().height((l.row - bh) / 2.0), off].into()
    }

    /// The scratchpad: its header (and the panel's close button), then its chords in a row,
    /// narrowed to fit, a line where a dragged chord would land; empty, a hint.
    fn scratchpad_view(&self, w: f32) -> Element<'_, Message> {
        let msg = |m: PanelMsg| Message::Chords(ChordMsg::Panel(m));
        let pad = &self.projects.meta.scratchpad;
        let count = if pad.is_empty() { String::new() } else { format!("{}", pad.len()) };
        let head =
            row![caption("scratchpad"), text(count).type_size(theme::CAPTION).color(theme::text_faint()), space().width(Length::Fill), close_button()]
                .spacing(6)
                .align_y(Alignment::Center)
                .height(PAD_HEAD_H);
        let Some(scale) = self.chord_scale() else { return head.into() };
        let n = pad.len();
        let slot = PAD_SLOT;
        let (per, bw) = pad_rows(w, n);
        let dragging = self.chords.panel.dragging || self.panel_chord_dragged();
        let drop_at = self.chords.panel.drop_at.filter(|_| dragging);
        let chosen = self.sounding_pick().and_then(|p| p.abs.clone());
        let glow = if self.chords_pending() { self.pending_pulse() } else { 1.0 };
        let pulse = self.chords.panel.pulse.map(|(i, at)| (i, at.elapsed().as_secs_f32() / PULSE.as_secs_f32()));
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        let mut blocks = Row::new().spacing(1).align_y(Alignment::Center).height(PAD_BLOCK_H);
        for (i, a) in pad.iter().enumerate() {
            if i > 0 && i % per == 0 {
                rows.push(std::mem::replace(&mut blocks, Row::new().spacing(1).align_y(Alignment::Center).height(PAD_BLOCK_H)).into());
            }
            blocks = blocks.push(drop_line(drop_at == Some(i), slot));
            let on = chosen.as_ref() == Some(a);
            let hot = self.chords.panel.hover.as_ref() == Some(a);
            // A chord dragged in again: a pulse of light, fading out.
            let (lit, g) = match pulse {
                Some((j, t)) if j == i => (true, 0.4 + 0.6 * (1.0 - t).max(0.0) * (t * std::f32::consts::TAU * 1.5).cos().abs()),
                _ => (on, if on { glow } else { 1.0 }),
            };
            let b = self.abs_block(a, &scale, (bw, PAD_BLOCK_H), lit, g, hot);
            let src = Source::Scratch(i);
            let b = mouse_area(b)
                .on_press(msg(PanelMsg::Press(src.clone())))
                .on_release(msg(PanelMsg::Click(src)))
                .on_right_press(msg(PanelMsg::Menu(i)))
                .on_enter(msg(PanelMsg::Hover(a.clone())))
                .on_exit(msg(PanelMsg::HoverOut(a.clone())))
                .on_move(move |p| msg(PanelMsg::Over(Some(insertion(i, p.x, bw)))))
                .interaction(iced::mouse::Interaction::Pointer);
            blocks = blocks.push(self.scratch_menu(i, b.into()));
        }
        blocks = blocks.push(drop_line(drop_at == Some(n), slot));
        rows.push(blocks.into());
        let lines = rows.len() as f32;
        let blocks = Column::with_children(rows).spacing(2);
        let words = match (dragging, w < 260.0) {
            (true, _) => "drop it here",
            (false, true) => "drag chords here",
            (false, false) => "drag chords here from the matrix",
        };
        let hint = text(if n == 0 { words } else { "" }).type_size(theme::CAPTION).color(if dragging { theme::text_dim() } else { theme::text_faint() });
        let tray = row![blocks, hint].spacing(6).align_y(Alignment::Center);
        let over = dragging && drop_at.is_some();
        let tray_h = lines * (PAD_BLOCK_H + 2.0) + 2.0;
        let tray = container(tray).padding([0, 2]).width(Length::Fill).height(tray_h).center_y(tray_h).style(move |_| container::Style {
            background: Some(theme::panel_fill().into()),
            border: iced::Border {
                color: if over { theme::fade(theme::accent(), 0.7) } else { theme::line() },
                width: 1.0,
                radius: theme::RADIUS_SM.into(),
            },
            ..container::Style::default()
        });
        let tray = mouse_area(tray).on_enter(msg(PanelMsg::Over(Some(n)))).on_exit(msg(PanelMsg::Over(None)));
        column![head, tray, space().height(5)].into()
    }

    /// A scratchpad chord with its right-click menu.
    fn scratch_menu<'a>(&'a self, i: usize, b: Element<'a, Message>) -> Element<'a, Message> {
        let msg = |m: PanelMsg| Message::Chords(ChordMsg::Panel(m));
        let n = self.projects.meta.scratchpad.len();
        let open = self.view.popup == Some(Popup::ScratchMenu(i));
        let menu = open.then(|| {
            let mut items = vec![menu::item("play", msg(PanelMsg::Play(i)), false)];
            if i > 0 {
                items.push(menu::item("move left", msg(PanelMsg::Shift(i, -1)), false));
            }
            if i + 1 < n {
                items.push(menu::item("move right", msg(PanelMsg::Shift(i, 1)), false));
            }
            items.push(menu::item("remove", msg(PanelMsg::Remove(i)), false));
            self.with_todo(menu::list(items, None, 150.0, 120.0))
        });
        anchored(b, menu, Align::Start, Message::Dismiss).into()
    }

    /// The info: the drawing, and over its staff the chord's name and numeral with its notes in
    /// their colours under them (side by side where the drawing is stacked); one composition.
    /// Here and in the chord sheet's side panel (see `super_panel`).
    pub(super) fn chord_info<'a>(&'a self, info: Info, size: iced::Size, compact: bool) -> Element<'a, Message> {
        let notes = info.notes();
        let Info { chord: a, key: (key_root, key_mode), scale, voicing, what } = info;
        let symbol = a.as_ref().map_or_else(String::new, |a| a.name_in(key_root, &key_mode));
        let numeral = a.as_ref().zip(scale.as_ref()).and_then(|(a, s)| a.numeral(s)).unwrap_or_default();
        // Always seven slots for the notes' names (the widgets keep their shape on hover); an
        // empty one takes no room.
        let mut names = Row::new();
        for k in 0..7 {
            let (s, c) = notes.get(k).map_or((String::new(), theme::text_faint()), |n| (n.name(), crate::ui::note_colour::of(i32::from(n.midi))));
            let gap = if s.is_empty() || k == 0 { 0.0 } else { 6.0 };
            names = names.push(container(text(s).type_size(theme::CAPTION).color(c).wrapping(text::Wrapping::None)).padding(Padding { left: gap, ..Padding::ZERO }));
        }
        let line = |r: Row<'a, Message>| r.align_y(Alignment::Center);
        let name = line(row![
            text(symbol).type_size(theme::TEXT_MD).font(theme::light()).color(theme::text()).wrapping(text::Wrapping::None),
            text(numeral).type_size(theme::TEXT_SM).color(theme::text_dim()).wrapping(text::Wrapping::None),
            text(what).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None),
        ])
        .spacing(8)
        .height(sheet::NAME_H);
        let names = names.align_y(Alignment::Center).height(sheet::NOTES_H);
        let inst = self.view.tab_inst;
        let diagram = a.as_ref().and_then(|a| fretboard::diagram(inst, &a.tones(voicing)));
        let s = ChordSheet { notes, root: a.as_ref().map_or(key_root, |a| a.root), inst, diagram, compact };
        let title = container(column![name, names]).width(sheet::boxes(size.width, compact, s.span(), size.height).staff.width).clip(true);
        let drawing = sheet::view(s, size).map(|SheetInput::Tab(t)| Message::Chords(ChordMsg::Panel(PanelMsg::Tab(t))));
        stack![drawing, title].width(size.width).height(size.height).into()
    }

    /// The transition block (see [`Trans`]): its caption, then its groups' lines.
    pub(super) fn transition(&self, t: &Trans) -> Element<'_, Message> {
        let groups = self.transition_groups([line_pad(t.line), t.pad], t.slider);
        let note = quiet(if t.strip { self.options_note() } else { "" });
        let word = text("transition").type_size(theme::TEXT_SM).font(theme::heading()).color(theme::text_dim());
        let everywhere = self.projects.meta.chords.everywhere;
        let all = controls::toggle_low("apply globally", everywhere, Some(Message::Chords(ChordMsg::Everywhere)));
        let all = crate::ui::audio_header::tip(all, "these settings hold for every chord, also where one in a part has its own; those are kept, and count again once this is off");
        let words = row![word, self.picked_words(), note].spacing(GROUP_GAP).align_y(Alignment::Center);
        let head = row![container(words).width(Length::Fill).clip(true), all].align_y(Alignment::Center).height(t.head);
        // At the right side's foot it is inset on the matrix's ground; across the panel it is on
        // that ground already.
        let (pad, ground) = if t.strip { (0.0, false) } else { (TRANS_INSET, true) };
        let body = container(column![head, option_lines(groups, &t.lines, t.line)]).padding(pad).width(t.w + 2.0 * pad);
        let body = body.style(move |t| if ground { theme::matrix_inset(t) } else { container::Style::default() });
        column![space().height(t.gap), body].into()
    }

    /// The options: groups of one of a few and toggles, flowed into lines (see [`flow`]); a
    /// line of quiet notes under them (empty when there is nothing to say).
    fn panel_options(&self, l: &Layout, t: &Trans) -> Element<'_, Message> {
        let pad = option_pad(l);
        let lines = flow(&self.option_widths(pad), l.options);
        let col = option_lines(self.option_groups([line_pad(t.line), pad], self.chosen_tones(), true), &lines, t.line);
        let (note, h) = if t.strip { ("", 0.0) } else { (self.options_note(), NOTE_H) };
        col.push(container(quiet(note)).height(h).clip(true)).into()
    }

    fn options_note(&self) -> &'static str {
        let field = self.shown_set();
        let (root, mode, _) = self.heard_key(self.studio.synth);
        let chosen = self.sounding_pick().and_then(|p| chords::realise(p, root, &mode, field.voicing));
        if field.rule != Rule::Shift && chosen.as_ref().is_some_and(|(s, c)| s.covered_by(c)) {
            "every scale note is a chord tone: snap changes nothing"
        } else if field.lead != LeadIn::Off && field.timing == Timing::Now {
            "timing now: a change comes in at once, no lead-in (parts still have one)"
        } else {
            ""
        }
    }

    /// The chosen chord's tones as voiced (none chosen: a triad's): the inversions there are.
    pub(super) fn chosen_tones(&self) -> usize {
        self.chosen_abs().map_or(3, |a| a.tones(self.chord_set().voicing).len()).max(1)
    }

    /// How the chords are built (`tones`: the inversions offered), and play on hover: under the
    /// matrix, and in the chord sheet's title.
    /// `named`: the first two with their names before them (else only in their tips).
    pub(super) fn option_groups(&self, pad: [f32; 2], tones: usize, named: bool) -> Vec<Element<'_, Message>> {
        let field = &self.projects.meta.chords;
        let tones = tones.clamp(1, INVERSIONS.len());
        let name = |c: &'static str, e| if named { captioned(c, e) } else { crate::ui::audio_header::tip(e, c) };
        let inversion = name("inversion", self.chord_choice(ChordParam::Inversion, &INVERSIONS[..tones], field.inversion % tones, pad, ChordMsg::Inversion));
        let voicing = self.chord_choice(ChordParam::Voicing, &["shell", "full"], usize::from(field.voicing == Voicing::Full), pad, |k| {
            ChordMsg::Voicing(if k == 0 { Voicing::Shell } else { Voicing::Full })
        });
        let voicing = name("voicing", voicing);
        let (_, held) = self.lead_groups(pad);
        let hover = controls::toggle("play on hover", self.chords.panel.hover_play, Some(Message::Chords(ChordMsg::Panel(PanelMsg::HoverPlay))));
        let hover = crate::ui::audio_header::tip(hover, "play on hover: a chord sounds when the pointer rests on it, stopped or playing");
        let mut groups = vec![inversion, voicing, held, hover];
        if SHOW_MODE {
            groups.push(self.mode_group());
        }
        groups
    }

    /// The mode the matrix borrows from (see [`SHOW_MODE`]).
    fn mode_group(&self) -> Element<'_, Message> {
        let field = &self.projects.meta.chords;
        let msg = Message::Chords;
        let (_, mode) = self.key_of_active();
        let borrowing = self.view.popup == Some(Popup::ChordMode);
        let borrow_label = field.borrow.clone().unwrap_or_else(|| "own scale".into());
        let borrow = anchored(
            button(controls::with_caret(
                text(borrow_label).type_size(theme::CAPTION).color(if field.borrow.is_some() { theme::text() } else { theme::text_dim() }),
                borrowing,
            ))
            .padding([2, 7])
            .style(theme::trigger(borrowing))
            .on_press(Message::Toggle(Popup::ChordMode)),
            borrowing.then(|| {
                menu::modes_menu(field.borrow.as_deref().unwrap_or(&mode), &self.view.mode_filter, |m| Message::Chords(ChordMsg::Borrow(Some(m))))
            }),
            Align::Start,
            Message::Dismiss,
        );
        let mut borrow_row = row![caption("mode"), borrow].spacing(6).align_y(Alignment::Center);
        if field.borrow.is_some() {
            borrow_row = borrow_row.push(controls::action("own", Some(msg(ChordMsg::Borrow(None)))));
        }
        borrow_row.into()
    }

    /// How a chord comes in, two groups a row: depth, velocity dimming; rule, pin lowest;
    /// timing, lead-in.
    fn transition_groups(&self, pad: [f32; 2], slider: f32) -> Vec<Element<'_, Message>> {
        // (The project's, or those of the chord picked in a part.)
        let field = self.shown_field();
        const RULES: [Rule; 3] = [Rule::Snap, Rule::Shift, Rule::ShiftSnap];
        const TIMINGS: [Timing; 3] = [Timing::Now, Timing::Beat, Timing::Bar];
        let at = RULES.iter().position(|r| *r == field.rule).unwrap_or(0);
        let rule = captioned("rule", self.chord_choice(ChordParam::Rule, &["snap", "shift", "shift + snap strong"], at, pad, |k| ChordMsg::Rule(RULES[k.min(2)])));
        let pin = self.chord_switch(ChordParam::PinLowest, "pin lowest to root", field.pin_lowest, ChordMsg::PinLowest);
        let at = TIMINGS.iter().position(|t| *t == field.timing).unwrap_or(0);
        let timing = captioned("timing", self.chord_choice(ChordParam::Timing, &["now", "next beat", "next bar"], at, pad, |k| ChordMsg::Timing(TIMINGS[k.min(2)])));
        let (lead, _) = self.lead_groups(pad);
        let (depth, dim) = self.depth_groups(slider);
        vec![depth, dim, rule, pin, timing, lead]
    }
}

/// What the info shows (see [`Tangents::chord_info`]): a chord, the key and scale it is read in,
/// its voicing, a word on why it is this one.
pub(super) struct Info {
    pub chord: Option<Abs>,
    pub key: (u8, String),
    pub scale: Option<chords::Scale>,
    pub voicing: Voicing,
    pub what: &'static str,
}

impl Info {
    fn notes(&self) -> Vec<Spelled> {
        self.chord.as_ref().map(|a| spelling::spell_chord(self.key.0, &self.key.1, a, self.voicing)).unwrap_or_default()
    }

    /// How tall it is drawn `w` wide in `most` points of height.
    pub fn height(&self, w: f32, compact: bool, most: f32) -> f32 {
        let notes = self.notes();
        let span = (notes.first().map_or(60, |n| n.midi), notes.last().map_or(67, |n| n.midi));
        sheet::boxes(w, compact, span, most).size.height
    }
}

/// The options' labels' padding for their width.
fn option_pad(l: &Layout) -> f32 {
    if l.compact || l.options < OPTIONS_ROOMY { 5.0 } else { 7.0 }
}

/// The options' labels' padding above and below on lines `h` high.
fn line_pad(h: f32) -> f32 {
    if h < OPTION_H { 1.0 } else { 2.0 }
}

/// A faint line of words.
fn quiet<'a>(words: &'a str) -> Element<'a, Message> {
    text(words).type_size(theme::CAPTION).color(theme::text_faint()).wrapping(text::Wrapping::None).into()
}

/// A group after its caption.
fn captioned<'a>(c: &'static str, e: Element<'a, Message>) -> Element<'a, Message> {
    row![caption(c), e].spacing(6).align_y(Alignment::Center).into()
}

/// The groups on their lines, each `h` high.
fn option_lines<'a>(groups: Vec<Element<'a, Message>>, lines: &[Vec<usize>], h: f32) -> Column<'a, Message> {
    let mut slots: Vec<Option<Element<'_, Message>>> = groups.into_iter().map(Some).collect();
    lines.iter().fold(Column::new(), |col, line| {
        let r = Row::new().spacing(GROUP_GAP).align_y(Alignment::Center).height(h);
        col.push(line.iter().fold(r, |r, i| r.push(slots.get_mut(*i).and_then(Option::take))))
    })
}

// ---- look steps --------------------------------------------------------------------------------

impl Tangents {
    /// `chords:panel[:<step>]...`: the chord panel open in C major, V chosen; then, in order:
    /// `pad=<n>` the scratchpad filled with n chords (I V vi IV ii iii, then sevenths), `hover=<d>,<kind>` the pointer on a matrix cell
    /// (degree from 0, a kind's name: triad, seventh, ninth …), `tab=<instrument>` the diagram's
    /// instrument, `drag=<d>,<kind>` that cell dragged over the scratchpad (landing second),
    /// `pulse=<i>` the scratchpad's ith chord pulsing (dragged in again), `lane` the lane on the
    /// scratchpad, `pick=<i>` its ith chord chosen, `depth=<0..100>` the transposition depth, `dim` its velocity
    /// dimming on, `auto` the depth, rule and timing moved by matrix rows, `key=<root>:<mode>` the key, `closed` the panel folded
    /// again (to see the lane alone), `menu=<i>` a scratchpad chord's menu, `roll` a piano roll
    /// instrument playing chords the roll recognises (its strip's chord blocks).
    pub(super) fn look_chord_panel(&mut self, spec: &str) -> bool {
        let _ = self.dispatch(Message::SetRoot(0));
        let _ = self.dispatch(Message::SetMode("major".into()));
        let mut field = self.projects.meta.chords.clone();
        field.pick = Some(Pick { degree: 4, kind: Kind::Triad, mode: None, abs: None });
        self.projects.set_chords(field);
        self.chords.open = true;
        let kind = |k: &str| Kind::ALL.into_iter().find(|x| format!("{x:?}").eq_ignore_ascii_case(k));
        let cell = |s: &str| -> Option<(usize, Kind)> {
            let (d, k) = s.split_once(',')?;
            Some((d.parse().ok()?, kind(k)?))
        };
        // `<d>,<kind>` or, in an off-scale row, `<d>,<borrowed|leading|opposite>`.
        let source = |a: &Tangents, s: &str| -> Option<Source> {
            let (d, k) = s.split_once(',')?;
            match Off::ALL.into_iter().find(|o| o.label() == k) {
                Some(o) => a.off_rows().into_iter().find(|r| r.0 == o)?.1.get(d.parse::<usize>().ok()?).cloned().map(Source::Chord),
                None => cell(s).map(|(d, k)| Source::Cell(d, k)),
            }
        };
        let mut parts = spec.split(':').filter(|s| !s.is_empty()).peekable();
        while let Some(p) = parts.next() {
            if let Some(n) = p.strip_prefix("pad=") {
                let Ok(n) = n.parse::<usize>() else { return false };
                let order = [
                    (0, Kind::Triad),
                    (4, Kind::Triad),
                    (5, Kind::Triad),
                    (3, Kind::Triad),
                    (1, Kind::Seventh),
                    (2, Kind::Triad),
                    (4, Kind::Seventh),
                    (0, Kind::Sus4),
                    (5, Kind::Ninth),
                ];
                let pad: Vec<Abs> = order.iter().take(n).filter_map(|(d, k)| self.cell_abs(*d, *k)).collect();
                self.projects.set_scratchpad(pad);
            } else if let Some(c) = p.strip_prefix("hover=") {
                let Some(s) = source(self, c) else { return false };
                self.chords.panel.hover = self.dragged_chord(&s);
            } else if let Some(t) = p.strip_prefix("tab=") {
                let Some(t) = TabInstrument::parse(t) else { return false };
                self.view.tab_inst = t;
            } else if let Some(c) = p.strip_prefix("drag=") {
                let Some(s) = source(self, c) else { return false };
                let l = self.panel_geo().l;
                let x = l.left + SIDE_PAD + PAD_W;
                let p = &mut self.chords.panel;
                p.press = Some(s);
                p.dragging = true;
                p.at = Some(Point::new(x, PAD + PAD_HEAD_H + PAD_BLOCK_H * 0.75));
                p.drop_at = Some(1);
            } else if let Some(i) = p.strip_prefix("pulse=") {
                let Ok(i) = i.parse::<usize>() else { return false };
                self.chords.panel.pulse = Some((i, Instant::now() - PULSE / 4));
            } else if let Some(d) = p.strip_prefix("depth=") {
                let Ok(d) = d.parse::<f32>() else { return false };
                let depth = self.projects.meta.chords.depth.at(d);
                self.projects.set_depth(depth);
            } else if p == "dim" {
                let depth = crate::model::depth::Depth { dim: true, ..self.projects.meta.chords.depth };
                self.projects.set_depth(depth);
            } else if p == "lane" {
                self.projects.set_lane_scratch(true);
            } else if p == "parts" {
                self.look_parts();
            } else if p == "keyed" {
                self.look_keyed();
            } else if p == "tied" {
                self.chords.panel.auto_open = Some(1);
            } else if p == "global" {
                let _ = self.update(Message::Chords(ChordMsg::Everywhere));
            } else if let Some(c) = p.strip_prefix("step=") {
                let Some((id, i)) = c.split_once(',').and_then(|(d, i)| Some((d.parse().ok()?, i.parse().ok()?))) else { return false };
                self.pick_chord(&From::Step(id, i));
                let _ = self.update(Message::Chords(ChordMsg::Lead(crate::model::chords::LeadIn::Quarter)));
            } else if let Some(i) = p.strip_prefix("pick=") {
                let Some(a) = i.parse::<usize>().ok().and_then(|i| self.projects.meta.scratchpad.get(i).cloned()) else { return false };
                self.chord_choose_quiet(a);
            } else if let Some(i) = p.strip_prefix("menu=") {
                let Ok(i) = i.parse::<usize>() else { return false };
                self.view.popup = Some(Popup::ScratchMenu(i));
            } else if p == "roll" {
                // A piano roll instrument playing chords the roll recognises: C, Am7, F, G7 half a
                // bar each, then Dm and Esus4 a beat each, quicker C and G a half beat each.
                let _ = self.update(Message::AddRollTrack);
                let Some(r) = self.studio.roll_tracks().last().copied() else { return false };
                let q = self.studio.ticks_per_beat();
                let mut notes = Vec::new();
                let chords: [(i64, i64, &[u8]); 8] = [
                    (0, 2, &[48, 52, 55]),
                    (2, 2, &[57, 60, 64, 67]),
                    (4, 2, &[53, 57, 60]),
                    (6, 2, &[55, 59, 62, 65]),
                    (8, 1, &[50, 53, 57]),
                    (9, 1, &[52, 57, 59]),
                    (10, 1, &[48, 52, 55]),
                    (11, 1, &[55, 59, 62]),
                ];
                for (at, len, pitches) in chords {
                    for p in pitches {
                        notes.push((crate::model::notes::NoteKey { pitch: *p, start: at * q, length: len * q }, 100));
                    }
                }
                let res = self.studio.action("look", |s, k| s.add_hand_notes(k, r.clip, &notes));
                self.report(res);
                self.sync();
                // Off: the roll recognises the chords as written.
                let mut field = self.projects.meta.chords.clone();
                field.pick = None;
                self.projects.set_chords(field);
            } else if p == "auto" {
                // The transition's depth, rule and timing moved by rows, shown playing part way.
                use crate::model::matrix::Source as RowSource;
                self.edit_matrix("look", |m| {
                    for (p, pts) in [(ChordParam::Depth, [(0.0, 0.1), (1.0, 0.9)]), (ChordParam::Rule, [(0.0, 0.5), (1.0, 0.5)]), (ChordParam::Timing, [(0.0, 0.5), (1.0, 0.5)])] {
                        let c = m.add_curve();
                        if let Some(c) = m.curve_mut(c) {
                            c.strokes = crate::model::movement::stroke(&pts).into_iter().collect();
                        }
                        m.add_row(RowSource::Curve { id: c }, vec![super::chord_auto::target(p)]);
                    }
                });
                self.shot_play = Some(self.studio.total_ticks() * 2 / 5);
            } else if p == "closed" {
                self.chords.open = false;
            } else if let Some(r) = p.strip_prefix("key=") {
                let Some(root) = crate::model::scales::NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(r)) else { return false };
                let Some(m) = parts.next().map(|m| m.replace('-', " ")) else { return false };
                let _ = self.dispatch(Message::SetRoot(root as u8));
                let _ = self.dispatch(Message::SetMode(m));
            } else {
                return false;
            }
        }
        self.apply_chords(false);
        true
    }

    /// Chooses absolute chord `a` without a preview (look steps, tests).
    pub(super) fn chord_choose_quiet(&mut self, a: Abs) {
        let mut field = self.projects.meta.chords.clone();
        field.pick = Some(Pick::of_abs(a));
        self.projects.set_chords(field);
        self.apply_chords(false);
    }
}

/// A matrix cell's words `w` wide: the chord's `name` where it fits, else a shorter one; none (no
/// conventional name): its `tones`, run together where they must.
fn chord_words<'a>(name: Option<&str>, tones: &[u8], w: f32) -> Element<'a, Message> {
    let (s, px) = chord_fit(name, tones, w);
    text(s).type_size(px).wrapping(text::Wrapping::None).into()
}

fn chord_fit(name: Option<&str>, tones: &[u8], w: f32) -> (String, f32) {
    let room = w - 3.0;
    let least = theme::CAPTION - 0.5;
    let Some(n) = name else {
        let t: Vec<_> = tones.iter().map(|t| crate::model::scales::NOTE_NAMES[usize::from(*t)].to_lowercase()).collect();
        return cut_fit(&[(t.join(" "), theme::CAPTION), (t.concat(), theme::CAPTION), (t.concat(), SHORT_LEAST)], room, theme::body());
    };
    let short = short_name(n);
    let least_name = short.replace("sus", "s").replace("dim", "°");
    let most = if w < 44.0 { theme::CAPTION } else { theme::TEXT_SM };
    cut_fit(&[(n.to_string(), most), (short.clone(), least), (short.clone(), SHORT_LEAST), (least_name.clone(), SHORT_LEAST), (least_name, 7.5)], room, theme::body())
}

/// The first of `tries` (words and their size) that fits `w` in `font`; none: the last, cut
/// short with "…".
fn cut_fit(tries: &[(String, f32)], w: f32, font: iced::Font) -> (String, f32) {
    let fits = |s: &str, px: f32| theme::text_w_in(s, px, font) <= w;
    if let Some(t) = tries.iter().find(|(s, px)| fits(s, *px)) {
        return t.clone();
    }
    let Some((mut s, px)) = tries.last().cloned() else { return (String::new(), theme::CAPTION) };
    while s.pop().is_some() && !s.is_empty() && !fits(&format!("{s}…"), px) {}
    (if s.is_empty() { s } else { format!("{s}…") }, px)
}

/// The least a short name is set in before it is cut.
const SHORT_LEAST: f32 = 8.5;

/// A bright cell's words, its root left out, for a room `w` wide: `name` (none: `tones`) whole,
/// a little smaller, short ("M7", "s4"), or as much of that as there is room for.
fn bright_fit(name: Option<&str>, tones: &[u8], w: f32, size: f32, font: iced::Font) -> (String, f32) {
    let tone = |t: &u8| crate::model::scales::NOTE_NAMES[usize::from(*t)].to_lowercase();
    let tones: Vec<String> = tones.iter().map(tone).collect();
    let (long, short) = match name {
        Some(n) => (n.to_string(), short_name(n).replace("dim", "°").replace("aug", "+").replace("sus", "s").replace("add9", "(9)")),
        None => (tones.join(" "), tones.concat()),
    };
    let most = if name.is_some() { theme::TEXT_SM } else { theme::CAPTION };
    let least = theme::CAPTION - 0.5;
    let tries = [(long.clone(), most), (long, theme::CAPTION), (short.clone(), theme::CAPTION), (short.clone(), least), (short, SHORT_LEAST)];
    cut_fit(&tries.map(|(s, px)| (s, px * size)), w, font)
}

/// See [`bright_fit`]; `size`: a factor.
fn bright_words<'a>(name: Option<&str>, tones: &[u8], w: f32, size: f32, font: iced::Font) -> Element<'a, Message> {
    let (s, px) = bright_fit(name, tones, w, size, font);
    text(s).type_size(px).font(font).wrapping(text::Wrapping::None).into()
}

/// A matrix row's label in a column `w` wide (under the lane's "off"): its word where it fits
/// (smaller where it only just does), else a short one.
fn row_label(kind: Kind, label: &str, w: f32) -> (String, f32) {
    let n = label.chars().count() as f32;
    if n * 5.4 <= w - 4.0 {
        return (label.to_string(), theme::CAPTION);
    }
    if n * 4.7 <= w - 2.0 {
        return (label.to_string(), 9.0);
    }
    let short = match kind {
        Kind::Triad => "tri",
        Kind::Sus2 => "s2",
        Kind::Sus4 => "s4",
        _ => label,
    };
    (short.to_string(), 9.0)
}

/// An off-scale row's label, as [`row_label`]: whole where it fits, else short.
fn off_label(r: Off, w: f32) -> (&'static str, f32) {
    let l = r.label();
    let n = l.len() as f32;
    if n * 5.4 <= w - 4.0 {
        return (l, theme::CAPTION);
    }
    if n * 4.7 <= w - 2.0 {
        return (l, 9.0);
    }
    let short = match r {
        Off::Borrowed => "borr",
        Off::Leading => "lead",
        Off::Opposite => "opp",
    };
    (short, 9.0)
}

/// A chord's name for a narrow cell: "maj" as "M", "m7b5" as "ø7" (Cmaj13 → CM13, Bm7b5 → Bø7).
pub fn short_name(n: &str) -> String {
    n.replace("m7b5", "ø7").replace("maj", "M")
}

/// The least width of a block for `a`: what [`abs_label`] shows there, with a little padding.
pub(super) fn abs_least(a: &Abs, name: &str, scale: &chords::Scale) -> f32 {
    let numeral = a.numeral(scale);
    let words = numeral.as_deref().unwrap_or(name);
    // (An m or a sharp is wider than the letter counted on.)
    let wide = words.chars().filter(|c| matches!(c, 'm' | '#')).count() as f32;
    est_block(words) + 3.5 * wide + 10.0
}

/// An absolute chord's words in a block `w` wide: the numeral over… beside its name when both
/// fit, else the one that does (the numeral in the key, the symbol outside it).
pub(super) fn abs_label<'a>(a: &Abs, name: String, scale: &chords::Scale, w: f32, tint: Option<iced::Color>) -> Element<'a, Message> {
    let numeral = a.numeral(scale);
    match numeral {
        Some(num) if est_block(&num) + est_block(&name) * 0.85 + 6.0 <= w - 6.0 => row![
            text(num).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None),
            text(name).type_size(9.5).color(tint.unwrap_or_else(theme::text_faint)).wrapping(text::Wrapping::None)
        ]
        .spacing(3)
        .align_y(Alignment::End)
        .into(),
        Some(num) if est_block(&num) <= w - 4.0 => text(num).type_size(theme::TEXT_SM).wrapping(text::Wrapping::None).into(),
        _ => text(name.clone()).type_size(if est_block(&name) <= w - 4.0 { theme::TEXT_SM } else { theme::CAPTION }).wrapping(text::Wrapping::None).into(),
    }
}

/// Where a dragged chord would land: a thin accent line, else nothing (the same widget).
pub(super) fn drop_line<'a>(on: bool, w: f32) -> Element<'a, Message> {
    container(space())
        .width(w)
        .height(PAD_BLOCK_H - 4.0)
        .style(move |_| container::Style {
            background: on.then(|| iced::Background::Color(theme::accent())),
            border: iced::Border { radius: 1.5.into(), ..iced::Border::default() },
            ..container::Style::default()
        })
        .into()
}

fn close_button<'a>() -> Element<'a, Message> {
    let b = crate::ui::menu::icon_button(Icon::Reset, 11.0, Some(Message::Chords(ChordMsg::Panel(PanelMsg::Close))), false);
    tooltip(b, container(text("close  esc").type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover), tooltip::Position::Bottom).gap(4).into()
}

#[cfg(test)]
mod tests;
