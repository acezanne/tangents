//! The overload watchdog in the app: the dog in the toolbar and what it says.
//!
//! The engine's part is `soundcraft_mix::Watchdog`: the audio callback tells it how much of each
//! buffer period it used and what each track cost, and under pressure it drops the clip notes of
//! the costliest tracks so the beat goes on. Here the drum tracks are protected (they keep every
//! note), and while the load is heavy, and for a while after, a dog sits in the toolbar. Its
//! popover says what is going on, which tracks cost the most and which lost notes, and offers
//! the next longer buffer (the audio settings' own choice, made from here).
//!
//! The same popover is the performance monitor (the audio settings open it at any time): the
//! last minute of the callback's load as stacked areas, a band per track (`ui::load_chart`),
//! and under it each busy track's share with the device that costs it the most.

use super::{Message, Tangents};
use crate::state::Popup;
use crate::ui::load_chart::{self, Band, LoadChart};
use crate::ui::theme::{self, CAPTION, TEXT_MD, TEXT_SM, Typeset as _};
use crate::ui::{menu, toolbar};
use iced::widget::{Column, button, container, row, space, text};
use iced::{Alignment, Element, Length};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::{Pressure, TrackLoad, Watchdog, WatchdogStatus};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the dog stays after the load has eased or the last note was dropped.
const LINGER: Duration = Duration::from_secs(10);
/// How often the watchdog is read (the audio thread writes it all the time).
const REFRESH: Duration = Duration::from_millis(250);
/// Dropped notes: the dog pulses red, a beat of it this long, and on for a few after the last.
const PULSE: Duration = Duration::from_millis(800);
const PULSE_FOR: Duration = Duration::from_millis(2400);
/// The tracks the popover lists, costliest first.
const LISTED: usize = 5;
const PANEL_W: f32 = 320.0;
/// The monitor's picture: its height, and how much it remembers (a minute at [`REFRESH`]).
const CHART_H: f32 = 96.0;
const HISTORY: usize = 240;
/// A device is named beside its track once it is this much of the track's cost.
const NAMED_SHARE: f32 = 0.3;
const BAR_W: f32 = 56.0;
const NOTE_W: f32 = 124.0;

pub struct WatchdogUi {
    /// Shared with the audio thread (see `Player::set_watchdog`).
    pub table: Arc<Watchdog>,
    status: WatchdogStatus,
    read: Option<Instant>,
    /// The dog is shown until then.
    until: Option<Instant>,
    shed_seen: u64,
    /// Notes dropped: since when without a rest, and when last.
    dropped: Option<(Instant, Instant)>,
    /// The look: the pulse held there.
    fake_pulse: Option<f32>,
    /// The monitor's memory, oldest first.
    history: VecDeque<Moment>,
}

/// What the callback spent at one reading.
#[derive(Clone, Debug, Default)]
struct Moment {
    tracks: Vec<(TrackId, f32)>,
    load: f32,
    peak: f32,
}

impl Default for WatchdogUi {
    fn default() -> Self {
        WatchdogUi {
            table: Arc::new(Watchdog::new()),
            status: WatchdogStatus::default(),
            read: None,
            until: None,
            shed_seen: 0,
            dropped: None,
            fake_pulse: None,
            history: VecDeque::new(),
        }
    }
}

/// What the popover's first line says at each level.
fn headline(p: Pressure, shed_lately: bool) -> &'static str {
    match p {
        Pressure::Emergency => "overloaded: dropping notes to keep the beat",
        Pressure::Shedding => "heavy: thinning the busiest tracks",
        Pressure::Heavy => "getting heavy",
        Pressure::Calm if shed_lately => "eased off again",
        Pressure::Calm => "all calm",
    }
}

/// The pulse, 0 … 1, `since` the first note dropped, `quiet` since the last: a wave of [`PULSE`]
/// beginning at nothing, dying away as [`PULSE_FOR`] runs out.
fn pulse(since: Duration, quiet: Duration) -> f32 {
    let turn = since.as_secs_f32() / PULSE.as_secs_f32();
    let wave = 0.5 - 0.5 * (turn * std::f32::consts::TAU).cos();
    let left = PULSE_FOR.saturating_sub(quiet).as_secs_f32() / PULSE.as_secs_f32();
    wave * left.min(1.0)
}

/// The next longer standard buffer after `now` the device takes (`range`: its least and most).
pub fn longer_buffer(now: u32, range: Option<(u32, u32)>) -> Option<u32> {
    soundcraft_playback::devices::STANDARD_BUFFERS.iter().copied().find(|b| *b > now && range.is_none_or(|(lo, hi)| (lo..=hi).contains(b)))
}

impl Tangents {
    /// Every tick: the drum tracks stay protected, tracks that went are forgotten, and the dog
    /// comes while the load is heavy or notes were dropped.
    pub(super) fn watchdog_tick(&mut self, now: Instant) {
        if self.guard.dropped.is_some_and(|(_, last)| now.saturating_duration_since(last) >= PULSE_FOR) {
            self.guard.dropped = None;
        }
        if self.guard.read.is_some_and(|t| now < t + REFRESH) {
            return;
        }
        self.guard.read = Some(now);
        let table = &self.guard.table;
        let session = self.studio.engine.session();
        table.retain(|t| session.track(t).is_some());
        for d in self.studio.drum_tracks() {
            table.protect(d.track, true);
        }
        let status = table.status();
        if status.pressure > Pressure::Calm || status.shed > self.guard.shed_seen {
            self.guard.until = Some(now + LINGER);
        }
        if status.shed > self.guard.shed_seen {
            let since = self.guard.dropped.map_or(now, |d| d.0);
            self.guard.dropped = Some((since, now));
        }
        self.guard.shed_seen = status.shed;
        if self.guard.history.len() >= HISTORY {
            self.guard.history.pop_front();
        }
        let tracks = status.tracks.iter().map(|t| (t.track, t.cost)).collect();
        self.guard.history.push_back(Moment { tracks, load: status.load as f32, peak: status.peak as f32 });
        self.guard.status = status;
        if self.guard.until.is_some_and(|u| now >= u) {
            self.guard.until = None;
        }
    }

    /// The toolbar's dog: there while the load is heavy, a while after, and while its popover
    /// is open.
    pub(super) fn watchdog_dog(&self) -> Option<toolbar::Dog> {
        let s = &self.guard.status;
        (self.guard.until.is_some() || self.view.popup == Some(Popup::Watchdog))
            .then(|| toolbar::Dog { dropping: s.pressure >= Pressure::Shedding, load: s.peak.max(s.load) as f32, pulse: self.watchdog_pulse() })
    }

    /// Whether the dog pulses (frames wanted): from a dropped note until it has settled.
    pub(super) fn watchdog_pulsing(&self) -> bool {
        self.guard.dropped.is_some()
    }

    /// How red the dog is at the last tick (see [`pulse`]).
    fn watchdog_pulse(&self) -> f32 {
        if let Some(p) = self.guard.fake_pulse {
            return p;
        }
        let Some(((since, last), now)) = self.guard.dropped.zip(self.last_tick) else { return 0.0 };
        pulse(now.saturating_duration_since(since), now.saturating_duration_since(last))
    }

    /// The buffer the output runs at, if it is known, and the next longer one it could.
    fn buffers(&self) -> (Option<u32>, Option<u32>) {
        let now = self.player.device_buffer_running.or(self.player.device_buffer);
        (now, now.and_then(|n| longer_buffer(n, self.player.device_buffer_range)))
    }

    fn load_name(&self, t: &TrackLoad) -> String {
        self.studio.engine.session().track(t.track).map_or_else(|| "a track".into(), |x| x.name.to_lowercase())
    }

    /// The track's colour in the monitor: its own where it has one (instruments, drums).
    fn load_color(&self, t: TrackId) -> iced::Color {
        if self.studio.is_drum_track(t) {
            return theme::track_ink(self.drum_color(t));
        }
        match self.studio.instruments().iter().position(|i| i.track == t) {
            Some(i) => theme::track_ink(self.inst_color(i)),
            None => theme::text_dim(),
        }
    }

    /// The device that costs `t` the most, by name, if it is a good part of the track's cost.
    fn costly_device(&self, t: &TrackLoad) -> Option<String> {
        let (at, cost) = t.devices.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
        if cost < t.cost * NAMED_SHARE {
            return None;
        }
        let session = self.studio.engine.session();
        let track = session.track(t.track)?;
        // The instrument first, then the inserts in slot order (see `TrackLoad::devices`).
        let device = if at == 0 { track.instrument.as_ref() } else { track.mixer.inserts.get(at - 1).and_then(Option::as_ref) };
        device.map(|d| d.plugin.to_lowercase())
    }

    /// The monitor's picture of the last minute: the session's tracks bottom up, in its order.
    fn load_chart(&self) -> LoadChart {
        let history = &self.guard.history;
        let session = self.studio.engine.session();
        let bands = session
            .tracks
            .iter()
            .filter(|t| history.iter().any(|m| m.tracks.iter().any(|x| x.0 == t.id && x.1 > 0.0)))
            .map(|t| Band {
                color: self.load_color(t.id),
                values: history.iter().map(|m| m.tracks.iter().find(|x| x.0 == t.id).map_or(0.0, |x| x.1)).collect(),
            })
            .collect();
        LoadChart { bands, total: history.iter().map(|m| m.load).collect(), peak: history.iter().map(|m| m.peak).collect(), span: HISTORY }
    }

    /// The dog's popover.
    pub(super) fn watchdog_panel(&self) -> Element<'_, Message> {
        let s = &self.guard.status;
        let rate = self.player.device_rate;
        let ms = |frames: u32| super::devices::latency_ms(frames, rate);
        let dim = |t: String| text(t).type_size(TEXT_SM).color(theme::text_dim());
        let mut col = Column::new().spacing(8).width(PANEL_W);
        col = col.push(text(headline(s.pressure, s.shed > 0)).type_size(TEXT_MD).color(theme::text()));
        let (now, longer) = self.buffers();
        let buffer = now.map_or_else(|| "the device's own buffer".to_string(), |n| format!("{n} frames · {:.1} ms", ms(n)));
        col = col.push(dim(format!("audio takes up to {:.0}% of each buffer ({buffer})", s.peak.max(s.load) * 100.0)));
        let chart = self.load_chart();
        let top = load_chart::ceiling(chart.peak.iter().chain(&chart.total).copied().fold(0.0, f32::max));
        col = col.push(
            Column::new()
                .spacing(2)
                .push(menu::caption(format!("the last minute · top of the picture: {:.0}% of a buffer", top * 100.0)))
                .push(container(load_chart::view(chart, PANEL_W, CHART_H)).style(theme::hairline(theme::fade(theme::text_faint(), 0.12)))),
        );
        // The costliest tracks, each with its share of real time; the drums are marked as kept.
        let mut tracks: Vec<&TrackLoad> = s.tracks.iter().filter(|t| t.cost > 0.0).collect();
        tracks.sort_by(|a, b| b.cost.total_cmp(&a.cost));
        let most = tracks.first().map_or(0.0, |t| t.cost).max(1e-6);
        if !tracks.is_empty() {
            let mut list = Column::new().spacing(3);
            list = list.push(menu::caption("busiest tracks"));
            for t in tracks.iter().take(LISTED) {
                let bar =
                    container(space()).width(BAR_W * (t.cost / most).clamp(0.02, 1.0)).height(4).style(theme::hairline(self.load_color(t.track)));
                let mut note = format!("{:.1}%", t.cost * 100.0);
                if t.shed > 0 {
                    note.push_str(&format!(" · {} dropped", t.shed));
                } else if let Some(device) = self.costly_device(t) {
                    note.push_str(&format!(" · {device}"));
                } else if t.protected {
                    note.push_str(" · kept");
                }
                list = list.push(
                    row![
                        text(crate::ui::tile::short(&self.load_name(t), 18)).type_size(TEXT_SM).color(theme::text()).width(Length::Fill),
                        container(bar).width(BAR_W),
                        text(note).type_size(CAPTION).color(theme::text_dim()).width(NOTE_W),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
            col = col.push(list);
        }
        if s.shed > 0 {
            col = col.push(dim(format!("{} notes dropped so far; drum tracks and live keys never are", s.shed)));
        }
        match longer {
            Some(b) => {
                let go = button(text(format!("longer buffer: {b} frames · {:.1} ms", ms(b))).type_size(TEXT_SM))
                    .padding([4, 10])
                    .style(theme::pill_primary)
                    .on_press(Message::Devices(super::devices::AudioMsg::Buffer(Some(b))));
                col = col.push(go);
                col = col.push(menu::caption("more room for each buffer, a little more delay; the sound stops for a moment"));
            }
            None if now.is_some() => col = col.push(menu::caption("the buffer is at its longest: lighten the busiest tracks")),
            None => col = col.push(menu::caption("choose a longer buffer in settings › audio")),
        }
        menu::panel(col)
    }
}

/// The look steps: `watchdog` (the load heavy, the dog there), `watchdog-dropping` (overloaded,
/// notes dropped on the costliest tracks, its popover open), `watchdog-pulse` (so, without the
/// popover, at the pulse's height).
pub(super) fn look_step(app: &mut Tangents, name: &str) -> Option<bool> {
    let dropping = match name {
        "watchdog" => false,
        "watchdog-dropping" | "watchdog-pulse" => true,
        _ => return None,
    };
    let table = Arc::clone(&app.guard.table);
    let (frames, rate) = (256usize, 48_000.0);
    let period = frames as f64 / rate;
    // What each track costs, as the engine would have timed it: the first ones the most.
    let tracks: Vec<_> = app.studio.engine.session().tracks.iter().filter(|t| t.instrument.is_some()).map(|t| t.id).collect();
    // A minute in which the load rose to where it is now.
    let full = if dropping { 0.97 } else { 0.62 };
    let start = Instant::now();
    for step in 1..=HISTORY as u32 {
        let part = 0.25 + 0.75 * f64::from(step) / HISTORY as f64;
        for _ in 0..200 {
            for (i, t) in tracks.iter().enumerate() {
                table.cost(*t, period * part * 0.22 / (i as f64 + 1.0), frames, rate);
            }
            table.observe(period * part * full, frames, rate);
        }
        app.guard.read = None;
        app.watchdog_tick(start + REFRESH * step);
    }
    if dropping {
        for t in tracks.iter().filter(|t| table.budget(**t) != u32::MAX) {
            table.shed(*t, 37);
        }
    }
    // Read now, whenever it was last read.
    app.guard.read = None;
    app.watchdog_tick(Instant::now());
    if name == "watchdog-pulse" {
        app.guard.fake_pulse = Some(1.0);
    } else if dropping {
        let _ = app.update(Message::Toggle(Popup::Watchdog));
    }
    Some(true)
}

#[cfg(test)]
mod tests;
