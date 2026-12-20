//! Physics tangents in the app: the shape popup's physics section, picking a tangent's target,
//! the matrix's physics transformer, the settings as matrix targets, and the canvas' ghost
//! paths and balls (see `model::physics` for what a tangent is, `soundcraft_mix::physics` for
//! the ball).
//!
//! **The popup.** A lone selected shape's panel ends with a physics section: one quiet line
//! "physics +" without tangents; with some, a row of chips (a coloured dot, its number, its
//! target in a word) and "+". A chip opens its tangent below it: gravity (centre detent: off),
//! inertia, friction and attraction, each a slider with its value, and its target: "notes"
//! (the shape's notes follow the ball; one tangent of a shape at most), the target icon (pick
//! mode: the next control clicked becomes its target, through a matrix row whose source is the
//! tangent; esc cancels) with the target's name, and × to remove it. A setting that does
//! nothing as the others stand is drawn faint. Each slider drag is one undo step; adding,
//! removing and retargeting are one each.
//!
//! **Rows.** A tangent's target is a matrix row (`Source::Tangent`): it shows in the matrix
//! window and in the control's modulation list, and has its speed, depth, gain and range like
//! any row; removing the row removes the tangent (and removing the tangent its rows). Any row
//! can carry a physics transformer of its own (the matrix window's row: "physics"), applied to
//! its source first.
//!
//! **The settings as targets.** Each setting of a tangent that is not on notes, and of a row's
//! physics transformer, is a matrix target (`What::Physics`, offered under "physics"): rows on
//! it are baked into the ball's path whenever the matrix is built (curves, shapes, takes and
//! loops over time; a controller at its value now, the path solved again when it moves).
//! A tangent's settings cannot be driven through its own ball.
//!
//! **The canvas.** The selected shape's tangents that change anything draw their ball's path
//! as a thin dashed glow in the tangent's colour; while playing every shape's do (quieter),
//! and a small glowing ball rides each path under the playhead.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::model::matrix::{self, Matrix, Row, Source, Target, What};
use crate::model::physics::{self as phys, Settings, Tangent};
use crate::model::shapes::Shape;
use crate::ui::canvas::BallPath;
use crate::ui::icons::{Icon, icon};
use crate::ui::theme;
use iced::widget::{button, container, row, text};
use iced::{Alignment, Color, Element, Length};
use soundcraft_mix::physics::{Param, Physics};

/// How many of a shape's tangents' chips stand on a line of the panel (see `shape_panel`).
const CHIPS_A_LINE: usize = 4;

#[derive(Default)]
pub struct PhysState {
    /// The tangent whose settings are open in the shape's popup.
    pub open: Option<u64>,
    /// A slider's drag on a tangent: its gesture and the canvas mark it commits under.
    drag: Option<(String, u64)>,
    /// A bound slider held (see `bind`): its setting and where it is (travel).
    knob: Option<(u64, Param, f32)>,
    /// When the paths were last solved again for a loop tried on a setting (see
    /// [`Tangents::physics_tick`]).
    pub(super) rebaked: Option<std::time::Instant>,
    /// Pick mode is picking a target for this tangent.
    pub picking: Option<u64>,
    /// The controllers' values the physics paths were last solved with (row, value).
    pub baked: Vec<(u64, f32)>,
    /// The open tangent's selected anchor (its handles show; see `bend`).
    pub bend_sel: Option<usize>,
    /// The open tangent's path fitted, last made (see `bend`).
    pub fits: super::bend::FitCache,
}

#[derive(Clone, Debug)]
pub enum PhysMsg {
    /// A new tangent on the lone selected shape.
    Add,
    /// A chip: its tangent's settings open (again: closed).
    Open(u64),
    /// A setting of a tangent or of a row's physics transformer (by id), and the drag's end.
    Set(u64, Param, f32),
    Done,
    /// A tangent's notes target, on or off.
    Notes(u64),
    /// The target icon: pick mode for this tangent.
    Pick(u64),
    Remove(u64),
    /// A tangent's own curve dropped: its path solved from its settings again (see `bend`).
    Reset(u64),
    /// A row's physics transformer on or off.
    Row(u64, bool),
}

/// A loop tried on a physics setting is solved again at most this often.
pub const REBAKE: std::time::Duration = std::time::Duration::from_millis(100);

/// Tangent `k`'s colour (its place on its shape).
pub fn tangent_color(k: usize) -> Color {
    const ORDER: [usize; 8] = [1, 2, 4, 3, 7, 11, 6, 14];
    theme::track_ink(theme::INSTRUMENTS[ORDER[k % ORDER.len()]])
}

/// A driven setting's source while the matrix is built.
struct Driver {
    signal: Option<Vec<f32>>,
    live: f32,
    ratio: f64,
    depth: f32,
    gain: f32,
    param: Param,
    lo: f32,
    hi: f32,
}

impl Tangents {
    /// The settings of `owner` (a tangent or a row's physics transformer), as set.
    pub fn physics_settings(&self, owner: u64) -> Option<Settings> {
        phys::find(&self.canvas.shapes, owner)
            .map(|(_, t)| t.settings)
            .or_else(|| self.projects.meta.matrix.rows.iter().find(|r| r.id == owner).and_then(Row::physics))
    }

    /// Whether `owner`'s settings are a target there is (a tangent not on notes, or a row with
    /// a physics transformer).
    pub(super) fn physics_owner_is(&self, owner: u64) -> bool {
        match phys::find(&self.canvas.shapes, owner) {
            Some((_, t)) => !t.notes,
            None => self.projects.meta.matrix.rows.iter().any(|r| r.id == owner && r.physics().is_some()),
        }
    }

    /// `owner`'s settings at each of `n` points over `passes` arrangement passes from the
    /// first, as the rows on them move them (see the module notes); None where no row does or
    /// at `depth` 1 (a driver's own physics is not driven again).
    pub(super) fn physics_drive(&self, owner: u64, base: Settings, passes: f64, n: usize, depth: u8) -> Option<Vec<Physics>> {
        if depth > 0 {
            return None;
        }
        let mut drivers = Vec::new();
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.enabled && self.source_status(&r.source).is_none()) {
            for l in &r.targets {
                let What::Physics { owner: o, param } = l.target.what else { continue };
                let Some(param) = Param::from_index(param).filter(|_| o == owner) else { continue };
                // A tangent's own row cannot drive it (its ball would chase itself).
                if r.source == (Source::Tangent { id: owner }) {
                    continue;
                }
                let st = r.standard();
                let (signal, live) = match &r.source {
                    Source::Control { .. } => (None, self.live_value(r.id).unwrap_or(0.5)),
                    _ => match self.row_signal_at(r, depth + 1) {
                        Some(s) => (Some(s), 0.0),
                        None => continue,
                    },
                };
                drivers.push(Driver { signal, live, ratio: self.row_ratio(r), depth: st.depth, gain: st.gain, param, lo: l.min, hi: l.max });
            }
        }
        // A loop tried on a setting (auto-automate, see `autoauto`): it sets it, over the rows.
        let mut tried = [None; 4];
        for (t, cell) in &self.matrix.preview {
            if let What::Physics { owner: o, param } = t.what
                && o == owner
                && let Some(slot) = tried.get_mut(usize::from(param))
            {
                *slot = Some(soundcraft_mix::live_value(cell));
            }
        }
        if drivers.is_empty() && tried.iter().all(Option::is_none) {
            return None;
        }
        let base = Param::ALL.iter().fold(base, |s, &q| match tried[usize::from(q.index())] {
            Some(t) => {
                let (lo, hi) = q.range();
                s.with(q, lo + t.clamp(0.0, 1.0) * (hi - lo))
            }
            None => s,
        });
        let base = base.physics();
        Some(
            (0..n)
                .map(|k| {
                    let p = passes * k as f64 / n.max(1) as f64;
                    let mut set = [f32::NAN; 4];
                    for d in drivers.iter().filter(|d| tried[usize::from(d.param.index())].is_none()) {
                        let v = d.signal.as_ref().map_or(d.live, |s| soundcraft_mix::sample_signal(s, p * d.ratio));
                        let x = d.lo + soundcraft_mix::mod_shape(v, d.depth, d.gain) * (d.hi - d.lo);
                        let slot = &mut set[usize::from(d.param.index())];
                        *slot = if slot.is_nan() { x } else { *slot + x - (d.lo + d.hi) / 2.0 };
                    }
                    Param::ALL.iter().fold(base, |s, &q| {
                        let t = set[usize::from(q.index())];
                        let (lo, hi) = q.range();
                        if t.is_nan() { s } else { s.with(q, lo + t.clamp(0.0, 1.0) * (hi - lo)) }
                    })
                })
                .collect(),
        )
    }

    /// Tangent `id`'s ball over one pass of the arrangement (`n` points), as its row reads it.
    pub(super) fn tangent_source(&self, id: u64, n: usize, depth: u8) -> Option<Vec<f32>> {
        let (i, t) = phys::find(&self.canvas.shapes, id)?;
        let beats = self.arrangement_beats();
        // Its own curve: read as drawn (no ball, nothing to drive).
        if let Some(c) = &t.curve {
            return Some(phys::curve_signal(&self.canvas.shapes[i], c, beats, n));
        }
        let drive = self.physics_drive(id, t.settings, 1.0, n, depth);
        let base = t.settings.physics();
        Some(phys::tangent_signal(&self.canvas.shapes[i], beats, n, |k| drive.as_ref().map_or(base, |d| d[k])))
    }

    /// `signal` (one cycle of row `row`, `beats` long as drawn) through the row's physics
    /// transformer, if it has one.
    pub(super) fn row_physics(&self, row: &Row, signal: Vec<f32>, beats: f64, depth: u8) -> Vec<f32> {
        let Some(p) = row.physics() else { return signal };
        // The ball runs in the beats the cycle plays over (the speed squeezes or stretches it).
        let speed = matrix::speed_ratio(row.standard().speed);
        let ratio = self.row_ratio(row);
        let drive = self.physics_drive(row.id, p, 1.0 / ratio.max(1e-9), signal.len(), depth);
        let base = p.physics();
        phys::transform(&signal, beats / speed.max(1e-9), |k| drive.as_ref().map_or(base, |d| d[k]))
    }

    /// Controllers on physics settings: their values now (to solve the paths again when they
    /// move).
    fn physics_live(&self) -> Vec<(u64, f32)> {
        self.projects
            .meta
            .matrix
            .rows
            .iter()
            .filter(|r| r.enabled && r.source.control().is_some() && r.targets.iter().any(|l| matches!(l.target.what, What::Physics { .. })))
            .map(|r| (r.id, self.live_value(r.id).unwrap_or(0.5)))
            .collect()
    }

    /// Each tick: a controller on a physics setting that moved (by more than a 128th) has the
    /// paths solved again.
    /// A loop tried on a setting (auto-automate) is solved again as it moves, at most every
    /// [`REBAKE`] (so it is heard, without solving every frame).
    pub(super) fn physics_tick(&mut self) {
        let mut now = self.physics_live();
        let tried: Vec<(u64, f32)> = self
            .matrix
            .preview
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| matches!(t.what, What::Physics { .. }))
            .map(|(k, (_, c))| (u64::MAX - k as u64, soundcraft_mix::live_value(c)))
            .collect();
        let trying = !tried.is_empty();
        now.extend(tried);
        if now.is_empty() && self.phys.baked.is_empty() {
            return;
        }
        let moved =
            now.len() != self.phys.baked.len() || now.iter().zip(&self.phys.baked).any(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 1.0 / 128.0);
        let soon = trying && self.phys.rebaked.is_some_and(|t| t.elapsed() < REBAKE);
        if moved && !soon {
            self.phys.baked = now;
            self.phys.rebaked = trying.then(std::time::Instant::now);
            self.apply_matrix();
        }
    }

    /// While rows drive setting `param` of `owner`: its value at the playhead (None: none
    /// does).
    pub(super) fn physics_shown(&self, owner: u64, param: u8) -> Option<f32> {
        let p = Param::from_index(param)?;
        let on = |r: &Row| r.enabled && r.targets.iter().any(|l| l.target.what == (What::Physics { owner, param }));
        if !self.projects.meta.matrix.rows.iter().any(on) {
            return None;
        }
        const N: usize = 64;
        let base = self.physics_settings(owner)?;
        let drive = self.physics_drive(owner, base, 1.0, N, 0)?;
        let at = (self.song_beat() / self.arrangement_beats().max(1e-9)).rem_euclid(1.0);
        let k = ((at * N as f64) as usize).min(N - 1);
        Some(drive.get(k)?.get(p))
    }

    /// A bound slider on setting `p` of `owner` (see `bind`): a press to its release one
    /// gesture (a tangent's) or one live edit (a row's); a double-click resets it, the wheel
    /// steps it.
    pub(super) fn physics_knob(&mut self, owner: u64, p: Param, input: crate::ui::knob::KnobInput) {
        use crate::ui::knob::KnobInput;
        let spec = crate::model::binding::Spec::of_physics(p);
        let travel = self.physics_travel(owner, p.index()).unwrap_or(0.5);
        let set = |a: &mut Self, at: f32| a.physics_set(owner, p, spec.value(at) as f32);
        match input {
            KnobInput::Begin => {
                self.physics_msg(PhysMsg::Done);
                self.phys.knob = Some((owner, p, travel));
            }
            KnobInput::Drag { dy, fine } => {
                let from = self.phys.knob.filter(|k| k.0 == owner && k.1 == p).map_or(travel, |k| k.2);
                let at = crate::ui::fader::dragged(from, dy, fine);
                self.phys.knob = Some((owner, p, at));
                set(self, at);
            }
            KnobInput::End => {
                self.phys.knob = None;
                self.physics_msg(PhysMsg::Done);
            }
            KnobInput::Reset => {
                self.phys.knob = None;
                self.physics_set(owner, p, p.default_value());
                self.physics_msg(PhysMsg::Done);
            }
            KnobInput::Step { dir, fine } => {
                self.phys.knob = None;
                set(self, crate::ui::knob::step_of(travel, dir, fine));
                self.physics_msg(PhysMsg::Done);
            }
            KnobInput::Lane | KnobInput::Context(_) => {}
        }
    }

    /// Setting `p` of `owner` as a bound slider's axes.
    pub(super) fn physics_axes(owner: u64, p: Param) -> Vec<Vec<Target>> {
        vec![vec![Target { track: 0, what: What::Physics { owner, param: p.index() } }]]
    }

    /// The physics targets the matrix offers: each setting of every tangent not on notes and of
    /// every row's physics transformer.
    pub(super) fn physics_offers(&self) -> Vec<super::matrix::Offer> {
        let mut out = Vec::new();
        let mut push = |thing: String, owner: u64| {
            for p in Param::ALL {
                out.push(super::matrix::Offer {
                    track: "physics".into(),
                    thing: thing.clone(),
                    param: p.name().into(),
                    kind: super::matrix::Kind::Physics,
                    target: Target { track: 0, what: What::Physics { owner, param: p.index() } },
                });
            }
        };
        for (i, s) in self.canvas.shapes.iter().enumerate() {
            for (k, t) in s.tangents.iter().enumerate().filter(|(_, t)| !t.notes) {
                push(format!("{} · tangent {}", self.source_label(&Source::Shape { index: i }), k + 1), t.id);
            }
        }
        for r in self.projects.meta.matrix.rows.iter().filter(|r| r.physics().is_some()) {
            push(format!("row · {}", self.source_label(&r.source)), r.id);
        }
        out
    }

    /// A tangent's label as a matrix source: "piano · shape 2 · tangent 1".
    pub(super) fn tangent_label(&self, id: u64) -> Option<String> {
        let (i, _) = phys::find(&self.canvas.shapes, id)?;
        let k = self.canvas.shapes[i].tangents.iter().position(|t| t.id == id)?;
        Some(format!("{} · tangent {}", self.source_label(&Source::Shape { index: i }), k + 1))
    }

    /// A tangent's colour (its place on its shape).
    pub(super) fn tangent_color_of(&self, id: u64) -> Option<Color> {
        let (i, _) = phys::find(&self.canvas.shapes, id)?;
        self.canvas.shapes[i].tangents.iter().position(|t| t.id == id).map(tangent_color)
    }

    /// Where a physics setting is in its travel (0…1).
    pub(super) fn physics_travel(&self, owner: u64, param: u8) -> Option<f32> {
        let p = Param::from_index(param)?;
        let (lo, hi) = p.range();
        Some((self.physics_settings(owner)?.get(p) - lo) / (hi - lo))
    }

    /// The ball paths the canvas draws (see the module notes).
    pub(super) fn ball_paths(&self) -> Vec<BallPath> {
        let playing = self.playing();
        let mut out = Vec::new();
        for (i, s) in self.canvas.shapes.iter().enumerate() {
            let selected = self.view.shape_sel.len() == 1 && self.view.shape_sel[0] == i;
            if (!selected && !playing) || !s.tangents.iter().any(Tangent::changes) {
                continue;
            }
            // As the shape shows (its offset and scale applied), as it renders.
            let Some(s) = self.shown_shape(i) else { continue };
            for (k, t) in s.tangents.iter().enumerate().filter(|(_, t)| t.changes()) {
                if let Some(pts) = phys::path_points(&s, t) {
                    out.push(BallPath { shape: i, pts, color: tangent_color(k), selected, edited: t.curve.is_some() });
                }
            }
        }
        out
    }

    /// The physics row of the lone selected shape's panel, and the open tangent's rows (each a
    /// panel row's height; see `tips`).
    pub(super) fn physics_rows(&self, shape: usize) -> Vec<super::tips::Row<'_>> {
        use super::shape_panel::STACK_H;
        use super::tips::ROW_H;
        let Some(s) = self.canvas.shapes.get(shape).filter(|s| !s.tangents.is_empty()) else { return Vec::new() };
        let msg = |m: PhysMsg| Message::Phys(m);
        let open = s.tangents.iter().enumerate().find(|(_, t)| self.phys.open == Some(t.id));
        // Its head: the word, and the way to add one at the line's end.
        let mut head = row![container(physics_header(open)).width(Length::Fill)].spacing(4).align_y(Alignment::Center).height(ROW_H);
        if s.tangents.len() < phys::MAX_TANGENTS {
            let plus = button(icon(Icon::Plus, 12.0, theme::text_dim())).padding([2, 4]).style(theme::icon_button(false)).on_press(msg(PhysMsg::Add));
            head = head.push(crate::ui::audio_header::tip(plus.into(), "a new physics tangent: a ball following this shape"));
        }
        let mut out: Vec<super::tips::Row<'_>> = vec![("physics", head.into(), ROW_H)];
        // The tangents' chips, four to a line (two with their targets' names).
        let many = s.tangents.len() > 2;
        let chip = |k: usize, t: &Tangent| -> Element<'_, Message> {
            let open = self.phys.open == Some(t.id);
            let mut body = row![dot(tangent_color(k), 6.0), text(format!("{}", k + 1)).type_size(theme::CAPTION).color(theme::text())]
                .spacing(3)
                .align_y(Alignment::Center);
            if !many {
                body = body.push(text(short(&self.tangent_target_word(t), 6)).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None));
            }
            button(body).padding([1, 5]).style(crate::ui::controls::option_style(open)).on_press(msg(PhysMsg::Open(t.id))).into()
        };
        let all: Vec<(usize, &Tangent)> = s.tangents.iter().enumerate().collect();
        for (n, line) in all.chunks(CHIPS_A_LINE).enumerate() {
            let chips = iced::widget::Row::with_children(line.iter().map(|(k, t)| chip(*k, t))).spacing(4).align_y(Alignment::Center).height(ROW_H);
            out.push((if n == 0 { "tangents" } else { "more tangents" }, chips.into(), ROW_H));
        }
        let Some((k, t)) = open else { return out };
        for p in Param::ALL {
            out.push((p.name(), self.physics_slider(t.id, p), STACK_H));
        }
        out.push(("target", self.tangent_target_row(k, t), STACK_H + 4.0));
        out
    }

    /// With no tangents yet, the quiet way to add one, in the panel's title line (so the panel
    /// is no taller): "physics +", faint.
    pub(super) fn physics_title_plus(&self, shape: usize) -> Option<Element<'_, Message>> {
        // A block chord plays its own notes: no ball.
        self.canvas.shapes.get(shape).filter(|s| s.tangents.is_empty() && s.block.is_none())?;
        let body = row![text("physics").type_size(theme::CAPTION).color(theme::text_faint()), icon(Icon::Plus, 10.0, theme::text_faint())]
            .spacing(3)
            .align_y(Alignment::Center);
        let b = button(body).padding([0, 2]).style(theme::icon_button(false)).on_press(Message::Phys(PhysMsg::Add));
        Some(crate::ui::audio_header::tip(b.into(), "a physics tangent: a ball following this shape"))
    }

    /// One setting's slider row (for a tangent or a row: `owner`).
    /// A bound slider (see `bind`): the app's lying fader, its readout, the driven value while
    /// rows (or a loop tried) move it; its lane under the shape's panel.
    pub(super) fn physics_slider(&self, owner: u64, p: Param) -> Element<'_, Message> {
        let look = super::shape_panel::stacked();
        // Where it does nothing now, its tip says why (always a tip: the tree keeps its shape).
        let tip = Some(self.physics_settings(owner).and_then(|s| phys::inert(&s, p)).unwrap_or(phys::about(p)));
        match self.binding(Self::physics_axes(owner, p), p.name(), tip) {
            Some(b) => self.bound_hslider(&b, Some(self.shape_panel_host()), look),
            None => iced::widget::Space::new().height(look.height).into(),
        }
    }

    /// A tangent's target: in a word ("notes", "cutoff", "—").
    pub(super) fn tangent_target_word(&self, t: &Tangent) -> String {
        if t.notes {
            return "notes".into();
        }
        let link = self.projects.meta.matrix.rows.iter().find(|r| r.source == (Source::Tangent { id: t.id })).and_then(|r| r.targets.first());
        link.map_or_else(|| "—".into(), |l| self.target_label(&l.target).rsplit(" · ").next().unwrap_or("").to_string())
    }

    fn tangent_target_row(&self, k: usize, t: &Tangent) -> Element<'_, Message> {
        let id = t.id;
        let picking = self.phys.picking == Some(id) && self.ctx.picking.is_some();
        let notes = button(text("notes").type_size(theme::CAPTION).color(theme::text()))
            .padding([1, 6])
            .style(crate::ui::controls::option_style(t.notes))
            .on_press(Message::Phys(PhysMsg::Notes(id)));
        let aim = button(icon(Icon::Target, 14.0, if picking { theme::accent() } else { theme::text_dim() }))
            .padding([1, 3])
            .style(theme::icon_button(picking))
            .on_press(Message::Phys(PhysMsg::Pick(id)));
        let aim = crate::ui::audio_header::tip(aim.into(), "target: click this, then any control the matrix reaches");
        // Its name with what it is aimed at on one line; under them the ways to aim it, and
        // (at the line's end) the tangent's removal.
        let word = if t.notes { String::new() } else { self.tangent_target_word(t) };
        let word = text(short(&word, 14)).type_size(theme::CAPTION).color(tangent_color(k)).wrapping(text::Wrapping::None);
        let remove = button(icon(Icon::Reset, 12.0, theme::text_dim()))
            .padding([2, 3])
            .style(theme::icon_button(false))
            .on_press(Message::Phys(PhysMsg::Remove(id)));
        let name = container(text("target").type_size(theme::CAPTION).color(theme::text_dim())).width(Length::Fill);
        let head = super::shape_panel::HEAD_H;
        let top = row![name, word].spacing(6).align_y(Alignment::Center).height(head);
        let h = super::shape_panel::STACK_H + 4.0;
        let controls = row![notes, aim, iced::widget::Space::new().width(Length::Fill), remove].spacing(4).align_y(Alignment::Center).height(h - head);
        iced::widget::column![top, controls].height(h).into()
    }

    /// The shapes and the matrix changed together by `f` (tangent ids come from the matrix):
    /// one undo step.
    pub(super) fn physics_edit(&mut self, what: &str, f: impl FnOnce(&mut Matrix, &mut Vec<Shape>)) {
        let (mut m, mut shapes) = (self.projects.meta.matrix.clone(), self.canvas.shapes.clone());
        f(&mut m, &mut shapes);
        if m == self.projects.meta.matrix && shapes == self.canvas.shapes {
            return;
        }
        let key = self.studio.gesture(what);
        self.projects.set_matrix(m);
        let mark = self.new_mark();
        let r = self.commit(&key, mark, shapes);
        self.studio.end_gesture();
        self.report(r);
        self.apply_matrix();
    }

    pub(super) fn physics_msg(&mut self, m: PhysMsg) {
        match m {
            PhysMsg::Add => {
                let [i] = self.view.shape_sel.as_slice() else { return };
                let i = *i;
                let mut made = None;
                self.physics_edit("physics-add", |m, shapes| {
                    let Some(s) = shapes.get_mut(i).filter(|s| s.tangents.len() < phys::MAX_TANGENTS) else { return };
                    let id = m.next_id();
                    let notes = !s.tangents.iter().any(|t| t.notes);
                    s.tangents.push(Tangent::new(id, notes));
                    made = Some(id);
                });
                if made.is_some() {
                    self.phys.open = made;
                }
            }
            PhysMsg::Open(id) => {
                self.phys.open = if self.phys.open == Some(id) { None } else { Some(id) };
                self.phys.bend_sel = None;
            }
            PhysMsg::Set(owner, p, v) => self.physics_set(owner, p, v),
            PhysMsg::Done => {
                if self.phys.drag.take().is_some() {
                    self.studio.end_gesture();
                }
                self.matrix_done();
            }
            PhysMsg::Notes(id) => self.physics_edit("physics-notes", |m, shapes| {
                let Some((i, t)) = phys::find(shapes, id) else { return };
                let on = !t.notes;
                for x in &mut shapes[i].tangents {
                    x.notes = if x.id == id { on } else { x.notes && !on };
                }
                // On notes: its rows (and the targets on its settings) go.
                if on {
                    m.rows.retain(|r| r.source != (Source::Tangent { id }));
                    m.drop_physics(id);
                }
            }),
            PhysMsg::Pick(id) => {
                let Some((i, _)) = phys::find(&self.canvas.shapes, id) else { return };
                if self.ctx.picking.is_some() && self.phys.picking == Some(id) {
                    self.ctx.picking = None;
                    self.phys.picking = None;
                    return;
                }
                self.ctx.menu = None;
                self.ctx.axes.clear();
                self.ctx.picking = Some(i);
                self.phys.picking = Some(id);
                self.phys.open = Some(id);
            }
            PhysMsg::Remove(id) => {
                self.physics_edit("physics-remove", |_, shapes| {
                    for s in shapes.iter_mut() {
                        s.tangents.retain(|t| t.id != id);
                    }
                });
                if self.phys.open == Some(id) {
                    self.phys.open = None;
                }
            }
            PhysMsg::Reset(id) => {
                self.phys.bend_sel = None;
                self.physics_edit("physics-reset", |_, shapes| {
                    if let Some(t) = shapes.iter_mut().flat_map(|s| s.tangents.iter_mut()).find(|t| t.id == id) {
                        t.curve = None;
                    }
                });
            }
            PhysMsg::Row(id, on) => self.edit_matrix("matrix-physics", |m| {
                if let Some(r) = m.row_mut(id) {
                    r.set_physics(on.then(Settings::default));
                }
                if !on {
                    m.drop_physics(id);
                }
            }),
        }
    }

    /// A setting moved: a tangent's within one gesture until the release (its shape commits
    /// under one mark), a row's as the matrix's live edit.
    fn physics_set(&mut self, owner: u64, p: Param, v: f32) {
        if let Some((i, t)) = phys::find(&self.canvas.shapes, owner) {
            if t.settings.get(p) == v {
                return;
            }
            if self.phys.drag.is_none() {
                let key = self.studio.gesture("physics");
                let mark = self.new_mark();
                self.phys.drag = Some((key, mark));
            }
            let Some((key, mark)) = self.phys.drag.clone() else { return };
            let mut shapes = self.canvas.shapes.clone();
            if let Some(x) = shapes[i].tangents.iter_mut().find(|x| x.id == owner) {
                x.settings = x.settings.with(p, v);
            }
            let r = self.commit(&key, mark, shapes);
            self.report(r);
            self.apply_matrix();
            return;
        }
        self.matrix_live("matrix-physics", |m| {
            if let Some(r) = m.row_mut(owner)
                && let Some(s) = r.physics()
            {
                r.set_physics(Some(s.with(p, v)));
            }
        });
    }

    /// Pick mode for a tangent connects it: its row gets `targets` (made if it has none), it
    /// leaves the notes. One undo step. False when no tangent was being picked for.
    pub(super) fn connect_tangent(&mut self, targets: Vec<Target>) -> bool {
        let Some(id) = self.phys.picking.take() else { return false };
        // Its own settings cannot be its target.
        let targets: Vec<Target> = targets.into_iter().filter(|t| !matches!(t.what, What::Physics { owner, .. } if owner == id)).collect();
        if targets.is_empty() {
            self.report(Err("a tangent cannot move its own settings".into()));
            return true;
        }
        let mut full = false;
        self.physics_edit("physics-target", |m, shapes| {
            let Some((i, _)) = phys::find(shapes, id) else { return };
            if let Some(x) = shapes[i].tangents.iter_mut().find(|x| x.id == id) {
                x.notes = false;
            }
            match m.rows.iter_mut().find(|r| r.source == (Source::Tangent { id })) {
                Some(r) => r.targets = targets.into_iter().take(matrix::MAX_TARGETS).map(matrix::Link::full).collect(),
                None => full = m.add_row(Source::Tangent { id }, targets).is_none(),
            }
        });
        if full {
            self.report(Err(format!("{} matrix rows at most", matrix::MAX_ROWS)));
        }
        true
    }
}

/// Look steps (see `look`): `physics-shape` (a zig-zag curve melody over two bars, in view,
/// selected), `tangent:<target>:<gravity>,<inertia>,<friction>,<attraction>` (a tangent on the
/// lone selected shape with those settings, targeted as a hand would: `notes`, `none`, or
/// through pick mode `cutoff`, `volume`, `pan`, `aux-solo`), `physics-open:<n>` (its nth
/// tangent's settings open in the popup, 0: none), `row-physics:<g>,<i>,<f>,<a>` (the first
/// matrix row given a physics transformer). False when `name` is none of them.
pub(super) fn look_step(app: &mut Tangents, name: &str) -> bool {
    use crate::model::shapes::{Anchor, Pt};
    let numbers = |s: &str| -> Option<Settings> {
        let v: Vec<f32> = s.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
        let [g, i, f, a] = v.as_slice() else { return None };
        Some(Settings { gravity: *g, inertia: *i, friction: *f, attraction: *a })
    };
    if name == "physics-shape" {
        let _ = app.update(Message::SetCanvasTool(crate::state::CanvasTool::Select));
        let (v, h) = (app.canvas_view(), app.view.roll_size.height);
        let (lo, hi) = (v.to_pt(0.0, h * 0.7).d.round(), v.to_pt(0.0, h * 0.3).d.round());
        // Two bars at least (one added to a one-bar arrangement), then over the arrangement (8
        // beats of drawing squeezed into it if it is shorter).
        if app.studio.total_ticks() < 2 * app.studio.ticks_per_bar() {
            let _ = app.update(Message::Canvas(crate::ui::canvas::CanvasInput::Bars(crate::model::bars::BarStep::Add)));
        }
        // Over the arrangement (8 beats of drawing squeezed into it if it is shorter).
        let beats = app.studio.total_ticks() as f64 / app.studio.ticks_per_beat().max(1) as f64;
        let k = (beats / 8.0).min(1.0);
        let pts = [(0.0, lo), (1.0, hi), (1.5, lo + (hi - lo) * 0.3), (2.5, hi - 1.0), (3.0, lo), (5.0, lo), (5.5, hi), (7.0, lo + (hi - lo) * 0.5)];
        let anchors = pts.iter().map(|&(t, d)| Anchor::corner(Pt::new(t * k, d))).collect();
        let mut shapes = app.canvas.shapes.clone();
        shapes.push(Shape::new(app.studio.active, anchors));
        app.edit_shapes("look", shapes);
        app.view.shape_sel = vec![app.canvas.shapes.len() - 1];
        return true;
    }
    if let Some(n) = name.strip_prefix("physics-open:") {
        let Ok(n) = n.parse::<usize>() else { return false };
        let [i] = app.view.shape_sel.as_slice() else { return false };
        app.phys.open = n.checked_sub(1).and_then(|k| app.canvas.shapes.get(*i)?.tangents.get(k)).map(|t| t.id);
        return true;
    }
    if let Some(rest) = name.strip_prefix("row-physics:") {
        let Some(s) = numbers(rest) else { return false };
        let Some(id) = app.projects.meta.matrix.rows.first().map(|r| r.id) else { return false };
        app.physics_msg(PhysMsg::Row(id, true));
        for p in Param::ALL {
            app.physics_msg(PhysMsg::Set(id, p, s.get(p)));
        }
        app.physics_msg(PhysMsg::Done);
        return true;
    }
    let Some((target, rest)) = name.strip_prefix("tangent:").and_then(|r| r.split_once(':')) else { return false };
    let Some(s) = numbers(rest) else { return false };
    let [shape] = app.view.shape_sel.as_slice() else { return false };
    let shape = *shape;
    let _ = app.update(Message::Phys(PhysMsg::Add));
    let Some(t) = app.canvas.shapes.get(shape).and_then(|x| x.tangents.last()).cloned() else { return false };
    for p in Param::ALL {
        let _ = app.update(Message::Phys(PhysMsg::Set(t.id, p, s.get(p))));
    }
    let _ = app.update(Message::Phys(PhysMsg::Done));
    let press = |m: &str| -> Option<(Message, Message)> {
        use crate::model::mix::Channel;
        use crate::ui::knob::KnobInput;
        let inst = Channel::Inst(app.studio.active);
        Some(match m {
            "cutoff" => {
                (super::bind::inst_knob(app, "cutoff", KnobInput::Begin), super::bind::inst_knob(app, "cutoff", KnobInput::End))
            }
            "volume" => {
                (super::bind::strip_volume(app, inst, KnobInput::Begin), super::bind::strip_volume(app, inst, KnobInput::End))
            }
            "pan" => (super::bind::strip_pan(app, inst, KnobInput::Begin), super::bind::strip_pan(app, inst, KnobInput::End)),
            "aux-solo" => {
                use crate::ui::switch::SwitchInput;
                let host = Some(app.aux_solo_host());
                (super::bind::aux_switch(app, SwitchInput::Press, host.clone()), super::bind::aux_switch(app, SwitchInput::Release, host))
            }
            _ => return None,
        })
    };
    match target {
        "notes" => {
            if !app.canvas.shapes[shape].tangents.iter().any(|x| x.id == t.id && x.notes) {
                let _ = app.update(Message::Phys(PhysMsg::Notes(t.id)));
            }
        }
        "none" => {
            if t.notes {
                let _ = app.update(Message::Phys(PhysMsg::Notes(t.id)));
            }
        }
        other => {
            let Some((down, up)) = press(other) else { return false };
            let _ = app.update(Message::Phys(PhysMsg::Pick(t.id)));
            let _ = app.update(down);
            let _ = app.update(up);
        }
    }
    app.phys.open = Some(t.id);
    true
}

/// The physics section's header: "physics"; with the open tangent's curve drawn by hand (see
/// `bend`), "edited" in its colour, a press resetting it to physics. One button either way (the
/// tree keeps its shape).
fn physics_header<'a>(open: Option<(usize, &Tangent)>) -> Element<'a, Message> {
    let edited = open.filter(|(_, t)| t.curve.is_some());
    let (word, c) = match edited {
        Some((k, _)) => ("edited", tangent_color(k)),
        None => ("physics", theme::text_dim()),
    };
    let b = button(text(word).type_size(theme::CAPTION).color(c).wrapping(text::Wrapping::None))
        .padding([1, 0])
        .style(theme::icon_button(false))
        .on_press_maybe(edited.map(|(_, t)| Message::Phys(PhysMsg::Reset(t.id))));
    let tip = if edited.is_some() {
        "curve edited by hand: its settings are kept but move nothing.\nclick: reset to physics"
    } else {
        "a ball's path solved from its settings.\nopen a tangent and drag its points on the canvas to draw your own"
    };
    crate::ui::audio_header::tip(b.into(), tip)
}

/// A filled dot `d` across.
fn dot<'a>(c: Color, d: f32) -> Element<'a, Message> {
    container(iced::widget::Space::new().width(d).height(d))
        .style(move |_| container::Style {
            background: Some(c.into()),
            border: iced::Border { radius: (d / 2.0).into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

fn short(s: &str, max: usize) -> String {
    super::context::short(s, max)
}

#[cfg(test)]
mod tests;
