//! The bug (see `ui::bug3d`): a small button over the vertical zoom brings the owner's shiny bug
//! into the middle of the window, over everything; it dances while the arrangement plays, as
//! much as the slider over its button says (all the way down: it only idles).
//!
//! Out or away is UI state only, off at every start. While it is away there is no widget at all;
//! brought back, it stands in the middle again. How much it dances is kept in the app's settings.
//!
//! Its chrome reflects the project ([`Tangents::bug_picture`]): the shapes, notes and drum hits
//! as glowing marks. The picture is made when the bug is first drawn and after that only when a
//! change of the document (or of a colour) changed a mark.

use super::{Message, Tangents};
use crate::model::notes::NoteKey;
use crate::model::project::Prefs;
use crate::ui::bug3d::picture::{self, Marks, Picture};
use crate::ui::bug3d::{self, Bug};
use crate::ui::icons::Icon;
use crate::ui::object3d::rgb;
use crate::ui::{menu, theme};
use iced::widget::vertical_slider;
use iced::{Color, Element};
use std::cell::RefCell;
use std::sync::Arc;

/// The button's side.
pub(super) const BUTTON: f32 = 28.0;
/// Its slider's length (shorter in a very low window, clear of the tools' end), and the gap
/// between the two.
const SLIDER_H: f32 = 56.0;
const SLIDER_LEAST: f32 = 24.0;
const TOOLS_END: f32 = 351.0;
pub(super) const SLIDER_GAP: f32 = 8.0;

#[derive(Debug)]
pub struct BugState {
    /// It is out.
    pub out: bool,
    /// How much it dances, 0 … 1.
    pub dance: f32,
    /// What it reflects, and what that was made from.
    seen: RefCell<Option<(Key, Arc<Picture>)>>,
}

/// What the marks are read from: the document's revision, the canvas' mark, the theme's
/// generation, the tracks' colours.
type Key = (u64, u64, u64, Vec<Color>);

impl BugState {
    pub fn new(prefs: Option<&Prefs>) -> BugState {
        let dance = prefs.and_then(|p| p.bug_dance).filter(|v| v.is_finite()).map_or(1.0, |v| v.clamp(0.0, 1.0));
        BugState { out: false, dance, seen: RefCell::default() }
    }
}

/// Where a value stands between the lowest and the highest of `all`, 0 … 1 (`least` steps fill
/// the band: a narrow range stays narrow).
fn within(all: impl Iterator<Item = f64>, least: f64) -> impl Fn(f64) -> f32 {
    let (lo, hi) = all.fold((f64::MAX, f64::MIN), |(l, h), y| (l.min(y), h.max(y)));
    let (mid, span) = (0.5 * (lo + hi), (hi - lo).max(least));
    move |y| (0.5 + (y - mid) / span) as f32
}

impl Tangents {
    /// The bug for the window's top (see `ui::guard`), while it is out.
    pub(super) fn bug_fore(&self) -> Option<Element<'_, Message>> {
        self.bug.out.then(|| {
            let beat = self.studio.ticks_per_beat() as f64;
            bug3d::view(Bug {
                beat: self.head_ticks() as f64 / beat,
                bar: (self.studio.ticks_per_bar() as f64 / beat) as f32,
                playing: self.playing(),
                posed: self.shot_play.is_some(),
                strength: self.bug.dance,
                picture: self.bug_picture(),
                dark: theme::is_dark(),
            })
        })
    }

    /// What the bug reflects now: the last picture, unless a mark changed.
    pub(super) fn bug_picture(&self) -> Arc<Picture> {
        let mut inks = self.inst_colors();
        inks.extend(self.studio.roll_tracks().iter().map(|i| self.roll_color(i.track)));
        inks.extend(self.studio.drum_tracks().iter().map(|d| self.drum_color(d.track)));
        let key: Key = (self.studio.engine.revision, self.canvas.mark(), theme::generation(), inks);
        let mut seen = self.bug.seen.borrow_mut();
        if let Some((k, p)) = &*seen
            && *k == key
        {
            return Arc::clone(p);
        }
        let marks = self.bug_marks();
        let picture = match seen.take() {
            // Something else changed (a fader, a name): the same picture.
            Some((_, p)) if p.id == marks.id() => p,
            _ => Arc::new(picture::draw(&marks)),
        };
        *seen = Some((key, Arc::clone(&picture)));
        picture
    }

    /// The project's content as marks, in its tracks' own colours (not the theme's inks of
    /// them, darker on paper: the picture is on black in either theme).
    pub(super) fn bug_marks(&self) -> Marks {
        Marks { shapes: self.bug_shapes(), notes: self.bug_notes(), hits: self.bug_hits() }
    }

    /// Tick `t` across the arrangement, 0 … 1.
    fn bug_across(&self, t: f64) -> f32 {
        (t / self.studio.total_ticks().max(1) as f64) as f32
    }

    /// The canvas' shapes.
    fn bug_shapes(&self) -> Vec<(Vec<[f32; 2]>, [f32; 3])> {
        let beat = self.studio.ticks_per_beat() as f64;
        let inks = self.inst_colors();
        let curve = theme::curve_ink(self.look.prefs.curve_colour);
        let lines: Vec<_> = self.canvas.shapes.iter().map(|s| (s.flatten(), if s.mod_curve { curve } else { ink(&inks, s.inst) })).collect();
        let up = within(lines.iter().flat_map(|l| l.0.iter().map(|p| p.d)), 7.0);
        lines.iter().map(|(l, c)| (l.iter().map(|p| [self.bug_across(p.t * beat), up(p.d)]).collect(), rgb(*c))).collect()
    }

    /// The notes drawn by hand: the canvas instruments' and the piano rolls'.
    fn bug_notes(&self) -> Vec<(f32, f32, f32, [f32; 3])> {
        let inks = self.inst_colors();
        let tracks = self.studio.instruments().into_iter().enumerate().map(|(i, inst)| (inst.clip, ink(&inks, i)));
        let rolls = self.studio.roll_tracks().into_iter().map(|inst| (inst.clip, self.roll_color(inst.track)));
        let notes: Vec<(NoteKey, Color)> = tracks.chain(rolls).flat_map(|(clip, c)| self.studio.notes_of(clip).into_iter().map(move |n| (n, c))).collect();
        let up = within(notes.iter().map(|(n, _)| f64::from(n.pitch)), 12.0);
        let across = |t: i64| self.bug_across(t as f64);
        notes.iter().map(|(n, c)| (across(n.start), across(n.end()), up(f64::from(n.pitch)), rgb(*c))).collect()
    }

    /// The drum hits: the rows in use, of every drum track, share the band.
    fn bug_hits(&self) -> Vec<([f32; 2], [f32; 3])> {
        let mut hits: Vec<((usize, usize), i64, Color)> = Vec::new();
        for (k, d) in self.studio.drum_tracks().iter().enumerate() {
            let c = self.drum_color(d.track);
            hits.extend(self.studio.drum_hits_of(d.track).into_iter().map(|(row, at)| ((k, row), at, c)));
        }
        let mut rows: Vec<(usize, usize)> = hits.iter().map(|h| h.0).collect();
        rows.sort_unstable();
        rows.dedup();
        let up = within((0..rows.len()).map(|r| r as f64), 3.0);
        hits.iter().map(|(row, at, c)| ([self.bug_across(*at as f64), up(rows.binary_search(row).unwrap_or(0) as f64)], rgb(*c))).collect()
    }

    pub(super) fn bug_button(&self) -> Element<'static, Message> {
        menu::icon_button(Icon::Bug, BUTTON - 14.0, Some(Message::Bug), self.bug.out)
    }

    /// The slider's length in this window.
    fn bug_slider_h(&self) -> f32 {
        let button = self.view.window_h - (theme::OUTER + theme::ZOOM_ROW_H + 10.0 + super::zoom::V_SLIDER_H + 10.0 + BUTTON);
        (button - TOOLS_END - 2.0 * SLIDER_GAP).clamp(SLIDER_LEAST, SLIDER_H)
    }

    /// The room the slider takes over the button (none while the bug is away).
    pub(super) fn bug_slider_room(&self) -> f32 {
        if self.bug.out { self.bug_slider_h() + SLIDER_GAP } else { 0.0 }
    }

    /// How much it dances: over its button, while it is out.
    pub(super) fn bug_slider(&self) -> Option<Element<'static, Message>> {
        self.bug.out.then(|| {
            vertical_slider(0.0..=1.0, self.bug.dance, Message::BugDance)
                .step(0.01_f32)
                .on_release(Message::BugDanceDone)
                .height(self.bug_slider_h())
                .width(12)
                .style(theme::zoom_slider)
                .into()
        })
    }

    /// The slider was let go: kept in the prefs.
    pub(super) fn keep_bug_dance(&mut self) {
        let v = self.bug.dance;
        if let Some(store) = &self.projects.store {
            let mut prefs = store.prefs();
            if prefs.bug_dance.unwrap_or(1.0) != v {
                prefs.bug_dance = Some(v);
                let r = store.write_prefs(&prefs);
                self.report(r);
            }
        }
    }

    /// The look-only instance's steps: `bug` (out, or away), `bug:<beat>` (out, shown playing there).
    pub(super) fn look_bug(&mut self, beat: Option<&str>) -> bool {
        let Some(beat) = beat else {
            self.bug.out = !self.bug.out;
            return true;
        };
        let Ok(beat) = beat.parse::<f64>() else { return false };
        self.bug.out = true;
        self.shot_play = Some((beat * self.studio.ticks_per_beat() as f64) as i64);
        true
    }

    /// So, `bug-dance:<0..1>`: its slider there.
    pub(super) fn look_bug_dance(&mut self, v: &str) -> bool {
        let Ok(v) = v.parse::<f32>() else { return false };
        self.bug.dance = v.clamp(0.0, 1.0);
        true
    }
}

fn ink(inks: &[Color], i: usize) -> Color {
    inks.get(i).copied().unwrap_or(Color::WHITE)
}
