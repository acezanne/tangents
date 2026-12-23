//! A bound control's model: what a slider, fader, pad or switch of the app's own controls is
//! about and how it reads, apart from how it is drawn (see `app::bind`).
//!
//! A [`Binding`] has one axis (a slider, a fader, a switch) or two (an xy pad). Each axis is
//! about a set of matrix targets (one, or one a selected thing: a slider on three selected
//! shapes moves all three), read through one [`Spec`]: its travel (0 … 1, as the matrix maps
//! it), its taper, its whole steps if it has them, its readout in its units and its default.
//! Each target has its own value as set (its *base*); while something drives the parameter (rows
//! of the matrix, a loop being tried, a controller, the hand) the axis has a *driven* value too,
//! and how it is driven ([`Drive`]).
//!
//! Everything automatable reads and writes through here, so every control that shows a
//! parameter shows it the same way: its readout (the value, or the range while the targets
//! differ), the driven value while it is driven (its own setting as a quiet mark), and its
//! default for a reset.

use crate::model::matrix::Target;
use crate::model::shape_xf::Field;
use soundcraft_dsp::ParamInfo;
use soundcraft_mix::ModRange;

/// How an axis' travel maps to its value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// A canvas shape's value (see `model::shape_xf`).
    Field(Field),
    /// A plugin's parameter, by its descriptor.
    Param(&'static ParamInfo),
    /// A matrix range (the mixer's faders, pans and sends), its readout with `decimals` and
    /// `unit` ("db", "%").
    Range { range: ModRange, decimals: u8, unit: &'static str },
    /// A physics setting (a tangent's or a row's transformer's): its range, gravity's centre
    /// detent, its readout as the popup words it ("↑50%", "off").
    Physics(soundcraft_mix::physics::Param),
    /// An audio track's gain: even in loudness factor, silence to twice as loud, as it is in the
    /// middle; read in decibels.
    Gain,
}

const GAIN: ModRange = ModRange::Linear { min: 0.0, max: soundcraft_mix::GAIN_MAX };

/// Whether `p` is tg-mid's `sound` (its readout numbered).
fn is_mid_sound(p: &'static ParamInfo) -> bool {
    soundcraft_dsp::plugins::mid::MID_INFO.param("sound").is_some_and(|s| std::ptr::eq(s, p))
}

/// An axis' travel, taper, steps, readout and default (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub scale: Scale,
    /// Where a reset puts it (in its units).
    pub default: f64,
    /// A drag moves every target by the same amount (their differences stay), not to the same
    /// value: a velocity across several things.
    pub relative: bool,
}

impl Spec {
    /// A canvas shape's field: its own travel and readout; its velocity relative.
    pub fn of_field(f: Field) -> Spec {
        Spec { scale: Scale::Field(f), default: f.range().2, relative: f == Field::Velocity }
    }

    /// A plugin parameter.
    pub fn of_param(p: &'static ParamInfo) -> Spec {
        Spec { scale: Scale::Param(p), default: f64::from(p.default), relative: false }
    }

    /// A matrix range, its readout with `decimals` and `unit`.
    pub fn of_range(range: ModRange, default: f64, decimals: u8, unit: &'static str) -> Spec {
        Spec { scale: Scale::Range { range, decimals, unit }, default, relative: false }
    }

    /// An audio track's gain.
    pub fn of_gain() -> Spec {
        Spec { scale: Scale::Gain, default: 1.0, relative: false }
    }

    /// A physics setting.
    pub fn of_physics(p: soundcraft_mix::physics::Param) -> Spec {
        Spec { scale: Scale::Physics(p), default: f64::from(p.default_value()), relative: false }
    }

    /// Value `v` (its units) as travel, 0 … 1.
    pub fn norm(&self, v: f64) -> f32 {
        let n = match self.scale {
            Scale::Field(f) => f.norm(v) as f32,
            Scale::Param(p) => p.to_normalized(v as f32),
            Scale::Range { range, .. } => range.travel(v as f32),
            Scale::Gain => GAIN.travel(v as f32),
            Scale::Physics(p) => {
                let (lo, hi) = p.range();
                (v as f32 - lo) / (hi - lo)
            }
        };
        if n.is_finite() { n.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The value at travel `u` (its units; a stepped one's whole value there).
    pub fn value(&self, u: f32) -> f64 {
        let u = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
        match self.scale {
            Scale::Field(f) => snapped(f, f.value(f64::from(u))),
            Scale::Param(p) => f64::from(p.clamp(p.from_normalized(u))),
            Scale::Range { range, .. } => f64::from(range.value(u)),
            Scale::Gain => f64::from(GAIN.value(u)),
            Scale::Physics(p) => {
                let (lo, hi) = p.range();
                let v = lo + u * (hi - lo);
                f64::from(if p == soundcraft_mix::physics::Param::Gravity { crate::model::physics::detented(v) } else { v })
            }
        }
    }

    /// Whether its values are whole steps (choices, toggles, a block's steps).
    pub fn stepped(&self) -> bool {
        match self.scale {
            Scale::Field(f) => f.stepped(),
            Scale::Param(p) => matches!(p.unit, soundcraft_dsp::Unit::Choice | soundcraft_dsp::Unit::Toggle),
            Scale::Range { range, .. } => matches!(range, ModRange::Steps { .. }),
            Scale::Physics(_) | Scale::Gain => false,
        }
    }

    /// Value `v` as its readout, in its units.
    pub fn text(&self, v: f64) -> String {
        match self.scale {
            Scale::Field(f) => f.text(v),
            // tg-mid's sound: its number in the list (from 1) and its name.
            Scale::Param(p) if is_mid_sound(p) => format!("{} · {}", v.round().max(0.0) as i64 + 1, p.format(v as f32).to_lowercase()),
            Scale::Param(p) => p.format(v as f32).to_lowercase(),
            Scale::Range { decimals, unit, .. } => {
                let n = format!("{v:.prec$}", prec = usize::from(decimals));
                if unit.is_empty() { n } else { format!("{n} {unit}") }
            }
            Scale::Physics(p) => crate::model::physics::value_text(p, v as f32),
            Scale::Gain => crate::model::mix::gain_text(v as f32),
        }
    }

    /// The readout of several values: the value, or "low–high" while they differ.
    pub fn texts(&self, vals: &[f64]) -> String {
        let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if vals.is_empty() {
            return String::new();
        }
        if (hi - lo).abs() < 1e-9 {
            return self.text(lo);
        }
        match self.scale {
            Scale::Field(f @ (Field::Sx | Field::Sy)) => format!("{}–{} %", f.text(lo).trim_end_matches(" %"), f.text(hi).trim_end_matches(" %")),
            Scale::Field(Field::Dy) => format!("{:+}–{:+} st", lo.round() as i64, hi.round() as i64),
            Scale::Field(Field::Dx) => format!("{lo:+.1}–{hi:+.1}"),
            Scale::Field(Field::Velocity | Field::Steps) => format!("{}–{}", lo.round() as i64, hi.round() as i64),
            _ => format!("{}–{}", self.text(lo), self.text(hi)),
        }
    }
}

/// A shape's value as a control sets it: to a hundredth of a beat, a tenth of a semitone or of
/// a percent of scale (100 % has a detent); the others as they come (the matrix's values are
/// not snapped).
fn snapped(f: Field, v: f64) -> f64 {
    let to = |v: f64, q: f64| (v / q).round() * q;
    match f {
        Field::Sx | Field::Sy if (v - 100.0).abs() < 1.5 => 100.0,
        Field::Sx | Field::Sy | Field::Dy => to(v, 0.1),
        Field::Dx => to(v, 0.01),
        _ => v,
    }
}

/// What moves a parameter now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drive {
    /// Its own setting.
    #[default]
    Idle,
    /// A timeline lane.
    #[allow(dead_code, reason = "stage 2: the inspector's rows read their lanes")]
    Lane,
    /// Rows of the matrix.
    Rows,
    /// A live controller.
    Controller,
    /// The hand on it (a modulated control held, a take being recorded).
    Hand,
    /// Auto-automate's loop being tried.
    Preview,
}

/// One axis of a bound control.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    /// The targets it moves (one; or one a selected thing).
    pub targets: Vec<Target>,
    pub spec: Spec,
    /// Each target's own value (its units), in the order of `targets`.
    pub base: Vec<f64>,
    /// While driven: the value it has now (the first target's), and what drives it.
    pub driven: Option<f64>,
    pub drive: Drive,
}

impl Axis {
    /// The value it shows: driven, else the first target's own.
    pub fn shown(&self) -> f64 {
        self.driven.or_else(|| self.base.first().copied()).unwrap_or(self.spec.default)
    }

    /// The travel it shows (0 … 1).
    pub fn travel(&self) -> f32 {
        self.spec.norm(self.shown())
    }

    /// Its readout: the driven value while driven, else the value or the range of the bases.
    pub fn readout(&self) -> String {
        match self.driven {
            Some(v) => self.spec.text(v),
            None => self.spec.texts(&self.base),
        }
    }

    /// Where its own setting is (travel) while the value shown is driven: for a quiet mark.
    pub fn set_mark(&self) -> Option<f32> {
        self.driven.and(self.base.first()).map(|v| self.spec.norm(*v))
    }

    /// Each target's new value when the axis is moved to travel `u` from travel `from` (where
    /// the press found it): all to the value there, or (relative) each by as much as the first.
    pub fn moved_to(&self, base: &[f64], from: f32, u: f32) -> Vec<f64> {
        let to = self.spec.value(u);
        if !self.spec.relative {
            return vec![to; base.len()];
        }
        let by = to - self.spec.value(from);
        base.iter().map(|b| self.spec.value(self.spec.norm(b + by))).collect()
    }
}

/// A bound control: its axes, label and tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub axes: Vec<Axis>,
    pub label: String,
    pub tip: Option<&'static str>,
}

impl Binding {
    /// Each axis' targets (what a message of the control carries).
    pub fn targets(&self) -> Vec<Vec<Target>> {
        self.axes.iter().map(|a| a.targets.clone()).collect()
    }
}

#[cfg(test)]
mod tests;
