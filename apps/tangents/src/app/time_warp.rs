//! Time warp: a track's automation tab (see `auto_strip`) whose curve says how much later (up)
//! or earlier (down) than written its notes and hits sound, up to half a grid step either way
//! (see `model::warp`; `soundcraft_mix::Warps` for the mapping, which live playback, the bounce,
//! the arrangement's MIDI and the editors' marks share).
//!
//! Drum tracks (as a whole, and single rows: a row's own curve plays instead of the track's),
//! piano roll tracks and the canvas instruments have it; audio tracks do not. "+" offers it in
//! the strips only: it is a drawn curve's, nothing a controller could move.
//!
//! The curves are the modulation matrix's rows like every tab's, so they undo, save and are
//! carried along as those are. The mix gets a table of offsets instead of a connection, made
//! again when a curve, a grid, the arrangement or the loop region changes ([`Tangents::warp_follow`]).

use super::auto_strip::{AutoMsg, HEAD_H};
use super::matrix::{Kind, Offer};
use super::{Message, Tangents};
use crate::model::auto_tabs::{self, TabId};
use crate::model::drums::ROWS;
use crate::model::matrix::{Source, Target, What};
use crate::model::warp::{self, Drawn};
use crate::ui::theme::{self, Typeset as _};
use iced::widget::{button, container, row, slider, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::Warps;
use std::sync::Arc;
use std::time::Instant;

/// Why the engine has no parameter for it.
pub(super) const WARP_TARGET: &str = "time warp";

/// What the table was made of: the cuts, and each curve with its track and pitch.
type Made = (Vec<i64>, Vec<(u64, Option<u8>, Drawn)>);

/// The table as made and handed over, and the shuffle's amount as the strip shows it (percent).
pub(crate) struct WarpState {
    made: Made,
    sent: Option<Arc<Warps>>,
    /// Counts the tables, so what is read from one is read again.
    pub generation: u64,
    pub shuffle: f32,
}

impl Default for WarpState {
    fn default() -> WarpState {
        WarpState { made: Made::default(), sent: None, generation: 0, shuffle: 66.0 }
    }
}

impl Tangents {
    /// Whether track `t`'s notes can be warped.
    fn warps_track(&self, t: TrackId) -> bool {
        self.studio.is_drum_track(t) || self.studio.is_roll_track(t) || self.studio.instruments().iter().any(|i| i.track == t)
    }

    /// The time warps track `t`'s "+" offers, put in `out`: the track's first, a drum row's after
    /// the row's others.
    pub(super) fn warp_offers(&self, t: TrackId, out: &mut Vec<Offer>) {
        if !self.warps_track(t) {
            return;
        }
        let offer = |thing: &str, kind: Kind, pitch: Option<u8>| Offer {
            track: String::new(),
            thing: thing.into(),
            param: "time warp".into(),
            kind,
            target: Target { track: t.0, what: What::TimeWarp { pitch } },
        };
        out.insert(0, offer("timing", Kind::Mixer, None));
        if self.studio.is_drum_track(t) {
            let map = self.studio.drum_map_of(t);
            for (r, name) in ROWS.iter().enumerate() {
                let at = out.iter().rposition(|o| o.thing == *name).map_or(out.len(), |i| i + 1);
                out.insert(at, offer(name, Kind::DrumRow, Some(map.note(r))));
            }
        }
    }

    /// "time warp", a drum row's with the row's name.
    pub(super) fn warp_name(&self, t: TrackId, pitch: Option<u8>) -> String {
        let row = pitch.map(|p| self.studio.drum_map_of(t).row_of(p).and_then(|r| ROWS.get(r)).map_or_else(|| p.to_string(), |r| (*r).to_string()));
        row.map_or_else(|| "time warp".into(), |r| format!("{r} time warp"))
    }

    /// The offset at the top of track `t`'s curves: half a step of its grid (ticks).
    fn warp_half(&self, t: TrackId) -> f64 {
        let s = self.steps_of(self.grid_of(t));
        s.cycle as f64 / s.n.max(1) as f64 / 2.0
    }

    /// What height `v` of track `t`'s curves means.
    pub(super) fn warp_text(&self, t: TrackId, v: f32) -> String {
        let ms = 60_000.0 / (self.studio.bpm().max(1.0) * soundcraft_time::TICKS_PER_QUARTER as f64);
        warp::words((f64::from(v) - 0.5) * 2.0 * self.warp_half(t) * ms)
    }

    /// What the table is made of now (the first curve on a target counts).
    fn warp_sources(&self) -> Made {
        let m = &self.projects.meta.matrix;
        let mut out: Vec<(u64, Option<u8>, Drawn)> = Vec::new();
        for r in m.rows.iter().filter(|r| r.enabled) {
            let Source::Curve { id } = r.source else { continue };
            for l in &r.targets {
                let (t, What::TimeWarp { pitch }) = (TrackId(l.target.track), &l.target.what) else { continue };
                if out.iter().any(|x| (x.0, x.1) == (t.0, *pitch)) || !self.warps_track(t) {
                    continue;
                }
                let Some(c) = m.curve(id) else { continue };
                let (unit, start) = self.auto_unit(Some(r.id));
                let (map, steps) = ((r.standard(), l.min, l.max), self.steps_of(self.grid_of(t)));
                out.push((t.0, *pitch, Drawn { strokes: c.strokes.clone(), unit, start, map, half: self.warp_half(t), steps }));
            }
        }
        if out.is_empty() {
            return Made::default();
        }
        let mut cuts = vec![0, self.studio.total_ticks()];
        if self.studio.looped_region().is_some() {
            let (a, b) = self.studio.lap_ticks();
            cuts.extend([a, b]);
        }
        (cuts, out)
    }

    /// The table made again where what it is made of changed, and handed to the player and the
    /// engine (a bounce's).
    pub(super) fn warp_follow(&mut self) {
        let made = self.warp_sources();
        let held = match (&self.studio.engine.warps, &self.warp.sent) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if held && made == self.warp.made {
            return;
        }
        let total = self.studio.total_ticks();
        let curves = made.1.iter().map(|(t, p, d)| (TrackId(*t), *p, Arc::new(d.curve(total)))).collect();
        let table = Arc::new(Warps::new(made.0.clone(), curves));
        self.player.set_warps(Arc::clone(&table));
        let any = !made.1.is_empty();
        self.warp.sent = any.then(|| Arc::clone(&table));
        self.studio.engine.warps = any.then_some(table);
        self.warp.made = made;
        self.warp.generation += 1;
    }

    /// The shuffle's shape at the amount shown laid over tab `id`'s whole curve: one undo step,
    /// an ordinary curve from then on.
    pub(super) fn warp_shuffle(&mut self, t: u64, id: &TabId) {
        let half = self.warp_half(TrackId(t));
        let (most, want) = (warp::most(half), self.warp.shuffle);
        if want > most {
            self.status = Some((format!("half a step of this grid holds a shuffle of {most:.1} %"), Instant::now()));
        }
        let strokes = warp::shuffle(want.min(most), half, (self.studio.ticks_per_bar(), self.studio.total_ticks()));
        self.edit_auto(id, "automation-shuffle", |_| strokes);
    }

    /// The shuffle beside a time warp's tools: its amount, and the button that lays it down.
    pub(super) fn warp_tools(&self, t: u64) -> Element<'_, Message> {
        let amount = self.warp.shuffle;
        let word = text(format!("shuffle {amount:.0}%")).type_size(theme::CAPTION).color(theme::text_dim()).wrapping(text::Wrapping::None);
        let lay = button(container(word).center_y(Length::Fill))
            .padding([0, 4])
            .height(HEAD_H - 4.0)
            .style(theme::trigger(false))
            .on_press(Message::Autos(t, AutoMsg::Shuffle));
        let lay = super::auto_strip::tipped(lay.into(), "draw a shuffle of this amount over the whole curve");
        let at = slider(warp::STRAIGHT..=warp::FULL, amount, move |v| Message::Autos(t, AutoMsg::ShuffleAmount(v)))
            .step(1.0_f32)
            .width(36)
            .style(theme::thin_slider);
        row![lay, at].spacing(3).align_y(Alignment::Center).into()
    }

    /// Screenshot steps: a shuffle of `percent` on track `t`'s time warp, or drum row `row`'s.
    pub(super) fn warp_look(&mut self, t: u64, row: Option<&str>, percent: f32) -> Option<()> {
        let pitch = match row {
            Some(r) => Some(self.studio.drum_map_of(TrackId(t)).note(ROWS.iter().position(|x| *x == r)?)),
            None => None,
        };
        let target = Target { track: t, what: What::TimeWarp { pitch } };
        if auto_tabs::tabs_of(&self.projects.meta.matrix, t).iter().all(|x| x.target != target) {
            drop(self.autos_msg(t, AutoMsg::Add(target)));
        }
        self.warp.shuffle = percent;
        drop(self.autos_msg(t, AutoMsg::Shuffle));
        Some(())
    }
}

#[cfg(test)]
mod tests;
