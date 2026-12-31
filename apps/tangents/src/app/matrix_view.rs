//! The matrix window laid out (see `matrix_window` for what it does): a title strip to move it
//! by; under it the rows as a flow chart, a big "+" when there are none, or the picker in their
//! place.

use crate::ui::theme::{Ruled as _, Typeset as _};
use super::matrix::Kind;
use super::matrix_window::{
    LinkView, MatrixMsg, PickFor, PickMsg, Picker, RowView, SEARCH_ID, SourcePick, filter_offers, filter_sources, target_tip, tracks_of, tree,
};
use super::{Message, Tangents};
use crate::model::matrix::{self, MAX_ROWS, MAX_TARGETS, Source};
use crate::state::{CANVAS_TOOLS, CanvasTool};
use crate::ui::backdrop::Backdrop;
use crate::ui::controls::{self, led};
use crate::ui::fader::Fader;
use crate::ui::icons::{Icon, icon};
use crate::ui::matrix::{CurveCanvas, RangeBar, Trace};
use crate::ui::theme::{self, TEXT_SM, fade};
use crate::ui::xy::{self, Xy};
use iced::widget::tooltip::Position;
use iced::widget::{Column, button, column, container, mouse_area, row, slider, space, stack, text, text_input};
use iced::{Alignment, Color, Element, Length, Padding};

/// The title strip's height (the traffic lights sit in it on macOS).
const TITLE_H: f32 = 44.0;
/// Room for the traffic lights before the title.
const LIGHTS_W: f32 = if cfg!(target_os = "macos") { 78.0 } else { 18.0 };
const SOURCE_W: f32 = 200.0;
const TRACE_H: f32 = 54.0;
const SCOPE_W: f32 = 160.0;
const TARGET_W: f32 = 250.0;
const CURVE_H: f32 = 150.0;
/// The most parameters a picker column lists (the search narrows the rest).
const LIST_MAX: usize = 400;

fn msg(m: MatrixMsg) -> Message {
    Message::Matrix(m)
}

fn pick(p: PickMsg) -> Message {
    Message::Matrix(MatrixMsg::Pick(p))
}

fn tip<'a>(e: impl Into<Element<'a, Message>>, s: impl Into<String>, at: Position) -> Element<'a, Message> {
    iced::widget::tooltip(e, container(text(s.into()).type_size(theme::CAPTION)).padding([4, 8]).max_width(360).style(theme::popover), at).gap(4).into()
}

fn small(s: impl Into<String>, color: Color) -> iced::widget::Text<'static> {
    text(s.into()).type_size(theme::CAPTION).color(color).wrapping(text::Wrapping::None)
}

/// A connector between the flow chart's stages.
fn wire<'a>() -> Element<'a, Message> {
    container(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line_strong()))).width(18).center_y(TRACE_H).into()
}

impl Tangents {
    pub(super) fn matrix_view(&self) -> Element<'_, Message> {
        let strip = mouse_area(space().width(Length::Fill).height(TITLE_H)).on_press(msg(MatrixMsg::Drag));
        let rows = &self.projects.meta.matrix.rows;
        let mut title =
            row![space().width(LIGHTS_W), text("matrix").type_size(theme::TEXT_MD).color(theme::text_dim())].spacing(10).align_y(Alignment::Center);
        if !rows.is_empty() {
            title = title.push(small(format!("{} / {MAX_ROWS} rows", rows.len()), theme::text_faint()));
        }
        title = title.push(space().width(Length::Fill));
        if self.mx.picker.is_none() && !rows.is_empty() {
            title = title.push(controls::action("+ connect", (rows.len() < MAX_ROWS).then(|| pick(PickMsg::Open))));
        }
        let title = container(title.padding(Padding { right: theme::OUTER, ..Padding::ZERO })).height(TITLE_H).center_y(TITLE_H);
        let body: Element<'_, Message> = match &self.mx.picker {
            Some(p) => self.picker_view(p),
            None if rows.is_empty() => empty_view(),
            None => self.rows_view(),
        };
        let content = column![title, container(body).padding(Padding { top: 4.0, ..Padding::new(theme::OUTER) }).height(Length::Fill)];
        let mut layers = stack![Backdrop, strip, content];
        if let Some((s, _)) = &self.status {
            let toast = container(text(s.clone()).type_size(TEXT_SM)).padding([8, 16]).style(theme::toast);
            layers = layers.push(container(toast).center_x(Length::Fill).align_bottom(Length::Fill).padding(22));
        }
        container(layers).id(super::keys::MATRIX_ROOT).width(Length::Fill).height(Length::Fill).into()
    }

    fn rows_view(&self) -> Element<'_, Message> {
        let passes = self.matrix_passes();
        let views = self.matrix_rows(passes);
        let list = Column::from_iter(views.iter().map(|r| self.row_view(r, passes))).spacing(10).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO });
        theme::scroll(list).height(Length::Fill).into()
    }

    fn row_view(&self, r: &RowView, passes: f64) -> Element<'_, Message> {
        let id = r.id;
        let color = self.row_color(&r.source);
        let on =
            button(led(r.enabled, theme::accent(), true)).padding(6).style(controls::toggle_style(r.enabled)).on_press(msg(MatrixMsg::Enable(id)));
        let on = tip(on, if r.enabled { "on: click to bypass" } else { "bypassed: the targets go back to their own values" }, Position::Right);
        let dim = !r.enabled;
        let remove = tip(crate::ui::menu::icon_button(Icon::Trash, 14.0, Some(msg(MatrixMsg::Remove(id))), false), "remove the row", Position::Left);
        let flow = row![
            on,
            self.source_box(r, color),
            wire(),
            self.transformer_box(r),
            self.physics_box(r),
            wire(),
            self.scope_box(r, color, passes),
            wire(),
            self.targets_box(r, color, dim),
            space().width(Length::Fill),
            remove
        ]
        .spacing(4)
        .align_y(Alignment::Start);
        let mut card = column![flow].spacing(10);
        if self.mx.curve_open == Some(id)
            && let Some(cid) = r.curve
        {
            card = card.push(self.curve_editor(cid, color));
        }
        let lit = self.mx.flash == Some(id);
        container(card).padding(10).style(move |t| if lit { theme::card_lit(t) } else { theme::card(t) }).width(Length::Fill).into()
    }

    /// A row's colour: its shape's instrument's, the accent for a curve.
    pub(super) fn row_color(&self, s: &Source) -> Color {
        match s {
            Source::Shape { index } => self.canvas.shapes.get(*index).map_or(theme::accent(), |sh| {
                if sh.mod_curve { theme::curve_ink(self.look.prefs.curve_colour) } else { crate::ui::theme::track_ink(self.inst_color(sh.inst)) }
            }),
            Source::Tangent { id } => self.tangent_color_of(*id).unwrap_or_else(theme::accent),
            Source::Curve { .. } | Source::Control { .. } => theme::accent(),
        }
    }

    /// A controller row's recent values (oldest first; at least where it is now).
    fn live_history(&self, r: &RowView) -> Vec<f32> {
        let mut v: Vec<f32> = self.ctl.history.get(&r.id).map(|h| h.iter().copied().collect()).unwrap_or_default();
        if v.is_empty()
            && let Some(now) = self.live_value(r.id)
        {
            v = vec![now, now];
        }
        v
    }

    fn source_box(&self, r: &RowView, color: Color) -> Element<'_, Message> {
        let mut head = row![small(r.source_label.clone(), theme::text_dim())].spacing(6).align_y(Alignment::Center);
        let body: Element<'_, Message> = match (r.source_missing, self.mx.previews.get(&r.id)) {
            (Some(m), _) => missing_box(m, SOURCE_W, TRACE_H),
            // A controller: its value as it moves (the last few seconds, now at the right).
            (None, _) if r.control.is_some() => {
                let values = self.live_history(r);
                let dot = values.last().map(|v| (1.0, *v));
                let trace = Trace { values, dot, color, rails: false, dim: !r.enabled }.view(SOURCE_W, TRACE_H);
                tip(trace, "live: the controller's value (after its slew, or its rate), the last few seconds", Position::Bottom)
            }
            (None, Some(p)) => {
                let values = sample_line(&p.source, SOURCE_W as usize / 2);
                let v = soundcraft_mix::sample_signal(&p.source, f64::from(r.read));
                Trace { values, dot: Some((r.read, v)), color, rails: false, dim: !r.enabled }.view(SOURCE_W, TRACE_H)
            }
            (None, None) => missing_box("…", SOURCE_W, TRACE_H),
        };
        if r.curve.is_some() {
            let open = self.mx.curve_open == Some(r.id);
            let b = button(icon(if open { Icon::ChevronUp } else { Icon::Pencil }, 11.0, if open { theme::text() } else { theme::text_faint() }))
                .padding(2)
                .style(theme::icon_button(open))
                .on_press(msg(MatrixMsg::ToggleCurve(r.id)));
            head = head.push(space().width(Length::Fill)).push(tip(b, if open { "fold the curve back" } else { "draw the curve" }, Position::Top));
        }
        let body = match r.curve {
            Some(_) => mouse_area(body).on_double_click(msg(MatrixMsg::ToggleCurve(r.id))).into(),
            None => body,
        };
        column![head.width(SOURCE_W), body].spacing(4).width(SOURCE_W).into()
    }

    fn transformer_box(&self, r: &RowView) -> Element<'_, Message> {
        if let Some(c) = &r.control {
            return self.controller_transformer(r, c);
        }
        let id = r.id;
        let (x, y) = r.st.puck();
        let depth = format!("{:+.2}", r.st.depth);
        let pad = xy::view(
            Xy { x, y, color: theme::accent(), readout: (r.speed.to_string(), depth), dim: !r.enabled, lift: false, route: Default::default(), watermark: None },
            move |i| msg(MatrixMsg::Pad(id, i)),
        );
        let pad = tip(
            pad,
            "speed across: faster left, slower right (steps, ×1 in the middle)\ndepth up: as drawn at the bottom, flat in the middle, upside down at the top\ndouble-click: back to ×1, as drawn",
            Position::Bottom,
        );
        let tangent = tip(
            controls::toggle("tangent", r.st.tangent, Some(msg(MatrixMsg::Tangent(id)))),
            "the source's slope instead of the source: rising above the middle, falling below",
            Position::Bottom,
        );
        let gain = gain_row(id, r.st.gain, 64.0);
        let side = column![small(format!("{}  ·  depth {:+.2}", r.speed, r.st.depth), theme::text()), tangent, gain].spacing(2);
        container(row![pad, side].spacing(8).align_y(Alignment::Center)).padding([2, 6]).style(theme::card).into()
    }

    /// A row's physics transformer (see `physics`): "+ physics" without one; with one its four
    /// settings, each a slider, and × to take it away.
    fn physics_box(&self, r: &RowView) -> Element<'_, Message> {
        let id = r.id;
        let Some(s) = r.physics else {
            let b = button(container(icon(Icon::Physics, 14.0, theme::text_dim())).center(Length::Fill))
                .width(24)
                .height(24)
                .padding(0)
                .style(theme::icon_button(false))
                .on_press(Message::Phys(super::physics::PhysMsg::Row(id, true)));
            return tip(container(b).center_y(TRACE_H), "physics: a ball follows the source (inertia, friction, gravity, attraction)", Position::Bottom);
        };
        let mut col = column![].spacing(1).width(150);
        // Each setting a bound slider (see `bind`): the move menu, pick mode, its driven value.
        let look = super::bind::SliderLook { label_w: 48.0, lead: 0.0, value_w: 32.0, height: 15.0, gap: 4.0, cut: false, stacked: false };
        for p in soundcraft_mix::physics::Param::ALL {
            if let Some(b) = self.binding(Self::physics_axes(id, p), p.name(), Some(crate::model::physics::inert(&s, p).unwrap_or(crate::model::physics::about(p)))) {
                col = col.push(self.bound_hslider(&b, None, look));
            }
        }
        let off = button(icon(Icon::Reset, 10.0, theme::text_faint())).padding(2).style(theme::icon_button(false)).on_press(Message::Phys(super::physics::PhysMsg::Row(id, false)));
        let head = row![icon(Icon::Physics, 12.0, theme::text_dim()), small("physics".to_string(), theme::text_dim()), space().width(Length::Fill), tip(off, "take the physics away", Position::Top)]
            .spacing(4)
            .align_y(Alignment::Center);
        container(column![head, col].spacing(2)).padding([2, 6]).style(theme::card).into()
    }

    /// A controller row's transformer: the pad for the depth only (no speed), the rate in place
    /// of the tangent, the slew, the gain; a stick's position or nudge.
    fn controller_transformer(&self, r: &RowView, c: &crate::controls::Control) -> Element<'_, Message> {
        use crate::controls::{Control, PadInput, StickMode};
        let id = r.id;
        let (_, y) = r.st.puck();
        let depth = format!("{:+.2}", r.st.depth);
        let pad = xy::view(
            Xy { x: 0.5, y, color: theme::accent(), readout: ("no speed".into(), depth), dim: !r.enabled, lift: false, route: Default::default(), watermark: None },
            move |i| msg(MatrixMsg::Pad(id, i)),
        );
        let pad = tip(
            pad,
            "depth up: as it comes at the bottom, flat in the middle, upside down at the top
a controller has no speed
double-click: as it comes",
            Position::Bottom,
        );
        let rate = tip(
            controls::toggle("rate", r.st.tangent, Some(msg(MatrixMsg::Tangent(id)))),
            "how fast it moves instead of where it is: rising above the middle, falling below, still in the middle",
            Position::Bottom,
        );
        let slew = slider(0.0..=1.0, matrix::slew_pos(r.st.slew), move |p| msg(MatrixMsg::Slew(id, p)))
            .step(0.001_f32)
            .on_release(msg(MatrixMsg::Done))
            .width(64)
            .style(theme::thin_slider);
        let slew = tip(
            row![slew, small(matrix::slew_text(r.st.slew), theme::text_dim())].spacing(4).align_y(Alignment::Center),
            "glides to where the controller is, taking about this long",
            Position::Bottom,
        );
        let gain = gain_row(id, r.st.gain, 64.0);
        // (A contraption's sensor has its own smoothing, and the engine keeps its value: no rate, no
        // slew, see `sensors`.)
        let mut side = if let Control::Sensor { .. } = c {
            column![small(format!("depth {:+.2}", r.st.depth), theme::text()), gain].spacing(2)
        } else {
            column![small(format!("depth {:+.2}", r.st.depth), theme::text()), rate, slew, gain].spacing(2)
        };
        if let Control::Pad { input: PadInput::Stick { mode, .. }, .. } = c {
            let pick = |label: &str, m: StickMode| (label.to_string(), *mode == m, Some(msg(MatrixMsg::StickMode(id, m))));
            let modes = controls::group(vec![pick("position", StickMode::Position), pick("nudge", StickMode::Nudge)]);
            side = side.push(tip(
                modes,
                "position: where the stick is (centred: the middle)
nudge: pushing moves the value along, let go it stays",
                Position::Bottom,
            ));
        }
        container(row![pad, side].spacing(8).align_y(Alignment::Center)).padding([2, 6]).style(theme::card).into()
    }

    fn scope_box(&self, r: &RowView, color: Color, passes: f64) -> Element<'_, Message> {
        if r.control.is_some() && r.source_missing.is_none() {
            let values: Vec<f32> = self.live_history(r).into_iter().map(|v| r.st.apply(v)).collect();
            let dot = r.out.map(|o| (1.0, o));
            let body = Trace { values, dot, color, rails: true, dim: !r.enabled }.view(SCOPE_W, TRACE_H);
            let body = tip(body, "what the targets get, live: flat tops are clipped at the rails", Position::Bottom);
            return column![small("out", theme::text_faint()), body].spacing(4).into();
        }
        let body: Element<'_, Message> = match (r.source_missing, self.mx.previews.get(&r.id)) {
            (None, Some(p)) => {
                // This pass of the arrangement as the row plays it: the speed, the depth, the
                // gain and the clip.
                let ratio = r.ratio;
                let pass = passes.floor();
                let n = SCOPE_W as usize / 2;
                let values = (0..n).map(|k| r.st.apply(soundcraft_mix::sample_signal(&p.signal, (pass + k as f64 / n as f64) * ratio))).collect();
                let dot = r.out.map(|o| ((passes - pass) as f32, o));
                Trace { values, dot, color, rails: true, dim: !r.enabled }.view(SCOPE_W, TRACE_H)
            }
            _ => missing_box("no signal", SCOPE_W, TRACE_H),
        };
        let body = tip(body, "what the targets get over this pass: flat tops are clipped at the rails", Position::Bottom);
        column![small("out", theme::text_faint()), body].spacing(4).into()
    }

    fn targets_box(&self, r: &RowView, color: Color, dim: bool) -> Element<'_, Message> {
        let id = r.id;
        let mut col = Column::new().spacing(4).width(TARGET_W);
        for (i, l) in r.targets.iter().enumerate() {
            col = col.push(target_box((id, i), l, color, dim, TARGET_W, true));
        }
        if r.targets.is_empty() {
            col = col.push(small("no target yet", theme::text_faint()));
        }
        if r.targets.len() < MAX_TARGETS {
            col = col.push(controls::action("+ target", Some(msg(MatrixMsg::AddTargets(id)))));
        }
        col.push(self.parts_line(r)).into()
    }

    /// The parts row `r` plays in: "all", or the ones picked (several may be); nothing while
    /// the project has no parts.
    fn parts_line(&self, r: &RowView) -> Element<'_, Message> {
        let sections = &self.projects.meta.sections;
        if sections.is_empty() && r.parts.is_empty() {
            return space().height(0).into();
        }
        if !r.scoped {
            let words = small("parts: all", theme::text_faint());
            return tip(words, "drawn into the notes beforehand: the same in every part", Position::Bottom);
        }
        let id = r.id;
        let chip = |label: String, on: bool, part: Option<u64>| -> Element<'_, Message> {
            let ink = if on { theme::text() } else { theme::text_faint() };
            let words = text(label).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None);
            button(words).padding([1, 6]).style(controls::toggle_style(on)).on_press(msg(MatrixMsg::Parts(id, part))).into()
        };
        let mut chips = row![small("parts", theme::text_faint()), chip("all".into(), r.parts.is_empty(), None)].spacing(2).align_y(Alignment::Center);
        for s in sections {
            chips = chips.push(chip(s.name.clone(), r.parts.contains(&s.id), Some(s.id)));
        }
        let chips = container(chips.wrap().vertical_spacing(2)).width(TARGET_W);
        tip(chips, "the parts this row plays in: all, or only those picked; while none of them plays, its targets follow their other rows, else their own values", Position::Bottom)
    }

    /// A curve's rectangle, its tools beside it.
    fn curve_editor(&self, cid: u64, color: Color) -> Element<'_, Message> {
        let Some(c) = self.projects.meta.matrix.curve(cid) else { return space().into() };
        let mut tools = Column::new().spacing(2).align_x(Alignment::Center);
        for (t, name, key) in CANVAS_TOOLS.into_iter().filter(|t| t.0.draws() || t.0 == CanvasTool::Select) {
            let glyph = t.icon(self.view.wave_kind);
            let on = self.mx.tool == t;
            let b = button(container(icon(glyph, 15.0, if on { theme::text() } else { theme::text_dim() })).center(Length::Fill))
                .width(30)
                .height(30)
                .padding(0)
                .style(theme::tool_button(on))
                .on_press(msg(MatrixMsg::CurveTool(t)));
            tools = tools.push(tip(b, format!("{name}  {key}"), Position::Right));
        }
        let clear = tip(
            crate::ui::menu::icon_button(Icon::Trash, 13.0, (!c.strokes.is_empty()).then(|| msg(MatrixMsg::ClearCurve(cid))), false),
            "clear the curve",
            Position::Right,
        );
        tools = tools.push(clear);
        let beats = self.arrangement_beats();
        let bars = (beats / 4.0).round().max(1.0) as usize;
        let len = self.studio.total_ticks();
        let head = (len > 0).then(|| (self.head_ticks() as f64 / len as f64) as f32);
        let canvas = CurveCanvas {
            strokes: &c.strokes,
            draft: self.curve_draft(),
            selected: self.mx.curve.selected,
            bars,
            head,
            color,
            tool: self.mx.tool,
        }
        .view(CURVE_H, move |i| msg(MatrixMsg::Curve(cid, i)));
        let hint = match self.mx.tool {
            CanvasTool::Select => {
                "click a stroke to select it, drag it or its box; cmd on a corner distorts, cmd alt tapers, cmd on an edge skews; alt wheel: a wave's frequency"
            }
            CanvasTool::Brush => "draw freely; drag a stroke's handles (alt: only the one), double-click adds or removes one; later strokes win where they overlap",
            CanvasTool::Line => "drag a straight line",
            CanvasTool::Curve => "click anchors; return or a double-click ends it, escape drops it",
            CanvasTool::Wave => "drag a box; the wheel while dragging sets the frequency",
            CanvasTool::Knife | CanvasTool::Block => "",
        };
        let label = self.curve_wave_label();
        let hint = label.as_deref().unwrap_or(hint);
        let mut name = row![small(c.name.clone(), theme::text_dim()), small(hint, theme::text_faint())].spacing(12).align_y(Alignment::Center);
        // The selected stroke's shape menu (as the canvas' right-click menu has it).
        for (words, op) in self.stroke_ops() {
            name = name.push(controls::action(words, Some(msg(MatrixMsg::Stroke(op)))));
        }
        row![tools, column![name, canvas].spacing(4)].spacing(8).into()
    }

    fn picker_view<'a>(&'a self, p: &'a Picker) -> Element<'a, Message> {
        let offers = self.matrix_offers();
        let search = text_input("search sources and targets", &p.query)
            .id(SEARCH_ID)
            .on_input(|q| pick(PickMsg::Query(q)))
            .ruled(theme::TEXT_MD, [5.0, 8.0])
            .width(280);
        let mut kinds = vec![("all".to_string(), p.kind.is_none(), Some(pick(PickMsg::Kind(None))))];
        for k in [Kind::Mixer, Kind::Instrument, Kind::DrumRow, Kind::Effect, Kind::Plugin, Kind::Variance, Kind::Chords, Kind::Shape] {
            kinds.push((k.label().to_string(), p.kind == Some(k), Some(pick(PickMsg::Kind(Some(k))))));
        }
        let mut tracks = vec![("all tracks".to_string(), p.track.is_none(), Some(pick(PickMsg::Track(None))))];
        for (t, name) in tracks_of(&offers) {
            tracks.push((name, p.track == Some(t), Some(pick(PickMsg::Track(Some(t))))));
        }
        let tracks =
            theme::scroll_x(controls::group(tracks));
        let filters = row![search, controls::group(kinds), container(tracks).width(Length::Fill)].spacing(12).align_y(Alignment::Center);

        // Sources.
        let sources: Element<'a, Message> = match p.for_ {
            PickFor::Rows => {
                let items = self.source_items();
                let shown = filter_sources(&items, &p.query, p.track);
                let mut col = Column::new().spacing(1);
                let mut group: Option<String> = None;
                for it in shown {
                    if group.as_deref() != Some(it.group.as_str()) && !it.group.is_empty() {
                        col = col.push(container(small(it.group.clone(), theme::text_faint())).padding(Padding { top: 8.0, ..Padding::ZERO }));
                    }
                    group = Some(it.group.clone());
                    if it.pick == SourcePick::Motion {
                        col = col.push(container(small(it.label.clone(), fade(theme::text_faint(), controls::DISABLED))).padding([3, 6]));
                        continue;
                    }
                    let learning = matches!(it.pick, SourcePick::Learn(k) if self.ctl.controls.hub.learning() == Some(k));
                    let on = p.sources.contains(&it.pick) || learning;
                    let fresh = matches!(it.pick, SourcePick::NewCurve | SourcePick::NewPad | SourcePick::NewSlider | SourcePick::Learn(_));
                    let ink = if fresh { theme::accent() } else { theme::text_dim() };
                    col = col.push(choice(it.label.clone(), on, ink, pick(PickMsg::Source(it.pick.clone()))));
                }
                if !items.iter().any(|i| matches!(i.pick, SourcePick::Is(Source::Curve { .. } | Source::Shape { .. }))) {
                    col = col.push(container(small("no curves yet, no shapes on the canvas", theme::text_faint())).padding([6, 0]));
                }
                theme::scroll(col).height(Length::Fill).into()
            }
            PickFor::Targets(id) => {
                let label = self.projects.meta.matrix.rows.iter().find(|r| r.id == id).map_or_else(String::new, |r| self.source_label(&r.source));
                column![small("adding targets to the row on", theme::text_faint()), small(label, theme::text())].spacing(4).into()
            }
        };
        let transformers = column![
            choice("standard".into(), true, theme::text_dim(), pick(PickMsg::Query(p.query.clone()))),
            small("speed · depth · tangent · gain", theme::text_faint()),
            container(small("more transformers later", fade(theme::text_faint(), controls::DISABLED))).padding([8, 0]),
        ]
        .spacing(4);

        // Targets: a tree by track, then thing.
        let have = match p.for_ {
            PickFor::Targets(id) => self.projects.meta.matrix.rows.iter().find(|r| r.id == id).map_or(0, |r| r.targets.len()),
            PickFor::Rows => 0,
        };
        let room = p.room(have);
        let shown = filter_offers(&offers, &p.query, p.kind, p.track);
        let total = shown.len();
        let shown: Vec<_> = shown.into_iter().take(LIST_MAX).collect();
        // Each track's things and their parameters in two columns (cut near the middle, the
        // thing's name repeated atop the second when the cut falls inside it).
        let param = |o: &super::matrix::Offer| -> Element<'static, Message> {
            let on = p.targets.contains(&o.target);
            let can = on || p.targets.len() < room;
            let b = button(
                row![led(on, theme::accent(), can), text(o.param.clone()).type_size(theme::CAPTION).wrapping(text::Wrapping::None)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            )
            .padding(Padding { left: 10.0, right: 6.0, top: 2.0, bottom: 2.0 })
            .width(Length::Fill)
            .style(controls::toggle_style(on));
            b.on_press_maybe(can.then(|| pick(PickMsg::Target(o.target.clone())))).into()
        };
        let thing_head = |t: &str| -> Element<'static, Message> {
            container(small(t.to_string(), theme::text_dim())).padding(Padding { top: 4.0, ..Padding::ZERO }).into()
        };
        let mut col = Column::new().spacing(1);
        for b in tree(&shown) {
            col = col.push(container(small(b.track.to_string(), theme::text())).padding(Padding { top: 10.0, bottom: 2.0, ..Padding::ZERO }));
            let lines: Vec<(&str, Option<&super::matrix::Offer>)> = b
                .things
                .iter()
                .flat_map(|(thing, params)| std::iter::once((*thing, None)).chain(params.iter().map(|o| (*thing, Some(*o)))))
                .collect();
            let cut = lines.len().div_ceil(2);
            let mut halves: [Vec<Element<'static, Message>>; 2] = [Vec::new(), Vec::new()];
            for (i, (thing, o)) in lines.iter().enumerate() {
                if i == cut && o.is_some() {
                    halves[1].push(thing_head(thing));
                }
                halves[usize::from(i >= cut)].push(match o {
                    Some(o) => param(o),
                    None => thing_head(thing),
                });
            }
            let [a, b2] = halves.map(|h| -> Column<'static, Message> { Column::with_children(h).spacing(1) });
            col = col.push(row![a.width(Length::Fill), b2.width(Length::Fill)].spacing(16));
        }
        if total == 0 {
            col = col.push(container(small("nothing matches", theme::text_faint())).padding([6, 0]));
        } else if total > LIST_MAX {
            col = col.push(container(small(format!("{} more: search to narrow", total - LIST_MAX), theme::text_faint())).padding([6, 0]));
        }
        let targets = theme::scroll(col).height(Length::Fill);

        let head = |s: &'static str, n: String| row![small(s, theme::text()), small(n, theme::text_dim())].spacing(8);
        // Sources and targets as wide as their content asks; the transformer (one, for now) narrow.
        let columns = row![
            column![head("sources", format!("{} picked", p.sources.len())), sources].spacing(6).width(Length::FillPortion(3)),
            container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line())),
            column![head("transformers", String::new()), transformers].spacing(6).width(TRANSFORMERS_W),
            container(space()).width(1).height(Length::Fill).style(theme::hairline(theme::line())),
            column![head("targets", format!("{} / {room} picked", p.targets.len())), targets].spacing(6).width(Length::FillPortion(5)),
        ]
        .spacing(14)
        .height(Length::Fill);
        let ready = match p.for_ {
            PickFor::Rows => !p.sources.is_empty() && !p.targets.is_empty(),
            PickFor::Targets(_) => !p.targets.is_empty(),
        };
        let verb = match p.for_ {
            PickFor::Rows if p.sources.len() > 1 => format!("connect: {} rows", p.sources.len()),
            PickFor::Rows => "connect".into(),
            PickFor::Targets(_) => "add".into(),
        };
        let actions = row![
            space().width(Length::Fill),
            controls::action("cancel  esc", Some(pick(PickMsg::Cancel))),
            controls::primary(verb, ready.then(|| pick(PickMsg::Connect)))
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        container(column![filters, columns, actions].spacing(12)).padding(14).style(theme::card).height(Length::Fill).into()
    }
}

/// The picker's transformers column: one choice, for now.
const TRANSFORMERS_W: f32 = 180.0;

/// One choice of a picker column: an LED and its label.
fn choice<'a>(label: String, on: bool, ink: Color, press: Message) -> Element<'a, Message> {
    let ink = if on { theme::text() } else { ink };
    button(
        row![led(on, theme::accent(), true), text(label).type_size(theme::CAPTION).color(ink).wrapping(text::Wrapping::None)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding([3, 6])
    .width(Length::Fill)
    .style(controls::toggle_style(on))
    .on_press(press)
    .into()
}

/// The gain's readout's room.
const GAIN_TEXT_W: f32 = 38.0;

/// Row `id`'s gain: its name, a slider `w` wide lit from ×0 in its middle, its readout (the shape
/// panel's derivatives have it too).
pub(super) fn gain_row<'a>(id: u64, gain: f32, w: f32) -> Element<'a, Message> {
    let bar = Fader { horizontal: true, origin: 0.5, width: w, height: 16.0, ..Fader::new(matrix::gain_pos(gain), matrix::gain_text(gain)) };
    let bar = crate::ui::fader::view(bar, move |i| msg(MatrixMsg::Gain(id, i)));
    let readout = container(small(matrix::gain_text(gain), theme::text_dim())).align_right(GAIN_TEXT_W);
    let line = row![small("gain", theme::text_faint()), bar, readout].align_y(Alignment::Center);
    tip(line, "gain around the middle, clipped at the rails: cranked up it squares the curve off.
left of the middle: upside down (with the depth upside down too: as drawn again)
double-click: ×1", Position::Bottom)
}

/// A target, link `i` of row `row_id`, `w` wide: its label, remove (`x`), its range on a bar with
/// the value now; a tooltip with the rest (the shape panel's derivatives have it too).
pub(super) fn target_box<'a>((row_id, i): (u64, usize), l: &LinkView, color: Color, dim: bool, w: f32, x: bool) -> Element<'a, Message> {
    let removable = x;
    let ink = if l.missing.is_some() { theme::error() } else { theme::text_dim() };
    let x = button(icon(Icon::Reset, 10.0, theme::text_faint()))
        .padding(2)
        .style(theme::icon_button(false))
        .on_press(msg(MatrixMsg::RemoveTarget(row_id, i)));
    let mut head = row![container(small(l.label.clone(), ink)).width(Length::Fill).clip(true)].spacing(4).align_y(Alignment::Center);
    if l.shared {
        head = head.push(small("+", theme::accent()));
    }
    if removable {
        head = head.push(x);
    }
    let bar: Element<'a, Message> = match l.missing {
        Some(m) => container(small(m, theme::error())).height(20).center_y(20).into(),
        None if l.notes => container(small("the shape's notes play here too", theme::text_faint())).height(20).center_y(20).into(),
        None => RangeBar { min: l.min, max: l.max, value: l.value, color, dim }.view(w, 20.0, move |r| msg(MatrixMsg::Range(row_id, i, r))),
    };
    tip(column![head, bar].spacing(1).width(w), target_tip(l), Position::Left)
}

/// A box saying what is missing.
fn missing_box<'a>(what: &str, w: f32, h: f32) -> Element<'a, Message> {
    container(small(what.to_string(), theme::error())).width(w).height(h).center(Length::Fixed(w)).style(theme::card).into()
}

/// The empty window: one big "+".
fn empty_view<'a>() -> Element<'a, Message> {
    let plus = button(container(icon(Icon::Plus, 40.0, theme::text())).center(Length::Fill))
        .width(96)
        .height(96)
        .padding(0)
        .style(|_, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(iced::Background::Color(theme::accent_wash(if hot { 0.3 } else { 0.14 }))),
                border: iced::Border { color: fade(theme::accent(), if hot { 0.95 } else { 0.6 }), width: 1.5, radius: 48.0.into() },
                ..button::Style::default()
            }
        })
        .on_press(pick(PickMsg::Open));
    let col = column![plus, small("connect a source to what it moves", theme::text_faint())].spacing(14).align_x(Alignment::Center);
    container(col).center(Length::Fill).into()
}

/// One pass of `sig` read at `n` points.
fn sample_line(sig: &[f32], n: usize) -> Vec<f32> {
    let n = n.max(2);
    (0..n).map(|k| soundcraft_mix::sample_signal(sig, k as f64 / n as f64)).collect()
}
