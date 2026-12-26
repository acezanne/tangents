//! Linked copies of notes and hits on the drum and piano roll tracks (see `model::note_link` for
//! what they are and `ui::note_links` for how they show).
//!
//! **Made** where things are duplicated, each path once its notes are down
//! ([`Tangents::lay_links`]): the bars grown (whole bars), duplicate track (whole bars, all of
//! it), autorepeat's bar for bar fill (whole bars); duplicate, copy and paste and a copy dragged
//! to another track (the notes picked, but those whose copy starts in the bar they start in: these
//! are plain notes).
//!
//! **Kept in step** in one place, after every update ([`Tangents::note_links_follow`]): what an
//! edit made of the linked tracks' notes is held against how they were, whatever tool made it.
//! A drag or a slider counts once let go. What changes in the other copies is written into the
//! document as it is, so it belongs to the edit's own undo step, and the links are kept under a
//! canvas mark as the shapes are (see `canvas`): undo brings both back. The pens are not undone:
//! they are how one works, not what is made.

use super::Tangents;
use super::note_clip::{PasteInto, bar_line};
use super::tips::Item;
use crate::model::note_link::{self, Copy, Group, Note, Score};
use crate::state::{Editor, Focus};
use crate::ui::note_links::{LinkInput, NoteLinks, STRIP, Spot, layout};
use iced::Element;
use soundcraft_engine::model::TrackId;

/// Where copied notes came from.
#[derive(Clone, Debug)]
pub struct Origin {
    project: String,
    track: u64,
    notes: Vec<Note>,
    /// The copies that are among them whole, and the notes of another copy of theirs with how
    /// much later these are: to link a paste after a cut.
    copies: Vec<(u64, Copy)>,
    kin: Option<(u64, Vec<Note>, i64)>,
}

/// Notes of `s`' track `t` at these lanes and starts.
fn at(s: &Score, t: u64, places: &[(u8, i64)]) -> Vec<Note> {
    let notes = s.tracks.get(&t).map_or(&[][..], |x| &x.notes);
    notes.iter().filter(|n| places.contains(&(n.lane, n.start))).copied().collect()
}

impl Tangents {
    /// The linked tracks' notes now.
    fn linked_score(&self) -> Score {
        let mut s = self.studio.link_score();
        let links = &self.projects.meta.note_links;
        s.tracks.retain(|t, _| links.iter().any(|g| g.copies.iter().any(|c| c.track == *t)));
        s
    }

    /// Before an update: how the linked notes are, if that is not known yet.
    pub(super) fn note_links_base(&mut self) {
        if self.canvas.link_base.is_none() && !self.projects.meta.note_links.is_empty() {
            self.canvas.link_base = Some((self.linked_score(), self.studio.engine.revision));
        }
    }

    /// After an update: its edit followed (see the module notes).
    pub(super) fn note_links_follow(&mut self) {
        if self.projects.meta.note_links.is_empty() {
            self.canvas.link_base = None;
            return;
        }
        let rev = self.studio.engine.revision;
        if self.canvas.link_base.as_ref().is_some_and(|b| b.1 == rev) || self.studio.engine.merge_key().is_some() {
            return;
        }
        // Undone, redone, a step of the history: the links come with the mark (see `sync`).
        if self.studio.canvas_mark() != self.canvas.mark() {
            self.canvas.link_base = None;
            return;
        }
        let now = self.linked_score();
        let was = self.canvas.link_base.take().map(|b| b.0);
        let Some(was) = was.filter(|w| *w != now) else {
            self.canvas.link_base = Some((now, rev));
            return;
        };
        let mut links = self.projects.meta.note_links.clone();
        let changes = note_link::follow(&mut links, &was, &now);
        self.studio.write_links(&changes);
        self.keep_links(links);
        if changes.is_empty() {
            self.autorepeat_marked(rev);
        }
        self.note_links_base();
    }

    /// `links` from now on, as part of the last undo step (or the one being made).
    fn keep_links(&mut self, links: Vec<Group>) {
        self.projects.set_note_links(links);
        let mark = self.new_mark();
        if self.studio.mark_quietly(mark) {
            let r = self.mark_settings("links", mark);
            self.report(r);
        }
        self.canvas.link_base = None;
    }

    /// After a duplicate: `f` links what it made. Whether it did.
    fn lay_links(&mut self, f: impl FnOnce(&mut Vec<Group>, &Score)) -> bool {
        let s = self.studio.link_score();
        let mut links = self.projects.meta.note_links.clone();
        f(&mut links, &s);
        if links == self.projects.meta.note_links {
            return false;
        }
        note_link::rebind(&mut links, &s);
        self.keep_links(links);
        true
    }

    /// The bars `from..to` (ticks) were laid down again at each of `later` ticks on (the last
    /// time maybe cut at the arrangement's end).
    pub(super) fn link_bars(&mut self, from: i64, to: i64, later: &[i64]) {
        self.lay_links(|l, s| {
            for t in s.tracks.keys() {
                for by in later {
                    note_link::lay(l, s, *t, *t, (from, to.min(s.total - by)), *by);
                }
            }
        });
    }

    /// Track `t` was duplicated: `copy`.
    pub(super) fn link_track(&mut self, t: TrackId, copy: TrackId) {
        self.lay_links(|l, s| note_link::lay(l, s, t.0, copy.0, (0, s.total), 0));
    }

    /// The arrangement was turned: it begins at what was `off` (see `the_one`).
    pub(super) fn turn_links(&mut self, off: i64) {
        self.lay_links(|l, s| note_link::turn(l, off, s.total));
    }

    /// The notes at `places` (lane, start) of track `t` were copied `by` ticks on, onto `to`.
    /// Those copied within their bar are not linked.
    pub(super) fn link_copied(&mut self, t: TrackId, places: &[(u8, i64)], to: TrackId, by: i64) {
        if self.studio.is_drum_track(t) != self.studio.is_drum_track(to) {
            return;
        }
        self.lay_links(|l, s| {
            let notes = note_link::to_other_bars(&at(s, t.0, places), by, s.bar);
            note_link::copied(l, s, (t.0, &notes), to.0, by, 0);
        });
    }

    /// Autorepeat filled `pairs` (each a new note and the one it repeats, lane and start).
    pub(super) fn link_filled(&mut self, t: TrackId, pairs: &[((u8, i64), (u8, i64))]) {
        let src: Vec<(u8, i64)> = pairs.iter().map(|p| p.1).collect();
        let mut shifts: Vec<i64> = pairs.iter().map(|(g, s)| g.1 - s.1).collect();
        shifts.sort_unstable();
        shifts.dedup();
        self.lay_links(|l, s| {
            note_link::filled(l, s, (t.0, &at(s, t.0, &src)), &shifts);
        });
    }

    /// The selection of the editor with the keyboard: its track, its notes' lanes and starts.
    fn link_selection(&self) -> Option<(TrackId, Vec<(u8, i64)>)> {
        match self.view.focus {
            Focus::Drums => {
                let sel = self.view.drum_sel.iter().filter_map(|h| Some((u8::try_from(h.0).ok()?, h.1))).collect();
                Some((self.studio.drums, sel))
            }
            Focus::Notes | Focus::Roll if self.studio.is_roll_track(self.studio.synth) => {
                Some((self.studio.synth, self.view.selection.iter().map(|n| (n.pitch, n.start)).collect()))
            }
            _ => None,
        }
    }

    /// Notes were copied: where from (none: shapes, a canvas instrument's notes).
    pub(super) fn link_note_copy(&mut self, shapes: bool) {
        self.link_clip = None;
        if shapes {
            return;
        }
        let Some((t, places)) = self.link_selection() else { return };
        let s = self.studio.link_score();
        let notes = at(&s, t.0, &places);
        let links = &self.projects.meta.note_links;
        let whole = note_link::whole_in(links, &s, t.0, &notes);
        let kin = whole.iter().find_map(|(g, c)| note_link::kin(links, &s, *g, *c));
        let copies = whole.iter().map(|(g, c)| (links[*g].id, links[*g].copies[*c].clone())).collect();
        self.link_clip = (!notes.is_empty()).then(|| Origin { project: self.projects.meta.id.clone(), track: t.0, notes, copies, kin });
    }

    /// The copied notes were pasted from tick `base` into `into`.
    pub(super) fn link_note_paste(&mut self, into: PasteInto, base: i64) {
        let Some(o) = self.link_clip.clone().filter(|o| o.project == self.projects.meta.id) else { return };
        let to = match into {
            PasteInto::Drums(t) => t,
            PasteInto::Notes if self.view.editor == Editor::Canvas && !self.studio.is_roll_track(self.studio.synth) => return,
            PasteInto::Notes => self.studio.synth,
        };
        if self.studio.is_drum_track(to) != self.studio.is_drum_track(TrackId(o.track)) {
            return;
        }
        let Some(first) = o.notes.iter().map(|n| n.start).min() else { return };
        let by = base - bar_line(first, self.studio.ticks_per_bar());
        let s = self.studio.link_score();
        let has = |t: u64, notes: &[Note]| s.tracks.get(&t).is_some_and(|x| notes.iter().all(|n| x.notes.contains(n)));
        if has(o.track, &o.notes) {
            self.lay_links(|l, s| {
                note_link::copied(l, s, (o.track, &note_link::to_other_bars(&o.notes, by, s.bar)), to.0, by, 0);
            });
            return;
        }
        // Cut (or changed since): the copies cut join their groups again, or what is left of
        // them; else this paste is what the next one copies.
        // (Not cut but moved within the bar pasted into: a plain copy.)
        let mut plain = false;
        let laid = self.lay_links(|l, s| {
            for (id, c) in &o.copies {
                let c = Copy { track: to.0, start: c.start + by, ..c.clone() };
                if note_link::in_bar_of(l, s.bar, *id, &c) {
                    plain = true;
                } else {
                    note_link::rejoin(l, s, *id, &c);
                }
            }
        });
        if laid || plain {
            return;
        }
        if let Some((t, notes, later)) = o.kin.as_ref().filter(|k| has(k.0, &k.1))
            && self.lay_links(|l, s| {
                note_link::copied(l, s, (*t, notes), to.0, later + by, 0);
            })
        {
            return;
        }
        let places: Vec<(u8, i64)> = o.notes.iter().map(|n| (n.lane, n.start + by)).collect();
        let notes = at(&s, to.0, &places);
        self.link_clip = Some(Origin { track: to.0, notes, copies: Vec::new(), kin: None, ..o });
    }

    // ---- shown -----------------------------------------------------------------------------

    /// The strip under track `t` for its links' lines (none: 0).
    pub(super) fn link_strip_h(&self, t: TrackId) -> f32 {
        let linked = self.projects.meta.note_links.iter().any(|g| g.copies.iter().any(|c| c.track == t.0));
        if linked { STRIP } else { 0.0 }
    }

    /// Track `t`'s links over its grid or lane: every copy's outline and pen, the lines and the
    /// scissors only of the groups the selection is in.
    pub(super) fn note_links_on(&self, t: TrackId) -> NoteLinks {
        if self.link_strip_h(t) == 0.0 {
            return NoteLinks::default();
        }
        let shown = note_link::shown(&self.projects.meta.note_links, &self.linked_score(), t.0);
        let picked = note_link::found(&shown, &self.picked_on(t));
        let vp = &self.view.vp;
        if self.studio.is_drum_track(t) {
            let (rows, row_h, steps) = (self.drum_rows(t), self.drum_row_h_of(t), self.time_of(t).steps);
            let row = |l: u8| crate::model::drums::row_top_in(&rows, usize::from(l), row_h).map(|y| (y, row_h));
            let wide = |n: &Note| vp.width_of(steps.len(steps.index(n.start))).max(3.0);
            layout(&shown, &picked, vp, rows.len() as f32 * row_h, row, wide)
        } else {
            let (scroll_y, row_h) = self.roll_view_of(t);
            let v = crate::model::notes::RollView { vp: *vp, scroll_y, row_h, top: 0.0 };
            layout(&shown, &picked, vp, self.roll_body_h(t), |l| Some((v.y_of(l), row_h)), |n| vp.width_of(n.len).max(3.0))
        }
    }

    /// The hits or notes selected on track `t`: lanes and starts.
    fn picked_on(&self, t: TrackId) -> Vec<(u8, i64)> {
        if t == self.studio.drums {
            self.view.drum_sel.iter().filter_map(|h| Some((u8::try_from(h.0).ok()?, h.1))).collect()
        } else if t == self.studio.synth {
            self.view.selection.iter().map(|n| (n.pitch, n.start)).collect()
        } else {
            Vec::new()
        }
    }

    /// `grid` (track `t`'s, `w` by `h`) with its links over it and their strip under it. Always
    /// the same widgets, so a press held in the grid outlives a link come or gone.
    pub(super) fn with_links<'a>(
        &'a self,
        t: TrackId,
        grid: Element<'a, super::Message>,
        (w, h): (f32, f32),
        folded: bool,
    ) -> Element<'a, super::Message> {
        let (over, strip) = if folded { (NoteLinks::default(), 0.0) } else { (self.note_links_on(t), self.link_strip_h(t)) };
        let over: Element<'a, LinkInput> = iced::widget::canvas(over).width(w).height(h + strip).into();
        let base = iced::widget::column![grid, iced::widget::space().height(strip)];
        iced::widget::stack![base, over.map(move |m| super::Message::NoteLinks(t.0, m))].into()
    }

    pub(super) fn note_link_msg(&mut self, t: u64, m: LinkInput) {
        let owner = if self.studio.is_drum_track(TrackId(t)) { super::margin::Owner::Drums(t) } else { super::margin::Owner::Lane(t) };
        match m {
            LinkInput::Hover(Some(s)) => self.hover_item(owner, Some(Item::Link(s))),
            LinkInput::Hover(None) => self.hover_item(owner, None),
            LinkInput::Press(Spot::Pen(id)) => {
                let mut links = self.projects.meta.note_links.clone();
                if let Some(g) = links.iter_mut().find(|g| g.id == id) {
                    g.pen = !g.pen;
                }
                self.projects.set_note_links(links);
            }
            LinkInput::Press(Spot::Cut(id, copy)) => {
                self.hover_item(owner, None);
                let mut links = self.projects.meta.note_links.clone();
                note_link::unlink(&mut links, id, copy);
                self.projects.set_note_links(links);
                let (key, mark) = (self.studio.gesture("unlink"), self.new_mark());
                let r = self.mark_settings(&key, mark);
                self.studio.end_gesture();
                self.canvas.link_base = None;
                self.report(r);
            }
            LinkInput::Back(n) => {
                let r = self.studio.action("restore-note", |s, k| s.put_link_note(k, TrackId(t), &n));
                self.report(r);
            }
        }
    }
}

/// Screenshot steps (see `look`): `note-links` (four bars, a beat in bar 1 of the drums laid down
/// in bars 2 and 3, a line on a piano roll track likewise), `note-links-local` (without the pen: a
/// hit and a note added in bar 2, one changed there, one deleted in bar 3), `note-links-pen` (the
/// pens on), `note-links-drums` (the piano roll track folded, the drums not), `note-links-pick` (notes picked and duplicated twice, not whole bars).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let sixteenth = app.studio.ticks_per_beat() / 4;
    let bar = app.studio.ticks_per_bar();
    let hits = [(0, 0), (0, 4), (0, 8), (0, 12), (1, 4), (1, 12), (7, 2), (7, 6), (7, 10), (7, 14)];
    let line = [(50, 0), (53, 3), (57, 6), (55, 10), (52, 13)];
    let n = |lane: u8, at: i64, len: i64, vel: u8| Note { lane, start: at * sixteenth, len: len * sixteenth, vel, var: 0 };
    let drums = app.studio.base_drums;
    match name {
        "note-links" | "note-links-pick" => {
            let _ = app.update(super::Message::AddRollTrack);
            let roll = app.studio.synth;
            let picks = name == "note-links-pick";
            let bars = if picks { 4 } else { 1 };
            let r = app.studio.action("look", |s, k| {
                s.set_bars(k, bars)?;
                let old: Vec<(usize, i64)> = s.drum_hits_of(drums);
                s.delete_drum_hits(k, drums, &old)?;
                hits.iter().try_for_each(|h| s.put_link_note(k, drums, &n(h.0, h.1, 1, 100)))?;
                line.iter().try_for_each(|h| s.put_link_note(k, roll, &n(h.0, h.1, 2, 100)))
            });
            app.report(r);
            app.sync();
            if picks {
                app.view.selection = app.notes.clone();
                app.view.focus = Focus::Roll;
                let _ = app.update(super::Message::Duplicate);
                let _ = app.update(super::Message::Duplicate);
                app.view.focus = Focus::Drums;
                app.view.drum_sel = vec![(1, 4 * sixteenth), (1, 12 * sixteenth)];
                let _ = app.update(super::Message::Duplicate);
                let _ = app.update(super::Message::Duplicate);
            } else {
                for _ in 0..2 {
                    app.bar_step(crate::model::bars::BarStep::Add);
                }
            }
            app.view.selection.clear();
            app.view.drum_sel.clear();
            let _ = app.update(super::Message::ZoomFit);
            Some(true)
        }
        "note-links-local" => {
            let roll = app.studio.synth;
            let _ = app.update(super::Message::ZoomFit);
            let key = |n: &Note| crate::model::notes::NoteKey { pitch: n.lane, start: n.start, length: n.len };
            let (a, b) = (n(53, 16 + 3, 2, 100), n(57, 32 + 6, 2, 100));
            // One edit each, as they would be made.
            type Edit<'a> = Box<dyn FnOnce(&mut crate::studio::Studio, &str) -> crate::studio::Res<()> + 'a>;
            let edits: [Edit<'_>; 6] = [
                Box::new(|s, k| s.put_link_note(k, drums, &n(3, 16 + 14, 1, 100))),
                Box::new(|s, k| s.move_drum_hits(k, drums, &[(7, bar + 6 * sixteenth)], &[(7, bar + 7 * sixteenth)])),
                Box::new(|s, k| s.delete_drum_hits(k, drums, &[(1, 2 * bar + 4 * sixteenth), (7, 2 * bar + 10 * sixteenth)])),
                Box::new(|s, k| s.put_link_note(k, roll, &n(58, 16 + 8, 2, 100))),
                Box::new(|s, k| s.delete_hand_notes(k, s.synth_clip, &[key(&b)])),
                Box::new(|s, k| s.change_notes(k, &[key(&a)], &[key(&Note { len: sixteenth, ..a })])),
            ];
            for e in edits {
                let r = app.studio.action("look", e);
                app.report(r);
                let _ = app.update(super::Message::Scrolled);
            }
            let _ = app.update(super::Message::ZoomFit);
            Some(true)
        }
        "note-links-drums" => {
            let _ = app.update(super::Message::OnRoll(app.studio.synth.0, super::roll_tracks::RollMsg::Fold));
            if app.drum_folded(drums.0) {
                app.toggle_fold(false, drums.0);
            }
            Some(true)
        }
        // The first hit and the first note picked: their groups' lines.
        "note-links-select" => {
            app.view.drum_sel = app.studio.link_score().tracks.get(&drums.0)?.notes.first().map(|n| (usize::from(n.lane), n.start)).into_iter().collect();
            app.view.selection = app.notes.first().copied().into_iter().collect();
            Some(true)
        }
        "note-links-pen" => {
            for g in &mut app.projects.meta.note_links {
                g.pen = true;
            }
            Some(true)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
