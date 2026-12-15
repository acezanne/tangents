//! Bound controls: the one way an automatable control is made, so every one can be automated
//! and mapped the same way, with feedback (see `model::binding` for its model).
//!
//! **One message.** A bound control sends [`Message::Bound`]: its axes (each a set of matrix
//! targets: one, or one a selected thing), its input, the *host* it sits in (an inspector row,
//! a popup: where auto-automate's lane opens, see `autoauto`) and, while the app's older
//! controls move over, the domain message that does the edit (`apply`). Everything that
//! automation needs reads it the same way ([`BoundEvent::targets`], [`BoundEvent::phase`],
//! [`BoundEvent::touch`], [`BoundEvent::spot`]): the five tables that grew a match per control
//! (`context::control_targets` and `control_input`, `autoauto::touch_of`, `movement::as_press`
//! and `phase`) look at it first. So a bound control has, by construction: the right-click move
//! menu (record movement, draw a shape, the rows on it), pick mode, auto-automate (its lane under
//! its host), the hand and its readout.
//!
//! **Reading and writing a target** ([`Tangents::read_base`], [`Tangents::read_shown`],
//! [`Tangents::write_targets`]) is one match on the target's kind ([`IoKind`]): the engine's
//! parameters (the studio's setters; the matrix's table drives them), the canvas shapes' values
//! the app renders into notes (`shape_targets`), the selectors (chord, part), the values baked
//! into a physics ball, the performance controls. Stage 1a writes the shapes' values; the others
//! still go through their controls' own messages (`apply`).
//!
//! **The builders** draw the app's own controls (`ui::fader`, `ui::xy`, `ui::switch`) from a
//! [`Binding`]: [`Tangents::bound_hslider`] (a lying fader in a row: its name, the fader, its
//! readout) now; to come, in the same shape: `bound_fader` (an upright fader), `bound_pad` (an
//! xy pad, two axes), `bound_switch` (on/off, stepped), `bound_segments` (a choice in
//! segments), `bound_stepper` (− value +, [`BoundInput::Step`]). Each gives, by construction:
//! its readout; the driven value while rows (or a loop being tried) act on it, with its own
//! setting as a quiet mark drawn in the control's own canvas (the widget tree keeps its shape);
//! a double-click resets it; shift is finer; the wheel steps; a press to its release is one undo
//! step; a right click opens the move menu; pick mode outlines it; tips.

use super::autoauto::{HostAt, Touch};
use super::{Message, Tangents};
use crate::model::binding::{Axis, Binding, Drive, Spec};
use crate::model::matrix::{Target, What};
use crate::model::shape_xf::{self, Field};
use crate::ui::fader::{self, Fader};
use crate::ui::knob::{KnobInput, Spot};
use crate::ui::switch::SwitchInput;
use crate::ui::theme;
use crate::ui::xy::XyInput;
use iced::widget::{container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};

/// A bound control's input (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoundInput {
    /// A slider's or fader's.
    Knob(KnobInput),
    /// An xy pad's.
    #[allow(dead_code, reason = "stage 2: bound_pad")]
    Xy(XyInput),
    /// A switch's.
    #[allow(dead_code, reason = "stage 2: bound_switch")]
    Switch(SwitchInput),
    /// A stepper's − or +.
    #[allow(dead_code, reason = "stage 2: bound_stepper")]
    Step(i8),
    /// A choice picked (segments).
    #[allow(dead_code, reason = "stage 2: bound_segments")]
    Pick(usize),
}

/// A bound control's message (see the module notes).
#[derive(Clone, Debug)]
pub struct BoundEvent {
    /// Per axis, the targets it moves.
    pub axes: Vec<Vec<Target>>,
    pub input: BoundInput,
    /// Where it sits (auto-automate's lane opens under it).
    pub host: Option<HostAt>,
    /// The domain message that does the edit, for a control still moving over (None: written
    /// through [`Tangents::write_targets`]).
    pub apply: Option<Box<Message>>,
}

impl BoundEvent {
    /// Each axis' first target (what the move menu, pick mode and the hand go by).
    pub fn targets(&self) -> Vec<Target> {
        self.axes.iter().filter_map(|a| a.first().cloned()).collect()
    }

    /// Its press (-1), release (1) or something between (0); None: a right click.
    pub fn phase(&self) -> Option<i8> {
        match self.input {
            BoundInput::Knob(KnobInput::Begin) | BoundInput::Xy(XyInput::Begin(_)) => Some(-1),
            BoundInput::Knob(KnobInput::End) | BoundInput::Xy(XyInput::End) => Some(1),
            BoundInput::Knob(KnobInput::Context(_)) | BoundInput::Xy(XyInput::Context(_)) | BoundInput::Switch(SwitchInput::Context(_)) => None,
            BoundInput::Switch(SwitchInput::Press | SwitchInput::Hold(true)) => Some(-1),
            BoundInput::Switch(SwitchInput::Release | SwitchInput::Hold(false)) => Some(1),
            _ => Some(0),
        }
    }

    /// Whether it is a release (`Some(true)`), another input (`Some(false)`) or a right click
    /// (None): what pick mode reads.
    pub fn release(&self) -> Option<bool> {
        self.phase().map(|p| p == 1)
    }

    /// Its touch as auto-automate reads it (a slider's or a pad's movement; not a switch's).
    pub fn touch(&self) -> Option<Touch> {
        match self.input {
            BoundInput::Knob(KnobInput::Begin) | BoundInput::Xy(XyInput::Begin(_)) => Some(Touch::Press),
            BoundInput::Knob(KnobInput::Drag { .. }) | BoundInput::Xy(XyInput::Drag { .. }) => Some(Touch::Move),
            BoundInput::Knob(KnobInput::End) | BoundInput::Xy(XyInput::End) => Some(Touch::Release),
            BoundInput::Knob(KnobInput::Step { .. }) | BoundInput::Step(_) => Some(Touch::Wheel),
            _ => None,
        }
    }

    /// Where its right click was (the move menu opens there).
    pub fn spot(&self) -> Option<Spot> {
        match self.input {
            BoundInput::Knob(KnobInput::Context(s)) | BoundInput::Xy(XyInput::Context(s)) | BoundInput::Switch(SwitchInput::Context(s)) => Some(s),
            _ => None,
        }
    }

    /// The same control's press (what the tables' targets are read from).
    pub fn as_press(&self) -> BoundEvent {
        let input = match self.input {
            BoundInput::Xy(_) => BoundInput::Xy(XyInput::Begin(None)),
            BoundInput::Switch(_) => BoundInput::Switch(SwitchInput::Press),
            _ => BoundInput::Knob(KnobInput::Begin),
        };
        BoundEvent { axes: self.axes.clone(), input, host: self.host.clone(), apply: None }
    }
}

/// How a target is read and written (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoKind {
    /// A parameter the engine sets (the matrix's table drives it).
    Engine,
    /// A value the app renders into notes (a canvas shape's, see `shape_targets`).
    Rendered,
    /// The chord or the part (see `chord_drive`).
    Selector,
    /// A physics setting, baked into its ball's path (see `physics`).
    Baked,
    /// A performance control (see `perf`).
    Perf,
}

/// A bound slider's drag: its gesture and canvas mark, where the press found it (travel), where
/// it is now, and each target's value then.
#[derive(Debug)]
struct Drag {
    axes: Vec<Vec<Target>>,
    key: String,
    mark: u64,
    from: f32,
    at: f32,
    base: Vec<f64>,
}

#[derive(Debug, Default)]
pub struct BindState {
    drag: Option<Drag>,
}

impl BindState {
    /// Whether a bound control is held.
    pub fn held(&self) -> bool {
        self.drag.is_some()
    }
}

/// How a lying slider sits in its row (see [`Tangents::bound_hslider`]): its name's width, room
/// between the name and the slider (for something drawn there, as the anchor picker is), the
/// readout's width, the row's height.
#[derive(Clone, Copy, Debug)]
pub struct SliderLook {
    pub label_w: f32,
    pub lead: f32,
    pub value_w: f32,
    pub height: f32,
    pub gap: f32,
}

impl Tangents {
    /// How `t` is read and written.
    pub(super) fn io_kind(&self, t: &Target) -> IoKind {
        match t.what {
            What::ShapeXf { .. } => IoKind::Rendered,
            What::Chord | What::Part => IoKind::Selector,
            What::Physics { .. } => IoKind::Baked,
            What::Perf { .. } => IoKind::Perf,
            _ => IoKind::Engine,
        }
    }

    /// `t`'s travel and readout (None: not one of the kinds read here yet: the selectors, the
    /// physics settings and the performance controls come with their controls).
    pub(super) fn spec_of(&self, t: &Target) -> Option<Spec> {
        use crate::model::matrix::Slot;
        match &t.what {
            What::ShapeXf { field, .. } => Some(Spec::of_field(*field)),
            What::Param { slot, param } => {
                let plugin = match slot {
                    Slot::Instrument => self.studio.engine.session().track(soundcraft_engine::model::TrackId(t.track))?.instrument.as_ref()?.plugin.clone(),
                    Slot::Insert { plugin, .. } => plugin.clone(),
                };
                super::matrix::find_param(&plugin, param).map(Spec::of_param)
            }
            What::Volume | What::Send { .. } | What::Pan | What::Velocity { .. } | What::Variance { .. } => {
                let range = self.resolve_target(t).ok()?.range;
                let (default, decimals, unit) = match t.what {
                    What::Volume | What::Send { .. } => (0.0, 1, "db"),
                    What::Pan => (0.0, 2, ""),
                    _ => (1.0, 2, ""),
                };
                Some(Spec::of_range(range, default, decimals, unit))
            }
            _ => None,
        }
    }

    /// `t`'s own value (its units), as set.
    pub(super) fn read_base(&self, t: &Target) -> Option<f64> {
        match (self.io_kind(t), &t.what) {
            (IoKind::Rendered, What::ShapeXf { shape, field }) => {
                let s = self.canvas.shapes.iter().find(|s| s.id == *shape)?;
                shape_xf::shape_value(s, *field)
            }
            // Through its travel (see `movement::target_travel`).
            _ => {
                let spec = self.spec_of(t)?;
                Some(spec.value(self.target_travel(t)?))
            }
        }
    }

    /// While something drives `t`: the value it has now (its units) and what drives it.
    pub(super) fn read_shown(&self, t: &Target) -> Option<(f64, Drive)> {
        let spec = self.spec_of(t)?;
        // Auto-automate's loop being tried.
        if let Some(n) = self.auto_preview_travel(t) {
            return Some((spec.value(n), Drive::Preview));
        }
        match (self.io_kind(t), &t.what) {
            // The rows on a shape (or a loop tried on it), at the playhead.
            // The hand on it, a controller (see `shape_live`), a loop tried, the rows.
            (IoKind::Rendered, What::ShapeXf { shape, field }) => {
                let v = self.shown_auto().get(shape)?.value(*field, self.head_beats())?;
                let drive = if self.matrix.hand.iter().any(|(h, _)| h == t) {
                    Drive::Hand
                } else if self.live_on(t) {
                    Drive::Controller
                } else if !self.matrix.overlay.is_empty() {
                    Drive::Preview
                } else {
                    Drive::Rows
                };
                Some((v, drive))
            }
            // The hand on it, a controller's row, the rows at the playhead.
            _ => {
                let v = f64::from(self.moved_target(t)?);
                let held = self.matrix.hand.iter().any(|(h, _)| h == t);
                Some((v, if held { Drive::Hand } else if self.live_on(t) { Drive::Controller } else { Drive::Rows }))
            }
        }
    }

    /// Whether an enabled controller row is on `t`.
    pub(super) fn live_on(&self, t: &Target) -> bool {
        self.projects.meta.matrix.rows.iter().any(|r| r.enabled && r.source.control().is_some() && r.targets.iter().any(|l| l.target == *t))
    }

    /// The binding of a control on `axes` (each with its spec, the targets' values and what
    /// drives them), named `label`. None: an axis with no target, or one not read here.
    pub(super) fn binding(&self, axes: Vec<Vec<Target>>, label: &str, tip: Option<&'static str>) -> Option<Binding> {
        let mut out = Vec::new();
        for targets in axes {
            let first = targets.first()?;
            let spec = self.spec_of(first)?;
            let base: Vec<f64> = targets.iter().map(|t| self.read_base(t).unwrap_or(spec.default)).collect();
            let shown = self.read_shown(first);
            out.push(Axis { targets, spec, base, driven: shown.map(|s| s.0), drive: shown.map_or(Drive::Idle, |s| s.1) });
        }
        Some(Binding { axes: out, label: label.to_string(), tip })
    }

    /// Within gesture `key` (canvas mark `mark`): each of `targets` set to its value in
    /// `values`. The shapes' values in one commit (see `shape_targets`).
    pub(super) fn write_targets(&mut self, targets: &[Target], values: &[f64], key: &str, mark: u64) -> crate::studio::Res<()> {
        let mut shapes = self.canvas.shapes.clone();
        for (t, v) in targets.iter().zip(values) {
            // Stage 1a: the others are still written by their controls' own messages.
            if let (IoKind::Rendered, What::ShapeXf { shape, field }) = (self.io_kind(t), &t.what)
                && let Some(s) = shapes.iter_mut().find(|s| s.id == *shape)
            {
                *s = shape_xf::shape_with(s, *field, *v);
            }
        }
        if shapes == self.canvas.shapes {
            return Ok(());
        }
        self.commit(key, mark, shapes)
    }

    /// A bound control's message (see the module notes).
    pub(super) fn bound_msg(&mut self, e: BoundEvent) -> Task<Message> {
        if let Some(apply) = e.apply {
            return self.handle(*apply);
        }
        let BoundInput::Knob(input) = e.input else { return Task::none() };
        match input {
            KnobInput::Begin => self.bound_begin(&e.axes),
            KnobInput::Drag { dy, fine } => {
                if self.bind.drag.as_ref().is_none_or(|d| d.axes != e.axes) {
                    self.bound_begin(&e.axes);
                }
                let Some(d) = &mut self.bind.drag else { return Task::none() };
                d.at = fader::dragged(d.at, dy, fine);
                self.bound_write();
            }
            KnobInput::End => self.bound_end(),
            KnobInput::Reset => {
                self.bound_end();
                self.bound_once(&e.axes, "reset", |a, _| vec![a.spec.default; a.targets.len()]);
            }
            KnobInput::Step { dir, fine } => {
                self.bound_end();
                self.bound_once(&e.axes, "step", |a, from| {
                    let to = if a.spec.stepped() {
                        a.spec.norm(a.spec.value(from) + f64::from(dir))
                    } else {
                        crate::ui::knob::step_of(from, dir, fine)
                    };
                    a.moved_to(&a.base, from, to)
                });
            }
            KnobInput::Lane | KnobInput::Context(_) => {}
        }
        Task::none()
    }

    /// A press: one gesture until the release, the targets' values as they were.
    fn bound_begin(&mut self, axes: &[Vec<Target>]) {
        self.bound_end();
        let Some(b) = self.binding(axes.to_vec(), "", None) else { return };
        let Some(a) = b.axes.first() else { return };
        let what = match a.targets.first().map(|t| &t.what) {
            Some(What::ShapeXf { field, .. }) => format!("shape-{}", field.label().replace(' ', "-")),
            _ => "control".to_string(),
        };
        let key = self.studio.gesture(&what);
        let mark = self.new_mark();
        let from = a.base.first().map_or(0.0, |v| a.spec.norm(*v));
        self.bind.drag = Some(Drag { axes: axes.to_vec(), key, mark, from, at: from, base: a.base.clone() });
    }

    /// The drag's targets where it has them now.
    fn bound_write(&mut self) {
        let Some(d) = &self.bind.drag else { return };
        let (axes, key, mark, from, at, base) = (d.axes.clone(), d.key.clone(), d.mark, d.from, d.at, d.base.clone());
        let Some(b) = self.binding(axes, "", None) else { return };
        let Some(a) = b.axes.first() else { return };
        let values = a.moved_to(&base, from, at);
        let r = self.write_targets(&a.targets, &values, &key, mark);
        self.report(r);
    }

    /// The release: the gesture ends.
    fn bound_end(&mut self) {
        if self.bind.drag.take().is_some() {
            self.studio.end_gesture();
        }
    }

    /// One edit of its own (a reset, a wheel step): the first axis' targets to what `f` makes of
    /// it (given where it is, travel).
    fn bound_once(&mut self, axes: &[Vec<Target>], what: &str, f: impl FnOnce(&Axis, f32) -> Vec<f64>) {
        let Some(b) = self.binding(axes.to_vec(), "", None) else { return };
        let Some(a) = b.axes.first() else { return };
        let from = a.base.first().map_or(0.0, |v| a.spec.norm(*v));
        let values = f(a, from);
        let key = self.studio.gesture(&format!("control-{what}"));
        let mark = self.new_mark();
        let r = self.write_targets(&a.targets, &values, &key, mark);
        self.studio.end_gesture();
        self.report(r);
    }

    /// A lying slider in a row: its name (a double-click on it resets), the app's lying fader
    /// (the driven value while driven, its own setting as a quiet mark; double-click resets,
    /// shift is finer, the wheel steps, a right click opens the move menu, pick mode outlines
    /// it), and its readout (a double-click on it resets too). Its messages carry `host`.
    pub(super) fn bound_hslider<'a>(&'a self, b: &Binding, host: Option<HostAt>, look: SliderLook) -> Element<'a, Message> {
        let Some(a) = b.axes.first() else { return iced::widget::Space::new().into() };
        let axes = b.targets();
        let msg = {
            let (axes, host) = (axes.clone(), host.clone());
            move |input: KnobInput| Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(input), host: host.clone(), apply: None }))
        };
        let reset = msg(KnobInput::Reset);
        let mut f = Fader::new(a.travel(), a.readout());
        f.horizontal = true;
        f.fill = true;
        f.height = (look.height - 6.0).max(12.0);
        f.set_mark = a.set_mark();
        f.origin = a.spec.norm(a.spec.default).min(a.spec.norm(a.spec.value(0.0)));
        let slider = self.pickable(fader::view(f, msg));
        let name = text(b.label.clone()).size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let name: Element<'a, Message> = mouse_area(container(name).width(look.label_w)).on_double_click(reset.clone()).into();
        let name = match b.tip {
            Some(t) => crate::ui::audio_header::tip(name, t),
            None => name,
        };
        let colour = if a.driven.is_some() { theme::accent() } else { theme::text() };
        let value = mouse_area(container(text(a.readout()).size(theme::CAPTION).color(colour).wrapping(text::Wrapping::None)).align_right(look.value_w)).on_double_click(reset);
        let mut r = row![name];
        if look.lead > 0.0 {
            r = r.push(iced::widget::Space::new().width((look.lead - look.gap).max(0.0)));
        }
        r.push(container(slider).width(Length::Fill).align_y(Alignment::Center)).push(value).spacing(look.gap).align_y(Alignment::Center).height(look.height).into()
    }

    /// The shapes' field `f` as a binding: on the selected shapes that have it (None: none
    /// has), named by the field.
    pub(super) fn shape_binding(&self, shapes: &[u64], f: Field) -> Option<Binding> {
        let targets: Vec<Target> = shapes
            .iter()
            .filter(|id| self.canvas.shapes.iter().any(|s| s.id == **id && f.of_shape(s)))
            .map(|id| Target { track: 0, what: What::ShapeXf { shape: *id, field: f } })
            .collect();
        if targets.is_empty() {
            return None;
        }
        self.binding(vec![targets], f.label(), None)
    }
}

/// A bound slider on `axes` dragged from where it is through `vals` (its units) and let go, as
/// the pointer would: one gesture (for tests).
#[cfg(test)]
pub(crate) fn drag_through(a: &mut Tangents, axes: &[Vec<Target>], vals: &[f64]) {
    let ev = |input: KnobInput| Message::Bound(Box::new(BoundEvent { axes: axes.to_vec(), input: BoundInput::Knob(input), host: None, apply: None }));
    let b = a.binding(axes.to_vec(), "", None).expect("a binding");
    let spec = b.axes[0].spec;
    let mut at = b.axes[0].base.first().map_or(0.0, |x| spec.norm(*x));
    let _ = a.update(ev(KnobInput::Begin));
    for v in vals {
        let to = spec.norm(*v);
        let _ = a.update(ev(KnobInput::Drag { dy: (at - to) * fader::DRAG_RANGE_PX, fine: false }));
        at = to;
    }
    let _ = a.update(ev(KnobInput::End));
}

/// [`drag_through`] to one value.
#[cfg(test)]
pub(crate) fn drag_to(a: &mut Tangents, axes: &[Vec<Target>], v: f64) {
    drag_through(a, axes, &[v]);
}

/// The selected shapes' field `f` dragged to `v` (for tests).
#[cfg(test)]
pub(crate) fn drag_field(a: &mut Tangents, f: Field, v: f64) {
    let axes = selected_axes(a, f);
    drag_to(a, &axes, v);
}

/// The selected shapes' field `f` as one axis (for tests).
#[cfg(test)]
pub(crate) fn selected_axes(a: &Tangents, f: Field) -> Vec<Vec<Target>> {
    let ids: Vec<u64> = a.view.shape_sel.iter().filter_map(|i| a.canvas.shapes.get(*i)).map(|s| s.id).collect();
    a.shape_binding(&ids, f).map(|b| b.targets()).unwrap_or_default()
}

#[cfg(test)]
mod tests;
