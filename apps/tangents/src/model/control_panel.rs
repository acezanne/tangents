//! Custom control panels: a block of controls (sliders, xy pads, buttons) put under a hosted
//! plug-in or a midi out device, each control wired to parameters of it.
//!
//! A [`Layout`] is what controls there are ([`Part`]: its kind, and which gamepad input plays it);
//! today one, [`GAMEPAD`]. A [`Panel`] is one device's: the layout it uses by name and its
//! [`Wire`]s, each a control's axis on a parameter over a range of that parameter's travel. A
//! panel belongs to the device (a plug-in's id, a midi device's name; see [`midi_key`]), not to a
//! track: it is kept in the app's settings and shows wherever the device is chosen.
//!
//! For layouts put together by hand later: a part is a plain value and a wire names its part by
//! id, so such a layout is a list of parts kept with the panel, and nothing else here changes.
//! Files stay readable both ways: a layout or a part this build does not know is kept, not shown.

use crate::controls::{Axis, PadButton, PadInput, Side, StickMode};
use crate::device_data::DeviceRef;
use serde::{Deserialize, Serialize};

/// Where a device sits: the seat its panel shows at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Seat {
    pub track: u64,
    pub at: At,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum At {
    /// The track's instrument.
    Instrument,
    /// The effect in this insert slot.
    Insert(u8),
    /// The midi device the track sends to.
    Midi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Slider,
    /// Two axes: across, then up.
    Pad,
    /// On while held.
    Button,
}

/// One control of a layout.
pub struct Part {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// The gamepad input that plays each of its axes.
    pub inputs: &'static [PadInput],
}

impl Part {
    pub fn axes(&self) -> usize {
        if self.kind == Kind::Pad { 2 } else { 1 }
    }

    /// Axis `axis` in words ("left pad · up").
    pub fn axis_label(&self, axis: usize) -> String {
        match (self.kind, axis) {
            (Kind::Pad, 0) => format!("{} · across", self.label),
            (Kind::Pad, _) => format!("{} · up", self.label),
            _ => self.label.to_string(),
        }
    }
}

pub struct Layout {
    pub id: &'static str,
    pub name: &'static str,
    pub parts: &'static [Part],
}

impl Layout {
    pub fn part(&self, id: &str) -> Option<&'static Part> {
        self.parts.iter().find(|p| p.id == id)
    }
}

const fn stick(side: Side, axis: Axis) -> PadInput {
    PadInput::Stick { side, axis, mode: StickMode::Position }
}

/// The gamepad's row as the hands have it (as tg-chop's): trigger, stick, stick, trigger, and the
/// two shoulder buttons.
pub static GAMEPAD: Layout = Layout {
    id: "gamepad",
    name: "gamepad controls",
    parts: &[
        Part { id: "l2", label: "l2", kind: Kind::Slider, inputs: &[PadInput::Trigger { side: Side::Left }] },
        Part { id: "left", label: "left pad", kind: Kind::Pad, inputs: &[stick(Side::Left, Axis::X), stick(Side::Left, Axis::Y)] },
        Part { id: "right", label: "right pad", kind: Kind::Pad, inputs: &[stick(Side::Right, Axis::X), stick(Side::Right, Axis::Y)] },
        Part { id: "r2", label: "r2", kind: Kind::Slider, inputs: &[PadInput::Trigger { side: Side::Right }] },
        Part { id: "l1", label: "l1", kind: Kind::Button, inputs: &[PadInput::Button { button: PadButton::LeftShoulder }] },
        Part { id: "r1", label: "r1", kind: Kind::Button, inputs: &[PadInput::Button { button: PadButton::RightShoulder }] },
    ],
};

/// The layouts on offer, in the menu's order.
pub static LAYOUTS: &[&Layout] = &[&GAMEPAD];

pub fn layout(id: &str) -> Option<&'static Layout> {
    LAYOUTS.iter().copied().find(|l| l.id == id)
}

/// A control's axis on a parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wire {
    pub part: String,
    #[serde(default)]
    pub axis: u8,
    /// The parameter: a plug-in's id for it, a midi device's key (see `device_data::Param::key`).
    pub param: String,
    /// Its name when it was wired (said while the device does not have it).
    #[serde(default)]
    pub name: String,
    /// The parameter's travel (0 … 1) with the control at its least and its most; `min` over
    /// `max` turns it round.
    #[serde(default)]
    pub min: f32,
    #[serde(default = "one")]
    pub max: f32,
}

fn one() -> f32 {
    1.0
}

impl Wire {
    /// The parameter's travel with the control at `t`.
    pub fn out(&self, t: f32) -> f32 {
        (self.min + (self.max - self.min) * t.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }

    /// Where the control is with the parameter at travel `v` (outside the range: its nearer end).
    pub fn back(&self, v: f32) -> f32 {
        let span = self.max - self.min;
        if span.abs() < 1e-6 { 0.0 } else { ((v - self.min) / span).clamp(0.0, 1.0) }
    }
}

/// A device's panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub layout: String,
    #[serde(default)]
    pub wires: Vec<Wire>,
}

impl Panel {
    pub fn new(layout: &Layout) -> Panel {
        Panel { layout: layout.id.to_string(), wires: Vec::new() }
    }

    /// The wires of axis `axis` of part `part`, in the order they were made.
    pub fn on<'a>(&'a self, part: &'a str, axis: usize) -> impl Iterator<Item = &'a Wire> {
        self.wires.iter().filter(move |w| w.part == part && usize::from(w.axis) == axis)
    }

    /// Wires `param` to an axis. A parameter has one control: wired already, it moves there and
    /// keeps its range.
    pub fn wire(&mut self, part: &str, axis: usize, param: &str, name: &str) {
        let (min, max) = self.wires.iter().find(|w| w.param == param).map_or((0.0, 1.0), |w| (w.min, w.max));
        self.unwire(param);
        self.wires.push(Wire { part: part.into(), axis: axis.min(1) as u8, param: param.into(), name: name.into(), min, max });
    }

    pub fn unwire(&mut self, param: &str) {
        self.wires.retain(|w| w.param != param);
    }
}

/// What a midi device's panel is kept under (a plug-in's is its id, which never starts so).
pub fn midi_key(d: &DeviceRef) -> String {
    format!("midi:{}{}/{}", if d.user { "my " } else { "" }, d.manufacturer, d.device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_maps_both_ways_and_turns_round() {
        let w = |min, max| Wire { part: "l2".into(), axis: 0, param: "p".into(), name: String::new(), min, max };
        for (min, max) in [(0.0, 1.0), (0.2, 0.6), (0.9, 0.1)] {
            let w = w(min, max);
            assert!((w.out(0.0) - min).abs() < 1e-6 && (w.out(1.0) - max).abs() < 1e-6);
            assert!((w.back(w.out(0.3)) - 0.3).abs() < 1e-5);
        }
        assert_eq!(w(0.2, 0.6).back(0.9), 1.0, "past the range: its end");
        assert_eq!(w(0.5, 0.5).back(0.5), 0.0, "no range at all");
    }

    #[test]
    fn a_parameter_moves_to_the_control_it_is_dropped_on_with_its_range() {
        let mut p = Panel::new(&GAMEPAD);
        p.wire("l2", 0, "cutoff", "cutoff");
        p.wire("l2", 0, "drive", "drive");
        assert_eq!(p.on("l2", 0).count(), 2, "a control takes several");
        p.wires[0].max = 0.5;
        p.wire("left", 1, "cutoff", "cutoff");
        assert_eq!(p.on("l2", 0).map(|w| w.param.as_str()).collect::<Vec<_>>(), ["drive"]);
        assert_eq!(p.on("left", 1).map(|w| w.max).collect::<Vec<_>>(), [0.5]);
        assert_eq!(p.on("left", 0).count(), 0);
    }

    #[test]
    fn a_panel_of_a_later_build_is_kept_as_it_is() {
        let text = r#"{"layout":"mine","wires":[{"part":"knob 7","param":"x"}]}"#;
        let p: Panel = serde_json::from_str(text).unwrap();
        assert!(layout(&p.layout).is_none());
        assert_eq!((p.wires[0].min, p.wires[0].max), (0.0, 1.0));
        assert_eq!(serde_json::from_str::<Panel>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    }
}
