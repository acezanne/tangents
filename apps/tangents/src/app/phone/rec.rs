//! The recording remote from the app's side (see `crate::remote::rec` for the wire): at every
//! tick, what devices asked of the open recording helper is applied through the helper's own
//! messages, as its buttons would (start is the start button's message, stop is space's path,
//! cancel esc's, a setting the helper's toggles and steppers, one step at a time), and the helper
//! as it is then, with its input's meter, goes to the server.

use super::super::record::RecMsg;
use super::super::{Message, Tangents};
use crate::remote::{RecAction, RecView, TakeView};
use soundcraft_engine::model::TrackId;

/// The most steps one setting takes (the longest range, and a little more).
const MAX_STEPS: u32 = crate::model::settings::Rec::BARS_MAX + 2;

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
        let meter = self.rec.open.filter(|_| self.rec.recorder.is_some()).map(|_| [self.rec.meter.level, self.rec.meter.peak]);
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
        match a {
            RecAction::Start => self.phone_rec_msg(RecMsg::Start(track)),
            RecAction::Stop => {
                if self.stop_take() {
                    self.sync();
                }
            }
            RecAction::Cancel => {
                if self.rec.take.is_some() {
                    self.cancel_take(Some("take cancelled".into()));
                    self.sync();
                }
            }
            RecAction::Monitor(on) if on != rec.monitor => self.phone_rec_msg(RecMsg::Monitor(track)),
            RecAction::Click(on) if on != rec.click => self.phone_rec_msg(RecMsg::Click(track)),
            RecAction::Monitor(_) | RecAction::Click(_) => {}
            RecAction::Wait(n) => {
                for _ in 0..MAX_STEPS {
                    let now = self.rec_of(t).wait;
                    if now == n {
                        break;
                    }
                    self.phone_rec_msg(RecMsg::Wait(track, n > now));
                }
            }
            RecAction::Bars(n) => {
                if n.is_some() != rec.bars.is_some() {
                    self.phone_rec_msg(RecMsg::UntilStopped(track));
                }
                let Some(n) = n else { return };
                for _ in 0..MAX_STEPS {
                    let Some(now) = self.rec_of(t).bars else { break };
                    if now == n {
                        break;
                    }
                    self.phone_rec_msg(RecMsg::Bars(track, n > now));
                }
            }
        }
    }

    /// A helper message, down the same path as the helper's own buttons.
    fn phone_rec_msg(&mut self, m: RecMsg) {
        let _ = self.update(Message::Rec(m));
    }

    /// The open helper as devices see it (none: none is open).
    pub(super) fn phone_rec_view(&self) -> Option<RecView> {
        let t = self.rec.open?;
        let rec = self.rec_of(t);
        let name = self.studio.engine.session().track(t).map_or_else(|| "audio".into(), |x| x.name.to_lowercase());
        let c = self.audio_color(t);
        let color = [c.r, c.g, c.b].map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(RecView {
            track: t.0,
            name,
            color,
            take: self.phone_take_view(),
            wait: rec.wait,
            bars: rec.bars,
            monitor: rec.monitor,
            click: rec.click,
            note: self.rec.note.clone(),
        })
    }

    /// Where the take is, in whole beats, bars, seconds and percent (so the devices hear of it
    /// as often as that changes, not every tick); the helper's words are made of the same.
    fn phone_take_view(&self) -> TakeView {
        let Some(take) = &self.rec.take else { return TakeView::Idle };
        if let Some((keep, _)) = take.stopping {
            return TakeView::Keeping { bars: keep };
        }
        let (now, _) = self.heard_now();
        let beat = self.studio.samples_at(self.studio.ticks_per_beat()).max(1);
        let beats_per_bar = (take.bar / beat).max(1);
        let percent = |a: i64, b: i64| ((a as f64 / b.max(1) as f64).clamp(0.0, 1.0) * 100.0).floor() as u8;
        if now < take.start {
            let left = (take.start - now + beat - 1) / beat;
            return TakeView::Waiting {
                bars: left / beats_per_bar,
                beats: left % beats_per_bar,
                done: percent(now - take.armed, take.start - take.armed),
            };
        }
        let rate = i64::from(self.studio.engine.session().sample_rate.hz()).max(1);
        let secs = (now - take.start) / rate;
        let done = (now - take.start) / take.bar.max(1);
        match take.end {
            Some(end) => {
                let total = (end - take.start) / take.bar.max(1);
                TakeView::Recording { bar: (done + 1).min(total), of: Some(total), secs, done: Some(percent(now - take.start, end - take.start)) }
            }
            None => TakeView::Recording { bar: done, of: None, secs, done: None },
        }
    }
}

#[cfg(test)]
mod tests;
