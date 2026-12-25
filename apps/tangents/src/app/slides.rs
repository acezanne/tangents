//! Slide handles on the canvas' note handles (see `model::note_grips::slide`): a note whose
//! pitch follows its curve over a stretch, into it or out of it.
//!
//! - **The handles.** Under each note handle's ring two short arcs hug it, below left (before
//!   the note: a slide into it) and below right (after its start: a slide out of it). Dragging
//!   one along the curve away from the note marks a stretch of the curve that side; the stretch
//!   is drawn over the curve, and the handle sits at its far end. Dragged back to the note, the
//!   slide is gone. The length is on the grid (shift: off it, as the length grip; snap off:
//!   free), at most [`slide::MAX_BEATS`]. One undo step a drag. The ring and the length grip
//!   are taken first where they overlap.
//! - **What is heard**: the track's pitch bend follows the curve over the stretch (see
//!   [`set_shape_slides`] and `soundcraft_mix::slides`); the slide wins over the instrument's
//!   glide. A built-in instrument follows ±12 semitones; a plug-in or a track sent to MIDI out
//!   follows its bend range (a bound control in the track's inspector, see [`Tangents::bend_line`]).
//!   Where the curve goes past the range the bend is held there, and that part of the stretch
//!   is marked (in the error colour).
//! - **Bend is per track**: where a slide's stretch meets another note sounding on the track,
//!   its stretch and handle are drawn in a warning tone, and the handle's tip says both notes
//!   bend. Nothing is blocked.

use super::Tangents;
use super::canvas_edit::EditDrag;
use crate::model::note_grips;
use crate::model::note_grips::slide::{self, SlideMark, SlideSide};
use crate::model::render::ScaleMap;
use crate::model::settings::{self, Global, Tracks};
use crate::model::shape_xf;
use crate::model::shapes::{Pt, Shape};
use crate::model::transform::Mods;
use crate::studio::{Res, SYNTH, Studio};
use iced::Point;
use soundcraft_dsp::plugins::{mid::MID_ID, noise::NOISE_ID, piano::PIANO_ID, plate::PLATE_ID, pop::POP_ID, workshop::WORKSHOP_ID};
use soundcraft_engine::model::TrackId;

/// Whether `plugin` is a built-in instrument that takes slides itself (see `Plugin::slide`).
pub fn takes_slides(plugin: Option<&str>) -> bool {
    plugin.is_some_and(|p| [SYNTH, MID_ID, PIANO_ID, NOISE_ID, PLATE_ID, POP_ID, WORKSHOP_ID].contains(&p))
}

/// Whether shape `s` has a slide on a note.
pub fn has_slides(s: &Shape) -> bool {
    s.anchors.iter().any(|a| a.note.is_some_and(|m| m.slide_in.is_some() || m.slide_out.is_some()))
}

/// Track `t`'s instrument plugin, and whether it is sent to MIDI out.
fn track_kind(studio: &Studio, tracks: &Tracks, t: TrackId) -> (Option<String>, bool) {
    let plugin = studio.engine.session().track(t).and_then(|x| x.instrument.as_ref()).map(|i| i.plugin.clone());
    let out = settings::of(tracks, t.0).midi.as_ref().is_some_and(|m| m.out);
    (plugin, out)
}

/// Whether track `t`'s slides go out as a pitch bend in its bend range: a plug-in plays it, or
/// it is sent to MIDI out.
pub fn range_applies(studio: &Studio, tracks: &Tracks, t: TrackId) -> bool {
    let (plugin, out) = track_kind(studio, tracks, t);
    out || (plugin.is_some() && !takes_slides(plugin.as_deref()))
}

/// How far (semitones) track `t`'s slides reach: ±12 on a built-in instrument, the bend range
/// as set where it goes out as a pitch bend (the smaller of the two where both hear it).
pub fn range_of(studio: &Studio, tracks: &Tracks, t: TrackId) -> f64 {
    let (plugin, out) = track_kind(studio, tracks, t);
    let own = f64::from(soundcraft_dsp::SLIDE_SEMIS);
    match (takes_slides(plugin.as_deref()), out) {
        (true, false) => own,
        (true, true) => own.min(studio.bend_range(t)),
        (false, _) => studio.bend_range(t),
    }
}

/// The scale and grid instrument `i`'s shapes render in.
fn scale_steps(studio: &Studio, tracks: &Tracks, g: crate::model::grid::Grid, t: TrackId) -> (ScaleMap, crate::model::grid::Steps) {
    let (root, mode) = studio.key();
    let e = settings::of(tracks, t.0).effective(&Global { root, mode, grid: g, swing: 0.0 });
    (ScaleMap::new(e.root, &e.mode), e.grid.steps_in(studio.ticks_per_bar()))
}

/// The slides' bends into the engine, within gesture `key`: each instrument's clip gets the
/// slide events of its curves' notes (see `model::note_grips::slide`), and of the curves sent to
/// it (see `sends`; piano roll instruments too, drums have no pitch to bend). A track with no
/// slide and none in its clip is not touched (an old project renders as it did).
pub fn set_shape_slides(
    studio: &mut Studio,
    key: &str,
    (shapes, sends): (&[Shape], &super::sends::Sends),
    g: crate::model::grid::Grid,
    tracks: &Tracks,
    auto: &shape_xf::Automation,
) -> Res<()> {
    let insts = studio.instruments();
    let follows: Vec<bool> = insts.iter().map(|x| super::pattern::follows_shapes(tracks, x.track)).collect();
    let slid = |s: &&Shape| {
        !follows.get(s.inst).copied().unwrap_or(true) && note_grips::takes(s) && !s.ink.as_ref().is_some_and(|i| i.shows()) && has_slides(s)
    };
    let canvas = insts.iter().enumerate().map(|(i, x)| (Some(i), *x));
    let on: Vec<_> = canvas.chain(studio.roll_tracks().into_iter().map(|x| (None, x))).collect();
    for (i, inst) in on {
        let own = shapes.iter().filter(|s| Some(s.inst) == i);
        let mine: Vec<&Shape> = own.chain(sends.to(inst.track)).filter(slid).collect();
        if mine.is_empty() && !studio.has_slides(inst.clip) {
            continue;
        }
        // The curve as it is (to four octaves): the instrument, or the host in the track's
        // bend range, holds it at its own edge (so a change of range needs no new events).
        let range = f64::from(soundcraft_mix::SLIDE_MAX_CENTS) / 100.0;
        let mut per = Vec::new();
        for s in mine {
            // (In its own instrument's scale and grid, as its notes are.)
            let Some(home) = insts.get(s.inst) else { continue };
            let (scale, steps) = scale_steps(studio, tracks, g, home.track);
            let k = shape_xf::per_semitone(scale.len());
            let p = crate::model::physics::played(&shape_xf::applied_moving(s, auto.get(&s.id), k)).into_owned();
            for n in note_grips::grips(&p, &scale, steps, studio.total_ticks()).iter().filter(|n| n.slide != [0.0; 2]) {
                per.push(slide::bends(&p, n, &scale, range).events);
            }
        }
        studio.set_slides(key, inst.clip, &slide::merged(per))?;
    }
    Ok(())
}

impl Tangents {
    /// Whether track `t`'s bend range applies (see [`range_applies`]): a canvas instrument
    /// played by a plug-in or sent to MIDI out.
    pub(super) fn bend_range_applies(&self, t: u64) -> bool {
        let t = TrackId(t);
        self.studio.instruments().iter().any(|i| i.track == t) && range_applies(&self.studio, &self.projects.meta.tracks, t)
    }

    /// One step of the drag of note handle `index`'s slide handle on `side`: the stretch as
    /// far as the pointer is along the curve (shift or snap off: off the grid).
    pub(super) fn slide_dragged(&self, d: &EditDrag, index: usize, side: SlideSide, at: Point, mods: Mods) -> Vec<(usize, Shape)> {
        let Some((i, s)) = d.orig.first() else { return Vec::new() };
        let notes = self.notes_of(s);
        let Some(n) = notes.get(index) else { return d.orig.clone() };
        let t = self.canvas_view().to_pt(at.x, at.y).t;
        let free = mods.shift || !self.view.snap;
        let len = slide::dragged_len(n, side, t, self.shape_steps(s).beats(), free);
        let was = slide::slides_at(s, n.from)[side.index()];
        if (len - was).abs() < 1e-9 {
            return d.orig.clone();
        }
        vec![(*i, slide::with_slide(s, n.from, side, len))]
    }

    /// The slides of the note handles shown, as the canvas draws them (see [`SlideMark`]).
    pub(super) fn slide_marks(&self) -> Vec<SlideMark> {
        let Some(shown) = self.note_handles(false) else { return Vec::new() };
        if !shown.iter().any(|(_, _, h)| h.slide != [0.0; 2]) {
            return Vec::new();
        }
        // Worked out once for the handles, the session (its notes, the track's instrument and
        // range) and the tracks' settings (MIDI out).
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.canvas.grips.borrow().as_ref().map(|g| g.0).hash(&mut h);
            (std::sync::Arc::as_ptr(&self.studio.engine.session_arc()) as usize).hash(&mut h);
            for x in self.studio.instruments() {
                (x.track.0, settings::of(&self.projects.meta.tracks, x.track.0).midi.as_ref().is_some_and(|m| m.out)).hash(&mut h);
            }
            h.finish()
        };
        if let Some((k, marks)) = &*self.canvas.slide_marks.borrow()
            && *k == key
        {
            return marks.clone();
        }
        let marks = self.work_slide_marks(&shown);
        *self.canvas.slide_marks.borrow_mut() = Some((key, marks.clone()));
        marks
    }

    fn work_slide_marks(&self, shown: &super::note_handles::Shown) -> Vec<SlideMark> {
        let mut out = Vec::new();
        for (k, (i, index, h)) in shown.iter().enumerate() {
            if h.slide == [0.0; 2] {
                continue;
            }
            let Some((s, notes)) = self.note_grips_of(*i) else { continue };
            let Some(n) = notes.get(*index) else { continue };
            let Some(x) = self.studio.instruments().get(s.inst).copied() else { continue };
            let tracks = &self.projects.meta.tracks;
            let scale = self.inst_scale(s.inst);
            let b = slide::bends(&s, n, &scale, range_of(&self.studio, tracks, x.track));
            // The track's other notes (one of its own copies left out).
            let mut others = self.studio.note_spans(x.clip);
            if let Some(p) = others.iter().position(|o| *o == (n.key.start, n.key.end())) {
                others.remove(p);
            }
            let warn = slide::overlaps(n, &others);
            for side in [SlideSide::In, SlideSide::Out] {
                let Some((a, c)) = slide::stretch(n, side) else { continue };
                let clamped = b
                    .clamped
                    .iter()
                    .filter(|(p, q)| *p < c + 1e-9 && *q > a - 1e-9)
                    .map(|(p, q)| slide::stretch_points(&s, (p.max(a), q.min(c)), n.turn))
                    .collect();
                out.push(SlideMark {
                    handle: k,
                    side: side.index(),
                    pts: slide::stretch_points(&s, (a, c), n.turn),
                    clamped,
                    warn: warn[side.index()],
                });
            }
        }
        out
    }

    /// The line under the instrument switch with the track's bend range (a bound slider): of
    /// no height where it does not apply (a built-in instrument not sent to MIDI out).
    pub(super) fn bend_line(&self, t: TrackId) -> iced::Element<'_, super::Message> {
        use crate::model::matrix::{Target, What};
        let tip = "how far a slide's pitch bend reaches on this plug-in or midi device: set it to the instrument's own bend range";
        let slider = match self.binding(vec![vec![Target { track: t.0, what: What::BendRange }]], "bend range", Some(tip)) {
            Some(b) => {
                let look = super::bind::SliderLook { label_w: 72.0, lead: 0.0, value_w: 44.0, height: 22.0, gap: 6.0, cut: false, stacked: false };
                self.bound_hslider(&b, None, look)
            }
            None => iced::widget::Space::new().into(),
        };
        let h = if self.bend_range_applies(t.0) { iced::Length::Shrink } else { iced::Length::Fixed(0.0) };
        iced::widget::container(slider).padding(iced::Padding { left: 6.0, ..iced::Padding::ZERO }).height(h).clip(true).into()
    }
}

/// Screenshots (see `look_step`): `slides:rest` (a curve, selected: its slide handles at
/// rest), `slides:marked` (two notes with slides), `slides:overlap` (a slide over another
/// curve's note on the same track), `slides:clamp` (a plug-in track: the bend range at ±2, a
/// slide past it), `slides:range` (that track's inspector with its bend range).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    use crate::model::shapes::smooth;
    let what = name.strip_prefix("slides:")?;
    let curve = || {
        Shape::new(0, smooth(&[Pt::new(0.25, 1.0), Pt::new(1.5, 6.0), Pt::new(3.0, 2.0), Pt::new(4.75, 8.0), Pt::new(6.5, 3.0), Pt::new(7.75, 5.0)]))
    };
    let put = |app: &mut Tangents, shapes: Vec<Shape>| {
        app.set_editor(crate::state::Editor::Canvas);
        app.set_canvas_tool(crate::state::CanvasTool::Select);
        if app.studio.bars() != 2 {
            let r = app.studio.action("bars", |s, k| s.set_bars(k, 2));
            app.report(r);
            app.sync();
        }
        app.edit_shapes("look", shapes);
        app.view.shape_sel = vec![0];
        app.view.point_sel.clear();
    };
    let slid = |app: &Tangents, s: &Shape, marks: &[(usize, SlideSide, f64)]| {
        let notes = app.notes_of(s);
        let mut out = s.clone();
        for (k, side, len) in marks {
            if let Some(n) = notes.get(*k) {
                out = slide::with_slide(&out, n.from, *side, *len);
            }
        }
        out
    };
    match what {
        "rest" => put(app, vec![curve()]),
        "marked" => {
            put(app, vec![curve()]);
            let s = slid(app, &curve(), &[(3, SlideSide::In, 0.75), (7, SlideSide::Out, 1.0)]);
            put(app, vec![s]);
        }
        "overlap" => {
            put(app, vec![curve()]);
            let s = slid(app, &curve(), &[(5, SlideSide::Out, 1.0)]);
            let other = Shape::new(
                0,
                vec![crate::model::shapes::Anchor::corner(Pt::new(1.5, -2.0)), crate::model::shapes::Anchor::corner(Pt::new(4.0, -2.0))],
            );
            put(app, vec![s, other]);
        }
        "clamp" | "range" => {
            // The first instrument on a plug-in (the built-in sampler: it ignores the bend, but
            // the range applies), its range at ±2, a long slide past it.
            put(app, vec![curve()]);
            let Some(t) = app.studio.instruments().first().map(|x| x.track) else { return Some(false) };
            let r = app.inst_switch_to(t, "sampler");
            app.report(r);
            let s = slid(app, &curve(), &[(3, SlideSide::In, 1.0), (8, SlideSide::Out, 1.5)]);
            put(app, vec![s]);
            if what == "range" {
                app.view.tab = crate::model::mix::Channel::Inst(0);
            }
        }
        _ => return Some(false),
    }
    Some(true)
}

#[cfg(test)]
mod tests;
