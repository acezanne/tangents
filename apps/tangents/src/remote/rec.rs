//! The recording remote: while an audio track's recording helper is open in the app, every
//! device shows it at the top of the page (the track, the take's state, start and stop, the
//! quick settings, the input's meter) and may ask a small, closed set of things of it.
//!
//! What a device may ask ([`RecAction`]): start, stop (as space does), cancel (as esc does), and
//! set monitoring, the click, the bars to wait and the bars to record (or until stopped). Each
//! names the track it was shown; it is taken only while the app says that track's helper is
//! open, values clamped to the helper's own ranges, and the app applies it at its next tick
//! through the helper's own messages (and checks the helper is still that one). A device cannot
//! open or close a helper, pick a track, the input or its gain, or reach a file.
//!
//! The wire, app to device: `{"t":"rec","rec":null}` (no helper) or `{"t":"rec","rec":{"track",
//! "name","color":"#rrggbb","take":{"s":"idle"|"waiting"|"recording"|"keeping",…},"wait",
//! "bars":n|null,"monitor","click","note":text|null}}` when it changes, and `{"t":"meter",
//! "v":[level,peak]|null}` (travel 0 to 1, -60 to +12 dB) at most every [`METER_EVERY`]. Device
//! to app: `{"t":"rec","track":id,"a":"start"|"stop"|"cancel"}`, `…"a":"monitor"|"click",
//! "v":bool}`, `…"a":"wait","v":n}`, `…"a":"bars","v":n|null}`.

use crate::model::settings::Rec;
use serde_json::{Value, json};
use std::time::Duration;

/// The fewest milliseconds between two meter messages to a device.
pub const METER_EVERY: Duration = Duration::from_millis(66);
/// The most actions waiting for the app; more are dropped.
pub(super) const MAX_PENDING: usize = 16;
/// The longest note sent.
const NOTE_LEN: usize = 80;

/// The open helper, as devices see it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecView {
    pub track: u64,
    pub name: String,
    pub color: [u8; 3],
    pub take: TakeView,
    pub wait: u32,
    /// Bars to record (none: until stopped).
    pub bars: Option<u32>,
    pub monitor: bool,
    pub click: bool,
    /// The helper's quiet word (why there is no input, what the last take kept).
    pub note: Option<String>,
}

/// Where a take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeView {
    Idle,
    /// Counting in: bars and beats left, and how much of the wait has passed (percent).
    Waiting {
        bars: i64,
        beats: i64,
        done: u8,
    },
    /// Recording: the bar it is in (fixed length) or the whole bars so far (until stopped), of
    /// how many, the seconds so far and how much of a fixed length is done (percent).
    Recording {
        bar: i64,
        of: Option<i64>,
        secs: i64,
        done: Option<u8>,
    },
    /// Stopped by hand: the bars kept, being written.
    Keeping {
        bars: u32,
    },
}

/// What a device may ask of the open helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecAction {
    Start,
    /// As space: called off before it begins, else it ends at the last whole bar.
    Stop,
    /// As esc: thrown away.
    Cancel,
    Monitor(bool),
    Click(bool),
    Wait(u32),
    /// Bars to record (none: until stopped).
    Bars(Option<u32>),
}

/// A count from a device: a finite number, rounded, within `lo..=hi`.
fn count(v: &Value, lo: u32, hi: u32) -> Option<u32> {
    let x = v.as_f64().filter(|x| x.is_finite())?;
    Some(x.round().clamp(f64::from(lo), f64::from(hi)) as u32)
}

/// A device's recording message: the track it names and what it asks; none if it is not one.
pub(super) fn parse(m: &Value) -> Option<(u64, RecAction)> {
    let track = m["track"].as_u64()?;
    let v = &m["v"];
    let a = match m["a"].as_str()? {
        "start" => RecAction::Start,
        "stop" => RecAction::Stop,
        "cancel" => RecAction::Cancel,
        "monitor" => RecAction::Monitor(v.as_bool()?),
        "click" => RecAction::Click(v.as_bool()?),
        "wait" => RecAction::Wait(count(v, 0, Rec::WAIT_MAX)?),
        "bars" if v.is_null() => RecAction::Bars(None),
        "bars" => RecAction::Bars(Some(count(v, 1, Rec::BARS_MAX)?)),
        _ => return None,
    };
    Some((track, a))
}

/// The helper's message.
pub(super) fn message(rec: Option<&RecView>) -> String {
    let Some(r) = rec else { return json!({"t": "rec", "rec": null}).to_string() };
    let take = match r.take {
        TakeView::Idle => json!({"s": "idle"}),
        TakeView::Waiting { bars, beats, done } => json!({"s": "waiting", "bars": bars, "beats": beats, "done": done}),
        TakeView::Recording { bar, of, secs, done } => json!({"s": "recording", "bar": bar, "of": of, "secs": secs, "done": done}),
        TakeView::Keeping { bars } => json!({"s": "keeping", "bars": bars}),
    };
    let [cr, cg, cb] = r.color;
    let name: String = r.name.chars().take(super::NAME_LEN).collect();
    let note: Option<String> = r.note.as_ref().map(|n| n.chars().take(NOTE_LEN).collect());
    json!({"t": "rec", "rec": {
        "track": r.track, "name": name, "color": format!("#{cr:02x}{cg:02x}{cb:02x}"), "take": take,
        "wait": r.wait, "bars": r.bars, "monitor": r.monitor, "click": r.click, "note": note,
    }})
    .to_string()
}

/// The meter's message: level and peak, each to a hundredth.
pub(super) fn meter_message(m: Option<[f32; 2]>) -> String {
    json!({"t": "meter", "v": m}).to_string()
}

/// A meter's travel as sent: to a hundredth (finer changes are not news).
pub(super) fn meter_step(v: [f32; 2]) -> [f32; 2] {
    v.map(|x| (x.clamp(0.0, 1.0) * 100.0).round() / 100.0)
}
