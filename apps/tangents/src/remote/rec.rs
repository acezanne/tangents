//! The recording remote: while an audio track's recording helper is open in the app, every
//! device shows it at the top of the page (the track, the take's state, start and stop,
//! monitoring, the input's meter) and may ask a small, closed set of things of it.
//!
//! What a device may ask ([`RecAction`]): start (a take records at once), stop (it ends and the
//! whole bars played are kept), cancel (thrown away, as esc does), and monitoring on or off.
//! Each names the track it was shown; it is taken only while the app says that track's helper
//! is open, and the app applies it at its next tick (and checks the helper is still that one). A
//! device cannot open or close a helper, pick a track, the input or its gain, or reach a file.
//!
//! The wire, app to device: `{"t":"rec","rec":null}` (no helper) or `{"t":"rec","rec":{"track",
//! "name","color":"#rrggbb","take":{"s":"idle"|"recording"|"keeping",…},"monitor",
//! "note":text|null}}` when it changes, and `{"t":"meter","v":[level,peak]|null}` (travel 0 to
//! 1, -60 to +12 dB) at most every [`METER_EVERY`]. Device to app: `{"t":"rec","track":id,
//! "a":"start"|"stop"|"cancel"}`, `…"a":"monitor","v":bool}`. Older pages' asks for the wait,
//! the take's bars or the click are not taken.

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
    pub monitor: bool,
    /// The helper's quiet word (why there is no input, what the last take kept).
    pub note: Option<String>,
}

/// Where a take is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeView {
    Idle,
    /// Recording: the whole bars and the seconds so far.
    Recording {
        bars: i64,
        secs: i64,
    },
    /// Stopped: being taken in and kept (or picked in the app).
    Keeping,
}

/// What a device may ask of the open helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecAction {
    Start,
    /// The take ends, its whole bars kept.
    Stop,
    /// As esc: thrown away.
    Cancel,
    Monitor(bool),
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
        _ => return None,
    };
    Some((track, a))
}

/// The helper's message.
pub(super) fn message(rec: Option<&RecView>) -> String {
    let Some(r) = rec else { return json!({"t": "rec", "rec": null}).to_string() };
    let take = match r.take {
        TakeView::Idle => json!({"s": "idle"}),
        TakeView::Recording { bars, secs } => json!({"s": "recording", "bars": bars, "secs": secs}),
        TakeView::Keeping => json!({"s": "keeping"}),
    };
    let [cr, cg, cb] = r.color;
    let name: String = r.name.chars().take(super::NAME_LEN).collect();
    let note: Option<String> = r.note.as_ref().map(|n| n.chars().take(NOTE_LEN).collect());
    json!({"t": "rec", "rec": {
        "track": r.track, "name": name, "color": format!("#{cr:02x}{cg:02x}{cb:02x}"), "take": take,
        "monitor": r.monitor, "note": note,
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
