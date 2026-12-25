//! Code patterns on instrument and drum tracks (see `pattern`): the inspector's "code
//! pattern" section, applying a pattern, and keeping its notes in step.
//!
//! The section sits under the overrides, folded by default. Open, it is a small code editor
//! (two lines, growing with the text) with Strudel-style highlighting, the check's message under
//! it (as you type), and "apply" (or ctrl/cmd return in the editor). The editor's text is kept
//! in the tangents file as typed; the *applied* pattern is a track setting like the overrides,
//! so applying is one undo step under a fresh canvas mark (`app::canvas`), and an undo brings
//! the old pattern back with its notes (the text in the editor stays: it then shows as not
//! applied).
//!
//! The notes are the clip's generated layer (`studio`): made again whenever the canvas
//! renders (a shape, key, scale, grid, metre or bars change), since `x` follows the shapes and
//! numbers the scale. A pattern longer than the arrangement spans several passes, all in the
//! clip; the player picks the pass (`soundcraft_mix::FreeRun::set_passes`), and the canvas and
//! drum grid show the one sounding. The notes canvas shapes send to a track (see `sends`) are in
//! the same layer, on piano roll tracks too, which have no pattern of their own.

use crate::ui::theme::Typeset as _;
use super::sends::Sends;
use super::{Message, Tangents};
use crate::model::grid::Grid;
use crate::model::render::ScaleMap;
use crate::model::settings::{self, Global, Tracks};
use crate::model::shapes::Shape;
use crate::pattern::notes::{self, Gen, Kind, Target};
use crate::pattern::{self, Compiled};
use crate::studio::{Res, Studio, VELOCITY};
use crate::ui::code::{self, PatternHighlighter};
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::text_editor::{self, Binding, KeyPress};
use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Font, Length};
use soundcraft_engine::model::{ClipId, TrackId};
use std::collections::HashMap;
use std::time::Instant;

/// The editor's lines before it grows, and the most it grows to (it scrolls past that).
const MIN_LINES: usize = 2;
const MAX_LINES: usize = 12;
const LINE_H: f32 = 17.0;
const PAD: f32 = 6.0;

/// One track's pattern editor.
pub struct Editor {
    pub content: text_editor::Content,
    /// Its text, and what is wrong with it (checked as it is typed).
    pub text: String,
    pub error: Option<pattern::Error>,
}

impl Editor {
    fn new(text: &str, tracks: &Tracks, t: TrackId, drums: bool) -> Editor {
        Editor { content: text_editor::Content::with_text(text), text: text.to_string(), error: compile_for(tracks, t, text, drums).err() }
    }
}

/// `text` compiled for track `t`: on a drum track with a custom kit, with the kit's names and
/// variations (see `kits`; a kit not loaded or missing: the stock names).
pub fn compile_for(tracks: &Tracks, t: TrackId, text: &str, drums: bool) -> Result<Option<Compiled>, pattern::Error> {
    let kit = settings::of(tracks, t.0).kit.filter(|_| drums).and_then(|r| crate::kits::known(&r.id));
    match kit {
        Some(k) => {
            let names = pattern::lower::DrumNames { custom: k.pattern_names() };
            let mut vars = [1; crate::model::drums::ROWS.len()];
            for (row, v) in vars.iter_mut().enumerate() {
                *v = k.variations(row).max(1);
            }
            pattern::compile_for_kit(text, names, vars)
        }
        None => pattern::compile(text, drums),
    }
}

/// Why a pattern could not be applied: the text (what and where), or the track.
#[derive(Debug)]
pub enum PatternFail {
    Text(pattern::Error),
    Track(String),
}

#[derive(Default)]
pub struct PatternState {
    pub editors: HashMap<TrackId, Editor>,
    /// Each track's generated notes (every pass) and its passes, as read at the last revision.
    pub generated: HashMap<TrackId, (Vec<Gen>, u32)>,
    /// Tracks the player was told have passes.
    told: Vec<TrackId>,
}

#[derive(Debug, Clone)]
pub enum PatternMsg {
    Toggle,
    Edit(u64, text_editor::Action),
    Apply(u64),
}

/// Track `t`'s applied pattern, ready (None: none, or it no longer reads).
pub fn compiled(tracks: &Tracks, t: TrackId, drums: bool) -> Option<Compiled> {
    let text = settings::of(tracks, t.0).pattern?;
    compile_for(tracks, t, &text, drums).ok().flatten()
}

/// Whether instrument track `t`'s applied pattern follows its shapes (`x`): its shapes are
/// then curves only and render no notes of their own.
pub fn follows_shapes(tracks: &Tracks, t: TrackId) -> bool {
    compiled(tracks, t, false).is_some_and(|c| c.uses_x)
}

/// A track's generated notes, every pass, and how many those are.
pub type Made = (TrackId, ClipId, Vec<Gen>, u32);

/// Every instrument and drum track's generated notes (none without a pattern or a shape sent
/// there, see `sends`) and passes, with `shapes` on the canvas, the project's grid `g` and the
/// tracks' settings.
pub fn generate_for(studio: &Studio, shapes: &[Shape], g: Grid, tracks: &Tracks, sends: &Sends) -> Vec<Made> {
    let (root, mode) = studio.key();
    let global = Global { root, mode, grid: g, swing: 0.0 };
    let (bar, bars) = (studio.ticks_per_bar(), studio.bars());
    let mut out = Vec::new();
    for (i, inst) in studio.instruments().iter().enumerate() {
        let (gens, n) = match compiled(tracks, inst.track, false) {
            Some(c) => {
                let e = settings::of(tracks, inst.track.0).effective(&global);
                let scale = ScaleMap::new(e.root, &e.mode);
                let mine: Vec<Shape> = shapes.iter().filter(|s| s.inst == i).cloned().collect();
                notes::generate(&c, &Target { bar, bars, kind: Kind::Inst { scale: &scale, shapes: &mine }, velocity: VELOCITY })
            }
            None => (Vec::new(), 1),
        };
        out.push((inst.track, inst.clip, gens, n));
    }
    for d in studio.drum_tracks() {
        let (gens, n) = match compiled(tracks, d.track, true) {
            Some(c) => notes::generate(&c, &Target { bar, bars, kind: Kind::Drums { map: studio.drum_map_of(d.track) }, velocity: VELOCITY }),
            None => (Vec::new(), 1),
        };
        out.push((d.track, d.clip, gens, n));
    }
    out.extend(studio.roll_tracks().iter().map(|r| (r.track, r.clip, Vec::new(), 1)));
    for (t, _, gens, n) in &mut out {
        sends.add(studio, (g, tracks), *t, gens, *n);
    }
    out
}

/// Whether every track's generated layer in `studio` is what its pattern and the shapes sent there
/// make now.
pub fn generated_in_step(studio: &Studio, shapes: &[Shape], g: Grid, tracks: &Tracks, sends: &Sends) -> bool {
    generate_for(studio, shapes, g, tracks, sends).into_iter().all(|(_, clip, mut want, _)| {
        want.sort();
        studio.generated_of(clip) == want
    })
}

/// `notes` of the pass `pass` (of `pass_len` ticks), moved to the first.
pub fn of_pass(notes: &[Gen], pass: i64, pass_len: i64) -> Vec<Gen> {
    let (from, to) = (pass * pass_len, (pass + 1) * pass_len);
    notes.iter().filter(|n| n.start >= from && n.start < to).map(|n| Gen { start: n.start - from, ..*n }).collect()
}

impl Tangents {
    /// Within gesture `key`: every track's generated notes made again.
    pub(super) fn regenerate(&mut self, key: &str) -> Res<()> {
        let sends = self.sends(&self.canvas.auto);
        self.regenerate_with(key, &sends)
    }

    /// [`Self::regenerate`] with the shapes sent to tracks as `sends` has them.
    pub(super) fn regenerate_with(&mut self, key: &str, sends: &Sends) -> Res<()> {
        let at = (self.view.grid, &self.projects.meta.tracks);
        let made = generate_for(&self.studio, &self.canvas.shapes, at.0, at.1, sends);
        for (_, clip, gens, _) in &made {
            self.studio.replace_generated(key, *clip, gens)?;
        }
        sends.put_nudges(&mut self.studio, key, at, &made)
    }

    /// After a change of the document: each track's generated notes (to show), an editor for
    /// each instrument and drum track, and the passes the player and a bounce play.
    pub(super) fn read_patterns(&mut self) {
        let bars = self.studio.bars();
        let tracks: Vec<(TrackId, ClipId, bool)> = self
            .studio
            .instruments()
            .iter()
            .map(|i| (i.track, i.clip, false))
            .chain(self.studio.drum_tracks().iter().map(|d| (d.track, d.clip, true)))
            .collect();
        let mut generated = HashMap::new();
        let mut passes = Vec::new();
        for &(t, clip, drums) in &tracks {
            let n = compiled(&self.projects.meta.tracks, t, drums).map_or(1, |c| notes::passes(c.pattern.period(), bars));
            generated.insert(t, (self.studio.generated_of(clip), n));
            if n > 1 {
                passes.push((t, n));
            }
            self.ensure_editor(t, drums);
        }
        // Piano roll tracks have only what shapes send them.
        generated.extend(self.studio.roll_tracks().iter().map(|r| (r.track, (self.studio.generated_of(r.clip), 1))));
        self.pattern.generated = generated;
        let pass_ticks = self.studio.total_ticks();
        for t in self.pattern.told.iter().filter(|t| !passes.iter().any(|(p, _)| p == *t)) {
            self.free_run.set_passes(*t, None);
        }
        for (t, n) in &passes {
            let _ = self.free_run.set_passes(*t, Some((*n, pass_ticks)));
        }
        self.pattern.told = passes.iter().map(|p| p.0).collect();
        self.studio.pattern_passes = passes;
    }

    /// Every instrument's generated notes in the pass sounding now, for the canvas: in beats,
    /// at their degree in the instrument's own scale (as its shapes are drawn).
    pub(super) fn generated_marks(&self) -> Vec<crate::ui::canvas::GenMark> {
        let q = soundcraft_time::TICKS_PER_QUARTER as f64;
        let mut out = Vec::new();
        for (i, inst) in self.studio.instruments().iter().enumerate() {
            let shown = self.shown_generated(inst.track);
            if shown.is_empty() {
                continue;
            }
            let scale = self.inst_scale(i);
            out.extend(shown.iter().map(|g| crate::ui::canvas::GenMark {
                inst: i,
                from: g.start as f64 / q,
                to: (g.start + g.length) as f64 / q,
                degree: crate::extract::degree_of(&scale, g.pitch),
            }));
        }
        out
    }

    /// Track `t`'s editor, made with the text kept for it if there is none yet.
    fn ensure_editor(&mut self, t: TrackId, drums: bool) -> &mut Editor {
        let tracks = &self.projects.meta.tracks;
        self.pattern.editors.entry(t).or_insert_with(|| {
            let s = settings::of(tracks, t.0);
            Editor::new(&s.code.or(s.pattern).unwrap_or_default(), tracks, t, drums)
        })
    }

    /// The pass of a pattern of `passes` sounding now (the first while stopped).
    pub(super) fn shown_pass(&self, passes: u32) -> i64 {
        if passes <= 1 || !self.player.is_playing() {
            return 0;
        }
        let (_, end) = self.studio.loop_range();
        crate::model::audio::pass_of(self.player.lap_position(), self.player.position(), end).rem_euclid(i64::from(passes))
    }

    /// Track `t`'s generated notes in the pass sounding now, placed in the arrangement.
    pub(super) fn shown_generated(&self, t: TrackId) -> Vec<Gen> {
        let Some((all, n)) = self.pattern.generated.get(&t) else { return Vec::new() };
        of_pass(all, self.shown_pass(*n), self.studio.total_ticks())
    }

    pub(super) fn pattern_msg(&mut self, m: PatternMsg) {
        match m {
            PatternMsg::Toggle => self.view.toggle_head(crate::state::HeadPanel::Pattern),
            PatternMsg::Edit(id, action) => {
                let t = TrackId(id);
                let drums = self.studio.is_drum_track(t);
                let ed = self.ensure_editor(t, drums);
                let edit = action.is_edit();
                ed.content.perform(action);
                if !edit {
                    return;
                }
                ed.text = ed.content.text().trim_end_matches('\n').to_string();
                let text = ed.text.clone();
                let error = compile_for(&self.projects.meta.tracks, t, &text, drums).err();
                self.ensure_editor(t, drums).error = error;
                let code = (!text.trim().is_empty()).then_some(text);
                let mut all = self.projects.meta.tracks.clone();
                let mut s = settings::of(&all, id);
                if s.code != code {
                    s.code = code;
                    settings::put(&mut all, id, s);
                    self.projects.set_tracks(all);
                }
            }
            PatternMsg::Apply(id) => self.apply_pattern(TrackId(id)),
        }
    }

    /// Applies the text in track `t`'s editor: one undo step (nothing when it reads wrong, or
    /// is what is applied already).
    pub(super) fn apply_pattern(&mut self, t: TrackId) {
        let drums = self.studio.is_drum_track(t);
        let text = self.ensure_editor(t, drums).text.clone();
        match self.set_pattern(t, &text) {
            Err(PatternFail::Text(e)) => {
                let (line, col) = pattern::line_col(&text, e.at.start);
                let msg = format!("pattern: {} (line {line}, column {col})", e.msg);
                self.ensure_editor(t, drums).error = Some(e);
                self.status = Some((msg, Instant::now()));
            }
            Err(PatternFail::Track(e)) => self.status = Some((e, Instant::now())),
            Ok(None) => {}
            Ok(Some(n)) => {
                let msg = match n {
                    1 => "pattern applied".to_string(),
                    n => format!("pattern applied · {n} passes before it repeats"),
                };
                self.status = Some((msg, Instant::now()));
            }
        }
    }

    /// Applies pattern `text` to instrument or drum track `t`: one undo step under a fresh
    /// canvas mark (blank text takes the pattern away). Ok(None) when that pattern is applied
    /// already (no step), else the passes it takes before it repeats.
    pub(crate) fn set_pattern(&mut self, t: TrackId, text: &str) -> Result<Option<u32>, PatternFail> {
        let drums = self.studio.is_drum_track(t);
        if !drums && !self.studio.instruments().iter().any(|i| i.track == t) {
            return Err(PatternFail::Track("code patterns are for synth (canvas) and drum tracks".into()));
        }
        let c = compile_for(&self.projects.meta.tracks, t, text, drums).map_err(PatternFail::Text)?;
        let applied = c.as_ref().map(|_| text.to_string());
        let mut all = self.projects.meta.tracks.clone();
        let mut s = settings::of(&all, t.0);
        if s.pattern == applied {
            return Ok(None);
        }
        s.pattern = applied;
        s.code = (!text.trim().is_empty()).then(|| text.to_string());
        settings::put(&mut all, t.0, s);
        self.projects.set_tracks(all);
        let shapes = self.canvas.shapes.clone();
        self.edit_shapes("pattern", shapes);
        Ok(Some(c.map_or(1, |c| notes::passes(c.pattern.period(), self.studio.bars()))))
    }

    /// Whether track `t` can have a code pattern: a canvas instrument or a drum track.
    pub(super) fn pattern_fits(&self, t: TrackId) -> bool {
        self.studio.is_drum_track(t) || self.studio.instruments().iter().any(|i| i.track == t)
    }

    /// Whether track `t` has a code pattern applied (the "code pattern" segment's LED).
    pub(super) fn pattern_applied(&self, t: TrackId) -> bool {
        settings::of(&self.projects.meta.tracks, t.0).pattern.is_some_and(|p| !p.trim().is_empty())
    }

    /// The inspected track's "code pattern" panel (instrument and drum tracks only), shown under
    /// the head's three-way switch (see `head_switch`).
    pub(super) fn pattern_body(&self) -> Option<Element<'_, Message>> {
        let (t, drums) = self.override_track()?;
        let ed = self.pattern.editors.get(&t)?;
        let applied = settings::of(&self.projects.meta.tracks, t.0).pattern.unwrap_or_default();
        let edited = ed.text.trim() != applied.trim();
        let id = t.0;
        let error = ed.error.as_ref().map(|e| error_at(&ed.text, e));
        let placeholder = if drums { "bd*2 [~ sn]   or   s(\"hh*8\").degradeBy(0.3)" } else { "x(3,8)   or   n(\"0 2 [4 5] ~\").fast(2)" };
        let editor = code_editor(&ed.content, error.as_ref(), placeholder, move |a| Message::Pattern(PatternMsg::Edit(id, a)), Some(Message::Pattern(PatternMsg::Apply(id))));
        let note: Element<'_, Message> = match (&ed.error, error) {
            (Some(e), Some(_)) => error_line(&ed.text, e),
            _ if edited => text(format!("not applied · {} return applies", if cfg!(target_os = "macos") { "⌘" } else { "ctrl" }))
                .type_size(theme::CAPTION)
                .color(theme::text_faint())
                .into(),
            _ if applied.trim().is_empty() => {
                text("numbers are scale degrees, c3 a note, x the drawn shape").type_size(theme::CAPTION).color(theme::text_faint()).into()
            }
            _ => {
                let n = self.pattern.generated.get(&t).map_or(1, |g| g.1);
                let what = if n > 1 { format!("applied · {n} passes before it repeats") } else { "applied".to_string() };
                text(what).type_size(theme::CAPTION).color(theme::text_faint()).into()
            }
        };
        let can_apply = edited && ed.error.is_none();
        let apply = button(text("apply").type_size(theme::CAPTION))
            .padding([3, 10])
            .style(theme::pill)
            .on_press_maybe(can_apply.then_some(Message::Pattern(PatternMsg::Apply(id))));
        let foot = row![container(note).width(Length::Fill), apply].spacing(8).align_y(Alignment::Center);
        // (On its well's ground, padded there: see `head_switch`.)
        let body = column![editor, foot].spacing(6);
        Some(body.into())
    }
}

/// Where error `e` points in `text`: its line (from 0), the bytes in that line, its column
/// (from 1).
pub(crate) fn error_at(text: &str, e: &pattern::Error) -> (usize, std::ops::Range<usize>, usize) {
    let (line, col) = pattern::line_col(text, e.at.start);
    let line_start = text.split('\n').take(line - 1).map(|l| l.len() + 1).sum::<usize>();
    let from = e.at.start - line_start.min(e.at.start);
    (line - 1, from..from + (e.at.end - e.at.start).max(1), col)
}

/// The error's words under the editor, and where it is.
pub(crate) fn error_line<'a>(text: &str, e: &pattern::Error) -> Element<'a, Message> {
    let (line, _, col) = error_at(text, e);
    let at = if text.contains('\n') { format!(" · line {}, column {col}", line + 1) } else { format!(" · column {col}") };
    iced::widget::text(format!("{}{at}", e.msg)).type_size(theme::CAPTION).color(theme::error()).into()
}

/// The pattern editor (a track's "code pattern", the piano room's code): monospace, growing
/// with its lines, highlighted, the span `error` points at marked; ctrl/cmd return sends
/// `apply` when given.
pub(crate) fn code_editor<'a>(
    content: &'a text_editor::Content,
    error: Option<&(usize, std::ops::Range<usize>, usize)>,
    placeholder: &'a str,
    on: impl Fn(text_editor::Action) -> Message + 'a,
    apply: Option<Message>,
) -> Element<'a, Message> {
    let lines = content.line_count().clamp(MIN_LINES, MAX_LINES);
    let settings = code::Settings { error: error.map(|(l, r, _)| (*l, r.clone())) };
    text_editor::TextEditor::new(content)
        .placeholder(placeholder)
        .on_action(on)
        .font(Font::MONOSPACE)
        .type_size(TEXT_SM)
        .line_height(iced::Pixels(LINE_H))
        .padding(PAD)
        .height(lines as f32 * LINE_H + 2.0 * PAD + 2.0)
        .key_binding(move |k: KeyPress| match &apply {
            Some(m) if apply_key(&k) => Some(Binding::Custom(m.clone())),
            _ => Binding::from_key_press(k),
        })
        .highlight_with::<PatternHighlighter>(settings, code::format)
        .style(code::style)
        .into()
}

/// Whether a key press in the editor applies the pattern: return with ctrl (or cmd).
fn apply_key(k: &KeyPress) -> bool {
    matches!(k.status, text_editor::Status::Focused { .. })
        && matches!(k.key, iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter))
        && (k.modifiers.command() || k.modifiers.control())
}

#[cfg(test)]
pub(super) mod tests {
    use super::{PatternMsg, apply_key, of_pass};
    use crate::app::Message;
    use crate::app::roll::tests_support::app;
    use crate::model::shapes::{Anchor, Pt, Shape};
    use crate::studio::RENDER_CHANNEL;
    use iced::widget::text_editor::{self, Action, Edit, KeyPress};
    use std::sync::Arc;

    fn type_into(a: &mut crate::app::Tangents, t: u64, text: &str) {
        let _ = a.update(Message::Pattern(PatternMsg::Edit(t, Action::SelectAll)));
        let _ = a.update(Message::Pattern(PatternMsg::Edit(t, Action::Edit(Edit::Paste(Arc::new(text.to_string()))))));
    }

    pub(in crate::app) fn apply(a: &mut crate::app::Tangents, t: u64, text: &str) {
        type_into(a, t, text);
        let _ = a.update(Message::Pattern(PatternMsg::Apply(t)));
    }

    #[test]
    fn applying_makes_notes_in_one_undo_step_beside_drawn_ones() {
        let mut a = app();
        let t = a.studio.synth;
        // A note drawn by hand stays through it all.
        let key = a.studio.gesture("draw");
        a.studio.add_note(&key, &crate::model::notes::NoteKey { pitch: 72, start: 0, length: 480 }).unwrap();
        a.studio.end_gesture();
        let _ = a.update(Message::Tick(std::time::Instant::now()));
        type_into(&mut a, t.0, "0 2 4 c4");
        assert!(a.pattern.editors[&t].error.is_none());
        assert!(a.studio.generated_of(a.studio.synth_clip).is_empty(), "typing applies nothing");
        let _ = a.update(Message::Pattern(PatternMsg::Apply(t.0)));
        let g = a.studio.generated_of(a.studio.synth_clip);
        let (root, _) = a.studio.key();
        assert_eq!(g.len(), 4);
        assert_eq!(g[0].pitch, 48 + root, "degree 0: the root");
        assert!(g.iter().any(|n| n.pitch == 60 && n.verbatim), "c4 as written");
        assert_eq!(a.studio.notes().len(), 1, "the drawn note is still there, still editable");
        assert_eq!(crate::model::settings::of(&a.projects.meta.tracks, t.0).pattern.as_deref(), Some("0 2 4 c4"));
        let _ = a.update(Message::Undo);
        assert!(a.studio.generated_of(a.studio.synth_clip).is_empty(), "one undo step takes them away");
        assert_eq!(crate::model::settings::of(&a.projects.meta.tracks, t.0).pattern, None);
        assert_eq!(a.pattern.editors[&t].text, "0 2 4 c4", "the editor keeps its text");
        let _ = a.update(Message::Redo);
        assert_eq!(a.studio.generated_of(a.studio.synth_clip).len(), 4);
        // An empty pattern takes them away.
        apply(&mut a, t.0, "");
        assert!(a.studio.generated_of(a.studio.synth_clip).is_empty());
        assert_eq!(a.studio.notes().len(), 1);
    }

    #[test]
    fn a_pattern_that_does_not_read_is_not_applied() {
        let mut a = app();
        let t = a.studio.synth;
        apply(&mut a, t.0, "0 2 [4");
        assert!(a.studio.generated_of(a.studio.synth_clip).is_empty());
        let e = a.pattern.editors[&t].error.clone().unwrap();
        assert_eq!(e.msg, "missing ']' for this '['");
        assert!(a.status.as_ref().is_some_and(|s| s.0.contains("column 5")), "{:?}", a.status);
        apply(&mut a, t.0, "n(\"0\").jux(rev)");
        assert_eq!(a.pattern.editors[&t].error.as_ref().map(|e| e.msg.as_str()), Some("not supported yet: .jux()"));
    }

    #[test]
    fn x_follows_the_shape_and_its_own_notes_give_way() {
        let mut a = app();
        let t = a.studio.synth;
        // A held line on degree 2 over the first bar.
        let line = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(0.0, 2.0)), Anchor::corner(Pt::new(4.0, 2.0))],
            ..Default::default()
        };
        a.edit_shapes("draw", vec![line.clone()]);
        assert!(!a.studio.rendered().is_empty(), "the shape renders notes");
        apply(&mut a, t.0, "x(3,8)");
        let g = a.studio.generated_of(a.studio.synth_clip);
        assert_eq!(g.iter().map(|n| n.start).collect::<Vec<_>>(), vec![0, 1440, 2880]);
        let scale = a.inst_scale(0);
        assert!(g.iter().all(|n| Some(n.pitch) == scale.pitch(2)));
        assert!(a.studio.rendered().is_empty(), "the shape is a curve only now");
        // Moving the shape moves the notes (one step, the shape's).
        a.edit_shapes("move", vec![line.shifted(0.0, 1.0)]);
        assert!(a.studio.generated_of(a.studio.synth_clip).iter().all(|n| Some(n.pitch) == scale.pitch(3)));
        // Without x the shape plays beside the pattern.
        apply(&mut a, t.0, "0");
        assert!(!a.studio.rendered().is_empty());
        let session = a.studio.engine.session();
        let clip = session.find_clip(a.studio.synth_clip).unwrap().1;
        let soundcraft_engine::model::ClipContent::Midi { sequence } = &clip.content else { panic!() };
        assert!(
            sequence.notes.iter().any(|n| n.channel == RENDER_CHANNEL) && sequence.notes.iter().any(|n| n.channel == crate::studio::PATTERN_CHANNEL)
        );
    }

    #[test]
    fn drums_take_names_and_keep_hand_placed_hits() {
        let mut a = app();
        let d = a.studio.base_drums;
        let key = a.studio.gesture("hit");
        a.studio.set_drum_hit(&key, 1, 960, 240, true).unwrap();
        a.studio.end_gesture();
        let by_hand = a.studio.drum_hits_of(d);
        assert!(by_hand.contains(&(1, 960)));
        assert!(by_hand.iter().all(|h| h.0 != 12), "no shaker drawn");
        apply(&mut a, d.0, "shaker*4");
        let hits = a.studio.generated_hits_of(d);
        assert_eq!(hits.iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), vec![(12, 0), (12, 960), (12, 1920), (12, 2880)]);
        assert_eq!(a.studio.drum_hits_of(d), by_hand, "the hand-placed hits are apart, and stay");
        // A cell with a generated hit still takes a hand-placed one.
        let key = a.studio.gesture("hit");
        assert_eq!(a.studio.set_drum_hit(&key, 12, 0, 240, true), Ok(true));
        a.studio.end_gesture();
        apply(&mut a, d.0, "zz");
        assert!(a.pattern.editors[&d].error.as_ref().is_some_and(|e| e.msg.starts_with("unknown drum 'zz': bd sd")));
    }

    #[test]
    fn long_patterns_spread_over_passes_and_the_player_and_bounce_know() {
        let mut a = app();
        let t = a.studio.synth;
        let bars = a.studio.bars();
        apply(&mut a, t.0, &format!("<{}>", (0..bars * 2).map(|i| i.to_string()).collect::<Vec<_>>().join(" ")));
        let n = a.free_run.passes(t);
        assert_eq!(n, Some((2, a.studio.total_ticks())));
        assert_eq!(a.studio.pattern_passes, vec![(t, 2)]);
        let all = &a.pattern.generated[&t].0;
        assert_eq!(all.len() as i64, bars * 2);
        assert_eq!(of_pass(all, 1, a.studio.total_ticks()).len() as i64, bars, "the second pass, moved to the first");
        assert_eq!(a.shown_generated(t).first().map(|g| g.pitch), all.first().map(|g| g.pitch), "stopped: the first pass");
        let _ = a.update(Message::Undo);
        assert_eq!(a.free_run.passes(t), None, "undo: no passes");
    }

    /// The most notes a pattern makes (`notes::MAX_NOTES`), applied and taken away by undo,
    /// in reasonable time (a release build; it is one engine command a note).
    #[test]
    fn a_big_pattern_applies_in_reasonable_time() {
        let mut a = app();
        let t = a.studio.synth;
        let bars = a.studio.bars();
        let alt = (0..64 * bars).map(|i| (i % 7).to_string()).collect::<Vec<_>>().join(" ");
        let at = std::time::Instant::now();
        apply(&mut a, t.0, &format!("n(\"0*128\").add(\"<{alt}>\")"));
        let took = at.elapsed();
        let n = a.studio.generated_of(a.studio.synth_clip).len();
        assert_eq!(n, crate::pattern::notes::MAX_NOTES.min(128 * 64 * bars as usize));
        let at = std::time::Instant::now();
        let _ = a.update(Message::Undo);
        let undo = at.elapsed();
        assert!(a.studio.generated_of(a.studio.synth_clip).is_empty());
        eprintln!("{n} notes: apply {took:?}, undo {undo:?}");
        assert!(took.as_secs_f64() < 5.0 && undo.as_secs_f64() < 5.0, "apply {took:?}, undo {undo:?}");
    }

    #[test]
    fn patterns_survive_save_and_reopen() {
        let mut a = app();
        let t = a.studio.synth;
        apply(&mut a, t.0, "0 2 4");
        type_into(&mut a, t.0, "0 2 4 5");
        let s = crate::model::settings::of(&a.projects.meta.tracks, t.0);
        assert_eq!((s.pattern.as_deref(), s.code.as_deref()), (Some("0 2 4"), Some("0 2 4 5")));
        let json = serde_json::to_string(&a.projects.meta.tracks).unwrap();
        let back: crate::model::settings::Tracks = serde_json::from_str(&json).unwrap();
        assert_eq!(crate::model::settings::of(&back, t.0), s);
    }

    #[test]
    fn ctrl_or_cmd_return_applies() {
        use iced::keyboard::{Key, Modifiers, key};
        let press = |m: Modifiers, status| KeyPress {
            key: Key::Named(key::Named::Enter),
            modified_key: Key::Named(key::Named::Enter),
            physical_key: key::Physical::Code(key::Code::Enter),
            modifiers: m,
            text: None,
            status,
        };
        let focused = text_editor::Status::Focused { is_hovered: true };
        assert!(apply_key(&press(Modifiers::CTRL, focused)));
        assert!(apply_key(&press(Modifiers::COMMAND, focused)));
        assert!(!apply_key(&press(Modifiers::empty(), focused)), "return alone is a new line");
        assert!(!apply_key(&press(Modifiers::CTRL, text_editor::Status::Active)));
    }
}
