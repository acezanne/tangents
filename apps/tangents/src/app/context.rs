//! The arrangement's context menu and the modulation pick mode.
//!
//! A right click on the arrangement (the editors and the space around them; not the rail, the
//! panel, the toolbar or a dialog) opens a menu at the pointer: the drawing tools (and the wave
//! tool's kinds), then the three new-track entries of the rail's "+", then, on a canvas shape,
//! its modulation (the matrix rows it drives: a line opens the matrix window on that row, its
//! LED bypasses it, × removes it; "add modulation target") and what can be done to a made shape
//! (a new variation of a random or perlin wave, "reset shape" for a distorted one, "make plain
//! shape"). A drum hit with variations keeps its own variation menu instead; escape, a click
//! away or choosing closes it.
//!
//! "Add modulation target" starts *pick mode*: the next press on a fader, slider, knob or xy pad
//! (mixer, inspector, synth pane, effect panels including tg-brick's and tg-tune's pads, the
//! variance pad, the sends pad, a chord block or a part block: the chord or the part as a
//! selector, see `chord_drive`) connects the shape to it instead of moving it: a new matrix row
//! (the standard transformer at its defaults, the full range), one undo step; the matrix window
//! opens on it. An xy pad asks which axis (x, y or both) in the hint. Escape or a right click cancels; no
//! other key acts meanwhile. Which control is which target is [`Tangents::control_targets`]:
//! the matrix's own targets (`matrix_offers`), so a control the matrix cannot reach is not
//! taken.

use super::matrix::Offer;
use super::matrix_window::MatrixMsg;
use super::mixer::{self, MixMsg};
use super::variance::VarianceMsg;
use super::{Message, Tangents};
use crate::model::matrix::{Slot, Source, Target, What};
use crate::model::mix::Channel;
use crate::model::shapes::{self, Shape};
use crate::model::wave::WaveKind;
use crate::state::CANVAS_TOOLS;
use crate::ui::icons::icon;
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::menu;
use crate::ui::theme::{self, TEXT_SM};
use crate::ui::xy::XyInput;
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Element, Length, Point, Task};

/// The menu's width.
const MENU_W: f32 = 250.0;
/// The longest target name shown in the modulation list (characters).
const NAME_MAX: usize = 30;

#[derive(Default)]
pub struct CtxState {
    pub menu: Option<CtxMenu>,
    /// Pick mode: the canvas shape (by index) a target is being picked for.
    pub picking: Option<usize>,
    /// The press pick mode took: the control's drag and release that follow do nothing.
    swallow: bool,
    /// An xy pad pressed in pick mode: its axes (label, target), to choose from in the hint.
    pub axes: Vec<(String, Target)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CtxMenu {
    /// Where it opened, in the window.
    pub at: Point,
    pub kind: MenuKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// The arrangement's menu; on a canvas shape (by index), its sections too.
    Arrange { shape: Option<usize> },
}

#[derive(Clone, Debug)]
pub enum CtxMsg {
    /// A right click that nothing else took, at this place in the window.
    Open(Point),
    Close,
    /// A menu entry: the menu closes, then this happens.
    Do(Box<Message>),
    /// A line of the modulation list: the matrix window, on that row.
    ShowRow(u64),
    /// "Add modulation target" for canvas shape `i`.
    AddTarget(usize),
    /// Connects canvas shape `i` to these targets (one row).
    Connect(usize, Vec<Target>),
    /// A random or perlin wave's next variation; a made shape plain; a distorted one undistorted.
    Variation(usize),
    Plain(usize),
    Reset(usize),
    /// The selected shapes onto instrument `inst` as notes (a modulation curve among them
    /// plays notes again), or (`None`) made modulation curves (see `Shape::mod_curve`).
    Layer(Option<usize>),
    /// The selected shapes out of their group (see `groups`).
    Ungroup,
}

pub(super) fn wrap(m: Message) -> Message {
    Message::Ctx(CtxMsg::Do(Box::new(m)))
}

/// A name cut to `max` characters (an ellipsis in the middle keeps both ends readable).
pub(super) fn short(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max / 2).collect();
    let tail: String = s.chars().skip(n - (max - max / 2 - 1)).collect();
    format!("{head}…{tail}")
}

impl Tangents {
    pub(super) fn ctx_msg(&mut self, m: CtxMsg) -> Task<Message> {
        match m {
            CtxMsg::Open(at) => self.open_context(at, None),
            CtxMsg::Close => self.ctx.menu = None,
            CtxMsg::Do(m) => {
                self.ctx.menu = None;
                return self.update(*m);
            }
            CtxMsg::ShowRow(id) => {
                self.ctx.menu = None;
                return self.show_row(id);
            }
            CtxMsg::AddTarget(i) => {
                self.ctx.menu = None;
                self.phys.picking = None;
                if i < self.canvas.shapes.len() {
                    self.ctx.picking = Some(i);
                    self.view.popup = None;
                }
            }
            CtxMsg::Connect(i, targets) => {
                self.ctx.menu = None;
                return self.connect_shape(i, targets);
            }
            CtxMsg::Variation(i) => {
                self.ctx.menu = None;
                self.edit_one("wave-variation", i, |s| s.wave.map(|w| s.with_wave(crate::model::wave::Wave { seed: new_seed(w.seed), ..w })));
            }
            CtxMsg::Plain(i) => {
                self.ctx.menu = None;
                self.edit_one("shape-plain", i, |s| s.is_made().then(|| s.plain()));
            }
            CtxMsg::Reset(i) => {
                self.ctx.menu = None;
                self.edit_one("shape-reset", i, |s| s.env.is_some().then(|| s.reset()));
            }
            CtxMsg::Layer(to) => {
                self.ctx.menu = None;
                self.move_layer(to);
            }
            CtxMsg::Ungroup => {
                self.ctx.menu = None;
                self.remove_from_group();
            }
        }
        Task::none()
    }

    /// Canvas shape `i` becomes what `f` makes of it (if anything): one undo step.
    fn edit_one(&mut self, what: &str, i: usize, f: impl FnOnce(&Shape) -> Option<Shape>) {
        let Some(new) = self.canvas.shapes.get(i).and_then(f) else { return };
        let mut all = self.canvas.shapes.clone();
        all[i] = new;
        self.edit_shapes(what, all);
    }

    /// The selected shapes (those that may be edited) onto instrument `to`'s notes, or made
    /// modulation curves (`None`; block chords stay notes): one undo step. They keep their
    /// places, so the matrix rows they drive keep them.
    pub(super) fn move_layer(&mut self, to: Option<usize>) {
        let usable = self.editable_mask();
        let mut all = self.canvas.shapes.clone();
        // With note shapes among them (a group), the curves stay curves.
        let notes = self.view.shape_sel.iter().any(|i| all.get(*i).is_some_and(|s| !s.mod_curve));
        for i in &self.view.shape_sel {
            let Some(s) = all.get_mut(*i).filter(|s| usable(s) || !s.group.is_empty()) else { continue };
            match to {
                Some(_) if notes && s.mod_curve => {}
                Some(inst) => *s = s.on_layer(inst, false),
                None if s.block.is_none() => *s = s.on_layer(s.inst, true),
                None => {}
            }
        }
        if all == self.canvas.shapes {
            return;
        }
        let what = match to {
            None => "make-curve",
            Some(_) if self.view.shape_sel.iter().any(|i| self.canvas.shapes.get(*i).is_some_and(|s| s.mod_curve)) => "make-notes",
            Some(_) => "move-to-instrument",
        };
        self.edit_shapes(what, all);
        if let Some(inst) = to {
            self.set_tab(crate::model::mix::Channel::Inst(inst));
        }
    }

    /// A right click at `at` (window) on the arrangement, over canvas shape `shape` if any:
    /// the menu, or in pick mode the end of it.
    pub(super) fn open_context(&mut self, at: Point, shape: Option<usize>) {
        if self.ctx.picking.take().is_some() {
            self.ctx.menu = None;
            self.ctx.axes.clear();
            self.phys.picking = None;
            return;
        }
        self.view.popup = None;
        self.ctx.menu = Some(CtxMenu { at, kind: MenuKind::Arrange { shape } });
    }

    /// A right click on the canvas at `at` (canvas) and `window`: the shape under it is
    /// selected (alone, unless it is already selected) and the menu has its sections.
    pub(super) fn canvas_context(&mut self, at: Point, window: Point) {
        let v = self.canvas_view();
        let usable = self.editable_mask();
        let hit = shapes::hit_test_where(&self.shown_shapes(), (at.x, at.y), crate::model::canvas::HIT_TOL, move |q| v.to_screen(q), |s| usable(s));
        if self.ctx.picking.is_none()
            && let Some(i) = hit
            && !self.view.shape_sel.contains(&i)
        {
            self.view.shape_sel = self.with_groups(&[i]);
            self.view.anchor_sel = None;
        }
        self.open_context(window, hit);
    }

    /// Escape: closes the menu or ends pick mode. False if neither was open.
    pub(super) fn ctx_escape(&mut self) -> bool {
        self.ctx.axes.clear();
        self.phys.picking = None;
        self.ctx.menu.take().is_some() | self.ctx.picking.take().is_some()
    }

    /// Opens the matrix window, row `id` lit.
    pub(super) fn show_row(&mut self, id: u64) -> Task<Message> {
        self.mx.flash = Some(id);
        self.matrix_msg(MatrixMsg::Open)
    }

    /// Connects canvas shape `i` to `targets`: a new row, one undo step; the matrix window opens
    /// on it. Pick mode ends.
    fn connect_shape(&mut self, i: usize, targets: Vec<Target>) -> Task<Message> {
        self.ctx.picking = None;
        self.ctx.axes.clear();
        if i >= self.canvas.shapes.len() || targets.is_empty() {
            self.phys.picking = None;
            return Task::none();
        }
        // Picking for a physics tangent: its row (see `physics`); the popup stays.
        if self.connect_tangent(targets.clone()) {
            return Task::none();
        }
        let mut id = None;
        self.edit_matrix("modulation-add", |m| id = m.add_row(Source::Shape { index: i }, targets));
        match id {
            Some(id) => self.show_row(id),
            None => {
                self.report(Err(format!("{} matrix rows at most", crate::model::matrix::MAX_ROWS)));
                Task::none()
            }
        }
    }

    /// The matrix targets a control's message is about, if it is a control's first press
    /// (a fader, slider or knob: one; an xy pad: across, then up). Only the matrix's own
    /// targets: a control the matrix cannot reach gives none. (Shaped for automation recording
    /// to use the same way.)
    pub(super) fn control_targets(&self, m: &Message) -> Option<Vec<Target>> {
        // A bound control says (see `bind`).
        if let Message::Bound(e) = m {
            return Some(e.targets());
        }
        // A control in the hotspots panel: its channel's, whichever is inspected.
        if let Message::Hot(super::hotspots::HotMsg::Via(ch, inner)) = m {
            let (synth, drums) = self.scope_tracks(*ch);
            return self.targets_in(inner, synth, drums, *ch);
        }
        self.targets_in(m, self.studio.synth, self.studio.drums, self.tab())
    }

    /// [`Self::control_targets`] with the instrument `synth`, the drum track `drums` and the
    /// channel `tab` its controls are about.
    fn targets_in(
        &self,
        m: &Message,
        synth: soundcraft_engine::model::TrackId,
        drums: soundcraft_engine::model::TrackId,
        tab: Channel,
    ) -> Option<Vec<Target>> {
        let track = |ch: Channel| self.studio.channel_track(ch).map(|t| t.0);
        let param = |track: u64, slot: Slot, id: &str| Target { track, what: What::Param { slot, param: id.to_string() } };
        let insert = |ch: Channel, slot: usize| -> Option<(u64, Slot)> {
            let plugin = self.studio.insert(ch, slot)?.plugin;
            Some((track(ch)?, Slot::Insert { slot: u8::try_from(slot).ok()?, plugin }))
        };
        let targets = match m {
            Message::Knob(KnobEvent { id, input: KnobInput::Begin }) => vec![param(synth.0, Slot::Instrument, id)],
            Message::Mix(MixMsg::Volume(ch, KnobInput::Begin)) => vec![Target { track: track(*ch)?, what: What::Volume }],
            Message::Mix(MixMsg::Pan(ch, KnobInput::Begin)) => vec![Target { track: track(*ch)?, what: What::Pan }],
            Message::Mix(MixMsg::Param(mixer::Target::Drums, id, KnobInput::Begin)) => vec![param(drums.0, Slot::Instrument, id)],
            Message::Mix(MixMsg::Param(mixer::Target::Fx(ch, slot), id, KnobInput::Begin)) => {
                let (t, s) = insert(*ch, *slot)?;
                vec![param(t, s, id)]
            }
            Message::Mix(MixMsg::Sends(ch, XyInput::Begin(_))) => {
                let t = track(*ch)?;
                vec![Target { track: t, what: What::Send { n: 0 } }, Target { track: t, what: What::Send { n: 1 } }]
            }
            Message::Mix(MixMsg::Brick(slot, XyInput::Begin(_))) => {
                let (t, s) = insert(tab, *slot)?;
                vec![param(t, s.clone(), "character"), param(t, s, "amount")]
            }
            Message::Mix(MixMsg::Dub(ch, slot, XyInput::Begin(_))) => {
                let (t, s) = insert(*ch, *slot)?;
                vec![param(t, s.clone(), "rate"), param(t, s, "intensity")]
            }
            Message::Mix(MixMsg::Duck(ch, slot, which, XyInput::Begin(_))) => {
                let (t, s) = insert(*ch, *slot)?;
                let [x, y] = which.ids();
                vec![param(t, s.clone(), x), param(t, s, y)]
            }
            Message::Mix(MixMsg::Basics(ch, slot, which, XyInput::Begin(_))) => {
                let (t, s) = insert(*ch, *slot)?;
                let [x, y] = which.ids();
                vec![param(t, s.clone(), x), param(t, s, y)]
            }
            Message::Mix(MixMsg::Sunnnnnnn(ch, slot, which, XyInput::Begin(_))) => {
                let (t, s) = insert(*ch, *slot)?;
                let [x, y] = which.ids();
                vec![param(t, s.clone(), x), param(t, s, y)]
            }
            Message::Mix(MixMsg::BasicsEq(ch, slot, crate::ui::basics::EqInput::Band(n, XyInput::Begin(_)))) => {
                let (t, s) = insert(*ch, *slot)?;
                let ids = soundcraft_dsp::plugins::basics::BAND_IDS[*n];
                vec![param(t, s.clone(), ids[2]), param(t, s, ids[3])]
            }
            Message::Mix(MixMsg::Space(ch, slot, XyInput::Begin(_))) => {
                let (t, s) = insert(*ch, *slot)?;
                vec![param(t, s.clone(), "size"), param(t, s, "decay")]
            }
            Message::Mix(MixMsg::Tune(slot, which, XyInput::Begin(_))) => {
                let (t, s) = insert(tab, *slot)?;
                let [x, y] = which.ids();
                vec![param(t, s.clone(), x), param(t, s, y)]
            }
            // The variance pad: predictability across, intensity up.
            Message::Variance(VarianceMsg::Pad(t, XyInput::Begin(_))) => {
                vec![Target { track: *t, what: What::Variance { which: 1 } }, Target { track: *t, what: What::Variance { which: 0 } }]
            }
            Message::Device(super::device::DeviceMsg::Bar(t, key, crate::ui::device_bar::BarInput::Begin(_))) => vec![self.device_target(*t, key)?],
            Message::Mix(MixMsg::AuxSolo(crate::ui::switch::SwitchInput::Press)) => vec![self.aux_solo_target()?],
            Message::SynthPad(w, XyInput::Begin(_)) => {
                let [x, y] = w.ids();
                vec![param(synth.0, Slot::Instrument, x), param(synth.0, Slot::Instrument, y)]
            }
            // A physics slider (a tangent's or a row's, see `physics`): its first move.
            Message::Phys(super::physics::PhysMsg::Set(owner, p, _)) => vec![Target { track: 0, what: What::Physics { owner: *owner, param: p.index() } }],
            // A chord block or a part block (see `chord_drive`): the selector.
            Message::Chords(super::chords::ChordMsg::Pick(_)) => vec![Target { track: 0, what: What::Chord }],
            Message::Section(super::sections::SectionMsg::Play(_)) => vec![Target { track: 0, what: What::Part }],
            _ => return None,
        };
        Some(targets)
    }

    /// Whether `m` is a control's input (`Some(true)` its release).
    fn control_input(m: &Message) -> Option<bool> {
        let knob = |i: &KnobInput| Some(*i == KnobInput::End);
        let xy = |i: &XyInput| Some(*i == XyInput::End);
        match m {
            Message::Bound(e) => e.release(),
            Message::Hot(super::hotspots::HotMsg::Via(_, inner)) => Self::control_input(inner),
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
            Message::Mix(MixMsg::PanSet(..) | MixMsg::PanRelease) => Some(matches!(m, Message::Mix(MixMsg::PanRelease))),
            Message::Variance(VarianceMsg::Pad(_, i)) => xy(i),
            Message::Phys(super::physics::PhysMsg::Set(..)) => Some(false),
            // A click, its press and release in one (see [`Self::is_click`]).
            Message::Chords(super::chords::ChordMsg::Pick(_)) | Message::Section(super::sections::SectionMsg::Play(_)) => Some(false),
            Message::Phys(super::physics::PhysMsg::Done) => Some(true),
            Message::SynthPad(_, i) => xy(i),
            Message::Mix(MixMsg::AuxSolo(i)) => match i {
                crate::ui::switch::SwitchInput::Press | crate::ui::switch::SwitchInput::Hold(true) => Some(false),
                crate::ui::switch::SwitchInput::Release | crate::ui::switch::SwitchInput::Hold(false) => Some(true),
                crate::ui::switch::SwitchInput::Context(_) => None,
            },
            Message::Device(super::device::DeviceMsg::Bar(_, _, i)) => match i {
                crate::ui::device_bar::BarInput::Begin(_) | crate::ui::device_bar::BarInput::Move(_) => Some(false),
                crate::ui::device_bar::BarInput::End => Some(true),
                crate::ui::device_bar::BarInput::Context(_) => None,
            },
            _ => None,
        }
    }

    /// Whether a press taken in pick mode still waits for its release.
    #[cfg(test)]
    pub(super) fn swallow_pending(&self) -> bool {
        self.ctx.swallow
    }

    /// Whether `m` is a control that is clicked rather than held (a chord or a part block).
    fn is_click(m: &Message) -> bool {
        matches!(m, Message::Chords(super::chords::ChordMsg::Pick(_)) | Message::Section(super::sections::SectionMsg::Play(_)))
    }

    /// In pick mode: takes `m` if it is a control's, and connects on its first press (an xy
    /// pad's axes go to the hint to choose from). None when `m` was not taken.
    pub(super) fn pick_takes(&mut self, m: &Message) -> Option<Task<Message>> {
        if self.ctx.swallow {
            let end = Self::control_input(m)?;
            self.ctx.swallow = !end;
            return Some(Task::none());
        }
        let shape = self.ctx.picking?;
        let end = Self::control_input(m)?;
        if end {
            return Some(Task::none());
        }
        let Some(targets) = self.control_targets(m) else { return Some(Task::none()) };
        // A click (a chord or a part block) has no release to wait for.
        self.ctx.swallow = !Self::is_click(m);
        // A bound slider on several things (see `bind`): one row, a link on each.
        if let Message::Bound(e) = m
            && let [axis] = e.axes.as_slice()
            && axis.len() > 1
        {
            return Some(self.connect_shape(shape, axis.clone()));
        }
        let offers = self.matrix_offers();
        let mut named: Vec<(String, Target)> =
            targets.into_iter().filter_map(|t| offers.iter().find(|o| o.target == t).map(|o| (o.label(), t))).collect();
        match named.len() {
            0 => self.report(Err("the matrix cannot reach that control".into())),
            1 => return Some(self.connect_shape(shape, vec![named.remove(0).1])),
            _ => self.ctx.axes = named,
        }
        Some(Task::none())
    }

    /// Control `e`, in pick mode outlined (a control the matrix can reach: a click connects it).
    /// The outline sits on the control's own bounds, so nothing moves.
    pub(super) fn pickable<'a>(&self, e: Element<'a, Message>) -> Element<'a, Message> {
        if self.ctx.picking.is_none() || !self.ctx.axes.is_empty() {
            return e;
        }
        container(e)
            .style(|_| container::Style {
                border: iced::Border { color: theme::fade(theme::accent(), 0.45), width: 1.0, radius: 4.0.into() },
                ..container::Style::default()
            })
            .into()
    }

    /// The menu as a layer over the window, at its place.
    pub(super) fn context_layer(&self) -> Option<Element<'_, Message>> {
        let menu = self.ctx.menu.as_ref()?;
        let MenuKind::Arrange { shape } = &menu.kind;
        let panel = self.arrange_menu(*shape);
        let anchor =
            crate::ui::popover::anchored(space().width(1).height(1), Some(panel), crate::ui::popover::Align::Start, Message::Ctx(CtxMsg::Close));
        let layer =
            iced::widget::Stack::new().width(Length::Fill).height(Length::Fill).push(iced::widget::pin(anchor).x(menu.at.x).y(menu.at.y - 6.0));
        Some(layer.into())
    }

    /// Pick mode's hint, over the top of the window (with an xy pad's axes to choose from).
    pub(super) fn pick_hint(&self) -> Option<Element<'_, Message>> {
        let shape = self.ctx.picking?;
        let body: Element<'_, Message> = if self.ctx.axes.is_empty() {
            let mut words = match self.phys.picking.and_then(|id| self.tangent_label(id)) {
                Some(t) => format!("click a fader, pad, chord or part to target with {} · esc cancels", t.rsplit(" · ").next().unwrap_or("the tangent")),
                None => String::from("click a fader, pad, chord or part to connect · esc cancels"),
            };
            if self.player.any_editor_open() {
                words.push_str(" · plugin windows cannot be picked");
            }
            text(words).size(TEXT_SM).color(theme::text()).into()
        } else {
            let axes = &self.ctx.axes;
            let mut r = row![text("connect to").size(TEXT_SM).color(theme::text_dim())].spacing(6).align_y(Alignment::Center);
            for ((label, t), axis) in axes.iter().zip(["x", "y"]) {
                r = r.push(chip(&short(&format!("{axis}: {label}"), NAME_MAX + 3), Message::Ctx(CtxMsg::Connect(shape, vec![t.clone()]))));
            }
            r = r.push(chip("both", Message::Ctx(CtxMsg::Connect(shape, axes.iter().map(|a| a.1.clone()).collect()))));
            r.push(text("· esc cancels").size(TEXT_SM).color(theme::text_faint())).into()
        };
        let hint = container(body).padding([8, 16]).style(theme::popover);
        Some(
            container(hint)
                .center_x(Length::Fill)
                .padding(iced::Padding { top: theme::TOOLBAR_TOP + theme::TOOLBAR_H + 14.0, ..iced::Padding::ZERO })
                .into(),
        )
    }

    fn arrange_menu(&self, shape: Option<usize>) -> Element<'_, Message> {
        let canvas = self.view.editor == crate::state::Editor::Canvas;
        let tools = iced::widget::Row::from_iter(CANVAS_TOOLS.iter().map(|(t, label, _)| {
            let on = canvas && self.view.canvas_tool == *t;
            let b =
                button(container(icon(t.icon(self.view.wave_kind), 16.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                    .width(30)
                    .height(30)
                    .padding(0)
                    .style(theme::tool_button(on))
                    .on_press(wrap(Message::SetCanvasTool(*t)));
            let tip = container(text(*label).size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
            iced::widget::tooltip(b, tip, iced::widget::tooltip::Position::Bottom).gap(theme::GAP).into()
        }))
        .spacing(4);
        let mut col = column![menu::caption("tools"), tools, self.wave_kinds(true)].spacing(6);
        col = col.push(hairline());
        col = col.push(menu::caption("new track"));
        col = col.push(self.add_rows(wrap));
        if let Some(i) = shape
            && let Some(s) = self.canvas.shapes.get(i)
        {
            col = col.push(hairline());
            col = col.push(menu::caption("modulation"));
            col = col.push(self.modulation_list(i));
            col = col.push(entry(if s.mod_curve { "map to…" } else { "add modulation target" }, Message::Ctx(CtxMsg::AddTarget(i))));
            // Grouping (see `groups`).
            let (can, has) = self.group_state();
            let mut grouping = Vec::new();
            if can {
                grouping.push(entry("group", wrap(Message::Group(true))));
            }
            if has && self.selection_is_group() {
                grouping.push(entry("ungroup", wrap(Message::Group(false))));
            }
            if self.group_member_picked() {
                grouping.push(entry("remove from group", Message::Ctx(CtxMsg::Ungroup)));
            }
            if !grouping.is_empty() {
                col = col.push(hairline());
                col = col.push(menu::caption("group"));
                col = col.push(Column::from_vec(grouping).spacing(1).width(Length::Fill));
            }
            if let Some(layers) = self.layer_entries(s) {
                col = col.push(hairline());
                col = col.push(layers);
            }
            let mut made = Vec::new();
            if s.wave.is_some_and(|w| matches!(w.kind, WaveKind::Random | WaveKind::Perlin)) {
                made.push(entry("new variation", Message::Ctx(CtxMsg::Variation(i))));
            }
            if s.env.is_some() {
                made.push(entry("reset shape", Message::Ctx(CtxMsg::Reset(i))));
            }
            if s.is_made() && s.block.is_none() {
                made.push(entry("make plain shape", Message::Ctx(CtxMsg::Plain(i))));
            }
            if !made.is_empty() {
                col = col.push(hairline());
                col = col.push(menu::caption("shape"));
                col = col.push(Column::from_vec(made).spacing(1).width(Length::Fill));
            }
        }
        menu::panel(container(col).width(MENU_W))
    }

    /// The menu's layer entries for shape `s` (and the selection with it): a note shape moves
    /// to another instrument ("move to", with their colour dots; none with one instrument) or
    /// becomes a modulation curve (not a block chord); a curve plays notes again, on the
    /// instrument picked.
    fn layer_entries(&self, s: &Shape) -> Option<Element<'_, Message>> {
        let insts = self.studio.instruments();
        let colors = self.inst_inks();
        let dot_entry = |k: usize| -> Element<'_, Message> {
            let c = colors.get(k).copied().unwrap_or_else(theme::text_dim);
            let dot = container(space().width(7).height(7)).style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(c)),
                border: iced::Border { radius: 3.5.into(), ..iced::Border::default() },
                ..container::Style::default()
            });
            let name = text(short(&self.channel_name(Channel::Inst(k)), NAME_MAX)).size(TEXT_SM).color(theme::text());
            button(row![dot, name].spacing(8).align_y(Alignment::Center))
                .padding([5, 10])
                .width(Length::Fill)
                .style(theme::menu_item(false))
                .on_press(Message::Ctx(CtxMsg::Layer(Some(k))))
                .into()
        };
        let mut col = Column::new().spacing(1);
        if s.mod_curve {
            col = col.push(menu::caption("make notes again on"));
            for k in 0..insts.len() {
                col = col.push(dot_entry(k));
            }
            return Some(col.into());
        }
        let others: Vec<usize> = (0..insts.len()).filter(|k| *k != s.inst).collect();
        if !others.is_empty() {
            col = col.push(menu::caption("move to"));
            for k in others.iter().copied() {
                col = col.push(dot_entry(k));
            }
        }
        if s.block.is_none() {
            col = col.push(entry("make modulation curve", Message::Ctx(CtxMsg::Layer(None))));
        } else if others.is_empty() {
            return None;
        }
        Some(col.into())
    }

    /// The rows canvas shape `i` drives: target names, an LED, a ×.
    fn modulation_list(&self, i: usize) -> Element<'_, Message> {
        let offers = self.matrix_offers();
        let name = |t: &Target| offers.iter().find(|o: &&Offer| o.target == *t).map_or_else(|| "missing target".to_string(), Offer::label);
        let rows: Vec<_> = self.projects.meta.matrix.rows.iter().filter(|r| r.source == Source::Shape { index: i }).collect();
        if rows.is_empty() {
            return text("none yet").size(theme::CAPTION).color(theme::text_faint()).into();
        }
        let mut col = Column::new().spacing(1);
        for r in rows {
            let names: Vec<String> = r.targets.iter().map(|l| name(&l.target)).collect();
            let label = if names.is_empty() { "no target".to_string() } else { names.join(", ") };
            let led = button(crate::ui::controls::led(r.enabled, theme::accent(), true))
                .padding(4)
                .style(crate::ui::controls::toggle_style(r.enabled))
                .on_press(wrap(Message::Matrix(MatrixMsg::Enable(r.id))));
            let line = button(text(short(&label, NAME_MAX)).size(TEXT_SM).color(if r.enabled { theme::text() } else { theme::text_dim() }))
                .padding([4, 6])
                .width(Length::Fill)
                .style(theme::menu_item(false))
                .on_press(Message::Ctx(CtxMsg::ShowRow(r.id)));
            let remove = button(text("×").size(TEXT_SM).color(theme::text_dim()))
                .padding([2, 6])
                .style(theme::menu_item(false))
                .on_press(wrap(Message::Matrix(MatrixMsg::Remove(r.id))));
            col = col.push(row![led, line, remove].spacing(2).align_y(Alignment::Center));
        }
        col.into()
    }
}

pub(super) fn chip<'a>(label: &str, on: Message) -> Element<'a, Message> {
    button(text(label.to_string()).size(TEXT_SM).color(theme::text())).padding([3, 8]).style(theme::menu_item(false)).on_press(on).into()
}

pub(super) fn entry<'a>(label: &str, on: Message) -> Element<'a, Message> {
    button(text(label.to_string()).size(TEXT_SM).color(theme::text()))
        .padding([5, 10])
        .width(Length::Fill)
        .style(theme::menu_item(false))
        .on_press(on)
        .into()
}

pub(super) fn hairline<'a>() -> Element<'a, Message> {
    container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())).into()
}

/// A seed other than `old`, from the clock.
pub(super) fn new_seed(old: u64) -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let s = t.rotate_left(17) ^ 0x7761_7665;
    if s == old { s.wrapping_add(1) } else { s }
}

#[cfg(test)]
mod tests;
