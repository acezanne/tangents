//! Drawing aids: each drawing tool's (brush, line, curve, wave) own "note per grid step" and
//! grid, and the wave's period locked to a musical length. App-wide, kept in the prefs; they
//! go to new shapes only: a shape keeps what it was drawn with (`Shape::per_step`,
//! `Shape::grid`), whatever the tool says later. Drawing aids, not sound parameters: never
//! automated.
//!
//! - **Note per grid step**: every grid step the shape covers is a note of its own (a held
//!   pitch becomes repeated notes), not only where the pitch changes (see `model::render`).
//! - **Grid**: "follow" (the global grid, as always) or one of the grid menu's values: the
//!   tool snaps to it while drawing and the shape's notes take its step.
//! - **Wave period**: "free" (the drag sets it) or a musical length (bars).

use crate::model::grid::Grid;
use crate::state::CanvasTool;
use serde::{Deserialize, Serialize};

/// One drawing tool's aids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolAid {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_step: bool,
    /// Its own grid (a grid label, see `Grid::label`); none: the global grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<String>,
}

impl ToolAid {
    pub fn is_default(&self) -> bool {
        *self == ToolAid::default()
    }

    /// Its own grid, if it has one.
    pub fn grid(&self) -> Option<Grid> {
        self.grid.as_deref().and_then(Grid::parse)
    }
}

/// The drawing tools' aids.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawAids {
    #[serde(default, skip_serializing_if = "ToolAid::is_default")]
    pub brush: ToolAid,
    #[serde(default, skip_serializing_if = "ToolAid::is_default")]
    pub line: ToolAid,
    #[serde(default, skip_serializing_if = "ToolAid::is_default")]
    pub curve: ToolAid,
    #[serde(default, skip_serializing_if = "ToolAid::is_default")]
    pub wave: ToolAid,
    /// The wave's period locked to this many bars; none: free (the drag sets it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave_period: Option<f64>,
}

/// The wave's period lengths offered, in bars (as the grid's values: 1/2 is half a bar).
pub const PERIODS: [(&str, f64); 7] = [("4 bars", 4.0), ("2 bars", 2.0), ("1 bar", 1.0), ("1/2", 0.5), ("1/4", 0.25), ("1/8", 0.125), ("1/16", 0.0625)];

/// A period as its choice shows it ("free" for none).
pub fn period_label(p: Option<f64>) -> String {
    match p {
        None => "free".into(),
        Some(b) => PERIODS.iter().find(|(_, v)| (v - b).abs() < 1e-9).map_or_else(|| format!("{b} bars"), |(w, _)| (*w).to_string()),
    }
}

impl DrawAids {
    pub fn is_default(&self) -> bool {
        *self == DrawAids::default()
    }

    /// The aids of `tool`, if it is a drawing tool.
    pub fn of(&self, tool: CanvasTool) -> Option<&ToolAid> {
        match tool {
            CanvasTool::Brush => Some(&self.brush),
            CanvasTool::Line => Some(&self.line),
            CanvasTool::Curve => Some(&self.curve),
            CanvasTool::Wave => Some(&self.wave),
            _ => None,
        }
    }

    pub fn of_mut(&mut self, tool: CanvasTool) -> Option<&mut ToolAid> {
        match tool {
            CanvasTool::Brush => Some(&mut self.brush),
            CanvasTool::Line => Some(&mut self.line),
            CanvasTool::Curve => Some(&mut self.curve),
            CanvasTool::Wave => Some(&mut self.wave),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_aids_round_trip_and_nothing_set_writes_nothing() {
        let none = serde_json::to_string(&DrawAids::default()).unwrap();
        assert_eq!(none, "{}");
        let mut a = DrawAids::default();
        a.line.per_step = true;
        a.wave.grid = Some("1/8t".into());
        a.wave_period = Some(0.5);
        let back: DrawAids = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back, a);
        assert_eq!(back.wave.grid(), Some(Grid { den: 8, triplet: true }));
        assert!(back.of(CanvasTool::Select).is_none() && back.of(CanvasTool::Line).is_some_and(|t| t.per_step));
        assert_eq!(period_label(None), "free");
        assert_eq!(period_label(Some(0.5)), "1/2");
        assert_eq!(period_label(Some(4.0)), "4 bars");
    }
}
