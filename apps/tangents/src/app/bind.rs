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
//! into a physics ball, the performance controls. The shapes' values and the engine's
//! parameters (an instrument's, an effect's; an automated instrument parameter gets its lane's
//! point at the playhead, as its fader writes it) are written here; the others still go through
//! their controls' own messages. The inspector's controls keep their own messages (`apply`) for
//! now: their side effects (a gamepad holding an effect's control, the lane shown on a label
//! click, tg-piano's range heads that do not cross) live there.
//!
//! **The builders** draw the app's own controls (`ui::fader`, `ui::xy`, `ui::switch`) from a
//! [`Binding`] or the targets: [`Tangents::bound_hslider`] (a lying fader in a row: its name,
//! the fader, its readout); [`Tangents::bound_fader`] (any `ui::fader` its caller draws, its
//! look as it was), [`Tangents::bound_pad`] (any of the app's xy pads, two axes: the pad drawn
//! with the input mapping it is given), [`Tangents::bound_range`] (a slider of several heads,
//! each a fader); the inspector's rows are built from them (the census in `bind/census.rs`
//! lists what is not yet). The stepped ones: [`Tangents::bound_switch`] (`ui::switch`, on/off),
//! [`Tangents::bound_segments`] (a choice: segments, a group, a chooser's menu; a click is a
//! [`BoundInput::Pick`], a right click anywhere on it the move menu), [`Tangents::bound_toggle`]
//! (an LED toggle: a choice of two); driven, the option it sounds as is lit in the accent and
//! its own setting marked quietly (`controls::Mark`). Auto-automate keeps them in whole steps
//! (see `model::autoauto`). [`Tangents::bound_stepper`]: a stepper's − and +
//! ([`BoundInput::Step`]). Each gives, by construction:
//! its readout; the driven value while rows (or a loop being tried) act on it, with its own
//! setting as a quiet mark drawn in the control's own canvas (the widget tree keeps its shape);
//! a double-click resets it; shift is finer; the wheel steps; a press to its release is one undo
//! step; a right click opens the move menu; pick mode outlines it; tips; lit when something was
//! just applied to it (see `lit`).

use crate::ui::theme::Typeset as _;
use super::autoauto::{HostAt, Touch};
use super::{Message, Tangents};
use crate::model::binding::{Axis, Binding, Drive, Spec};
use crate::model::chord_params::ChordParam;
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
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
    Xy(XyInput),
    /// A switch's.
    Switch(SwitchInput),
    /// A stepper's − or +.
    Step(i8),
    /// A choice picked (segments).
    Pick(usize),
    /// A right click on a control with no input of its own for it (segments, a stepper).
    Context(Spot),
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
            BoundInput::Knob(KnobInput::Context(_))
            | BoundInput::Xy(XyInput::Context(_))
            | BoundInput::Switch(SwitchInput::Context(_))
            | BoundInput::Context(_) => None,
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
            BoundInput::Knob(KnobInput::Step { .. }) | BoundInput::Step(_) | BoundInput::Pick(_) => Some(Touch::Wheel),
            // A switch: its press switches it, held to its release (a stepped capture).
            BoundInput::Switch(SwitchInput::Press | SwitchInput::Hold(true)) => Some(Touch::Press),
            BoundInput::Switch(SwitchInput::Release | SwitchInput::Hold(false)) => Some(Touch::Release),
            _ => None,
        }
    }

    /// Where its right click was (the move menu opens there).
    pub fn spot(&self) -> Option<Spot> {
        match self.input {
            BoundInput::Knob(KnobInput::Context(s))
            | BoundInput::Xy(XyInput::Context(s))
            | BoundInput::Switch(SwitchInput::Context(s))
            | BoundInput::Context(s) => Some(s),
            _ => None,
        }
    }

    /// Whether it is a click, a change with no release to wait for (a choice picked, a step).
    pub fn click(&self) -> bool {
        matches!(self.input, BoundInput::Pick(_) | BoundInput::Step(_))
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
    /// A chord setting that changes in steps (see `chord_auto`).
    Stepped,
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
    /// The lane point the held control wrote last (while playing, the next replaces the points
    /// between, as a fader's do: see `edit::knob`).
    last_point: Option<i64>,
}

impl BindState {
    /// Whether a bound control is held.
    pub fn held(&self) -> bool {
        self.drag.is_some()
    }
}

/// How a lying slider sits in its row (see [`Tangents::bound_hslider`]): its name's width, room
/// between the name and the slider (for something drawn there, as the anchor picker is), the
/// readout's width, the row's height; whether a readout longer than its width is cut short with
/// "…" (`cut`: a name, as tg-mid's patch; else it shows whole).
#[derive(Clone, Copy, Debug)]
pub struct SliderLook {
    pub label_w: f32,
    pub lead: f32,
    pub value_w: f32,
    pub height: f32,
    pub gap: f32,
    pub cut: bool,
    /// Its name above it, the readout on the name's line (right-aligned), the slider under them
    /// across the whole width (a narrow panel's: the canvas selection's, see `shape_panel`);
    /// `height` is both lines', and the widths are not used.
    pub stacked: bool,
}

impl Tangents {
    /// How `t` is read and written.
    pub(super) fn io_kind(&self, t: &Target) -> IoKind {
        match t.what {
            What::ShapeXf { .. } => IoKind::Rendered,
            What::Chord | What::Part => IoKind::Selector,
            What::ChordSet { param } if !param.per_note() => IoKind::Stepped,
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
            What::Physics { param, .. } => soundcraft_mix::physics::Param::from_index(*param).map(Spec::of_physics),
            What::ChordSet { param } => {
                let unit = if *param == ChordParam::Depth { "%" } else { "" };
                Some(Spec::of_range(param.range(), f64::from(param.of(&crate::model::chords::Field::default())), 0, unit))
            }
            What::Gain => self.resolve_target(t).ok().map(|_| Spec::of_gain()),
            What::Volume | What::Send { .. } | What::Pan | What::Velocity { .. } | What::Variance { .. } | What::AuxSolo | What::RowMute { .. } | What::BendRange => {
                let range = self.resolve_target(t).ok()?.range;
                let (default, decimals, unit) = match t.what {
                    What::Volume | What::Send { .. } => (0.0, 1, "db"),
                    What::Pan => (0.0, 2, ""),
                    What::AuxSolo | What::RowMute { .. } => (0.0, 0, ""),
                    What::BendRange => (f64::from(soundcraft_mix::BEND_RANGE_DEFAULT), 0, "st"),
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
            // A physics setting: the rows on it at the playhead (see `physics`).
            (IoKind::Baked, What::Physics { owner, param }) => {
                let v = self.physics_shown(*owner, *param)?;
                Some((f64::from(v), if self.live_on(t) { Drive::Controller } else { Drive::Rows }))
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
            match (self.io_kind(t), &t.what) {
                (IoKind::Rendered, What::ShapeXf { shape, field }) => {
                    if let Some(s) = shapes.iter_mut().find(|s| s.id == *shape) {
                        *s = shape_xf::shape_with(s, *field, *v);
                    }
                }
                (IoKind::Engine, What::Param { slot, param }) => self.write_param(t.track, slot, param, *v as f32, key)?,
                (IoKind::Engine, What::BendRange) => self.studio.set_bend_range(key, soundcraft_engine::model::TrackId(t.track), *v)?,
                (IoKind::Engine, What::Gain) => self.studio.set_gain(key, soundcraft_engine::model::TrackId(t.track), *v)?,
                // The others are still written by their controls' own messages.
                _ => {}
            }
        }
        if shapes == self.canvas.shapes {
            return Ok(());
        }
        self.commit(key, mark, shapes)
    }

    /// Parameter `id` (in `slot`) of track `track` set to `v` within gesture `key`: an
    /// instrument's automated parameter gets a lane point at the playhead instead (replacing,
    /// while playing, the points since the last one written; during a take it is set, as a
    /// fader's: see `edit::knob`); otherwise the studio's setters.
    fn write_param(&mut self, track: u64, slot: &Slot, id: &str, v: f32, key: &str) -> crate::studio::Res<()> {
        let t = soundcraft_engine::model::TrackId(track);
        match slot {
            Slot::Instrument => {
                if !self.movement.taking() && self.studio.automated(t).iter().any(|a| a == id) {
                    let at = self.write_at();
                    let from = if self.player.is_playing() { self.bind.last_point } else { None };
                    self.studio.write_point_of(key, t, id, at, v, from)?;
                    self.bind.last_point = Some(at);
                    return Ok(());
                }
                self.studio.set_param_of(key, t, id, v)
            }
            Slot::Insert { slot, .. } => {
                let ch = self.channel_of_track(t).ok_or_else(|| "no such channel".to_string())?;
                self.studio.set_fx_param(key, ch, usize::from(*slot), id, v)
            }
        }
    }

    /// A bound control's message (see the module notes).
    pub(super) fn bound_msg(&mut self, e: BoundEvent) -> Task<Message> {
        if let Some(apply) = e.apply {
            return self.handle(*apply);
        }
        let BoundInput::Knob(input) = e.input else { return Task::none() };
        // A physics setting: baked into its ball's path (see `physics`).
        if let Some(What::Physics { owner, param }) = e.axes.first().and_then(|a| a.first()).map(|t| &t.what)
            && let Some(p) = soundcraft_mix::physics::Param::from_index(*param)
        {
            self.physics_knob(*owner, p, input);
            return Task::none();
        }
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
        self.bind.last_point = None;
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

    /// `f` lying down across its place, wired to `b` (its input as [`Self::bound_hslider`]'s).
    pub(super) fn bound_lying<'a>(&'a self, b: &Binding, host: Option<HostAt>, mut f: Fader) -> Element<'a, Message> {
        let axes = b.targets();
        let lit = self.lit_control(&axes);
        f.horizontal = true;
        f.fill = true;
        f.set_mark = b.axes.first().and_then(crate::model::binding::Axis::set_mark);
        let msg =
            move |input: KnobInput| Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(input), host: host.clone(), apply: None }));
        Self::lit_box(self.pickable(fader::view(f, msg)), lit)
    }

    /// A lying slider in a row: its name (a double-click on it resets), the app's lying fader
    /// (the driven value while driven, its own setting as a quiet mark; double-click resets,
    /// shift is finer, the wheel steps, a right click opens the move menu, pick mode outlines
    /// it), and its readout (a double-click on it resets too). Its messages carry `host`.
    pub(super) fn bound_hslider<'a>(&'a self, b: &Binding, host: Option<HostAt>, look: SliderLook) -> Element<'a, Message> {
        let Some(a) = b.axes.first() else { return iced::widget::Space::new().into() };
        let reset =
            Message::Bound(Box::new(BoundEvent { axes: b.targets(), input: BoundInput::Knob(KnobInput::Reset), host: host.clone(), apply: None }));
        let mut f = Fader::new(a.travel(), a.readout());
        f.height = if look.stacked { look.height - super::shape_panel::HEAD_H } else { (look.height - 6.0).max(12.0) };
        f.origin = a.spec.norm(a.spec.default).min(a.spec.norm(a.spec.value(0.0)));
        let slider = self.bound_lying(b, host, f);
        let name = text(b.label.clone()).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let name: Element<'a, Message> = if look.stacked {
            mouse_area(name).on_double_click(reset.clone()).into()
        } else {
            mouse_area(container(name).width(look.label_w)).on_double_click(reset.clone()).into()
        };
        let name = match b.tip {
            Some(t) => crate::ui::audio_header::tip(name, t),
            None => name,
        };
        let colour = if a.driven.is_some() { theme::accent() } else { theme::text() };
        let readout = if look.cut { crate::ui::toolbar::cut_in(&a.readout(), look.value_w, |s| crate::ui::theme::text_w(s, crate::ui::theme::CAPTION)) } else { a.readout() };
        if look.stacked {
            // (The name's box is the line's rest: a double-click anywhere on it resets.)
            let head = super::shape_panel::HEAD_H;
            let value = mouse_area(text(readout).type_size(theme::CAPTION).color(colour).wrapping(text::Wrapping::None)).on_double_click(reset);
            let top = row![container(name).width(Length::Fill).clip(true), value].spacing(6).align_y(Alignment::Center).height(head);
            return iced::widget::column![top, container(slider).width(Length::Fill).height(look.height - head).align_y(Alignment::Center)].height(look.height).into();
        }
        let value = mouse_area(container(text(readout).type_size(theme::CAPTION).color(colour).wrapping(text::Wrapping::None)).align_right(look.value_w)).on_double_click(reset);
        let mut r = row![name];
        if look.lead > 0.0 {
            r = r.push(iced::widget::Space::new().width((look.lead - look.gap).max(0.0)));
        }
        r.push(container(slider).width(Length::Fill).align_y(Alignment::Center)).push(value).spacing(look.gap).align_y(Alignment::Center).height(look.height).into()
    }

    /// Parameter `id` of channel `ch`'s instrument (a drum channel's: its drum track's) as a
    /// matrix target, read as the hotspots panel reads a channel (see `hotspots::scope_tracks`).
    pub(super) fn inst_target(&self, ch: Channel, id: &str) -> Target {
        let (synth, drums) = self.scope_tracks(ch);
        let track = if matches!(ch, Channel::Drums | Channel::DrumTrack(_)) { drums } else { synth };
        param_target(track.0, id)
    }

    /// Parameter `id` of channel `ch`'s effect in `slot` as a matrix target (None: no effect
    /// there).
    pub(super) fn fx_target(&self, ch: Channel, slot: usize, id: &str) -> Option<Target> {
        let track = self.studio.channel_track(ch)?.0;
        let plugin = self.studio.insert(ch, slot)?.plugin;
        Some(Target { track, what: What::Param { slot: Slot::Insert { slot: u8::try_from(slot).ok()?, plugin }, param: id.to_string() } })
    }

    /// The axes of `ch`'s instrument's parameters `ids`, one each.
    pub(super) fn inst_axes(&self, ch: Channel, ids: &[&str]) -> Vec<Vec<Target>> {
        ids.iter().map(|id| vec![self.inst_target(ch, id)]).collect()
    }

    /// The axes of the parameters `ids` of `ch`'s effect in `slot`, one each (none at all when
    /// the effect is not there: the control has no targets).
    pub(super) fn fx_axes(&self, ch: Channel, slot: usize, ids: &[&str]) -> Vec<Vec<Target>> {
        ids.iter().map(|id| self.fx_target(ch, slot, id).map(|t| vec![t])).collect::<Option<Vec<_>>>().unwrap_or_default()
    }

    /// While the first target of `axes` is driven: where its own setting is (travel), for a
    /// fader's quiet mark.
    fn driven_mark(&self, axes: &[Vec<Target>]) -> Option<f32> {
        let t = axes.first()?.first()?;
        self.read_shown(t)?;
        Some(self.spec_of(t)?.norm(self.read_base(t)?))
    }

    /// An upright fader (or any `ui::fader`) as a bound control on `axes`: `f` as its caller
    /// draws it (its look, its readout); while driven, its own setting as a quiet mark (unless
    /// it has one); pick mode outlines it. Its inputs go as [`Message::Bound`] (so it has the
    /// move menu, pick mode, auto-automate, the hand), each carrying `apply` of it, the edit
    /// itself (the studio's setters, a lane's points at the playhead: see `edit::knob`).
    pub(super) fn bound_fader<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        mut f: Fader,
        apply: impl Fn(KnobInput) -> Message + 'a,
    ) -> Element<'a, Message> {
        if f.set_mark.is_none() {
            f.set_mark = self.driven_mark(&axes);
        }
        let lit = self.lit_control(&axes);
        let msg = move |input: KnobInput| {
            Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(input), host: host.clone(), apply: Some(Box::new(apply(input))) }))
        };
        Self::lit_box(self.pickable(fader::view(f, msg)), lit)
    }

    /// Any control that speaks the knob's language (`ui::pan`'s bead) as a bound control on
    /// `axes`: `draw` makes it with the input mapping it is given; pick mode outlines it. As
    /// [`Self::bound_fader`], each input carries `apply` of it.
    pub(super) fn bound_knob<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        draw: impl FnOnce(KnobOn<'a>) -> Element<'a, Message>,
        apply: impl Fn(KnobInput) -> Message + 'a,
    ) -> Element<'a, Message> {
        let lit = self.lit_control(&axes);
        let msg = move |input: KnobInput| {
            Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Knob(input), host: host.clone(), apply: Some(Box::new(apply(input))) }))
        };
        Self::lit_box(self.pickable(draw(Box::new(msg))), lit)
    }

    /// A device parameter's bar (`ui::device_bar`) as a bound control on `axes`: its inputs as
    /// a fader's (a press, a move, the let go, a right click: what the move menu, pick mode and
    /// auto-automate read), each carrying `apply` of the bar's own input (the value it sets: a
    /// bar sets where it is pressed). Pick mode outlines it.
    pub(super) fn bound_bar<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        bar: Element<'a, crate::ui::device_bar::BarInput>,
        apply: impl Fn(crate::ui::device_bar::BarInput) -> Message + 'a,
    ) -> Element<'a, Message> {
        let lit = self.lit_control(&axes);
        Self::lit_box(self.pickable(bar.map(move |i| bar_msg(axes.clone(), host.clone(), i, apply(i)))), lit)
    }

    /// An xy pad (any of the app's: `ui::xy`, `ui::synth_pads`, the effects' pads) as a bound
    /// control on `axes` (across, then up): `draw` makes the pad with the input mapping it is
    /// given; pick mode outlines it. As [`Self::bound_fader`], each input carries `apply` of it.
    pub(super) fn bound_pad<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        draw: impl FnOnce(PadOn<'a>) -> Element<'a, Message>,
        apply: impl Fn(XyInput) -> Message + 'a,
    ) -> Element<'a, Message> {
        let over = self.pad_target_boxes(&axes);
        let lit = self.lit_control(&axes);
        let msg = move |input: XyInput| {
            Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Xy(input), host: host.clone(), apply: Some(Box::new(apply(input))) }))
        };
        // Always a stack, the pad its first layer and as big as it: the pad keeps its state
        // when pick mode comes and goes.
        let pad = Self::lit_box(self.pickable(draw(Box::new(msg))), lit);
        let size = pad.as_widget().size();
        iced::widget::stack![pad, over].width(size.width).height(size.height).into()
    }

    /// In pick mode, over a pad on `axes`: a box for its x parameter and one for its y, each
    /// with the parameter's name, a click connecting the shape (or the physics tangent) picked
    /// for to that parameter alone, as a click on a slider does. Only the axes the matrix
    /// reaches get a box. Outside pick mode (and while a pad pressed beside the boxes asks for
    /// its axis in the hint): nothing.
    fn pad_target_boxes<'a>(&self, axes: &[Vec<Target>]) -> Element<'a, Message> {
        let Some(shape) = self.ctx.picking.filter(|_| self.ctx.axes.is_empty()) else { return iced::widget::Space::new().into() };
        let offers = self.matrix_offers();
        let mut col = iced::widget::Column::new().spacing(PAD_BOX_GAP).padding(PAD_BOX_GAP).width(Length::Fill).height(Length::Fill);
        for (i, axis) in axes.iter().enumerate() {
            let Some(o) = axis.first().and_then(|t| offers.iter().find(|o| &o.target == t)) else { continue };
            let words = text(axis_word(i, axes.len(), " · ", &o.param.to_lowercase())).type_size(theme::CAPTION).color(theme::text()).wrapping(text::Wrapping::None);
            let b = iced::widget::button(container(words).center(Length::Fill).clip(true))
                .width(Length::Fill)
                .height(Length::FillPortion(1))
                .padding([0, 2])
                .style(pad_box)
                .on_press(Message::Ctx(super::context::CtxMsg::Connect(shape, axis.clone())));
            col = col.push(b);
        }
        col.into()
    }

    /// A slider of several heads (`ui::range`, tg-piano's dynamic range) as bound controls: head
    /// h a fader on `heads[h]` (as [`Self::bound_fader`]), its inputs as a fader's, each carrying
    /// `apply` of the head and its input. Pick mode outlines it.
    pub(super) fn bound_range<'a>(
        &'a self,
        heads: Vec<Vec<Vec<Target>>>,
        host: Option<HostAt>,
        r: crate::ui::range::Range,
        apply: impl Fn(usize, KnobInput) -> Message + 'a,
    ) -> Element<'a, Message> {
        use crate::ui::range::RangeInput;
        let lit = self.lit_control(heads.iter().flatten());
        let msg = move |input: RangeInput| {
            let (head, input) = match input {
                RangeInput::Begin(h) => (h, KnobInput::Begin),
                RangeInput::Drag(h, dn) => (h, KnobInput::Drag { dy: -dn * fader::DRAG_RANGE_PX, fine: false }),
                RangeInput::End(h) => (h, KnobInput::End),
                RangeInput::Reset(h) => (h, KnobInput::Reset),
                RangeInput::Context(h, spot) => (h, KnobInput::Context(spot)),
            };
            let axes = heads.get(head).or(heads.first()).cloned().unwrap_or_default();
            Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Knob(input), host: host.clone(), apply: Some(Box::new(apply(head, input))) }))
        };
        Self::lit_box(self.pickable(crate::ui::range::view(r, msg)), lit)
    }

    /// An on/off switch (`ui::switch`) as a bound control on `axes`: `sw` as its caller draws it
    /// (driven too while anything drives its first target); pick mode outlines it. Its inputs go
    /// as [`Message::Bound`] ([`BoundInput::Switch`]: the move menu, pick mode, the hand, a
    /// stepped auto-automate capture under `host`), each carrying `apply` of it, the edit.
    pub(super) fn bound_switch<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        mut sw: crate::ui::switch::Switch,
        apply: impl Fn(SwitchInput) -> Message + 'a,
    ) -> Element<'a, Message> {
        use crate::ui::switch;
        sw.driven |= axes.first().and_then(|a| a.first()).is_some_and(|t| self.read_shown(t).is_some());
        let c: Element<'a, SwitchInput> = iced::widget::canvas(sw).width(switch::WIDTH).height(switch::HEIGHT).into();
        let lit = self.lit_control(&axes);
        Self::lit_box(self.pickable(c.map(move |i| switch_msg(axes.clone(), host.clone(), i, apply(i)))), lit)
    }

    /// `body` as a button that is on while it is held, a bound control on `axes`: pressed and let
    /// go ([`SwitchInput::Hold`]; let go too where the pointer leaves it `held`), each carrying
    /// `apply` of it; a right click opens the move menu. Pick mode outlines it.
    pub(super) fn bound_hold<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        held: bool,
        body: Element<'a, Message>,
        apply: impl Fn(bool) -> Message + 'a,
    ) -> Element<'a, Message> {
        let lit = self.lit_control(&axes);
        let msg = |on: bool| switch_msg(axes.clone(), host.clone(), SwitchInput::Hold(on), apply(on));
        let mut area = iced::widget::mouse_area(body).on_press(msg(true)).on_release(msg(false)).interaction(iced::mouse::Interaction::Pointer);
        if held {
            area = area.on_exit(msg(false));
        }
        Self::lit_box(self.pickable(context_menu(area.into(), axes, host)), lit)
    }

    /// While the first target of `axes` is driven: the whole step it is on (0 …: a choice's
    /// option), for a stepped control to show.
    pub(super) fn driven_step(&self, axes: &[Vec<Target>]) -> Option<usize> {
        let t = axes.first()?.first()?;
        let spec = self.spec_of(t)?;
        let (v, _) = self.read_shown(t)?;
        let k = (v - spec.value(0.0)).round();
        (k >= 0.0).then_some(k as usize)
    }

    /// A choice in segments (the waves' icons, a `controls::group`) as a bound control on
    /// `axes`: `draw` makes it, given the option it sounds as while driven (None: not driven;
    /// it lights that one and marks its own setting quietly, see `controls::Mark`) and the
    /// message of picking option i. A pick goes as [`Message::Bound`] ([`BoundInput::Pick`]:
    /// pick mode, a stepped auto-automate capture under `host`), carrying `apply` of it, the
    /// edit; a right click on it opens the move menu. Pick mode outlines it.
    pub(super) fn bound_segments<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        draw: impl FnOnce(Option<usize>, SegOn<'a>) -> Element<'a, Message>,
        apply: impl Fn(usize) -> Message + 'a,
    ) -> Element<'a, Message> {
        let driven = self.driven_step(&axes);
        let lit = self.lit_control(&axes);
        let (axes2, host2) = (axes.clone(), host.clone());
        let pick = move |i: usize| Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Pick(i), host: host.clone(), apply: Some(Box::new(apply(i))) }));
        let body = draw(driven, Box::new(pick));
        Self::lit_box(self.pickable(context_menu(body, axes2, host2)), lit)
    }

    /// An on/off toggle that is clicked (`controls::toggle`, an LED button) as a bound control
    /// on `axes`: a choice of two (see [`Self::bound_segments`]). `draw` makes it, given whether
    /// it is on as it sounds, its mark (driven: `controls::Mark::Driven`) and the message of its
    /// click (its own setting switched); `own` is its own setting; `apply` the edit of option 0
    /// (off) or 1 (on).
    pub(super) fn bound_toggle<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        own: bool,
        draw: impl FnOnce(bool, crate::ui::controls::Mark, Message) -> Element<'a, Message>,
        apply: impl Fn(usize) -> Message + 'a,
    ) -> Element<'a, Message> {
        use crate::ui::controls::Mark;
        self.bound_segments(
            axes,
            host,
            move |driven, pick| {
                let on = driven.map_or(own, |k| k >= 1);
                draw(on, if driven.is_some() { Mark::Driven } else { Mark::None }, pick(usize::from(!own)))
            },
            apply,
        )
    }

    /// A stepper as a bound control on `axes`: `draw` makes it with the message of a step down
    /// (-1) or up (1) it is given, each carrying `apply` of it, the edit; a right click on it
    /// opens the move menu. Pick mode outlines it.
    pub(super) fn bound_stepper<'a>(
        &'a self,
        axes: Vec<Vec<Target>>,
        host: Option<HostAt>,
        draw: impl FnOnce(StepOn<'a>) -> Element<'a, Message>,
        apply: impl Fn(i8) -> Message + 'a,
    ) -> Element<'a, Message> {
        let lit = self.lit_control(&axes);
        let (axes2, host2) = (axes.clone(), host.clone());
        let step = move |by: i8| Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Step(by), host: host.clone(), apply: Some(Box::new(apply(by))) }));
        let body = draw(Box::new(step));
        Self::lit_box(self.pickable(context_menu(body, axes2, host2)), lit)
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

/// The room round and between a pad's target boxes (see [`Tangents::pad_target_boxes`]).
const PAD_BOX_GAP: f32 = 3.0;

/// A pad's target box in pick mode: the pad dimmed behind it, outlined in the accent (pick
/// mode's outline), lit under the pointer.
fn pad_box(_: &iced::Theme, status: iced::widget::button::Status) -> iced::widget::button::Style {
    use iced::widget::button::{Status, Style};
    let hot = matches!(status, Status::Hovered | Status::Pressed);
    let back = theme::fade(theme::background(), 0.8);
    Style {
        background: Some(iced::Background::Color(if hot { theme::over(theme::fade(theme::accent(), 0.3), back) } else { back })),
        text_color: theme::text(),
        border: iced::Border { color: theme::fade(theme::accent(), if hot { 1.0 } else { 0.7 }), width: 1.0, radius: 4.0.into() },
        ..Style::default()
    }
}

/// A bound pad's input mapping, as its builder gives it to the pad drawn.
pub(super) type PadOn<'a> = Box<dyn Fn(XyInput) -> Message + 'a>;

/// A device bar's input `i` as a bound control's message (see [`Tangents::bound_bar`]), its edit
/// `apply`.
pub(crate) fn bar_msg(axes: Vec<Vec<Target>>, host: Option<HostAt>, i: crate::ui::device_bar::BarInput, apply: Message) -> Message {
    use crate::ui::device_bar::BarInput;
    let input = match i {
        BarInput::Begin(_) => KnobInput::Begin,
        // A move: the bar sets the value itself (`apply`); this says only that it moved.
        BarInput::Move(_) => KnobInput::Drag { dy: 0.0, fine: false },
        BarInput::End => KnobInput::End,
        BarInput::Context(s) => KnobInput::Context(s),
    };
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Knob(input), host, apply: Some(Box::new(apply)) }))
}

/// A switch's input `i` as a bound control's message (see [`Tangents::bound_switch`]), its edit
/// `apply`.
pub(crate) fn switch_msg(axes: Vec<Vec<Target>>, host: Option<HostAt>, i: SwitchInput, apply: Message) -> Message {
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Switch(i), host, apply: Some(Box::new(apply)) }))
}

/// Main's aux solo switch: its input `i` (the hold key's too, with no host: a key is not
/// auto-automated) as a bound control's message.
pub(crate) fn aux_switch(a: &Tangents, i: SwitchInput, host: Option<HostAt>) -> Message {
    let axes = a.aux_solo_target().map(|t| vec![vec![t]]).unwrap_or_default();
    switch_msg(axes, host, i, Message::Mix(super::mixer::MixMsg::AuxSolo(i)))
}

/// A pad-like control's input `input` that is no pad (a mark dragged on a floating contraption) as
/// a bound pad's message on `axes`, its edit `apply`.
pub(super) fn mark_msg(axes: Vec<Vec<Target>>, input: XyInput, apply: Message) -> Message {
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Xy(input), host: None, apply: Some(Box::new(apply)) }))
}

/// A bound choice's pick mapping (see [`Tangents::bound_segments`]).
pub(super) type SegOn<'a> = Box<dyn Fn(usize) -> Message + 'a>;

/// Axis `i` of a pad's `n`, by the name of what it moves: "x · cutoff", "y · resonance" (a control
/// panel's pad may move more, or one of the two alone: then the name says it).
pub(super) fn axis_word(i: usize, n: usize, by: &str, name: &str) -> String {
    match (n, i) {
        (2, 0) => format!("x{by}{name}"),
        (2, 1) => format!("y{by}{name}"),
        _ => name.to_string(),
    }
}

/// A bound stepper's step mapping (see [`Tangents::bound_stepper`]).
pub(super) type StepOn<'a> = Box<dyn Fn(i8) -> Message + 'a>;

/// `body` with a right click on it as a bound control's on `axes` (the move menu opens there).
fn context_menu<'a>(body: Element<'a, Message>, axes: Vec<Vec<Target>>, host: Option<HostAt>) -> Element<'a, Message> {
    crate::ui::context_area::context_area(body, move |at| {
        let spot = Spot { at, bounds: iced::Rectangle::new(at, iced::Size::new(1.0, 1.0)) };
        Message::Bound(Box::new(BoundEvent { axes: axes.clone(), input: BoundInput::Context(spot), host: host.clone(), apply: None }))
    })
    .into()
}

/// A bound knob-speaking control's input mapping (see [`Tangents::bound_knob`]).
pub(super) type KnobOn<'a> = Box<dyn Fn(KnobInput) -> Message + 'a>;

impl Tangents {
    /// Channel `ch`'s level as one axis (none: no track behind it).
    pub(super) fn volume_axes(&self, ch: Channel) -> Vec<Vec<Target>> {
        self.studio.channel_track(ch).map(|t| vec![vec![Target { track: t.0, what: What::Volume }]]).unwrap_or_default()
    }

    /// Channel `ch`'s pan as one axis.
    pub(super) fn pan_axes(&self, ch: Channel) -> Vec<Vec<Target>> {
        self.studio.channel_track(ch).map(|t| vec![vec![Target { track: t.0, what: What::Pan }]]).unwrap_or_default()
    }

    /// Channel `ch`'s sends pad: send a across, send b up.
    pub(super) fn sends_axes(&self, ch: Channel) -> Vec<Vec<Target>> {
        self.studio
            .channel_track(ch)
            .map(|t| (0..2).map(|n| vec![Target { track: t.0, what: What::Send { n } }]).collect())
            .unwrap_or_default()
    }

    /// Channel `ch`'s mixer strip as a host (see `autoauto::RowAt::strip`).
    pub(super) fn strip_host(&self, ch: Channel) -> HostAt {
        super::autoauto::RowAt::strip(&self.chan_key(ch), ch)
    }

    /// The inspector head's sends pad of `ch` as a host (its lane opens under the head).
    pub(super) fn sends_host(&self, ch: Channel) -> HostAt {
        super::autoauto::RowAt::place(&format!("sends {}", self.chan_key(ch)), ch)
    }
}

/// Channel `ch`'s volume fader on its mixer strip: its input `input` as the strip sends it.
pub(crate) fn strip_volume(a: &Tangents, ch: Channel, input: KnobInput) -> Message {
    let apply = Message::Mix(super::mixer::MixMsg::Volume(ch, input));
    Message::Bound(Box::new(BoundEvent { axes: a.volume_axes(ch), input: BoundInput::Knob(input), host: Some(a.strip_host(ch)), apply: Some(Box::new(apply)) }))
}

/// Channel `ch`'s pan bead on its mixer strip: its input as the strip sends it.
pub(crate) fn strip_pan(a: &Tangents, ch: Channel, input: KnobInput) -> Message {
    let apply = Message::Mix(super::mixer::MixMsg::Pan(ch, input));
    Message::Bound(Box::new(BoundEvent { axes: a.pan_axes(ch), input: BoundInput::Knob(input), host: Some(a.strip_host(ch)), apply: Some(Box::new(apply)) }))
}

/// Channel `ch`'s pan popover's slider: its input as the popover sends it (for tests).
#[cfg(test)]
pub(crate) fn popover_pan(a: &Tangents, ch: Channel, input: KnobInput) -> Message {
    let apply = Message::Mix(super::mixer::MixMsg::PanBig(ch, input));
    Message::Bound(Box::new(BoundEvent { axes: a.pan_axes(ch), input: BoundInput::Knob(input), host: Some(a.strip_host(ch)), apply: Some(Box::new(apply)) }))
}

/// Channel `ch`'s sends pad in the inspector head: its input as the pad sends it (for tests).
#[cfg(test)]
pub(crate) fn sends_pad(a: &Tangents, ch: Channel, input: XyInput) -> Message {
    let apply = Message::Mix(super::mixer::MixMsg::Sends(ch, input));
    Message::Bound(Box::new(BoundEvent { axes: a.sends_axes(ch), input: BoundInput::Xy(input), host: Some(a.sends_host(ch)), apply: Some(Box::new(apply)) }))
}

/// Parameter `id` of the instrument on track `track` as a matrix target.
pub(super) fn param_target(track: u64, id: &str) -> Target {
    Target { track, what: What::Param { slot: Slot::Instrument, param: id.to_string() } }
}

/// `m`'s bound event: its own, or the one the hotspots panel's `Via` carries.
pub(super) fn bound_in(m: &Message) -> Option<&BoundEvent> {
    match m {
        Message::Bound(e) => Some(e),
        Message::Hot(super::hotspots::HotMsg::Via(_, inner)) => bound_in(inner),
        _ => None,
    }
}

/// A bound fader's press on `axes`, with no edit: what the views read its driven value by
/// (`movement::moved_or`).
pub(super) fn knob_press(axes: Vec<Vec<Target>>) -> Message {
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Knob(KnobInput::Begin), host: None, apply: None }))
}

/// A bound pad's press on `axes` (across, then up), with no edit: what the views read its
/// driven value and its route by (`movement::moved_or`, `xy_route::pad_glide`).
pub(super) fn pad_press(axes: Vec<Vec<Target>>) -> Message {
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Xy(XyInput::Begin(None)), host: None, apply: None }))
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

/// The edit a bound control's message carries (`apply`), else the message itself: what the
/// tests that find a control by its domain message look at (for tests).
#[cfg(test)]
pub(crate) fn applied(m: &Message) -> &Message {
    match m {
        Message::Bound(e) => e.apply.as_deref().unwrap_or(m),
        _ => m,
    }
}

/// The inspected instrument's fader on parameter `id`: its input `input` as the inspector sends
/// it (a bound control, its edit the knob's; for tests and the look-only instance).
pub(crate) fn inst_knob(a: &Tangents, id: &'static str, input: KnobInput) -> Message {
    let axes = a.inst_axes(a.tab(), &[id]);
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Knob(input), host: None, apply: Some(Box::new(Message::Knob(crate::ui::knob::KnobEvent { id, input }))) }))
}

/// The inspected instrument's pad `which`: its input as the inspector sends it (for tests).
#[cfg(test)]
pub(crate) fn inst_pad(a: &Tangents, which: crate::ui::synth_pads::Which, input: XyInput) -> Message {
    let axes = a.inst_axes(a.tab(), &which.ids());
    Message::Bound(Box::new(BoundEvent { axes, input: BoundInput::Xy(input), host: None, apply: Some(Box::new(Message::SynthPad(which, input))) }))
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
mod census;
#[cfg(test)]
mod pad_target_tests;
#[cfg(test)]
mod strip_tests;
#[cfg(test)]
pub(super) mod step_tests;
#[cfg(test)]
mod tests;
