//! Custom control panels in the app (see `model::control_panel` for what a panel is): the row
//! under a hosted plug-in's header and under the midi out selector that adds one, the block of
//! controls, and the dialog that wires them (`control_panel/view.rs` draws all three).
//!
//! **A control is its parameters'.** A panel adds no parameter of its own: a control's targets
//! are the plug-in's (or the device's) own parameters, so it is a bound control like any other
//! (see `bind`): the events lane captures it, pick mode and the matrix reach its parameters, a
//! right click records or draws movement, rows and lanes move it. Each wired parameter is an axis
//! of its own to them, so two parameters on one slider, each over its own range, are captured and
//! recorded each as it moved.
//!
//! **Writing.** Moved on the screen, a control sets each of its parameters where its range puts
//! it: a plug-in's through the studio (a lane's point at the playhead where a lane plays it), a
//! midi device's through its outbox, one undo step a drag. While the panel holds the gamepad (see
//! `pad_map`, which plays its wires as a tg- device's layout) it moves the pad's own value.
//!
//! **Kept** in the settings, by device (see [`Tangents::seat_key`]); every change is applied as
//! it is made and written when the hand lets go.

use super::{Message, Tangents};
use crate::controls::Control;
use crate::model::control_panel::{self as cp, At, Kind, Layout, Panel, Part, Seat, Wire};
use crate::model::matrix::{Slot, Target, What};
use crate::ui::knob::KnobInput;
use crate::ui::matrix::{End, RangeInput};
use crate::ui::xy::XyInput;
use iced::{Point, Task};
use soundcraft_engine::model::{AutoParam, AutomationLane, TrackId};
use soundcraft_mix::INSTRUMENT_SLOT;
use std::collections::BTreeMap;

mod view;

/// The dialog's filter field.
const FILTER_ID: &str = "tangents-panel-filter";
/// How far the pointer moves before a press on a parameter is a drag.
const THRESHOLD: f32 = 4.0;

#[derive(Clone, Debug)]
pub enum PanelMsg {
    /// The device in this seat gets a layout (and the dialog opens), or loses its panel.
    Choose(Seat, &'static str),
    Remove(Seat),
    /// The dialog.
    Edit(Seat),
    Close,
    Filter(String),
    Scrolled(f32),
    /// A parameter pressed; the pointer over the dialog; over (or off) a control's axis; let go.
    Take(String, String),
    Pointer(Point),
    Over(&'static str, usize, bool),
    Drop,
    Unwire(String),
    Range(String, RangeInput),
    /// The controls.
    Slide(Seat, &'static str, KnobInput),
    Pad(Seat, &'static str, XyInput),
    Hold(Seat, &'static str, bool),
}

/// A parameter taken from the dialog's list.
#[derive(Clone, Debug)]
struct Take {
    param: String,
    name: String,
    /// Where the pointer was first seen, and is.
    from: Option<Point>,
    at: Point,
    /// Dragged, rather than clicked (clicked, it stays taken until a control is clicked).
    moved: bool,
}

#[derive(Debug)]
struct Dialog {
    seat: Seat,
    filter: String,
    scroll: f32,
    take: Option<Take>,
    over: Option<(&'static str, usize)>,
}

/// A control held on the screen.
#[derive(Debug)]
struct Hold {
    seat: Seat,
    part: &'static str,
    key: String,
    at: [f32; 2],
    /// The lane point written last (while playing, the next replaces the points between).
    last_point: Option<i64>,
}

#[derive(Debug, Default)]
pub struct PanelsState {
    /// Every device's panel, by its key.
    pub(super) panels: BTreeMap<String, Panel>,
    dialog: Option<Dialog>,
    hold: Option<Hold>,
    /// While a hosted plug-in's window is open: its parameters the project stores.
    mirror: BTreeMap<(u64, usize, String), Mirror>,
}

/// A stored parameter of a plug-in whose window is open: the value the window was told last, and
/// the one the plug-in had when last asked.
#[derive(Clone, Copy, Debug)]
struct Mirror {
    told: f32,
    seen: Option<f32>,
}

impl PanelsState {
    pub fn load(prefs: &crate::model::project::Prefs) -> PanelsState {
        PanelsState { panels: prefs.control_panels.clone(), ..PanelsState::default() }
    }

    pub fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }
}

/// A parameter a panel can reach.
pub(super) struct Reach {
    /// What a wire calls it.
    pub param: String,
    pub name: String,
    pub target: Target,
}

/// The seat's slot as the gamepad's devices count them (see `pad_map`).
pub(super) fn pad_slot(at: At) -> usize {
    match at {
        At::Instrument => super::pad_map::INST_SLOT,
        At::Insert(n) => usize::from(n),
        At::Midi => super::pad_map::MIDI_SLOT,
    }
}

impl Tangents {
    // ---- a seat's device ---------------------------------------------------------------------

    /// What the panel of the device in `seat` is kept under: a hosted plug-in's id, the midi
    /// device's name. None: no device there, or one of tangents' own (they have their panels).
    pub(super) fn seat_key(&self, seat: Seat) -> Option<String> {
        let t = self.studio.engine.session().track(TrackId(seat.track))?;
        let hosted = |id: &str| soundcraft_mix::is_third_party(id).then(|| id.to_string());
        match seat.at {
            At::Instrument => hosted(&t.instrument.as_ref()?.plugin),
            At::Insert(n) => hosted(&t.mixer.inserts.get(usize::from(n))?.as_ref()?.plugin),
            At::Midi => {
                let m = self.midi_of(t.id);
                m.device.filter(|_| m.out).map(|d| cp::midi_key(&d))
            }
        }
    }

    /// The panel shown in `seat`, and its layout.
    pub(super) fn panel_in(&self, seat: Seat) -> Option<(&Panel, &'static Layout)> {
        self.panel_of(&self.seat_key(seat)?)
    }

    pub(super) fn panel_of(&self, key: &str) -> Option<(&Panel, &'static Layout)> {
        let p = self.panels.panels.get(key)?;
        Some((p, cp::layout(&p.layout)?))
    }

    /// Every parameter of the device in `seat`, in its own order.
    fn reaches(&self, seat: Seat) -> Vec<Reach> {
        let track = TrackId(seat.track);
        if seat.at == At::Midi {
            let Some(d) = self.device_of(track) else { return Vec::new() };
            let reach = |p: &crate::device_data::Param| {
                let name = if p.section.trim().is_empty() { p.name.to_lowercase() } else { format!("{} · {}", p.section, p.name).to_lowercase() };
                Some(Reach { param: p.key(), name, target: self.device_target(seat.track, &p.key())? })
            };
            return d.params.iter().filter_map(reach).collect();
        }
        let Some(plugin) = self.seat_key(seat) else { return Vec::new() };
        super::matrix::plugin_params(&plugin)
            .into_iter()
            .map(|p| Reach { param: p.id.to_string(), name: p.name.trim().to_lowercase(), target: plugin_target(seat, &plugin, p.id) })
            .collect()
    }

    /// The target `w` moves in `seat` (none: the device has no such parameter now).
    pub(super) fn wire_target(&self, seat: Seat, w: &Wire) -> Option<Target> {
        if seat.at == At::Midi {
            return self.device_target(seat.track, &w.param);
        }
        let plugin = self.seat_key(seat)?;
        super::matrix::find_param(&plugin, &w.param)?;
        Some(plugin_target(seat, &plugin, &w.param))
    }

    /// The wires of a part's axis whose parameter is there, with their targets.
    fn wired(&self, seat: Seat, part: &str, axis: usize) -> Vec<(Wire, Target)> {
        let Some((p, _)) = self.panel_in(seat) else { return Vec::new() };
        p.on(part, axis).filter_map(|w| Some((w.clone(), self.wire_target(seat, w)?))).collect()
    }

    /// Everything the panel kept under `key` moves in `seat`.
    pub(super) fn panel_targets(&self, key: &str, seat: Seat) -> Vec<Target> {
        self.panel_of(key).map_or_else(Vec::new, |(p, _)| p.wires.iter().filter_map(|w| self.wire_target(seat, w)).collect())
    }

    /// A part's targets as a bound control's axes: one each (see the module notes).
    fn panel_axes(&self, seat: Seat, part: &Part) -> Vec<Vec<Target>> {
        (0..part.axes()).flat_map(|a| self.wired(seat, part.id, a)).map(|(_, t)| vec![t]).collect()
    }

    // ---- values ------------------------------------------------------------------------------

    /// The value a hosted plug-in's parameter has by itself: as the project stores it, else as
    /// the plug-in has it now (its preset's), else its default.
    pub(super) fn hosted_value(&self, t: &Target) -> Option<f32> {
        let What::Param { slot, param } = &t.what else { return None };
        let track = self.studio.engine.session().track(TrackId(t.track))?;
        let (ins, n) = match slot {
            Slot::Instrument => (track.instrument.as_ref()?, INSTRUMENT_SLOT),
            Slot::Insert { slot, .. } => (track.mixer.inserts.get(usize::from(*slot))?.as_ref()?, usize::from(*slot)),
        };
        if !soundcraft_mix::is_third_party(&ins.plugin) {
            return None;
        }
        let info = super::matrix::find_param(&ins.plugin, param)?;
        Some(ins.params.get(param).copied().or_else(|| self.player.editor_value(track.id, n, param)).unwrap_or(info.default))
    }

    /// The lane with points on `t`, while its track reads lanes.
    fn read_lane(&self, t: &Target) -> Option<&AutomationLane> {
        let What::Param { slot, param } = &t.what else { return None };
        let track = self.studio.engine.session().track(TrackId(t.track)).filter(|t| t.mixer.automation_mode.reads())?;
        let on = match slot {
            Slot::Instrument => soundcraft_mix::instrument_param(param),
            Slot::Insert { slot, .. } => AutoParam::Plugin { slot: *slot, param: param.clone() },
        };
        track.automation.iter().find(|l| l.param == on).filter(|l| !l.points.is_empty())
    }

    /// Where `t` is as it sounds (travel): moved by rows, by its lane, else its own value.
    fn sounding_travel(&self, t: &Target) -> Option<f32> {
        let own = self.target_travel(t)?;
        let range = self.resolve_target(t).ok()?.range;
        if let Some(v) = self.moved_target(t) {
            return Some(range.travel(v));
        }
        Some(self.read_lane(t).map_or(own, |l| range.travel(l.value_at(self.player.position(), range.value(own)))))
    }

    /// Whether the panel in `seat` holds the gamepad.
    fn panel_holds(&self, seat: Seat) -> bool {
        self.pad_holder().is_some_and(|h| h.track == seat.track && usize::from(h.slot) == pad_slot(seat.at))
    }

    /// The held gamepad's control for a part's axis.
    fn pad_control(&self, seat: Seat, part: &str, axis: usize) -> Option<Control> {
        let h = self.pad_holder().filter(|_| self.panel_holds(seat))?;
        let input = self.panel_in(seat)?.1.part(part)?.inputs.get(axis)?;
        Some(Control::Pad { pad: Some(h.pad), input: *input })
    }

    /// Where a part's axis is (0 … 1): under the hand, on the gamepad, else where its first
    /// parameter is in its range (none: at rest).
    fn control_at(&self, seat: Seat, part: &Part, axis: usize) -> f32 {
        if let Some(h) = self.panels.hold.as_ref().filter(|h| h.seat == seat && h.part == part.id) {
            return h.at[axis.min(1)];
        }
        let rest = part.inputs.get(axis).map_or(0.0, |i| Control::Pad { pad: None, input: *i }.rest());
        let first = self.wired(seat, part.id, axis).into_iter().next();
        if let Some(c) = self.pad_control(seat, part.id, axis)
            && first.as_ref().is_none_or(|(_, t)| self.panel_live(t).is_some())
        {
            return self.ctl.controls.hub.latest(&c).unwrap_or(rest);
        }
        first.and_then(|(w, t)| Some(w.back(self.sounding_travel(&t)?))).unwrap_or(rest)
    }

    // ---- moving ------------------------------------------------------------------------------

    /// Sets each parameter on a part where its range puts it, the part's axes at `at` (None: that
    /// one stays), within the hold.
    fn panel_write(&mut self, seat: Seat, part: &str, at: [Option<f32>; 2]) {
        let mut wrote = None;
        for (axis, t) in at.iter().enumerate() {
            let Some(t) = t else { continue };
            for (w, target) in self.wired(seat, part, axis) {
                let r = self.set_travel(&target, &w, w.out(*t));
                match r {
                    Ok(p) => wrote = wrote.or(p),
                    Err(e) => self.report(Err(e)),
                }
            }
        }
        if let (Some(h), Some(p)) = (&mut self.panels.hold, wrote) {
            h.last_point = Some(p);
        }
    }

    /// `target` at travel `v`; the place of the lane point written, if a lane plays it.
    fn set_travel(&mut self, target: &Target, w: &Wire, v: f32) -> crate::studio::Res<Option<i64>> {
        let Ok(range) = self.resolve_target(target).map(|t| t.range) else { return Ok(None) };
        let value = range.value(v);
        let track = TrackId(target.track);
        let What::Param { slot, param } = &target.what else { return Ok(None) };
        if soundcraft_mix::device_out::DeviceAddr::parse(param).is_some() {
            self.device_hold(track, &w.param, value.round().max(0.0) as u16);
            return Ok(None);
        }
        let Some((key, from)) = self.panels.hold.as_ref().map(|h| (h.key.clone(), h.last_point)) else { return Ok(None) };
        let from = from.filter(|_| self.player.is_playing());
        // (During a take the hand is the take's: its own value, as a fader's.)
        let lane = !self.movement.taking() && self.read_lane(target).is_some();
        let at = self.write_at();
        match slot {
            Slot::Instrument if lane => return self.studio.write_point_of(&key, track, param, at, value, from).map(|_| Some(at)),
            Slot::Instrument => self.studio.set_param_of(&key, track, param, value)?,
            Slot::Insert { slot, .. } => {
                let n = usize::from(*slot);
                if lane {
                    let ch = self.channel_of_track(track).ok_or_else(|| "no such channel".to_string())?;
                    return self.studio.write_fx_point(&key, (ch, n), param, at, value, from).map(|()| Some(at));
                }
                self.studio.set_track_fx_param(&key, track, n, param, value)?;
            }
        }
        Ok(None)
    }

    /// A control pressed: one undo step until it is let go.
    fn panel_begin(&mut self, seat: Seat, part: &'static Part) {
        self.panel_end();
        let at = [self.control_at(seat, part, 0), if part.axes() > 1 { self.control_at(seat, part, 1) } else { 0.0 }];
        let key = self.studio.gesture("panel");
        self.panels.hold = Some(Hold { seat, part: part.id, key, at, last_point: None });
    }

    fn panel_end(&mut self) {
        let Some(h) = self.panels.hold.take() else { return };
        self.device_let_go(TrackId(h.seat.track));
        self.studio.end_gesture();
    }

    /// A control moved to `at` on the screen: the gamepad's own value while the panel holds it,
    /// else its parameters.
    fn panel_move(&mut self, seat: Seat, part: &'static Part, at: [Option<f32>; 2]) {
        let at = at.map(|v| v.map(|v| v.clamp(0.0, 1.0)));
        if let Some(h) = &mut self.panels.hold {
            for (to, v) in h.at.iter_mut().zip(at) {
                *to = v.unwrap_or(*to);
            }
        }
        if self.panel_holds(seat) {
            for (axis, v) in at.iter().enumerate() {
                if let (Some(v), Some(c)) = (v, self.pad_control(seat, part.id, axis)) {
                    self.ctl.controls.hub.set(c, *v);
                }
            }
            self.pads_moved();
            return;
        }
        self.panel_write(seat, part.id, at);
    }

    /// A control back to rest: each parameter at its default (within its range), or the held
    /// gamepad's control let go.
    fn panel_reset(&mut self, seat: Seat, part: &'static Part) {
        self.panel_begin(seat, part);
        for axis in 0..part.axes() {
            let mut at = [None; 2];
            if self.panel_holds(seat) {
                at[axis] = part.inputs.get(axis).map(|i| Control::Pad { pad: None, input: *i }.rest());
                self.panel_move(seat, part, at);
                continue;
            }
            for (w, t) in self.wired(seat, part.id, axis) {
                let Some(v) = self.rest_travel(&t) else { continue };
                if let Err(e) = self.set_travel(&t, &w, w.out(w.back(v))) {
                    self.report(Err(e));
                }
            }
        }
        self.panel_end();
    }

    /// `t`'s default (travel).
    fn rest_travel(&self, t: &Target) -> Option<f32> {
        let What::Param { slot, param } = &t.what else { return None };
        let track = TrackId(t.track);
        let device = || self.device_lane_params(track).into_iter().find(|p| p.id == param).map(|p| p.default);
        let info = match slot {
            Slot::Insert { plugin, .. } => super::matrix::find_param(plugin, param),
            Slot::Instrument => self.studio.instrument(track).and_then(|p| super::matrix::find_param(&p, param)),
        };
        let v = info.map(|p| p.default).or_else(device)?;
        Some(self.resolve_target(t).ok()?.range.travel(v))
    }

    // ---- messages ----------------------------------------------------------------------------

    pub(super) fn wiring_msg(&mut self, m: PanelMsg) -> Task<Message> {
        use PanelMsg as P;
        match m {
            P::Choose(seat, id) => return self.panel_choose(seat, id),
            P::Remove(seat) => {
                self.view.popup = None;
                self.panels.dialog = None;
                self.panel_end();
                self.pad_release(seat);
                if let Some(k) = self.seat_key(seat) {
                    self.panels.panels.remove(&k);
                    self.panels_keep();
                }
                self.apply_matrix();
            }
            P::Edit(seat) => {
                self.view.popup = None;
                if self.panel_in(seat).is_some() {
                    self.panels.dialog = Some(Dialog { seat, filter: String::new(), scroll: 0.0, take: None, over: None });
                    return iced::widget::operation::focus(FILTER_ID);
                }
            }
            P::Close => self.panel_close(),
            P::Filter(s) => {
                if let Some(d) = &mut self.panels.dialog {
                    d.filter = s;
                    d.scroll = 0.0;
                    return iced::widget::operation::scroll_to(view::LIST_ID, iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 });
                }
            }
            P::Scrolled(y) => {
                if let Some(d) = &mut self.panels.dialog {
                    d.scroll = y;
                }
            }
            P::Take(param, name) => {
                if let Some(d) = &mut self.panels.dialog {
                    d.over = None;
                    // Clicked again: put back.
                    d.take = match &d.take {
                        Some(t) if t.param == param => None,
                        _ => Some(Take { param, name, from: None, at: Point::ORIGIN, moved: false }),
                    };
                }
            }
            P::Pointer(p) => {
                if let Some(t) = self.panels.dialog.as_mut().and_then(|d| d.take.as_mut()) {
                    t.at = p;
                    t.moved |= t.from.get_or_insert(p).distance(p) >= THRESHOLD;
                }
            }
            P::Over(part, axis, on) => {
                if let Some(d) = &mut self.panels.dialog {
                    if on {
                        d.over = Some((part, axis));
                    } else if d.over == Some((part, axis)) {
                        d.over = None;
                    }
                }
            }
            P::Drop => self.panel_drop(),
            P::Unwire(param) => self.panel_edit(true, |p| p.unwire(&param)),
            P::Range(param, i) => self.panel_range(&param, i),
            P::Slide(seat, id, i) => {
                if let Some(part) = self.seat_part(seat, id, Kind::Slider) {
                    self.panel_slide(seat, part, i);
                }
            }
            P::Pad(seat, id, i) => {
                if let Some(part) = self.seat_part(seat, id, Kind::Pad) {
                    self.panel_pad(seat, part, i);
                }
            }
            P::Hold(seat, id, on) => {
                let Some(part) = self.seat_part(seat, id, Kind::Button) else { return Task::none() };
                if on {
                    self.panel_begin(seat, part);
                }
                self.panel_move(seat, part, [Some(if on { 1.0 } else { 0.0 }), None]);
                if !on {
                    self.panel_end();
                }
            }
        }
        Task::none()
    }

    fn seat_part(&self, seat: Seat, id: &str, kind: Kind) -> Option<&'static Part> {
        self.panel_in(seat)?.1.part(id).filter(|p| p.kind == kind)
    }

    fn panel_slide(&mut self, seat: Seat, part: &'static Part, i: KnobInput) {
        let held = |s: &Self| s.panels.hold.as_ref().filter(|h| h.seat == seat && h.part == part.id).map(|h| h.at[0]);
        match i {
            KnobInput::Begin => self.panel_begin(seat, part),
            KnobInput::Drag { dy, fine } => {
                if held(self).is_none() {
                    self.panel_begin(seat, part);
                }
                let to = crate::ui::fader::dragged(held(self).unwrap_or(0.0), dy, fine);
                self.panel_move(seat, part, [Some(to), None]);
            }
            KnobInput::End => self.panel_end(),
            KnobInput::Reset => self.panel_reset(seat, part),
            KnobInput::Step { dir, fine } => {
                self.panel_begin(seat, part);
                let to = crate::ui::knob::step_of(held(self).unwrap_or(0.0), dir, fine);
                self.panel_move(seat, part, [Some(to), None]);
                self.panel_end();
            }
            KnobInput::Lane | KnobInput::Context(_) => {}
        }
    }

    fn panel_pad(&mut self, seat: Seat, part: &'static Part, i: XyInput) {
        match i {
            XyInput::Begin(to) => {
                self.panel_begin(seat, part);
                if let Some((x, y)) = to {
                    self.panel_move(seat, part, [Some(x), Some(y)]);
                }
            }
            XyInput::Drag { dx, dy, fine } => {
                let held = |s: &Self| s.panels.hold.as_ref().filter(|h| h.seat == seat && h.part == part.id).map(|h| (h.at[0], h.at[1]));
                if held(self).is_none() {
                    self.panel_begin(seat, part);
                }
                let (x, y) = crate::ui::xy::dragged(held(self).unwrap_or((0.5, 0.5)), dx, dy, fine);
                self.panel_move(seat, part, [Some(x), Some(y)]);
            }
            XyInput::End => self.panel_end(),
            XyInput::Reset => self.panel_reset(seat, part),
            XyInput::Context(_) => {}
        }
    }

    // ---- wiring ------------------------------------------------------------------------------

    /// A layout chosen in the row's menu: the device's panel (its wires kept when it had one),
    /// and the dialog. A track that sends to no device gets the generic controllers.
    fn panel_choose(&mut self, seat: Seat, id: &str) -> Task<Message> {
        self.view.popup = None;
        let Some(l) = cp::layout(id) else { return Task::none() };
        if seat.at == At::Midi && self.midi_of(TrackId(seat.track)).device.is_none() {
            self.device_msg(super::device::DeviceMsg::Choose(seat.track, Some(super::device::generic_ref())));
        }
        let Some(key) = self.seat_key(seat) else { return Task::none() };
        self.panels.panels.entry(key).or_insert_with(|| Panel::new(l)).layout = l.id.to_string();
        self.panels_keep();
        self.apply_matrix();
        self.wiring_msg(PanelMsg::Edit(seat))
    }

    pub(super) fn panel_close(&mut self) {
        self.panel_end();
        self.panels.dialog = None;
        self.panels_keep();
    }

    /// Escape in the dialog: a parameter taken is put back, else it closes.
    pub(super) fn panel_escape(&mut self) {
        if self.panels.dialog.as_mut().is_some_and(|d| d.take.take().is_some()) {
            return;
        }
        self.panel_close();
    }

    /// The pointer let go in the dialog: over a control, the parameter taken is wired to it.
    fn panel_drop(&mut self) {
        let Some(d) = &mut self.panels.dialog else { return };
        let Some(t) = d.take.take() else { return };
        match d.over {
            Some((part, axis)) => self.panel_edit(true, |p| p.wire(part, axis, &t.param, &t.name)),
            // A click takes it; a drag let go elsewhere puts it back.
            None if !t.moved => d.take = Some(t),
            None => {}
        }
    }

    /// The dialog's panel changed: live at once, written (`keep`) now.
    fn panel_edit(&mut self, keep: bool, f: impl FnOnce(&mut Panel)) {
        let Some(key) = self.panels.dialog.as_ref().and_then(|d| self.seat_key(d.seat)) else { return };
        let Some(p) = self.panels.panels.get_mut(&key) else { return };
        f(p);
        if keep {
            self.panels_keep();
        }
        self.apply_matrix();
    }

    /// An end of a wire's range moved: the parameter goes with its control, so the end is heard.
    fn panel_range(&mut self, param: &str, i: RangeInput) {
        let Some(seat) = self.panels.dialog.as_ref().map(|d| d.seat) else { return };
        let set = |min: Option<f32>, max: Option<f32>| {
            move |p: &mut Panel| {
                if let Some(w) = p.wires.iter_mut().find(|w| w.param == param) {
                    w.min = min.unwrap_or(w.min);
                    w.max = max.unwrap_or(w.max);
                }
            }
        };
        match i {
            RangeInput::Set(End::Min, v) => self.panel_edit(false, set(Some(v), None)),
            RangeInput::Set(End::Max, v) => self.panel_edit(false, set(None, Some(v))),
            RangeInput::Reset => self.panel_edit(true, set(Some(0.0), Some(1.0))),
            RangeInput::Done => {
                self.panel_end();
                self.panels_keep();
                return;
            }
        }
        // The gamepad's live rows have the new range already.
        if self.panel_holds(seat) {
            return;
        }
        // The end being moved is what sounds, so it is set by ear.
        let RangeInput::Set(_, v) = i else { return };
        let Some((p, l)) = self.panel_in(seat) else { return };
        let Some(w) = p.wires.iter().find(|w| w.param == param).cloned() else { return };
        let (Some(part), Some(target)) = (l.part(&w.part), self.wire_target(seat, &w)) else { return };
        if self.panels.hold.is_none() {
            self.panel_begin(seat, part);
        }
        match self.set_travel(&target, &w, v) {
            Ok(at) => {
                if let Some(h) = &mut self.panels.hold {
                    h.at[usize::from(w.axis.min(1))] = w.back(v);
                    h.last_point = at.or(h.last_point);
                }
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Writes the panels to the settings.
    fn panels_keep(&mut self) {
        let Some(store) = &self.projects.store else { return };
        let mut prefs = store.prefs();
        if prefs.control_panels == self.panels.panels {
            return;
        }
        prefs.control_panels.clone_from(&self.panels.panels);
        let r = store.write_prefs(&prefs);
        self.report(r);
    }

    /// The hosted plug-in in slot `n` of `track`.
    fn hosted_in(&self, track: TrackId, n: usize) -> Option<&soundcraft_engine::model::Insert> {
        let t = self.studio.engine.session().track(track)?;
        let ins = if n == INSTRUMENT_SLOT { t.instrument.as_ref() } else { t.mixer.inserts.get(n)?.as_ref() };
        ins.filter(|i| soundcraft_mix::is_third_party(&i.plugin))
    }

    /// Each tick: the open windows of hosted plug-ins show the values the project stores (moved
    /// on a panel, undone).
    pub(super) fn tell_editors(&mut self) {
        if !self.player.any_editor_open() {
            self.panels.mirror.clear();
            return;
        }
        let slots = self.studio.engine.session().tracks.iter().flat_map(|t| (0..t.mixer.inserts.len()).chain([INSTRUMENT_SLOT]).map(|n| (t.id, n)));
        let mut now = BTreeMap::new();
        for (track, n) in slots.filter(|(t, n)| self.player.editor_open(*t, *n)) {
            for (id, v) in self.hosted_in(track, n).iter().flat_map(|i| &i.params) {
                let key = (track.0, n, id.clone());
                let was = self.panels.mirror.get(&key).copied();
                let seen = was.map_or_else(|| self.player.editor_value(track, n, id), |m| m.seen);
                if was.is_none_or(|m| m.told.to_bits() != v.to_bits()) {
                    self.player.editor_set_param(track, n, id, *v);
                }
                now.insert(key, Mirror { told: *v, seen });
            }
        }
        self.panels.mirror = now;
    }

    /// Whether rows, a lane or the gamepad move parameter `id` of the plug-in in slot `n`.
    fn driven_param(&self, track: TrackId, n: usize, plugin: &str, id: &str) -> bool {
        let slot = if n == INSTRUMENT_SLOT {
            Slot::Instrument
        } else {
            Slot::Insert { slot: u8::try_from(n).unwrap_or(u8::MAX), plugin: plugin.to_string() }
        };
        let target = Target { track: track.0, what: What::Param { slot, param: id.to_string() } };
        self.moved_target(&target).is_some() || self.read_lane(&target).is_some() || self.panel_live(&target).is_some()
    }

    /// Parameters moved in a hosted plug-in's window: those the project stores follow (as
    /// [`Self::follow_editor`], for a plug-in that says what moved rather than that its state
    /// changed). Not while a panel's control is held: the plug-in may be answering it.
    pub(super) fn follow_edits(&mut self, edits: &[(TrackId, usize, String, f32)]) {
        if self.panels.hold.is_some() {
            return;
        }
        for (track, n, id, v) in edits {
            let stored = self.hosted_in(*track, *n).is_some_and(|i| i.params.contains_key(id) && !self.driven_param(*track, *n, &i.plugin, id));
            if !stored {
                continue;
            }
            self.studio.follow_params(*track, *n, &[(id.clone(), *v)]);
            if let Some(m) = self.panels.mirror.get_mut(&(track.0, *n, id.clone())) {
                *m = Mirror { told: *v, seen: Some(*v) };
            }
        }
    }

    /// Once a hosted plug-in's own state is stored (its window changed it): the parameters the
    /// project stores beside it follow what the window set, so neither undoes the other when the
    /// project opens again. Not those rows or lanes are moving. Not an undo step, as the state is
    /// none.
    pub(super) fn follow_editor(&mut self, slots: &[(TrackId, usize)]) {
        for &(track, n) in slots {
            let Some(ins) = self.hosted_in(track, n) else { continue };
            let (mut moved, mut seen) = (Vec::new(), Vec::new());
            for (id, stored) in &ins.params {
                let key = (track.0, n, id.clone());
                let (Some(m), Some(now)) = (self.panels.mirror.get(&key), self.player.editor_value(track, n, id)) else { continue };
                let Some(info) = super::matrix::find_param(&ins.plugin, id) else { continue };
                let near = |a: f32| (a - now).abs() <= 1e-4 * (info.max - info.min).abs();
                // (A value it was sent and has not taken yet leaves it where it was seen.)
                if !near(*stored) && m.seen.is_some_and(|s| !near(s)) && !self.driven_param(track, n, &ins.plugin, id) {
                    moved.push((id.clone(), now));
                }
                seen.push((key, now));
            }
            for (key, now) in seen {
                if let Some(m) = self.panels.mirror.get_mut(&key) {
                    m.seen = Some(now);
                    if let Some((_, v)) = moved.iter().find(|(id, _)| *id == key.2) {
                        m.told = *v;
                    }
                }
            }
            self.studio.follow_params(track, n, &moved);
        }
    }
}

/// The look tool's steps: `wire-midi` a panel on the first instrument's midi device,
/// `wire:<plug-in>` one on a hosted effect put there; `wire-menu` the row's menu, `wire-map` its
/// dialog, `wire-drag` a parameter on its way, `wire-pad` held by a made-up gamepad.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let ours = name.starts_with("wire:") || matches!(name, "wire-midi" | "wire-menu" | "wire-map" | "wire-drag" | "wire-pad");
    ours.then(|| app.look_panel(name))
}

impl Tangents {
    fn look_panel(&mut self, step: &str) -> bool {
        let ch = crate::model::mix::Channel::Inst(0);
        let Some(t) = self.studio.channel_track(ch) else { return false };
        if step == "wire-midi" || step.starts_with("wire:") {
            let _ = self.update(Message::Mix(super::mixer::MixMsg::Tab(ch)));
            let seat = if let Some(plugin) = step.strip_prefix("wire:") {
                // Alone in the chain, so it shows whole.
                while let Some(slot) = self.studio.effects(ch).first().map(|f| f.slot) {
                    let _ = self.update(Message::Mix(super::mixer::MixMsg::RemoveFx(slot)));
                }
                let _ = self.update(Message::Mix(super::mixer::MixMsg::AddFx(plugin.into())));
                let Some(n) = self.studio.effects(ch).iter().find(|f| f.plugin == plugin).and_then(|f| u8::try_from(f.slot).ok()) else {
                    return false;
                };
                Seat { track: t.0, at: At::Insert(n) }
            } else {
                self.midi_msg(super::midi::MidiMsg::Out(t.0));
                Seat { track: t.0, at: At::Midi }
            };
            let _ = self.wiring_msg(PanelMsg::Choose(seat, cp::GAMEPAD.id));
            let all = self.reaches(seat);
            let axes = [("l2", 0), ("left", 0), ("left", 1), ("right", 0), ("r2", 0), ("r2", 0), ("l1", 0)];
            for (i, (r, (part, axis))) in all.iter().step_by((all.len() / 12).max(1)).skip(1).zip(axes).enumerate() {
                self.panel_edit(true, |p| {
                    p.wire(part, axis, &r.param, &r.name);
                    if let Some(w) = p.wires.last_mut() {
                        (w.min, w.max) = [(0.0, 1.0), (0.2, 0.8), (0.0, 1.0), (0.9, 0.3)][i % 4];
                    }
                });
            }
            self.panel_close();
            return true;
        }
        let Some(seat) = [At::Midi, At::Insert(0), At::Insert(1), At::Instrument]
            .map(|at| Seat { track: t.0, at })
            .into_iter()
            .find(|s| self.panel_in(*s).is_some())
        else {
            return false;
        };
        match step {
            "wire-menu" => self.view.popup = Some(crate::state::Popup::Wire(seat)),
            "wire-pad" => {
                self.pad_map.shown = Some(super::pad_map::made_up_pad());
                let _ = self.update(Message::PadMap(super::pad_map::PadMapMsg::Toggle(ch, pad_slot(seat.at))));
            }
            _ => {
                let _ = self.wiring_msg(PanelMsg::Edit(seat));
                if step == "wire-drag" {
                    let Some(r) = self.reaches(seat).into_iter().nth(4) else { return false };
                    let _ = self.wiring_msg(PanelMsg::Take(r.param, r.name));
                    for at in [Point::new(700.0, 420.0), Point::new(420.0, 560.0)] {
                        let _ = self.wiring_msg(PanelMsg::Pointer(at));
                    }
                    let _ = self.wiring_msg(PanelMsg::Over("right", 1, true));
                }
            }
        }
        true
    }
}

/// Parameter `id` of `plugin` in `seat`.
fn plugin_target(seat: Seat, plugin: &str, id: &str) -> Target {
    let slot = match seat.at {
        At::Insert(slot) => Slot::Insert { slot, plugin: plugin.to_string() },
        At::Instrument | At::Midi => Slot::Instrument,
    };
    Target { track: seat.track, what: What::Param { slot, param: id.to_string() } }
}

#[cfg(test)]
mod tests;
