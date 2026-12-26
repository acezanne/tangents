//! Bringing tracks over from another project: the dialog and the one undo step (see
//! `crate::bring` for what comes with a track and how it fits this arrangement).
//!
//! **Where from.** The add menu's "from another version…" (when the open project has versions)
//! and "from another project…" list the projects to choose from; a version tile's menu brings
//! from that version straight away. The other project is read from its saved files, off the UI
//! thread, and never opened.
//!
//! **The dialog.** Each track the other project has: its kind, colour, name and a strip of what
//! it plays; ticked to come over. A track that is here too (the same track in another version)
//! comes "as new" (beside mine) or "replace mine" (in its place: the rows here that move it
//! move the new one, where its parameter exists). Above, what will happen to the time, and
//! below each track the matrix rows that stay behind.
//!
//! **The step.** One undo step: the tracks, their settings and shapes and matrix rows under one
//! canvas mark. Colours, row mutes and "hide unused" come too (not undo steps, as for a
//! duplicate).

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::bring::{self, Here, Kind, Offer, Offered};
use crate::model::matrix::{Link, Matrix, Slot, Source, What};
use crate::model::project::ProjectFile;
use crate::model::settings;
use crate::model::shapes::Shape;
use crate::studio::Res;
use crate::ui::controls::{bead, group};
use crate::ui::icons::{Icon, icon};
use crate::ui::menu::caption;
use crate::ui::theme::{self, TEXT_SM};
use iced::widget::{Column, button, canvas, column, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length, Padding, Task};
use soundcraft_engine::model::{Track, TrackId};
use std::collections::HashMap;
use std::sync::Arc;

const W: f32 = 720.0;
/// A track's strip in the dialog.
const STRIP_H: f32 = 28.0;
/// The room kept at a row's right for "here too" and its choice (so the strips line up).
const CHOICE_W: f32 = 270.0;

/// Another project, as the chooser lists it.
#[derive(Clone, Debug)]
pub struct Other {
    pub id: String,
    pub name: String,
    pub family: String,
    pub bars: i64,
    pub bpm: f64,
    pub updated: i64,
}

/// A track's choice: brought, and in place of mine.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pick {
    pub on: bool,
    pub replace: bool,
}

#[derive(Clone, Debug)]
pub enum Dialog {
    /// The projects to bring from: this one's versions only, or every other.
    Choose {
        versions: bool,
    },
    /// One being read.
    Reading {
        name: String,
    },
    Tracks {
        offer: Arc<Offer>,
        picks: Vec<Pick>,
    },
    Failed {
        name: String,
        why: String,
    },
}

#[derive(Default)]
pub struct BringState {
    pub dialog: Option<Dialog>,
    /// The other projects (read when the add menu opens).
    pub others: Vec<Other>,
    /// The survey wanted (a later one replaces it).
    ticket: u64,
}

#[derive(Clone, Debug)]
pub enum BringMsg {
    /// The chooser: versions of this project (true) or every other project.
    Choose(bool),
    /// Reads project `id` and shows its tracks.
    From(String),
    Surveyed(u64, Result<Arc<Offer>, String>),
    Toggle(usize),
    Replace(usize, bool),
    Bring,
    Cancel,
}

/// The shapes `of` (time in beats) laid into this arrangement as a dropped MIDI file's notes
/// with "fill": `file` beats repeated whole to fill `arr` beats; a shape starting past the end
/// is left out. Each kept: (its index in `of`, the shape).
pub fn filled_shapes<'a>(of: impl Iterator<Item = (usize, &'a Shape)> + Clone, file: f64, arr: f64) -> Vec<(usize, Shape)> {
    let file = file.max(1e-9);
    let mut out = Vec::new();
    let mut at = 0.0;
    while at < arr - 1e-9 {
        let end = (arr - at).min(file);
        for (i, s) in of.clone() {
            if s.bounds().is_some_and(|b| b.0 >= -1e-9 && b.0 < end - 1e-9) {
                out.push((i, if at == 0.0 { s.clone() } else { s.shifted(at, 0.0) }));
            }
        }
        at += file;
    }
    out
}

/// `s` with its time put through `t' = a·t + e` (a curve's strokes, 0…1 of an arrangement).
pub fn retimed(s: &Shape, a: f64, e: f64) -> Shape {
    use crate::model::shapes::{Anchor, Pt};
    let handle = |h: Option<Pt>| h.map(|p| Pt::new(p.t * a, p.d));
    let anchors = s.anchors.iter().map(|x| Anchor { at: Pt::new(a * x.at.t + e, x.at.d), h_in: handle(x.h_in), h_out: handle(x.h_out), note: x.note }).collect();
    let env = s.env.as_ref().map(|en| en.moved(|p| Pt::new(a * p.t + e, p.d)));
    let wave = if env.is_some() { s.wave } else { s.wave.and_then(|w| w.mapped(a, e, 1.0, 0.0)) };
    let tidy = s.tidy.as_ref().map(|t| Box::new(t.moved(|p| Pt::new(a * p.t + e, p.d))));
    let ink = s.ink.as_ref().map(|i| Box::new(i.mapped(&crate::model::transform::Affine { a, b: 0.0, c: 0.0, d: 1.0, e, f: 0.0 })));
    Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), inst: s.inst, anchors, wave, env, velocity: s.velocity, tidy, ink, ..Default::default() }
}

/// A curve's strokes (0…1 of an arrangement of `file` beats) laid into one of `arr` beats by
/// the same rule.
pub fn filled_strokes(strokes: &[Shape], file: f64, arr: f64) -> Vec<Shape> {
    if (file - arr).abs() < 1e-9 {
        return strokes.to_vec();
    }
    let in_beats: Vec<Shape> = strokes.iter().map(|s| retimed(s, file, 0.0)).collect();
    filled_shapes(in_beats.iter().enumerate(), file, arr).into_iter().map(|(_, s)| retimed(&s, 1.0 / arr.max(1e-9), 0.0)).collect()
}

/// Whether target `what` of a track still has its parameter on `new` (`old_instrument`: the
/// replaced track's instrument plugin).
fn still_there(what: &What, new: &Track, old_instrument: Option<&str>) -> bool {
    match what {
        What::Param { slot: Slot::Instrument, .. } => new.instrument.as_ref().map(|i| i.plugin.as_str()) == old_instrument,
        What::Param { slot: Slot::Insert { slot, plugin }, .. } => {
            new.mixer.inserts.get(usize::from(*slot)).and_then(Option::as_ref).is_some_and(|i| &i.plugin == plugin)
        }
        _ => true,
    }
}

impl Tangents {
    /// The other projects, for the add menu (read as it opens).
    pub(super) fn bring_refresh(&mut self) {
        let Some(store) = &self.projects.store else { return };
        let me = self.projects.meta.id.clone();
        self.bring.others = store
            .list()
            .into_iter()
            .filter(|p| p.id != me)
            .map(|p: ProjectFile| Other { family: p.family().to_string(), id: p.id, name: p.name, bars: p.bars, bpm: p.bpm, updated: p.updated })
            .collect();
        self.bring.others.sort_by_key(|o| std::cmp::Reverse(o.updated));
    }

    /// The other projects of the open one's family.
    pub(super) fn other_versions(&self) -> impl Iterator<Item = &Other> {
        let fam = self.projects.meta.family().to_string();
        self.bring.others.iter().filter(move |o| o.family == fam)
    }

    /// This project as a survey compares with it.
    fn here(&self) -> Here {
        let s = self.studio.engine.session();
        let meta = &self.projects.meta;
        let (kinds, _) = bring::kinds(s, meta);
        let lineages = kinds.iter().map(|(id, k)| (settings::lineage(&meta.tracks, &meta.id, *id), (*id, *k))).collect();
        let at = self.projects.store.as_ref().map(|st| st.session_path(&meta.id));
        let audio = s
            .sources
            .iter()
            .filter_map(|src| {
                let p = match &at {
                    Some(sp) => soundcraft_engine::io::stored_path(&src.path, sp).ok()?,
                    None => std::path::PathBuf::from(&src.path),
                };
                Some((src.id.0, p))
            })
            .collect();
        Here { bpm: self.studio.bpm(), bars: self.studio.bars(), meter: self.studio.meter(), key: bring::full_key(s), lineages, audio }
    }

    pub(super) fn bring_msg(&mut self, m: BringMsg) -> Task<Message> {
        match m {
            BringMsg::Choose(versions) => {
                self.view.popup = None;
                self.ctx.menu = None;
                self.bring_refresh();
                self.bring.dialog = Some(Dialog::Choose { versions });
            }
            BringMsg::From(id) => return self.bring_from(id),
            BringMsg::Surveyed(ticket, r) => {
                if ticket != self.bring.ticket || !matches!(self.bring.dialog, Some(Dialog::Reading { .. })) {
                    return Task::none();
                }
                let name = match &self.bring.dialog {
                    Some(Dialog::Reading { name }) => name.clone(),
                    _ => String::new(),
                };
                self.bring.dialog = Some(match r {
                    Ok(offer) => {
                        // Every track that plays something ticked; one that is here too, as new.
                        let picks = offer
                            .tracks
                            .iter()
                            .map(|o| {
                                let p = &o.preview;
                                let plays = !(p.lines.is_empty()
                                    && p.notes.is_empty()
                                    && p.drums.iter().all(|d| d.hits.is_empty())
                                    && p.audio.iter().all(|a| a.spans.is_empty()));
                                Pick { on: plays, replace: false }
                            })
                            .collect();
                        Dialog::Tracks { offer, picks }
                    }
                    Err(why) => Dialog::Failed { name, why },
                });
            }
            BringMsg::Toggle(i) => {
                if let Some(Dialog::Tracks { picks, .. }) = &mut self.bring.dialog
                    && let Some(p) = picks.get_mut(i)
                {
                    p.on = !p.on;
                }
            }
            BringMsg::Replace(i, on) => {
                if let Some(Dialog::Tracks { picks, .. }) = &mut self.bring.dialog
                    && let Some(p) = picks.get_mut(i)
                {
                    p.replace = on;
                    p.on = true;
                }
            }
            BringMsg::Bring => self.bring_picked(),
            BringMsg::Cancel => self.bring.dialog = None,
        }
        Task::none()
    }

    /// The look's survey of project `id`, run here (it runs no tasks).
    pub(crate) fn look_bring(&mut self, id: &str) -> bool {
        let _ = self.bring_from(id.to_string());
        let Some(store) = self.projects.store.clone() else { return false };
        let r = bring::survey(&store, id, &self.here()).map(Arc::new);
        let _ = self.bring_msg(BringMsg::Surveyed(self.bring.ticket, r));
        true
    }

    /// Reads project `id` off the UI thread and shows what it offers.
    pub(super) fn bring_from(&mut self, id: String) -> Task<Message> {
        self.view.popup = None;
        self.gallery.menu = None;
        self.gallery.welcome = None;
        let Some(store) = self.projects.store.clone() else { return Task::none() };
        if id == self.projects.meta.id {
            return Task::none();
        }
        let name = store.read(&id).map(|m| m.name).unwrap_or_else(|_| "that project".into());
        self.bring.ticket += 1;
        let ticket = self.bring.ticket;
        self.bring.dialog = Some(Dialog::Reading { name });
        let here = self.here();
        Task::perform(async move { bring::survey(&store, &id, &here).map(Arc::new) }, move |r| Message::Bring(BringMsg::Surveyed(ticket, r)))
    }

    /// Brings the ticked tracks over: one undo step (see the module notes).
    fn bring_picked(&mut self) {
        let Some(Dialog::Tracks { offer, picks }) = self.bring.dialog.clone() else { return };
        let chosen: Vec<(Offered, bool)> =
            offer.tracks.iter().zip(&picks).filter(|(_, p)| p.on).map(|(o, p)| (o.clone(), p.replace && o.here.is_some())).collect();
        if chosen.is_empty() {
            return;
        }
        let adds = chosen.iter().filter(|c| !c.1).count();
        if self.studio.track_count() + adds > crate::studio::MAX_TRACKS {
            self.report(Err(format!("no room: {} tracks at most", crate::studio::MAX_TRACKS)));
            return;
        }
        let colours: Vec<(TrackId, iced::Color)> = self.all_tracks().into_iter().map(|x| (x, self.track_color(x))).collect();
        let key = self.studio.gesture("bring");
        let r = self.bring_apply(&key, &offer, &chosen);
        self.studio.end_gesture();
        let pairs = match r {
            Ok(p) => p,
            Err(e) => {
                // Whatever came in before the failure goes again.
                let _ = self.studio.undo();
                self.adopt_canvas_mark();
                self.report(Err(format!("could not bring the tracks: {e}")));
                return;
            }
        };
        self.bring.dialog = None;
        // What is not an undo step: drum row mutes, "hide unused", the colours that follow the
        // order kept as they were.
        for (from, new) in &pairs {
            let Some(o) = offer.tracks.iter().find(|o| o.id == *from) else { continue };
            if o.kind == Kind::Drums {
                let names = if o.main_drums { Some(&offer.meta.muted_rows) } else { offer.meta.drum_mutes.get(&from.to_string()) };
                self.studio.set_row_mutes_of(*new, crate::model::drums::mutes_from_names(names.map_or(&[][..], Vec::as_slice)));
                if offer.meta.hide_unused.contains(from) && !self.projects.hides_unused(*new) {
                    self.projects.toggle_hide_unused(*new);
                }
            }
        }
        self.projects.note_row_mutes(&self.studio);
        super::settings::apply_swings(&mut self.studio, &self.projects.meta.tracks);
        super::settings::apply_grains(&mut self.studio, &self.projects.meta.tracks);
        let made: Vec<TrackId> = pairs.iter().map(|p| p.1).collect();
        self.keep_colours(&colours, &made);
        self.sync_rolls();
        self.studio.monitor_all();
        self.player.update_session(self.studio.engine.session_arc());
        self.apply_matrix();
        for n in offer.meta.spaces.keys().filter_map(|k| k.parse().ok()) {
            self.want_space(n);
        }
        let n = pairs.len();
        let what = if n == 1 { "1 track".to_string() } else { format!("{n} tracks") };
        self.status =
            Some((format!("{what} brought from {}  ·  ⌘z takes {} back", offer.name, if n == 1 { "it" } else { "them" }), std::time::Instant::now()));
    }

    /// The brought tracks' tg-chops playing the other project's own samples: each file copied
    /// into this project's sample folder (once, under a new number here) and the chop pointed at
    /// it. The copies stay if the bringing is undone (harmless: unused files).
    fn bring_chop_samples(&mut self, key: &str, offer: &Offer, pairs: &[(u64, TrackId)]) -> Res<()> {
        use crate::chop_samples::{self, FIRST_USER};
        let chop = soundcraft_dsp::plugins::chop::CHOP_INFO.id;
        let (Some(from), Some(store)) = (offer.session_path.parent(), self.projects.store.as_ref()) else { return Ok(()) };
        let here = store.dir(&self.projects.meta.id);
        let mut refs = self.projects.meta.chop.clone();
        let mut renumbered: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut sets: Vec<(TrackId, usize, &'static str, u32)> = Vec::new();
        for (_, new) in pairs {
            let Some(t) = self.studio.engine.session().track(*new) else { continue };
            for (slot, ins) in t.mixer.inserts.iter().enumerate() {
                let Some(ins) = ins.as_ref().filter(|i| i.plugin == chop) else { continue };
                for side in super::chop::SLOT_IDS {
                    let Some(n) = ins.params.get(side[2]).map(|v| v.round().max(0.0) as u32).filter(|n| *n >= FIRST_USER) else { continue };
                    let Some(r) = offer.meta.chop.get(&n.to_string()) else { continue };
                    let m = match renumbered.get(&n) {
                        Some(m) => *m,
                        None => {
                            let file = match chop_samples::import(&here, &from.join(chop_samples::DIR).join(&r.file)) {
                                Ok(f) => f,
                                // Not found there: the chop keeps its number (silent, as there).
                                Err(e) => {
                                    crate::applog::line(&format!("bring: tg-chop sample {e}"));
                                    continue;
                                }
                            };
                            let m = chop_samples::next_number(&refs);
                            refs.insert(m.to_string(), chop_samples::ChopRef { file, name: r.name.clone() });
                            renumbered.insert(n, m);
                            m
                        }
                    };
                    sets.push((*new, slot, side[2], m));
                }
            }
        }
        for (t, slot, id, m) in sets {
            self.studio.set_track_fx_param(key, t, slot, id, m as f32)?;
        }
        if !renumbered.is_empty() {
            self.projects.set_chop(refs);
            self.load_chop(true);
        }
        Ok(())
    }

    /// Within gesture `key`: the engine's import, then tangents' part (see the module notes).
    /// Each brought track: the other project's id and its new one.
    fn bring_apply(&mut self, key: &str, offer: &Offer, chosen: &[(Offered, bool)]) -> Res<Vec<(u64, TrackId)>> {
        let ids: Vec<u64> = chosen.iter().map(|c| c.0.id).collect();
        let before: Vec<TrackId> = self.studio.instruments().iter().map(|i| i.track).collect();
        let shapes0 = self.canvas.shapes.clone();
        let pairs = self.studio.bring_in(key, offer, &ids)?;
        let new_of = |from: u64| pairs.iter().find(|p| p.0 == from).map(|p| p.1);
        // Settings (with the lineage), colours, spaces.
        let mut all = self.projects.meta.tracks.clone();
        for (o, _) in chosen {
            let Some(new) = new_of(o.id) else { continue };
            let own = settings::of(&offer.meta.tracks, o.id);
            settings::put(&mut all, new.0, settings::TrackSettings { lineage: Some(o.lineage.clone()), ..own });
            self.projects.set_color(new.0, Some(crate::ui::palette::hex(iced::Color::from_rgb8(o.color[0], o.color[1], o.color[2]))));
        }
        self.projects.set_tracks(all);
        let mut spaces = self.projects.meta.spaces.clone();
        for (k, v) in &offer.meta.spaces {
            spaces.entry(k.clone()).or_insert_with(|| v.clone());
        }
        self.projects.set_spaces(spaces);
        self.sync_rolls();
        // In place of mine.
        let mut replaced: Vec<(TrackId, TrackId, Option<String>)> = Vec::new();
        for (o, replace) in chosen {
            let (Some(new), Some(old), true) = (new_of(o.id), o.here.map(TrackId), *replace) else { continue };
            let plugin = self.studio.engine.session().track(old).and_then(|t| t.instrument.as_ref()).map(|i| i.plugin.clone());
            self.studio.take_place(key, new, old)?;
            replaced.push((old, new, plugin));
        }
        // tg-duck's sources: the brought ones to their new tracks, mine to the replacements.
        let swaps: Vec<(TrackId, TrackId)> = replaced.iter().map(|(old, new, _)| (*old, *new)).collect();
        self.studio.fix_duck_sources(key, &pairs, &swaps)?;
        self.studio.fix_knock_tracks(key, &pairs, &swaps)?;
        self.bring_chop_samples(key, offer, &pairs)?;
        self.sync_rolls();
        // The shapes: mine where their instrument still is, then the brought ones.
        let after: Vec<TrackId> = self.studio.instruments().iter().map(|i| i.track).collect();
        let mut moved: Vec<Option<usize>> = Vec::with_capacity(shapes0.len());
        let mut shapes = Vec::new();
        for s in &shapes0 {
            match before.get(s.inst).and_then(|t| after.iter().position(|x| x == t)) {
                Some(inst) => {
                    moved.push(Some(shapes.len()));
                    shapes.push(Shape { inst, ..s.clone() });
                }
                None => moved.push(None),
            }
        }
        let beats = |bars: i64, tpb: i64, tpq: i64| bars as f64 * tpb as f64 / tpq.max(1) as f64;
        let theirs = offer.session.tempo.meter_at_tick(0);
        let file = beats(offer.meta.bars.max(1), theirs.ticks_per_bar(), theirs.ticks_per_beat());
        let arr = beats(self.studio.bars(), self.studio.ticks_per_bar(), self.studio.ticks_per_beat());
        let mut their_shapes: HashMap<usize, usize> = HashMap::new();
        let (mine, mut their_from) = (shapes.len(), Vec::new());
        for (o, _) in chosen.iter().filter(|c| c.0.kind == Kind::Canvas) {
            let (Some(new), Some(i)) = (new_of(o.id), o.inst) else { continue };
            let Some(inst) = after.iter().position(|x| *x == new) else { continue };
            let of = offer.meta.shapes.iter().enumerate().filter(|(_, s)| s.inst == i);
            for (from, s) in filled_shapes(of, file, arr) {
                their_shapes.entry(from).or_insert(shapes.len());
                shapes.push(Shape { inst, ..s });
                their_from.push(from);
            }
        }
        // Linked among themselves as they were there, one laid down again to itself.
        let (mine, theirs) = shapes.split_at_mut(mine);
        crate::model::link::brought(theirs, &their_from, mine);
        // The matrix: mine following the shapes and the replaced tracks; theirs with new ids.
        let mut m: Matrix = self.projects.meta.matrix.clone();
        for r in &mut m.rows {
            if let Source::Shape { index } = r.source {
                r.source = Source::Shape { index: moved.get(index).copied().flatten().unwrap_or(usize::MAX) };
            }
        }
        for (old, new, plugin) in &replaced {
            let Some(t) = self.studio.engine.session().track(*new).cloned() else { continue };
            for r in &mut m.rows {
                r.targets.retain_mut(|l| {
                    if l.target.track != old.0 {
                        return true;
                    }
                    l.target.track = new.0;
                    still_there(&l.target.what, &t, plugin.as_deref())
                });
            }
        }
        let mut curves: HashMap<u64, u64> = HashMap::new();
        for (o, _) in chosen {
            let Some(new) = new_of(o.id) else { continue };
            for id in &o.rows {
                let Some(row) = offer.meta.matrix.rows.iter().find(|r| r.id == *id) else { continue };
                let mut row = row.clone();
                row.id = m.next_id();
                row.source = match row.source {
                    Source::Curve { id } => match curves.get(&id) {
                        Some(c) => Source::Curve { id: *c },
                        None => {
                            let Some(c) = offer.meta.matrix.curve(id).cloned() else { continue };
                            let nid = m.next_id();
                            m.curves.push(crate::model::matrix::Curve { id: nid, strokes: filled_strokes(&c.strokes, file, arr), ..c });
                            curves.insert(id, nid);
                            Source::Curve { id: nid }
                        }
                    },
                    Source::Shape { index } => Source::Shape { index: their_shapes.get(&index).copied().unwrap_or(usize::MAX) },
                    s => s,
                };
                row.targets =
                    row.targets.into_iter().map(|l| Link { target: crate::model::matrix::Target { track: new.0, ..l.target }, ..l }).collect();
                m.rows.push(row);
            }
        }
        // Their settings are in place: audio laid out at this tempo, the auxes they send to.
        super::settings::apply_grains(&mut self.studio, &self.projects.meta.tracks);
        for (o, _) in chosen.iter().filter(|c| c.0.kind == Kind::Audio) {
            if let Some(a) = new_of(o.id).and_then(|t| self.studio.audio_track(t)) {
                self.studio.lay_out(key, a.track, a.layout)?;
            }
        }
        for (_, new) in &pairs {
            let sends: Vec<usize> = self
                .studio
                .engine
                .session()
                .track(*new)
                .map_or_else(Vec::new, |t| t.mixer.sends.iter().enumerate().filter(|(_, s)| s.is_some()).map(|(n, _)| n).collect());
            for n in sends.into_iter().filter(|n| *n < crate::mixer::AUX.len()) {
                self.studio.aux_for_edit(key, n)?;
            }
        }
        let mark = self.new_mark();
        self.commit(key, mark, shapes)?;
        self.put_matrix(key, m)?;
        Ok(pairs)
    }

    // ---- the dialog --------------------------------------------------------------------------

    pub(super) fn bring_dialog(&self) -> Option<Element<'_, Message>> {
        let d = self.bring.dialog.as_ref()?;
        let k = |m: BringMsg| Message::Bring(m);
        let cancel = button(text("cancel").type_size(TEXT_SM)).padding([5, 14]).style(theme::pill).on_press(k(BringMsg::Cancel));
        let (top, body, foot): (Element<'_, Message>, Element<'_, Message>, Element<'_, Message>) = match d {
            Dialog::Choose { versions } => {
                let title = if *versions { "bring tracks from another version" } else { "bring tracks from another project" };
                let mut list = Column::new().spacing(2);
                let fam = self.projects.meta.family();
                let others: Vec<&Other> = self.bring.others.iter().filter(|o| !*versions || o.family == fam).collect();
                for o in &others {
                    let thumb = canvas(crate::ui::tile::Thumb { preview: self.gallery.preview(&o.id), dim: false, by_note: self.look.prefs.note_colours.by_note(), ..Default::default() })
                        .width(crate::ui::tile::ROW_THUMB.width)
                        .height(crate::ui::tile::ROW_THUMB.height);
                    let line = row![
                        thumb,
                        column![
                            text(o.name.clone()).type_size(TEXT_SM),
                            caption(format!(
                                "{} bars · {} bpm{}",
                                o.bars,
                                super::fmt_bpm(o.bpm),
                                if o.family == fam && !*versions { " · a version of this" } else { "" }
                            ))
                        ]
                        .spacing(3)
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center);
                    list = list.push(
                        button(line).padding([4, 8]).width(Length::Fill).style(theme::menu_item(false)).on_press(k(BringMsg::From(o.id.clone()))),
                    );
                }
                if others.is_empty() {
                    list = list.push(caption("no other project yet"));
                }
                (
                    text(title).type_size(theme::TEXT_MD).into(),
                    theme::scroll(container(list).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO }))
                        .height((others.len().max(1) as f32 * 60.0).min(420.0))
                        .into(),
                    row![caption("its saved state is read; it is not changed"), space().width(Length::Fill), cancel]
                        .align_y(Alignment::Center)
                        .into(),
                )
            }
            Dialog::Reading { name } => (
                text(format!("bring tracks from {name}")).type_size(theme::TEXT_MD).into(),
                container(caption("reading…")).center_x(Length::Fill).padding([40, 0]).into(),
                row![space().width(Length::Fill), cancel].into(),
            ),
            Dialog::Failed { name, why } => (
                text(format!("bring tracks from {name}")).type_size(theme::TEXT_MD).into(),
                container(caption(format!("it cannot be read: {why}"))).center_x(Length::Fill).padding([40, 0]).into(),
                row![space().width(Length::Fill), cancel].into(),
            ),
            Dialog::Tracks { offer, picks } => self.bring_tracks_view(offer, picks, cancel.into()),
        };
        let panel = container(column![top, body, foot].spacing(14)).padding(theme::PANEL_PAD).width(Length::Fill).max_width(W).style(theme::dialog);
        let scrim = mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(|_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(crate::ui::theme::scrim())),
            ..container::Style::default()
        }))
        .on_press(k(BringMsg::Cancel));
        Some(iced::widget::stack![scrim, container(panel).center(Length::Fill).padding(48)].into())
    }

    fn bring_tracks_view<'a>(
        &'a self,
        offer: &'a Offer,
        picks: &'a [Pick],
        cancel: Element<'a, Message>,
    ) -> (Element<'a, Message>, Element<'a, Message>, Element<'a, Message>) {
        let k = |m: BringMsg| Message::Bring(m);
        let s = &offer.session;
        let m = s.tempo.meter_at_tick(0);
        let head = format!(
            "{} {} · {} bars · {} bpm · {}/{}",
            offer.tracks.len(),
            if offer.tracks.len() == 1 { "track" } else { "tracks" },
            offer.meta.bars,
            super::fmt_bpm(s.tempo.tempo_at_tick(0)),
            m.numerator,
            m.denominator
        );
        let top = row![text(format!("bring tracks from {}", offer.name)).type_size(theme::TEXT_MD), space().width(Length::Fill), caption(head)]
            .spacing(12)
            .align_y(Alignment::Center);
        let mut body = Column::new().spacing(10);
        for n in &offer.notes {
            body = body.push(caption(n.clone()));
        }
        let mut list = Column::new().spacing(4);
        // The strips line up, using the room the choice column does not need.
        let any_here = offer.tracks.iter().any(|o| o.here.is_some());
        for (i, (o, p)) in offer.tracks.iter().zip(picks).enumerate() {
            list = list.push(self.offered_row(i, o, *p, any_here));
        }
        if offer.tracks.is_empty() {
            list = list.push(caption("it has no tracks to bring"));
        }
        body = body.push(container(space()).width(Length::Fill).height(1).style(theme::hairline(theme::line())));
        // As tall as its rows, up to a point.
        let rows = offer.tracks.len() as f32 * 40.0 + offer.tracks.iter().filter(|o| o.missing > 0 || !o.left.is_empty()).count() as f32 * 18.0;
        body = body.push(
            theme::scroll(container(list).padding(Padding { right: theme::SCROLL_GUTTER, ..Padding::ZERO })).height(rows.clamp(40.0, 440.0)),
        );
        let n = picks.iter().filter(|p| p.on).count();
        let label = match n {
            0 => "bring".to_string(),
            1 => "bring 1 track".to_string(),
            n => format!("bring {n} tracks"),
        };
        let go = button(text(label).type_size(TEXT_SM)).padding([5, 18]).style(theme::pill_primary);
        let foot = row![
            caption("tempo, key, length and the main and aux effects stay as they are here"),
            space().width(Length::Fill),
            cancel,
            if n > 0 { go.on_press(k(BringMsg::Bring)) } else { go },
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        (top.into(), body.into(), foot.into())
    }

    fn offered_row<'a>(&'a self, i: usize, o: &'a Offered, p: Pick, any_here: bool) -> Element<'a, Message> {
        let k = |m: BringMsg| Message::Bring(m);
        let color = iced::Color::from_rgb8(o.color[0], o.color[1], o.color[2]);
        let glyph = match o.kind {
            Kind::Canvas => Icon::Canvas,
            Kind::Roll => Icon::Keys,
            Kind::Drums => Icon::Pads,
            Kind::Audio => Icon::Wave,
        };
        let ink = if p.on { theme::text() } else { theme::text_faint() };
        let strip = canvas(crate::ui::tile::Thumb { preview: Some(&o.preview), dim: !p.on, by_note: self.look.prefs.note_colours.by_note(), ..Default::default() }).width(Length::Fill).height(STRIP_H);
        let pick = button(
            row![
                bead(p.on, color, false),
                icon(glyph, 14.0, if p.on { color } else { theme::text_faint() }),
                container(text(o.name.to_lowercase()).type_size(TEXT_SM).color(ink)).width(130),
                strip,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([4, 8])
        .width(Length::Fill)
        .style(theme::menu_item(false))
        .on_press(k(BringMsg::Toggle(i)));
        let choice: Element<'a, Message> = if o.here.is_some() {
            row![
                space().width(Length::Fill),
                caption("here too"),
                group(vec![
                    ("as new".to_string(), !p.replace, Some(k(BringMsg::Replace(i, false)))),
                    ("replace mine".to_string(), p.replace, Some(k(BringMsg::Replace(i, true)))),
                ])
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
        } else {
            space().into()
        };
        let line = row![pick, container(choice).width(if any_here { CHOICE_W } else { 0.0 })].spacing(10).align_y(Alignment::Center);
        let mut col = Column::new().spacing(2).push(line);
        let mut said = Vec::new();
        if o.missing > 0 {
            said.push(format!("{} audio {} missing", o.missing, if o.missing == 1 { "file" } else { "files" }));
        }
        if !o.left.is_empty() {
            let n = o.left.len();
            let mut why: Vec<&str> = o.left.iter().map(String::as_str).collect();
            why.dedup();
            said.push(format!("{n} matrix {} stay{}: {}", if n == 1 { "row" } else { "rows" }, if n == 1 { "s" } else { "" }, why.join(", ")));
        }
        if !said.is_empty() && p.on {
            col = col.push(container(caption(said.join(" · "))).padding(Padding { left: 40.0, ..Padding::ZERO }));
        }
        col.into()
    }
}

#[cfg(test)]
mod tests;
