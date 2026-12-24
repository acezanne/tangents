//! What an apply changed, lit: after "apply" over the events lane's loop (see `events`) the
//! controls it changed get a slightly glowing outline for a moment, and what it says stands
//! beside them. Only what shows already: nothing is scrolled, opened or switched for it; with
//! none of them in sight the message is where it always was.
//!
//! **Which.** Chords: their new part's chip. Notes and audio: the header of each track they went
//! to. Curves: every bound control of a parameter they move (see `bind`); with none in sight the
//! automation handle of its track; curves tied to a part, its chip too.
//!
//! **Where.** While something is lit its controls' containers have ids, and after the apply and
//! at every tick a look over the window's widgets says where they are, as much of them as their
//! scrolled lists show ([`Finder`]): a list scrolled meanwhile takes the outline along.
//!
//! It belongs to its message (`Tangents::status`) and goes with it, or as another one comes.

use super::{Message, Tangents};
use crate::model::matrix::Target;
use crate::ui::lit::{Outlines, alpha, beside};
use iced::advanced::widget::{Id, Operation, operation};
use iced::widget::{canvas, container, pin, space};
use iced::{Element, Length, Point, Rectangle, Size, Task, Vector};
use std::time::Instant;

/// Something an apply can change.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A part's chip in the chord row.
    Part(u64),
    /// A track's header.
    Track(u64),
    /// The bound controls of a parameter.
    Control(Target),
    /// A strip's automation handle.
    Autos(u64),
}

/// What is lit.
#[derive(Debug)]
pub struct Lit {
    /// What to light, and what instead while none of that shows.
    marks: Vec<Mark>,
    instead: Vec<Mark>,
    /// Its message's time.
    since: Instant,
    /// Where they are (none: not looked yet), and whether to look (again).
    found: Option<Vec<Rectangle>>,
    look: bool,
}

/// Until the first look has answered, this long (seconds), the message waits.
const WAIT: f32 = 0.25;
/// At least this much of a control must show.
const SHOWS: f32 = 0.6;

/// A container's id for the `k`th mark.
fn id(k: usize) -> Id {
    Id::from(format!("lit.{k}"))
}

/// Finds the marks' containers, as much of each as shows.
struct Finder {
    n: usize,
    found: Vec<(usize, Rectangle)>,
    offset: Vector,
    clip: Rectangle,
    /// A scrolled list's, waiting for its content.
    next: Option<(Vector, Rectangle)>,
    /// In the main window's widgets (every window's are walked), and about to be.
    main: bool,
    root: bool,
}

impl Operation<Vec<(usize, Rectangle)>> for Finder {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Vec<(usize, Rectangle)>>)) {
        let was = (self.offset, self.clip, self.main);
        self.main |= std::mem::take(&mut self.root);
        if let Some((by, view)) = self.next.take() {
            let view = Rectangle::new(view.position() - self.offset, view.size());
            self.clip = self.clip.intersection(&view).unwrap_or(Rectangle::new(view.position(), Size::ZERO));
            self.offset += by;
        }
        operate(self);
        (self.offset, self.clip, self.main) = was;
    }

    fn container(&mut self, i: Option<&Id>, bounds: Rectangle) {
        self.next = None;
        self.root = i.is_some_and(|i| *i == Id::new(super::keys::MAIN_ROOT));
        let Some(k) = i.filter(|_| self.main).and_then(|i| (0..self.n).find(|k| *i == id(*k))) else { return };
        let Some(seen) = Rectangle::new(bounds.position() - self.offset, bounds.size()).intersection(&self.clip) else { return };
        let (area, all) = (seen.width * seen.height, bounds.width * bounds.height);
        if seen.width >= 4.0 && seen.height >= 4.0 && area >= SHOWS * all {
            self.found.push((k, seen));
        }
    }

    fn scrollable(&mut self, _: Option<&Id>, bounds: Rectangle, _: Rectangle, by: Vector, _: &mut dyn operation::Scrollable) {
        self.root = false;
        self.next = Some((by, bounds));
    }

    fn finish(&self) -> operation::Outcome<Vec<(usize, Rectangle)>> {
        operation::Outcome::Some(self.found.clone())
    }
}

impl Tangents {
    /// `words` said, about `marks` (with none of them in sight, `instead`): lit from now on.
    pub(super) fn say_lit(&mut self, words: String, marks: Vec<Mark>, instead: Vec<Mark>) {
        let since = Instant::now();
        self.status = Some((words, since));
        self.lit = Some(Lit { marks, instead, since, found: None, look: true });
    }

    /// The curves on `targets`, lit: their controls, else their tracks' automation handles.
    pub(super) fn say_lit_curves(&mut self, words: String, part: Option<u64>, targets: Vec<Target>) {
        let mut tracks: Vec<u64> = targets.iter().map(|t| self.auto_key(t.track)).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let marks = part.map(Mark::Part).into_iter().chain(targets.into_iter().map(Mark::Control)).collect();
        self.say_lit(words, marks, tracks.into_iter().map(Mark::Autos).collect());
    }

    /// What is lit, while its message shows.
    fn lit_now(&self) -> Option<&Lit> {
        self.lit.as_ref().filter(|l| self.status.as_ref().is_some_and(|s| s.1 == l.since))
    }

    /// The first mark that `of` holds for, as an id for its container (none while it is not lit).
    pub(super) fn lit_id(&self, of: impl Fn(&Mark) -> bool) -> Option<Id> {
        let l = self.lit_now()?;
        l.marks.iter().chain(&l.instead).position(of).map(id)
    }

    /// The id of a bound control on `axes` while it is lit.
    pub(super) fn lit_control<'t>(&self, axes: impl IntoIterator<Item = &'t Vec<Target>>) -> Option<Id> {
        self.lit_now()?;
        let targets: Vec<&Target> = axes.into_iter().flatten().collect();
        self.lit_id(|m| matches!(m, Mark::Control(t) if targets.contains(&t)))
    }

    /// `e` in a container of its size, with `id` if it has one: always the same widgets.
    pub(super) fn lit_box<'a>(e: Element<'a, Message>, id: Option<Id>) -> Element<'a, Message> {
        let size = e.as_widget().size();
        let c = container(e).width(size.width).height(size.height);
        match id {
            Some(i) => c.id(i).into(),
            None => c.into(),
        }
    }

    /// At every tick: let go with its message, else looked for again.
    pub(super) fn lit_tick(&mut self) {
        if self.lit_now().is_none() {
            self.lit = None;
        }
        if let Some(l) = &mut self.lit {
            l.look = true;
        }
    }

    /// The look over the window's widgets, if one is due.
    pub(super) fn lit_look(&mut self) -> Option<Task<Message>> {
        let win = Rectangle::new(Point::ORIGIN, Size::new(self.view.window_w, self.view.window_h));
        let l = self.lit.as_mut().filter(|l| l.look)?;
        l.look = false;
        let (n, since) = (l.marks.len() + l.instead.len(), l.since);
        let op = Finder { n, found: Vec::new(), offset: Vector::ZERO, clip: win, next: None, main: false, root: false };
        Some(iced::advanced::widget::operate(op).map(move |found| Message::Lit(since, found)))
    }

    /// Where the marks of what was lit at `since` are.
    pub(super) fn lit_found(&mut self, since: Instant, found: &[(usize, Rectangle)]) {
        let Some(l) = self.lit.as_mut().filter(|l| l.since == since) else { return };
        let n = l.marks.len();
        let own: Vec<Rectangle> = found.iter().filter(|f| f.0 < n).map(|f| f.1).collect();
        l.found = Some(if own.is_empty() { found.iter().map(|f| f.1).collect() } else { own });
    }

    /// Whether the message stands beside what it is about (or is about to), not at its usual
    /// place.
    pub(super) fn status_beside(&self) -> bool {
        let age = |l: &Lit| self.last_tick.map_or(0.0, |t| t.saturating_duration_since(l.since).as_secs_f32());
        self.lit_now().is_some_and(|l| l.found.as_ref().map_or(age(l) < WAIT, |f| !f.is_empty()))
    }

    /// The controls lit and how strongly, at the last tick.
    pub(super) fn lit_shows(&self) -> (Vec<Rectangle>, f32) {
        let Some(l) = self.lit_now() else { return (Vec::new(), 0.0) };
        let age = self.last_tick.map_or(0.0, |t| t.saturating_duration_since(l.since).as_secs_f32());
        (l.found.clone().unwrap_or_default(), alpha(age))
    }

    /// The look: what is lit was so `ago`.
    pub(super) fn lit_ago(&mut self, ago: std::time::Duration) {
        if let (Some(l), Some(s)) = (&mut self.lit, &mut self.status)
            && let Some(at) = l.since.checked_sub(ago)
        {
            (l.since, s.1, l.look) = (at, at, true);
        }
    }

    /// Over the window: the outlines, and the message beside them. Always the same widgets.
    pub(super) fn lit_layer(&self) -> Element<'_, Message> {
        let (rects, a) = self.lit_shows();
        let shown = !rects.is_empty();
        let full = |on: bool| if on { Length::Fill } else { Length::Fixed(0.0) };
        let win = Size::new(self.view.window_w, self.view.window_h);
        let words = self.status.as_ref().filter(|_| shown).map_or("", |s| s.0.as_str());
        let size = super::events::pill_size(words, win.width - 24.0);
        let at = beside(&rects, size, win);
        let pill: Element<'_, Message> = if shown { self.pill(words, win.width - 24.0) } else { space().width(0).height(0).into() };
        let pill = pin(container(pill)).x(at.x).y(at.y).width(full(shown)).height(full(shown));
        let lines = canvas(Outlines { rects, alpha: a }).width(full(shown)).height(full(shown));
        iced::widget::stack![lines, pill].into()
    }
}

#[cfg(test)]
mod tests;
