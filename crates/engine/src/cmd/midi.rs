//! MIDI note editing (MIDI Editor, pencil on MIDI tracks).
use super::{CommandSpec, always, bad, clip_id, has_tracks, i64_or, range_param, tracks_required};

use crate::{Engine, Result, cmd};
use serde_json::{Value, json};
use soundcraft_midi::{Note, Sequence};
use soundcraft_model::{Clip, ClipContent, ClipId};
use soundcraft_time::TICKS_PER_QUARTER;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "midi.notes", "List MIDI Notes", [], None, "{clip}", always, notes),
        cmd!(
            "midi.new_clip",
            "New MIDI Clip",
            ["Clip"],
            None,
            "{track, start?, end?|length?} (default: the edit selection, or 1 bar)",
            has_tracks,
            new_clip
        ),
        cmd!("midi.note_add", "Add Note", [], None, "{clip, pitch, start_ticks, length_ticks?: 480, velocity?: 100, channel?: 0, release_velocity?: 64}", always, note_add),
        cmd!("midi.note_edit", "Edit Note", [], None, "{clip, index, pitch?, start_ticks?, length_ticks?, velocity?, release_velocity?}", always, note_edit),
        cmd!("midi.note_delete", "Delete Notes", [], None, "{clip, indices: [n]}", always, note_delete),
        cmd!("midi.notes_move", "Move Notes", [], None, "{clip, indices: [n], ticks?: 0, semitones?: 0}", always, notes_move),
        // tangents fork: manual micro-timing (see `soundcraft_mix::timing`).
        cmd!(
            "midi.nudge",
            "Nudge Timing",
            [],
            None,
            "{clip, notes: [{channel, start, pitch, ms|null}]} or {track, ms|null} (an audio track's clips); ms ±100, 0 or null: none",
            always,
            nudge
        ),
        // tangents fork: canvas slides (see `soundcraft_mix::slides`).
        cmd!("midi.slides", "Set Slides", [], None, "{clip, events: [[tick, cents]]} — the clip's slide events become these", always, slides),
        cmd!("midi.bend_range", "Bend Range", [], None, "{track, semitones|null} — the pitch bend range a slide is sent in (null: ±2)", always, bend_range),
    ]
}

/// tangents fork: the clip's slide events (see `soundcraft_mix::slides`) become `events`, its
/// other controllers kept; nothing changes when they are the same.
fn slides(e: &mut Engine, p: &Value) -> Result<Value> {
    use soundcraft_mix::{slide_cents, slide_event};
    let id = clip_id(p, "midi.slides")?;
    let list = p.get("events").and_then(Value::as_array).ok_or_else(|| bad("midi.slides", "`events` required"))?;
    let mut want = Vec::with_capacity(list.len());
    for x in list {
        let (Some(tick), Some(cents)) = (x.get(0).and_then(Value::as_i64), x.get(1).and_then(Value::as_i64)) else {
            return Err(bad("midi.slides", "an event is [tick, cents]"));
        };
        want.push(slide_event(tick.max(0), i32::try_from(cents).unwrap_or(0)));
    }
    want.sort_by_key(|c| c.tick);
    let have: Vec<_> = match e.session().find_clip(id).map(|(_, c)| &c.content) {
        Some(ClipContent::Midi { sequence }) => sequence.ctrls.iter().filter(|c| slide_cents(c).is_some()).copied().collect(),
        Some(_) => return Err(bad("midi.slides", "not a MIDI clip")),
        None => return Err(bad("midi.slides", "no such clip")),
    };
    if have == want {
        return Ok(json!({"changed": 0}));
    }
    let seq = seq_mut(e, id, "midi.slides")?;
    seq.ctrls.retain(|c| slide_cents(c).is_none());
    let n = want.len();
    seq.ctrls.extend(want);
    seq.ctrls.sort_by_key(|c| c.tick);
    Ok(json!({"changed": 1, "events": n}))
}

/// tangents fork: track `track`'s bend range (see `soundcraft_mix::slides`), in the edit values.
fn bend_range(e: &mut Engine, p: &Value) -> Result<Value> {
    use soundcraft_mix::{BEND_RANGE_MAX, BEND_RANGE_MIN, range_key};
    let t = p.get("track").and_then(Value::as_u64).map(soundcraft_model::TrackId).ok_or_else(|| bad("midi.bend_range", "`track` required"))?;
    if e.session().track(t).is_none() {
        return Err(bad("midi.bend_range", "no such track"));
    }
    let v = p.get("semitones").and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| v.round().clamp(f64::from(BEND_RANGE_MIN), f64::from(BEND_RANGE_MAX)));
    let k = range_key(t);
    if e.session().edit.values.get(&k).copied() == v {
        return Ok(json!({"changed": 0}));
    }
    let s = e.session_mut();
    match v {
        Some(v) => s.edit.values.insert(k, v),
        None => s.edit.values.remove(&k),
    };
    Ok(json!({"changed": 1}))
}

fn seq_mut<'a>(e: &'a mut Engine, id: ClipId, cmd: &str) -> Result<&'a mut Sequence> {
    match e.session_mut().find_clip_mut(id).map(|c| &mut c.content) {
        Some(ClipContent::Midi { sequence }) => Ok(sequence),
        Some(_) => Err(bad(cmd, "not a MIDI clip")),
        None => Err(bad(cmd, "no such clip")),
    }
}

fn notes(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.notes")?;
    match e.session().find_clip(id).map(|(_, c)| &c.content) {
        Some(ClipContent::Midi { sequence }) => Ok(json!({"notes": sequence.notes})),
        _ => Err(bad("midi.notes", "not a MIDI clip")),
    }
}

fn new_clip(e: &mut Engine, p: &Value) -> Result<Value> {
    let t = tracks_required(e, "midi.new_clip", p)?.first().copied().ok_or_else(|| bad("midi.new_clip", "no track"))?;
    if !e.session().track(t).is_some_and(|x| x.kind.is_midi()) {
        return Err(bad("midi.new_clip", "not a MIDI or instrument track"));
    }
    let mut r = range_param(e, "midi.new_clip", p)?;
    if r.is_empty() {
        let s = e.session();
        let bar = soundcraft_time::GridValue::Note { value: soundcraft_time::NoteValue::Bar, dotted: false, triplet: false };
        let start = bar.line_at_or_before(r.start, s.sample_rate, &s.tempo, s.frame_rate);
        r = soundcraft_time::Range::new(start, bar.next_line(start, s.sample_rate, &s.tempo, s.frame_rate));
    }
    let s = e.session_mut();
    let id = s.new_clip_id();
    let name = s.track(t).map(|x| x.name.clone()).unwrap_or_default();
    crate::edit::place_clip(s, t, Clip::midi(id, name, r.start, r.len(), Sequence::default()));
    Ok(json!({"clip": id, "start": r.start, "end": r.end}))
}

fn note_add(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.note_add")?;
    let n = Note {
        pitch: i64_or(p, "pitch", 60).clamp(0, 127) as u8,
        velocity: i64_or(p, "velocity", 100).clamp(1, 127) as u8,
        release_velocity: i64_or(p, "release_velocity", 64).clamp(0, 127) as u8,
        channel: i64_or(p, "channel", 0).clamp(0, 15) as u8,
        start: i64_or(p, "start_ticks", 0).max(0),
        length: i64_or(p, "length_ticks", TICKS_PER_QUARTER / 2).max(1),
    };
    let seq = seq_mut(e, id, "midi.note_add")?;
    seq.notes.push(n);
    seq.sort();
    let index = seq.notes.iter().position(|x| *x == n).unwrap_or(0);
    Ok(json!({"index": index, "notes": seq.notes.len()}))
}

fn note_edit(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.note_edit")?;
    let idx = p.get("index").and_then(Value::as_u64).ok_or_else(|| bad("midi.note_edit", "`index` required"))? as usize;
    let seq = seq_mut(e, id, "midi.note_edit")?;
    let n = seq.notes.get_mut(idx).ok_or_else(|| bad("midi.note_edit", "index out of range"))?;
    if let Some(v) = p.get("pitch").and_then(Value::as_i64) {
        n.pitch = v.clamp(0, 127) as u8;
    }
    if let Some(v) = p.get("start_ticks").and_then(Value::as_i64) {
        n.start = v.max(0);
    }
    if let Some(v) = p.get("length_ticks").and_then(Value::as_i64) {
        n.length = v.max(1);
    }
    if let Some(v) = p.get("velocity").and_then(Value::as_i64) {
        n.velocity = v.clamp(1, 127) as u8;
    }
    if let Some(v) = p.get("release_velocity").and_then(Value::as_i64) {
        n.release_velocity = v.clamp(0, 127) as u8;
    }
    let edited = *n;
    seq.sort();
    Ok(json!({"note": edited, "index": seq.notes.iter().position(|x| *x == edited)}))
}

/// tangents fork: sets (or clears) manual timing offsets, kept in the edit values under
/// `soundcraft_mix::timing`'s keys: of notes (by channel, start and pitch, whether or not such a
/// note is there now) or of the whole clip.
fn nudge(e: &mut Engine, p: &Value) -> Result<Value> {
    use soundcraft_mix::timing::{kept_ms, note_key, track_key};
    let ms = |v: Option<&Value>| v.and_then(Value::as_f64).and_then(kept_ms);
    let mut set: Vec<(String, Option<f64>)> = Vec::new();
    if p.get("clip").is_none()
        && let Some(t) = p.get("track").and_then(Value::as_u64)
    {
        if e.session().track(soundcraft_model::TrackId(t)).is_none() {
            return Err(bad("midi.nudge", "no such track"));
        }
        set.push((track_key(soundcraft_model::TrackId(t)), ms(p.get("ms"))));
    } else {
        let id = clip_id(p, "midi.nudge")?;
        if e.session().find_clip(id).is_none() {
            return Err(bad("midi.nudge", "no such clip"));
        }
        let notes = p.get("notes").and_then(Value::as_array).ok_or_else(|| bad("midi.nudge", "`notes` required"))?;
        for n in notes {
            let (Some(ch), Some(start), Some(pitch)) = (n.get("channel").and_then(Value::as_u64), n.get("start").and_then(Value::as_i64), n.get("pitch").and_then(Value::as_u64))
            else {
                return Err(bad("midi.nudge", "a note needs `channel`, `start` and `pitch`"));
            };
            set.push((note_key(id, ch.min(15) as u8, start, pitch.min(127) as u8), ms(n.get("ms"))));
        }
    }
    let values = &e.session().edit.values;
    if set.iter().all(|(k, v)| values.get(k).copied().and_then(kept_ms) == *v) {
        return Ok(json!({"changed": 0}));
    }
    let s = e.session_mut();
    let mut changed = 0;
    for (k, v) in set {
        let before = s.edit.values.get(&k).copied();
        match v {
            Some(v) => s.edit.values.insert(k, v),
            None => s.edit.values.remove(&k),
        };
        changed += usize::from(before != v);
    }
    Ok(json!({"changed": changed}))
}

fn indices(p: &Value) -> Vec<usize> {
    p.get("indices").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(|x| x as usize).collect()).unwrap_or_default()
}

fn note_delete(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.note_delete")?;
    let idx = indices(p);
    let seq = seq_mut(e, id, "midi.note_delete")?;
    let before = seq.notes.len();
    let mut i = 0;
    seq.notes.retain(|_| {
        let keep = !idx.contains(&i);
        i += 1;
        keep
    });
    Ok(json!({"deleted": before - seq.notes.len()}))
}

fn notes_move(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.notes_move")?;
    let idx = indices(p);
    let dt = i64_or(p, "ticks", 0);
    let ds = i64_or(p, "semitones", 0);
    let seq = seq_mut(e, id, "midi.notes_move")?;
    // Clamp the shared delta so the earliest selected note stops at tick 0 and the selection keeps its spacing.
    let earliest = seq.notes.iter().enumerate().filter(|(i, _)| idx.contains(i)).map(|(_, n)| n.start).min();
    let dt = match earliest {
        Some(m) => dt.max(0i64.saturating_sub(m).min(0)),
        None => dt,
    };
    for (i, n) in seq.notes.iter_mut().enumerate() {
        if idx.contains(&i) {
            n.start = n.start.saturating_add(dt).max(0);
            n.pitch = i64::from(n.pitch).saturating_add(ds).clamp(0, 127) as u8;
        }
    }
    let moved: Vec<Note> = seq.notes.iter().enumerate().filter(|(i, _)| idx.contains(i)).map(|(_, n)| *n).collect();
    seq.sort();
    // Where the moved notes ended up after sorting, so the editor can keep them selected.
    let mut taken = vec![false; seq.notes.len()];
    let mut indices = Vec::with_capacity(moved.len());
    for m in &moved {
        if let Some(j) = seq.notes.iter().enumerate().position(|(j, n)| !taken[j] && n == m) {
            taken[j] = true;
            indices.push(j);
        }
    }
    indices.sort_unstable();
    Ok(json!({"moved": idx.len(), "indices": indices}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_model::{ChannelFormat, TrackKind};

    #[test]
    fn nudges_are_set_cleared_and_undone() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        let id = ClipId(clip);
        let key = soundcraft_mix::timing::note_key(id, 0, 480, 60);
        let r = e.execute("midi.nudge", &json!({"clip": clip, "notes": [{"channel": 0, "start": 480, "pitch": 60, "ms": 250.0}]})).unwrap();
        assert_eq!(r["changed"], 1);
        assert_eq!(e.session().edit.values.get(&key), Some(&100.0), "kept within the cap");
        assert_eq!(e.execute("midi.nudge", &json!({"clip": clip, "notes": [{"channel": 0, "start": 480, "pitch": 60, "ms": 100.0}]})).unwrap()["changed"], 0);
        e.execute("midi.nudge", &json!({"clip": clip, "notes": [{"channel": 0, "start": 480, "pitch": 60, "ms": 0}]})).unwrap();
        assert!(!e.session().edit.values.contains_key(&key), "0 is none");
        assert!(e.undo());
        assert_eq!(e.session().edit.values.get(&key), Some(&100.0));
        e.execute("midi.nudge", &json!({"track": t.0, "ms": -12.0})).unwrap();
        assert_eq!(e.session().edit.values.get(&soundcraft_mix::timing::track_key(t)), Some(&-12.0));
        assert!(e.execute("midi.nudge", &json!({"clip": clip, "notes": [{"start": 0}]})).is_err());
    }

    #[test]
    fn slides_replace_only_their_own_events_and_undo() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        let wheel = soundcraft_midi::CtrlEvent { tick: 100, channel: 15, kind: soundcraft_midi::CtrlKind::PitchBend, value: 4000 };
        seq_mut(&mut e, ClipId(clip), "test").unwrap().ctrls.push(wheel);
        let ctrls = |e: &Engine| match e.session().find_clip(ClipId(clip)).map(|(_, c)| &c.content) {
            Some(ClipContent::Midi { sequence }) => sequence.ctrls.clone(),
            _ => Vec::new(),
        };
        assert_eq!(e.execute("midi.slides", &json!({"clip": clip, "events": [[0, -200], [30, -100], [60, 0]]})).unwrap()["changed"], 1);
        let got = ctrls(&e);
        assert_eq!(got.iter().filter_map(soundcraft_mix::slide_cents).collect::<Vec<_>>(), [-200, -100, 0]);
        assert!(got.contains(&wheel), "the wheel's own bend stays");
        assert_eq!(e.execute("midi.slides", &json!({"clip": clip, "events": [[0, -200], [30, -100], [60, 0]]})).unwrap()["changed"], 0);
        e.execute("midi.slides", &json!({"clip": clip, "events": []})).unwrap();
        assert_eq!(ctrls(&e), vec![wheel]);
        assert!(e.undo());
        assert_eq!(ctrls(&e).len(), 4);
        // The bend range: set, clamped, cleared.
        e.execute("midi.bend_range", &json!({"track": t.0, "semitones": 99})).unwrap();
        assert_eq!(e.session().edit.values.get(&soundcraft_mix::range_key(t)), Some(&48.0));
        e.execute("midi.bend_range", &json!({"track": t.0, "semitones": null})).unwrap();
        assert!(!e.session().edit.values.contains_key(&soundcraft_mix::range_key(t)));
        // A track's gain: set, clamped, back to as it is.
        for (v, want) in [(json!(0.5), Some(0.5)), (json!(9), Some(2.0)), (json!(1), None), (json!(-1), Some(0.0)), (json!(null), None)] {
            e.execute("mix.track_gain", &json!({"track": t.0, "gain": v})).unwrap();
            assert_eq!(e.session().edit.values.get(&soundcraft_mix::gain_key(t)).copied(), want);
        }
    }

    #[test]
    fn create_clip_add_edit_move_delete() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": 0})).unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 64, "start_ticks": 480})).unwrap();
        e.execute("midi.note_edit", &json!({"clip": clip, "index": 0, "velocity": 30})).unwrap();
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [1], "semitones": 3})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(n["notes"][0]["velocity"], 30);
        assert_eq!(n["notes"][1]["pitch"], 67);
        e.execute("midi.note_delete", &json!({"clip": clip, "indices": [0]})).unwrap();
        assert_eq!(e.execute("midi.notes", &json!({"clip": clip})).unwrap()["notes"].as_array().map(Vec::len), Some(1));
        assert!(e.execute("midi.note_edit", &json!({"clip": clip, "index": 99})).is_err());
    }

    #[test]
    fn the_release_velocity_is_set_on_add_and_edit() {
        // A drum hit's sound variation rides on it (see `soundcraft_mix::variation_of`).
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Drums"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 36, "start_ticks": 0, "release_velocity": 66})).unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 38, "start_ticks": 480})).unwrap();
        let rv = |e: &mut Engine| e.execute("midi.notes", &json!({"clip": clip})).unwrap()["notes"].as_array().unwrap().iter().map(|n| n["release_velocity"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!(rv(&mut e), [66, 64], "set, else the plain 64");
        e.execute("midi.note_edit", &json!({"clip": clip, "index": 1, "release_velocity": 70})).unwrap();
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0, 1], "ticks": 240})).unwrap();
        assert_eq!(rv(&mut e), [66, 70], "edited, and kept by a move");
    }

    #[test]
    fn notes_move_left_past_zero_keeps_spacing() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        for s in [100, 200, 300] {
            e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": s})).unwrap();
        }
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0, 1], "ticks": -150})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        let starts: Vec<i64> = n["notes"].as_array().unwrap().iter().map(|x| x["start"].as_i64().unwrap()).collect();
        assert_eq!(starts, [0, 100, 300]);
    }

    #[test]
    fn notes_move_without_left_overflow_does_not_shift_selection() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        for s in [0, 100] {
            e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": s})).unwrap();
        }
        seq_mut(&mut e, ClipId(clip), "test").unwrap().notes[0].start = -50;
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0, 1], "ticks": 0})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        let starts: Vec<i64> = n["notes"].as_array().unwrap().iter().map(|x| x["start"].as_i64().unwrap()).collect();
        assert_eq!(starts, [0, 100]);
    }

    #[test]
    fn notes_move_huge_params_do_not_overflow() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let r = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap();
        let clip = r["clip"].as_u64().unwrap();
        e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": 480})).unwrap();
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0], "ticks": i64::MAX})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(n["notes"][0]["start"], i64::MAX);
        e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0], "semitones": i64::MAX})).unwrap();
        let n = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(n["notes"][0]["pitch"], 127);
    }

    #[test]
    fn notes_move_reports_where_the_moved_notes_went() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Keys"));
        let clip = e.execute("midi.new_clip", &json!({"track": t.0})).unwrap()["clip"].as_u64().unwrap();
        for start in [0, 480, 960] {
            e.execute("midi.note_add", &json!({"clip": clip, "pitch": 60, "start_ticks": start})).unwrap();
        }
        let r = e.execute("midi.notes_move", &json!({"clip": clip, "indices": [0], "ticks": 720})).unwrap();
        assert_eq!(r["indices"], json!([1]));
        let notes = e.execute("midi.notes", &json!({"clip": clip})).unwrap();
        assert_eq!(notes["notes"][1]["start"], 720);
    }

    #[test]
    fn rejects_audio_tracks() {
        let mut e = Engine::default();
        let t = e.session_mut().add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        assert!(e.execute("midi.new_clip", &json!({"track": t.0})).is_err());
    }
}
