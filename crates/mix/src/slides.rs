//! tangents fork: canvas slides, the pitch of a note following its curve over a stretch.
//!
//! The app writes a slide into the track's clip as controller events of their own: pitch bends
//! on [`SLIDE_CHANNEL`] whose value is [`SLIDE_BASE`] plus the offset in cents, never a value a
//! pitch wheel can have (±8192), so recorded or drawn wheel data is never taken for one, and
//! the wheel keeps its own range (±2 on the built-in instruments). [`deliver`] hands one to the
//! instrument: a built-in one takes it as it is (`Plugin::slide`, its own ±12); any other gets
//! a pitch bend in the track's bend range ([`bend_range`]: the matrix's value of
//! `ModParam::BendRange`, else the session's `slide.range.<track>`, else ±2), clamped there. A
//! track sent to MIDI out sends that bend to its device too (see `midi_out::Tap`).
//!
//! The events come before the notes at the same moment (see `midi::schedule_notes`), so a note
//! struck where a slide begins starts on its offset (and without glide).

use super::{ModParam, Mods, Session, Track};
use soundcraft_dsp::Plugin;
use soundcraft_midi::{CtrlEvent, CtrlKind};

/// The clip channel slide events are on (the rendered layer's, see the app's `studio`).
pub const SLIDE_CHANNEL: u8 = 15;
/// A slide event's value is this plus its offset in cents.
pub const SLIDE_BASE: i32 = 1 << 20;
/// The furthest a slide goes (cents, either way): four octaves.
pub const SLIDE_MAX_CENTS: i32 = 4800;
/// The bend range a track has unless set (semitones), and the most it may be set to.
pub const BEND_RANGE_DEFAULT: f32 = 2.0;
pub const BEND_RANGE_MIN: f32 = 1.0;
pub const BEND_RANGE_MAX: f32 = 48.0;

/// The edit value holding track `id`'s bend range.
pub fn range_key(id: soundcraft_model::TrackId) -> String {
    format!("slide.range.{}", id.0)
}

/// A slide event at clip tick `tick`, `cents` off the note's pitch.
pub fn slide_event(tick: i64, cents: i32) -> CtrlEvent {
    CtrlEvent { tick, channel: SLIDE_CHANNEL, kind: CtrlKind::PitchBend, value: SLIDE_BASE + cents.clamp(-SLIDE_MAX_CENTS, SLIDE_MAX_CENTS) }
}

/// Event `c`'s slide (cents), if it is one.
pub fn slide_cents(c: &CtrlEvent) -> Option<i32> {
    (c.channel == SLIDE_CHANNEL && c.kind == CtrlKind::PitchBend && c.value >= SLIDE_BASE / 2)
        .then(|| (c.value - SLIDE_BASE).clamp(-SLIDE_MAX_CENTS, SLIDE_MAX_CENTS))
}

/// Track `t`'s bend range (semitones): the matrix's, else as set, else ±2. Read without
/// formatting a key (the audio thread asks).
pub(crate) fn bend_range(s: &Session, t: &Track, mods: Option<Mods<'_>>) -> f32 {
    if let Some(v) = mods.and_then(|m| m.value(&ModParam::BendRange)).filter(|v| v.is_finite()) {
        return v.clamp(BEND_RANGE_MIN, BEND_RANGE_MAX);
    }
    edit_value(s, "slide.range.", t.id).map_or(BEND_RANGE_DEFAULT, |v| v.clamp(BEND_RANGE_MIN, BEND_RANGE_MAX))
}

/// The session's edit value `<prefix><track>`, found without formatting a key.
pub(crate) fn edit_value(s: &Session, prefix: &str, t: soundcraft_model::TrackId) -> Option<f32> {
    s.edit
        .values
        .range::<str, _>((std::ops::Bound::Included(prefix), std::ops::Bound::Unbounded))
        .take_while(|(k, _)| k.starts_with(prefix))
        .find(|(k, _)| k.get(prefix.len()..).and_then(|id| id.parse::<u64>().ok()) == Some(t.0))
        .map(|(_, v)| *v as f32)
        .filter(|v| v.is_finite())
}

/// A slide of `semis` as a MIDI pitch bend in a range of `range` semitones (clamped there).
pub fn bend_message(semis: f32, range: f32) -> [u8; 3] {
    let r = if range.is_finite() && range > 0.0 { range } else { BEND_RANGE_DEFAULT };
    let v = if semis.is_finite() { (semis / r * 8192.0).round() as i32 } else { 0 };
    let v = (v.clamp(-8192, 8191) + 8192) as u16;
    [0xE0, (v & 0x7F) as u8, (v >> 7) as u8]
}

/// Hands a slide of `semis` to `inst` at `offset`: as a slide where it takes one, else as a
/// pitch bend in `range`.
pub(crate) fn deliver(inst: &mut dyn Plugin, offset: usize, semis: f32, range: f32) {
    if !inst.slide(offset, semis) {
        inst.midi(offset, bend_message(semis, range));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_events_are_never_wheel_data_and_bends_land_in_range() {
        let e = slide_event(480, -350);
        assert_eq!(slide_cents(&e), Some(-350));
        assert_eq!(slide_cents(&slide_event(0, 99_999)), Some(SLIDE_MAX_CENTS), "clamped");
        // The wheel's own values on the same channel (a recorded take) are not slides.
        for v in [-8192, 0, 8191] {
            assert_eq!(slide_cents(&CtrlEvent { tick: 0, channel: SLIDE_CHANNEL, kind: CtrlKind::PitchBend, value: v }), None);
        }
        assert_eq!(slide_cents(&CtrlEvent { channel: 0, ..e }), None);
        assert_eq!(bend_message(0.0, 2.0), [0xE0, 0, 64]);
        assert_eq!(bend_message(2.0, 2.0), [0xE0, 0x7F, 0x7F], "the top of the range");
        assert_eq!(bend_message(5.0, 2.0), [0xE0, 0x7F, 0x7F], "clamped");
        assert_eq!(bend_message(-12.0, 12.0), [0xE0, 0, 0]);
        let half = bend_message(6.0, 12.0);
        assert_eq!((i32::from(half[2]) << 7 | i32::from(half[1])) - 8192, 4096);
    }
}
