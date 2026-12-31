//! The recording remote from the app's side (see `crate::remote::rec` for the wire): at every
//! tick, what devices asked of the open recording helper is applied (start records at once,
//! stop ends the take and keeps the whole bars played, cancel throws it away, as esc does;
//! monitoring through the helper's own message), and the helper as it is then, with its input's
//! meter, goes to the server. Driven from the phone, a take kept or thrown away leaves the
//! helper open for the next one.

use super::super::record::RecMsg;
use super::super::{Message, Tangents};
use crate::remote::{RecAction, RecView, TakeView};
use soundcraft_engine::model::TrackId;

impl Tangents {
    /// What devices asked of the recording helper, applied; then the helper published.
    pub(super) fn phone_rec_tick(&mut self) {
        let asked = match &self.phone.server {
            Some(s) => s.take_rec(),
            None => return,
        };
        for (track, a) in asked {
            self.phone_rec_apply(track, a);
        }
        let view = self.phone_rec_view();
        let meter = self.rec.open.filter(|_| self.rec.recorder.is_some()).map(|_| [self.rec.levels.meter.level, self.rec.levels.meter.peak]);
        if let Some(s) = &self.phone.server {
            s.publish_rec(view.as_ref(), meter);
        }
    }

    /// One action from a device, if the helper it was shown is still the open one.
    fn phone_rec_apply(&mut self, track: u64, a: RecAction) {
        let t = TrackId(track);
        if self.rec.open != Some(t) {
            return;
        }
        let rec = self.rec_of(t);
        let mine = self.rec.lane.as_ref().is_some_and(|l| l.track == t);
        match a {
            RecAction::Start => {
                if self.rec.lane.as_ref().is_some_and(|l| l.phone_loop.is_some()) {
                    self.rec.note = Some("a loop from the canvas is being tried: apply or discard it first".into());
                } else if self.rec.lane.is_none() {
                    let r = self.start_take(t);
                    if let Err(e) = r {
                        self.rec.note = Some(e);
                    }
                    self.sync();
                }
            }
            // Stopped (or picked) from afar: the whole bars played are kept.
            RecAction::Stop if mine => {
                if let Some(l) = &mut self.rec.lane {
                    l.phone = true;
                }
                if !self.rec_lane_space() {
                    self.rec_lane_keep();
                }
                self.sync();
            }
            RecAction::Cancel if mine => {
                if let Some(l) = &mut self.rec.lane {
                    l.phone = true;
                }
                self.rec_lane_discard();
                self.sync();
            }
            RecAction::Monitor(on) if on != rec.monitor => {
                let _ = self.update(Message::Rec(RecMsg::Monitor(track)));
            }
            RecAction::Stop | RecAction::Cancel | RecAction::Monitor(_) => {}
        }
    }

    /// The open helper as devices see it (none: none is open).
    pub(super) fn phone_rec_view(&self) -> Option<RecView> {
        let t = self.rec.open?;
        let rec = self.rec_of(t);
        let name = self.studio.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase());
        let c = crate::ui::theme::track_ink(self.audio_color(t));
        let color = [c.r, c.g, c.b].map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(RecView { track: t.0, name, color, take: self.phone_take_view(), monitor: rec.monitor, note: self.rec.note.clone() })
    }

    /// Where the take is, in whole bars and seconds (so the devices hear of it as often as that
    /// changes, not every tick).
    fn phone_take_view(&self) -> TakeView {
        // (Another track's lane, as a loop tried from the mobile canvas, is not this helper's.)
        let Some(l) = self.rec.lane.as_ref().filter(|l| Some(l.track) == self.rec.open) else { return TakeView::Idle };
        if !l.capturing() {
            return TakeView::Keeping;
        }
        let beats = l.cap.end().max(0.0);
        let secs = (beats * 60.0 / self.studio.bpm().max(1.0)).floor() as i64;
        TakeView::Recording { bars: (beats / l.cap.bar.max(1e-9)).floor() as i64, secs }
    }
}

#[cfg(test)]
mod tests;
