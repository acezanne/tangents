//! Canvas shapes' offsets and scales as matrix targets (see `model::shape_xf`): each shape's
//! x offset, y offset, x scale and y scale, addressed by the shape's id ("synth · shape 2 · x
//! offset"), so they survive reorders, edits and undo. Curves (drawn, taken, auto-automated)
//! and canvas shapes drive them; the app moves the shape, the engine never sees them.
//!
//! **What plays.** The rows on a shape make its transform a function of song time ([`Moving`]):
//! each row's signal through its transformer and range, combined as every parameter's rows are
//! (`matrix::SUM_RULE`), on the field's travel. The notes are rendered from it once, whenever
//! the shapes or the matrix change, by one rule (`shape_xf::applied_moving`): every point of the
//! path takes the values at its own time as drawn (its *base* time), so a note takes the
//! transform at its base start, and a block chord at its start. The same notes are what the
//! transport plays and what a mixdown bounces: nothing is rendered again while playing, so a
//! note already sounding is never bent, cut or sent again. The canvas shows each moving shape
//! as it is at the playhead.
//!
//! **Not driving.** A controller (live: no signal over the arrangement) does not move a shape
//! (its link shows why). A row whose source is the shape itself is refused (its link says
//! "can't: a shape can't move itself"). A shape that is a source sends from its own transform
//! as set on its sliders, never from what rows make of it, so two shapes driving each other
//! cannot feed back.
//!
//! **Copies and deletes.** A shape deleted takes its targets with it (rows left with none go);
//! an undo brings them back. A copy (duplicate, a bar copied, ×2) gets copies of the rows on
//! the shape it copies, as a tangent's copy does.

use super::Tangents;
use super::matrix::{Kind, Missing, Offer};
use crate::model::matrix::{self as mx, Row, Source, Target, What};
use crate::model::shape_xf::{Automation, Field, Moving};
use std::collections::HashMap;

/// Why the engine does not see a shape's transform: the app plays it.
pub const SHAPE_TARGET: Missing = "moved by the app";
/// A row from a shape to its own transform.
pub const SELF_TARGET: Missing = "can't: a shape can't move itself";
/// A controller on a shape's transform.
pub const LIVE_TARGET: Missing = "can't: a controller doesn't move shapes";

impl Tangents {
    /// Shape `id`'s index.
    fn shape_index(&self, id: u64) -> Option<usize> {
        self.canvas.shapes.iter().position(|s| s.id == id)
    }

    /// The offers of every canvas shape: its four fields.
    pub(super) fn shape_offers(&self) -> Vec<Offer> {
        let mut out = Vec::new();
        for (i, s) in self.canvas.shapes.iter().enumerate() {
            // Under "shapes" (as tangents' settings are under "physics"): "synth · shape 2".
            let thing = self.source_label(&Source::Shape { index: i });
            for field in Field::ALL {
                out.push(Offer {
                    track: "shapes".into(),
                    thing: thing.clone(),
                    param: field.label().into(),
                    kind: Kind::Shape,
                    target: Target { track: 0, what: What::ShapeXf { shape: s.id, field } },
                });
            }
        }
        out
    }

    /// Shape `i` as a target's track and thing: ("synth", "shape 2"), ("canvas", "curve 1").
    fn shape_words(&self, i: usize) -> (String, String) {
        let label = self.source_label(&Source::Shape { index: i });
        match label.rsplit_once(" · ") {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => ("canvas".to_string(), label.trim_start_matches("canvas ").to_string()),
        }
    }

    /// "synth · shape 2 · x offset" (a shape gone: "shape gone · x offset").
    pub(super) fn shape_target_label(&self, id: u64, field: Field) -> String {
        match self.shape_index(id) {
            Some(i) => {
                let (track, thing) = self.shape_words(i);
                format!("{track} · {thing} · {}", field.label())
            }
            None => format!("shape gone · {}", field.label()),
        }
    }

    /// Why row `r`'s link to `target` drives nothing (None: it does, or it is not a shape's).
    pub(super) fn link_status(&self, r: &Row, target: &Target) -> Option<Missing> {
        if let What::ShapeXf { shape, .. } = target.what {
            if let Source::Shape { index } = r.source
                && self.canvas.shapes.get(index).is_some_and(|s| s.id == shape)
            {
                return Some(SELF_TARGET);
            }
            if matches!(r.source, Source::Control { .. }) {
                return Some(LIVE_TARGET);
            }
        }
        self.target_status(target)
    }

    /// The shapes' moving transforms as the matrix drives them (see the module notes).
    pub(super) fn xf_automation(&self) -> Automation {
        let m = &self.projects.meta.matrix;
        if !m.rows.iter().any(|r| r.targets.iter().any(|l| matches!(l.target.what, What::ShapeXf { .. }))) {
            return Automation::new();
        }
        // Per shape and field: each row's signal, ratio, transformer and range, in order.
        let mut rows: HashMap<(u64, Field), Vec<(Vec<f32>, f64, mx::Standard, mx::Link)>> = HashMap::new();
        for r in m.rows.iter().filter(|r| r.enabled && self.source_status(&r.source).is_none()) {
            let mut sig: Option<Option<Vec<f32>>> = None;
            for l in &r.targets {
                let What::ShapeXf { shape, field } = l.target.what else { continue };
                if self.link_status(r, &l.target).is_some() {
                    continue;
                }
                let Some(s) = sig.get_or_insert_with(|| self.row_signal(r)).clone() else { continue };
                rows.entry((shape, field)).or_default().push((s, self.row_ratio(r), r.standard(), l.clone()));
            }
        }
        let beats = self.arrangement_beats();
        let n = mx::points_for(beats);
        let mut out = Automation::new();
        for ((shape, field), drivers) in rows {
            let values: Vec<f64> = (0..n)
                .map(|k| {
                    let passes = k as f64 / n as f64;
                    let mut v = 0.0_f32;
                    for (i, (sig, ratio, st, l)) in drivers.iter().enumerate() {
                        let x = l.map(st.apply(soundcraft_mix::sample_signal(sig, passes * ratio)));
                        v += if i == 0 { x } else { x - (l.min + l.max) / 2.0 };
                    }
                    field.value(f64::from(v.clamp(0.0, 1.0)))
                })
                .collect();
            let e = out.entry(shape).or_insert_with(|| Moving { beats, ..Moving::default() });
            let at = Field::ALL.iter().position(|f| *f == field).unwrap_or(0);
            e.fields[at] = Some(values.into());
        }
        out
    }

    /// The playhead in beats (where the canvas shows moving shapes).
    pub(super) fn head_beats(&self) -> f64 {
        self.head_ticks() as f64 / soundcraft_time::TICKS_PER_QUARTER as f64
    }

    /// After a project is opened: the shapes the matrix moves play as it moves them (a project
    /// is loaded with its shapes' notes as drawn; see `projects`). Not an undo step.
    pub(super) fn adopt_xf_automation(&mut self) {
        self.refresh_xf_automation();
        if self.canvas.auto.is_empty() {
            return;
        }
        let key = self.studio.gesture("repair");
        let r = self.rerender(&key);
        self.studio.end_gesture();
        self.studio.reset_history();
        self.report(r);
    }

    /// Takes the moving transforms again (after the matrix or the shapes changed); true if they
    /// changed.
    pub(super) fn refresh_xf_automation(&mut self) -> bool {
        let auto = self.xf_automation();
        if auto == self.canvas.auto {
            return false;
        }
        self.canvas.auto = auto;
        true
    }
}

#[cfg(test)]
mod tests;
