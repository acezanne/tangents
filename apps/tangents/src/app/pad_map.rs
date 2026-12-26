//! A device panel's gamepad layout: a table a device declares ([`Layout`]: which pad input
//! drives which of its parameters), switched on by the small gamepad icon in its panel's header.
//!
//! **Arming.** A click arms the panel: the FIRST connected gamepad drives the device's controls
//! at once; the icon is lit while it does. A click again disarms it. Only one panel holds a pad:
//! arming one disarms the other. Armed with no gamepad connected, the icon stays dim (its tooltip
//! says so) and the layout maps the first pad that appears. Whether a panel is armed, and its
//! gyro switch, are kept in the tangents file per device ([`PadDevice`]: its track and slot).
//!
//! **Held.** While a panel holds a pad, EVERY other mapping of that pad is suspended: the matrix
//! rows on it (shown dim, "held by tg-chop", see `Tangents::source_status`), and anything else
//! that would read it; its unclaimed buttons do nothing. Nothing about them is changed: they
//! resume as they were when the icon goes off, the device is removed, or the project closes.
//! Other gamepads, MIDI and the performance panel are not affected. (Today the matrix rows are
//! the only other mappings a gamepad has: neither the performance panel nor the transport reads a
//! gamepad.)
//!
//! **The path.** Each binding is a live connection like a controller row's: the controls thread
//! writes its cell from the pad (through the dead zone from the settings), the player reads it;
//! no undo steps. The binding has its parameter alone (it is the parameter's first connection);
//! a sample button held on the screen goes over it. A pad on the screen moves the mapped stick's
//! value too (the hub keeps it until the stick really moves), so the mouse still works, and the
//! pucks follow the sticks.
//!
//! **Recorded movement wins at rest.** A binding whose parameter has an enabled matrix row on it
//! (a recorded take, a drawn curve) lets that row play while its input rests (a stick centred, a
//! trigger or button let go), and takes the parameter back as soon as the input moves: the hand
//! wins, as on the screen. While a take records, the bindings never let go.
//!
//! **Relative layouts** (tg-sunnnnnnn): each input moves its parameter from where the panel
//! has it instead of over its whole range, so let go the device sounds as the panel shows it;
//! the panel's controls go on setting (and storing) the values while the pad plays around them.
//!
//! **By hand** (tg-plate): its layout has no bindings. Its sticks and triggers move parameters on from
//! where they are and leave them there (or bring them back: [`PadDevice::snap`]), as a hand on the
//! panel's controls does (see `plate_pad`); it takes the d-pad from its general controls. The icon,
//! the hold on the pad and the record button are the same.
//!
//! **Gyro → sends** (tg-chop): with its switch on, while the pad is held, the pad's motion moves
//! this track's two aux sends: rolling it (tilt across) send 1, pitching it (tilt toward) send
//! 2. Relative: each send starts where it is and moves as the pad tilts from where it was when
//! the gyro came on (no jump), smoothed ([`GYRO_SLEW`]). Motion is read only through Apple's
//! GameController (a DualSense or DualShock); gilrs reads none, so there the switch is
//! unavailable. tg-chop's sends crank (the right stick's last fifth down, see `app::chop`) lifts
//! the gyro's sends towards full on top of where the gyro has them.

use crate::ui::theme::Typeset as _;
use super::{Message, Tangents};
use crate::controls::{Axis, Control, PadButton, PadInput, PadMotion, Side, StickMode};
use crate::model::matrix::{Slot, Target, What};
use crate::model::mix::Channel;
use serde::{Deserialize, Serialize};
use soundcraft_dsp::plugins::plate::PLATE_ID;
use soundcraft_mix::{ModConnection, ModLink};
use std::sync::Arc;

/// A pad input and the device parameter it drives over its whole range.
pub struct Binding {
    pub input: PadInput,
    pub param: &'static str,
}

/// A device's gamepad layout.
pub struct Layout {
    pub plugin: &'static str,
    pub bindings: &'static [Binding],
    /// Whether it offers gyro → sends.
    pub gyro: bool,
    /// What a suspended mapping says.
    pub held: &'static str,
    /// Each input moves its parameter from where the panel has it (at rest: the panel's value),
    /// rather than over its whole range; the panel's own controls keep setting the values
    /// (stored, undoable) while the pad plays around them, and its pads never spring.
    pub relative: bool,
    /// What the app moves with the pad itself, not by a live connection each (see `plate_pad`).
    pub by_hand: Option<ByHand>,
}

/// Parameters the app moves with a pad itself.
pub struct ByHand {
    pub params: &'static [&'static str],
    /// Which input does what, for the icon's tooltip.
    pub how: &'static str,
}

const fn stick(side: Side, axis: Axis) -> PadInput {
    PadInput::Stick { side, axis, mode: StickMode::Position }
}

/// tg-chop: the triggers close the filters, the sticks are the pads (spring-centred: let go,
/// they rest): the left stick across moves the slice (left back), up and down the pitch; the
/// right stick across the repeat, up the gate (and the level down), down the phaser, its last
/// fifth cranking the track's aux sends up. The bumpers play the samples while held.
pub static CHOP: Layout = Layout {
    plugin: "tg-chop",
    bindings: &[
        Binding { input: PadInput::Trigger { side: Side::Left }, param: "lowpass" },
        Binding { input: PadInput::Trigger { side: Side::Right }, param: "highpass" },
        Binding { input: stick(Side::Left, Axis::X), param: "shift" },
        Binding { input: stick(Side::Left, Axis::Y), param: "pitch" },
        Binding { input: stick(Side::Right, Axis::X), param: "repeat" },
        Binding { input: stick(Side::Right, Axis::Y), param: "shape" },
        Binding { input: PadInput::Button { button: PadButton::LeftShoulder }, param: "left" },
        Binding { input: PadInput::Button { button: PadButton::RightShoulder }, param: "right" },
    ],
    gyro: true,
    held: "held by tg-chop",
    relative: false,
    by_hand: None,
};

/// tg-sunnnnnnn: its panel's row as the pad's (slider, pad, pad, slider): the left trigger the
/// master, the left stick the two channels (across normal, up brite), the right stick the tone
/// (across bass, up treble), the right trigger presence. Relative (see [`Layout::relative`]):
/// let go, every control is where the panel set it; a trigger pulled pushes its control up from
/// there, a stick moves its two either way.
pub static SUNNNNNNN: Layout = Layout {
    plugin: "tg-sunnnnnnn",
    bindings: &[
        Binding { input: PadInput::Trigger { side: Side::Left }, param: "master" },
        Binding { input: stick(Side::Left, Axis::X), param: "normal" },
        Binding { input: stick(Side::Left, Axis::Y), param: "brite" },
        Binding { input: stick(Side::Right, Axis::X), param: "bass" },
        Binding { input: stick(Side::Right, Axis::Y), param: "treble" },
        Binding { input: PadInput::Trigger { side: Side::Right }, param: "presence" },
    ],
    gyro: false,
    held: "held by tg-sunnnnnnn",
    relative: true,
    by_hand: None,
};

/// tg-noise (an instrument, so its device's slot is [`INST_SLOT`]): its panel's row as the pad's
/// (slider, pad, pad, slider). ABSOLUTE, not relative like the amp's: a stick at its centre is
/// the pad's centre, which is smooth pink, and a trigger let go is 0, which is the level's and
/// the pump's default, so the pad needs no panel value to play around. The right trigger the
/// level, the left the pump's depth; the left stick colour across and focus up, the right grain
/// across and drop up; the right bumper the main aux solo while held (the matrix's own target,
/// [`AUX_SOLO`]), the left bumper the lift while held (its own glide makes the sweep). The sticks'
/// last tenth in any direction cranks the track's sends (see `app::chop`: left 1st, right 2nd).
pub static NOISE: Layout = Layout {
    plugin: "tg-noise",
    bindings: &[
        Binding { input: PadInput::Trigger { side: Side::Right }, param: "level" },
        Binding { input: PadInput::Trigger { side: Side::Left }, param: "pump" },
        Binding { input: stick(Side::Left, Axis::X), param: "color" },
        Binding { input: stick(Side::Left, Axis::Y), param: "focus" },
        Binding { input: stick(Side::Right, Axis::X), param: "grain" },
        Binding { input: stick(Side::Right, Axis::Y), param: "drop" },
        Binding { input: PadInput::Button { button: PadButton::RightShoulder }, param: AUX_SOLO },
        Binding { input: PadInput::Button { button: PadButton::LeftShoulder }, param: "lift" },
    ],
    gyro: false,
    held: "held by tg-noise",
    relative: false,
    by_hand: None,
};

/// tg-plate, an instrument's or an insert's: the sticks push its exciters about, the bumpers set them
/// off, the triggers change its size, the d-pad its thickness and material. Not live connections: what
/// they move stays where it is left, unless it is to snap back (see `plate_pad`).
pub static PLATE: Layout = Layout {
    plugin: PLATE_ID,
    bindings: &[],
    gyro: false,
    held: "held by tg-plate",
    relative: true,
    by_hand: Some(ByHand {
        params: &super::plate_pad::MOVED,
        how: "sticks: move exciters 1 and 2 · l1 r1: set them off · l3 r3: their materials\n\
              l2 r2: smaller, bigger · d-pad: up down thicker, thinner, left right its material\n\
              touchpad press: what sticks, l2 and r2 move snaps back when let go, or stays",
    }),
};

/// A binding's parameter that is main's aux solo instead (a switch of the matrix's).
pub const AUX_SOLO: &str = "@aux_solo";
/// The slot of an instrument's device (an insert's is its number).
pub const INST_SLOT: usize = 255;

/// The layout a device declares, if any.
pub fn layout(plugin: &str) -> Option<&'static Layout> {
    [&CHOP, &SUNNNNNNN, &NOISE, &PLATE].into_iter().find(|l| l.plugin == plugin)
}

/// The matrix slot of a device at `slot` holding `plugin`.
pub(super) fn slot_of(slot: u8, plugin: &str) -> Slot {
    if usize::from(slot) == INST_SLOT { Slot::Instrument } else { Slot::Insert { slot, plugin: plugin.to_string() } }
}

/// The live rows' ids (out of the matrix's way): a binding's is this plus its index; the gyro's
/// follow the bindings.
pub const ROW_BASE: u64 = 1 << 62;
/// The gyro's motions and the sends they move.
pub const GYRO: [(PadMotion, u8); 2] = [(PadMotion::TiltX, 0), (PadMotion::TiltY, 1)];
/// The gyro's smoothing (seconds).
pub const GYRO_SLEW: f32 = 0.12;
/// Why the gyro switch is unavailable.
pub const NO_GYRO: &str = "gyro needs a dualsense or dualshock read through apple's game controller";

/// A device's gamepad state, kept in the tangents file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadDevice {
    pub track: u64,
    pub slot: u8,
    pub plugin: String,
    #[serde(default)]
    pub armed: bool,
    #[serde(default)]
    pub gyro: bool,
    /// The panel's pads stay where they are let go (the "spring" switch off; by default they
    /// spring back to their centre, as the sticks do).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sticky: bool,
    /// What a layout by hand moves goes back where it was when it is let go (it stays by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snap: bool,
}

#[derive(Default)]
pub struct PadMapState {
    /// The gyro's offsets (each send's travel less the tilt when it came on), for the device and
    /// pad they were taken for.
    gyro: Option<((u64, u8, String), [f32; 2])>,
    /// The first pad as last seen (a new one remaps).
    seen: Option<String>,
    /// A pad on the screen dragged while the gamepad drives it: its slot, parameters and travel.
    drag: Option<(usize, [&'static str; 2], (f32, f32))>,
    /// A made-up pad shown connected (the look tool's pictures), ahead of the real ones.
    pub(crate) shown: Option<crate::controls::pads::PadInfo>,
    /// Which bindings let their parameter's rows play (see the module notes), as last applied.
    yields: Vec<bool>,
}

/// A DualSense as Apple's GameController reports one (the look tool's made-up pad).
pub fn made_up_pad() -> crate::controls::pads::PadInfo {
    crate::controls::pads::PadInfo {
        name: "DualSense Wireless Controller".into(),
        sticks: vec![(Side::Left, Axis::X), (Side::Left, Axis::Y), (Side::Right, Axis::X), (Side::Right, Axis::Y)],
        triggers: vec![Side::Left, Side::Right],
        buttons: PadButton::ALL.to_vec(),
        extra: [PadMotion::TiltX, PadMotion::TiltY, PadMotion::Twist].map(|what| PadInput::Motion { what }).to_vec(),
        backend: "gamecontroller",
    }
}

/// The mapping in force.
#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub track: u64,
    pub slot: u8,
    pub layout: &'static str,
    /// The pad held (its name).
    pub pad: String,
    /// Gyro → sends on (and available).
    pub gyro: bool,
}

#[derive(Clone, Debug)]
pub enum PadMapMsg {
    /// The icon: arm or disarm the device in insert `slot` of a channel.
    Toggle(Channel, usize),
    /// Its gyro switch.
    Gyro(Channel, usize),
    /// Its pads' spring switch (a layout by hand: whether what the gamepad moves snaps back).
    Spring(Channel, usize),
}

impl Tangents {
    pub(super) fn pad_map_msg(&mut self, m: PadMapMsg) {
        match m {
            PadMapMsg::Toggle(ch, slot) => self.toggle_pad_map(ch, slot),
            PadMapMsg::Gyro(ch, slot) => self.toggle_gyro(ch, slot),
            PadMapMsg::Spring(ch, slot) => self.toggle_spring(ch, slot),
        }
    }

    /// The device in insert `slot` of `ch`, as (track, slot, plugin), when it has a layout.
    fn device_key(&self, ch: Channel, slot: usize) -> Option<(u64, u8, String)> {
        let plugin = self.plugin_at(ch, slot)?;
        layout(&plugin)?;
        Some((self.studio.channel_track(ch)?.0, u8::try_from(slot).ok()?, plugin))
    }

    /// The plugin in insert `slot` of `ch`, or ([`INST_SLOT`]) its instrument.
    fn plugin_at(&self, ch: Channel, slot: usize) -> Option<String> {
        if slot == INST_SLOT { self.studio.instrument(self.studio.channel_track(ch)?) } else { Some(self.studio.insert(ch, slot)?.plugin) }
    }

    /// The target of binding `b` of the mapping `h`: its parameter, or main's aux solo.
    fn binding_target(&self, h: &Holder, b: &Binding) -> Option<Target> {
        if b.param == AUX_SOLO {
            return self.aux_solo_target();
        }
        Some(Target { track: h.track, what: What::Param { slot: slot_of(h.slot, h.layout), param: b.param.to_string() } })
    }

    /// The kept state of the device in insert `slot` of `ch`.
    pub(super) fn pad_device(&self, ch: Channel, slot: usize) -> Option<&PadDevice> {
        let (track, slot, plugin) = self.device_key(ch, slot)?;
        self.projects.meta.pad_devices.iter().find(|d| d.track == track && d.slot == slot && d.plugin == plugin)
    }

    fn edit_devices(&mut self, f: impl FnOnce(&mut Vec<PadDevice>)) {
        let mut d = self.projects.meta.pad_devices.clone();
        f(&mut d);
        // Nothing worth keeping: gone.
        d.retain(|x| x.armed || x.gyro || x.sticky || x.snap);
        self.projects.set_pad_devices(d);
        self.apply_matrix();
    }

    fn toggle_pad_map(&mut self, ch: Channel, slot: usize) {
        let Some((track, s, plugin)) = self.device_key(ch, slot) else { return };
        let on = !self.pad_device(ch, slot).is_some_and(|d| d.armed);
        self.edit_devices(|d| {
            // One panel holds the pad.
            d.iter_mut().for_each(|x| x.armed = false);
            match d.iter_mut().find(|x| x.track == track && x.slot == s && x.plugin == plugin) {
                Some(x) => x.armed = on,
                None => d.push(PadDevice { track, slot: s, plugin, armed: on, gyro: false, sticky: false, snap: false }),
            }
        });
    }

    fn toggle_gyro(&mut self, ch: Channel, slot: usize) {
        let Some((track, s, plugin)) = self.device_key(ch, slot) else { return };
        let on = !self.pad_device(ch, slot).is_some_and(|d| d.gyro);
        if on {
            // Its sends are made (at off) if need be: one undo step.
            let missing: Vec<usize> = (0..2).filter(|n| !self.has_send(track, *n)).collect();
            if !missing.is_empty() {
                let r = self.studio.action("gyro sends", |st, k| {
                    for n in &missing {
                        st.set_send(k, ch, *n, crate::model::mix::send_db(0.0))?;
                    }
                    Ok(())
                });
                self.report(r);
            }
        }
        self.pad_map.gyro = None;
        self.edit_devices(|d| match d.iter_mut().find(|x| x.track == track && x.slot == s && x.plugin == plugin) {
            Some(x) => x.gyro = on,
            None => d.push(PadDevice { track, slot: s, plugin, armed: false, gyro: on, sticky: false, snap: false }),
        });
    }

    fn toggle_spring(&mut self, ch: Channel, slot: usize) {
        let Some((track, s, plugin)) = self.device_key(ch, slot) else { return };
        let mut to =
            self.pad_device(ch, slot).cloned().unwrap_or(PadDevice { track, slot: s, plugin, armed: false, gyro: false, sticky: false, snap: false });
        if layout(&to.plugin).is_some_and(|l| l.by_hand.is_some()) {
            to.snap = !to.snap;
            let words = if to.snap { "let go, exciters and size snap back" } else { "let go, exciters and size stay" };
            self.status = Some((words.into(), std::time::Instant::now()));
        } else {
            to.sticky = !to.sticky;
        }
        self.edit_devices(|d| match d.iter_mut().find(|x| x.track == track && x.slot == s && x.plugin == to.plugin) {
            Some(x) => *x = to,
            None => d.push(to),
        });
    }

    /// Whether the pads of `ch`'s insert `slot` spring back to their centre when let go (a
    /// device with a gamepad layout that is not relative, its spring switch on).
    pub(super) fn springs(&self, ch: Channel, slot: usize) -> bool {
        self.device_key(ch, slot).is_some_and(|(_, _, p)| layout(&p).is_some_and(|l| !l.relative))
            && !self.pad_device(ch, slot).is_some_and(|d| d.sticky)
    }

    /// Whether `ch`'s insert `slot` has a relative layout (see [`Layout::relative`]).
    fn relative(&self, ch: Channel, slot: usize) -> bool {
        self.device_key(ch, slot).is_some_and(|(_, _, p)| layout(&p).is_some_and(|l| l.relative))
    }

    /// A relative binding's offset: its parameter's travel as the panel has it, less the
    /// input's rest (so at rest the binding gives the panel's value).
    fn relative_offset(&self, h: &Holder, param: &str, input: PadInput) -> f32 {
        let ch = self.channel_of_track(soundcraft_engine::model::TrackId(h.track));
        let info = soundcraft_dsp::plugin_info(h.layout).and_then(|i| i.param(param));
        let travel = match (ch, info) {
            (Some(ch), Some(p)) => p.to_normalized(self.studio.fx_param(ch, usize::from(h.slot), param).unwrap_or(p.default)),
            _ => return 0.0,
        };
        let rest = Control::Pad { pad: None, input }.rest();
        travel - rest
    }

    pub(super) fn has_send(&self, track: u64, n: usize) -> bool {
        let s = self.studio.engine.session();
        let bus = crate::mixer::AUX.get(n).and_then(|name| s.bus_by_name(name)).map(|b| b.id);
        let t = s.track(soundcraft_engine::model::TrackId(track));
        t.and_then(|t| t.mixer.sends.get(n))
            .and_then(Option::as_ref)
            .is_some_and(|x| bus.is_some_and(|b| x.target == soundcraft_engine::model::Route::Bus(b)))
    }

    /// The first connected gamepad.
    pub(super) fn first_pad(&self) -> Option<&crate::controls::pads::PadInfo> {
        self.pad_map.shown.as_ref().or_else(|| self.ctl.status.pads.first())
    }

    /// Whether the first pad's motion can be read (else why not).
    pub(super) fn gyro_available(&self) -> Result<(), &'static str> {
        let p = self.first_pad().ok_or(NO_GYRO)?;
        let motion = p.extra.iter().any(|i| matches!(i, PadInput::Motion { .. }));
        (motion && p.backend == "gamecontroller").then_some(()).ok_or(NO_GYRO)
    }

    /// The armed device, if its effect is still there.
    pub(super) fn armed_device(&self) -> Option<&PadDevice> {
        let d = self.projects.meta.pad_devices.iter().find(|d| d.armed)?;
        let s = self.studio.engine.session();
        let t = s.track(soundcraft_engine::model::TrackId(d.track))?;
        if usize::from(d.slot) == INST_SLOT {
            t.instrument.as_ref().filter(|i| i.plugin == d.plugin)?;
        } else {
            t.mixer.inserts.get(usize::from(d.slot)).and_then(Option::as_ref).filter(|i| i.plugin == d.plugin)?;
        }
        layout(&d.plugin)?;
        Some(d)
    }

    /// The mapping in force: the armed device and the first pad.
    pub(super) fn pad_holder(&self) -> Option<Holder> {
        let d = self.armed_device()?;
        let l = layout(&d.plugin)?;
        let pad = self.first_pad()?.name.clone();
        let gyro = l.gyro && d.gyro && self.gyro_available().is_ok();
        Some(Holder { track: d.track, slot: d.slot, layout: l.plugin, pad, gyro })
    }

    /// Whether `ch`'s insert `slot` holds the pad now.
    pub(super) fn holds_pad(&self, ch: Channel, slot: usize) -> bool {
        let Some(h) = self.pad_holder() else { return false };
        self.device_key(ch, slot).is_some_and(|(t, s, p)| t == h.track && s == h.slot && p == h.layout)
    }

    /// What suspends `control` (a mapping of the held pad), if anything.
    pub(super) fn held_by(&self, control: &Control) -> Option<&'static str> {
        let Control::Pad { pad, .. } = control else { return None };
        let h = self.pad_holder()?;
        let same = pad.as_deref().is_none_or(|p| crate::controls::pads::canonical(p) == crate::controls::pads::canonical(&h.pad));
        same.then(|| layout(h.layout).map_or("held by a device", |l| l.held))
    }

    /// The live rows of the mapping: (row id, control, slew, offset, target, link range).
    pub(super) fn device_rows(&self) -> Vec<(u64, Control, f32, f32, Target)> {
        let Some(h) = self.pad_holder() else { return Vec::new() };
        let Some(l) = layout(h.layout) else { return Vec::new() };
        let pad = Some(h.pad.clone());
        let yields = self.device_yields();
        let mut out: Vec<(u64, Control, f32, f32, Target)> = l
            .bindings
            .iter()
            .enumerate()
            .filter(|(i, _)| !yields.get(*i).copied().unwrap_or(false))
            .filter_map(|(i, b)| {
                let t = self.binding_target(&h, b)?;
                let offset = if l.relative { self.relative_offset(&h, b.param, b.input) } else { 0.0 };
                Some((ROW_BASE + i as u64, Control::Pad { pad: pad.clone(), input: b.input }, 0.0, offset, t))
            })
            .collect();
        if h.gyro {
            let offsets = self.pad_map.gyro.as_ref().filter(|(k, _)| *k == (h.track, h.slot, h.pad.clone())).map_or([0.0; 2], |(_, o)| *o);
            for (k, (what, n)) in GYRO.iter().enumerate() {
                let t = Target { track: h.track, what: What::Send { n: *n } };
                let c = Control::Pad { pad: pad.clone(), input: PadInput::Motion { what: *what } };
                out.push((ROW_BASE + (l.bindings.len() + k) as u64, c, GYRO_SLEW, offsets[k], t));
            }
        }
        out
    }

    /// Per binding of the mapping in force: whether it lets its parameter's rows play (its
    /// input at rest, an enabled row on the parameter, no take recording).
    fn device_yields(&self) -> Vec<bool> {
        let Some(h) = self.pad_holder() else { return Vec::new() };
        let Some(l) = layout(h.layout) else { return Vec::new() };
        let taking = self.movement.taking();
        l.bindings
            .iter()
            .map(|b| {
                let c = Control::Pad { pad: Some(h.pad.clone()), input: b.input };
                let rest = self.ctl.controls.hub.latest(&c).is_none_or(|v| (v - c.rest()).abs() < 0.02);
                let t = self.binding_target(&h, b);
                let rows = t.is_some_and(|t| self.projects.meta.matrix.rows.iter().any(|r| r.enabled && r.targets.iter().any(|x| x.target == t)));
                !taking && rest && rows
            })
            .collect()
    }

    /// The table built again when a binding lets go of its parameter or takes it back.
    fn refresh_yields(&mut self) {
        let y = self.device_yields();
        if y != self.pad_map.yields {
            self.pad_map.yields = y;
            self.apply_matrix();
        }
    }

    /// The gyro's offsets, taken when it comes on for a device and pad (each send's travel
    /// less the pad's tilt then): no jump.
    fn take_gyro_offsets(&mut self) {
        let Some(h) = self.pad_holder().filter(|h| h.gyro) else {
            self.pad_map.gyro = None;
            return;
        };
        let key = (h.track, h.slot, h.pad.clone());
        if self.pad_map.gyro.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let mut o = [0.0; 2];
        for (k, (what, n)) in GYRO.iter().enumerate() {
            let c = Control::Pad { pad: Some(h.pad.clone()), input: PadInput::Motion { what: *what } };
            let tilt = self.ctl.controls.hub.latest(&c).unwrap_or(0.5);
            let send = self.target_travel(&Target { track: h.track, what: What::Send { n: *n } }).unwrap_or(0.0);
            o[k] = send - tilt;
        }
        self.pad_map.gyro = Some((key, o));
    }

    /// The mapping's feeds for the controls thread (their cells made), before the table.
    pub(super) fn device_feeds(&mut self) -> Vec<crate::controls::Feed> {
        self.take_gyro_offsets();
        let rows = self.device_rows();
        // The gyro's sends lifted by the track's sends crank.
        let lift = self.pad_holder().filter(|h| h.gyro).map(|h| self.crank_lift(h.track));
        rows.into_iter()
            .map(|(id, control, slew, offset, t)| {
                let start = (self.ctl.controls.hub.latest(&control).unwrap_or_else(|| control.rest()) + offset).clamp(0.0, 1.0);
                let cell = Arc::clone(self.ctl.cells.entry(id).or_insert_with(|| soundcraft_mix::live_cell(start)));
                let lift = lift.clone().filter(|_| matches!(t.what, What::Send { .. }));
                crate::controls::Feed { row: id, control, slew, rate: false, cell, offset, lift, physics: None }
            })
            .collect()
    }

    /// The live rows' ids now (tg-chop's sends crank's too).
    pub(super) fn device_row_ids(&self) -> Vec<u64> {
        self.device_rows().into_iter().map(|r| r.0).chain(self.crank_rows().into_iter().map(|r| r.0)).collect()
    }

    /// The mapping's connections for the table (each its target alone), then tg-chop's sends
    /// crank's.
    pub(super) fn device_conns(&self) -> Vec<ModConnection> {
        let mut conns: Vec<ModConnection> = self
            .device_rows()
            .into_iter()
            .filter_map(|(id, _, _, _, t)| {
                let target = self.resolve_target(&t).ok()?;
                let live = Some(Arc::clone(self.ctl.cells.get(&id)?));
                Some(ModConnection {
                    signal: Arc::from(Vec::new()),
                    ratio: 1.0,
                    depth: 1.0,
                    gain: 1.0,
                    targets: vec![ModLink::full(target)],
                    live,
                    driven: None,
                    scope: soundcraft_mix::ModScope::default(),
                })
            })
            .collect();
        conns.extend(self.crank_conns());
        conns
    }

    /// The binding of parameter `id` of `ch`'s insert `slot` while it holds the pad: its row and
    /// control.
    fn bound(&self, ch: Channel, slot: usize, id: &str) -> Option<(u64, Control)> {
        if !self.holds_pad(ch, slot) {
            return None;
        }
        let h = self.pad_holder()?;
        let l = layout(h.layout)?;
        let i = l.bindings.iter().position(|b| b.param == id)?;
        Some((ROW_BASE + i as u64, Control::Pad { pad: Some(h.pad), input: l.bindings[i].input }))
    }

    /// Where a held parameter is (its travel, 0 … 1), when the pad drives it.
    pub(super) fn device_travel(&self, ch: Channel, slot: usize, id: &str) -> Option<f32> {
        let (row, _) = self.bound(ch, slot, id)?;
        self.live_value(row)
    }

    /// Moves a held parameter by hand (a pad or fader on the screen): the pad's control takes the
    /// value until the pad really moves. False when the pad does not drive it.
    pub(super) fn device_set(&mut self, ch: Channel, slot: usize, id: &str, travel: f32) -> bool {
        let Some((_, control)) = self.bound(ch, slot, id) else { return false };
        self.ctl.controls.hub.set(control, travel.clamp(0.0, 1.0));
        self.refresh_yields();
        self.ctl.controls.step(0.0, None);
        true
    }

    /// A pad on the screen of the device holding the pad: it moves the sticks' values (no undo
    /// step); let go, it springs back to `reset` (sticky with the spring off); a double-click
    /// rests it. False when the pad does not drive `ids`.
    pub(super) fn device_pad(&mut self, ch: Channel, slot: usize, ids: [&'static str; 2], reset: (f32, f32), input: crate::ui::xy::XyInput) -> bool {
        use crate::ui::xy::XyInput;
        // A relative layout's panel sets the values the pad plays around: as ever.
        if self.relative(ch, slot) || ids.iter().any(|id| self.bound(ch, slot, id).is_none()) {
            return false;
        }
        let put = |app: &mut Tangents, (x, y): (f32, f32)| {
            app.device_set(ch, slot, ids[0], x);
            app.device_set(ch, slot, ids[1], y);
        };
        match input {
            XyInput::Context(_) => {}
            XyInput::Begin(at) => {
                let from = self.device_at(ch, slot, ids).unwrap_or(reset);
                let at = at.unwrap_or(from);
                self.pad_map.drag = Some((slot, ids, at));
                put(self, at);
            }
            XyInput::Drag { dx, dy, fine } => {
                let Some((_, _, at)) = &mut self.pad_map.drag else { return true };
                *at = crate::ui::xy::dragged(*at, dx, dy, fine);
                let at = *at;
                put(self, at);
            }
            XyInput::End => {
                self.pad_map.drag = None;
                if self.springs(ch, slot) {
                    put(self, reset);
                }
            }
            XyInput::Reset => {
                self.pad_map.drag = None;
                put(self, reset);
            }
        }
        true
    }

    /// Where the pad drives a pad on the screen (as travel), while it holds it.
    pub(super) fn device_at(&self, ch: Channel, slot: usize, ids: [&'static str; 2]) -> Option<(f32, f32)> {
        if let Some((s, i, at)) = self.pad_map.drag
            && s == slot
            && i == ids
        {
            return Some(at);
        }
        Some((self.device_travel(ch, slot, ids[0])?, self.device_travel(ch, slot, ids[1])?))
    }

    /// A fader on the screen of a parameter the pad drives (a trigger's): it moves the
    /// trigger's value. False when the pad does not drive it.
    pub(super) fn device_knob(&mut self, ch: Channel, slot: usize, id: &str, input: crate::ui::knob::KnobInput) -> bool {
        use crate::ui::knob::KnobInput;
        if self.relative(ch, slot) {
            return false;
        }
        let Some(now) = self.device_travel(ch, slot, id) else { return false };
        match input {
            KnobInput::Drag { dy, fine } => {
                self.device_set(ch, slot, id, crate::ui::fader::dragged(now, dy, fine));
            }
            KnobInput::Reset => {
                self.device_set(ch, slot, id, 0.0);
            }
            KnobInput::Step { dir, .. } => {
                self.device_set(ch, slot, id, now + f32::from(dir) * 0.05);
            }
            // Its lane and its menu as ever.
            KnobInput::Lane | KnobInput::Context(_) => return false,
            KnobInput::Begin | KnobInput::End => {}
        }
        true
    }

    /// At each tick, while a device is armed: the pads are read again, and a pad appearing or
    /// going remaps.
    pub(super) fn pad_map_tick(&mut self) {
        if self.projects.meta.pad_devices.iter().all(|d| !d.armed) {
            self.pad_map.seen = None;
            return;
        }
        self.ctl.status.pads = self.ctl.controls.status().pads;
        let first = self.first_pad().map(|p| p.name.clone());
        if first != self.pad_map.seen {
            self.pad_map.seen = first;
            self.apply_matrix();
        }
        self.refresh_yields();
    }

    /// The panel's header icon: lit while it holds the pad; dim while armed with no pad, or off.
    pub(super) fn pad_icon(&self, ch: Channel, slot: usize) -> Option<iced::Element<'_, Message>> {
        use crate::ui::icons::{Icon, icon};
        use crate::ui::theme;
        use iced::widget::{button, container, text, tooltip};
        let plugin = self.plugin_at(ch, slot)?;
        let how = layout(&plugin)?.by_hand.as_ref().map(|b| b.how);
        let armed = self.pad_device(ch, slot).is_some_and(|d| d.armed);
        let held = self.holds_pad(ch, slot);
        let color = if held {
            theme::text()
        } else if armed {
            theme::text_dim()
        } else {
            theme::text_faint()
        };
        // Its size and room as the inspector rows' header glyphs (see `panel::rows`).
        let b = button(icon(Icon::Gamepad, 14.0, color))
            .padding(1)
            .style(theme::icon_button(held))
            .on_press(Message::PadMap(PadMapMsg::Toggle(ch, slot)));
        let words = match (held, armed, self.first_pad()) {
            (true, _, Some(p)) => format!("{} drives this panel · every other mapping of it waits", p.name.to_lowercase()),
            (false, true, None) => "armed: no gamepad connected; the first one connected drives this panel".into(),
            (false, _, None) => "no gamepad connected: arm it, and the first one connected drives this panel".into(),
            _ => "map the first gamepad to this panel's controls".into(),
        };
        let words = how.into_iter().fold(words, |words, how| format!("{words}\n{how}"));
        let tip = container(text(words).type_size(theme::CAPTION)).padding([4, 8]).style(theme::popover);
        Some(tooltip(b, tip, tooltip::Position::Bottom).gap(4).into())
    }
}

#[cfg(test)]
mod tests;
