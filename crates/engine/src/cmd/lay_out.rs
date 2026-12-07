//! `clip.lay_out`: replaces every clip of an audio track with a given list of audio clips (source,
//! start, length, vari-speed, loop membership) as one undoable edit. For apps that work out a
//! track's clips from their own rules (tangents tiles a loop across its arrangement, or places a
//! one-shot), so a re-layout after a tempo or length change is one step and not a dozen.

use super::{CommandSpec, MAX_POSITION, bad, track_param};
use crate::{Engine, Result, cmd};
use serde_json::{Value, json};
use soundcraft_model::{Clip, SourceId, TrackKind};

const ID: &str = "clip.lay_out";

/// The slowest and fastest vari-speed a laid-out clip may have (`Clip::stretch`).
const STRETCH_RANGE: (f64, f64) = (0.05, 20.0);

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "clip.lay_out",
        "Lay Out Audio Clips",
        [],
        None,
        "{track, clips: [{source, start, length, offset?: 0, stretch?: 1.0, loop?: false}]} — replaces the audio track's clips; the clips with `loop` share one loop id",
        |_| Ok(()),
        lay_out
    )]
}

/// One clip to place, checked.
struct Want {
    source: SourceId,
    start: i64,
    length: i64,
    offset: i64,
    stretch: f64,
    looped: bool,
}

fn want(e: &Engine, v: &Value) -> Result<Want> {
    let int = |k: &str| v.get(k).and_then(Value::as_i64);
    let source = v.get("source").and_then(Value::as_u64).map(SourceId).ok_or_else(|| bad(ID, "each clip needs a `source` id"))?;
    if e.session().source(source).is_none() {
        return Err(bad(ID, format!("no audio file {}", source.0)));
    }
    let start = int("start").ok_or_else(|| bad(ID, "each clip needs a `start`"))?;
    let length = int("length").ok_or_else(|| bad(ID, "each clip needs a `length`"))?;
    let offset = int("offset").unwrap_or(0);
    if !(0..=MAX_POSITION).contains(&start) || !(1..=MAX_POSITION).contains(&length) || !(0..=MAX_POSITION).contains(&offset) {
        return Err(bad(ID, "`start`, `offset` and `length` must be positions (a length above zero)"));
    }
    let stretch = v.get("stretch").and_then(Value::as_f64).unwrap_or(1.0);
    if !stretch.is_finite() || stretch <= 0.0 {
        return Err(bad(ID, "`stretch` must be above zero"));
    }
    let looped = v.get("loop").and_then(Value::as_bool).unwrap_or(false);
    Ok(Want { source, start, length, offset, stretch: stretch.clamp(STRETCH_RANGE.0, STRETCH_RANGE.1), looped })
}

fn lay_out(e: &mut Engine, p: &Value) -> Result<Value> {
    let track = track_param(e, ID, p, "track")?.ok_or_else(|| bad(ID, "`track` required"))?;
    if e.session().track(track).is_none_or(|t| t.kind != TrackKind::Audio) {
        return Err(bad(ID, "`track` must be an audio track"));
    }
    let list = p.get("clips").and_then(Value::as_array).ok_or_else(|| bad(ID, "`clips` (a list) required"))?;
    let wants = list.iter().map(|v| want(e, v)).collect::<Result<Vec<_>>>()?;
    let s = e.session_mut();
    let loop_id = wants.iter().any(|w| w.looped).then(|| s.alloc());
    if let Some(pl) = s.track_mut(track).and_then(|t| t.playlist_mut()) {
        pl.clips.clear();
    }
    let mut ids = Vec::with_capacity(wants.len());
    for w in wants {
        let name = s.source(w.source).map(|x| x.name.clone()).unwrap_or_default();
        let id = s.new_clip_id();
        let mut c = Clip::audio(id, name, w.source, w.offset, w.start, w.length);
        c.stretch = w.stretch;
        c.loop_id = loop_id.filter(|_| w.looped);
        crate::edit::place_clip(s, track, c);
        ids.push(id);
    }
    Ok(json!({"track": track, "clips": ids}))
}

#[cfg(test)]
mod tests {
    use crate::Engine;
    use serde_json::json;
    use soundcraft_model::{ChannelFormat, Session, TrackKind};

    fn session() -> (Engine, u64, u64) {
        let mut s = Session::default();
        let t = s.add_track(TrackKind::Audio, ChannelFormat::Mono, None);
        let tone: Vec<f32> = (0..4_800).map(|i| (i as f32 * 0.05).sin() * 0.4).collect();
        let buf = craft_audio::AudioBuffer { sample_rate: 48_000, channels: vec![tone] };
        let src = crate::io::add_source(&mut s, "tone", buf, None, soundcraft_model::FileFormat::Wav);
        (Engine::new(s), t.0, src.0)
    }

    #[test]
    fn lays_out_tiles_with_one_loop_id_and_undoes_in_one_step() {
        let (mut e, t, src) = session();
        let tiles: Vec<_> = (0..3).map(|i| json!({"source": src, "start": i * 9_600, "length": 9_600, "stretch": 2.0, "loop": true})).collect();
        e.execute("clip.lay_out", &json!({"track": t, "clips": tiles})).unwrap();
        let clips = e.session().track(soundcraft_model::TrackId(t)).unwrap().clips().to_vec();
        assert_eq!(clips.len(), 3);
        assert!(clips.iter().all(|c| c.stretch == 2.0 && c.length == 9_600 && c.loop_id.is_some() && c.loop_id == clips[0].loop_id));
        assert_eq!(clips.iter().map(|c| c.start).collect::<Vec<_>>(), vec![0, 9_600, 19_200]);
        // Laid out again: replaced, not added to.
        e.execute("clip.lay_out", &json!({"track": t, "clips": [{"source": src, "start": 480, "length": 4_800}]})).unwrap();
        let clips = e.session().track(soundcraft_model::TrackId(t)).unwrap().clips().to_vec();
        assert_eq!((clips.len(), clips[0].start, clips[0].loop_id, clips[0].stretch), (1, 480, None, 1.0));
        e.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(e.session().track(soundcraft_model::TrackId(t)).unwrap().clips().len(), 3);
    }

    #[test]
    fn refuses_bad_clips_and_other_tracks_and_changes_nothing() {
        let (mut e, t, src) = session();
        let before = e.session_arc();
        for p in [
            json!({"track": t, "clips": [{"source": src + 99, "start": 0, "length": 10}]}),
            json!({"track": t, "clips": [{"source": src, "start": -1, "length": 10}]}),
            json!({"track": t, "clips": [{"source": src, "start": 0, "length": 0}]}),
            json!({"track": t, "clips": [{"source": src, "start": 0, "length": 10, "stretch": 0.0}]}),
            json!({"track": t}),
            json!({"clips": []}),
        ] {
            assert!(e.execute("clip.lay_out", &p).is_err(), "{p}");
        }
        assert!(std::sync::Arc::ptr_eq(&before, &e.session_arc()));
        let mut s = e.session().clone();
        let midi = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, None);
        let mut e = Engine::new(s);
        assert!(e.execute("clip.lay_out", &json!({"track": midi.0, "clips": []})).is_err());
    }
}
