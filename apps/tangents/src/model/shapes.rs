//! Canvas shapes: open vector strokes drawn on the canvas, stored in musical space so they survive
//! zoom, key and grid changes.
//!
//! A point is `(t, d)`: `t` in beats (quarter notes) from the arrangement's start, `d` a scale
//! degree as a real number (0 = the root in octave 3, 1 = the next note of the scale up, -1 the
//! one below; see [`crate::model::render::ScaleMap`]). Whole numbers are the canvas' pitch lines.
//!
//! A shape is a path of anchors. Each anchor may carry an incoming and an outgoing handle (offsets
//! from the anchor, in the same units); the segment between two anchors is a cubic bezier through
//! the first anchor's outgoing handle and the second's incoming one, a straight line when both are
//! missing. Brush strokes are simplified (Ramer–Douglas–Peucker) and smoothed into such anchors;
//! line and curve tools make them directly; the select tool edits anchors and handles.
//!
//! Everything here is pure: flattening into polylines, hit testing (paths, anchors, handles, a
//! marquee), moving, simplifying, splitting a segment exactly, smooth/corner anchors, reversing.
//! Affine transforms (scale, rotate, skew, mirror) are in [`crate::model::transform`].

use crate::model::envelope::Envelope;
use crate::model::wave::Wave;
use serde::{Deserialize, Serialize};

/// A point in canvas space: beats and scale degrees.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Pt {
    pub t: f64,
    pub d: f64,
}

impl Pt {
    pub fn new(t: f64, d: f64) -> Pt {
        Pt { t, d }
    }

    pub fn add(self, o: Pt) -> Pt {
        Pt::new(self.t + o.t, self.d + o.d)
    }

    pub fn sub(self, o: Pt) -> Pt {
        Pt::new(self.t - o.t, self.d - o.d)
    }

    pub fn neg(self) -> Pt {
        Pt::new(-self.t, -self.d)
    }

    pub fn scale(self, k: f64) -> Pt {
        Pt::new(self.t * k, self.d * k)
    }

    pub fn len(self) -> f64 {
        self.t.hypot(self.d)
    }

    pub fn lerp(self, o: Pt, u: f64) -> Pt {
        Pt::new(self.t + (o.t - self.t) * u, self.d + (o.d - self.d) * u)
    }
}

/// One anchor of a path and its optional handles (offsets from `at`).
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Anchor {
    pub at: Pt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_in: Option<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_out: Option<Pt>,
    /// The note that starts here, if it was given something of its own with its note handle
    /// (see `model::note_grips`): a note begun here by hand, its manual timing offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<NoteMark>,
}

/// What a note of a curve keeps of its own, on the anchor where it starts (see
/// `model::note_grips`).
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct NoteMark {
    /// A note starts here even where the curve would hold the one before on (inserted by hand):
    /// on a grid line a fresh note on the same pitch, between grid lines one off the grid.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start: bool,
    /// Its manual timing offset (ms; see `Shape::nudge_ms`, which it overrides for this note).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_ms: Option<f32>,
    /// Its length (beats), set by its handle's end for this note alone or off the grid: it
    /// sounds this long whatever the curve holds it for (shorter: a rest after it; longer: over
    /// the notes after it). None: as long as the curve holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len: Option<f64>,
    /// Its accidental: semitones above (below: negative) the scale pitch the curve gives it
    /// (see `model::note_grips::accidental`). The curve is not bent: the note sounds and shows
    /// that much off its line. None: on its line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accidental: Option<i8>,
    /// Its slides (beats; see `model::note_grips::slide`): a stretch of the curve before its
    /// start that it slides in along, and one from its start that it slides out along (its
    /// pitch follows the curve there). None: no slide that side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_in: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_out: Option<f64>,
    /// Removed by hand (a double-click on its handle, see `model::note_grips`): it does not
    /// sound, its time is silence until the next note. What else it keeps (accidental, timing,
    /// slides, length) stays, without effect, for when it is brought back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

impl NoteMark {
    /// Nothing kept: the mark goes.
    pub fn is_empty(&self) -> bool {
        !self.start && self.nudge_ms.is_none() && self.len.is_none() && self.accidental.is_none() && self.slide_in.is_none() && self.slide_out.is_none() && !self.removed
    }
}

impl Anchor {
    pub fn corner(at: Pt) -> Anchor {
        Anchor { at, h_in: None, h_out: None, note: None }
    }

    /// Whether the anchor carries a handle (a smooth or bent anchor); a corner has none.
    pub fn has_handles(&self) -> bool {
        self.h_in.is_some() || self.h_out.is_some()
    }
}

/// One of an anchor's two handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    In,
    Out,
}

/// Where a point lies on a path: segment `seg` (from anchor `seg` to `seg + 1`) at curve
/// parameter `u` (0 to 1), `dist` screen units from the point asked about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnPath {
    pub seg: usize,
    pub u: f64,
    pub dist: f32,
}

/// An open stroke in one instrument's colour. Two shapes are equal when they are drawn and play
/// the same: the id (which shape it is, not what it is) does not count.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shape {
    /// The instrument (its place in the instrument list, see `Studio::instruments`).
    pub inst: usize,
    pub anchors: Vec<Anchor>,
    /// A wave's generator, when the wave tool drew it (see `model::wave`): it makes `anchors`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave: Option<Wave>,
    /// A distortion (see `model::envelope`): `anchors` are the drawing mapped through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Envelope>,
    /// How loud its notes are (none: the default velocity; see `app::canvas::set_shape_velocities`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<u8>,
    /// Smoothed or simplified, and the drawing that was (see `model::tidy`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tidy: Option<Box<crate::model::tidy::Tidy>>,
    /// A brush stroke's thickness and how much of it shows and plays (see `model::ink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Box<crate::model::ink::Ink>>,
    /// Its manual timing offset (ms; see `soundcraft_mix::timing`): every note it renders sounds
    /// that much early or late, whatever the shuffle (none: automatic).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_ms: Option<f32>,
    /// Its physics tangents (see `model::physics`): balls following it, each playing its notes
    /// or moving parameters through the matrix.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tangents: Vec<crate::model::physics::Tangent>,
    /// A block chord (see `model::block`): `anchors` are its outline, its notes its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<Box<crate::model::block::Block>>,
    /// A modulation curve: it plays no notes, it is a source for the matrix (see
    /// `model::matrix`), drawn dotted in the curve colour.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mod_curve: bool,
    /// The groups it is in, outermost first (see `model::group`): an editing unit only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group: Vec<u64>,
    /// Its stable id (see [`assign_ids`]): kept through edits, moves to another instrument,
    /// making it a curve and grouping; a copy gets its own. 0: not given one yet (a shape just
    /// made, or one from a file saved before shapes had ids).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: u64,
    /// Its linked copies: they all have this number (see `model::link`). 0: none. Which shapes it
    /// goes with, not what it is: like the id, it does not count when shapes are compared.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub link: u64,
    /// Its offset and scale (see `model::shape_xf`): applied on top of the geometry above when
    /// it is drawn and rendered, never baked into it.
    #[serde(default, skip_serializing_if = "crate::model::shape_xf::Xf::is_default")]
    pub xf: crate::model::shape_xf::Xf,
    /// Forced into steps, and the shape it was (see `model::fit_curve`): steps off brings it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stairs: Option<Box<crate::model::fit_curve::Stairs>>,
    /// It goes round the arrangement's end (see `model::wrap`): what of it lies past the end
    /// plays, and shows, from the start on (and what lies before the start, at the end).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
    /// Drawn with "note per grid step" (see `model::draw_aids`): every grid step it covers is a
    /// note of its own, a held pitch repeated (see `model::render`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_step: bool,
    /// The grid it was drawn on when its tool had one of its own (a grid label; see
    /// `model::draw_aids`): its notes take that step. None: the grid of its track, as always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<String>,
    /// Its notes on a euclidean pattern over each bar (see `model::pulse`). None: as `per_step`
    /// and `grid` have them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub euclid: Option<crate::model::pulse::Euclid>,
    /// Its pulse is unlocked (see `model::pulse`): its notes are the ones begun by hand
    /// (`NoteMark::start`), each where its anchor is, on no grid; the pulse above is kept for
    /// when it is locked again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// Its notes do not play on its own instrument (where they are sent they do, see
    /// `app::sends`; it stays a source for the matrix).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
}

impl PartialEq for Shape {
    fn eq(&self, o: &Shape) -> bool {
        self.inst == o.inst
            && self.anchors == o.anchors
            && self.wave == o.wave
            && self.env == o.env
            && self.velocity == o.velocity
            && self.tidy == o.tidy
            && self.ink == o.ink
            && self.nudge_ms == o.nudge_ms
            && self.tangents == o.tangents
            && self.block == o.block
            && self.mod_curve == o.mod_curve
            && self.group == o.group
            && self.xf == o.xf
            && self.stairs == o.stairs
            && self.wrap == o.wrap
            && self.per_step == o.per_step
            && self.grid == o.grid
            && self.euclid == o.euclid
            && self.free == o.free
            && self.silent == o.silent
    }
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// Before [`assign_ids`] on an edit's result: a shape there without an id that is drawn just as
/// one of `old` was, whose id is not taken in `new`, is that shape (made again rather than
/// cloned): it takes its id.
pub fn adopt_ids(old: &[Shape], new: &mut [Shape]) {
    if !new.iter().any(|s| s.id == 0) {
        return;
    }
    let mut taken: std::collections::HashSet<u64> = new.iter().map(|s| s.id).filter(|id| *id != 0).collect();
    for s in new.iter_mut().filter(|s| s.id == 0) {
        if let Some(o) = old.iter().find(|o| o.id != 0 && !taken.contains(&o.id) && **o == *s) {
            s.id = o.id;
            taken.insert(o.id);
        }
    }
}

/// Gives every shape without an id, and every copy (a second shape with an id already seen,
/// earlier in the list), a fresh one: one past the highest there. Deterministic: an old file's
/// shapes get 1, 2, 3 … in their order, once (then they are saved with them).
pub fn assign_ids(shapes: &mut [Shape]) {
    assign_ids_past(shapes, 0);
}

/// [`assign_ids`], the fresh ones past `taken` too (ids still spoken for: the clipboard's).
pub fn assign_ids_past(shapes: &mut [Shape], taken: u64) {
    let mut next = shapes.iter().map(|s| s.id).max().unwrap_or(0).max(taken) + 1;
    let mut seen = std::collections::HashSet::with_capacity(shapes.len());
    for s in shapes.iter_mut() {
        if s.id == 0 || !seen.insert(s.id) {
            s.id = next;
            seen.insert(next);
            next += 1;
        }
    }
}

/// The shapes after "+" on the bars, which copies the last bar (`from` to `from + bar`, in
/// beats): each shape that starts in it is copied a bar later, whole. Shapes that start earlier
/// and reach into it are left as they are: copying only their part in the bar would cut them
/// into new shapes. The copies are linked to what they copy (see `model::link`).
pub fn with_last_bar_copied(shapes: &[Shape], end: f64, bar: f64) -> Vec<Shape> {
    let from = end - bar;
    let mut out = shapes.to_vec();
    for (i, s) in shapes.iter().enumerate() {
        if let Some((t0, ..)) = s.bounds()
            && t0 >= from - 1e-9
            && t0 < end - 1e-9
        {
            out.push(s.shifted(bar, 0.0));
            let copy = out.len() - 1;
            crate::model::link::join(&mut out, i, copy);
        }
    }
    out
}

/// Points per bezier segment when flattening (straight segments need only their ends).
pub const CURVE_STEPS: usize = 24;

fn cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt, u: f64) -> Pt {
    let a = p0.lerp(p1, u);
    let b = p1.lerp(p2, u);
    let c = p2.lerp(p3, u);
    a.lerp(b, u).lerp(b.lerp(c, u), u)
}

impl Shape {
    /// A plain shape through `anchors`.
    pub fn new(inst: usize, anchors: Vec<Anchor>) -> Shape {
        Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), inst, anchors, wave: None, env: None, velocity: None, tidy: None, ink: None, id: 0, link: 0, xf: Default::default(), stairs: None, wrap: false, per_step: false, grid: None, euclid: None, free: false, silent: false }
    }

    /// A plain shape through `anchors` on this one's instrument, with its pulse (see
    /// `model::pulse`) and its notes on or off as this one's.
    pub fn pulsed(&self, anchors: Vec<Anchor>) -> Shape {
        let s = Shape::new(self.inst, anchors);
        Shape { per_step: self.per_step, grid: self.grid.clone(), euclid: self.euclid, free: self.free, silent: self.silent, ..s }
    }

    /// A block chord shape (see `model::block`).
    pub fn of_block(inst: usize, b: crate::model::block::Block) -> Shape {
        Shape { anchors: b.outline(), block: Some(Box::new(b)), ..Shape::new(inst, Vec::new()) }
    }

    /// The same shape with block `b` (its outline made again).
    pub fn with_block(&self, b: crate::model::block::Block) -> Shape {
        Shape { anchors: b.outline(), block: Some(Box::new(b)), ..self.clone() }
    }

    /// The same shape on another layer: an instrument's notes, or a modulation curve.
    pub fn on_layer(&self, inst: usize, curve: bool) -> Shape {
        Shape { inst, mod_curve: curve, ..self.clone() }
    }

    /// A wave shape: its points made by `w`.
    pub fn of_wave(inst: usize, w: Wave) -> Shape {
        Shape { anchors: w.anchors(), wave: Some(w), ..Shape::new(inst, Vec::new()) }
    }

    /// The same shape as a plain one: its points as they are, the generator and the envelope
    /// gone (what editing its points by hand makes of a wave or a distorted shape).
    pub fn plain(&self) -> Shape {
        Shape {
            velocity: self.velocity,
            ink: self.ink.clone(),
            tangents: self.tangents.clone(),
            nudge_ms: self.nudge_ms,
            mod_curve: self.mod_curve, group: self.group.clone(),
            id: self.id,
            link: self.link,
            xf: self.xf,
            wrap: self.wrap,
            ..self.pulsed(self.anchors.clone())
        }
    }

    /// Whether its points are made (by a wave's generator or an envelope), so they are not
    /// edited by hand.
    pub fn is_made(&self) -> bool {
        self.wave.is_some() || self.env.is_some() || self.block.is_some()
    }

    /// The drawing before any distortion: a wave's generator's points, else its own anchors.
    pub fn drawing(&self) -> Vec<Anchor> {
        if let Some(b) = &self.block {
            return b.outline();
        }
        match (&self.wave, &self.env) {
            (Some(w), _) => w.anchors(),
            (None, Some(e)) => e.base.clone(),
            (None, None) => self.anchors.clone(),
        }
    }

    /// The undistorted box of the drawing: t0, t1, d0, d1.
    fn drawing_box(&self) -> Option<[f64; 4]> {
        if let Some(w) = &self.wave {
            return Some([w.t0, w.t1, w.mid - w.amp.abs(), w.mid + w.amp.abs()]);
        }
        Shape::new(self.inst, self.drawing()).bounds().map(|(t0, t1, d0, d1)| [t0, t1, d0, d1])
    }

    /// Makes its points again from its generator and envelope.
    pub fn refill(&mut self) {
        if let Some(b) = &self.block {
            self.anchors = b.outline();
            return;
        }
        // What its notes were given of their own (an unlocked wave's notes begun by hand, see
        // `model::pulse`) stays at its time on the points made anew.
        let made = match &self.env {
            Some(e) => {
                let pts = Shape::new(self.inst, self.drawing()).flatten();
                e.map_polyline(&pts)
            }
            None => match &self.wave {
                Some(w) => w.anchors(),
                None => return,
            },
        };
        self.anchors = crate::model::note_grips::carry_marks(&self.anchors, made);
    }

    /// The same shape with its wave's generator `w` (inside its envelope, if it has one).
    pub fn with_wave(&self, w: Wave) -> Shape {
        let mut s = Shape { wave: Some(w), ..self.clone() };
        s.refill();
        s
    }

    /// Its envelope, a new one (undistorted) if it has none.
    pub fn envelope(&self) -> Option<Envelope> {
        // A block leans and stretches as a block; it is not distorted.
        if self.block.is_some() {
            return None;
        }
        if let Some(e) = &self.env {
            return Some(e.clone());
        }
        let base = if self.wave.is_some() { Vec::new() } else { self.anchors.clone() };
        self.drawing_box().map(|b| Envelope::new(b, base))
    }

    /// The same shape distorted into `quad` (corners of its box: bottom left, bottom right, top
    /// right, top left); None when the quad would fold time back. Back to the box: no envelope.
    pub fn distorted(&self, quad: [Pt; 4]) -> Option<Shape> {
        let mut e = self.envelope()?;
        let width = e.src[1] - e.src[0];
        if !Envelope::keeps_time(&quad, width) {
            return None;
        }
        e.quad = quad;
        let mut s = self.clone();
        if e.is_identity() {
            return Some(s.reset());
        }
        s.env = Some(e);
        s.refill();
        Some(s)
    }

    /// Without its distortion: a wave as its generator makes it, a hand-drawn shape as drawn.
    pub fn reset(&self) -> Shape {
        let mut s = Shape { anchors: self.drawing(), env: None, ..self.clone() };
        s.refill();
        s
    }

    /// The envelope's corners (bottom left, bottom right, top right, top left), if distorted.
    pub fn quad(&self) -> Option<[Pt; 4]> {
        self.env.as_ref().map(|e| e.quad)
    }

    /// Maps a point of the drawing to where it shows (through the envelope, if any).
    pub fn shown(&self, p: Pt) -> Pt {
        self.env.as_ref().map_or(p, |e| e.map(p))
    }

    /// The path as a polyline in canvas space, in drawing order.
    pub fn flatten(&self) -> Vec<Pt> {
        let mut out = Vec::new();
        let Some(first) = self.anchors.first() else { return out };
        out.push(first.at);
        for w in self.anchors.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a.h_out.is_none() && b.h_in.is_none() {
                out.push(b.at);
                continue;
            }
            let c1 = a.at.add(a.h_out.unwrap_or_default());
            let c2 = b.at.add(b.h_in.unwrap_or_default());
            for i in 1..=CURVE_STEPS {
                out.push(cubic(a.at, c1, c2, b.at, i as f64 / CURVE_STEPS as f64));
            }
        }
        out
    }

    /// The four control points of segment `seg` (a straight segment's handles sit on its ends).
    fn controls(&self, seg: usize) -> Option<[Pt; 4]> {
        let (a, b) = (self.anchors.get(seg)?, self.anchors.get(seg + 1)?);
        Some([a.at, a.at.add(a.h_out.unwrap_or_default()), b.at.add(b.h_in.unwrap_or_default()), b.at])
    }

    pub(crate) fn is_straight(&self, seg: usize) -> bool {
        self.anchors.get(seg).is_some_and(|a| a.h_out.is_none()) && self.anchors.get(seg + 1).is_some_and(|b| b.h_in.is_none())
    }

    /// The point at parameter `u` of segment `seg`.
    pub fn point_at(&self, seg: usize, u: f64) -> Option<Pt> {
        let [p0, p1, p2, p3] = self.controls(seg)?;
        Some(cubic(p0, p1, p2, p3, u))
    }

    /// The same path with an anchor inserted at parameter `u` of segment `seg` (de Casteljau):
    /// the curve does not change. A straight segment stays two straight ones.
    pub fn split(&self, seg: usize, u: f64) -> Shape {
        let Some([p0, p1, p2, p3]) = self.controls(seg) else { return self.clone() };
        let mut anchors = self.anchors.clone();
        if self.is_straight(seg) {
            anchors.insert(seg + 1, Anchor::corner(p0.lerp(p3, u)));
            return Shape { ink: self.ink.clone(), mod_curve: self.mod_curve, group: self.group.clone(), id: self.id, link: self.link, xf: self.xf, wrap: self.wrap, ..self.pulsed(anchors) };
        }
        let (a, b, c) = (p0.lerp(p1, u), p1.lerp(p2, u), p2.lerp(p3, u));
        let (ab, bc) = (a.lerp(b, u), b.lerp(c, u));
        let m = ab.lerp(bc, u);
        anchors[seg].h_out = Some(a.sub(p0));
        anchors[seg + 1].h_in = Some(c.sub(p3));
        anchors.insert(seg + 1, Anchor { at: m, h_in: Some(ab.sub(m)), h_out: Some(bc.sub(m)), note: None });
        // The same curve: its ink stays (the path's length shares do not change).
        Shape { ink: self.ink.clone(), mod_curve: self.mod_curve, group: self.group.clone(), id: self.id, link: self.link, xf: self.xf, wrap: self.wrap, ..self.pulsed(anchors) }
    }

    /// The same path drawn the other way round (anchors reversed, in and out handles swapped;
    /// its ink's profile reversed too).
    pub fn reversed(&self) -> Shape {
        // A block is the same block either way round.
        if self.block.is_some() {
            return self.clone();
        }
        let anchors = self.anchors.iter().rev().map(|a| Anchor { at: a.at, h_in: a.h_out, h_out: a.h_in, note: a.note }).collect();
        Shape { ink: self.ink.as_ref().map(|i| Box::new(i.reversed())), mod_curve: self.mod_curve, group: self.group.clone(), nudge_ms: self.nudge_ms, id: self.id, link: self.link, xf: self.xf, wrap: self.wrap, ..self.pulsed(anchors) }
    }

    /// Anchor `i` toggled between a corner (no handles) and a smooth anchor (handles along the
    /// line between its neighbours, a third of the way to each; an end gets one handle).
    pub fn toggled_smooth(&self, i: usize) -> Shape {
        let mut s = self.plain();
        let Some(a) = s.anchors.get(i).copied() else { return s };
        if a.has_handles() {
            s.anchors[i] = Anchor::corner(a.at);
            return s;
        }
        let prev = i.checked_sub(1).and_then(|j| self.anchors.get(j)).map(|p| p.at);
        let next = self.anchors.get(i + 1).map(|n| n.at);
        let dir = match (prev, next) {
            (Some(p), Some(n)) => n.sub(p).scale(0.5),
            (None, Some(n)) => n.sub(a.at),
            (Some(p), None) => a.at.sub(p),
            (None, None) => return s,
        };
        let reach = |o: Option<Pt>| o.map(|o| o.sub(a.at).len() / 3.0);
        let unit = dir.scale(1.0 / dir.len().max(1e-12));
        s.anchors[i].h_in = reach(prev).map(|r| unit.scale(-r));
        s.anchors[i].h_out = reach(next).map(|r| unit.scale(r));
        s
    }

    /// The shape without anchor `i`, or none when fewer than two anchors would be left.
    pub fn without_anchor(&self, i: usize) -> Option<Shape> {
        if self.anchors.len() <= 2 || i >= self.anchors.len() {
            return None;
        }
        let mut s = self.plain();
        s.anchors.remove(i);
        Some(s)
    }

    /// Moved by `dt` beats and `dd` degrees (handles are relative and stay).
    pub fn shifted(&self, dt: f64, dd: f64) -> Shape {
        // The shape steps off brings back moves too (see `model::fit_curve::Stairs`).
        if let Some(was) = self.stairs.as_ref().and_then(|s| s.was.as_ref()) {
            let was = Some(was.shifted(dt, dd));
            let moved = Shape { stairs: None, ..self.clone() }.shifted(dt, dd);
            return Shape { stairs: Some(Box::new(crate::model::fit_curve::Stairs { was })), ..moved };
        }
        if let Some(b) = &self.block {
            return self.with_block(b.shifted(dt, dd));
        }
        let anchors = self.anchors.iter().map(|a| Anchor { at: Pt::new(a.at.t + dt, a.at.d + dd), ..*a }).collect();
        match &self.env {
            // A distorted shape: its envelope moves, the drawing in it stays.
            Some(e) => Shape { anchors, env: Some(e.moved(|p| Pt::new(p.t + dt, p.d + dd))), ..self.clone() },
            None => Shape {
                anchors,
                wave: self.wave.map(|w| w.shifted(dt, dd)),
                tidy: self.tidy.as_ref().map(|t| Box::new(t.moved(|p| Pt::new(p.t + dt, p.d + dd)))),
                ..self.clone()
            },
        }
    }

    /// The earliest time and the lowest and highest degree the path reaches.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let pts = self.flatten();
        let first = pts.first()?;
        Some(pts.iter().fold((first.t, first.t, first.d, first.d), |(t0, t1, d0, d1), p| (t0.min(p.t), t1.max(p.t), d0.min(p.d), d1.max(p.d))))
    }
}

/// Distance from `p` to the segment `a`–`b`, in screen units.
pub fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let u = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (a.0 + u * dx, a.1 + u * dy);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// Whether the shape passes within `tol` screen units of `p`; `to_screen` maps canvas space to
/// the screen.
pub fn hits(shape: &Shape, p: (f32, f32), tol: f32, to_screen: impl Fn(Pt) -> (f32, f32)) -> bool {
    let pts: Vec<(f32, f32)> = shape.flatten().into_iter().map(to_screen).collect();
    match pts.as_slice() {
        [] => false,
        [only] => dist_to_segment(p, *only, *only) <= tol,
        _ => pts.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= tol),
    }
}

/// The point of the path nearest to `p` (screen units).
pub fn nearest(shape: &Shape, p: (f32, f32), to_screen: impl Fn(Pt) -> (f32, f32)) -> Option<OnPath> {
    let mut best: Option<OnPath> = None;
    for seg in 0..shape.anchors.len().saturating_sub(1) {
        let steps = if shape.is_straight(seg) { 1 } else { CURVE_STEPS };
        let pts: Vec<(f32, f32)> = (0..=steps).filter_map(|k| shape.point_at(seg, k as f64 / steps as f64)).map(&to_screen).collect();
        for (k, w) in pts.windows(2).enumerate() {
            let dist = dist_to_segment(p, w[0], w[1]);
            if best.is_none_or(|b| dist < b.dist) {
                // Where along this piece, by projection; then in curve parameter terms.
                let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                let len2 = dx * dx + dy * dy;
                let f = if len2 > 0.0 { (((p.0 - w[0].0) * dx + (p.1 - w[0].1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let u = (k as f64 + f64::from(f)) / steps as f64;
                best = Some(OnPath { seg, u, dist });
            }
        }
    }
    best
}

fn near(a: (f32, f32), b: (f32, f32), tol: f32) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= tol
}

/// The anchor of `shape` within `tol` of `p` (the last one when several are).
pub fn hit_anchor(shape: &Shape, p: (f32, f32), tol: f32, to_screen: impl Fn(Pt) -> (f32, f32)) -> Option<usize> {
    shape.anchors.iter().rposition(|a| near(to_screen(a.at), p, tol))
}

/// The handle of anchor `i` within `tol` of `p`.
pub fn hit_handle(shape: &Shape, i: usize, p: (f32, f32), tol: f32, to_screen: impl Fn(Pt) -> (f32, f32)) -> Option<Side> {
    let a = shape.anchors.get(i)?;
    let at = |h: Option<Pt>| h.map(|h| to_screen(a.at.add(h)));
    [(Side::Out, at(a.h_out)), (Side::In, at(a.h_in))].into_iter().find(|(_, q)| q.is_some_and(|q| near(q, p, tol))).map(|(s, _)| s)
}

fn crosses(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> bool {
    let side = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 <= 0.0 && d3 * d4 <= 0.0
}

/// Whether the path touches the screen rectangle from `r0` to `r1` (corners in any order): a
/// marquee picks the shapes it touches.
pub fn meets_rect(shape: &Shape, r0: (f32, f32), r1: (f32, f32), to_screen: impl Fn(Pt) -> (f32, f32)) -> bool {
    let (x0, x1, y0, y1) = (r0.0.min(r1.0), r0.0.max(r1.0), r0.1.min(r1.1), r0.1.max(r1.1));
    let inside = |p: (f32, f32)| (x0..=x1).contains(&p.0) && (y0..=y1).contains(&p.1);
    let pts: Vec<(f32, f32)> = shape.flatten().into_iter().map(to_screen).collect();
    if pts.iter().any(|p| inside(*p)) {
        return true;
    }
    let edges = [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))];
    pts.windows(2).any(|w| edges.iter().any(|(c, d)| crosses(w[0], w[1], *c, *d)))
}

/// The topmost shape (last drawn) the point `p` is on, if any.
pub fn hit_test(shapes: &[Shape], p: (f32, f32), tol: f32, to_screen: impl Fn(Pt) -> (f32, f32) + Copy) -> Option<usize> {
    hit_test_where(shapes, p, tol, to_screen, |_| true)
}

/// [`hit_test`] among the shapes `usable` allows (locked and hidden ones are passed over).
pub fn hit_test_where(
    shapes: &[Shape],
    p: (f32, f32),
    tol: f32,
    to_screen: impl Fn(Pt) -> (f32, f32) + Copy,
    usable: impl Fn(&Shape) -> bool,
) -> Option<usize> {
    shapes.iter().enumerate().rev().find(|(_, s)| usable(s) && hits(s, p, tol, to_screen)).map(|(i, _)| i)
}

/// Ramer–Douglas–Peucker: the points of `pts` (screen units) that keep the polyline within `eps`
/// of the original; the ends always stay.
pub fn simplify(pts: &[(f32, f32)], eps: f32) -> Vec<(f32, f32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (mut far, mut at) = (0.0_f32, a);
        for i in a + 1..b {
            let d = dist_to_segment(pts[i], pts[a], pts[b]);
            if d > far {
                (far, at) = (d, i);
            }
        }
        if far > eps {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Anchors through `pts` (canvas space) with Catmull–Rom handles, so the path passes smoothly
/// through every point; the ends get no outer handle.
pub fn smooth(pts: &[Pt]) -> Vec<Anchor> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            if n < 3 || i == 0 || i == n - 1 {
                return Anchor::corner(pts[i]);
            }
            let (prev, next) = (pts[i - 1], pts[i + 1]);
            let tan = Pt::new((next.t - prev.t) / 6.0, (next.d - prev.d) / 6.0);
            Anchor { at: pts[i], h_in: Some(Pt::new(-tan.t, -tan.d)), h_out: Some(tan), note: None }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_last_bar_copied_takes_the_shapes_starting_in_it() {
        let line = |t0: f64, t1: f64| Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(t0, 1.0)), Anchor::corner(Pt::new(t1, 2.0))],
            ..Default::default()
        };
        // Two bars (8 beats): one shape in the first, one starting in the last, one crossing in.
        let shapes = vec![line(0.0, 2.0), line(4.0, 7.5), line(3.0, 5.0)];
        let out = super::with_last_bar_copied(&shapes, 8.0, 4.0);
        assert_eq!(out.len(), 4);
        assert_eq!(out[3], line(8.0, 11.5), "copied whole, a bar later");
        assert_eq!(&out[..3], &shapes[..], "the others stay");
    }

    use super::{Anchor, Pt, Shape, Side, hit_anchor, hit_handle, hit_test, meets_rect, nearest, simplify, smooth};

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: vec![Anchor::corner(Pt::new(a.0, a.1)), Anchor::corner(Pt::new(b.0, b.1))],
            ..Default::default()
        }
    }

    /// 100 px a beat, 10 px a degree (up is down on screen).
    fn screen(p: Pt) -> (f32, f32) {
        ((p.t * 100.0) as f32, (-p.d * 10.0) as f32)
    }

    #[test]
    fn straight_segments_flatten_to_their_ends_and_curves_pass_through_anchors() {
        assert_eq!(line((0.0, 0.0), (1.0, 2.0)).flatten(), vec![Pt::new(0.0, 0.0), Pt::new(1.0, 2.0)]);
        let pts = [Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.0, 0.0)];
        let s = Shape { nudge_ms: None, block: None, mod_curve: false, group: Vec::new(), tangents: Vec::new(), wave: None, env: None, velocity: None, tidy: None, ink: None, inst: 1, anchors: smooth(&pts), ..Default::default() };
        let flat = s.flatten();
        assert!(flat.len() > 10);
        assert!(flat.contains(&pts[1]) && flat.last() == Some(&pts[2]));
        assert!(s.anchors[1].h_out.is_some() && s.anchors[0].h_in.is_none());
    }

    #[test]
    fn hit_testing_finds_the_topmost_shape_near_its_path() {
        let shapes = [line((0.0, 0.0), (2.0, 0.0)), line((0.0, 0.0), (2.0, 4.0))];
        assert_eq!(hit_test(&shapes, (100.0, 2.0), 5.0, screen), Some(0));
        assert_eq!(hit_test(&shapes, (100.0, -20.0), 5.0, screen), Some(1));
        assert_eq!(hit_test(&shapes, (0.0, 0.0), 5.0, screen), Some(1), "the later shape is on top");
        assert_eq!(hit_test(&shapes, (100.0, -60.0), 5.0, screen), None);
    }

    #[test]
    fn simplifying_keeps_corners_and_drops_the_rest() {
        let mut pts: Vec<(f32, f32)> = (0..=50).map(|i| (i as f32, 0.0)).collect();
        pts.extend((1..=50).map(|i| (50.0, i as f32)));
        let s = simplify(&pts, 1.0);
        assert_eq!(s, vec![(0.0, 0.0), (50.0, 0.0), (50.0, 50.0)]);
    }

    #[test]
    fn shifting_moves_anchors_and_keeps_handles() {
        let s = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 1.0), Pt::new(2.0, 0.0)]),
            ..Default::default()
        };
        let m = s.shifted(0.5, -2.0);
        assert_eq!(m.anchors[1].at, Pt::new(1.5, -1.0));
        assert_eq!(m.anchors[1].h_out, s.anchors[1].h_out);
        assert_eq!(m.bounds().map(|b| b.0), Some(0.5));
    }

    fn close(a: Pt, b: Pt) -> bool {
        (a.t - b.t).abs() < 1e-9 && (a.d - b.d).abs() < 1e-9
    }

    fn curve() -> Shape {
        Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 3.0), Pt::new(2.5, -1.0), Pt::new(3.0, 0.0)]),
            ..Default::default()
        }
    }

    #[test]
    fn splitting_a_segment_keeps_the_curve() {
        let s = curve();
        for (seg, u) in [(0, 0.5), (1, 0.3), (2, 0.9)] {
            let split = s.split(seg, u);
            assert_eq!(split.anchors.len(), s.anchors.len() + 1);
            assert!(close(split.anchors[seg + 1].at, s.point_at(seg, u).unwrap()), "the new anchor is on the curve");
            // Both halves trace the original segment.
            for k in 0..=20 {
                let v = f64::from(k) / 20.0;
                assert!(close(split.point_at(seg, v).unwrap(), s.point_at(seg, u * v).unwrap()));
                assert!(close(split.point_at(seg + 1, v).unwrap(), s.point_at(seg, u + (1.0 - u) * v).unwrap()));
            }
            // The other segments are untouched.
            let other = if seg == 0 { 1 } else { 0 };
            let shifted = if other > seg { other + 1 } else { other };
            assert!(close(split.point_at(shifted, 0.4).unwrap(), s.point_at(other, 0.4).unwrap()));
        }
        let l = line((0.0, 0.0), (2.0, 4.0)).split(0, 0.25);
        assert_eq!(l.anchors[1], Anchor::corner(Pt::new(0.5, 1.0)));
        assert!(l.anchors.iter().all(|a| !a.has_handles()), "a straight segment stays straight");
    }

    #[test]
    fn reversing_twice_is_the_same_path_and_once_is_the_path_backwards() {
        let s = curve();
        assert_eq!(s.reversed().reversed(), s);
        let r = s.reversed();
        for k in 0..=10 {
            let u = f64::from(k) / 10.0;
            assert!(close(r.point_at(0, u).unwrap(), s.point_at(2, 1.0 - u).unwrap()));
        }
    }

    #[test]
    fn anchors_toggle_between_smooth_and_corner_and_can_be_deleted() {
        let l = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 0,
            anchors: [(0.0, 0.0), (1.0, 2.0), (2.0, 0.0)].iter().map(|&(t, d)| Anchor::corner(Pt::new(t, d))).collect(),
            ..Default::default()
        };
        let smooth = l.toggled_smooth(1);
        let a = smooth.anchors[1];
        let (hi, ho) = (a.h_in.unwrap(), a.h_out.unwrap());
        assert!((hi.t * ho.d - hi.d * ho.t).abs() < 1e-9 && hi.t < 0.0 && ho.t > 0.0, "handles in a line, opposite");
        assert_eq!(smooth.toggled_smooth(1), l, "and back to a corner");
        let end = l.toggled_smooth(0).anchors[0];
        assert!(end.h_in.is_none() && end.h_out.is_some(), "an end gets one handle");
        assert_eq!(l.without_anchor(1).map(|s| s.anchors.len()), Some(2));
        assert!(line((0.0, 0.0), (1.0, 0.0)).without_anchor(0).is_none(), "two anchors are the least");
    }

    #[test]
    fn anchors_handles_nearest_points_and_marquees_are_found_on_screen() {
        let s = curve();
        let a1 = screen(s.anchors[1].at);
        assert_eq!(hit_anchor(&s, (a1.0 + 2.0, a1.1), 5.0, screen), Some(1));
        assert_eq!(hit_anchor(&s, (a1.0 + 20.0, a1.1), 5.0, screen), None);
        let h = screen(s.anchors[1].at.add(s.anchors[1].h_out.unwrap()));
        assert_eq!(hit_handle(&s, 1, h, 5.0, screen), Some(Side::Out));
        let mid = s.point_at(1, 0.4).unwrap();
        let on = nearest(&s, screen(mid), screen).unwrap();
        assert_eq!(on.seg, 1);
        assert!((on.u - 0.4).abs() < 0.03 && on.dist < 0.5, "{on:?}");
        let flat = line((0.0, 0.0), (4.0, 0.0));
        assert!(meets_rect(&flat, (150.0, -10.0), (250.0, 10.0), screen), "crossed without an end inside");
        assert!(!meets_rect(&flat, (150.0, -30.0), (250.0, -10.0), screen));
    }

    #[test]
    fn shapes_round_trip_through_json() {
        let s = Shape {
            nudge_ms: None, block: None, mod_curve: false, group: Vec::new(),
            tangents: Vec::new(),
            wave: None,
            env: None,
            velocity: None,
            tidy: None,
            ink: None,
            inst: 2,
            anchors: smooth(&[Pt::new(0.0, 0.0), Pt::new(1.0, 1.5), Pt::new(2.0, 0.0)]),
            ..Default::default()
        };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Shape>(&text).unwrap(), s);
        assert!(!serde_json::to_string(&line((0.0, 0.0), (1.0, 1.0))).unwrap().contains("h_in"), "corners stay small");
    }
}
