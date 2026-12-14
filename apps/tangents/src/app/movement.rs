//! Automation recording, stage 1: one control at a time, by mouse (stage 2 records controllers
//! and many targets at once into the same [`Take`]). See `model::movement` for the take's
//! arithmetic and `model::matrix` for curves and rows.
//!
//! **The menu.** A right click on any automatable control (the synth pane's and the mixer's
//! faders and pans, the effects' sliders and pads, the sends and variance pads, the
//! performance panel's pads and sliders) opens its menu at the pointer; the click does not
//! move the control. Its header names the parameter ("track · thing · parameter") and its value
//! in its units; "modulation" lists the matrix rows on it (an LED bypasses one, × removes it, a
//! line opens a curve's editor here or the matrix window on another source) and a timeline lane
//! on it, or "nothing yet"; then "record movement" and "draw a shape". Which control is which
//! target is the pick mode's [`Tangents::control_targets`]. Right clicks elsewhere keep their
//! meanings: the arrangement's menu (editors and the space around them), a curve's stroke
//! selection in the matrix, a custom colour slot emptied in settings.
//!
//! **Draw a shape**: a floating curve editor beside the control (the matrix's curve editor and
//! tools), its y axis in the parameter's units. The row (a new curve on the target, its whole
//! range) is made by the first stroke, in that stroke's undo step; closed with nothing drawn,
//! nothing is left. On an xy pad both axes are offered at once, stacked and empty (x above,
//! y below): draw on either or both, no question first.
//!
//! **Record movement**: the recording helper above the control (below it near the window's
//! top): wait (first movement, the default; a count-in of 1 or 2 bars; the next bar), length
//! (the arrangement; n bars; until stopped), the click, start. Start plays the arrangement;
//! the control is then moved as usual and its movement recorded (an xy pad: both axes, always);
//! the helper shows it as a running trace. Space (or stop) ends the take, escape calls it off;
//! n bars end it by themselves. While a take runs the rows on the target are bypassed (the
//! hand drives it through a live connection of its own, see `MatrixState::hand`), and lanes are
//! not written. Looping over the arrangement, the last whole pass wins; until stopped over more
//! than one pass, the take plays slower (see `model::movement::fit`), and the helper says so.
//!
//! **After stop** the control goes back to where it was (what the hand did to it is undone),
//! the take becomes a curve on the target (thinned, jumps kept), the rows that were on it are
//! replaced (kept, bypassed) or added to (per axis), all one undo step, and the arrangement
//! plays from where the take began. The helper becomes the curve's editor: its points can be
//! dragged with the select tool, the take thinned again from what was recorded (fine, medium,
//! coarse), drawn over with the other tools; "discard & try again" removes the take (an xy pad:
//! a "discard" per axis) and shows the helper again; "open in matrix" shows the row there;
//! "done" closes it. A row a take made is opened again from the control's menu.
//!
//! **The performance panel's controls** are targets too ([`What::Perf`]): a curve moves the
//! control, the rows it feeds follow (evaluated on the audio thread, curves first, see
//! `soundcraft_mix::modulation`), and the hand on the control wins while it is held. Recording
//! one records its value as moved, its drivers set aside while it is held.
//!
//! **The hand wins** on any control: pressing a control the matrix drives takes its parameter
//! from the rows until it is let go (a live connection of its own at the control's travel); a
//! lane on it is unchanged (the matrix wins over a lane while it drives the parameter).

use super::context::{entry, hairline, short, wrap};
use super::device::DeviceMsg;
use super::hotspots::HotMsg;
use super::mixer::MixMsg;
use super::{Message, Tangents};
use crate::controls::Control;
use crate::model::matrix::{self, Link, Slot, Source, Target, What};
use crate::model::movement::{self as mv, Length, Take, Wait};
use crate::model::shapes::{Pt, Shape};
use crate::state::{CANVAS_TOOLS, CanvasTool};
use crate::ui::device_bar::BarInput;
use crate::ui::icons::{Icon, icon};
use crate::ui::knob::{KnobEvent, KnobInput, Spot};
use crate::ui::matrix::{CurveCanvas, CurveInput, Trace, curve_xy};
use crate::ui::menu;
use crate::ui::perf::SurfaceInput;
use crate::ui::switch::SwitchInput;
use crate::ui::theme::{self, CAPTION, TEXT_SM};
use crate::ui::xy::XyInput;
use iced::widget::{Column, button, column, container, opaque, pin, row, space, text};
use iced::{Alignment, Element, Length as L, Padding, Point, Rectangle, Size, Task};
use soundcraft_engine::model::TrackId;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

const MENU_W: f32 = 260.0;
const PANEL_W: f32 = 330.0;
/// A curve's height in the editor (each, on a pad).
const CURVE_H: f32 = 120.0;
const PAD_CURVE_H: f32 = 84.0;
/// Each of a gamepad layout's curves.
const MANY_CURVE_H: f32 = 44.0;
/// The running trace's points (one a tick).
const TRACE_N: usize = 180;
/// How near (pixels) a press must be to drag a point.
const GRAB: f32 = 7.0;
const NAME_MAX: usize = 34;

#[derive(Default)]
pub struct MoveUi {
    pub menu: Option<Menu>,
    pub panel: Option<Panel>,
    /// A modulated control held (the hand wins): its targets.
    held: Vec<Target>,
}

/// The helper as a gamepad's record button reads it (see `pad_keys`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadRec {
    /// No helper (or a curve being drawn or edited from a menu).
    None,
    /// The helper, not started.
    Setup,
    /// A take armed or recording.
    Taking,
    /// A take's result shown.
    Shown,
}

/// More targets than this (a gamepad layout's): only those that moved are kept, and the
/// helper draws them small.
const FEW: usize = 2;

impl MoveUi {
    /// Whether a take is on its way (armed or recording).
    pub fn taking(&self) -> bool {
        matches!(&self.panel, Some(Panel { stage: Stage::Rec(r), .. }) if r.state != RecState::Setup)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub spot: Spot,
    pub targets: Vec<Target>,
    /// Per axis, all it moves (a bound slider on several selected things: each; see `bind`):
    /// a row made here gets a link on each.
    pub links: Vec<Vec<Target>>,
}

/// One target an axis.
fn single(targets: &[Target]) -> Vec<Vec<Target>> {
    targets.iter().map(|t| vec![t.clone()]).collect()
}

#[derive(Debug)]
pub struct Panel {
    pub spot: Spot,
    /// One target, or an xy pad's two (across, up).
    pub targets: Vec<Target>,
    /// Per axis, all it moves (see [`Menu::links`]).
    pub links: Vec<Vec<Target>>,
    pub stage: Stage,
}

#[derive(Debug)]
pub enum Stage {
    /// Drawing: per axis, the row and curve made by its first stroke.
    Draw(Vec<Option<(u64, u64)>>),
    Rec(Rec),
    Edit(Edit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecState {
    Setup,
    /// The transport runs; the take begins at `Rec::begin` (or the first movement).
    Armed,
    Recording,
}

#[derive(Debug)]
pub struct Rec {
    pub wait: Wait,
    pub length: Length,
    pub bars: u32,
    pub click: bool,
    pub state: RecState,
    pub take: Take,
    /// Where the transport was (timeline samples) and the free clock then.
    clock: (i64, i64),
    /// The timeline sample the take begins at (None: at the first movement).
    begin: Option<i64>,
    /// Where it began (passes; see `model::movement`).
    began: Option<f64>,
    /// Each target's travel when the take was armed (the first movement is a change of it).
    rest: Vec<f32>,
    /// The hand's cells, by target (the performance controls have none: they are held).
    cells: Vec<Option<Arc<AtomicU32>>>,
    /// The undo history's length when armed (what the hand did is undone at the end).
    history: usize,
    trace: Vec<Vec<f32>>,
    pub note: Option<String>,
}

impl Rec {
    fn new() -> Rec {
        Rec {
            wait: Wait::FirstMove,
            length: Length::Arrangement,
            bars: 4,
            click: false,
            state: RecState::Setup,
            take: Take::default(),
            clock: (0, 0),
            begin: None,
            began: None,
            rest: Vec::new(),
            cells: Vec::new(),
            history: 0,
            trace: Vec::new(),
            note: None,
        }
    }

    /// The options again, nothing recorded.
    fn again(&self) -> Rec {
        Rec { wait: self.wait, length: self.length, bars: self.bars, click: self.click, ..Rec::new() }
    }
}

#[derive(Debug)]
pub struct Edit {
    /// Per axis: what the take made (None: nothing, or discarded).
    pub axes: Vec<Option<Made>>,
    /// What was recorded (None: a row opened from the menu, nothing to thin again).
    pub raw: Option<Take>,
    pub length: Length,
    pub detail: usize,
    pub note: Option<String>,
    /// The options to record again with.
    rec: Option<Rec>,
    /// A point held: axis, anchor.
    drag: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub row: u64,
    pub curve: u64,
    /// The rows that were on the target, bypassed by "replace" (enabled again by "add").
    pub replaced: Vec<u64>,
    pub add: bool,
}

#[derive(Debug, Clone)]
pub enum MoveMsg {
    CloseMenu,
    Record,
    Draw,
    /// A line of the menu's modulation list: a curve's editor here, else the matrix window.
    OpenRow(u64),
    ShowRow(u64),
    Wait(Wait),
    Length(Length),
    Bars(i32),
    Click,
    Start,
    Stop,
    Cancel,
    Curve(usize, CurveInput),
    Tool(CanvasTool),
    Detail(usize),
    Add(usize, bool),
    Discard(usize),
    Retry,
    Close,
}

/// A control's input as its first press (what `control_targets` reads), and whether it is a
/// right click (with where).
pub(super) fn as_press(m: &Message) -> Option<(Message, Option<Spot>)> {
    let knob = |i: &KnobInput| match i {
        KnobInput::Context(s) => Some(*s),
        _ => None,
    };
    let xy = |i: &XyInput| match i {
        XyInput::Context(s) => Some(*s),
        _ => None,
    };
    let b = KnobInput::Begin;
    let p = XyInput::Begin(None);
    Some(match m {
        Message::Bound(e) => (Message::Bound(Box::new(e.as_press())), e.spot()),
        Message::Hot(HotMsg::Via(ch, inner)) => {
            let (press, spot) = as_press(inner)?;
            (Message::Hot(HotMsg::Via(*ch, Box::new(press))), spot)
        }
        Message::Knob(KnobEvent { id, input }) => (Message::Knob(KnobEvent { id, input: b }), knob(input)),
        Message::Mix(MixMsg::Volume(ch, i)) => (Message::Mix(MixMsg::Volume(*ch, b)), knob(i)),
        Message::Mix(MixMsg::Pan(ch, i)) => (Message::Mix(MixMsg::Pan(*ch, b)), knob(i)),
        Message::Mix(MixMsg::Param(t, id, i)) => (Message::Mix(MixMsg::Param(*t, id, b)), knob(i)),
        Message::Mix(MixMsg::Sends(ch, i)) => (Message::Mix(MixMsg::Sends(*ch, p)), xy(i)),
        Message::Mix(MixMsg::Brick(slot, i)) => (Message::Mix(MixMsg::Brick(*slot, p)), xy(i)),
        Message::Mix(MixMsg::Dub(ch, slot, i)) => (Message::Mix(MixMsg::Dub(*ch, *slot, p)), xy(i)),
        Message::Mix(MixMsg::Duck(ch, slot, w, i)) => (Message::Mix(MixMsg::Duck(*ch, *slot, *w, p)), xy(i)),
        Message::Mix(MixMsg::Basics(ch, slot, w, i)) => (Message::Mix(MixMsg::Basics(*ch, *slot, *w, p)), xy(i)),
        Message::Mix(MixMsg::Sunnnnnnn(ch, slot, w, i)) => (Message::Mix(MixMsg::Sunnnnnnn(*ch, *slot, *w, p)), xy(i)),
        Message::Mix(MixMsg::BasicsEq(ch, slot, crate::ui::basics::EqInput::Band(n, i))) => {
            (Message::Mix(MixMsg::BasicsEq(*ch, *slot, crate::ui::basics::EqInput::Band(*n, p))), xy(i))
        }
        Message::Mix(MixMsg::Space(ch, slot, i)) => (Message::Mix(MixMsg::Space(*ch, *slot, p)), xy(i)),
        Message::Mix(MixMsg::Tune(slot, w, i)) => (Message::Mix(MixMsg::Tune(*slot, *w, p)), xy(i)),
        Message::Variance(super::variance::VarianceMsg::Pad(t, i)) => (Message::Variance(super::variance::VarianceMsg::Pad(*t, p)), xy(i)),
        Message::SynthPad(w, i) => (Message::SynthPad(*w, p), xy(i)),
        Message::Mix(MixMsg::AuxSolo(i)) => (
            Message::Mix(MixMsg::AuxSolo(SwitchInput::Press)),
            match i {
                SwitchInput::Context(s) => Some(*s),
                _ => None,
            },
        ),
        Message::Device(DeviceMsg::Bar(t, key, i)) => (
            Message::Device(DeviceMsg::Bar(*t, key.clone(), BarInput::Begin(0.0))),
            match i {
                BarInput::Context(s) => Some(*s),
                _ => None,
            },
        ),
        _ => return None,
    })
}

/// Whether `m` is a control's input (what `movement_after` follows).
pub(super) fn is_control(m: &Message) -> bool {
    phase(m).is_some()
}

/// Whether `m` is a control's press, release, or something between (None: not a control's).
fn phase(m: &Message) -> Option<i8> {
    let knob = |i: &KnobInput| match i {
        KnobInput::Begin => Some(-1),
        KnobInput::End => Some(1),
        _ => Some(0),
    };
    let xy = |i: &XyInput| match i {
        XyInput::Begin(_) => Some(-1),
        XyInput::End => Some(1),
        _ => Some(0),
    };
    match m {
        Message::Bound(e) => e.phase(),
        Message::Hot(HotMsg::Via(_, inner)) => phase(inner),
        Message::Knob(KnobEvent { input, .. }) => knob(input),
        Message::Mix(MixMsg::Volume(_, i) | MixMsg::Pan(_, i) | MixMsg::Param(_, _, i)) => knob(i),
        Message::Mix(
            MixMsg::Sends(_, i)
            | MixMsg::Brick(_, i)
            | MixMsg::Tune(_, _, i)
            | MixMsg::Space(_, _, i)
            | MixMsg::Dub(_, _, i)
            | MixMsg::Duck(_, _, _, i)
            | MixMsg::Basics(_, _, _, i)
            | MixMsg::Sunnnnnnn(_, _, _, i)
            | MixMsg::BasicsEq(_, _, crate::ui::basics::EqInput::Band(_, i)),
        ) => xy(i),
        Message::Variance(super::variance::VarianceMsg::Pad(_, i)) => xy(i),
        Message::SynthPad(_, i) => xy(i),
        Message::Mix(MixMsg::AuxSolo(i)) => match i {
            SwitchInput::Press | SwitchInput::Hold(true) => Some(-1),
            SwitchInput::Release | SwitchInput::Hold(false) => Some(1),
            SwitchInput::Context(_) => None,
        },
        Message::Device(DeviceMsg::Bar(_, _, i)) => match i {
            BarInput::Begin(_) => Some(-1),
            BarInput::End => Some(1),
            BarInput::Move(_) => Some(0),
            BarInput::Context(_) => None,
        },
        Message::Perf(super::perf::PerfMsg::Surface(_, i)) => match i {
            SurfaceInput::End => Some(1),
            SurfaceInput::Context(_) => None,
            _ => Some(0),
        },
        _ => None,
    }
}

fn perf_targets(id: u64, pad: bool) -> Vec<Target> {
    let t = |axis| Target { track: 0, what: What::Perf { id, axis } };
    if pad { vec![t(0), t(1)] } else { vec![t(0)] }
}

impl Tangents {
    /// Before a message is handled: a control's right click opens its menu (and is taken), a
    /// modulated control's press puts the hand on it. None: handle it as usual.
    pub(super) fn movement_takes(&mut self, m: &Message) -> Option<Task<Message>> {
        if self.ctx.picking.is_some() {
            return None;
        }
        if let Message::Perf(super::perf::PerfMsg::Surface(id, SurfaceInput::Context(spot))) = m {
            let pad = self.projects.meta.matrix.perf_control(*id).is_some_and(|c| c.kind == matrix::PerfKind::Pad);
            let t = perf_targets(*id, pad);
            self.open_move_menu(*spot, single(&t), t);
            return Some(Task::none());
        }
        let (press, spot) = as_press(m)?;
        if let Some(spot) = spot {
            match self.control_targets(&press) {
                Some(t) if !t.is_empty() => {
                    let links = if let Message::Bound(e) = m { e.axes.clone() } else { single(&t) };
                    self.open_move_menu(spot, links, t);
                }
                _ => self.report(Err("the matrix cannot reach that control".into())),
            }
            return Some(Task::none());
        }
        // The hand on a modulated control (not during a take: the take has it already).
        if !self.movement.taking() && phase(m) == Some(-1) {
            let targets = self.control_targets(&press).unwrap_or_default();
            let driven: Vec<Target> = targets.into_iter().filter(|t| self.rows_on(t).iter().any(|r| r.1)).collect();
            if !driven.is_empty() {
                self.movement.held = driven.clone();
                self.matrix.hand = driven.iter().filter_map(|t| Some((t.clone(), mod_cell(self.target_travel(t)?)))).collect();
                self.apply_matrix();
            }
        }
        None
    }

    /// After a message was handled: the hand's cells follow the controls, a take records them,
    /// a release lets the hand go.
    pub(super) fn movement_after(&mut self, m: &Message) {
        let taking = self.movement.taking();
        if self.matrix.hand.is_empty() && !taking {
            return;
        }
        let hand: Vec<(Target, Arc<AtomicU32>)> = self.matrix.hand.clone();
        for (t, cell) in &hand {
            if let Some(v) = self.target_travel(t) {
                cell.store(v.to_bits(), Ordering::Relaxed);
            }
        }
        if taking {
            self.take_sample();
        } else if phase(m) == Some(1) && !self.movement.held.is_empty() {
            self.movement.held.clear();
            self.matrix.hand.clear();
            self.apply_matrix();
        }
    }

    /// The targets a control's input moves (none: not a control's, or the performance panel's,
    /// whose values the controllers' hub carries). For the session log (see `sessions`).
    pub(super) fn touched_targets(&self, m: &Message) -> Vec<Target> {
        match as_press(m) {
            Some((press, None)) => self.control_targets(&press).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn open_move_menu(&mut self, spot: Spot, links: Vec<Vec<Target>>, targets: Vec<Target>) {
        if self.movement.taking() {
            return;
        }
        self.view.popup = None;
        self.ctx.menu = None;
        self.movement.menu = Some(Menu { spot, targets, links });
    }

    /// Rows on `t`: (id, enabled).
    fn rows_on(&self, t: &Target) -> Vec<(u64, bool)> {
        self.projects.meta.matrix.rows.iter().filter(|r| r.targets.iter().any(|l| l.target == *t)).map(|r| (r.id, r.enabled)).collect()
    }

    /// Where `t` is in its travel (0…1, as the matrix maps it), from its own setting.
    pub(super) fn target_travel(&self, t: &Target) -> Option<f32> {
        if let What::Perf { id, axis } = t.what {
            return Some(self.projects.meta.perf.value(id)[usize::from(axis.min(1))]);
        }
        if let What::Physics { owner, param } = t.what {
            return self.physics_travel(owner, param);
        }
        if let What::ShapeXf { shape, field } = t.what {
            let s = self.canvas.shapes.iter().find(|s| s.id == shape)?;
            return crate::model::shape_xf::shape_value(s, field).map(|v| field.norm(v) as f32);
        }
        if t.what.selector() {
            // The middle of the option's zone: the chord sounding, the part playing.
            let i = match t.what {
                What::Chord if self.projects.meta.lane_scratch => {
                    let pad = &self.projects.meta.scratchpad;
                    self.sounding_pick().and_then(|p| p.abs.as_ref()).and_then(|a| pad.iter().position(|c| c == a)).map_or(0, |i| i + 1)
                }
                What::Chord => self.sounding_pick().map_or(0, |p| p.degree + 1),
                _ => self.part_playing().and_then(|id| self.projects.meta.sections.iter().position(|s| s.id == id)).map_or(0, |i| i + 1),
            };
            return Some(crate::model::matrix::zone_middle(i, self.selector_options(&t.what)));
        }
        let range = self.resolve_target(t).ok()?.range;
        let track = TrackId(t.track);
        let ch = self.channel_of_track(track);
        let v = match &t.what {
            What::Volume => self.studio.volume(ch?),
            What::Pan => self.studio.pan(ch?),
            What::Send { n } => self.studio.send(ch?, usize::from(*n)),
            // A device parameter: its set value, else where it rests.
            What::Param { slot: Slot::Instrument, param } if soundcraft_mix::device_out::DeviceAddr::parse(param).is_some() => self
                .device_value(track, param)
                .or_else(|| self.device_lane_params(track).iter().find(|p| p.id == param.as_str()).map(|p| p.default))?,
            What::Param { slot: Slot::Instrument, param } => self.studio.param_of(track, param)?,
            What::Param { slot: Slot::Insert { slot, plugin }, param } => {
                // Driven by a gamepad layout: where the pad has it.
                if let Some(v) = self.device_travel(ch?, usize::from(*slot), param) {
                    return Some(v);
                }
                let p = super::matrix::find_param(plugin, param)?;
                self.studio.fx_param(ch?, usize::from(*slot), param).unwrap_or(p.default)
            }
            What::Variance { which } => {
                let (predict, intensity) = self.variance_at(track);
                return Some(if *which == 0 { intensity } else { predict });
            }
            What::Velocity { .. } => return Some(1.0),
            What::Perf { .. } | What::Physics { .. } | What::Chord | What::Part | What::ShapeXf { .. } => return None,
            What::AuxSolo => return Some(if self.aux_solo_rest() { 1.0 } else { 0.0 }),
        };
        Some(range.travel(v))
    }

    /// `t` at travel `n`, in its units ("-3.0 db", "c", "2.40 khz", "40%").
    pub(super) fn target_text(&self, t: &Target, n: f32) -> String {
        let pct = || format!("{:.0}%", n * 100.0);
        if t.what.selector() {
            let k = self.selector_options(&t.what);
            return self.selector_word(&t.what, crate::model::matrix::zone(n, k, None));
        }
        let Ok(r) = self.resolve_target(t) else { return pct() };
        let v = r.range.value(n);
        match &t.what {
            What::Volume | What::Send { .. } => crate::model::mix::db_text(v),
            What::Pan => crate::model::mix::pan_text(v),
            What::AuxSolo => if v >= 0.5 { "on" } else { "off" }.to_string(),
            What::Param { slot, param } => {
                let plugin = match slot {
                    Slot::Instrument => {
                        self.studio.engine.session().track(TrackId(t.track)).and_then(|t| t.instrument.as_ref()).map(|i| i.plugin.clone())
                    }
                    Slot::Insert { plugin, .. } => Some(plugin.clone()),
                };
                match plugin.and_then(|p| super::matrix::find_param(&p, param)) {
                    Some(p) => unit_text(p, v),
                    None => format!("{v:.2}"),
                }
            }
            _ => pct(),
        }
    }

    /// The parameter's name as the matrix offers it ("drums · mixer · volume").
    fn target_name(&self, t: &Target) -> String {
        self.target_label(t)
    }

    // ---- messages ---------------------------------------------------------------------------

    pub(super) fn move_msg(&mut self, m: MoveMsg) -> Task<Message> {
        match m {
            MoveMsg::CloseMenu => self.movement.menu = None,
            MoveMsg::Record => {
                let Some(menu) = self.movement.menu.take() else { return Task::none() };
                self.close_move_panel();
                self.movement.panel = Some(Panel { spot: menu.spot, targets: menu.targets, links: menu.links, stage: Stage::Rec(Rec::new()) });
            }
            MoveMsg::Draw => {
                let Some(menu) = self.movement.menu.take() else { return Task::none() };
                self.close_move_panel();
                let n = menu.targets.len();
                if self.mx.tool == CanvasTool::Select {
                    self.mx.tool = CanvasTool::Brush;
                }
                self.movement.panel = Some(Panel { spot: menu.spot, targets: menu.targets, links: menu.links, stage: Stage::Draw(vec![None; n]) });
            }
            MoveMsg::OpenRow(id) => {
                let Some(menu) = self.movement.menu.take() else { return Task::none() };
                let Some(r) = self.projects.meta.matrix.rows.iter().find(|r| r.id == id).cloned() else { return Task::none() };
                let Source::Curve { id: curve } = r.source else { return self.show_row(id) };
                self.close_move_panel();
                let axes: Vec<Option<Made>> = menu
                    .targets
                    .iter()
                    .map(|t| r.targets.iter().any(|l| l.target == *t).then(|| Made { row: id, curve, replaced: Vec::new(), add: true }))
                    .collect();
                let edit = Edit { axes, raw: None, length: Length::Arrangement, detail: 0, note: None, rec: None, drag: None };
                self.movement.panel = Some(Panel { spot: menu.spot, targets: menu.targets, links: menu.links, stage: Stage::Edit(edit) });
            }
            MoveMsg::ShowRow(id) => {
                self.movement.menu = None;
                return self.show_row(id);
            }
            MoveMsg::Wait(w) => self.with_setup(|r| r.wait = w),
            MoveMsg::Length(l) => self.with_setup(|r| r.length = l),
            MoveMsg::Bars(d) => self.with_setup(|r| r.bars = (i64::from(r.bars) + i64::from(d)).clamp(1, 64) as u32),
            MoveMsg::Click => self.with_setup(|r| r.click = !r.click),
            MoveMsg::Start => self.start_movement(),
            MoveMsg::Stop => self.stop_movement(),
            MoveMsg::Cancel => self.cancel_movement(),
            MoveMsg::Curve(axis, input) => self.move_curve(axis, input),
            MoveMsg::Tool(t) => {
                self.mx.tool = t;
                self.mx.curve.placing = None;
            }
            MoveMsg::Detail(d) => self.rethin(d),
            MoveMsg::Add(axis, add) => self.set_add(axis, add),
            MoveMsg::Discard(axis) => self.discard_axis(axis),
            MoveMsg::Retry => self.retry(),
            MoveMsg::Close => self.close_move_panel(),
        }
        Task::none()
    }

    /// What the helper is doing, for a gamepad's record button.
    pub(super) fn pad_rec(&self) -> PadRec {
        match &self.movement.panel {
            Some(Panel { stage: Stage::Rec(r), .. }) if r.state == RecState::Setup => PadRec::Setup,
            Some(Panel { stage: Stage::Rec(_), .. }) => PadRec::Taking,
            Some(Panel { stage: Stage::Edit(e), .. }) if e.raw.is_some() => PadRec::Shown,
            _ => PadRec::None,
        }
    }

    /// The helper on `targets` (a gamepad layout's), opened by the pad: near the window's
    /// top left, over the editors (the panel and its pads stay in view).
    pub(super) fn open_rec_helper(&mut self, targets: Vec<Target>) {
        self.close_move_panel();
        self.movement.menu = None;
        let at = Point::new(PANEL_W / 2.0 + 60.0, theme::TOOLBAR_TOP + theme::TOOLBAR_H + 24.0);
        let spot = Spot { at, bounds: Rectangle::new(at, Size::ZERO) };
        self.movement.panel = Some(Panel { spot, links: single(&targets), targets, stage: Stage::Rec(Rec::new()) });
    }

    /// The helper's start, from the pad.
    pub(super) fn start_pad_take(&mut self) {
        let _ = self.move_msg(MoveMsg::Start);
    }

    fn with_setup(&mut self, f: impl FnOnce(&mut Rec)) {
        if let Some(Panel { stage: Stage::Rec(r), .. }) = &mut self.movement.panel
            && r.state == RecState::Setup
        {
            f(r);
        }
    }

    /// Escape: a take called off, else the menu or the panel closed. Whether it took the key.
    pub(super) fn move_escape(&mut self) -> bool {
        if self.movement.taking() {
            self.cancel_movement();
            return true;
        }
        if self.movement.menu.take().is_some() {
            return true;
        }
        if self.movement.panel.is_some() {
            self.close_move_panel();
            return true;
        }
        false
    }

    /// Space: a take ended (armed: called off). Whether it took the key.
    pub(super) fn move_space(&mut self) -> bool {
        let Some(Panel { stage: Stage::Rec(r), .. }) = &self.movement.panel else { return false };
        match r.state {
            RecState::Setup => false,
            RecState::Armed => {
                self.cancel_movement();
                true
            }
            RecState::Recording => {
                self.stop_movement();
                true
            }
        }
    }

    // ---- recording --------------------------------------------------------------------------

    fn start_movement(&mut self) {
        let Some(panel) = &self.movement.panel else { return };
        let targets = panel.targets.clone();
        let rest: Vec<f32> = targets.iter().map(|t| self.target_travel(t).unwrap_or(0.5)).collect();
        // The hand takes the target from its rows (a performance control: held).
        let cells: Vec<Option<Arc<AtomicU32>>> =
            targets.iter().zip(&rest).map(|(t, v)| (!matches!(t.what, What::Perf { .. })).then(|| mod_cell(*v))).collect();
        self.matrix.hand = targets.iter().zip(&cells).filter_map(|(t, c)| Some((t.clone(), Arc::clone(c.as_ref()?)))).collect();
        self.hold_perf(&targets, true);
        self.apply_matrix();
        let key = self.studio.gesture("automation-take");
        self.studio.engine.hold_merge(Some(&key));
        let history = self.studio.engine.undo_history().len();
        if !self.player.is_playing() && self.rec.fake_clock.is_none() {
            self.toggle_play();
        }
        let pos = self.player.position();
        let (free, _) = self.heard_now();
        let bar = self.studio.samples_at(self.studio.ticks_per_bar()).max(1);
        let Some(Panel { stage: Stage::Rec(r), .. }) = &mut self.movement.panel else { return };
        r.clock = (pos, free);
        r.begin = match r.wait {
            Wait::FirstMove => None,
            Wait::CountIn(n) => Some(pos + i64::from(n) * bar),
            Wait::NextBar => Some(pos.div_euclid(bar) * bar + if pos.rem_euclid(bar) == 0 { 0 } else { bar }),
        };
        r.rest = rest;
        r.cells = cells;
        r.history = history;
        r.state = RecState::Armed;
        r.take = Take::default();
        r.trace = vec![Vec::new(); targets.len()];
        r.note = None;
        let click = r.click;
        if click {
            self.set_click(true);
        }
    }

    /// The take's position now: passes from the start of the pass it was armed in, and the
    /// timeline sample.
    fn take_now(&self, clock: (i64, i64)) -> (f64, i64) {
        let (free, _) = self.heard_now();
        let len = self.studio.loop_range().1.max(1);
        let t = clock.0 + (free - clock.1).max(0);
        let pass = t.div_euclid(len);
        let within = t.rem_euclid(len);
        let ticks = self.studio.total_ticks().max(1);
        (pass as f64 + self.studio.ticks_at(within) as f64 / ticks as f64, t)
    }

    /// One sample of the take (after each of the control's inputs, and each tick).
    fn take_sample(&mut self) {
        let Some(panel) = &self.movement.panel else { return };
        let Stage::Rec(r) = &panel.stage else { return };
        if r.state == RecState::Setup {
            return;
        }
        let targets = panel.targets.clone();
        let values: Vec<f32> = targets.iter().zip(&r.rest).map(|(t, rest)| self.target_travel(t).unwrap_or(*rest)).collect();
        let (now, t) = self.take_now(r.clock);
        let bar = self.studio.samples_at(self.studio.ticks_per_bar()).max(1);
        let Some(Panel { stage: Stage::Rec(r), .. }) = &mut self.movement.panel else { return };
        if r.state == RecState::Armed {
            let moved = values.iter().zip(&r.rest).any(|(v, rest)| (v - rest).abs() > 1e-4);
            let due = r.begin.is_some_and(|b| t >= b);
            if (r.begin.is_none() && moved) || due {
                r.state = RecState::Recording;
                r.began = Some(now);
                // From where it rested, so the first movement starts from there.
                if r.begin.is_none() {
                    for (target, rest) in targets.iter().zip(r.rest.clone()) {
                        r.take.touch(target, now - 1e-6, rest);
                    }
                }
                if let Length::Bars(_) = r.length {
                    r.begin = Some(t);
                }
            }
        }
        for (k, v) in values.iter().enumerate() {
            if let Some(tr) = r.trace.get_mut(k) {
                tr.push(*v);
                if tr.len() > TRACE_N {
                    tr.remove(0);
                }
            }
        }
        if r.state != RecState::Recording {
            return;
        }
        for (target, v) in targets.iter().zip(&values) {
            r.take.touch(target, now, *v);
        }
        let ended = match r.length {
            Length::Bars(_) => r.begin.is_some_and(|b| t >= b + i64::from(r.bars) * bar),
            _ => false,
        };
        if ended {
            self.stop_movement();
        }
    }

    /// Each tick: a sample (holding still is recorded too).
    pub(super) fn move_tick(&mut self) {
        if self.movement.taking() {
            self.take_sample();
        }
        self.follow_rows();
    }

    /// Where the rows move their targets at the playhead now (see `MatrixState::moved`).
    fn follow_rows(&mut self) {
        let mut v = std::mem::take(&mut self.matrix.moved);
        v.clear();
        // Playing (or a screenshot showing it playing, at its playhead).
        if let Some(table) = self.matrix.table.as_ref().filter(|t| !t.is_empty() && self.playing()) {
            let (clock, _) = self.heard_now();
            let pos = self.shot_play.map_or_else(|| self.player.position(), |t| self.studio.samples_at(t));
            let passes = table.passes_at(self.studio.engine.session(), pos, Some(clock));
            table.look(passes, &mut v);
        }
        self.matrix.moved = v;
    }

    /// What control `press` (its press message: see `context::control_targets`) shows on
    /// `axis`: while playing and moved by rows, where they move it (in its units), else
    /// `stored`. The controls follow their modulation this way.
    pub(super) fn moved_or(&self, press: &Message, axis: usize, stored: f32) -> f32 {
        self.moved_by(press, axis).unwrap_or(stored)
    }

    pub(super) fn moved_by(&self, press: &Message, axis: usize) -> Option<f32> {
        if self.matrix.moved.is_empty() && self.matrix.preview.is_empty() {
            return None;
        }
        self.moved_target(&self.control_targets(press)?.into_iter().nth(axis)?)
    }

    /// Where the rows move `t` at the playhead now (in its units), if they do.
    pub(super) fn moved_target(&self, t: &Target) -> Option<f32> {
        // Auto-automate's loop previewed moves its control (see `autoauto`).
        if let Some(n) = self.auto_preview_travel(t) {
            return Some(self.resolve_target(t).ok()?.range.value(n));
        }
        if self.matrix.moved.is_empty() {
            return None;
        }
        let table = self.matrix.table.as_ref()?;
        let m = self.resolve_target(t).ok()?;
        let i = table.targets().iter().position(|x| x.track == m.track && x.param == m.param)?;
        self.matrix.moved.get(i).copied().filter(|v| v.is_finite())
    }

    /// The hand off, the click off, the take's undo step taken back (the controls where they
    /// were): what ending or calling off a take share.
    fn end_take(&mut self) -> Option<(Take, Vec<Target>, Vec<Vec<Target>>, Rec)> {
        let panel = self.movement.panel.take()?;
        let Stage::Rec(r) = panel.stage else {
            self.movement.panel = Some(panel);
            return None;
        };
        self.studio.engine.hold_merge(None);
        self.studio.end_gesture();
        if self.studio.engine.undo_history().len() > r.history {
            // Undone and forgotten: a cancelled (or replaced) take leaves no redo step.
            self.history(false);
            self.studio.engine.drop_redo();
        }
        self.matrix.hand.clear();
        self.hold_perf(&panel.targets, false);
        self.apply_matrix();
        if r.click {
            self.set_click(false);
        }
        let spot = panel.spot;
        let (targets, links) = (panel.targets.clone(), panel.links.clone());
        self.movement.panel = Some(Panel { spot, targets: targets.clone(), links: links.clone(), stage: Stage::Rec(r.again()) });
        Some((r.take.clone(), targets, links, r))
    }

    fn cancel_movement(&mut self) {
        let _ = self.end_take();
    }

    fn stop_movement(&mut self) {
        let Some((take, targets, links, r)) = self.end_take() else { return };
        if take.is_empty() {
            if let Some(Panel { stage: Stage::Rec(again), .. }) = &mut self.movement.panel {
                again.note = Some("nothing moved: nothing kept".into());
            }
            return;
        }
        let begin = r.began.unwrap_or(0.0);
        let (axes, note) = self.keep_movement(&targets, &links, &take, r.length, 0);
        if axes.iter().all(Option::is_none) {
            if let Some(Panel { stage: Stage::Rec(again), .. }) = &mut self.movement.panel {
                again.note = Some(note.unwrap_or_else(|| "nothing moved: nothing kept".into()));
            }
            return;
        }
        let rec = r.again();
        if let Some(p) = &mut self.movement.panel {
            p.stage = Stage::Edit(Edit { axes, raw: Some(take), length: r.length, detail: 0, note, rec: Some(rec), drag: None });
        }
        // Played back from where the take began.
        self.play_from_pass(begin);
    }

    /// The take as curves and rows on `targets`, replacing the rows on them (kept, bypassed):
    /// one undo step. Per axis what was made, and what was done to fit it.
    fn keep_movement(&mut self, targets: &[Target], links: &[Vec<Target>], take: &Take, length: Length, detail: usize) -> (Vec<Option<Made>>, Option<String>) {
        let tol = mv::DETAIL[detail.min(mv::DETAIL.len() - 1)].0;
        let names: Vec<String> = targets.iter().map(|t| self.param_short(t)).collect();
        let before = self.projects.meta.matrix.clone();
        let mut m = before.clone();
        let mut axes = Vec::new();
        let mut note = None;
        let many = targets.len() > FEW;
        for (k, t) in targets.iter().enumerate() {
            // A gamepad layout's take: what did not move keeps its own setting.
            let moved = |l: &mv::Lane| {
                let (lo, hi) = l.points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
                !many || hi - lo > 1e-3
            };
            let Some(lane) = take.lane(t).filter(|l| !l.points.is_empty() && moved(l)) else {
                axes.push(None);
                continue;
            };
            let f = mv::fit(&lane.points, length);
            note = note.or(f.note.clone());
            let Some(stroke) = mv::stroke(&mv::thin(&f.points, tol)) else {
                axes.push(None);
                continue;
            };
            let replaced: Vec<u64> = m.rows.iter().filter(|r| r.enabled && r.targets.iter().any(|l| l.target == *t)).map(|r| r.id).collect();
            if m.rows.len() >= matrix::MAX_ROWS {
                note = Some("the matrix is full".into());
                axes.push(None);
                continue;
            }
            let curve = m.add_curve();
            if let Some(c) = m.curve_mut(curve) {
                c.name = format!("{} take", names[k]);
                c.strokes = vec![stroke];
            }
            let on = links.get(k).cloned().unwrap_or_else(|| vec![t.clone()]);
            let Some(row) = m.add_row(Source::Curve { id: curve }, on) else {
                axes.push(None);
                continue;
            };
            if let Some(r) = m.row_mut(row) {
                r.standard_mut().speed = f.speed;
            }
            for id in &replaced {
                if let Some(r) = m.row_mut(*id) {
                    r.enabled = false;
                }
            }
            axes.push(Some(Made { row, curve, replaced, add: false }));
        }
        self.edit_matrix("automation-take", |x| *x = m);
        (axes, note)
    }

    /// Plays from `pass` (as the take counts), the transport running as before.
    fn play_from_pass(&mut self, pass: f64) {
        if self.rec.fake_clock.is_some() {
            return;
        }
        let ticks = ((pass - pass.floor()) * self.studio.total_ticks() as f64) as i64;
        let bar = self.studio.ticks_per_bar().max(1);
        let from = self.studio.samples_at(ticks.div_euclid(bar) * bar);
        let (start, end) = self.studio.loop_range();
        self.player.update_session(self.studio.engine.session_arc());
        self.player.play(from.clamp(start, end), None, Some(soundcraft_time::Range::new(start, end)));
    }

    fn hold_perf(&mut self, targets: &[Target], on: bool) {
        for t in targets {
            if let What::Perf { id, axis } = t.what {
                self.matrix.slots.entry((id, axis)).or_default().hold(on);
            }
        }
    }

    // ---- after the take ---------------------------------------------------------------------

    fn edit_of(&mut self) -> Option<(&mut Edit, Vec<Target>)> {
        let p = self.movement.panel.as_mut()?;
        let targets = p.targets.clone();
        match &mut p.stage {
            Stage::Edit(e) => Some((e, targets)),
            _ => None,
        }
    }

    fn rethin(&mut self, detail: usize) {
        let Some((e, targets)) = self.edit_of() else { return };
        let Some(raw) = e.raw.clone() else { return };
        e.detail = detail;
        let (length, axes) = (e.length, e.axes.clone());
        let tol = mv::DETAIL[detail.min(mv::DETAIL.len() - 1)].0;
        self.edit_matrix("automation-detail", |m| {
            for (t, made) in targets.iter().zip(&axes) {
                let (Some(made), Some(lane)) = (made, raw.lane(t)) else { continue };
                let f = mv::fit(&lane.points, length);
                if let (Some(c), Some(s)) = (m.curve_mut(made.curve), mv::stroke(&mv::thin(&f.points, tol))) {
                    c.strokes = vec![s];
                }
            }
        });
    }

    fn set_add(&mut self, axis: usize, add: bool) {
        let Some((e, _)) = self.edit_of() else { return };
        let Some(Some(made)) = e.axes.get_mut(axis) else { return };
        if made.add == add {
            return;
        }
        made.add = add;
        let ids = made.replaced.clone();
        self.edit_matrix("automation-replace", |m| {
            for id in ids {
                if let Some(r) = m.row_mut(id) {
                    r.enabled = add;
                }
            }
        });
    }

    /// Axis `axis`'s take removed (the rows it replaced back as they were): an undo step.
    fn discard_axis(&mut self, axis: usize) {
        let Some((e, _)) = self.edit_of() else { return };
        let Some(made) = e.axes.get_mut(axis).and_then(Option::take) else { return };
        self.edit_matrix("automation-discard", |m| unmake(m, &made));
    }

    /// Every axis's take removed, the helper again.
    fn retry(&mut self) {
        let Some((e, _)) = self.edit_of() else { return };
        let made: Vec<Made> = e.axes.iter_mut().filter_map(Option::take).collect();
        let rec = e.rec.take().unwrap_or_else(Rec::new);
        self.edit_matrix("automation-discard", |m| {
            for x in &made {
                unmake(m, x);
            }
        });
        if let Some(p) = &mut self.movement.panel {
            p.stage = Stage::Rec(rec);
        }
    }

    pub(super) fn close_move_panel(&mut self) {
        if self.movement.taking() {
            self.cancel_movement();
        }
        let Some(p) = self.movement.panel.take() else { return };
        self.mx.curve.drag = None;
        self.mx.curve.placing = None;
        // A row made by a press that drew nothing goes (it was never an undo step).
        if let Stage::Draw(axes) = &p.stage
            && self.mx.live == Some(DRAW)
        {
            let empty: Vec<(u64, u64)> =
                axes.iter().flatten().copied().filter(|(_, c)| self.projects.meta.matrix.curve(*c).is_none_or(|c| c.strokes.is_empty())).collect();
            let mut m = self.projects.meta.matrix.clone();
            m.rows.retain(|r| !empty.iter().any(|(row, _)| *row == r.id));
            m.curves.retain(|c| !empty.iter().any(|(_, curve)| *curve == c.id));
            self.projects.set_matrix(m);
            self.mx.live = None;
            self.apply_matrix();
        }
    }

    // ---- the curve editors ------------------------------------------------------------------

    /// Axis `axis`'s curve (and row) in the panel, if it has one.
    fn axis_curve(&self, axis: usize) -> Option<(u64, u64)> {
        match &self.movement.panel.as_ref()?.stage {
            Stage::Draw(axes) => axes.get(axis).copied().flatten(),
            Stage::Edit(e) => e.axes.get(axis).cloned().flatten().map(|m| (m.row, m.curve)),
            Stage::Rec(_) => None,
        }
    }

    fn move_curve(&mut self, axis: usize, input: CurveInput) {
        let Some(panel) = &self.movement.panel else { return };
        let Some(target) = panel.targets.get(axis).cloned() else { return };
        let on = panel.links.get(axis).cloned().unwrap_or_else(|| vec![target.clone()]);
        let drawing = matches!(panel.stage, Stage::Draw(_));
        let pressed = matches!(input, CurveInput::Press { .. });
        let mut rc = self.axis_curve(axis);
        // Drawing: the first stroke's press makes the row (a live edit; the stroke keeps it).
        if rc.is_none() && drawing && pressed && self.mx.tool != CanvasTool::Select {
            if self.projects.meta.matrix.rows.len() >= matrix::MAX_ROWS {
                self.report(Err("the matrix is full".into()));
                return;
            }
            let name = format!("{} shape", self.param_short(&target));
            let mut made = None;
            self.matrix_live(DRAW, |m| {
                let curve = m.add_curve();
                if let Some(c) = m.curve_mut(curve) {
                    c.name = name;
                }
                made = m.add_row(Source::Curve { id: curve }, on).map(|row| (row, curve));
            });
            if let (Some(made), Some(Panel { stage: Stage::Draw(axes), .. })) = (made, &mut self.movement.panel)
                && let Some(a) = axes.get_mut(axis)
            {
                *a = Some(made);
            }
            rc = made;
        }
        let Some((row, curve)) = rc else { return };
        if pressed && self.mx.curve_open != Some(row) {
            self.mx.curve = Default::default();
            self.mx.curve_open = Some(row);
        }
        // The select tool on a take's point: that point moves.
        if self.point_drag(axis, curve, input) {
            return;
        }
        self.curve_input(curve, input);
        // A stroke made the row's undo step: the live edit is in it.
        if matches!(input, CurveInput::Release { .. })
            && self.mx.live == Some(DRAW)
            && self.projects.meta.matrix.curve(curve).is_some_and(|c| !c.strokes.is_empty())
        {
            self.mx.live = None;
        }
    }

    /// The select tool's press near a point of a take's stroke drags that point (it stays
    /// between its neighbours). Whether it took the input.
    fn point_drag(&mut self, axis: usize, curve: u64, input: CurveInput) -> bool {
        if self.mx.tool != CanvasTool::Select {
            return false;
        }
        let Some((e, _)) = self.edit_of() else { return false };
        let held = e.drag;
        let Some(stroke) = self.projects.meta.matrix.curve(curve).and_then(|c| c.strokes.first()).cloned() else { return false };
        match input {
            CurveInput::Press { at, size, .. } => {
                let near = stroke.anchors.iter().enumerate().map(|(i, a)| {
                    let (x, y) = curve_xy(a.at, size);
                    (i, (x - at.x).hypot(y - at.y))
                });
                let Some((i, d)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) else { return false };
                if d > GRAB {
                    return false;
                }
                if let Some((e, _)) = self.edit_of() {
                    e.drag = Some((axis, i));
                }
                true
            }
            CurveInput::Drag { at, size, .. } => {
                let Some((a, i)) = held.filter(|(a, _)| *a == axis) else { return false };
                let _ = a;
                let lo = if i == 0 { 0.0 } else { stroke.anchors[i - 1].at.t };
                let hi = stroke.anchors.get(i + 1).map_or(1.0, |n| n.at.t);
                let p = crate::ui::matrix::curve_pt(at, size);
                let pt = Pt::new(p.t.clamp(lo, hi), p.d);
                self.matrix_live("automation-point", |m| {
                    if let Some(s) = m.curve_mut(curve).and_then(|c| c.strokes.first_mut())
                        && let Some(x) = s.anchors.get_mut(i)
                    {
                        x.at = pt;
                    }
                });
                true
            }
            CurveInput::Release { .. } => {
                if held.is_none() {
                    return false;
                }
                if let Some((e, _)) = self.edit_of() {
                    e.drag = None;
                }
                self.matrix_done();
                true
            }
            _ => false,
        }
    }

    /// A parameter's short name ("volume", "cutoff", "pad 1 across").
    pub(super) fn param_short(&self, t: &Target) -> String {
        let label = self.target_name(t);
        label.rsplit(" · ").next().unwrap_or(&label).to_string()
    }

    /// The look-only instance's steps (nothing plays there): the menu's entries, a take
    /// running (a made-up trace), a take kept (a made-up movement).
    pub(super) fn look_movement(&mut self, what: &str) -> bool {
        match what {
            "move-rec" => {
                let _ = self.move_msg(MoveMsg::Record);
            }
            "move-draw" => {
                let _ = self.move_msg(MoveMsg::Draw);
            }
            "move-recording" => {
                let Some(Panel { targets, stage: Stage::Rec(r), .. }) = &mut self.movement.panel else { return false };
                r.state = RecState::Recording;
                r.trace = (0..targets.len()).map(|k| (0..TRACE_N).map(|i| made_up(i as f64 / TRACE_N as f64 * 0.8, k) as f32).collect()).collect();
            }
            "move-take" => {
                let Some(p) = &self.movement.panel else { return false };
                let (targets, links) = (p.targets.clone(), p.links.clone());
                let mut take = Take::default();
                for i in 0..=400 {
                    let at = 0.1 + 0.85 * f64::from(i) / 400.0;
                    for (k, t) in targets.iter().enumerate() {
                        take.touch(t, at, made_up(at, k) as f32);
                    }
                }
                let (axes, note) = self.keep_movement(&targets, &links, &take, Length::Arrangement, 0);
                if let Some(p) = &mut self.movement.panel {
                    p.stage =
                        Stage::Edit(Edit { axes, raw: Some(take), length: Length::Arrangement, detail: 0, note, rec: Some(Rec::new()), drag: None });
                }
            }
            "move-shape" => {
                // A stroke drawn on the first axis.
                let size = Size::new(240.0, CURVE_H);
                let m = crate::model::transform::Mods::default();
                let pts = [(0.0, 100.0), (60.0, 20.0), (120.0, 70.0), (180.0, 30.0), (240.0, 60.0)];
                self.mx.tool = CanvasTool::Brush;
                let _ = self.move_msg(MoveMsg::Curve(0, CurveInput::Press { at: Point::new(0.0, 100.0), size, double: false, mods: m }));
                for (x, y) in pts {
                    for k in 0..12 {
                        let _ = self.move_msg(MoveMsg::Curve(0, CurveInput::Drag { at: Point::new(x + k as f32 * 5.0, y), size, mods: m }));
                    }
                }
                let _ = self.move_msg(MoveMsg::Curve(0, CurveInput::Release { at: Point::new(240.0, 60.0), size }));
            }
            // Shown playing with the playhead this far into the arrangement (the controls follow).
            p if p.starts_with("move-playhead:") => {
                let Ok(f) = p["move-playhead:".len()..].parse::<f64>() else { return false };
                self.shot_play = Some((self.studio.total_ticks() as f64 * f.clamp(0.0, 1.0)) as i64);
            }
            _ => return false,
        }
        true
    }

    // ---- views ------------------------------------------------------------------------------

    /// The menu and the panel as layers over the window.
    pub(super) fn movement_layer(&self) -> Option<Element<'_, Message>> {
        if self.movement.menu.is_none() && self.movement.panel.is_none() {
            return None;
        }
        let layer = iced::widget::responsive(move |size| {
            let mut layers = iced::widget::Stack::new().width(L::Fill).height(L::Fill);
            if let Some(p) = &self.movement.panel {
                let (body, h) = self.move_panel(p);
                let (x, y) = place(p.spot.bounds, Size::new(PANEL_W, h), size);
                layers = layers.push(pin(opaque(body)).x(x).y(y));
            }
            if let Some(m) = &self.movement.menu {
                let panel = self.move_menu(m);
                let anchor = crate::ui::popover::anchored(
                    space().width(1).height(1),
                    Some(panel),
                    crate::ui::popover::Align::Start,
                    Message::Move(MoveMsg::CloseMenu),
                );
                layers = layers.push(pin(anchor).x(m.spot.at.x).y(m.spot.at.y - 6.0));
            }
            layers.into()
        });
        Some(layer.into())
    }

    fn move_menu(&self, m: &Menu) -> Element<'_, Message> {
        let mut col = Column::new().spacing(6);
        let names: Vec<String> = m.targets.iter().map(|t| self.target_name(t)).collect();
        let pad = m.targets.len() > 1;
        // The header: what it is, and where it is now.
        let title = if pad { common_prefix(&names) } else { names[0].clone() };
        col = col.push(text(short(&title, NAME_MAX)).size(TEXT_SM).color(theme::text()));
        for (k, t) in m.targets.iter().enumerate() {
            let v = self.target_travel(t).map_or_else(|| "—".to_string(), |n| self.target_text(t, n));
            let line = if pad { format!("{}  {}", self.param_short(t), v) } else { v };
            let _ = k;
            col = col.push(text(line).size(CAPTION).color(theme::text_dim()));
        }
        col = col.push(hairline());
        col = col.push(menu::caption("modulation"));
        col = col.push(self.move_rows(&m.targets));
        col = col.push(hairline());
        col = col.push(entry(if pad { "record movement (both axes)" } else { "record movement" }, Message::Move(MoveMsg::Record)));
        col = col.push(entry("draw a shape", Message::Move(MoveMsg::Draw)));
        // Auto-automate (see `autoauto`), app-wide.
        let auto = self.auto_on();
        let word = if auto { "auto-automate: on" } else { "auto-automate: off" };
        col = col.push(entry(word, Message::Look(super::look_feel::LookMsg::AutoAutomate(!auto))));
        menu::panel(container(col).width(MENU_W))
    }

    /// The rows on `targets` (an LED, the source, ×) and a lane on them; or "nothing yet".
    fn move_rows(&self, targets: &[Target]) -> Element<'_, Message> {
        let rows: Vec<&matrix::Row> =
            self.projects.meta.matrix.rows.iter().filter(|r| r.targets.iter().any(|l| targets.contains(&l.target))).collect();
        let lanes: Vec<String> = targets.iter().filter_map(|t| self.lane_on(t)).collect();
        if rows.is_empty() && lanes.is_empty() {
            return text("nothing yet").size(CAPTION).color(theme::text_faint()).into();
        }
        let mut col = Column::new().spacing(1);
        for r in rows {
            let mut label = self.source_label(&r.source);
            if targets.len() > 1 {
                let axes: Vec<String> = targets.iter().filter(|t| r.targets.iter().any(|l| l.target == **t)).map(|t| self.param_short(t)).collect();
                label = format!("{label} → {}", axes.join(", "));
            }
            let led = button(crate::ui::controls::led(r.enabled, theme::accent(), true))
                .padding(4)
                .style(crate::ui::controls::toggle_style(r.enabled))
                .on_press(wrap(Message::Matrix(super::matrix_window::MatrixMsg::Enable(r.id))));
            let line = button(text(short(&label, NAME_MAX - 6)).size(TEXT_SM).color(if r.enabled { theme::text() } else { theme::text_dim() }))
                .padding([4, 6])
                .width(L::Fill)
                .style(theme::menu_item(false))
                .on_press(Message::Move(MoveMsg::OpenRow(r.id)));
            let matrix = button(icon(Icon::Expand, 10.0, theme::text_dim()))
                .padding([4, 5])
                .style(theme::menu_item(false))
                .on_press(Message::Move(MoveMsg::ShowRow(r.id)));
            let remove = button(text("×").size(TEXT_SM).color(theme::text_dim()))
                .padding([2, 6])
                .style(theme::menu_item(false))
                .on_press(wrap(Message::Matrix(super::matrix_window::MatrixMsg::Remove(r.id))));
            col = col.push(row![led, line, matrix, remove].spacing(2).align_y(Alignment::Center));
        }
        for l in lanes {
            col = col.push(text(l).size(CAPTION).color(theme::text_faint()));
        }
        col.into()
    }

    /// A timeline lane on `t`, said quietly (the matrix wins over it while a row drives it).
    fn lane_on(&self, t: &Target) -> Option<String> {
        let track = TrackId(t.track);
        let id = match &t.what {
            What::Param { slot: Slot::Instrument, param } => param.clone(),
            What::Param { slot: Slot::Insert { slot, .. }, param } => {
                let ch = self.channel_of_track(track)?;
                return self.studio.fx_automated(ch, usize::from(*slot), param).then(|| format!("timeline lane on {param} (rows win over it)"));
            }
            What::Variance { which } => if *which == 0 { super::variance::INTENSITY_LANE } else { super::variance::PREDICT_LANE }.to_string(),
            What::AuxSolo => {
                let lane = self.studio.engine.session().track(track).and_then(soundcraft_mix::aux_solo_lane);
                return lane.map(|_| "timeline lane on aux solo (rows win over it)".to_string());
            }
            _ => return None,
        };
        self.studio.automated(track).contains(&id).then(|| format!("timeline lane on {} (rows win over it)", self.param_short(t)))
    }

    /// The panel and its height.
    fn move_panel<'a>(&'a self, p: &'a Panel) -> (Element<'a, Message>, f32) {
        let close = crate::ui::menu::icon_button(Icon::Reset, 11.0, Some(Message::Move(MoveMsg::Close)), false);
        let names: Vec<String> = p.targets.iter().map(|t| self.target_name(t)).collect();
        let what = if p.targets.len() > 1 { common_prefix(&names) } else { names[0].clone() };
        let (verb, body, h): (&str, Element<'a, Message>, f32) = match &p.stage {
            Stage::Rec(r) => {
                let (b, h) = self.rec_view(p, r);
                ("record", b, h)
            }
            Stage::Draw(_) => {
                let (b, h) = self.editor_view(p, None);
                ("draw", b, h)
            }
            Stage::Edit(e) => {
                let (b, h) = self.editor_view(p, Some(e));
                (if e.raw.is_some() { "take" } else { "curve" }, b, h)
            }
        };
        let head = row![
            text(verb).size(CAPTION).color(theme::accent()),
            text(short(&what, NAME_MAX)).size(TEXT_SM).color(theme::text()).width(L::Fill),
            close
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let col = column![head, body].spacing(8).padding(Padding { top: 8.0, right: 8.0, bottom: 10.0, left: 12.0 });
        (container(col).width(PANEL_W).style(theme::popover).into(), h + 46.0)
    }

    fn rec_view<'a>(&'a self, p: &'a Panel, r: &'a Rec) -> (Element<'a, Message>, f32) {
        let m = |x: MoveMsg| Message::Move(x);
        let setup = r.state == RecState::Setup;
        let opt = |label: String, on: bool, msg: MoveMsg| (label, on, setup.then(|| m(msg)));
        let count = match r.wait {
            Wait::CountIn(n) => n,
            _ => 1,
        };
        let wait = crate::ui::controls::group(vec![
            opt("first move".into(), r.wait == Wait::FirstMove, MoveMsg::Wait(Wait::FirstMove)),
            opt(
                format!("count-in {count}"),
                matches!(r.wait, Wait::CountIn(_)),
                MoveMsg::Wait(Wait::CountIn(if matches!(r.wait, Wait::CountIn(1)) { 2 } else { 1 })),
            ),
            opt("next bar".into(), r.wait == Wait::NextBar, MoveMsg::Wait(Wait::NextBar)),
        ]);
        let length = crate::ui::controls::group(vec![
            opt("arrangement".into(), r.length == Length::Arrangement, MoveMsg::Length(Length::Arrangement)),
            opt(format!("{} bars", r.bars), matches!(r.length, Length::Bars(_)), MoveMsg::Length(Length::Bars(r.bars))),
            opt("until stopped".into(), r.length == Length::UntilStopped, MoveMsg::Length(Length::UntilStopped)),
        ]);
        let step = |label: &'static str, d: i32| {
            button(text(label).size(TEXT_SM).color(theme::text_dim()))
                .padding([1, 6])
                .style(theme::menu_item(false))
                .on_press_maybe((setup && matches!(r.length, Length::Bars(_))).then(|| m(MoveMsg::Bars(d))))
        };
        let label = |s: &'static str| text(s).size(CAPTION).color(theme::text_faint()).width(48);
        let click = button(
            row![crate::ui::controls::led(r.click, theme::accent(), setup), text("click").size(CAPTION).color(theme::text_dim())]
                .spacing(5)
                .align_y(Alignment::Center),
        )
        .padding([3, 4])
        .style(crate::ui::controls::toggle_style(r.click))
        .on_press_maybe(setup.then(|| m(MoveMsg::Click)));
        let mut col = Column::new().spacing(7);
        col = col.push(row![label("wait"), wait].spacing(6).align_y(Alignment::Center));
        let mut lr = row![label("length"), length].spacing(4).align_y(Alignment::Center);
        if matches!(r.length, Length::Bars(_)) && setup {
            lr = lr.push(step("−", -1)).push(step("+", 1));
        }
        col = col.push(lr);
        // The running trace (each axis), and where the hand is.
        let w = PANEL_W - 24.0;
        let colors = [theme::accent(), theme::ink(200)];
        let mut traces = Column::new().spacing(4);
        for (k, t) in p.targets.iter().enumerate() {
            let values = r.trace.get(k).cloned().unwrap_or_default();
            let now = values.last().copied().or_else(|| self.target_travel(t)).unwrap_or(0.5);
            let tr = Trace { values, dot: Some((1.0, now)), color: colors[k.min(1)], rails: true, dim: r.state != RecState::Recording };
            let readout = format!("{}  {}", self.param_short(t), self.target_text(t, now));
            if p.targets.len() > FEW {
                // A gamepad layout's: a small trace a parameter, its readout beside it.
                let words = text(readout).size(CAPTION - 1.0).color(theme::text_faint()).width(110);
                traces = traces.push(row![words, tr.view(w - 116.0, 16.0)].spacing(6).align_y(Alignment::Center));
                continue;
            }
            traces = traces.push(
                column![tr.view(w, if p.targets.len() > 1 { 34.0 } else { 44.0 }), text(readout).size(CAPTION).color(theme::text_faint())].spacing(2),
            );
        }
        col = col.push(traces);
        let state = match r.state {
            RecState::Setup if p.targets.len() > FEW => {
                r.note.clone().unwrap_or_else(|| "○ or start plays the arrangement; then play the pad".into())
            }
            RecState::Setup => r.note.clone().unwrap_or_else(|| "start plays the arrangement; then move the control".into()),
            RecState::Armed if r.begin.is_none() => "waiting for the first movement · space calls it off".into(),
            RecState::Armed => "counting in · space calls it off".into(),
            RecState::Recording => match r.length {
                Length::Bars(n) => format!("recording {n} bars · space stops · esc cancels"),
                _ => "recording · space stops · esc cancels".into(),
            },
        };
        let action = if setup {
            row![click, space().width(L::Fill), crate::ui::controls::primary("start", Some(m(MoveMsg::Start)))]
        } else {
            row![
                click,
                space().width(L::Fill),
                crate::ui::controls::action("cancel", Some(m(MoveMsg::Cancel))),
                crate::ui::controls::primary("stop", Some(m(MoveMsg::Stop)))
            ]
        };
        col = col.push(text(state).size(CAPTION).color(if r.state == RecState::Recording { theme::text() } else { theme::text_dim() }));
        col = col.push(action.spacing(6).align_y(Alignment::Center));
        let traces_h = match p.targets.len() {
            n if n > FEW => n as f32 * 20.0,
            2 => 2.0 * 52.0,
            _ => 62.0,
        };
        (col.into(), 26.0 + 26.0 + traces_h + 18.0 + 30.0 + 7.0 * 4.0)
    }

    /// The curve editor: tools, a curve per axis (its y axis in the parameter's units), the
    /// take's options.
    fn editor_view<'a>(&'a self, p: &'a Panel, e: Option<&'a Edit>) -> (Element<'a, Message>, f32) {
        let m = |x: MoveMsg| Message::Move(x);
        let mut tools = row![].spacing(2).align_y(Alignment::Center);
        for (t, name, _) in CANVAS_TOOLS.into_iter().filter(|t| t.0.draws() || t.0 == CanvasTool::Select) {
            let on = self.mx.tool == t;
            let b = button(container(icon(t.icon(self.view.wave_kind), 13.0, if on { theme::text() } else { theme::text_dim() })).center(L::Fill))
                .width(26)
                .height(24)
                .padding(0)
                .style(theme::tool_button(on))
                .on_press(m(MoveMsg::Tool(t)));
            let tip = container(text(name).size(CAPTION)).padding([4, 8]).style(theme::popover);
            tools = tools.push(iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Bottom));
        }
        let mut col = Column::new().spacing(6);
        let mut h = 30.0;
        let pad = p.targets.len() > 1;
        let many = p.targets.len() > FEW;
        let ch = if many {
            MANY_CURVE_H
        } else if pad {
            PAD_CURVE_H
        } else {
            CURVE_H
        };
        let len = self.studio.total_ticks();
        let head = (len > 0 && self.player.is_playing()).then(|| (self.player.position() as f64 / self.studio.loop_range().1.max(1) as f64) as f32);
        let bars = (self.arrangement_beats() / 4.0).round().max(1.0) as usize;
        let colors = [theme::accent(), theme::ink(200)];
        let mut top = row![tools].spacing(8).align_y(Alignment::Center);
        if let Some(e) = e
            && e.raw.is_some()
        {
            let detail = mv::DETAIL.iter().enumerate().map(|(i, (_, n))| ((*n).to_string(), e.detail == i, Some(m(MoveMsg::Detail(i))))).collect();
            top = top.push(space().width(L::Fill)).push(crate::ui::controls::group(detail));
        }
        col = col.push(top);
        for (k, t) in p.targets.iter().enumerate() {
            let rc = self.axis_curve(k);
            // A gamepad layout's take: only what moved.
            if many && rc.is_none() {
                continue;
            }
            let strokes: &[Shape] = rc.and_then(|(_, c)| self.projects.meta.matrix.curve(c)).map_or(&[], |c| c.strokes.as_slice());
            let this = rc.is_some_and(|(row, _)| self.mx.curve_open == Some(row));
            let canvas = CurveCanvas {
                strokes,
                draft: if this || rc.is_none() { self.curve_draft().filter(|_| this) } else { None },
                selected: if this { self.mx.curve.selected } else { None },
                bars,
                head,
                color: colors[k.min(1)],
                crosshair: self.mx.tool != CanvasTool::Select,
            }
            .view(ch, move |i| Message::Move(MoveMsg::Curve(k, i)));
            // The y axis in the parameter's units: top, middle, bottom.
            let ylab = |n: f32| text(self.target_text(t, n)).size(CAPTION - 1.0).color(theme::text_faint());
            let axis = column![ylab(1.0), space().height(L::Fill), ylab(0.5), space().height(L::Fill), ylab(0.0)]
                .height(ch)
                .width(58)
                .align_x(Alignment::End);
            let mut line = row![text(self.param_short(t)).size(CAPTION).color(theme::text_dim())].spacing(6).align_y(Alignment::Center);
            if strokes.is_empty() && e.is_none() {
                line = line.push(text("draw here").size(CAPTION).color(theme::text_faint()));
            }
            line = line.push(space().width(L::Fill));
            if let Some(e) = e
                && let Some(Some(made)) = e.axes.get(k)
            {
                if !made.replaced.is_empty() {
                    let modes = vec![
                        ("replace".to_string(), !made.add, Some(m(MoveMsg::Add(k, false)))),
                        ("add".to_string(), made.add, Some(m(MoveMsg::Add(k, true)))),
                    ];
                    line = line.push(crate::ui::controls::group(modes));
                }
                if pad && e.raw.is_some() {
                    line = line.push(crate::ui::controls::action("discard", Some(m(MoveMsg::Discard(k)))));
                }
            } else if e.is_some() {
                line = line.push(text("discarded").size(CAPTION).color(theme::text_faint()));
            }
            col = col.push(line);
            col = col.push(row![axis, container(canvas).width(L::Fill)].spacing(6));
            h += ch + 28.0;
        }
        if let Some(note) = e.and_then(|e| e.note.clone()) {
            col = col.push(text(note).size(CAPTION).color(theme::text_dim()));
            h += 18.0;
        }
        let row_of = (0..p.targets.len()).find_map(|k| self.axis_curve(k)).map(|(row, _)| row);
        let open = crate::ui::controls::action("open in matrix", row_of.map(|r| m(MoveMsg::ShowRow(r))));
        let mut foot = row![].spacing(6).align_y(Alignment::Center);
        if e.is_some_and(|e| e.raw.is_some()) {
            foot = foot.push(crate::ui::controls::action("discard & try again", Some(m(MoveMsg::Retry))));
        }
        foot = foot.push(space().width(L::Fill)).push(open).push(crate::ui::controls::primary("done", Some(m(MoveMsg::Close))));
        col = col.push(foot);
        h += 34.0;
        (col.into(), h)
    }
}

const DRAW: &str = "automation-draw";

/// A hand's movement, made up (for the look): a slow swell with a wobble and a jump.
fn made_up(t: f64, axis: usize) -> f64 {
    let base = if axis == 0 { 0.5 + 0.35 * (t * 6.0).sin() * (1.0 - t * 0.4) } else { 0.3 + 0.5 * t };
    let wobble = 0.03 * (t * 70.0).sin();
    let jump = if (0.62..0.7).contains(&t) { 0.25 } else { 0.0 };
    (base + wobble + jump).clamp(0.0, 1.0)
}

pub(super) fn mod_cell(v: f32) -> Arc<AtomicU32> {
    soundcraft_mix::live_cell(v)
}

/// What a take made, unmade: its row and curve gone, the rows it replaced as they were.
fn unmake(m: &mut matrix::Matrix, made: &Made) {
    m.rows.retain(|r| r.id != made.row);
    if !m.rows.iter().any(|r| r.source == (Source::Curve { id: made.curve })) {
        m.curves.retain(|c| c.id != made.curve);
    }
    for id in &made.replaced {
        if let Some(r) = m.row_mut(*id) {
            r.enabled = true;
        }
    }
}

/// Where a panel `size` goes for a control at `bounds` in a window `area`: above it, centred
/// on it, else below; inside the window.
pub fn place(bounds: Rectangle, size: Size, area: Size) -> (f32, f32) {
    const GAP: f32 = 8.0;
    const EDGE: f32 = 8.0;
    let top = theme::TOOLBAR_TOP + 4.0;
    let x = (bounds.center_x() - size.width / 2.0).clamp(EDGE, (area.width - size.width - EDGE).max(EDGE));
    let above = bounds.y - GAP - size.height;
    let below = bounds.y + bounds.height + GAP;
    let y = if above >= top {
        above
    } else if below + size.height <= area.height - EDGE {
        below
    } else {
        // Neither fits: beside it, as high as it can be.
        (area.height - size.height - EDGE).clamp(top, f32::MAX.min(area.height))
    };
    (x, y)
}

/// "drums · tg-space · size" and "drums · tg-space · decay": "drums · tg-space".
pub(super) fn common_prefix(names: &[String]) -> String {
    let parts: Vec<Vec<&str>> = names.iter().map(|n| n.split(" · ").collect()).collect();
    let mut out = Vec::new();
    for (i, p) in parts[0].iter().enumerate() {
        if parts.iter().all(|q| q.get(i) == Some(p)) {
            out.push(*p);
        } else {
            break;
        }
    }
    if out.is_empty() { names.join(" / ") } else { out.join(" · ") }
}

/// A parameter's value in its units.
fn unit_text(p: &soundcraft_dsp::ParamInfo, v: f32) -> String {
    use soundcraft_dsp::Unit;
    match p.unit {
        Unit::Db => format!("{v:.1} db"),
        Unit::Hz if v >= 1000.0 => format!("{:.2} khz", v / 1000.0),
        Unit::Hz => format!("{v:.0} hz"),
        Unit::Ms => format!("{v:.0} ms"),
        Unit::Seconds => format!("{v:.2} s"),
        Unit::Percent if p.max <= 1.0 => format!("{:.0}%", v * 100.0),
        Unit::Percent => format!("{v:.0}%"),
        Unit::Semitones => format!("{v:+.1} st"),
        Unit::Cents => format!("{v:+.0} ct"),
        Unit::Toggle => if v >= 0.5 { "on" } else { "off" }.into(),
        Unit::Choice => format!("{v:.0}"),
        Unit::Ratio | Unit::None => format!("{v:.2}"),
    }
}

#[allow(dead_code)]
fn unused(_: Point, _: Control, _: Link) {}

#[cfg(test)]
mod tests;
