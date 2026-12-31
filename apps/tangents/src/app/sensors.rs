//! A contraption's sensors in the app (tg-plate's and tg-workshop's, see
//! `soundcraft_dsp::plugins::contraption::sway`): chips on its bodies that say how the place
//! they sit on moves as the contraption sways, each of their readings (height, tilt along, tilt
//! across) a source of the matrix.
//!
//! **A source.** A reading is a controller ([`Control::Sensor`]: the device's track and slot,
//! the sensor, the reading), so a row on it is a live row like one on a fader or a stick: its
//! depth, its gain, its targets and their ranges, the parts it is tied to. Nobody's hand moves
//! it, though, and the controls thread does not serve it: the engine itself writes the row's
//! cell from what the device reads (see `soundcraft_mix::ModSensor`), at each cell of the
//! matrix's grid, so what a sensor moves in the mixer is heard the same in a bounce. A row's
//! slew and rate are not for it (the sensor has its own smoothing and scale); its physics
//! transformer is, and the engine runs that ball too. What the app itself
//! moves by a row (a shape, a physics setting, the chord) follows the cell as it follows any
//! controller's, while the engine runs.
//!
//! **Targets** are picked as a curve's are: the target icon beside a reading (under the floating
//! contraption), then a click on any control the matrix reaches. Pick mode has no canvas shape
//! then ([`NO_SHAPE`]); each target is a row of its own, listed under the reading.

use super::contraption::Seat;
use super::matrix::Missing;
use super::matrix_window::{SourceItem, SourcePick};
use super::{Message, Tangents};
use crate::controls::Control;
use crate::model::matrix::{Row, Slot, Source, Target};
use iced::Task;
use soundcraft_dsp::PluginInfo;
use soundcraft_dsp::plugins::contraption::SENSORS;
use soundcraft_dsp::plugins::contraption::sway::READS;
use soundcraft_dsp::plugins::plate::PLATE_ID;
use soundcraft_engine::model::TrackId;
use soundcraft_mix::{INSTRUMENT_SLOT, ModSensor};
use std::sync::Arc;

/// Pick mode's shape while a sensor's reading is being aimed: none of the canvas' (see
/// `context::CtxState::picking`).
pub const NO_SHAPE: usize = usize::MAX;

/// The device at `seat` as the matrix names its slot.
fn slot_of(seat: Seat, info: &PluginInfo) -> Option<Slot> {
    Some(match seat.slot {
        None => Slot::Instrument,
        Some(s) => Slot::Insert { slot: u8::try_from(s).ok()?, plugin: info.id.to_string() },
    })
}

impl Tangents {
    /// Reading `read` of sensor `sensor` of the device at `seat`, as the controller it is.
    pub(super) fn sensor_control(&self, seat: Seat, sensor: usize, read: usize) -> Option<Control> {
        let info = self.con_info(seat)?;
        let track = self.studio.channel_track(seat.ch)?.0;
        let (sensor, read) =
            (u8::try_from(sensor).ok().filter(|s| usize::from(*s) < SENSORS)?, u8::try_from(read).ok().filter(|r| usize::from(*r) < READS)?);
        Some(Control::Sensor { track, slot: slot_of(seat, info)?, sensor, read })
    }

    /// Where the device in `slot` of `track` stands, if a contraption (the one the slot names)
    /// is there.
    pub(super) fn sensor_seat(&self, track: u64, slot: &Slot) -> Option<Seat> {
        let ch = self.channel_of_track(TrackId(track))?;
        let seat = Seat {
            ch,
            slot: match slot {
                Slot::Instrument => None,
                Slot::Insert { slot, .. } => Some(usize::from(*slot)),
            },
        };
        let info = self.con_info(seat)?;
        (slot_of(seat, info).as_ref() == Some(slot)).then_some(seat)
    }

    /// Whether sensor `sensor` of the device at `seat` is on, as the device is set (whatever a
    /// lane or the matrix makes of it just now).
    pub(super) fn sensor_on(&self, seat: Seat, sensor: usize) -> bool {
        let Some(info) = self.con_info(seat) else { return false };
        let set = |id: &str| {
            let own = match seat.slot {
                Some(slot) => self.studio.fx_param(seat.ch, slot, id),
                None => self.studio.channel_track(seat.ch).and_then(|t| self.studio.param_of(t, id)),
            };
            own.or_else(|| info.param(id).map(|p| p.default)).unwrap_or(0.0).round()
        };
        if info.id == PLATE_ID { set("sensors") > sensor as f32 } else { set(["sensor1_on", "sensor2_on"].get(sensor).copied().unwrap_or("")) >= 1.0 }
    }

    /// Why a row on the sensor `c` plays nothing (none: it does, or `c` is no sensor).
    pub(super) fn sensor_status(&self, c: &Control) -> Option<Missing> {
        let Control::Sensor { track, slot, sensor, .. } = c else { return None };
        let Some(seat) = self.sensor_seat(*track, slot) else { return Some("sensor gone") };
        (!self.sensor_on(seat, usize::from(*sensor))).then_some("the sensor is switched off")
    }

    /// A sensor's reading in words: "tg-plate on lead · sensor 1 · height".
    pub(super) fn sensor_label(&self, c: &Control) -> String {
        let Control::Sensor { track, slot, .. } = c else { return c.label() };
        match self.sensor_seat(*track, slot) {
            Some(seat) => format!("{} · {}", self.con_place((TrackId(*track), seat.slot)), c.label()),
            None => format!("{} · gone", c.label()),
        }
    }

    /// The table's sensors: one for each row that reads one, with the row's cell (see the
    /// module text). Call after the rows have their cells (`serve_controls`).
    pub(super) fn sensors_built(&self) -> Vec<ModSensor> {
        let rows = self.projects.meta.matrix.rows.iter().filter(|r| r.enabled);
        let bps = (self.studio.bpm() / 60.0) as f32;
        rows.filter_map(|r| {
            let Source::Control { control: c @ Control::Sensor { track, slot, sensor, read } } = &r.source else { return None };
            self.sensor_status(c).is_none().then_some(())?;
            let slot = match slot {
                Slot::Instrument => INSTRUMENT_SLOT,
                Slot::Insert { slot, .. } => usize::from(*slot),
            };
            // The row's physics runs in beats: the tempo now (as a controller's does, see
            // `controllers`).
            let physics = r.physics().map(|p| (p.physics(), bps));
            Some(ModSensor::new(TrackId(*track), slot, *sensor, *read, Arc::clone(self.ctl.cells.get(&r.id)?)).with_physics(physics))
        })
        .collect()
    }

    /// The rows on sensor `sensor` of the device at `seat`, each with the reading it follows.
    pub(super) fn sensor_rows(&self, seat: Seat, sensor: usize) -> Vec<(&Row, usize)> {
        let Some(Control::Sensor { track, slot, .. }) = self.sensor_control(seat, sensor, 0) else { return Vec::new() };
        let on = |r: &Row| match &r.source {
            Source::Control { control: Control::Sensor { track: t, slot: s, sensor: n, read } }
                if (*t, s, usize::from(*n)) == (track, &slot, sensor) =>
            {
                Some(usize::from(*read))
            }
            _ => None,
        };
        self.projects.meta.matrix.rows.iter().filter_map(|r| on(r).map(|read| (r, read))).collect()
    }

    /// The sensor's reading pick mode is aiming, while it is.
    pub(super) fn sensor_aimed(&self) -> Option<&Control> {
        self.contraption.aim.as_ref().filter(|_| self.ctx.picking == Some(NO_SHAPE))
    }

    /// The target icon of reading `read` of sensor `sensor` of the device at `seat`: pick mode for
    /// it (the next control clicked is its target), or, already in it, out of it.
    pub(super) fn sensor_aim(&mut self, seat: Seat, sensor: usize, read: usize) {
        let Some(c) = self.sensor_control(seat, sensor, read) else { return };
        let was = self.sensor_aimed() == Some(&c);
        self.ctx_escape();
        if !was {
            self.view.popup = None;
            self.contraption.aim = Some(c);
            self.ctx.picking = Some(NO_SHAPE);
        }
    }

    /// Pick mode for a sensor connects it to `targets`: a row each (one it has already is
    /// switched on), one undo step. False when no sensor was being aimed.
    pub(super) fn connect_sensor(&mut self, targets: Vec<Target>) -> bool {
        let Some(control) = self.contraption.aim.take() else { return false };
        let source = Source::Control { control };
        let mut full = false;
        self.edit_matrix("sensor-target", |m| {
            for t in targets {
                match m.rows.iter_mut().find(|r| r.source == source && r.targets.iter().any(|l| l.target == t)) {
                    Some(r) => r.enabled = true,
                    None => full |= m.add_row(source.clone(), vec![t]).is_none(),
                }
            }
        });
        if full {
            self.report(Err(format!("{} matrix rows at most", crate::model::matrix::MAX_ROWS)));
        }
        true
    }

    /// Pick mode's hint while a sensor is aimed.
    pub(super) fn sensor_hint(&self) -> Option<String> {
        let c = self.sensor_aimed()?;
        Some(format!("click a fader, pad, chord or part for {} to move · esc cancels", c.label()))
    }

    /// The matrix picker's sensors: every reading of each sensor that is on, device by device.
    pub(super) fn sensor_items(&self) -> Vec<SourceItem> {
        let mut out = Vec::new();
        let s = self.studio.engine.session();
        for t in &s.tracks {
            let Some(ch) = self.channel_of_track(t.id) else { continue };
            let inserts = t.mixer.inserts.iter().enumerate().filter(|(_, i)| i.is_some()).map(|(slot, _)| Some(slot));
            for slot in std::iter::once(None).chain(inserts) {
                let seat = Seat { ch, slot };
                for sensor in (0..SENSORS).filter(|n| self.sensor_on(seat, *n)) {
                    for read in 0..READS {
                        let Some(control) = self.sensor_control(seat, sensor, read) else { continue };
                        let label = self.sensor_label(&control);
                        out.push(SourceItem {
                            pick: SourcePick::Is(Source::Control { control }),
                            label,
                            group: "controllers · sensors".into(),
                            track: Some(t.id.0),
                        });
                    }
                }
            }
        }
        out
    }

    /// The look-only instance's steps, each after `plate-` or `workshop-` (see
    /// `look_contraption`): `sensors:<n>` (the floating contraption's device has n sensors, their part of the inspector shown),
    /// `sensor-aim:<sensor>:<read>` (its target icon clicked), `sensor-to:<param>` (the reading
    /// aimed goes to that parameter of the same device), `sensor-moved` (the displays as if it
    /// swayed just now). None: not one of these.
    pub(super) fn look_sensors(&mut self, what: &str) -> Option<bool> {
        let seat = self.con_seat();
        if let Some(n) = what.strip_prefix("sensors:") {
            let (seat, n) = (seat?, n.parse::<usize>().ok()?);
            let plate = self.con_info(seat)?.id == PLATE_ID;
            if plate {
                let _ = self.update(Message::Contraption(super::contraption::ConMsg::Choose(seat, "sensors", n as f32)));
            } else {
                for (i, id) in ["sensor1_on", "sensor2_on"].into_iter().enumerate() {
                    let _ = self.update(Message::Contraption(super::contraption::ConMsg::Choose(seat, id, if i < n { 1.0 } else { 0.0 })));
                }
            }
            // (Their part of the inspector with them.)
            (self.contraption.tab, self.contraption.bench) = (super::contraption::PlateTab::Pickups, super::contraption::Bench::Sensors);
            return Some(self.sensor_on(seat, 0) == (n > 0));
        }
        if let Some(rest) = what.strip_prefix("sensor-aim:") {
            let (sensor, read) = rest.split_once(':')?;
            self.sensor_aim(seat?, sensor.parse().ok()?, read.parse().ok()?);
            return Some(self.sensor_aimed().is_some());
        }
        if what == "sensor-moved" {
            let seat = seat?;
            let track = self.studio.channel_track(seat.ch)?;
            let r = soundcraft_dsp::ContraptionReading { sensors: [[0.74, 0.36, 0.61], [0.41, 0.66, 0.47]], ..Default::default() };
            self.meters.fx.contraptions.insert(track, [Some((seat.slot.unwrap_or(INSTRUMENT_SLOT), r)), None, None]);
            self.meters.frozen = true;
            return Some(true);
        }
        if let Some(param) = what.strip_prefix("sensor-to:") {
            let seat = seat?;
            let axes = self.con_axes(seat, &[param]);
            let before = self.projects.meta.matrix.rows.len();
            let _: Task<Message> = self.update(Message::Ctx(super::context::CtxMsg::Connect(NO_SHAPE, axes.into_iter().flatten().collect())));
            return Some(self.projects.meta.matrix.rows.len() > before);
        }
        None
    }
}

#[cfg(test)]
mod tests;
